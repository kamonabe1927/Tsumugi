//! Phase 6 R-1（redaction 本体、R-1a 粒度）の統合テスト。
//!
//! 設計正本は `docs/determinism-and-audit.md` §9（redaction policy）/ §9.1（field class / 型）/
//! §9.2（canonical encoding）、および §14「R-1 実装スライス」。filesystem は tree 唯一の host-call
//! 境界なので、`read_file` / `write_file` を監査 sink 付きで実行し、host-call payload が §9.1 の
//! `AuditField` ツリーへ redaction されること（Path は Allow で HmacSha256・Deny で Omitted、
//! body は Omitted、raw path/label は 1 byte も漏れない）を固定する。R-AT-01〜04・06・09 を担保する。
//!
//! R-AT-05（非破壊）は既存 `tests/audit_*.rs` の sequence/yield 位置/encoded 推定長の不変で担保し、
//! R-AT-07（Secret の compile-fail）/ R-AT-08（byte 計上の据え置き）は `src/audit.rs` の doctest /
//! unit test で担保する。crate root の公開型だけを使う。

use std::collections::BTreeSet;
use std::num::NonZeroU128;
use std::sync::Arc;

use tsumugi::{AuditDirection, AuditFieldKey, AuditScalar, AuditValue, RedactionMode};

#[path = "support/host_metadata.rs"]
mod host_metadata;
use tsumugi::{
    AuditEvent, AuditField, AuditFieldClass, AuditSink, BudgetConfig, CapabilityDecisionKind,
    CapabilitySet, CompileOptions, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome,
    EmbeddingRequest, ExecutionId, FakeClock, FilesystemCapability, FilesystemRoot, FsOperation,
    HostCallOutcome, InMemoryAuditSink, LinkRequest, MonotonicClock, MountName, OsDirectoryHandle,
    RedactionPolicy, SecretBytes, Source, SourceId, SymlinkPolicy,
};

/// SC-AT-11: 文字列 1 つ（n byte）の redaction 前の値 `Scalar(Utf8)` の §9.2 encoding の長さ
/// （audit-strict-cbor-c3）。`[0, [4, text]]` なので、array header と tag の 4 byte に text の
/// header（n < 24 は 1 byte、n < 256 は 2 byte）と n を足した値になる。
fn scalar_len(n: usize) -> u64 {
    let header = if n < 24 {
        1
    } else if n < 256 {
        2
    } else {
        3
    };
    (4 + header + n) as u64
}

// -----------------------------------------------------------------------------
// ヘルパ（audit_hostcall.rs と同形。test 間で private helper は共有できないため複製）
// -----------------------------------------------------------------------------

fn temp_dir(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut path = std::env::temp_dir();
    path.push(format!(
        "tsg-audit-redaction-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    path
}

/// mount `data` に指定 operation 群を grant した filesystem capability。
fn fs_with_ops(base: &std::path::Path, ops: &[FsOperation]) -> FilesystemCapability {
    let pid = NonZeroU128::new(1).expect("non-zero");
    let mut op_set = BTreeSet::new();
    for op in ops {
        op_set.insert(*op);
    }
    let mount = MountName::new("data").expect("mount");
    let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let root = FilesystemRoot::new(mount, pid, op_set, SymlinkPolicy::DenyAll, Arc::new(handle))
        .expect("root");
    FilesystemCapability::new(vec![root]).expect("fs")
}

fn fs_capabilities(fs: FilesystemCapability) -> CapabilitySet {
    CapabilitySet::builder()
        .filesystem(fs)
        .expect("grant filesystem")
        .build()
}

/// Read + Write + Create を grant した通常の rw capability。
fn rw_fs(base: &std::path::Path) -> FilesystemCapability {
    fs_with_ops(
        base,
        &[FsOperation::Read, FsOperation::Write, FsOperation::Create],
    )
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

fn link_request() -> LinkRequest {
    let clock = FakeClock::new();
    let budget = BudgetConfig::standard(&clock).expect("standard budget");
    LinkRequest::new(
        ExecutionId::new(1u128.try_into().expect("nonzero")),
        CapabilitySet::empty(),
        budget,
    )
}

fn run_request(id: u128, capabilities: CapabilitySet) -> EmbeddingRequest {
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    EmbeddingRequest::new(budget, clock)
        .expect("standard budget は同 domain")
        .with_execution_id(ExecutionId::new(id.try_into().expect("nonzero")))
        .with_capabilities(capabilities)
}

/// 既定 policy の監査付き engine を作る。
fn default_engine(sink: &Arc<InMemoryAuditSink>) -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build")
}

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

/// triple[1]（CapabilityDecision）の resource.path field を取り出す。
fn resource_path<'a>(triple: &[&'a AuditEvent]) -> &'a AuditField {
    match triple[1] {
        AuditEvent::CapabilityDecision { resource, .. } => resource
            .fields
            .get("path")
            .expect("resource に path field がある"),
        other => panic!("triple[1] は CapabilityDecision のはず: {other:?}"),
    }
}

/// ExecutionStarted の redaction_policy_id を取り出す。
fn redaction_policy_id(envelopes: &[tsumugi::AuditEnvelope]) -> String {
    match &envelopes[0].event {
        AuditEvent::ExecutionStarted {
            redaction_policy_id,
            ..
        } => redaction_policy_id.clone(),
        other => panic!("envelope[0] は ExecutionStarted のはず: {other:?}"),
    }
}

/// payload / error を Debug 出力した文字列へ needle が 1 度も現れないことを確認する。
///
/// Debug は redaction 後の構造を文字列化するため、raw path / canonical label がどこにも
/// 入っていないことを機械的に走査できる（§9.1 の「1 byte も漏れない」）。
fn assert_no_substring(envelopes: &[tsumugi::AuditEnvelope], needle: &str) {
    for env in envelopes {
        let dumped = format!("{:?}", env);
        assert!(
            !dumped.contains(needle),
            "payload に {needle:?} が漏れている: {dumped}"
        );
    }
}

// -----------------------------------------------------------------------------
// R-AT-01: Allow 時の Path（Success と HostError 両方）は HmacSha256（raw でない）
// -----------------------------------------------------------------------------

#[test]
fn r_at_01_allow_path_is_hmac_same_label_same_digest_different_differs() {
    let base = temp_dir("at01");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);

    // 同じ path を 2 回 write（same label → same digest）、別 path を 1 回 write（different）。
    let script = link_source(
        &engine,
        "m",
        "write_file(\"@data/a.txt\", \"hello\")\n\
         write_file(\"@data/a.txt\", \"world\")\n\
         write_file(\"@data/b.txt\", \"other\")\n",
    );
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(101, fs_capabilities(rw_fs(&base))),
    );
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    let envelopes = sink.snapshot();
    let hc = host_call_events(&envelopes);
    assert_eq!(hc.len(), 9, "3 write × 3 event");

    // 3 つの write の path field を取り出す。
    let digest = |triple: &[&AuditEvent]| -> [u8; 32] {
        match resource_path(triple) {
            AuditField::HmacSha256 {
                class: AuditFieldClass::Path,
                digest,
                original_bytes,
            } => {
                // original_bytes は canonical label "@data/a.txt" を値とする Scalar(Utf8) の encoding の長さ（15）。
                assert_eq!(*original_bytes, scalar_len("@data/a.txt".len()));
                *digest
            }
            other => panic!("Allow の Path は HmacSha256 のはず: {other:?}"),
        }
    };
    let d_a1 = digest(&hc[0..3]);
    let d_a2 = digest(&hc[3..6]);
    let d_b = digest(&hc[6..9]);

    assert_eq!(d_a1, d_a2, "同じ canonical label は同じ digest");
    assert_ne!(d_a1, d_b, "別 label（別 path）は別 digest");

    // raw path 文字列も canonical label 文字列も payload に現れない。
    assert_no_substring(&envelopes, "a.txt");
    assert_no_substring(&envelopes, "b.txt");
    assert_no_substring(&envelopes, "@data/a.txt");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_01_allow_host_error_path_is_still_hmac() {
    let base = temp_dir("at01he");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);

    // 存在しないファイルを read: route/認可（Read）は通り label 確定、その後 open が失敗して
    // HostError（Allow/HostError、fs_result は Err）。denial ではないので try で握る。
    let script = link_source(
        &engine,
        "m",
        "let ok = false\ntry\n    read_file(\"@data/missing.txt\")\ncatch e\n    ok = true\nend\n",
    );
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(102, fs_capabilities(rw_fs(&base))),
    );
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    let envelopes = sink.snapshot();
    let hc = host_call_events(&envelopes);
    assert_eq!(hc.len(), 3, "1 host call × 3 event");

    // outcome は HostError・decision は Allow。
    match hc[2] {
        AuditEvent::HostCallFinished { outcome, .. } => {
            assert_eq!(*outcome, HostCallOutcome::HostError);
        }
        other => panic!("{other:?}"),
    }
    match hc[1] {
        AuditEvent::CapabilityDecision { decision, .. } => {
            assert_eq!(*decision, CapabilityDecisionKind::Allow);
        }
        other => panic!("{other:?}"),
    }

    // host error でも Path は HmacSha256（label は失敗前に確定）。
    assert!(matches!(
        resource_path(&hc[0..3]),
        AuditField::HmacSha256 {
            class: AuditFieldClass::Path,
            ..
        }
    ));
    assert_no_substring(&envelopes, "missing.txt");

    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// R-AT-02: Deny 時の Path は Omitted{class:Path}、raw/label は非露出（4 経路）
// -----------------------------------------------------------------------------

/// Deny 1 件（host call 1 回）の script を走らせ、Path field が Omitted{class:Path} で、raw/label
/// が payload に出ないことを確認する共通ヘルパ。
fn assert_deny_path_omitted(
    id: u128,
    capabilities: CapabilitySet,
    script_text: &'static str,
    leak_needles: &[&str],
    expected_original_bytes: u64,
) {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);
    let script = link_source(&engine, "m", script_text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, run_request(id, capabilities));
    assert!(
        matches!(audited.outcome(), Some(EmbeddingOutcome::Completed { .. })),
        "denial は catch 可能なのでスクリプトは Completed: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    let hc = host_call_events(&envelopes);
    assert_eq!(hc.len(), 3, "Deny でも 3 event が揃う（§8 規則4）: {hc:?}");

    match hc[1] {
        AuditEvent::CapabilityDecision { decision, .. } => {
            assert_eq!(*decision, CapabilityDecisionKind::Deny, "decision は Deny");
        }
        other => panic!("{other:?}"),
    }
    match resource_path(&hc[0..3]) {
        AuditField::Omitted {
            class: AuditFieldClass::Path,
            original_bytes,
        } => {
            assert_eq!(
                *original_bytes, expected_original_bytes,
                "Deny の Path original_bytes は requested path 長（引数型エラーは 0）"
            );
        }
        other => panic!("Deny の Path は Omitted{{class:Path}} のはず: {other:?}"),
    }
    for needle in leak_needles {
        assert_no_substring(&envelopes, needle);
    }
}

#[test]
fn r_at_02a_deny_not_granted() {
    // (a) filesystem 未 grant。label 確定前の Deny。
    assert_deny_path_omitted(
        201,
        CapabilitySet::empty(),
        "let ok = false\ntry\n    read_file(\"@data/secret.txt\")\ncatch e\n    ok = true\nend\n",
        &["secret.txt", "@data/secret.txt"],
        scalar_len("@data/secret.txt".len()),
    );
}

#[test]
fn r_at_02b_deny_argument_path_error() {
    // (b) path lexical/argument エラー（絶対 path）。path 文字列はあるので original_bytes は長さ。
    // require_str は成功し、FilesystemTarget::parse が PathError::Absolute を返す経路。
    let base = temp_dir("at02b");
    assert_deny_path_omitted(
        202,
        fs_capabilities(rw_fs(&base)),
        "let ok = false\ntry\n    read_file(\"/etc/passwd\")\ncatch e\n    ok = true\nend\n",
        &["/etc/passwd", "passwd"],
        scalar_len("/etc/passwd".len()),
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_02b_deny_argument_type_error_is_zero_bytes() {
    // (b') 引数型エラー（require_str 失敗、path 文字列すら無い）。original_bytes は 0。
    let base = temp_dir("at02bt");
    assert_deny_path_omitted(
        203,
        fs_capabilities(rw_fs(&base)),
        "let ok = false\ntry\n    read_file(123)\ncatch e\n    ok = true\nend\n",
        &[],
        0,
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_02c_deny_mount_unregistered() {
    // (c) mount 未登録（@other は未登録）。provider 問い合わせ前の sandbox denial。
    let base = temp_dir("at02c");
    assert_deny_path_omitted(
        204,
        fs_capabilities(rw_fs(&base)),
        "let ok = false\ntry\n    read_file(\"@other/x.txt\")\ncatch e\n    ok = true\nend\n",
        &["@other/x.txt", "x.txt"],
        scalar_len("@other/x.txt".len()),
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_02c_deny_operation_not_granted() {
    // (c') operation 未 grant（Read だけ grant、write_file は Write 不足）。sandbox denial。
    let base = temp_dir("at02cop");
    assert_deny_path_omitted(
        205,
        fs_capabilities(fs_with_ops(&base, &[FsOperation::Read])),
        "let ok = false\ntry\n    write_file(\"@data/w.txt\", \"x\")\ncatch e\n    ok = true\nend\n",
        &["w.txt", "@data/w.txt"],
        scalar_len("@data/w.txt".len()),
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_02d_deny_upsert_create_missing_label_exists_but_omitted() {
    // (d) Upsert の Create 不足: Write は grant・Create 無し。fs_route（Write 代表 op）成功で
    // label が確定した「後」に filesystem_denied になる。decision は Deny なので label が
    // 手元にあっても Path は Omitted（§9.1 / R-AT-02d）。original_bytes は requested path 長
    // （label 長を漏らさない）。
    let base = temp_dir("at02d");
    assert_deny_path_omitted(
        206,
        fs_capabilities(fs_with_ops(&base, &[FsOperation::Read, FsOperation::Write])),
        "let ok = false\ntry\n    write_file(\"@data/c.txt\", \"x\")\ncatch e\n    ok = true\nend\n",
        &["c.txt", "@data/c.txt"],
        scalar_len("@data/c.txt".len()),
    );
    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// R-AT-03: body は Omitted{class:Body}、original_bytes は pre-redaction byte 長・prefix も残さない
// -----------------------------------------------------------------------------

#[test]
fn r_at_03_body_is_omitted_with_original_bytes() {
    let base = temp_dir("at03");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);

    // write する本文は canary（payload に 1 byte も残ってはいけない）。
    let script = link_source(
        &engine,
        "m",
        "write_file(\"@data/body.txt\", \"CANARYBODYSECRET\")\n",
    );
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(301, fs_capabilities(rw_fs(&base))),
    );
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));

    let envelopes = sink.snapshot();
    let hc = host_call_events(&envelopes);

    // request.body は Omitted{class:Body}、original_bytes は Scalar(Utf8) の encoding の長さ（§9.1）。
    match hc[0] {
        AuditEvent::HostCallStarted {
            request,
            request_bytes,
            ..
        } => {
            assert_eq!(
                *request_bytes, 16,
                "event の request_bytes は原本の byte 長のまま"
            );
            let body = request.fields.get("body").expect("request に body field");
            match body {
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    original_bytes,
                } => {
                    assert_eq!(
                        *original_bytes,
                        scalar_len(16),
                        "body は redaction 前の値の encoding の長さを保持"
                    );
                }
                other => panic!("request.body は Omitted{{class:Body}} のはず: {other:?}"),
            }
        }
        other => panic!("{other:?}"),
    }

    // 本文も、その prefix も payload に残らない。
    assert_no_substring(&envelopes, "CANARY");
    assert_no_substring(&envelopes, "CAN");

    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// R-AT-04: ExecutionStarted.redaction_policy_id が注入 policy_id をそのまま反映する
// -----------------------------------------------------------------------------

#[test]
fn r_at_04_default_policy_id_is_default_r1() {
    let base = temp_dir("at04d");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);
    let script = link_source(&engine, "m", "write_file(\"@data/p.txt\", \"x\")\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let _ = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(401, fs_capabilities(rw_fs(&base))),
    );

    let envelopes = sink.snapshot();
    assert_eq!(
        redaction_policy_id(&envelopes),
        "default-r1",
        "既定 policy の policy_id は default-r1（R-AT-04）"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_04_injected_policy_id_is_reflected_verbatim() {
    let base = temp_dir("at04i");
    let sink = Arc::new(InMemoryAuditSink::new());
    // 別 policy_id を注入する（test 専用 shim）。
    let policy = RedactionPolicy {
        policy_id: "custom-policy-xyz".to_string(),
        ..RedactionPolicy::default()
    };
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .audit_redaction_policy_for_test(policy)
        .build()
        .expect("build");

    let script = link_source(&engine, "m", "write_file(\"@data/p.txt\", \"x\")\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let _ = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(402, fs_capabilities(rw_fs(&base))),
    );

    let envelopes = sink.snapshot();
    assert_eq!(
        redaction_policy_id(&envelopes),
        "custom-policy-xyz",
        "注入 policy_id がそのまま反映される（R-AT-04）"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r_at_04_injected_hmac_key_changes_digest() {
    // 別 hmac_key を注入すると同じ label でも digest が変わる（§15.4）。
    let base = temp_dir("at04k");

    let digest_for_key = |key: Vec<u8>, id: u128| -> [u8; 32] {
        let sink = Arc::new(InMemoryAuditSink::new());
        let policy = RedactionPolicy {
            hmac_key: SecretBytes::new(key),
            ..RedactionPolicy::default()
        };
        let engine = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_redaction_policy_for_test(policy)
            .build()
            .expect("build");
        let script = link_source(&engine, "m", "write_file(\"@data/k.txt\", \"x\")\n");
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let _ = engine.run_audited(
            &linked,
            &mut ctx,
            run_request(id, fs_capabilities(rw_fs(&base))),
        );
        let envelopes = sink.snapshot();
        let hc = host_call_events(&envelopes);
        match resource_path(&hc[0..3]) {
            AuditField::HmacSha256 { digest, .. } => *digest,
            other => panic!("{other:?}"),
        }
    };

    let d1 = digest_for_key(b"key-one".to_vec(), 403);
    let d2 = digest_for_key(b"key-two".to_vec(), 404);
    assert_ne!(d1, d2, "別 hmac_key は別 Path digest（§15.4）");
    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// R-AT-06: 同 script・同 key・同 policy なら 100 回で redaction/envelope 列が一致する
// -----------------------------------------------------------------------------

#[test]
fn r_at_06_determinism_100_runs_identical() {
    let base = temp_dir("at06");

    let run_once = |id: u128| -> Vec<tsumugi::AuditEnvelope> {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = default_engine(&sink);
        let script = link_source(
            &engine,
            "m",
            "write_file(\"@data/det.txt\", \"payload\")\nlet c = read_file(\"@data/det.txt\")\n",
        );
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let _ = engine.run_audited(
            &linked,
            &mut ctx,
            run_request(id, fs_capabilities(rw_fs(&base))),
        );
        sink.snapshot()
    };

    // 比較対象は redaction 結果と envelope の semantic 列（sequence + event）。engine 内部の
    // clock identity（`deadline.clock_id`）だけは FakeClock を run ごとに作るため動くが、これは
    // audit semantic stream の一部ではない（§15.1 の正規化対象）。redaction（Path digest・
    // payload ツリー）と event 列が 100 回一致することを固定する。
    let semantic = |envelopes: &[tsumugi::AuditEnvelope]| -> Vec<(u64, String)> {
        envelopes
            .iter()
            .map(|e| (e.sequence, format!("{:?}", e.event)))
            .collect()
    };

    let baseline_env = run_once(600);
    let baseline = semantic(&baseline_env);
    let baseline_hc: Vec<String> = host_call_events(&baseline_env)
        .iter()
        .map(|e| format!("{e:?}"))
        .collect();
    assert!(!baseline_hc.is_empty());
    // ExecutionStarted の redaction_policy_id と deadline 以外は event に clock 依存が無い。
    // baseline の ExecutionStarted を除く全 event が clock-free であることを前提に比較する。

    for _ in 0..100 {
        let again_env = run_once(600);
        // host-call triple（redaction 本体）は完全一致。
        let again_hc: Vec<String> = host_call_events(&again_env)
            .iter()
            .map(|e| format!("{e:?}"))
            .collect();
        assert_eq!(
            baseline_hc, again_hc,
            "redaction（Path digest・payload）は 100 回一致（R-AT-06）"
        );
        // ExecutionStarted（clock_id を含む deadline）を除く semantic 列も一致。
        assert_eq!(
            &baseline[1..],
            &semantic(&again_env)[1..],
            "ExecutionStarted 以外の envelope semantic 列は 100 回一致（R-AT-06）"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// R-AT-09: Terminal/error payload は安定 code/message_id/位置だけで script 可視 message を含まない
// -----------------------------------------------------------------------------

#[test]
fn r_at_09_terminal_error_has_no_script_visible_message() {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);

    // 未捕捉 runtime error を起こす（0 除算）。error message の自由文は script 可視だが、
    // Terminal payload には安定 code / message_id / 位置だけが入り、自由文は入らない（§9.1）。
    let script = link_source(&engine, "m", "let x = 1 / 0\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, run_request(901, CapabilitySet::empty()));
    assert!(
        matches!(
            audited.outcome(),
            Some(EmbeddingOutcome::RuntimeError { .. })
        ),
        "0 除算は RuntimeError terminal: {:?}",
        audited.outcome()
    );

    let envelopes = sink.snapshot();
    // Terminal は末尾。error payload があることを確認する。
    let terminal = &envelopes.last().expect("non-empty").event;
    match terminal {
        AuditEvent::Terminal { error, .. } => {
            assert!(
                error.is_some(),
                "runtime error の Terminal は error payload を持つ"
            );
        }
        other => panic!("末尾は Terminal のはず: {other:?}"),
    }

    // script 可視の error message 自由文（日本語メッセージ）が payload に現れない。
    // tsumugi の 0 除算 message は「0 で除算」等の自由文。payload にはその自由文を載せない。
    assert_no_substring(&envelopes, "除算");
    assert_no_substring(&envelopes, "ゼロ");
}

// -----------------------------------------------------------------------------
// R-1b: body allow-list Reveal（R1b-AT-01〜05・07）。allow-list 入り policy は test shim で注入する。
// -----------------------------------------------------------------------------

fn body_key(op: &str, direction: AuditDirection, field: &str) -> AuditFieldKey {
    AuditFieldKey {
        operation: op.to_string(),
        direction,
        field: field.to_string(),
    }
}

fn reveal_policy(keys: Vec<AuditFieldKey>, max: u64) -> RedactionPolicy {
    RedactionPolicy {
        body_mode: RedactionMode::Reveal,
        reveal_body_fields: keys.into_iter().collect(),
        max_revealed_body_bytes: max,
        ..RedactionPolicy::default()
    }
}

/// `policy` を注入して script を実行し、host-call 3 event 列と全 envelope を返す。
fn run_with_policy(
    policy: RedactionPolicy,
    id: u128,
    text: &'static str,
    base: &std::path::Path,
) -> Vec<tsumugi::AuditEnvelope> {
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .audit_redaction_policy_for_test(policy)
        .build()
        .expect("build");
    let script = link_source(&engine, "m", text);
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(
        &linked,
        &mut ctx,
        run_request(id, fs_capabilities(rw_fs(base))),
    );
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));
    sink.snapshot()
}

fn utf8(s: &str) -> AuditValue {
    AuditValue::Scalar(AuditScalar::Utf8(s.to_string()))
}

/// write_file の (request.body, arguments[1]) と read_file の response.body を取り出す。
fn write_bodies(envelopes: &[tsumugi::AuditEnvelope]) -> (AuditField, AuditField) {
    let hc = host_call_events(envelopes);
    match hc[0] {
        AuditEvent::HostCallStarted { request, .. } => {
            let body = request.fields.get("body").expect("body").clone();
            let args = match request.fields.get("arguments").expect("arguments") {
                AuditField::Revealed {
                    value: AuditValue::Sequence(items),
                    ..
                } => items.clone(),
                other => panic!("{other:?}"),
            };
            (body, args[1].clone())
        }
        other => panic!("{other:?}"),
    }
}

fn response_body(envelopes: &[tsumugi::AuditEnvelope], triple_index: usize) -> AuditField {
    let hc = host_call_events(envelopes);
    match hc[triple_index * 3 + 2] {
        AuditEvent::HostCallFinished { response, .. } => {
            response.fields.get("body").expect("body").clone()
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn r1b_at_01_allow_listed_body_within_limit_is_revealed() {
    let base = temp_dir("r1b01");
    let policy = reveal_policy(
        vec![
            body_key("write_file", AuditDirection::Request, "body"),
            body_key("write_file", AuditDirection::Request, "1"),
            body_key("read_file", AuditDirection::Response, "body"),
        ],
        16,
    );
    let envelopes = run_with_policy(
        policy,
        1101,
        "write_file(\"@data/b.txt\", \"HELLO-BODY\")\nlet c = read_file(\"@data/b.txt\")\n",
        &base,
    );
    let revealed = AuditField::Revealed {
        class: AuditFieldClass::Body,
        value: utf8("HELLO-BODY"),
        original_bytes: scalar_len(10),
    };
    let (req_body, arg1) = write_bodies(&envelopes);
    assert_eq!(req_body, revealed);
    assert_eq!(arg1, revealed);
    assert_eq!(response_body(&envelopes, 1), revealed);
    // write の response は body を持たない（Omitted のまま）。
    assert!(matches!(
        response_body(&envelopes, 0),
        AuditField::Omitted {
            class: AuditFieldClass::Body,
            original_bytes: 0
        }
    ));
    // path は allow-list と無関係に HMAC のまま、raw path は漏れない。
    assert!(matches!(
        resource_path(&host_call_events(&envelopes)[0..3]),
        AuditField::HmacSha256 { .. }
    ));
    assert_no_substring(&envelopes, "b.txt");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_at_02_over_limit_body_is_omitted_without_prefix() {
    let base = temp_dir("r1b02");
    let policy = reveal_policy(
        vec![
            body_key("write_file", AuditDirection::Request, "body"),
            body_key("write_file", AuditDirection::Request, "1"),
        ],
        // "CANARYBODY" は 10 byte で、redaction 前の値の encoding は 15 byte（CBOR header 込み）。
        // 上限は header 込みの original_bytes と比べる（SC-AT-13）ので 14 は超過。
        scalar_len(10) - 1,
    );
    let envelopes = run_with_policy(
        policy,
        1102,
        "write_file(\"@data/o.txt\", \"CANARYBODY\")\n",
        &base,
    );
    let omitted = AuditField::Omitted {
        class: AuditFieldClass::Body,
        original_bytes: scalar_len(10),
    };
    let (req_body, arg1) = write_bodies(&envelopes);
    assert_eq!(req_body, omitted);
    assert_eq!(arg1, omitted);
    assert_no_substring(&envelopes, "CAN");
    let _ = std::fs::remove_dir_all(&base);
}

/// SC-AT-13: 上限と等しい（CBOR header 込みの）body は Reveal され、1 byte 超えると全体 Omitted。
#[test]
fn r1b_at_02b_limit_boundary_is_shifted_by_cbor_header() {
    // SC-AT-13（統合）。canary は 100 回一致の確かめ（SC-AT-14）が r1b_at_07 と r_at_06 にある。
    let base = temp_dir("r1b02b");
    let keys = || {
        vec![
            body_key("write_file", AuditDirection::Request, "body"),
            body_key("write_file", AuditDirection::Request, "1"),
        ]
    };
    // "BOUNDARY10" は 10 byte。value の encoding は 15 byte。
    let script = "write_file(\"@data/e.txt\", \"BOUNDARY10\")\n";
    let at = run_with_policy(reveal_policy(keys(), scalar_len(10)), 1120, script, &base);
    let (req_body, _) = write_bodies(&at);
    assert!(
        matches!(req_body, AuditField::Revealed { original_bytes, .. } if original_bytes == scalar_len(10)),
        "上限と等しければ Reveal: {req_body:?}"
    );
    let over = run_with_policy(
        reveal_policy(keys(), scalar_len(10) - 1),
        1121,
        script,
        &base,
    );
    let (req_body, _) = write_bodies(&over);
    assert!(matches!(req_body, AuditField::Omitted { .. }));
    assert_no_substring(&over, "BOUNDARY");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_at_03_key_mismatch_is_omitted() {
    let base = temp_dir("r1b03");
    // direction 違い・field 違い・operation 違いのいずれも一致しない。
    let policy = reveal_policy(
        vec![
            body_key("write_file", AuditDirection::Response, "body"),
            body_key("write_file", AuditDirection::Request, "0"),
            body_key("append_file", AuditDirection::Request, "body"),
            body_key("append_file", AuditDirection::Request, "1"),
        ],
        100,
    );
    let envelopes = run_with_policy(
        policy,
        1103,
        "write_file(\"@data/m.txt\", \"MISMATCH\")\n",
        &base,
    );
    let (req_body, arg1) = write_bodies(&envelopes);
    for f in [req_body, arg1] {
        assert!(matches!(
            f,
            AuditField::Omitted {
                class: AuditFieldClass::Body,
                original_bytes: 13 // scalar_len("MISMATCH".len())
            }
        ));
    }
    assert_no_substring(&envelopes, "MISMATCH");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_at_04_path_argument_zero_is_never_body_revealed() {
    let base = temp_dir("r1b04");
    let policy = reveal_policy(
        vec![
            body_key("write_file", AuditDirection::Request, "0"),
            body_key("write_file", AuditDirection::Request, "1"),
        ],
        100,
    );
    let envelopes = run_with_policy(policy, 1104, "write_file(\"@data/p0.txt\", \"X\")\n", &base);
    let hc = host_call_events(&envelopes);
    match hc[0] {
        AuditEvent::HostCallStarted { request, .. } => match request.fields.get("arguments") {
            Some(AuditField::Revealed {
                value: AuditValue::Sequence(items),
                ..
            }) => {
                assert!(matches!(
                    items[0],
                    AuditField::Omitted {
                        class: AuditFieldClass::Path,
                        ..
                    }
                ));
                assert!(matches!(items[1], AuditField::Revealed { .. }));
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    assert_no_substring(&envelopes, "p0.txt");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_at_05_non_reveal_body_mode_never_reveals() {
    let base = temp_dir("r1b05");
    for (i, mode) in [RedactionMode::Omit, RedactionMode::HmacSha256]
        .into_iter()
        .enumerate()
    {
        let policy = RedactionPolicy {
            body_mode: mode,
            ..reveal_policy(
                vec![
                    body_key("write_file", AuditDirection::Request, "body"),
                    body_key("write_file", AuditDirection::Request, "1"),
                ],
                100,
            )
        };
        let envelopes = run_with_policy(
            policy,
            1105 + i as u128,
            "write_file(\"@data/n.txt\", \"NOREVEAL\")\n",
            &base,
        );
        assert_no_substring(&envelopes, "NOREVEAL");
        let (req_body, _) = write_bodies(&envelopes);
        assert!(matches!(req_body, AuditField::Omitted { .. }));
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_read_lines_response_reveals_each_line_in_order() {
    let base = temp_dir("r1bl");
    let policy = reveal_policy(
        vec![body_key("read_lines", AuditDirection::Response, "body")],
        100,
    );
    let envelopes = run_with_policy(
        policy,
        1107,
        "write_file(\"@data/l.txt\", \"a\\nbc\")\nlet c = read_lines(\"@data/l.txt\")\n",
        &base,
    );
    match response_body(&envelopes, 1) {
        AuditField::Revealed {
            class: AuditFieldClass::Body,
            value: AuditValue::Sequence(items),
            // 各行を Revealed とした Sequence の encoding の長さ（"a" は 6、"bc" は 7 byte の値）。
            original_bytes: 26,
        } => {
            let texts: Vec<_> = items
                .iter()
                .map(|f| match f {
                    AuditField::Revealed {
                        value: AuditValue::Scalar(AuditScalar::Utf8(t)),
                        ..
                    } => t.clone(),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(texts, vec!["a".to_string(), "bc".to_string()]);
        }
        other => panic!("read_lines response は行ごとの Sequence のはず: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn r1b_at_07_determinism_100_runs_identical_with_reveal() {
    let base = temp_dir("r1b07");
    let run_once = || -> Vec<(u64, String)> {
        let policy = reveal_policy(
            vec![
                body_key("write_file", AuditDirection::Request, "body"),
                body_key("read_file", AuditDirection::Response, "body"),
            ],
            64,
        );
        let envelopes = run_with_policy(
            policy,
            1108,
            "write_file(\"@data/d.txt\", \"det\")\nlet c = read_file(\"@data/d.txt\")\n",
            &base,
        );
        envelopes
            .iter()
            .skip(1) // ExecutionStarted は FakeClock の clock_id が run ごとに動く
            .map(|e| (e.sequence, format!("{:?}", e.event)))
            .collect()
    };
    let baseline = run_once();
    assert!(baseline.iter().any(|(_, e)| e.contains("Revealed")));
    for _ in 0..100 {
        assert_eq!(
            baseline,
            run_once(),
            "Reveal 結果は 100 回一致（R1b-AT-07）"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// audit-fs-builtin-scope（AFS-AT-04）: list_dir と metadata 系の response body の Reveal の境界
// -----------------------------------------------------------------------------

#[test]
fn afs_at_04_list_dir_and_is_file_response_body_follow_allow_list() {
    let base = temp_dir("afs04");
    std::fs::write(base.join("aa"), "1").expect("write");
    std::fs::write(base.join("bbb"), "2").expect("write");
    let run = |limit: u64, id: u128| -> Vec<(String, AuditField)> {
        let sink = Arc::new(InMemoryAuditSink::new());
        let key = |op: &str| AuditFieldKey {
            operation: op.to_string(),
            direction: AuditDirection::Response,
            field: "body".to_string(),
        };
        let policy = RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: [key("list_dir"), key("is_file")].into_iter().collect(),
            max_revealed_body_bytes: limit,
            ..RedactionPolicy::default()
        };
        let engine = EmbeddingEngine::builder()
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_redaction_policy_for_test(policy)
            .build()
            .expect("build");
        let script = link_source(
            &engine,
            "m",
            "let l = list_dir(\"@data\")\nlet f = is_file(\"@data/aa\")\n",
        );
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let caps = fs_capabilities(fs_with_ops(
            &base,
            &[FsOperation::Metadata, FsOperation::List],
        ));
        let _ = engine.run_audited(&linked, &mut ctx, run_request(id, caps));
        let envelopes = sink.snapshot();
        envelopes
            .iter()
            .filter_map(|e| match &e.event {
                AuditEvent::HostCallFinished { response, .. } => {
                    Some(("finished".to_string(), response.fields["body"].clone()))
                }
                _ => None,
            })
            .collect()
    };
    // 十分な上限: どちらも Revealed。list_dir は Sequence、is_file は Bool の scalar。
    let roomy = run(1000, 501);
    assert_eq!(roomy.len(), 2);
    let (list_len, bool_len) = match (&roomy[0].1, &roomy[1].1) {
        (
            AuditField::Revealed {
                value: AuditValue::Sequence(items),
                original_bytes: l,
                ..
            },
            AuditField::Revealed {
                value: AuditValue::Scalar(AuditScalar::Bool(true)),
                original_bytes: b,
                ..
            },
        ) => {
            assert_eq!(items.len(), 2);
            (*l, *b)
        }
        other => panic!("{other:?}"),
    };
    // 上限が original_bytes と等しければ Revealed、1 小さければ Omitted。
    let at_list = run(list_len.max(bool_len), 502);
    assert!(matches!(at_list[0].1, AuditField::Revealed { .. }));
    let below = run(bool_len - 1, 503);
    for (_, field) in &below {
        assert!(matches!(field, AuditField::Omitted { .. }), "{field:?}");
    }
    assert!(matches!(
        below[1].1,
        AuditField::Omitted {
            original_bytes, ..
        } if original_bytes == bool_len
    ));
    // 既定 policy では Omitted（original_bytes は同じ）。
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = default_engine(&sink);
    let script = link_source(&engine, "m", "let f = is_file(\"@data/aa\")\n");
    let linked = engine.link(&script, link_request()).expect("link");
    let mut ctx = EmbeddingContext::new(&engine);
    let caps = fs_capabilities(fs_with_ops(&base, &[FsOperation::Metadata]));
    let _ = engine.run_audited(&linked, &mut ctx, run_request(504, caps));
    let envelopes = sink.snapshot();
    let omitted = envelopes.iter().find_map(|e| match &e.event {
        AuditEvent::HostCallFinished { response, .. } => Some(response.fields["body"].clone()),
        _ => None,
    });
    assert_eq!(
        omitted,
        Some(AuditField::Omitted {
            class: AuditFieldClass::Body,
            original_bytes: bool_len
        })
    );
    let _ = std::fs::remove_dir_all(&base);
}

// -----------------------------------------------------------------------------
// audit-host-boundary-scope（AHB-AT-04）: print / input / now / exit の payload の形と既定の Omitted・allow-list の
// Revealed（spec の確かめ方どおり本ファイルに置く。AHB-AT-01..03 は tests/audit_hostcall.rs、AHB-AT-05 は
// tests/vm_parity.rs）。`env` の response body と Secret class の env の値の非露出は判断 Q1 = A（PR #700）で
// fix-env-key-audit-bytes の受入基準へ移した。
// -----------------------------------------------------------------------------

mod ahb_at_04 {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};
    use tsumugi::capability::{FixedClock, InputLine};
    use tsumugi::{
        AdapterError, AuditEnvelope, AuditPayload, Backend, EngineConfig, Input, LanguageRevision,
        Output, ProcessExit,
    };

    const NOW_SECS: u64 = 1_700_000_000;
    const BACKENDS: [Backend; 2] = [Backend::TreeWalk, Backend::VmExperimental];

    fn pid() -> NonZeroU128 {
        NonZeroU128::new(5).expect("non-zero")
    }

    struct Capture(Mutex<Vec<u8>>);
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

    /// stdout・stdin・clock・exit の 4 つをすべて grant する。
    fn caps() -> CapabilitySet {
        let clock = FixedClock::new(
            pid(),
            SystemTime::UNIX_EPOCH + Duration::from_secs(NOW_SECS),
        );
        CapabilitySet::builder()
            .stdout(Arc::new(Capture(Mutex::new(Vec::new()))) as Arc<dyn Output>)
            .expect("stdout")
            .stdin(Arc::new(Lines(Mutex::new(vec!["abcdef".to_string()]))) as Arc<dyn Input>)
            .expect("stdin")
            .clock(Arc::new(clock))
            .expect("clock")
            .process_exit(ProcessExit::new(pid()))
            .expect("exit")
            .build()
    }

    struct Run {
        envelopes: Vec<AuditEnvelope>,
    }

    fn run(backend: Backend, text: &'static str, policy: Option<RedactionPolicy>) -> Run {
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
        let script = link_source(&engine, "m", text);
        let linked = engine.link(&script, link_request()).expect("link");
        let mut ctx = EmbeddingContext::new(&engine);
        let _ = engine.run_audited(&linked, &mut ctx, run_request(9, caps()));
        Run {
            envelopes: sink.snapshot(),
        }
    }

    fn id(backend: Backend, text: &'static str) -> Run {
        run(backend, text, None)
    }

    /// host-call triple（3 event ずつ）の列。
    fn triples(envelopes: &[AuditEnvelope]) -> Vec<[&AuditEvent; 3]> {
        let events = host_call_events(envelopes);
        assert_eq!(events.len() % 3, 0, "triple は 3 event ずつ");
        events.chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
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

    fn field<'a>(payload: &'a AuditPayload, name: &str) -> &'a AuditField {
        payload.fields.get(name).unwrap_or_else(|| panic!("{name}"))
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

    fn reveal_policy(keys: &[(&str, AuditDirection, &str)], max: u64) -> RedactionPolicy {
        RedactionPolicy {
            body_mode: RedactionMode::Reveal,
            reveal_body_fields: keys
                .iter()
                .map(|(op, direction, f)| AuditFieldKey {
                    operation: op.to_string(),
                    direction: *direction,
                    field: f.to_string(),
                })
                .collect(),
            max_revealed_body_bytes: max,
            ..RedactionPolicy::default()
        }
    }

    fn body(payload: &AuditPayload) -> &AuditField {
        field(payload, "body")
    }

    fn response_of<'a>(t: &[&'a AuditEvent; 3]) -> &'a AuditPayload {
        match t[2] {
            AuditEvent::HostCallFinished { response, .. } => response,
            other => panic!("{other:?}"),
        }
    }

    fn field_bytes(f: &AuditField) -> u64 {
        match f {
            AuditField::Revealed { original_bytes, .. }
            | AuditField::HmacSha256 { original_bytes, .. }
            | AuditField::Omitted { original_bytes, .. } => *original_bytes,
        }
    }

    /// CBOR の非負整数 `n` の byte 長（最短幅）。
    fn uint_len(n: u64) -> u64 {
        match n {
            0..=23 => 1,
            24..=0xff => 2,
            0x100..=0xffff => 3,
            _ => 5,
        }
    }

    /// 子をすべて Revealed とした arguments の Sequence の encode 長。
    /// 値 `[0|1, ...]` の header 2 + 要素数の array header + 各要素
    /// （`[0, [class], value, original_bytes]` = array 1 + tag 1 + class 2 + value + uint）。
    fn seq_len(values: &[u64]) -> u64 {
        2 + uint_len(values.len() as u64)
            + values
                .iter()
                .map(|v| 1 + 1 + 2 + v + uint_len(*v))
                .sum::<u64>()
    }

    /// AHB-AT-04: payload の形と、既定の Omitted・allow-list の Revealed。
    #[test]
    fn ahb_at_04_payload_shape() {
        let text = "print(\"hi\")\nlet l = input()\nlet n = now()\n";
        for backend in BACKENDS {
            // 既定 policy: 3 つの body はすべて Omitted { class: Body }。original_bytes は値の encoding の長さ。
            let r = id(backend, text);
            let ts = triples(&r.envelopes);
            assert_eq!(ts.len(), 3);
            let (_, print_request, _) = started(&ts[0]);
            assert_eq!(
                body(print_request),
                &AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    // Scalar(Utf8) の encoding: tag 4 byte + text header 1 byte + 本文（audit-strict-cbor-c3）。
                    original_bytes: 4 + 1 + 2
                }
            );
            // arguments: 外側 Sequence と要素の original_bytes を期待値で照合する。
            let (items, seq_bytes) = arguments(print_request);
            assert_eq!(items.len(), 1);
            assert_eq!(
                (body_class(&items[0]), field_bytes(&items[0])),
                (AuditFieldClass::Body, 7)
            );
            assert_eq!(seq_bytes, seq_len(&[7]), "{backend:?}");
            // input・now は引数なしで 0 要素。request body は original_bytes 0 の Omitted。
            for t in [&ts[1], &ts[2]] {
                let (_, request, _) = started(t);
                let (items, seq_bytes) = arguments(request);
                assert_eq!(items.len(), 0);
                assert_eq!(seq_bytes, seq_len(&[]), "{backend:?}");
                assert_eq!(
                    body(request),
                    &AuditField::Omitted {
                        class: AuditFieldClass::Body,
                        original_bytes: 0
                    }
                );
            }
            // exit(3): Body 1 要素（Int 3 = 4 + 1 byte）。引数なしは 0 要素。
            for (src, elements) in [("exit(3)\n", vec![5u64]), ("exit()\n", vec![])] {
                let r = id(backend, src);
                let ts = triples(&r.envelopes);
                assert_eq!(ts.len(), 1, "{src}");
                let (_, exit_request, _) = started(&ts[0]);
                let (items, seq_bytes) = arguments(exit_request);
                assert_eq!(items.len(), elements.len(), "{src}");
                for (item, n) in items.iter().zip(&elements) {
                    assert_eq!(
                        (body_class(item), field_bytes(item)),
                        (AuditFieldClass::Body, *n),
                        "{src}"
                    );
                }
                assert_eq!(seq_bytes, seq_len(&elements), "{src} {backend:?}");
            }
            for (t, expected) in [
                (&ts[1], 4 + 1 + 6),
                // now の response は Int(NOW_SECS)（1_700_000_000 は CBOR で 5 byte）= 4 + 5。
                (&ts[2], 4 + 5),
            ] {
                match body(response_of(t)) {
                    AuditField::Omitted {
                        class,
                        original_bytes,
                    } => {
                        assert_eq!(*class, AuditFieldClass::Body);
                        assert_eq!(*original_bytes, expected, "{backend:?}");
                    }
                    other => panic!("{other:?}"),
                }
            }
            // 許可した policy: now の response と print の request が Revealed。
            let keys = [
                ("now", AuditDirection::Response, "body"),
                ("print", AuditDirection::Request, "body"),
            ];
            let r = run(backend, text, Some(reveal_policy(&keys, 256)));
            let ts = triples(&r.envelopes);
            let (_, print_request, _) = started(&ts[0]);
            let AuditField::Revealed {
                value,
                original_bytes: print_bytes,
                ..
            } = body(print_request)
            else {
                panic!("print の request body は Revealed のはず");
            };
            assert_eq!(
                value,
                &AuditValue::Scalar(AuditScalar::Utf8("hi".to_string()))
            );
            let AuditField::Revealed {
                value,
                original_bytes: now_bytes,
                ..
            } = body(response_of(&ts[2]))
            else {
                panic!("now の response body は Revealed のはず");
            };
            assert_eq!(
                value,
                &AuditValue::Scalar(AuditScalar::Int(NOW_SECS as i64))
            );
            // allow-list に無い input の response body は Omitted のまま。
            assert!(matches!(
                body(response_of(&ts[1])),
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    ..
                }
            ));
            assert_eq!((*print_bytes, *now_bytes), (7, 9), "{backend:?}");
            // 上限を original_bytes より 1 小さくすると Omitted。print と now をそれぞれ境界で回す。
            let r = run(backend, text, Some(reveal_policy(&keys, *print_bytes - 1)));
            let ts = triples(&r.envelopes);
            let (_, print_request, _) = started(&ts[0]);
            assert!(matches!(body(print_request), AuditField::Omitted { .. }));
            let r = run(backend, text, Some(reveal_policy(&keys, *now_bytes - 1)));
            let ts = triples(&r.envelopes);
            assert!(matches!(
                body(response_of(&ts[2])),
                AuditField::Omitted { .. }
            ));
        }
    }
}

// -----------------------------------------------------------------------------
// AHF-AT-03（audit-host-function-scope）: 登録 host function の値の本文は allow-list でも Revealed にならない
// -----------------------------------------------------------------------------

/// fake secret の本文を引数に受け取り、同じ本文を返す登録 host function。
struct EchoSecret(tsumugi::HostFunctionDescriptor);

impl tsumugi::HostFunction for EchoSecret {
    fn descriptor(&self) -> &tsumugi::HostFunctionDescriptor {
        &self.0
    }

    fn call(
        &self,
        _arguments: &[tsumugi::Value],
    ) -> Result<tsumugi::Value, tsumugi::HostCallError> {
        Ok(tsumugi::Value::str_constant(AHF_SECRET.to_string()))
    }
}

const AHF_SECRET: &str = "fake-secret-AHF-7f3c";

/// TM-AT-10・CAP-AT-22 の Phase 6 の分: request / response の field をすべて allow-list に入れ、
/// `max_revealed_body_bytes` を十分にとっても、登録 host function の値の本文は監査に出ない（AHM-AT-05: 出るのは
/// descriptor が宣言した型名と value unit 数だけ）。
#[test]
fn ahf_at_03_registered_values_never_revealed_by_allow_list() {
    use tsumugi::{
        AuditValuePolicy, HostArity, HostCost, HostFunctionDescriptor, HostFunctionId,
        HostFunctionRegistry,
    };
    let id = HostFunctionId::new(NonZeroU128::new(1).unwrap());
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(EchoSecret(HostFunctionDescriptor {
            id,
            name: "echo".to_string(),
            arity: HostArity::Exact(3),
            cost: HostCost::default(),
            argument_audit: vec![
                AuditValuePolicy::Omit,
                AuditValuePolicy::TypeOnly,
                AuditValuePolicy::LengthOnly,
            ],
            result_audit: AuditValuePolicy::LengthOnly,
            may_block: false,
        })))
        .unwrap()
        .build()
        .unwrap();
    let mut keys = Vec::new();
    for direction in [AuditDirection::Request, AuditDirection::Response] {
        for field in ["body", "arguments", "function", "0", "1", "2"] {
            keys.push(body_key("echo", direction, field));
        }
    }
    let policy = reveal_policy(keys, 1 << 20);
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .host_functions(registry)
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .audit_redaction_policy_for_test(policy)
        .build()
        .expect("build");
    let text: &'static str = "let s = \"fake-secret-AHF-7f3c\"\nlet r = echo(s, s, s)\n";
    let script = engine
        .compile(
            Source::new(SourceId::new("m").unwrap(), text),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(1u128.try_into().unwrap()),
                CapabilitySet::empty(),
                budget,
            ),
        )
        .expect("link");
    let request = EmbeddingRequest::new(budget, clock)
        .unwrap()
        .with_execution_id(ExecutionId::new(2u128.try_into().unwrap()))
        .with_capabilities(
            CapabilitySet::builder()
                .grant_host_function(id)
                .unwrap()
                .build(),
        );
    let mut ctx = EmbeddingContext::new(&engine);
    let audited = engine.run_audited(&linked, &mut ctx, request);
    assert!(matches!(
        audited.outcome(),
        Some(EmbeddingOutcome::Completed { .. })
    ));
    let envelopes = sink.snapshot();
    assert!(
        envelopes
            .iter()
            .any(|e| matches!(e.event, AuditEvent::HostCallFinished { .. })),
        "triple が出ている"
    );
    // 出るのは宣言した型名と value unit 数だけ（node 1 + 本文の byte 長、AHM-AT-05）。
    let units = Some(1 + AHF_SECRET.len() as i64);
    let arguments = host_metadata::sequence(vec![
        host_metadata::omitted(),
        host_metadata::typed("str", None),
        host_metadata::typed("str", units),
    ]);
    for e in &envelopes {
        match &e.event {
            AuditEvent::HostCallStarted { request, .. } => {
                assert_eq!(request.fields.get("body"), Some(&host_metadata::omitted()));
                assert_eq!(request.fields.get("arguments"), Some(&arguments));
            }
            AuditEvent::HostCallFinished { response, .. } => {
                assert_eq!(
                    response.fields.get("body"),
                    Some(&host_metadata::typed("str", units))
                );
            }
            _ => {}
        }
    }
    assert_no_substring(&envelopes, AHF_SECRET);
}

// -----------------------------------------------------------------------------
// ARP-AT-01・02（audit-result-policy-secret-test）: 結果の policy が Omit・TypeOnly の登録 host function の
// 結果の本文は、allow-list を全部開けても sink の event に出ない
// ARP-AT-03（CAP-AT-22 の Phase 6 の gate の行）は docs/phase-gates.toml に置き、tests/phase_gates_contract.rs が検査する。
// -----------------------------------------------------------------------------

mod arp {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::num::{NonZeroU64, NonZeroU128};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use tsumugi::value::Tracked;
    use tsumugi::{
        AdapterError, AuditDirection, AuditEnvelope, AuditEvent, AuditSink, AuditValuePolicy,
        BudgetConfig, CapabilityCallContext, CapabilitySet, CompileOptions,
        CooperativeHostFunction, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome,
        EmbeddingRequest, ExecutionId, FakeClock, HostArity, HostCallCompleter, HostCallError,
        HostCallOutcome, HostCallPoll, HostCallTicket, HostCost, HostFunction,
        HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry, InMemoryAuditSink,
        LinkRequest, MonotonicClock, MonotonicInstant, Source, SourceId, Value, new_ticket,
    };

    use super::{assert_no_substring, body_key, host_metadata, reveal_policy};

    /// どの fake secret もこの文字列を含む。script の source には書かない。
    const SECRET: &str = "fake-secret-ARP-9d2e";

    #[derive(Clone, Copy, Debug)]
    enum Shape {
        Str,
        List,
        Dict,
    }

    impl Shape {
        fn value(self) -> Value {
            let text = |suffix: &str| Value::str_constant(format!("{SECRET}-{suffix}"));
            match self {
                Shape::Str => text("str"),
                Shape::List => Value::List(Tracked::constant(vec![text("item")])),
                Shape::Dict => Value::Dict(Tracked::constant(BTreeMap::from([(
                    format!("{SECRET}-key"),
                    text("value"),
                )]))),
            }
        }

        fn type_name(self) -> &'static str {
            match self {
                Shape::Str => "str",
                Shape::List => "list",
                Shape::Dict => "dict",
            }
        }
    }

    /// 結果が script へ写るまでの道。
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Path {
        Sync,
        Ready,
        PendingConsumed,
        PendingUnconsumed,
    }

    thread_local! {
        /// `Value` は `!Send` なので、completer は作成 thread に置き、同じ thread の clock から complete する。
        static COMPLETER: RefCell<Option<HostCallCompleter<Value>>> = const { RefCell::new(None) };
    }

    /// fake secret を返す `c`。
    struct Secret {
        descriptor: HostFunctionDescriptor,
        shape: Shape,
        path: Path,
    }

    impl HostFunction for Secret {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }

        fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
            Ok(self.shape.value())
        }
    }

    impl CooperativeHostFunction for Secret {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }

        fn start(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            _arguments: &[Value],
        ) -> HostCallPoll<Value> {
            if self.path == Path::Ready {
                return HostCallPoll::Ready(Ok::<_, AdapterError>(self.shape.value()));
            }
            let (ticket, completer): (HostCallTicket<Value>, HostCallCompleter<Value>) =
                new_ticket::<Value>(1);
            COMPLETER.with(|c| *c.borrow_mut() = Some(completer));
            HostCallPoll::Pending(ticket)
        }
    }

    /// 呼ぶたびに長さの違う Str を返す `g`。2 回目は `max_result_bytes` を超えて実行が止まる。
    struct Growing {
        descriptor: HostFunctionDescriptor,
        calls: AtomicUsize,
    }

    impl HostFunction for Growing {
        fn descriptor(&self) -> &HostFunctionDescriptor {
            &self.descriptor
        }

        fn call(&self, _arguments: &[Value]) -> Result<Value, HostCallError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Value::str_constant("g".repeat(if n == 0 { 3 } else { 50 })))
        }
    }

    /// completer が置かれたら、次の `now()` で結果を complete する clock。
    struct CompletingClock {
        clock_id: u64,
        now_ns: AtomicU64,
        shape: Shape,
    }

    impl MonotonicClock for CompletingClock {
        fn clock_id(&self) -> u64 {
            self.clock_id
        }

        fn now(&self) -> MonotonicInstant {
            if let Some(completer) = COMPLETER.with(|c| c.borrow_mut().take()) {
                completer.complete(Ok(self.shape.value()));
            }
            self.instant_at(self.now_ns.fetch_add(1_000, Ordering::Relaxed))
        }
    }

    fn descriptor(id: u128, name: &str, policy: AuditValuePolicy) -> HostFunctionDescriptor {
        HostFunctionDescriptor {
            id: HostFunctionId::new(NonZeroU128::new(id).unwrap()),
            name: name.to_string(),
            arity: HostArity::Exact(0),
            cost: HostCost::default(),
            argument_audit: Vec::new(),
            result_audit: policy,
            may_block: false,
        }
    }

    /// `c` の結果を `path` で流し、sink の全 envelope を返す。
    fn run(policy: AuditValuePolicy, shape: Shape, path: Path) -> Vec<AuditEnvelope> {
        let mut c_descriptor = descriptor(1, "c", policy);
        c_descriptor.may_block = path != Path::Sync;
        let secret = Arc::new(Secret {
            descriptor: c_descriptor,
            shape,
            path,
        });
        let mut g_descriptor = descriptor(2, "g", AuditValuePolicy::Omit);
        g_descriptor.cost = HostCost {
            max_result_bytes: NonZeroU64::new(10),
            ..HostCost::default()
        };
        let builder = HostFunctionRegistry::builder()
            .register(Arc::new(Growing {
                descriptor: g_descriptor,
                calls: AtomicUsize::new(0),
            }))
            .unwrap();
        let registry = if path == Path::Sync {
            builder.register(secret)
        } else {
            builder.register_cooperative(secret)
        }
        .unwrap()
        .build()
        .unwrap();
        let mut keys = Vec::new();
        for direction in [AuditDirection::Request, AuditDirection::Response] {
            for field in ["body", "arguments", "function"] {
                keys.push(body_key("c", direction, field));
            }
        }
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .host_functions(registry)
            .audit_sink(sink.clone() as Arc<dyn AuditSink>)
            .audit_redaction_policy_for_test(reveal_policy(keys, 1 << 20))
            .build()
            .expect("build");
        // 消費されない道: resume の文の再評価で 2 回目の `g` が止まり、`c` の結果は script へ写らない。
        let text: &'static str = if path == Path::PendingUnconsumed {
            "let x = g() + c()\n"
        } else {
            "let r = c()\n"
        };
        let script = engine
            .compile(
                Source::new(SourceId::new("m").unwrap(), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let clock: Arc<dyn MonotonicClock> = Arc::new(CompletingClock {
            clock_id: FakeClock::new().clock_id(),
            now_ns: AtomicU64::new(0),
            shape,
        });
        let budget = BudgetConfig::standard(clock.as_ref()).unwrap();
        let linked = engine
            .link(
                &script,
                LinkRequest::new(
                    ExecutionId::new(1u128.try_into().unwrap()),
                    CapabilitySet::empty(),
                    budget,
                ),
            )
            .expect("link");
        let capabilities = CapabilitySet::builder()
            .grant_host_function(HostFunctionId::new(NonZeroU128::new(1).unwrap()))
            .unwrap()
            .grant_host_function(HostFunctionId::new(NonZeroU128::new(2).unwrap()))
            .unwrap()
            .build();
        let request = EmbeddingRequest::new(budget, clock)
            .unwrap()
            .with_execution_id(ExecutionId::new(2u128.try_into().unwrap()))
            .with_capabilities(capabilities);
        let mut ctx = EmbeddingContext::new(&engine);
        let audited = engine.run_audited(&linked, &mut ctx, request);
        let outcome = audited.outcome().expect("監査は成立する");
        if path == Path::PendingUnconsumed {
            assert!(
                matches!(outcome, EmbeddingOutcome::BudgetExceeded { .. }),
                "{outcome:?}"
            );
        } else {
            assert!(
                matches!(outcome, EmbeddingOutcome::Completed { .. }),
                "{outcome:?}"
            );
        }
        sink.snapshot()
    }

    /// `c` の `HostCallFinished` を確かめる。戻り値は `response_bytes`。
    fn assert_result_redacted(policy: AuditValuePolicy, shape: Shape, path: Path) -> u64 {
        let context = format!("{policy:?} {shape:?} {path:?}");
        let envelopes = run(policy, shape, path);
        assert_no_substring(&envelopes, SECRET);
        // `c` の operation_id は、消費されない道だけ 1 回目の `g` の後の 1。
        let c = u64::from(path == Path::PendingUnconsumed);
        let finished: Vec<_> = envelopes
            .iter()
            .filter_map(|e| match &e.event {
                AuditEvent::HostCallFinished {
                    operation_id,
                    outcome,
                    response,
                    response_bytes,
                    ..
                } if *operation_id == c => Some((*outcome, response, *response_bytes)),
                _ => None,
            })
            .collect();
        assert_eq!(finished.len(), 1, "{context}");
        let (outcome, response, response_bytes) = finished[0];
        assert_eq!(outcome, HostCallOutcome::Success, "{context}");
        let expected = match policy {
            AuditValuePolicy::Omit => host_metadata::omitted(),
            _ => host_metadata::typed(shape.type_name(), None),
        };
        assert_eq!(response.fields.get("body"), Some(&expected), "{context}");
        response_bytes
    }

    const POLICIES: [AuditValuePolicy; 2] = [AuditValuePolicy::Omit, AuditValuePolicy::TypeOnly];
    const SHAPES: [Shape; 3] = [Shape::Str, Shape::List, Shape::Dict];

    #[test]
    fn arp_at_01_consumed_result_body_never_reaches_sink() {
        for policy in POLICIES {
            for shape in SHAPES {
                for path in [Path::Sync, Path::Ready, Path::PendingConsumed] {
                    let bytes = assert_result_redacted(policy, shape, path);
                    assert_ne!(bytes, 0, "{policy:?} {shape:?} {path:?}");
                }
            }
        }
    }

    #[test]
    fn arp_at_02_unconsumed_result_body_never_reaches_sink() {
        for policy in POLICIES {
            for shape in SHAPES {
                let bytes = assert_result_redacted(policy, shape, Path::PendingUnconsumed);
                assert_eq!(bytes, 0, "{policy:?} {shape:?}");
            }
        }
    }
}
