//! audit-strict-cbor-c4 の統合テスト（SC-AT-16・18・19・20）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §7.2・§11 と、§14「audit-strict-cbor-c4 実装スライス」。
//! 通常 event の 60 KiB 縮退（Body → Path → Identifier）と、Terminal の `Emergency` への置き換えを、
//! 公開の入口（`run_audited`）から確かめる。SC-AT-17 の「全部縮退しても超える event」は公開の入口から
//! 作れないため `src/audit.rs` の unit test で確かめる。tree と VM の一致は `tests/vm_parity.rs`。

use std::collections::BTreeSet;
use std::num::NonZeroU128;
use std::sync::Arc;

use tsumugi::{
    AuditDirection, AuditEnvelope, AuditErrorPayload, AuditEvent, AuditField, AuditFieldKey,
    AuditSink, AuditValue, BudgetConfig, CapabilitySet, CompileOptions, EmbeddingContext,
    EmbeddingEngine, EmbeddingRequest, ExecutionId, FakeClock, FilesystemCapability,
    FilesystemRoot, FsOperation, InMemoryAuditSink, LinkRequest, MonotonicClock, MountName,
    OsDirectoryHandle, RedactionMode, RedactionPolicy, Source, SourceId, SymlinkPolicy,
};

const KIB: usize = 1024;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut path = std::env::temp_dir();
    path.push(format!("tsg-audit-shrink-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

fn rw_capabilities(base: &std::path::Path) -> CapabilitySet {
    let pid = NonZeroU128::new(1).expect("non-zero");
    let ops: BTreeSet<FsOperation> = [FsOperation::Read, FsOperation::Write, FsOperation::Create]
        .into_iter()
        .collect();
    let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let root = FilesystemRoot::new(
        MountName::new("data").expect("mount"),
        pid,
        ops,
        SymlinkPolicy::DenyAll,
        Arc::new(handle),
    )
    .expect("root");
    CapabilitySet::builder()
        .filesystem(FilesystemCapability::new(vec![root]).expect("fs"))
        .expect("grant")
        .build()
}

/// 公開の入口で 1 回実行して、sink が受け取った envelope 列を返す。
fn run(
    source: &str,
    policy: Option<RedactionPolicy>,
    base: &std::path::Path,
    id: u128,
) -> Vec<AuditEnvelope> {
    let sink = Arc::new(InMemoryAuditSink::new());
    let mut builder = EmbeddingEngine::builder().audit_sink(sink.clone() as Arc<dyn AuditSink>);
    if let Some(policy) = policy {
        builder = builder.audit_redaction_policy_for_test(policy);
    }
    let engine = builder.build().expect("build");
    let script = engine
        .compile(
            Source::new(SourceId::new("m").expect("id"), source),
            &CompileOptions {
                retain_source: true,
            },
        )
        .expect("compile");
    let clock = FakeClock::new();
    let link = LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        CapabilitySet::empty(),
        BudgetConfig::standard(&clock).expect("budget"),
    );
    let linked = engine.link(&script, link).expect("link");
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let request = EmbeddingRequest::new(BudgetConfig::standard(clock.as_ref()).expect("b"), clock)
        .expect("request")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
        .with_capabilities(rw_capabilities(base));
    let mut ctx = EmbeddingContext::new(&engine);
    let _ = engine.run_audited(&linked, &mut ctx, request);
    sink.snapshot()
}

fn reveal_policy(limit: u64) -> RedactionPolicy {
    let key = |op: &str, direction, field: &str| AuditFieldKey {
        operation: op.to_string(),
        direction,
        field: field.to_string(),
    };
    RedactionPolicy {
        body_mode: RedactionMode::Reveal,
        reveal_body_fields: [
            key("write_file", AuditDirection::Request, "1"),
            key("read_file", AuditDirection::Response, "body"),
        ]
        .into_iter()
        .collect(),
        max_revealed_body_bytes: limit,
        ..RedactionPolicy::default()
    }
}

/// 通常 event の envelope の「上限値」（sequence を 9 byte とみなす）は実長以上なので、実長で見ても
/// 60 KiB 以下であればよい。実長は debug 表示では測れないため、sink が受けた batch を journal の
/// 検査（`append_normal` の 60 KiB）が通ったこと、すなわち envelope が揃って届いたことで確かめる。
fn body_fields(envelopes: &[AuditEnvelope]) -> Vec<&AuditField> {
    fn walk<'a>(field: &'a AuditField, out: &mut Vec<&'a AuditField>) {
        out.push(field);
        if let AuditField::Revealed { value, .. } = field {
            match value {
                AuditValue::Scalar(_) => {}
                AuditValue::Sequence(items) => items.iter().for_each(|f| walk(f, out)),
                AuditValue::Object(map) => map.values().for_each(|f| walk(f, out)),
            }
        }
    }
    let mut out = Vec::new();
    for env in envelopes {
        let payload = match &env.event {
            AuditEvent::CapabilityDecision { resource, .. } => resource,
            AuditEvent::HostCallStarted { request, .. } => request,
            AuditEvent::HostCallFinished { response, .. } => response,
            _ => continue,
        };
        payload.fields.values().for_each(|f| walk(f, &mut out));
    }
    out
}

const READ_SOURCE: &str = "let c = read_file(\"@data/big.txt\")\n";

/// SC-AT-16: Reveal で 60 KiB を超える Body を持つ event が、Body の `Omitted` 化で収まり、
/// `original_bytes` は保持される。run は成功し、Terminal まで届く。
#[test]
fn sc_at_16_oversize_body_is_omitted_and_keeps_original_bytes() {
    let base = temp_dir("at16");
    let body_len = 70 * KIB;
    std::fs::write(base.join("big.txt"), "a".repeat(body_len)).expect("write");
    let envelopes = run(READ_SOURCE, Some(reveal_policy(1024 * 1024)), &base, 16);
    let omitted_body: Vec<u64> = body_fields(&envelopes)
        .into_iter()
        .filter_map(|f| match f {
            AuditField::Omitted {
                class: tsumugi::AuditFieldClass::Body,
                original_bytes,
            } => Some(*original_bytes),
            _ => None,
        })
        .collect();
    assert!(
        omitted_body.iter().any(|b| *b > body_len as u64),
        "60 KiB 超の Body は Omitted になり original_bytes を保つ: {omitted_body:?}"
    );
    assert!(
        !body_fields(&envelopes).iter().any(|f| matches!(
            f,
            AuditField::Revealed {
                class: tsumugi::AuditFieldClass::Body,
                ..
            }
        )),
        "超えた event の Body は Revealed のまま残らない"
    );
    assert!(matches!(
        envelopes.last().map(|e| &e.event),
        Some(AuditEvent::Terminal {
            outcome: tsumugi::TerminalOutcome::Completed,
            ..
        })
    ));
    let _ = std::fs::remove_dir_all(&base);
}

/// SC-AT-19: 60 KiB 以下の Body は縮退されず Reveal のまま（c3 時点と同じ）。
#[test]
fn sc_at_19_body_within_limit_is_not_shrunk() {
    let base = temp_dir("at19");
    std::fs::write(base.join("big.txt"), "a".repeat(40 * KIB)).expect("write");
    let envelopes = run(READ_SOURCE, Some(reveal_policy(1024 * 1024)), &base, 19);
    assert!(
        body_fields(&envelopes).iter().any(|f| matches!(
            f,
            AuditField::Revealed {
                class: tsumugi::AuditFieldClass::Body,
                ..
            }
        )),
        "40 KiB の Body は Reveal のまま"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// 長い関数名の連鎖で最後に runtime error を起こす script（`Full` が 60 KiB を超える）。
fn long_trace_source(name_len: usize, depth: usize) -> String {
    let name = |i: usize| format!("f{i:02}{}", "x".repeat(name_len - 3));
    let mut s = String::new();
    s.push_str(&format!(
        "fn {}()\n    return undefined_name\nend\n",
        name(depth)
    ));
    for i in (0..depth).rev() {
        s.push_str(&format!(
            "fn {}()\n    return {}()\nend\n",
            name(i),
            name(i + 1)
        ));
    }
    s.push_str(&format!("let r = {}()\n", name(0)));
    s
}

fn terminal_error(envelopes: &[AuditEnvelope]) -> Option<&AuditErrorPayload> {
    match &envelopes.last()?.event {
        AuditEvent::Terminal { error, .. } => error.as_ref(),
        _ => None,
    }
}

/// SC-AT-18: Terminal の `Full` が 60 KiB を超えると `Emergency` になり、`full_error_bytes` が
/// 置き換え前の `AuditError` の encoding 長（trace の関数名の総長以上）で、Terminal 全体が 4 KiB 以下。
#[test]
fn sc_at_18_oversize_terminal_becomes_emergency() {
    let base = temp_dir("at18");
    let source = long_trace_source(2500, 33);
    let envelopes = run(&source, None, &base, 18);
    match terminal_error(&envelopes) {
        Some(AuditErrorPayload::Emergency {
            code,
            message_id,
            full_error_bytes,
            full_error_sha256,
        }) => {
            assert!(code.len() <= 128 && message_id.len() <= 128);
            // trace は先頭 32 frame の関数名（各 2500 byte）を含むので 60 KiB を超える。
            assert!(*full_error_bytes > 60 * KIB as u64, "{full_error_bytes}");
            assert_ne!(*full_error_sha256, [0u8; 32]);
        }
        other => panic!("Emergency を期待: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// SC-AT-18 の対: 小さい error の Terminal は `Full` のまま。
#[test]
fn sc_at_19_small_terminal_stays_full() {
    let base = temp_dir("at19t");
    let envelopes = run("let x = undefined_name\n", None, &base, 20);
    assert!(matches!(
        terminal_error(&envelopes),
        Some(AuditErrorPayload::Full(_))
    ));
    let _ = std::fs::remove_dir_all(&base);
}

/// SC-AT-20: 同じ入力では縮退結果と envelope 列が 100 回一致する（§15.1）。
#[test]
fn sc_at_20_shrink_is_deterministic_over_100_runs() {
    let base = temp_dir("at20");
    std::fs::write(base.join("big.txt"), "a".repeat(70 * KIB)).expect("write");
    let semantic = |envelopes: &[AuditEnvelope]| -> Vec<(u64, String)> {
        envelopes
            .iter()
            .filter(|e| {
                matches!(
                    e.event,
                    AuditEvent::HostCallStarted { .. }
                        | AuditEvent::CapabilityDecision { .. }
                        | AuditEvent::HostCallFinished { .. }
                )
            })
            .map(|e| (e.sequence, format!("{:?}", e.event)))
            .collect()
    };
    let first = semantic(&run(READ_SOURCE, Some(reveal_policy(1 << 20)), &base, 21));
    assert!(!first.is_empty());
    for _ in 0..100 {
        let again = semantic(&run(READ_SOURCE, Some(reveal_policy(1 << 20)), &base, 21));
        assert_eq!(first, again);
    }
    let _ = std::fs::remove_dir_all(&base);
}
