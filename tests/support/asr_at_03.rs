//! audit-sink-required ASR-AT-03（fix-asr-at-03-cli-timeout で作り直した形）の script・legacy の上書き・
//! test 用の監査の予算。
//!
//! 3 つの観測（`docs/determinism-and-audit.md` の fix-asr-at-03-cli-timeout 小節の FAT-AT-01..03）が
//! 同じ script・同じ legacy の上書きを使うために 1 か所に置く。(1)(2) は bin（`src/main.rs`）の
//! `#[cfg(test)]` が、(3) は `tests/integration.rs` が `#[path]` でこのファイルを読む。

#![allow(dead_code)]

/// script の `while` の反復数。test 用の `max_events`（[`ASR_AT_03_TEST_MAX_EVENTS`]）に公開の入口で
/// 届く反復数（この script で約 1.1 万回）の数倍に留め、CLI のバイナリの debug の実行を短く保つ。
pub const ASR_AT_03_ITERATIONS: u64 = 40_000;

/// (1)(2) の engine に `EngineBuilder::audit_budget_for_test` で設定する `max_events`（§11 の既定は 100,000）。
pub const ASR_AT_03_TEST_MAX_EVENTS: u64 = 1_000;

/// ASR-AT-03 の script（`while` で反復ごとに文字列を作り、そのあと `print("done")`）。
pub fn asr_at_03_script() -> String {
    format!(
        "let i = 0\nlet s = \"\"\nwhile i < {ASR_AT_03_ITERATIONS}\n  s = \"ab\" + \"cd\"\n  i = i + 1\nend\nprint(\"done\")\n"
    )
}

/// ASR-AT-03 の legacy の上書き（fuel と文字列の生成数を既定より大きくする）。
pub const ASR_AT_03_ENVS: &[(&str, &str)] = &[
    ("TSUMUGI_MAX_STEPS", "100000000"),
    ("TSUMUGI_MAX_STRING_ALLOCATIONS", "10000000"),
];

/// [`ASR_AT_03_ENVS`] を CLI で使ったときの deprecation warning（stderr の 1 行）。
pub const ASR_AT_03_WARNING: &str = "警告: 環境変数 TSUMUGI_MAX_STEPS, TSUMUGI_MAX_STRING_ALLOCATIONS による実行予算の上書きは非推奨であり、将来のバージョンで削除されます";
