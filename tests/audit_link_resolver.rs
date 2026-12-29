//! audit-import-resolver-scope（AIR-AT-01〜03）: `Engine::link` が import resolver を呼ぶとき、
//! `LinkRequest.operation_id` を `execution_id` にした独立の監査 stream（Started・host-call triple・
//! Terminal）を sink に出す。tree と VM は同じ `Engine::link` を通る（AIR-AT-01 の差分テスト）。
//! 設計正本は `docs/determinism-and-audit.md` の「audit-import-resolver-scope 実装スライス」。

#[path = "support/audit_resolver.rs"]
mod audit_resolver;

#[path = "support/audit_prefix.rs"]
mod audit_prefix;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use audit_resolver::{Behavior, PlanSink, Reply, ScriptResolver};
use tsumugi::{
    AuditEnvelope, AuditErrorPayload, AuditEvent, AuditFailure, AuditField, AuditFieldClass,
    AuditScalar, AuditSink, AuditValue, Backend, BudgetConfig, BudgetResource,
    CapabilityDecisionKind, CapabilitySet, CompileOptions, EffectStatus, EmbeddingCompiledScript,
    EmbeddingEngine, EngineConfig, ExecutionId, ExecutionMode, FakeClock, HostCallOutcome,
    InMemoryAuditSink, LanguageRevision, LinkError, LinkRequest, Source, SourceId, TerminalOutcome,
};

fn engine(backend: Backend, sink: Arc<dyn AuditSink>) -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(sink)
        .build()
        .expect("engine")
}

fn compile(engine: &EmbeddingEngine, text: &'static str) -> EmbeddingCompiledScript {
    engine
        .compile(
            Source::new(SourceId::new("root").expect("id"), text),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile")
}

fn id(value: u128) -> ExecutionId {
    ExecutionId::new(value.try_into().expect("nonzero"))
}

/// 全 request で同じ clock domain を使う（Started の `budget.deadline` が tree と VM で同じ値になる）。
fn request(op: u128, capabilities: CapabilitySet) -> LinkRequest {
    static CLOCK: std::sync::OnceLock<FakeClock> = std::sync::OnceLock::new();
    let clock = CLOCK.get_or_init(FakeClock::new);
    LinkRequest::new(
        id(op),
        capabilities,
        BudgetConfig::standard(clock).expect("budget"),
    )
}

/// root は a・b の順に import し、b は a を import する（a は既解決の import になる）。
const ROOT: &str = "import \"a.tsg\"\nimport \"b.tsg\"\n";
const A_SRC: &str = "let a1 = 1\n";
const B_SRC: &str = "import \"a.tsg\"\nlet b1 = 2\n";

fn resolver_ab() -> (ScriptResolver, Arc<std::sync::atomic::AtomicUsize>) {
    ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC), ("@default/b.tsg", B_SRC)])
}

fn utf8_of(field: &AuditField) -> String {
    match field {
        AuditField::Revealed {
            value: AuditValue::Scalar(AuditScalar::Utf8(s)),
            ..
        } => s.clone(),
        other => panic!("Utf8 の Revealed のはず: {other:?}"),
    }
}

fn omitted_body(field: &AuditField) -> u64 {
    match field {
        AuditField::Omitted {
            class: AuditFieldClass::Body,
            original_bytes,
        } => *original_bytes,
        other => panic!("Omitted(Body) のはず: {other:?}"),
    }
}

fn arguments_of(request: &tsumugi::AuditPayload) -> Vec<String> {
    match request.fields.get("arguments").expect("arguments") {
        AuditField::Revealed {
            value: AuditValue::Sequence(items),
            ..
        } => items.iter().map(utf8_of).collect(),
        other => panic!("arguments は Sequence のはず: {other:?}"),
    }
}

/// 成功の stream を検証して、(Started の backend を除いた) envelope 列を返す。
fn link_success_stream(backend: Backend) -> Vec<AuditEnvelope> {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, ROOT);
    let (resolver, calls) = resolver_ab();
    let linked = engine
        .link(&script, request(1001, resolver.capabilities()))
        .expect("link");
    assert_eq!(calls.load(Ordering::SeqCst), 3, "import 文ごとに 1 回");
    let envelopes = sink.snapshot();
    // Started 1 + triple 3 組 × 3 + Terminal 1。
    assert_eq!(envelopes.len(), 11);
    for (index, envelope) in envelopes.iter().enumerate() {
        assert_eq!(
            envelope.execution_id,
            id(1001),
            "execution_id = operation_id"
        );
        assert_eq!(envelope.sequence, index as u64);
        assert_eq!(
            envelope.timestamp.unix_nanoseconds, 0,
            "timestamp は 0（時刻なし）"
        );
    }
    match &envelopes[0].event {
        AuditEvent::ExecutionStarted {
            backend: started_backend,
            mode,
            ..
        } => {
            assert_eq!(*started_backend, backend);
            assert_eq!(*mode, ExecutionMode::Live);
        }
        other => panic!("sequence 0 は ExecutionStarted のはず: {other:?}"),
    }
    // (specifier, importer, source) の順（resolve の呼び出し順）。
    let expected: [(&str, Option<&str>, &str); 3] = [
        ("@default/a.tsg", None, A_SRC),
        ("@default/b.tsg", None, B_SRC),
        ("@default/a.tsg", Some("@default/b.tsg"), A_SRC),
    ];
    let mut original_sizes = Vec::new();
    for (call, (specifier, importer, source)) in expected.iter().enumerate() {
        let base = 1 + call * 3;
        let AuditEvent::HostCallStarted {
            operation_id,
            call_id,
            function,
            request,
            request_bytes,
        } = &envelopes[base].event
        else {
            panic!("HostCallStarted のはず");
        };
        assert_eq!((*operation_id, *call_id), (call as u64, call as u64));
        assert_eq!(function, "resolve");
        assert_eq!(*request_bytes, 0);
        let mut want_args = vec![specifier.to_string()];
        if let Some(importer) = importer {
            want_args.push(importer.to_string());
        }
        assert_eq!(arguments_of(request), want_args);
        assert_eq!(omitted_body(request.fields.get("body").expect("body")), 0);

        let AuditEvent::CapabilityDecision {
            operation_id,
            call_id,
            capability,
            action,
            resource,
            decision,
            rule_id,
        } = &envelopes[base + 1].event
        else {
            panic!("CapabilityDecision のはず");
        };
        assert_eq!((*operation_id, *call_id), (call as u64, Some(call as u64)));
        assert_eq!(capability, "module_resolver");
        assert_eq!(action, "import");
        assert_eq!(*decision, CapabilityDecisionKind::Allow);
        assert_eq!(rule_id, "capability-granted");
        assert_eq!(resource.fields.len(), 4);
        assert_eq!(utf8_of(&resource.fields["capability"]), "module_resolver");
        assert_eq!(utf8_of(&resource.fields["action"]), "import");
        assert_eq!(utf8_of(&resource.fields["rule_id"]), "capability-granted");
        assert_eq!(utf8_of(&resource.fields["specifier"]), *specifier);

        let AuditEvent::HostCallFinished {
            operation_id,
            call_id,
            outcome,
            response,
            response_bytes,
            error_code,
            effect_status,
        } = &envelopes[base + 2].event
        else {
            panic!("HostCallFinished のはず");
        };
        assert_eq!((*operation_id, *call_id), (call as u64, call as u64));
        assert_eq!(*outcome, HostCallOutcome::Success);
        assert_eq!(*effect_status, EffectStatus::None);
        assert_eq!(*error_code, None);
        assert_eq!(*response_bytes, source.len() as u64);
        let original = omitted_body(response.fields.get("body").expect("body"));
        assert!(
            original > *response_bytes,
            "original_bytes は CBOR header 込みで response_bytes より大きい"
        );
        // Scalar(Utf8) の §9.2 encoding: [0,[4,text]] の 2 つの tagged（各 2 byte）で 4、
        // text string の header は 24 byte 未満で 1、256 byte 未満で 2。
        // A_SRC は 4 + 1 + 11、B_SRC は 4 + 2 + 26。
        let expected_original = match *source {
            A_SRC => 16,
            B_SRC => 32,
            other => panic!("unexpected source {other:?}"),
        };
        assert_eq!(original, expected_original);
        original_sizes.push(original);
    }
    // a の source は 2 回とも同じ値（redaction 前の §9.2 encoding の長さ）。
    assert_eq!(original_sizes[0], original_sizes[2]);
    // Terminal(Completed)。
    match &envelopes[10].event {
        AuditEvent::Terminal {
            outcome,
            error,
            import_graph_hash,
            context_committed,
            host_effects_may_remain,
            ..
        } => {
            assert_eq!(*outcome, TerminalOutcome::Completed);
            assert!(error.is_none());
            assert_eq!(
                *import_graph_hash,
                Some(*linked.import_graph().graph_hash.as_bytes())
            );
            assert!(!*context_committed);
            assert!(!*host_effects_may_remain);
        }
        other => panic!("最後は Terminal のはず: {other:?}"),
    }
    envelopes
}

/// AIR-AT-01: 成功の stream（tree と VM で、Started の `backend` 以外は byte まで同じ）。
#[test]
fn air_at_01_success_stream_tree_and_vm() {
    let tree = link_success_stream(Backend::TreeWalk);
    let mut vm = link_success_stream(Backend::VmExperimental);
    // 比較から外すのは Started の `backend` の 1 つだけ。期待値は各 backend の側で確かめ済み。
    if let AuditEvent::ExecutionStarted { backend, .. } = &mut vm[0].event {
        *backend = Backend::TreeWalk;
    }
    assert_eq!(tree, vm);
}

fn terminal_of(envelopes: &[AuditEnvelope]) -> &AuditEvent {
    &envelopes.last().expect("envelope").event
}

fn error_code_of(event: &AuditEvent) -> Option<(String, String)> {
    match event {
        AuditEvent::Terminal {
            error: Some(AuditErrorPayload::Full(error)),
            ..
        } => {
            assert_eq!(error.module_id, None);
            assert!(error.trace.is_empty());
            Some((error.code.clone(), error.message_id.clone()))
        }
        AuditEvent::Terminal { error: None, .. } => None,
        other => panic!("Terminal のはず: {other:?}"),
    }
}

fn finished_of(envelopes: &[AuditEnvelope]) -> &AuditEvent {
    &envelopes[envelopes.len() - 2].event
}

/// 1 module だけを import する root と、その specifier の挙動で link し、(結果, sink) を返す。
fn link_one(
    backend: Backend,
    behavior: Behavior,
    edit_budget: impl FnOnce(&mut BudgetConfig),
    cancellation: Option<tsumugi::budget::CancellationToken>,
) -> (Result<tsumugi::LinkedScript, LinkError>, Vec<AuditEnvelope>) {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, "import \"a.tsg\"\n");
    let (resolver, _calls) = ScriptResolver::new(vec![("@default/a.tsg", behavior)]);
    let mut req = request(2002, resolver.capabilities());
    edit_budget(&mut req.budget);
    if let Some(token) = cancellation {
        req = req.with_cancellation(token);
    }
    let result = engine.link(&script, req);
    (result, sink.snapshot())
}

/// AIR-AT-02: 失敗の終わり方と、stream を開かない link。
#[test]
fn air_at_02_failure_terminals() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        // resolver の host error。
        let (result, envelopes) = link_one(backend, Behavior::ResolveHostError, |_| {}, None);
        assert!(matches!(result, Err(LinkError::Resolve(_))), "{result:?}");
        assert_eq!(envelopes.len(), 5, "Started + triple + Terminal");
        match finished_of(&envelopes) {
            AuditEvent::HostCallFinished {
                outcome,
                effect_status,
                response_bytes,
                response,
                error_code,
                ..
            } => {
                assert_eq!(*outcome, HostCallOutcome::HostError);
                assert_eq!(*effect_status, EffectStatus::None);
                assert_eq!(*response_bytes, 0);
                assert_eq!(omitted_body(&response.fields["body"]), 0);
                assert_eq!(error_code.as_deref(), Some("import"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            terminal_of(&envelopes),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::LinkError,
                import_graph_hash: None,
                ..
            }
        ));
        assert_eq!(
            error_code_of(terminal_of(&envelopes)),
            Some(("import".to_string(), "import".to_string()))
        );

        // UTF-8 でない source: triple は Success で、original_bytes は Bytes の encoding の長さ。
        let (result, envelopes) =
            link_one(backend, Behavior::Ok(vec![0xff, 0xfe, 0xfd]), |_| {}, None);
        assert!(
            matches!(result, Err(LinkError::InvalidModule { .. })),
            "{result:?}"
        );
        match finished_of(&envelopes) {
            AuditEvent::HostCallFinished {
                outcome,
                response_bytes,
                response,
                ..
            } => {
                assert_eq!(*outcome, HostCallOutcome::Success);
                assert_eq!(*response_bytes, 3);
                // Scalar(Bytes) の §9.2 encoding は tagged 2 つの 4 + header 1 + 3 byte = 8。
                assert_eq!(omitted_body(&response.fields["body"]), 8);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            error_code_of(terminal_of(&envelopes)),
            Some(("import".to_string(), "import".to_string()))
        );

        // link の台帳の超過。
        let (result, envelopes) = link_one(
            backend,
            Behavior::Ok(A_SRC.as_bytes().to_vec()),
            |budget| {
                budget.max_import_bytes = 1;
            },
            None,
        );
        let exceeded = match result {
            Err(LinkError::BudgetExceeded(exceeded)) => exceeded,
            other => panic!("BudgetExceeded のはず: {other:?}"),
        };
        match terminal_of(&envelopes) {
            AuditEvent::Terminal {
                outcome: TerminalOutcome::BudgetExceeded(resource),
                ..
            } => assert_eq!(*resource, exceeded.resource),
            other => panic!("{other:?}"),
        }
        let (code, message_id) = error_code_of(terminal_of(&envelopes)).expect("error");
        assert_eq!(code, message_id);
        assert_ne!(code, "import");
        let _: BudgetResource = exceeded.resource;

        // resolve の後、最初の chunk を読む前に cancel。
        let token = tsumugi::budget::CancellationToken::new();
        let (result, envelopes) = link_one(
            backend,
            Behavior::CancelInResolve(token.clone(), A_SRC.as_bytes().to_vec()),
            |_| {},
            Some(token),
        );
        assert!(matches!(result, Err(LinkError::Cancelled)), "{result:?}");
        match finished_of(&envelopes) {
            AuditEvent::HostCallFinished {
                outcome,
                effect_status,
                error_code,
                response_bytes,
                response,
                ..
            } => {
                assert_eq!(*outcome, HostCallOutcome::Cancelled);
                assert_eq!(*effect_status, EffectStatus::None);
                assert_eq!(*error_code, None);
                assert_eq!(*response_bytes, 0);
                assert_eq!(omitted_body(&response.fields["body"]), 0);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            terminal_of(&envelopes),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::Cancelled,
                error: None,
                ..
            }
        ));

        // read_chunk の deadline 超過。
        let (result, envelopes) = link_one(backend, Behavior::DeadlineInRead, |_| {}, None);
        assert!(
            matches!(result, Err(LinkError::DeadlineExceeded)),
            "{result:?}"
        );
        match finished_of(&envelopes) {
            AuditEvent::HostCallFinished {
                outcome,
                error_code,
                effect_status,
                ..
            } => {
                assert_eq!(*outcome, HostCallOutcome::HostError);
                assert_eq!(*effect_status, EffectStatus::None);
                assert_eq!(error_code.as_deref(), Some("deadline_exceeded"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            terminal_of(&envelopes),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::DeadlineExceeded,
                error: None,
                ..
            }
        ));
    }
}

/// AIR-AT-02: stream を開かない link（import 0 件・step 0 の cancel・sink の無い Engine）は sink に
/// 1 件も送らない。拒否された import の link（resolver 未 grant・mount 未登録）は stream を開く
/// （audit-import-resolver-deny。AID-AT-01・02 で確かめる）。
#[test]
fn air_at_02_links_that_do_not_open_a_stream() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);

        // import 0 件（resolver を grant していても resolver を呼ばない）。
        let (resolver, calls) = resolver_ab();
        let script = compile(&engine, "let x = 1\n");
        engine
            .link(&script, request(3001, resolver.capabilities()))
            .expect("link");
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        let script = compile(&engine, "import \"a.tsg\"\n");

        // step 0 の cancel。
        let (resolver, calls) = resolver_ab();
        let token = tsumugi::budget::CancellationToken::new();
        token.cancel();
        let result = engine.link(
            &script,
            request(3003, resolver.capabilities()).with_cancellation(token),
        );
        assert!(matches!(result, Err(LinkError::Cancelled)), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        assert_eq!(
            sink.len(),
            0,
            "stream を開かない link は envelope を 1 件も送らない"
        );

        // resolve の後の import の mount 未登録: Started・それまでの triple・拒否の triple・Terminal(Denied)。
        let (resolver, calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
        let resolver = resolver.with_known_mounts(&["default"]);
        let script = compile(&engine, "import \"a.tsg\"\nimport \"@nomount/b.tsg\"\n");
        let result = engine.link(&script, request(3005, resolver.capabilities()));
        assert!(matches!(result, Err(LinkError::Denied(_))), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let envelopes: Vec<_> = sink
            .snapshot()
            .into_iter()
            .filter(|e| e.execution_id == id(3005))
            .collect();
        assert_eq!(
            envelopes.len(),
            8,
            "Started + 許可の triple + 拒否の triple + Terminal"
        );
        assert!(matches!(
            terminal_of(&envelopes),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::Denied,
                ..
            }
        ));
        assert_eq!(
            error_code_of(terminal_of(&envelopes)),
            Some(("capability".to_string(), "capability".to_string()))
        );
    }

    // sink の無い Engine（scheduler の handle の経路）の link は envelope を出さない。import 0 件でも
    // 同じ。ここでは公開 API で作れないので、handle の経路は tests/scheduler_api.rs が通す。
}

fn audit_failed(result: Result<tsumugi::LinkedScript, LinkError>) -> AuditFailure {
    match result {
        Err(LinkError::AuditFailed { failure }) => failure,
        other => panic!("AuditFailed のはず: {other:?}"),
    }
}

fn link_with_plan(
    backend: Backend,
    plan: Vec<Reply>,
) -> (
    Result<tsumugi::LinkedScript, LinkError>,
    Arc<PlanSink>,
    usize,
) {
    let sink = PlanSink::new(plan);
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, ROOT);
    let (resolver, calls) = resolver_ab();
    let result = engine.link(&script, request(4004, resolver.capabilities()));
    let count = calls.load(Ordering::SeqCst);
    (result, sink, count)
}

/// AIR-AT-03: 監査の失敗（Failed と Pending の 4 つ）。
#[test]
fn air_at_03_audit_failures() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        // (a) Started の submit が Failed: resolver は 0 回。emergency slot の Terminal は sink へ送る
        // （これも Failed を返す計画）。
        let (result, _sink, calls) = link_with_plan(backend, vec![Reply::Fail]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(calls, 0);

        // (b) 2 つ目の triple の submit で Failed: Started(1)・1 組目の 3 event(2〜4)・
        // 2 組目の Started(5)・Decision(6)・Finished(7) の 7 回目。
        // 2 つ目の module（b）の後の resolver（b の中の a）を呼ばない。
        let (result, sink, calls) = link_with_plan(
            backend,
            vec![
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Fail,
            ],
        );
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(calls, 2, "3 回目の resolver は呼ばない");
        assert_eq!(sink.snapshot().len(), 6);

        // (c) Started の submit が Pending: resolver は 0 回、submit は Pending の 1 回だけ（再送しない）。
        let (result, sink, calls) = link_with_plan(backend, vec![Reply::Pending]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(calls, 0);
        assert_eq!(
            sink.submits(),
            1,
            "Pending を返した 1 回だけ。emergency slot も送らない"
        );

        // (d) 2 つ目の triple の submit が Pending: 以降の resolver・submit は 0 回。
        let (result, sink, calls) = link_with_plan(
            backend,
            vec![
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Ack,
                Reply::Pending,
            ],
        );
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(calls, 2);
        assert_eq!(sink.submits(), 7, "Pending の後の submit は 0 回");
    }
}

/// LPT-AT-01 の link の結果を 5 件の stream として検証し、envelope 列を返す。
fn assert_panic_triple(
    result: Result<tsumugi::LinkedScript, LinkError>,
    envelopes: &[AuditEnvelope],
) {
    match result {
        Err(LinkError::InternalFailure { fault_id, .. }) => assert_ne!(fault_id, 0),
        other => panic!("InternalFailure のはず: {:?}", other.map(|_| ())),
    }
    assert_eq!(envelopes.len(), 5, "Started + triple 3 + Terminal");
    for (index, envelope) in envelopes.iter().enumerate() {
        assert_eq!(envelope.sequence, index as u64);
    }
    match &envelopes[1].event {
        AuditEvent::HostCallStarted {
            operation_id,
            call_id,
            function,
            request,
            request_bytes,
        } => {
            assert_eq!((*operation_id, *call_id), (0, 0));
            assert_eq!(function, "resolve");
            assert_eq!(*request_bytes, 0);
            assert_eq!(arguments_of(request), ["@default/a.tsg"]);
            assert_eq!(omitted_body(&request.fields["body"]), 0);
        }
        other => panic!("HostCallStarted のはず: {other:?}"),
    }
    match &envelopes[2].event {
        AuditEvent::CapabilityDecision {
            operation_id,
            call_id,
            capability,
            action,
            resource,
            decision,
            rule_id,
        } => {
            assert_eq!((*operation_id, *call_id), (0, Some(0)));
            assert_eq!(capability, "module_resolver");
            assert_eq!(action, "import");
            assert_eq!(*decision, CapabilityDecisionKind::Allow);
            assert_eq!(rule_id, "capability-granted");
            assert_eq!(resource.fields.len(), 4);
            assert_eq!(utf8_of(&resource.fields["capability"]), "module_resolver");
            assert_eq!(utf8_of(&resource.fields["action"]), "import");
            assert_eq!(utf8_of(&resource.fields["rule_id"]), "capability-granted");
            assert_eq!(utf8_of(&resource.fields["specifier"]), "@default/a.tsg");
        }
        other => panic!("CapabilityDecision のはず: {other:?}"),
    }
    match &envelopes[3].event {
        AuditEvent::HostCallFinished {
            outcome,
            effect_status,
            response_bytes,
            response,
            error_code,
            operation_id,
            call_id,
        } => {
            assert_eq!((*operation_id, *call_id), (0, 0));
            assert_eq!(*outcome, HostCallOutcome::HostError);
            assert_eq!(*effect_status, EffectStatus::None);
            assert_eq!(*response_bytes, 0);
            assert_eq!(omitted_body(&response.fields["body"]), 0);
            assert_eq!(error_code.as_deref(), Some("internal"));
        }
        other => panic!("HostCallFinished のはず: {other:?}"),
    }
    assert!(matches!(
        terminal_of(envelopes),
        AuditEvent::Terminal {
            outcome: TerminalOutcome::InternalFailure,
            error: None,
            import_graph_hash: None,
            ..
        }
    ));
}

fn panic_behaviors() -> [Behavior; 3] {
    [
        Behavior::PanicInResolve,
        Behavior::PanicInRead,
        Behavior::PanicAfterFirstChunk(A_SRC.as_bytes().to_vec()),
    ]
}

/// LPT-AT-01: panic した `resolve` の triple を閉じてから `Terminal(InternalFailure)` を出す。
/// (a) `resolve`、(b) 最初の `read_chunk`、(c) 1 つ目の chunk の後の `read_chunk` で同じ。
#[test]
fn lpt_at_01_panic_closes_resolve_triple() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let mut streams = Vec::new();
        for behavior in panic_behaviors() {
            let (result, envelopes) = link_one(backend, behavior, |_| {}, None);
            assert_panic_triple(result, &envelopes);
            streams.push(envelopes);
        }
        assert_eq!(
            streams[0][1..4],
            streams[1][1..4],
            "triple は (a)(b) で同じ"
        );
        assert_eq!(
            streams[0][1..4],
            streams[2][1..4],
            "triple は (a)(c) で同じ"
        );
    }
}

/// root が a・c を、a が b を import し、b の `read_chunk` が panic する link。
fn link_panic_in_b(
    backend: Backend,
) -> (
    Result<tsumugi::LinkedScript, LinkError>,
    Vec<AuditEnvelope>,
    usize,
) {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, "import \"a.tsg\"\nimport \"c.tsg\"\n");
    let (resolver, calls) = ScriptResolver::new(vec![
        (
            "@default/a.tsg",
            Behavior::Ok(b"import \"b.tsg\"\n".to_vec()),
        ),
        ("@default/b.tsg", Behavior::PanicInRead),
        ("@default/c.tsg", Behavior::Ok(A_SRC.as_bytes().to_vec())),
    ]);
    let result = engine.link(&script, request(2003, resolver.capabilities()));
    (result, sink.snapshot(), calls.load(Ordering::SeqCst))
}

/// LPT-AT-02: 前の `resolve` が成功した後の panic。
#[test]
fn lpt_at_02_panic_after_earlier_resolve() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let (result, envelopes, calls) = link_panic_in_b(backend);
        assert!(matches!(result, Err(LinkError::InternalFailure { .. })));
        assert_eq!(calls, 2, "c は resolve されない");
        assert_eq!(envelopes.len(), 8);
        assert!(matches!(
            &envelopes[3].event,
            AuditEvent::HostCallFinished {
                outcome: HostCallOutcome::Success,
                ..
            }
        ));
        match &envelopes[4].event {
            AuditEvent::HostCallStarted {
                operation_id,
                call_id,
                request,
                ..
            } => {
                assert_eq!((*operation_id, *call_id), (1, 1));
                assert_eq!(arguments_of(request), ["@default/b.tsg", "@default/a.tsg"]);
            }
            other => panic!("HostCallStarted のはず: {other:?}"),
        }
        assert!(matches!(
            &envelopes[6].event,
            AuditEvent::HostCallFinished {
                operation_id: 1,
                call_id: 1,
                outcome: HostCallOutcome::HostError,
                error_code: Some(code),
                ..
            } if code == "internal"
        ));
        assert!(matches!(
            terminal_of(&envelopes),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::InternalFailure,
                ..
            }
        ));
    }
}

/// LPT-AT-04: payload の文字列は戻り値にも envelope にも漏れず、続く link は成功する。
#[test]
fn lpt_at_04_no_leak_and_engine_stays_usable() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
        let script = compile(&engine, "import \"a.tsg\"\n");
        let (resolver, _) = ScriptResolver::new(vec![("@default/a.tsg", Behavior::PanicInResolve)]);
        let result = engine.link(&script, request(2004, resolver.capabilities()));
        assert!(matches!(result, Err(LinkError::InternalFailure { .. })));
        let seen = format!("{:?}{:?}", result.map(|_| ()), sink.snapshot());
        assert!(!seen.contains("SECRET-MARKER-7f3a"), "{seen}");
        assert!(sink.snapshot().len() == 5);
        let (ok_resolver, _) = resolver_ab();
        let ok = engine.link(
            &script_for_ab(&engine),
            request(2005, ok_resolver.capabilities()),
        );
        assert!(ok.is_ok(), "{:?}", ok.map(|_| ()));
    }
}

fn script_for_ab(engine: &EmbeddingEngine) -> EmbeddingCompiledScript {
    compile(engine, ROOT)
}

/// LPT-AT-05: LPT-AT-01 と LPT-AT-02 の link を tree と VM に流し、戻り値の variant と envelope の列
/// （Started の `backend` を除く）が一致する。
#[test]
fn lpt_at_05_tree_vm_differential() {
    fn normalize(mut envelopes: Vec<AuditEnvelope>) -> Vec<AuditEnvelope> {
        if let AuditEvent::ExecutionStarted { backend, .. } = &mut envelopes[0].event {
            *backend = Backend::TreeWalk;
        }
        envelopes
    }
    for behavior in panic_behaviors() {
        let (tree_result, tree) = link_one(Backend::TreeWalk, behavior.clone(), |_| {}, None);
        let (vm_result, vm) = link_one(Backend::VmExperimental, behavior, |_| {}, None);
        assert!(matches!(
            tree_result,
            Err(LinkError::InternalFailure { .. })
        ));
        assert!(matches!(vm_result, Err(LinkError::InternalFailure { .. })));
        assert_eq!(normalize(tree), normalize(vm));
    }
    let (tree_result, tree, _) = link_panic_in_b(Backend::TreeWalk);
    let (vm_result, vm, _) = link_panic_in_b(Backend::VmExperimental);
    assert!(matches!(
        tree_result,
        Err(LinkError::InternalFailure { .. })
    ));
    assert!(matches!(vm_result, Err(LinkError::InternalFailure { .. })));
    assert_eq!(normalize(tree), normalize(vm));
}

/// AIR-AT-04: 同じ sink で link と run を続けても、run の stream（`execution_id` で絞る）は resolver の
/// event を含まず、本スライスの前と同じ event 列（Started・Terminal）である。
#[test]
fn air_at_04_run_stream_is_unchanged_by_link_stream() {
    let sink = Arc::new(InMemoryAuditSink::new());
    let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(FakeClock::new());
    let engine = engine(Backend::TreeWalk, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, ROOT);
    let (resolver, _calls) = resolver_ab();
    // link と run の id は違う値にする（determinism-and-audit §7.1）。
    let linked = engine
        .link(&script, request(5001, resolver.capabilities()))
        .expect("link");
    let mut context = tsumugi::EmbeddingContext::new(&engine);
    let run_request = tsumugi::EmbeddingRequest::new(
        BudgetConfig::standard(clock.as_ref()).expect("budget"),
        Arc::clone(&clock),
    )
    .expect("request")
    .with_execution_id(id(5002));
    let audited = engine.run_audited(&linked, &mut context, run_request);
    assert!(audited.outcome().is_some());

    let all = sink.snapshot();
    let link_stream: Vec<_> = all.iter().filter(|e| e.execution_id == id(5001)).collect();
    let run_stream: Vec<_> = all.iter().filter(|e| e.execution_id == id(5002)).collect();
    assert_eq!(link_stream.len(), 11, "link の stream は別に届く");
    // run の stream は link の stream と独立で、resolver の host call を含まない（run は resolver を呼ばない）。
    assert!(run_stream.iter().all(|e| !matches!(
        e.event,
        AuditEvent::HostCallStarted { .. }
            | AuditEvent::CapabilityDecision { .. }
            | AuditEvent::HostCallFinished { .. }
    )));
    for (index, envelope) in run_stream.iter().enumerate() {
        assert_eq!(envelope.sequence, index as u64, "sequence は 0 から連続");
    }
    assert!(matches!(
        run_stream[0].event,
        AuditEvent::ExecutionStarted { .. }
    ));
    match &run_stream.last().expect("terminal").event {
        AuditEvent::Terminal {
            outcome: TerminalOutcome::Completed,
            import_graph_hash,
            ..
        } => assert_eq!(
            *import_graph_hash,
            Some(*linked.import_graph().graph_hash.as_bytes()),
            "link の Terminal と同じ graph hash で突き合わせられる"
        ),
        other => panic!("{other:?}"),
    }
}

/// 1 import だけの root を link する（LSP-AT-01 用。外側の `catch_unwind` で unwind の有無も見る）。
fn link_single_import_catching(
    backend: Backend,
    plan: Vec<Reply>,
) -> (
    std::thread::Result<Result<tsumugi::LinkedScript, LinkError>>,
    Arc<PlanSink>,
) {
    let sink = PlanSink::new(plan);
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, "import \"a.tsg\"\n");
    let (resolver, _calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
    let caps = resolver.capabilities();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.link(&script, request(6006, caps))
    }));
    (outcome, sink)
}

fn assert_internal_failure(result: &Result<tsumugi::LinkedScript, LinkError>) {
    match result {
        Err(
            error @ LinkError::InternalFailure {
                fault_id,
                safe_message,
            },
        ) => {
            assert_ne!(*fault_id, 0);
            assert!(!safe_message.contains("injected"), "{safe_message}");
            assert!(!format!("{error:?}").contains("injected"), "{error:?}");
        }
        other => panic!("InternalFailure のはず: {other:?}"),
    }
}

/// Started の `backend` だけを揃える（AIR-AT-01 と同じ。比較から外すのはこの 1 つだけ）。
fn normalized_backend(mut envelopes: Vec<AuditEnvelope>) -> Vec<AuditEnvelope> {
    if let Some(AuditEvent::ExecutionStarted { backend, .. }) =
        envelopes.first_mut().map(|e| &mut e.event)
    {
        *backend = Backend::TreeWalk;
    }
    envelopes
}

/// LSP-AT-01: Terminal の submit の panic は `InternalFailure` になり、unwind が外へ出ない。
#[test]
fn lsp_at_01_terminal_submit_panic() {
    let mut summaries = Vec::new();
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        // Started(0)・triple(1〜3) は Ack、sequence 4 の Terminal で panic。
        let plan = vec![Reply::Ack, Reply::Ack, Reply::Ack, Reply::Ack, Reply::Panic];
        let (outcome, sink) = link_single_import_catching(backend, plan);
        let result = outcome.expect("unwind が Engine::link の外へ出ない");
        assert_internal_failure(&result);
        assert_eq!(sink.submits(), 5, "Terminal を再送・再生成しない");
        let panicked_submits = sink.submits();
        let acked = sink.snapshot();
        assert_eq!(acked.len(), 4);

        // 同じ計画で Terminal が Fail なら今までどおり AuditFailed。
        let plan = vec![Reply::Ack, Reply::Ack, Reply::Ack, Reply::Ack, Reply::Fail];
        let (outcome, _sink) = link_single_import_catching(backend, plan);
        assert_eq!(
            audit_failed(outcome.expect("no unwind")),
            AuditFailure::Sink
        );

        // すべて Ack なら Ok。
        let (outcome, sink) = link_single_import_catching(backend, Vec::new());
        assert!(outcome.expect("no unwind").is_ok());
        assert_eq!(sink.submits(), 5);

        summaries.push((panicked_submits, normalized_backend(acked)));
    }
    assert_eq!(summaries[0], summaries[1], "tree と VM で一致");
}

/// LSP-AT-02: Started と triple の submit の panic。
#[test]
fn lsp_at_02_started_and_triple_submit_panic() {
    let mut observed = Vec::new();
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        // (a) Started で panic。
        let (result, sink, calls) = link_with_plan_catching(backend, vec![Reply::Panic]);
        assert_internal_failure(&result);
        assert_eq!(calls, 0);
        assert_eq!(sink.submits(), 1);

        // (b) 7 回目（2 組目の HostCallFinished）で panic。
        let plan = vec![
            Reply::Ack,
            Reply::Ack,
            Reply::Ack,
            Reply::Ack,
            Reply::Ack,
            Reply::Ack,
            Reply::Panic,
        ];
        let (result, sink, calls) = link_with_plan_catching(backend, plan);
        assert_internal_failure(&result);
        assert_eq!(calls, 2);
        assert_eq!(sink.submits(), 7, "panic のあと Terminal を submit しない");
        observed.push((calls, sink.submits(), normalized_backend(sink.snapshot())));
    }
    assert_eq!(observed[0], observed[1], "tree と VM で一致");
}

fn link_with_plan_catching(
    backend: Backend,
    plan: Vec<Reply>,
) -> (
    Result<tsumugi::LinkedScript, LinkError>,
    Arc<PlanSink>,
    usize,
) {
    let sink = PlanSink::new(plan);
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, ROOT);
    let (resolver, calls) = resolver_ab();
    let caps = resolver.capabilities();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.link(&script, request(4004, caps))
    }))
    .expect("unwind が Engine::link の外へ出ない");
    (result, sink, calls.load(Ordering::SeqCst))
}

/// LSP-AT-03: sink の panic のあとも同じ Engine が使える（poison しない・guard が残らない）。
#[test]
fn lsp_at_03_engine_is_usable_after_sink_panic() {
    let mut observed = Vec::new();
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let plan = vec![Reply::Ack, Reply::Ack, Reply::Ack, Reply::Ack, Reply::Panic];
        let sink = PlanSink::new(plan);
        let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
        let script = compile(&engine, "import \"a.tsg\"\n");
        let (resolver, _calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
        let caps = resolver.capabilities();
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine.link(&script, request(7001, caps.clone()))
        }))
        .expect("no unwind");
        assert_internal_failure(&first);
        let first_submits = sink.submits();
        let first_acked = normalized_backend(sink.snapshot());

        // compile・別の operation_id の link・run_audited がそれぞれ成功する。
        let again = compile(&engine, "import \"a.tsg\"\n");
        let linked = engine
            .link(&again, request(7002, caps))
            .expect("次の link は Ok");
        let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(FakeClock::new());
        let mut context = tsumugi::EmbeddingContext::new(&engine);
        let run_request = tsumugi::EmbeddingRequest::new(
            BudgetConfig::standard(clock.as_ref()).expect("budget"),
            Arc::clone(&clock),
        )
        .expect("request")
        .with_execution_id(id(7003));
        let audited = engine.run_audited(&linked, &mut context, run_request);
        assert!(
            matches!(
                audited.outcome(),
                Some(tsumugi::EmbeddingOutcome::Completed { .. })
            ),
            "{:?}",
            audited.outcome().is_some()
        );
        observed.push((first_submits, first_acked));
    }
    assert_eq!(observed[0], observed[1], "tree と VM で一致");
}

/// LSP-AT-04: ふつうの経路（sink が panic しない）は変えない。既存の AIR-AT-01〜04・
/// `panic_after_started_closes_with_internal_failure_terminal`・`tests/audit_reentrancy.rs` が無改変で通ることに加え、
/// `Fail`・`Pending` が今までどおり `AuditFailed` であることをここでも確かめる
/// （本体 `ModuleSource` の panic は `panic_after_started_closes_with_internal_failure_terminal` が確かめる）。
#[test]
fn lsp_at_04_ordinary_paths_unchanged() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let (outcome, sink) = link_single_import_catching(backend, vec![Reply::Fail]);
        assert_eq!(
            audit_failed(outcome.expect("no unwind")),
            AuditFailure::Sink
        );
        assert_eq!(
            sink.submits(),
            2,
            "Started の Fail と emergency slot の Terminal"
        );

        let (outcome, sink) = link_single_import_catching(backend, vec![Reply::Pending]);
        assert_eq!(
            audit_failed(outcome.expect("no unwind")),
            AuditFailure::Sink
        );
        assert_eq!(sink.submits(), 1);
    }
}

// --- audit-import-resolver-deny（AID-AT-01〜05）: 拒否された import でも host-call triple を出す ---

/// 拒否の triple 1 組（`base` から 3 event）を検証する。`specifier` が `None` なら置かない。
fn assert_deny_triple(
    envelopes: &[AuditEnvelope],
    base: usize,
    call: u64,
    specifier: Option<&str>,
    importer: Option<&str>,
) {
    let AuditEvent::HostCallStarted {
        operation_id,
        call_id,
        function,
        request,
        request_bytes,
    } = &envelopes[base].event
    else {
        panic!("HostCallStarted のはず");
    };
    assert_eq!((*operation_id, *call_id), (call, call));
    assert_eq!(function, "resolve");
    assert_eq!(*request_bytes, 0);
    let mut want_args: Vec<String> = specifier.iter().map(|s| s.to_string()).collect();
    if specifier.is_some()
        && let Some(importer) = importer
    {
        want_args.push(importer.to_string());
    }
    assert_eq!(arguments_of(request), want_args);
    assert_eq!(omitted_body(&request.fields["body"]), 0);

    let AuditEvent::CapabilityDecision {
        operation_id,
        call_id,
        capability,
        action,
        resource,
        decision,
        rule_id,
    } = &envelopes[base + 1].event
    else {
        panic!("CapabilityDecision のはず");
    };
    assert_eq!((*operation_id, *call_id), (call, Some(call)));
    assert_eq!(capability, "module_resolver");
    assert_eq!(action, "import");
    assert_eq!(*decision, CapabilityDecisionKind::Deny);
    assert_eq!(rule_id, "deny-by-default");
    assert_eq!(utf8_of(&resource.fields["rule_id"]), "deny-by-default");
    match specifier {
        Some(specifier) => {
            assert_eq!(resource.fields.len(), 4);
            assert_eq!(utf8_of(&resource.fields["specifier"]), specifier);
        }
        None => {
            assert_eq!(resource.fields.len(), 3);
            assert!(!resource.fields.contains_key("specifier"));
        }
    }

    let AuditEvent::HostCallFinished {
        operation_id,
        call_id,
        outcome,
        response,
        response_bytes,
        error_code,
        effect_status,
    } = &envelopes[base + 2].event
    else {
        panic!("HostCallFinished のはず");
    };
    assert_eq!((*operation_id, *call_id), (call, call));
    assert_eq!(*outcome, HostCallOutcome::Denied);
    assert_eq!(*effect_status, EffectStatus::None);
    assert_eq!(error_code.as_deref(), Some("capability"));
    assert_eq!(*response_bytes, 0);
    assert_eq!(omitted_body(&response.fields["body"]), 0);
}

fn assert_denied_terminal(envelopes: &[AuditEnvelope], zero_usage: bool) {
    match terminal_of(envelopes) {
        AuditEvent::Terminal {
            outcome,
            import_graph_hash,
            usage,
            ..
        } => {
            assert_eq!(*outcome, TerminalOutcome::Denied);
            assert_eq!(*import_graph_hash, None);
            if zero_usage {
                assert_eq!(*usage, tsumugi::budget::BudgetUsage::default());
            }
        }
        other => panic!("Terminal のはず: {other:?}"),
    }
    assert_eq!(
        error_code_of(terminal_of(envelopes)),
        Some(("capability".to_string(), "capability".to_string()))
    );
}

fn deny_without_resolver(backend: Backend, text: &'static str) -> Vec<AuditEnvelope> {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, text);
    let result = engine.link(&script, request(5001, CapabilitySet::empty()));
    match result {
        Err(LinkError::Denied(_)) => {}
        other => panic!("Denied のはず: {other:?}"),
    }
    let envelopes = sink.snapshot();
    for (index, envelope) in envelopes.iter().enumerate() {
        assert_eq!(envelope.execution_id, id(5001));
        assert_eq!(envelope.sequence, index as u64);
    }
    envelopes
}

/// AID-AT-01: resolver 未 grant の拒否は、Started・拒否の triple・Terminal(Denied) の 5 件（tree と VM）。
#[test]
fn aid_at_01_resolver_not_granted_denial_stream() {
    let mut streams = Vec::new();
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let envelopes = deny_without_resolver(backend, "import \"a.tsg\"\nimport \"b.tsg\"\n");
        assert_eq!(envelopes.len(), 5);
        assert!(matches!(
            envelopes[0].event,
            AuditEvent::ExecutionStarted { .. }
        ));
        assert_deny_triple(&envelopes, 1, 0, Some("@default/a.tsg"), None);
        assert_denied_terminal(&envelopes, true);
        streams.push(envelopes);
    }
    // 先頭の specifier が malformed（絶対 path）なら、原文を置かず specifier が無い。
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let envelopes = deny_without_resolver(backend, "import \"/etc/secret.tsg\"\n");
        assert_eq!(envelopes.len(), 5);
        assert_deny_triple(&envelopes, 1, 0, None, None);
        assert_denied_terminal(&envelopes, true);
    }
    // tree と VM は Started の `backend` 以外 byte まで同じ。
    let mut vm = streams.pop().expect("vm");
    let tree = streams.pop().expect("tree");
    if let AuditEvent::ExecutionStarted { backend, .. } = &mut vm[0].event {
        *backend = Backend::TreeWalk;
    }
    assert_eq!(tree, vm);
}

/// AID-AT-02: mount 未登録の拒否。(a) 最初の resolve より前は 5 件、(b) resolve の後は 8 件。
#[test]
fn aid_at_02_unregistered_mount_denial_stream() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);

        // (a) 最初の resolve より前。resolver は 0 回。
        let (resolver, calls) = ScriptResolver::from_sources(&[]);
        let resolver = resolver.with_known_mounts(&["default"]);
        let script = compile(&engine, "import \"@nomount/a.tsg\"\n");
        let result = engine.link(&script, request(6001, resolver.capabilities()));
        assert!(matches!(result, Err(LinkError::Denied(_))), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let envelopes: Vec<_> = sink
            .snapshot()
            .into_iter()
            .filter(|e| e.execution_id == id(6001))
            .collect();
        assert_eq!(envelopes.len(), 5);
        assert_deny_triple(&envelopes, 1, 0, Some("@nomount/a.tsg"), None);
        assert_denied_terminal(&envelopes, false);

        // (b) resolve の後。resolver は 1 回。拒否の triple は許可の triple の次の番号。
        let (resolver, calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
        let resolver = resolver.with_known_mounts(&["default"]);
        let script = compile(&engine, "import \"a.tsg\"\nimport \"@nomount/b.tsg\"\n");
        let result = engine.link(&script, request(6002, resolver.capabilities()));
        assert!(matches!(result, Err(LinkError::Denied(_))), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let envelopes: Vec<_> = sink
            .snapshot()
            .into_iter()
            .filter(|e| e.execution_id == id(6002))
            .collect();
        assert_eq!(envelopes.len(), 8);
        assert!(matches!(
            &envelopes[2].event,
            AuditEvent::CapabilityDecision {
                decision: CapabilityDecisionKind::Allow,
                ..
            }
        ));
        // importer は root なので arguments は要素 1 個。
        assert_deny_triple(&envelopes, 4, 1, Some("@nomount/b.tsg"), None);
        assert_denied_terminal(&envelopes, false);
    }
}

/// AID-AT-03: stream を開かない link（import 0 件・step 0 の cancel・malformed な specifier の `Resolve`）。
#[test]
fn aid_at_03_links_that_still_do_not_open_a_stream() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);

        // import 0 件（resolver 未 grant でも Denied にならない）。
        let script = compile(&engine, "let x = 1\n");
        engine
            .link(&script, request(7001, CapabilitySet::empty()))
            .expect("link");

        // step 0 の cancel（import があり resolver 未 grant でも、拒否より前に Cancelled）。
        let script = compile(&engine, "import \"a.tsg\"\n");
        let token = tsumugi::budget::CancellationToken::new();
        token.cancel();
        let result = engine.link(
            &script,
            request(7002, CapabilitySet::empty()).with_cancellation(token),
        );
        assert!(matches!(result, Err(LinkError::Cancelled)), "{result:?}");

        // malformed な specifier（resolver を grant している）の `Resolve`。
        let (resolver, calls) = resolver_ab();
        let script = compile(&engine, "import \"/abs.tsg\"\n");
        let result = engine.link(&script, request(7003, resolver.capabilities()));
        assert!(matches!(result, Err(LinkError::Resolve(_))), "{result:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        assert_eq!(sink.len(), 0, "stream を開かない link は 1 件も送らない");
    }
}

fn deny_with_plan(
    backend: Backend,
    plan: Vec<Reply>,
) -> (Result<tsumugi::LinkedScript, LinkError>, Arc<PlanSink>) {
    let sink = PlanSink::new(plan);
    let engine = engine(backend, sink.clone() as Arc<dyn AuditSink>);
    let script = compile(&engine, "import \"a.tsg\"\n");
    let result = engine.link(&script, request(8001, CapabilitySet::empty()));
    (result, sink)
}

/// AID-AT-04: 拒否の link の監査の失敗は `Denied` ではなく `AuditFailed` を返す。
#[test]
fn aid_at_04_audit_failures_on_denial() {
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        // Started が Failed: 拒否の triple は submit しない（Started と emergency の Terminal の 2 回）。
        let (result, sink) = deny_with_plan(backend, vec![Reply::Fail]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert!(
            sink.snapshot()
                .iter()
                .all(|e| !matches!(e.event, AuditEvent::HostCallStarted { .. })),
            "拒否の triple は submit しない"
        );

        // Started が Pending: submit は 1 回だけ。
        let (result, sink) = deny_with_plan(backend, vec![Reply::Pending]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(sink.submits(), 1);

        // 拒否の triple の submit が Failed（Started(1) の後の 1 つ目の submit）。以後 submit しない。
        let (result, sink) = deny_with_plan(backend, vec![Reply::Ack, Reply::Fail]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(sink.snapshot().len(), 1, "Started だけ ack された");
        assert_eq!(sink.submits(), 2, "Failed の後の submit は 0 回");

        // 拒否の triple の submit が Pending。以後 submit しない。
        let (result, sink) = deny_with_plan(backend, vec![Reply::Ack, Reply::Pending]);
        assert_eq!(audit_failed(result), AuditFailure::Sink);
        assert_eq!(sink.submits(), 2, "Pending の後の submit は 0 回");
    }
}

// LFT-AT-04（既存の期待値を変えない）は、このファイルの AIR-AT-01〜04・AID-AT-01〜04・LSP-AT-01〜04・
// `panic_after_started_closes_with_internal_failure_terminal`、`src/main.rs` の AIR-AT-05・AID-AT-05、
// `tests/audit_reentrancy.rs` を無改変で通すことで確かめる（audit-link-failed-terminal）。

/// `max_events: 2` の Engine（Started は入るが、triple の reserve が通らない。audit-link-failed-terminal）。
fn small_budget_engine(backend: Backend, sink: Arc<dyn AuditSink>) -> EmbeddingEngine {
    engine_with_max_events(backend, sink, 2)
}

/// 監査の event 数の上限だけを差し替えた Engine。
fn engine_with_max_events(
    backend: Backend,
    sink: Arc<dyn AuditSink>,
    max_events: u64,
) -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(sink)
        .audit_budget_for_test(tsumugi::audit::AuditBudget {
            max_events,
            ..tsumugi::audit::AuditBudget::default()
        })
        .build()
        .expect("engine")
}

const SINGLE_IMPORT: &str = "import \"a.tsg\"\n";

/// LFT-AT-01: Started の ack の後の、sink 側でない監査の失敗（§11 の予算の超過）では、emergency slot の
/// `Terminal(AuditFailure)` を journal に append して sink へ 1 回送ってから `AuditFailed` を返す。
/// (b) その閉じる Terminal の submit で sink が panic すると `InternalFailure` になる。
#[test]
fn lft_at_01_non_sink_failure_sends_audit_failure_terminal() {
    let mut observed = Vec::new();
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = small_budget_engine(backend, sink.clone() as Arc<dyn AuditSink>);
        let script = compile(&engine, SINGLE_IMPORT);
        let (resolver, _calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
        let result = engine.link(&script, request(9101, resolver.capabilities()));
        assert_eq!(audit_failed(result), AuditFailure::BudgetExceeded);
        let stream: Vec<_> = sink
            .snapshot()
            .into_iter()
            .filter(|e| e.execution_id == id(9101))
            .collect();
        assert_eq!(stream.len(), 2, "Started と Terminal の 2 件: {stream:?}");
        assert_eq!(stream[0].sequence, 0);
        assert!(matches!(
            stream[0].event,
            AuditEvent::ExecutionStarted { .. }
        ));
        assert_eq!(stream[1].sequence, 1);
        match &stream[1].event {
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                error: None,
                import_graph_hash: None,
                usage,
                ..
            } => {
                // link の台帳の値（root source と root の AST node の課金を含む）。
                assert_eq!(usage.committed.source_count, 1);
                assert_eq!(usage.committed.source_bytes, SINGLE_IMPORT.len() as u64);
                assert!(
                    usage.committed.fuel > 0,
                    "root の AST node の課金: {usage:?}"
                );
            }
            other => panic!("Terminal(AuditFailure) のはず: {other:?}"),
        }
        let terminals = stream
            .iter()
            .filter(|e| matches!(e.event, AuditEvent::Terminal { .. }))
            .count();
        assert_eq!(terminals, 1, "Terminal は 1 件だけ");

        // (b) 閉じる Terminal の submit（2 回目）で sink が panic する。
        let panic_sink = PlanSink::new(vec![Reply::Ack, Reply::Panic]);
        let engine = small_budget_engine(backend, panic_sink.clone() as Arc<dyn AuditSink>);
        let script = compile(&engine, SINGLE_IMPORT);
        let (resolver, _calls) = ScriptResolver::from_sources(&[("@default/a.tsg", A_SRC)]);
        let caps = resolver.capabilities();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine.link(&script, request(9102, caps))
        }));
        let panicked = outcome.expect("unwind が Engine::link の外へ出ない");
        assert_internal_failure(&panicked);
        assert_eq!(
            panic_sink.submits(),
            2,
            "Started と閉じる Terminal の 2 回（再送・再生成しない）"
        );

        observed.push((normalized_backend(stream), panic_sink.snapshot().len()));
    }
    assert_eq!(observed[0], observed[1], "tree と VM で一致");
}

/// HCR-AT-04 (d)（audit-handle-close-reserve）: import のある link の stream の triple（開いた call が無い）は、
/// 閉じる event の予約を journal に置いても、監査の event 数が尽きる境界が変わらない。予算が尽きた link は
/// 残った列の後に `Terminal(AuditFailure)` が付く。
#[test]
fn hcr_at_04_link_triples_keep_budget_boundary() {
    use audit_prefix::{assert_triples_contiguous, cut_prefix, kinds};
    for backend in [Backend::TreeWalk, Backend::VmExperimental] {
        let full = kinds(&link_success_stream(backend));
        let first = full.iter().position(|k| *k == "HostCallStarted").unwrap();
        let mut completed = 0;
        for max_events in (first as u64 + 1)..=(full.len() as u64 + 1) {
            let sink = Arc::new(InMemoryAuditSink::new());
            let engine =
                engine_with_max_events(backend, sink.clone() as Arc<dyn AuditSink>, max_events);
            let script = compile(&engine, ROOT);
            let (resolver, _calls) = resolver_ab();
            let result = engine.link(&script, request(9201, resolver.capabilities()));
            let envelopes = sink.snapshot();
            let got = kinds(&envelopes);
            assert_triples_contiguous(&got);
            match cut_prefix(&full, max_events) {
                Some(mut expected) => {
                    assert_eq!(audit_failed(result), AuditFailure::BudgetExceeded);
                    expected.push("Terminal");
                    assert_eq!(got, expected, "max_events {max_events}");
                    assert!(matches!(
                        envelopes.last().unwrap().event,
                        AuditEvent::Terminal {
                            outcome: TerminalOutcome::AuditFailure,
                            ..
                        }
                    ));
                }
                None => {
                    assert!(result.is_ok());
                    assert_eq!(got, full, "max_events {max_events}");
                    completed += 1;
                }
            }
        }
        assert_eq!(completed, 2, "正常に終わる値まで流した");
    }
}
