//! fix-vm-dict-literal-depth-settle（issue #374）: VM の Dict リテラルの構築が途中で深度を読み直さず、
//! 作り終えたときに 1 回だけ要約する。受入基準 VDL-AT-02..05 の両 backend / host chunk での確認
//! （docs/execution-control.md の同名スライス小節、規範は同 semantic-decisions §21.3 の「リテラル」）。
//! VDL-AT-01（読み直しの回数）と上界の unit test は `src/value.rs`、差分テストは `tests/vm_parity.rs` の
//! `vdl/*`。

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tsumugi::budget::{BudgetConfig, FakeClock};
use tsumugi::chunk::Chunk;
use tsumugi::compiler::Compiler;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::opcode::OpCode;
use tsumugi::parser::Parser;
use tsumugi::value::{Tracked, Value};
use tsumugi::verifier::VerifiedChunk;
use tsumugi::vm::Vm;

/// `(error の文言（成功なら空）, 種別, committed の fuel)`。
type Outcome = (String, String, u64);

fn run_backend(source: &str, use_vm: bool, config: BudgetConfig) -> Outcome {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("parse");
    let (r, usage) = if use_vm {
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::with_budget(chunk, config);
        let r = vm.run();
        (r, vm.budget_usage())
    } else {
        let mut evaluator = Evaluator::with_budget(config);
        let r = evaluator.run(&program, source.len() as u64);
        (r, evaluator.budget_usage())
    };
    match r {
        Ok(()) => (String::new(), String::new(), usage.committed.fuel),
        Err(e) => (
            e.to_string(),
            e.error_type().to_string(),
            usage.committed.fuel,
        ),
    }
}

/// 両 backend の結果（error の文言・種別。成功のときは fuel も）が同じであることを確かめ、その結果を返す
/// （error で止まったときの fuel は、このスライスの前から tree と VM で 1 違うことがあるので比べない）。
fn run_both(source: &str) -> Outcome {
    let cfg = || BudgetConfig::for_legacy(100_000_000, 1_000_000);
    let tree = run_backend(source, false, cfg());
    let vm = run_backend(source, true, cfg());
    if tree.0.is_empty() {
        assert_eq!(tree, vm, "tree と VM の結果が違う: {source}");
    } else {
        assert_eq!(
            (&tree.0, &tree.1),
            (&vm.0, &vm.1),
            "tree と VM のエラーが違う: {source}"
        );
    }
    tree
}

/// 深度 `n` の値 `e`（スカラーは 0、`[x]` は 1 + `x`）を作る script の前置き。
fn deep_prelude(n: usize) -> String {
    format!("let e = 1\nlet i = 0\nwhile i < {n}\n  e = [e]\n  i = i + 1\nend\n")
}

/// `d` をさらに `k` 段 List で包む script。
fn wrap(k: usize) -> String {
    format!("let j = 0\nwhile j < {k}\n  d = [d]\n  j = j + 1\nend\n")
}

const OVERFLOW: &str = "値のネストが深すぎます";

/// VDL-AT-02: 重複した key で最も深い値を浅い値にした Dict リテラルの深度は作り終えた内容で決まり、
/// 256 段まで作れ 257 段で `overflow`。tree と VM で同じ kind・message・line・fuel。
#[test]
fn vdl_at_02_depth_is_exact_and_matches_tree() {
    let forms = [
        // d の深度は 1（値は 1 と 1 だけ）。残りの 255 段まで包める。
        ("flat", "let d = {\"a\": e, \"b\": 1, \"a\": 1}\n", 1usize),
        // 入れ子のリテラル: {"x": {...}} の深度は 2、[{...}] も 2。
        ("dict_in_dict", "let d = {\"x\": {\"a\": e, \"a\": 1}}\n", 2),
        ("dict_in_list", "let d = [{\"a\": e, \"a\": 1}]\n", 2),
    ];
    for (name, literal, depth) in forms {
        let build = format!("{}{literal}", deep_prelude(255));
        let ok = run_both(&format!("{build}{}", wrap(256 - depth)));
        assert_eq!(ok.0, "", "{name}: 256 段まで作れる");
        let over = run_both(&format!("{build}{}", wrap(257 - depth)));
        assert!(
            over.0.contains(OVERFLOW),
            "{name}: 257 段で overflow: {over:?}"
        );
    }
}

/// VDL-AT-03: 構築の途中のエラーが今と同じく起き、tree と VM で同じ。
#[test]
fn vdl_at_03_checks_keep_position_and_order() {
    let e256 = deep_prelude(256);
    for source in [
        format!("{e256}let d = {{\"a\": e, \"a\": 1}}\n"),
        format!("{e256}let d = [e, 1]\n"),
        "let d = {\"a\": 1, 2: 3}\n".to_string(),
        format!(
            "{}let d = {{\"a\": e, \"b\": e, 1: 2}}\n",
            deep_prelude(255)
        ),
    ] {
        let r = run_both(&source);
        assert_ne!(r.0, "", "エラーになる: {source}");
    }
    let overflow = run_both(&format!("{e256}let d = {{\"a\": e, \"a\": 1}}\n"));
    assert!(overflow.0.contains(OVERFLOW), "{overflow:?}");
    // 重複した key を含むリテラルの fuel が tree と同じ（run_both が確かめる）。
    let ok = run_both(&format!(
        "{}let d = {{\"a\": e, \"b\": 1, \"a\": 1, \"a\": e, \"a\": 2}}\nlet n = len(d)\n",
        deep_prelude(5)
    ));
    assert_eq!(ok.0, "");
}

fn host_chunk(levels: usize, op: OpCode, overwrite_first: bool) -> Chunk {
    // slot 0 に値を置き、各段で `{"a": slot0}` を作って slot 0 へ戻す（取り消しの PR #465 の再現の形）。
    let mut chunk = Chunk::new();
    chunk.max_locals = 1;
    chunk.emit_constant(Value::Int(1), 1);
    for _ in 0..levels {
        chunk.emit_constant(Value::Dict(Tracked::constant(BTreeMap::new())), 1);
        chunk.emit_constant(Value::Str(Tracked::constant("a".to_string())), 1);
        chunk.emit(OpCode::GetLocal(0), 1);
        chunk.emit(op.clone(), 1);
        if overwrite_first {
            // 同じ key を浅い値で上書きしてから入れ子にする（深い値は要約に残る）。
            chunk.emit_constant(Value::Str(Tracked::constant("a".to_string())), 1);
            chunk.emit_constant(Value::Int(1), 1);
            chunk.emit(op.clone(), 1);
        }
        chunk.emit(OpCode::SetLocal(0), 1);
        chunk.emit(OpCode::Pop, 1);
    }
    chunk.emit(OpCode::Return, 1);
    chunk
}

/// VDL-AT-04: ホストが組んだ chunk（`from_trusted`）で、最後の要約し直しを出さなくても、重ねて出しても、
/// 上書きしてから入れ子にしても、256 段を超える入れ子は作れず `overflow` の構造化エラーで止まる。
#[test]
fn vdl_at_04_host_chunk_cannot_exceed_depth_limit() {
    for (label, op, overwrite) in [
        ("途中の挿入だけ", OpCode::DictInsert(false), false),
        ("要約し直しだけ", OpCode::DictInsert(true), false),
        ("上書きしてから入れ子", OpCode::DictInsert(false), true),
    ] {
        let chunk = host_chunk(300, op, overwrite);
        let result = Vm::new(VerifiedChunk::from_trusted(chunk)).run();
        let error = result.expect_err(label);
        assert!(
            error.message().contains(OVERFLOW),
            "{label}: {}",
            error.message()
        );
        assert_eq!(error.error_type(), "overflow", "{label}");
    }
    // 256 段に届かないなら成功する（過剰に止めない）。
    let chunk = host_chunk(100, OpCode::DictInsert(false), false);
    Vm::new(VerifiedChunk::from_trusted(chunk))
        .run()
        .expect("100 段は作れる");
}

// --- VDL-AT-05 -------------------------------------------------------------

const CHECK_TOTAL_FUEL: u64 = 2_000_000;

fn check_budget() -> BudgetConfig {
    let mut config = BudgetConfig::standard(&FakeClock::new()).expect("standard budget");
    config.total_fuel = CHECK_TOTAL_FUEL;
    config
}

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

/// VDL-AT-05: 深度 255 の値 `e` と、1,000 個の key・`"k0": e` / `"k0": 1` の組 1,000 回を含む Dict リテラルを
/// `while true` で評価し続ける script が、確かめ用の budget（fuel の総量だけ 2,000,000）で fuel 超過の
/// terminal で止まり、10 秒以内に終わる（両 backend）。key は List `ks` の要素で書く
/// （key の文字列リテラルは評価ごとに文字列を作り、fuel より先に文字列の生成数の上限に届くため）。
#[test]
fn vdl_at_05_deepest_overwrite_literal_loop_stops_on_fuel() {
    let mut entries: Vec<String> = (0..1_000).map(|i| format!("ks[{i}]: {i}")).collect();
    for _ in 0..1_000 {
        entries.push("ks[0]: e".to_string());
        entries.push("ks[0]: 1".to_string());
    }
    let source = format!(
        "let ks = []\nlet n = 0\nwhile n < 1000\n  push(ks, \"k\" + to_str(n))\n  n = n + 1\nend\n{}try\n  while true\n    let d = {{{}}}\n  end\ncatch err\n  let caught = 1\nend\nlet after = 1\n",
        deep_prelude(255),
        entries.join(", ")
    );
    for use_vm in [false, true] {
        let start = Instant::now();
        let (message, fuel) = run_in_process(&source, use_vm, Duration::from_secs(10));
        let elapsed = start.elapsed();
        assert!(
            message.contains("ステップ上限に達しました"),
            "[vm={use_vm}] fuel 超過の terminal で止まっていない: {message:?}"
        );
        assert!(
            fuel <= CHECK_TOTAL_FUEL && fuel + 1_000 >= CHECK_TOTAL_FUEL,
            "[vm={use_vm}] fuel を使い切っていない: {fuel}"
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "[vm={use_vm}] {elapsed:?}"
        );
    }
}
