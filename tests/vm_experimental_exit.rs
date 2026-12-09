//! VM の `experimental` を外すかの決定（vm-experimental-exit-decision、VXD-AT-02・VXD-AT-03）の契約テスト。
//!
//! VXD-AT-01（`docs/determinism-and-audit.md` の VXD-AT-01）は、このファイルでは確かめない。`src/` の差分が 0 行であることと、既存テスト（`src/embedding.rs` の該当テスト、`tests/cli_vm_warning.rs`）が変えずに通ることで確かめる。
//!
//! 決定は「外さない」。外す条件のうち満たしていない要素は、
//! `docs/determinism-and-audit.md` の未実装範囲の 1 行だけが持つ。後の PR がその行を書き換えて
//! 要素を黙って落としても何も落ちないことを防ぐため、要素の語が残っていることを確かめる。
//! 語の有無だけを見るので、語を残したまま意味を変える書き換えは検出しない（レビュー役が差分を読む）。
//!
//! 状態の正本ではない。どの条件が満たされたかは spec の未実装範囲とロードマップが持つ。

use std::fs;
use std::path::PathBuf;

fn read(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{} を読めません: {e}", path.display()))
}

/// Markdown の表の行を、先頭のセルの文字列が `first_cell_prefix` で始まるもので探し、セルに分けて返す。
/// 行は 1 本の行に書かれている前提で、セルは `|` で区切る（セルの中に `|` を書かない規則）。
fn table_row(markdown: &str, first_cell_prefix: &str) -> Vec<String> {
    let rows: Vec<Vec<String>> = markdown
        .lines()
        .filter(|l| l.starts_with('|'))
        .map(split_cells)
        .filter(|cells| {
            cells
                .first()
                .is_some_and(|c| c.starts_with(first_cell_prefix))
        })
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "先頭のセルが「{first_cell_prefix}」で始まる表の行は 1 行のはずが {} 行ある",
        rows.len()
    );
    rows.into_iter().next().unwrap()
}

fn split_cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

#[test]
fn vxd_at_02_remaining_conditions_are_recorded() {
    let doc = read("docs/determinism-and-audit.md");

    // §2.1 の 3 条件の行がそのまま残っている。
    let conditions = [
        "- 全規範fixtureでvalue、error、context commit、side effect、fuel、`normalize_for_conformance`後のaudit semantic eventがtreeと一致する",
        "- AUD-016、AUD-017、AUD-019、AUD-024、AUD-048を含む既知非適合が0件である",
        "- differential matrix、limit境界、REPL継続、pause/resume、record/replay、fuzz gateを通る",
    ];
    for c in conditions {
        assert!(
            doc.lines().any(|l| l == c),
            "§2.1 の条件の行が無い（書き換えられた）: {c}"
        );
    }

    // 未実装範囲の表に、満たしていない要素をまとめた行がある。
    let row = table_row(&doc, "VM の `experimental` を外す条件（§2.1）");
    let text = row.join("|");
    let terms = [
        "normalize_for_conformance",
        "limit 境界",
        "pause/resume",
        "record/replay",
        "fuzz",
        "host function",
        "AUD-019",
        "Dict リテラル",
    ];
    let missing: Vec<&str> = terms
        .iter()
        .copied()
        .filter(|t| !text.contains(t))
        .collect();
    assert!(
        missing.is_empty(),
        "未実装範囲の「VM の `experimental` を外す条件」の行に、満たしていない要素の語が無い: {missing:?}"
    );
}

#[test]
fn vxd_at_03_roadmap_row_matches_decision() {
    let roadmap = read("docs/roadmap.md");

    // 列はヘッダの列名で決める。
    let header = roadmap
        .lines()
        .find(|l| l.starts_with("| ID |"))
        .expect("ステータス一覧のヘッダ行が無い");
    let cols = split_cells(header);
    let col = |name: &str| {
        cols.iter()
            .position(|c| c == name)
            .unwrap_or_else(|| panic!("ヘッダに列「{name}」が無い: {cols:?}"))
    };
    let (summary_col, status_col) = (col("一行概要"), col("状態"));

    let row = table_row(&roadmap, "VM parity");
    assert_eq!(
        row[status_col], "✅",
        "VM parity の行の状態は ✅（フェーズは終わった）のはず: {}",
        row[status_col]
    );
    let summary = &row[summary_col];
    for needle in ["experimental", "determinism-and-audit.md"] {
        assert!(
            summary.contains(needle),
            "VM parity の行の一行概要に「{needle}」が無い。✅ が「VM が production になった」と読まれないよう、experimental を外していないことと残る条件の置き場所を書く: {summary}"
        );
    }
}
