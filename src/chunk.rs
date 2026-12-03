//! バイトコードのチャンク（命令列 + 定数テーブル）

use crate::opcode::{CaptureDesc, OpCode};
use crate::value::Value;
use std::rc::Rc;

/// 関数プロトタイプ（REV-005）。
///
/// `MakeClosure(proto_index)` が参照する、closure 生成の元になる不変情報。
/// capture を隣接 opcode 列ではなく明示記述子で保持する。`chunk` は関数本体の
/// バイトコードで、REV-006 の verifier がプロトタイプ木を再帰的に検査する。
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionPrototype {
    /// 関数名（無名関数は `<lambda>`）。
    pub name: String,
    /// 引数の数。
    pub arity: usize,
    /// 引数名（診断・表示用）。
    pub params: Vec<String>,
    /// 関数本体のバイトコード。
    pub chunk: Rc<Chunk>,
    /// capture する変数セルの明示記述子（隣接 opcode からの逆算を廃止）。
    pub captures: Vec<CaptureDesc>,
}

/// 名前付きの関数（`<lambda>` でないもの）の self-binding と引数の名前から、
/// [`Chunk::same_name_params`] を作る（vm-parity-binding-slot-heap）。compile 時に 1 回だけ走る。
pub(crate) fn same_name_param_pairs(name: &str, params: &[String]) -> Vec<(usize, usize)> {
    let mut last: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    if name != "<lambda>" {
        last.insert(name, 0);
    }
    let mut pairs = Vec::new();
    for (index, param) in params.iter().enumerate() {
        let slot = index + 1;
        if let Some(previous) = last.insert(param.as_str(), slot) {
            pairs.push((slot, previous));
        }
    }
    pairs
}

/// builder（`Chunk` の可変組み立て API）が返すエラー（REV-004）。
///
/// `patch_jump` の不正 offset / 非 jump opcode を panic ではなく `Result` で表す。
/// script からは到達せず、呼び出し元 compiler が内部エラーとして扱う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkBuildError {
    /// 指定 offset が命令列の範囲外だった。
    BadOffset,
    /// 指定 offset の命令が jump 系 opcode ではなかった。
    NotAJump,
}

/// コンパイル結果を保持する構造体
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    /// この Chunk に対応する関数名（トップレベルなら "<main>"）
    pub name: String,

    /// 命令列
    pub code: Vec<OpCode>,

    /// 定数テーブル（リテラル値を格納）
    pub constants: Vec<Value>,

    /// 各命令に対応するソース行番号（デバッグ・エラー表示用）
    pub lines: Vec<usize>,

    /// 関数プロトタイプ表（REV-005）。`MakeClosure(proto_index)` が参照する。
    pub prototypes: Vec<FunctionPrototype>,

    /// この chunk がコンパイル時に宣言した local slot 数の上限（REV-006 の V3 検証用）。
    ///
    /// compiler の local テーブルが到達した最大長。local slot を operand に持つ命令の
    /// slot はすべてこの値未満でなければならない。
    pub max_locals: usize,

    /// slice fuel の yield 可能点の side table（audit-vm-slice-fuel-a、determinism-and-audit の
    /// 同名の小節）。ip の昇順で、同じ ip の要素は tree が周を通る順に並ぶ。VM はその ip の命令を
    /// 実行する前に、列の順に 1 つずつ判定する。opcode の列は変えない。chunk の heap の課金
    /// （`heap_size::bytecode_chunk`）に要素の数と飛び元の数を含める（issue #565 の B）。
    pub(crate) yield_points: Vec<YieldPoint>,

    /// `join`・`contains`・`sort` の `CallBuiltin` のうち、tree が式 frame で進める呼び出し（compile 時の
    /// 式 frame の判定が真）の ip の昇順の列（audit-vm-slice-fuel-b2a）。VM は slice fuel・強制 yield
    /// フックのある実行で、この ip の呼び出しの chunk 境界を yield 可能点にする。opcode の列は変えない。
    /// 要素はどれも 1 つの `CallBuiltin` 命令に対応し、命令の数（`code`）で有界なので、chunk の heap の
    /// 課金には含めない（heap の課金を変えない。b2a の小節の「変えないもの」）。
    ///
    /// 要素は経路の条件の番号（[`Self::route_conds`]）を高々 1 つ持つ（audit-vm-slice-fuel-b2b）。
    pub(crate) bulk_yield_calls: Vec<BulkYieldCall>,

    /// 経路の条件の表（audit-vm-slice-fuel-b2b、determinism-and-audit の同名の小節。判断役が Q1=B を選んだ
    /// （PR #606））。静的な束縛を持たない builtin 名の呼び出しで builtin 経路と user 経路の式 frame の判定が
    /// 違うとき、一方の経路でしか効かない yield 可能点と印は、ここの要素の番号を持つ。要素は固定長で、
    /// 経路を分ける `JumpIfGlobalDefined` 1 つにつき経路ごとに高々 1 個（表の要素の数 ≤ 2 ×
    /// `JumpIfGlobalDefined` の数）。その命令は opcode として課金されるので、表は chunk の heap の課金に
    /// 含めない（§5.1 の式と `HEAP_ACCOUNTING_REVISION` は変えない）。
    pub(crate) route_conds: Vec<RouteCond>,

    /// 関数の本体の chunk で、同じ名前の前の binding を持つ引数の「(その引数の slot, 前の slot)」の対の列
    /// （vm-parity-binding-slot-heap。置き場所は判断役が選択（issue #628）Q1=A、上限と課金は（PR #620）Q2=A）。
    /// slot は呼び出しの frame の中の位置で、名前付きの関数の self-binding が 0、引数が 1 から。前の slot は
    /// 同じ名前の直前の binding（self-binding と同じ名前の引数なら 0、重複した引数の名前なら直前の同じ名前の
    /// 引数）。引数の slot の昇順に並び、重複が無い関数と、関数の本体でない chunk（トップレベル）では空。
    /// compiler が prototype を作るときに決め、VM の呼び出しの入口（`Call` と callback の入口）は
    /// `Value::VmFn` が持つ本体の chunk のこの列だけを見て、実行時に名前の文字列を比べずに前の binding の
    /// §5.1 の 32 を戻す。要素は固定長の slot の対で、対の数は引数の数以下、1 関数に 1 つで入れ子や呼び出しで
    /// 増えず、今も課金していない prototype の `params` より小さいので、chunk の heap の課金には含めない
    /// （§5.1 の表・`HEAP_ACCOUNTING_REVISION` は変えない）。verifier は prototype ごとに `arity` で検査する。
    pub(crate) same_name_params: Vec<(usize, usize)>,

    /// 関数の本体の chunk で、tree が関数の値を作るときに定義の時点の捕捉の候補にする名前
    /// （`ast::referenced_names(body)`）の列（vm-parity-binding-journal-heap。置き場所は判断役が選択（PR #631）
    /// Q1=A・Q3=A、要素の形と課金は needs-design issue #633 の Q1=A）。要素は名前表
    /// （[`Self::capture_name_table`]）の名前の番号の昇順で重複が無く、関数の本体でない chunk（トップレベル）
    /// では空。要素ごとに、compiler がその定義の点で外側の関数（トップレベルの block を含む）の local に
    /// 解決できるかの印と、外側の関数の本体の chunk の同じ列の中の同じ名前の添字（外側がトップレベルなら
    /// 無し）を持つ固定長の値で、文字列を持たない。VM の `MakeClosure` は、journal を張っている間だけ、
    /// 要素ごとにこの印・今の call frame の集合（親の添字の二分探索）・`globals` の登録を順に見て closure
    /// ごとの捕捉の集合（[`crate::value::VmFnHeader`]）を作り、呼び出しの入口はその集合の名前の rollback
    /// journal entry を課金する。要素の数は「名前の数 × 入れ子の深さ」になりうるので、1 要素 16 byte で
    /// chunk の heap の課金（§5.1 の bytecode chunk の行）に入れ、上限つきの compile では side table と同じ
    /// 単位で数えて止める。verifier は (V13) で名前の番号・昇順・親の添字を検査する。
    pub(crate) capture_names: Vec<CaptureName>,

    /// [`Self::capture_names`] の名前の番号が指す名前表（vm-parity-binding-journal-heap、issue #633 の Q1=A）。
    /// 1 回の compile（子の compiler と共有）に 1 つで、列を持つ chunk だけが `Rc` で共有して持つ。名前表は
    /// heap の課金に含めない（判断役が選択（PR #634）Q2=A。文字列は 1 回の compile の source に現れる名前
    /// ごとに 1 つで合計は source の byte 長以下、寿命はその compile の chunk が 1 つでも残っている間）。
    pub(crate) capture_name_table: Option<Rc<CaptureNameTable>>,
}

/// [`Chunk::capture_names`] の要素（vm-parity-binding-journal-heap、issue #633 の Q1=A）。固定長。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureName {
    /// 名前表（[`Chunk::capture_name_table`]）の中の名前の番号。
    pub(crate) name: u32,
    /// 定義の点で、compiler が外側の関数（トップレベルの block を含む）の local に解決できる名前か。
    pub(crate) outer_local: bool,
    /// 外側の関数の本体の chunk の [`Chunk::capture_names`] の中の同じ名前の添字（外側がトップレベルなら
    /// `None`）。
    pub(crate) parent: Option<u32>,
}

/// 1 回の compile の名前表（vm-parity-binding-journal-heap、issue #633 の Q1=A）。compile の間は compiler が
/// 名前を積み、compile が終わるときに 1 回だけ確定する（確定の前に chunk が実行されることは無い）。
#[derive(Debug, Default, PartialEq)]
pub(crate) struct CaptureNameTable {
    names: std::cell::OnceCell<Box<[String]>>,
}

impl CaptureNameTable {
    /// 名前の列で確定する。2 回目以降は何もしない。
    pub(crate) fn freeze(&self, names: Vec<String>) {
        let _ = self.names.set(names.into_boxed_slice());
    }

    /// 確定した表の長さ（確定の前は 0）。
    pub(crate) fn len(&self) -> usize {
        self.names.get().map_or(0, |names| names.len())
    }

    /// 番号の名前（確定の前と範囲の外は `None`）。
    pub(crate) fn get(&self, id: u32) -> Option<&str> {
        self.names
            .get()
            .and_then(|names| names.get(id as usize))
            .map(String::as_str)
    }
}

impl Chunk {
    /// 定義の時点の捕捉の名前の列の `index` 番目の名前（名前表で引く。範囲の外は `None`）。
    pub(crate) fn capture_name(&self, index: usize) -> Option<&str> {
        let entry = self.capture_names.get(index)?;
        self.capture_name_table.as_deref()?.get(entry.name)
    }
}

/// 経路の条件の表の要素（audit-vm-slice-fuel-b2b）。固定長で、builtin 名は `jump_ip` の
/// `JumpIfGlobalDefined` の命令から読む（表に文字列を持たない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RouteCond {
    /// 経路を分ける `JumpIfGlobalDefined` の ip。
    pub(crate) jump_ip: usize,
    /// 真なら user 経路（その名前の大域の束縛があるとき）、偽なら builtin 経路（無いとき）に効く。
    pub(crate) user: bool,
    /// 外側の条件の番号（入れ子の積。無ければ `None`）。
    pub(crate) outer: Option<u32>,
}

/// `bulk_yield_calls` の要素（audit-vm-slice-fuel-b2b）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BulkYieldCall {
    /// `CallBuiltin` の ip。
    pub(crate) ip: usize,
    /// 経路の条件の番号（無ければ条件なしで効く）。
    pub(crate) cond: Option<u32>,
}

/// slice fuel の yield 可能点の種類（audit-vm-slice-fuel-a）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum YieldPointKind {
    /// 文の境界（`Charge(Statement)` の前）。
    Statement,
    /// 反復の境界（back-edge の `Loop` の前）。
    BackEdge,
    /// block の末尾（if・else・try・catch・ループの本体と、root・関数本体の末尾）。
    BlockEnd,
    /// 式 frame の入口（その式の `Charge(Expression)` の前）。
    ExprEntry,
    /// 式 frame の operand の境界（operand の命令列の末尾の次）。
    Operand,
}

/// side table の要素 1 つ（audit-vm-slice-fuel-a）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct YieldPoint {
    /// 判定する命令の位置。
    pub(crate) ip: usize,
    /// 判定点の種類。
    pub(crate) kind: YieldPointKind,
    /// 効く到着（`BlockEnd` の数える到着。ほかの種類は到着を問わない）。
    pub(crate) arrival: YieldArrival,
    /// 経路の条件の番号（[`Chunk::route_conds`]。無ければ条件なしで効く。audit-vm-slice-fuel-b2b）。
    pub(crate) cond: Option<u32>,
}

/// yield 可能点に効く到着（audit-vm-slice-fuel-a の「数える到着」）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum YieldArrival {
    /// 到着を問わない（文/反復境界、root・関数本体の末尾）。
    Any,
    /// 前の命令から順に進んで来たとき（fallthrough）に効くかと、効く飛び元の ip の列。
    Counted {
        fallthrough: bool,
        sources: Vec<usize>,
        /// 例外の配送（try handler への切り替え）による到着でも効くか（catch の本体の末尾）。
        exception: bool,
    },
}

/// VM が frame の ip の命令を実行する前の、直前の到着（audit-vm-slice-fuel-a）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrival {
    /// 前の命令から順に進んで来た（callee から戻った後も含む）。
    Fallthrough,
    /// 飛ぶ命令（ip）で飛んで来た。
    Jump(usize),
    /// 例外の配送（try handler への切り替え）で来た。
    Exception,
}

impl YieldPoint {
    /// heap の課金と compile の途中の上限で数える単位の数（要素 1 つと飛び元の数）。
    pub(crate) fn units(&self) -> u64 {
        1 + match &self.arrival {
            YieldArrival::Any => 0,
            YieldArrival::Counted { sources, .. } => sources.len() as u64,
        }
    }

    /// この到着で効くか。
    pub(crate) fn effective(&self, arrival: Arrival) -> bool {
        match &self.arrival {
            YieldArrival::Any => true,
            YieldArrival::Counted {
                fallthrough,
                sources,
                exception,
            } => match arrival {
                Arrival::Fallthrough => *fallthrough,
                Arrival::Jump(from) => sources.contains(&from),
                Arrival::Exception => *exception,
            },
        }
    }
}

impl Chunk {
    /// 次に出す命令の位置の yield 可能点を作る（積まない）。
    pub(crate) fn yield_point_here(
        &self,
        kind: YieldPointKind,
        arrival: YieldArrival,
    ) -> YieldPoint {
        YieldPoint {
            ip: self.code.len(),
            kind,
            arrival,
            cond: None,
        }
    }

    /// `ip` の yield 可能点の列（ip の昇順に並んでいるので二分探索で引く）。
    pub(crate) fn yield_points_at(&self, ip: usize) -> &[YieldPoint] {
        let start = self.yield_points.partition_point(|point| point.ip < ip);
        let end = start + self.yield_points[start..].partition_point(|point| point.ip == ip);
        &self.yield_points[start..end]
    }

    /// 範囲（`start` から今の位置の前まで）の末尾の、数える到着つきの yield 可能点を作る（積まない。
    /// audit-vm-slice-fuel-a の「数える到着」）。飛び元は、飛び先が今の位置で、範囲の中にある飛ぶ命令
    /// すべてである（入れ子の if の `JumpIfFalse`・else を飛ぶ `Jump`、範囲の中で始まるループの脱出と
    /// `break`、短絡の `JumpIfFalseKeep`・`JumpIfTrueKeep` を含む）。範囲を外側から囲むループの
    /// `break`・`continue` の `Jump` はこの時点ではまだ patch されていない（飛び先が今の位置ではない）ので
    /// 入らない。
    pub(crate) fn counted_point_here(
        &self,
        kind: YieldPointKind,
        start: usize,
        fallthrough: bool,
        exception: bool,
    ) -> YieldPoint {
        let end = self.code.len();
        let sources = (start..end)
            .filter(|&ip| self.code.get(ip).and_then(jump_target) == Some(end))
            .collect();
        self.yield_point_here(
            kind,
            YieldArrival::Counted {
                fallthrough,
                sources,
                exception,
            },
        )
    }

    /// `ip` の `CallBuiltin` が chunk 境界を yield 可能点にする bulk builtin の呼び出しか
    /// （audit-vm-slice-fuel-b2a）。
    ///
    /// 印が経路の条件を持つなら、`global_defined`（名前の大域の束縛の有無）で条件を評価し、成り立つ
    /// ときだけ真（audit-vm-slice-fuel-b2b）。
    pub(crate) fn is_bulk_yield_call(
        &self,
        ip: usize,
        global_defined: impl Fn(&str) -> bool,
    ) -> bool {
        match self
            .bulk_yield_calls
            .binary_search_by_key(&ip, |call| call.ip)
        {
            Ok(index) => self.route_cond_holds(self.bulk_yield_calls[index].cond, global_defined),
            Err(_) => false,
        }
    }

    /// 経路の条件 `cond` が成り立つか（audit-vm-slice-fuel-b2b）。外側の条件へたどり、すべての条件の
    /// 名前ごとに `global_defined`（`JumpIfGlobalDefined` と同じ大域の束縛の有無）を引いて、どれも
    /// 効く経路と合うときだけ真。条件が無ければ真。表や命令が壊れていれば偽（compiler が作る chunk では
    /// 起きない）。
    pub(crate) fn route_cond_holds(
        &self,
        mut cond: Option<u32>,
        global_defined: impl Fn(&str) -> bool,
    ) -> bool {
        // 外側の番号は必ず内側より小さい（外側を先に積む）ので、たどる回数は表の長さで有界。
        while let Some(index) = cond {
            let Some(entry) = self.route_conds.get(index as usize) else {
                return false;
            };
            let Some(OpCode::JumpIfGlobalDefined(name, _)) = self.code.get(entry.jump_ip) else {
                return false;
            };
            if global_defined(name) != entry.user {
                return false;
            }
            match entry.outer {
                Some(outer) if outer < index => cond = Some(outer),
                Some(_) => return false,
                None => cond = None,
            }
        }
        true
    }

    /// heap の課金に含める飛び元の数（`BlockEnd` の数える到着の飛び元の合計）。
    pub(crate) fn yield_jump_source_count(&self) -> usize {
        self.yield_points
            .iter()
            .map(|point| match &point.arrival {
                YieldArrival::Any => 0,
                YieldArrival::Counted { sources, .. } => sources.len(),
            })
            .sum()
    }
}

/// 飛ぶ命令の飛び先（飛ばない命令は `None`）。
fn jump_target(op: &OpCode) -> Option<usize> {
    match op {
        OpCode::Jump(target)
        | OpCode::JumpIfFalse(target)
        | OpCode::JumpIfFalseKeep(target)
        | OpCode::JumpIfTrueKeep(target)
        | OpCode::JumpIfGlobalDefined(_, target)
        | OpCode::JumpIfBuiltinMark(_, target)
        | OpCode::Loop(target) => Some(*target),
        _ => None,
    }
}

impl Chunk {
    pub fn new() -> Self {
        Chunk {
            name: "<main>".to_string(),
            code: Vec::new(),
            constants: Vec::new(),
            lines: Vec::new(),
            prototypes: Vec::new(),
            max_locals: 0,
            yield_points: Vec::new(),
            bulk_yield_calls: Vec::new(),
            route_conds: Vec::new(),
            same_name_params: Vec::new(),
            capture_names: Vec::new(),
            capture_name_table: None,
        }
    }

    /// 関数プロトタイプを追加し、その index を返す（REV-005）。
    pub fn add_prototype(&mut self, prototype: FunctionPrototype) -> usize {
        self.prototypes.push(prototype);
        self.prototypes.len() - 1
    }

    /// 命令を追加する
    pub fn emit(&mut self, op: OpCode, line: usize) {
        self.code.push(op);
        self.lines.push(line);
    }

    /// 定数テーブルに値を追加し、そのインデックスを返す
    pub fn add_constant(&mut self, value: Value) -> usize {
        self.constants.push(value);
        self.constants.len() - 1
    }

    /// 定数を追加して LoadConst 命令を発行する便利メソッド
    pub fn emit_constant(&mut self, value: Value, line: usize) {
        let idx = self.add_constant(value);
        self.emit(OpCode::LoadConst(idx), line);
    }

    /// 現在の命令列の長さ（次の命令のインデックス）を返す
    pub fn len(&self) -> usize {
        self.code.len()
    }

    /// ジャンプ命令を仮の値（0）で発行し、その命令のインデックスを返す（後でパッチする）
    pub fn emit_jump(&mut self, op: OpCode, line: usize) -> usize {
        let offset = self.code.len();
        self.emit(op, line);
        offset
    }

    /// 仮で発行したジャンプ命令の飛び先を現在位置にパッチする（REV-004）。
    ///
    /// 範囲外 offset は [`ChunkBuildError::BadOffset`]、jump 系でない opcode は
    /// [`ChunkBuildError::NotAJump`] を返す。panic はしない。エラー時は `code` を
    /// 書き換えないため、部分破損を残さない。
    pub fn patch_jump(&mut self, offset: usize) -> Result<(), ChunkBuildError> {
        let target = self.code.len();
        let op = self
            .code
            .get_mut(offset)
            .ok_or(ChunkBuildError::BadOffset)?;
        match op {
            OpCode::Jump(addr)
            | OpCode::JumpIfFalse(addr)
            | OpCode::JumpIfFalseKeep(addr)
            | OpCode::JumpIfTrueKeep(addr)
            | OpCode::JumpIfGlobalDefined(_, addr)
            | OpCode::JumpIfBuiltinMark(_, addr) => {
                *addr = target;
                Ok(())
            }
            _ => Err(ChunkBuildError::NotAJump),
        }
    }
}
