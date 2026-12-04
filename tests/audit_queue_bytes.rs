//! Phase 6 B-2: audit drain queue byte 会計の統合テスト（tree backend、opt-in）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §10.2（backpressure・queue 上限）/ §11（監査自体の
//! 予算）/ §8（emission 順序）と §14 Slice 5「B-2 実装スライス」（受入基準 B2-AT-01〜10）。
//!
//! queue 上限は test 専用 shim `EngineBuilder::audit_budget_for_test` で小さい
//! `max_pending_bytes` を注入して検証する。queue 上限による yield は sink `Pending` 由来と同じく
//! `AuditBackpressure` の `Yielded`/`Resumed` として記録されるので、常に Ack する sink を使うことで
//! 出てきた `AuditBackpressure` pair が queue 由来であることを特定する。B2-AT-07（既存テストの
//! 無改変緑）は既存の audit 系テストで、B2-AT-10（byte 計上の一致）は `src/audit.rs` /
//! `src/eval.rs` の unit test で担保する。

use std::collections::BTreeSet;
use std::num::NonZeroU128;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tsumugi::{
    AuditBudget, AuditEnvelope, AuditEvent, AuditFailure, AuditSink, AuditYieldReason,
    AuditedOutcome, BudgetConfig, CapabilitySet, CompileOptions, EmbeddingContext, EmbeddingEngine,
    EmbeddingOutcome, EmbeddingRequest, ExecutionId, FakeClock, FilesystemCapability,
    FilesystemRoot, FsOperation, LinkRequest, MonotonicClock, MonotonicInstant, MountName,
    OsDirectoryHandle, ScriptedAuditSink, ScriptedResponse, Source, SourceId, SymlinkPolicy,
};

// -----------------------------------------------------------------------------
// ヘルパ
// -----------------------------------------------------------------------------

/// host call 回数（各 write_file が host-call triple を 1 組出す）。
const ITERATIONS: usize = 20;

/// トップレベルのループから host call を多数行う script（B2-AT-01〜06・08）。
const TOP_LEVEL_LOOP: &str =
    "let i = 0\nwhile i < 20\n    write_file(\"@data/out.txt\", \"x\")\n    i = i + 1\nend\n";

/// 関数本体の中で host call を多数行う script（B2-AT-09）。`work()` の 1 文が返るまで
/// トップレベル境界に戻らないので、その間は queue 上限で yield できない。
const IN_FUNCTION_LOOP: &str = "fn work()\n    let i = 0\n    while i < 20\n        write_file(\"@data/out.txt\", \"x\")\n        i = i + 1\n    end\nend\nwork()\nlet done = 1\n";

/// B2-AT-01 等で使う queue 上限。host-call triple 数組ぶんで、20 反復の途中で複数回達する。
const SMALL_LIMIT: u64 = 2 * 1024;

/// 一意な一時 dir を作る（audit_hostcall.rs と同形）。
fn temp_dir(tag: &str) -> std::path::PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "tsg-audit-queue-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

/// 一時 dir を root に Read + Write + Create を grant した capability 集合。
fn fs_capabilities(base: &std::path::Path) -> CapabilitySet {
    let pid = NonZeroU128::new(1).expect("non-zero");
    let mut ops = BTreeSet::new();
    ops.insert(FsOperation::Read);
    ops.insert(FsOperation::Write);
    ops.insert(FsOperation::Create);
    let mount = MountName::new("data").expect("mount");
    let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let root = FilesystemRoot::new(mount, pid, ops, SymlinkPolicy::DenyAll, Arc::new(handle))
        .expect("root");
    let fs = FilesystemCapability::new(vec![root]).expect("fs");
    CapabilitySet::builder()
        .filesystem(fs)
        .expect("grant filesystem")
        .build()
}

/// `max_pending_bytes` だけを差し替えた audit budget。
fn queue_budget(max_pending_bytes: u64) -> AuditBudget {
    AuditBudget {
        max_pending_bytes,
        ..AuditBudget::default()
    }
}

fn engine_with(sink: Arc<dyn AuditSink>, budget: Option<AuditBudget>) -> EmbeddingEngine {
    let builder = EmbeddingEngine::builder().audit_sink(sink);
    let builder = match budget {
        Some(budget) => builder.audit_budget_for_test(budget),
        None => builder,
    };
    builder.build().expect("build")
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

fn request_with_clock(
    id: u128,
    capabilities: CapabilitySet,
    clock: Arc<dyn MonotonicClock>,
) -> EmbeddingRequest {
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
        .with_capabilities(capabilities)
}

/// script を監査付きで 1 回実行し、outcome と sink が受け取った envelope 列を返す。
fn run_with_clock(
    engine: &EmbeddingEngine,
    sink: &ScriptedAuditSink,
    script: &'static str,
    base: &std::path::Path,
    clock: Arc<dyn MonotonicClock>,
) -> (AuditedOutcome, Vec<AuditEnvelope>) {
    let compiled = engine
        .compile(
            Source::new(SourceId::new("m").expect("valid source id"), script),
            &CompileOptions {
                retain_source: true,
            },
        )
        .expect("compile");
    let linked = engine.link(&compiled, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(engine);
    let audited = engine.run_audited(
        &linked,
        &mut ctx,
        request_with_clock(7, fs_capabilities(base), clock),
    );
    (audited, sink.snapshot())
}

/// 常に Ack する sink と小さい queue 上限で script を実行する。
fn run_with_limit(
    script: &'static str,
    limit: Option<u64>,
    tag: &str,
) -> (AuditedOutcome, Vec<AuditEnvelope>) {
    let sink = Arc::new(ScriptedAuditSink::new([]));
    let engine = engine_with(sink.clone() as Arc<dyn AuditSink>, limit.map(queue_budget));
    let base = temp_dir(tag);
    let result = run_with_clock(&engine, &sink, script, &base, Arc::new(FakeClock::new()));
    let _ = std::fs::remove_dir_all(&base);
    result
}

fn assert_completed(audited: &AuditedOutcome) {
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "Completed を期待: {audited:?}"
    );
}

fn is_backpressure_yield(event: &AuditEvent) -> bool {
    matches!(
        event,
        AuditEvent::Yielded {
            reason: AuditYieldReason::AuditBackpressure,
            ..
        }
    )
}

fn backpressure_yield_count(envelopes: &[AuditEnvelope]) -> usize {
    envelopes
        .iter()
        .filter(|e| is_backpressure_yield(&e.event))
        .count()
}

/// sequence が 0 始まり gap・重複なし、先頭 Started・末尾 Terminal（§8 規則1/9）。
fn assert_sequence_integrity(envelopes: &[AuditEnvelope]) {
    assert!(matches!(
        envelopes.first().expect("non-empty").event,
        AuditEvent::ExecutionStarted { .. }
    ));
    for (i, env) in envelopes.iter().enumerate() {
        assert_eq!(env.sequence as usize, i, "sequence は 0 始まり gap なし");
    }
    assert!(matches!(
        envelopes.last().expect("non-empty").event,
        AuditEvent::Terminal { .. }
    ));
    let terminals = envelopes
        .iter()
        .filter(|e| matches!(e.event, AuditEvent::Terminal { .. }))
        .count();
    assert_eq!(terminals, 1, "Terminal はちょうど 1 件で最後（§8 規則9）");
}

/// host-call triple が `ITERATIONS` 組すべて揃い、operation_id が 0 始まりで連続する
/// （queue を捨てない・上書きしない、§10.2）。
fn assert_host_call_triples_complete(envelopes: &[AuditEnvelope]) {
    let mut started = Vec::new();
    let mut decisions = 0usize;
    let mut finished = Vec::new();
    for env in envelopes {
        match &env.event {
            AuditEvent::HostCallStarted { operation_id, .. } => started.push(*operation_id),
            AuditEvent::CapabilityDecision { .. } => decisions += 1,
            AuditEvent::HostCallFinished { operation_id, .. } => finished.push(*operation_id),
            _ => {}
        }
    }
    let expected: Vec<u64> = (0..ITERATIONS as u64).collect();
    assert_eq!(started, expected, "HostCallStarted が欠落・重複なく揃う");
    assert_eq!(finished, expected, "HostCallFinished が欠落・重複なく揃う");
    assert_eq!(decisions, ITERATIONS, "CapabilityDecision が欠落なく揃う");
}

/// Yielded/Resumed を LIFO で突き合わせ、pair が poll_index と reason を共有し、Yielded の
/// poll_index が厳密単調増加することを検証する（§8/§15.3）。queue 上限 yield の flush 中に sink
/// `Pending` が起きるとネストする（B-1 と同じ規律）。
fn assert_yield_pairs_lifo(envelopes: &[AuditEnvelope]) {
    let mut stack: Vec<(AuditYieldReason, u64)> = Vec::new();
    let mut last_poll_index: Option<u64> = None;
    for env in envelopes {
        match &env.event {
            AuditEvent::Yielded {
                reason, poll_index, ..
            } => {
                if let Some(prev) = last_poll_index {
                    assert!(*poll_index > prev, "Yielded の poll_index は厳密単調増加");
                }
                last_poll_index = Some(*poll_index);
                stack.push((reason.clone(), *poll_index));
            }
            AuditEvent::Resumed {
                previous_reason,
                poll_index,
                ..
            } => {
                let (reason, index) = stack.pop().expect("Resumed は対の Yielded の後に出る");
                assert_eq!(
                    previous_reason, &reason,
                    "Resumed.previous_reason は対の Yielded.reason と一致"
                );
                assert_eq!(*poll_index, index, "pair は poll_index を共有");
            }
            _ => {}
        }
    }
    assert!(stack.is_empty(), "全 Yielded が Resumed で閉じている");
}

// -----------------------------------------------------------------------------
// B2-AT-01: queue 上限で AuditBackpressure pair が出る（sink 即 Ack でも出る）
// -----------------------------------------------------------------------------

#[test]
fn b2_at_01_queue_limit_yields_backpressure_pair_even_with_immediate_ack() {
    let (audited, envelopes) = run_with_limit(TOP_LEVEL_LOOP, Some(SMALL_LIMIT), "at01");
    assert_completed(&audited);

    // sink は常に Ack するので、AuditBackpressure はすべて queue 上限由来。
    let yields = backpressure_yield_count(&envelopes);
    assert!(
        yields >= 2,
        "20 反復の途中で queue 上限に複数回達する: {yields} 回"
    );
    assert_yield_pairs_lifo(&envelopes);

    // sink 即 Ack ではネストしないので、各 Yielded の次の yield/resume event は対の Resumed。
    let yr: Vec<&AuditEvent> = envelopes
        .iter()
        .map(|e| &e.event)
        .filter(|e| matches!(e, AuditEvent::Yielded { .. } | AuditEvent::Resumed { .. }))
        .collect();
    for pair in yr.chunks(2) {
        match pair {
            [
                AuditEvent::Yielded {
                    reason: AuditYieldReason::AuditBackpressure,
                    poll_index: y,
                    ..
                },
                AuditEvent::Resumed {
                    previous_reason: AuditYieldReason::AuditBackpressure,
                    poll_index: r,
                    ..
                },
            ] => assert_eq!(y, r),
            other => panic!("Yielded/Resumed(AuditBackpressure) の交互を期待: {other:?}"),
        }
    }
}

// -----------------------------------------------------------------------------
// B2-AT-02: queue 上限到達時も event を捨てない・上書きしない
// -----------------------------------------------------------------------------

#[test]
fn b2_at_02_queue_limit_does_not_drop_or_overwrite_events() {
    let (audited, envelopes) = run_with_limit(TOP_LEVEL_LOOP, Some(SMALL_LIMIT), "at02");
    assert_completed(&audited);
    assert!(backpressure_yield_count(&envelopes) >= 1);
    assert_sequence_integrity(&envelopes);
    assert_host_call_triples_complete(&envelopes);
}

// -----------------------------------------------------------------------------
// B2-AT-03: §8 規則7/8/9
// -----------------------------------------------------------------------------

#[test]
fn b2_at_03_queue_yield_respects_rules_7_8_9() {
    let (audited, envelopes) = run_with_limit(TOP_LEVEL_LOOP, Some(SMALL_LIMIT), "at03");
    assert_completed(&audited);
    assert!(backpressure_yield_count(&envelopes) >= 1);
    // 規則9: Terminal が最後。
    assert_sequence_integrity(&envelopes);

    // 規則7: Yielded の後、対の Resumed までに BudgetCharged は出ない（この slice ぶんの
    // BudgetCharged は Yielded より前に flush 済み）。
    // 規則8: Yielded と対の Resumed の間に、次の work（host call）の event は出ない。
    let mut open_yield = false;
    for env in &envelopes {
        match &env.event {
            AuditEvent::Yielded { .. } => open_yield = true,
            AuditEvent::Resumed { .. } => open_yield = false,
            AuditEvent::BudgetCharged { .. } => {
                assert!(!open_yield, "規則7: BudgetCharged は Yielded より前に置く")
            }
            AuditEvent::HostCallStarted { .. }
            | AuditEvent::CapabilityDecision { .. }
            | AuditEvent::HostCallFinished { .. } => {
                assert!(!open_yield, "規則8: Resumed は次の work より前に置く")
            }
            _ => {}
        }
    }
}

// -----------------------------------------------------------------------------
// B2-AT-04: queue 上限 yield と sink Pending の重なり
// -----------------------------------------------------------------------------

#[test]
fn b2_at_04_queue_yield_and_sink_pending_nest_and_complete() {
    // 既定 slice fuel（u64::MAX）では最初の flush は queue 上限 yield の境界で起きる。
    // Started の次に配送される envelope（その flush の先頭）で sink が 2 回 Pending を返すので、
    // queue 由来の Yielded の内側に sink 由来の Yielded/Resumed がネストする。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect,
        ScriptedResponse::PendingThenAck { pending_times: 2 },
    ]));
    let engine = engine_with(
        sink.clone() as Arc<dyn AuditSink>,
        Some(queue_budget(SMALL_LIMIT)),
    );
    let base = temp_dir("at04");
    let (audited, envelopes) = run_with_clock(
        &engine,
        &sink,
        TOP_LEVEL_LOOP,
        &base,
        Arc::new(FakeClock::new()),
    );
    let _ = std::fs::remove_dir_all(&base);

    assert_completed(&audited);
    assert!(
        backpressure_yield_count(&envelopes) >= 2,
        "queue 由来と sink 由来の両方の AuditBackpressure yield が出る"
    );
    assert_yield_pairs_lifo(&envelopes);
    assert_sequence_integrity(&envelopes);
    assert_host_call_triples_complete(&envelopes);

    // ネストの確認: 先頭の 2 つの yield/resume event はどちらも AuditBackpressure の Yielded。
    let yr: Vec<&AuditEvent> = envelopes
        .iter()
        .map(|e| &e.event)
        .filter(|e| matches!(e, AuditEvent::Yielded { .. } | AuditEvent::Resumed { .. }))
        .collect();
    assert!(
        is_backpressure_yield(yr[0]) && is_backpressure_yield(yr[1]),
        "queue Yielded の内側に sink Yielded がネストする: {:?}",
        &yr[..2]
    );
}

// -----------------------------------------------------------------------------
// B2-AT-05: queue 上限 yield 中の永続 Pending → BackpressureDeadline
// -----------------------------------------------------------------------------

/// `now()` を呼ぶたびに `tick_ns` だけ進む clock（audit_backpressure.rs と同形）。
struct AutoAdvanceClock {
    clock_id: u64,
    now_ns: AtomicU64,
    tick_ns: u64,
}

impl AutoAdvanceClock {
    fn new(tick_ns: u64) -> Self {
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
fn b2_at_05_persistent_pending_during_queue_flush_is_backpressure_deadline() {
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect,
        ScriptedResponse::PendingForever,
    ]));
    let engine = engine_with(
        sink.clone() as Arc<dyn AuditSink>,
        Some(queue_budget(SMALL_LIMIT)),
    );
    let base = temp_dir("at05");
    // 1 tick = 1 ms。script 実行中も clock は進むが、30 s deadline に達するのは永続 Pending の
    // 再送 loop の中になる（host call 20 回ぶんの now() では deadline に届かない）。
    let (audited, envelopes) = run_with_clock(
        &engine,
        &sink,
        TOP_LEVEL_LOOP,
        &base,
        Arc::new(AutoAdvanceClock::new(1_000_000)),
    );
    let _ = std::fs::remove_dir_all(&base);

    match &audited {
        AuditedOutcome::AuditFailed { failure, .. } => assert_eq!(
            *failure,
            AuditFailure::BackpressureDeadline,
            "永続 Pending は BackpressureDeadline（§10.2、script の Deadline より優先）"
        ),
        other => panic!("AuditFailed(BackpressureDeadline) を期待したが {other:?}"),
    }
    assert!(audited.outcome().is_none(), "success な outcome を持たない");
    // 永続 Pending に入ったのは queue 上限 yield の flush 中（それ以前に flush は起きない）。
    assert!(
        envelopes
            .iter()
            .all(|e| !matches!(e.event, AuditEvent::Terminal { .. })),
        "Terminal は配送されない"
    );
}

// -----------------------------------------------------------------------------
// B2-AT-06: 単一 envelope が上限を超える設定（0 を含む）でも進行不能にならない
// -----------------------------------------------------------------------------

#[test]
fn b2_at_06_tiny_or_zero_limit_makes_progress_without_livelock() {
    for limit in [0u64, 1, 64] {
        let (audited, envelopes) =
            run_with_limit(TOP_LEVEL_LOOP, Some(limit), &format!("at06-{limit}"));
        assert_completed(&audited);
        assert_sequence_integrity(&envelopes);
        assert_host_call_triples_complete(&envelopes);
        assert_yield_pairs_lifo(&envelopes);
        // 前進保証: queue 上限の判定は slice 内で 1 文以上（または 1 反復境界以上）進めた後だけ
        // なので、yield 回数は進めたトップレベルの文/反復境界の数で抑えられる（1 反復あたり
        // 本体 2 文 ＋ 本体 frame の出入り 2 ＝ 4、これに先頭の let・while・末尾を足した程度）。
        // yield/resume だけを繰り返す livelock なら有界にならず終了しない。
        let yields = backpressure_yield_count(&envelopes);
        assert!(
            (1..=5 * ITERATIONS).contains(&yields),
            "limit={limit}: yield 回数は有界: {yields}"
        );
    }
}

// -----------------------------------------------------------------------------
// B2-AT-07（非破壊の一部）: 既定 budget（1 MiB）では queue 上限に達しない
// -----------------------------------------------------------------------------

#[test]
fn b2_at_07_default_budget_does_not_emit_queue_backpressure() {
    let (audited, envelopes) = run_with_limit(TOP_LEVEL_LOOP, None, "at07");
    assert_completed(&audited);
    assert_eq!(
        backpressure_yield_count(&envelopes),
        0,
        "既定 1 MiB では 20 反復の host call で queue 上限に達しない"
    );
    assert!(
        envelopes
            .iter()
            .all(|e| !matches!(e.event, AuditEvent::Yielded { .. })),
        "既定 slice fuel・既定 budget では yield event が出ない（B-1 と同じ envelope 列）"
    );
    assert_sequence_integrity(&envelopes);
    assert_host_call_triples_complete(&envelopes);
}

// -----------------------------------------------------------------------------
// B2-AT-08: 決定性（同条件 100 回で yield 位置と envelope 列が一致）
// -----------------------------------------------------------------------------

#[test]
fn b2_at_08_queue_yield_positions_are_deterministic() {
    let (first_outcome, first) = run_with_limit(TOP_LEVEL_LOOP, Some(SMALL_LIMIT), "at08");
    assert_completed(&first_outcome);
    assert!(backpressure_yield_count(&first) >= 1);
    for round in 1..100 {
        let (outcome, envelopes) =
            run_with_limit(TOP_LEVEL_LOOP, Some(SMALL_LIMIT), &format!("at08-{round}"));
        assert_completed(&outcome);
        // `ExecutionStarted` は request budget の deadline に実行ごとの `FakeClock` の clock_id を
        // 載せるため、先頭（sequence 0）だけ種別の一致に留め、以降の event 列を完全一致で比べる。
        assert!(matches!(
            envelopes[0].event,
            AuditEvent::ExecutionStarted { .. }
        ));
        let events: Vec<&AuditEvent> = envelopes[1..].iter().map(|e| &e.event).collect();
        let expected: Vec<&AuditEvent> = first[1..].iter().map(|e| &e.event).collect();
        assert_eq!(events, expected, "round {round}: envelope 列が一致する");
    }
}

// -----------------------------------------------------------------------------
// B2-AT-09: 関数本体の中では yield せず、戻った後のトップレベル境界で yield する
// -----------------------------------------------------------------------------

#[test]
fn b2_at_09_function_body_is_soft_limited_until_return() {
    let (audited, envelopes) = run_with_limit(IN_FUNCTION_LOOP, Some(SMALL_LIMIT), "at09");
    assert_completed(&audited);
    assert_sequence_integrity(&envelopes);
    assert_host_call_triples_complete(&envelopes);
    assert_yield_pairs_lifo(&envelopes);

    // queue は work() の中で上限を大きく超えるが、yield はトップレベル境界まで起きない。
    // したがって最初の AuditBackpressure Yielded は、最後の HostCallFinished より後に出る。
    let first_yield = envelopes
        .iter()
        .position(|e| is_backpressure_yield(&e.event))
        .expect("work() から戻った後のトップレベル境界で queue 上限 yield が起きる");
    let last_finished = envelopes
        .iter()
        .rposition(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
        .expect("host call が行われる");
    assert!(
        first_yield > last_finished,
        "関数内では yield しない（first_yield={first_yield}, last_finished={last_finished}）"
    );
    assert_eq!(
        backpressure_yield_count(&envelopes),
        1,
        "work() の 1 文が返った後の境界で 1 回だけ yield する"
    );
}

// -----------------------------------------------------------------------------
// 回帰（§8 規則8）: slice fuel yield と host call の組み合わせでも Resumed が次の work より前
// -----------------------------------------------------------------------------

/// B-2 以前は host-call triple と Yielded/Resumed を別 buffer から「host-call 群 → yield/resume 群」
/// の固定順で drain していたため、resume 後の slice で起きた host call が対の `Resumed` より前に
/// 配送されていた（queue 上限 yield に限らず SliceFuel yield でも起きる）。temporal 順の単一
/// buffer へ直したことを、queue 上限を使わない SliceFuel yield で固定する。
#[test]
fn slice_fuel_yield_with_host_calls_keeps_resumed_before_next_work() {
    let sink = Arc::new(ScriptedAuditSink::new([]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .audit_slice_fuel(4)
        .build()
        .expect("build");
    let base = temp_dir("rule8");
    let (audited, envelopes) = run_with_clock(
        &engine,
        &sink,
        TOP_LEVEL_LOOP,
        &base,
        Arc::new(FakeClock::new()),
    );
    let _ = std::fs::remove_dir_all(&base);
    assert_completed(&audited);
    assert_sequence_integrity(&envelopes);
    assert_host_call_triples_complete(&envelopes);
    assert_yield_pairs_lifo(&envelopes);
    assert!(
        envelopes.iter().any(|e| matches!(
            e.event,
            AuditEvent::Yielded {
                reason: AuditYieldReason::SliceFuelExhausted,
                ..
            }
        )),
        "小さい slice fuel で SliceFuel yield が起きる"
    );

    let mut open_yield = false;
    for env in &envelopes {
        match &env.event {
            AuditEvent::Yielded { .. } => open_yield = true,
            AuditEvent::Resumed { .. } => open_yield = false,
            AuditEvent::HostCallStarted { .. }
            | AuditEvent::CapabilityDecision { .. }
            | AuditEvent::HostCallFinished { .. } => {
                assert!(!open_yield, "規則8: Resumed は次の work より前に置く")
            }
            _ => {}
        }
    }
}

// -----------------------------------------------------------------------------
// audit-queue-engine-limit（EQL-AT-01・02）: engine 全体の audit drain queue の上限
// -----------------------------------------------------------------------------
//
// 1 つの `Engine` を 2 つの thread で共有し、実行 B の sink が gate を開くまで B の batch を ack せず、
// B の公表値を engine 全体の上限以上に保つ（spec の筋書きの条件 (i)〜(iv)）。
// - B: 関数本体の中で host call を 20 回行い、その後のトップレベルの判定点（`let done = 1` の前）で
//   B 自身の公表値が上限以上になって yield し、その配送（最初の非 Started の batch）で gate を待つ。
//   gate を開けた後の B には判定点が残らない（条件 (ii)）。
// - A: host call の無い 3 文。最初の判定点（2 文目の前）で engine 全体の合計が上限以上なので yield し、
//   自分の queue を 0 に戻した後、計器の上で待つ。

/// engine 全体の上限（test 専用 shim で下げる）。B の 20 組の host-call triple より小さく、A の
/// 1 実行ぶんの queue と B の再開後の queue の和より大きい。
const ENGINE_LIMIT: u64 = 2 * 1024;

/// EQL-AT の実行 B（関数本体の中の host call 20 回のあとに 1 文）。
const ENGINE_B_SCRIPT: &str = IN_FUNCTION_LOOP;

/// EQL-AT の実行 A（host call の無い 3 文）。
const ENGINE_A_SCRIPT: &str = "let a = 1\nlet b = a + 1\nlet c = b * 2\n";

const ENGINE_A_ID: u128 = 0xA;
const ENGINE_B_ID: u128 = 0xB;

/// gate の状態。
#[derive(Default)]
struct GateState {
    open: bool,
    /// B の最初の非 Started の batch が submit に入った。
    b_waiting: bool,
    /// A の `Yielded(AuditBackpressure)` の batch が届いた。
    a_yielded: bool,
    envelopes: Vec<AuditEnvelope>,
}

/// B（`gated`）の Started 以外の batch を gate が開くまで submit の中で止める sink（条件 (i)）。
struct GatedSink {
    gated: ExecutionId,
    state: std::sync::Mutex<GateState>,
    changed: std::sync::Condvar,
}

impl GatedSink {
    fn new(gated: u128) -> Self {
        Self {
            gated: ExecutionId::new(gated.try_into().expect("nonzero")),
            state: std::sync::Mutex::new(GateState::default()),
            changed: std::sync::Condvar::new(),
        }
    }

    fn wait_until(&self, mut cond: impl FnMut(&GateState) -> bool) {
        let mut state = self.state.lock().expect("gate");
        while !cond(&state) {
            state = self.changed.wait(state).expect("gate");
        }
    }

    fn open(&self) {
        self.state.lock().expect("gate").open = true;
        self.changed.notify_all();
    }

    fn envelopes_of(&self, id: u128) -> Vec<AuditEnvelope> {
        let id = ExecutionId::new(id.try_into().expect("nonzero"));
        self.state
            .lock()
            .expect("gate")
            .envelopes
            .iter()
            .filter(|e| e.execution_id == id)
            .cloned()
            .collect()
    }
}

impl AuditSink for GatedSink {
    fn submit(
        &self,
        batch: Arc<[AuditEnvelope]>,
        _waker: tsumugi::AuditWaker,
    ) -> tsumugi::AuditSubmit {
        let last = batch.last().expect("空でない batch");
        let ack = tsumugi::AuditAck {
            execution_id: last.execution_id,
            through_sequence: last.sequence,
        };
        let mut state = self.state.lock().expect("gate");
        state.envelopes.extend(batch.iter().cloned());
        if last.execution_id == self.gated
            && !matches!(last.event, AuditEvent::ExecutionStarted { .. })
        {
            state.b_waiting = true;
            self.changed.notify_all();
            while !state.open {
                state = self.changed.wait(state).expect("gate");
            }
        } else if last.execution_id != self.gated && is_backpressure_yield(&last.event) {
            state.a_yielded = true;
            self.changed.notify_all();
        }
        tsumugi::AuditSubmit::Ack(ack)
    }
}

fn engine_shared(
    sink: Arc<dyn AuditSink>,
    backend: tsumugi::Backend,
    max_wakeups: Option<u64>,
) -> EmbeddingEngine {
    let mut builder = EmbeddingEngine::builder()
        .config(tsumugi::EngineConfig {
            backend,
            ..tsumugi::EngineConfig::default()
        })
        .allow_experimental_backend(true)
        .audit_sink(sink)
        .audit_engine_queue_limit_for_test(ENGINE_LIMIT);
    if let Some(max_wakeups) = max_wakeups {
        builder = builder.audit_engine_queue_max_wakeups_for_test(max_wakeups);
    }
    builder.build().expect("build")
}

/// 1 回の監査付き実行（`id` の execution_id、`clock` と `cancel` を注入する）。
fn run_engine_case(
    engine: &EmbeddingEngine,
    script: &'static str,
    id: u128,
    base: &std::path::Path,
    clock: Arc<dyn MonotonicClock>,
    cancel: Option<tsumugi::CancellationToken>,
) -> AuditedOutcome {
    let compiled = engine
        .compile(
            Source::new(SourceId::new("m").expect("valid source id"), script),
            &CompileOptions {
                retain_source: true,
            },
        )
        .expect("compile");
    let linked = engine.link(&compiled, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(engine);
    let mut request = request_with_clock(id, fs_capabilities(base), clock);
    if let Some(token) = cancel {
        request = request.cancellation(token);
    }
    engine.run_audited(&linked, &mut ctx, request)
}

/// B だけの比較のための A の単独実行（同じ engine 全体の上限、B 無し）。
fn run_a_alone(backend: tsumugi::Backend) -> (AuditedOutcome, Vec<AuditEnvelope>) {
    let sink = Arc::new(GatedSink::new(ENGINE_B_ID));
    let engine = engine_shared(sink.clone() as Arc<dyn AuditSink>, backend, None);
    let base = temp_dir("eql-alone");
    let audited = run_engine_case(
        &engine,
        ENGINE_A_SCRIPT,
        ENGINE_A_ID,
        &base,
        Arc::new(FakeClock::new()),
        None,
    );
    let _ = std::fs::remove_dir_all(&base);
    (audited, sink.envelopes_of(ENGINE_A_ID))
}

/// 筋書き: B を始めて gate で止め、A を始め、A の `Yielded(AuditBackpressure)` が届いた後に
/// `during_wait` を呼び、gate を開ける。A・B の outcome と A・B の envelope 列を返す。
struct EngineScenario {
    a: AuditedOutcome,
    b: AuditedOutcome,
    a_envelopes: Vec<AuditEnvelope>,
    b_envelopes: Vec<AuditEnvelope>,
}

fn run_engine_scenario(
    backend: tsumugi::Backend,
    max_wakeups: Option<u64>,
    a_clock: Arc<FakeClock>,
    a_cancel: Option<tsumugi::CancellationToken>,
    during_wait: impl FnOnce(),
    open_gate_after_a: bool,
) -> EngineScenario {
    let sink = Arc::new(GatedSink::new(ENGINE_B_ID));
    let engine = engine_shared(sink.clone() as Arc<dyn AuditSink>, backend, max_wakeups);
    let base_a = temp_dir("eql-a");
    let base_b = temp_dir("eql-b");
    let (a, b) = std::thread::scope(|scope| {
        let b = scope.spawn(|| {
            run_engine_case(
                &engine,
                ENGINE_B_SCRIPT,
                ENGINE_B_ID,
                &base_b,
                Arc::new(FakeClock::new()),
                None,
            )
        });
        // 条件 (iii): B が gate で止まった（公表値が上限以上で ack されない）後に A を始める。
        sink.wait_until(|state| state.b_waiting);
        let a = scope.spawn(|| {
            run_engine_case(
                &engine,
                ENGINE_A_SCRIPT,
                ENGINE_A_ID,
                &base_a,
                a_clock.clone() as Arc<dyn MonotonicClock>,
                a_cancel,
            )
        });
        // 条件 (iv): A の Yielded(AuditBackpressure) が届いた後に操作する。
        sink.wait_until(|state| state.a_yielded);
        during_wait();
        let a = if open_gate_after_a {
            let a = a.join().expect("A");
            sink.open();
            a
        } else {
            sink.open();
            a.join().expect("A")
        };
        (a, b.join().expect("B"))
    });
    let _ = std::fs::remove_dir_all(&base_a);
    let _ = std::fs::remove_dir_all(&base_b);
    EngineScenario {
        a,
        b,
        a_envelopes: sink.envelopes_of(ENGINE_A_ID),
        b_envelopes: sink.envelopes_of(ENGINE_B_ID),
    }
}

fn completed_usage(audited: &AuditedOutcome) -> tsumugi::BudgetUsage {
    match audited.outcome() {
        Some(EmbeddingOutcome::Completed { usage }) => *usage,
        other => panic!("Completed を期待: {other:?}"),
    }
}

const BACKENDS: [tsumugi::Backend; 2] =
    [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental];

/// EQL-AT-01: 1 つの `Engine` を共有する B の queue が engine 全体の上限以上の間、A は最初の判定点で
/// `Yielded(AuditBackpressure)` を積んで待ち、B が ack されると `Resumed(AuditBackpressure)` を積んで
/// 再開し、完了する。A の outcome（usage を含む）は B が無いときと一致し、event を捨てない。
#[test]
fn eql_at_01_engine_limit_yields_and_resumes_after_other_execution_acks() {
    for backend in BACKENDS {
        let (alone, alone_envelopes) = run_a_alone(backend);
        assert_eq!(
            backpressure_yield_count(&alone_envelopes),
            0,
            "{backend:?}: B が無いとき A は yield しない"
        );
        let run = run_engine_scenario(
            backend,
            None,
            Arc::new(FakeClock::new()),
            None,
            || {},
            false,
        );
        assert_completed(&run.a);
        assert_completed(&run.b);
        assert_eq!(
            completed_usage(&run.a),
            completed_usage(&alone),
            "{backend:?}: A の usage は B が無いときと一致"
        );
        assert_sequence_integrity(&run.a_envelopes);
        assert_sequence_integrity(&run.b_envelopes);
        assert_yield_pairs_lifo(&run.a_envelopes);
        assert_eq!(
            backpressure_yield_count(&run.a_envelopes),
            1,
            "{backend:?}: A は engine 全体の上限で 1 回だけ yield する"
        );
        // A の yield は最初の判定点（1 文目の後）で、Yielded の直後が Resumed。
        let kinds: Vec<&str> = run
            .a_envelopes
            .iter()
            .map(|e| match &e.event {
                AuditEvent::ExecutionStarted { .. } => "Started",
                AuditEvent::Yielded { .. } => "Yielded",
                AuditEvent::Resumed { .. } => "Resumed",
                AuditEvent::Terminal { .. } => "Terminal",
                AuditEvent::BudgetCharged { .. } => "Charged",
                _ => "other",
            })
            .filter(|k| *k != "Charged")
            .collect();
        assert_eq!(
            kinds,
            ["Started", "Yielded", "Resumed", "Terminal"],
            "{backend:?}: A の列"
        );
        // B が無いときの A と比べ、Terminal（outcome・usage）と資源ごとの BudgetCharged の合計が同じ
        // （event を捨てない・上書きしない。yield は BudgetCharged の区切りだけを変える）。
        let terminal = |envs: &[AuditEnvelope]| {
            envs.iter()
                .find(|e| matches!(e.event, AuditEvent::Terminal { .. }))
                .map(|e| format!("{:?}", e.event))
        };
        assert_eq!(
            terminal(&run.a_envelopes),
            terminal(&alone_envelopes),
            "{backend:?}: A の Terminal は B が無いときと同じ"
        );
        let charge_totals = |envs: &[AuditEnvelope]| {
            let mut totals = std::collections::BTreeMap::new();
            for e in envs {
                if let AuditEvent::BudgetCharged {
                    resource,
                    committed_delta,
                    released_delta,
                    charge_count,
                    ..
                } = &e.event
                {
                    let entry = totals.entry(format!("{resource:?}")).or_insert((0, 0, 0));
                    entry.0 += committed_delta;
                    entry.1 += released_delta;
                    entry.2 += charge_count;
                }
            }
            totals
        };
        assert_eq!(
            charge_totals(&run.a_envelopes),
            charge_totals(&alone_envelopes),
            "{backend:?}: A の資源ごとの課金の合計は B が無いときと同じ"
        );
    }
}

fn assert_backpressure_deadline(audited: &AuditedOutcome, what: &str) {
    match audited {
        AuditedOutcome::AuditFailed { failure, .. } => assert_eq!(
            *failure,
            AuditFailure::BackpressureDeadline,
            "{what}: BackpressureDeadline"
        ),
        other => panic!("{what}: AuditFailed(BackpressureDeadline) を期待したが {other:?}"),
    }
    assert!(
        audited.outcome().is_none(),
        "{what}: success な outcome を持たない"
    );
}

/// EQL-AT-02: 待ちの間に A の deadline が来る・A を cancel する・backstop に届くと、A は
/// `AuditFailed(BackpressureDeadline)` になる。B は影響を受けず、gate を開けた後に完了する。
#[test]
fn eql_at_02_wait_observes_deadline_cancel_and_backstop() {
    for backend in BACKENDS {
        // deadline: A の FakeClock を standard budget の deadline（30 s）より先へ進める。
        let clock = Arc::new(FakeClock::new());
        let advance = Arc::clone(&clock);
        let run = run_engine_scenario(
            backend,
            None,
            clock,
            None,
            move || advance.advance(3_600 * 1_000_000_000),
            true,
        );
        assert_backpressure_deadline(&run.a, &format!("{backend:?} deadline"));
        assert_completed(&run.b);
        assert_sequence_integrity(&run.b_envelopes);

        // cancel。
        let token = tsumugi::CancellationToken::new();
        let cancel = token.clone();
        let run = run_engine_scenario(
            backend,
            None,
            Arc::new(FakeClock::new()),
            Some(token),
            move || {
                cancel.cancel();
            },
            true,
        );
        assert_backpressure_deadline(&run.a, &format!("{backend:?} cancel"));
        assert_completed(&run.b);

        // backstop: cancel も deadline も無いまま、起き直しの回数の上限（2 回）を超える。
        let run = run_engine_scenario(
            backend,
            Some(2),
            Arc::new(FakeClock::new()),
            None,
            || {},
            true,
        );
        assert_backpressure_deadline(&run.a, &format!("{backend:?} backstop"));
        assert_completed(&run.b);
        assert_sequence_integrity(&run.b_envelopes);
    }
}
