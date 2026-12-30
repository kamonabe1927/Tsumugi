//! Phase 6 B-1: AuditBackpressure yield/resume の統合テスト（opt-in）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §10（sink 契約・poll resume）/ §10.2
//! （backpressure・BackpressureDeadline）/ §8（emission 順序）と、B-0 設計
//! （`.agents/tasks/audit-backpressure-yield/design-b0.md` §5 層分離 / §6.3 B-1 scope）。
//!
//! sink が `Pending` を返すと execution が実際に `Yielded(AuditBackpressure)` へ遷移し、ack で
//! `Resumed{previous_reason: AuditBackpressure}` へ resume することを envelope 列で固定する。
//! 既存 `tests/audit_yield_resume.rs` / `tests/audit_core.rs` の流儀（EmbeddingEngine builder +
//! audit_sink + snapshot）に倣い、crate root の公開型だけを使う。既存テストは無改変で緑のまま。
//!
//! 後半は audit-facade-backpressure-pair の受入基準 FBP-AT-01〜04（組は 1 回の配送につき高々 1 組、
//! Started の `Pending`、待ちの順）を tree と VM の両方で確かめる。FBP-AT-05 は `tests/vm_parity.rs`。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tsumugi::{
    AuditEnvelope, AuditEvent, AuditFailure, AuditSink, AuditYieldReason, AuditedOutcome,
    BudgetConfig, CapabilitySet, CompileOptions, EmbeddingContext, EmbeddingEngine,
    EmbeddingOutcome, EmbeddingRequest, ExecutionId, FakeClock, LinkRequest, MonotonicClock,
    MonotonicInstant, ScriptedAuditSink, ScriptedResponse, Source, SourceId,
};

// -----------------------------------------------------------------------------
// ヘルパ（audit_yield_resume.rs と同形）
// -----------------------------------------------------------------------------

/// 複数 slice に跨る純粋計算スクリプト（capability 不要・外部出力なし）。
const LOOP_SCRIPT: &str =
    "let total = 0\nlet i = 0\nwhile i < 30\n    total = total + i\n    i = i + 1\nend\n";

fn source(id: &str, text: &'static str) -> Source<'static> {
    Source::new(SourceId::new(id).expect("valid source id"), text)
}

fn compile(
    engine: &EmbeddingEngine,
    id: &str,
    text: &'static str,
) -> tsumugi::EmbeddingCompiledScript {
    engine
        .compile(
            source(id, text),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile")
}

fn link_request() -> LinkRequest {
    let clock = FakeClock::new();
    let budget = BudgetConfig::standard(&clock).expect("standard budget");
    LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        CapabilitySet::empty(),
        budget,
    )
}

fn run_request(id: u128) -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
        .with_capabilities(CapabilitySet::empty())
}

fn yield_resume_events(envelopes: &[AuditEnvelope]) -> Vec<&AuditEvent> {
    envelopes
        .iter()
        .map(|e| &e.event)
        .filter(|e| matches!(e, AuditEvent::Yielded { .. } | AuditEvent::Resumed { .. }))
        .collect()
}

// -----------------------------------------------------------------------------
// (a) Pending -> Ack: Yielded(AuditBackpressure) -> Resumed(AuditBackpressure) 交互
// -----------------------------------------------------------------------------

#[test]
fn backpressure_emits_alternating_yielded_resumed_with_shared_poll_index() {
    // 小 slice fuel で SliceFuel yield も混ぜつつ、2 番目の submit で backpressure を起こす。
    // plan: [AckCorrect(=Started), PendingThenAck{2}] → Started は Ack、2 番目に配送される
    // envelope で 2 回 Pending → 再送 Ack。以降 tail(AckCorrect)。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect,
        ScriptedResponse::PendingThenAck { pending_times: 2 },
    ]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .audit_slice_fuel(16)
        .build()
        .expect("build");

    let script = compile(&engine, "m", LOOP_SCRIPT);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, run_request(7));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "backpressure を挟んでも最終的に Completed: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    // 不変条件: 先頭 Started / 末尾 Terminal / sequence 0 始まり gap なし（§8 規則1/9）。
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
    assert_eq!(envelopes[0].sequence, 0);
    for (i, env) in envelopes.iter().enumerate() {
        assert_eq!(env.sequence as usize, i, "sequence は 0 始まり gap なし");
    }
    assert!(matches!(
        envelopes.last().expect("non-empty").event,
        AuditEvent::Terminal { .. }
    ));

    // 少なくとも 1 組の AuditBackpressure Yielded/Resumed が出ている。
    let backpressure_yields = envelopes
        .iter()
        .filter(|e| {
            matches!(
                &e.event,
                AuditEvent::Yielded {
                    reason: AuditYieldReason::AuditBackpressure,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        backpressure_yields, 1,
        "PendingThenAck で backpressure yield がちょうど 1 回"
    );

    // Yielded/Resumed の pair 整合（nesting 対応）と poll_index 単調を検証する。
    //
    // backpressure は SliceFuel yield の event 配送中に起きうるため、外側 SliceFuel yield が
    // まだ resume していない状態で内側 backpressure yield がネストしうる（Y_outer, Y_inner,
    // R_inner, R_outer）。したがって「flat な交互」ではなく LIFO（stack）で pair を突き合わせる:
    // - 各 Yielded は poll_index を厳密単調増加で発番する（単一カウンタ）。
    // - 各 Resumed は stack 先頭（直近の未 resume Yielded）と reason/poll_index が一致する。
    let yr = yield_resume_events(&envelopes);
    let mut stack: Vec<(AuditYieldReason, u64)> = Vec::new();
    let mut max_poll_index: Option<u64> = None;
    let mut saw_backpressure_pair = false;
    for ev in &yr {
        match ev {
            AuditEvent::Yielded {
                reason, poll_index, ..
            } => {
                if let Some(prev) = max_poll_index {
                    assert!(
                        *poll_index > prev,
                        "poll_index は Yielded ごとに厳密単調: {poll_index} > {prev}"
                    );
                }
                max_poll_index = Some(*poll_index);
                stack.push((reason.clone(), *poll_index));
            }
            AuditEvent::Resumed {
                previous_reason,
                poll_index,
                ..
            } => {
                let (open_reason, open_index) = stack
                    .pop()
                    .expect("Resumed には対応する未 resume の Yielded がある");
                assert_eq!(
                    *previous_reason, open_reason,
                    "Resumed.previous_reason は stack 先頭 Yielded.reason と一致"
                );
                assert_eq!(
                    *poll_index, open_index,
                    "Resumed は pair の Yielded と同じ poll_index"
                );
                if *previous_reason == AuditYieldReason::AuditBackpressure {
                    saw_backpressure_pair = true;
                }
            }
            other => panic!("yield/resume 以外が混入: {other:?}"),
        }
    }
    assert!(
        stack.is_empty(),
        "全 Yielded が Resumed と pair になる: {stack:?}"
    );
    assert!(
        saw_backpressure_pair,
        "AuditBackpressure の Yielded->Resumed pair が観測されるはず"
    );
}

// -----------------------------------------------------------------------------
// (b) 単一 slice でも backpressure が立ち、resume して Completed に至る
// -----------------------------------------------------------------------------

#[test]
fn backpressure_on_single_slice_run_resumes_to_completed() {
    // 既定 slice fuel（SliceFuel yield なし）。BudgetCharged の配送で 1 回 backpressure させる。
    // plan: [AckCorrect(Started), PendingThenAck{1}] → 2 番目の envelope で 1 回 Pending→Ack。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect,
        ScriptedResponse::PendingThenAck { pending_times: 1 },
    ]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");

    let script = compile(&engine, "m", LOOP_SCRIPT);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, run_request(8));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "backpressure 後に resume して Completed: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    let backpressure_pairs = envelopes
        .iter()
        .filter(|e| {
            matches!(
                &e.event,
                AuditEvent::Yielded {
                    reason: AuditYieldReason::AuditBackpressure,
                    ..
                }
            )
        })
        .count();
    assert_eq!(backpressure_pairs, 1, "1 回 backpressure して resume");
    // 対になる Resumed(AuditBackpressure) が存在する。
    assert!(envelopes.iter().any(|e| matches!(
        &e.event,
        AuditEvent::Resumed {
            previous_reason: AuditYieldReason::AuditBackpressure,
            ..
        }
    )));
}

// -----------------------------------------------------------------------------
// (c) 永続 Pending -> deadline -> BackpressureDeadline（script の Deadline より優先）
// -----------------------------------------------------------------------------

/// `now()` を呼ぶたびに `tick_ns` だけ進む clock（budget 構築時の最初の呼び出しは 0 を返す）。
///
/// backpressure resend loop は各ステップで `checkpoint_deadline()` を呼ぶため、十分な回数で
/// `config.deadline`（= 作成時 now + 30 s）を超え、永続 Pending が BackpressureDeadline へ
/// 落ちることを決定的に検証できる（単一 thread でも clock が進む）。
struct AutoAdvanceClock {
    clock_id: u64,
    now_ns: AtomicU64,
    tick_ns: u64,
}

impl AutoAdvanceClock {
    fn new(tick_ns: u64) -> Self {
        // FakeClock と同じ clock_id 採番規則へ乗るよう、FakeClock から id を借りる。
        let seed = FakeClock::new();
        Self {
            clock_id: seed.clock_id(),
            now_ns: AtomicU64::new(0),
            tick_ns,
        }
    }
}

impl MonotonicClock for AutoAdvanceClock {
    fn clock_id(&self) -> u64 {
        self.clock_id
    }
    fn now(&self) -> MonotonicInstant {
        let prev = self.now_ns.fetch_add(self.tick_ns, Ordering::Relaxed);
        self.instant_at(prev)
    }
}

#[test]
fn persistent_pending_yields_backpressure_deadline_not_success() {
    // 永続 Pending で、resend ごとに進む clock が 30 s deadline を超え BackpressureDeadline。
    // plan: [AckCorrect(Started), PendingForever] → Started は Ack、次の envelope で永続 Pending。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect,
        ScriptedResponse::PendingForever,
    ]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");

    let script = compile(&engine, "m", LOOP_SCRIPT);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    // 1 tick = 1 s。deadline は作成時 now + 30 s なので ~30 resend で超える（有限・決定的）。
    let clock: Arc<dyn MonotonicClock> = Arc::new(AutoAdvanceClock::new(1_000_000_000));
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    let request = EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(9u128.try_into().expect("nonzero")))
        .with_capabilities(CapabilitySet::empty());

    let audited = engine.run_audited(&linked, &mut ctx, request);
    // success（Completed）ではなく、audit 由来の BackpressureDeadline で fail-closed。
    match &audited {
        AuditedOutcome::AuditFailed { failure, .. } => {
            assert_eq!(
                *failure,
                AuditFailure::BackpressureDeadline,
                "永続 Pending は BackpressureDeadline（§10.2、script Deadline より優先）"
            );
        }
        other => panic!("AuditFailed(BackpressureDeadline) を期待したが {other:?}"),
    }
    assert!(
        audited.outcome().is_none(),
        "backpressure deadline は success な outcome を持たない"
    );
}

// -----------------------------------------------------------------------------
// (d) backpressure なし実行の envelope 列は、常に Ack する sink と完全一致（回帰）
// -----------------------------------------------------------------------------

#[test]
fn zero_pending_matches_always_ack_envelope_sequence() {
    // (i) ScriptedAuditSink を PendingThenAck{0}（= 即 Ack）で回す。
    let scripted = Arc::new(ScriptedAuditSink::new([ScriptedResponse::PendingThenAck {
        pending_times: 0,
    }]));
    let engine_a = EmbeddingEngine::builder()
        .audit_sink(scripted.clone() as Arc<dyn AuditSink>)
        .audit_slice_fuel(16)
        .build()
        .expect("build a");
    let script_a = compile(&engine_a, "m", LOOP_SCRIPT);
    let linked_a = engine_a.link(&script_a, link_request()).expect("link a");
    let mut ctx_a = EmbeddingContext::new(&engine_a);
    let audited_a = engine_a.run_audited(&linked_a, &mut ctx_a, run_request(21));
    assert!(matches!(
        audited_a.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    // (ii) 常に Ack する InMemoryAuditSink。
    let in_memory = Arc::new(tsumugi::InMemoryAuditSink::new());
    let engine_b = EmbeddingEngine::builder()
        .audit_sink(in_memory.clone() as Arc<dyn AuditSink>)
        .audit_slice_fuel(16)
        .build()
        .expect("build b");
    let script_b = compile(&engine_b, "m", LOOP_SCRIPT);
    let linked_b = engine_b.link(&script_b, link_request()).expect("link b");
    let mut ctx_b = EmbeddingContext::new(&engine_b);
    let audited_b = engine_b.run_audited(&linked_b, &mut ctx_b, run_request(21));
    assert!(matches!(
        audited_b.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    // backpressure が一度も起きない実行では envelope 列（event 種別列）が一致する。
    let a: Vec<_> = scripted.snapshot();
    let b: Vec<_> = in_memory.snapshot();
    assert_eq!(a.len(), b.len(), "envelope 件数が一致");
    for (ea, eb) in a.iter().zip(b.iter()) {
        assert_eq!(ea.sequence, eb.sequence, "sequence 一致");
        assert_eq!(
            std::mem::discriminant(&ea.event),
            std::mem::discriminant(&eb.event),
            "event 種別列が一致（backpressure なしでは AuditBackpressure は出ない）"
        );
    }
    // AuditBackpressure は 1 件も出ない。
    assert!(!a.iter().any(|e| matches!(
        &e.event,
        AuditEvent::Yielded {
            reason: AuditYieldReason::AuditBackpressure,
            ..
        }
    )));
}

// =============================================================================
// audit-facade-backpressure-pair（FBP-AT-01〜04）: tree と VM の両方
// =============================================================================

use std::collections::BTreeMap;
use std::num::NonZeroU128;
use std::sync::Mutex;

use tsumugi::audit::{AuditCompleter, new_audit_ticket};
use tsumugi::{
    AuditAck, AuditBudget, AuditSinkError, AuditSubmit, AuditTicket, AuditWaker, Backend,
    CancellationToken, EngineConfig, LanguageRevision, TerminalOutcome,
};

const BACKENDS: [Backend; 2] = [Backend::TreeWalk, Backend::VmExperimental];

/// ある sequence の最初の submit に返す応答。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Ack,
    Fail,
    /// `Pending`。同じ batch の再送で ack する（ticket には何も格納しない）。
    PendResend,
    /// `Pending`。返す ticket には ack を格納済みにする。
    PendAcked,
    /// `Pending`。返す ticket には別の execution の ack を格納済みにする。
    PendWrongAck,
    /// `Pending`。返す ticket には sink の error を格納済みにする。
    PendError,
    /// `Pending`。同じ batch の再送には `Failed` を返す。
    PendThenFail,
    /// `Pending`。同じ batch の再送には未送信 sequence の ack を返す。
    PendThenWrongAck,
    /// 何度再送しても `Pending`（ack しない）。
    PendForever,
}

/// ack 済みの ticket と再送で ack する 2 種（FBP-AT-01・02 の sink）。
const PENDING_KINDS: [Reply; 2] = [Reply::PendResend, Reply::PendAcked];

type OnFirstSubmit = Box<dyn Fn(&AuditEnvelope) + Send + Sync>;

/// 応答を event ごとに決める sink。submit の回数・ack した列・返した ticket を記録する。
struct ReplySink {
    reply: Box<dyn Fn(&AuditEnvelope) -> Reply + Send + Sync>,
    on_first_submit: OnFirstSubmit,
    /// sequence ごとの（envelope, submit の回数）。
    submits: Mutex<BTreeMap<u64, (AuditEnvelope, u64)>>,
    acked: Mutex<Vec<AuditEnvelope>>,
    completers: Mutex<Vec<AuditCompleter>>,
}

impl ReplySink {
    fn new(reply: impl Fn(&AuditEnvelope) -> Reply + Send + Sync + 'static) -> Self {
        Self {
            reply: Box::new(reply),
            on_first_submit: Box::new(|_| {}),
            submits: Mutex::default(),
            acked: Mutex::default(),
            completers: Mutex::default(),
        }
    }

    fn on_first_submit(mut self, hook: impl Fn(&AuditEnvelope) + Send + Sync + 'static) -> Self {
        self.on_first_submit = Box::new(hook);
        self
    }

    fn acked(&self) -> Vec<AuditEnvelope> {
        self.acked.lock().expect("acked").clone()
    }

    /// submit された envelope（sequence 順）と回数。
    fn submitted(&self) -> Vec<(AuditEnvelope, u64)> {
        self.submits
            .lock()
            .expect("submits")
            .values()
            .cloned()
            .collect()
    }

    /// 最後に返した空の ticket が取り消されているか。
    fn last_ticket_cancelled(&self) -> bool {
        self.completers
            .lock()
            .expect("completers")
            .last()
            .expect("空の ticket を返している")
            .is_cancelled()
    }

    fn empty_ticket(&self) -> AuditSubmit {
        let (ticket, completer) = new_audit_ticket();
        // 100 万回の再送でも溜め込まないよう、最後の 1 つだけ持つ。
        *self.completers.lock().expect("completers") = vec![completer];
        AuditSubmit::Pending(ticket)
    }
}

fn completed_ticket(result: Result<AuditAck, AuditSinkError>) -> AuditTicket {
    let (ticket, completer) = new_audit_ticket();
    completer.complete(result);
    ticket
}

impl AuditSink for ReplySink {
    fn submit(&self, batch: Arc<[AuditEnvelope]>, _waker: AuditWaker) -> AuditSubmit {
        let env = batch.last().expect("non-empty batch");
        let nth = {
            let mut submits = self.submits.lock().expect("submits");
            let entry = submits
                .entry(env.sequence)
                .or_insert_with(|| (env.clone(), 0));
            assert_eq!(&entry.0, env, "再送は同じ envelope");
            entry.1 += 1;
            entry.1
        };
        if nth == 1 {
            (self.on_first_submit)(env);
        }
        let ack = AuditAck {
            execution_id: env.execution_id,
            through_sequence: env.sequence,
        };
        let wrong = AuditAck {
            through_sequence: env.sequence + 1,
            ..ack
        };
        let record = || self.acked.lock().expect("acked").push(env.clone());
        match ((self.reply)(env), nth) {
            (Reply::Ack, _) => {
                record();
                AuditSubmit::Ack(ack)
            }
            (Reply::Fail, _) | (Reply::PendThenFail, 2..) => {
                AuditSubmit::Failed(AuditSinkError::Permanent)
            }
            (Reply::PendResend, 2..) => {
                record();
                AuditSubmit::Ack(ack)
            }
            (Reply::PendThenWrongAck, 2..) => AuditSubmit::Ack(wrong),
            (Reply::PendAcked, _) => {
                record();
                AuditSubmit::Pending(completed_ticket(Ok(ack)))
            }
            (Reply::PendWrongAck, _) => AuditSubmit::Pending(completed_ticket(Ok(AuditAck {
                execution_id: ExecutionId::new(NonZeroU128::MAX),
                ..ack
            }))),
            (Reply::PendError, _) => {
                AuditSubmit::Pending(completed_ticket(Err(AuditSinkError::Permanent)))
            }
            (Reply::PendResend | Reply::PendThenFail | Reply::PendThenWrongAck, _)
            | (Reply::PendForever, _) => self.empty_ticket(),
        }
    }
}

fn is_started(env: &AuditEnvelope) -> bool {
    matches!(env.event, AuditEvent::ExecutionStarted { .. })
}

fn is_terminal(env: &AuditEnvelope) -> bool {
    matches!(env.event, AuditEvent::Terminal { .. })
}

fn is_backpressure_yield(env: &AuditEnvelope) -> bool {
    matches!(
        env.event,
        AuditEvent::Yielded {
            reason: AuditYieldReason::AuditBackpressure,
            ..
        }
    )
}

fn is_backpressure_resume(env: &AuditEnvelope) -> bool {
    matches!(
        env.event,
        AuditEvent::Resumed {
            previous_reason: AuditYieldReason::AuditBackpressure,
            ..
        }
    )
}

fn count_backpressure(envelopes: &[AuditEnvelope]) -> usize {
    envelopes
        .iter()
        .filter(|e| is_backpressure_yield(e))
        .count()
}

/// 1 回の実行の条件。
#[derive(Clone)]
struct Setup {
    source: &'static str,
    slice_fuel: Option<u64>,
    queue_limit: Option<u64>,
    total_fuel: Option<u64>,
    clock: Arc<FakeClock>,
    token: CancellationToken,
}

impl Setup {
    fn new(source: &'static str) -> Self {
        Self {
            source,
            slice_fuel: None,
            queue_limit: None,
            total_fuel: None,
            clock: Arc::new(FakeClock::new()),
            token: CancellationToken::new(),
        }
    }
}

/// `now()` だけを grant した capability 集合（host call の source 用）。
fn clock_capabilities() -> CapabilitySet {
    CapabilitySet::builder()
        .clock(Arc::new(tsumugi::capability::FixedClock::new(
            NonZeroU128::MIN,
            std::time::SystemTime::UNIX_EPOCH,
        )))
        .expect("clock grant")
        .build()
}

fn build_engine(backend: Backend, sink: Arc<dyn AuditSink>, setup: &Setup) -> EmbeddingEngine {
    let mut builder = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(sink);
    if let Some(fuel) = setup.slice_fuel {
        builder = builder.audit_slice_fuel(fuel);
    }
    if let Some(max_pending_bytes) = setup.queue_limit {
        builder = builder.audit_budget_for_test(AuditBudget {
            max_pending_bytes,
            ..AuditBudget::default()
        });
    }
    builder.build().expect("build")
}

fn run_in(engine: &EmbeddingEngine, ctx: &mut EmbeddingContext, setup: &Setup) -> AuditedOutcome {
    let script = compile(engine, "m", setup.source);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut budget = BudgetConfig::standard(setup.clock.as_ref()).expect("standard budget");
    if let Some(fuel) = setup.total_fuel {
        budget.total_fuel = fuel;
    }
    let request =
        EmbeddingRequest::new(budget, Arc::clone(&setup.clock) as Arc<dyn MonotonicClock>)
            .expect("standard budget は同 domain")
            .with_execution_id(ExecutionId::new(NonZeroU128::new(41).expect("nonzero")))
            .with_capabilities(clock_capabilities())
            .cancellation(setup.token.clone());
    engine.run_audited(&linked, ctx, request)
}

fn run_setup(backend: Backend, sink: &Arc<ReplySink>, setup: &Setup) -> AuditedOutcome {
    let engine = build_engine(backend, Arc::clone(sink) as Arc<dyn AuditSink>, setup);
    let mut ctx = EmbeddingContext::new(&engine);
    run_in(&engine, &mut ctx, setup)
}

/// Started が先頭・Terminal が最後・欠番なしで、yield の組が入れ子（LIFO）で対応する。
fn assert_well_formed(label: &str, envelopes: &[AuditEnvelope]) {
    assert!(is_started(&envelopes[0]), "{label}: 先頭は Started");
    assert!(
        is_terminal(envelopes.last().expect("non-empty")),
        "{label}: 最後は Terminal"
    );
    assert_eq!(envelopes.iter().filter(|e| is_terminal(e)).count(), 1);
    let mut open = Vec::new();
    for (i, env) in envelopes.iter().enumerate() {
        assert_eq!(env.sequence as usize, i, "{label}: 欠番なし");
        match &env.event {
            AuditEvent::Yielded {
                reason, poll_index, ..
            } => open.push((reason.clone(), *poll_index)),
            AuditEvent::Resumed {
                previous_reason,
                poll_index,
                ..
            } => assert_eq!(
                open.pop(),
                Some((previous_reason.clone(), *poll_index)),
                "{label}: 組は LIFO で対応する"
            ),
            _ => {}
        }
    }
    assert!(open.is_empty(), "{label}: 開いたままの組は無い");
}

/// sink 由来の組を除き、`sequence`・`poll_index` を落とした event の列。sink 由来の組は、対の
/// `Resumed` が次の slice の先頭でなく同じ区切りの中に来る `AuditBackpressure` で、queue の上限の
/// 無い実行では `AuditBackpressure` の組すべてである。
fn without_backpressure(envelopes: &[AuditEnvelope]) -> Vec<AuditEvent> {
    envelopes
        .iter()
        .filter(|e| !is_backpressure_yield(e) && !is_backpressure_resume(e))
        .map(|e| {
            let mut event = e.event.clone();
            if let AuditEvent::Yielded { poll_index, .. } | AuditEvent::Resumed { poll_index, .. } =
                &mut event
            {
                *poll_index = 0;
            }
            event
        })
        .collect()
}

/// `Pending` を返さない列から、送る event のあった配送の区切り（Started・Terminal 自身を除く）を数える。
/// slice の区切りは `Yielded` で終わり、terminal の区切りはその後（Terminal の前）に event があれば 1 つ。
fn delivery_boundaries(baseline: &[AuditEnvelope]) -> usize {
    let yields = baseline
        .iter()
        .filter(|e| matches!(e.event, AuditEvent::Yielded { .. }))
        .count();
    let before_terminal = &baseline[baseline.len() - 2];
    let terminal_boundary = !is_started(before_terminal)
        && !matches!(before_terminal.event, AuditEvent::Yielded { .. });
    yields + usize::from(terminal_boundary)
}

// -----------------------------------------------------------------------------
// FBP-AT-01: 1 回の配送に高々 1 組
// -----------------------------------------------------------------------------

#[test]
fn fbp_at_01_at_most_one_pair_per_delivery() {
    let cases = [
        ("let", "let a = 1\n", None),
        (
            "while",
            "let i = 0\nwhile i < 5\n    i = i + 1\nend\n",
            Some(4),
        ),
        ("host_call", "let a = now()\nlet b = now()\n", None),
        (
            "host_call_slices",
            "let a = now()\nlet b = now()\n",
            Some(1),
        ),
        ("runtime_error", "let a = 1\nlet b = [1][5]\n", None),
    ];
    for (name, source, slice_fuel) in cases {
        for backend in BACKENDS {
            // budget の deadline の clock_id まで揃うよう、同じ clock を使う。
            let setup = Setup {
                slice_fuel,
                ..Setup::new(source)
            };
            let ack = Arc::new(ReplySink::new(|_| Reply::Ack));
            let expected = run_setup(backend, &ack, &setup);
            let baseline = ack.acked();
            assert_eq!(count_backpressure(&baseline), 0);
            if name.starts_with("host_call") {
                assert!(
                    baseline
                        .iter()
                        .any(|e| matches!(e.event, AuditEvent::HostCallFinished { .. })),
                    "host call の event がある"
                );
            }
            let boundaries = delivery_boundaries(&baseline);
            assert!(boundaries >= if slice_fuel.is_some() { 2 } else { 1 });
            for kind in PENDING_KINDS {
                let label = format!("{name} {backend:?} {kind:?}");
                let sink = Arc::new(ReplySink::new(move |env| {
                    if is_started(env) { Reply::Ack } else { kind }
                }));
                let outcome = run_setup(backend, &sink, &setup);
                assert_eq!(
                    format!("{outcome:?}"),
                    format!("{expected:?}"),
                    "{label}: outcome"
                );
                let envelopes = sink.acked();
                assert_well_formed(&label, &envelopes);
                assert_eq!(
                    count_backpressure(&envelopes),
                    boundaries,
                    "{label}: 組の数"
                );
                assert_eq!(
                    without_backpressure(&envelopes),
                    without_backpressure(&baseline),
                    "{label}: 組を除いた列"
                );
            }
        }
    }
}

// -----------------------------------------------------------------------------
// FBP-AT-02: queue の上限の yield の区切り
// -----------------------------------------------------------------------------

#[test]
fn fbp_at_02_queue_limit_yield_is_the_pair_of_its_delivery() {
    let source = "let i = 0\nwhile i < 6\n    let t = now()\n    i = i + 1\nend\n";
    for backend in BACKENDS {
        for limit in [0, 400, 1000] {
            let setup = Setup {
                queue_limit: Some(limit),
                ..Setup::new(source)
            };
            let ack = Arc::new(ReplySink::new(|_| Reply::Ack));
            let expected = run_setup(backend, &ack, &setup);
            let baseline = ack.acked();
            // sink が常に ack するので、この列の組はどれも queue の上限の yield。
            let queue_yields = count_backpressure(&baseline);
            assert!(
                queue_yields >= 1,
                "{backend:?} {limit}: queue の上限に達する"
            );
            for kind in PENDING_KINDS {
                let label = format!("limit {limit} {backend:?} {kind:?}");
                let sink = Arc::new(ReplySink::new(move |env| {
                    if is_started(env) { Reply::Ack } else { kind }
                }));
                let outcome = run_setup(backend, &sink, &setup);
                assert_eq!(format!("{outcome:?}"), format!("{expected:?}"), "{label}");
                let envelopes = sink.acked();
                assert_well_formed(&label, &envelopes);
                // terminal の区切りの 1 組だけが増える。
                assert_eq!(count_backpressure(&envelopes), queue_yields + 1, "{label}");
                // 増えた組は最後の組で、それを除いた列は queue の上限の yield を含めて一致する。
                let last = envelopes
                    .iter()
                    .rposition(is_backpressure_yield)
                    .expect("terminal の区切りの組");
                assert!(is_backpressure_resume(&envelopes[last + 1]), "{label}");
                let events = |envs: &[AuditEnvelope]| -> Vec<AuditEvent> {
                    envs.iter().map(|e| e.event.clone()).collect()
                };
                let mut rest = envelopes.clone();
                rest.drain(last..=last + 1);
                assert_eq!(events(&rest), events(&baseline), "{label}: 残りの列");
            }
        }
    }
}

// -----------------------------------------------------------------------------
// FBP-AT-03: Started の Pending
// -----------------------------------------------------------------------------

/// Started の直後に組が 1 組あることを確かめ、組の後の列を返す。
fn after_started_pair<'a>(label: &str, envelopes: &'a [AuditEnvelope]) -> &'a [AuditEnvelope] {
    assert_well_formed(label, envelopes);
    assert!(
        is_backpressure_yield(&envelopes[1]),
        "{label}: {envelopes:#?}"
    );
    assert!(
        is_backpressure_resume(&envelopes[2]),
        "{label}: {envelopes:#?}"
    );
    &envelopes[3..]
}

#[test]
fn fbp_at_03_started_pending_waits_and_places_one_pair_before_link() {
    for backend in BACKENDS {
        for kind in PENDING_KINDS {
            // (名前, 条件, link の段で失敗するか)。fuel 1 は link の段の課金で尽きる。
            let cases = [
                ("completed", Setup::new("let a = 1\n"), false),
                (
                    "link_failure",
                    Setup {
                        total_fuel: Some(1),
                        ..Setup::new("let a = 1\nlet b = 2\nlet c = 3\n")
                    },
                    true,
                ),
            ];
            for (name, setup, link_fails) in cases {
                let ack = Arc::new(ReplySink::new(|_| Reply::Ack));
                let expected = run_setup(backend, &ack, &setup);
                assert_eq!(
                    matches!(
                        expected.outcome(),
                        Some(EmbeddingOutcome::BudgetExceeded { .. })
                    ),
                    link_fails,
                    "{expected:?}"
                );
                assert_eq!(
                    matches!(expected.outcome(), Some(EmbeddingOutcome::Completed { .. })),
                    !link_fails
                );
                // Started だけが Pending: 組は Started の直後の 1 組だけ。
                let label = format!("{name} {backend:?} {kind:?}");
                let sink = Arc::new(ReplySink::new(move |env| {
                    if is_started(env) { kind } else { Reply::Ack }
                }));
                let outcome = run_setup(backend, &sink, &setup);
                assert_eq!(format!("{outcome:?}"), format!("{expected:?}"), "{label}");
                let envelopes = sink.acked();
                let rest = after_started_pair(&label, &envelopes);
                assert_eq!(count_backpressure(rest), 0, "{label}");
                assert_eq!(
                    without_backpressure(&envelopes),
                    without_backpressure(&ack.acked()),
                    "{label}"
                );
                // 組の event 自身も Pending: Started の組は増えず、terminal の区切りに 1 組入るだけ。
                let label = format!("{label} all");
                let sink = Arc::new(ReplySink::new(move |_| kind));
                let outcome = run_setup(backend, &sink, &setup);
                assert_eq!(format!("{outcome:?}"), format!("{expected:?}"), "{label}");
                let envelopes = sink.acked();
                let rest = after_started_pair(&label, &envelopes);
                assert_eq!(count_backpressure(rest), delivery_boundaries(&ack.acked()));
            }
        }
        // pre-cancel: ack 済みの ticket なら待ちを終えず、組を置いてから Terminal(Cancelled)。
        for reply_all in [false, true] {
            let label = format!("pre-cancel {backend:?} all={reply_all}");
            let setup = Setup::new("let a = 1\n");
            setup.token.cancel();
            let sink = Arc::new(ReplySink::new(move |env| {
                if reply_all || is_started(env) {
                    Reply::PendAcked
                } else {
                    Reply::Ack
                }
            }));
            let outcome = run_setup(backend, &sink, &setup);
            assert!(
                matches!(outcome.outcome(), Some(EmbeddingOutcome::Cancelled { .. })),
                "{label}: {outcome:?}"
            );
            let envelopes = sink.acked();
            assert_eq!(after_started_pair(&label, &envelopes).len(), 1, "{label}");
        }
    }
}

/// Started の ack を得られなかった実行: `Terminal(AuditFailure)` を 1 回だけ submit し、script は進まない。
fn assert_started_failed(
    label: &str,
    backend: Backend,
    sink: &Arc<ReplySink>,
    setup: &Setup,
    expected: AuditFailure,
) {
    let engine = build_engine(backend, Arc::clone(sink) as Arc<dyn AuditSink>, setup);
    let mut ctx = EmbeddingContext::new(&engine);
    match run_in(&engine, &mut ctx, setup) {
        AuditedOutcome::AuditFailed { withheld, failure } => {
            assert_eq!(withheld, TerminalOutcome::AuditFailure, "{label}");
            assert_eq!(failure, expected, "{label}");
        }
        other => panic!("{label}: AuditFailed を期待: {other:?}"),
    }
    let submitted = sink.submitted();
    assert_eq!(submitted.len(), 2, "{label}: Started と Terminal だけ");
    assert!(is_started(&submitted[0].0));
    assert!(
        matches!(
            submitted[1].0.event,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                ..
            }
        ),
        "{label}"
    );
    assert_eq!(submitted[1].1, 1, "{label}: Terminal の submit は 1 回");
}

#[test]
fn fbp_at_03_started_wait_without_ack_fails_closed() {
    for backend in BACKENDS {
        // cancel・deadline: 待ちの途中で立つと、ticket を取り消して BackpressureDeadline。
        for by_cancel in [true, false] {
            let label = format!("{backend:?} cancel={by_cancel}");
            let setup = Setup::new("let a = 1\n");
            let (token, clock) = (setup.token.clone(), Arc::clone(&setup.clock));
            let sink = Arc::new(
                ReplySink::new(|env| {
                    if is_started(env) {
                        Reply::PendForever
                    } else {
                        Reply::Ack
                    }
                })
                .on_first_submit(move |env| {
                    if is_started(env) {
                        if by_cancel {
                            token.cancel();
                        } else {
                            clock.advance(u64::MAX / 2);
                        }
                    }
                }),
            );
            assert_started_failed(
                &label,
                backend,
                &sink,
                &setup,
                AuditFailure::BackpressureDeadline,
            );
            assert_eq!(sink.submitted()[0].1, 1, "{label}: 立っていれば再送しない");
            assert!(sink.last_ticket_cancelled(), "{label}: ticket を取り消す");
        }
        // 待ちの中の Failed・不正な ack（再送への応答と ticket の中身）は Sink。
        for reply in [
            Reply::PendThenFail,
            Reply::PendThenWrongAck,
            Reply::PendWrongAck,
            Reply::PendError,
        ] {
            let sink = Arc::new(ReplySink::new(move |env| {
                if is_started(env) { reply } else { Reply::Ack }
            }));
            let setup = Setup::new("let a = 1\n");
            let label = format!("{backend:?} {reply:?}");
            assert_started_failed(&label, backend, &sink, &setup, AuditFailure::Sink);
        }
    }
    // 再送の上限: cancel も deadline も立たなくても待ちは終わる（待ちは backend によらない）。
    let sink = Arc::new(ReplySink::new(|env| {
        if is_started(env) {
            Reply::PendForever
        } else {
            Reply::Ack
        }
    }));
    assert_started_failed(
        "resend limit",
        Backend::TreeWalk,
        &sink,
        &Setup::new("let a = 1\n"),
        AuditFailure::BackpressureDeadline,
    );
    assert!(sink.last_ticket_cancelled());
}

/// Started の組の配送が失敗したら `withheld: Cancelled` で終わり、script は進まず、context は使い続けられる。
#[test]
fn fbp_at_03_failed_started_pair_stops_before_script() {
    for backend in BACKENDS {
        for pre_cancel in [false, true] {
            let label = format!("{backend:?} pre_cancel={pre_cancel}");
            // 1 回目の実行の組（sequence 1）だけを Failed にする。
            let failed = std::sync::atomic::AtomicBool::new(false);
            let sink = Arc::new(ReplySink::new(move |env| {
                if is_started(env) {
                    Reply::PendAcked
                } else if is_backpressure_yield(env) && !failed.swap(true, Ordering::Relaxed) {
                    Reply::Fail
                } else {
                    Reply::Ack
                }
            }));
            let setup = Setup::new("let a = 1\n");
            if pre_cancel {
                setup.token.cancel();
            }
            let engine = build_engine(backend, Arc::clone(&sink) as Arc<dyn AuditSink>, &setup);
            let mut ctx = EmbeddingContext::new(&engine);
            match run_in(&engine, &mut ctx, &setup) {
                AuditedOutcome::AuditFailed { withheld, failure } => {
                    assert_eq!(withheld, TerminalOutcome::Cancelled, "{label}");
                    assert_eq!(failure, AuditFailure::Sink, "{label}");
                }
                other => panic!("{label}: AuditFailed を期待: {other:?}"),
            }
            assert_eq!(
                sink.submitted().len(),
                2,
                "{label}: Started と Yielded だけ"
            );
            // `a` は定義されていない（同じ sink は sequence を使い回せないので、列は見ない）。
            sink.submits.lock().expect("submits").clear();
            let probe = run_in(&engine, &mut ctx, &Setup::new("let b = a\n"));
            assert!(
                matches!(probe.outcome(), Some(EmbeddingOutcome::RuntimeError { .. })),
                "{label}: {probe:?}"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// FBP-AT-04: 待ちでは ack を先に見る
// -----------------------------------------------------------------------------

/// Started の次の event の最初の submit で cancel（か deadline）を立てる sink。
fn stop_after_started(
    setup: &Setup,
    by_cancel: bool,
    reply: impl Fn(&AuditEnvelope) -> Reply + Send + Sync + 'static,
) -> Arc<ReplySink> {
    let (token, clock) = (setup.token.clone(), Arc::clone(&setup.clock));
    Arc::new(ReplySink::new(reply).on_first_submit(move |env| {
        if env.sequence == 1 {
            if by_cancel {
                token.cancel();
            } else {
                clock.advance(u64::MAX / 2);
            }
        }
    }))
}

#[test]
fn fbp_at_04_ack_wins_over_cancel_and_deadline() {
    const LOOP: &str = "let i = 0\nwhile i < 50\n    i = i + 1\nend\n";
    for backend in BACKENDS {
        for by_cancel in [true, false] {
            // slice の途中で立つと次の slice の checkpoint が止める。1 slice で終わる script では
            // 最初の配送が完了の後なので Completed のまま。
            for slice_fuel in [Some(4), None] {
                let label = format!("{backend:?} cancel={by_cancel} slice={slice_fuel:?}");
                let setup = Setup {
                    slice_fuel,
                    ..Setup::new(LOOP)
                };
                let sink = stop_after_started(&setup, by_cancel, |env| {
                    if is_started(env) {
                        Reply::Ack
                    } else {
                        Reply::PendAcked
                    }
                });
                let outcome = run_setup(backend, &sink, &setup);
                let matched = match (slice_fuel, by_cancel) {
                    (None, _) => {
                        matches!(outcome.outcome(), Some(EmbeddingOutcome::Completed { .. }))
                    }
                    (Some(_), true) => {
                        matches!(outcome.outcome(), Some(EmbeddingOutcome::Cancelled { .. }))
                    }
                    (Some(_), false) => matches!(
                        outcome.outcome(),
                        Some(EmbeddingOutcome::DeadlineExceeded { .. })
                    ),
                };
                assert!(matched, "{label}: {outcome:?}");
                assert_well_formed(&label, &sink.acked());
            }
        }
    }
}

#[test]
fn fbp_at_04_stop_without_ack_ends_the_wait_without_resending() {
    for backend in BACKENDS {
        for by_cancel in [true, false] {
            let label = format!("{backend:?} cancel={by_cancel}");
            let setup = Setup::new("let a = 1\n");
            let sink = stop_after_started(&setup, by_cancel, |env| {
                if is_started(env) {
                    Reply::Ack
                } else {
                    Reply::PendForever
                }
            });
            match run_setup(backend, &sink, &setup) {
                AuditedOutcome::AuditFailed { failure, .. } => {
                    assert_eq!(failure, AuditFailure::BackpressureDeadline, "{label}");
                }
                other => panic!("{label}: AuditFailed を期待: {other:?}"),
            }
            let submitted = sink.submitted();
            assert_eq!(submitted.len(), 2, "{label}: 待ちに入った event まで");
            assert_eq!(submitted[1].1, 1, "{label}: 再送しない");
            assert!(sink.last_ticket_cancelled(), "{label}: ticket を取り消す");
        }
    }
}
