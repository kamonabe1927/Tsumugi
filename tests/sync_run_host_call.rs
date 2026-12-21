//! fix-sync-run-host-call-resume（issue #360、`docs/execution-control.md` §6.2・§9.2）:
//! 埋め込みの同期 `Engine::run` が cooperative host call の `Pending` で ticket を引き取り、
//! cancel・deadline を確かめながら完了を待って結果を注入する。`start()` を重複して呼ばない。
//!
//! 受入基準 SHR-AT-01..05。記録を残さない sink の `Engine::run` の経路と、`run_audited` の経路（`audit_slice_fuel` つきを含む）の
//! 両方で確かめる。`Value` は `!Send` なので completer は作成 thread の thread_local へ stash し、
//! 同じ thread の clock の `now()` から complete する（thread を使わず決定的に駆動する）。

use std::cell::RefCell;
use std::num::NonZeroU128;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tsumugi::{
    AdapterError, AuditEnvelope, AuditEvent, AuditSink, AuditValuePolicy, AuditYieldReason,
    BudgetConfig, BudgetUsage, CancellationToken, CapabilityCallContext, CapabilitySet,
    CompileOptions, CooperativeHostFunction, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome,
    EmbeddingRequest, ExecutionId, FakeClock, HostArity, HostCallCompleter, HostCallError,
    HostCallPoll, HostCallTicket, HostCost, HostFunction, HostFunctionDescriptor, HostFunctionId,
    HostFunctionRegistry, LinkRequest, MonotonicClock, MonotonicInstant, ScriptedAuditSink, Source,
    SourceId, Value, new_ticket,
};

#[path = "support/host_metadata.rs"]
mod host_metadata;

thread_local! {
    static COMPLETERS: RefCell<Vec<HostCallCompleter<Value>>> = const { RefCell::new(Vec::new()) };
    /// `Fetch::start` が受け取った `CapabilityCallContext::call_id()`（audit-host-function-scope、AHF-AT-04）。
    static CALL_IDS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn take_completer() -> Option<HostCallCompleter<Value>> {
    COMPLETERS.with(|c| c.borrow_mut().pop())
}

fn host_id(n: u128) -> HostFunctionId {
    HostFunctionId::new(NonZeroU128::new(n).unwrap())
}

fn descriptor(id: u128, name: &str, arity: u16, may_block: bool) -> HostFunctionDescriptor {
    HostFunctionDescriptor {
        id: host_id(id),
        name: name.to_string(),
        arity: HostArity::Exact(arity),
        cost: HostCost::default(),
        argument_audit: Vec::new(),
        result_audit: AuditValuePolicy::Omit,
        may_block,
    }
}

/// `start` のたびに回数を数える cooperative `fetch`（arity 0、id=1）。
struct Fetch {
    descriptor: HostFunctionDescriptor,
    starts: Arc<AtomicUsize>,
    mode: Mode,
}

#[derive(Clone, Copy)]
enum Mode {
    /// complete しない ticket で `Pending` を返す。
    Pending,
    /// `Ready(Ok(Int(n)))` を返す。
    Ready(i64),
    /// `Ready(Err(Host))` を返す。
    ReadyHostError,
}

impl CooperativeHostFunction for Fetch {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn start(
        &self,
        context: &mut CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        CALL_IDS.with(|c| c.borrow_mut().push(context.call_id()));
        let n = self.starts.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        match self.mode {
            Mode::Ready(v) => HostCallPoll::Ready(Ok(Value::Int(v))),
            Mode::ReadyHostError => {
                HostCallPoll::Ready(Err(AdapterError::Host("fetch".to_string())))
            }
            Mode::Pending => {
                let (ticket, completer): (HostCallTicket<Value>, HostCallCompleter<Value>) =
                    new_ticket::<Value>(n);
                COMPLETERS.with(|c| c.borrow_mut().push(completer));
                HostCallPoll::Pending(ticket)
            }
        }
    }
}

/// 呼ばれた引数を記録する同期 host function `mark`（arity 1、id=2）。
struct Mark {
    descriptor: HostFunctionDescriptor,
    seen: Arc<Mutex<Vec<i64>>>,
}

impl HostFunction for Mark {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn call(&self, arguments: &[Value]) -> Result<Value, HostCallError> {
        if let Some(Value::Int(n)) = arguments.first() {
            self.seen.lock().unwrap().push(*n);
        }
        Ok(Value::Null)
    }
}

/// 進む clock。`now()` のたびに `tick_ns` 進む。`complete_after` が `Some(k)` なら、completer が
/// stash されてから k 回目以降の `now()` で同じ thread から `value` で complete する。
struct TestClock {
    clock_id: u64,
    now_ns: AtomicU64,
    tick_ns: u64,
    calls: AtomicUsize,
    complete_after: Option<usize>,
    waited: AtomicUsize,
    outcome: Mutex<Option<Result<i64, ()>>>,
}

impl TestClock {
    fn new(tick_ns: u64) -> Self {
        Self {
            clock_id: FakeClock::new().clock_id(),
            now_ns: AtomicU64::new(0),
            tick_ns,
            calls: AtomicUsize::new(0),
            complete_after: None,
            waited: AtomicUsize::new(0),
            outcome: Mutex::new(None),
        }
    }

    fn completing(tick_ns: u64, after: usize, result: Result<i64, ()>) -> Self {
        let mut clock = Self::new(tick_ns);
        clock.complete_after = Some(after);
        *clock.outcome.lock().unwrap() = Some(result);
        clock
    }
}

impl MonotonicClock for TestClock {
    fn clock_id(&self) -> u64 {
        self.clock_id
    }

    fn now(&self) -> MonotonicInstant {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(after) = self.complete_after
            && let Some(completer) = take_completer()
        {
            // completer が見えた最初の呼び出しは待ちの前半。after 回数ぶん待ってから complete する。
            let seen = self.waited.fetch_add(1, Ordering::SeqCst) + 1;
            if seen > after {
                match self
                    .outcome
                    .lock()
                    .unwrap()
                    .take()
                    .expect("一度だけ complete")
                {
                    Ok(v) => completer.complete(Ok(Value::Int(v))),
                    Err(()) => completer.complete(Err(AdapterError::Host("fetch".to_string()))),
                }
            } else {
                COMPLETERS.with(|c| c.borrow_mut().push(completer));
            }
        }
        let prev = self.now_ns.fetch_add(self.tick_ns, Ordering::Relaxed);
        self.instant_at(prev)
    }
}

struct Setup {
    engine: EmbeddingEngine,
    starts: Arc<AtomicUsize>,
    marks: Arc<Mutex<Vec<i64>>>,
    sink: Option<Arc<ScriptedAuditSink>>,
}

fn setup(mode: Mode, audited: bool, slice_fuel: Option<u64>) -> Setup {
    let starts = Arc::new(AtomicUsize::new(0));
    let marks = Arc::new(Mutex::new(Vec::new()));
    let registry = HostFunctionRegistry::builder()
        .register_cooperative(Arc::new(Fetch {
            descriptor: descriptor(1, "fetch", 0, true),
            starts: Arc::clone(&starts),
            mode,
        }))
        .expect("register fetch")
        .register(Arc::new(Mark {
            descriptor: descriptor(2, "mark", 1, false),
            seen: Arc::clone(&marks),
        }))
        .expect("register mark")
        .build()
        .expect("build registry");
    let mut builder = EmbeddingEngine::builder().host_functions(registry);
    let mut sink = None;
    if audited {
        let s = Arc::new(ScriptedAuditSink::new([]));
        builder = builder.audit_sink(s.clone() as Arc<dyn AuditSink>);
        if let Some(fuel) = slice_fuel {
            builder = builder.audit_slice_fuel(fuel);
        }
        sink = Some(s);
    } else {
        // audit-sink-required: 公開の build は sink を必須にする。`Engine::run` の経路は記録を残さない
        // sink で build する（`run` も常に監査付き）。
        builder = builder.audit_sink(Arc::new(tsumugi::SyncAuditSink::new()) as Arc<dyn AuditSink>);
    }
    Setup {
        engine: builder.build().expect("build engine"),
        starts,
        marks,
        sink,
    }
}

fn caps() -> CapabilitySet {
    CapabilitySet::builder()
        .grant_host_function(host_id(1))
        .unwrap()
        .grant_host_function(host_id(2))
        .unwrap()
        .build()
}

fn request(clock: Arc<dyn MonotonicClock>, token: Option<CancellationToken>) -> EmbeddingRequest {
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    let mut request = EmbeddingRequest::new(budget, clock)
        .expect("同 domain")
        .with_execution_id(ExecutionId::new(7u128.try_into().unwrap()))
        .with_capabilities(caps());
    if let Some(token) = token {
        request = request.cancellation(token);
    }
    request
}

fn compile_link(engine: &EmbeddingEngine, text: &'static str) -> tsumugi::LinkedScript {
    let script = engine
        .compile(
            Source::new(SourceId::new("m").unwrap(), text),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock = FakeClock::new();
    let budget = BudgetConfig::standard(&clock).expect("budget");
    engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(1u128.try_into().unwrap()),
                CapabilitySet::empty(),
                budget,
            ),
        )
        .expect("link")
}

/// 経路ごとの実行。`audited` なら `run_audited` の outcome を取り出す。
fn run(
    setup: &Setup,
    text: &'static str,
    ctx: &mut EmbeddingContext,
    request: EmbeddingRequest,
) -> EmbeddingOutcome {
    let linked = compile_link(&setup.engine, text);
    if setup.sink.is_some() {
        let audited = setup.engine.run_audited(&linked, ctx, request);
        audited.outcome().cloned().expect("監査は成立する")
    } else {
        setup.engine.run(&linked, ctx, request)
    }
}

/// 各テストを (`Engine::run`（記録を残さない sink）, `run_audited`, `run_audited` + 小さい slice fuel) の 3 経路で回す。
fn paths() -> [(bool, Option<u64>); 3] {
    [(false, None), (true, None), (true, Some(16))]
}

fn fuel(usage: &BudgetUsage) -> u64 {
    usage.committed.fuel
}

fn usage_of(outcome: &EmbeddingOutcome) -> BudgetUsage {
    match outcome {
        EmbeddingOutcome::Completed { usage }
        | EmbeddingOutcome::Cancelled { usage }
        | EmbeddingOutcome::DeadlineExceeded { usage }
        | EmbeddingOutcome::RuntimeError { usage, .. } => *usage,
        other => panic!("usage を持つ outcome を期待したが {other:?}"),
    }
}

fn host_call_yield_resume(envelopes: &[AuditEnvelope]) -> Vec<&'static str> {
    envelopes
        .iter()
        .filter_map(|e| match &e.event {
            AuditEvent::Yielded {
                reason: AuditYieldReason::HostCallPending { .. },
                ..
            } => Some("yielded"),
            AuditEvent::Resumed { .. } => Some("resumed"),
            _ => None,
        })
        .collect()
}

// SHR-AT-01
#[test]
fn never_completing_ticket_starts_once_and_ends_at_deadline() {
    for (audited, slice_fuel) in paths() {
        let s = setup(Mode::Pending, audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        // 1 tick = 1 s、deadline は 30 s 先。
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000_000_000));
        let outcome = run(&s, "let r = fetch()\n", &mut ctx, request(clock, None));
        assert!(
            matches!(outcome, EmbeddingOutcome::DeadlineExceeded { .. }),
            "audited={audited} fuel={slice_fuel:?}: DeadlineExceeded を期待: {outcome:?}"
        );
        assert_eq!(s.starts.load(Ordering::SeqCst), 1, "start() は 1 回だけ");
        let completer = take_completer().expect("ticket の completer");
        assert!(
            completer.is_cancelled(),
            "待ちを打ち切ったら ticket は cancel される"
        );
    }
}

// SHR-AT-02 / SHR-AT-04（前半）
#[test]
fn completed_value_is_injected_and_following_statement_runs_once() {
    for (audited, slice_fuel) in paths() {
        let mut fuels = Vec::new();
        // 待ちの長さを変えても usage の fuel は同じ（待ちの間は semantic work をしない）。
        for after in [0usize, 1, 40] {
            let s = setup(Mode::Pending, audited, slice_fuel);
            let mut ctx = EmbeddingContext::new(&s.engine);
            let clock: Arc<dyn MonotonicClock> =
                Arc::new(TestClock::completing(1_000, after, Ok(41)));
            let outcome = run(
                &s,
                "let r = fetch()\nmark(r + 1)\n",
                &mut ctx,
                request(clock, None),
            );
            assert!(
                matches!(outcome, EmbeddingOutcome::Completed { .. }),
                "audited={audited} fuel={slice_fuel:?} after={after}: {outcome:?}"
            );
            assert_eq!(*s.marks.lock().unwrap(), vec![42], "続きの文は 1 回だけ");
            assert_eq!(s.starts.load(Ordering::SeqCst), 1, "start() は 1 回だけ");
            fuels.push(fuel(&usage_of(&outcome)));
            if let Some(sink) = &s.sink {
                let events = sink.snapshot();
                assert_eq!(
                    host_call_yield_resume(&events)
                        .into_iter()
                        .filter(|e| *e == "yielded")
                        .count(),
                    1,
                    "Yielded(HostCallPending) は 1 回"
                );
                let seq = host_call_yield_resume(&events);
                let y = seq.iter().position(|e| *e == "yielded").unwrap();
                assert_eq!(seq[y + 1], "resumed", "Yielded の次は Resumed");
            }
        }
        assert!(
            fuels.windows(2).all(|w| w[0] == w[1]),
            "待ちの長さで fuel が変わる: {fuels:?}"
        );
    }
}

// SHR-AT-02（start() が complete 済みの ticket を返す場合）
#[test]
fn ready_after_start_value_is_unchanged() {
    for (audited, slice_fuel) in paths() {
        let s = setup(Mode::Ready(5), audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
        let outcome = run(
            &s,
            "let r = fetch()\nmark(r)\n",
            &mut ctx,
            request(clock, None),
        );
        assert!(
            matches!(outcome, EmbeddingOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert_eq!(*s.marks.lock().unwrap(), vec![5]);
        assert_eq!(s.starts.load(Ordering::SeqCst), 1);
    }
}

// SHR-AT-02（AdapterError で complete）と SHR-AT-04（Ready の経路は変わらない）
#[test]
fn adapter_error_completion_matches_ready_error() {
    for (audited, slice_fuel) in paths() {
        let text = "let r = fetch()\nmark(1)\n";
        // 待ちの途中で Host error を complete する。
        let s = setup(Mode::Pending, audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::completing(1_000, 1, Err(())));
        let pending = run(&s, text, &mut ctx, request(clock, None));
        // 同じ error を start() が直接返す場合（Ready 経路）。
        let r = setup(Mode::ReadyHostError, audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&r.engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
        let ready = run(&r, text, &mut ctx, request(clock, None));
        match (&pending, &ready) {
            (
                EmbeddingOutcome::RuntimeError { error: a, .. },
                EmbeddingOutcome::RuntimeError { error: b, .. },
            ) => assert_eq!(a.code, b.code, "host error の扱いが同じ"),
            other => panic!("RuntimeError 同士を期待: {other:?}"),
        }
        assert!(
            s.marks.lock().unwrap().is_empty(),
            "error の後の文は実行されない"
        );
        assert_eq!(s.starts.load(Ordering::SeqCst), 1);
    }
}

// SHR-AT-03
#[test]
fn cancel_during_wait_ends_before_deadline_and_rolls_back() {
    for (audited, slice_fuel) in paths() {
        let s = setup(Mode::Pending, audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        // 先に値を持つ状態を作る。
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
        let first = run(&s, "let base = 1\n", &mut ctx, request(clock, None));
        assert!(
            matches!(first, EmbeddingOutcome::Completed { .. }),
            "{first:?}"
        );

        // 時刻が進まない clock（deadline は 30 s 先のまま）。別 thread が 100 ms 後に cancel。
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(0));
        let token = CancellationToken::new();
        let canceller = {
            let token = token.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                token.cancel();
            })
        };
        let started = Instant::now();
        let outcome = run(
            &s,
            "base = 2\nlet r = fetch()\n",
            &mut ctx,
            request(clock, Some(token)),
        );
        let elapsed = started.elapsed();
        canceller.join().unwrap();
        assert!(
            matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
            "audited={audited}: {outcome:?}"
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "deadline を待たない: {elapsed:?}"
        );
        assert_eq!(s.starts.load(Ordering::SeqCst), 1);
        assert!(take_completer().expect("completer").is_cancelled());

        // rollback: `base = 2` は残らない。
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
        let after = run(&s, "mark(base)\n", &mut ctx, request(clock, None));
        assert!(
            matches!(after, EmbeddingOutcome::Completed { .. }),
            "{after:?}"
        );
        assert_eq!(*s.marks.lock().unwrap(), vec![1], "実行前の値が残る");
    }
}

// SHR-AT-04（Ready を返す cooperative 関数と同期 host function の run は変わらない）
#[test]
fn ready_and_sync_host_functions_are_unchanged() {
    for (audited, slice_fuel) in paths() {
        let s = setup(Mode::Ready(3), audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
        let outcome = run(
            &s,
            "let a = fetch()\nmark(a)\nmark(a + 1)\n",
            &mut ctx,
            request(clock, None),
        );
        assert!(
            matches!(outcome, EmbeddingOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert_eq!(*s.marks.lock().unwrap(), vec![3, 4]);
        if let Some(sink) = &s.sink {
            assert!(
                host_call_yield_resume(&sink.snapshot())
                    .iter()
                    .all(|e| *e != "yielded" || audited && slice_fuel.is_some()),
                "slice fuel なしでは host call の Yielded は出ない"
            );
        }
    }
}

// SHR-AT-05
#[test]
fn wait_checks_at_park_interval_not_in_a_busy_loop() {
    for (audited, slice_fuel) in paths() {
        let s = setup(Mode::Pending, audited, slice_fuel);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let clock = Arc::new(TestClock::new(0));
        let dyn_clock: Arc<dyn MonotonicClock> = clock.clone();
        let token = CancellationToken::new();
        let canceller = {
            let token = token.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                token.cancel();
            })
        };
        let started = Instant::now();
        let outcome = run(
            &s,
            "let r = fetch()\n",
            &mut ctx,
            request(dyn_clock, Some(token)),
        );
        let elapsed = started.elapsed();
        canceller.join().unwrap();
        assert!(
            matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
            "{outcome:?}"
        );
        // park の上限（実装は 5 ms）ごとにだけ確かめる。busy loop なら数十万回になる。
        let intervals = (elapsed.as_millis() / 5) as usize + 1;
        let calls = clock.calls.load(Ordering::SeqCst);
        assert!(
            calls <= intervals * 3 + 50,
            "now() が {calls} 回（待ち {elapsed:?}、上限 {} 回）",
            intervals * 3 + 50
        );
        let _ = take_completer();
    }
}

// -----------------------------------------------------------------------------
// AHF-AT-04（audit-host-function-scope）: cooperative の順序と call_id、打ち切りと (a) で閉じる
// -----------------------------------------------------------------------------

/// `now()` のたびに、stash された completer があれば `complete`（`Some` のとき）してから `token` を cancel する
/// clock（時刻やスレッドに頼らず、待ちの打ち切り・注入の後の cancel を決定的に起こす）。
struct ActClock {
    clock_id: u64,
    now_ns: AtomicU64,
    complete: Option<i64>,
    token: Option<CancellationToken>,
}

impl ActClock {
    fn new(complete: Option<i64>, token: Option<CancellationToken>) -> Self {
        Self {
            clock_id: FakeClock::new().clock_id(),
            now_ns: AtomicU64::new(0),
            complete,
            token,
        }
    }
}

impl MonotonicClock for ActClock {
    fn clock_id(&self) -> u64 {
        self.clock_id
    }

    fn now(&self) -> MonotonicInstant {
        if let Some(completer) = take_completer() {
            match self.complete {
                Some(v) => completer.complete(Ok(Value::Int(v))),
                None => COMPLETERS.with(|c| c.borrow_mut().push(completer)),
            }
            if let Some(token) = &self.token {
                token.cancel();
            }
        }
        let prev = self.now_ns.fetch_add(1_000, Ordering::Relaxed);
        self.instant_at(prev)
    }
}

/// 監査の event を短い名前の列にする（host call と yield / resume と Terminal だけ）。
fn ahf_kinds(envelopes: &[AuditEnvelope]) -> Vec<(&'static str, Option<u64>)> {
    envelopes
        .iter()
        .filter_map(|e| match &e.event {
            AuditEvent::HostCallStarted { operation_id, .. } => {
                Some(("started", Some(*operation_id)))
            }
            AuditEvent::CapabilityDecision { operation_id, .. } => {
                Some(("decision", Some(*operation_id)))
            }
            AuditEvent::Yielded {
                reason: AuditYieldReason::HostCallPending { call_id },
                ..
            } => Some(("yielded", Some(*call_id))),
            AuditEvent::Resumed { .. } => Some(("resumed", None)),
            AuditEvent::HostCallFinished { operation_id, .. } => {
                Some(("finished", Some(*operation_id)))
            }
            AuditEvent::Terminal { .. } => Some(("terminal", None)),
            _ => None,
        })
        .collect()
}

fn ahf_finished(
    envelopes: &[AuditEnvelope],
    id: u64,
) -> Vec<(
    tsumugi::HostCallOutcome,
    tsumugi::EffectStatus,
    u64,
    tsumugi::AuditField,
)> {
    envelopes
        .iter()
        .filter_map(|e| match &e.event {
            AuditEvent::HostCallFinished {
                operation_id,
                outcome,
                effect_status,
                response_bytes,
                response,
                ..
            } if *operation_id == id => Some((
                *outcome,
                *effect_status,
                *response_bytes,
                response.fields.get("body").cloned().expect("body"),
            )),
            _ => None,
        })
        .collect()
}

fn ahf_may_remain(envelopes: &[AuditEnvelope]) -> bool {
    match &envelopes.last().expect("Terminal").event {
        AuditEvent::Terminal {
            host_effects_may_remain,
            ..
        } => *host_effects_may_remain,
        other => panic!("{other:?}"),
    }
}

fn ahf_assert_finished_at_most_once(envelopes: &[AuditEnvelope]) {
    let mut seen = std::collections::BTreeSet::new();
    for e in envelopes {
        if let AuditEvent::HostCallFinished { operation_id, .. } = &e.event {
            assert!(
                seen.insert(*operation_id),
                "{operation_id} の Finished が 2 件"
            );
        }
    }
}

// AHF-AT-04: Ready は triple、Pending は Started → Decision → Yielded → Resumed → Finished。call_id は一致する。
#[test]
fn ahf_at_04_cooperative_order_and_call_id() {
    let s = setup(Mode::Ready(5), true, None);
    let mut ctx = EmbeddingContext::new(&s.engine);
    let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
    run(&s, "let r = fetch()\n", &mut ctx, request(clock, None));
    let events = s.sink.as_ref().unwrap().snapshot();
    assert_eq!(
        ahf_kinds(&events),
        vec![
            ("started", Some(0)),
            ("decision", Some(0)),
            ("finished", Some(0)),
            ("terminal", None)
        ]
    );
    assert_eq!(
        ahf_finished(&events, 0)[0].0,
        tsumugi::HostCallOutcome::Success
    );

    CALL_IDS.with(|c| c.borrow_mut().clear());
    let s = setup(Mode::Pending, true, None);
    let mut ctx = EmbeddingContext::new(&s.engine);
    let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::completing(1_000, 0, Ok(41)));
    let outcome = run(
        &s,
        "mark(1)\nlet r = fetch()\n",
        &mut ctx,
        request(clock, None),
    );
    assert!(matches!(outcome, EmbeddingOutcome::Completed { .. }));
    let events = s.sink.as_ref().unwrap().snapshot();
    let adapter_id = CALL_IDS.with(|c| c.borrow().clone());
    assert_eq!(adapter_id, vec![1], "mark が 0 を使う");
    assert_eq!(
        ahf_kinds(&events),
        vec![
            ("started", Some(0)),
            ("decision", Some(0)),
            ("finished", Some(0)),
            ("started", Some(1)),
            ("decision", Some(1)),
            ("yielded", Some(1)),
            ("resumed", None),
            ("finished", Some(1)),
            ("terminal", None)
        ]
    );
    let finished = ahf_finished(&events, 1);
    assert_eq!(
        (finished[0].0, finished[0].1),
        (
            tsumugi::HostCallOutcome::Success,
            tsumugi::EffectStatus::Committed
        )
    );
    assert!(ahf_may_remain(&events));
}

// AHF-AT-04: cancel と deadline で待ちを打ち切ると、Terminal の前に Detached / Unknown で閉じる。
#[test]
fn ahf_at_04_wait_abort_closes_detached() {
    for deadline in [false, true] {
        let s = setup(Mode::Pending, true, None);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let token = CancellationToken::new();
        let clock: Arc<dyn MonotonicClock> = if deadline {
            Arc::new(TestClock::new(1_000_000_000))
        } else {
            Arc::new(ActClock::new(None, Some(token.clone())))
        };
        let outcome = run(
            &s,
            "let r = fetch()\n",
            &mut ctx,
            request(clock, Some(token)),
        );
        if deadline {
            assert!(matches!(outcome, EmbeddingOutcome::DeadlineExceeded { .. }));
        } else {
            assert!(
                matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
                "{outcome:?}"
            );
        }
        let _ = take_completer();
        let events = s.sink.as_ref().unwrap().snapshot();
        assert_eq!(
            ahf_kinds(&events),
            vec![
                ("started", Some(0)),
                ("decision", Some(0)),
                ("yielded", Some(0)),
                ("finished", Some(0)),
                ("terminal", None)
            ],
            "deadline={deadline}"
        );
        let finished = ahf_finished(&events, 0);
        assert_eq!(
            (finished[0].0, finished[0].1, finished[0].2),
            (
                tsumugi::HostCallOutcome::Detached,
                tsumugi::EffectStatus::Unknown,
                0
            )
        );
        assert!(ahf_may_remain(&events));
    }
}

// AHF-AT-04 (a): 完了した結果を resume で受け取り、写す前の slice の先頭の checkpoint で cancel する。
#[test]
fn ahf_at_04_unconsumed_result_closed_from_result() {
    let s = setup(Mode::Pending, true, None);
    let mut ctx = EmbeddingContext::new(&s.engine);
    let token = CancellationToken::new();
    let clock: Arc<dyn MonotonicClock> = Arc::new(ActClock::new(Some(41), Some(token.clone())));
    let outcome = run(
        &s,
        "let r = fetch()\nmark(r)\n",
        &mut ctx,
        request(clock, Some(token)),
    );
    assert!(
        matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert!(s.marks.lock().unwrap().is_empty());
    let events = s.sink.as_ref().unwrap().snapshot();
    let kinds = ahf_kinds(&events);
    let resumed = kinds
        .iter()
        .position(|k| k.0 == "resumed")
        .expect("Resumed");
    let finished = kinds
        .iter()
        .position(|k| *k == ("finished", Some(0)))
        .expect("Finished");
    assert!(resumed < finished && finished < kinds.len() - 1);
    ahf_assert_finished_at_most_once(&events);
    let f = ahf_finished(&events, 0);
    assert_eq!(
        (f[0].0, f[0].1),
        (
            tsumugi::HostCallOutcome::Success,
            tsumugi::EffectStatus::Committed
        )
    );
    assert!(ahf_may_remain(&events));
}

/// 呼ぶたびに長さの違う Str を返す同期の `g`（1 回目 3 byte、2 回目 50 byte）。
struct GrowingStr {
    descriptor: HostFunctionDescriptor,
    calls: Arc<AtomicUsize>,
}

impl HostFunction for GrowingStr {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let len = if n == 0 { 3 } else { 50 };
        Ok(Value::str_constant("g".repeat(len)))
    }
}

// AHF-AT-04 (a)（Q21=A・Q22=A）: resume の文の再評価で同期の `g` が slot を置き換えてから止まっても、
// `c` の Finished は slot を読まない（response body は型名だけ・response_bytes 0）。
//
// AHM-AT-02: `c` の結果は value unit 数を持たないので、`LengthOnly` でも `TypeOnly` の登録と同じ `{type}` になる。
#[test]
fn ahf_at_04_reevaluated_sync_call_does_not_leak_into_unconsumed_result() {
    for policy in [AuditValuePolicy::LengthOnly, AuditValuePolicy::TypeOnly] {
        ahf_reevaluated_sync_call_with(policy);
    }
}

fn ahf_reevaluated_sync_call_with(policy: AuditValuePolicy) {
    let g_calls = Arc::new(AtomicUsize::new(0));
    let starts = Arc::new(AtomicUsize::new(0));
    let mut g_desc = descriptor(2, "g", 0, false);
    g_desc.cost = HostCost {
        max_result_bytes: std::num::NonZeroU64::new(10),
        ..HostCost::default()
    };
    let mut c_desc = descriptor(1, "c", 0, true);
    c_desc.result_audit = policy;
    let registry = HostFunctionRegistry::builder()
        .register_cooperative(Arc::new(Fetch {
            descriptor: c_desc,
            starts: Arc::clone(&starts),
            mode: Mode::Pending,
        }))
        .unwrap()
        .register(Arc::new(GrowingStr {
            descriptor: g_desc,
            calls: Arc::clone(&g_calls),
        }))
        .unwrap()
        .build()
        .unwrap();
    let sink = Arc::new(ScriptedAuditSink::new([]));
    let engine = EmbeddingEngine::builder()
        .host_functions(registry)
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .unwrap();
    let s = Setup {
        engine,
        starts,
        marks: Arc::new(Mutex::new(Vec::new())),
        sink: Some(sink),
    };
    let mut ctx = EmbeddingContext::new(&s.engine);
    let clock: Arc<dyn MonotonicClock> = Arc::new(ActClock::new(Some(41), None));
    let outcome = run(&s, "let x = g() + c()\n", &mut ctx, request(clock, None));
    assert!(
        matches!(outcome, EmbeddingOutcome::BudgetExceeded { .. }),
        "{outcome:?}"
    );
    assert_eq!(g_calls.load(Ordering::SeqCst), 2);
    let events = s.sink.as_ref().unwrap().snapshot();
    ahf_assert_finished_at_most_once(&events);
    // operation_id: g（1 回目）= 0、c = 1、g（2 回目）= 2。
    let kinds = ahf_kinds(&events);
    let resumed = kinds
        .iter()
        .position(|k| k.0 == "resumed")
        .expect("Resumed");
    let c_finished = kinds
        .iter()
        .position(|k| *k == ("finished", Some(1)))
        .expect("c の Finished");
    assert!(resumed < c_finished && c_finished < kinds.len() - 1);
    let c = ahf_finished(&events, 1);
    assert_eq!(c.len(), 1);
    assert_eq!(
        (c[0].0, c[0].1, c[0].2),
        (
            tsumugi::HostCallOutcome::Success,
            tsumugi::EffectStatus::Committed,
            0
        )
    );
    assert_eq!(c[0].3, host_metadata::typed("int", None), "{policy:?}");
    let g2 = ahf_finished(&events, 2);
    assert_eq!(
        (g2[0].0, g2[0].1, g2[0].2),
        (
            tsumugi::HostCallOutcome::HostError,
            tsumugi::EffectStatus::Unknown,
            0
        )
    );
    assert!(matches!(
        g2[0].3,
        tsumugi::AuditField::Omitted {
            original_bytes: 0,
            ..
        }
    ));
    let g1 = ahf_finished(&events, 0);
    assert_eq!((g1[0].0, g1[0].2), (tsumugi::HostCallOutcome::Success, 3));
}

// AHF-AT-05: 同じ script・同じ結果で、descriptor を全部 Omit・TypeOnly・LengthOnly にした登録の値と
// budget のカウンタ（fuel を含む）が一致し、
// 監査付き（`run_audited`）と記録を残さない sink の `Engine::run` でも一致する（AHM-AT-04）。
#[test]
fn ahf_at_05_fuel_independent_of_policy_and_sink() {
    let mut results = Vec::new();
    for policy in [
        AuditValuePolicy::Omit,
        AuditValuePolicy::TypeOnly,
        AuditValuePolicy::LengthOnly,
    ] {
        for audited in [false, true] {
            let starts = Arc::new(AtomicUsize::new(0));
            let marks = Arc::new(Mutex::new(Vec::new()));
            let mut f = descriptor(1, "fetch", 0, true);
            f.result_audit = policy;
            let mut m = descriptor(2, "mark", 1, false);
            m.argument_audit = vec![policy];
            m.result_audit = policy;
            let registry = HostFunctionRegistry::builder()
                .register_cooperative(Arc::new(Fetch {
                    descriptor: f,
                    starts: Arc::clone(&starts),
                    mode: Mode::Ready(7),
                }))
                .unwrap()
                .register(Arc::new(Mark {
                    descriptor: m,
                    seen: Arc::clone(&marks),
                }))
                .unwrap()
                .build()
                .unwrap();
            let sink = Arc::new(ScriptedAuditSink::new([]));
            let engine = if audited {
                EmbeddingEngine::builder()
                    .host_functions(registry)
                    .audit_sink(sink.clone() as Arc<dyn AuditSink>)
                    .build()
                    .unwrap()
            } else {
                EmbeddingEngine::builder()
                    .host_functions(registry)
                    .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()) as Arc<dyn AuditSink>)
                    .build()
                    .unwrap()
            };
            let s = Setup {
                engine,
                starts,
                marks,
                sink: audited.then_some(sink),
            };
            let mut ctx = EmbeddingContext::new(&s.engine);
            let clock: Arc<dyn MonotonicClock> = Arc::new(TestClock::new(1_000));
            let outcome = run(
                &s,
                "let r = fetch()\nmark([r, \"abc\", [1, 2]])\nmark(r)\n",
                &mut ctx,
                request(clock, None),
            );
            assert!(matches!(outcome, EmbeddingOutcome::Completed { .. }));
            let marks = s.marks.lock().unwrap().clone();
            assert_eq!(marks, vec![7]);
            results.push((usage_of(&outcome), marks));
        }
    }
    assert!(results.windows(2).all(|w| w[0] == w[1]), "{results:?}");
}

/// 引数を `argument_audit` で宣言した cooperative `fetch`（id=1）だけの、監査付きの `Setup`。
fn ahm_setup(mode: Mode, argument_audit: Vec<AuditValuePolicy>, sync_wide: bool) -> Setup {
    let arity = u16::try_from(argument_audit.len()).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let marks = Arc::new(Mutex::new(Vec::new()));
    let mut f = descriptor(1, "fetch", arity, true);
    f.argument_audit = argument_audit.clone();
    f.result_audit = AuditValuePolicy::LengthOnly;
    let mut builder = HostFunctionRegistry::builder()
        .register_cooperative(Arc::new(Fetch {
            descriptor: f,
            starts: Arc::clone(&starts),
            mode,
        }))
        .unwrap();
    if sync_wide {
        let mut m = descriptor(2, "mark", arity, false);
        m.argument_audit = argument_audit;
        m.result_audit = AuditValuePolicy::LengthOnly;
        builder = builder
            .register(Arc::new(Mark {
                descriptor: m,
                seen: Arc::clone(&marks),
            }))
            .unwrap();
    }
    let sink = Arc::new(ScriptedAuditSink::new([]));
    let engine = EmbeddingEngine::builder()
        .host_functions(builder.build().unwrap())
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .unwrap();
    Setup {
        engine,
        starts,
        marks,
        sink: Some(sink),
    }
}

/// 呼び出しごとの（request の `arguments`、response の `body`）。
fn ahm_values(envelopes: &[AuditEnvelope]) -> Vec<(tsumugi::AuditField, tsumugi::AuditField)> {
    let mut arguments = Vec::new();
    let mut bodies = Vec::new();
    for e in envelopes {
        match &e.event {
            AuditEvent::HostCallStarted { request, .. } => {
                arguments.push(request.fields["arguments"].clone());
            }
            AuditEvent::HostCallFinished { response, .. } => {
                bodies.push(response.fields["body"].clone());
            }
            _ => {}
        }
    }
    assert_eq!(arguments.len(), bodies.len());
    arguments.into_iter().zip(bodies).collect()
}

// AHM-AT-01: cooperative の `Ready` と `Pending`（resume の後の通常の消費）も、引数と結果を descriptor どおりに畳む。
#[test]
fn ahm_at_01_cooperative_follows_descriptor_metadata() {
    use host_metadata::{omitted, sequence, typed};
    let policies = vec![
        AuditValuePolicy::Omit,
        AuditValuePolicy::TypeOnly,
        AuditValuePolicy::LengthOnly,
    ];
    for mode in [Mode::Ready(41), Mode::Pending] {
        let s = ahm_setup(mode, policies.clone(), false);
        let mut ctx = EmbeddingContext::new(&s.engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(ActClock::new(Some(41), None));
        let text = "let r = fetch(\"aa\", 7, [1, \"bcd\", [2]])\n";
        let outcome = run(&s, text, &mut ctx, request(clock, None));
        assert!(matches!(outcome, EmbeddingOutcome::Completed { .. }));
        assert_eq!(
            ahm_values(&s.sink.as_ref().unwrap().snapshot()),
            vec![(
                sequence(vec![omitted(), typed("int", None), typed("list", Some(8))]),
                typed("int", Some(1))
            )]
        );
    }
}

// AHM-AT-03（Q30=A）: execution ごとの要素の総数の上限を超えた後は、grant 済みの同期・cooperative の `Ready`・
// トップレベルの `Pending`（resume の後の通常の消費）のどれも、引数と結果の両方が `Omitted`。同じ context の
// 次の実行では要素の列に戻る。
#[test]
fn ahm_at_03_calls_over_the_execution_limit_are_fixed_shape() {
    use host_metadata::{omitted, sequence, typed};
    let args = vec!["1"; 256].join(", ");
    let text: &'static str = format!(
        "let i = 0\nwhile i < 16\n  mark({args})\n  i = i + 1\nend\nlet r = fetch({args})\n"
    )
    .leak();
    let element = typed("int", Some(1));
    let listed = sequence(vec![element.clone(); 256]);
    for mode in [Mode::Ready(41), Mode::Pending] {
        let s = ahm_setup(mode, vec![AuditValuePolicy::LengthOnly; 256], true);
        let mut ctx = EmbeddingContext::new(&s.engine);
        for round in 1..=2 {
            let clock: Arc<dyn MonotonicClock> = Arc::new(ActClock::new(Some(41), None));
            let outcome = run(&s, text, &mut ctx, request(clock, None));
            assert!(
                matches!(outcome, EmbeddingOutcome::Completed { .. }),
                "{outcome:?}"
            );
            let values = ahm_values(&s.sink.as_ref().unwrap().snapshot());
            assert_eq!(values.len(), 17 * round);
            let values = &values[17 * (round - 1)..];
            for (i, (arguments, body)) in values.iter().enumerate() {
                if i < 15 {
                    assert_eq!(arguments, &listed, "{round} 回目の実行の {i}");
                    assert_eq!(body, &typed("null", Some(1)));
                } else {
                    // 15 は同期の `mark`、16 は cooperative の `fetch`。
                    assert_eq!((arguments, body), (&omitted(), &omitted()), "{i}");
                }
            }
        }
    }
}
