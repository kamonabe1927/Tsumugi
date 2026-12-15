//! fix-resumed-host-call-leak（`docs/embedding-api.md` §10 規則5・7、TM-020）:
//! 注入された cooperative host call の結果が消費される前に execution が terminal になっても、
//! 同じ context の次の execution は前の結果を受け取らない。受入基準 RHL-AT-01・02。
//!
//! 1 回目: `fetch`（arity 0）が `Pending` を返し、clock の `now()` の中で ticket を 42 で complete し、
//! 同じ呼び出しの中で cancel token を cancel する。注入の後・消費の前に `Cancelled` で終わる。
//! thread は使わず決定的に駆動する。

use std::cell::RefCell;
use std::num::NonZeroU128;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tsumugi::{
    AuditSink, AuditValuePolicy, BudgetConfig, CancellationToken, CapabilityCallContext,
    CapabilitySet, CompileOptions, CooperativeHostFunction, EmbeddingContext, EmbeddingEngine,
    EmbeddingOutcome, EmbeddingRequest, ExecutionId, FakeClock, HostArity, HostCallCompleter,
    HostCallError, HostCallPoll, HostCallTicket, HostCost, HostFunction, HostFunctionDescriptor,
    HostFunctionId, HostFunctionRegistry, LinkRequest, MonotonicClock, MonotonicInstant, Source,
    SourceId, Value, new_ticket,
};

thread_local! {
    static COMPLETERS: RefCell<Vec<HostCallCompleter<Value>>> = const { RefCell::new(Vec::new()) };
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

/// 1 回目の `start` は `Pending`、2 回目以降は `Ready(Ok(Int(7)))` を返す `fetch`（id=1）。
struct Fetch {
    descriptor: HostFunctionDescriptor,
    starts: Arc<AtomicUsize>,
}

impl CooperativeHostFunction for Fetch {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.descriptor
    }

    fn start(
        &self,
        _context: &mut CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        let n = self.starts.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        if n == 1 {
            let (ticket, completer): (HostCallTicket<Value>, HostCallCompleter<Value>) =
                new_ticket::<Value>(n);
            COMPLETERS.with(|c| c.borrow_mut().push(completer));
            HostCallPoll::Pending(ticket)
        } else {
            HostCallPoll::Ready(Ok(Value::Int(7)))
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

/// `now()` の中で、stash された completer を 42 で complete し、`token` を cancel する clock。
struct LeakClock {
    clock_id: u64,
    now_ns: AtomicU64,
    token: Option<CancellationToken>,
}

impl MonotonicClock for LeakClock {
    fn clock_id(&self) -> u64 {
        self.clock_id
    }

    fn now(&self) -> MonotonicInstant {
        if let Some(token) = &self.token
            && let Some(completer) = COMPLETERS.with(|c| c.borrow_mut().pop())
        {
            completer.complete(Ok(Value::Int(42)));
            token.cancel();
        }
        let prev = self.now_ns.fetch_add(1_000, Ordering::Relaxed);
        self.instant_at(prev)
    }
}

/// 2 つの execution で同じ clock domain を使う。
fn shared_clock_id() -> u64 {
    static ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ID.get_or_init(|| FakeClock::new().clock_id())
}

struct Setup {
    engine: EmbeddingEngine,
    starts: Arc<AtomicUsize>,
    marks: Arc<Mutex<Vec<i64>>>,
}

fn setup() -> Setup {
    let starts = Arc::new(AtomicUsize::new(0));
    let marks = Arc::new(Mutex::new(Vec::new()));
    let registry = HostFunctionRegistry::builder()
        .register_cooperative(Arc::new(Fetch {
            descriptor: descriptor(1, "fetch", 0, true),
            starts: Arc::clone(&starts),
        }))
        .expect("register fetch")
        .register(Arc::new(Mark {
            descriptor: descriptor(2, "mark", 1, false),
            seen: Arc::clone(&marks),
        }))
        .expect("register mark")
        .build()
        .expect("build registry");
    let engine = EmbeddingEngine::builder()
        .host_functions(registry)
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()) as Arc<dyn AuditSink>)
        .build()
        .expect("build engine");
    Setup {
        engine,
        starts,
        marks,
    }
}

fn caps(grant_fetch: bool) -> CapabilitySet {
    let mut b = CapabilitySet::builder();
    if grant_fetch {
        b = b.grant_host_function(host_id(1)).unwrap();
    }
    b.grant_host_function(host_id(2)).unwrap().build()
}

fn request(
    clock: Arc<dyn MonotonicClock>,
    token: Option<CancellationToken>,
    grant_fetch: bool,
) -> EmbeddingRequest {
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    let mut request = EmbeddingRequest::new(budget, clock)
        .expect("同 domain")
        .with_execution_id(ExecutionId::new(7u128.try_into().unwrap()))
        .with_capabilities(caps(grant_fetch));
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

fn run(
    engine: &EmbeddingEngine,
    audited: bool,
    text: &'static str,
    ctx: &mut EmbeddingContext,
    request: EmbeddingRequest,
) -> EmbeddingOutcome {
    let linked = compile_link(engine, text);
    if audited {
        engine
            .run_audited(&linked, ctx, request)
            .outcome()
            .cloned()
            .expect("監査は成立する")
    } else {
        engine.run(&linked, ctx, request)
    }
}

const SCRIPT: &str = "let r = fetch()\nmark(r)\n";
const CATCH_SCRIPT: &str = "try\n  let r = fetch()\n  mark(r)\ncatch e\n  mark(0)\nend\n";

fn plain_clock() -> Arc<dyn MonotonicClock> {
    Arc::new(LeakClock {
        clock_id: shared_clock_id(),
        now_ns: AtomicU64::new(0),
        token: None,
    })
}

/// 1 回目の実行（注入の後・消費の前に Cancelled）。
fn first_execution(s: &Setup, audited: bool, ctx: &mut EmbeddingContext) {
    let token = CancellationToken::new();
    let clock: Arc<dyn MonotonicClock> = Arc::new(LeakClock {
        clock_id: shared_clock_id(),
        now_ns: AtomicU64::new(0),
        token: Some(token.clone()),
    });
    let outcome = run(
        &s.engine,
        audited,
        SCRIPT,
        ctx,
        request(clock, Some(token), true),
    );
    assert!(
        matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
        "audited={audited}: Cancelled を期待: {outcome:?}"
    );
    assert!(s.marks.lock().unwrap().is_empty(), "mark は呼ばれない");
    assert_eq!(s.starts.load(Ordering::SeqCst), 1);
}

// RHL-AT-01
#[test]
fn next_execution_with_grant_calls_start_again_and_ignores_leaked_value() {
    for audited in [false, true] {
        let s = setup();
        let mut ctx = EmbeddingContext::new(&s.engine);
        first_execution(&s, audited, &mut ctx);
        let outcome = run(
            &s.engine,
            audited,
            SCRIPT,
            &mut ctx,
            request(plain_clock(), None, true),
        );
        assert!(
            matches!(outcome, EmbeddingOutcome::Completed { .. }),
            "audited={audited}: {outcome:?}"
        );
        assert_eq!(s.starts.load(Ordering::SeqCst), 2, "start は改めて呼ばれる");
        assert_eq!(*s.marks.lock().unwrap(), vec![7], "42 を受け取らない");
    }
}

// RHL-AT-02
#[test]
fn next_execution_without_grant_is_capability_error_and_catchable() {
    for audited in [false, true] {
        // 新しい context で fetch を grant せずに呼んだときの error。
        let fresh = setup();
        let mut fresh_ctx = EmbeddingContext::new(&fresh.engine);
        let expected = run(
            &fresh.engine,
            audited,
            SCRIPT,
            &mut fresh_ctx,
            request(plain_clock(), None, false),
        );
        let expected_code = match &expected {
            EmbeddingOutcome::RuntimeError { error, .. } => error.code,
            other => panic!("RuntimeError を期待: {other:?}"),
        };

        let s = setup();
        let mut ctx = EmbeddingContext::new(&s.engine);
        first_execution(&s, audited, &mut ctx);
        let outcome = run(
            &s.engine,
            audited,
            SCRIPT,
            &mut ctx,
            request(plain_clock(), None, false),
        );
        match &outcome {
            EmbeddingOutcome::RuntimeError { error, .. } => {
                assert_eq!(error.code, expected_code, "audited={audited}")
            }
            other => panic!("audited={audited}: RuntimeError を期待: {other:?}"),
        }
        assert_eq!(s.starts.load(Ordering::SeqCst), 1, "start は呼ばれない");
        assert!(s.marks.lock().unwrap().is_empty(), "mark は呼ばれない");

        // try/catch で包んだ 2 回目は catch の本体へ入る。
        let s = setup();
        let mut ctx = EmbeddingContext::new(&s.engine);
        first_execution(&s, audited, &mut ctx);
        let outcome = run(
            &s.engine,
            audited,
            CATCH_SCRIPT,
            &mut ctx,
            request(plain_clock(), None, false),
        );
        assert!(
            matches!(outcome, EmbeddingOutcome::Completed { .. }),
            "audited={audited}: {outcome:?}"
        );
        assert_eq!(s.starts.load(Ordering::SeqCst), 1);
        assert_eq!(*s.marks.lock().unwrap(), vec![0], "catch の本体だけ");
    }
}
