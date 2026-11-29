//! fix-dict-retrack-key-bytes（issue #374）: Dict の heap の delta 課金（`retrack_dict`）が挿入のたびに全 key の
//! byte 長を数え直さず、新しい key の分だけを足す。受入基準 DRK-AT-01..03 の両 backend での確認
//! （docs/execution-control.md の同名スライス小節、規範は同 §5.1 の Dict body の行）。
//! delta の計算が読む key の数（counter）と、数え直しとの一致の primitive 単位の確認は `src/value.rs` の
//! unit test。DRK-AT-04 は `tests/vm_parity.rs` の `dict_retrack/*`。
//! DRK-AT-05（ほかの観測は不変）は、既存のテスト一式（VDS-AT-01..04、VND-AT-01..05、`tests/scaling.rs`、
//! golden fixture を含む）が期待値の変更なしで通ることで確かめる（このスライスは既存テストの期待値を変えない）。

use std::sync::mpsc;
use std::time::{Duration, Instant};

use tsumugi::budget::{BudgetConfig, BudgetUsage, FakeClock};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;

/// 壁時計の確かめの budget（DRK-AT-02・03、判断役が選択（issue #584）、Q1=A）: §3.1 の既定の予算
/// （`BudgetConfig::standard`）から fuel の総量だけを 2,000,000 に下げ、他の上限は既定のままにする。
const CHECK_TOTAL_FUEL: u64 = 2_000_000;

fn check_budget() -> BudgetConfig {
    let mut config = BudgetConfig::standard(&FakeClock::new()).expect("standard budget");
    config.total_fuel = CHECK_TOTAL_FUEL;
    config
}

const STOPPED: &str = "ステップ上限に達しました";

/// 確かめ用の budget を in-process（`Evaluator::with_budget` / `Vm::with_budget`）で与えて script を
/// 実行し、`(結果の error の文言, committed の fuel)` を返す（成功なら文言は空）。`limit` を超えても終わらなければ
/// panic する（実行は別の thread で行い、待つのを打ち切る）。
fn run_in_process(source: &str, use_vm: bool, limit: Duration) -> (String, u64) {
    let (tx, rx) = mpsc::channel();
    let source = source.to_string();
    std::thread::spawn(move || {
        let tokens = Lexer::new(&source).tokenize();
        let program = Parser::new(tokens).parse().expect("parse");
        let (r, usage) = if use_vm {
            let chunk = Compiler::new().compile(&program).expect("compile");
            let mut vm = Vm::with_budget(chunk, check_budget());
            let r = vm.run();
            (r, vm.budget_usage())
        } else {
            let mut evaluator = Evaluator::with_budget(check_budget());
            let r = evaluator.run(&program, source.len() as u64);
            (r, evaluator.budget_usage())
        };
        let message = match r {
            Ok(()) => String::new(),
            Err(e) => e.to_string(),
        };
        let _ = tx.send((message, usage.committed.fuel));
    });
    match rx.recv_timeout(limit) {
        Ok(result) => result,
        Err(_) => panic!("{limit:?} 以内に終わらなかった（vm={use_vm}）"),
    }
}

/// 確かめ用の budget で `BudgetExceeded(Fuel)` の terminal になり、10 秒以内に終わる（両 backend）。
/// script は `while true` を `try` で囲む。fuel 超過が catch されれば run は成功で終わるので、run が
/// ステップ上限の error を返すことが terminal で止まったことの確かめになる。
fn assert_stops_on_fuel(label: &str, source: &str) {
    for use_vm in [false, true] {
        let start = Instant::now();
        let (message, fuel) = run_in_process(source, use_vm, Duration::from_secs(10));
        let elapsed = start.elapsed();
        assert!(
            message.contains(STOPPED),
            "[vm={use_vm}] {label}: fuel 超過の terminal で止まっていない: {message:?}"
        );
        assert!(
            fuel <= CHECK_TOTAL_FUEL && fuel + 1_000 >= CHECK_TOTAL_FUEL,
            "[vm={use_vm}] {label}: fuel を使い切っていない: {fuel}"
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "[vm={use_vm}] {label}: {elapsed:?}"
        );
    }
}

/// DRK-AT-02: entry 数 50,000 の Dict の 1 つの key をスカラーで上書きし続ける `while true` の script が、
/// 確かめ用の budget で fuel 超過の terminal で止まり、10 秒以内に終わる（両 backend）。key は変数に入れて
/// おく（key の文字列リテラルを反復ごとに評価すると、fuel より先に文字列の生成数の上限に届くため）。
#[test]
fn drk_at_02_overwrite_loop_on_large_dict_stops_on_fuel() {
    let source = "let d = {}\nlet i = 0\nwhile i < 50000\n  d[\"k\" + to_str(i)] = 0\n  i = i + 1\nend\nlet k = \"k7\"\ntry\n  while true\n    d[k] = 1\n  end\ncatch e\n  let caught = 1\nend\nlet after = 1\n";
    assert_stops_on_fuel("50,000 entry の Dict の上書き", source);
}

/// DRK-AT-03: 1,000 個の key と、同じ key をスカラーで 1,000 回上書きする組を持つ Dict リテラルを
/// `while true` で評価し続ける script が、確かめ用の budget で fuel 超過の terminal で止まり、10 秒以内に
/// 終わる（両 backend）。key は List `ks` の要素で書く（key の文字列リテラルはリテラルの評価ごとに
/// 文字列を作り、fuel より先に文字列の生成数の上限に届くため）。
#[test]
fn drk_at_03_duplicate_key_literal_loop_stops_on_fuel() {
    let entries: Vec<String> = (0..1_000)
        .map(|i| format!("ks[{i}]: {i}"))
        .chain((0..1_000).map(|j| format!("ks[0]: {j}")))
        .collect();
    let source = format!(
        "let ks = []\nlet i = 0\nwhile i < 1000\n  push(ks, \"k\" + to_str(i))\n  i = i + 1\nend\ntry\n  while true\n    let d = {{{}}}\n  end\ncatch e\n  let caught = 1\nend\nlet after = 1\n",
        entries.join(", ")
    );
    assert_stops_on_fuel("重複した key を含むリテラル", &source);
}

fn run_tree(source: &str, config: BudgetConfig) -> (Result<(), TsumugiError>, BudgetUsage) {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("parse");
    let mut evaluator = Evaluator::with_budget(config);
    let r = evaluator.run(&program, source.len() as u64);
    (r, evaluator.budget_usage())
}

fn run_vm(source: &str, config: BudgetConfig) -> (Result<(), TsumugiError>, BudgetUsage) {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("parse");
    let chunk = Compiler::new().compile(&program).expect("compile");
    let mut vm = Vm::with_budget(chunk, config);
    let r = vm.run();
    (r, vm.budget_usage())
}

fn heap_config(limit: u64) -> BudgetConfig {
    let mut config = BudgetConfig::for_legacy(10_000_000, 1_000_000);
    config.max_live_heap_bytes = limit;
    config
}

/// 挿入・上書きの列（同じ key の繰り返し、空文字列の key、多 byte の UTF-8 の key、共有中の backing への
/// 挿入）の後の Dict を持つ script。`enabled` が false なら列を実行しない基準の program になる。
fn sequence_script(enabled: bool) -> String {
    format!(
        "let on = {enabled}\nlet d = {{\"a\": 0}}\nlet e = null\nif on\n  d[\"a\"] = 1\n  d[\"\"] = 2\n  d[\"\"] = 3\n  d[\"あい\"] = 4\n  d[\"😀x\"] = 5\n  d[\"あい\"] = 6\n  e = d\n  e[\"bc\"] = 7\n  e[\"a\"] = 8\nend\n"
    )
}

/// DRK-AT-01: 挿入・上書きの列の後の live heap の差（列を実行しない基準との差）が、両 backend で §5.1 の
/// 式から数え直した値と一致する。
#[test]
fn drk_at_01_sequence_heap_matches_formula_on_both_backends() {
    // d = {"a", "", "あい", "😀x"}、e = d の複製 + "bc"。
    let d_body = 24 + 64 * 4 + (1 + 6 + 5);
    let e_body = 24 + 64 * 5 + (1 + 6 + 5 + 2);
    let base_d = 24 + 64 + 1;
    let expected_live_delta = (d_body + e_body) - base_d;
    for (name, run) in [
        ("tree", run_tree as fn(&str, BudgetConfig) -> _),
        ("vm", run_vm),
    ] {
        let (r, usage) = run(&sequence_script(true), heap_config(64 * 1024 * 1024));
        r.unwrap_or_else(|e| panic!("[{name}] {e}"));
        let (rb, base) = run(&sequence_script(false), heap_config(64 * 1024 * 1024));
        rb.unwrap_or_else(|e| panic!("[{name}] {e}"));
        assert_eq!(
            usage.live_heap_bytes - base.live_heap_bytes,
            expected_live_delta,
            "[{name}] live heap の差"
        );
    }
}

/// DRK-AT-01: 新しい key の挿入で heap の peak になる script を、peak ちょうどの上限なら完了し、1 byte
/// 少ない上限なら `BudgetExceeded(HeapBytes)` の terminal になり、どちらの backend でも挿入の行で止まる。
#[test]
fn drk_at_01_heap_limit_boundary_on_new_key_on_both_backends() {
    let source = "let d = {\"a\": 0}\nd[\"a\"] = 1\nd[\"あい\"] = 2\n";
    for (name, run) in [
        ("tree", run_tree as fn(&str, BudgetConfig) -> _),
        ("vm", run_vm),
    ] {
        let (r, usage) = run(source, heap_config(64 * 1024 * 1024));
        r.unwrap_or_else(|e| panic!("[{name}] {e}"));
        let peak = usage.peak_heap_bytes;
        let (r, _) = run(source, heap_config(peak));
        r.unwrap_or_else(|e| panic!("[{name}] 上限ちょうどで止まった: {e}"));
        let (r, _) = run(source, heap_config(peak - 1));
        match r {
            Err(TsumugiError::Runtime { line, message, .. }) => {
                assert_eq!(line, 3, "[{name}] 止まった行: {message}");
                assert!(
                    message.contains("HeapBytes") || message.contains("ヒープ"),
                    "[{name}] heap の超過ではない: {message}"
                );
            }
            other => panic!("[{name}] heap の超過で止まっていない: {other:?}"),
        }
    }
}
