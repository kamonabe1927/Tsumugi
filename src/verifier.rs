//! バイトコード検証（REV-006）
//!
//! VM が実行する bytecode を、検証を通過した [`VerifiedChunk`] に限定するための検証層。
//! ホストが構築・改変した bytecode の構造的健全性を compile / link 時に一度だけ検査し、
//! VM 実行時の防御的分岐（AUD-023 の `require_*` ヘルパー）が「起こり得るが正常運用では
//! 到達しない」経路として残る前提を確立する。
//!
//! 停止性（step 予算での必ずの終了）の正本は VM の per-instruction step 課金であり、
//! この verifier ではない。verifier は早期拒否・不変条件の明文化・defense-in-depth を担う。

use crate::chunk::Chunk;
use crate::opcode::{CaptureDesc, MutationTarget, OpCode};

/// 検証を通過した [`Chunk`]（REV-006）。
///
/// 生成は [`verify`] 経由のみ（`inner` は非公開）。VM の公開入口はこの型だけを受け取る。
/// `Clone` は検証状態を保つ（再検証不要）。`PartialEq` は `inner` の等価で定義する。
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedChunk {
    inner: Chunk,
}

impl VerifiedChunk {
    /// 検証済みの `Chunk` への読み取り専用アクセサ。
    ///
    /// VM は code / constants / lines / prototypes をこのアクセサ経由で参照する。
    pub fn chunk(&self) -> &Chunk {
        &self.inner
    }

    /// 検証済み `Chunk` を取り出す（VM が root frame を構築する際に使う）。
    pub fn into_inner(self) -> Chunk {
        self.inner
    }

    /// 検証を skip して `VerifiedChunk` を直接構築する（検証をバイパスする）。
    ///
    /// 正規 compiler 出力（`compile` / `compile_repl_line` の戻り値）は構造的に健全なので、
    /// verify の再走を避けるためこの経路を使う。それ以外（ホスト構築 bytecode）は
    /// 通常 [`verify`] を通す。
    ///
    /// この関数は検証を行わないため、防御的テストや raw bytecode 実験のための
    /// unstable な経路である（`verifier` module 自体が `unstable-bytecode` feature 下でのみ
    /// 公開される）。未検証の chunk を渡しても VM は host panic せず、per-instruction step
    /// 課金と `require_*` 防御により有限停止する（REV-006 層1）。
    pub fn from_trusted(chunk: Chunk) -> Self {
        VerifiedChunk { inner: chunk }
    }
}

/// bytecode 検証の失敗種別（REV-006）。
///
/// 生値・オフセットは保持せず、種別と位置種別のみを表す。script からは到達しないため、
/// エラー文面には operand の生値やスタック内容を含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkVerifyError {
    /// 行番号表の長さが命令列と一致しない（V1）。
    BadLineTable,
    /// 定数参照 index が範囲外（V2）。
    BadConstant,
    /// local slot が宣言 local 数の範囲外（V3）。
    BadLocalSlot,
    /// upvalue index が capture 数の範囲外（V4）。
    BadUpvalue,
    /// capture 記述子が親プロトタイプの範囲外（V5）。
    BadCapture,
    /// jump / loop / try target が範囲外（V6）。
    BadJumpTarget,
    /// CallBuiltin の builtin id が registry に存在しない（V7）。
    UnknownBuiltin,
    /// stack operand（arg 数など）が変換不能（V8）。
    BadOperand,
    /// try 構造（SetupTry / TeardownTry の対応）が不正（V9）。
    BadTryStructure,
    /// bytecode に出てはならない種別の `Charge`（builtin callback・host function 呼び出し。V10）。
    BadChargeKind,
    /// block の scope の heap 課金の frame（`HeapFrameEnter` / `HeapFrameExit` / `HeapBinding`）が
    /// 釣り合わない（V11。vm-parity-for-iter-peak-heap）。
    BadHeapFrame,
}

impl ChunkVerifyError {
    /// 内部エラーへ載せる安定した固定文字列（生値を含めない）。
    ///
    /// `internal(line, detail)` の `detail` として使う。第3.4節の
    /// 「VM/Compiler 不変条件違反」に対応する。
    pub fn stable_detail(&self) -> &'static str {
        match self {
            ChunkVerifyError::BadLineTable => {
                "bytecode 検証に失敗しました: 行番号表が命令列と一致しません"
            }
            ChunkVerifyError::BadConstant => "bytecode 検証に失敗しました: 定数参照が範囲外です",
            ChunkVerifyError::BadLocalSlot => {
                "bytecode 検証に失敗しました: local slot が範囲外です"
            }
            ChunkVerifyError::BadUpvalue => {
                "bytecode 検証に失敗しました: upvalue index が範囲外です"
            }
            ChunkVerifyError::BadCapture => {
                "bytecode 検証に失敗しました: capture 記述子が範囲外です"
            }
            ChunkVerifyError::BadJumpTarget => {
                "bytecode 検証に失敗しました: jump target が範囲外です"
            }
            ChunkVerifyError::UnknownBuiltin => {
                "bytecode 検証に失敗しました: 未登録の builtin id です"
            }
            ChunkVerifyError::BadOperand => "bytecode 検証に失敗しました: operand が不正です",
            ChunkVerifyError::BadTryStructure => "bytecode 検証に失敗しました: try 構造が不正です",
            ChunkVerifyError::BadChargeKind => {
                "bytecode 検証に失敗しました: Charge の種別が不正です"
            }
            ChunkVerifyError::BadHeapFrame => {
                "bytecode 検証に失敗しました: heap の frame の入口と出口が釣り合いません"
            }
        }
    }
}

impl From<ChunkVerifyError> for crate::error::TsumugiError {
    /// verifier 拒否を「VM/Compiler 不変条件違反」の internal error へ写像する（REV-006）。
    ///
    /// 第3.4節に従い `internal(line, detail)` を用い、`detail` は種別ごとの固定文字列
    /// （生値・operand・スタック内容を含めない）。script からは到達しないため trace は付けない。
    fn from(err: ChunkVerifyError) -> Self {
        crate::error::TsumugiError::internal(0, err.stable_detail())
    }
}

/// `Chunk` を検証し、失敗時は internal `TsumugiError` を返す（REV-006）。
///
/// ホストが raw bytecode を構築して VM へ渡す経路（`unstable-bytecode`）で、
/// verifier 拒否を安定した internal error として受け取るための便宜関数。
pub fn verify_or_internal_error(chunk: Chunk) -> Result<VerifiedChunk, crate::error::TsumugiError> {
    verify(chunk).map_err(Into::into)
}

/// `Chunk` を検証して `VerifiedChunk` へ昇格させる（REV-006）。
///
/// 関数プロトタイプを含め chunk 木の全 code に対して V1〜V13 を検査する。検査は一度だけ行い、
/// 成功なら `VerifiedChunk`、失敗なら最初の違反を `ChunkVerifyError` で返す。
pub fn verify(chunk: Chunk) -> Result<VerifiedChunk, ChunkVerifyError> {
    // top-level chunk は upvalue を持たない。
    verify_chunk(&chunk, 0, false)?;
    Ok(VerifiedChunk { inner: chunk })
}

/// 1 つの chunk（および子プロトタイプ）を再帰的に検査する。
///
/// `upvalue_count` は、この chunk を参照する親プロトタイプの capture 数（top-level は 0）。
/// 関数本体の `GetUpvalue` / `SetUpvalue` / `SetIndex(Upvalue)` はこの数で範囲検査する（V4）。
/// `function_body` は関数のプロトタイプの chunk か（V11 で本体の直下の `HeapBinding` を許す）。
fn verify_chunk(
    chunk: &Chunk,
    upvalue_count: usize,
    function_body: bool,
) -> Result<(), ChunkVerifyError> {
    let code_len = chunk.code.len();

    // (V1) 行番号表整合
    if chunk.lines.len() != code_len {
        return Err(ChunkVerifyError::BadLineTable);
    }

    // jump target は「末尾（= 暗黙 return 位置）」を許すため 0..=code_len を有効とする。
    let jump_target_ok = |target: usize| target <= code_len;

    for op in &chunk.code {
        match op {
            // (V2) 定数参照。LoadConstRaw（f-string リテラル専用、REV-015 Slice 6）も
            // 同じ定数 index 範囲検査を受ける。
            OpCode::LoadConst(i) | OpCode::LoadConstRaw(i) => {
                if *i >= chunk.constants.len() {
                    return Err(ChunkVerifyError::BadConstant);
                }
            }

            // (V3) local slot
            OpCode::GetLocal(s)
            | OpCode::SetLocal(s)
            | OpCode::LenLocal(s)
            | OpCode::IndexLocal(s) => {
                if *s >= chunk.max_locals {
                    return Err(ChunkVerifyError::BadLocalSlot);
                }
            }
            OpCode::RegisterGlobal(_, slot) => {
                if *slot >= chunk.max_locals {
                    return Err(ChunkVerifyError::BadLocalSlot);
                }
            }

            // (V4) upvalue index
            OpCode::GetUpvalue(i) | OpCode::SetUpvalue(i) => {
                if *i >= upvalue_count {
                    return Err(ChunkVerifyError::BadUpvalue);
                }
            }

            // (V3)/(V4) SetIndex / ListPushBinding / PopBinding は対象 binding 種別で分岐
            OpCode::SetIndex(target)
            | OpCode::ListPushBinding(target)
            | OpCode::PopBinding(target) => match target {
                MutationTarget::Local(s) => {
                    if *s >= chunk.max_locals {
                        return Err(ChunkVerifyError::BadLocalSlot);
                    }
                }
                MutationTarget::Upvalue(i) => {
                    if *i >= upvalue_count {
                        return Err(ChunkVerifyError::BadUpvalue);
                    }
                }
                MutationTarget::Global(_) => {}
            },

            // (V6) jump target 範囲
            OpCode::Jump(t)
            | OpCode::JumpIfFalse(t)
            | OpCode::JumpIfFalseKeep(t)
            | OpCode::JumpIfTrueKeep(t)
            | OpCode::Loop(t)
            | OpCode::JumpIfGlobalDefined(_, t)
            | OpCode::JumpIfBuiltinMark(_, t) => {
                if !jump_target_ok(*t) {
                    return Err(ChunkVerifyError::BadJumpTarget);
                }
            }

            // (V9) try 構造: SetupTry の catch target が範囲内であること。
            // TeardownTry の対応は、break/continue が余分な TeardownTry を発行し得るため
            // 線形カウントでは検査せず（valid 出力を誤拒否しない）、VM 側は空の
            // try_handlers への TeardownTry を安全に無視する（host panic しない）。
            OpCode::SetupTry(t) => {
                if !jump_target_ok(*t) {
                    return Err(ChunkVerifyError::BadJumpTarget);
                }
            }

            // (V10) `Charge` の種別。host call attempt は builtin の実行（Rust 側）が直接課金するので
            // bytecode に出てはならない（F-2b Q2 = A、F-2c で種別を §4.1 に付け直した）。
            OpCode::Charge(kind) => {
                if !kind.allowed_in_bytecode() {
                    return Err(ChunkVerifyError::BadChargeKind);
                }
            }

            // (V7) builtin id
            OpCode::CallBuiltin(id, _) => {
                if !crate::builtin_registry::is_registered(*id) {
                    return Err(ChunkVerifyError::UnknownBuiltin);
                }
            }

            // (V5) capture 記述子は MakeClosure が参照するプロトタイプ側で検査する。
            // ここでは proto index の範囲を確認する。
            OpCode::MakeClosure(proto_index) => {
                if *proto_index >= chunk.prototypes.len() {
                    return Err(ChunkVerifyError::BadCapture);
                }
            }

            // (V8) stack operand。operand は usize のため型で非負が保証され、
            // 32-bit target でも usize=u32 で表現可能。REV-010 の i64→usize 迂回は
            // ここではなく数値変換側で扱う。現状は追加拒否条件を持たない。
            OpCode::PopN(_)
            | OpCode::Print(_)
            | OpCode::FStrConcat(_)
            | OpCode::Call(_)
            | OpCode::ValidateCall(_) => {}

            // 残りの命令は operand に検証対象の index を持たない。
            _ => {}
        }
    }

    // (V11) block の scope の heap 課金の frame の釣り合い（vm-parity-for-iter-peak-heap）。
    verify_heap_frames(chunk, function_body)?;

    // (V13) 定義の時点の捕捉の名前の列（vm-parity-binding-journal-heap、issue #633 の Q1=A）。
    verify_capture_names(chunk, function_body)?;

    // (V5) 各プロトタイプの capture 記述子が親（この chunk）の範囲内であること。
    // Local(slot) は親の宣言 local 数、Upvalue(index) は親の upvalue 数で検査する。
    for proto in &chunk.prototypes {
        for cap in &proto.captures {
            match cap {
                CaptureDesc::Local(slot) => {
                    if *slot >= chunk.max_locals {
                        return Err(ChunkVerifyError::BadCapture);
                    }
                }
                CaptureDesc::Upvalue(index) => {
                    if *index >= upvalue_count {
                        return Err(ChunkVerifyError::BadCapture);
                    }
                }
            }
        }
        // (V12) 同じ名前の前の binding の対の列（vm-parity-binding-slot-heap、BSH-AT-07）。列は関数の本体の
        // chunk が持ち（判断役が選択（issue #628）Q1=A）、prototype の `arity` で見る。引数の slot は
        // 1..=arity の範囲にあり、前の slot はその slot より小さく、引数の slot は昇順に並ぶ（VM の呼び出しの
        // 入口は列を先頭から 1 つずつ進めて引く）。
        let mut last_slot = 0usize;
        for &(slot, previous) in &proto.chunk.same_name_params {
            if slot == 0 || slot > proto.arity || previous >= slot || slot <= last_slot {
                return Err(ChunkVerifyError::BadLocalSlot);
            }
            last_slot = slot;
        }
        // (V13) 定義の時点の捕捉の名前の列（vm-parity-binding-journal-heap、判断役が選択（PR #631）Q3=A、
        // issue #633 の Q1=A）。子の要素の親の添字は、この chunk（外側の関数の本体）の同じ列の範囲にあり、指す
        // 要素の名前の番号が子の要素と同じである。トップレベルの chunk は列を持たないので、トップレベルで定義
        // した関数の要素は添字を持たない（範囲の外になる）。列そのものの検査は下の `verify_capture_names`。
        for entry in &proto.chunk.capture_names {
            if let Some(parent) = entry.parent {
                match chunk.capture_names.get(parent as usize) {
                    Some(outer) if outer.name == entry.name => {}
                    _ => return Err(ChunkVerifyError::BadCapture),
                }
            }
        }
        // プロトタイプ木を再帰検査する。子の upvalue 数はこのプロトタイプの capture 数。
        verify_chunk(&proto.chunk, proto.captures.len(), true)?;
    }

    Ok(())
}

/// (V13) 定義の時点の捕捉の名前の列（[`Chunk::capture_names`]）を検査する（vm-parity-binding-journal-heap、
/// issue #633 の Q1=A）。列は関数の本体の chunk だけが持ち、名前の番号は名前表の長さ未満で、昇順に並んで
/// 重複しない（VM の `MakeClosure` の二分探索と呼び出しの入口の名前表の引き方の前提）。
fn verify_capture_names(chunk: &Chunk, function_body: bool) -> Result<(), ChunkVerifyError> {
    if chunk.capture_names.is_empty() {
        return Ok(());
    }
    if !function_body {
        return Err(ChunkVerifyError::BadCapture);
    }
    let table_len = chunk
        .capture_name_table
        .as_deref()
        .map_or(0, |table| table.len());
    let mut last: Option<u32> = None;
    for entry in &chunk.capture_names {
        if entry.name as usize >= table_len || last.is_some_and(|last| entry.name <= last) {
            return Err(ChunkVerifyError::BadCapture);
        }
        last = Some(entry.name);
    }
    Ok(())
}

/// (V11) block の scope の heap 課金の frame の釣り合いを、到達できる命令の上で検査する
/// （vm-parity-for-iter-peak-heap）。
///
/// 各命令の入口で開いている frame の数（深さ）を、命令の列と飛び先に沿って伝える。
/// `HeapFrameEnter` は 1 つ開き、`HeapFrameExit(n)` は n 個閉じる（開いている数を超えて閉じない）。
/// `HeapBinding` は frame の中か、関数の本体の直下（`function_body`。VM が呼び出しの単位の frame に持つ。
/// vm-parity-binding-slot-heap）でしか置けない。`SetupTry` の catch の飛び先は、例外の配送が catch の
/// 本体の frame を開くので、`SetupTry` の時点の深さ + 1 で着く。`Return`・`ReturnValue`（call frame を
/// 畳むときに開いている frame を戻す）と、到達で必ず error になる命令には後続が無い。合流点の深さは
/// どの経路からも同じで、命令の列の末尾（暗黙の終わり）には深さ 0 で着く。jump の飛び先の範囲は V6 が
/// 先に検査している。
fn verify_heap_frames(chunk: &Chunk, function_body: bool) -> Result<(), ChunkVerifyError> {
    let code_len = chunk.code.len();
    let mut depth_at: Vec<Option<usize>> = vec![None; code_len + 1];
    let mut work: Vec<usize> = Vec::new();
    let reach = |ip: usize,
                 depth: usize,
                 depth_at: &mut Vec<Option<usize>>,
                 work: &mut Vec<usize>|
     -> Result<(), ChunkVerifyError> {
        let slot = depth_at
            .get_mut(ip)
            .ok_or(ChunkVerifyError::BadJumpTarget)?;
        match slot {
            Some(known) if *known != depth => Err(ChunkVerifyError::BadHeapFrame),
            Some(_) => Ok(()),
            None => {
                *slot = Some(depth);
                work.push(ip);
                Ok(())
            }
        }
    };
    reach(0, 0, &mut depth_at, &mut work)?;
    while let Some(ip) = work.pop() {
        let depth = depth_at[ip].unwrap_or(0);
        if ip == code_len {
            if depth != 0 {
                return Err(ChunkVerifyError::BadHeapFrame);
            }
            continue;
        }
        let next = ip + 1;
        match &chunk.code[ip] {
            OpCode::HeapFrameEnter(_) => reach(next, depth + 1, &mut depth_at, &mut work)?,
            OpCode::HeapFrameExit(count) => {
                let rest = depth
                    .checked_sub(*count)
                    .ok_or(ChunkVerifyError::BadHeapFrame)?;
                if *count == 0 {
                    return Err(ChunkVerifyError::BadHeapFrame);
                }
                reach(next, rest, &mut depth_at, &mut work)?;
            }
            OpCode::HeapBinding(_, slot, previous) => {
                if depth == 0 && !function_body {
                    return Err(ChunkVerifyError::BadHeapFrame);
                }
                if *slot >= chunk.max_locals || previous.is_some_and(|p| p >= *slot) {
                    return Err(ChunkVerifyError::BadLocalSlot);
                }
                reach(next, depth, &mut depth_at, &mut work)?;
            }
            OpCode::Jump(target) | OpCode::Loop(target) => {
                reach(*target, depth, &mut depth_at, &mut work)?
            }
            OpCode::JumpIfFalse(target)
            | OpCode::JumpIfFalseKeep(target)
            | OpCode::JumpIfTrueKeep(target)
            | OpCode::JumpIfGlobalDefined(_, target)
            | OpCode::JumpIfBuiltinMark(_, target) => {
                reach(*target, depth, &mut depth_at, &mut work)?;
                reach(next, depth, &mut depth_at, &mut work)?;
            }
            OpCode::SetupTry(target) => {
                reach(*target, depth + 1, &mut depth_at, &mut work)?;
                reach(next, depth, &mut depth_at, &mut work)?;
            }
            OpCode::Return
            | OpCode::ReturnValue
            | OpCode::BreakOutsideLoop
            | OpCode::ContinueOutsideLoop => {}
            _ => reach(next, depth, &mut depth_at, &mut work)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{Chunk, FunctionPrototype};
    use crate::compiler::Compiler;
    use crate::lexer::Lexer;
    use crate::opcode::OpCode;
    use crate::parser::Parser;
    use crate::value::Value;
    use std::rc::Rc;

    /// source を compile して raw Chunk を得る（compiler は VerifiedChunk を返すため中身を取り出す）。
    fn compile(source: &str) -> Chunk {
        let tokens = Lexer::new(source).tokenize();
        let program = Parser::new(tokens).parse().expect("parse に失敗");
        Compiler::new()
            .compile(&program)
            .expect("compile に失敗")
            .into_inner()
    }

    /// ループの外の `break` / `continue` の compiler 出力（専用命令）は verify を通る
    /// （fix-vm-loop-control-outside-loop、VLC-AT-04）。
    #[test]
    fn accepts_loop_control_outside_loop_output() {
        let source = r#"
            try
                break
            catch e
                continue
            end
            fn f()
                try
                    try
                        continue
                    catch a
                        break
                    end
                catch b
                    print(b)
                end
            end
            let g = fn()
                break
            end
        "#;
        let chunk = compile(source);
        assert!(chunk.code.contains(&OpCode::BreakOutsideLoop));
        assert!(verify(chunk).is_ok());
    }

    /// V1〜V13 を通る正規 compiler 出力（if/while/for/関数/closure/try/f-string/builtin）。
    #[test]
    fn accepts_normal_compiler_output() {
        let source = r#"
            let total = 0
            for i in range(3)
                if i > 0
                    total = total + i
                end
            end
            fn make_adder(n)
                return fn(x) x + n end
            end
            let add5 = make_adder(5)
            let r = add5(total)
            let name = "count"
            let msg = f"{name}={r}"
            let xs = [1, 2, 3]
            push(xs, 4)
            try
                let bad = xs[100]
            catch e
                print(e)
            end
            while total > 0
                total = total - 1
            end
        "#;
        let chunk = compile(source);
        assert!(
            verify(chunk).is_ok(),
            "正規 compiler 出力は verify を通るべき"
        );
    }

    #[test]
    fn rejects_bad_line_table() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Return, 1);
        chunk.lines.clear();
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadLineTable);
    }

    #[test]
    fn rejects_bad_constant() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::LoadConst(0), 1); // constants は空
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadConstant);
    }

    #[test]
    fn rejects_bad_local_slot() {
        let mut chunk = Chunk::new();
        chunk.max_locals = 1;
        chunk.emit(OpCode::GetLocal(5), 1);
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadLocalSlot);
    }

    #[test]
    fn rejects_bad_upvalue() {
        // upvalue を持たない top-level chunk で GetUpvalue を参照する。
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::GetUpvalue(0), 1);
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadUpvalue);
    }

    #[test]
    fn rejects_bad_jump_target() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Jump(999), 1); // code.len() を超える
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadJumpTarget);
    }

    #[test]
    fn allows_jump_to_end_of_code() {
        // 末尾（= 暗黙 return 位置）へのジャンプは許可する。
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Jump(1), 1); // target == code.len()
        assert!(verify(chunk).is_ok());
    }

    #[test]
    fn rejects_bad_capture_proto_index() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::MakeClosure(0), 1); // prototypes は空
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadCapture);
    }

    #[test]
    fn rejects_bad_capture_descriptor_out_of_range() {
        // capture 記述子 Local(9) が親の max_locals を超える。
        let mut body = Chunk::new();
        body.emit(OpCode::Return, 1);
        let proto = FunctionPrototype {
            name: "f".to_string(),
            arity: 0,
            params: Vec::new(),
            chunk: Rc::new(body),
            captures: vec![CaptureDesc::Local(9)],
        };
        let mut chunk = Chunk::new();
        chunk.max_locals = 1;
        chunk.add_prototype(proto);
        chunk.emit(OpCode::MakeClosure(0), 1);
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadCapture);
    }

    #[test]
    fn recurses_into_prototype_bodies() {
        // 子プロトタイプ本体に不正な定数参照があれば検出する。
        let mut body = Chunk::new();
        body.emit(OpCode::LoadConst(0), 1); // 子 chunk の constants は空
        body.emit(OpCode::Return, 1);
        let proto = FunctionPrototype {
            name: "f".to_string(),
            arity: 0,
            params: Vec::new(),
            chunk: Rc::new(body),
            captures: Vec::new(),
        };
        let mut chunk = Chunk::new();
        chunk.add_prototype(proto);
        chunk.emit(OpCode::MakeClosure(0), 1);
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadConstant);
    }

    #[test]
    fn child_upvalue_bounded_by_prototype_capture_count() {
        // 子本体の GetUpvalue(0) は、親プロトタイプの capture 数 1 で許可される。
        let mut body = Chunk::new();
        body.emit(OpCode::GetUpvalue(0), 1);
        body.emit(OpCode::ReturnValue, 1);
        let proto = FunctionPrototype {
            name: "f".to_string(),
            arity: 0,
            params: Vec::new(),
            chunk: Rc::new(body),
            captures: vec![CaptureDesc::Local(0)],
        };
        let mut chunk = Chunk::new();
        chunk.max_locals = 1;
        chunk.add_prototype(proto);
        chunk.emit(OpCode::MakeClosure(0), 1);
        chunk.emit(OpCode::Return, 1);
        assert!(verify(chunk).is_ok());
    }

    /// BSH-AT-07（vm-parity-binding-slot-heap）の (2): 本体の chunk に `same_name_params` を持つ prototype。
    fn chunk_with_pairs(arity: usize, pairs: Vec<(usize, usize)>) -> Chunk {
        let mut body = Chunk::new();
        body.max_locals = arity + 1;
        body.same_name_params = pairs;
        body.emit(OpCode::Return, 1);
        let proto = FunctionPrototype {
            name: "g".to_string(),
            arity,
            params: (0..arity).map(|i| format!("p{i}")).collect(),
            chunk: Rc::new(body),
            captures: Vec::new(),
        };
        let mut chunk = Chunk::new();
        chunk.add_prototype(proto);
        chunk.emit(OpCode::MakeClosure(0), 1);
        chunk.emit(OpCode::Return, 1);
        chunk
    }

    /// BJH-AT-05（vm-parity-binding-journal-heap）: 名前表 `table_len` 個を持ち、外側の関数の本体の chunk（列の
    /// 名前の番号 `outer`）の中の関数の prototype の本体の chunk に、名前の番号の列 `inner`（親の添字つき）を置く。
    /// `outer` が `None` ならトップレベルで定義した関数にする。
    fn chunk_with_capture_names(
        table_len: u32,
        outer: Option<&[u32]>,
        inner: &[(u32, Option<u32>)],
    ) -> Chunk {
        let table = Rc::new(crate::chunk::CaptureNameTable::default());
        table.freeze((0..table_len).map(|i| format!("n{i}")).collect());
        let mut body = Chunk::new();
        body.max_locals = 1;
        body.capture_names = inner
            .iter()
            .map(|&(name, parent)| crate::chunk::CaptureName {
                name,
                outer_local: false,
                parent,
            })
            .collect();
        body.capture_name_table = Some(Rc::clone(&table));
        body.emit(OpCode::Return, 1);
        let inner_proto = FunctionPrototype {
            name: "inner".to_string(),
            arity: 0,
            params: Vec::new(),
            chunk: Rc::new(body),
            captures: Vec::new(),
        };
        let top_proto = match outer {
            Some(outer_names) => {
                let mut outer_chunk = Chunk::new();
                outer_chunk.max_locals = 1;
                outer_chunk.capture_names = outer_names
                    .iter()
                    .map(|&name| crate::chunk::CaptureName {
                        name,
                        outer_local: false,
                        parent: None,
                    })
                    .collect();
                outer_chunk.capture_name_table = Some(Rc::clone(&table));
                outer_chunk.add_prototype(inner_proto);
                outer_chunk.emit(OpCode::MakeClosure(0), 1);
                outer_chunk.emit(OpCode::Return, 1);
                FunctionPrototype {
                    name: "outer".to_string(),
                    arity: 0,
                    params: Vec::new(),
                    chunk: Rc::new(outer_chunk),
                    captures: Vec::new(),
                }
            }
            None => inner_proto,
        };
        let mut chunk = Chunk::new();
        chunk.add_prototype(top_proto);
        chunk.emit(OpCode::MakeClosure(0), 1);
        chunk.emit(OpCode::Return, 1);
        chunk
    }

    #[test]
    fn bjh_at_05_verifier_checks_capture_names() {
        let outer: &[u32] = &[0, 2, 3];
        // compiler が作る形（昇順・範囲の中・親の添字が同じ名前の番号の要素を指す）と、添字を持たない要素は受ける。
        assert!(
            verify(chunk_with_capture_names(
                4,
                Some(outer),
                &[(2, Some(1)), (3, Some(2))]
            ))
            .is_ok()
        );
        assert!(verify(chunk_with_capture_names(4, Some(outer), &[(1, None)])).is_ok());
        assert!(verify(chunk_with_capture_names(4, None, &[(0, None), (3, None)])).is_ok());
        for (label, outer, inner) in [
            // 親の列の範囲の外の添字・列を持たないトップレベルを親にする添字。
            ("親の添字が範囲外", Some(outer), vec![(3, Some(3))]),
            ("空の親の列", Some(&[][..]), vec![(0, Some(0))]),
            ("トップレベルの親", None, vec![(0, Some(0))]),
            // 名前の番号の合わない親の添字。
            ("名前の番号が合わない", Some(outer), vec![(2, Some(0))]),
            // 名前表の範囲の外の名前の番号。
            ("名前の番号が範囲外", Some(outer), vec![(4, None)]),
            // 昇順でない列・重複。
            ("昇順でない", Some(outer), vec![(3, Some(2)), (2, Some(1))]),
            ("重複", Some(outer), vec![(2, Some(1)), (2, Some(1))]),
        ] {
            assert_eq!(
                verify(chunk_with_capture_names(4, outer, &inner)).unwrap_err(),
                ChunkVerifyError::BadCapture,
                "{label}"
            );
        }
        // トップレベルの chunk は列を持たない。
        let mut top = chunk_with_capture_names(4, None, &[]);
        top.capture_names = vec![crate::chunk::CaptureName {
            name: 0,
            outer_local: false,
            parent: None,
        }];
        top.capture_name_table = chunk_with_capture_names(4, None, &[(0, None)]).prototypes[0]
            .chunk
            .capture_name_table
            .clone();
        assert_eq!(verify(top).unwrap_err(), ChunkVerifyError::BadCapture);
    }

    #[test]
    fn bsh_at_07_verifier_checks_same_name_params() {
        // 範囲の中で前の slot が後の slot より小さい対の列（compiler が作る形）は受ける。
        assert!(verify(chunk_with_pairs(4, Vec::new())).is_ok());
        assert!(verify(chunk_with_pairs(4, vec![(1, 0), (3, 1), (4, 3)])).is_ok());
        // 範囲の外の slot（引数の slot は 1..=arity）。
        for pairs in [vec![(5, 1)], vec![(0, 0)], vec![(9, 0)]] {
            assert_eq!(
                verify(chunk_with_pairs(4, pairs.clone())).unwrap_err(),
                ChunkVerifyError::BadLocalSlot,
                "{pairs:?}"
            );
        }
        // 前の slot が後の slot 以上。
        for pairs in [vec![(2, 2)], vec![(2, 3)], vec![(3, 7)]] {
            assert_eq!(
                verify(chunk_with_pairs(4, pairs.clone())).unwrap_err(),
                ChunkVerifyError::BadLocalSlot,
                "{pairs:?}"
            );
        }
        // 引数の slot が昇順でない（呼び出しの入口は先頭から 1 つずつ進めて引く）。
        for pairs in [vec![(3, 1), (2, 1)], vec![(3, 1), (3, 2)]] {
            assert_eq!(
                verify(chunk_with_pairs(4, pairs.clone())).unwrap_err(),
                ChunkVerifyError::BadLocalSlot,
                "{pairs:?}"
            );
        }
    }

    #[test]
    fn verify_or_internal_error_maps_rejection_to_internal() {
        // 不正な jump target を verify_or_internal_error に通すと internal error になる。
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Jump(999), 1);
        chunk.emit(OpCode::Return, 1);
        let error =
            super::verify_or_internal_error(chunk).expect_err("不正 chunk が検証を通過しました");
        assert_eq!(error.error_type(), "internal");
        assert!(
            error
                .message()
                .contains("bytecode 検証に失敗しました: jump target が範囲外です"),
            "想定外のメッセージ: {}",
            error.message()
        );
        // 生値（999）を含めない。
        assert!(
            !error.message().contains("999"),
            "エラーメッセージに operand の生値が含まれています: {}",
            error.message()
        );
    }

    /// builtin 名の呼び出し（共有 lowering、`JumpIfBuiltinMark` を含む）の正規 compiler 出力は
    /// verify を通る。`push` の入れ子・`pop`・context builtin・user 関数の引数の中の builtin を含む。
    #[test]
    fn accepts_shared_builtin_call_lowering() {
        let source = r#"
            let xs = []
            fn f(a)
                let ys = []
                push(ys, push(ys, abs(a)))
                return len(to_str(abs(pop(ys))))
            end
            push(xs, push(xs, f(abs(-1))))
            print(f(abs(abs(2))))
        "#;
        assert!(verify(compile(source)).is_ok());
    }

    #[test]
    fn rejects_bad_builtin_mark_jump_target() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::JumpIfBuiltinMark(0, 999), 1);
        chunk.emit(OpCode::Return, 1);
        assert_eq!(verify(chunk).unwrap_err(), ChunkVerifyError::BadJumpTarget);
    }

    #[test]
    fn constant_containing_string_verifies() {
        // 定数に文字列を載せた LoadConst は範囲内なら通る。
        let mut chunk = Chunk::new();
        let idx = chunk.add_constant(Value::str_constant("ok".to_string()));
        chunk.emit(OpCode::LoadConst(idx), 1);
        chunk.emit(OpCode::Pop, 1);
        chunk.emit(OpCode::Return, 1);
        assert!(verify(chunk).is_ok());
    }

    /// F2b-AT-02（F-2c で種別を §4.1 に付け直した）: bytecode に出てよい種別の `Charge` は通り、
    /// 出てはならない種別（host call attempt。builtin の実行が直接課金する）は `BadChargeKind` で拒否される。
    #[test]
    fn f2b_at_02_verifier_rejects_charge_kinds_that_must_not_appear() {
        use crate::budget::ChargeKind;
        let build = |kind: ChargeKind| {
            let mut chunk = Chunk::new();
            chunk.emit(OpCode::Charge(kind), 1);
            chunk.emit(OpCode::Return, 1);
            chunk
        };
        for kind in [
            ChargeKind::Statement,
            ChargeKind::Expression,
            ChargeKind::Operation,
            ChargeKind::Invocation,
            ChargeKind::LoopIteration,
        ] {
            assert!(verify(build(kind)).is_ok(), "{kind:?} は通るはず");
        }
        assert_eq!(
            verify(build(ChargeKind::HostCallAttempt)).err(),
            Some(ChunkVerifyError::BadChargeKind),
            "HostCallAttempt は拒否されるはず"
        );
    }

    /// FIH-AT-05: block の scope の heap 課金の命令を含む compiler の出力（`if`・else の無い `if`・
    /// `while`・`for`・`try`/`catch`・`break`・`continue`・`return`・入れ子・関数の中の block）は
    /// V11 を通る（vm-parity-for-iter-peak-heap）。
    #[test]
    fn fih_at_05_accepts_heap_frame_compiler_output() {
        let source = r#"
            let xs = [1, 2, 3]
            for x in xs
                if x == 1
                    continue
                end
                let s = x
                while true
                    let w = s
                    break
                end
                try
                    let t = 1 / 0
                catch e
                    let c = e
                end
            end
            fn f(n)
                for y in [n]
                    if y > 0
                        let z = y
                        return z
                    end
                end
                while n > 0
                    try
                        return n
                    catch err
                        return 0
                    end
                end
                return -1
            end
            if xs
                let fs = []
                push(fs, fn() return xs end)
            elif false
                let q = 1
            end
            print(f(2))
        "#;
        let chunk = compile(source);
        let has = |chunk: &Chunk| {
            chunk
                .code
                .iter()
                .any(|op| matches!(op, OpCode::HeapFrameEnter(_)))
        };
        assert!(has(&chunk));
        assert!(chunk.prototypes.iter().any(|proto| has(&proto.chunk)));
        assert!(verify(chunk).is_ok());
    }

    /// BSH-AT-05（vm-parity-binding-slot-heap）: 関数の本体の直下に `HeapBinding`（再宣言の前の slot の operand を
    /// 含む）を出した chunk を verifier が受け、トップレベルの chunk の frame の外の `HeapBinding` は拒否したままにする。
    #[test]
    fn bsh_at_05_accepts_function_body_heap_binding() {
        let chunk = compile("fn g(p)\n  let a = p\n  let a = 2\n  return a\nend\nprint(g(1))\n");
        let body = &chunk.prototypes[0].chunk;
        assert!(
            body.code
                .contains(&OpCode::HeapBinding("a".to_string(), 2, None))
        );
        assert!(
            body.code
                .contains(&OpCode::HeapBinding("a".to_string(), 3, Some(2)))
        );
        assert!(verify(chunk).is_ok());
        let mut top = Chunk::new();
        top.max_locals = 1;
        top.emit(OpCode::HeapBinding("x".to_string(), 0, None), 1);
        top.emit(OpCode::Return, 1);
        assert_eq!(verify(top).err(), Some(ChunkVerifyError::BadHeapFrame));
    }

    /// FIH-AT-05: 入口と出口の釣り合わない chunk を V11 で拒否する（vm-parity-for-iter-peak-heap）。
    #[test]
    fn fih_at_05_rejects_unbalanced_heap_frames() {
        let build = |ops: Vec<OpCode>, max_locals: usize| {
            let mut chunk = Chunk::new();
            for op in ops {
                chunk.emit(op, 1);
            }
            chunk.max_locals = max_locals;
            chunk
        };
        // 釣り合っているもの（基準）は通る。
        assert!(
            verify(build(
                vec![
                    OpCode::HeapFrameEnter(0),
                    OpCode::HeapFrameExit(1),
                    OpCode::Return,
                ],
                0,
            ))
            .is_ok()
        );
        // catch の飛び先（配送が frame を開く）で binding を置き、閉じてから合流する。
        assert!(
            verify(build(
                vec![
                    OpCode::SetupTry(3),
                    OpCode::TeardownTry,
                    OpCode::Jump(5),
                    OpCode::HeapBinding("e".to_string(), 0, None),
                    OpCode::HeapFrameExit(1),
                    OpCode::Return,
                ],
                1,
            ))
            .is_ok()
        );
        assert!(
            verify(build(
                vec![
                    OpCode::HeapFrameEnter(1),
                    OpCode::HeapBinding("x".to_string(), 0, None),
                    OpCode::HeapFrameExit(1),
                    OpCode::Return,
                ],
                1,
            ))
            .is_ok()
        );
        let rejected = [
            // 開いたまま末尾に着く。
            build(vec![OpCode::HeapFrameEnter(0)], 0),
            // 開いていない frame を閉じる。
            build(vec![OpCode::HeapFrameExit(1), OpCode::Return], 0),
            // 開いている数より多く閉じる。
            build(
                vec![
                    OpCode::HeapFrameEnter(0),
                    OpCode::HeapFrameExit(2),
                    OpCode::Return,
                ],
                0,
            ),
            // frame の外の binding。
            build(
                vec![
                    OpCode::HeapBinding("x".to_string(), 0, None),
                    OpCode::Return,
                ],
                1,
            ),
            // 合流点の深さが経路で違う（片方の経路だけ frame を開く）。
            build(
                vec![
                    OpCode::JumpIfFalse(2),
                    OpCode::HeapFrameEnter(0),
                    OpCode::HeapFrameExit(1),
                    OpCode::Return,
                ],
                0,
            ),
            build(
                vec![
                    OpCode::JumpIfFalse(2),
                    OpCode::HeapFrameEnter(0),
                    OpCode::Return,
                ],
                0,
            ),
            // catch の飛び先は配送が frame を開くので、閉じずに合流すると釣り合わない。
            build(
                vec![
                    OpCode::SetupTry(3),
                    OpCode::TeardownTry,
                    OpCode::Jump(4),
                    OpCode::Pop,
                    OpCode::Return,
                ],
                0,
            ),
        ];
        for chunk in rejected {
            let shown = format!("{:?}", chunk.code);
            assert_eq!(
                verify(chunk).err(),
                Some(ChunkVerifyError::BadHeapFrame),
                "{shown}"
            );
        }
        // 再宣言の前の slot（判断役が選択（PR #607）、Q1=A）は、新しい slot より前でなければならない。
        for previous in [1, 2] {
            let chunk = build(
                vec![
                    OpCode::HeapFrameEnter(0),
                    OpCode::HeapBinding("x".to_string(), 1, Some(previous)),
                    OpCode::HeapFrameExit(1),
                    OpCode::Return,
                ],
                3,
            );
            assert_eq!(verify(chunk).err(), Some(ChunkVerifyError::BadLocalSlot));
        }
        let chunk = build(
            vec![
                OpCode::HeapFrameEnter(0),
                OpCode::HeapBinding("x".to_string(), 1, Some(0)),
                OpCode::HeapFrameExit(1),
                OpCode::Return,
            ],
            3,
        );
        assert!(verify(chunk).is_ok());
    }
}
