//! embed-host-example（`docs/embedding-api.md` の embed-host-example 小節、issue #548）:
//! Rust の host から組み込む例 `examples/embed_host.rs` を `cargo test` で動かす。
//!
//! EHX-AT-04: このファイルのテスト（`ehx_at_01_*`・`ehx_at_02_*`）が EMB-AT-01
//! 「importなしpublic exampleがlow-level moduleなしでcompile→link→runできる」を満たすテストである。
//! `docs/phase-gates.toml` はまだ無い（phase-gates-a の範囲）ので、一覧を作るときに紐づける材料として
//! テスト名を PR 本文に書く。
//!
//! 例のファイルは `#[path]` で取り込み、`run_example()` を直接呼ぶ。

#[allow(dead_code)]
#[path = "../examples/embed_host.rs"]
mod embed_host;

use tsumugi::EmbeddingOutcome;

/// EHX-AT-01: stdout・`Completed`・監査 event の種類の列が固定の期待と一致する。
/// 登録した host function の呼び出しの event（`HostCallStarted`・`HostCallFinished`）が出るかは
/// 今の実装に任せ、期待には含めない（登録 host function の監査は audit-host-function-scope の範囲）。
#[test]
fn ehx_at_01_example_runs_and_reports_stdout_outcome_and_audit_events() {
    let report = embed_host::run_example();

    assert_eq!(report.stdout, "42\n10\n");
    assert!(matches!(
        report.first_outcome,
        EmbeddingOutcome::Completed { .. }
    ));

    let kinds: Vec<&str> = report
        .first_events
        .iter()
        .copied()
        .filter(|kind| !kind.starts_with("HostCall") && *kind != "CapabilityDecision")
        .collect();
    let mut expected = vec!["ExecutionStarted"];
    // fix-heap-charge-audit-notify で heap の確保も `HeapBytes` の `BudgetCharged` に通知するようになり、
    // HeapBytes の行が 1 件増えた（8 → 9）。audit-host-boundary-scope で `print` の host call の開始前にも
    // flush が入り、BudgetCharged が 1 件増えた（9 → 10。`print` の triple は上の filter で除く）。
    // fix-host-function-call-charge で登録 host function `double` の呼び出しが host-call 回数を払うように
    // なり、`HostCalls` の行が 1 件増えた（10 → 11。execution-control の同名小節の「課金の変化」）。
    // audit-host-function-scope で登録 host function の呼び出しの開始前にも §7.3 の flush が入り、
    // BudgetCharged が 1 件増えた（11 → 12。`double` の triple は上の filter で除く。determinism-and-audit の
    // 同名小節の「観測される変化」）。
    expected.extend(std::iter::repeat_n("BudgetCharged", 12));
    expected.push("Terminal");
    assert_eq!(kinds, expected);
    assert_eq!(report.first_events.first(), Some(&"ExecutionStarted"));
    assert_eq!(report.first_events.last(), Some(&"Terminal"));
}

/// EHX-AT-02: 同じ engine で流す fuel の足りない script が `BudgetExceeded` で止まり、
/// host process は続き、その後の run も動く（stdout に 3 本目の結果が出る）。
#[test]
fn ehx_at_02_budget_exceeded_stops_run_and_later_run_works() {
    let report = embed_host::run_example();

    assert!(matches!(
        report.exceeded_outcome,
        EmbeddingOutcome::BudgetExceeded { .. }
    ));
    assert!(matches!(
        report.after_outcome,
        EmbeddingOutcome::Completed { .. }
    ));
    assert!(report.stdout.ends_with("10\n"));
}

/// EHX-AT-03（前半）: 例が low-level module と `unstable-bytecode` に頼らない。
#[test]
fn ehx_at_03_example_uses_only_crate_root_types() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/embed_host.rs"
    ))
    .unwrap();
    // 説明のコメント行は除いて、コードの行だけを見る。
    let code: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for banned in [
        "tsumugi::eval",
        "tsumugi::vm",
        "tsumugi::compiler",
        "tsumugi::chunk",
        "tsumugi::opcode",
        "tsumugi::verifier",
        "tsumugi::lexer",
        "tsumugi::parser",
        "unstable-bytecode",
    ] {
        assert!(!code.contains(banned), "例が {banned} に頼っている");
    }
    // `use tsumugi::{...}` の 1 段目だけを使う（`tsumugi::xxx::yyy` の module 経由の import が無い）。
    assert!(!code.contains("tsumugi::embedding"), "module 経由の import");
}
