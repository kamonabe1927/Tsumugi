//! 防御的テスト: 不正な `Chunk` を公開APIへ渡してもホストを落とさない（AUD-023）
//!
//! `Vm::new` / `Vm::run_repl_chunk` は任意の `Chunk` を受け取れるため、
//! compilerが生成しない命令列でもRustのindex panicやunwrapへ到達してはいけない。
//! 期待する結果は `internal` 種別の構造化エラーである。
//!
//! ライブラリの公開APIだけを使うため、VM側の実装を差し戻してもこのテストは残る。

use std::collections::BTreeMap;

use tsumugi::chunk::Chunk;
use tsumugi::opcode::OpCode;
use tsumugi::value::{Tracked, Value};
use tsumugi::verifier::VerifiedChunk;
use tsumugi::vm::Vm;

/// 未検証の raw chunk を防御的経路で VM へ渡すためのヘルパー（REV-006）。
///
/// `VerifiedChunk::from_trusted` は検証をバイパスするため、compiler が生成しない
/// 不正命令列も VM へ届けられる。これらが host panic せず internal error / limit で
/// 有限停止することを検査するのがこのテストの目的である。
fn unverified(chunk: Chunk) -> VerifiedChunk {
    VerifiedChunk::from_trusted(chunk)
}

/// 不正なChunkを実行し、`internal` エラーのメッセージを返す
fn run_expecting_internal_error(label: &str, chunk: Chunk) -> String {
    let error = match Vm::new(unverified(chunk)).run() {
        Ok(()) => panic!("{label}: 不正な命令列が成功しました"),
        Err(error) => error,
    };
    assert_eq!(
        error.error_type(),
        "internal",
        "{label}: 種別が internal ではありません: {}",
        error.message()
    );
    error.message().to_string()
}

#[test]
fn out_of_range_local_slot_read_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::GetLocal(999), 1);
    chunk.emit(OpCode::Return, 1);

    let message = run_expecting_internal_error("範囲外のlocal読み取り", chunk);
    assert!(
        message.contains("local slotが不正です"),
        "想定外のメッセージ: {message}"
    );
}

#[test]
fn out_of_range_local_slot_write_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit_constant(Value::Int(1), 1);
    chunk.emit(OpCode::SetLocal(999), 1);
    chunk.emit(OpCode::Return, 1);

    let message = run_expecting_internal_error("範囲外のlocal書き込み", chunk);
    assert!(
        message.contains("local slotが不正です"),
        "想定外のメッセージ: {message}"
    );
}

#[test]
fn out_of_range_constant_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::LoadConst(999), 1);
    chunk.emit(OpCode::Return, 1);

    let message = run_expecting_internal_error("範囲外の定数参照", chunk);
    assert!(
        message.contains("定数表の参照が不正です"),
        "想定外のメッセージ: {message}"
    );
}

#[test]
fn out_of_range_upvalue_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::GetUpvalue(0), 1);
    chunk.emit(OpCode::Return, 1);

    let message = run_expecting_internal_error("upvalueを持たないframeでのGetUpvalue", chunk);
    assert!(
        message.contains("upvalueの参照が不正です"),
        "想定外のメッセージ: {message}"
    );
}

#[test]
fn stack_hungry_operands_return_internal_errors() {
    let cases: [(&str, OpCode); 4] = [
        ("FStrConcat", OpCode::FStrConcat(5)),
        ("PopN", OpCode::PopN(10)),
        ("Print", OpCode::Print(3)),
        (
            "CallBuiltin",
            OpCode::CallBuiltin(tsumugi::builtin_registry::BuiltinId::Len, 3),
        ),
    ];

    for (label, op) in cases {
        let mut chunk = Chunk::new();
        chunk.emit(op, 1);
        chunk.emit(OpCode::Return, 1);

        let message = run_expecting_internal_error(label, chunk);
        assert!(
            message.contains("スタックの要素数が不足しています")
                || message.contains("定数表の参照が不正です"),
            "{label}: 想定外のメッセージ: {message}"
        );
    }
}

/// `MakeClosure` のプロトタイプ index が範囲外でも panic せず内部エラーになる（REV-005）。
///
/// capture を隣接 opcode 列から逆算する旧方式を廃止し、プロトタイプ表の index を
/// operand とする。空のプロトタイプ表に対する index はここで防御的に拒否する。
#[test]
fn make_closure_with_out_of_range_prototype_returns_internal_error() {
    let mut chunk = Chunk::new();
    // prototypes が空の状態で index 0 を参照する。
    chunk.emit(OpCode::MakeClosure(0), 1);
    chunk.emit(OpCode::Return, 1);

    let message = run_expecting_internal_error("範囲外プロトタイプのMakeClosure", chunk);
    assert!(
        message.contains("MakeClosure のプロトタイプ index が範囲外です"),
        "想定外のメッセージ: {message}"
    );
}

/// 行番号表が命令列と対応していないChunkでもpanicしない
#[test]
fn missing_line_table_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::Return, 1);
    chunk.lines.clear();

    let message = run_expecting_internal_error("行番号のないChunk", chunk);
    assert!(message.contains("行番号"), "想定外のメッセージ: {message}");
}

/// `try` 命令が `dispatch` へ直接到達してもpanicしない
#[test]
fn try_opcode_reaching_dispatch_does_not_panic() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::SetupTry(0), 1);
    chunk.emit(OpCode::GetLocal(999), 1);
    chunk.emit(OpCode::Return, 1);

    // SetupTry自体はrun_framesが処理する。ハンドラ登録後の不正命令でも
    // catch経路へ入り、host panicにはならない（結果の成否は問わない）。
    let _ = Vm::new(unverified(chunk)).run();
}

/// fix-vm-loop-control-outside-loop（VLC-AT-04）: ループの外の `break` / `continue` の専用命令を
/// 手組みの chunk（余分な `TeardownTry`・ハンドラ無し・top-level の frame 1 段）で実行しても
/// panic せず、`control_flow` の runtime error になる。
#[test]
fn loop_control_outside_loop_opcodes_do_not_panic() {
    for (op, message) in [
        (OpCode::BreakOutsideLoop, "break"),
        (OpCode::ContinueOutsideLoop, "continue"),
    ] {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::TeardownTry, 3);
        chunk.emit(OpCode::TeardownTry, 3);
        chunk.emit(op, 3);
        chunk.emit(OpCode::Return, 3);
        let error = Vm::new(unverified(chunk))
            .run()
            .expect_err("専用命令が error にならなかった");
        assert_eq!(error.error_type(), "control_flow", "{}", error.message());
        assert_eq!(error.line(), 3);
        assert!(error.message().contains(message), "{}", error.message());
    }
}

/// REV-006 層1 / F1-AT-06: `Jump(0)` 自己ループが instruction watchdog で有限停止する。
///
/// F2b-AT-03・F2c-AT-05: `Jump` は fuel を課金しない（fuel の課金点は compiler が出す `Charge` と、builtin の
/// 実行が直接課金する callback・host call attempt だけ。execution-control §14 F-1・F-2b・F-2c）。停止させるのは fuel ではなく watchdog の (W1)「同じ frame で ip が
/// 後退・停滞」で、上限（`total_fuel × 2 + 16`）を超えると fuel と同じ `limit` error になる。
#[test]
fn jump_self_loop_halts_with_limit() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::Jump(0), 1); // index 0 へ無条件ジャンプ（自己ループ）
    let mut vm = Vm::new(unverified(chunk));
    vm.set_max_steps(1000);
    let error = vm
        .run()
        .expect_err("Jump(0) 自己ループが停止しませんでした");
    assert_eq!(
        error.error_type(),
        "limit",
        "想定外の種別: {}",
        error.message()
    );
    assert!(
        error.message().contains("ステップ上限に達しました"),
        "想定外のメッセージ: {}",
        error.message()
    );
    // fuel ではなく watchdog が止めたこと（fuel は 1 も消費していない）。
    assert_eq!(
        vm.budget_usage().committed.fuel,
        0,
        "Jump が fuel を課金した"
    );
    assert_eq!(
        vm.watchdog_ticks(),
        2 * 1000 + 16 + 1,
        "watchdog の上限（total_fuel × 2 + 16）を超えた時点で止まっていない"
    );
}

/// F1-AT-09: watchdog の上限到達は try/catch で捕捉できない（fuel の上限到達と同じ terminal）。
#[test]
fn watchdog_limit_is_not_catchable() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::SetupTry(2), 1); // 0: catch 先頭は 2
    chunk.emit(OpCode::Jump(1), 1); // 1: 自己ループ（try の中）
    chunk.emit(OpCode::Pop, 1); // 2: catch（捕捉された error 値を捨てる）
    chunk.emit(OpCode::Return, 1); // 3
    let mut vm = Vm::new(unverified(chunk));
    vm.set_max_steps(100);
    let error = vm
        .run()
        .expect_err("watchdog の上限到達が catch されて正常終了しました");
    assert_eq!(
        error.error_type(),
        "limit",
        "想定外の種別: {}",
        error.message()
    );
}

/// REV-006 層1 / F1-AT-06 / F2b-AT-03 / F2c-AT-05: 後方 `Loop(0)` 迂回ループが有限停止する（`Loop` 自体は fuel を
/// 課金しない。手組みで `Charge` を省いた `Loop` は watchdog の (W1) で `limit` として止まる）。
#[test]
fn backward_loop_halts_with_limit() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::Loop(0), 1); // index 0 へ後方ジャンプ（自己ループ）
    let mut vm = Vm::new(unverified(chunk));
    vm.set_max_steps(1000);
    let error = vm
        .run()
        .expect_err("Loop(0) 迂回ループが停止しませんでした");
    assert_eq!(
        error.error_type(),
        "limit",
        "想定外の種別: {}",
        error.message()
    );
}

/// REV-006 層1 / F1-AT-06 / F2b-AT-03: `PrepareCall` を省いた raw `Call` の再帰ループが有限停止する。
///
/// raw `Call` は fuel を課金しないが、frame を積むたびに watchdog の (W2) が進む。深度上限
/// （先に到達）または watchdog の上限（`limit`）のいずれかで必ず有限停止し、host panic しない。
#[test]
fn prepare_call_less_recursion_halts() {
    let mut recursive = Chunk::new();
    recursive.name = "raw_recursive".to_string();
    recursive.emit(OpCode::GetLocal(0), 1); // 自身（slot 0）を積む
    recursive.emit(OpCode::Call(0), 1); // PrepareCall なしで自己呼び出し
    recursive.emit(OpCode::ReturnValue, 1);
    recursive.max_locals = 1;

    let mut body = Chunk::new();
    let proto = tsumugi::chunk::FunctionPrototype {
        name: "raw_recursive".to_string(),
        arity: 0,
        params: Vec::new(),
        chunk: std::rc::Rc::new(recursive),
        captures: Vec::new(),
    };
    body.add_prototype(proto);
    body.emit(OpCode::MakeClosure(0), 1);
    body.emit(OpCode::Call(0), 1);
    body.emit(OpCode::Return, 1);
    body.max_locals = 0;

    let mut vm = Vm::new(unverified(body));
    vm.set_max_steps(100_000);
    let error = vm
        .run()
        .expect_err("raw Call の再帰ループが停止しませんでした");
    // 深度上限（overflow）または step 上限（limit）のいずれかで有限停止する。
    assert!(
        matches!(error.error_type(), "overflow" | "limit"),
        "想定外の種別: {} / {}",
        error.error_type(),
        error.message()
    );
}

#[test]
fn repl_rolls_back_malformed_chunk_and_recovers() {
    let mut vm = Vm::new_repl();

    // LoadConstで一時値を積んだ後に失敗させ、入力開始時の空stackへ戻ることを検証する。
    let mut malformed = Chunk::new();
    malformed.emit_constant(Value::Int(1), 1);
    malformed.emit(OpCode::SetLocal(999), 1);
    malformed.emit(OpCode::Return, 1);

    let error = vm
        .run_repl_chunk(unverified(malformed))
        .expect_err("不正なREPL chunkが成功しました");
    assert_eq!(error.error_type(), "internal");
    assert!(
        error.message().contains("local slotが不正です"),
        "想定外のメッセージ: {}",
        error.message()
    );

    // rollbackされていれば、前の入力が積んだ値をPopできない。
    let mut stack_probe = Chunk::new();
    stack_probe.emit(OpCode::Pop, 2);
    stack_probe.emit(OpCode::Return, 2);
    let error = vm
        .run_repl_chunk(unverified(stack_probe))
        .expect_err("失敗した入力のstack値が次の入力へ漏洩しています");
    assert_eq!(error.error_type(), "internal");

    // 防御エラーが続いても、後続の正常な入力を受け付けられる。
    let mut valid = Chunk::new();
    valid.emit(OpCode::Return, 3);
    vm.run_repl_chunk(unverified(valid))
        .expect("不正な入力の後にREPL VMが回復しませんでした");
}

/// VBC-AT-05（fix-vm-builtin-call-lowering）: `JumpIfBuiltinMark` の印の位置に要素が無い、
/// または引数の数が `usize::MAX` でも host panic せず internal error になる。
#[test]
fn jump_if_builtin_mark_without_operands_returns_internal_error() {
    let mut chunk = Chunk::new();
    chunk.emit(OpCode::JumpIfBuiltinMark(2, 1), 1);
    chunk.emit(OpCode::Return, 1);
    run_expecting_internal_error("印の位置に要素が無い", chunk);

    let mut chunk = Chunk::new();
    chunk.emit(OpCode::JumpIfBuiltinMark(usize::MAX, 1), 1);
    chunk.emit(OpCode::Return, 1);
    run_expecting_internal_error("引数の数が usize::MAX", chunk);
}

/// VBC-AT-05: 印（Null）を取り除いた後に builtin の後処理へ飛んでも、引数が足りなければ
/// internal error になる。印が Null でない（user 経路の callee 位置）ときは何もせず次の
/// `Call` に進み、callee 検査の `not_callable` で止まる（host panic しない）。
#[test]
fn misplaced_builtin_mark_returns_structured_error() {
    let mut chunk = Chunk::new();
    let null = chunk.add_constant(Value::Null);
    chunk.emit(OpCode::LoadConst(null), 1); // 印
    chunk.emit(OpCode::JumpIfBuiltinMark(0, 3), 1); // 印を取り除いて jump
    chunk.emit(OpCode::Return, 1);
    let abs = tsumugi::builtin_registry::id_of("abs").expect("abs");
    chunk.emit(OpCode::CallBuiltin(abs, 1), 1); // 引数が無い
    chunk.emit(OpCode::Return, 1);
    run_expecting_internal_error("印の後の引数不足", chunk);

    let mut chunk = Chunk::new();
    let one = chunk.add_constant(Value::Int(1));
    chunk.emit(OpCode::LoadConst(one), 1); // 印ではない値
    chunk.emit(OpCode::JumpIfBuiltinMark(0, 4), 1); // 何もしない
    chunk.emit(OpCode::Call(0), 1);
    chunk.emit(OpCode::Return, 1);
    let error = Vm::new(unverified(chunk))
        .run()
        .expect_err("callee でない値の Call が成功しました");
    assert_eq!(error.error_type(), "type", "{}", error.message());
}

/// PSW-AT-05（fix-push-snapshot-writeback）: snapshot の無い手組みの `ListPushBinding` は、
/// operand stack が足りなくても host panic せず `internal` error で終わる。
#[test]
fn psw_at_05_list_push_binding_without_snapshot_returns_error() {
    use tsumugi::opcode::MutationTarget;

    // stack が空。
    let mut chunk = Chunk::new();
    chunk.emit(
        OpCode::ListPushBinding(MutationTarget::Global("xs".into())),
        1,
    );
    chunk.emit(OpCode::Return, 1);
    run_expecting_internal_error("stack が空の ListPushBinding", chunk);

    // value だけで snapshot が無い（stack が 1 つ足りない）。
    let mut chunk = Chunk::new();
    chunk.emit_constant(Value::Int(1), 1);
    chunk.emit(
        OpCode::ListPushBinding(MutationTarget::Global("xs".into())),
        1,
    );
    chunk.emit(OpCode::Return, 1);
    run_expecting_internal_error("snapshot の無い ListPushBinding", chunk);
}

/// F2c-AT-05: 正規 compiler 出力の無限ループ・無限再帰は、版 2 の課金でも watchdog の上限
/// （`total_fuel × 2 + 16`）より先に fuel の上限で止まる（ループの各反復は loop iteration 2 以上、
/// 呼び出しは invocation 5 以上を払う）。
#[test]
fn f2c_at_05_fuel_limit_comes_before_watchdog() {
    use tsumugi::compiler::Compiler;
    use tsumugi::lexer::Lexer;
    use tsumugi::parser::Parser;
    let sources = [
        "while true\nend\n",
        "let i = 0\nwhile true\n  i = i + 1\n  if i > 0\n    continue\n  end\nend\n",
        // `range` の要素数は版 3 から 1 回で払うので、fuel の上限（1000）より小さい要素数にする。
        "for x in range(0, 400)\nend\n",
        "fn f(n)\n  return f(n + 1)\nend\nf(0)\n",
    ];
    for source in sources {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("parse");
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::new(chunk);
        let fuel = 1000;
        vm.set_max_steps(fuel);
        let error = vm.run().expect_err("停止しませんでした");
        assert_eq!(error.error_type(), "limit", "{source}: {}", error.message());
        // fuel の上限で止まった（使い切る直前まで課金済み）。watchdog の tick は上限に達していない。
        assert!(
            vm.budget_usage().committed.fuel > fuel - 10,
            "{source}: fuel ではなく別の上限で止まった"
        );
        assert!(
            vm.watchdog_ticks() <= 2 * fuel + 16,
            "{source}: watchdog の上限に先に達した"
        );
    }
}

// --- VDL-AT-04（fix-vm-dict-literal-depth-settle）-------------------------------

const DEPTH_OVERFLOW: &str = "値のネストが深すぎます";

/// host chunk の組み方。
#[derive(Clone, Copy)]
enum Shape {
    /// 各段で `{"a": slot0}` を作って slot 0 へ戻す（取り消しの PR #465 の再現の形）。
    Plain,
    /// 同じ key を浅い値で上書きしてから入れ子にする（深い値は要約に残る）。
    OverwriteThenNest,
    /// 構築中の Dict を `SetLocal` で別の slot（slot 1）と共有してから浅い値で上書きし、
    /// 共有した側を入れ子にする。`OpCode` に `Dup` は無いので、`Dup` してから要約し直す並びの読み替え。
    SharedThenOverwrite,
}

fn host_chunk(levels: usize, op: OpCode, shape: Shape) -> Chunk {
    let mut chunk = Chunk::new();
    chunk.max_locals = 2;
    chunk.emit_constant(Value::Int(1), 1); // slot 0
    chunk.emit_constant(Value::Int(0), 1); // slot 1（共有の相手）
    for _ in 0..levels {
        chunk.emit_constant(Value::Dict(Tracked::constant(BTreeMap::new())), 1);
        chunk.emit_constant(Value::Str(Tracked::constant("a".to_string())), 1);
        chunk.emit(OpCode::GetLocal(0), 1);
        chunk.emit(op.clone(), 1);
        match shape {
            Shape::Plain => {}
            Shape::OverwriteThenNest => {
                chunk.emit_constant(Value::Str(Tracked::constant("a".to_string())), 1);
                chunk.emit_constant(Value::Int(1), 1);
                chunk.emit(op.clone(), 1);
            }
            Shape::SharedThenOverwrite => {
                chunk.emit(OpCode::SetLocal(1), 1);
                chunk.emit_constant(Value::Str(Tracked::constant("a".to_string())), 1);
                chunk.emit_constant(Value::Int(1), 1);
                chunk.emit(op.clone(), 1);
                // 上書きした側を捨て、共有していた（深い）側を次の段の値にする。
                chunk.emit(OpCode::Pop, 1);
                chunk.emit(OpCode::GetLocal(1), 1);
            }
        }
        chunk.emit(OpCode::SetLocal(0), 1);
        chunk.emit(OpCode::Pop, 1);
    }
    chunk.emit(OpCode::Return, 1);
    chunk
}

/// VDL-AT-04: ホストが組んだ chunk（`from_trusted`）で、最後の要約し直しを出さなくても、重ねて出しても、
/// 上書きしてから入れ子にしても、構築中の Dict を共有してから要約し直しても、256 段を超える入れ子は
/// 作れず `overflow` の構造化エラーで止まる。
#[test]
fn vdl_at_04_host_chunk_cannot_exceed_depth_limit() {
    for (label, op, shape) in [
        ("途中の挿入だけ", OpCode::DictInsert(false), Shape::Plain),
        ("要約し直しだけ", OpCode::DictInsert(true), Shape::Plain),
        (
            "上書きしてから入れ子",
            OpCode::DictInsert(false),
            Shape::OverwriteThenNest,
        ),
        (
            "共有してから上書き（途中の挿入）",
            OpCode::DictInsert(false),
            Shape::SharedThenOverwrite,
        ),
        (
            "共有してから上書き（要約し直し）",
            OpCode::DictInsert(true),
            Shape::SharedThenOverwrite,
        ),
    ] {
        let chunk = host_chunk(300, op, shape);
        let result = Vm::new(VerifiedChunk::from_trusted(chunk)).run();
        let error = result.expect_err(label);
        assert!(
            error.message().contains(DEPTH_OVERFLOW),
            "{label}: {}",
            error.message()
        );
        assert_eq!(error.error_type(), "overflow", "{label}");
    }
    // 256 段に届かないなら成功する（過剰に止めない）。
    for shape in [Shape::Plain, Shape::SharedThenOverwrite] {
        let chunk = host_chunk(100, OpCode::DictInsert(false), shape);
        Vm::new(VerifiedChunk::from_trusted(chunk))
            .run()
            .expect("100 段は作れる");
    }
}
