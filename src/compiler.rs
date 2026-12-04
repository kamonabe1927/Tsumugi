//! コンパイラ: AST → バイトコード（Chunk）に変換

use std::rc::Rc;

use crate::ast::{
    BinOpKind, Expr, FStrExprPart, Program, Stmt, UnaryOpKind, validate_program_depth,
};
use crate::budget::ChargeKind;
use crate::chunk::{Chunk, ChunkBuildError, FunctionPrototype, YieldArrival, YieldPointKind};
use crate::error::TsumugiError;
use crate::opcode::{CaptureDesc, MutationTarget, OpCode};
use crate::value::Value;
use crate::verifier::VerifiedChunk;

/// `for` が内部で持つ反復列と位置の local 名。`<` を含み識別子として書けないので、
/// 名前の解決（resolve_local / resolve_upvalue / 祖先の捕捉）はスクリプトの名前と一致しない
/// （言語仕様「名前の可視性と解決時期」、fix-vm-for-hidden-locals）。
const HIDDEN_FOR_COLLECTION: &str = "<for-collection>";
const HIDDEN_FOR_INDEX: &str = "<for-index>";

/// ローカル変数の情報
#[derive(Debug, Clone)]
struct Local {
    name: String,
    /// スコープの深さ（0 = トップレベル）
    depth: usize,
}

/// ループのコンパイル状態（break/continue のパッチに使う）
#[derive(Debug, Clone)]
struct LoopState {
    /// continue の飛び先（while: 条件チェック先頭、for: インクリメント先頭）
    /// for では本体コンパイル後にパッチする
    continue_target: usize,
    /// break のジャンプ命令位置（ループ後にパッチする）
    breaks: Vec<usize>,
    /// continue の前方 `Jump` 命令位置（for ループ用: インクリメント位置にパッチ）。
    /// `Loop` は back-edge 専用（fuel の課金点 F1、execution-control §14 F-1）なので、
    /// for の continue は `Loop` ではなく前方 `Jump` で increment へ飛ばす。
    continues: Vec<usize>,
    /// ループ開始時のローカル変数数（break/continue 時のスタック巻き戻しに使う）
    locals_count: usize,
    /// continue を固定先に飛ばすか（while=true）、パッチするか（for=false）
    continue_resolved: bool,
    /// ループ内で現在アクティブな try ブロックの深さ
    /// break/continue 時にこの数だけ TeardownTry を発行する
    try_depth: usize,
    /// ループ開始時に開いていた block の scope の heap 課金の frame の数（vm-parity-for-iter-peak-heap）。
    /// break/continue 時に、これより内側の frame を `HeapFrameExit` で閉じる。
    heap_frames: usize,
    /// ループ文の行。while の continue が発行する back-edge `Loop` に付ける。fuel 上限に
    /// 達したときの行を tree（ループ文の行で課金する）と揃えるため（execution-control §14 F-1）。
    line: usize,
}

#[derive(Debug, Clone)]
struct Upvalue {
    /// 外側のコンパイラでのスロット位置
    /// is_local=true の場合: 親のローカル変数スロット
    /// is_local=false の場合: 親の upvalue インデックス
    slot: usize,
    /// 親のローカル変数を直接キャプチャするか（false なら親の upvalue を経由）
    is_local: bool,
    /// 変数名（デバッグ用）
    #[allow(dead_code)]
    name: String,
}

/// AST をバイトコードにコンパイルする
#[derive(Clone)]
pub struct Compiler {
    chunk: Chunk,
    /// ローカル変数テーブル（スタック上の位置 = Vec のインデックス）
    locals: Vec<Local>,
    /// 現在のスコープの深さ
    scope_depth: usize,
    /// ループのネスト管理
    loops: Vec<LoopState>,
    /// この関数本体で開いている `try` の数。ループの外の `break` / `continue` が
    /// 同じ関数本体の handler を外すために使う（ループの中は `LoopState.try_depth`）。
    try_depth: usize,
    /// この関数本体で開いている block の scope の heap 課金の frame の数（vm-parity-for-iter-peak-heap）。
    /// tree が scope を作る frame（`if` の分岐・`while` と `for` の反復・`try` と `catch` の本体）だけを
    /// 数える（`for` の隠しローカルの scope は数えない）。0 なら関数の本体の直下かトップレベル。
    heap_frames: usize,
    /// 開いている heap の frame ごとの、その frame の binding の始まりの `locals` の位置（内側が末尾）。
    /// 再宣言の静的な探索の範囲（判断役が選択（PR #607）、Q1=A）。
    heap_frame_starts: Vec<usize>,
    /// この関数がキャプチャする upvalue のリスト
    upvalues: Vec<Upvalue>,
    /// 親コンパイラのローカル変数（クロージャ用）
    enclosing_locals: Option<Vec<Local>>,
    /// 親コンパイラの upvalue リスト（多段キャプチャ用）
    enclosing_upvalues: Option<Vec<Upvalue>>,
    /// この chunk で local テーブルが到達した最大長（REV-006 の V3 検証用の宣言 local 数）。
    max_locals: usize,
    /// 次に compile する式が tree の式 frame で段階評価される式か（audit-vm-slice-fuel-a）。
    /// [`Self::compile_expr`] が入口で取り出し、その式の入口と operand の末尾を yield 可能点にする。
    frame_next: bool,
    /// [`Self::frame_next`] を、次に compile する式が静的な束縛を持たない builtin 名の呼び出しで、
    /// user 経路（その名前の大域の束縛があるとき）を通るとして判定した値（audit-vm-slice-fuel-b2b）。
    /// builtin 名の呼び出しでない式では使わない。
    frame_next_user: bool,
    /// 今 compile している命令列の経路の条件の番号（[`crate::chunk::Chunk::route_conds`]。
    /// audit-vm-slice-fuel-b2b）。積む yield 可能点と印はこの番号を持つ。
    route_cond: Option<u32>,
    /// compile の途中の side table の上限（audit-vm-slice-fuel-a、決定記録 Q2=A（PR #576））。
    /// [`Self::compile_limited`]・[`Self::compile_repl_line_limited`] だけが張り、子の compiler
    /// （関数本体・lambda）と共有して 1 回の compile の全 chunk の合計で数える。
    side_table_budget: Option<std::rc::Rc<SideTableBudget>>,
    /// 1 回の compile の名前表の組み立て（[`crate::chunk::Chunk::capture_name_table`]。
    /// vm-parity-binding-journal-heap、issue #633 の Q1=A）。子の compiler と共有する。
    capture_table: Rc<CaptureTableBuilder>,
    /// `locals` の名前ごとの数（定義の時点の捕捉の名前の列の (a) の印を、要素ごとに 1 回の問い合わせで
    /// 決める。local を積む・外すときに更新する。vm-parity-binding-journal-heap、issue #633 の Q1=A）。
    local_name_counts: std::collections::HashMap<String, u32>,
    /// この compiler が組み立てている関数の本体で、直接の子の関数の定義の時点の捕捉の名前の列の名前の番号を
    /// 集めたもの（重複あり。この関数の列の組み立てに使う。トップレベルでは集めない）。
    child_capture_ids: Vec<u32>,
}

/// 1 回の compile の名前表の組み立て（vm-parity-binding-journal-heap、issue #633 の Q1=A）。同じ名前は同じ
/// 番号にし、compile が終わるときに [`crate::chunk::CaptureNameTable`] を確定する。
#[derive(Debug, Default)]
struct CaptureTableBuilder {
    table: Rc<crate::chunk::CaptureNameTable>,
    names: std::cell::RefCell<Vec<String>>,
    ids: std::cell::RefCell<std::collections::HashMap<String, u32>>,
}

impl CaptureTableBuilder {
    /// 名前の番号（無ければ表に足す）。
    fn intern(&self, name: &str) -> u32 {
        if let Some(&id) = self.ids.borrow().get(name) {
            return id;
        }
        let mut names = self.names.borrow_mut();
        let id = names.len() as u32;
        names.push(name.to_string());
        self.ids.borrow_mut().insert(name.to_string(), id);
        id
    }

    /// 名前表を確定する（compile の成功の終わりに 1 回）。
    fn freeze(&self) {
        self.table
            .freeze(std::mem::take(&mut *self.names.borrow_mut()));
        self.ids.borrow_mut().clear();
    }
}

/// compile の途中の side table の上限と、積んだ数（要素と飛び元の合計。audit-vm-slice-fuel-a）。
#[derive(Debug)]
pub(crate) struct SideTableBudget {
    /// 積んでよい数の上限。
    limit: u64,
    /// 積んだ数。
    used: std::cell::Cell<u64>,
    /// 上限を超えた時点の数（積まなかった分を含む）。
    exceeded: std::cell::Cell<Option<u64>>,
}

/// 上限つきの compile の失敗（audit-vm-slice-fuel-a）。
#[doc(hidden)]
#[derive(Debug)]
pub enum LimitedCompileError {
    /// 通常の compile の失敗。
    Compile(TsumugiError),
    /// side table の要素と飛び元の合計が上限を超えた。`units` は超えた時点の合計（呼び出し側が
    /// `requested = 16 × units` の `BudgetExceeded(HeapBytes)` へ写す）。
    SideTableExceeded {
        /// 超えた時点の要素と飛び元の数の合計。
        units: u64,
    },
}

impl Compiler {
    pub fn new() -> Self {
        Compiler {
            chunk: Chunk::new(),
            locals: Vec::new(),
            scope_depth: 0,
            loops: Vec::new(),
            try_depth: 0,
            heap_frames: 0,
            heap_frame_starts: Vec::new(),
            upvalues: Vec::new(),
            enclosing_locals: None,
            enclosing_upvalues: None,
            max_locals: 0,
            frame_next: false,
            frame_next_user: false,
            route_cond: None,
            side_table_budget: None,
            capture_table: Rc::new(CaptureTableBuilder::default()),
            local_name_counts: std::collections::HashMap::new(),
            child_capture_ids: Vec::new(),
        }
    }

    /// 子コンパイラを作成（親のローカル変数と祖先のスコープを参照可能に）
    fn new_enclosed(enclosing_locals: Vec<Local>, enclosing_upvalues: Vec<Upvalue>) -> Self {
        Compiler {
            chunk: Chunk::new(),
            locals: Vec::new(),
            scope_depth: 0,
            loops: Vec::new(),
            try_depth: 0,
            heap_frames: 0,
            heap_frame_starts: Vec::new(),
            upvalues: Vec::new(),
            enclosing_locals: Some(enclosing_locals),
            enclosing_upvalues: Some(enclosing_upvalues),
            max_locals: 0,
            frame_next: false,
            frame_next_user: false,
            route_cond: None,
            side_table_budget: None,
            capture_table: Rc::new(CaptureTableBuilder::default()),
            local_name_counts: std::collections::HashMap::new(),
            child_capture_ids: Vec::new(),
        }
    }

    /// `Chunk::patch_jump` を呼び、builder エラーを compiler 内部エラーへ写像する（REV-004）。
    ///
    /// 正規の compile 経路では発生しない（jump 命令の offset は自分で発行したもの）。
    /// 発生した場合は compiler の不変条件違反であり、script からは到達しない。
    fn patch_jump(&mut self, offset: usize) -> Result<(), TsumugiError> {
        self.chunk.patch_jump(offset).map_err(|err| {
            let detail = match err {
                ChunkBuildError::BadOffset => "jump offset が範囲外です",
                ChunkBuildError::NotAJump => "jump 命令ではない offset を patch しました",
            };
            TsumugiError::internal(0, detail)
        })
    }

    /// 子の関数（`FnDef`・`Lambda`）の本体の [`crate::chunk::Chunk::capture_names`] を作る
    /// （vm-parity-binding-journal-heap、判断役が選択（PR #631）Q3=A、組み立て方は issue #633 の Q1=A）。
    /// 名前は tree が関数の値を作るときに捕捉の候補にする `ast::referenced_names(body)` と同じ集合で、本体の
    /// 直下の名前（入れ子の本体の中は含まない）と直接の子の列（`child_ids`。子の compile で組み立て済み）の
    /// 和として内側から組み立て、入れ子の本体を辿り直さない。要素は名前表の番号の昇順で、要素ごとに、この
    /// 定義の点（子の関数の名前を宣言する前）でこの compiler の local に解決できるかの印（`local_name_counts`
    /// への 1 回の問い合わせ）を持たせる。直接の子（`fn_chunk` の prototype）の要素の親の添字は、この列が
    /// 決まったここで埋める。要素は 1 つ積むたびに side table と同じ単位で数え、上限つきの compile では
    /// 超えるなら積まずに止める。
    fn finish_capture_names(
        &mut self,
        body: &[Stmt],
        mut ids: Vec<u32>,
        fn_chunk: &mut Chunk,
    ) -> Result<(), TsumugiError> {
        let table = Rc::clone(&self.capture_table);
        for name in crate::ast::direct_referenced_names(body) {
            ids.push(table.intern(&name));
        }
        ids.sort_unstable();
        ids.dedup();
        let mut entries = Vec::with_capacity(ids.len());
        for &id in &ids {
            self.charge_side_table_units(1)?;
            let outer_local = table
                .names
                .borrow()
                .get(id as usize)
                .and_then(|name| self.local_name_counts.get(name))
                .is_some_and(|count| *count > 0);
            entries.push(crate::chunk::CaptureName {
                name: id,
                outer_local,
                parent: None,
            });
        }
        if !entries.is_empty() {
            let index_of: std::collections::HashMap<u32, u32> = ids
                .iter()
                .enumerate()
                .map(|(index, &id)| (id, index as u32))
                .collect();
            for proto in &mut fn_chunk.prototypes {
                if proto.chunk.capture_names.is_empty() {
                    continue;
                }
                let Some(child) = Rc::get_mut(&mut proto.chunk) else {
                    return Err(TsumugiError::internal(
                        0,
                        "子の関数の chunk を共有したまま捕捉の名前の列を組み立てました",
                    ));
                };
                for entry in &mut child.capture_names {
                    entry.parent = index_of.get(&entry.name).copied();
                }
            }
            fn_chunk.capture_name_table = Some(Rc::clone(&table.table));
        }
        if self.enclosing_locals.is_some() {
            self.child_capture_ids.extend_from_slice(&ids);
        }
        fn_chunk.capture_names = entries;
        Ok(())
    }

    /// compiler の `Upvalue` 列を明示 capture 記述子へ変換し、プロトタイプ表へ登録する（REV-005）。
    ///
    /// 戻り値は `MakeClosure` が参照する `Chunk.prototypes` 内の index。
    fn add_prototype(
        &mut self,
        name: String,
        arity: usize,
        params: Vec<String>,
        mut fn_chunk: Chunk,
        upvalues: &[Upvalue],
    ) -> usize {
        let captures = upvalues
            .iter()
            .map(|uv| {
                if uv.is_local {
                    CaptureDesc::Local(uv.slot)
                } else {
                    CaptureDesc::Upvalue(uv.slot)
                }
            })
            .collect();
        // 同じ名前の対の列は関数の本体の chunk に持たせる（判断役が選択（issue #628）Q1=A）。
        fn_chunk.same_name_params = crate::chunk::same_name_param_pairs(&name, &params);
        self.chunk.add_prototype(FunctionPrototype {
            name,
            arity,
            params,
            chunk: Rc::new(fn_chunk),
            captures,
        })
    }

    /// side table に yield 可能点を 1 つ積む（audit-vm-slice-fuel-a）。上限つきの compile では、積む前に
    /// 合計を上限と比べ、超えるなら積まずに止める。
    fn push_yield_point(
        &mut self,
        mut point: crate::chunk::YieldPoint,
    ) -> Result<(), TsumugiError> {
        if point.cond.is_none() {
            point.cond = self.route_cond;
        }
        self.charge_side_table_units(point.units())?;
        self.chunk.yield_points.push(point);
        Ok(())
    }

    /// 上限つきの compile で、side table の単位を `units` 数える（yield 可能点・飛び元・定義の時点の捕捉の
    /// 名前の列の要素）。合計が上限を超えるなら数えずに止める。上限の無い compile では何もしない。
    fn charge_side_table_units(&self, units: u64) -> Result<(), TsumugiError> {
        if let Some(budget) = &self.side_table_budget {
            let next = budget.used.get().saturating_add(units);
            if next > budget.limit {
                budget.exceeded.set(Some(next));
                return Err(TsumugiError::internal_control(
                    0,
                    "compile の途中で side table の上限を超えました",
                ));
            }
            budget.used.set(next);
        }
        Ok(())
    }

    fn mark_yield_point(&mut self, kind: YieldPointKind) -> Result<(), TsumugiError> {
        self.mark_yield_point_with(kind, YieldArrival::Any)
    }

    fn mark_yield_point_with(
        &mut self,
        kind: YieldPointKind,
        arrival: YieldArrival,
    ) -> Result<(), TsumugiError> {
        let point = self.chunk.yield_point_here(kind, arrival);
        self.push_yield_point(point)
    }

    fn mark_counted(
        &mut self,
        kind: YieldPointKind,
        start: usize,
        fallthrough: bool,
        exception: bool,
    ) -> Result<(), TsumugiError> {
        let point = self
            .chunk
            .counted_point_here(kind, start, fallthrough, exception);
        self.push_yield_point(point)
    }

    /// block の本体の末尾に `BlockEnd` を積む（[`crate::chunk::Chunk::counted_point_here`] の数える到着）。
    fn mark_block_end(
        &mut self,
        start: usize,
        fallthrough: bool,
        exception: bool,
    ) -> Result<(), TsumugiError> {
        self.mark_counted(YieldPointKind::BlockEnd, start, fallthrough, exception)
    }

    /// 上限つきで compile する間だけ side table の上限を張り、失敗を写す（audit-vm-slice-fuel-a）。
    fn with_side_table_limit<T>(
        &mut self,
        limit_units: u64,
        run: impl FnOnce(&mut Self) -> Result<T, TsumugiError>,
    ) -> Result<T, LimitedCompileError> {
        let budget = std::rc::Rc::new(SideTableBudget {
            limit: limit_units,
            used: std::cell::Cell::new(0),
            exceeded: std::cell::Cell::new(None),
        });
        self.side_table_budget = Some(std::rc::Rc::clone(&budget));
        let result = run(self);
        self.side_table_budget = None;
        result.map_err(|error| match budget.exceeded.get() {
            Some(units) => LimitedCompileError::SideTableExceeded { units },
            None => LimitedCompileError::Compile(error),
        })
    }

    /// [`Self::compile`] の上限つきの入口（audit-vm-slice-fuel-a、決定記録 Q2=A（PR #576））。
    /// side table の要素と飛び元の合計（全 chunk）が `limit_units` を超えたら、それ以上積まずに止める。
    #[doc(hidden)]
    pub fn compile_limited(
        mut self,
        program: &Program,
        limit_units: u64,
    ) -> Result<VerifiedChunk, LimitedCompileError> {
        self.with_side_table_limit(limit_units, |compiler| compiler.clone().compile(program))
    }

    /// test 用: 上限つきで compile し、積んだ数も返す（AVSF-AT-05 (3)）。
    #[cfg(test)]
    pub(crate) fn compile_repl_line_limited_for_test(
        &mut self,
        program: &Program,
        limit_units: u64,
    ) -> (Result<VerifiedChunk, LimitedCompileError>, u64) {
        let budget = std::rc::Rc::new(SideTableBudget {
            limit: limit_units,
            used: std::cell::Cell::new(0),
            exceeded: std::cell::Cell::new(None),
        });
        self.side_table_budget = Some(std::rc::Rc::clone(&budget));
        let result = self.compile_repl_line(program);
        self.side_table_budget = None;
        let result = result.map_err(|error| match budget.exceeded.get() {
            Some(units) => LimitedCompileError::SideTableExceeded { units },
            None => LimitedCompileError::Compile(error),
        });
        (result, budget.used.get())
    }

    /// [`Self::compile_repl_line`] の上限つきの入口（audit-vm-slice-fuel-a）。
    #[doc(hidden)]
    pub fn compile_repl_line_limited(
        &mut self,
        program: &Program,
        limit_units: u64,
    ) -> Result<VerifiedChunk, LimitedCompileError> {
        self.with_side_table_limit(limit_units, |compiler| compiler.compile_repl_line(program))
    }

    /// プログラム全体をコンパイルして検証済みチャンクを返す（REV-006）。
    ///
    /// compiler 出力は構造的に不変条件を満たすため、`verify` を再走せず
    /// `VerifiedChunk::from_trusted` で直接昇格する。VM へ渡る型は常に `VerifiedChunk`。
    pub fn compile(mut self, program: &Program) -> Result<VerifiedChunk, TsumugiError> {
        validate_program_depth(program)?;
        self.capture_table = Rc::new(CaptureTableBuilder::default());
        for stmt in program {
            self.compile_stmt(stmt)?;
        }
        self.mark_yield_point(YieldPointKind::BlockEnd)?;
        self.chunk.emit(OpCode::Return, 0);
        self.chunk.max_locals = self.max_locals;
        self.capture_table.freeze();
        Ok(VerifiedChunk::from_trusted(self.chunk))
    }

    /// REPL 用インクリメンタルコンパイル: 既存のローカル変数を保持したまま
    /// 新しいステートメントだけをコンパイルして検証済みチャンクを返す（REV-006）。
    /// self は消費されず次の入力に再利用される。
    pub fn compile_repl_line(&mut self, program: &Program) -> Result<VerifiedChunk, TsumugiError> {
        validate_program_depth(program)?;
        // コンパイル途中で失敗しても、永続する locals / scope / loop / import 状態を
        // 次の入力へ持ち越さない。VM 側は失敗チャンクを実行しないため、Compiler も
        // 入力開始時点へ戻す必要がある。
        let checkpoint = self.clone();
        let result = (|| -> Result<VerifiedChunk, TsumugiError> {
            // 新しいチャンクを作成（前のチャンクは捨てる）
            let prev_chunk = std::mem::replace(&mut self.chunk, Chunk::new());
            // チャンク名を引き継ぐ
            self.chunk.name = prev_chunk.name;
            self.capture_table = Rc::new(CaptureTableBuilder::default());

            for stmt in program {
                self.compile_stmt(stmt)?;
            }
            self.mark_yield_point(YieldPointKind::BlockEnd)?;
            self.chunk.emit(OpCode::Return, 0);
            self.chunk.max_locals = self.max_locals;
            self.capture_table.freeze();

            // 今回のチャンクを取り出して返す（次回用に空チャンクをセット）。
            // compiler 出力は不変条件を満たすため verify を再走せず昇格する。
            Ok(VerifiedChunk::from_trusted(std::mem::replace(
                &mut self.chunk,
                Chunk::new(),
            )))
        })();

        if result.is_err() {
            *self = checkpoint;
        }
        result
    }

    /// REPL の top-level locals を `count` 個へ戻す（vm-engine-run-route、決定記録 Q3=A）。
    ///
    /// `exit` で終わった入力を「実行済みの文まで」commit するとき、VM が切り詰めた stack と
    /// 同じ数へ compiler の top-level locals を揃える。`exit` の後の `let` は次の入力で未定義の
    /// 名前になる（tree と同じ）。
    pub(crate) fn truncate_repl_top_level_locals(&mut self, count: usize) {
        while self.locals.len() > count {
            self.pop_local();
        }
    }

    /// 文をコンパイル
    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), TsumugiError> {
        // statement へ入る（§4.1、F-2c Q3 = A 規則 1）。ブロックは数えない。文の境界は slice fuel の
        // yield 可能点（audit-vm-slice-fuel-a）。
        self.mark_yield_point(YieldPointKind::Statement)?;
        self.chunk
            .emit(OpCode::Charge(ChargeKind::Statement), stmt.line());
        match stmt {
            Stmt::Let { name, value, line } => {
                self.compile_value_expr(value, *line)?;
                self.emit_operation(*line);
                // AUD-016: 同一scopeでの再宣言も必ず新しいslot（=新しいcell）を割り当てる。
                // 既存slotへのSetLocalはcell経由で過去のclosureへ波及するため使わない。
                // resolve_localは末尾から探索するため、以後のreadは新slotへ解決され、
                // 再宣言前に作られたclosureは旧slotのcellを保持し続ける（ツリーウォーク版と一致）。
                self.declare_local(name.clone(), *line);
            }
            Stmt::Assign { name, value, line } => {
                self.compile_value_expr(value, *line)?;
                self.emit_operation(*line);
                if let Ok(slot) = self.resolve_local(name, *line) {
                    self.chunk.emit(OpCode::SetLocal(slot), *line);
                } else if let Some(upvalue_idx) = self.resolve_upvalue(name) {
                    self.chunk.emit(OpCode::SetUpvalue(upvalue_idx), *line);
                } else {
                    // tree evaluatorと同様、未解決名の存在確認は代入の実行時まで遅延する。
                    self.chunk.emit(OpCode::SetGlobal(name.clone()), *line);
                }
                self.chunk.emit(OpCode::Pop, *line);
            }
            Stmt::IndexAssign {
                name,
                index,
                value,
                line,
            } => {
                // 規範順序: target binding解決 → index → value → in-place更新。
                // targetはlocal/upvalue/globalのいずれでもよく、引数評価前に
                // 解決してupvalueキャプチャを確定させる（push/popと同じ扱い）。
                let target = self.resolve_mutation_target(name, *line);
                if let MutationTarget::Global(global) = &target {
                    // 未定義bindingはindex/valueの副作用より先に報告する
                    // （treeのget_cell検査と同じ順序）。
                    self.chunk
                        .emit(OpCode::RequireGlobal(global.clone()), *line);
                }
                self.compile_slot_expr(index, *line)?;
                self.compile_slot_expr(value, *line)?;
                self.emit_operation(*line);
                self.chunk.emit(OpCode::SetIndex(target), *line);
            }
            Stmt::ExprStmt { expr, line } => {
                self.compile_value_expr(expr, *line)?;
                self.chunk.emit(OpCode::Pop, *line);
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
                line,
            } => {
                self.compile_if(condition, then_body, else_body, *line)?;
            }
            Stmt::While {
                condition,
                body,
                line,
            } => {
                self.compile_while(condition, body, *line)?;
            }
            Stmt::For {
                var,
                iter,
                body,
                line,
            } => {
                self.compile_for(var, iter, body, *line)?;
            }
            Stmt::Break { line } => {
                self.compile_break(*line)?;
            }
            Stmt::Continue { line } => {
                self.compile_continue(*line)?;
            }
            Stmt::FnDef {
                name,
                params,
                body,
                line,
            } => {
                self.compile_fn_def(name, params, body, *line)?;
            }
            Stmt::Return { value, line } => {
                self.compile_value_expr(value, *line)?;
                self.chunk.emit(OpCode::ReturnValue, *line);
            }
            // import はリンク時に解決済みなので、ここへは到達しない
            Stmt::Import { line, .. } => {
                return Err(TsumugiError::internal(
                    *line,
                    "import がリンクされていません",
                ));
            }
            Stmt::TryCatch {
                try_body,
                var,
                catch_body,
                line,
            } => {
                self.compile_try_catch(try_body, var, catch_body, *line)?;
            }
        }
        Ok(())
    }

    // --- 制御フロー ---

    /// try / catch のコンパイル
    fn compile_try_catch(
        &mut self,
        try_body: &[Stmt],
        var: &str,
        catch_body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        // SetupTry: catch ブロックの先頭アドレスを後でパッチ
        let setup_offset = self.chunk.len();
        self.chunk.emit(OpCode::SetupTry(0), line);
        self.try_depth += 1;

        // ループ内の try_depth をインクリメント（break/continue の TeardownTry 発行用）
        if let Some(loop_state) = self.loops.last_mut() {
            loop_state.try_depth += 1;
        }

        // try ブロック
        self.begin_scope();
        self.enter_heap_frame(0, line);
        let try_start = self.chunk.len();
        for stmt in try_body {
            self.compile_stmt(stmt)?;
        }
        // try の本体の末尾（audit-vm-slice-fuel-a。例外で途中から抜けた経路では通らない）。
        self.mark_block_end(try_start, true, false)?;
        self.exit_heap_frame(line);
        self.end_scope(line);

        // try 正常完了: ハンドラを解除して catch をスキップ
        self.chunk.emit(OpCode::TeardownTry, line);
        self.try_depth -= 1;

        // ループ内の try_depth をデクリメント
        if let Some(loop_state) = self.loops.last_mut() {
            loop_state.try_depth -= 1;
        }

        let jump_over_catch = self.chunk.emit_jump(OpCode::Jump(0), line);

        // catch ブロックの先頭アドレスをパッチ
        let catch_start = self.chunk.len();
        if let OpCode::SetupTry(ref mut addr) = self.chunk.code[setup_offset] {
            *addr = catch_start;
        }

        // catch ブロック: エラーメッセージがスタックトップに積まれた状態で開始
        self.begin_scope();
        // catch の本体の frame（continuation frame の slot 1）と error の変数の binding は、例外の配送が
        // tree と同じ行（error の行）で課金して開く（vm-parity-for-iter-peak-heap）。catch の先頭の
        // `HeapBinding` は配送が読んでその場で実行し、飛び先をその次にする（通常の経路では到達しない）。
        self.heap_frames += 1;
        self.heap_frame_starts.push(self.locals.len());
        // エラーメッセージをローカル変数として登録
        let catch_slot = self.locals.len();
        self.add_local(var.to_string());
        self.chunk
            .emit(OpCode::HeapBinding(var.to_string(), catch_slot, None), line);
        let catch_start = self.chunk.len();
        for stmt in catch_body {
            self.compile_stmt(stmt)?;
        }
        // catch の本体の末尾（audit-vm-slice-fuel-a）。本体が空なら例外の配送で直接着く。
        self.mark_block_end(catch_start, true, true)?;
        self.exit_heap_frame(line);
        self.end_scope(line);

        // catch 後への合流点
        self.patch_jump(jump_over_catch)?;

        Ok(())
    }

    /// if / elif / else のコンパイル
    fn compile_if(
        &mut self,
        condition: &Expr,
        then_body: &[Stmt],
        else_body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        // 条件式をコンパイル
        self.compile_slot_expr(condition, line)?;
        // 偽なら else ブロックへジャンプ（飛び先は後でパッチ）
        let jump_to_else = self.chunk.emit_jump(OpCode::JumpIfFalse(0), line);

        // then ブロック
        self.begin_scope();
        self.enter_heap_frame(0, line);
        let then_start = self.chunk.len();
        for stmt in then_body {
            self.compile_stmt(stmt)?;
        }
        // then の本体の末尾（audit-vm-slice-fuel-a）。この if 自身の `JumpIfFalse` は本体の範囲の外。
        self.mark_block_end(then_start, true, false)?;
        self.exit_heap_frame(line);
        self.end_scope(line);

        // then の末尾で else の後ろへジャンプする。else の無い if も、偽の経路で空の else の frame を
        // 開いて閉じる（tree は空の else の continuation frame を課金して戻す。vm-parity-for-iter-peak-heap）。
        {
            let jump_over_else = self.chunk.emit_jump(OpCode::Jump(0), line);
            self.patch_jump(jump_to_else)?;

            // else ブロック（elif は Parser が再帰的に If ノードに変換済み）
            self.begin_scope();
            self.enter_heap_frame(0, line);
            let else_start = self.chunk.len();
            for stmt in else_body {
                self.compile_stmt(stmt)?;
            }
            // else の本体の末尾（audit-vm-slice-fuel-a）。else の無い if の空の else の末尾（tree は
            // 偽の経路で空の else の frame を積む）も同じで、then の経路は前の `Jump` で飛び越すので、
            // 偽の経路で `HeapFrameEnter` から順に進んで来たときだけ効く。
            self.mark_block_end(else_start, true, false)?;
            self.exit_heap_frame(line);
            self.end_scope(line);

            self.patch_jump(jump_over_else)?;
        }

        Ok(())
    }

    /// while ループのコンパイル
    fn compile_while(
        &mut self,
        condition: &Expr,
        body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        let loop_start = self.chunk.len();

        // ループ状態を push（while では continue = 条件チェック先頭）
        self.loops.push(LoopState {
            continue_target: loop_start,
            breaks: Vec::new(),
            continues: Vec::new(),
            locals_count: self.locals.len(),
            continue_resolved: true,
            try_depth: 0,
            heap_frames: self.heap_frames,
            line,
        });

        // 条件式
        self.compile_slot_expr(condition, line)?;
        let exit_jump = self.chunk.emit_jump(OpCode::JumpIfFalse(0), line);
        // loop iteration 開始（§4.1、F-2c Q3 = A 規則 5）: condition が真と決まった後、body の直前。
        self.chunk
            .emit(OpCode::Charge(ChargeKind::LoopIteration), line);

        // ループ本体（ブロックスコープあり）
        self.begin_scope();
        self.enter_heap_frame(0, line);
        let body_start = self.chunk.len();
        for stmt in body {
            self.compile_stmt(stmt)?;
        }
        // 1 反復の本体の末尾（tree の本体の block を畳む前の周。audit-vm-slice-fuel-a）。このループの
        // `continue`・`break` の飛び先では効かない。
        self.mark_block_end(body_start, true, false)?;
        self.exit_heap_frame(line);
        self.end_scope(line);

        // ループ先頭に戻る
        self.mark_yield_point(YieldPointKind::BackEdge)?;
        self.chunk.emit(OpCode::Loop(loop_start), line);

        // ループ脱出先をパッチ
        self.patch_jump(exit_jump)?;

        // break のパッチ
        let loop_state = self.loops.pop().unwrap();
        for break_offset in loop_state.breaks {
            self.patch_jump(break_offset)?;
        }

        Ok(())
    }

    /// for ループのコンパイル
    /// `for item in collection` → コレクションを評価し、インデックス変数と共にwhile的に展開
    fn compile_for(
        &mut self,
        var: &str,
        iter: &Expr,
        body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        // スコープ開始（コレクション・インデックス・ループ変数が入る）
        self.begin_scope();

        // コレクションを評価してスタックに積む（隠しローカル変数として）
        self.compile_slot_expr(iter, line)?;
        // 辞書/文字列をリストに変換（リストはそのまま）
        self.chunk.emit(OpCode::ToIterList, line);
        let collection_slot = self.locals.len();
        self.add_local(HIDDEN_FOR_COLLECTION.to_string());

        // インデックスカウンタ (0) を積む
        self.chunk.emit_constant(Value::Int(0), line);
        let index_slot = self.locals.len();
        self.add_local(HIDDEN_FOR_INDEX.to_string());

        // ループ変数をnullで初期化
        self.chunk.emit_constant(Value::Null, line);
        let var_slot = self.locals.len();
        self.add_local(var.to_string());

        // ループ先頭。最初の反復へ入る前（tree の for の frame の最初の周）も yield 可能点で、
        // back-edge の `Loop` で戻って来たとき（反復の境界は `Loop` の前で判定済み）は効かない
        // （audit-vm-slice-fuel-a）。
        self.mark_yield_point_with(
            YieldPointKind::BackEdge,
            YieldArrival::Counted {
                fallthrough: true,
                sources: Vec::new(),
                exception: false,
            },
        )?;
        let loop_start = self.chunk.len();
        // for では continue_target を後で設定する（インクリメント位置）
        self.loops.push(LoopState {
            continue_target: 0, // 後でパッチ
            breaks: Vec::new(),
            continues: Vec::new(),
            locals_count: self.locals.len(),
            continue_resolved: false,
            try_depth: 0,
            heap_frames: self.heap_frames,
            line,
        });

        // 条件: index < len(collection)
        // コレクションはslotから直接参照する。スタックへ複製すると
        // 反復ごとに全要素をコピーし、ループ全体がO(n^2)になる。
        self.chunk.emit(OpCode::GetLocal(index_slot), line);
        self.chunk.emit(OpCode::LenLocal(collection_slot), line);
        self.chunk.emit(OpCode::Lt, line);
        let exit_jump = self.chunk.emit_jump(OpCode::JumpIfFalse(0), line);
        // loop iteration 開始（§4.1、F-2c Q3 = A 規則 5）: 次の要素があると決まった後。
        self.chunk
            .emit(OpCode::Charge(ChargeKind::LoopIteration), line);

        // ループ変数を反復ごとに新しいcellへ再bindする。
        // 前回値をpopするとlocals_cellsの対応も解除され、escaping closureが
        // 保持する旧cellと次の反復で作られるcellが分離される。
        self.chunk.emit(OpCode::Pop, line);
        self.chunk.emit(OpCode::GetLocal(index_slot), line);
        self.chunk.emit(OpCode::IndexLocal(collection_slot), line);
        // 反復の frame（tree の `begin_for_iteration`: continuation frame の slot 1 → ループ変数の
        // binding）。外側の隠しローカルの scope は frame に数えない（vm-parity-for-iter-peak-heap）。
        self.enter_heap_frame(1, line);
        // ループ変数は外側の隠しローカルの scope にあるが、tree では反復の frame の binding なので、
        // この frame の再宣言の探索の起点に含める（本体の `let x` はループ変数の再宣言）。
        if let Some(start) = self.heap_frame_starts.last_mut() {
            *start = var_slot;
        }
        self.chunk
            .emit(OpCode::HeapBinding(var.to_string(), var_slot, None), line);

        // ループ本体（ブロックスコープあり）
        self.begin_scope();
        let body_start = self.chunk.len();
        for stmt in body {
            self.compile_stmt(stmt)?;
        }
        // 1 反復の本体の末尾（tree の本体の block を畳む前の周。audit-vm-slice-fuel-a）。このループの
        // `continue`・`break` の飛び先では効かない。
        self.mark_block_end(body_start, true, false)?;
        self.exit_heap_frame(line);
        self.end_scope(line);

        // continue の飛び先 = インクリメント処理の先頭
        let increment_start = self.chunk.len();
        // LoopState の continue_target をパッチ
        self.loops.last_mut().unwrap().continue_target = increment_start;
        // continue の前方 Jump をインクリメント位置（= 現在位置）へパッチする
        let continues = std::mem::take(&mut self.loops.last_mut().unwrap().continues);
        for cont_offset in continues {
            self.patch_jump(cont_offset)?;
        }

        // index = index + 1
        self.chunk.emit(OpCode::GetLocal(index_slot), line);
        self.chunk.emit_constant(Value::Int(1), line);
        self.chunk.emit(OpCode::Add, line);
        self.chunk.emit(OpCode::SetLocal(index_slot), line);
        self.chunk.emit(OpCode::Pop, line);

        // ループ先頭に戻る
        self.mark_yield_point(YieldPointKind::BackEdge)?;
        self.chunk.emit(OpCode::Loop(loop_start), line);

        // 脱出先パッチ
        self.patch_jump(exit_jump)?;

        // break パッチ（continue はインクリメント位置で patch 済み）
        let loop_state = self.loops.pop().unwrap();
        for break_offset in loop_state.breaks {
            self.patch_jump(break_offset)?;
        }

        // for スコープ終了（collection, index, var を pop）
        self.end_scope(line);

        Ok(())
    }

    /// break のコンパイル
    fn compile_break(&mut self, line: usize) -> Result<(), TsumugiError> {
        let Some(loop_state) = self.loops.last() else {
            self.emit_loop_control_outside(OpCode::BreakOutsideLoop, line);
            return Ok(());
        };

        // break 時にアクティブな try ハンドラを解除する
        let try_depth = loop_state.try_depth;
        for _ in 0..try_depth {
            self.chunk.emit(OpCode::TeardownTry, line);
        }

        // ループの中で開いた block の scope の frame を閉じる（vm-parity-for-iter-peak-heap）
        let frames_to_exit = self.heap_frames - loop_state.heap_frames;
        if frames_to_exit > 0 {
            self.chunk.emit(OpCode::HeapFrameExit(frames_to_exit), line);
        }

        // ループ内で宣言されたローカル変数をクリーンアップ
        let locals_to_pop = self.locals.len() - loop_state.locals_count;
        if locals_to_pop > 0 {
            self.chunk.emit(OpCode::PopN(locals_to_pop), line);
        }

        // ジャンプ命令を仮で発行（ループ終了後にパッチ）
        let jump_offset = self.chunk.emit_jump(OpCode::Jump(0), line);
        // loop_state を再度可変で取得（borrow checker 対策）
        self.loops.last_mut().unwrap().breaks.push(jump_offset);
        Ok(())
    }

    /// ループの外の break / continue。compile error にせず、到達したときの runtime error を出す。
    /// tree と同じく、同じ関数本体の `try` は catch しないので、先に handler をすべて外す。
    fn emit_loop_control_outside(&mut self, op: OpCode, line: usize) {
        for _ in 0..self.try_depth {
            self.chunk.emit(OpCode::TeardownTry, line);
        }
        self.chunk.emit(op, line);
    }

    /// continue のコンパイル
    fn compile_continue(&mut self, line: usize) -> Result<(), TsumugiError> {
        let Some(loop_state) = self.loops.last() else {
            self.emit_loop_control_outside(OpCode::ContinueOutsideLoop, line);
            return Ok(());
        };
        let continue_target = loop_state.continue_target;
        let continue_resolved = loop_state.continue_resolved;
        let loop_line = loop_state.line;

        // continue 時にアクティブな try ハンドラを解除する
        let try_depth = loop_state.try_depth;
        for _ in 0..try_depth {
            self.chunk.emit(OpCode::TeardownTry, line);
        }

        // ループの中で開いた block の scope の frame を閉じる（vm-parity-for-iter-peak-heap）
        let frames_to_exit = self.heap_frames - loop_state.heap_frames;
        if frames_to_exit > 0 {
            self.chunk.emit(OpCode::HeapFrameExit(frames_to_exit), line);
        }

        // ループ内で宣言されたローカル変数をクリーンアップ
        let locals_to_pop = self.locals.len() - loop_state.locals_count;
        if locals_to_pop > 0 {
            self.chunk.emit(OpCode::PopN(locals_to_pop), line);
        }

        if continue_resolved {
            // while: 飛び先が確定している。loop iteration は次の反復の開始で課金する
            // （F-2c Q3 = A 規則 5）。
            self.mark_yield_point(YieldPointKind::BackEdge)?;
            self.chunk.emit(OpCode::Loop(continue_target), loop_line);
        } else {
            // for: 飛び先（インクリメント位置）は前方なので、前方 Jump を仮で発行して後でパッチ
            // する。`Loop` は back-edge 専用（fuel の課金点 F1）。
            let offset = self.chunk.emit_jump(OpCode::Jump(0), line);
            self.loops.last_mut().unwrap().continues.push(offset);
        }
        Ok(())
    }

    /// 式をコンパイル（結果はスタックトップに積まれる）
    fn compile_expr(&mut self, expr: &Expr, line: usize) -> Result<(), TsumugiError> {
        // tree の式 frame で段階評価される式なら、入口（その式の `Charge(Expression)` の前）を
        // yield 可能点にする（audit-vm-slice-fuel-a の `ExprEntry`）。
        let framed = std::mem::take(&mut self.frame_next);
        let framed_user = std::mem::take(&mut self.frame_next_user);
        // 静的な束縛を持たない builtin 名の呼び出しで、builtin 経路と user 経路の判定が違うなら、判定が
        // 真の経路の条件を作り、入口をその条件つきで積む（audit-vm-slice-fuel-b2b の (5)）。条件の
        // `jump_ip` は、経路を分ける `JumpIfGlobalDefined` を出したときに埋める。
        let routed = self.is_routed_builtin_call(expr, line);
        let route = if routed && framed != framed_user {
            let index = u32::try_from(self.chunk.route_conds.len()).map_err(|_| {
                TsumugiError::internal(line, "経路の条件の表の要素の数が上限を超えました")
            })?;
            self.chunk.route_conds.push(crate::chunk::RouteCond {
                jump_ip: usize::MAX,
                user: framed_user,
                outer: self.route_cond,
            });
            Some(index)
        } else {
            None
        };
        if framed || (routed && framed_user) {
            let mut point = self
                .chunk
                .yield_point_here(YieldPointKind::ExprEntry, YieldArrival::Any);
            point.cond = route.or(self.route_cond);
            self.push_yield_point(point)?;
        }
        let framed_user = if routed { framed_user } else { framed };
        self.compile_expr_body(expr, line, framed, framed_user, route)
    }

    /// 静的な束縛を持たない builtin 名（`print` を除く）の呼び出しか。実行時の大域の束縛の有無で
    /// builtin 経路と user 経路に分かれる（audit-vm-slice-fuel-b2b）。
    fn is_routed_builtin_call(&mut self, expr: &Expr, line: usize) -> bool {
        match expr {
            Expr::Call { callee, .. } => match callee.as_ref() {
                Expr::Ident(name) if name != "print" && is_builtin(name) => {
                    !self.has_static_binding(name, line)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// `route` の条件の `JumpIfGlobalDefined` の ip を埋める（audit-vm-slice-fuel-b2b）。
    fn fill_route_jump(&mut self, route: Option<u32>, jump_ip: usize) {
        if let Some(index) = route
            && let Some(entry) = self.chunk.route_conds.get_mut(index as usize)
        {
            entry.jump_ip = jump_ip;
        }
    }

    /// 式 frame の根の式として compile する（tree の `exec_driver_call_stmt`・`exec_driver_slot_stmt`
    /// が根の式 frame を積む式。audit-vm-slice-fuel-a）。
    fn compile_slot_expr(&mut self, expr: &Expr, line: usize) -> Result<(), TsumugiError> {
        self.frame_next = self.needs_expr_frame(expr);
        // user 経路では呼び出しは常に式 frame を要する（tree の `needs_expr_frame`）。
        self.frame_next_user = true;
        self.compile_expr(expr, line)
    }

    /// 文の値の式（式文・`let`・再代入・`return`）を compile する。tree は callee と全引数が
    /// 呼び出しを含まない呼び出し（e1 の形）を式 frame にせず、それ以外の式 frame を要する式を
    /// 根の式 frame にする（audit-vm-slice-fuel-a）。
    fn compile_value_expr(&mut self, expr: &Expr, line: usize) -> Result<(), TsumugiError> {
        let e1_shape = matches!(
            expr,
            Expr::Call { callee, args }
                if !crate::ast::contains_call(callee) && !args.iter().any(crate::ast::contains_call)
        ) && !self.is_frame_only_builtin_call(expr, line);
        self.frame_next = !e1_shape && self.needs_expr_frame(expr);
        // user 経路（builtin 名を大域の束縛が上書き）では e1 の形だけが式 frame にならない。
        self.frame_next_user = !matches!(
            expr,
            Expr::Call { callee, args }
                if !crate::ast::contains_call(callee) && !args.iter().any(crate::ast::contains_call)
        );
        self.compile_expr(expr, line)
    }

    /// 式 frame の子を compile する。親が式 frame なら、子が式 frame を要するときだけ子も式 frame に
    /// し、子の命令列の末尾の次を親の operand の境界（`Operand`）にする（audit-vm-slice-fuel-a）。
    fn compile_operand(
        &mut self,
        child: &Expr,
        line: usize,
        framed: bool,
    ) -> Result<(), TsumugiError> {
        let start = self.chunk.len();
        self.frame_next = framed && self.needs_expr_frame(child);
        self.frame_next_user = framed;
        self.compile_expr(child, line)?;
        if framed {
            self.mark_counted(YieldPointKind::Operand, start, true, false)?;
        }
        Ok(())
    }

    /// 識別子の名前がこの位置で静的な束縛（local・upvalue）を持つか。
    fn has_static_binding(&mut self, name: &str, line: usize) -> bool {
        self.resolve_local(name, line).is_ok() || self.resolve_upvalue(name).is_some()
    }

    /// `map`・`filter`・`each` と `join`・`contains`・`sort` の呼び出しか（tree の
    /// `is_callback_call`・`is_bulk_call`。静的な束縛を持たない builtin 名）。
    fn is_frame_only_builtin_call(&mut self, expr: &Expr, line: usize) -> bool {
        match expr {
            Expr::Call { callee, .. } => match callee.as_ref() {
                Expr::Ident(name)
                    if matches!(name.as_str(), "map" | "filter" | "each")
                        || crate::builtin_core::is_bulk_builtin(name) =>
                {
                    !self.has_static_binding(name, line)
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// tree の `Evaluator::needs_expr_frame` を compile 時に写したもの（audit-vm-slice-fuel-a）。
    /// 識別子 callee の束縛は静的な束縛（local・upvalue）で判定し、静的な束縛を持たない builtin 名は
    /// builtin として、それ以外の名前はユーザー関数として扱う。静的な束縛を持たない builtin 名の呼び出しの
    /// user 経路（大域の束縛が上書きしたとき）の判定は、呼び出し元が [`Self::frame_next_user`] に別に置き、
    /// 判定が経路で違えば経路の条件を付ける（audit-vm-slice-fuel-b2b）。
    fn needs_expr_frame(&mut self, expr: &Expr) -> bool {
        if !crate::ast::contains_call(expr) {
            return false;
        }
        match expr {
            Expr::Call { callee, args } => match callee.as_ref() {
                Expr::Ident(name) if is_builtin(name) && !self.has_static_binding(name, 0) => {
                    match name.as_str() {
                        "map" | "filter" | "each" => true,
                        _ if crate::builtin_core::is_bulk_builtin(name) => true,
                        "input" | "args" | "now" | "pop" => false,
                        _ => args.iter().any(crate::ast::contains_call),
                    }
                }
                _ => true,
            },
            Expr::BinOp { .. }
            | Expr::UnaryOp { .. }
            | Expr::Index { .. }
            | Expr::List(_)
            | Expr::Dict(_)
            | Expr::FStr(_) => true,
            _ => false,
        }
    }

    /// `framed_user`・`route` は静的な束縛を持たない builtin 名の呼び出しの user 経路の判定と、判定が
    /// 経路で違うときの条件（audit-vm-slice-fuel-b2b）。それ以外の式では `framed_user == framed`・`None`。
    fn compile_expr_body(
        &mut self,
        expr: &Expr,
        line: usize,
        framed: bool,
        framed_user: bool,
        route: Option<u32>,
    ) -> Result<(), TsumugiError> {
        // expression へ入る（§4.1、F-2c Q3 = A 規則 2、前順）。
        self.emit_expression(line);
        match expr {
            Expr::Int(n) => {
                self.chunk.emit_constant(Value::Int(*n), line);
            }
            Expr::Float(n) => {
                self.chunk.emit_constant(Value::Float(*n), line);
            }
            Expr::Str(s) => {
                self.chunk
                    .emit_constant(Value::str_constant(s.clone()), line);
            }
            Expr::Bool(b) => {
                self.chunk.emit_constant(Value::Bool(*b), line);
            }
            Expr::Null => {
                self.chunk.emit_constant(Value::Null, line);
            }
            Expr::Ident(name) => {
                self.compile_name_read(name, line, false);
            }
            Expr::BinOp { left, op, right } => {
                match op {
                    // and: 短絡評価（左辺が偽なら左辺の値を返す）
                    BinOpKind::And => {
                        self.compile_operand(left, line, framed)?;
                        // 右を評価するかを決める前に operation 1（F-2c Q3 = A 規則 3）
                        self.emit_operation(line);
                        // 左辺が偽ならスタックに残したままジャンプ
                        let jump = self.chunk.emit_jump(OpCode::JumpIfFalseKeep(0), line);
                        // 左辺が真 → 左辺を捨てて右辺を評価
                        self.chunk.emit(OpCode::Pop, line);
                        self.compile_operand(right, line, framed)?;
                        self.patch_jump(jump)?;
                    }
                    // or: 短絡評価（左辺が真なら左辺の値を返す）
                    BinOpKind::Or => {
                        self.compile_operand(left, line, framed)?;
                        self.emit_operation(line);
                        // 左辺が真ならスタックに残したままジャンプ
                        let jump = self.chunk.emit_jump(OpCode::JumpIfTrueKeep(0), line);
                        // 左辺が偽 → 左辺を捨てて右辺を評価
                        self.chunk.emit(OpCode::Pop, line);
                        self.compile_operand(right, line, framed)?;
                        self.patch_jump(jump)?;
                    }
                    _ => {
                        self.compile_operand(left, line, framed)?;
                        self.compile_operand(right, line, framed)?;
                        let opcode = match op {
                            BinOpKind::Add => OpCode::Add,
                            BinOpKind::Sub => OpCode::Sub,
                            BinOpKind::Mul => OpCode::Mul,
                            BinOpKind::Div => OpCode::Div,
                            BinOpKind::Mod => OpCode::Mod,
                            BinOpKind::Eq => OpCode::Eq,
                            BinOpKind::NotEq => OpCode::NotEq,
                            BinOpKind::Lt => OpCode::Lt,
                            BinOpKind::Gt => OpCode::Gt,
                            BinOpKind::LtEq => OpCode::LtEq,
                            BinOpKind::GtEq => OpCode::GtEq,
                            BinOpKind::And | BinOpKind::Or => unreachable!(),
                        };
                        self.emit_operation(line);
                        self.chunk.emit(opcode, line);
                    }
                }
            }
            Expr::UnaryOp { op, expr } => {
                self.compile_operand(expr, line, framed)?;
                self.emit_operation(line);
                match op {
                    UnaryOpKind::Neg => self.chunk.emit(OpCode::Negate, line),
                    UnaryOpKind::Not => self.chunk.emit(OpCode::Not, line),
                }
            }
            Expr::Call { callee, args } => {
                // printは予約tokenのため常にbuiltinへ直接dispatchする。
                if let Expr::Ident(name) = callee.as_ref() {
                    if name == "print" {
                        let arg_count = args.len();
                        self.emit_invocation(line);
                        for arg in args {
                            self.compile_operand(arg, line, framed)?;
                        }
                        self.chunk.emit(OpCode::Print(arg_count), line);
                        self.chunk.emit_constant(Value::Null, line);
                        return Ok(());
                    }

                    if is_builtin(name) {
                        // lexical bindingがあればuser callとしてcompileする。
                        // 未解決時はruntime globalの有無でuser/builtinを選び、
                        // 後続宣言・import・REPLでも実行時のbindingを優先する。
                        let has_static_binding = self.resolve_local(name, line).is_ok()
                            || self.resolve_upvalue(name).is_some();
                        if !has_static_binding {
                            if self.has_single_identifier_form(name, args, line) {
                                // 引数が識別子 1 個だけの形（`len(x)` / `pop(x)`）は、引数の
                                // bytecode が定数サイズなので 2 経路を別々に出してよい。
                                // 経路ごとに別々に出す命令列は、その命令列が経路の条件そのものなので、
                                // この呼び出しの条件は付けない（audit-vm-slice-fuel-b2b）。
                                let user_jump = self
                                    .chunk
                                    .emit_jump(OpCode::JumpIfGlobalDefined(name.clone(), 0), line);
                                self.fill_route_jump(route, user_jump);
                                self.compile_builtin_call(name, args, line, framed)?;
                                let end_jump = self.chunk.emit_jump(OpCode::Jump(0), line);

                                self.patch_jump(user_jump)?;
                                self.compile_user_call(callee, args, line, framed_user)?;
                                self.patch_jump(end_jump)?;
                            } else {
                                self.compile_shared_builtin_call(
                                    callee,
                                    name,
                                    args,
                                    line,
                                    (framed, framed_user),
                                    route,
                                )?;
                            }
                            return Ok(());
                        }
                    }
                }

                self.compile_user_call(callee, args, line, framed)?;
            }
            Expr::List(elements) => {
                self.chunk.emit_constant(
                    Value::List(crate::value::Tracked::constant(Vec::new())),
                    line,
                );
                for elem in elements {
                    self.compile_operand(elem, line, framed)?;
                    self.chunk.emit(OpCode::ListPush, line);
                }
            }
            Expr::Dict(pairs) => {
                self.chunk.emit_constant(
                    Value::Dict(crate::value::Tracked::constant(
                        std::collections::BTreeMap::new(),
                    )),
                    line,
                );
                for (i, (key, val)) in pairs.iter().enumerate() {
                    self.compile_operand(key, line, framed)?;
                    // tree の Dict の式 frame は key の型検査を 1 段、挿入（最後の組でなければ）を
                    // 1 段として進めるので、その段の間も yield 可能点（audit-vm-slice-fuel-a）。
                    if framed {
                        self.mark_yield_point(YieldPointKind::Operand)?;
                    }
                    self.compile_operand(val, line, framed)?;
                    self.chunk
                        .emit(OpCode::DictInsert(i + 1 == pairs.len()), line);
                    if framed && i + 1 < pairs.len() {
                        self.mark_yield_point(YieldPointKind::Operand)?;
                    }
                }
            }
            Expr::Index { object, index } => {
                // 副作用のないindex式なら、コレクションをスタックへ複製せず
                // ローカルslotから参照で読む（AUD-041）。
                if let Expr::Ident(name) = object.as_ref()
                    && crate::ast::is_side_effect_free(index)
                    && let Ok(slot) = self.resolve_local(name, line)
                {
                    // object の識別子は読み取りを出さないが、expression 1 は払う。
                    self.emit_expression(line);
                    if framed {
                        self.mark_yield_point(YieldPointKind::Operand)?;
                    }
                    self.compile_operand(index, line, framed)?;
                    self.emit_operation(line);
                    self.chunk.emit(OpCode::IndexLocal(slot), line);
                } else {
                    self.compile_operand(object, line, framed)?;
                    self.compile_operand(index, line, framed)?;
                    self.emit_operation(line);
                    self.chunk.emit(OpCode::Index, line);
                }
            }
            Expr::Lambda { params, body } => {
                self.compile_lambda(params, body, line)?;
            }
            Expr::FStr(parts) => {
                let part_count = parts.len();
                for part in parts {
                    match part {
                        FStrExprPart::Literal(s) => {
                            // リテラル部分は課金なしで積む（REV-015 Slice 6）。tree engine は
                            // リテラルを push_str で結合し個別課金しないため、VM も LoadConstRaw
                            // を使い、結合後の最終 body だけを FStrConcat が課金する。
                            let idx = self.chunk.add_constant(Value::str_constant(s.clone()));
                            self.chunk.emit(OpCode::LoadConstRaw(idx), line);
                        }
                        FStrExprPart::Expr(expr) => {
                            self.compile_operand(expr, line, framed)?;
                        }
                    }
                }
                self.chunk.emit(OpCode::FStrConcat(part_count), line);
            }
        }
        Ok(())
    }

    /// `len(識別子)` / `pop(識別子)` のように、引数が識別子 1 個だけの builtin 名の呼び出しが
    /// 専用 lowering に入る形か。この形は引数の bytecode が定数サイズなので、builtin 経路と
    /// user 経路を別々に出しても入れ子で増えない。
    fn has_single_identifier_form(&mut self, name: &str, args: &[Expr], line: usize) -> bool {
        match (name, args) {
            ("len", [Expr::Ident(var_name)]) => self.resolve_local(var_name, line).is_ok(),
            ("pop", [Expr::Ident(_)]) => true,
            _ => false,
        }
    }

    /// 引数が識別子 1 個だけの形（[`Self::has_single_identifier_form`]）の builtin 経路を
    /// 現在のengine固有契約でcompileする。
    fn compile_builtin_call(
        &mut self,
        name: &str,
        args: &[Expr],
        line: usize,
        framed: bool,
    ) -> Result<(), TsumugiError> {
        self.emit_invocation(line);
        if crate::builtin_core::is_context_builtin(name) {
            self.chunk.emit(
                OpCode::ValidateBuiltinCall(
                    name.to_string(),
                    args.len(),
                    matches!(args.first(), Some(Expr::Ident(_))),
                ),
                line,
            );
        }

        // len(識別子) はコレクションを複製せず長さだけ読む（AUD-041）
        if name == "len"
            && let [Expr::Ident(var_name)] = args
            && let Ok(slot) = self.resolve_local(var_name, line)
        {
            // 引数の識別子は読み取りを出さないが、expression 1 は払う。
            self.emit_expression(line);
            self.chunk.emit(OpCode::LenLocal(slot), line);
            return Ok(());
        }

        // builtin ID は registry から引く。ここは is_builtin(name) を満たした名前だけに
        // 到達するため、欠落は内部不整合である（AUD-049）。
        let builtin_id = self.resolve_builtin_id(name, line)?;

        // pop は第一引数のリストを破壊的に変更する → 実行後に元の変数スロットを更新する。
        // 引数がちょうど 1 個の識別子の形だけがここに入る（それ以外は共有 lowering の汎用経路）。
        if name == "pop"
            && let [Expr::Ident(var_name)] = args
        {
            let target = self.resolve_mutation_target(var_name, line);
            self.compile_expr(&args[0], line)?;
            self.chunk.emit(OpCode::CallBuiltin(builtin_id, 1), line);
            // pop の戻り値（取り出した要素）はスタックに残したまま、binding の上で List の
            // 末尾を取り除く。binding の値をスタックへ複製しないので COW で複製しない。
            // 内部命令なので source から呼べない。
            self.chunk.emit(OpCode::PopBinding(target), line);
            return Ok(());
        }

        let arg_count = args.len();
        for arg in args {
            self.compile_operand(arg, line, framed)?;
        }
        self.chunk
            .emit(OpCode::CallBuiltin(builtin_id, arg_count), line);
        Ok(())
    }

    /// builtin 名の呼び出しを、引数の bytecode を builtin 経路と user 経路で共有して compile する。
    ///
    /// 引数式を 2 経路で別々に compile すると、入れ子 k 段で bytecode が 2^k になる
    /// （issue #292）。分岐（`JumpIfGlobalDefined`）は引数の評価より前の 1 回で決め、
    /// 経路ごとに違う前処理だけを 2 つ出し、引数は 1 回だけ出す。
    ///
    /// stack の形（引数の直前、callee の位置 = 印の位置）:
    /// - user 経路: `[callee, arg0, ...]`（`PrepareCall` → callee → `ValidateCall` → 引数）
    /// - builtin 経路: `[Null(印), arg0, ...]`（`ValidateBuiltinCall` → 印 → 引数）
    ///
    /// user 経路の callee は `ValidateCall` を通った `VmFn` なので `Null` ではない。引数の後の
    /// `JumpIfBuiltinMark` が印を見て、builtin 経路なら印を取り除いて builtin の後処理へ、
    /// user 経路なら次の `Call` へ進む。
    ///
    /// `push(識別子, 値)` は第2引数だけを共有する。第1引数の位置には、user 経路も builtin 経路も
    /// 識別子の読み取りを置く（builtin 経路ではこれが第2引数の評価前の snapshot になる）。
    /// builtin 経路の `ListPushBinding` は value と snapshot を pop して binding へ書き戻し、
    /// 式の結果 `Null` を積む。stack の深さは user 経路の `Call` の後と揃う。
    ///
    /// `framed` は（builtin 経路、user 経路）の式 frame の判定。違うときは `route` が判定が真の経路の
    /// 条件で、共有の引数の中の yield 可能点と印はその条件を持つ（audit-vm-slice-fuel-b2b）。
    fn compile_shared_builtin_call(
        &mut self,
        callee: &Expr,
        name: &str,
        args: &[Expr],
        line: usize,
        framed: (bool, bool),
        route: Option<u32>,
    ) -> Result<(), TsumugiError> {
        let (framed_builtin, framed_user) = framed;
        let builtin_id = self.resolve_builtin_id(name, line)?;
        let arg_count = args.len();

        // REV-015 Slice 6 push charge parity: `push(識別子, 値)` は対象 binding storage を
        // 直接書き換える `ListPushBinding`（`SetIndex` と同じ in-place 経路）へ lowering する。
        // `CallBuiltin(builtin_push)` だと full-clone した backing を返して list_body(N+1) を
        // 丸ごと課金し、peak_heap がスパイクして tree の in-place delta 課金とずれる。
        // `builtin_push` は registry 契約・エラーメッセージ parity のため残置する。
        let push_target = match (name, args) {
            ("push", [Expr::Ident(var_name), _]) => {
                Some(self.resolve_mutation_target(var_name, line))
            }
            _ => None,
        };

        let user_jump = self
            .chunk
            .emit_jump(OpCode::JumpIfGlobalDefined(name.to_string(), 0), line);
        self.fill_route_jump(route, user_jump);

        // --- builtin 経路の前処理（引数より前） ---
        self.emit_invocation(line);
        if crate::builtin_core::is_context_builtin(name) {
            self.chunk.emit(
                OpCode::ValidateBuiltinCall(
                    name.to_string(),
                    arg_count,
                    matches!(args.first(), Some(Expr::Ident(_))),
                ),
                line,
            );
        }
        if let Some(MutationTarget::Global(global)) = &push_target {
            // 未定義 binding は value の副作用より先に報告する（tree の get_cell 検査と
            // 同じ順序。IndexAssign の lowering と対称）。
            self.chunk.emit(OpCode::RequireGlobal(global.clone()), line);
        }
        // callee の位置に置く印。
        self.chunk.emit_constant(Value::Null, line);
        if push_target.is_some() {
            // 第1引数の位置（user 経路では対象 List の読み取り）。builtin 経路では第2引数の評価より
            // 前に binding の値を snapshot として積む（issue #293）。`ListPushBinding` が snapshot と
            // 値を pop して push の結果 Null を積む。
            if let Expr::Ident(var_name) = &args[0] {
                // 第1引数の識別子（expression 1）。user 経路の `compile_expr` と同じ課金。
                self.emit_expression(line);
                self.compile_name_read(var_name, line, false);
            }
        }
        let to_args = self.chunk.emit_jump(OpCode::Jump(0), line);

        // --- user 経路の前処理（引数より前） ---
        self.patch_jump(user_jump)?;
        self.emit_invocation(line);
        self.chunk.emit(OpCode::PrepareCall, line);
        if let Expr::Ident(callee_name) = callee {
            self.compile_name_read(callee_name, line, true);
        } else {
            self.compile_expr(callee, line)?;
        }
        self.chunk.emit(OpCode::ValidateCall(arg_count), line);
        let shared_args = if push_target.is_some() {
            // user 経路の第 1 引数は user 経路だけの命令列なので、式 frame なら operand の境界をこの
            // 経路の中に置く（`compile_user_call` と同じ位置。audit-vm-slice-fuel-b2b）。
            let start = self.chunk.len();
            self.compile_expr(&args[0], line)?;
            if framed_user {
                self.mark_counted(YieldPointKind::Operand, start, true, false)?;
            }
            &args[1..]
        } else {
            args
        };

        // --- 共有する引数 ---
        // 判定が経路で違うなら、引数の中の要素は判定が真の経路でだけ効く（その条件を外側の条件と
        // 合わせた積として持つ。audit-vm-slice-fuel-b2b）。
        self.patch_jump(to_args)?;
        let shared_framed = framed_builtin || framed_user;
        let outer_route = self.route_cond;
        if route.is_some() {
            self.route_cond = route;
        }
        let shared = shared_args
            .iter()
            .try_for_each(|arg| self.compile_operand(arg, line, shared_framed));
        self.route_cond = outer_route;
        shared?;

        // --- 引数の後: 印で経路を選ぶ ---
        let builtin_post = self
            .chunk
            .emit_jump(OpCode::JumpIfBuiltinMark(arg_count, 0), line);
        self.chunk.emit(OpCode::Call(arg_count), line);
        let end_jump = self.chunk.emit_jump(OpCode::Jump(0), line);

        self.patch_jump(builtin_post)?;
        if let Some(target) = push_target {
            // value と snapshot を pop して、snapshot へ追加した List を binding へ書き戻し、
            // push 式の結果 Null を積む。
            self.chunk.emit(OpCode::ListPushBinding(target), line);
        } else {
            // tree が式 frame で進める `join`・`contains`・`sort` は、chunk 境界を yield 可能点にする印を
            // 置く（audit-vm-slice-fuel-b2a。親が式 frame でない引数の中の呼び出しには置かない）。
            if framed_builtin && crate::builtin_core::is_bulk_builtin(name) {
                self.chunk
                    .bulk_yield_calls
                    .push(crate::chunk::BulkYieldCall {
                        ip: self.chunk.len(),
                        cond: self.route_cond,
                    });
            }
            self.chunk
                .emit(OpCode::CallBuiltin(builtin_id, arg_count), line);
        }
        self.patch_jump(end_jump)?;
        Ok(())
    }

    /// builtin 名から [`crate::builtin_registry::BuiltinId`] を引く。
    /// registry に無ければ内部不整合として構造化エラーにする（source から到達不能）。
    fn resolve_builtin_id(
        &self,
        name: &str,
        line: usize,
    ) -> Result<crate::builtin_registry::BuiltinId, TsumugiError> {
        crate::builtin_registry::id_of(name).ok_or_else(|| {
            TsumugiError::internal(
                line,
                format!("未登録の builtin をコンパイルしようとしました: {}", name),
            )
        })
    }

    fn resolve_mutation_target(&mut self, name: &str, line: usize) -> MutationTarget {
        if let Ok(slot) = self.resolve_local(name, line) {
            MutationTarget::Local(slot)
        } else if let Some(index) = self.resolve_upvalue(name) {
            MutationTarget::Upvalue(index)
        } else {
            MutationTarget::Global(name.to_string())
        }
    }

    /// user function callを規範順序でcompileする。
    fn compile_user_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        line: usize,
        framed: bool,
    ) -> Result<(), TsumugiError> {
        // step/depth検査 → callee評価 → callable/arity検査 → 引数評価 → Call
        let arg_count = args.len();
        self.emit_invocation(line);
        self.chunk.emit(OpCode::PrepareCall, line);
        if let Expr::Ident(name) = callee {
            // 未解決calleeもcompile errorにせずruntime global lookupへ落とす。
            // 存在しない場合の診断はtree evaluatorと同じ canonical な
            // 「未定義の変数または関数」にする（AUD-019）。
            self.compile_name_read(name, line, true);
        } else {
            self.compile_operand(callee, line, framed)?;
        }
        self.chunk.emit(OpCode::ValidateCall(arg_count), line);
        for arg in args {
            self.compile_operand(arg, line, framed)?;
        }
        self.chunk.emit(OpCode::Call(arg_count), line);
        Ok(())
    }

    /// expression へ入る課金（§4.1）を出す。
    fn emit_expression(&mut self, line: usize) {
        self.chunk
            .emit(OpCode::Charge(ChargeKind::Expression), line);
    }

    /// 論理 operation の課金（§4.1）を、operand の評価の後・演算の直前に出す。
    fn emit_operation(&mut self, line: usize) {
        self.chunk.emit(OpCode::Charge(ChargeKind::Operation), line);
    }

    /// invocation の課金（§4.1）を、callee と引数の評価より前に出す。
    fn emit_invocation(&mut self, line: usize) {
        self.chunk
            .emit(OpCode::Charge(ChargeKind::Invocation), line);
    }

    /// 識別子読み取りをstatic slot優先でloweringし、未解決名だけをruntime globalへ落とす。
    fn compile_name_read(&mut self, name: &str, line: usize, for_call: bool) {
        if let Ok(slot) = self.resolve_local(name, line) {
            self.chunk.emit(OpCode::GetLocal(slot), line);
        } else if let Some(upvalue_idx) = self.resolve_upvalue(name) {
            self.chunk.emit(OpCode::GetUpvalue(upvalue_idx), line);
        } else if for_call {
            self.chunk
                .emit(OpCode::GetGlobalForCall(name.to_string()), line);
        } else {
            self.chunk.emit(OpCode::GetGlobal(name.to_string()), line);
        }
    }

    // --- スコープ管理 ---

    fn begin_scope(&mut self) {
        self.scope_depth += 1;
    }

    fn end_scope(&mut self, line: usize) {
        self.scope_depth -= 1;
        // 現在のスコープより深いローカル変数を削除
        let mut pop_count = 0;
        while let Some(local) = self.locals.last() {
            if local.depth <= self.scope_depth {
                break;
            }
            self.pop_local();
            pop_count += 1;
        }
        if pop_count > 0 {
            self.chunk.emit(OpCode::PopN(pop_count), line);
        }
    }

    // --- ローカル変数管理 ---

    /// 関数定義のコンパイル
    fn compile_fn_def(
        &mut self,
        name: &str,
        params: &[String],
        body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        // 関数本体を別の Compiler でコンパイル（親のlocalsと祖先スコープを渡す）
        // enclosing_upvalues には親が到達可能な祖先変数を渡す
        // （親の enclosing_locals + 親の enclosing_upvalues を合成）
        let ancestor_vars = self.build_ancestor_vars();
        let mut fn_compiler = Compiler::new_enclosed(self.locals.clone(), ancestor_vars);
        fn_compiler.side_table_budget = self.side_table_budget.clone();
        fn_compiler.chunk.name = name.to_string();
        fn_compiler.capture_table = Rc::clone(&self.capture_table);

        // 再帰呼び出し用に関数自身の名前を slot 0 として登録
        fn_compiler.add_local(name.to_string());

        // パラメータをローカル変数として登録（slot 1, 2, 3, ...）
        for param in params {
            fn_compiler.add_local(param.clone());
        }

        // 本体をコンパイル
        for stmt in body {
            fn_compiler.compile_stmt(stmt)?;
        }

        // 明示的な return がない場合のフォールバック: null を返す。本体の末尾は slice fuel の
        // yield 可能点（audit-vm-slice-fuel-a。tree の関数本体の frame を畳む前の周）。
        fn_compiler.mark_yield_point(YieldPointKind::BlockEnd)?;
        fn_compiler.chunk.emit_constant(Value::Null, line);
        fn_compiler.chunk.emit(OpCode::ReturnValue, line);

        let mut fn_chunk = fn_compiler.chunk;
        fn_chunk.max_locals = fn_compiler.max_locals;
        self.finish_capture_names(body, fn_compiler.child_capture_ids, &mut fn_chunk)?;
        let mut upvalues = fn_compiler.upvalues;

        // 子の is_local=false upvalue を解決（親が中間キャプチャを行う）
        self.resolve_child_upvalues(&mut upvalues);

        // capture を明示記述子として確定し、プロトタイプ表へ登録する（REV-005）。
        // 隣接 opcode 列（GetLocal/GetUpvalue）からの逆算は廃止する。
        let proto_index = self.add_prototype(
            name.to_string(),
            params.len(),
            params.to_vec(),
            fn_chunk,
            &upvalues,
        );

        // capture 0 件でも必ず MakeClosure を通す（AUD-048）。実行時に一意な
        // FunctionId を持つ新インスタンスを生成し、同じ fn 式を複数回評価した値が
        // 別物になるようにする。
        self.chunk.emit(OpCode::MakeClosure(proto_index), line);

        // 関数名を現在のscopeへ登録する。script top-levelならruntime globalにも公開する。
        self.declare_local(name.to_string(), line);

        Ok(())
    }

    /// ラムダ（無名関数）のコンパイル
    fn compile_lambda(
        &mut self,
        params: &[String],
        body: &[Stmt],
        line: usize,
    ) -> Result<(), TsumugiError> {
        let ancestor_vars = self.build_ancestor_vars();
        let mut fn_compiler = Compiler::new_enclosed(self.locals.clone(), ancestor_vars);
        fn_compiler.side_table_budget = self.side_table_budget.clone();
        fn_compiler.chunk.name = "<lambda>".to_string();
        fn_compiler.capture_table = Rc::clone(&self.capture_table);

        // ラムダ自身は物理slot 0を使うが、sourceから参照できない内部名にする。
        fn_compiler.add_local("<lambda>".to_string());

        for param in params {
            fn_compiler.add_local(param.clone());
        }

        for stmt in body {
            fn_compiler.compile_stmt(stmt)?;
        }

        // 本体の末尾は slice fuel の yield 可能点（audit-vm-slice-fuel-a）。
        fn_compiler.mark_yield_point(YieldPointKind::BlockEnd)?;
        fn_compiler.chunk.emit_constant(Value::Null, line);
        fn_compiler.chunk.emit(OpCode::ReturnValue, line);

        let mut fn_chunk = fn_compiler.chunk;
        fn_chunk.max_locals = fn_compiler.max_locals;
        self.finish_capture_names(body, fn_compiler.child_capture_ids, &mut fn_chunk)?;
        let mut upvalues = fn_compiler.upvalues;

        // 子の is_local=false upvalue を解決（親が中間キャプチャを行う）
        self.resolve_child_upvalues(&mut upvalues);

        // capture を明示記述子として確定し、プロトタイプ表へ登録する（REV-005）。
        let proto_index = self.add_prototype(
            "<lambda>".to_string(),
            params.len(),
            params.to_vec(),
            fn_chunk,
            &upvalues,
        );

        // capture 0 件でも必ず MakeClosure を通し、評価ごとに一意な FunctionId を得る（AUD-048）
        self.chunk.emit(OpCode::MakeClosure(proto_index), line);

        Ok(())
    }

    /// 言語上のbindingを現在scopeへ追加する。
    /// script top-levelだけは、宣言が実際に実行された時点で同じslotをglobal公開する。
    fn declare_local(&mut self, name: String, line: usize) {
        let slot = self.locals.len();
        let is_script_top_level = self.scope_depth == 0 && self.enclosing_locals.is_none();
        self.add_local(name.clone());
        if is_script_top_level {
            self.chunk
                .emit(OpCode::RegisterGlobal(name.clone(), slot), line);
        }
        // block の中の binding は tree の `Env::set` の cell と同じく §5.1 の 32 を課金する
        // （vm-parity-for-iter-peak-heap）。関数の本体の直下の binding も同じく `HeapBinding` を出し、VM は
        // 呼び出しの単位の frame に持つ（vm-parity-binding-slot-heap、決定記録 Q2=A）。トップレベルは
        // `RegisterGlobal` の実行の中で課金する。
        let function_body_direct = self.heap_frames == 0 && self.enclosing_locals.is_some();
        if self.heap_frames > 0 || function_body_direct {
            // 同じ heap の frame の中の同じ名前の前の宣言（再宣言）を静的に探し、その slot を operand に
            // 持たせる（判断役が選択（PR #607）、Q1=A）。frame の中の文は順に実行され、分岐・反復は別の
            // frame を開くので、前の宣言は必ず先に実行されている。閉じた内側の scope の local は
            // `end_scope` で `locals` から外れている。関数の本体の直下は slot 0（self-binding）と引数を
            // 含む本体の scope 全体が範囲になる（tree は self-binding・引数と同じ scope に束縛する）。
            let start = if function_body_direct {
                0
            } else {
                self.heap_frame_starts.last().copied().unwrap_or(slot)
            };
            let previous = self
                .locals
                .get(start..slot)
                .and_then(|frame_locals| frame_locals.iter().rposition(|l| l.name == name))
                .map(|i| start + i);
            self.chunk
                .emit(OpCode::HeapBinding(name, slot, previous), line);
        }
    }

    /// tree が scope を作る frame を開く（`HeapFrameEnter`。vm-parity-for-iter-peak-heap）。
    fn enter_heap_frame(&mut self, slots: usize, line: usize) {
        self.chunk.emit(OpCode::HeapFrameEnter(slots), line);
        self.heap_frames += 1;
        self.heap_frame_starts.push(self.locals.len());
    }

    /// 最も内側の frame を閉じる（`HeapFrameExit(1)`）。
    fn exit_heap_frame(&mut self, line: usize) {
        self.chunk.emit(OpCode::HeapFrameExit(1), line);
        self.heap_frames -= 1;
        self.heap_frame_starts.pop();
    }

    /// 最も内側の local を外し、`local_name_counts` を更新する。
    fn pop_local(&mut self) {
        if let Some(local) = self.locals.pop()
            && let Some(count) = self.local_name_counts.get_mut(&local.name)
        {
            *count -= 1;
            if *count == 0 {
                self.local_name_counts.remove(&local.name);
            }
        }
    }

    fn add_local(&mut self, name: String) {
        self.max_locals = self.max_locals.max(self.locals.len() + 1);
        *self.local_name_counts.entry(name.clone()).or_insert(0) += 1;
        self.locals.push(Local {
            name,
            depth: self.scope_depth,
        });
    }

    fn resolve_local(&self, name: &str, line: usize) -> Result<usize, TsumugiError> {
        for (i, local) in self.locals.iter().enumerate().rev() {
            if local.name == name {
                return Ok(i);
            }
        }
        Err(TsumugiError::undefined_name(line, name))
    }

    /// 外側のスコープから変数を探し、upvalue として登録する
    /// 見つかった場合は upvalue のインデックスを返す
    /// 多段キャプチャ: 親のローカル → 親の祖先変数の順に検索
    fn resolve_upvalue(&mut self, name: &str) -> Option<usize> {
        // まず親のローカル変数を検索（is_local=true）
        if let Some(enclosing) = &self.enclosing_locals {
            for (i, local) in enclosing.iter().enumerate().rev() {
                if local.name == name {
                    return Some(self.add_upvalue(i, true, name));
                }
            }
        }
        // 親の祖先変数を検索（is_local=false: 親経由で祖先の変数をキャプチャ）
        // ここでの slot は enclosing_upvalues 内のインデックス（後で親側で解決する）
        if let Some(enclosing_uvs) = &self.enclosing_upvalues {
            for (i, uv) in enclosing_uvs.iter().enumerate() {
                if uv.name == name {
                    return Some(self.add_upvalue(i, false, name));
                }
            }
        }
        None
    }

    /// upvalue を登録する（既に同じものがあれば既存のインデックスを返す）
    fn add_upvalue(&mut self, slot: usize, is_local: bool, name: &str) -> usize {
        // 既に同じ upvalue が登録されているか確認
        for (i, uv) in self.upvalues.iter().enumerate() {
            if uv.slot == slot && uv.is_local == is_local {
                return i;
            }
        }
        let index = self.upvalues.len();
        self.upvalues.push(Upvalue {
            slot,
            is_local,
            name: name.to_string(),
        });
        index
    }

    /// 子コンパイラに渡す祖先変数リストを構築する
    /// 自身の enclosing_locals + enclosing_upvalues を合成して、
    /// 子がさらに上の変数を参照できるようにする
    fn build_ancestor_vars(&self) -> Vec<Upvalue> {
        let mut vars = Vec::new();
        // 自身の enclosing_locals（自分の親のローカル変数）
        if let Some(enclosing) = &self.enclosing_locals {
            for local in enclosing {
                vars.push(Upvalue {
                    slot: 0, // 実際のスロットは resolve 時に決まる
                    is_local: true,
                    name: local.name.clone(),
                });
            }
        }
        // 自身の enclosing_upvalues（自分の祖先の変数）
        if let Some(uvs) = &self.enclosing_upvalues {
            for uv in uvs {
                // 既に同名がなければ追加
                if !vars.iter().any(|v| v.name == uv.name) {
                    vars.push(uv.clone());
                }
            }
        }
        vars
    }

    /// 子コンパイラの upvalue を解決する: is_local=false の upvalue について、
    /// 親（self）が実際にキャプチャを行い、正しい slot を設定する
    fn resolve_child_upvalues(&mut self, child_upvalues: &mut [Upvalue]) {
        for child_uv in child_upvalues.iter_mut() {
            if !child_uv.is_local {
                // 子が祖先変数を要求 → 親が自分の upvalue として確保する
                let parent_uv_index = self.ensure_upvalue_for_ancestor(&child_uv.name);
                child_uv.slot = parent_uv_index;
            }
        }
    }

    /// 指定名の変数を自身の upvalue として確保する（なければ追加）
    /// 戻り値は self.upvalues 内のインデックス
    fn ensure_upvalue_for_ancestor(&mut self, name: &str) -> usize {
        // 既に自分の upvalues にあるか
        for (i, uv) in self.upvalues.iter().enumerate() {
            if uv.name == name {
                return i;
            }
        }
        // 自分の enclosing_locals から探す
        if let Some(enclosing) = &self.enclosing_locals {
            for (i, local) in enclosing.iter().enumerate().rev() {
                if local.name == name {
                    return self.add_upvalue(i, true, name);
                }
            }
        }
        // 自分の enclosing_upvalues から探す
        if let Some(enclosing_uvs) = &self.enclosing_upvalues {
            for (i, uv) in enclosing_uvs.iter().enumerate() {
                if uv.name == name {
                    return self.add_upvalue(i, false, name);
                }
            }
        }
        // フォールバック（到達しないはず）
        self.add_upvalue(0, false, name)
    }
}

/// 組み込み関数かどうかを判定する。
///
/// 名前一覧は単一の BuiltinSpec registry から導出する（AUD-049）。ここへ手書きの
/// 名前列挙を復活させない。`print` は呼び出し元が予約 token として先に直接
/// lowering するため、この判定へは到達しない。
fn is_builtin(name: &str) -> bool {
    crate::builtin_registry::is_public_builtin(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    /// source を compile し、(命令数, 定数の数) を返す。
    fn size(source: &str) -> (usize, usize) {
        let source = source.to_string();
        // 深い入れ子の再帰が test thread の既定 stack に収まらないため、大きい stack で回す。
        std::thread::Builder::new()
            .stack_size(256 * 1024 * 1024)
            .spawn(move || {
                let tokens = Lexer::new(&source).tokenize();
                let program = Parser::new(tokens).parse().expect("parse に失敗");
                let chunk = Compiler::new()
                    .compile(&program)
                    .expect("compile に失敗")
                    .into_inner();
                (chunk.code.len(), chunk.constants.len())
            })
            .expect("spawn")
            .join()
            .expect("compile thread")
    }

    /// k = 1..=max_k の入れ子の大きさを測り、隣り合う k の差が一定（線形）であることを確かめる。
    fn assert_linear(label: &str, max_k: usize, build: impl Fn(usize) -> String) {
        let sizes: Vec<(usize, usize)> = (1..=max_k).map(|k| size(&build(k))).collect();
        let step = (sizes[1].0 - sizes[0].0, sizes[1].1 - sizes[0].1);
        for (i, pair) in sizes.windows(2).enumerate() {
            let diff = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            assert_eq!(
                diff,
                step,
                "{label}: k={} -> {} で差が一定でない",
                i + 1,
                i + 2
            );
        }
    }

    fn wrap(open: &str, inner: &str, close: &str, k: usize) -> String {
        format!("{}{}{}", open.repeat(k), inner, close.repeat(k))
    }

    #[test]
    fn vbc_at_02_nested_abs_is_linear() {
        assert_linear("abs", 200, |k| {
            format!("print({})\n", wrap("abs(", "1", ")", k))
        });
    }

    #[test]
    fn vbc_at_02_mixed_builtins_are_linear() {
        assert_linear("len(to_str(abs))", 60, |k| {
            format!("print({})\n", wrap("len(to_str(abs(", "1", ")))", k))
        });
    }

    #[test]
    fn vbc_at_02_nested_push_is_linear() {
        assert_linear("push", 100, |k| {
            format!(
                "let xs = []\nlet ys = []\n{}\n",
                wrap("push(xs, push(ys, ", "1", "))", k)
            )
        });
        // local の対象でも同じ。
        assert_linear("push local", 100, |k| {
            format!(
                "fn f()\n  let xs = []\n  {}\nend\n",
                wrap("push(xs, ", "1", ")", k)
            )
        });
    }

    #[test]
    fn vbc_at_02_builtin_inside_user_call_arguments_is_linear() {
        assert_linear("user call args", 100, |k| {
            format!(
                "fn id(x)\n  return x\nend\nprint({})\n",
                wrap("id(abs(", "1", "))", k)
            )
        });
    }

    #[test]
    fn vbc_at_02_pop_and_len_forms_are_linear() {
        assert_linear("pop/len in args", 100, |k| {
            format!("let xs = [1]\nprint({})\n", wrap("abs(len(", "xs", "))", k))
        });
    }

    // ---- 異常系: compile が返すエラー（panic せず構造化エラーにする） ----

    fn parse(source: &str) -> Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("parse に失敗")
    }

    /// link されていない import は、panic せずその行の internal エラーになる
    /// （import は link 時に解決する前提。compile へ直接渡すのは host 側の誤用）。
    #[test]
    fn unlinked_import_is_internal_error_not_panic() {
        let program = parse("let a = 1\nimport \"lib.tsg\"\n");
        let error = Compiler::new()
            .compile(&program)
            .expect_err("link 前の import が compile できてしまった");
        assert_eq!(error.kind(), Some(crate::error::ErrorKind::Internal));
        assert_eq!(error.line(), 2);
        assert!(error.message().contains("import"), "{}", error.message());
    }

    /// parser を通らずに組み立てた深すぎる AST も、compile の入口で
    /// AST 深度の上限エラーになる（Rust の stack を使い切らない。threat-model TM-AT-07）。
    #[test]
    fn programmatic_ast_over_depth_limit_is_rejected_before_compiling() {
        let mut expr = Expr::Int(1);
        for _ in 0..crate::limits::MAX_AST_DEPTH + 10 {
            expr = Expr::UnaryOp {
                op: crate::ast::UnaryOpKind::Neg,
                expr: Box::new(expr),
            };
        }
        let program = vec![Stmt::Let {
            name: "x".to_string(),
            value: expr,
            line: 3,
        }];
        for repl in [false, true] {
            let result = if repl {
                Compiler::new().compile_repl_line(&program)
            } else {
                Compiler::new().compile(&program)
            };
            let error = result.expect_err("深すぎる AST が compile できてしまった");
            assert_eq!(
                error.kind(),
                Some(crate::error::ErrorKind::StackOverflow),
                "repl={repl}"
            );
            assert!(
                error.message().contains("ASTのネストが深すぎます"),
                "repl={repl}: {}",
                error.message()
            );
        }
    }

    /// REPL で compile に失敗した入力は、その入力で宣言した local を次の入力へ持ち越さない。
    #[test]
    fn failed_repl_line_rolls_back_compiler_state() {
        let mut compiler = Compiler::new();
        compiler
            .compile_repl_line(&parse("let a = 1\n"))
            .expect("1 行目の compile に失敗");
        let names = |c: &Compiler| c.locals.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&compiler), ["a"]);

        // `let b` の後に link されていない import があり、入力全体が失敗する。
        let error = compiler
            .compile_repl_line(&parse("let b = 2\nimport \"lib.tsg\"\n"))
            .expect_err("link 前の import が compile できてしまった");
        assert_eq!(error.kind(), Some(crate::error::ErrorKind::Internal));
        assert_eq!(names(&compiler), ["a"], "失敗した入力の local が残っている");

        compiler
            .compile_repl_line(&parse("let c = a\n"))
            .expect("失敗の後の入力が compile できない");
        assert_eq!(names(&compiler), ["a", "c"]);
    }

    /// registry に無い builtin 名は、panic せず internal エラーになる（source からは到達しない）。
    #[test]
    fn unknown_builtin_id_is_internal_error() {
        let compiler = Compiler::new();
        let error = compiler
            .resolve_builtin_id("no_such_builtin", 7)
            .expect_err("未登録の builtin が解決できてしまった");
        assert_eq!(error.kind(), Some(crate::error::ErrorKind::Internal));
        assert_eq!(error.line(), 7);
        assert!(compiler.resolve_builtin_id("len", 1).is_ok());
    }

    /// jump でない命令や範囲外の offset を patch しようとすると、panic せず internal エラーになる。
    #[test]
    fn patch_jump_on_bad_offset_is_internal_error() {
        let mut compiler = Compiler::new();
        compiler.chunk.emit(OpCode::Add, 1);
        let not_a_jump = compiler
            .patch_jump(0)
            .expect_err("jump でない命令を patch できてしまった");
        assert_eq!(not_a_jump.kind(), Some(crate::error::ErrorKind::Internal));
        let out_of_range = compiler
            .patch_jump(99)
            .expect_err("範囲外の offset を patch できてしまった");
        assert_eq!(out_of_range.kind(), Some(crate::error::ErrorKind::Internal));
    }

    /// VFH-AT-04: `for` の隠しローカルは名前の解決に引かれない名前を持ち、この 2 つの名前を書かない
    /// `for` の命令列・定数・local の数は隠しローカルの名前に依らない（名前だけを変えた）。
    #[test]
    fn vfh_at_04_for_hidden_locals_are_unnameable_and_shape_is_stable() {
        let compile = |source: &str| {
            let program = parse(source);
            Compiler::new()
                .compile(&program)
                .expect("compile に失敗")
                .into_inner()
        };
        // 命令列・定数・max_locals（main と関数・lambda の prototype を深さ優先で並べた Debug 表記）。
        fn dump(chunk: &crate::chunk::Chunk, out: &mut Vec<String>) {
            out.push(format!(
                "{:?} constants={:?} max_locals={}",
                chunk.code, chunk.constants, chunk.max_locals
            ));
            for proto in &chunk.prototypes {
                dump(&proto.chunk, out);
            }
        }
        let cases = [
            "for x in [1, 2]\n  print(x)\nend\n",
            "for x in \"ab\"\n  if x == \"a\"\n    continue\n  end\n  break\nend\n",
            "for k in {\"a\": 1}\n  for y in [1]\n    print(k)\n  end\nend\n",
            "for x in [1]\n  let g = fn()\n    return x\n  end\n  g()\nend\n",
            "fn f()\n  for x in [1]\n    let g = fn()\n      return x\n    end\n    g()\n  end\nend\nf()\n",
        ];
        // 変更前（隠しローカルの名前が `__collection__` / `__index__` のとき）の命令列に、F-2c の
        // `Charge`（statement・expression・operation・invocation・loop iteration）を足し、
        // vm-parity-for-iter-peak-heap の block の scope の heap 課金（`HeapFrameEnter`・`HeapBinding`・
        // `HeapFrameExit`）を足したもの。
        let golden: [&[&str]; 5] = [
            &[
                "[Charge(Statement), Charge(Expression), LoadConst(0), Charge(Expression), LoadConst(1), ListPush, Charge(Expression), LoadConst(2), ListPush, ToIterList, LoadConst(3), LoadConst(4), GetLocal(1), LenLocal(0), Lt, JumpIfFalse(37), Charge(LoopIteration), Pop, GetLocal(1), IndexLocal(0), HeapFrameEnter(1), HeapBinding(\"x\", 2, None), Charge(Statement), Charge(Expression), Charge(Invocation), Charge(Expression), GetLocal(2), Print(1), LoadConst(5), Pop, HeapFrameExit(1), GetLocal(1), LoadConst(6), Add, SetLocal(1), Pop, Loop(12), PopN(3), Return] constants=[List([]), Int(1), Int(2), Int(0), Null, Null, Int(1)] max_locals=3",
            ],
            &[
                "[Charge(Statement), Charge(Expression), LoadConst(0), ToIterList, LoadConst(1), LoadConst(2), GetLocal(1), LenLocal(0), Lt, JumpIfFalse(43), Charge(LoopIteration), Pop, GetLocal(1), IndexLocal(0), HeapFrameEnter(1), HeapBinding(\"x\", 2, None), Charge(Statement), Charge(Expression), Charge(Expression), GetLocal(2), Charge(Expression), LoadConst(3), Charge(Operation), Eq, JumpIfFalse(31), HeapFrameEnter(0), Charge(Statement), HeapFrameExit(2), Jump(37), HeapFrameExit(1), Jump(33), HeapFrameEnter(0), HeapFrameExit(1), Charge(Statement), HeapFrameExit(1), Jump(43), HeapFrameExit(1), GetLocal(1), LoadConst(4), Add, SetLocal(1), Pop, Loop(6), PopN(3), Return] constants=[Str(\"ab\"), Int(0), Null, Str(\"a\"), Int(1)] max_locals=3",
            ],
            &[
                "[Charge(Statement), Charge(Expression), LoadConst(0), Charge(Expression), LoadConst(1), Charge(Expression), LoadConst(2), DictInsert(true), ToIterList, LoadConst(3), LoadConst(4), GetLocal(1), LenLocal(0), Lt, JumpIfFalse(63), Charge(LoopIteration), Pop, GetLocal(1), IndexLocal(0), HeapFrameEnter(1), HeapBinding(\"k\", 2, None), Charge(Statement), Charge(Expression), LoadConst(5), Charge(Expression), LoadConst(6), ListPush, ToIterList, LoadConst(7), LoadConst(8), GetLocal(4), LenLocal(3), Lt, JumpIfFalse(55), Charge(LoopIteration), Pop, GetLocal(4), IndexLocal(3), HeapFrameEnter(1), HeapBinding(\"y\", 5, None), Charge(Statement), Charge(Expression), Charge(Invocation), Charge(Expression), GetLocal(2), Print(1), LoadConst(9), Pop, HeapFrameExit(1), GetLocal(4), LoadConst(10), Add, SetLocal(4), Pop, Loop(30), PopN(3), HeapFrameExit(1), GetLocal(1), LoadConst(11), Add, SetLocal(1), Pop, Loop(11), PopN(3), Return] constants=[Dict({}), Str(\"a\"), Int(1), Int(0), Null, List([]), Int(1), Int(0), Null, Null, Int(1), Int(1)] max_locals=6",
            ],
            &[
                "[Charge(Statement), Charge(Expression), LoadConst(0), Charge(Expression), LoadConst(1), ListPush, ToIterList, LoadConst(2), LoadConst(3), GetLocal(1), LenLocal(0), Lt, JumpIfFalse(40), Charge(LoopIteration), Pop, GetLocal(1), IndexLocal(0), HeapFrameEnter(1), HeapBinding(\"x\", 2, None), Charge(Statement), Charge(Expression), MakeClosure(0), Charge(Operation), HeapBinding(\"g\", 3, None), Charge(Statement), Charge(Expression), Charge(Invocation), PrepareCall, GetLocal(3), ValidateCall(0), Call(0), Pop, HeapFrameExit(1), PopN(1), GetLocal(1), LoadConst(4), Add, SetLocal(1), Pop, Loop(9), PopN(3), Return] constants=[List([]), Int(1), Int(0), Null, Int(1)] max_locals=4",
                "[Charge(Statement), Charge(Expression), GetUpvalue(0), ReturnValue, LoadConst(0), ReturnValue] constants=[Null] max_locals=1",
            ],
            &[
                "[Charge(Statement), MakeClosure(0), RegisterGlobal(\"f\", 0), Charge(Statement), Charge(Expression), Charge(Invocation), PrepareCall, GetLocal(0), ValidateCall(0), Call(0), Pop, Return] constants=[] max_locals=1",
                "[Charge(Statement), Charge(Expression), LoadConst(0), Charge(Expression), LoadConst(1), ListPush, ToIterList, LoadConst(2), LoadConst(3), GetLocal(2), LenLocal(1), Lt, JumpIfFalse(40), Charge(LoopIteration), Pop, GetLocal(2), IndexLocal(1), HeapFrameEnter(1), HeapBinding(\"x\", 3, None), Charge(Statement), Charge(Expression), MakeClosure(0), Charge(Operation), HeapBinding(\"g\", 4, None), Charge(Statement), Charge(Expression), Charge(Invocation), PrepareCall, GetLocal(4), ValidateCall(0), Call(0), Pop, HeapFrameExit(1), PopN(1), GetLocal(2), LoadConst(4), Add, SetLocal(2), Pop, Loop(9), PopN(3), LoadConst(5), ReturnValue] constants=[List([]), Int(1), Int(0), Null, Int(1), Null] max_locals=5",
                "[Charge(Statement), Charge(Expression), GetUpvalue(0), ReturnValue, LoadConst(0), ReturnValue] constants=[Null] max_locals=1",
            ],
        ];
        for (source, expected) in cases.iter().zip(golden) {
            let chunk = compile(source);
            let mut actual = Vec::new();
            dump(&chunk, &mut actual);
            assert_eq!(actual, expected, "{source}");
        }
        // 隠しローカルの名前は識別子として書けない（resolve_local が script の名前と一致させない）。
        for name in [HIDDEN_FOR_COLLECTION, HIDDEN_FOR_INDEX] {
            assert!(
                !name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()),
                "{name} が識別子として書ける"
            );
        }
    }

    /// F2b-AT-02（F-2c で課金点を移した）: `PrepareCall` の直前に同じ line の `Charge(Invocation)` が出る。
    /// loop iteration の `Charge` は body の直前にだけ出て、back-edge の `Loop` の直前には出ない。
    #[test]
    fn f2c_charge_points_for_loops_and_calls() {
        use crate::budget::ChargeKind;
        let source = "fn f(x)\n  return x\nend\nlet i = 0\nwhile i < 3\n  i = i + 1\n  if i == 2\n    continue\n  end\n  f(i)\nend\nfor y in [1, 2]\n  f(y)\nend\n";
        let tokens = Lexer::new(source).tokenize();
        let program = Parser::new(tokens).parse().expect("parse に失敗");
        let chunk = Compiler::new()
            .compile(&program)
            .expect("compile に失敗")
            .into_inner();
        fn check(chunk: &Chunk, iterations: &mut usize, calls: &mut usize) {
            for (i, op) in chunk.code.iter().enumerate() {
                match op {
                    // invocation は `PrepareCall` の直前（callee と引数の評価より前）。
                    OpCode::PrepareCall => {
                        *calls += 1;
                        assert_eq!(chunk.code[i - 1], OpCode::Charge(ChargeKind::Invocation));
                        assert_eq!(chunk.lines[i - 1], chunk.lines[i]);
                    }
                    // loop iteration は body の直前（condition / 次の要素の判定の後）だけに出る。
                    OpCode::Charge(ChargeKind::LoopIteration) => {
                        *iterations += 1;
                        assert!(matches!(chunk.code[i - 1], OpCode::JumpIfFalse(_)));
                    }
                    // back-edge の `Loop` の直前には loop iteration を置かない（F-2c Q3 = A 規則 5）。
                    OpCode::Loop(_) => {
                        assert_ne!(chunk.code[i - 1], OpCode::Charge(ChargeKind::LoopIteration));
                    }
                    _ => {}
                }
            }
            for proto in &chunk.prototypes {
                check(&proto.chunk, iterations, calls);
            }
        }
        let (mut iterations, mut calls) = (0, 0);
        check(&chunk, &mut iterations, &mut calls);
        // while と for の body の先頭 1 か所ずつ、呼び出し 2 か所。
        assert_eq!(iterations, 2);
        assert_eq!(calls, 2);
    }
}

#[cfg(test)]
mod same_name_params_tests {
    //! BSH-AT-07（vm-parity-binding-slot-heap）の (1): compiler が関数の本体の `Chunk` に作る同じ名前の
    //! 対の列（`same_name_params`。置き場所は issue #628 の Q1=A）が、重複の無い関数では空、
    //! self-binding と同じ名前の引数・重複した引数の名前では「(引数の slot, 同じ名前の直前の slot)」になる。
    //! トップレベルの chunk の列はどの場合も空。

    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    /// source を compile し、トップレベルの prototype の (名前, 本体の chunk の対の列) を並べて返す。
    /// トップレベルの chunk の列が空であることもここで確かめる。
    fn pairs(source: &str) -> Vec<(String, Vec<(usize, usize)>)> {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("parse に失敗");
        let chunk = Compiler::new()
            .compile(&program)
            .expect("compile に失敗")
            .into_inner();
        assert!(chunk.same_name_params.is_empty());
        chunk
            .prototypes
            .iter()
            .map(|proto| (proto.name.clone(), proto.chunk.same_name_params.clone()))
            .collect()
    }

    #[test]
    fn bsh_at_07_same_name_params_from_compiler() {
        let none: Vec<(usize, usize)> = Vec::new();
        // 重複の無い関数（名前付き・lambda）では空。
        assert_eq!(
            pairs("fn g(a, b)\n  return a\nend\n"),
            vec![("g".to_string(), none.clone())]
        );
        assert_eq!(
            pairs("let h = fn(a, b)\n  return a\nend\n"),
            vec![("<lambda>".to_string(), none.clone())]
        );
        assert_eq!(
            pairs("fn g()\n  return 1\nend\n"),
            vec![("g".to_string(), none.clone())]
        );
        // self-binding と同じ名前の引数: 引数 slot 1 の前は self-binding の slot 0。
        assert_eq!(
            pairs("fn g(g)\n  return g\nend\n"),
            vec![("g".to_string(), vec![(1, 0)])]
        );
        // 3 回以上の重複: 前の slot は同じ名前の直前の slot。
        assert_eq!(
            pairs("fn g(a, b, a, a)\n  return a\nend\n"),
            vec![("g".to_string(), vec![(3, 1), (4, 3)])]
        );
        // self-binding と同じ名前の引数の重複と、ほかの名前の重複が混ざる。
        assert_eq!(
            pairs("fn g(g, b, g, b)\n  return g\nend\n"),
            vec![("g".to_string(), vec![(1, 0), (3, 1), (4, 2)])]
        );
        // lambda は self-binding を作らないので、名前と同じ `<lambda>` を数えない。
        assert_eq!(
            pairs("let h = fn(a, a, a)\n  return a\nend\n"),
            vec![("<lambda>".to_string(), vec![(2, 1), (3, 2)])]
        );
    }
}

#[cfg(test)]
mod capture_names_tests {
    //! BJH-AT-05（vm-parity-binding-journal-heap）: compiler が関数の本体の `Chunk` に作る定義の時点の捕捉の名前の
    //! 列（`capture_names`。判断役が選択（PR #631）Q1=A・Q3=A、issue #633 の Q1=A）が、名前表で引いた名前の集合
    //! として `ast::referenced_names` と同じで、名前の番号の昇順に重複なく並び、外側の local の印は定義の点で
    //! 外側の関数（トップレベルの block を含む）の local に解決できる名前にだけ立ち、入れ子の関数の要素の親の
    //! 添字は親の列の同じ名前の番号の要素を指し、トップレベルで定義した関数では添字を持たない。

    use super::*;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn compile(source: &str) -> (Chunk, crate::ast::Program) {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("parse に失敗");
        let chunk = Compiler::new()
            .compile(&program)
            .expect("compile に失敗")
            .into_inner();
        (chunk, program)
    }

    /// 列を (名前, 外側の local の印, 親の添字) にして返し、名前の番号の昇順で重複が無いことを確かめる。
    fn entries(chunk: &Chunk) -> Vec<(String, bool, Option<usize>)> {
        let ids: Vec<u32> = chunk.capture_names.iter().map(|e| e.name).collect();
        assert!(
            ids.windows(2).all(|w| w[0] < w[1]),
            "昇順で重複なし: {ids:?}"
        );
        (0..chunk.capture_names.len())
            .map(|i| {
                let e = chunk.capture_names[i];
                (
                    chunk.capture_name(i).expect("名前表").to_string(),
                    e.outer_local,
                    e.parent.map(|p| p as usize),
                )
            })
            .collect()
    }

    fn names(chunk: &Chunk) -> std::collections::BTreeSet<String> {
        entries(chunk).into_iter().map(|(n, _, _)| n).collect()
    }

    fn entry(
        name: &str,
        outer_local: bool,
        parent: Option<usize>,
    ) -> (String, bool, Option<usize>) {
        (name.to_string(), outer_local, parent)
    }

    fn by_name(mut list: Vec<(String, bool, Option<usize>)>) -> Vec<(String, bool, Option<usize>)> {
        list.sort();
        list
    }

    #[test]
    fn bjh_at_05_capture_names_from_compiler() {
        // トップレベルで定義した関数: 定義の前に宣言した `x` だけが外側の local、後の `y` と自分の名前（定義の
        // 時点ではまだ無い）と自分の引数・本体の中の名前は印なし。親の添字は無い。トップレベルの chunk の列は空。
        let (chunk, program) =
            compile("let x = 1\nfn f(p)\n  let q = p\n  return q + x + y + f(0)\nend\nlet y = 2\n");
        assert!(chunk.capture_names.is_empty());
        let f = &chunk.prototypes[0].chunk;
        let crate::ast::Stmt::FnDef { body, .. } = &program[1] else {
            panic!("fn の定義");
        };
        let expected: std::collections::BTreeSet<String> =
            crate::ast::referenced_names(body).into_iter().collect();
        assert_eq!(names(f), expected);
        assert_eq!(
            by_name(entries(f)),
            vec![
                entry("f", false, None),
                entry("p", false, None),
                entry("q", false, None),
                entry("x", true, None),
                entry("y", false, None),
            ]
        );
        // 再定義: 前の `g` が外側の local にある。
        let (chunk, _) = compile("fn g()\n  return g\nend\nfn g()\n  return g\nend\n");
        assert_eq!(
            entries(&chunk.prototypes[0].chunk),
            vec![entry("g", false, None)]
        );
        assert_eq!(
            entries(&chunk.prototypes[1].chunk),
            vec![entry("g", true, None)]
        );
        // 入れ子: 子の要素は外側の関数の self-binding・引数・本体の直下・block の中の `let` に印が立ち（block を
        // 閉じた後の名前と、子の定義の後に宣言する名前は立たない）、親の列の同じ名前の番号の要素を指す添字を
        // 持つ。外側の列は `ast::referenced_names` と同じ集合（入れ子の本体の名前を含む）。
        let (chunk, program) = compile(
            "let k = 1\nfn outer(a)\n  let b = a\n  if true\n    let c = b\n  end\n  let g = fn(z)\n    return a + b + c + k + z + outer + later\n  end\n  let later = 1\n  return g\nend\n",
        );
        let outer = &chunk.prototypes[0].chunk;
        let crate::ast::Stmt::FnDef { body, .. } = &program[1] else {
            panic!("fn の定義");
        };
        let expected: std::collections::BTreeSet<String> =
            crate::ast::referenced_names(body).into_iter().collect();
        assert_eq!(names(outer), expected);
        let outer_entries = entries(outer);
        let outer_names: Vec<&str> = outer_entries.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            by_name(outer_entries.clone())
                .iter()
                .map(|(n, _, _)| n.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "g", "k", "later", "outer", "z"]
        );
        assert!(outer_entries.iter().all(|(_, _, parent)| parent.is_none()));
        assert!(outer_entries.iter().any(|(n, local, _)| n == "k" && *local));
        let lambda = &outer.prototypes[0].chunk;
        let index_in_outer = |name: &str| outer_names.iter().position(|n| *n == name);
        let expected: Vec<(String, bool, Option<usize>)> =
            ["a", "b", "c", "k", "later", "outer", "z"]
                .iter()
                .map(|name| {
                    let outer_local = matches!(*name, "a" | "b" | "outer");
                    entry(name, outer_local, index_in_outer(name))
                })
                .collect();
        assert_eq!(by_name(entries(lambda)), expected);
        // 親の添字は親の列の同じ名前の番号の要素を指し、列の順に増える。
        let parents: Vec<usize> = lambda
            .capture_names
            .iter()
            .map(|e| e.parent.expect("親の添字") as usize)
            .collect();
        assert!(parents.windows(2).all(|w| w[0] < w[1]));
        for e in &lambda.capture_names {
            assert_eq!(outer.capture_names[e.parent.unwrap() as usize].name, e.name);
        }
        // 3 段の入れ子: 各段の列は `ast::referenced_names` と同じ集合で、外側ほど内側の名前を含む。
        let (chunk, program) = compile(
            "fn f0(a)\n  fn f1(b)\n    fn f2(c)\n      return a + b + c + d\n    end\n    return f2\n  end\n  return f1\nend\n",
        );
        let f0 = &chunk.prototypes[0].chunk;
        let f1 = &f0.prototypes[0].chunk;
        let f2 = &f1.prototypes[0].chunk;
        let crate::ast::Stmt::FnDef { body, .. } = &program[0] else {
            panic!("fn の定義");
        };
        let expected: std::collections::BTreeSet<String> =
            crate::ast::referenced_names(body).into_iter().collect();
        assert_eq!(names(f0), expected);
        assert!(names(f2).is_subset(&names(f1)) && names(f1).is_subset(&names(f0)));
        for (parent, child) in [(f0, f1), (f1, f2)] {
            for e in &child.capture_names {
                assert_eq!(
                    parent.capture_names[e.parent.unwrap() as usize].name,
                    e.name
                );
            }
        }
        // 本体が名前を参照しない関数の列は空で、名前表を持たない。
        let (chunk, _) = compile("fn e()\n  return 1\nend\n");
        assert!(chunk.prototypes[0].chunk.capture_names.is_empty());
        assert!(chunk.prototypes[0].chunk.capture_name_table.is_none());
    }
}
