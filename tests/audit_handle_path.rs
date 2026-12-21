//! scheduler の `Engine`・`ExecutionHandle` の経路の監査（audit-handle-path-sink、HPS-AT-01〜05）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §8・§10・§10.1・§10.2。journal・監査の予算・deadline を
//! 見る case は公開 API から届かないので、`src/engine.rs` の `#[cfg(test)]` にある。

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::num::{NonZeroU64, NonZeroU128, NonZeroUsize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tsumugi::{
    AdapterError, AuditEnvelope, AuditEvent, AuditFailure, AuditSink, AuditSubmit,
    AuditValuePolicy, AuditWaker, AuditYieldReason, BudgetConfig, BudgetUsage,
    CapabilityCallContext, CapabilitySet, CompileOptions, CooperativeHostFunction, EffectStatus,
    EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, Engine, EngineLimits,
    ExecutionContext, ExecutionHandle, ExecutionOutcome, ExecutionRequest, ExecutionWaker,
    FakeClock, FilesystemCapability, FilesystemRoot, FsOperation, HandleError, HostArity,
    HostCallCompleter, HostCallError, HostCallOutcome, HostCallPoll, HostCost, HostFunction,
    HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry, LinkRequest, MonotonicClock,
    MountName, OsDirectoryHandle, Output, PollResult, PollSlice, ProcessExit, Source, SourceId,
    StartError, SymlinkPolicy, TerminalOutcome, Value, Wake, YieldReason, new_ticket,
};

#[path = "support/counting_resolver.rs"]
mod counting_resolver;
#[path = "support/handle_audit_sink.rs"]
mod handle_audit_sink;

use counting_resolver::CountingResolver;
use handle_audit_sink::{
    HandleSink, Reply, assert_stream, backpressure_yields, execution_id, outcome_of,
};

// -----------------------------------------------------------------------------
// ヘルパ
// -----------------------------------------------------------------------------

const LOOP: &str = "let i = 0\nwhile i < 30\n  i = i + 1\nend\n";

fn request() -> ExecutionRequest {
    ExecutionRequest::new().with_execution_id(execution_id(7))
}

fn limits(active: usize, queued: usize) -> EngineLimits {
    EngineLimits {
        max_active_executions: NonZeroUsize::new(active).unwrap(),
        max_queued_executions: queued,
        default_slice_fuel: NonZeroU64::new(10_000).unwrap(),
    }
}

fn audited(sink: &Arc<HandleSink>) -> Engine {
    Engine::with_audit_sink(
        EngineLimits::default(),
        Arc::clone(sink) as Arc<dyn AuditSink>,
    )
}

fn small() -> PollSlice {
    PollSlice { max_fuel: 16 }
}

fn is_backpressure(result: &PollResult) -> bool {
    matches!(
        result,
        PollResult::Yielded {
            reason: YieldReason::AuditBackpressure,
            ..
        }
    )
}

fn is_host_pending(result: &PollResult) -> bool {
    matches!(
        result,
        PollResult::Yielded {
            reason: YieldReason::HostCallPending { .. },
            ..
        }
    )
}

fn terminal(result: PollResult) -> ExecutionOutcome {
    match result {
        PollResult::Terminal { outcome, .. } => outcome,
        other => panic!("terminal を期待: {other:?}"),
    }
}

fn poll_to_terminal(handle: &mut ExecutionHandle<'_, '_, '_>) -> ExecutionOutcome {
    for _ in 0..100_000 {
        if let PollResult::Terminal { outcome, .. } = handle.poll(small()).expect("poll") {
            return outcome;
        }
    }
    panic!("terminal に達しない");
}

/// ack を 1 件ずつ返しながら terminal まで回す。
fn ack_to_terminal(
    handle: &mut ExecutionHandle<'_, '_, '_>,
    sink: &HandleSink,
) -> ExecutionOutcome {
    for _ in 0..100_000 {
        if let PollResult::Terminal { outcome, .. } = handle.poll(small()).expect("poll") {
            return outcome;
        }
        sink.ack();
    }
    panic!("terminal に達しない");
}

fn run(engine: &Engine, context: &mut ExecutionContext, text: &str) -> ExecutionOutcome {
    let script = engine.compile(text).expect("compile");
    let mut handle = engine
        .create_execution(&script, context, request())
        .expect("create");
    poll_to_terminal(&mut handle)
}

/// `name` が context に定義されているか（sink の無い Engine で読む）。
fn defined(context: &mut ExecutionContext, name: &str) -> bool {
    let engine = Engine::new();
    let script = engine.compile(&format!("let probe = {name}\n")).unwrap();
    engine.execute(&script, context).is_ok()
}

fn is_audit_failure(outcome: &ExecutionOutcome, expected: AuditFailure) -> bool {
    matches!(outcome, ExecutionOutcome::AuditFailure { error } if *error == expected)
}

// --- host function ---

thread_local! {
    static COMPLETERS: RefCell<Vec<HostCallCompleter<Value>>> = const { RefCell::new(Vec::new()) };
}

/// stash した host call を 1 つ完了させる。
fn complete_host_call() -> bool {
    match COMPLETERS.with(|c| c.borrow_mut().pop()) {
        Some(completer) => {
            completer.complete(Ok(Value::Int(42)));
            true
        }
        None => false,
    }
}

fn host_id(id: u128) -> HostFunctionId {
    HostFunctionId::new(NonZeroU128::new(id).unwrap())
}

fn descriptor(id: u128, name: &str) -> HostFunctionDescriptor {
    HostFunctionDescriptor {
        id: host_id(id),
        name: name.to_string(),
        arity: HostArity::Exact(0),
        cost: HostCost::default(),
        argument_audit: Vec::new(),
        result_audit: AuditValuePolicy::Omit,
        may_block: false,
    }
}

/// `Pending` を返す host function。`ready` なら完了済みの ticket を返す。
struct Pending {
    descriptor: HostFunctionDescriptor,
    ready: bool,
    starts: Arc<AtomicUsize>,
}

impl CooperativeHostFunction for Pending {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn start(
        &self,
        _context: &mut CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        let n = self.starts.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        let (ticket, completer) = new_ticket::<Value>(n);
        if self.ready {
            completer.complete(Ok(Value::Int(1)));
        } else {
            COMPLETERS.with(|c| c.borrow_mut().push(completer));
        }
        HostCallPoll::Pending(ticket)
    }
}

/// すぐ値を返す登録 host function `seven`。
struct Seven(HostFunctionDescriptor);

impl HostFunction for Seven {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.0
    }

    fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
        Ok(Value::Int(7))
    }
}

struct Capture(Arc<Mutex<Vec<u8>>>);

impl Output for Capture {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(1).unwrap()
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), AdapterError> {
        Ok(())
    }
}

fn temp_dir() -> std::path::PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tsg-audit-handle-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// `later`（後から完了する）・`instant`（完了済みの ticket）・`seven`（同期）と、stdout・
/// `@data` の filesystem・`exit` を grant した host の部品。
struct Rig {
    capabilities: CapabilitySet,
    starts: Arc<AtomicUsize>,
    dir: std::path::PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = temp_dir();
        let pid = NonZeroU128::new(1).unwrap();
        let ops: BTreeSet<_> = [FsOperation::Read, FsOperation::Write, FsOperation::Create].into();
        let root = FilesystemRoot::new(
            MountName::new("data").unwrap(),
            pid,
            ops,
            SymlinkPolicy::DenyAll,
            Arc::new(OsDirectoryHandle::new(
                dir.clone(),
                pid,
                SymlinkPolicy::DenyAll,
            )),
        )
        .expect("root");
        let mut builder = CapabilitySet::builder()
            .stdout(Arc::new(Capture(Arc::default())))
            .unwrap()
            .process_exit(ProcessExit::new(pid))
            .unwrap()
            .filesystem(FilesystemCapability::new(vec![root]).unwrap())
            .unwrap();
        for id in 1..=3 {
            builder = builder.grant_host_function(host_id(id)).unwrap();
        }
        Self {
            capabilities: builder.build(),
            starts: Arc::default(),
            dir,
        }
    }

    fn registry(&self) -> HostFunctionRegistry {
        let pending = |id, name, ready| {
            Arc::new(Pending {
                descriptor: descriptor(id, name),
                ready,
                starts: Arc::clone(&self.starts),
            })
        };
        HostFunctionRegistry::builder()
            .register_cooperative(pending(1, "later", false))
            .unwrap()
            .register_cooperative(pending(2, "instant", true))
            .unwrap()
            .register(Arc::new(Seven(descriptor(3, "seven"))))
            .unwrap()
            .build()
            .unwrap()
    }

    fn context(&self) -> ExecutionContext {
        let mut context = ExecutionContext::new();
        context.set_host_registry(Arc::new(self.registry()));
        context.set_capabilities(self.capabilities.clone());
        context
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// --- waker だけで動く host ---

#[derive(Default)]
struct Flag(AtomicBool);

impl Wake for Flag {
    fn wake(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Flag {
    fn install(handle: &mut ExecutionHandle<'_, '_, '_>) -> Arc<Self> {
        let flag = Arc::new(Self::default());
        handle
            .set_waker(Some(
                ExecutionWaker::new(Arc::clone(&flag) as Arc<dyn Wake>),
            ))
            .expect("set_waker");
        flag
    }

    fn take(&self) -> bool {
        self.0.swap(false, Ordering::SeqCst)
    }
}

/// `HostCallPending`・`AuditBackpressure` を受けたら waker が鳴るまで `poll` しない host。
/// 鳴っていなければ `host` を 1 回呼び、それでも鳴らなければ止まったとみなす。
fn drive_woken(
    handle: &mut ExecutionHandle<'_, '_, '_>,
    flag: &Flag,
    mut host: impl FnMut(),
) -> ExecutionOutcome {
    for _ in 0..10_000 {
        flag.take();
        match handle.poll(small()).expect("poll") {
            PollResult::Terminal { outcome, .. } => return outcome,
            result if (is_backpressure(&result) || is_host_pending(&result)) && !flag.take() => {
                host();
                assert!(flag.take(), "host が起きないまま止まった: {result:?}");
            }
            _ => {}
        }
    }
    panic!("terminal に達しない");
}

// -----------------------------------------------------------------------------
// HPS-AT-01: stream の形
// -----------------------------------------------------------------------------

#[test]
fn hps_at_01_every_run_terminal_has_one_started_and_one_terminal() {
    let cases = [
        ("let a = 1\n", TerminalOutcome::Completed),
        ("exit(3)\n", TerminalOutcome::Exited(3)),
        ("let a = 1\nnope\n", TerminalOutcome::RuntimeError),
        // resolver の grant が無い import と、resolver が見つけられない import。
        ("import \"a.tsg\"\n", TerminalOutcome::Denied),
    ];
    let rig = Rig::new();
    for (text, expected) in cases {
        let sink = HandleSink::acking();
        let mut context = rig.context();
        let outcome = run(&audited(&sink), &mut context, text);
        let log = sink.log();
        let AuditEvent::Terminal {
            outcome: recorded,
            import_graph_hash,
            context_committed,
            error,
            ..
        } = assert_stream(&log)
        else {
            unreachable!()
        };
        assert_eq!(recorded, expected, "{text}: {outcome:?}");
        let committed = matches!(
            expected,
            TerminalOutcome::Completed | TerminalOutcome::Exited(_)
        );
        assert_eq!(context_committed, committed, "{text}");
        assert_eq!(
            import_graph_hash.is_some(),
            expected != TerminalOutcome::Denied
        );
        assert_eq!(error.is_some(), !committed, "{text}: {error:?}");
        if expected == TerminalOutcome::Exited(3) {
            assert_eq!(
                context.take_pending_exit(),
                Some(3),
                "監査は code を消費しない"
            );
        }
        // clock の無い context の timestamp は 0。
        assert!(log.iter().all(|e| e.timestamp.unix_nanoseconds == 0));
        assert!(matches!(
            log[0].event,
            AuditEvent::ExecutionStarted {
                backend: tsumugi::Backend::TreeWalk,
                ..
            }
        ));
    }
}

#[test]
fn hps_at_01_link_terminals_and_graph_hash() {
    let sink = HandleSink::acking();
    let engine = audited(&sink);
    let mut context = ExecutionContext::new();
    let (resolver, _) = CountingResolver::new(&[("@default/a.tsg", "let x = 1\n")]);
    context.set_capabilities(resolver.capabilities());
    let outcome = run(&engine, &mut context, "import \"missing.tsg\"\n");
    assert!(matches!(outcome, ExecutionOutcome::LinkError { .. }));
    assert_eq!(outcome_of(&sink.log()), TerminalOutcome::LinkError);

    let before = sink.submits();
    let outcome = run(&engine, &mut context, "import \"a.tsg\"\n");
    assert_eq!(outcome, ExecutionOutcome::Completed);
    let hash = |log: &[AuditEnvelope]| match assert_stream(log) {
        AuditEvent::Terminal {
            import_graph_hash, ..
        } => import_graph_hash.expect("link は成功した"),
        _ => unreachable!(),
    };
    let with_import = hash(&sink.log()[before..]);
    let before = sink.submits();
    run(&engine, &mut context, "let a = 1\n");
    assert_ne!(with_import, hash(&sink.log()[before..]));
}

#[test]
fn hps_at_01_cancel_while_queued_pending_and_between_slices() {
    // slice の間。
    let sink = HandleSink::acking();
    let engine = Engine::with_audit_sink(limits(1, 1), Arc::clone(&sink) as Arc<dyn AuditSink>);
    let script = engine.compile(LOOP).unwrap();
    let (mut first, mut second) = (ExecutionContext::new(), ExecutionContext::new());
    let mut handle = engine
        .create_execution(&script, &mut first, request())
        .unwrap();
    handle.poll(small()).unwrap();

    // admission 待ち。
    let queued_request = ExecutionRequest::new().with_execution_id(execution_id(8));
    let mut queued = engine
        .create_execution(&script, &mut second, queued_request)
        .unwrap();
    assert!(matches!(
        queued.poll(small()).unwrap(),
        PollResult::Yielded {
            reason: YieldReason::AdmissionQueued { .. },
            ..
        }
    ));
    for handle in [&mut queued, &mut handle] {
        handle.cancellation_token().cancel();
        assert_eq!(poll_to_terminal(handle), ExecutionOutcome::Cancelled);
    }
    for id in [7, 8] {
        let mut log = sink.log();
        log.retain(|e| e.execution_id == execution_id(id));
        assert_eq!(outcome_of(&log), TerminalOutcome::Cancelled);
    }

    // host call 待ち。
    let rig = Rig::new();
    let sink = HandleSink::acking();
    let engine = audited(&sink);
    let script = engine.compile("let v = later()\n").unwrap();
    let mut context = rig.context();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    assert!(is_host_pending(&handle.poll(small()).unwrap()));
    handle.cancellation_token().cancel();
    assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Cancelled);
    assert_eq!(outcome_of(&sink.log()), TerminalOutcome::Cancelled);
    let events = sink.events();
    assert!(
        events[..events.len() - 1].iter().any(|event| matches!(
            event,
            AuditEvent::HostCallFinished {
                outcome: HostCallOutcome::Detached,
                ..
            }
        )),
        "{events:#?}"
    );
}

// -----------------------------------------------------------------------------
// HPS-AT-02: facade との一致と、残る外部効果
// -----------------------------------------------------------------------------

/// `BudgetCharged` を除き、Started の `budget` と各 `usage` を揃える。
fn normalized(envelopes: &[AuditEnvelope], fixed_budget: BudgetConfig) -> Vec<AuditEvent> {
    let fixed_usage: BudgetUsage = ExecutionContext::new().budget_usage();
    envelopes
        .iter()
        .filter(|e| !matches!(e.event, AuditEvent::BudgetCharged { .. }))
        .map(|e| {
            let mut event = e.event.clone();
            match &mut event {
                AuditEvent::ExecutionStarted { budget, .. } => *budget = fixed_budget,
                AuditEvent::Yielded { usage, .. }
                | AuditEvent::Resumed { usage, .. }
                | AuditEvent::Terminal { usage, .. } => *usage = fixed_usage,
                _ => {}
            }
            event
        })
        .collect()
}

#[test]
fn hps_at_02_stream_matches_facade() {
    const TEXT: &str = "print(\"hello\")\nwrite_file(\"@data/out.txt\", \"body\")\nlet v = seven()\n\
                        let i = 0\nwhile i < 30\n  i = i + v\nend\n";
    let rig = Rig::new();

    let facade_sink = HandleSink::acking();
    let engine = EmbeddingEngine::builder()
        .host_functions(rig.registry())
        .audit_sink(Arc::clone(&facade_sink) as Arc<dyn AuditSink>)
        .audit_slice_fuel(16)
        .build()
        .unwrap();
    let options = CompileOptions {
        retain_source: true,
        ..CompileOptions::default()
    };
    let script = engine
        .compile(Source::new(SourceId::new("m").unwrap(), TEXT), &options)
        .unwrap();
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
    let link = LinkRequest::new(execution_id(1), CapabilitySet::empty(), budget);
    let linked = engine.link(&script, link).unwrap();
    let audited_outcome = engine.run_audited(
        &linked,
        &mut EmbeddingContext::new(&engine),
        EmbeddingRequest::new(budget, clock)
            .unwrap()
            .with_execution_id(execution_id(7))
            .with_capabilities(rig.capabilities.clone()),
    );
    assert!(matches!(
        audited_outcome.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));
    let mut facade = facade_sink.log();
    facade.retain(|e| e.execution_id == execution_id(7));
    std::fs::remove_file(rig.dir.join("out.txt")).unwrap();

    let sink = HandleSink::acking();
    let outcome = run(&audited(&sink), &mut rig.context(), TEXT);
    assert_eq!(outcome, ExecutionOutcome::Completed);
    let handle = sink.log();
    assert_eq!(handle[0].source_hash, facade[0].source_hash);
    assert_eq!(handle[0].schema_version, facade[0].schema_version);
    let events = normalized(&handle, budget);
    assert_eq!(events, normalized(&facade, budget));
    // 比べた列が空疎でないこと。
    for (name, found) in [
        (
            "triple",
            events
                .iter()
                .filter(|e| matches!(e, AuditEvent::HostCallStarted { .. }))
                .count()
                >= 3,
        ),
        (
            "yield",
            events
                .iter()
                .any(|e| matches!(e, AuditEvent::Yielded { .. })),
        ),
    ] {
        assert!(found, "{name}: {events:#?}");
    }
}

#[test]
fn hps_at_02_committed_write_survives_rollback_and_ids_restart() {
    let rig = Rig::new();
    let sink = HandleSink::acking();
    let engine = audited(&sink);
    let mut context = rig.context();
    let text = "let kept = 1\nwrite_file(\"@data/out.txt\", \"body\")\nlet i = 0\n\
                while i < 30\n  i = i + 1\nend\nnope\n";
    for _ in 0..2 {
        let before = sink.submits();
        let outcome = run(&engine, &mut context, text);
        assert!(matches!(outcome, ExecutionOutcome::RuntimeError { .. }));
        assert!(!defined(&mut context, "kept"), "binding は戻る");
        assert_eq!(std::fs::read(rig.dir.join("out.txt")).unwrap(), b"body");
        let log = &sink.log()[before..];
        assert!(matches!(
            assert_stream(log),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::RuntimeError,
                context_committed: false,
                host_effects_may_remain: true,
                ..
            }
        ));
        assert!(log.iter().any(|e| matches!(
            e.event,
            AuditEvent::HostCallFinished {
                operation_id: 0,
                effect_status: EffectStatus::Committed,
                ..
            }
        )));
        let first_yield = log.iter().find_map(|e| match e.event {
            AuditEvent::Yielded { poll_index, .. } => Some(poll_index),
            _ => None,
        });
        assert_eq!(first_yield, Some(0));
    }
}

// -----------------------------------------------------------------------------
// HPS-AT-03: backpressure
// -----------------------------------------------------------------------------

#[test]
fn hps_at_03_waits_for_ack_without_work_and_wakes() {
    let sink = HandleSink::new(|e| {
        if e.sequence == 0 {
            Reply::Pend
        } else {
            Reply::Ack
        }
    });
    let engine = audited(&sink);
    let (resolver, calls) = CountingResolver::new(&[("@default/a.tsg", "let x = 1\n")]);
    let mut context = ExecutionContext::new();
    context.set_capabilities(resolver.capabilities());
    let script = engine.compile("import \"a.tsg\"\n").unwrap();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    let flag = Flag::install(&mut handle);
    assert_eq!(sink.submits(), 0, "配送は最初の poll から");
    let usage = handle.usage();
    for _ in 0..3 {
        assert!(is_backpressure(&handle.poll(small()).unwrap()));
        assert_eq!(sink.submits(), 1, "再送しない");
        assert_eq!(handle.usage(), usage);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "link はまだ始まらない");
    }
    // 待つ間に別の handle は完了できる。
    let other_sink_less = Engine::new();
    assert_eq!(
        other_sink_less.execute(
            &other_sink_less.compile(LOOP).unwrap(),
            &mut ExecutionContext::new()
        ),
        Ok(ExecutionOutcome::Completed)
    );
    // 差し替えた waker が鳴る。
    let replaced = Flag::install(&mut handle);
    flag.take();
    assert!(sink.ack());
    assert!(replaced.take());
    assert!(!flag.take());
    // ack の後の poll がそのまま最初の slice まで進む。
    assert_eq!(
        terminal(handle.poll(PollSlice::default()).unwrap()),
        ExecutionOutcome::Completed
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let log = sink.log();
    assert_eq!(outcome_of(&log), TerminalOutcome::Completed);
    assert_eq!(backpressure_yields(&log), 1);
    assert!(matches!(
        (&log[1].event, &log[2].event),
        (
            AuditEvent::Yielded {
                reason: AuditYieldReason::AuditBackpressure,
                poll_index: 0,
                ..
            },
            AuditEvent::Resumed {
                previous_reason: AuditYieldReason::AuditBackpressure,
                poll_index: 0,
                ..
            }
        )
    ));
}

#[test]
fn hps_at_03_other_handle_completes_on_same_engine_while_waiting() {
    let sink = HandleSink::new(|e| {
        if e.execution_id == execution_id(7) {
            Reply::Pend
        } else {
            Reply::Ack
        }
    });
    let engine = audited(&sink);
    let script = engine.compile(LOOP).unwrap();
    let (mut a, mut b) = (ExecutionContext::new(), ExecutionContext::new());
    let mut waiting = engine.create_execution(&script, &mut a, request()).unwrap();
    // slice の区切りの待ちまで進める。
    for _ in 0..4 {
        assert!(is_backpressure(&waiting.poll(small()).unwrap()));
        sink.ack();
    }
    assert!(is_backpressure(&waiting.poll(small()).unwrap()));
    let other = ExecutionRequest::new().with_execution_id(execution_id(8));
    let mut other = engine.create_execution(&script, &mut b, other).unwrap();
    assert_eq!(poll_to_terminal(&mut other), ExecutionOutcome::Completed);
    assert_eq!(
        ack_to_terminal(&mut waiting, &sink),
        ExecutionOutcome::Completed
    );
}

#[test]
fn hps_at_03_all_pending_sink_completes_with_bounded_pairs() {
    let rig = Rig::new();
    let sink = HandleSink::pending();
    let engine = audited(&sink);
    let mut context = rig.context();
    let script = engine.compile(&format!("let v = seven()\n{LOOP}")).unwrap();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    let outcome = ack_to_terminal(&mut handle, &sink);
    assert_eq!(outcome, ExecutionOutcome::Completed);
    let log = sink.log();
    assert_eq!(outcome_of(&log), TerminalOutcome::Completed);
    // 区切り: 開始・各 slice の yield・terminal。
    let slices = log
        .iter()
        .filter(|e| {
            matches!(
                e.event,
                AuditEvent::Yielded {
                    reason: AuditYieldReason::SliceFuelExhausted,
                    ..
                }
            )
        })
        .count();
    let pairs = backpressure_yields(&log);
    assert!(
        slices > 1 && pairs > 1 && pairs <= slices + 2,
        "{pairs} 組 / {slices} slice"
    );
}

#[test]
fn hps_at_03_cancel_before_outcome_fails_and_late_ack_wins() {
    let script_engine = Engine::new();
    let script = script_engine.compile(LOOP).unwrap();
    // 再送されるまで ack しない sink: 結果が決まる前の cancel で終わる。
    let sink = HandleSink::pending();
    let engine = audited(&sink);
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    for _ in 0..3 {
        assert!(is_backpressure(&handle.poll(small()).unwrap()));
    }
    assert_eq!(sink.submits(), 1);
    handle.cancellation_token().cancel();
    let outcome = terminal(handle.poll(small()).unwrap());
    assert!(is_audit_failure(
        &outcome,
        AuditFailure::BackpressureDeadline
    ));
    assert_eq!(sink.submits(), 1, "失敗の後に submit しない");
    assert_eq!(handle.poll(small()), Err(HandleError::Terminal));

    // slice の区切りの待ちの間の cancel でも、次の poll より前に ack が届けば配送が進む。
    let sink = HandleSink::pending();
    let engine = audited(&sink);
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    while handle.usage().committed.fuel == 0 {
        assert!(is_backpressure(&handle.poll(small()).unwrap()));
        sink.ack();
    }
    let fuel = handle.usage().committed.fuel;
    handle.cancellation_token().cancel();
    // `Cancelled` に決まるまで ack を続ける。決まった後は待つ。
    let cancelled = |sink: &HandleSink| {
        matches!(
            sink.events().last(),
            Some(AuditEvent::Terminal {
                outcome: TerminalOutcome::Cancelled,
                ..
            })
        )
    };
    while !cancelled(&sink) {
        handle.poll(small()).unwrap();
        if !cancelled(&sink) {
            sink.ack();
        }
    }
    assert_eq!(handle.usage().committed.fuel, fuel, "script は進まない");
    for _ in 0..3 {
        assert!(is_backpressure(&handle.poll(small()).unwrap()));
    }
    assert!(sink.ack());
    assert_eq!(
        terminal(handle.poll(small()).unwrap()),
        ExecutionOutcome::Cancelled
    );
    assert_eq!(outcome_of(&sink.log()), TerminalOutcome::Cancelled);
}

#[test]
fn hps_at_03_waker_only_host_reaches_terminal() {
    let rig = Rig::new();
    let run_woken = |sink: &Arc<HandleSink>, text: &str, host: &mut dyn FnMut()| {
        let engine = audited(sink);
        let script = engine.compile(text).unwrap();
        let mut context = rig.context();
        let mut handle = engine
            .create_execution(&script, &mut context, request())
            .unwrap();
        let flag = Flag::install(&mut handle);
        drive_woken(&mut handle, &flag, host)
    };

    // ack 待ちの間に host call が完了する: 完了を先に起こし、その後で ack する。
    let sink = HandleSink::pending();
    let outcome = run_woken(&sink, "let v = later()\n", &mut || {
        complete_host_call();
        sink.ack();
    });
    assert_eq!(outcome, ExecutionOutcome::Completed);

    // `start()` が完了済みの ticket を返す host function を続けて呼ぶ。
    let text = "let a = instant()\nlet b = instant()\nlet c = instant()\n";
    let sink = HandleSink::acking();
    assert_eq!(
        run_woken(&sink, text, &mut || {}),
        ExecutionOutcome::Completed
    );
    let sink = HandleSink::pending();
    let outcome = run_woken(&sink, text, &mut || {
        sink.ack();
    });
    assert_eq!(outcome, ExecutionOutcome::Completed);
}

#[test]
fn hps_at_03_waker_only_host_with_cancel() {
    // cancel の待ちに ack が無ければ `AuditFailure`、待つ ack が無い host call 待ちなら `Cancelled`。
    // `taken` は、cancel の直前に ack が届き、cancel の wake による poll がそれを取る場合。
    let rig = Rig::new();
    let text = format!("let v = later()\n{LOOP}");
    // 1・2 件目は開始の区切りの途中で、ack を取った poll が次の event の配送でまた待つ。
    let cases = (1..=24).map(|at| (at, false)).chain([(1, true), (2, true)]);
    let mut outcomes = BTreeSet::new();
    for (cancel_at, taken) in cases {
        let sink = HandleSink::pending();
        let engine = audited(&sink);
        let script = engine.compile(&text).unwrap();
        let mut context = rig.context();
        let mut handle = engine
            .create_execution(&script, &mut context, request())
            .unwrap();
        let flag = Flag::install(&mut handle);
        let token = handle.cancellation_token();
        let mut waits = 0;
        // cancel したときに ack を待っていたか。
        let mut starved = false;
        let outcome = drive_woken(&mut handle, &flag, || {
            waits += 1;
            if waits == cancel_at {
                starved = sink.is_waiting();
                if taken {
                    assert!(sink.ack());
                }
                token.cancel();
            } else if !starved && !sink.ack() {
                complete_host_call();
            }
        });
        let expected = if starved {
            ExecutionOutcome::AuditFailure {
                error: AuditFailure::BackpressureDeadline,
            }
        } else {
            ExecutionOutcome::Cancelled
        };
        assert_eq!(outcome, expected, "{cancel_at} taken={taken}");
        outcomes.insert(starved);
        COMPLETERS.with(|c| c.borrow_mut().clear());
    }
    assert_eq!(outcomes.len(), 2, "両方の終わり方を通る");

    // ack が先に届き、その後も届き続ける host では `Cancelled` で終わる。
    let sink = HandleSink::pending();
    let engine = audited(&sink);
    let script = engine.compile(LOOP).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    let flag = Flag::install(&mut handle);
    let token = handle.cancellation_token();
    let mut waits = 0;
    let outcome = drive_woken(&mut handle, &flag, || {
        waits += 1;
        sink.ack();
        if waits == 3 {
            token.cancel();
        }
    });
    assert_eq!(outcome, ExecutionOutcome::Cancelled);
    assert_eq!(outcome_of(&sink.log()), TerminalOutcome::Cancelled);
}

#[test]
fn hps_at_03_one_slice_per_poll_with_completed_tickets() {
    let rig = Rig::new();
    let sink = HandleSink::acking();
    let engine = audited(&sink);
    let script = engine
        .compile("let a = instant()\nlet b = instant()\nlet c = instant()\n")
        .unwrap();
    let mut context = rig.context();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    for calls in 1..=3 {
        let result = handle.poll(PollSlice::default()).unwrap();
        assert!(is_host_pending(&result), "{result:?}");
        assert_eq!(rig.starts.load(Ordering::SeqCst), calls);
    }
    assert_eq!(
        terminal(handle.poll(PollSlice::default()).unwrap()),
        ExecutionOutcome::Completed
    );
}

// -----------------------------------------------------------------------------
// HPS-AT-04: 失敗と drop
// -----------------------------------------------------------------------------

/// 失敗させる位置。
#[derive(Clone, Copy, Debug)]
enum At {
    Started,
    Middle,
    Terminal,
}

impl At {
    fn hits(self, envelope: &AuditEnvelope) -> bool {
        match self {
            At::Started => envelope.sequence == 0,
            At::Middle => envelope.sequence == 2,
            At::Terminal => matches!(envelope.event, AuditEvent::Terminal { .. }),
        }
    }
}

#[test]
fn hps_at_04_sink_failures_end_as_audit_failure() {
    let text = format!("let a = 1\n{LOOP}");
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.to_string().contains("injected sink panic") {
            quiet(info);
        }
    }));
    for at in [At::Started, At::Middle, At::Terminal] {
        for reply in [
            Reply::Fail,
            Reply::WrongId,
            Reply::WrongSequence,
            Reply::Panic,
        ] {
            for ticket in [false, true] {
                if ticket && reply == Reply::Panic {
                    continue;
                }
                let sink = HandleSink::new(move |e| match (at.hits(e), ticket) {
                    (true, true) => Reply::Pend,
                    (true, false) => reply,
                    (false, _) => Reply::Ack,
                });
                let engine = audited(&sink);
                let script = engine.compile(&text).unwrap();
                let mut context = ExecutionContext::new();
                let mut handle = engine
                    .create_execution(&script, &mut context, request())
                    .unwrap();
                let outcome = loop {
                    match handle.poll(small()).unwrap() {
                        PollResult::Terminal { outcome, .. } => break outcome,
                        result if is_backpressure(&result) => assert!(sink.answer(reply)),
                        _ => {}
                    }
                };
                let case = format!("{at:?} {reply:?} ticket={ticket}");
                assert!(
                    is_audit_failure(&outcome, AuditFailure::Sink),
                    "{case}: {outcome:?}"
                );
                assert!(
                    at.hits(sink.log().last().unwrap()),
                    "{case}: 失敗の後に submit しない"
                );
                drop(handle);
                // 失敗は drop ではないので、Engine は続けて使える。
                let mut fresh = ExecutionContext::new();
                assert!(
                    engine
                        .create_execution(&script, &mut fresh, request())
                        .is_ok()
                );
                // commit 前なら戻り、Terminal の配送の失敗では commit 済みのまま残る。
                let committed = matches!(at, At::Terminal);
                assert_eq!(defined(&mut context, "a"), committed, "{case}");
            }
        }
    }
}

#[test]
fn hps_at_04_drop_delivers_cancelled_and_keeps_engine() {
    let rig = Rig::new();
    let sink = HandleSink::acking();
    let engine = Engine::with_audit_sink(limits(1, 1), Arc::clone(&sink) as Arc<dyn AuditSink>);
    let script = engine.compile(&format!("let v = later()\n{LOOP}")).unwrap();
    let loop_script = engine.compile(LOOP).unwrap();
    let mut seen = 0;
    let mut check = |id: u128, case: &str| {
        let mut log = sink.log().split_off(seen);
        log.retain(|e| e.execution_id == execution_id(id));
        seen = sink.submits();
        let last = assert_stream(&log);
        assert!(
            matches!(
                last,
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::Cancelled,
                    context_committed: false,
                    ..
                }
            ),
            "{case}: {last:?}"
        );
    };
    fn create<'a>(
        engine: &'a Engine,
        context: &'a mut ExecutionContext,
        script: &'a tsumugi::CompiledScript,
    ) -> ExecutionHandle<'a, 'a, 'a> {
        engine.create_execution(script, context, request()).unwrap()
    }

    drop(create(&engine, &mut rig.context(), &script));
    check(7, "未 poll");

    let mut context = rig.context();
    let mut handle = create(&engine, &mut context, &loop_script);
    handle.poll(small()).unwrap();
    {
        let mut queued_context = ExecutionContext::new();
        let queued_request = ExecutionRequest::new().with_execution_id(execution_id(8));
        let mut queued = engine
            .create_execution(&loop_script, &mut queued_context, queued_request)
            .unwrap();
        queued.poll(small()).unwrap();
    }
    let queued: Vec<_> = sink
        .log()
        .into_iter()
        .filter(|e| e.execution_id == execution_id(8))
        .collect();
    assert_eq!(outcome_of(&queued), TerminalOutcome::Cancelled);
    drop(handle);
    check(7, "yield 中");

    let mut context = rig.context();
    let mut handle = create(&engine, &mut context, &script);
    assert!(is_host_pending(&handle.poll(small()).unwrap()));
    drop(handle);
    check(7, "host call 待ち");

    let mut context = rig.context();
    let mut handle = create(&engine, &mut context, &loop_script);
    handle.poll(small()).unwrap();
    handle.pause().unwrap();
    drop(handle);
    check(7, "pause 中");

    let mut context = ExecutionContext::new();
    let outcome = run(&engine, &mut context, "let a = 1\n");
    assert_eq!(
        outcome,
        ExecutionOutcome::Completed,
        "Engine は続けて使える"
    );
}

#[test]
fn hps_at_04_undelivered_drop_makes_engine_unavailable() {
    // ack の無い ticket を待ったままの drop と、drop の中の submit が `Ack` にならない drop。
    for reply in [Reply::Pend, Reply::Fail, Reply::Panic] {
        for polled in [true, false] {
            if polled && reply != Reply::Pend {
                continue;
            }
            let dropping = Arc::new(AtomicBool::new(polled));
            let seen = Arc::clone(&dropping);
            let sink = HandleSink::new(move |_| {
                if seen.load(Ordering::SeqCst) {
                    reply
                } else {
                    Reply::Ack
                }
            });
            let engine =
                Engine::with_audit_sink(limits(1, 1), Arc::clone(&sink) as Arc<dyn AuditSink>);
            let clone = engine.clone();
            let script = engine.compile(LOOP).unwrap();
            let mut context = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut context, request())
                .unwrap();
            // admission 待ちの handle。drop した handle の slot が空かなければ始められない。
            let mut survivor_context = ExecutionContext::new();
            let mut survivor = engine
                .create_execution(&script, &mut survivor_context, request())
                .unwrap();
            handle.poll(small()).unwrap();
            dropping.store(true, Ordering::SeqCst);
            let before = sink.submits();
            drop(handle);
            let expected = if polled { 0 } else { 1 };
            assert_eq!(sink.submits() - before, expected, "最初の失敗で止める");
            for engine in [&engine, &clone] {
                let mut context = ExecutionContext::new();
                assert_eq!(
                    engine
                        .create_execution(&script, &mut context, request())
                        .err(),
                    Some(StartError::AuditUnavailable)
                );
                assert_eq!(
                    engine.start(&script, &mut context, request()).err(),
                    Some(StartError::AuditUnavailable)
                );
            }
            // すでにある handle は続けられる（空いた slot へ昇格する）。
            dropping.store(false, Ordering::SeqCst);
            assert_eq!(poll_to_terminal(&mut survivor), ExecutionOutcome::Completed);
        }
    }
}

#[test]
fn hps_at_04_drop_takes_late_ack_and_keeps_decided_outcome() {
    // 待っている間に ack が届いていれば、drop は残りを配送し、Engine は続けて使える。
    let sink = HandleSink::new(|e| {
        if matches!(e.event, AuditEvent::BudgetCharged { .. }) && e.sequence == 1 {
            Reply::Pend
        } else {
            Reply::Ack
        }
    });
    let engine = audited(&sink);
    let script = engine.compile("let a = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(&script, &mut context, request())
        .unwrap();
    assert!(is_backpressure(&handle.poll(small()).unwrap()));
    assert!(sink.ack());
    drop(handle);
    // slice は `Completed` に決まっていたので、`Cancelled` ではなくその結果を出す。
    assert_eq!(outcome_of(&sink.log()), TerminalOutcome::Completed);
    let mut fresh = ExecutionContext::new();
    assert!(
        engine
            .create_execution(&script, &mut fresh, request())
            .is_ok()
    );
}

// -----------------------------------------------------------------------------
// HPS-AT-05: 拒否と再入
// -----------------------------------------------------------------------------

#[test]
fn hps_at_05_missing_execution_id_is_rejected_before_admission() {
    let sink = HandleSink::acking();
    let engine = Engine::with_audit_sink(limits(1, 0), Arc::clone(&sink) as Arc<dyn AuditSink>);
    let script = engine.compile("let a = 1\n").unwrap();
    let mut context = ExecutionContext::new();
    let expected = StartError::InvalidRequest {
        field: "execution_id",
        code: "required",
    };
    for _ in 0..2 {
        let created = engine.create_execution(&script, &mut context, ExecutionRequest::new());
        assert_eq!(created.err(), Some(expected.clone()));
        let started = engine.start(&script, &mut context, ExecutionRequest::new());
        assert_eq!(started.err(), Some(expected.clone()));
        assert!(engine.execute(&script, &mut context).is_err());
        assert!(
            engine
                .execute_repl_submission(&script, &mut context)
                .is_err()
        );
    }
    assert_eq!(sink.submits(), 0);
    assert!(!defined(&mut context, "a"), "文は 1 つも実行しない");
    // slot は漏れていない（active 1・queue 0）。
    assert_eq!(
        run(&engine, &mut context, "let a = 1\n"),
        ExecutionOutcome::Completed
    );
}

/// callback の中から `action` を 1 回だけ実行する sink。
struct Reenter {
    inner: Arc<HandleSink>,
    engine: Mutex<Option<Engine>>,
    action: fn(&Engine),
}

impl AuditSink for Reenter {
    fn submit(&self, batch: Arc<[AuditEnvelope]>, waker: AuditWaker) -> AuditSubmit {
        let engine = self.engine.lock().unwrap().take();
        if let Some(engine) = engine {
            (self.action)(&engine);
        }
        self.inner.submit(batch, waker)
    }
}

thread_local! {
    static INNER_HANDLE: RefCell<Option<ExecutionHandle<'static, 'static, 'static>>> =
        const { RefCell::new(None) };
}

#[test]
fn hps_at_05_reentry_from_callback_is_rejected_and_outer_fails_closed() {
    fn script() -> tsumugi::CompiledScript {
        Engine::new().compile("let a = 1\n").unwrap()
    }
    fn invalid(result: Result<(), HandleError>) {
        assert!(
            matches!(result, Err(HandleError::InvalidState { .. })),
            "{result:?}"
        );
    }
    type Action = fn(&Engine);
    let actions: [(&str, Action); 4] = [
        ("compile", |engine| {
            let errors = engine.compile("let a = 1\n").err().unwrap();
            assert_eq!(errors.len(), 1);
        }),
        ("start", |engine| {
            let mut context = ExecutionContext::new();
            for result in [
                engine
                    .create_execution(&script(), &mut context, request())
                    .err(),
                engine.start(&script(), &mut context, request()).err(),
            ] {
                assert!(matches!(result, Some(StartError::InternalFailure { .. })));
            }
        }),
        ("execute", |engine| {
            let mut context = ExecutionContext::new();
            assert!(engine.execute(&script(), &mut context).is_err());
            assert!(
                engine
                    .execute_repl_submission(&script(), &mut context)
                    .is_err()
            );
        }),
        ("handle", |_| {
            INNER_HANDLE.with(|slot| {
                let mut slot = slot.borrow_mut();
                let handle = slot.as_mut().unwrap();
                invalid(handle.poll(small()).map(|_| ()));
                invalid(handle.pause());
                invalid(handle.resume());
                invalid(handle.set_waker(None));
            });
        }),
    ];
    for (name, action) in actions {
        let inner = HandleSink::acking();
        let sink = Arc::new(Reenter {
            inner: Arc::clone(&inner),
            engine: Mutex::new(None),
            action,
        });
        let engine: &'static Engine = Box::leak(Box::new(Engine::with_audit_sink(
            limits(4, 0),
            Arc::clone(&sink) as Arc<dyn AuditSink>,
        )));
        let compiled: &'static _ = Box::leak(Box::new(script()));
        let context: &'static mut _ = Box::leak(Box::new(ExecutionContext::new()));
        let other = engine.create_execution(compiled, context, request());
        INNER_HANDLE.with(|slot| *slot.borrow_mut() = Some(other.unwrap()));
        *sink.engine.lock().unwrap() = Some(engine.clone());

        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(compiled, &mut context, request())
            .unwrap();
        let outcome = poll_to_terminal(&mut handle);
        assert!(
            is_audit_failure(&outcome, AuditFailure::Sink),
            "{name}: {outcome:?}"
        );
        assert_eq!(inner.submits(), 1, "{name}: Started だけ");
        // 拒否された handle は、callback の外では続けられる。
        let mut other = INNER_HANDLE.with(|slot| slot.borrow_mut().take()).unwrap();
        assert_eq!(poll_to_terminal(&mut other), ExecutionOutcome::Completed);
    }
}

#[test]
fn hps_at_05_handle_dropped_in_callback_is_not_submitted() {
    let inner = HandleSink::acking();
    let sink = Arc::new(Reenter {
        inner: Arc::clone(&inner),
        engine: Mutex::new(None),
        action: |_| {
            let dropped = INNER_HANDLE.with(|slot| slot.borrow_mut().take());
            assert!(dropped.is_some());
        },
    });
    let engine: &'static Engine = Box::leak(Box::new(Engine::with_audit_sink(
        limits(4, 0),
        Arc::clone(&sink) as Arc<dyn AuditSink>,
    )));
    let script: &'static _ = Box::leak(Box::new(engine.compile("let a = 1\n").unwrap()));
    let context: &'static mut _ = Box::leak(Box::new(ExecutionContext::new()));
    let other = ExecutionRequest::new().with_execution_id(execution_id(8));
    let other = engine.create_execution(script, context, other).unwrap();
    INNER_HANDLE.with(|slot| *slot.borrow_mut() = Some(other));

    let mut context = ExecutionContext::new();
    let mut handle = engine
        .create_execution(script, &mut context, request())
        .unwrap();
    *sink.engine.lock().unwrap() = Some(engine.clone());
    poll_to_terminal(&mut handle);
    assert!(
        inner
            .log()
            .iter()
            .all(|e| e.execution_id == execution_id(7)),
        "drop した handle の event は submit しない"
    );
    let mut context = ExecutionContext::new();
    assert_eq!(
        engine
            .create_execution(script, &mut context, request())
            .err(),
        Some(StartError::AuditUnavailable)
    );
}
