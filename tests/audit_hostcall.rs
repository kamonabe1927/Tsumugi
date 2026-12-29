//! Phase 6: host-call lifecycle 監査 event の統合テスト（tree backend、opt-in）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §7.2（schema）/ §8（emission 順序・完全性）/
//! §11（監査自体の予算）。filesystem は tree 唯一の host-call 境界なので、`write_file` /
//! `read_file` を監査 sink 付きで実行し、`HostCallStarted` → `CapabilityDecision` →
//! `HostCallFinished` の triple が §8 の順序・ID 相関で出ることを固定する。deny 経路と
//! 記録する sink の有無で観測結果が変わらないことも検証する。crate root の公開型だけを使う。

use std::collections::BTreeSet;
use std::num::NonZeroU128;
use std::sync::Arc;

use tsumugi::{
    AuditEvent, AuditSink, BudgetConfig, CapabilityDecisionKind, CapabilitySet, CompileOptions,
    EffectStatus, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest,
    ExecutionId, FakeClock, FilesystemCapability, FilesystemRoot, FsOperation, HostCallOutcome,
    InMemoryAuditSink, LinkRequest, MonotonicClock, MountName, OsDirectoryHandle,
    ScriptedAuditSink, ScriptedResponse, Source, SourceId, SymlinkPolicy, TerminalOutcome,
};

#[path = "support/host_metadata.rs"]
mod host_metadata;

// -----------------------------------------------------------------------------
// ヘルパ
// -----------------------------------------------------------------------------

/// 一意な一時 dir を作る（checked_conversion_contract.rs と同形）。
fn temp_dir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "tsg-audit-hostcall-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

/// 一時 dir を root に Read + Write + Create を grant した filesystem capability。
fn rw_fs(base: &std::path::Path) -> FilesystemCapability {
    let pid = NonZeroU128::new(1).expect("non-zero");
    let mut ops = BTreeSet::new();
    ops.insert(FsOperation::Read);
    ops.insert(FsOperation::Write);
    ops.insert(FsOperation::Create);
    let mount = MountName::new("data").expect("mount");
    let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let root = FilesystemRoot::new(mount, pid, ops, SymlinkPolicy::DenyAll, Arc::new(handle))
        .expect("root");
    FilesystemCapability::new(vec![root]).expect("fs")
}

fn fs_capabilities(base: &std::path::Path) -> CapabilitySet {
    CapabilitySet::builder()
        .filesystem(rw_fs(base))
        .expect("grant filesystem")
        .build()
}

fn source(id: &str, text: &'static str) -> Source<'static> {
    Source::new(SourceId::new(id).expect("valid source id"), text)
}

fn link_source(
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

/// import なし link 用の既定 request（本ファイルの script は import を持たない）。
fn link_request() -> LinkRequest {
    let clock = FakeClock::new();
    let budget = BudgetConfig::standard(&clock).expect("standard budget");
    LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        CapabilitySet::empty(),
        budget,
    )
}

/// standard budget + 共有 clock + execution_id + capabilities で run request を作る。
fn run_request(id: u128, capabilities: CapabilitySet) -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
        .with_capabilities(capabilities)
}

/// envelope 列から host-call triple だけを sequence 順に抽出する。
fn host_call_events(envelopes: &[tsumugi::AuditEnvelope]) -> Vec<&AuditEvent> {
    envelopes
        .iter()
        .map(|e| &e.event)
        .filter(|e| {
            matches!(
                e,
                AuditEvent::HostCallStarted { .. }
                    | AuditEvent::CapabilityDecision { .. }
                    | AuditEvent::HostCallFinished { .. }
            )
        })
        .collect()
}

/// triple（Started, Decision, Finished の 3 連）を 1 件分 unpack して検査する。
///
/// 戻り値は (operation_id, decision, outcome, effect_status)。ID が triple 内で一致することを
/// その場で確認する（§7.2 の operation_id / call_id 再利用）。
fn unpack_triple(
    triple: &[&AuditEvent],
) -> (u64, CapabilityDecisionKind, HostCallOutcome, EffectStatus) {
    assert_eq!(triple.len(), 3, "triple は 3 event: {triple:?}");
    let started_id = match triple[0] {
        AuditEvent::HostCallStarted {
            operation_id,
            call_id,
            ..
        } => {
            assert_eq!(*operation_id, *call_id, "Started の op==call");
            *operation_id
        }
        other => panic!("triple[0] は HostCallStarted のはず: {other:?}"),
    };
    let decision = match triple[1] {
        AuditEvent::CapabilityDecision {
            operation_id,
            call_id,
            decision,
            ..
        } => {
            assert_eq!(*operation_id, started_id, "Decision の op が一致");
            assert_eq!(*call_id, Some(started_id), "Decision の call_id が一致");
            *decision
        }
        other => panic!("triple[1] は CapabilityDecision のはず: {other:?}"),
    };
    let (outcome, effect) = match triple[2] {
        AuditEvent::HostCallFinished {
            operation_id,
            call_id,
            outcome,
            effect_status,
            ..
        } => {
            assert_eq!(*operation_id, started_id, "Finished の op が一致");
            assert_eq!(*call_id, started_id, "Finished の call_id が一致");
            (*outcome, *effect_status)
        }
        other => panic!("triple[2] は HostCallFinished のはず: {other:?}"),
    };
    (started_id, decision, outcome, effect)
}

// -----------------------------------------------------------------------------
// (1) granted path: write + read が 2 つの triple を §8 順・ID 相関で出す
// -----------------------------------------------------------------------------

#[test]
fn granted_fs_calls_emit_ordered_triples_with_correlated_ids() {
    let base = temp_dir("granted");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");

    // 1 回 write して 1 回 read する。host call は 2 回。
    let script = link_source(
        &engine,
        "m",
        "write_file(\"@data/out.txt\", \"hello\")\nlet c = read_file(\"@data/out.txt\")\n",
    );
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, run_request(7, fs_capabilities(&base)));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "granted fs 実行は Completed のはず: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    // 全体の不変条件: 先頭 Started / 末尾 Terminal / sequence 0 始まり gap なし。
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
    assert!(matches!(
        envelopes.last().expect("non-empty").event,
        AuditEvent::Terminal { .. }
    ));
    for (i, env) in envelopes.iter().enumerate() {
        assert_eq!(env.sequence as usize, i, "sequence は 0 始まり gap なし");
    }

    let hc = host_call_events(&envelopes);
    assert_eq!(hc.len(), 6, "2 host call × 3 event = 6: {hc:?}");

    // triple 1（write）。
    let (id0, dec0, out0, eff0) = unpack_triple(&hc[0..3]);
    assert_eq!(id0, 0, "operation_id は 0 始まり");
    assert_eq!(dec0, CapabilityDecisionKind::Allow);
    assert_eq!(out0, HostCallOutcome::Success);
    assert_eq!(eff0, EffectStatus::Committed, "write は commit");
    match hc[0] {
        AuditEvent::HostCallStarted { function, .. } => assert_eq!(function, "write_file"),
        other => panic!("{other:?}"),
    }

    // triple 2（read）。operation_id は triple1 の +1（単調）。
    let (id1, dec1, out1, eff1) = unpack_triple(&hc[3..6]);
    assert_eq!(id1, id0 + 1, "2 つ目の operation_id は 1 つ目 +1（単調）");
    assert_eq!(dec1, CapabilityDecisionKind::Allow);
    assert_eq!(out1, HostCallOutcome::Success);
    assert_eq!(eff1, EffectStatus::None, "read は mutation なし");
    match hc[3] {
        AuditEvent::HostCallStarted { function, .. } => assert_eq!(function, "read_file"),
        other => panic!("triple2 先頭は read_file の HostCallStarted のはず: {other:?}"),
    }
    // read の response_bytes は読み込んだ "hello"（5 bytes）。
    match hc[5] {
        AuditEvent::HostCallFinished { response_bytes, .. } => {
            assert_eq!(*response_bytes, 5, "read_file の response bytes は本文長")
        }
        other => panic!("triple2 末尾は HostCallFinished のはず: {other:?}"),
    }

    // §7.3 の順序: host call より前の消費の BudgetCharged は 1 つ目の HostCallStarted より前、
    // 1 つ目の host call 自身の課金は 2 つ目の HostCallStarted より前に出る（FBH-AT-03）。
    let first_started = envelopes
        .iter()
        .position(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }))
        .expect("started exists");
    assert!(
        envelopes[..first_started]
            .iter()
            .any(|e| matches!(e.event, AuditEvent::BudgetCharged { .. })),
        "1 つ目の HostCallStarted より前に BudgetCharged がある（§7.3）"
    );

    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// (2) deny path: capability 無しの read_file が Deny/Denied/None の triple を出す
// -----------------------------------------------------------------------------

#[test]
fn denied_fs_call_emits_triple_with_deny_and_denied_none() {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");

    // filesystem を grant しない。read_file は dispatch_fs が単一 sandbox denial を返す。
    // denial は try で catch してスクリプトを正常終了させ、「deny でも triple が揃う」ことと
    // 「スクリプトの既存 denial 挙動が保たれる」ことを同時に見る。
    let script = link_source(
        &engine,
        "m",
        "let ok = false\ntry\n    read_file(\"@data/x.txt\")\ncatch e\n    ok = true\nend\n",
    );
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, run_request(8, CapabilitySet::empty()));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "denial は catch 可能なのでスクリプトは Completed: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    let hc = host_call_events(&envelopes);
    assert_eq!(hc.len(), 3, "deny でも 3 event が揃う（§8 規則4）: {hc:?}");

    let (id, decision, outcome, effect) = unpack_triple(&hc[0..3]);
    assert_eq!(id, 0, "operation_id は 0 始まり");
    assert_eq!(decision, CapabilityDecisionKind::Deny);
    assert_eq!(outcome, HostCallOutcome::Denied);
    assert_eq!(effect, EffectStatus::None, "deny は外部効果なし");
    // error_code は安定 code（sandbox）であり script 可視 message ではない。
    match hc[2] {
        AuditEvent::HostCallFinished { error_code, .. } => {
            assert_eq!(error_code.as_deref(), Some("sandbox"));
        }
        other => panic!("{other:?}"),
    }
}

// -----------------------------------------------------------------------------
// (4) 非破壊性: 記録する sink と記録を残さない sink で observable 結果が同一（parity）
// -----------------------------------------------------------------------------

#[test]
fn sink_presence_does_not_change_observable_fs_result() {
    let script_text = "write_file(\"@data/p.txt\", \"abc\")\nlet c = read_file(\"@data/p.txt\")\n";

    // --- 記録を残さない sink（audit-sink-required までは sink 無し）---
    let base_a = temp_dir("parity_nosink");
    let engine_a = EmbeddingEngine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("build");
    let script_a = link_source(&engine_a, "m", script_text);
    let linked_a = engine_a.link(&script_a, link_request()).expect("link");
    let mut ctx_a = EmbeddingContext::new(&engine_a);
    let outcome_a = engine_a.run(
        &linked_a,
        &mut ctx_a,
        run_request(10, fs_capabilities(&base_a)),
    );
    let bytes_a = std::fs::read(base_a.join("p.txt")).expect("read a");

    // --- sink 有り ---
    let base_b = temp_dir("parity_sink");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine_b = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script_b = link_source(&engine_b, "m", script_text);
    let linked_b = engine_b.link(&script_b, link_request()).expect("link");
    let mut ctx_b = EmbeddingContext::new(&engine_b);
    let audited_b = engine_b.run_audited(
        &linked_b,
        &mut ctx_b,
        run_request(10, fs_capabilities(&base_b)),
    );
    let outcome_b = audited_b.outcome().cloned().expect("audited outcome");
    let bytes_b = std::fs::read(base_b.join("p.txt")).expect("read b");

    // observable 結果（outcome 種別）とファイル bytes が一致する。
    assert!(
        matches!(outcome_a, EmbeddingOutcome::Completed { .. }),
        "no-sink: {outcome_a:?}"
    );
    assert!(
        matches!(outcome_b, EmbeddingOutcome::Completed { .. }),
        "sink: {outcome_b:?}"
    );
    assert_eq!(bytes_a, bytes_b, "書き込み bytes が sink 有無で一致");
    assert_eq!(bytes_a, b"abc");

    // 記録する sink では triple が出ている。
    assert_eq!(
        host_call_events(&sink.snapshot()).len(),
        6,
        "sink 有りは 2 host call × 3 event = 6"
    );

    let _ = std::fs::remove_dir_all(&base_a);
    let _ = std::fs::remove_dir_all(&base_b);
}

// -----------------------------------------------------------------------------
// fix-audit-flush-before-host-call: host call の開始前に BudgetCharged を flush する（§7.3）
// -----------------------------------------------------------------------------

fn run_fs_script(tag: &str, text: &'static str) -> Vec<tsumugi::AuditEnvelope> {
    let base = temp_dir(tag);
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, run_request(9, fs_capabilities(&base)));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "Completed のはず: {:?}",
        audited.outcome()
    );
    let _ = std::fs::remove_dir_all(&base);
    sink.snapshot()
}

fn is_charged(e: &tsumugi::AuditEnvelope) -> bool {
    matches!(e.event, AuditEvent::BudgetCharged { .. })
}

/// FBH-AT-01: host call 前の消費が HostCallStarted より前、Started〜Finished の間に BudgetCharged が無い。
#[test]
fn fbh_at_01_pre_host_call_fuel_is_charged_before_started() {
    let envelopes = run_fs_script(
        "fbh1",
        "let i = 0\nwhile i < 3\n    i = i + 1\nend\nwrite_file(\"@data/out.txt\", \"x\")\n",
    );
    let started = envelopes
        .iter()
        .position(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }))
        .expect("started");
    let finished = envelopes
        .iter()
        .position(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
        .expect("finished");
    assert!(
        envelopes[..started].iter().any(|e| matches!(
            e.event,
            AuditEvent::BudgetCharged {
                resource: tsumugi::BudgetResource::Fuel,
                ..
            }
        )),
        "Started より前に Fuel の BudgetCharged がある"
    );
    assert!(
        !envelopes[started..finished].iter().any(is_charged),
        "Started から Finished の間に BudgetCharged は無い"
    );
}

/// FBH-AT-02: 2 回の host call。2 つ目の Started より前に 1 つ目の host call 自身の課金が出る。
#[test]
fn fbh_at_02_second_host_call_sees_first_calls_charges() {
    let envelopes = run_fs_script(
        "fbh2",
        "let i = 0\nwhile i < 3\n    i = i + 1\nend\nwrite_file(\"@data/out.txt\", \"hello\")\nlet c = read_file(\"@data/out.txt\")\n",
    );
    let started: Vec<usize> = envelopes
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.event, AuditEvent::HostCallStarted { .. }))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(started.len(), 2);
    let first_finished = envelopes
        .iter()
        .position(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
        .expect("finished");
    assert!(
        envelopes[first_finished..started[1]]
            .iter()
            .any(|e| matches!(
                e.event,
                AuditEvent::BudgetCharged {
                    resource: tsumugi::BudgetResource::HostCalls
                        | tsumugi::BudgetResource::HostCallBytes
                        | tsumugi::BudgetResource::HostRequestBytes,
                    ..
                }
            )),
        "1 つ目の host call 自身の課金が 2 つ目の Started より前に出る"
    );
    let terminal_usage = match &envelopes.last().expect("non-empty").event {
        AuditEvent::Terminal { usage, .. } => *usage,
        other => panic!("Terminal のはず: {other:?}"),
    };
    // 全 cumulative resource について、BudgetCharged の committed_delta の合計が Terminal の
    // committed と一致する（§7.3）。
    use tsumugi::BudgetResource as R;
    let c = terminal_usage.committed;
    let cumulative = [
        (R::Fuel, c.fuel),
        (R::StringAllocations, c.string_allocations),
        (R::StringBytes, c.string_bytes),
        (R::SourceCount, u64::from(c.source_count)),
        (R::SourceBytes, c.source_bytes),
        (R::ImportCount, u64::from(c.import_count)),
        (R::ImportBytes, c.import_bytes),
        (R::InputCalls, c.input_calls),
        (R::InputBytes, c.input_bytes),
        (R::OutputCalls, c.output_calls),
        (R::OutputBytes, c.output_bytes),
        (R::HostCalls, c.host_calls),
        (R::HostRequestBytes, c.host_request_bytes),
        (R::HostResponseBytes, c.host_response_bytes),
        (R::HostCallBytes, c.host_call_bytes),
    ];
    assert!(c.fuel > 0, "Fuel の突合が 0 == 0 にならない script のはず");
    for (resource, expected) in cumulative {
        let sum: u64 = envelopes
            .iter()
            .filter_map(|e| match &e.event {
                AuditEvent::BudgetCharged {
                    resource: r,
                    committed_delta,
                    ..
                } if *r == resource => Some(*committed_delta),
                _ => None,
            })
            .sum();
        assert_eq!(
            sum, expected,
            "{resource:?} の delta 総和は Terminal と一致"
        );
    }
}

/// FBH-AT-03: `Engine::run` と `Engine::run_audited` で outcome（usage を含む）とファイル byte が一致する。
///
/// 元は sink 無しの経路（`run_guarded`）と sink ありの経路の一致を確かめていた。audit-sink-required で
/// 公開の build は sink を必須にし、`run` も常に監査付きになったので、公開の 2 つの入口の一致に置き換えた。
#[test]
fn fbh_at_03_run_and_run_audited_agree() {
    let text = "let i = 0\nwhile i < 3\n    i = i + 1\nend\nwrite_file(\"@data/out.txt\", \"hello\")\nlet c = read_file(\"@data/out.txt\")\n";
    let run = |with_run_audited: bool| {
        let base = temp_dir("fbh3");
        let engine = EmbeddingEngine::builder()
            .audit_sink(Arc::new(InMemoryAuditSink::new()) as Arc<dyn AuditSink>)
            .build()
            .expect("build");
        let script = link_source(&engine, "m", text);
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let request = run_request(3, fs_capabilities(&base));
        let outcome = if with_run_audited {
            let a = engine.run_audited(&linked, &mut ctx, request);
            format!("{:?}", a.outcome().expect("outcome"))
        } else {
            format!("{:?}", engine.run(&linked, &mut ctx, request))
        };
        let bytes = std::fs::read(base.join("out.txt")).expect("written file");
        let _ = std::fs::remove_dir_all(&base);
        (outcome, bytes)
    };
    let (with, with_bytes) = run(true);
    let (without, without_bytes) = run(false);
    assert!(with.contains("Completed"), "{with}");
    // F-2c の版 2 の課金（§4.1）: `let` 3・`while` 41（文 1・条件 4 × 4・反復 3 ×（2 + 代入文 6））・
    // `write_file` の文 19（文 1・call 式 1・invocation 5・引数 2・host call attempt 10）・
    // `let c = read_file(..)` 19（文 1・call 式 1・invocation 5・引数 1・host call attempt 10・代入 1）。
    // 版 4 の UTF-8 payload（fuel-bulk-charge-b、`ceil(bytes / 64)`）7: 文字列 literal 3（path 2・内容 1）、
    // write の request（内容 5 + path 13）1、read の request（path 13）1、read の response 1、結果の body 1。
    // 版 5 の source・AST node（fuel-bulk-charge-c）21: source 112 byte の `ceil(112 / 64)` 2 と、AST node 19
    // （`let` 2・`while` 条件 3 と本体の代入 4・`write_file` の文 4・`let c = read_file(..)` 4 に子の式を含む）。
    assert!(
        with.contains("committed: BudgetCounters { fuel: 110,"),
        "fuel が §4.1 の表の値でない: {with}"
    );
    assert_eq!(
        with, without,
        "usage を含む outcome が run と run_audited で一致"
    );
    assert_eq!(with_bytes, without_bytes);
    assert_eq!(with_bytes, b"hello");
}

// -----------------------------------------------------------------------------
// fix-terminal-host-effects-may-remain（HEM-AT-01..04、§13 AUD-024）
// -----------------------------------------------------------------------------

/// script を `caps` で監査付きに走らせ、Terminal の (outcome, context_committed,
/// host_effects_may_remain) を返す。outcome の種別は呼び出し側では見ない。
fn run_terminal_flags(
    id: u128,
    text: &'static str,
    caps: CapabilitySet,
) -> (TerminalOutcome, bool, bool) {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let _ = engine.run_audited(&linked, &mut ctx, run_request(id, caps));
    let envelopes = sink.snapshot();
    match &envelopes.last().expect("non-empty").event {
        AuditEvent::Terminal {
            outcome,
            context_committed,
            host_effects_may_remain,
            ..
        } => (
            outcome.clone(),
            *context_committed,
            *host_effects_may_remain,
        ),
        other => panic!("末尾は Terminal のはず: {other:?}"),
    }
}

#[test]
fn hem_at_01_rollback_terminal_keeps_host_effects_may_remain() {
    let base = temp_dir("hem01");
    let (outcome, committed, remain) = run_terminal_flags(
        31,
        "write_file(\"@data/out.txt\", \"hello\")\nlet x = 1 / 0\n",
        fs_capabilities(&base),
    );
    let _ = std::fs::remove_dir_all(&base);
    assert_ne!(outcome, TerminalOutcome::Completed);
    assert!(
        !committed,
        "未捕捉 runtime error は context を commit しない"
    );
    assert!(remain, "Committed の write_file が残りうる");
}

#[test]
fn hem_at_02_completed_terminal_keeps_host_effects_may_remain() {
    let base = temp_dir("hem02");
    let (outcome, committed, remain) = run_terminal_flags(
        32,
        "write_file(\"@data/out.txt\", \"hello\")\n",
        fs_capabilities(&base),
    );
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(outcome, TerminalOutcome::Completed);
    assert!(committed);
    assert!(remain);
}

#[test]
fn hem_at_03_no_external_effect_terminal_is_false() {
    // host call なし。
    let (_, _, remain) = run_terminal_flags(33, "let x = 1\n", CapabilitySet::empty());
    assert!(!remain, "host call なし");

    // read_file だけ（effect_status = None）。
    let base = temp_dir("hem03");
    std::fs::write(base.join("in.txt"), "abc").expect("seed");
    let (_, _, remain) = run_terminal_flags(
        34,
        "let c = read_file(\"@data/in.txt\")\n",
        fs_capabilities(&base),
    );
    let _ = std::fs::remove_dir_all(&base);
    assert!(!remain, "read_file は effect_status = None");

    // grant が無く write_file が拒否される（None）。
    let (outcome, _, remain) = run_terminal_flags(
        35,
        "try\n    write_file(\"@data/out.txt\", \"x\")\ncatch e\n    let ok = true\nend\n",
        CapabilitySet::empty(),
    );
    assert_eq!(outcome, TerminalOutcome::Completed);
    assert!(!remain, "Deny は effect_status = None");

    // Started の ack 失敗の Terminal。
    let sink = Arc::new(ScriptedAuditSink::new([ScriptedResponse::AckWrongId]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let _ = engine.run_audited(&linked, &mut ctx, run_request(36, CapabilitySet::empty()));
    let terminals: Vec<_> = sink
        .snapshot()
        .into_iter()
        .filter_map(|e| match e.event {
            AuditEvent::Terminal {
                outcome,
                host_effects_may_remain,
                ..
            } => Some((outcome, host_effects_may_remain)),
            _ => None,
        })
        .collect();
    assert!(!terminals.is_empty(), "AuditFailure の Terminal がある");
    for (outcome, remain) in terminals {
        assert_eq!(outcome, TerminalOutcome::AuditFailure);
        assert!(!remain);
    }
}

#[test]
fn hem_flag_is_reset_between_executions() {
    // HEM-AT-04（非破壊）は既存の tests/audit_*.rs が無改変で緑であること。ここは持ち越しの確認。
    // 同じ context・engine で、write のあとの実行の次に host call なしの実行をしても持ち越さない。
    let base = temp_dir("hem04");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let mut ctx = EmbeddingContext::new(&engine);
    let w = link_source(&engine, "m", "write_file(\"@data/o.txt\", \"a\")\n");
    let w = engine.link(&w, link_request()).expect("link");
    let _ = engine.run_audited(&w, &mut ctx, run_request(41, fs_capabilities(&base)));
    let n = link_source(&engine, "m2", "let y = 2\n");
    let n = engine.link(&n, link_request()).expect("link");
    let _ = engine.run_audited(&n, &mut ctx, run_request(42, CapabilitySet::empty()));
    let _ = std::fs::remove_dir_all(&base);
    let flags: Vec<bool> = sink
        .snapshot()
        .into_iter()
        .filter_map(|e| match e.event {
            AuditEvent::Terminal {
                host_effects_may_remain,
                ..
            } => Some(host_effects_may_remain),
            _ => None,
        })
        .collect();
    assert_eq!(flags, vec![true, false]);
}

// -----------------------------------------------------------------------------
// audit-fs-builtin-scope（AFS-AT-01..03）: filesystem builtin の 14 個すべてが host-call triple を出す。
// tree と VM の両方で同じ観測になる。
// -----------------------------------------------------------------------------

use tsumugi::{AuditEnvelope, AuditField, AuditPayload, Backend, EngineConfig, LanguageRevision};

/// 1 mount の定義（名前・一時 dir・grant する operation）。
struct Mount<'a> {
    name: &'a str,
    base: &'a std::path::Path,
    ops: Vec<FsOperation>,
}

/// 一時 dir の中身: `f`（"hello"）、`sub/{aa,bbb}`、空の `empty`。
fn afs_dir(tag: &str) -> std::path::PathBuf {
    let base = temp_dir(tag);
    std::fs::write(base.join("f"), "hello").expect("write f");
    std::fs::create_dir_all(base.join("sub")).expect("mkdir sub");
    std::fs::write(base.join("sub/aa"), "1").expect("write aa");
    std::fs::write(base.join("sub/bbb"), "2").expect("write bbb");
    std::fs::create_dir_all(base.join("empty")).expect("mkdir empty");
    base
}

fn full_ops() -> Vec<FsOperation> {
    vec![
        FsOperation::Read,
        FsOperation::Write,
        FsOperation::Create,
        FsOperation::Delete,
        FsOperation::Metadata,
        FsOperation::List,
        FsOperation::RecursiveDelete,
    ]
}

fn mounts_caps(mounts: &[Mount<'_>]) -> CapabilitySet {
    if mounts.is_empty() {
        return CapabilitySet::empty();
    }
    let pid = NonZeroU128::new(1).expect("non-zero");
    let roots: Vec<FilesystemRoot> = mounts
        .iter()
        .map(|m| {
            let handle = OsDirectoryHandle::new(m.base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
            FilesystemRoot::new(
                MountName::new(m.name).expect("mount"),
                pid,
                m.ops.iter().copied().collect(),
                SymlinkPolicy::DenyAll,
                Arc::new(handle),
            )
            .expect("root")
        })
        .collect();
    CapabilitySet::builder()
        .filesystem(FilesystemCapability::new(roots).expect("fs"))
        .expect("grant filesystem")
        .build()
}

/// `text` を `backend` で監査付きに走らせた envelope 列。`max_collection` があれば budget へ入れる。
fn run_backend(
    backend: Backend,
    text: &'static str,
    caps: CapabilitySet,
    max_collection: Option<u64>,
) -> Vec<AuditEnvelope> {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    if let Some(limit) = max_collection {
        budget.max_collection_elements = limit;
    }
    let request = EmbeddingRequest::new(budget, clock)
        .expect("same domain")
        .with_execution_id(ExecutionId::new(9u128.try_into().expect("nonzero")))
        .with_capabilities(caps);
    let _ = engine.run_audited(&linked, &mut ctx, request);
    sink.snapshot()
}

const BACKENDS: [Backend; 2] = [Backend::TreeWalk, Backend::VmExperimental];

/// host-call triple（3 event ずつ）の列。
fn triples(envelopes: &[AuditEnvelope]) -> Vec<[&AuditEvent; 3]> {
    let events = host_call_events(envelopes);
    assert_eq!(events.len() % 3, 0, "triple は 3 event ずつ");
    events
        .chunks(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect::<Vec<_>>()
}

fn started<'a>(t: &[&'a AuditEvent; 3]) -> (&'static str, &'a AuditPayload, u64) {
    match t[0] {
        AuditEvent::HostCallStarted {
            function,
            request,
            request_bytes,
            ..
        } => (
            Box::leak(function.clone().into_boxed_str()),
            request,
            *request_bytes,
        ),
        other => panic!("{other:?}"),
    }
}

fn decision<'a>(t: &[&'a AuditEvent; 3]) -> (CapabilityDecisionKind, &'a AuditPayload) {
    match t[1] {
        AuditEvent::CapabilityDecision {
            decision, resource, ..
        } => (*decision, resource),
        other => panic!("{other:?}"),
    }
}

fn finished(t: &[&AuditEvent; 3]) -> (HostCallOutcome, EffectStatus, Option<String>, u64) {
    match t[2] {
        AuditEvent::HostCallFinished {
            outcome,
            effect_status,
            error_code,
            response_bytes,
            ..
        } => (
            *outcome,
            *effect_status,
            error_code.clone(),
            *response_bytes,
        ),
        other => panic!("{other:?}"),
    }
}

fn terminal_may_remain(envelopes: &[AuditEnvelope]) -> bool {
    match &envelopes.last().expect("non-empty").event {
        AuditEvent::Terminal {
            host_effects_may_remain,
            ..
        } => *host_effects_may_remain,
        other => panic!("{other:?}"),
    }
}

const AFS_ALLOW_SOURCE: &str = "let a = path_exists(\"@data/f\")\n\
let b = is_file(\"@data/f\")\n\
let c = is_dir(\"@data/sub\")\n\
let d = file_size(\"@data/f\")\n\
let e = list_dir(\"@data/sub\")\n\
mkdir(\"@data/nd\")\n\
rename(\"@data/f\", \"@data/g\")\n\
remove(\"@data/g\")\n\
remove_dir(\"@data/nd\")\n\
mkdir(\"@data/tr\")\n\
remove_tree(\"@data/tr\")\n";

/// AFS-AT-01: 10 個の Allow の triple。
#[test]
fn afs_at_01_ten_builtins_emit_allow_triples() {
    for backend in BACKENDS {
        let base = afs_dir("afs01");
        let caps = mounts_caps(&[Mount {
            name: "data",
            base: &base,
            ops: full_ops(),
        }]);
        let envelopes = run_backend(backend, AFS_ALLOW_SOURCE, caps, None);
        let ts = triples(&envelopes);
        let names = [
            "path_exists",
            "is_file",
            "is_dir",
            "file_size",
            "list_dir",
            "mkdir",
            "rename",
            "remove",
            "remove_dir",
            "mkdir",
            "remove_tree",
        ];
        assert_eq!(ts.len(), names.len(), "{backend:?}");
        let mutating = ["mkdir", "rename", "remove", "remove_dir", "remove_tree"];
        for (i, (t, name)) in ts.iter().zip(names).enumerate() {
            let (function, request, request_bytes) = started(t);
            assert_eq!(function, name);
            assert_eq!(request_bytes, 0);
            // operation_id は 0 から単調、triple 内で同じ。
            for event in t {
                let (op, call) = match event {
                    AuditEvent::HostCallStarted {
                        operation_id,
                        call_id,
                        ..
                    } => (*operation_id, Some(*call_id)),
                    AuditEvent::CapabilityDecision {
                        operation_id,
                        call_id,
                        ..
                    } => (*operation_id, *call_id),
                    AuditEvent::HostCallFinished {
                        operation_id,
                        call_id,
                        ..
                    } => (*operation_id, Some(*call_id)),
                    other => panic!("{other:?}"),
                };
                assert_eq!(op, i as u64);
                assert_eq!(call, Some(i as u64));
            }
            let (dec, resource) = decision(t);
            assert_eq!(dec, CapabilityDecisionKind::Allow, "{name}");
            match &resource.fields["rule_id"] {
                AuditField::Revealed {
                    value: tsumugi::AuditValue::Scalar(tsumugi::AuditScalar::Utf8(rule_id)),
                    ..
                } => assert_eq!(rule_id, "mount-granted", "{name}"),
                other => panic!("{name}: rule_id {other:?}"),
            }
            let (outcome, effect, code, response_bytes) = finished(t);
            assert_eq!(outcome, HostCallOutcome::Success, "{name}");
            assert_eq!(code, None);
            assert_eq!(
                effect,
                if mutating.contains(&name) {
                    EffectStatus::Committed
                } else {
                    EffectStatus::None
                },
                "{name}"
            );
            assert_eq!(response_bytes, if name == "list_dir" { 5 } else { 0 });
            let digest = |key: &str| match &resource.fields[key] {
                AuditField::HmacSha256 { digest, .. } => *digest,
                other => panic!("{key}: {other:?}"),
            };
            if name == "rename" {
                assert!(!resource.fields.contains_key("path"));
                assert_ne!(digest("source_path"), digest("destination_path"));
            } else {
                assert!(!resource.fields.contains_key("source_path"));
                digest("path");
            }
            let AuditField::Revealed {
                value: tsumugi::AuditValue::Sequence(args),
                ..
            } = &request.fields["arguments"]
            else {
                panic!("arguments");
            };
            assert_eq!(args.len(), if name == "rename" { 2 } else { 1 });
            // 直前の event は §7.3 の flush の BudgetCharged。
            let pos = envelopes
                .iter()
                .position(|e| std::ptr::eq(&e.event, t[0]))
                .expect("position");
            assert!(
                matches!(envelopes[pos - 1].event, AuditEvent::BudgetCharged { .. }),
                "{backend:?} {name}: Started の直前は BudgetCharged"
            );
        }
        assert!(terminal_may_remain(&envelopes));
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// 10 個の呼び出し（`try` で囲み、拒否されても続ける）。path は `{p}`、rename の移動先は `{q}`。
fn ten_caught(p: &str, q: &str) -> &'static str {
    let calls = [
        format!("path_exists(\"{p}\")"),
        format!("is_file(\"{p}\")"),
        format!("is_dir(\"{p}\")"),
        format!("file_size(\"{p}\")"),
        format!("list_dir(\"{p}\")"),
        format!("mkdir(\"{p}\")"),
        format!("rename(\"{p}\", \"{q}\")"),
        format!("remove(\"{p}\")"),
        format!("remove_dir(\"{p}\")"),
        format!("remove_tree(\"{p}\")"),
    ];
    let text: String = calls
        .iter()
        .map(|c| format!("try\n    {c}\ncatch e\n    let n = 1\nend\n"))
        .collect();
    Box::leak(text.into_boxed_str())
}

fn assert_all_denied(envelopes: &[AuditEnvelope], count: usize, what: &str) {
    let ts = triples(envelopes);
    assert_eq!(ts.len(), count, "{what}");
    for t in &ts {
        let (function, request, _) = started(t);
        let (dec, resource) = decision(t);
        assert_eq!(dec, CapabilityDecisionKind::Deny, "{what} {function}");
        let (outcome, effect, _, _) = finished(t);
        assert_eq!(outcome, HostCallOutcome::Denied);
        assert_eq!(effect, EffectStatus::None);
        for key in ["path", "source_path", "destination_path"] {
            if let Some(field) = resource.fields.get(key) {
                assert!(
                    matches!(field, AuditField::Omitted { .. }),
                    "{what} {function} {key}: {field:?}"
                );
            }
        }
        assert_eq!(
            resource.fields.contains_key("source_path"),
            function == "rename"
        );
        let AuditField::Revealed {
            value: tsumugi::AuditValue::Sequence(args),
            ..
        } = &request.fields["arguments"]
        else {
            panic!("arguments");
        };
        assert!(args.iter().all(|a| matches!(a, AuditField::Omitted { .. })));
    }
    let rendered = format!("{envelopes:?}");
    assert!(
        !rendered.contains("CANARY"),
        "{what}: requested path が現れる"
    );
}

/// AFS-AT-02: Deny（未 grant・operation 未 grant・lexical error）と raw の非露出。
#[test]
fn afs_at_02_denied_triples_hide_paths() {
    for backend in BACKENDS {
        let base = afs_dir("afs02");
        // 未 grant。
        let envelopes = run_backend(
            backend,
            ten_caught("@data/CANARY", "@data/CANARY2"),
            mounts_caps(&[]),
            None,
        );
        assert_all_denied(&envelopes, 10, "ungranted");
        assert!(!terminal_may_remain(&envelopes));
        // operation 未 grant（Read だけ）。
        let read_only = || {
            mounts_caps(&[Mount {
                name: "data",
                base: &base,
                ops: vec![FsOperation::Read],
            }])
        };
        let envelopes = run_backend(
            backend,
            ten_caught("@data/CANARY", "@data/CANARY2"),
            read_only(),
            None,
        );
        // Read だけでも `path_exists` などは Metadata が要るので 10 個すべて Deny。
        assert_all_denied(&envelopes, 10, "operation");
        // 存在する path と存在しない path で triple が同じ（同じ長さの名前）。
        let exists = run_backend(backend, ten_caught("@data/f", "@data/g"), read_only(), None);
        let missing = run_backend(backend, ten_caught("@data/m", "@data/g"), read_only(), None);
        let shape = |envelopes: &[AuditEnvelope]| {
            let mut s = String::new();
            for t in triples(envelopes) {
                let (_, dec) = decision(&t);
                s.push_str(&format!("{:?}{:?}", finished(&t), dec));
            }
            s
        };
        assert_eq!(shape(&exists), shape(&missing));
        // lexical error（絶対 path）。
        let envelopes = run_backend(
            backend,
            ten_caught("/CANARY", "/CANARY2"),
            read_only(),
            None,
        );
        assert_all_denied(&envelopes, 10, "lexical");
        for t in triples(&envelopes) {
            assert_eq!(finished(&t).2.as_deref(), Some("argument"));
        }
        // rename: 移動元だけ通り移動先が拒否される / 移動先の Delete が無い。
        let other = afs_dir("afs02b");
        let two = |dest_ops: Vec<FsOperation>| {
            mounts_caps(&[
                Mount {
                    name: "data",
                    base: &base,
                    ops: full_ops(),
                },
                Mount {
                    name: "dst",
                    base: &other,
                    ops: dest_ops,
                },
            ])
        };
        for dest_ops in [vec![FsOperation::Metadata], vec![FsOperation::Create]] {
            let envelopes = run_backend(
                backend,
                "try\n    rename(\"@data/f\", \"@dst/CANARY\")\ncatch e\n    let n = 1\nend\n",
                two(dest_ops),
                None,
            );
            assert_all_denied(&envelopes, 1, "rename dest");
            assert!(base.join("f").exists(), "拒否では何も動かない");
        }
        // list_dir で Metadata が無い。
        let list_only = mounts_caps(&[Mount {
            name: "data",
            base: &base,
            ops: vec![FsOperation::List],
        }]);
        let envelopes = run_backend(
            backend,
            "try\n    list_dir(\"@data/sub\")\ncatch e\n    let n = 1\nend\n",
            list_only,
            None,
        );
        assert_all_denied(&envelopes, 1, "list_dir metadata");
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&other);
    }
}

/// AFS-AT-03: 失敗の分類と外部効果の flag。
#[test]
fn afs_at_03_failure_classification_and_effect_flag() {
    for backend in BACKENDS {
        let base = afs_dir("afs03");
        let caps = || {
            mounts_caps(&[Mount {
                name: "data",
                base: &base,
                ops: full_ops(),
            }])
        };
        let text = "try\n    mkdir(\"@data/sub\")\ncatch e\n    let n = 1\nend\n\
try\n    remove_dir(\"@data/sub\")\ncatch e\n    let n = 1\nend\n\
try\n    remove(\"@data/missing\")\ncatch e\n    let n = 1\nend\n";
        let envelopes = run_backend(backend, text, caps(), None);
        let ts = triples(&envelopes);
        assert_eq!(ts.len(), 3);
        for t in &ts {
            let (dec, _) = decision(t);
            assert_eq!(dec, CapabilityDecisionKind::Allow);
            let (outcome, effect, code, _) = finished(t);
            assert_eq!(outcome, HostCallOutcome::HostError);
            assert_eq!(effect, EffectStatus::Unknown);
            assert_eq!(code.as_deref(), Some("host"));
        }
        assert!(terminal_may_remain(&envelopes));
        // 読むだけの builtin の host error は effect None。
        let envelopes = run_backend(
            backend,
            "try\n    file_size(\"@data/missing\")\ncatch e\n    let n = 1\nend\n",
            caps(),
            None,
        );
        let ts = triples(&envelopes);
        assert_eq!(ts.len(), 1);
        let (outcome, effect, code, _) = finished(&ts[0]);
        assert_eq!(
            (outcome, effect, code.as_deref()),
            (HostCallOutcome::HostError, EffectStatus::None, Some("host"))
        );
        assert!(!terminal_may_remain(&envelopes));
        // collection limit（budget の停止。catch できないので 1 回ずつ別の run にする）:
        // list_dir（2 件の directory）と read_lines（2 行の file）。
        std::fs::write(base.join("two"), "a\nb\n").expect("write");
        for text in ["list_dir(\"@data/sub\")\n", "read_lines(\"@data/two\")\n"] {
            let envelopes = run_backend(backend, text, caps(), Some(1));
            let ts = triples(&envelopes);
            assert_eq!(ts.len(), 1, "{text}");
            let (dec, _) = decision(&ts[0]);
            assert_eq!(dec, CapabilityDecisionKind::Allow);
            let (outcome, effect, code, _) = finished(&ts[0]);
            assert_eq!(outcome, HostCallOutcome::HostError);
            assert_eq!(effect, EffectStatus::None);
            assert_eq!(code.as_deref(), Some("collection_limit"));
            assert!(!terminal_may_remain(&envelopes));
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}

// -----------------------------------------------------------------------------
// audit-host-boundary-scope（AHB-AT-01..03）: print / input / now / exit が host-call triple を出す。
// `env` は判断 Q1 = A（PR #700）で fix-env-key-audit-bytes へ移したので、triple を出さないことを確かめる。
// tree と VM の両方で同じ観測になる。AHB-AT-04 は tests/audit_redaction.rs、AHB-AT-05（差分テスト）は
// tests/vm_parity.rs。
// -----------------------------------------------------------------------------

mod ahb {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};
    use tsumugi::capability::{FixedClock, InputLine};
    use tsumugi::{
        AdapterError, AuditFieldClass, AuditScalar, AuditValue, DataClassification,
        EnvironmentSnapshot, EnvironmentValue, Input, Output, ProcessExit, RedactionPolicy,
    };

    const NOW_SECS: u64 = 1_700_000_000;

    fn pid() -> NonZeroU128 {
        NonZeroU128::new(5).expect("non-zero")
    }

    pub struct Capture(pub Mutex<Vec<u8>>);
    impl Output for Capture {
        fn policy_id(&self) -> NonZeroU128 {
            pid()
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    struct FailOutput;
    impl Output for FailOutput {
        fn policy_id(&self) -> NonZeroU128 {
            pid()
        }
        fn write_all(&self, _: &[u8]) -> Result<(), AdapterError> {
            Err(AdapterError::Host("broken pipe".to_string()))
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    /// 決まった行を返し、尽きたら EOF を返す。
    struct Lines(Mutex<Vec<String>>);
    impl Input for Lines {
        fn policy_id(&self) -> NonZeroU128 {
            pid()
        }
        fn read_line(&self) -> Result<InputLine, AdapterError> {
            let mut lines = self.0.lock().expect("lock");
            if lines.is_empty() {
                Ok(InputLine::Eof)
            } else {
                Ok(InputLine::Line(lines.remove(0)))
            }
        }
    }

    struct FailInput;
    impl Input for FailInput {
        fn policy_id(&self) -> NonZeroU128 {
            pid()
        }
        fn read_line(&self) -> Result<InputLine, AdapterError> {
            Err(AdapterError::Host("closed".to_string()))
        }
    }

    /// authority のうち grant するもの（`env` は triple を出さないことの確かめに使う）。
    #[derive(Clone, Copy, Default)]
    pub struct Grant {
        pub stdout: bool,
        pub stdin: bool,
        pub env: bool,
        pub clock: bool,
        pub exit: bool,
        pub fail_stdout: bool,
        pub fail_stdin: bool,
    }

    pub const ALL: Grant = Grant {
        stdout: true,
        stdin: true,
        env: true,
        clock: true,
        exit: true,
        fail_stdout: false,
        fail_stdin: false,
    };

    fn caps(grant: Grant) -> CapabilitySet {
        let mut builder = CapabilitySet::builder();
        if grant.stdout {
            let out: Arc<dyn Output> = if grant.fail_stdout {
                Arc::new(FailOutput)
            } else {
                Arc::new(Capture(Mutex::new(Vec::new())))
            };
            builder = builder.stdout(out).expect("stdout");
        }
        if grant.stdin {
            let input: Arc<dyn Input> = if grant.fail_stdin {
                Arc::new(FailInput)
            } else {
                Arc::new(Lines(Mutex::new(vec!["abcdef".to_string()])))
            };
            builder = builder.stdin(input).expect("stdin");
        }
        if grant.env {
            let snapshot = EnvironmentSnapshot::from_entries([
                (
                    "PUB".to_string(),
                    EnvironmentValue::new("pub-value", DataClassification::Public).expect("v"),
                ),
                (
                    "SEC".to_string(),
                    EnvironmentValue::new("s3cr3t-token", DataClassification::Secret).expect("v"),
                ),
            ])
            .expect("snapshot");
            builder = builder.environment(snapshot).expect("env");
        }
        if grant.clock {
            let clock = FixedClock::new(
                pid(),
                SystemTime::UNIX_EPOCH + Duration::from_secs(NOW_SECS),
            );
            builder = builder.clock(Arc::new(clock)).expect("clock");
        }
        if grant.exit {
            builder = builder.process_exit(ProcessExit::new(pid())).expect("exit");
        }
        builder.build()
    }

    pub struct Run {
        pub envelopes: Vec<AuditEnvelope>,
        pub exited: Option<u8>,
    }

    pub fn run(
        backend: Backend,
        text: &str,
        grant: Grant,
        policy: Option<RedactionPolicy>,
        tweak: impl FnOnce(&mut BudgetConfig),
    ) -> Run {
        let sink = Arc::new(InMemoryAuditSink::new());
        let mut builder = EmbeddingEngine::builder()
            .config(EngineConfig {
                backend,
                language_revision: LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .audit_sink(sink.clone() as Arc<dyn AuditSink>);
        if let Some(policy) = policy {
            builder = builder.audit_redaction_policy_for_test(policy);
        }
        let engine = builder.build().expect("build");
        let text: &'static str = Box::leak(text.to_string().into_boxed_str());
        let script = link_source(&engine, "m", text);
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        tweak(&mut budget);
        let request = EmbeddingRequest::new(budget, clock)
            .expect("same domain")
            .with_execution_id(ExecutionId::new(9u128.try_into().expect("nonzero")))
            .with_capabilities(caps(grant));
        let audited = engine.run_audited(&linked, &mut ctx, request);
        let exited = match audited.outcome() {
            Some(EmbeddingOutcome::Exited { code, .. }) => Some(*code),
            _ => None,
        };
        Run {
            envelopes: sink.snapshot(),
            exited,
        }
    }

    pub fn id(grant_all: Grant, backend: Backend, text: &'static str) -> Run {
        run(backend, text, grant_all, None, |_| {})
    }

    struct Decision<'a> {
        capability: &'a str,
        action: &'a str,
        rule_id: &'a str,
        decision: CapabilityDecisionKind,
        resource: &'a AuditPayload,
    }

    fn decision_of<'a>(t: &[&'a AuditEvent; 3]) -> Decision<'a> {
        match t[1] {
            AuditEvent::CapabilityDecision {
                capability,
                action,
                rule_id,
                decision,
                resource,
                ..
            } => Decision {
                capability,
                action,
                rule_id,
                decision: *decision,
                resource,
            },
            other => panic!("{other:?}"),
        }
    }

    fn ids(t: &[&AuditEvent; 3]) -> (u64, u64) {
        match (t[0], t[1], t[2]) {
            (
                AuditEvent::HostCallStarted {
                    operation_id: a,
                    call_id: b,
                    ..
                },
                AuditEvent::CapabilityDecision {
                    operation_id: c,
                    call_id: Some(d),
                    ..
                },
                AuditEvent::HostCallFinished {
                    operation_id: e,
                    call_id: f,
                    ..
                },
            ) => {
                assert!(a == c && c == e && b == d && d == f && a == b, "ID 相関");
                (*a, *b)
            }
            other => panic!("{other:?}"),
        }
    }

    fn field<'a>(payload: &'a AuditPayload, name: &str) -> &'a AuditField {
        payload.fields.get(name).unwrap_or_else(|| panic!("{name}"))
    }

    fn ident(payload: &AuditPayload, name: &str) -> String {
        match field(payload, name) {
            AuditField::Revealed {
                value: AuditValue::Scalar(AuditScalar::Utf8(s)),
                ..
            } => s.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn arguments(request: &AuditPayload) -> (&Vec<AuditField>, u64) {
        match field(request, "arguments") {
            AuditField::Revealed {
                class,
                value: AuditValue::Sequence(items),
                original_bytes,
            } => {
                assert_eq!(*class, AuditFieldClass::Public);
                (items, *original_bytes)
            }
            other => panic!("{other:?}"),
        }
    }

    fn body_class(f: &AuditField) -> AuditFieldClass {
        match f {
            AuditField::Revealed { class, .. } | AuditField::Omitted { class, .. } => *class,
            other => panic!("{other:?}"),
        }
    }

    /// AHB-AT-01: 4 つを Allow で呼ぶ。Environment を grant した `env("PUB")` は triple を出さない。
    #[test]
    fn ahb_at_01_allow_triples() {
        for backend in BACKENDS {
            let text =
                "print(\"hi\", 1)\nlet l = input()\nlet k = env(\"PUB\")\nlet n = now()\nexit(3)\n";
            let r = id(ALL, backend, text);
            assert_eq!(r.exited, Some(3));
            let ts = triples(&r.envelopes);
            assert_eq!(ts.len(), 4, "{backend:?}: env は triple を出さない");
            let expected = [
                ("print", "stdout", EffectStatus::Committed),
                ("input", "stdin", EffectStatus::None),
                ("now", "clock", EffectStatus::None),
                ("exit", "process_exit", EffectStatus::None),
            ];
            for (i, (t, (name, cap, effect))) in ts.iter().zip(expected).enumerate() {
                assert_eq!(ids(t), (i as u64, i as u64), "operation_id は 0 から単調");
                let (function, request, request_bytes) = started(t);
                assert_eq!(function, name);
                let d = decision_of(t);
                assert_eq!(
                    (d.capability, d.action, d.rule_id, d.decision),
                    (
                        cap,
                        name,
                        "capability-granted",
                        CapabilityDecisionKind::Allow
                    )
                );
                assert_eq!(ident(d.resource, "capability"), cap);
                assert_eq!(ident(d.resource, "rule_id"), "capability-granted");
                let (outcome, status, code, response_bytes) = finished(t);
                assert_eq!(outcome, HostCallOutcome::Success);
                assert_eq!((status, code), (effect, None));
                // request_bytes / response_bytes
                assert_eq!(
                    request_bytes,
                    if name == "print" {
                        "hi 1".len() as u64 + 1
                    } else {
                        0
                    }
                );
                assert_eq!(response_bytes, if name == "input" { 6 } else { 0 });
                // arguments の要素数と class
                let (items, _) = arguments(request);
                let (n, class) = match name {
                    "print" | "exit" => (1, Some(AuditFieldClass::Body)),
                    _ => (0, None),
                };
                assert_eq!(items.len(), n, "{name}");
                if let Some(class) = class {
                    assert_eq!(body_class(&items[0]), class, "{name}");
                }
                assert_eq!(ident(request, "function"), name);
                assert_eq!(ident(d.resource, "action"), name);
                assert!(!d.resource.fields.contains_key("key"));
            }
            // §7.3: 各 HostCallStarted の直前までに、それより前の消費の BudgetCharged が出ている。
            for (i, e) in r.envelopes.iter().enumerate() {
                if matches!(e.event, AuditEvent::HostCallStarted { .. }) {
                    assert!(
                        is_charged(&r.envelopes[i - 1]),
                        "{backend:?}: Started の直前は BudgetCharged"
                    );
                }
            }
            // exit の triple は Terminal（Exited）より前。
            let last = r.envelopes.len() - 1;
            assert!(matches!(
                r.envelopes[last].event,
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::Exited(3),
                    host_effects_may_remain: true,
                    ..
                }
            ));
            let finished_exit = r
                .envelopes
                .iter()
                .rposition(|e| matches!(e.event, AuditEvent::HostCallFinished { .. }))
                .expect("finished");
            assert!(finished_exit < last);
            // print を含まない実行の flag は false。
            let r = id(
                ALL,
                backend,
                "let l = input()\nlet k = env(\"PUB\")\nlet n = now()\n",
            );
            assert_eq!(
                triples(&r.envelopes).len(),
                2,
                "{backend:?}: env は triple を出さない"
            );
            assert!(!terminal_may_remain(&r.envelopes), "{backend:?}");
            // Environment を grant した env("K") だけの実行は HostCallStarted を出さない。
            let r = id(
                ALL,
                backend,
                "let k = env(\"PUB\")\nlet m = env(\"NONE\")\n",
            );
            assert_eq!(host_call_events(&r.envelopes).len(), 0, "{backend:?}");
        }
    }

    const UNGRANTED: &str = "try\n    print(\"a\")\ncatch e\n    let a = 1\nend\n\
try\n    input()\ncatch e\n    let a = 1\nend\n\
try\n    env(\"PUB\")\ncatch e\n    let a = 1\nend\n\
try\n    now()\ncatch e\n    let a = 1\nend\n\
try\n    exit(1)\ncatch e\n    let a = 1\nend\n";

    /// AHB-AT-02: Deny と、triple を出さない呼び出し。
    #[test]
    fn ahb_at_02_deny_and_no_triple() {
        for backend in BACKENDS {
            let r = id(Grant::default(), backend, UNGRANTED);
            let ts = triples(&r.envelopes);
            // 未 grant の env は triple を出さない（fix-env-key-audit-bytes へ移した）。
            assert_eq!(ts.len(), 4, "{backend:?}");
            let names: Vec<&str> = ts.iter().map(|t| started(t).0).collect();
            assert_eq!(names, ["print", "input", "now", "exit"], "{backend:?}");
            for t in &ts {
                let d = decision_of(t);
                assert_eq!(d.decision, CapabilityDecisionKind::Deny);
                assert_eq!(d.rule_id, "deny-by-default");
                let (outcome, status, code, _) = finished(t);
                assert_eq!(outcome, HostCallOutcome::Denied);
                assert_eq!(status, EffectStatus::None);
                assert_eq!(code.as_deref(), Some("capability"));
            }
            assert!(!terminal_may_remain(&r.envelopes));
            // 範囲外の code の exit は、authority の有無にかかわらず Deny / argument。
            for grant in [
                Grant::default(),
                Grant {
                    exit: true,
                    ..Grant::default()
                },
            ] {
                let r = id(
                    grant,
                    backend,
                    "try\n    exit(300)\ncatch e\n    let a = 1\nend\n",
                );
                let ts = triples(&r.envelopes);
                assert_eq!(ts.len(), 1);
                let d = decision_of(&ts[0]);
                assert_eq!(d.decision, CapabilityDecisionKind::Deny);
                assert_eq!(d.rule_id, "invalid-argument");
                let (outcome, status, code, _) = finished(&ts[0]);
                assert_eq!(
                    (outcome, status, code.as_deref()),
                    (
                        HostCallOutcome::Denied,
                        EffectStatus::None,
                        Some("argument")
                    )
                );
            }
            // env の引数が Str でない呼び出しは triple を出さない。
            let r = id(
                ALL,
                backend,
                "try\n    env(1)\ncatch e\n    let a = 1\nend\n",
            );
            assert_eq!(triples(&r.envelopes).len(), 0);
            // host call attempt の課金で止まる呼び出しは triple を出さない（fuel を 1 ずつ変える）。
            for fuel in 1..=400u64 {
                let r = run(backend, "print(\"x\")\n", ALL, None, |b| {
                    b.total_fuel = fuel
                });
                let completed = matches!(
                    r.envelopes.last().map(|e| &e.event),
                    Some(AuditEvent::Terminal {
                        outcome: TerminalOutcome::Completed,
                        ..
                    })
                );
                assert_eq!(
                    triples(&r.envelopes).len(),
                    usize::from(completed),
                    "{backend:?} fuel={fuel}"
                );
            }
        }
    }

    /// AHB-AT-03: host error と、Allow の後の失敗。
    #[test]
    fn ahb_at_03_host_error() {
        for backend in BACKENDS {
            let r = id(
                Grant {
                    fail_stdout: true,
                    ..ALL
                },
                backend,
                "try\n    print(\"a\")\ncatch e\n    let a = 1\nend\n",
            );
            let ts = triples(&r.envelopes);
            assert_eq!(ts.len(), 1);
            let d = decision_of(&ts[0]);
            assert_eq!(d.decision, CapabilityDecisionKind::Allow);
            let (outcome, status, code, _) = finished(&ts[0]);
            assert_eq!(
                (outcome, status, code.as_deref()),
                (
                    HostCallOutcome::HostError,
                    EffectStatus::Unknown,
                    Some("host")
                )
            );
            assert!(terminal_may_remain(&r.envelopes), "{backend:?}");
            let r = id(
                Grant {
                    fail_stdin: true,
                    ..ALL
                },
                backend,
                "try\n    input()\ncatch e\n    let a = 1\nend\n",
            );
            let ts = triples(&r.envelopes);
            assert_eq!(ts.len(), 1);
            let (outcome, status, code, _) = finished(&ts[0]);
            assert_eq!(
                (outcome, status, code.as_deref()),
                (HostCallOutcome::HostError, EffectStatus::None, Some("host"))
            );
            assert!(!terminal_may_remain(&r.envelopes));
            // 入力の byte の上限を超える行（"abcdef" は 6 byte）。
            let r = run(backend, "let l = input()\n", ALL, None, |b| {
                b.max_input_bytes = 5
            });
            let ts = triples(&r.envelopes);
            assert_eq!(ts.len(), 1, "{backend:?}");
            let d = decision_of(&ts[0]);
            assert_eq!(d.decision, CapabilityDecisionKind::Allow);
            let (outcome, status, code, _) = finished(&ts[0]);
            assert_eq!(
                (outcome, status),
                (HostCallOutcome::HostError, EffectStatus::None)
            );
            // 入力の byte の上限超過は IoLimit で止まる。error_code はその kind の文字列。
            assert_eq!(
                code.as_deref(),
                Some(tsumugi::error::ErrorKind::IoLimit.as_str()),
                "{backend:?}"
            );
        }
    }

    /// fuel の停止（`BudgetExceeded(Fuel)`）が error 値になるときの kind の文字列。
    const FUEL_ERROR_KIND: &str = "limit";

    /// Terminal の outcome と usage。
    fn terminal(envelopes: &[AuditEnvelope]) -> (TerminalOutcome, tsumugi::budget::BudgetUsage) {
        match &envelopes.last().expect("non-empty").event {
            AuditEvent::Terminal { outcome, usage, .. } => (outcome.clone(), *usage),
            other => panic!("{other:?}"),
        }
    }

    fn started_count(envelopes: &[AuditEnvelope]) -> usize {
        envelopes
            .iter()
            .filter(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }))
            .count()
    }

    /// 関数本体の中で `try` / `catch` で囲んだ `call` を 100 回まわす script。
    fn loop_in_fn(call: &str) -> String {
        format!(
            "fn work()\n  let i = 0\n  while i < 100\n    try\n      {call}\n    catch e\n      let a = 1\n    end\n    i = i + 1\n  end\nend\nwork()\n"
        )
    }

    /// AHB-AT-02（issue #694・PR #700 の読み足し）: 関数本体の中の繰り返しは `max_host_calls` で
    /// `BudgetExceeded(HostCalls)` で止まり、配送された `HostCallStarted` は `max_host_calls` 以下。
    /// count で止まった最後の呼び出しは triple を出さない。`env` は triple を出さない。
    #[test]
    fn ahb_at_02_loop_in_fn_bounded_by_host_calls() {
        const MAX: u64 = 20;
        let clock_only = Grant {
            clock: true,
            ..Grant::default()
        };
        let env_only = Grant {
            env: true,
            ..Grant::default()
        };
        // (呼び出し, grant, triple を出すか)
        let cases: [(&str, Grant, bool); 6] = [
            ("now()", Grant::default(), true),
            ("now()", clock_only, true),
            ("exit(256)", Grant::default(), true),
            ("input()", Grant::default(), true),
            ("env(\"K\")", Grant::default(), false),
            ("env(\"NONE\")", env_only, false),
        ];
        for backend in BACKENDS {
            for (call, grant, emits) in cases {
                let r = run(backend, &loop_in_fn(call), grant, None, |b| {
                    b.max_host_calls = MAX
                });
                let (outcome, usage) = terminal(&r.envelopes);
                assert_eq!(
                    outcome,
                    TerminalOutcome::BudgetExceeded(tsumugi::BudgetResource::HostCalls),
                    "{backend:?} {call}"
                );
                assert_eq!(usage.committed.host_calls, MAX, "{backend:?} {call}");
                let started = started_count(&r.envelopes);
                assert!(started as u64 <= MAX, "{backend:?} {call}: {started}");
                // count で止まった（MAX + 1 回目の）呼び出しは triple を出さない。
                let expected = if emits { MAX as usize } else { 0 };
                assert_eq!(started, expected, "{backend:?} {call}");
                assert_eq!(triples(&r.envelopes).len(), expected, "{backend:?} {call}");
            }
        }
    }

    /// AHB-AT-02（PR #700 の読み足し）: `env` の key の fuel で止まる呼び出しは triple を出さず、
    /// `host_calls` も増えない。
    #[test]
    fn ahb_at_02_env_key_fuel_stop_has_no_triple() {
        // key は 12,800 byte（key の fuel は ceil(12800 / 64) = 200）。
        let key = "k".repeat(12_800);
        let text = format!("let r = env(\"{key}\")\n");
        let env_only = Grant {
            env: true,
            ..Grant::default()
        };
        for backend in BACKENDS {
            let attempt = |fuel: u64| {
                let r = run(backend, &text, env_only, None, |b| b.total_fuel = fuel);
                let (outcome, usage) = terminal(&r.envelopes);
                (outcome, usage, started_count(&r.envelopes))
            };
            // 完走する最小の fuel を二分探索で求める。
            let (mut lo, mut hi) = (1u64, 1u64 << 20);
            assert_eq!(attempt(hi).0, TerminalOutcome::Completed, "{backend:?}");
            while lo < hi {
                let mid = (lo + hi) / 2;
                if attempt(mid).0 == TerminalOutcome::Completed {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            let (_, usage, started) = attempt(lo);
            assert_eq!(
                (usage.committed.host_calls, started),
                (1, 0),
                "{backend:?}: 完走しても triple なし"
            );
            // key の fuel（200）の途中に当たる total_fuel では、count より前で止まる。
            let (outcome, usage, started) = attempt(lo - 100);
            assert_eq!(
                outcome,
                TerminalOutcome::BudgetExceeded(tsumugi::BudgetResource::Fuel),
                "{backend:?}"
            );
            assert_eq!(
                usage.committed.host_calls, 0,
                "{backend:?}: count より前で止まる"
            );
            assert_eq!(started, 0, "{backend:?}");
        }
    }

    /// AHB-AT-03（issue #694 の読み足し）: `input` の結果の copy の fuel で尽きた呼び出しは
    /// Allow / `HostError` / `error_code` が fuel の停止の kind の文字列になる。
    #[test]
    fn ahb_at_03_input_copy_fuel_host_error() {
        for backend in BACKENDS {
            let mut seen = 0;
            for fuel in 1..=400u64 {
                let r = run(backend, "let l = input()\n", ALL, None, |b| {
                    b.total_fuel = fuel
                });
                let ts = triples(&r.envelopes);
                if ts.is_empty() {
                    continue;
                }
                let (outcome, status, code, _) = finished(&ts[0]);
                if outcome != HostCallOutcome::HostError {
                    continue;
                }
                // triple を出した後で fuel が尽きた実行。copy の fuel で尽きている。
                seen += 1;
                assert_eq!(decision_of(&ts[0]).decision, CapabilityDecisionKind::Allow);
                assert_eq!(status, EffectStatus::None);
                assert_eq!(
                    terminal(&r.envelopes).0,
                    TerminalOutcome::BudgetExceeded(tsumugi::BudgetResource::Fuel),
                    "{backend:?} fuel={fuel}"
                );
                assert_eq!(
                    code.as_deref(),
                    Some(FUEL_ERROR_KIND),
                    "{backend:?} fuel={fuel}"
                );
            }
            assert!(
                seen >= 1,
                "{backend:?}: copy の fuel で尽きる total_fuel がある"
            );
        }
    }
}

// -----------------------------------------------------------------------------
// audit-host-function-scope: 登録 host function の host-call triple（AHF-AT-01・02・03 の一部）
// -----------------------------------------------------------------------------

mod ahf {
    use std::num::{NonZeroU64, NonZeroU128};
    pub(super) use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) use tsumugi::{
        AdapterError, AuditEnvelope, AuditEvent, AuditField, AuditFieldClass, AuditSink,
        AuditValuePolicy, BudgetConfig, BudgetResource, CapabilityCallContext,
        CapabilityDecisionKind, CapabilitySet, CompileOptions, CooperativeHostFunction,
        EffectStatus, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest,
        ExecutionId, FakeClock, HostArity, HostCallError, HostCallOutcome, HostCallPoll, HostCost,
        HostFunction, HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry,
        InMemoryAuditSink, LinkRequest, MonotonicClock, Output, RedactionPolicy, Source, SourceId,
        Value,
    };

    pub(super) fn hid(n: u128) -> HostFunctionId {
        HostFunctionId::new(NonZeroU128::new(n).unwrap())
    }

    pub(super) fn desc(
        id: u128,
        name: &str,
        arity: u16,
        argument_audit: Vec<AuditValuePolicy>,
        result_audit: AuditValuePolicy,
        max_result_bytes: Option<u64>,
    ) -> HostFunctionDescriptor {
        HostFunctionDescriptor {
            id: hid(id),
            name: name.to_string(),
            arity: HostArity::Exact(arity),
            cost: HostCost {
                max_result_bytes: max_result_bytes.and_then(NonZeroU64::new),
                ..HostCost::default()
            },
            argument_audit,
            result_audit,
            may_block: false,
        }
    }

    /// 同期の登録 host function。呼ばれた回数を数え、`results` の順に返す（尽きたら最後を繰り返す）。
    pub(super) struct Scripted {
        pub(super) descriptor: HostFunctionDescriptor,
        pub(super) calls: Arc<AtomicUsize>,
        pub(super) results: Vec<Out>,
    }

    /// host function の戻り値の指定（`Value` は `Send` でないので descriptor の側に値を持たない）。
    #[derive(Clone)]
    pub(super) enum Out {
        Int(i64),
        Str(String),
        Err,
    }

    impl HostFunction for Scripted {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }

        fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            match self
                .results
                .get(n)
                .or(self.results.last())
                .cloned()
                .unwrap()
            {
                Out::Int(i) => Ok(Value::Int(i)),
                Out::Str(s) => Ok(Value::str_constant(s)),
                Out::Err => Err(HostCallError::Host {
                    category: "boom".to_string(),
                }),
            }
        }
    }

    /// `Ready(Ok(Int(1)))` を返す cooperative の host function（Deny の確かめに使う）。
    pub(super) struct ReadyCoop {
        pub(super) descriptor: HostFunctionDescriptor,
        pub(super) starts: Arc<AtomicUsize>,
    }

    impl CooperativeHostFunction for ReadyCoop {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }

        fn start(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            _arguments: &[Value],
        ) -> HostCallPoll<Value> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            HostCallPoll::Ready(Ok(Value::Int(1)))
        }
    }

    struct NullOutput;

    impl Output for NullOutput {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(1).unwrap()
        }
        fn write_all(&self, _bytes: &[u8]) -> Result<(), AdapterError> {
            Ok(())
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    pub(super) fn caps(grants: &[u128], stdout: bool) -> CapabilitySet {
        let mut b = CapabilitySet::builder();
        for g in grants {
            b = b.grant_host_function(hid(*g)).unwrap();
        }
        if stdout {
            b = b.stdout(Arc::new(NullOutput)).unwrap();
        }
        b.build()
    }

    pub(super) struct Ran {
        pub(super) outcome: EmbeddingOutcome,
        pub(super) envelopes: Vec<AuditEnvelope>,
    }

    pub(super) fn run(
        registry: HostFunctionRegistry,
        capabilities: CapabilitySet,
        text: &str,
        policy: Option<RedactionPolicy>,
        tweak: impl FnOnce(&mut BudgetConfig),
    ) -> Ran {
        let (audited, envelopes) =
            run_with_audit_budget(registry, capabilities, text, policy, tweak, None);
        Ran {
            outcome: audited.outcome().cloned().expect("監査は成立する"),
            envelopes,
        }
    }

    /// [`run`] に監査の予算の差し替えを足した形。監査の失敗も返す（HCR-AT-04）。
    pub(super) fn run_with_audit_budget(
        registry: HostFunctionRegistry,
        capabilities: CapabilitySet,
        text: &str,
        policy: Option<RedactionPolicy>,
        tweak: impl FnOnce(&mut BudgetConfig),
        audit_budget: Option<tsumugi::AuditBudget>,
    ) -> (tsumugi::AuditedOutcome, Vec<AuditEnvelope>) {
        let sink = Arc::new(InMemoryAuditSink::new());
        let mut builder = EmbeddingEngine::builder()
            .host_functions(registry)
            .audit_sink(sink.clone() as Arc<dyn AuditSink>);
        if let Some(policy) = policy {
            builder = builder.audit_redaction_policy_for_test(policy);
        }
        if let Some(audit_budget) = audit_budget {
            builder = builder.audit_budget_for_test(audit_budget);
        }
        let engine = builder.build().expect("build");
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
        let link_budget = BudgetConfig::standard(&clock).unwrap();
        let linked = engine
            .link(
                &script,
                LinkRequest::new(
                    ExecutionId::new(1u128.try_into().unwrap()),
                    CapabilitySet::empty(),
                    link_budget,
                ),
            )
            .expect("link");
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        tweak(&mut budget);
        let request = EmbeddingRequest::new(budget, clock)
            .unwrap()
            .with_execution_id(ExecutionId::new(3u128.try_into().unwrap()))
            .with_capabilities(capabilities);
        let mut ctx = EmbeddingContext::new(&engine);
        let audited = engine.run_audited(&linked, &mut ctx, request);
        (audited, sink.snapshot())
    }

    pub(super) fn triples(envelopes: &[AuditEnvelope]) -> Vec<[&AuditEvent; 3]> {
        let events = super::host_call_events(envelopes);
        assert_eq!(events.len() % 3, 0, "triple の倍数: {events:?}");
        events
            .chunks(3)
            .map(|c| {
                super::unpack_triple(c);
                [c[0], c[1], c[2]]
            })
            .collect()
    }

    pub(super) fn op_id(t: &[&AuditEvent; 3]) -> u64 {
        match t[0] {
            AuditEvent::HostCallStarted { operation_id, .. } => *operation_id,
            _ => unreachable!(),
        }
    }

    pub(super) fn function<'a>(t: &[&'a AuditEvent; 3]) -> &'a str {
        match t[0] {
            AuditEvent::HostCallStarted { function, .. } => function,
            _ => unreachable!(),
        }
    }

    pub(super) fn request_bytes(t: &[&AuditEvent; 3]) -> u64 {
        match t[0] {
            AuditEvent::HostCallStarted { request_bytes, .. } => *request_bytes,
            _ => unreachable!(),
        }
    }

    /// request の `arguments` と `body`。
    pub(super) fn request_values<'a>(t: &[&'a AuditEvent; 3]) -> (&'a AuditField, &'a AuditField) {
        match t[0] {
            AuditEvent::HostCallStarted { request, .. } => (
                request.fields.get("arguments").expect("arguments"),
                request.fields.get("body").expect("body"),
            ),
            _ => unreachable!(),
        }
    }

    pub(super) fn decision<'a>(
        t: &[&'a AuditEvent; 3],
    ) -> (CapabilityDecisionKind, &'a str, &'a str, &'a str) {
        match t[1] {
            AuditEvent::CapabilityDecision {
                decision,
                capability,
                action,
                rule_id,
                ..
            } => (*decision, capability, action, rule_id),
            _ => unreachable!(),
        }
    }

    pub(super) fn finished(
        event: &AuditEvent,
    ) -> (
        HostCallOutcome,
        EffectStatus,
        Option<&str>,
        u64,
        &AuditField,
    ) {
        match event {
            AuditEvent::HostCallFinished {
                outcome,
                effect_status,
                error_code,
                response_bytes,
                response,
                ..
            } => (
                *outcome,
                *effect_status,
                error_code.as_deref(),
                *response_bytes,
                response.fields.get("body").expect("body"),
            ),
            other => panic!("HostCallFinished を期待: {other:?}"),
        }
    }

    pub(super) fn charged_sum(envelopes: &[AuditEnvelope], resource: BudgetResource) -> u64 {
        envelopes
            .iter()
            .filter_map(|e| match &e.event {
                AuditEvent::BudgetCharged {
                    resource: r,
                    committed_delta,
                    ..
                } if *r == resource => Some(*committed_delta),
                _ => None,
            })
            .sum()
    }

    pub(super) fn omitted_body() -> AuditField {
        AuditField::Omitted {
            class: AuditFieldClass::Body,
            original_bytes: 0,
        }
    }

    pub(super) fn may_remain(envelopes: &[AuditEnvelope]) -> bool {
        super::terminal_may_remain(envelopes)
    }

    pub(super) fn fuel_of(outcome: &EmbeddingOutcome) -> u64 {
        match outcome {
            EmbeddingOutcome::Completed { usage }
            | EmbeddingOutcome::RuntimeError { usage, .. }
            | EmbeddingOutcome::Cancelled { usage }
            | EmbeddingOutcome::DeadlineExceeded { usage } => usage.committed.fuel,
            EmbeddingOutcome::BudgetExceeded { usage, .. } => usage.committed.fuel,
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn shared(_n: usize) -> Arc<AtomicUsize> {
        Arc::new(AtomicUsize::new(0))
    }
}

/// AHF-AT-01: 同期の Allow（成功と host error）。式 frame の経路、§7.3 の flush、operation_id の列、
/// `request_bytes` / `response_bytes` と台帳の一致。
#[test]
fn ahf_at_01_sync_allow_and_host_error_triples() {
    use ahf::*;
    use std::sync::atomic::Ordering;
    use tsumugi::{BudgetResource, HostFunctionRegistry};

    // 1 回だけ成功する実行で request / response の byte と台帳を突き合わせる。
    let calls = shared(0);
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(Scripted {
            descriptor: desc(1, "greet", 1, vec![], tsumugi::AuditValuePolicy::Omit, None),
            calls: Arc::clone(&calls),
            results: vec![Out::Str("hello!".to_string())],
        }))
        .unwrap()
        .build()
        .unwrap();
    let ran = run(
        registry,
        caps(&[1], false),
        "let a = greet(\"abcd\")\n",
        None,
        |_| {},
    );
    assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 1);
    let (outcome, effect, code, response_bytes, body) = finished(ts[0][2]);
    assert_eq!(
        (outcome, effect, code),
        (HostCallOutcome::Success, EffectStatus::Committed, None)
    );
    assert_eq!(body, &omitted_body());
    assert_eq!(
        decision(&ts[0]),
        (
            CapabilityDecisionKind::Allow,
            "host_function",
            "greet",
            "capability-granted"
        )
    );
    assert_eq!(
        request_bytes(&ts[0]),
        charged_sum(&ran.envelopes, BudgetResource::HostRequestBytes)
    );
    assert_eq!(request_bytes(&ts[0]), 4);
    assert_eq!(
        response_bytes,
        charged_sum(&ran.envelopes, BudgetResource::HostResponseBytes)
    );
    assert_eq!(response_bytes, 6);
    assert!(may_remain(&ran.envelopes));

    // 成功・host error・式 frame の経路（引数に呼び出しを含む call）と print を混ぜる。
    let calls = shared(0);
    let fails = shared(0);
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(Scripted {
            descriptor: desc(1, "inc", 1, vec![], tsumugi::AuditValuePolicy::Omit, None),
            calls: Arc::clone(&calls),
            results: vec![Out::Int(1)],
        }))
        .unwrap()
        .register(Arc::new(Scripted {
            descriptor: desc(2, "bad", 0, vec![], tsumugi::AuditValuePolicy::Omit, None),
            calls: Arc::clone(&fails),
            results: vec![Out::Err],
        }))
        .unwrap()
        .build()
        .unwrap();
    let text = "let a = inc(1)\nprint(a)\nlet b = inc(inc(2))\ntry\n  bad()\ncatch e\n  print(e[\"type\"])\nend\n";
    let ran = run(registry, caps(&[1, 2], true), text, None, |_| {});
    assert!(
        matches!(ran.outcome, EmbeddingOutcome::Completed { .. }),
        "{:?}",
        ran.outcome
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(fails.load(Ordering::SeqCst), 1);
    let ts = triples(&ran.envelopes);
    let names: Vec<&str> = ts.iter().map(function).collect();
    assert_eq!(names, ["inc", "print", "inc", "inc", "bad", "print"]);
    let ids: Vec<u64> = ts.iter().map(op_id).collect();
    assert_eq!(
        ids,
        [0, 1, 2, 3, 4, 5],
        "fs・context builtin と同じ列で単調"
    );
    for t in ts.iter().filter(|t| function(t) == "inc") {
        let (outcome, effect, code, _, _) = finished(t[2]);
        assert_eq!(
            (outcome, effect, code),
            (HostCallOutcome::Success, EffectStatus::Committed, None)
        );
    }
    let bad = ts.iter().find(|t| function(t) == "bad").unwrap();
    let (outcome, effect, code, response_bytes, body) = finished(bad[2]);
    assert_eq!(
        (outcome, effect, code, response_bytes),
        (
            HostCallOutcome::HostError,
            EffectStatus::Unknown,
            Some("host"),
            0
        )
    );
    assert_eq!(body, &omitted_body());
    assert_eq!(decision(bad).0, CapabilityDecisionKind::Allow);
    assert!(may_remain(&ran.envelopes));
    // §7.3: 各 HostCallStarted の直前までに、それより前の消費の BudgetCharged（fuel）が出ている。
    let mut fuel_seen = false;
    for e in &ran.envelopes {
        match &e.event {
            AuditEvent::BudgetCharged {
                resource: BudgetResource::Fuel,
                ..
            } => fuel_seen = true,
            AuditEvent::HostCallStarted { .. } => {
                assert!(fuel_seen, "HostCallStarted の前に fuel の BudgetCharged");
                fuel_seen = false;
            }
            _ => {}
        }
    }
}

/// AHF-AT-02: Deny（同期・cooperative）、triple を出さない呼び出し、callback の後で止まる呼び出し、
/// 未 grant を try / catch でまわす実行。
#[test]
fn ahf_at_02_deny_and_stops() {
    use ahf::*;
    use std::sync::atomic::Ordering;
    use tsumugi::{BudgetResource, HostFunctionRegistry};

    let registry = |calls: &Arc<std::sync::atomic::AtomicUsize>,
                    starts: &Arc<std::sync::atomic::AtomicUsize>,
                    result: Out,
                    max_result_bytes: Option<u64>| {
        HostFunctionRegistry::builder()
            .register(Arc::new(Scripted {
                descriptor: desc(
                    1,
                    "sync_fn",
                    1,
                    vec![],
                    tsumugi::AuditValuePolicy::LengthOnly,
                    max_result_bytes,
                ),
                calls: Arc::clone(calls),
                results: vec![result],
            }))
            .unwrap()
            .register_cooperative(Arc::new(ReadyCoop {
                descriptor: desc(
                    2,
                    "coop_fn",
                    1,
                    vec![],
                    tsumugi::AuditValuePolicy::Omit,
                    None,
                ),
                starts: Arc::clone(starts),
            }))
            .unwrap()
            .build()
            .unwrap()
    };

    // Deny（同期と cooperative）。arity の誤りは triple を出さない。
    let calls = shared(0);
    let starts = shared(0);
    let text = "try\n  sync_fn(1)\ncatch e\n  let y = 0\nend\ntry\n  coop_fn(1)\ncatch e\n  let y = 0\nend\n";
    let ran = run(
        registry(&calls, &starts, Out::Int(1), None),
        caps(&[], false),
        text,
        None,
        |_| {},
    );
    assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 2);
    for t in &ts {
        assert_eq!(
            decision(t),
            (
                CapabilityDecisionKind::Deny,
                "host_function",
                function(t),
                "deny-by-default"
            )
        );
        let (outcome, effect, code, response_bytes, body) = finished(t[2]);
        assert_eq!(
            (outcome, effect, code, response_bytes),
            (
                HostCallOutcome::Denied,
                EffectStatus::None,
                Some("capability"),
                0
            )
        );
        assert_eq!(body, &omitted_body());
    }
    assert!(!may_remain(&ran.envelopes), "Deny だけなら false");

    let text = "try\n  sync_fn(1, 2)\ncatch e\n  let y = 0\nend\ntry\n  coop_fn()\ncatch e\n  let y = 0\nend\n";
    let ran = run(
        registry(&calls, &starts, Out::Int(1), None),
        caps(&[1, 2], false),
        text,
        None,
        |_| {},
    );
    assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
    assert!(
        triples(&ran.envelopes).is_empty(),
        "arity の誤りは triple なし"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(starts.load(Ordering::SeqCst), 0);

    // host call の回数の課金で止まる呼び出しは triple を出さない。
    let ran = run(
        registry(&calls, &starts, Out::Int(1), None),
        caps(&[1, 2], false),
        "sync_fn(1)\n",
        None,
        |b| b.max_host_calls = 0,
    );
    assert!(matches!(
        ran.outcome,
        EmbeddingOutcome::BudgetExceeded { .. }
    ));
    assert!(triples(&ran.envelopes).is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // callback の後で結果の上限で止まる（Q13=A、response_bytes は 0。Q20=A）。
    let big = Out::Str("x".repeat(64));
    let calls = shared(0);
    let ran = run(
        registry(&calls, &starts, big.clone(), Some(8)),
        caps(&[1], false),
        "sync_fn(1)\n",
        None,
        |_| {},
    );
    assert!(matches!(
        ran.outcome,
        EmbeddingOutcome::BudgetExceeded { .. }
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 1);
    let (outcome, effect, code, response_bytes, body) = finished(ts[0][2]);
    assert_eq!(
        (outcome, effect, response_bytes),
        (HostCallOutcome::HostError, EffectStatus::Unknown, 0)
    );
    assert!(code.is_some());
    assert_eq!(body, &omitted_body());
    assert_eq!(decision(&ts[0]).0, CapabilityDecisionKind::Allow);
    assert!(may_remain(&ran.envelopes));

    // callback の後で `track_result` の heap で止まる（response_bytes は課金した値。Q20=A）。
    let huge = Out::Str("y".repeat(4096));
    let calls = shared(0);
    let ran = run(
        registry(&calls, &starts, huge, None),
        caps(&[1], false),
        "sync_fn(1)\n",
        None,
        |b| b.max_live_heap_bytes = 2048,
    );
    assert!(
        matches!(ran.outcome, EmbeddingOutcome::BudgetExceeded { .. }),
        "{:?}",
        ran.outcome
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 1);
    let (outcome, effect, code, response_bytes, body) = finished(ts[0][2]);
    assert_eq!(
        (outcome, effect),
        (HostCallOutcome::HostError, EffectStatus::Unknown)
    );
    assert!(code.is_some());
    assert_eq!(body, &omitted_body());
    assert_eq!(response_bytes, 4096);
    assert_eq!(
        response_bytes,
        charged_sum(&ran.envelopes, BudgetResource::HostResponseBytes)
    );
    assert!(may_remain(&ran.envelopes));

    // 関数本体の中で未 grant の呼び出しを try / catch でまわすと BudgetExceeded(HostCalls) で止まり、
    // 配送された HostCallStarted は max_host_calls 以下。
    let calls = shared(0);
    let text = "fn spin()\n  while true\n    try\n      sync_fn(1)\n    catch e\n      let y = 0\n    end\n  end\nend\nspin()\n";
    let ran = run(
        registry(&calls, &starts, Out::Int(1), None),
        caps(&[], false),
        text,
        None,
        |b| b.max_host_calls = 5,
    );
    assert!(
        matches!(&ran.outcome, EmbeddingOutcome::BudgetExceeded { .. }),
        "{:?}",
        ran.outcome
    );
    assert_eq!(
        charged_sum(&ran.envelopes, BudgetResource::HostCalls),
        5,
        "HostCalls の上限で止まる"
    );
    let started = ran
        .envelopes
        .iter()
        .filter(|e| matches!(e.event, AuditEvent::HostCallStarted { .. }))
        .count();
    assert!(started <= 5, "Started {started} 件");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

/// `Omit` / `TypeOnly` / `LengthOnly` の 3 引数の policy（AHM-AT-01・02）。
fn ahm_policies() -> Vec<tsumugi::AuditValuePolicy> {
    use tsumugi::AuditValuePolicy::{LengthOnly, Omit, TypeOnly};
    vec![Omit, TypeOnly, LengthOnly]
}

/// AHF-AT-03・AHM-AT-01・AHM-AT-02（同期）: `arguments` は descriptor の `argument_audit` どおりの要素の列、
/// `Ok` の response の `body` は `result_audit` どおりの形。Deny も `arguments` は同じ形で、fuel は全部 `Omit` の
/// 登録と一致する。
#[test]
fn ahf_at_03_shape_follows_descriptor_metadata() {
    use ahf::*;
    use host_metadata::{omitted, sequence, typed};
    use tsumugi::{AuditValuePolicy, HostFunctionRegistry};

    let build = |argument_audit: Vec<AuditValuePolicy>, result_audit: AuditValuePolicy| {
        HostFunctionRegistry::builder()
            .register(Arc::new(Scripted {
                descriptor: desc(1, "meta", 3, argument_audit, result_audit, None),
                calls: shared(0),
                results: vec![Out::Str("result-value".to_string())],
            }))
            .unwrap()
            .build()
            .unwrap()
    };

    for granted in [true, false] {
        let grants: &[u128] = if granted { &[1] } else { &[] };
        let script = if granted {
            "let r = meta(\"aa\", 7, [1, \"bcd\", [2]])\n"
        } else {
            "try\n  meta(\"aa\", 7, [1, \"bcd\", [2]])\ncatch e\n  let y = 0\nend\n"
        };
        let ran = run(
            build(ahm_policies(), AuditValuePolicy::LengthOnly),
            caps(grants, false),
            script,
            None,
            |_| {},
        );
        assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
        let ts = triples(&ran.envelopes);
        assert_eq!(ts.len(), 1);
        let (arguments, request_body) = request_values(&ts[0]);
        // 入れ子の List: List 1 + Int 1 + Str (1 + 3) + (List 1 + Int 1)。
        assert_eq!(
            arguments,
            &sequence(vec![omitted(), typed("int", None), typed("list", Some(8))])
        );
        assert_eq!(request_body, &omitted());
        let (_, _, _, _, response_body) = finished(ts[0][2]);
        let expected = if granted {
            typed("str", Some(13))
        } else {
            omitted()
        };
        assert_eq!(response_body, &expected);

        let omit = run(
            build(vec![], AuditValuePolicy::Omit),
            caps(grants, false),
            script,
            None,
            |_| {},
        );
        let ts = triples(&omit.envelopes);
        assert_eq!(request_values(&ts[0]).0, &sequence(vec![omitted(); 3]));
        assert_eq!(finished(ts[0][2]).4, &omitted());
        assert_eq!(fuel_of(&ran.outcome), fuel_of(&omit.outcome));
    }
}

/// AHM-AT-01: `Err` の結果と、callback の後で `max_result_bytes` で止まった呼び出しの response の `body` は、
/// `result_audit` が `LengthOnly` でも `Omitted`。request の `arguments` は要素の列のまま。
#[test]
fn ahm_at_01_failed_result_has_no_metadata() {
    use ahf::*;
    use host_metadata::{omitted, sequence, typed};
    use tsumugi::{AuditValuePolicy, HostFunctionRegistry};

    for (result, completes) in [(Out::Err, true), (Out::Str("too long".to_string()), false)] {
        let policy = AuditValuePolicy::LengthOnly;
        let registry = HostFunctionRegistry::builder()
            .register(Arc::new(Scripted {
                descriptor: desc(1, "f", 1, vec![policy], policy, Some(3)),
                calls: shared(0),
                results: vec![result],
            }))
            .unwrap()
            .build()
            .unwrap();
        let script = "try\n  f(\"ab\")\ncatch e\n  let y = 0\nend\n";
        let ran = run(registry, caps(&[1], false), script, None, |_| {});
        assert_eq!(
            matches!(ran.outcome, EmbeddingOutcome::Completed { .. }),
            completes,
            "{:?}",
            ran.outcome
        );
        let ts = triples(&ran.envelopes);
        assert_eq!(ts.len(), 1);
        assert_eq!(
            request_values(&ts[0]).0,
            &sequence(vec![typed("str", Some(3))])
        );
        let (outcome, _, _, _, body) = finished(ts[0][2]);
        assert_eq!(outcome, HostCallOutcome::HostError);
        assert_eq!(body, &omitted());
    }
}

/// AHM-AT-02: 未 grant の同期・cooperative の呼び出しは、引数の数が arity と合わなくても同じ規則の要素の列に
/// なる（`argument_audit` の範囲外の index は `Omitted`）。`length` はその呼び出しの value unit 数。
#[test]
fn ahm_at_02_deny_arguments_follow_descriptor() {
    use ahf::*;
    use host_metadata::{omitted, sequence, typed};
    use tsumugi::{AuditValuePolicy, HostFunctionRegistry};

    let result = AuditValuePolicy::LengthOnly;
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(Scripted {
            descriptor: desc(1, "sync", 3, ahm_policies(), result, None),
            calls: shared(0),
            results: vec![Out::Int(0)],
        }))
        .unwrap()
        .register_cooperative(Arc::new(ReadyCoop {
            descriptor: desc(2, "coop", 3, ahm_policies(), result, None),
            starts: shared(0),
        }))
        .unwrap()
        .build()
        .unwrap();
    let mut text = String::new();
    for name in ["sync", "coop"] {
        for args in ["1, 2, \"abc\"", "1, \"x\"", "1, 2, [3], \"over\""] {
            text += &format!("try\n  {name}({args})\ncatch e\n  let y = 0\nend\n");
        }
    }
    let ran = run(registry, caps(&[], false), &text, None, |_| {});
    assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 6);
    let expected = [
        sequence(vec![omitted(), typed("int", None), typed("str", Some(4))]),
        sequence(vec![omitted(), typed("str", None)]),
        sequence(vec![
            omitted(),
            typed("int", None),
            typed("list", Some(2)),
            omitted(),
        ]),
    ];
    for (i, t) in ts.iter().enumerate() {
        assert_eq!(function(t), if i < 3 { "sync" } else { "coop" });
        assert_eq!(decision(t).0, CapabilityDecisionKind::Deny);
        assert_eq!(request_values(t).0, &expected[i % 3], "{i}");
        assert_eq!(finished(t[2]).4, &omitted());
    }
}

/// `count` 個の `1` を渡す呼び出し。
fn ahm_call(name: &str, count: usize) -> String {
    format!("{name}({})", vec!["1"; count].join(", "))
}

/// AHM-AT-03（Q25=A）: 引数が上限の 256 個なら要素の列、257 個なら 1 つの `Omitted`（Allow と Deny の両方）。
/// 257 個の呼び出しは結果も `Omitted`（要素の総数に数えない呼び出しは要素を 1 つも載せない）。
#[test]
fn ahm_at_03_argument_count_limit() {
    use ahf::*;
    use host_metadata::{omitted, sequence, typed};
    use tsumugi::{AuditValuePolicy, HostFunctionRegistry};

    for (count, listed) in [(256_u16, true), (257, false)] {
        for granted in [true, false] {
            let policy = AuditValuePolicy::LengthOnly;
            let audit = vec![policy; usize::from(count)];
            let registry = HostFunctionRegistry::builder()
                .register(Arc::new(Scripted {
                    descriptor: desc(1, "f", count, audit, policy, None),
                    calls: shared(0),
                    results: vec![Out::Int(0)],
                }))
                .unwrap()
                .build()
                .unwrap();
            let call = ahm_call("f", usize::from(count));
            let text = format!("try\n  {call}\ncatch e\n  let y = 0\nend\n");
            let grants: &[u128] = if granted { &[1] } else { &[] };
            let ran = run(registry, caps(grants, false), &text, None, |_| {});
            assert!(matches!(ran.outcome, EmbeddingOutcome::Completed { .. }));
            let ts = triples(&ran.envelopes);
            assert_eq!(ts.len(), 1);
            let element = typed("int", Some(1));
            let arguments = if listed {
                sequence(vec![element.clone(); usize::from(count)])
            } else {
                omitted()
            };
            assert_eq!(request_values(&ts[0]).0, &arguments, "{count} {granted}");
            let body = if listed && granted {
                element
            } else {
                omitted()
            };
            assert_eq!(finished(ts[0][2]).4, &body, "{count} {granted}");
        }
    }
}

/// AHM-AT-03（Q30=A・Q31=A）: 関数本体の中で引数 256 個の未 grant の呼び出しをくり返しても、sink に届く要素の
/// 総数は execution ごとの上限 4096 以下。上限を超える呼び出しは固定の形で残りを減らさず、残りに収まる
/// 小さい呼び出しはその後も要素の列になる。
#[test]
fn ahm_at_03_elements_per_execution_are_bounded_inside_function_body() {
    use ahf::*;
    use host_metadata::{field_len, omitted, sequence, typed};
    use tsumugi::{AuditValue, AuditValuePolicy, HostFunctionRegistry};

    let policy = AuditValuePolicy::LengthOnly;
    let mut builder = HostFunctionRegistry::builder();
    for (id, name, arity) in [(1, "many", 256_u16), (2, "one", 1)] {
        let audit = vec![policy; usize::from(arity)];
        builder = builder
            .register(Arc::new(Scripted {
                descriptor: desc(id, name, arity, audit, policy, None),
                calls: shared(0),
                results: vec![Out::Int(0)],
            }))
            .unwrap();
    }
    let many = ahm_call("many", 256);
    let text = format!(
        "fn work()\n  let i = 0\n  while i < 40\n    try\n      {many}\n    catch e\n      let a = 1\n    end\n    i = i + 1\n  end\n  try\n    one(1)\n  catch e\n    let a = 1\n  end\nend\nwork()\n"
    );
    let ran = run(
        builder.build().unwrap(),
        caps(&[], false),
        &text,
        None,
        |_| {},
    );
    assert!(
        matches!(ran.outcome, EmbeddingOutcome::Completed { .. }),
        "{:?}",
        ran.outcome
    );
    let ts = triples(&ran.envelopes);
    assert_eq!(ts.len(), 41);
    let element = typed("int", Some(1));
    let mut elements = 0;
    let mut metadata_bytes = 0;
    for (i, t) in ts.iter().enumerate() {
        let (arguments, _) = request_values(t);
        let body = finished(t[2]).4;
        let expected = match i {
            0..15 => sequence(vec![element.clone(); 256]),
            40 => sequence(vec![element.clone()]),
            _ => omitted(),
        };
        assert_eq!(arguments, &expected, "{i} 回目");
        if let AuditField::Revealed {
            value: AuditValue::Sequence(items),
            ..
        } = arguments
        {
            elements += items.len();
        }
        elements += usize::from(matches!(body, AuditField::Revealed { .. }));
        for field in [arguments, body] {
            metadata_bytes += field_len(field) - field_len(&omitted());
        }
    }
    // `MAX_AUDITED_HOST_VALUE_ELEMENTS_PER_EXECUTION`（crate 内部の定数）。
    assert!(elements <= 4096, "{elements}");
    assert_eq!(elements, 15 * 256 + 1);
    assert!(metadata_bytes <= 420 * 1024, "{metadata_bytes} byte");
}

/// AHF-AT-02（Q24=A）: 引数 20000 個の未 grant の呼び出しの後に grant 済みの呼び出しをしても、event は
/// 60 KiB 以下に収まり、監査は落ちずに両方の triple が届く。
#[test]
fn ahf_at_02_many_arguments_deny_stays_small() {
    use ahf::*;
    use std::sync::atomic::Ordering;
    use tsumugi::{AuditValuePolicy, HostFunctionRegistry};

    let denied_calls = shared(0);
    let granted_calls = shared(0);
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(Scripted {
            descriptor: desc(1, "locked", 1, vec![], AuditValuePolicy::Omit, None),
            calls: Arc::clone(&denied_calls),
            results: vec![Out::Int(0)],
        }))
        .unwrap()
        .register(Arc::new(Scripted {
            descriptor: desc(2, "open", 0, vec![], AuditValuePolicy::Omit, None),
            calls: Arc::clone(&granted_calls),
            results: vec![Out::Int(1)],
        }))
        .unwrap()
        .build()
        .unwrap();
    let args = vec!["1"; 20_000].join(", ");
    let text = format!("try\n  locked({args})\ncatch e\n  let y = 0\nend\nlet z = open()\n");
    let ran = run(registry, caps(&[2], false), &text, None, |b| {
        b.max_source_bytes = b.max_source_bytes.max(1 << 20);
    });
    assert!(
        matches!(ran.outcome, EmbeddingOutcome::Completed { .. }),
        "AuditFailed にならない: {:?}",
        ran.outcome
    );
    assert_eq!(denied_calls.load(Ordering::SeqCst), 0);
    assert_eq!(granted_calls.load(Ordering::SeqCst), 1);
    let ts = triples(&ran.envelopes);
    let names: Vec<&str> = ts.iter().map(function).collect();
    assert_eq!(names, ["locked", "open"]);
    assert_eq!(decision(&ts[0]).0, CapabilityDecisionKind::Deny);
    assert_eq!(decision(&ts[1]).0, CapabilityDecisionKind::Allow);
    let (arguments, _) = request_values(&ts[0]);
    assert_eq!(arguments, &omitted_body());
    // sink に届いた envelope は journal の `append_normal` が 60 KiB（`NORMAL_EVENT_MAX_BYTES`）以下を確かめた
    // ものだけで、超えれば上の outcome が `AuditFailed { EventTooLarge }` になる。さらに §7.2 の縮退にも
    // 頼っていない（Identifier の `function` が `Omitted` に縮んでいない）ことを確かめる。encode 長そのものの
    // 上限は `src/builtin_core.rs` の単体テスト `ahf_at_02_registered_events_fit_normal_event_max_bytes`。
    let AuditEvent::HostCallStarted { request, .. } = ts[0][0] else {
        unreachable!()
    };
    assert!(
        matches!(
            request.fields.get("function"),
            Some(AuditField::Revealed {
                class: AuditFieldClass::Identifier,
                ..
            })
        ),
        "縮退していない: {:?}",
        request.fields.get("function")
    );
}

#[path = "support/audit_prefix.rs"]
mod audit_prefix;

/// HCR-AT-04 (c)（audit-handle-close-reserve）: 同期の登録 host function の triple（開いた call が無い）は、
/// 閉じる event の予約を journal に置いても、監査の event 数が尽きる境界が変わらない（VM は登録 host
/// function を持てないので tree だけ）。
#[test]
fn hcr_at_04_sync_host_function_triples_keep_budget_boundary() {
    use ahf::*;
    use audit_prefix::{assert_triples_contiguous, cut_prefix, kinds};
    use tsumugi::{AuditBudget, AuditFailure, AuditedOutcome, HostFunctionRegistry};

    let run_at = |max_events: Option<u64>| {
        let registry = HostFunctionRegistry::builder()
            .register(Arc::new(Scripted {
                descriptor: desc(1, "inc", 1, vec![], tsumugi::AuditValuePolicy::Omit, None),
                calls: shared(0),
                results: vec![Out::Int(1)],
            }))
            .unwrap()
            .build()
            .unwrap();
        let budget = max_events.map(|max_events| AuditBudget {
            max_events,
            ..AuditBudget::default()
        });
        let text = "let a = inc(1)\nlet b = inc(inc(2))\nlet c = a + b\n";
        run_with_audit_budget(registry, caps(&[1], false), text, None, |_| {}, budget)
    };
    let full = kinds(&run_at(None).1);
    assert_eq!(full.last(), Some(&"Terminal"));
    let count = full.iter().filter(|k| **k == "HostCallStarted").count();
    assert_eq!(count, 3, "{full:?}");
    let first = full.iter().position(|k| *k == "HostCallStarted").unwrap();
    let mut completed = 0;
    for max_events in (first as u64 + 1)..=(full.len() as u64 + 1) {
        let (audited, envelopes) = run_at(Some(max_events));
        let got = kinds(&envelopes);
        assert_triples_contiguous(&got);
        match cut_prefix(&full, max_events) {
            Some(expected) => {
                assert_eq!(got, expected, "max_events {max_events}");
                assert!(
                    matches!(
                        audited,
                        AuditedOutcome::AuditFailed {
                            failure: AuditFailure::BudgetExceeded,
                            ..
                        }
                    ),
                    "{audited:?}"
                );
            }
            None => {
                assert_eq!(got, full, "max_events {max_events}");
                assert!(matches!(
                    audited.outcome(),
                    Some(EmbeddingOutcome::Completed { .. })
                ));
                completed += 1;
            }
        }
    }
    assert_eq!(completed, 2, "正常に終わる値まで流した");
}
