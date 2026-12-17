//! Phase 6 実行時監査（audit）A-1 スライスの end-to-end 統合テスト。
//!
//! 設計正本は `docs/determinism-and-audit.md` §7/§8/§10/§11。tree engine のみ。
//! crate root から re-export される公開型だけを使い、公開の入口が常に監査付きであること（audit-sink-required）・emission 順序・
//! outcome 写像・fail-closed を固定する。

use std::sync::Arc;

use tsumugi::{
    AuditEvent, AuditSink, AuditedOutcome, BudgetConfig, CompileOptions, EmbeddingContext,
    EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, ExecutionId, FakeClock, InMemoryAuditSink,
    LinkRequest, MonotonicClock, ScriptedAuditSink, ScriptedResponse, Source, SourceId,
    TerminalOutcome,
};

/// 決定的テスト用の standard budget + 共有 clock から request を作る（監査 execution_id 付き）。
fn request_with_id(id: u128) -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は自身を生成した clock と同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
}

/// execution_id を載せない request（§7.1 の fail-closed の確認用）。
fn request_without_id() -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock).expect("standard budget は同 domain")
}

/// import なし link 用の既定 [`LinkRequest`]（C6-c の 3 引数 `new`）。
///
/// 本ファイルの script は import を持たないため、empty capabilities（resolver 未 grant）+ standard
/// budget で足りる（import 0 件は resolver を呼ばず空 graph を返す）。
fn link_request() -> LinkRequest {
    let clock = FakeClock::new();
    let budget = BudgetConfig::standard(&clock).expect("standard budget");
    LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        tsumugi::CapabilitySet::empty(),
        budget,
    )
}

fn source(id: &str, text: &'static str) -> Source<'static> {
    Source::new(SourceId::new(id).expect("valid source id"), text)
}

/// retain=true で compile → link し、runnable な linked script を返す。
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

// --- (c) audit-sink-required（ASR-AT-02）: 公開の入口は常に監査付き ---

/// ASR-AT-02 用の engine（`backend` を選び、`sink` を設定する）。
fn asr_engine(backend: tsumugi::Backend, sink: Arc<InMemoryAuditSink>) -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .config(tsumugi::EngineConfig {
            backend,
            language_revision: tsumugi::LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(sink as Arc<dyn AuditSink>)
        .build()
        .expect("sink を設定すれば両 backend で build できる")
}

/// fuel を `total_fuel` に絞った execution_id 付きの request。
fn asr_request(id: u128, total_fuel: u64) -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    budget.total_fuel = total_fuel;
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
}

/// ASR-AT-02 の 1 件（名前・script・outcome の判定・Terminal の判定）。
type AsrCase = (
    &'static str,
    &'static str,
    fn(&EmbeddingOutcome) -> bool,
    fn(&TerminalOutcome) -> bool,
);

/// ASR-AT-02: sink を設定した engine の `Engine::run` と `Engine::run_audited` は、tree と VM の両方で
/// `ExecutionStarted` で始まり Terminal で終わる envelope 列を sink へ届ける（Completed・RuntimeError・
/// BudgetExceeded の 3 つの script）。sink 無しの build は ASR-AT-01（`tests/engine_api.rs`）で拒否される
/// ので、sink 無しで実行する公開の経路は無い。
#[test]
fn asr_at_02_public_entries_are_always_audited_on_tree_and_vm() {
    let cases: [AsrCase; 3] = [
        (
            "completed",
            "let x = 1\nlet y = x + 2\n",
            |o| matches!(o, EmbeddingOutcome::Completed { .. }),
            |t| matches!(t, TerminalOutcome::Completed),
        ),
        (
            "runtime_error",
            "let x = undefined_name\n",
            |o| matches!(o, EmbeddingOutcome::RuntimeError { .. }),
            |t| matches!(t, TerminalOutcome::RuntimeError),
        ),
        (
            "budget_exceeded",
            "let i = 0\nwhile true\n    i = i + 1\nend\n",
            |o| matches!(o, EmbeddingOutcome::BudgetExceeded { .. }),
            |t| matches!(t, TerminalOutcome::BudgetExceeded(_)),
        ),
    ];
    let mut id = 700u128;
    for backend in [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental] {
        for (name, text, outcome_ok, terminal_ok) in cases {
            for use_run_audited in [false, true] {
                id += 1;
                let sink = Arc::new(InMemoryAuditSink::new());
                let engine = asr_engine(backend, Arc::clone(&sink));
                let script = link_source(&engine, "m", text);
                let linked = engine.link(&script, link_request()).expect("link");
                let mut ctx = EmbeddingContext::new(&engine);
                let request = asr_request(id, 10_000);
                let outcome = if use_run_audited {
                    match engine.run_audited(&linked, &mut ctx, request) {
                        AuditedOutcome::Outcome(o) => *o,
                        other => panic!("{backend:?} {name}: 監査成立を期待: {other:?}"),
                    }
                } else {
                    engine.run(&linked, &mut ctx, request)
                };
                assert!(
                    outcome_ok(&outcome),
                    "{backend:?} {name} run_audited={use_run_audited}: {outcome:?}"
                );
                let envelopes = sink.snapshot();
                assert_journal_invariants(&envelopes, ExecutionId::new(id.try_into().unwrap()));
                match &envelopes.last().expect("Terminal").event {
                    AuditEvent::Terminal { outcome, .. } => assert!(
                        terminal_ok(outcome),
                        "{backend:?} {name} run_audited={use_run_audited}: {outcome:?}"
                    ),
                    other => panic!("期待 Terminal, 実際 {other:?}"),
                }
            }
        }
    }
}

// --- (d) happy-path emission ---

#[test]
fn with_sink_emits_started_then_terminal_in_order() {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\nlet y = x + 2\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let execution_id = ExecutionId::new(42u128.try_into().unwrap());
    let request = {
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        EmbeddingRequest::new(budget, clock)
            .expect("same domain")
            .with_execution_id(execution_id)
    };

    let audited = engine.run_audited(&linked, &mut ctx, request);
    match audited.outcome() {
        Some(EmbeddingOutcome::Completed { .. }) => {}
        other => panic!("期待 Completed, 実際 {other:?}"),
    }

    let envelopes = sink.snapshot();
    // fuel 等を charge する script なので、Started と Terminal の間に BudgetCharged が挟まる。
    // 件数は固定しない: 不変条件（先頭 Started / 末尾 Terminal / 中間はすべて BudgetCharged /
    // sequence が 0 始まり gap なし）で検証する（§7.3 / §8）。
    assert!(
        envelopes.len() >= 3,
        "Started + BudgetCharged(>=1) + Terminal のはず（実際 {}）",
        envelopes.len()
    );
    assert_journal_invariants(&envelopes, execution_id);

    // Started は sequence 0 に 1 件。
    assert_eq!(envelopes[0].sequence, 0);
    // F2a-AT-03: schema version 2 と、ExecutionStarted の fuel_accounting_revision（FBCa-AT-05 で 3、FBCb-AT-05 で 4、FBCc-AT-05 で 5、FBCb2-AT-05 で 6、FBCb3-AT-05 で 7、HFC-AT-05 で 8）。
    assert_eq!(envelopes[0].schema_version, 2);
    match &envelopes[0].event {
        AuditEvent::ExecutionStarted {
            heap_accounting_revision,
            fuel_accounting_revision,
            budget,
            ..
        } => {
            // heap の会計版は 3（audit-vm-slice-fuel-a の決定記録 Q3=A（PR #576）で 2、vm-parity-binding-journal-heap
            // の issue #633 の Q1=A・Q2=A で 3）。
            assert_eq!(*heap_accounting_revision, 3);
            assert_eq!(*fuel_accounting_revision, 8);
            assert_eq!(budget.fuel_accounting_revision, 8);
        }
        other => panic!("先頭は ExecutionStarted のはず: {other:?}"),
    }
    assert_eq!(envelopes[0].execution_id, execution_id);
    assert_eq!(envelopes[0].source_hash, *script.source_hash().as_bytes());
    assert_eq!(envelopes[0].language_revision, "0.21");
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));

    // 中間はすべて BudgetCharged（§8: Started と Terminal の間に挟まる）。
    for env in &envelopes[1..envelopes.len() - 1] {
        assert!(
            matches!(env.event, AuditEvent::BudgetCharged { .. }),
            "中間 event は BudgetCharged のはず: {:?}",
            env.event
        );
    }

    // Terminal は最後の 1 件・最大 sequence。
    let last = envelopes.last().expect("non-empty");
    assert_eq!(last.sequence as usize, envelopes.len() - 1);
    assert_eq!(last.execution_id, execution_id);
    match &last.event {
        AuditEvent::Terminal {
            outcome,
            context_committed,
            host_effects_may_remain,
            ..
        } => {
            assert_eq!(*outcome, TerminalOutcome::Completed);
            assert!(*context_committed, "Completed は commit する");
            assert!(!*host_effects_may_remain);
        }
        other => panic!("期待 Terminal, 実際 {other:?}"),
    }
}

/// journal 不変条件を検証する共有ヘルパ（§8）。
///
/// - 先頭は `ExecutionStarted`（sequence 0）、末尾は唯一の `Terminal`。
/// - sequence は 0 始まり・gap/重複なし・昇順。
/// - 全 envelope が同じ execution_id。
/// - Terminal は 1 件だけ。
fn assert_journal_invariants(envelopes: &[tsumugi::AuditEnvelope], execution_id: ExecutionId) {
    assert!(!envelopes.is_empty(), "少なくとも Started/Terminal がある");
    // 先頭 Started（seq 0）。
    assert_eq!(envelopes[0].sequence, 0);
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
    // sequence 連続性 + execution_id 一致。
    for (i, env) in envelopes.iter().enumerate() {
        assert_eq!(env.sequence as usize, i, "sequence は 0 始まり gap なし");
        assert_eq!(env.execution_id, execution_id);
    }
    // Terminal はちょうど 1 件で末尾。
    let terminal_count = envelopes
        .iter()
        .filter(|e| matches!(e.event, AuditEvent::Terminal { .. }))
        .count();
    assert_eq!(terminal_count, 1, "Terminal は 1 件だけ");
    assert!(
        matches!(
            envelopes.last().expect("non-empty").event,
            AuditEvent::Terminal { .. }
        ),
        "Terminal は末尾"
    );
}

#[test]
fn with_sink_runtime_error_maps_to_runtime_error_terminal() {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = undefined_name\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_with_id(7));
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::RuntimeError { .. })
    ));

    let envelopes = sink.snapshot();
    // link/run で source/fuel を charge するため、Started と Terminal の間に BudgetCharged が入る。
    assert_journal_invariants(&envelopes, ExecutionId::new(7u128.try_into().unwrap()));
    let last = envelopes.last().expect("non-empty");
    match &last.event {
        AuditEvent::Terminal {
            outcome,
            error,
            context_committed,
            ..
        } => {
            assert_eq!(*outcome, TerminalOutcome::RuntimeError);
            assert!(!*context_committed, "RuntimeError は rollback する");
            assert!(error.is_some(), "error terminal は payload を持つ");
        }
        other => panic!("期待 Terminal, 実際 {other:?}"),
    }
}

#[test]
fn with_sink_pre_cancel_has_started_and_cancelled_terminal() {
    // pre-cancel（命令0）でも Started + Terminal(Cancelled) を持つ（§8）。
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let token = tsumugi::CancellationToken::new();
    token.cancel();
    let request = {
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        EmbeddingRequest::new(budget, clock)
            .expect("same domain")
            .with_execution_id(ExecutionId::new(99u128.try_into().unwrap()))
            .cancellation(token)
    };

    let audited = engine.run_audited(&linked, &mut ctx, request);
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Cancelled { .. })
    ));
    let envelopes = sink.snapshot();
    assert_eq!(envelopes.len(), 2);
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
    match &envelopes[1].event {
        AuditEvent::Terminal { outcome, .. } => {
            assert_eq!(*outcome, TerminalOutcome::Cancelled);
        }
        other => panic!("期待 Terminal(Cancelled), 実際 {other:?}"),
    }
}

// --- §7.3 BudgetCharged end-to-end ---

#[test]
fn budget_charged_emitted_between_started_and_terminal() {
    // fuel を複数回 charge する script。BudgetCharged が Started(seq 0) と Terminal の間に出て、
    // 同 resource+reason は 1 件へ集約され charge_count > 1 になる（§7.3）。
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    // while ループは反復ごとに fuel を charge するため、同 (Fuel, Operation) が複数回集約される。
    let script = link_source(&engine, "m", "let i = 0\nwhile i < 5\n    i = i + 1\nend\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let execution_id = ExecutionId::new(50u128.try_into().unwrap());
    let request = {
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
        EmbeddingRequest::new(budget, clock)
            .expect("same domain")
            .with_execution_id(execution_id)
    };

    let audited = engine.run_audited(&linked, &mut ctx, request);
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    let envelopes = sink.snapshot();
    assert_journal_invariants(&envelopes, execution_id);

    // 中間はすべて BudgetCharged（§8）。最後の BudgetCharged は Terminal の直前にある
    // （§8 規則 7: Terminal 直前 flush）。
    let charged: Vec<&AuditEvent> = envelopes[1..envelopes.len() - 1]
        .iter()
        .map(|e| &e.event)
        .collect();
    assert!(
        !charged.is_empty(),
        "少なくとも 1 件の BudgetCharged が出るはず"
    );
    for event in &charged {
        assert!(
            matches!(event, AuditEvent::BudgetCharged { .. }),
            "中間 event は BudgetCharged: {event:?}"
        );
    }
    // 最後の BudgetCharged は Terminal の直前 sequence に来る（取りこぼしなし）。
    let last_charged_idx = envelopes.len() - 2;
    assert!(matches!(
        envelopes[last_charged_idx].event,
        AuditEvent::BudgetCharged { .. }
    ));

    // 集約: Fuel+Operation が複数回 charge されると 1 件に畳まれ charge_count > 1。
    let fuel_charged: Vec<&AuditEvent> = charged
        .iter()
        .filter(|e| {
            matches!(
                e,
                AuditEvent::BudgetCharged {
                    resource: tsumugi::BudgetResource::Fuel,
                    reason: tsumugi::BudgetChargeReason::Operation,
                    ..
                }
            )
        })
        .copied()
        .collect();
    assert_eq!(
        fuel_charged.len(),
        1,
        "同 (Fuel, Operation) は 1 件へ集約されるはず（flush は 1 回）"
    );
    if let AuditEvent::BudgetCharged { charge_count, .. } = fuel_charged[0] {
        assert!(
            *charge_count > 1,
            "複数文の fuel charge は charge_count > 1 に集約されるはず（実際 {charge_count}）"
        );
    }

    // reconciliation: 全 BudgetCharged の committed_delta を resource ごとに合算した値が、
    // Terminal の usage（対応する BudgetCounters フィールド）と一致する（§7.3）。
    let terminal_usage = match &envelopes.last().expect("non-empty").event {
        AuditEvent::Terminal { usage, .. } => *usage,
        other => panic!("期待 Terminal, 実際 {other:?}"),
    };
    let fuel_committed: u64 = charged
        .iter()
        .filter_map(|e| match e {
            AuditEvent::BudgetCharged {
                resource: tsumugi::BudgetResource::Fuel,
                committed_delta,
                ..
            } => Some(*committed_delta),
            _ => None,
        })
        .sum();
    assert_eq!(
        fuel_committed, terminal_usage.committed.fuel,
        "Fuel の committed_delta 総和は Terminal usage の committed.fuel と一致するはず（§7.3）"
    );
    // usage_after は flush 時点（＝終了時点）の累積値なので、Fuel の最終 usage_after も committed.fuel。
    if let Some(AuditEvent::BudgetCharged { usage_after, .. }) = fuel_charged.first().copied() {
        assert_eq!(
            *usage_after, terminal_usage.committed.fuel,
            "Fuel の usage_after は終了時点の committed.fuel に一致するはず"
        );
    }

    // per-item peak の reconciliation: HeapBytes の peak_after が Terminal usage の
    // peak_heap_bytes（live heap の peak）と一致する（§7.3）。
    let heap_peaks: Vec<u64> = charged
        .iter()
        .filter_map(|e| match e {
            AuditEvent::BudgetCharged {
                resource: tsumugi::BudgetResource::HeapBytes,
                peak_after: Some(peak),
                ..
            } => Some(*peak),
            _ => None,
        })
        .collect();
    if let Some(max_peak) = heap_peaks.iter().copied().max() {
        assert_eq!(
            max_peak, terminal_usage.peak_heap_bytes,
            "HeapBytes の peak_after は Terminal usage の peak_heap_bytes と一致するはず（§7.3）"
        );
    }
}

// --- (e) fail-closed ---

#[test]
fn failing_sink_is_fail_closed_and_not_success() {
    // Started の submit で Failed を返す sink。script work は走らず、結果は success でない。
    let sink = Arc::new(InMemoryAuditSink::failing());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    // completion するはずの script。sink が Failed なら実行結果は success にならない。
    let script = link_source(&engine, "m", "let x = 1\nlet y = x + 2\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_with_id(5));

    // fail-closed: AuditFailed を返し、success な outcome ではない。
    assert!(!audited.is_audited_ok(), "fail-closed なら監査成立ではない");
    match audited {
        AuditedOutcome::AuditFailed { withheld, .. } => {
            // script は 1 命令も走っていないので「保留 terminal」は無く、監査失敗自体を載せる。
            assert_eq!(withheld, TerminalOutcome::AuditFailure);
        }
        other => panic!("fail-closed のはずが: {other:?}"),
    }
    // failing sink は何も記録しない（submit が常に Failed）。
    assert!(sink.is_empty());
}

#[test]
fn terminal_submit_failure_is_fail_closed_and_not_success() {
    // Started は Ack、Terminal で Failed を返す sink。script は走り切るが、Terminal の配送に
    // 失敗するので監査は成立せず、結果は success ではない（§10.1、二度目失敗の fail-closed）。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect, // Started
        ScriptedResponse::Fail,       // Terminal
    ]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\nlet y = x + 2\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_with_id(11));

    assert!(
        !audited.is_audited_ok(),
        "Terminal 配送失敗なら監査成立ではない"
    );
    match audited {
        AuditedOutcome::AuditFailed { withheld, .. } => {
            // Terminal 配送失敗時は、本来報告されたはずの terminal（Completed）を withheld に残す。
            assert_eq!(withheld, TerminalOutcome::Completed);
        }
        other => panic!("Terminal fail-closed のはずが: {other:?}"),
    }
    // Started は記録済み（Ack 時に記録）、Terminal は Fail なので記録されない。
    let envelopes = sink.snapshot();
    assert_eq!(envelopes.len(), 1, "記録は Started のみ");
    assert!(matches!(
        envelopes[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
}

#[test]
fn terminal_submit_failure_leaves_committed_state_documented_a1_behavior() {
    // §14 A-1 逸脱の明文化を pin する: tree engine は Completed の language-state を
    // 評価器内（Terminal 配送より前）で commit するため、Terminal 配送が失敗して AuditFailed を
    // 返しても、完了済み script の context 変更は rollback されず残る。host は AuditFailed を
    // 受け取った context を再利用してはならない、という逸脱を回帰で固定する。
    let sink = Arc::new(ScriptedAuditSink::new([
        ScriptedResponse::AckCorrect, // 1 回目実行の Started
        ScriptedResponse::Fail,       // 1 回目実行の Terminal（配送失敗）
                                      // 以降（2 回目実行の Started/Terminal）は tail = AckCorrect
    ]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");

    // 1 回目: `x` を束縛して完了する script。Terminal 配送に失敗する。
    let define = link_source(&engine, "m", "let x = 1\n");
    let define_linked = engine.link(&define, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&define_linked, &mut ctx, request_with_id(30));

    // fail-closed: success ではない。journal 上の Terminal は Completed/committed のまま
    // （AuditFailure へ書き換えない。§8 規則10）＝ withheld は Completed。
    assert!(!audited.is_audited_ok());
    match &audited {
        AuditedOutcome::AuditFailed { withheld, .. } => {
            assert_eq!(*withheld, TerminalOutcome::Completed);
        }
        other => panic!("Terminal fail-closed のはずが: {other:?}"),
    }

    // 2 回目: 同じ context で `x` を参照する script を走らせる。state が rollback されていれば
    // `x` は未定義で RuntimeError になるはず。だが A-1 では commit 済みのまま残るので、`x` は
    // 参照でき、完了する（＝ state は rollback されていない、という逸脱を明文化どおり pin）。
    let use_binding = link_source(&engine, "m2", "let y = x + 2\n");
    let use_linked = engine.link(&use_binding, link_request()).expect("link");
    let audited2 = engine.run_audited(&use_linked, &mut ctx, request_with_id(31));
    match audited2.outcome() {
        Some(EmbeddingOutcome::Completed { .. }) => {}
        other => panic!(
            "A-1 では 1 回目完了 script の binding `x` は rollback されず残るはず（state 継続）: {other:?}"
        ),
    }
}

#[test]
fn started_wrong_id_ack_is_fail_closed_before_script_work() {
    // Started の ack が別 execution の id を指す（§10 protocol 違反）→ script work せず fail-closed。
    let sink = Arc::new(ScriptedAuditSink::new([ScriptedResponse::AckWrongId]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    // side-effect probe: completion すれば ctx に x が束縛されるが、ここでは走ってはならない。
    let script = link_source(&engine, "m", "let x = 1\nlet y = x + 2\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_with_id(21));
    assert!(!audited.is_audited_ok(), "不正 ack は監査成立ではない");
    assert!(matches!(audited, AuditedOutcome::AuditFailed { .. }));
    // Started は submit されたが ack が不正だったので gate は開かない。
    // Terminal(AuditFailure) の submit は AckCorrect（tail）で記録されるため、
    // 「Started を試みた記録 + emergency Terminal」で 2 件になり得る。重要なのは Terminal が
    // AuditFailure であること（script work しないので Completed Terminal は出ない）。
    let envelopes = sink.snapshot();
    assert!(
        envelopes.iter().all(|e| !matches!(
            &e.event,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::Completed,
                ..
            }
        )),
        "script work は起きないので Completed Terminal は出ない"
    );
}

#[test]
fn started_wrong_sequence_ack_is_fail_closed_before_script_work() {
    // Started の ack が未送信 sequence を指す（§10 protocol 違反）→ fail-closed。
    let sink = Arc::new(ScriptedAuditSink::new([ScriptedResponse::AckWrongSequence]));
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\nlet y = x + 2\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_with_id(22));
    assert!(
        !audited.is_audited_ok(),
        "不正 sequence ack は監査成立ではない"
    );
    assert!(matches!(audited, AuditedOutcome::AuditFailed { .. }));
    let envelopes = sink.snapshot();
    assert!(
        envelopes.iter().all(|e| !matches!(
            &e.event,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::Completed,
                ..
            }
        )),
        "script work は起きないので Completed Terminal は出ない"
    );
}

#[test]
fn with_sink_but_missing_execution_id_fails_before_script_work() {
    // sink はあるが execution_id を載せていない → Started 前に fail-closed（§7.1）。
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", "let x = 1\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);

    let audited = engine.run_audited(&linked, &mut ctx, request_without_id());
    // Started を発行する前の precondition 違反。InternalFailure（success ではない）。
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::InternalFailure { .. })
    ));
    // Started すら発行していないので sink は空。
    assert!(sink.is_empty());
}

// --- (f) fix-heap-charge-audit-notify（HCN-AT-01..04）: heap の増減が全経路で BudgetCharged に入る ---

/// `print` の出力を捨てる stdout（HCN の script が `print` を使うため）。
struct HcnDiscardOutput;

impl tsumugi::Output for HcnDiscardOutput {
    fn policy_id(&self) -> std::num::NonZeroU128 {
        std::num::NonZeroU128::new(1).expect("nonzero")
    }

    fn write_all(&self, _bytes: &[u8]) -> Result<(), tsumugi::AdapterError> {
        Ok(())
    }

    fn flush(&self) -> Result<(), tsumugi::AdapterError> {
        Ok(())
    }
}

/// HCN の 1 回の監査付き run（`backend`、公開の `audit_slice_fuel`、live heap の上限を選ぶ）。
fn hcn_run(
    backend: tsumugi::Backend,
    text: &'static str,
    slice_fuel: Option<u64>,
    heap_limit: Option<u64>,
) -> (Vec<tsumugi::AuditEnvelope>, EmbeddingOutcome) {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    hcn_run_with_clock(backend, text, slice_fuel, heap_limit, clock)
}

/// [`hcn_run`] と同じだが、request の clock を渡す（HCN-AT-02 で回ごとに同じ clock の domain を使う）。
fn hcn_run_with_clock(
    backend: tsumugi::Backend,
    text: &'static str,
    slice_fuel: Option<u64>,
    heap_limit: Option<u64>,
    clock: Arc<dyn MonotonicClock>,
) -> (Vec<tsumugi::AuditEnvelope>, EmbeddingOutcome) {
    let sink = Arc::new(InMemoryAuditSink::new());
    let mut builder = EmbeddingEngine::builder()
        .config(tsumugi::EngineConfig {
            backend,
            language_revision: tsumugi::LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>);
    if let Some(slice_fuel) = slice_fuel {
        builder = builder.audit_slice_fuel(slice_fuel);
    }
    let engine = builder.build().expect("監査付きの engine");
    let script = link_source(&engine, "m", text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    if let Some(limit) = heap_limit {
        budget.max_live_heap_bytes = limit;
    }
    let capabilities = tsumugi::CapabilitySet::builder()
        .stdout(Arc::new(HcnDiscardOutput))
        .expect("stdout grant")
        .build();
    let request = EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_capabilities(capabilities)
        .with_execution_id(ExecutionId::new(900u128.try_into().expect("nonzero")));
    let outcome = engine.run(&linked, &mut ctx, request);
    (sink.snapshot(), outcome)
}

/// envelope 列の HeapBytes の `BudgetCharged` の (committed の合計, released の合計, 最後の peak_after, 件数)。
fn hcn_heap_totals(envelopes: &[tsumugi::AuditEnvelope]) -> (u64, u64, Option<u64>, usize) {
    let mut totals = (0u64, 0u64, None, 0usize);
    for env in envelopes {
        if let AuditEvent::BudgetCharged {
            resource: tsumugi::BudgetResource::HeapBytes,
            reason,
            committed_delta,
            released_delta,
            peak_after,
            ..
        } = &env.event
        {
            assert_eq!(*reason, tsumugi::BudgetChargeReason::Allocation);
            totals.0 += committed_delta;
            totals.1 += released_delta;
            totals.2 = *peak_after;
            totals.3 += 1;
        }
    }
    totals
}

/// HCN-AT-01 の突合: HeapBytes の `BudgetCharged` が 1 件以上あり、committed − released が Terminal の
/// `live_heap_bytes`、最後の `peak_after` が Terminal の `peak_heap_bytes` と一致する。(committed, released)
/// を返す。
fn hcn_reconcile(label: &str, envelopes: &[tsumugi::AuditEnvelope]) -> (u64, u64) {
    let usage = match &envelopes.last().expect("Terminal").event {
        AuditEvent::Terminal { usage, .. } => *usage,
        other => panic!("{label}: 期待 Terminal, 実際 {other:?}"),
    };
    let (committed, released, peak, count) = hcn_heap_totals(envelopes);
    assert!(count >= 1, "{label}: HeapBytes の BudgetCharged が無い");
    assert_eq!(
        committed - released,
        usage.live_heap_bytes,
        "{label}: committed {committed} − released {released} が Terminal の live と一致しない"
    );
    assert_eq!(
        peak,
        Some(usage.peak_heap_bytes),
        "{label}: 最後の peak_after が Terminal の peak と一致しない"
    );
    (committed, released)
}

const BACKENDS: [tsumugi::Backend; 2] =
    [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental];

/// HCN-AT-01 の script: List・String・Dict・`let` の変数・closure の capture。
const HCN_MIXED_SOURCE: &str = "let xs = [1, 2, 3]\nlet s = \"ab\" + \"cd\"\nlet d = {\"a\": 1, \"b\": [2]}\nlet k = 5\nlet f = fn(x)\n    return x + k\nend\nlet n = len(xs) + f(1) + len(s) + len(d)\nprint(n)\n";

/// HCN-AT-02 の script: 関数の中の List・String は戻ると参照が消える。
const HCN_RETURN_SOURCE: &str = "fn f(n)\n    let a = [n, n, n]\n    let s = \"x\" + \"y\"\n    return len(a) + len(s)\nend\nlet t = 0\nlet i = 0\nwhile i < 5\n    t = t + f(i)\n    i = i + 1\nend\n";

/// HCN-AT-02 の決定性の script（#458 の審査役の再現と同じ形）: 大きさの違う local を 8 個以上持つ関数を
/// 60 回以上呼ぶ。
const HCN_MANY_LOCALS_SOURCE: &str = "fn f(n)\n    let a = [n]\n    let b = [n, n]\n    let c = \"ab\" + \"c\"\n    let d = {\"k\": n}\n    let e = [n, n, n, n]\n    let g = \"long-\" + \"string-value\"\n    let h = [[n], [n, n]]\n    let j = {\"x\": [n], \"y\": \"z\"}\n    let m = n * 2\n    return len(a) + len(b) + len(e) + m\nend\nlet t = 0\nlet i = 0\nwhile i < 64\n    t = t + f(i)\n    i = i + 1\nend\nprint(t)\n";

/// HCN-AT-03 の script: retrack の縮小（`pop`）・frame の課金の戻し・try の課金の戻し。
const HCN_SHRINK_SOURCE: &str = "let xs = [1, 2, 3, 4, 5, 6]\nlet v = pop(xs)\nv = pop(xs) + v\nfn g(n)\n    let q = [n]\n    return len(q)\nend\nlet w = g(1) + g(2)\ntry\n    let a = [1, 2]\n    let z = 1 / 0\ncatch e\n    let m = e\nend\ntry\n    let b = [3]\ncatch e\n    let m = e\nend\nlet u = len(xs) + w\n";

/// HCN-AT-01（突合）: tree と VM のそれぞれで、HeapBytes の `BudgetCharged` の delta が Terminal の live heap・
/// peak heap と突合できる。
#[test]
fn hcn_at_01_heap_charges_reconcile_with_terminal_on_tree_and_vm() {
    for backend in BACKENDS {
        // `concat` は小節に挙げた script そのもの。今の言語では List どうしの `+` が型エラーになるので、
        // RuntimeError で終わる run でも突合が成り立つことを確かめる（`push` は `push` で同じ List を完了させる）。
        for (name, text, completes) in [
            ("mixed", HCN_MIXED_SOURCE, true),
            ("concat", "print(len([1, 2, 3] + [4]))\n", false),
            (
                "push",
                "let xs = [1, 2, 3]\npush(xs, 4)\nprint(len(xs))\n",
                true,
            ),
        ] {
            let label = format!("{backend:?} {name}");
            let (envelopes, outcome) = hcn_run(backend, text, None, None);
            assert_eq!(
                matches!(outcome, EmbeddingOutcome::Completed { .. }),
                completes,
                "{label}: {outcome:?}"
            );
            assert_journal_invariants(&envelopes, ExecutionId::new(900u128.try_into().unwrap()));
            let (committed, _) = hcn_reconcile(&label, &envelopes);
            assert!(committed > 0, "{label}: 確保が通知されていない");
        }
    }
}

/// 実行ごとに変わる field（`timestamp`）を除いた envelope 列の表現。
fn hcn_normalized(envelopes: &[tsumugi::AuditEnvelope]) -> Vec<String> {
    envelopes
        .iter()
        .cloned()
        .map(|mut env| {
            env.timestamp = tsumugi::HostTimestamp {
                unix_nanoseconds: 0,
            };
            format!("{env:?}")
        })
        .collect()
}

/// HCN-AT-02（寿命終了の解放と決定性）: 関数から戻ると消える List・String の解放（`Tracked` の `Drop`）が
/// `released_delta` に入り、突合が成り立つ。local の多い関数を何度も呼ぶ script を同じ process の中で
/// 6 回流し、既定の slice fuel（1 slice）と関数の本体の途中で yield が来る小さい slice fuel の両方で、
/// envelope 列が回ごとに一致する（drop の順に依らない）。tree と VM の両方で確かめる。
#[test]
fn hcn_at_02_drop_release_is_reported_and_deterministic_on_tree_and_vm() {
    for backend in BACKENDS {
        let label = format!("{backend:?} return");
        let (envelopes, outcome) = hcn_run(backend, HCN_RETURN_SOURCE, None, None);
        assert!(
            matches!(outcome, EmbeddingOutcome::Completed { .. }),
            "{label}: {outcome:?}"
        );
        let (_, released) = hcn_reconcile(&label, &envelopes);
        assert!(
            released > 0,
            "{label}: 寿命終了の解放が released_delta に無い"
        );

        for slice_fuel in [None, Some(7)] {
            let label = format!("{backend:?} many_locals slice_fuel={slice_fuel:?}");
            // `ExecutionStarted` の budget の deadline に載る clock の domain を回ごとに揃える。
            let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
            let mut first: Option<Vec<String>> = None;
            for round in 0..6 {
                let (envelopes, outcome) = hcn_run_with_clock(
                    backend,
                    HCN_MANY_LOCALS_SOURCE,
                    slice_fuel,
                    None,
                    Arc::clone(&clock),
                );
                assert!(
                    matches!(outcome, EmbeddingOutcome::Completed { .. }),
                    "{label}: {outcome:?}"
                );
                let (_, released) = hcn_reconcile(&label, &envelopes);
                assert!(released > 0, "{label}: 解放が released_delta に無い");
                if slice_fuel.is_some() {
                    let yields = envelopes
                        .iter()
                        .filter(|env| matches!(env.event, AuditEvent::Yielded { .. }))
                        .count();
                    assert!(
                        yields > 60,
                        "{label}: 関数の本体の途中で yield が来ない（{yields} 回）"
                    );
                }
                let normalized = hcn_normalized(&envelopes);
                match &first {
                    None => first = Some(normalized),
                    Some(first) => assert_eq!(
                        first, &normalized,
                        "{label}: {round} 回目の envelope 列が 1 回目と違う"
                    ),
                }
            }
        }
    }
}

/// HCN-AT-03（二重計上なし）: `pop` の retrack の縮小（`release_heap`）と、関数の frame・try の課金の戻しを
/// 含む script で突合が成り立つ。小さい slice fuel で途中の flush を挟んでも同じ。tree と VM の両方。
#[test]
fn hcn_at_03_no_double_count_on_shrink_and_scope_release_on_tree_and_vm() {
    for backend in BACKENDS {
        for slice_fuel in [None, Some(3)] {
            let label = format!("{backend:?} shrink slice_fuel={slice_fuel:?}");
            let (envelopes, outcome) = hcn_run(backend, HCN_SHRINK_SOURCE, slice_fuel, None);
            assert!(
                matches!(outcome, EmbeddingOutcome::Completed { .. }),
                "{label}: {outcome:?}"
            );
            let (_, released) = hcn_reconcile(&label, &envelopes);
            assert!(released > 0, "{label}: 解放が released_delta に無い");
        }
    }
}

/// HCN-AT-04（上限超過）: live heap の上限を少しずつ下げ、collection の確保（`Tracked::new`）と変数 cell の
/// 確保（`new_via_handle`）で BudgetExceeded になる run で、超過した確保の分が `BudgetCharged` に入らず、
/// 突合が成り立つ。tree と VM の両方。
#[test]
fn hcn_at_04_exceeded_charge_is_not_reported_on_tree_and_vm() {
    // collection の確保が上限を超える script と、整数の `let`（cell の確保）だけの script。
    let sources = [
        (
            "collection",
            "let a = [1, 2, 3, 4]\nlet b = [a, a, [1, 2, 3, 4, 5, 6, 7, 8]]\nlet c = [b, b, \"xyz\" + \"abc\"]\n",
        ),
        (
            "cell",
            "let a = 1\nlet b = 2\nlet c = 3\nlet d = 4\nlet e = 5\nlet f = 6\nlet g = 7\nlet h = 8\nfn k(x)\n    let y = x\n    let z = y\n    return z\nend\nlet r = k(1)\n",
        ),
    ];
    for backend in BACKENDS {
        for (name, text) in sources {
            let (envelopes, outcome) = hcn_run(backend, text, None, None);
            assert!(matches!(outcome, EmbeddingOutcome::Completed { .. }));
            let full_peak = match &envelopes.last().expect("Terminal").event {
                AuditEvent::Terminal { usage, .. } => usage.peak_heap_bytes,
                other => panic!("期待 Terminal, 実際 {other:?}"),
            };
            let mut exceeded = 0;
            for below in 1..=160u64 {
                let Some(limit) = full_peak.checked_sub(below) else {
                    break;
                };
                let label = format!("{backend:?} {name} limit={limit}");
                let (envelopes, outcome) = hcn_run(backend, text, None, Some(limit));
                if !matches!(outcome, EmbeddingOutcome::BudgetExceeded { .. }) {
                    continue;
                }
                match &envelopes.last().expect("Terminal").event {
                    AuditEvent::Terminal {
                        outcome: TerminalOutcome::BudgetExceeded(_),
                        ..
                    } => {}
                    other => panic!("{label}: 期待 BudgetExceeded の Terminal, 実際 {other:?}"),
                }
                exceeded += 1;
                hcn_reconcile(&label, &envelopes);
                let (_, _, peak, _) = hcn_heap_totals(&envelopes);
                assert!(
                    peak.is_some_and(|peak| peak <= limit),
                    "{label}: 超過した確保が peak_after に入った（{peak:?}）"
                );
            }
            assert!(
                exceeded > 0,
                "{backend:?} {name}: 上限超過の run が 1 つも無い"
            );
        }
    }
}
