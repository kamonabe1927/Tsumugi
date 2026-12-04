//! バイトコード命令セット

/// 破壊的更新の対象となる binding。
///
/// `push` / `pop` の書き戻しと、インデックス代入の in-place 更新で共有する。
/// local / upvalue はコンパイル時に解決し、それ以外は実行時 global として扱う。
#[derive(Debug, Clone, PartialEq)]
pub enum MutationTarget {
    Local(usize),
    Upvalue(usize),
    Global(String),
}

/// closure が capture する変数セルの明示記述子（REV-005）。
///
/// 現行の「`MakeClosure` 直前の隣接 opcode 列から逆算する」暗黙契約を廃止し、
/// 関数プロトタイプが capture を明示的に持つ。`Local(slot)` は親フレームの
/// local cell を、`Upvalue(index)` は親フレームの upvalue cell を共有する。
/// 範囲は REV-006 の verifier が検査し、VM 実行時は defense-in-depth で再検査する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureDesc {
    /// 親フレームの local slot を capture する。
    Local(usize),
    /// 親フレームの upvalue index を capture する。
    Upvalue(usize),
}

use crate::budget::ChargeKind;

/// VM が実行する命令
#[derive(Debug, Clone, PartialEq)]
pub enum OpCode {
    /// 定数テーブルからスタックに値をロード
    /// operand: 定数テーブルのインデックス
    LoadConst(usize),

    /// 定数テーブルからスタックに値をロードするが、String body の課金を行わない
    /// （REV-015 Slice 6）。f-string のリテラル部分専用。
    /// operand: 定数テーブルのインデックス
    ///
    /// `LoadConst` は String 定数を materialize 時に `track_result` で課金するが、
    /// f-string のリテラル部分は tree engine（`eval.rs` の `Expr::FStr`）では
    /// `push_str` で結合され個別課金されない。VM でも同じ会計にするため、リテラル
    /// パーツはこの命令で課金なしに積み、結合後の最終 body だけを `FStrConcat` が
    /// 課金する。これにより tree/VM の cumulative string accounting と live heap が
    /// 一致する。
    LoadConstRaw(usize),

    // --- 算術演算（スタックから2つpop → 結果をpush） ---
    Add,
    Sub,
    Mul,
    Div,
    Mod,

    // --- 比較演算 ---
    Eq,
    NotEq,
    Lt,
    Gt,
    LtEq,
    GtEq,

    // --- 論理演算 ---
    Not,

    // --- 単項演算 ---
    Negate,

    // --- 変数操作 ---
    /// ローカル変数の値をスタックトップにコピー
    /// operand: スタック上のスロット位置
    GetLocal(usize),

    /// スタックトップの値でローカル変数を上書き（値はスタックに残る）
    /// operand: スタック上のスロット位置
    SetLocal(usize),

    /// 実行時にglobal名を解決し、値をスタックトップにコピーする。
    /// static local/upvalueで解決できなかった識別子だけに使用する。
    GetGlobal(String),

    /// 関数callee用のglobal名解決。未定義時は「未定義の関数」として報告する。
    GetGlobalForCall(String),

    /// スタックトップの値で実行時globalを更新する（値はスタックに残る）。
    SetGlobal(String),

    /// top-level宣言の名前と既存ローカルslotをglobal registryへ登録する。
    /// 値は複製せず、stack/locals_cells上の同じbindingを参照する。
    RegisterGlobal(String, usize),

    /// 実行時globalに名前が登録済みなら指定位置へジャンプする。
    /// builtin名とuser bindingのruntime fallback選択に使用する。
    JumpIfGlobalDefined(String, usize),

    /// builtin 名の呼び出しの経路選択（引数の後）。operand: (引数の数, 飛び先)
    ///
    /// stack の `[印, arg0, ..., argN-1]` の印の位置（トップから `引数の数 + 1` 番目）が
    /// `Null` なら、その印を取り除いて飛び先へ jump する（builtin 経路）。`Null` でなければ
    /// user 経路の callee なので何もしない。compiler は builtin 経路の前処理で印の `Null` を
    /// 置き、user 経路は `ValidateCall` を通った関数を置くため、2 経路は区別できる。
    JumpIfBuiltinMark(usize, usize),

    /// 実行時globalが定義済みであることだけを検査する（値は積まない）。
    /// 破壊的更新の対象bindingを、他の被演算子の評価前に検証するために使う。
    RequireGlobal(String),

    // --- ジャンプ ---
    /// 無条件ジャンプ（ip を指定位置に設定）
    Jump(usize),

    /// スタックトップが偽ならジャンプ（値をpop）
    JumpIfFalse(usize),

    /// スタックトップが偽ならジャンプ（値をpopしない — and の短絡評価用）
    JumpIfFalseKeep(usize),

    /// スタックトップが真ならジャンプ（値をpopしない — or の短絡評価用）
    JumpIfTrueKeep(usize),

    /// 後方ジャンプ（ループ先頭に戻る: ip を指定位置に設定）
    Loop(usize),

    /// fuel の論理課金点（F-2b）。payload の種別の値を [`crate::budget::FuelSchedule`] から課金する。
    ///
    /// compiler が `Loop` の直前（ループ反復）と `PrepareCall` の直前（user function 呼び出し）に
    /// 出す。bytecode に出てよい種別はこの 2 つだけで、verifier が他の種別を拒否する。
    /// dispatch 自体は課金しない。
    Charge(ChargeKind),

    // --- 関数呼び出し ---
    /// 呼び出しの深度をcallee評価前に検査する（fuel は直前の `Charge`）
    PrepareCall,

    /// calleeが関数でarityが一致することを引数評価前に検査する
    /// operand: 引数の数。スタックトップのcalleeは保持する
    ValidateCall(usize),

    /// 検査済みの関数を呼び出す。operand: 引数の数
    /// スタック: [fn, arg0, arg1, ...] → 関数を実行
    Call(usize),

    /// 関数から値を返す（スタックトップが戻り値）
    ReturnValue,

    /// upvalue（クロージャがキャプチャした値）をスタックに積む
    GetUpvalue(usize),

    /// upvalue（クロージャがキャプチャした変数）を更新する
    SetUpvalue(usize),

    /// クロージャを作る（REV-005）。
    /// operand: `Chunk.prototypes` 内のプロトタイプ index。
    /// capture は隣接 opcode 列ではなくプロトタイプの `captures` 記述子から解釈する。
    /// スタックには何も積まれている必要がなく、結果としてクロージャ値を 1 つ push する。
    MakeClosure(usize),

    // --- 組み込み関数呼び出し ---
    /// context依存builtinのarityと破壊対象構文を引数評価前に検査する
    /// operand: (関数名, 引数の数, 第1引数が識別子か)
    ValidateBuiltinCall(String, usize, bool),

    /// print: 引数の数を operand で指定
    Print(usize),

    /// スタックトップを捨てる（式文の結果を破棄）
    Pop,

    /// 複数のスタックスロットを一度に捨てる（スコープ離脱時）
    PopN(usize),

    // --- コレクション操作 ---
    /// ローカルslotのコレクションの長さを push する。
    /// コレクションをスタックへ複製しないため、長さ取得が要素数に依存しない。
    LenLocal(usize),

    /// collection[index]: スタックから index, collection の順に pop → 要素を push
    Index,

    /// スタックトップの index で、ローカルslotのコレクションから要素を push する。
    /// コレクションをスタックへ複製しないため、反復ごとの複製が発生しない。
    IndexLocal(usize),

    /// リストビルド用: スタックの [list, value] → list に value を push → list を残す
    ListPush,

    /// 辞書ビルド用: スタックの [dict, key, value] → dict に key:value を挿入 → dict を残す。
    /// operand はリテラルの最後の組かどうか。途中の挿入は深度の要約を上界のまま更新し、
    /// 最後の組（`true`）で 1 回だけ全 entry から要約し直す。`false` だけを繰り返しても
    /// 要約は実際の深度以上のままである（過小にならない）。
    DictInsert(bool),

    /// インデックス代入: スタックの [index, value] を pop し、
    /// 対象 binding が保持するコレクションを in-place で更新する（値は積まない）。
    /// binding 全体を書き戻さないため、index/value の評価中に同じ binding へ
    /// 加えられた変更を上書きしない。
    SetIndex(MutationTarget),

    /// for ループ用: コレクションをイテレート可能なリストに変換
    /// List → そのまま、Dict → keys のリスト、Str → 1文字ずつのリスト
    ToIterList,

    /// 組み込み関数呼び出し
    /// operand: (呼び出す builtin の [`crate::builtin_registry::BuiltinId`], 引数の数)
    CallBuiltin(crate::builtin_registry::BuiltinId, usize),

    /// `pop(<識別子>)` の書き戻し専用の内部命令（source から到達不能）。
    ///
    /// 対象 binding の storage を直接書き換え、末尾要素を取り除く（空 List はそのまま）。
    /// binding の値を operand stack へ複製しないので、一意所有の List の backing は COW で
    /// 複製されない（tree の `budget_list_pop` と同じ。fix-cow-copy-parity）。取り出した要素は
    /// この命令より前の `CallBuiltin(pop)` がスタックへ積んでいて、この命令はスタックを変えない。
    /// 以前は binding の値を `GetLocal` などで積んで `PopUpdate` で更新し書き戻していた
    /// （AUD-049 で内部命令へ隔離した経緯は変わらない）。
    PopBinding(MutationTarget),

    /// `push(var, value)` の書き戻し用の内部命令（source から到達不能）。
    ///
    /// stack は `[..., snapshot, value]`。snapshot は第2引数の評価より前に積んだ第1引数の値。
    /// value と snapshot を pop し、型・上限を snapshot で検査してから、対象 binding へ書き戻す
    /// （binding の backing が snapshot と同じなら snapshot を drop して in-place の delta 課金、
    /// 違えば snapshot に追加した List を書き戻す）。最後に式の結果 `Null` を積む。binding
    /// storage を直接書き換える。tree engine と同じ規則で、変更の無い push は peak_heap が一致する
    /// （REV-015 Slice 6 push charge parity、issue #293）。`SetIndex` と同じ binding storage 経路で、
    /// 未定義 binding の検査は呼び出し側が先行して行う。
    ListPushBinding(MutationTarget),

    /// プログラム終了
    Return,

    /// 例外ハンドラを設定する: 失敗時に指定アドレスへジャンプ
    /// operand: catch ブロックの先頭アドレス
    SetupTry(usize),

    /// 例外ハンドラを解除する（try ブロック正常完了時）
    TeardownTry,

    // --- block の scope の heap 課金（vm-parity-for-iter-peak-heap） ---
    /// tree が scope を作る frame（`if` の分岐・else の無い `if` の偽の経路の空の `else`・`while` の
    /// 反復・`for` の反復・`try` の本体）を開き、execution-control §5.1 の continuation frame
    /// （`heap_size::continuation_frame(n)`）を live heap へ課金する。operand: local slot の数 n
    /// （`for` の反復は 1、ほかは 0。`catch` の本体の frame は例外の配送が開く）。
    HeapFrameEnter(usize),

    /// 開いている最も内側の frame に、block の中で宣言した binding（ループ変数・`let`・block の中の
    /// `fn`）の §5.1 の Value slot（32）を課金する。frame を閉じると戻す（同じ frame の同じ名前の再宣言では、
    /// 新しい課金の後に古い binding の分をその場で戻す。tree の `Env::set` の置き換えと同じ）。closure の捕捉で cell に
    /// 昇格するときは cell の課金へ移す（二重に数えない）。REPL・`ExecutionContext` の journal を
    /// 張っている間は、tree の `Env::set` と同じ鍵（tree の scope の番号、名前）で submission ごとに
    /// 1 回だけ rollback journal entry（§5.1 の 48）も課金する（issue #599 の Q1=A）。
    /// operand: binding の名前と local slot。
    /// 3 つ目の operand は、同じ frame の中で同じ名前を前に宣言した binding の slot（再宣言のときだけ
    /// compiler が静的に入れる。判断役が選択（PR #607）、Q1=A）。VM はその slot の課金が残っていれば
    /// 新しい課金の後に戻す（tree の `Env::set` の置き換え）。名前の探索はしない。
    HeapBinding(String, usize, Option<usize>),

    /// 開いている frame を内側から n 個閉じ、frame と binding の課金を戻す（本体の末尾・`break`・
    /// `continue`）。`return` と例外の配送は、call frame と try handler が入口で持つ深さまで戻す。
    HeapFrameExit(usize),

    /// ループの外の `break`（言語仕様「break / continue」）。到達したときだけ
    /// `control_flow` の runtime error を出す。tree と同じく、`break` を含む関数の
    /// Call frame を畳んでから error を作る（call trace にその関数の行が入らない）。
    /// compiler は同じ関数本体の `try` ハンドラを `TeardownTry` で外してからこの命令を置く。
    BreakOutsideLoop,

    /// ループの外の `continue`。`BreakOutsideLoop` と同じ（message だけが違う）。
    ContinueOutsideLoop,

    /// f-string 連結: スタックから N 個の値を pop して文字列として連結
    /// operand: パーツ数
    FStrConcat(usize),
}
