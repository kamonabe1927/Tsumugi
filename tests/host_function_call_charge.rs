//! fix-host-function-call-charge（`docs/execution-control.md` の同名の実装スライス小節）:
//! 登録 host function（同期・cooperative）の呼び出しを host call として回数・request / response の byte と
//! `HostCost` の fuel で課金し、引数・結果の value unit 数を課金つきの走査で求める。
//!
//! 受入基準 HFC-AT-01〜05。登録 host function は VM で build できないので tree だけで確かめる。
//! evaluator に残した value unit 数の確認は `src/embedding.rs` の `hfc_tests`（HFC-AT-04）。

use std::cell::RefCell;
use std::num::{NonZeroU64, NonZeroU128};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use tsumugi::budget::BudgetResource;
use tsumugi::{
    AuditEvent, AuditSink, AuditValuePolicy, BudgetConfig, BudgetUsage, CancellationToken,
    CapabilityCallContext, CapabilitySet, CompileOptions, CooperativeHostFunction,
    EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, ExecutionId, FakeClock,
    HostArity, HostCallCompleter, HostCallError, HostCallPoll, HostCallTicket, HostCost,
    HostFunction, HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry, InMemoryAuditSink,
    LinkRequest, MonotonicClock, MonotonicInstant, ScriptedAuditSink, Source, SourceId,
    TerminalOutcome, Value, new_ticket,
};

thread_local! {
    static COMPLETERS: RefCell<Vec<HostCallCompleter<Value>>> = const { RefCell::new(Vec::new()) };
}

fn host_id(n: u128) -> HostFunctionId {
    HostFunctionId::new(NonZeroU128::new(n).unwrap())
}

fn descriptor(id: u128, name: &str, cost: HostCost) -> HostFunctionDescriptor {
    HostFunctionDescriptor {
        id: host_id(id),
        name: name.to_string(),
        arity: HostArity::Exact(1),
        cost,
        argument_audit: Vec::new(),
        result_audit: AuditValuePolicy::Omit,
        may_block: false,
    }
}

/// 呼ばれた回数を数え、`ret` の Str を返す同期の host function。
struct SyncFn {
    descriptor: HostFunctionDescriptor,
    calls: Arc<AtomicUsize>,
    ret: String,
}

impl HostFunction for SyncFn {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Value::str_constant(self.ret.clone()))
    }
}

/// `start` の回数を数える cooperative の host function。`pending` なら ticket で `Pending` を返し、
/// clock の `now()` が `ret` で complete する。そうでなければ `Ready(Ok(ret))`。
struct CoopFn {
    descriptor: HostFunctionDescriptor,
    starts: Arc<AtomicUsize>,
    ret: String,
    pending: bool,
}

impl CooperativeHostFunction for CoopFn {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn start(
        &self,
        _context: &mut CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        let n = self.starts.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        if self.pending {
            let (ticket, completer): (HostCallTicket<Value>, HostCallCompleter<Value>) =
                new_ticket::<Value>(n);
            COMPLETERS.with(|c| c.borrow_mut().push(completer));
            HostCallPoll::Pending(ticket)
        } else {
            HostCallPoll::Ready(Ok(Value::str_constant(self.ret.clone())))
        }
    }
}

/// `now()` のたびに 1 ns 進み、stash された completer を `ret` で complete する clock。
struct CompletingClock {
    clock_id: u64,
    now_ns: AtomicU64,
    ret: String,
    calls: AtomicUsize,
    trip: Option<(usize, Option<CancellationToken>)>,
}

impl MonotonicClock for CompletingClock {
    fn clock_id(&self) -> u64 {
        self.clock_id
    }

    fn now(&self) -> MonotonicInstant {
        if let Some(completer) = COMPLETERS.with(|c| c.borrow_mut().pop()) {
            completer.complete(Ok(Value::str_constant(self.ret.clone())));
        }
        let calls = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((at, token)) = &self.trip
            && calls > *at
        {
            match token {
                Some(token) => {
                    let _ = token.cancel();
                }
                // deadline（BudgetConfig::standard の now + 30 s）を過ぎた時刻。
                None => return self.instant_at(60_000_000_000),
            }
        }
        let prev = self.now_ns.fetch_add(1, Ordering::Relaxed);
        self.instant_at(prev)
    }
}

/// テストの組み立て。
#[derive(Clone)]
struct Spec {
    /// 同期 `h`（id 1）と cooperative `c`（id 2）の結果の Str。
    ret: String,
    /// `h` と `c` と未 grant の `d`・`cd` の cost。
    cost: HostCost,
    /// `c` が `Pending` を返すか。
    pending: bool,
    /// 監査の経路: `None` は `Engine::run`、`Some(None)` は `run_audited`、`Some(Some(n))` は小さい slice 付き。
    audited: Option<Option<u64>>,
    /// clock の `now()` が `at` 回を超えたら、`cancel` なら token を cancel し、そうでなければ deadline を
    /// 過ぎた時刻を返す（走査の途中で cancel・deadline を来させる）。
    trip: Option<Trip>,
}

#[derive(Clone, Copy)]
struct Trip {
    at: usize,
    cancel: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            ret: "xyz".to_string(),
            cost: HostCost::default(),
            pending: false,
            audited: Some(None),
            trip: None,
        }
    }
}

struct Run {
    outcome: EmbeddingOutcome,
    /// 同期 `h`・`d` の callback の回数。
    sync_calls: usize,
    /// cooperative `c`・`cd` の `start` の回数。
    coop_starts: usize,
    /// `run_audited` の経路の Terminal の outcome。
    terminal: Option<TerminalOutcome>,
    /// `run_audited` の経路の ExecutionStarted の fuel_accounting_revision と budget の版。
    started_revisions: Option<(u32, u32)>,
    /// clock の `now()` の回数。
    clock_calls: usize,
}

impl Run {
    fn usage(&self) -> BudgetUsage {
        match &self.outcome {
            EmbeddingOutcome::Completed { usage }
            | EmbeddingOutcome::Cancelled { usage }
            | EmbeddingOutcome::DeadlineExceeded { usage }
            | EmbeddingOutcome::BudgetExceeded { usage, .. }
            | EmbeddingOutcome::RuntimeError { usage, .. } => *usage,
            other => panic!("usage を持つ outcome を期待したが {other:?}"),
        }
    }

    fn fuel(&self) -> u64 {
        self.usage().committed.fuel
    }

    fn completed(&self) -> bool {
        matches!(self.outcome, EmbeddingOutcome::Completed { .. })
    }

    fn budget_exceeded(&self, resource: BudgetResource) -> bool {
        matches!(self.outcome, EmbeddingOutcome::BudgetExceeded { .. })
            && self.terminal == Some(TerminalOutcome::BudgetExceeded(resource))
    }
}

fn run_with(spec: &Spec, text: &str, tweak: impl FnOnce(&mut BudgetConfig)) -> Run {
    let sync_calls = Arc::new(AtomicUsize::new(0));
    let coop_starts = Arc::new(AtomicUsize::new(0));
    let sync = |id, name: &str| {
        Arc::new(SyncFn {
            descriptor: descriptor(id, name, spec.cost),
            calls: Arc::clone(&sync_calls),
            ret: spec.ret.clone(),
        })
    };
    let coop = |id, name: &str| {
        Arc::new(CoopFn {
            descriptor: descriptor(id, name, spec.cost),
            starts: Arc::clone(&coop_starts),
            ret: spec.ret.clone(),
            pending: spec.pending,
        })
    };
    let registry = HostFunctionRegistry::builder()
        .register(sync(1, "h"))
        .unwrap()
        .register_cooperative(coop(2, "c"))
        .unwrap()
        .register(sync(3, "d"))
        .unwrap()
        .register_cooperative(coop(4, "cd"))
        .unwrap()
        .build()
        .unwrap();
    let mut builder = EmbeddingEngine::builder().host_functions(registry);
    let mut sink = None;
    match spec.audited {
        None => {
            builder =
                builder.audit_sink(Arc::new(ScriptedAuditSink::new([])) as Arc<dyn AuditSink>);
        }
        Some(slice_fuel) => {
            let s = Arc::new(InMemoryAuditSink::new());
            builder = builder.audit_sink(s.clone() as Arc<dyn AuditSink>);
            if let Some(fuel) = slice_fuel {
                builder = builder.audit_slice_fuel(fuel);
            }
            sink = Some(s);
        }
    }
    let engine = builder.build().unwrap();
    let script = engine
        .compile(
            Source::new(SourceId::new("m").unwrap(), text),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let link_clock = FakeClock::new();
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(1).unwrap()),
                CapabilitySet::empty(),
                BudgetConfig::standard(&link_clock).unwrap(),
            ),
        )
        .expect("link");
    let token = spec
        .trip
        .filter(|t| t.cancel)
        .map(|_| CancellationToken::new());
    let completing = Arc::new(CompletingClock {
        clock_id: FakeClock::new().clock_id(),
        now_ns: AtomicU64::new(0),
        ret: spec.ret.clone(),
        calls: AtomicUsize::new(0),
        trip: spec.trip.map(|t| (t.at, token.clone())),
    });
    let clock: Arc<dyn MonotonicClock> = completing.clone();
    let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
    tweak(&mut budget);
    // `h`・`c` だけを grant する（`d`・`cd` は未 grant）。
    let caps = CapabilitySet::builder()
        .grant_host_function(host_id(1))
        .unwrap()
        .grant_host_function(host_id(2))
        .unwrap()
        .build();
    let request = EmbeddingRequest::new(budget, clock)
        .unwrap()
        .with_execution_id(ExecutionId::new(NonZeroU128::new(7).unwrap()))
        .with_capabilities(caps);
    let request = match token {
        Some(token) => request.cancellation(token),
        None => request,
    };
    let mut ctx = EmbeddingContext::new(&engine);
    let outcome = if spec.audited.is_some() {
        engine
            .run_audited(&linked, &mut ctx, request)
            .outcome()
            .cloned()
            .expect("監査は成立する")
    } else {
        engine.run(&linked, &mut ctx, request)
    };
    let mut terminal = None;
    let mut started_revisions = None;
    if let Some(sink) = sink {
        for envelope in sink.snapshot() {
            match envelope.event {
                AuditEvent::Terminal { outcome, .. } => terminal = Some(outcome),
                AuditEvent::ExecutionStarted {
                    fuel_accounting_revision,
                    budget,
                    ..
                } => {
                    started_revisions =
                        Some((fuel_accounting_revision, budget.fuel_accounting_revision));
                }
                _ => {}
            }
        }
    }
    Run {
        outcome,
        sync_calls: sync_calls.load(Ordering::SeqCst),
        coop_starts: coop_starts.load(Ordering::SeqCst),
        terminal,
        started_revisions,
        clock_calls: completing.calls.load(Ordering::SeqCst),
    }
}

fn run(spec: &Spec, text: &str) -> Run {
    run_with(spec, text, |_| {})
}

/// 未 grant・arity の誤りの呼び出しを catch する文。
fn caught(call: &str) -> String {
    format!("try\n  let x = {call}\ncatch e\n  let y = 0\nend\n")
}

// --- HFC-AT-01 ---------------------------------------------------------------

/// HFC-AT-01: grant した呼び出し・未 grant の呼び出し・arity の誤りの呼び出しが、同期と cooperative の
/// それぞれで 1 回ごとに `host_calls` を 1 増やす。
#[test]
fn hfc_at_01_every_call_counts_one_host_call() {
    for (granted, denied) in [("h", "d"), ("c", "cd")] {
        let spec = Spec::default();
        for (label, text, callbacks) in [
            ("grant", format!("let x = {granted}(1)\n"), 1),
            ("未 grant", caught(&format!("{denied}(1)")), 0),
            ("arity", caught(&format!("{granted}(1, 2)")), 0),
        ] {
            let r = run(&spec, &text);
            assert!(r.completed(), "{granted} {label}: {:?}", r.outcome);
            assert_eq!(r.usage().committed.host_calls, 1, "{granted} {label}");
            assert_eq!(
                r.sync_calls + r.coop_starts,
                callbacks,
                "{granted} {label}: callback / start の回数"
            );
        }
    }
}

/// HFC-AT-01: 未 grant の呼び出しを `try` / `catch` で囲んでトップレベルと関数本体の中で回す script は、
/// `max_host_calls` が N のとき N 回目まで catch でき、N+1 回目で catch 不能の `BudgetExceeded(HostCalls)`
/// で止まる。grant した呼び出しでも、上限に達した後の呼び出しで callback / `start` は呼ばれない。
#[test]
fn hfc_at_01_max_host_calls_stops_caught_denied_loop() {
    const N: u64 = 5;
    for callee in ["d", "cd", "h", "c"] {
        let text = format!(
            "fn f()\n  try\n    let x = {callee}(1)\n  catch e\n    let y = 0\n  end\nend\n\
             let i = 0\nwhile i < 10\n  try\n    let x = {callee}(1)\n  catch e\n    let z = 0\n  end\n  f()\n  i = i + 1\nend\n"
        );
        let r = run_with(&Spec::default(), &text, |b| b.max_host_calls = N);
        assert!(
            r.budget_exceeded(BudgetResource::HostCalls),
            "{callee}: {:?} {:?}",
            r.outcome,
            r.terminal
        );
        assert_eq!(r.usage().committed.host_calls, N, "{callee}");
        let expected_callbacks = if callee.starts_with('d') || callee == "cd" {
            0
        } else {
            N as usize
        };
        assert_eq!(
            r.sync_calls + r.coop_starts,
            expected_callbacks,
            "{callee}: 上限の後の呼び出しで callback / start は呼ばれない"
        );
    }
}

// --- HFC-AT-02 ---------------------------------------------------------------

/// HFC-AT-02: 引数・結果の Str の UTF-8 byte 長の合計（Dict の key を含む）だけ、request / response /
/// call の byte が増える。Int だけの List は 0、未 grant は response 0。
#[test]
fn hfc_at_02_request_and_response_bytes_follow_str_payload() {
    for callee in ["h", "c"] {
        let r = run(
            &Spec::default(),
            &format!("let x = {callee}([\"héllo\", {{\"ab\": \"c\"}}, 1])\n"),
        );
        assert!(r.completed(), "{callee}: {:?}", r.outcome);
        let c = r.usage().committed;
        // "héllo" 6 + "ab" 2 + "c" 1 = 9、結果 "xyz" 3。
        assert_eq!(
            (
                c.host_request_bytes,
                c.host_response_bytes,
                c.host_call_bytes
            ),
            (9, 3, 12),
            "{callee}"
        );
        let r = run(&Spec::default(), &format!("let x = {callee}([1, 2, 3])\n"));
        let c = r.usage().committed;
        assert_eq!((c.host_request_bytes, c.host_response_bytes), (0, 3));
    }
    for denied in ["d", "cd"] {
        let r = run(&Spec::default(), &caught(&format!("{denied}(\"ab\")")));
        assert!(r.completed(), "{denied}: {:?}", r.outcome);
        let c = r.usage().committed;
        assert_eq!(
            (
                c.host_request_bytes,
                c.host_response_bytes,
                c.host_call_bytes
            ),
            (2, 0, 2),
            "{denied}"
        );
    }
}

/// HFC-AT-02: `max_host_request_bytes` を超える引数の呼び出しは callback 0 回で止まる。
#[test]
fn hfc_at_02_request_bytes_limit_stops_before_callback() {
    for callee in ["h", "c"] {
        let r = run_with(
            &Spec::default(),
            &format!("let x = {callee}(\"abcd\")\n"),
            |b| b.max_host_request_bytes = 3,
        );
        assert!(
            r.budget_exceeded(BudgetResource::HostRequestBytes),
            "{callee}: {:?} {:?}",
            r.outcome,
            r.terminal
        );
        assert_eq!(r.sync_calls + r.coop_starts, 0, "{callee}");
    }
}

/// HFC-AT-02: 結果の byte が descriptor の `max_result_bytes` または execution の残量を超える呼び出しは
/// callback 1 回のあと `BudgetExceeded(HostResponseBytes)` で止まり、値は script に渡らない（response の
/// byte は commit されない）。同値の上限でも同じ resource で止まる。
#[test]
fn hfc_at_02_response_limit_stops_after_one_callback() {
    let limited = HostCost {
        max_result_bytes: NonZeroU64::new(2),
        ..HostCost::default()
    };
    let cases: [(&str, HostCost, u64); 4] = [
        ("descriptor", limited, u64::MAX),
        ("execution", HostCost::default(), 2),
        ("同値", limited, 2),
        (
            "descriptor が大きい",
            HostCost {
                max_result_bytes: NonZeroU64::new(100),
                ..HostCost::default()
            },
            2,
        ),
    ];
    for callee in ["h", "c"] {
        for (label, cost, exec_limit) in cases {
            let spec = Spec {
                cost,
                ..Spec::default()
            };
            let r = run_with(
                &spec,
                &format!("let x = {callee}(1)\nlet after = h(2)\n"),
                |b| {
                    if exec_limit != u64::MAX {
                        b.max_host_response_bytes = exec_limit;
                    }
                },
            );
            assert!(
                r.budget_exceeded(BudgetResource::HostResponseBytes),
                "{callee} {label}: {:?} {:?}",
                r.outcome,
                r.terminal
            );
            assert_eq!(r.sync_calls + r.coop_starts, 1, "{callee} {label}");
            assert_eq!(
                r.usage().committed.host_response_bytes,
                0,
                "{callee} {label}"
            );
        }
        // 上限ちょうどは通る。
        let spec = Spec {
            cost: HostCost {
                max_result_bytes: NonZeroU64::new(3),
                ..HostCost::default()
            },
            ..Spec::default()
        };
        let r = run_with(&spec, &format!("let x = {callee}(1)\n"), |b| {
            b.max_host_response_bytes = 3
        });
        assert!(r.completed(), "{callee} ちょうど: {:?}", r.outcome);
    }
}

/// HFC-AT-02: cooperative の `Pending` → resume は response の byte を 1 回だけ払い、`host_calls` を 1 回だけ数える。
#[test]
fn hfc_at_02_pending_resume_charges_once() {
    for audited in [None, Some(None), Some(Some(16))] {
        let spec = Spec {
            pending: true,
            audited,
            ..Spec::default()
        };
        let r = run(&spec, "let x = c(\"ab\")\n");
        assert!(r.completed(), "{audited:?}: {:?}", r.outcome);
        assert_eq!(r.coop_starts, 1, "{audited:?}");
        let c = r.usage().committed;
        assert_eq!(
            (c.host_calls, c.host_request_bytes, c.host_response_bytes),
            (1, 2, 3),
            "{audited:?}"
        );
    }
}

// --- HFC-AT-03 ---------------------------------------------------------------

/// HFC-AT-03: `HostCost` の fuel は grant した呼び出しで `base + per_arg × 引数の数 + per_unit × value unit の
/// 合計` だけ増え、未 grant と arity の誤りの呼び出しでは増えない。total fuel を超える cost は callback 0 回で
/// `BudgetExceeded(Fuel)` になる。
#[test]
fn hfc_at_03_host_cost_fuel() {
    let cost = HostCost {
        base_fuel: 100,
        per_argument_fuel: 10,
        per_value_unit_fuel: 3,
        max_result_bytes: None,
    };
    let costly = Spec {
        cost,
        ..Spec::default()
    };
    for (granted, denied) in [("h", "d"), ("c", "cd")] {
        // List[1, 2, 3] = 4 unit、引数 1 個。
        let text = format!("let x = {granted}([1, 2, 3])\n");
        let base = run(&Spec::default(), &text);
        let with_cost = run(&costly, &text);
        assert!(base.completed() && with_cost.completed());
        assert_eq!(
            with_cost.fuel() - base.fuel(),
            100 + 10 + 3 * 4,
            "{granted}"
        );
        for text in [
            caught(&format!("{denied}([1, 2, 3])")),
            caught(&format!("{granted}([1, 2, 3], 1)")),
        ] {
            let base = run(&Spec::default(), &text);
            let with_cost = run(&costly, &text);
            assert_eq!(with_cost.fuel(), base.fuel(), "{text}");
        }
        let huge = Spec {
            cost: HostCost {
                base_fuel: 1_000_000_000,
                ..HostCost::default()
            },
            ..Spec::default()
        };
        let r = run(&huge, &format!("let x = {granted}(1)\n"));
        assert!(
            r.budget_exceeded(BudgetResource::Fuel),
            "{granted}: {:?} {:?}",
            r.outcome,
            r.terminal
        );
        assert_eq!(r.sync_calls + r.coop_starts, 0, "{granted}");
        // checked の overflow も BudgetExceeded(Fuel)。
        let overflow = Spec {
            cost: HostCost {
                base_fuel: u64::MAX,
                per_argument_fuel: u64::MAX,
                ..HostCost::default()
            },
            ..Spec::default()
        };
        let r = run(&overflow, &format!("let x = {granted}(1)\n"));
        assert!(
            r.budget_exceeded(BudgetResource::Fuel),
            "{granted} overflow"
        );
        assert_eq!(r.sync_calls + r.coop_starts, 0, "{granted} overflow");
    }
}

// --- HFC-AT-04 ---------------------------------------------------------------

fn int_list(n: usize) -> String {
    let items: Vec<String> = (0..n).map(|i| i.to_string()).collect();
    format!("[{}]", items.join(", "))
}

/// HFC-AT-04: 引数の走査は 1 / node の fuel を払う（要素 n 個の List の引数で fuel が n に比例して増える）。
/// 同じ長さの source で、List の変数 `xs` を渡す呼び出しと Int のリテラル `11` を渡す呼び出しを比べる
/// （source と AST の課金をそろえ、差を走査の node 数 `(1 + n) − 1 = n` だけにする）。
#[test]
fn hfc_at_04_argument_scan_fuel_is_linear_in_nodes() {
    for callee in ["h", "c"] {
        for n in [10usize, 20, 300] {
            let prefix = format!("let xs = {}\n", int_list(n));
            let list = run(&Spec::default(), &format!("{prefix}let r = {callee}(xs)\n"));
            let int = run(&Spec::default(), &format!("{prefix}let r = {callee}(11)\n"));
            assert!(list.completed() && int.completed());
            assert_eq!(list.fuel() - int.fuel(), n as u64, "{callee} n={n}");
        }
    }
}

/// HFC-AT-04: 引数の走査の途中（256 node を過ぎてから）で fuel が尽きると、callback / `start` の前に
/// `BudgetExceeded(Fuel)` で止まり、host-call 回数も数えない（回数は走査の後に払う）。
#[test]
fn hfc_at_04_scan_fuel_exhaustion_stops_before_callback() {
    for callee in ["h", "c"] {
        let prefix = format!("let xs = {}\n", int_list(600));
        let before = run(&Spec::default(), &prefix).fuel();
        // 走査の途中（約 300 node 目）で fuel が尽きる上限。
        let r = run_with(
            &Spec::default(),
            &format!("{prefix}let r = {callee}(xs)\n"),
            |b| b.total_fuel = before + 300,
        );
        assert!(
            r.budget_exceeded(BudgetResource::Fuel),
            "{callee}: {:?} {:?}",
            r.outcome,
            r.terminal
        );
        assert_eq!(r.sync_calls + r.coop_starts, 0, "{callee}");
        assert_eq!(r.usage().committed.host_calls, 0, "{callee}");
    }
}

/// HFC-AT-04: 引数の走査の途中（256 node を過ぎてから）で deadline・cancel が来ると、callback / `start` の
/// 前に `DeadlineExceeded`・`Cancelled` で止まる。走査は node ごとに fuel を払う前に cancel・deadline を
/// 確かめる（clock の `now()` を呼ぶ）ので、引数を作るだけの実行の `now()` の回数 + 300 回目で来させると、
/// 601 node の走査の途中に当たる。止まった時点の fuel が引数を作るだけの実行より 256 以上多いことで、
/// 256 node の chunk を過ぎてから止まったことを確かめる。
#[test]
fn hfc_at_04_scan_cancel_and_deadline_stop_before_callback() {
    for callee in ["h", "c"] {
        let prefix = format!("let xs = {}\n", int_list(600));
        let base = run(&Spec::default(), &prefix);
        assert!(base.completed());
        for cancel in [false, true] {
            let spec = Spec {
                trip: Some(Trip {
                    at: base.clock_calls + 300,
                    cancel,
                }),
                ..Spec::default()
            };
            let r = run(&spec, &format!("{prefix}let r = {callee}(xs)\n"));
            let stopped = if cancel {
                matches!(r.outcome, EmbeddingOutcome::Cancelled { .. })
            } else {
                matches!(r.outcome, EmbeddingOutcome::DeadlineExceeded { .. })
            };
            assert!(stopped, "{callee} cancel={cancel}: {:?}", r.outcome);
            assert_eq!(
                r.sync_calls + r.coop_starts,
                0,
                "{callee} cancel={cancel}: callback / start は 0 回"
            );
            assert_eq!(
                r.usage().committed.host_calls,
                0,
                "{callee} cancel={cancel}"
            );
            let scanned = r.fuel() - base.fuel();
            assert!(
                (256..601).contains(&scanned),
                "{callee} cancel={cancel}: 走査の途中（256 node を過ぎてから）で止まる: {scanned}"
            );
        }
    }
}

/// HFC-AT-04: 3 経路（`Engine::run`・`run_audited`・`run_audited` + 小さい slice）で同じ script の committed
/// fuel と host の値（`host_calls`・`host_request_bytes`・`host_response_bytes`）が一致する。
#[test]
fn hfc_at_04_paths_agree_on_fuel_and_host_usage() {
    let text = "let a = h([\"ab\", {\"k\": \"v\"}])\nlet b = c(\"xyz\")\n\
                try\n  let x = d(\"q\")\ncatch e\n  let y = 0\nend\nlet z = h(1)\n";
    for pending in [false, true] {
        let mut seen = None;
        for audited in [None, Some(None), Some(Some(16))] {
            let spec = Spec {
                audited,
                pending,
                ..Spec::default()
            };
            let r = run(&spec, text);
            assert!(r.completed(), "{audited:?}: {:?}", r.outcome);
            let c = r.usage().committed;
            let observed = (
                c.fuel,
                c.host_calls,
                c.host_request_bytes,
                c.host_response_bytes,
            );
            assert_eq!(observed.1, 4);
            match seen {
                None => seen = Some(observed),
                Some(first) => assert_eq!(observed, first, "pending={pending} {audited:?}"),
            }
        }
    }
}

// --- HFC-AT-05 ---------------------------------------------------------------

/// HFC-AT-05: `BudgetConfig::standard` の `fuel_accounting_revision` は 8 で、7 は execution 作成前に
/// `UnsupportedFuelAccountingRevision(7)` で拒否され、登録 host function を呼ぶ execution の
/// `ExecutionStarted` と `BudgetConfig` の版が 8 である。
#[test]
fn hfc_at_05_revision_8() {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let standard = BudgetConfig::standard(clock.as_ref()).unwrap();
    assert_eq!(standard.fuel_accounting_revision, 8);
    assert_eq!(tsumugi::budget::FUEL_ACCOUNTING_REVISION, 8);
    let mut old = standard;
    old.fuel_accounting_revision = 7;
    assert_eq!(
        EmbeddingRequest::new(old, Arc::clone(&clock)).unwrap_err(),
        tsumugi::BudgetConfigError::UnsupportedFuelAccountingRevision(7)
    );
    let r = run(&Spec::default(), "let x = h(1)\n");
    assert!(r.completed());
    assert_eq!(r.started_revisions, Some((8, 8)));
}

/// HFC-AT-05: 既定 `total_fuel` で、登録 host function を使わない代表 script 集合（F2c-AT-04 の workload）の
/// 消費 fuel を測る（`cargo test --test host_function_call_charge -- --nocapture` で表示。両 engine での成功は
/// `tests/integration.rs` の `f2c_at_04_representative_scripts_succeed_with_default_fuel` が確かめる）。
#[test]
fn hfc_at_05_representative_scripts_fuel() {
    let workloads = [
        "fn fib(n)\n  if n < 2\n    return n\n  end\n  return fib(n - 1) + fib(n - 2)\nend\nlet result = fib(20)\n",
        "let d = {}\nfor i in range(0, 500)\n  d[to_str(i)] = i * 2\nend\nlet total = 0\nfor k in d\n  total = total + d[k]\nend\n",
        "let result = \"\"\nfor i in range(0, 300)\n  result = f\"{result}{i},\"\nend\n",
        "let sum = 0\nfor i in range(0, 5000)\n  sum = sum + i\nend\n",
        "let sum = 0\nlet i = 0\nwhile i < 5000\n  sum = sum + i\n  i = i + 1\nend\n",
        "let nums = range(0, 200)\nlet doubled = map(nums, fn(x) return x * 2 end)\nlet evens = filter(doubled, fn(x) return x % 4 == 0 end)\n",
        "let total = 0\nfor i in range(0, 200)\n  let f = fn(x) return x + i end\n  total = total + f(1)\nend\n",
    ];
    let clock = FakeClock::new();
    let total_fuel = BudgetConfig::standard(&clock).unwrap().total_fuel;
    assert_eq!(total_fuel, 20_000_000);
    for (index, source) in workloads.iter().enumerate() {
        let r = run(&Spec::default(), source);
        assert!(r.completed(), "workload {index}: {:?}", r.outcome);
        assert_eq!(r.usage().committed.host_calls, 0);
        println!("workload {index}: fuel {}", r.fuel());
    }
}
