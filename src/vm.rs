//! 仮想マシン: バイトコード（Chunk）を実行するスタックマシン

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::budget::{
    BudgetConfig, BudgetLedger, ChargeKind, ControlStop, ExecutionPhase, FuelSchedule,
};
use crate::chunk::{Chunk, YieldPointKind};
use crate::error::TsumugiError;
use crate::limits::MAX_USER_CALL_DEPTH;
use crate::opcode::{CaptureDesc, MutationTarget, OpCode};
use crate::value::{FunctionId, NumericOrder, SharedValue, Value};
use crate::verifier::VerifiedChunk;

/// 演算・比較の型エラーを作る（AUD-014）
///
/// 内部不変条件の破れを構造化エラーにする（AUD-023）
///
/// libraryから不正な`Chunk`を渡された場合でもhost panicさせず、
/// `internal`種別のランタイムエラーとして返すために使う。
fn internal_error(line: usize, message: impl Into<String>) -> TsumugiError {
    TsumugiError::runtime_with_kind(line, crate::error::ErrorKind::Internal, message)
}

/// コールフレーム: 関数呼び出しの状態を保存する
#[derive(Debug, Clone)]
struct CallFrame {
    /// この関数の Chunk（Rc で共有）
    chunk: Rc<Chunk>,
    /// 命令ポインタ（この関数内の次に実行する命令のインデックス）
    ip: usize,
    /// スタック上のベース位置（この関数のローカル変数 slot 0 に対応）
    base: usize,
    /// この関数がキャプチャした upvalue セル（参照キャプチャ方式）
    upvalues: Vec<SharedValue>,
    /// ローカル変数のうちキャプチャされたもののセル
    /// locals_cells[slot] が Some のとき、その変数はヒープ上のセルで管理される
    locals_cells: Vec<Option<SharedValue>>,
    /// 呼ばれた関数の値の定義の時点の捕捉の名前の集合（[`crate::value::VmFnHeader`] の data を `Rc` で共有。
    /// vm-parity-binding-journal-heap、判断役が選択（PR #631）Q3=A）。本体の chunk の列の添字の昇順の列で、
    /// この frame の中の `MakeClosure` が子の列の要素の親の添字を二分探索する（tree では呼び出しの scope に
    /// `set_shared` されて見える名前）。トップレベルの root frame と journal を張っていない実行では空。
    captured: Rc<[u32]>,
}

/// 例外ハンドラ: try/catch のスタック状態を保持
#[derive(Debug, Clone)]
struct TryHandler {
    /// catch ブロックの先頭命令アドレス
    catch_ip: usize,
    /// try 開始時のスタック深さ（エラー時にスタックを巻き戻す）
    stack_depth: usize,
    /// try 開始時のフレーム深さ
    frame_depth: usize,
    /// try 開始時に対象フレームで有効だったローカル変数数
    ///
    /// unwind時はこの境界より後ろのtry-local cellだけを破棄する。境界内の既存localが
    /// try中に初めてcell化された場合、その昇格はcatch後も維持する。
    locals_count: usize,
    /// try 開始時に開いていた block の scope の heap 課金の frame の数（vm-parity-for-iter-peak-heap）。
    /// 例外の配送はここまで戻す（try の本体の frame と、その中で開いた frame の課金を戻す）。
    heap_scope_depth: usize,
}

/// 実行ループが取り出した命令（[`Vm::run_frames_loop`]）。値が `Copy` の小さい命令のうち反復ごとに
/// 通るものは値だけを写して `dispatch` を呼ばずに実行し（fix-vm-heap-scope-charge-cost・
/// fix-f1-at-09-cli-timeout）、ほかは命令を複製せず、chunk を `Rc` で控えて参照で `dispatch` へ渡す。
enum FastOp {
    HeapFrameEnter(usize),
    HeapFrameExit(usize),
    Charge(ChargeKind),
    LoadConst(usize),
    Jump(usize),
    Loop(usize),
    JumpIfFalse(usize),
    Other(Rc<Chunk>),
}

/// VM が開いている block の scope の heap 課金の frame（vm-parity-for-iter-peak-heap）。
///
/// tree が scope を作る frame（`if` の分岐・`while` の反復・`for` の反復・`try` の本体・`catch` の本体）
/// ごとに 1 つ積み、tree の `Frame::heap_charge`（execution-control §5.1 の continuation frame）と、
/// その scope の中で `Env::set` が作る binding の cell（§5.1 の 32）を同じ量・同じ寿命で持つ。
#[derive(Debug, Clone)]
struct HeapScope {
    /// この frame を開いた時点の call frame の数（どの call frame の local slot かを見分ける）。
    call_depth: usize,
    /// continuation frame の課金（`heap_size::continuation_frame(n)`）。
    frame_bytes: u64,
    /// この frame で課金した binding の stack の位置（call frame の base + slot）。課金が残っているかは
    /// [`Vm::binding_charged`] が持つ（cell へ昇格したもの・再宣言で置き換えたものは偽になり、閉じるときに
    /// 戻さない）。判断役が選択（PR #607）、Q1=A: 名前の探索をせず O(1) で引く。
    bindings: Vec<usize>,
    /// 関数の呼び出しの単位の frame か（vm-parity-binding-slot-heap）。呼び出しの入口で積み
    /// （continuation frame の課金は持たない）、self-binding・引数・関数の本体の直下の `let` の cell の
    /// 32 を持つ。call frame を畳むとき（`return`・本体の末尾・例外の unwind・terminal・rollback）に
    /// 上の block の frame と同じ経路で戻す。tree の scope の番号は数えない（呼び出しの scope は call frame で数える）。
    call_unit: bool,
}

/// binding の値が置かれている場所
///
/// cell化済みならヒープ上のセル、未cell化ならスタックスロットを指す。
/// 破壊的更新をbinding全体の書き戻しなしで適用するために使う。
enum BindingStorage {
    Cell(SharedValue),
    Stack(usize),
}

/// REPL入力の開始時点にあった言語状態を、変更された箇所だけ記録するjournal（AUD-024）。
///
/// 通常の入力は既存のtop-level bindingを読むだけなので、保持中のList/Dictを
/// 入力ごとに深く複製しない。既存slotの書換・削除、cellの書換、stack slotの
/// cell昇格が発生した場合だけ、rollback用にその時点の情報を記録する。
struct ReplStackCheckpoint {
    /// 入力開始時点のvalue stack長。
    stack_len: usize,
    /// 書換・削除された既存stack slotの、最初の値。
    originals: HashMap<usize, Value>,
    /// 書換されたcellの、最初の値。cellのRcポインタ同一性で1回だけ記録する。
    ///
    /// cell（`Rc<RefCell<Value>>`）は既存closureやtop-level変数と共有され、
    /// `frames` checkpointを戻してもcellの中身は戻らない。破壊的更新の前に
    /// 元値を記録し、未捕捉エラー時に復元する（AUD-024）。
    cell_originals: HashMap<usize, (SharedValue, Value)>,
    /// この入力の間に `ensure_local_cell` が作った cell（Rcポインタ同一性）。
    ///
    /// 開始時点には無い cell なので rollback で中身を戻す必要は無く（開始時点にあった場所への
    /// 書き込みは別に記録される。§10）、`checkpoint_cell` は元の値を握らない。握ると一意所有の
    /// backing が共有になり、最初の書き換えで COW の複製が起きる（fix-cow-copy-parity-journal）。
    /// 番地の使い回しでも誤らない: 作った cell の番地を取れるのは新しく作る cell だけで、
    /// 開始時点にあった cell（生きている）の番地がこの集合に入ることは無い。
    created_cells: HashSet<usize>,
    /// 各 journal entry（stack slot / cell の退避）の rollback journal entry（§5.1）を
    /// live heap へ課金するトークン（REV-015 PR-d）。entry と 1:1 で積み、checkpoint が
    /// drop（commit=`take`、rollback=`restore`）されるときにまとめて release される。
    /// entry 数に比例した有限量だけを課金する（§10）。
    entry_tokens: Vec<Rc<crate::value::HeapToken>>,
    /// block の中の binding の rollback journal entry を課金した鍵（tree の `Env` の
    /// `seen_scope_entries` と同じ `(tree の scope の番号, 名前)`）。submission ごとに 1 回だけ課金する
    /// （vm-parity-for-iter-peak-heap、issue #599 の Q1=A）。
    scope_entry_keys: HashSet<(usize, String)>,
    /// 入力の開始時点にあったトップレベルの binding のうち、この入力で再宣言して置き換えた binding の
    /// stack の位置（vm-parity-binding-slot-heap）。tree の `Env::journal_scope_entry` の undo log が
    /// 古い cell を commit まで持つのと同じく、その 32 を commit で戻し、rollback では課金を残したまま
    /// binding に戻す。
    replaced_globals: Vec<usize>,
    /// 入力の開始時点にあったトップレベルの binding のうち、この入力で cell へ昇格して宣言の課金を
    /// cell へ移した stack の位置（vm-parity-binding-slot-heap）。rollback では作った cell が捨てられるので、
    /// binding の 32 を課金し直す。
    promoted_globals: Vec<usize>,
}

/// スタックベースの仮想マシン
pub struct Vm {
    /// コールフレームスタック
    frames: Vec<CallFrame>,

    /// 値スタック
    stack: Vec<Value>,

    /// REPL実行中だけ有効な、変更済みstack slotのrollback journal。
    repl_stack_checkpoint: Option<ReplStackCheckpoint>,

    /// REPL の入力で、top-level の scope で初期化済み（`RegisterGlobal` を実行済み）の local の数。
    /// `exit` で終わった入力の「実行済みの文まで」の commit が、stack と compiler の top-level
    /// locals をこの数へ切り詰めるのに使う（vm-engine-run-route、決定記録 Q3=A）。
    repl_top_level_initialized: usize,

    /// 実行済みtop-level宣言の名前からstack slotへの対応。
    /// 値自体はstack/locals_cellsをsource of truthとし、bindingを複製しない。
    globals: HashMap<String, usize>,

    /// 実行予算の課金台帳（REV-015 Slice 1）。
    /// per-instruction の fuel 課金と collection 要素数検査をここへ一本化する。
    budget: BudgetLedger,

    /// 例外ハンドラスタック（try/catch）
    try_handlers: Vec<TryHandler>,

    /// 開いている block の scope の heap 課金の frame（内側が末尾。vm-parity-for-iter-peak-heap）。
    heap_scopes: Vec<HeapScope>,

    /// stack の位置ごとの、binding の 32 の課金が残っているか（[`HeapScope::bindings`]）。block の中の
    /// binding に加え、関数の呼び出しの単位の binding と、トップレベルの binding（`RegisterGlobal`。
    /// どの frame にも属さず、再宣言・cell への昇格・REPL の rollback で戻す）も持つ（vm-parity-binding-slot-heap）。
    binding_charged: Vec<bool>,

    /// `heap_scopes` のうち関数の呼び出しの単位の frame（[`HeapScope::call_unit`]）の数。tree の scope の
    /// 番号を O(1) で求めるのに使う（vm-parity-binding-slot-heap）。
    heap_call_units: usize,

    /// rollback journal entry の heap 課金が上限を超えたとき、次の per-instruction step
    /// 課金境界で surface する保留エラー（REV-015 PR-d）。checkpoint 記録は `pop` など
    /// 多数の infallible 経路から呼ばれるため、その場で `Result` を返さず、ここへ退避し
    /// て `charge` で `BudgetExceeded(HeapBytes)` を返す。既定上限では発生しない。
    pending_heap_stop: Option<ControlStop>,

    /// instruction watchdog の tick 数（semantic-decisions §17.7 層1、execution-control §14 F-1）。
    ///
    /// fuel とは独立した停止性の安全網で、fuel・`BudgetUsage`・audit には現れない。(W1) 同じ
    /// frame で ip が後退・停滞したとき、(W2) call frame を積んだときに 1 進む。上限は
    /// [`Self::watchdog_limit`]。1 execution（REPL では 1 submission）で 1 本を共有する。
    watchdog_ticks: u64,

    /// 実行中に adopt した bytecode chunk 木（root + 全 prototype chunk）の §5.1
    /// bytecode chunk を live heap へ課金するトークン（REV-015 PR-d）。chunk は実行の
    /// あいだ生き続ける（root frame・prototype・`VmFn` が `Rc<Chunk>` を共有する）ため、
    /// VM が execution の寿命でトークンを保持し、VM drop で release する。REPL では入力
    /// ごとの chunk を毎回 adopt し直すため、`run_repl_chunk` が入力の完了時に前回分を
    /// 入れ替えて release する。
    chunk_tokens: Vec<Rc<crate::value::HeapToken>>,

    /// closure が retain する prototype chunk を課金する retained-code token の side-table
    /// （A-1、REV-015 Slice 6、§5.3）。key は `Rc::as_ptr(&prototype.chunk)`（`*const Chunk`）、
    /// value は adopt 時に立てた token（`chunk_tokens` が strong を保持）の `Weak`。
    ///
    /// `MakeClosure` は手元の `prototype.chunk`（および transitive な子孫 prototype chunk）を
    /// この表から `Rc::as_ptr` で引き、`Weak::upgrade` した strong を `Rc::clone` して `VmFn`
    /// の retain-token 集合へ載せる。closure 生成は adopt 入力と別入力になりうる（`MakeClosure`
    /// は複数 `run_repl_chunk` を跨ぐ）ため、この表は `Weak` の長命 index として `Vm` の寿命を
    /// 通じて保持し、入力ごとに破棄しない。`Weak` のみを持つので token 寿命は縛らない（token の
    /// 生死は `chunk_tokens` または生成済み `VmFn` が握る strong だけが決める）。upgrade 失敗の
    /// dead entry は次回同 key 挿入で上書きする（get-or-insert ではなく常に上書き）。raw-pointer
    /// の跨入力 ABA は upgrade 可否＝token の生死で判定されるため実害がない（§5.3）。
    retain_token_table: HashMap<*const Chunk, std::rc::Weak<crate::value::HeapToken>>,

    /// 関数値へ発番する次の FunctionId（AUD-048）。単調増加し、
    /// REPL の失敗入力でも巻き戻さない。
    next_function_id: u64,

    /// `args()` が返すスクリプト引数の snapshot（AUD-018）。
    /// process argv ではなく実行 context に属する。
    script_args: Vec<String>,

    /// この実行に付与された capability 集合（Phase 2 C1〜）。E9 で VM file/stdin の import gate は
    /// Engine resolver（link 層 capability gate）へ統合済みだが、VM backend 本体の run 経路統合は
    /// E9 残。既定 set は library 既定（deny-by-default の空 set）で、CLI の VM 経路が
    /// [`Vm::set_capabilities`] で profile 由来の frozen set を注入する。
    capabilities: crate::capability::CapabilitySet,

    /// `exit()` の terminal 終了コード（Phase 2 C7、REV-023）。granted な `exit(code)` が
    /// `Some(code)` を載せ catch 不可の `ProcessExit` 信号を伝播する。CLI が terminal で
    /// 読み取り実際の exit code へ写す。
    pending_exit: Option<u8>,

    /// この実行の言語 revision（REV-017 §17.8.7）。sort / `list_dir` の整列が参照する全順序の
    /// 既定/全順序切替をこれで分岐する。tree engine（`Evaluator`）と同一シグネチャで持ち、
    /// backend 固有分岐を作らない。CLI/テストは既定 `CURRENT`（=0.21）で動く。
    language_revision: crate::embedding::LanguageRevision,

    /// host-call lifecycle 監査 event（triple と、host call 開始前に flush した `BudgetCharged`）の
    /// temporal 順の buffer（Phase 6、audit-vm-triple-a。tree の `Evaluator::audit_events` と同じ役割）。
    /// push は常に走ってよい軽量操作で、意味論・課金・外部効果を変えない。crate 内の
    /// [`Self::drain_audit_events`] だけが取り出す（監査付き実行の VM 経路は audit-vm-triple-b）。
    audit_events: Vec<crate::audit::AuditEvent>,
    /// tree の `Evaluator::audit_emission_enabled` と同じ意味（audit-host-boundary-scope）。
    audit_emission_enabled: bool,

    /// host-call 監査 event に発番する operation_id の次値（§7.2/§8）。execution（REPL では
    /// submission）ごとに 0 始まりで単調増加し、`checked_add` で溢れたら internal error。
    next_host_operation_id: u64,

    /// この execution で外部効果が残りうる host call（`Committed` / `Unknown`）を積んだか
    /// （Terminal の `host_effects_may_remain` の元）。drain しても戻さず、execution ごとに戻す。
    host_effects_may_remain: bool,

    /// host-call payload の redaction policy（Phase 6 R-1、§9.1）。既定は tree と同じ
    /// `RedactionPolicy::default()`。
    redaction_policy: crate::audit::RedactionPolicy,

    /// 直近に `BudgetExceeded` の `ControlStop` を error へ写した際の、畳む前の細粒度の
    /// [`crate::budget::BudgetResource`]（audit-vm-triple-b。tree の `Evaluator::last_budget_resource`
    /// と同じ意味）。監査付き実行の Terminal が §7.2 どおりの resource を載せるために使う。
    /// `Cell` なのは `control_stop_to_error` が ledger と共に共有参照で呼ばれるため。
    last_budget_resource: std::cell::Cell<Option<crate::budget::BudgetResource>>,

    /// yield/resume lifecycle 監査 event の pair の状態（audit-vm-triple-c。tree の `Evaluator` と同じ
    /// 型 [`crate::audit::AuditYieldPairs`]）。execution（REPL では submission）の入口で 0 へ戻す。
    yield_pairs: crate::audit::AuditYieldPairs,

    /// audit drain queue の計器（audit-vm-triple-c。tree と同じ型 [`crate::audit::AuditQueueMeter`]）。
    /// 監査付き実行だけが [`Self::set_audit_queue`] で `Some` にする。`None`（sink 無しの経路・CLI・
    /// REPL）では計上も判定も行わず、トップレベル境界で yield しない。
    audit_queue: Option<crate::audit::AuditQueueMeter>,

    /// この区切り（実行の開始か直前の resume から）で 1 文・1 反復以上進めたか（B-2 の前進保証。
    /// tree の `Evaluator::audit_queue_progress` と同じ意味）。
    audit_queue_progress: bool,

    /// トップレベル境界で queue 上限による yield をして `run_frames` から戻ったか
    /// （audit-vm-triple-c）。`run_repl_chunk_resumable` / `resume_repl_chunk` が `take` する。
    yield_for_audit_queue: bool,

    /// queue 上限の yield で中断している入力の rollback checkpoint（audit-vm-triple-c）。中断を
    /// またいでも 1 回の実行として commit・rollback するため、`run_repl_chunk` のローカルをここへ移す。
    suspended_repl: Option<ReplRunCheckpoint>,

    /// slice fuel の計器（audit-vm-slice-fuel-a。tree の `Evaluator` と同じ型
    /// [`crate::budget::SliceFuelMeter`]）。監査付き実行が [`Self::set_slice_fuel`] で上限を渡し、
    /// 実行の開始と resume で張り直す。上限が無いときは使い切らない。
    slice_fuel: crate::budget::SliceFuelMeter,

    /// 監査付き実行が渡した slice の上限（`None` は slice fuel の yield なし）。
    slice_fuel_limit: Option<u64>,

    /// テスト専用の強制 yield フック（audit-vm-slice-fuel-a。tree の
    /// `Evaluator::force_yield_every_boundary` と同じ意味）。
    force_yield_every_boundary: bool,

    /// この区切り（実行の開始か直前の resume から）で命令を 1 つ以上実行したか、効く yield 可能点を
    /// 1 つ以上通ったか（強制 yield フックの前進保証。tree の `audit_queue_progress || expr_progress`
    /// に当たる）。
    slice_progress: bool,

    /// slice fuel の yield をして `run_frames` から戻ったか（audit-vm-slice-fuel-a）。
    yield_for_slice_fuel: bool,

    /// yield で戻ったときの位置（frame の深さ・ip・その ip の yield 可能点の列の中の位置）。resume は
    /// この位置の要素から判定し直す（audit-vm-slice-fuel-a）。
    slice_resume_point: Option<(usize, usize, usize)>,

    /// 直前の到着（audit-vm-slice-fuel-a の「数える到着」）。飛ぶ命令で飛んだら飛び元の ip、try
    /// handler へ切り替えたら例外の配送、それ以外の命令の後は fallthrough。
    arrival: crate::chunk::Arrival,

    /// 今の命令が飛んだか（[`Self::set_ip`] が立て、`run_frames` が到着へ写す）。
    jumped: bool,

    /// 実行中の `map`・`filter`・`each` の呼び出しの明示の状態（audit-vm-slice-fuel-b1）。callback の
    /// 呼び出しの入れ子の数だけ積む。`wait_depth` は狭義に単調増加で、数は frame の数以下である。
    callback_states: Vec<CallbackState>,

    /// 実行中の `join`・`contains`・`sort` の呼び出しの途中状態（audit-vm-slice-fuel-b2a。tree の式 frame の
    /// `bulk` に当たる）。slice fuel・強制 yield フックのある実行で、tree が式 frame で進める呼び出し
    /// （[`crate::chunk::Chunk::is_bulk_yield_call`]）だけが使う。bulk builtin はユーザーのコードを呼ばない
    /// ので同時に 1 つまでで、heap に課金しない（tree と同じ）。
    bulk_call: Option<BulkCall>,
}

/// `join`・`contains`・`sort` の 1 回の呼び出しの途中状態（audit-vm-slice-fuel-b2a）。
///
/// 評価済みの引数は完了まで operand stack の上端に残す（tree の式 frame の operand と同じ）。frame の ip は
/// `CallBuiltin` の dispatch の間と同じ（`CallBuiltin` の次）のままで、resume はこの状態から
/// [`crate::builtin_core::bulk_step`] を続ける。
struct BulkCall {
    state: crate::builtin_core::BulkState,
    /// operand stack に残した引数の数。
    arg_count: usize,
    /// `CallBuiltin` の行（課金と error の行）。
    line: usize,
}

/// `map`・`filter`・`each` のどれか（audit-vm-slice-fuel-b1）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallbackBuiltin {
    Map,
    Filter,
    Each,
}

impl CallbackBuiltin {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "map" => Some(Self::Map),
            "filter" => Some(Self::Filter),
            "each" => Some(Self::Each),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Filter => "filter",
            Self::Each => "each",
        }
    }
}

/// `map`・`filter`・`each` の 1 回の呼び出しの要素ループの状態（audit-vm-slice-fuel-b1。tree の
/// `CallbackIter` に当たる）。
///
/// Rust の再帰（callback ごとに入れ子の実行ループ）で回していたときのローカル変数（list・func・ループの位置・
/// 部分結果）を移したもの。callback 本体は [`Vm::run_frames`] の同じループで、積んだ `CallFrame` として
/// 回す。部分結果と状態は heap に課金しない（再帰のときのローカル変数と同じ。tree の `CallbackIter`
/// も課金しない）。
struct CallbackState {
    builtin: CallbackBuiltin,
    /// 反復元の List（`Rc` を共有し複製しない）。
    list: Rc<crate::value::TrackedList>,
    /// callback（評価済みの第 2 引数）。
    func: Value,
    /// 次に処理する要素の index。
    index: usize,
    /// 部分結果（`map` は callback の戻り値、`filter` は残す要素。`each` は空のまま）。
    result: Vec<Value>,
    /// `filter`: callback へ渡した要素（戻り値を受け取ってから部分結果へ入れる）。
    item: Option<Value>,
    /// `CallBuiltin` の行（課金と error の行）。
    line: usize,
    /// この呼び出しが待っている深さ（呼び出し元の frame が最上位のときの `frames.len()`）。callback の
    /// frame はこの深さの上に積む。frame の数がこの値に戻ったら、次の段を進める。
    wait_depth: usize,
    /// callback 本体を実行中（戻り値が operand stack へ届くのを待つ）。
    running: bool,
}

/// REPL の入力 1 回の構造状態の checkpoint（`run_repl_chunk` の rollback 用。audit-vm-triple-c で
/// queue 上限の yield の中断をまたいで持つため struct にした）。
struct ReplRunCheckpoint {
    frames: Vec<CallFrame>,
    globals: HashMap<String, usize>,
    try_handlers: Vec<TryHandler>,
}

/// side table の上限（`HeapBytes` の残り ÷ 単価。audit-vm-slice-fuel-a）。
fn side_table_limit_units(limit: u64, used: u64, reserved: u64) -> u64 {
    limit.saturating_sub(used).saturating_sub(reserved)
        / crate::budget::heap_size::YIELD_SIDE_TABLE_UNIT
}

/// compile の途中で side table の上限を超えたときの停止（audit-vm-slice-fuel-a）。
fn side_table_exceeded_stop(limit: u64, used: u64, reserved: u64, units: u64) -> ControlStop {
    ControlStop::BudgetExceeded(crate::budget::BudgetExceeded {
        resource: crate::budget::BudgetResource::HeapBytes,
        limit,
        used,
        reserved,
        requested: units.saturating_mul(crate::budget::heap_size::YIELD_SIDE_TABLE_UNIT),
        unit: crate::budget::BudgetUnit::Bytes,
        phase: ExecutionPhase::Compile,
    })
}

/// queue 上限・slice fuel の yield で中断できる VM の実行の 1 区切りの結果（audit-vm-triple-c・
/// audit-vm-slice-fuel-a）。
pub(crate) enum VmRunStep {
    /// yield 可能点で `Yielded(reason)` を buffer へ積んで中断した（事由は `AuditBackpressure` か
    /// `SliceFuelExhausted`）。driver が buffer を配送してから [`Vm::resume_repl_chunk`] で続きを回す。
    Yielded(crate::audit::AuditYieldReason),
    /// 入力を最後まで回した（commit・rollback 済み）。
    Done(Result<(), TsumugiError>),
}

impl Vm {
    /// §3.1 既定の上限（fuel / collection 各 1,000,000）で VM を作る。
    ///
    /// process env は読まない（execution-control §14 Slice 1）。上限を変えるときは
    /// [`Self::with_budget`] を使う。
    pub fn new(chunk: VerifiedChunk) -> Self {
        Self::with_budget(chunk, BudgetConfig::for_legacy(1_000_000, 1_000_000))
    }

    /// 明示 `BudgetConfig` で VM を作る（[`crate::eval::Evaluator::with_budget`] と対称）。
    ///
    /// deadline clock は注入しないため、`config.deadline` はまだ確認しない（VM の deadline
    /// checkpoint は Slice 6）。
    pub fn with_budget(chunk: VerifiedChunk, config: BudgetConfig) -> Self {
        let frame = CallFrame {
            chunk: Rc::new(chunk.into_inner()),
            ip: 0,
            base: 0,
            upvalues: Vec::new(),
            locals_cells: Vec::new(),
            captured: Rc::from(Vec::new()),
        };
        Vm {
            frames: vec![frame],
            stack: Vec::with_capacity(256),
            repl_stack_checkpoint: None,
            repl_top_level_initialized: 0,
            globals: HashMap::new(),
            budget: {
                let mut budget = BudgetLedger::with_config(config);
                budget.set_audit_emission(false);
                budget
            },
            try_handlers: Vec::new(),
            heap_scopes: Vec::new(),
            binding_charged: Vec::new(),
            heap_call_units: 0,
            pending_heap_stop: None,
            watchdog_ticks: 0,
            chunk_tokens: Vec::new(),
            retain_token_table: HashMap::new(),
            next_function_id: 0,
            script_args: Vec::new(),
            // C10: library 既定は deny-by-default（empty）。CLI の VM 経路が set_capabilities で
            // frozen set を注入する。
            capabilities: crate::capability::CapabilitySet::empty(),
            pending_exit: None,
            // 既定は現行 revision（=0.21）。埋め込み host が set_language_revision で上書きする。
            language_revision: crate::embedding::LanguageRevision::CURRENT,
            // host-call 監査（audit-vm-triple-a）は execution の開始で 0・空から始める。
            audit_events: Vec::new(),
            audit_emission_enabled: false,
            next_host_operation_id: 0,
            host_effects_may_remain: false,
            redaction_policy: crate::audit::RedactionPolicy::default(),
            last_budget_resource: std::cell::Cell::new(None),
            yield_pairs: crate::audit::AuditYieldPairs::default(),
            audit_queue: None,
            audit_queue_progress: false,
            yield_for_audit_queue: false,
            suspended_repl: None,
            slice_fuel: crate::budget::SliceFuelMeter::default(),
            slice_fuel_limit: None,
            force_yield_every_boundary: false,
            slice_progress: false,
            yield_for_slice_fuel: false,
            slice_resume_point: None,
            arrival: crate::chunk::Arrival::Fallthrough,
            jumped: false,
            callback_states: Vec::new(),
            bulk_call: None,
        }
    }

    /// REPL 用: 空のスタックで VM を生成（最初の run_repl_chunk で使用）。上限は §3.1 既定。
    pub fn new_repl() -> Self {
        Self::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000))
    }

    /// REPL 用: 明示 `BudgetConfig` で空のスタックの VM を生成する。
    ///
    /// 使用量は submission ごとに [`Vm::begin_repl_submission`] で 0 から数え直す。
    pub fn new_repl_with_budget(config: BudgetConfig) -> Self {
        Vm {
            frames: Vec::new(),
            stack: Vec::with_capacity(256),
            repl_stack_checkpoint: None,
            repl_top_level_initialized: 0,
            globals: HashMap::new(),
            budget: {
                let mut budget = BudgetLedger::with_config(config);
                budget.set_audit_emission(false);
                budget
            },
            try_handlers: Vec::new(),
            heap_scopes: Vec::new(),
            binding_charged: Vec::new(),
            heap_call_units: 0,
            pending_heap_stop: None,
            watchdog_ticks: 0,
            chunk_tokens: Vec::new(),
            retain_token_table: HashMap::new(),
            next_function_id: 0,
            script_args: Vec::new(),
            // C10: library 既定は deny-by-default（empty）。CLI の VM REPL 経路が set_capabilities
            // で frozen set を注入する。
            capabilities: crate::capability::CapabilitySet::empty(),
            pending_exit: None,
            // 既定は現行 revision（=0.21）。埋め込み host が set_language_revision で上書きする。
            language_revision: crate::embedding::LanguageRevision::CURRENT,
            // host-call 監査（audit-vm-triple-a）は execution の開始で 0・空から始める。
            audit_events: Vec::new(),
            audit_emission_enabled: false,
            next_host_operation_id: 0,
            host_effects_may_remain: false,
            redaction_policy: crate::audit::RedactionPolicy::default(),
            last_budget_resource: std::cell::Cell::new(None),
            yield_pairs: crate::audit::AuditYieldPairs::default(),
            audit_queue: None,
            audit_queue_progress: false,
            yield_for_audit_queue: false,
            suspended_repl: None,
            slice_fuel: crate::budget::SliceFuelMeter::default(),
            slice_fuel_limit: None,
            force_yield_every_boundary: false,
            slice_progress: false,
            yield_for_slice_fuel: false,
            slice_resume_point: None,
            arrival: crate::chunk::Arrival::Fallthrough,
            jumped: false,
            callback_states: Vec::new(),
            bulk_call: None,
        }
    }

    /// `args()` が返すスクリプト引数の snapshot を設定する（AUD-018）。
    pub fn set_script_args(&mut self, args: Vec<String>) {
        self.script_args = args;
    }

    /// この実行の capability 集合を設定する（Phase 2 C9/C10）。CLI の VM 経路
    /// （`execute_vm_with_path` / `run_repl_vm`）が frozen set を注入する。`Evaluator::set_capabilities`
    /// と対称。
    pub fn set_capabilities(&mut self, capabilities: crate::capability::CapabilitySet) {
        self.capabilities = capabilities;
    }

    /// この実行の言語 revision を設定する（REV-017 §17.8.7）。`Evaluator::set_language_revision`
    /// と対称。CLI の VM 経路/埋め込み統合が必要に応じて注入する。
    pub fn set_language_revision(&mut self, revision: crate::embedding::LanguageRevision) {
        self.language_revision = revision;
    }

    /// この実行の言語 revision を参照する（builtin dispatch から consult する）。
    pub(crate) fn language_revision(&self) -> crate::embedding::LanguageRevision {
        self.language_revision
    }

    /// terminal で記録済み `exit` コードを取り出す（C7、REV-023）。CLI が実際の exit code へ写す。
    pub fn take_pending_exit(&mut self) -> Option<u8> {
        self.pending_exit.take()
    }

    /// REPL の入力で初期化済みの top-level local の数（`exit` で終わった入力の commit の境界）。
    /// 埋め込み API の run 経路が compiler の top-level locals をこの数へ戻すのに使う。
    pub(crate) fn repl_top_level_initialized(&self) -> usize {
        self.repl_top_level_initialized
    }

    /// step（fuel）上限を明示的に設定する。
    ///
    /// 既定は 1,000,000。停止性を検証したいテストや、ホストが実行単位で予算を与える場合に使う。
    pub fn set_max_steps(&mut self, max_steps: u64) {
        self.budget.set_total_fuel(max_steps);
    }

    /// 現在の実行予算 usage（live/peak heap・fuel など）の snapshot を返す。
    ///
    /// tree engine の [`crate::eval::Evaluator::budget_usage`] と対称の read-only
    /// アクセサで、tree/VM の charge trace を paired test で突き合わせる（REV-015
    /// Slice 6 VM charge parity）ために使う。
    pub fn budget_usage(&self) -> crate::budget::BudgetUsage {
        self.budget.usage()
    }

    /// compile の途中の side table の上限（audit-vm-slice-fuel-a、決定記録 Q2=A（PR #576））。
    ///
    /// compile を呼ぶ時点の `HeapBytes` の残り（上限 − live − reserved）を side table の単価（16）で
    /// 割った数。[`crate::compiler::Compiler::compile_repl_line_limited`] へ渡す。
    #[doc(hidden)]
    pub fn side_table_compile_limit(&self) -> u64 {
        let usage = self.budget.usage();
        side_table_limit_units(
            self.budget.heap_limit(),
            usage.live_heap_bytes,
            usage.reserved_heap_bytes,
        )
    }

    /// compile の途中で side table の上限を超えたときの `BudgetExceeded(HeapBytes)`（`ExecutionPhase::Compile`）
    /// を作る（audit-vm-slice-fuel-a、決定記録 Q1=A（PR #576 のレビュー 03c977d の指摘 2））。
    /// `used`・`reserved` は compile を呼ぶ時点の ledger の値、`requested = 16 × units`。
    #[doc(hidden)]
    pub fn side_table_exceeded_error(&self, units: u64) -> TsumugiError {
        let usage = self.budget.usage();
        let stop = side_table_exceeded_stop(
            self.budget.heap_limit(),
            usage.live_heap_bytes,
            usage.reserved_heap_bytes,
            units,
        );
        Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, 0)
    }

    /// ledger を作る前に compile する呼び出し元（CLI のファイル実行）の side table の上限
    /// （config の `max_live_heap_bytes` を残りとし、`used`・`reserved` を 0 とする）。
    #[doc(hidden)]
    pub fn side_table_compile_limit_for(config: &BudgetConfig) -> u64 {
        side_table_limit_units(config.max_live_heap_bytes, 0, 0)
    }

    /// [`Self::side_table_compile_limit_for`] の上限を超えたときの `BudgetExceeded(HeapBytes)`。
    #[doc(hidden)]
    pub fn side_table_exceeded_error_for(config: &BudgetConfig, units: u64) -> TsumugiError {
        let stop = side_table_exceeded_stop(config.max_live_heap_bytes, 0, 0, units);
        crate::budget::control_stop_to_error(stop, 0, 0)
    }

    /// 関数値へ新しい FunctionId を発番する（AUD-048）。
    ///
    /// MakeClosure 実行のたびに呼ぶ。u64 を使い切った場合は internal error を返す
    /// （通常運用では到達不能）。
    fn allocate_function_id(&mut self, line: usize) -> Result<FunctionId, TsumugiError> {
        let id = self.next_function_id;
        self.next_function_id = self
            .next_function_id
            .checked_add(1)
            .ok_or_else(|| TsumugiError::internal(line, "FunctionId を割り当てできません"))?;
        Ok(FunctionId(id))
    }

    /// root script frame を除いた、現在 active な user 定義呼び出しフレーム数。
    ///
    /// VM は `run()` / `run_repl_chunk()` の実行中は常に 1 つの root frame を base に
    /// 持つ。深度上限（[`MAX_USER_CALL_DEPTH`]）はこの root を数えないため、判定・doc
    /// 契約はこの値だけを唯一の計数として用いる。tree-walk 版の `call_stack.len()` と
    /// 同じ意味になる。
    fn active_user_frame_count(&self) -> usize {
        self.frames.len().saturating_sub(1)
    }

    /// link が確かめた graph から展開した module を予算へ課金する（capability-model §10、
    /// execution-control §5.1・§5.3）。`Link` フェーズの課金であり、`run` の前に呼ぶ。root を 1 本の
    /// source として課金し、`expanded` の各 module について、保持 source の byte 長で `charge_source`・`charge_import` を行い、imported module record を
    /// 96 + `ModuleId` の UTF-8 byte 長で heap に課金する。token は呼び出し側（main.rs）が実行の
    /// 寿命で持つ。
    ///
    /// `root_program` は root の parse 済みの program（`import` 文を含む。linked program ではない）で、
    /// AST node の fuel（版 `5`、fuel-bulk-charge-c）の入力である。root の node 数を中で数え、
    /// `expanded` の各 module の node 数（[`crate::module::ExpandedModule::ast_nodes`]）との和を
    /// `charge_source`・`charge_import`・record の heap の後に 1 回で払う。
    pub fn charge_link_graph(
        &mut self,
        root_source_bytes: u64,
        root_program: &crate::ast::Program,
        expanded: &[crate::module::ExpandedModule],
    ) -> Result<Vec<Rc<crate::value::HeapToken>>, TsumugiError> {
        let mut record_tokens = Vec::with_capacity(expanded.len());
        self.budget
            .charge_source(root_source_bytes, ExecutionPhase::Link)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, 0)
            })?;
        for module in expanded {
            self.budget
                .charge_source(module.byte_len, ExecutionPhase::Link)
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        module.line,
                    )
                })?;
            self.budget
                .charge_import(module.byte_len, ExecutionPhase::Link)
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        module.line,
                    )
                })?;
            let token = Value::new_heap_token(
                crate::budget::heap_size::imported_module_record(module.id.as_str().len() as u64),
                &self.budget.heap_handle(),
                ExecutionPhase::Link,
            )
            .map_err(|stop| {
                Self::control_stop_to_error(
                    &self.budget,
                    &self.last_budget_resource,
                    stop,
                    module.line,
                )
            })?;
            record_tokens.push(token);
        }
        let ast_nodes = expanded
            .iter()
            .fold(crate::ast::count_ast_nodes(root_program), |sum, module| {
                sum.saturating_add(module.ast_nodes)
            });
        self.budget
            .charge_ast_nodes(ast_nodes, ExecutionPhase::Link)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, 0)
            })?;
        Ok(record_tokens)
    }

    /// bytecode chunk 木（`chunk` を root とし、全 prototype chunk を transitive に含む）の
    /// §5.1 bytecode chunk を live heap へ課金し、トークンを返す（REV-015 PR-d）。
    ///
    /// 各 distinct chunk を 1 回ずつ課金する（§5.2）。prototype の `Rc<Chunk>` は
    /// `MakeClosure` で `VmFn` へ clone 共有されるが、それは同じ backing の共有なので
    /// 追加課金しない。charge は `Compile` フェーズ相当（adopt 時）に行う。再帰は
    /// prototype 木の深さに比例するが、深さは compile 時の関数ネストで有限。
    ///
    /// A-1（REV-015 Slice 6、§5.3）: 各 distinct chunk に立てた token の `Weak` を
    /// `retain_token_table`（key=`Rc::as_ptr`）へ登録する。closure が retain する prototype
    /// chunk を `MakeClosure` が後からこの表経由で引けるようにするため。root chunk も登録
    /// するが（closure に retain されないため upgrade されずに終わるだけで無害）、prototype
    /// chunk の登録が本質。
    fn charge_chunk_tree(
        &mut self,
        chunk: &Rc<Chunk>,
    ) -> Result<Vec<Rc<crate::value::HeapToken>>, TsumugiError> {
        let mut tokens = Vec::new();
        self.charge_chunk_tree_into(chunk, &mut tokens)?;
        Ok(tokens)
    }

    fn charge_chunk_tree_into(
        &mut self,
        chunk: &Rc<Chunk>,
        tokens: &mut Vec<Rc<crate::value::HeapToken>>,
    ) -> Result<(), TsumugiError> {
        let bytes = crate::budget::heap_size::bytecode_chunk_with_capture_names(
            chunk.code.len() as u64,
            chunk.constants.len() as u64,
            chunk.yield_points.len() as u64,
            chunk.yield_jump_source_count() as u64,
            chunk.capture_names.len() as u64,
        );
        let token =
            Value::new_heap_token(bytes, &self.budget.heap_handle(), ExecutionPhase::Compile)
                .map_err(|stop| {
                    Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, 0)
                })?;
        // retained-code token の side-table へ `Weak` を登録する（A-1、§5.3）。同 key への
        // 再挿入は常に新 `Weak` で上書きする（get-or-insert ではない）。dead entry（upgrade
        // 失敗）が raw-pointer ABA で残っていてもこの上書きで差し替わる。strong は `tokens`
        // （後に `chunk_tokens` へ）が保持し、side-table は token 寿命を縛らない。
        self.retain_token_table
            .insert(Rc::as_ptr(chunk), Rc::downgrade(&token));
        tokens.push(token);
        for prototype in &chunk.prototypes {
            self.charge_chunk_tree_into(&prototype.chunk, tokens)?;
        }
        Ok(())
    }

    /// `MakeClosure` が、生成する closure の握る prototype chunk subtree（自分の chunk ＋
    /// transitive な子孫 prototype chunk）の retained-code token を side-table から一括で引き、
    /// `Rc::clone` した強参照集合を返す（A-1、REV-015 Slice 6、§5.3）。
    ///
    /// subtree 全体を一括で移譲するのは、内側 closure が後続入力で初めて生成される場合でも、
    /// 外側 instance が子孫 token の strong を握り続けて side-table の `Weak::upgrade` を成立
    /// させ続けるため（跨入力生成の不変量）。追加課金はしない（adopt 時に 1 回課金済み）。
    /// upgrade に失敗した entry は（通常発生しないが）黙って skip する。
    fn retain_tokens_for_chunk(&self, chunk: &Rc<Chunk>) -> Vec<Rc<crate::value::HeapToken>> {
        let mut tokens = Vec::new();
        let mut seen: std::collections::HashSet<*const Chunk> = std::collections::HashSet::new();
        self.collect_retain_tokens(chunk, &mut tokens, &mut seen);
        tokens
    }

    fn collect_retain_tokens(
        &self,
        chunk: &Rc<Chunk>,
        tokens: &mut Vec<Rc<crate::value::HeapToken>>,
        seen: &mut std::collections::HashSet<*const Chunk>,
    ) {
        // backing 同一性で 1 回だけ（§5.2 の共有は 1 回課金）。
        if !seen.insert(Rc::as_ptr(chunk)) {
            return;
        }
        if let Some(weak) = self.retain_token_table.get(&Rc::as_ptr(chunk))
            && let Some(strong) = weak.upgrade()
        {
            tokens.push(strong);
        }
        for prototype in &chunk.prototypes {
            self.collect_retain_tokens(&prototype.chunk, tokens, seen);
        }
    }

    /// 故障注入（テストだけ）: 台帳の `n` 回目の予約を settle せずに落とす。
    #[cfg(test)]
    pub(crate) fn inject_unsettled_for_test(&mut self, n: u32, started: bool) {
        self.budget.inject_unsettled_reservation(n, started);
    }

    /// 故障注入のテスト用: global binding が無いか確かめる。
    #[cfg(test)]
    pub(crate) fn has_global_for_test(&self, name: &str) -> bool {
        self.globals.contains_key(name)
    }

    /// 未 settle の予約が落ちた印があるか（§7 規則 7、budget-reservation-settle）。
    pub(crate) fn is_unsettled(&self) -> bool {
        self.budget.is_unsettled()
    }

    /// 未 settle の予約が落ちた印があれば、その error を返す（§7 規則 7、budget-reservation-settle。
    /// tree の `Evaluator::unsettled_error` と同じ）。結果を確定する前に確かめ、あればその error に置き換える。
    pub(crate) fn unsettled_error(&self) -> Option<TsumugiError> {
        self.budget.check_unsettled().err().map(|stop| {
            crate::budget::control_stop_to_error(stop, self.budget.usage().committed.fuel, 0)
        })
    }

    /// チャンクを実行する
    pub fn run(&mut self) -> Result<(), TsumugiError> {
        let result = self.run_inner();
        match self.unsettled_error() {
            Some(e) => Err(e),
            None => result,
        }
    }

    fn run_inner(&mut self) -> Result<(), TsumugiError> {
        // adopt 済み root chunk 木を live heap へ課金する（REV-015 PR-d）。root frame は
        // `Vm::new` で設定済みなので、その chunk を辿る。token は execution の寿命で保持し
        // VM drop で release する。
        if self.chunk_tokens.is_empty()
            && let Some(root) = self.frames.first()
        {
            let root_chunk = Rc::clone(&root.chunk);
            let tokens = self.charge_chunk_tree(&root_chunk)?;
            self.chunk_tokens = tokens;
        }
        self.run_frames()?;
        Ok(())
    }

    /// REPL の submission の開始で budget を据え直す（embedding-api §12「REPLのbudget」）。
    ///
    /// CLI は submission ごとに、[`Self::charge_link_graph`] より**前**にこれを呼ぶ。前の入力の
    /// chunk token を先に release してから、台帳の使用量を 0 から数え直す（live heap は持ち越す）。
    /// `config` は submission ごとに作って渡す。VM REPL は clock を持たない。
    pub fn begin_repl_submission(&mut self, config: BudgetConfig) {
        let cancellation = self.budget.cancellation_token();
        self.begin_submission_with(config, None, cancellation);
    }

    /// 埋め込み API の run 経路の入口（vm-engine-run-route）。request の budget・deadline clock・
    /// cancellation token を ledger へ据え直す（tree の `Evaluator::rearm_budget_for_repl` と同じ意味:
    /// 使用量と peaks を 0 から数え直し、live heap は持ち越す。token は継承せず置き換える）。
    /// CLI が使う [`Self::begin_repl_submission`] の挙動は変えない。
    pub(crate) fn begin_execution(
        &mut self,
        config: BudgetConfig,
        clock: std::sync::Arc<dyn crate::budget::MonotonicClock>,
        cancellation: crate::budget::CancellationToken,
    ) {
        self.begin_submission_with(config, Some(clock), cancellation);
    }

    /// submission / execution の開始で台帳を据え直す（[`Self::begin_repl_submission`] と
    /// [`Self::begin_execution`] の共通部分）。
    fn begin_submission_with(
        &mut self,
        config: BudgetConfig,
        clock: Option<std::sync::Arc<dyn crate::budget::MonotonicClock>>,
        cancellation: crate::budget::CancellationToken,
    ) {
        self.chunk_tokens.clear();
        self.budget
            .begin_repl_submission(config, clock, cancellation);
        // host-call 監査（audit-vm-triple-a）も submission 境界で戻す（tree の
        // `rearm_budget_for_repl` と同じ: operation_id を 0 へ巻き戻し、前 submission の event を
        // 持ち越さない）。
        self.next_host_operation_id = 0;
        self.audit_events.clear();
        self.host_effects_may_remain = false;
        self.last_budget_resource.set(None);
        // yield/resume の pair と queue の計器も入口で戻す（tree の `rearm_budget_for_repl` と同じ。
        // 監査付き実行が据え直しの後に `set_audit_queue` で張り直す）。
        self.yield_pairs.reset();
        self.clear_audit_queue();
    }

    /// 監査付き実行の audit drain queue 上限を設定する（audit-vm-triple-c。tree の
    /// `Evaluator::set_audit_queue` と同じ意味）。据え直し（[`Self::begin_execution`]）の後に呼ぶ。
    pub(crate) fn set_audit_queue(&mut self, limit: u64, envelope_overhead: u64) {
        self.audit_queue = Some(crate::audit::AuditQueueMeter::new(limit, envelope_overhead));
        self.audit_queue_progress = false;
        self.yield_for_audit_queue = false;
    }

    /// queue の計器を外す（sink 無しの経路と同じ「計上・判定なし」へ戻す）。
    fn clear_audit_queue(&mut self) {
        self.audit_emission_enabled = false;
        self.budget.set_audit_emission(false);
        self.audit_queue = None;
        self.audit_queue_progress = false;
        self.yield_for_audit_queue = false;
    }

    /// event 1 件を queue へ計上する（計器が無ければ no-op）。
    pub(crate) fn audit_queue_admit(&mut self, event: &crate::audit::AuditEvent) {
        if let Some(meter) = self.audit_queue.as_mut() {
            meter.admit(event);
        }
    }

    /// sink の ack を得た event 1 件を queue から外す（計器が無ければ no-op）。
    pub(crate) fn audit_queue_release(&mut self, event: &crate::audit::AuditEvent) {
        if let Some(meter) = self.audit_queue.as_mut() {
            meter.release(event);
        }
    }

    /// 現在の queue の推定 byte 数（計器が無ければ `None`）。VM の ledger の確定済み分を足す。
    pub(crate) fn audit_queue_bytes(&self) -> Option<u64> {
        self.audit_queue
            .map(|meter| meter.queued_bytes(&self.budget))
    }

    /// トップレベル境界で queue 上限による yield が必要か（tree の `Evaluator::audit_queue_exceeded`
    /// と同じ関数で判定する）。
    fn audit_queue_exceeded(&self) -> bool {
        self.audit_queue
            .is_some_and(|meter| meter.exceeded(self.audit_queue_progress, &self.budget))
    }

    /// sink の `Pending` で `Yielded(AuditBackpressure)` を buffer へ積む（tree の
    /// `Evaluator::record_backpressure_yield` と同じ手順）。
    pub(crate) fn record_backpressure_yield(&mut self) -> Result<(), TsumugiError> {
        self.flush_charges_into_audit_events();
        let event = self
            .yield_pairs
            .record_backpressure_yield(self.budget.usage())?;
        self.push_audit_event(event);
        Ok(())
    }

    /// backpressure から resume したときの `Resumed(AuditBackpressure)` を buffer へ積む（tree の
    /// `Evaluator::record_backpressure_resume` と同じ手順）。
    pub(crate) fn record_backpressure_resume(&mut self) {
        if let Some(event) = self
            .yield_pairs
            .record_backpressure_resume(self.budget.usage())
        {
            self.push_audit_event(event);
        }
    }

    /// cancel の checkpoint（backpressure の待ちの各ステップで読む。`begin_execution` で据えた token）。
    pub(crate) fn checkpoint_cancel(&self) -> Result<(), crate::budget::ControlStop> {
        self.budget.checkpoint_cancel()
    }

    /// deadline の checkpoint（`begin_execution` で据えた clock）。
    pub(crate) fn checkpoint_deadline(&self) -> Result<(), crate::budget::ControlStop> {
        self.budget.checkpoint_deadline()
    }

    /// 監査付き実行の slice fuel の上限を渡す（audit-vm-slice-fuel-a。tree の `run_slice` の引数に
    /// 当たる）。`None` で外す（sink の無い経路・CLI・REPL は yield しない）。
    pub(crate) fn set_slice_fuel(&mut self, limit: Option<u64>) {
        self.slice_fuel_limit = limit;
        self.slice_fuel.clear();
    }

    /// テスト専用の強制 yield フックを設定する（audit-vm-slice-fuel-a）。
    #[cfg(feature = "unstable-bytecode")]
    pub(crate) fn set_force_yield_every_boundary(&mut self, enabled: bool) {
        self.force_yield_every_boundary = enabled;
    }

    /// slice を張る（実行の開始と resume。tree の `run_slice` の先頭と同じ）。前進の記録も戻す。
    fn arm_slice(&mut self) {
        match self.slice_fuel_limit {
            Some(limit) => self.slice_fuel.start(self.budget.committed_fuel(), limit),
            None => self.slice_fuel.clear(),
        }
        self.slice_progress = false;
    }

    /// yield 可能点を判定する（audit-vm-slice-fuel-a、audit-vm-block-end-boundary）。`ip` の命令を実行する
    /// 前に、その ip の列の効く要素を順に判定する。効かない `BlockEnd`（到着が合わないもの）は飛ばす。
    /// 1 つの要素では tree の `run_driver_inner` の 1 つの周と同じ順に、
    ///
    /// 1. slice fuel: slice を使い切っている（または強制 yield フックが効いていて前進がある）なら
    ///    `Yielded(SliceFuelExhausted)` を積む。
    /// 2. queue の上限: 要素が `Statement`・`BackEdge`・`BlockEnd`（tree の文・block の frame の周に当たる。
    ///    `ExprEntry`・`Operand` は式 frame の周なので判定しない）で、frame 1 段・計器あり（tree の
    ///    `!in_driver_call()`）なら、前進済みかつ上限以上のとき `Yielded(AuditBackpressure)` を積む。
    /// 3. 前進: `Statement`・`BackEdge`・`BlockEnd` を通ったら、frame の段数によらず
    ///    `audit_queue_progress` を立てる（tree は関数本体の文と block の末尾の周でも立てる。
    ///    audit-vm-block-end-boundary の決定記録 Q1=A）。`map`・`filter`・`each` の callback の本体の中でも
    ///    立てる（tree の `run_driver_inner` は driver 上の callback の本体の周でも立てる。
    ///    audit-vm-slice-fuel-b2a）。
    ///
    /// と判定する。yield したら ip と列の中のその要素の位置を残して `Ok(true)` を返し、resume はその
    /// 要素から判定し直す（slice を張り直し前進が偽なので、その要素ではどちらも yield せず、通って前進が
    /// 立つ。tree の resume の直後の周と同じ）。yield の前に accumulator を flush する（§8 規則7）。
    /// poll_index の枯渇は internal error。callback の本体の中でも同じく呼ぶ（audit-vm-slice-fuel-b1）。
    /// queue の上限は frame 1 段でだけ判定するので、callback の中では判定しない（tree の
    /// `!in_driver_call()` と同じ）。slice fuel の上限・強制 yield フック・queue の計器のどれも
    /// 無ければ列を引かない（sink の無い経路・CLI・REPL の命令ごとの費用を変えない）。
    fn yield_point_boundary(&mut self, ip: usize) -> Result<bool, TsumugiError> {
        let slice_active = self.slice_fuel_limit.is_some() || self.force_yield_every_boundary;
        if !slice_active && self.audit_queue.is_none() {
            return Ok(false);
        }
        let depth = self.frames.len();
        // queue の上限を判定するトップレベル（frame 1 段・計器あり。callback の本体は frame 2 段以上
        // なので含まない）。tree の `can_yield && !in_driver_call()` に当たる。
        let queue_top_level = depth == 1 && self.audit_queue.is_some();
        let Some(chunk) = self.frames.last().map(|frame| Rc::clone(&frame.chunk)) else {
            return Ok(false);
        };
        let points = chunk.yield_points_at(ip);
        let mut index = match self.slice_resume_point.take() {
            Some((resume_depth, resume_ip, resume_index))
                if resume_depth == depth && resume_ip == ip =>
            {
                resume_index
            }
            _ => 0,
        };
        while index < points.len() {
            let point = &points[index];
            // 経路の条件を持つ要素は、条件の名前ごとに大域の束縛の有無を引き、すべて成り立つときだけ
            // 判定する（audit-vm-slice-fuel-b2b）。
            if !point.effective(self.arrival)
                || !chunk.route_cond_holds(point.cond, |name| self.globals.contains_key(name))
            {
                index += 1;
                continue;
            }
            if slice_active {
                let forced = self.force_yield_every_boundary && self.slice_progress;
                if self.slice_fuel.exhausted(self.budget.committed_fuel()) || forced {
                    self.record_boundary_yield(
                        crate::audit::AuditYieldReason::SliceFuelExhausted,
                        Some((depth, ip, index)),
                    )?;
                    self.yield_for_slice_fuel = true;
                    return Ok(true);
                }
            }
            let driver_turn = matches!(
                point.kind,
                YieldPointKind::Statement | YieldPointKind::BackEdge | YieldPointKind::BlockEnd
            );
            if driver_turn {
                if queue_top_level && self.audit_queue_exceeded() {
                    self.record_boundary_yield(
                        crate::audit::AuditYieldReason::AuditBackpressure,
                        Some((depth, ip, index)),
                    )?;
                    self.yield_for_audit_queue = true;
                    return Ok(true);
                }
                self.audit_queue_progress = true;
            }
            // 効く要素を通った（tree は block を畳む周で前進を立てる）。
            self.slice_progress = true;
            index += 1;
        }
        Ok(false)
    }

    /// yield 可能点での yield を積み、再開位置を残す（[`Self::yield_point_boundary`] の共通部分）。
    fn record_boundary_yield(
        &mut self,
        reason: crate::audit::AuditYieldReason,
        resume_point: Option<(usize, usize, usize)>,
    ) -> Result<(), TsumugiError> {
        // §8 規則7: yield の前に accumulator を flush する。poll_index の枯渇は internal error。
        self.flush_charges_into_audit_events();
        let event = self.yield_pairs.record_yield(reason, self.budget.usage())?;
        self.push_audit_event(event);
        self.slice_resume_point = resume_point;
        Ok(())
    }

    /// 蓄積済みの host-call 監査 event を temporal 順のまま drain して返す（audit-vm-triple-a。
    /// tree の `Evaluator::drain_audit_events` と同じ意味）。返した後は buffer を空にする。
    pub(crate) fn drain_audit_events(&mut self) -> Vec<crate::audit::AuditEvent> {
        std::mem::take(&mut self.audit_events)
    }

    /// この execution で外部効果が残りうる host call（`Committed` / `Unknown`）を積んだか
    /// （tree の `Evaluator::host_effects_may_remain` と同じ意味）。
    pub(crate) fn host_effects_may_remain(&self) -> bool {
        self.host_effects_may_remain
    }

    /// accumulator に残る `BudgetCharged` を drain して返す（audit-vm-triple-b。tree の
    /// `Evaluator::drain_budget_charges` と同じ意味）。監査付き実行が buffer の後に配送する。
    pub(crate) fn drain_budget_charges(&mut self) -> Vec<crate::audit::AuditEvent> {
        self.budget.drain_budget_charges()
    }

    /// この実行の host-call redaction policy を設定する（audit-vm-triple-b、§9.1。tree の
    /// `Evaluator::set_redaction_policy` と同じ意味）。監査付き実行が据え直しの後・実行の前に注入する。
    pub(crate) fn set_redaction_policy(&mut self, policy: crate::audit::RedactionPolicy) {
        self.redaction_policy = policy;
    }

    /// 直近に写した `BudgetExceeded` の細粒度 resource を取り出す（audit-vm-triple-b、§7.2。tree の
    /// `Evaluator::take_pending_budget_resource` と同じ意味）。読み取ると消費する。
    pub(crate) fn take_pending_budget_resource(&self) -> Option<crate::budget::BudgetResource> {
        self.last_budget_resource.take()
    }

    /// 監査 event 1 件を buffer へ積む（tree の `Evaluator::push_audit_event` と同じ flag 規則）。
    fn push_audit_event(&mut self, mut event: crate::audit::AuditEvent) {
        if crate::builtin_core::audit_event_marks_host_effect(&event) {
            self.host_effects_may_remain = true;
        }
        // 通常 event を 60 KiB に収める縮退（§7.2、audit-strict-cbor-c4）。queue 計上の前に行う。
        // 計器が無い（sink を通さない）経路は drain されないので測らない。
        if let Some(meter) = self.audit_queue.as_ref() {
            meter.shrink_to_fit(&mut event);
        }
        // 監査を通さない実行は drain されないので積まない（audit-host-boundary-scope）。
        if !self.audit_emission_enabled {
            return;
        }
        self.audit_queue_admit(&event);
        self.audit_events.push(event);
    }

    /// 監査の buffer の件数と、accumulator の確定済みの件数（テスト用。監査を通さない実行で 0 のまま）。
    #[cfg(test)]
    pub(crate) fn audit_buffered_counts(&self) -> (usize, usize) {
        (self.audit_events.len(), self.budget.audit_finalized_len())
    }

    /// 監査付き facade が、この実行の event を drain して journal へ流すと宣言する（tree の
    /// `Evaluator::enable_audit_emission` と同じ）。据え直しの後に呼ぶ。
    pub(crate) fn enable_audit_emission(&mut self) {
        self.audit_emission_enabled = true;
        self.budget.set_audit_emission(true);
    }

    /// accumulator を flush して確定した `BudgetCharged` を buffer へ移す（§7.3・§8 規則 7。tree の
    /// `Evaluator::flush_charges_into_audit_events` と同じ）。
    fn flush_charges_into_audit_events(&mut self) {
        for charge in self.budget.drain_budget_charges() {
            self.push_audit_event(charge);
        }
    }

    /// fs 以外の context builtin 4 つ（`print` / `input` / `now` / `exit`）の host call の triple を発番・構築して buffer へ積む
    /// （`audit-host-boundary-scope`。tree の `emit_context_host_call` と同じ共有関数を通す）。
    fn emit_context_host_call(
        &mut self,
        call: &crate::builtin_core::ContextHostCall<'_>,
        result: &Result<Value, TsumugiError>,
        line: usize,
    ) -> Result<(), TsumugiError> {
        let op_id = crate::builtin_core::alloc_host_call_operation_id(
            &mut self.next_host_operation_id,
            line,
        )?;
        let triple = crate::builtin_core::context_host_call_triple(
            op_id,
            call,
            result,
            &self.redaction_policy,
        );
        for event in triple {
            self.push_audit_event(event);
        }
        Ok(())
    }

    /// host call の開始前の flush（tree の `Evaluator::flush_charges_before_host_call` と同じ。
    /// live heap（`HeapBytes`）のグループは accumulator に残す、fix-audit-vm-heap-queue-kd5）。
    fn flush_charges_before_host_call(&mut self) {
        for charge in self.budget.drain_budget_charges_before_host_call() {
            self.push_audit_event(charge);
        }
    }

    /// REPL 用: 既存のスタック（ローカル変数）を保持したまま新しいチャンクを実行する。
    /// 前回のフレームを差し替えて実行し、終了後もスタック上の値を保持する。
    pub fn run_repl_chunk(&mut self, chunk: VerifiedChunk) -> Result<(), TsumugiError> {
        // queue の計器が無い経路（CLI・sink 無しの run）は yield しないので 1 回で終わる。計器が
        // あっても、buffer を配送しない呼び出し元では resume を続けて最後まで回す。
        let mut step = self.run_repl_chunk_resumable(chunk);
        loop {
            match step {
                VmRunStep::Done(result) => return result,
                VmRunStep::Yielded(_) => step = self.resume_repl_chunk(),
            }
        }
    }

    /// [`Self::run_repl_chunk`] の中断できる形（audit-vm-triple-c）。queue 上限のトップレベル境界の
    /// yield で [`VmRunStep::Yielded`] を返し、checkpoint を持ったまま中断する。続きは
    /// [`Self::resume_repl_chunk`]。REPL の commit・rollback と `exit` の commit は中断をまたいで
    /// 1 回の実行として行う。
    pub(crate) fn run_repl_chunk_resumable(&mut self, chunk: VerifiedChunk) -> VmRunStep {
        let chunk = chunk.into_inner();
        // 未捕捉エラー時に、入力途中の一時値・callee frame・try handlerを
        // 次の入力へ持ち越さないための構造状態checkpoint。
        // stackはList/Dictを深く複製せず、既存slotの書換・削除時だけjournalへ退避する。
        let checkpoint = ReplRunCheckpoint {
            frames: self.frames.clone(),
            globals: self.globals.clone(),
            try_handlers: self.try_handlers.clone(),
        };
        debug_assert!(self.repl_stack_checkpoint.is_none());
        debug_assert!(self.suspended_repl.is_none());
        debug_assert!(self.callback_states.is_empty());
        debug_assert!(self.bulk_call.is_none());
        // 新しい transaction 開始時に保留 heap 超過をクリアする（REV-015 PR-d）。
        self.pending_heap_stop = None;
        self.repl_top_level_initialized = self.stack.len();
        self.repl_stack_checkpoint = Some(ReplStackCheckpoint {
            stack_len: self.stack.len(),
            originals: HashMap::new(),
            cell_originals: HashMap::new(),
            created_cells: HashSet::new(),
            entry_tokens: Vec::new(),
            scope_entry_keys: HashSet::new(),
            replaced_globals: Vec::new(),
            promoted_globals: Vec::new(),
        });

        // top-levelでcell化された変数は入力間でも同じcellを使う。
        // これを空にすると既存closureとtop-level変数の参照先が分離する。
        let locals_cells = self
            .frames
            .first()
            .map(|frame| frame.locals_cells.clone())
            .unwrap_or_default();
        let root_chunk = Rc::new(chunk);
        let frame = CallFrame {
            chunk: Rc::clone(&root_chunk),
            ip: 0,
            base: 0,
            upvalues: Vec::new(),
            locals_cells,
            captured: Rc::from(Vec::new()),
        };
        if self.frames.is_empty() {
            self.frames.push(frame);
        } else {
            // 正常時は常にtop-level frameだけだが、防御的に古いcalleeを除去する。
            self.frames.truncate(1);
            self.frames[0] = frame;
        }
        // 使用量の据え直しは入力の開始（`begin_repl_submission`）で済んでいる。instruction
        // watchdog だけここでリセットする。
        self.watchdog_ticks = 0;

        // 入力の bytecode chunk 木を live heap へ課金する（REV-015 PR-d）。REPL の
        // top-level chunk は入力完了後に言語状態へ retain されない（結果 binding だけが
        // 残る）ため、入力単位で保持・release する。前回入力の chunk token を先に drop
        // （release）してから今回ぶんを課金し、両者を同時に live 計上して二重課金しない。
        // 持続 closure が prototype chunk を retain するケースは VM の既知 heap parity
        // gap（第14節 Slice 6）として扱う。
        self.chunk_tokens.clear();
        let chunk_tokens = match self.charge_chunk_tree(&root_chunk) {
            Ok(tokens) => tokens,
            Err(error) => {
                // 課金超過なら 1 命令も実行せず、checkpoint を破棄して state を巻き戻す。
                self.repl_stack_checkpoint = None;
                self.frames = checkpoint.frames;
                self.globals = checkpoint.globals;
                self.try_handlers = checkpoint.try_handlers;
                return VmRunStep::Done(Err(self.unsettled_error().unwrap_or(error)));
            }
        };
        self.chunk_tokens = chunk_tokens;
        // 課金の終わりに印が残っていたら、1 命令も実行せずに畳む（成功の出口も同じ）。
        if let Some(error) = self.unsettled_error() {
            self.repl_stack_checkpoint = None;
            self.frames = checkpoint.frames;
            self.globals = checkpoint.globals;
            self.try_handlers = checkpoint.try_handlers;
            return VmRunStep::Done(Err(error));
        }
        self.audit_queue_progress = false;
        self.arm_slice();
        self.slice_resume_point = None;
        self.arrival = crate::chunk::Arrival::Fallthrough;
        self.drive_repl_chunk(checkpoint)
    }

    /// queue 上限の yield で中断した入力を続ける（audit-vm-triple-c）。tree の `run_slice` の先頭と
    /// 同じく、最初の命令より前に対の `Resumed(AuditBackpressure)` を buffer へ積み、前進の記録を
    /// 戻す（resume 直後の境界では再 yield しない）。
    pub(crate) fn resume_repl_chunk(&mut self) -> VmRunStep {
        let Some(checkpoint) = self.suspended_repl.take() else {
            return VmRunStep::Done(Err(internal_error(
                0,
                "中断していない VM の実行は再開できません",
            )));
        };
        if let Some(event) = self.yield_pairs.take_resume(self.budget.usage()) {
            self.push_audit_event(event);
        }
        self.audit_queue_progress = false;
        // slice を張り直す（tree の `run_slice` の先頭と同じ順: `Resumed` → slice → 前進の記録）。
        self.arm_slice();
        self.drive_repl_chunk(checkpoint)
    }

    /// queue 上限の yield で中断した入力を、実行の開始時点へ畳む（audit-vm-triple-c）。yield の配送で
    /// 監査が失敗したときに使う（tree の `abort_session` と同じく rollback する）。
    pub(crate) fn abort_suspended_repl_chunk(&mut self) {
        self.slice_resume_point = None;
        self.callback_states.clear();
        self.bulk_call = None;
        if let Some(checkpoint) = self.suspended_repl.take() {
            self.rollback_repl_chunk(checkpoint);
        }
    }

    /// 入力の未捕捉エラーと同じ rollback（`run_repl_chunk` の失敗の腕を共有する）。
    ///
    /// 戻すのは language-state（frame・stack・global・try handler・cell）だけで、tree の REPL と同じく
    /// 消費した fuel は committed のまま usage に残す（execution-control §10、vm-parity-repl-error-fuel）。
    fn rollback_repl_chunk(&mut self, checkpoint: ReplRunCheckpoint) {
        self.callback_states.clear();
        self.bulk_call = None;
        // 中断した入力を畳むときも、開いている block の scope の課金を戻す（vm-parity-for-iter-peak-heap）。
        self.release_heap_scopes_to(0);
        let stack_checkpoint = self.repl_stack_checkpoint.take();
        self.frames = checkpoint.frames;
        if let Some(mut stack_checkpoint) = stack_checkpoint {
            let promoted = self.rollback_global_bindings(&mut stack_checkpoint);
            // 入力の中で作った closure と昇格した cell は stack を畳むと捨てられ、cell の 32 が戻る。
            // 昇格した開始時点の binding の 32 は、その後で失敗しない入口で付け直す（先に付け直すと cell の分と
            // 重なる。PR #613 の Gemini 対応 G1。cancel・deadline で終わった入力でも落とさない。BSH-AT-06）。
            self.restore_repl_stack(stack_checkpoint);
            self.recharge_promoted_globals(promoted);
        }
        self.globals = checkpoint.globals;
        self.try_handlers = checkpoint.try_handlers;
    }

    /// 入力の journal を commit する（`repl_stack_checkpoint` を捨てる）。この入力で置き換えた、開始時点に
    /// あったトップレベルの binding の 32 をここで戻す（tree の undo log が古い cell を commit で落とすのと
    /// 同じ。vm-parity-binding-slot-heap）。
    fn commit_repl_stack_checkpoint(&mut self) {
        if let Some(checkpoint) = self.repl_stack_checkpoint.take() {
            for _ in &checkpoint.replaced_globals {
                self.budget
                    .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            }
        }
    }

    /// rollback する入力のトップレベルの binding の課金を開始時点へ戻す（vm-parity-binding-slot-heap）。
    ///
    /// この入力で作った binding（開始時点の stack より後ろの位置）の 32 を戻す（tree は binding を消して
    /// cell を drop する）。置き換えた開始時点の binding は課金を持ったまま binding に戻し、cell へ昇格した
    /// 開始時点の binding は、作った cell が捨てられるので 32 を課金し直す（課金し直しは stack を畳んで
    /// cell が戻った後に [`Self::recharge_promoted_globals`] で行うので、その位置を返す）。block・呼び出しの
    /// 単位の課金は呼び出し元が先に `release_heap_scopes_to(0)` で戻している。
    fn rollback_global_bindings(&mut self, checkpoint: &mut ReplStackCheckpoint) -> Vec<usize> {
        let start = checkpoint.stack_len.min(self.binding_charged.len());
        let mut created = 0usize;
        for charged in &mut self.binding_charged[start..] {
            if std::mem::take(charged) {
                created += 1;
            }
        }
        for _ in 0..created {
            self.budget
                .release_heap(crate::budget::heap_size::CAPTURED_CELL);
        }
        for at in std::mem::take(&mut checkpoint.replaced_globals) {
            self.mark_binding_charged(at);
        }
        std::mem::take(&mut checkpoint.promoted_globals)
    }

    /// rollback で、この入力で cell へ昇格した開始時点のトップレベルの binding の 32 を付け直す
    /// （vm-parity-binding-slot-heap）。stack を開始時点へ畳み、作った cell が捨てられてその 32 が戻った後に
    /// 呼ぶ。付け直しは cancel・deadline・上限を確かめない失敗しない入口
    /// （[`BudgetLedger::reattach_heap_in_rollback`]）で行い、結果を捨てる箇所を持たない（issue #618 の疑い 1、
    /// BSH-AT-06）。付け直す分は同じ rollback で戻した cell の分なので、rollback の前の live を超えない。
    fn recharge_promoted_globals(&mut self, promoted: Vec<usize>) {
        for at in promoted {
            self.budget
                .reattach_heap_in_rollback(crate::budget::heap_size::CAPTURED_CELL);
            self.mark_binding_charged(at);
        }
    }

    /// stack の位置 `at` の binding の課金が残っている印を立てる。
    fn mark_binding_charged(&mut self, at: usize) {
        if self.binding_charged.len() <= at {
            self.binding_charged.resize(at + 1, false);
        }
        self.binding_charged[at] = true;
    }

    /// 入力の frame を回し、終わったら commit・rollback する。queue 上限の yield では checkpoint を
    /// `suspended_repl` へ移して中断する。
    fn drive_repl_chunk(&mut self, checkpoint: ReplRunCheckpoint) -> VmRunStep {
        let result = self.run_frames();
        if std::mem::take(&mut self.yield_for_slice_fuel) {
            self.suspended_repl = Some(checkpoint);
            return VmRunStep::Yielded(crate::audit::AuditYieldReason::SliceFuelExhausted);
        }
        if std::mem::take(&mut self.yield_for_audit_queue) {
            self.suspended_repl = Some(checkpoint);
            return VmRunStep::Yielded(crate::audit::AuditYieldReason::AuditBackpressure);
        }
        // 結果（成功・`exit`・ほかの error のどれでも）を確定して commit / rollback を決める前に、未 settle の
        // 印を確かめる。あればその error に置き換えて rollback の側へ進む（§7 規則 7）。
        let result = match self.unsettled_error() {
            Some(error) => Err(error),
            None => result,
        };
        VmRunStep::Done(match result {
            Ok(_) => {
                self.commit_repl_stack_checkpoint();
                Ok(())
            }
            Err(error) if error.kind() == Some(crate::error::ErrorKind::ProcessExit) => {
                // `exit` は commit（embedding-api §10 規則5）。rollback せず、「実行済みの文まで」を
                // 残す（vm-engine-run-route、決定記録 Q3=A）。frame を top-level の 1 つへ、stack を
                // 初期化済みの top-level local の数へ、try handler を空へ切り詰める。block の中の
                // local と、`exit` の呼び出し途中の一時値・callee frame は残さない。`exit` までに
                // 実行した global・cell の書き換えと fuel は残す。CLI の VM REPL は `exit` で session
                // を終えるので、CLI の観測挙動は変わらない。
                self.commit_repl_stack_checkpoint();
                let initialized = self.repl_top_level_initialized;
                self.frames.truncate(1);
                if let Some(frame) = self.frames.first_mut() {
                    for cell in frame.locals_cells.iter_mut().skip(initialized) {
                        *cell = None;
                    }
                }
                self.stack.truncate(initialized);
                self.try_handlers.clear();
                Err(error)
            }
            Err(error) => {
                self.rollback_repl_chunk(checkpoint);
                Err(error)
            }
        })
    }

    /// フレーム実行ループ（共通エンジン）
    ///
    /// root frame から実行し、root の `ReturnValue` で戻り値を返す。root で命令が尽きた場合は
    /// `Value::Null` を返す。yield 可能点で yield したときも `Value::Null` で戻る（呼び出し側が
    /// `yield_for_*` を見る）。
    ///
    /// `map`・`filter`・`each` の callback も Rust の再帰ではなくこの同じループで回す
    /// （audit-vm-slice-fuel-b1）。[`CallbackState`] を積み、frame の数がその `wait_depth` に戻ったら
    /// [`Self::callback_step`] で次の段を進める。try/catch ハンドラもこのループ内で処理するため、
    /// callback の中の try/catch も同じ規則で動く。`join`・`contains`・`sort` の途中状態（[`BulkCall`]）が
    /// あれば、命令を進めずに chunk を 1 つずつ進める（audit-vm-slice-fuel-b2a）。error で戻るときは
    /// callback の状態と bulk の途中状態を捨てる。
    fn run_frames(&mut self) -> Result<Value, TsumugiError> {
        let result = self.run_frames_loop();
        if result.is_err() {
            self.callback_states.clear();
            self.bulk_call = None;
            // terminal の error では開いている block の scope の課金をすべて戻す（tree の `unwind_to`。
            // vm-parity-for-iter-peak-heap）。
            self.release_heap_scopes_to(0);
        }
        result
    }

    fn run_frames_loop(&mut self) -> Result<Value, TsumugiError> {
        loop {
            // bulk builtin の chunk の段（audit-vm-slice-fuel-b2a）。呼び出し元の命令を進めずに、段の前の
            // slice fuel の判定と chunk 1 つを進める（tree の `step_bulk_call` の 1 段）。
            if let Some(bulk) = &self.bulk_call {
                let bulk_line = bulk.line;
                match self.bulk_call_turn() {
                    Ok(true) => return Ok(Value::Null),
                    Ok(false) => {
                        self.arrival = crate::chunk::Arrival::Fallthrough;
                    }
                    Err(e) => self.recover_run_error(e, bulk_line)?,
                }
                continue;
            }
            // callback の状態の段（audit-vm-slice-fuel-b1）。呼び出し元の frame が最上位のあいだは、
            // 呼び出し元の命令を進めずに状態の段だけを進める（tree の `step_callback_call` の 1 段）。
            if let Some(state) = self.callback_states.last()
                && state.wait_depth == self.frames.len()
            {
                let callback_line = state.line;
                match self.callback_step() {
                    Ok(true) => return Ok(Value::Null),
                    Ok(false) => {
                        self.arrival = crate::chunk::Arrival::Fallthrough;
                    }
                    Err(e) => self.recover_run_error(e, callback_line)?,
                }
                continue;
            }
            // 命令ごとの共通処理は固定費を抑えるため、frame と行番号を 1 回で引き、`Result` を
            // 介さずに分岐する（fix-vm-heap-scope-charge-cost。判定の順と返す error は変えない）。
            let Some(frame) = self.frames.last() else {
                return Err(internal_error(0, "実行中のframeがありません"));
            };
            // instruction watchdog (W1) の比較用に、dispatch 前の frame 深さと ip を控える。
            let depth_before = self.frames.len();
            let ip_before = frame.ip;
            if frame.ip >= frame.chunk.code.len() {
                // フレームの命令が尽きた = 暗黙 null return
                if self.frames.len() <= 1 {
                    // compiler の出力は root の末尾に `BlockEnd` と `Return` を置くので、ここへは
                    // 届かない（root の末尾の判定はその `BlockEnd` の要素で 1 回だけ行う）。手で組んだ
                    // chunk でも、この位置に要素があればそれを判定する。
                    if self.yield_point_boundary(ip_before)? {
                        return Ok(Value::Null);
                    }
                    // トップレベルの命令が尽きた
                    break;
                }
                // ネストされた関数が暗黙 null return で終わった場合
                let f = self.take_frame(0)?;
                self.truncate_stack(f.base);
                // 暗黙 return 時にこのフレーム内の try ハンドラを除去する
                self.try_handlers
                    .retain(|h| h.frame_depth <= self.frames.len());
                self.stack.push(Value::Null);
                continue;
            }

            // 行番号表が命令列と対応していないChunkでもpanicさせない
            let Some(&line) = frame.chunk.lines.get(ip_before) else {
                return Err(internal_error(0, "命令に対応する行番号がありません"));
            };
            // yield 可能点（audit-vm-slice-fuel-a・audit-vm-block-end-boundary）。slice fuel と audit drain
            // queue の上限を、tree の `run_driver_inner` の周に当たる side table の要素で判定する（queue は
            // トップレベルの `Statement`・`BackEdge`・`BlockEnd` だけ。同じ要素で両方に当たれば slice fuel
            // が先）。yield するときは ip を進めずに戻り、resume はその要素から判定し直す。callback の本体の
            // 中でも同じく判定する（audit-vm-slice-fuel-b1。queue の上限は callback の外だけで判定し、前進は
            // callback の中でも立てる。audit-vm-slice-fuel-b2a）。
            // 判定する列が無い経路（slice fuel の上限・強制 yield フック・queue の計器のどれも無い）
            // では呼ばない（呼んでも `Ok(false)` を返すだけ。fix-vm-heap-scope-charge-cost）。
            if (self.slice_fuel_limit.is_some()
                || self.force_yield_every_boundary
                || self.audit_queue.is_some())
                && self.yield_point_boundary(ip_before)?
            {
                return Ok(Value::Null);
            }
            // 命令を取り出して ip を進める。命令は複製しない（fix-f1-at-09-cli-timeout）。
            // 値が `Copy` の小さい命令のうち、反復ごとに通るもの（block の scope の heap の frame の
            // 入口・出口、`Charge`、`LoadConst`、`Jump`・`Loop`・`JumpIfFalse`）は値だけを写してここで実行する
            // （`dispatch` の該当の腕と同じ処理。fix-vm-heap-scope-charge-cost の形を広げた）。
            // `dispatch` は腕の数だけ大きな stack frame を持つので、呼ばずに済む命令では呼ばない。
            // ほかの命令は frame の chunk を `Rc` で控えて参照で `dispatch` へ渡す（`dispatch` の中で
            // frame が積まれたり畳まれたりしても、控えた `Rc` が chunk を生かしておく）。
            let Some(frame) = self.frames.last_mut() else {
                return Err(internal_error(line, "実行中のframeがありません"));
            };
            frame.ip += 1;
            let fast = match frame.chunk.code.get(ip_before) {
                Some(OpCode::HeapFrameEnter(slots)) => FastOp::HeapFrameEnter(*slots),
                Some(OpCode::HeapFrameExit(count)) => FastOp::HeapFrameExit(*count),
                Some(OpCode::Charge(kind)) => FastOp::Charge(*kind),
                Some(OpCode::LoadConst(idx)) => FastOp::LoadConst(*idx),
                Some(OpCode::Jump(target)) => FastOp::Jump(*target),
                Some(OpCode::Loop(target)) => FastOp::Loop(*target),
                Some(OpCode::JumpIfFalse(target)) => FastOp::JumpIfFalse(*target),
                Some(_) => FastOp::Other(Rc::clone(&frame.chunk)),
                None => return Err(internal_error(0, "命令の参照が不正です")),
            };
            // 命令を 1 つ実行する（強制 yield フックの前進保証）。
            self.slice_progress = true;

            // fuel は論理課金点（Loop の back-edge・PrepareCall の直前の Charge と callback）でだけ課金する
            // （execution-control §14 F-1）。全命令ごとには、保留中の heap 超過を表に出す
            // 検査だけを行う。停止性は fuel ではなく instruction watchdog が担う（下記 (W1)、
            // および push_call_frame の (W2)）。
            let chunk = match fast {
                FastOp::Other(chunk) => chunk,
                fast => {
                    let result = match self.surface_pending_heap_stop(line) {
                        Err(heap_error) => Err(heap_error),
                        Ok(()) => match fast {
                            FastOp::HeapFrameEnter(slots) => self.enter_heap_scope(slots, line),
                            FastOp::HeapFrameExit(count) => self.exit_heap_scopes(count, line),
                            // `dispatch` の `Charge` の腕と同じ（種別の値だけを課金する。§4.1）。
                            FastOp::Charge(kind) => self.charge(kind, line),
                            // `dispatch` の `LoadConst` の腕は Str・List・Dict だけを `track_result` に
                            // 通し、ほかの値はそのまま積む。そのまま積む値はここで積み、Str・List・Dict は
                            // その腕をそのまま通す。
                            FastOp::LoadConst(idx) => match self.constant(idx, line) {
                                Err(error) => Err(error),
                                Ok(Value::Str(_) | Value::List(_) | Value::Dict(_)) => {
                                    self.dispatch(&OpCode::LoadConst(idx), line)
                                }
                                Ok(value) => {
                                    self.stack.push(value);
                                    Ok(())
                                }
                            },
                            // `dispatch` の `Jump`・`Loop` の腕と同じ（`Loop` 自体は課金しない）。
                            FastOp::Jump(target) | FastOp::Loop(target) => {
                                self.set_ip(target, line)
                            }
                            // `dispatch` の `JumpIfFalse` の腕と同じ。
                            FastOp::JumpIfFalse(target) => match self.pop(line) {
                                Err(error) => Err(error),
                                Ok(value) if !value.is_truthy() => self.set_ip(target, line),
                                Ok(_) => Ok(()),
                            },
                            // 上の腕で取り出すので届かない（panic させない）。
                            FastOp::Other(_) => {
                                Err(internal_error(line, "命令の取り出しが不正です"))
                            }
                        },
                    };
                    self.finish_instruction(result, line, depth_before, ip_before)?;
                    continue;
                }
            };
            let Some(instruction) = chunk.code.get(ip_before) else {
                return Err(internal_error(0, "命令の参照が不正です"));
            };
            let result = match self.surface_pending_heap_stop(line) {
                Err(heap_error) => Err(heap_error),
                Ok(()) => match instruction {
                    OpCode::ReturnValue => {
                        let return_value = self.pop(line)?;
                        let frame = self.take_frame(line)?;
                        self.truncate_stack(frame.base);
                        // return 時にこのフレーム内の try ハンドラを除去する
                        let current_depth = self.frames.len();
                        self.try_handlers.retain(|h| h.frame_depth <= current_depth);
                        if current_depth == 0 {
                            return Ok(return_value);
                        }
                        self.stack.push(return_value);
                        Ok(())
                    }
                    OpCode::Return => {
                        if self.frames.len() <= 1 {
                            return Ok(Value::Null);
                        }
                        // ネストされたフレーム内の Return（通常は起きないがガード）
                        let f = self.take_frame(line)?;
                        self.truncate_stack(f.base);
                        // return 時にこのフレーム内の try ハンドラを除去する
                        self.try_handlers
                            .retain(|h| h.frame_depth <= self.frames.len());
                        self.stack.push(Value::Null);
                        Ok(())
                    }
                    OpCode::SetupTry(catch_ip) => {
                        let catch_ip = *catch_ip;
                        let locals_count = self
                            .frames
                            .last()
                            .map(|frame| self.stack.len().saturating_sub(frame.base))
                            .unwrap_or(0);
                        self.try_handlers.push(TryHandler {
                            catch_ip,
                            stack_depth: self.stack.len(),
                            frame_depth: self.frames.len(),
                            locals_count,
                            heap_scope_depth: self.heap_scopes.len(),
                        });
                        Ok(())
                    }
                    OpCode::TeardownTry => {
                        self.try_handlers.pop();
                        Ok(())
                    }
                    OpCode::BreakOutsideLoop | OpCode::ContinueOutsideLoop => {
                        // tree は error を作る前に、この文を含む関数の Call frame を畳む
                        // （call trace にその関数の行が入らない）。トップレベル（frame 1 段）は畳まない。
                        if self.frames.len() > 1 {
                            let f = self.take_frame(line)?;
                            self.truncate_stack(f.base);
                            self.try_handlers
                                .retain(|h| h.frame_depth <= self.frames.len());
                        }
                        Err(if matches!(instruction, OpCode::BreakOutsideLoop) {
                            TsumugiError::break_outside_loop(line)
                        } else {
                            TsumugiError::continue_outside_loop(line)
                        })
                    }
                    _ => self.dispatch(instruction, line),
                },
            };
            self.finish_instruction(result, line, depth_before, ip_before)?;
        }
        Ok(Value::Null)
    }

    /// 1 つの命令の実行の後始末（[`Self::run_frames_loop`] の命令の周の後半）。error を try handler へ
    /// 渡し、直前の到着を記録し、instruction watchdog の (W1) を判定する。
    fn finish_instruction(
        &mut self,
        result: Result<(), TsumugiError>,
        line: usize,
        depth_before: usize,
        ip_before: usize,
    ) -> Result<(), TsumugiError> {
        match result {
            Err(e) => {
                self.recover_run_error(e, line)?;
                self.jumped = false;
            }
            // 直前の到着を記録する（audit-vm-slice-fuel-a）。例外の配送は上で書き換え済み。
            Ok(()) => {
                let jumped = self.jumped;
                self.jumped = false;
                self.arrival = if jumped && self.frames.len() == depth_before {
                    crate::chunk::Arrival::Jump(ip_before)
                } else {
                    crate::chunk::Arrival::Fallthrough
                };
            }
        }

        // (W1) 同じ frame のまま ip が dispatch 前以下になった（後退・停滞）。命令の種類は
        // 見ない（semantic-decisions §17.7）。frame 深さが変わった命令は (W2) か frame の
        // 減少なので、ここでは数えない。
        if self.frames.len() == depth_before
            && let Some(frame) = self.frames.last()
            && frame.ip <= ip_before
            && let Err(e) = self.watchdog_tick(line)
        {
            return Err(self.attach_trace(e));
        }
        Ok(())
    }

    /// 実行中の error を try handler へ渡す（[`Self::run_frames`] の命令と callback の状態の段で共有する）。
    ///
    /// catch 不能な terminal 信号（script から try/catch で捕捉できない）は、try handler を探さず
    /// そのまま伝播する（tree の handle_error と parity。判定は共有の `ErrorKind::is_uncatchable`）:
    /// - exit() の structured terminal（C7、REV-023）は CLI が Exited terminal へ写す
    /// - deadline 超過 / 協調 cancel（REV-015 Slice 4）は DeadlineExceeded / Cancelled へ
    /// - 予算超過（fuel / collection / string / source / heap / I-O。REV-015 E11）は
    ///   BudgetExceeded terminal へ写す。E11 で埋め込み API が BudgetExceeded を公開する
    ///   のに合わせ、budget 超過も catch 不能 terminal 信号として扱う。
    ///
    /// VM への deadline clock / cancel token 注入は Slice 6（VM parity）だが、写像は tree と共有の
    /// control_stop_to_error なので、防御的に catch 除外だけ揃えておく。handler が無ければ trace を
    /// 付けた `Err` を返す。handler へ着いたら、その handler より深い frame と、その frame の中で
    /// 始まった（`wait_depth` が handler の深さ以上の）callback の状態を畳む（部分結果を捨てる。
    /// audit-vm-slice-fuel-b1。callback の中の handler はその callback の状態を残し、callback の外の
    /// handler は呼び出しごと畳む）。
    fn recover_run_error(&mut self, e: TsumugiError, line: usize) -> Result<(), TsumugiError> {
        // bulk builtin の途中状態は、chunk の途中の error で捨てる（捕まえる・捕まえないによらない。
        // audit-vm-slice-fuel-b2a）。評価済みの引数は handler の stack の深さへの巻き戻しで捨てる。
        self.bulk_call = None;
        if crate::error::ErrorKind::is_uncatchable(e.kind()) {
            return Err(self.attach_trace(e));
        }
        let Some(handler) = self.try_handlers.pop() else {
            return Err(self.attach_trace(e));
        };
        // フレームを巻き戻す。try の本体の frame とその中で開いた block の scope の課金を戻す
        // （tree の `handle_error` が try frame までの frame と try の本体の課金を戻すのと同じ）。
        self.frames.truncate(handler.frame_depth);
        self.release_heap_scopes_to(handler.heap_scope_depth);
        // handler の frame とそれより浅い frame で始まった呼び出しの状態だけを残す。
        while self
            .callback_states
            .last()
            .is_some_and(|state| state.wait_depth >= handler.frame_depth)
        {
            self.callback_states.pop();
        }
        // try開始時から有効だったslotのcell昇格は維持し、try内で
        // 追加されたlocalのcell対応だけを破棄してcatch slotとの衝突を防ぐ。
        if let Some(frame) = self.frames.last_mut() {
            frame.locals_cells.truncate(handler.locals_count);
        }
        // スタックを巻き戻す
        self.truncate_stack(handler.stack_depth);
        // 構造化エラーをスタックに積む
        let error_value = Value::Error {
            error_type: e.error_type().to_string(),
            message: e.message().to_string(),
            line: e.line(),
        };
        self.stack.push(error_value);
        // catch の本体の frame を開き、error の変数を束縛する（tree の `handle_error` と同じ順・同じ行:
        // continuation frame（slot 1）→ 変数の binding。超過は catch 不能の terminal）。
        // 変数の名前と slot は catch の先頭の `HeapBinding` が持つ（compiler が必ず置く）。配送がここで
        // 実行し、飛び先をその次にする。
        let err_line = e.line();
        let catch_binding =
            self.frames
                .last()
                .and_then(|frame| match frame.chunk.code.get(handler.catch_ip) {
                    Some(OpCode::HeapBinding(name, slot, previous)) => {
                        Some((name.clone(), *slot, *previous))
                    }
                    _ => None,
                });
        let mut catch_ip = handler.catch_ip;
        if let Err(heap_error) = self.enter_heap_scope(1, err_line) {
            return Err(self.attach_trace(heap_error));
        }
        if let Some((name, slot, previous)) = catch_binding {
            if let Err(heap_error) = self.charge_heap_binding(&name, slot, previous, err_line) {
                return Err(self.attach_trace(heap_error));
            }
            catch_ip += 1;
        }
        // catch ブロックへジャンプ
        self.set_ip(catch_ip, line)?;
        self.jumped = false;
        self.arrival = crate::chunk::Arrival::Exception;
        Ok(())
    }

    /// `map`・`filter`・`each` の呼び出しを始める（audit-vm-slice-fuel-b1）。arity と第 1 引数の型を
    /// 検査し、要素ループの状態を積む（結果はまだ operand stack に積まない）。以降の段は
    /// [`Self::callback_step`] が進める。
    fn begin_callback_builtin(
        &mut self,
        builtin: CallbackBuiltin,
        args: Vec<Value>,
        line: usize,
    ) -> Result<(), TsumugiError> {
        let name = builtin.name();
        crate::builtin_core::check_arity(name, &args, 2, line)?;
        let mut args = args.into_iter();
        let (Some(list_value), Some(func)) = (args.next(), args.next()) else {
            return Err(internal_error(line, "callback の引数が足りません"));
        };
        let Value::List(list) = list_value else {
            return Err(TsumugiError::builtin_arg_type(
                line,
                name,
                1,
                "List",
                &list_value,
            ));
        };
        let wait_depth = self.frames.len();
        debug_assert!(
            self.callback_states
                .last()
                .is_none_or(|state| state.wait_depth < wait_depth)
        );
        self.callback_states.push(CallbackState {
            builtin,
            list,
            func,
            index: 0,
            result: Vec::new(),
            item: None,
            line,
            wait_depth,
            running: false,
        });
        debug_assert!(self.callback_states.len() <= self.frames.len());
        Ok(())
    }

    /// 最上位の callback の状態を 1 段進める（audit-vm-slice-fuel-b1。tree の `step_callback_call` の
    /// 1 段）。呼び出し元の frame が最上位のときだけ呼ぶ。
    ///
    /// 段の前で slice fuel を判定する（[`Self::callback_yield_boundary`]）。位置は、状態を作った後
    /// （要素 0 の呼び出しか完了の前）、callback から戻った後（部分結果へ入れる前）、部分結果へ入れた後
    /// （次の要素の呼び出しか完了の前）である。yield したら段を進めずに `Ok(true)` を返し、resume は
    /// 同じ段から判定し直す。課金（要素の走査 1・invocation 1・`Value::new_list`・`check_collection`・
    /// `check_elements_depth`）の種類・量・順と error の種類・位置は、再帰で回していたときの
    /// `call_fn_value` と dispatch の腕のままである。
    fn callback_step(&mut self) -> Result<bool, TsumugiError> {
        if self.callback_yield_boundary()? {
            return Ok(true);
        }
        let Some(state) = self.callback_states.last_mut() else {
            return Err(internal_error(0, "callback の状態がありません"));
        };
        let line = state.line;
        let builtin = state.builtin;
        if state.running {
            // callback の戻り値を受け取った: 部分結果へ入れて次の要素へ進む。
            state.running = false;
            state.index += 1;
            let item = state.item.take();
            let len = state.result.len();
            let value = self.pop(line)?;
            let keep = match builtin {
                CallbackBuiltin::Map => Some(value),
                CallbackBuiltin::Filter => {
                    if value.is_truthy() {
                        item
                    } else {
                        None
                    }
                }
                CallbackBuiltin::Each => None,
            };
            if let Some(keep) = keep {
                self.check_collection(len.saturating_add(1), line)?;
                if let Some(state) = self.callback_states.last_mut() {
                    state.result.push(keep);
                }
            }
            return Ok(false);
        }
        if state.index >= state.list.len() {
            // 全要素の後: 結果を組み立てて呼び出し元の operand stack へ積む。
            let Some(state) = self.callback_states.pop() else {
                return Err(internal_error(line, "callback の状態がありません"));
            };
            let value = match builtin {
                CallbackBuiltin::Map => {
                    Value::check_elements_depth(state.result.iter(), line)?;
                    self.new_list_value(state.result, line)?
                }
                CallbackBuiltin::Filter => self.new_list_value(state.result, line)?,
                CallbackBuiltin::Each => Value::Null,
            };
            self.stack.push(value);
            return Ok(false);
        }
        // 要素 i の callback 呼び出し。
        let item = state.list[state.index].clone();
        let func = state.func.clone();
        state.running = true;
        if builtin == CallbackBuiltin::Filter {
            state.item = Some(item.clone());
        }
        self.call_fn_value(builtin.name(), func, item, line)?;
        Ok(false)
    }

    /// callback の状態の段の前の slice fuel の判定（audit-vm-slice-fuel-b1。bulk builtin の chunk の段の前も
    /// 同じ判定を使う。audit-vm-slice-fuel-b2a）。判定と前進の規則は
    /// [`Self::yield_point_boundary`] の slice fuel と同じで、queue の上限は判定しない（tree の式 frame の
    /// 周と同じく `!in_driver_call()` ではないため）。resume の直後の段では、slice を張り直し前進が偽
    /// なので yield しない。
    fn callback_yield_boundary(&mut self) -> Result<bool, TsumugiError> {
        if self.slice_fuel_limit.is_none() && !self.force_yield_every_boundary {
            return Ok(false);
        }
        let forced = self.force_yield_every_boundary && self.slice_progress;
        if self.slice_fuel.exhausted(self.budget.committed_fuel()) || forced {
            self.record_boundary_yield(crate::audit::AuditYieldReason::SliceFuelExhausted, None)?;
            self.yield_for_slice_fuel = true;
            return Ok(true);
        }
        self.slice_progress = true;
        Ok(false)
    }

    /// 今 dispatch している `CallBuiltin` を、chunk 境界を yield 可能点にして段階実行するか
    /// （audit-vm-slice-fuel-b2a）。slice fuel・強制 yield フックのある実行で、compiler が印を置いた
    /// （tree が式 frame で進める）`join`・`contains`・`sort` の呼び出しだけが真。それ以外は今までどおり
    /// 1 回の命令の中で完了まで回す（列を引かない）。
    fn bulk_yields_here(&self, name: &str) -> bool {
        if self.slice_fuel_limit.is_none() && !self.force_yield_every_boundary {
            return false;
        }
        if !crate::builtin_core::is_bulk_builtin(name) {
            return false;
        }
        // dispatch の前に ip を 1 つ進めているので、`CallBuiltin` の ip はその 1 つ前。
        self.frames.last().is_some_and(|frame| {
            frame.ip.checked_sub(1).is_some_and(|ip| {
                frame
                    .chunk
                    .is_bulk_yield_call(ip, |name| self.globals.contains_key(name))
            })
        })
    }

    /// `join`・`contains`・`sort` の呼び出しを始める（audit-vm-slice-fuel-b2a。tree の dispatch の段）。
    /// 評価済みの引数を operand stack に残したまま状態を作り、同じ段で最初の chunk を進める。完了しなければ
    /// 状態を [`Self::bulk_call`] に残し、以降の段は [`Self::bulk_call_turn`] が進める。
    fn begin_bulk_call(
        &mut self,
        name: &str,
        arg_count: usize,
        line: usize,
    ) -> Result<(), TsumugiError> {
        debug_assert!(self.bulk_call.is_none());
        let start = self.stack.len() - arg_count;
        let revision = self.language_revision();
        // Str の引数の走査の fuel（`join` の区切り・Str の `contains`）は呼び出しの最初の段で 1 回だけ
        // 払う（fuel-bulk-charge-b。同期経路の `exec_builtin` と同じ共有 helper）。
        crate::builtin_core::charge_str_scan(name, &self.stack[start..], &mut self.budget)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        let state = crate::builtin_core::bulk_start(name, &self.stack[start..], revision, line)?;
        self.bulk_call = Some(BulkCall {
            state,
            arg_count,
            line,
        });
        self.bulk_call_step()
    }

    /// bulk の途中状態の段（audit-vm-slice-fuel-b2a）。段の前で slice fuel を判定し（tree の式 frame の周の
    /// 先頭と同じく、queue の上限は判定せず `audit_queue_progress` も立てない）、yield しなければ chunk を
    /// 1 つ進める。yield したら `Ok(true)` を返し、resume は同じ状態から判定し直す（slice を張り直し前進が
    /// 偽なので yield せずに chunk を進める）。
    fn bulk_call_turn(&mut self) -> Result<bool, TsumugiError> {
        if self.callback_yield_boundary()? {
            return Ok(true);
        }
        self.bulk_call_step()?;
        Ok(false)
    }

    /// chunk を 1 つ進める。完了したら、今までの 1 回の命令の中の経路（`exec_builtin`）と同じく結果を
    /// `track_result` してから引数を捨て、結果を operand stack へ積む。課金の種類・量・順と error の種類・
    /// 位置は、完了まで回す wrapper と同じ [`crate::builtin_core::bulk_step`] の列のまま。
    fn bulk_call_step(&mut self) -> Result<(), TsumugiError> {
        let Some(bulk) = self.bulk_call.as_mut() else {
            return Err(internal_error(0, "bulk の状態がありません"));
        };
        let line = bulk.line;
        let step = crate::builtin_core::bulk_step(&mut bulk.state, &mut self.budget);
        let value = match step {
            Ok(crate::builtin_core::BulkStep::Continue) => return Ok(()),
            Ok(crate::builtin_core::BulkStep::Done(value)) => value,
            Err(error) => {
                self.bulk_call = None;
                return Err(error);
            }
        };
        let Some(bulk) = self.bulk_call.take() else {
            return Err(internal_error(line, "bulk の状態がありません"));
        };
        let tracked = self
            .budget
            .track_result(value, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        drop(bulk.state);
        let start = self
            .stack
            .len()
            .checked_sub(bulk.arg_count)
            .ok_or_else(|| internal_error(line, "bulk の引数が operand stack にありません"))?;
        self.truncate_stack(start);
        self.stack.push(tracked);
        Ok(())
    }

    /// 部分結果から List を作る（`map`・`filter` の完了の課金）。
    fn new_list_value(&mut self, items: Vec<Value>, line: usize) -> Result<Value, TsumugiError> {
        Value::new_list(items, &mut self.budget, ExecutionPhase::Run).map_err(|stop| {
            Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
        })
    }

    /// 保留中の heap 超過を表に出す（REV-015 PR-d）。全命令の dispatch 前に呼ぶ。
    ///
    /// rollback journal entry の heap 課金は infallible な checkpoint 経路で起き、超過は
    /// `pending_heap_stop` に退避される。fuel を課金しない命令でも次の命令で必ず表に出す。
    fn surface_pending_heap_stop(&mut self, line: usize) -> Result<(), TsumugiError> {
        // 保留が無い（ほとんどの命令）ときは大きな `ControlStop` を `take` で動かさずに返す
        // （fix-vm-heap-scope-charge-cost）。
        if self.pending_heap_stop.is_none() {
            return Ok(());
        }
        match self.pending_heap_stop.take() {
            Some(stop) => Err(Self::control_stop_to_error(
                &self.budget,
                &self.last_budget_resource,
                stop,
                line,
            )),
            None => Ok(()),
        }
    }

    /// instruction watchdog の上限（`total_fuel × 2 + 16`、saturating）。
    ///
    /// 正規 compiler 出力では tick 数が「fuel 課金数 + root frame 数」を超えないため、常に fuel の
    /// 上限が先に効く。現在の `total_fuel` から毎回計算し、`set_max_steps` や REPL の再設定に追従する。
    fn watchdog_limit(&self) -> u64 {
        self.budget
            .total_fuel()
            .saturating_mul(2)
            .saturating_add(16)
    }

    /// instruction watchdog を 1 進める。上限を超えたら fuel の上限到達と同じ `limit` terminal
    /// （catch 不可）にする（semantic-decisions §17.7.5）。
    fn watchdog_tick(&mut self, line: usize) -> Result<(), TsumugiError> {
        self.watchdog_ticks = self.watchdog_ticks.saturating_add(1);
        if self.watchdog_ticks > self.watchdog_limit() {
            return Err(TsumugiError::step_limit(line, self.budget.total_fuel()));
        }
        Ok(())
    }

    /// call frame を積む唯一の経路。(W2) として watchdog を 1 進めてから積み、self-binding と引数の
    /// cell を課金する（[`Self::charge_call_bindings`]。vm-parity-binding-slot-heap）。
    fn push_call_frame(
        &mut self,
        frame: CallFrame,
        name: &str,
        params: &[String],
        line: usize,
    ) -> Result<(), TsumugiError> {
        self.watchdog_tick(line)?;
        self.frames.push(frame);
        self.charge_call_bindings(name, params, line)
    }

    /// これまでの instruction watchdog の tick 数（テスト・診断用。fuel とは別の内部カウンタ）。
    pub fn watchdog_ticks(&self) -> u64 {
        self.watchdog_ticks
    }

    /// ステップ（fuel）を [`FuelSchedule`] の種別の値で課金し、上限チェックする（REV-015 Slice 1・F-2b）。
    ///
    /// 課金点は tree と同じで、compiler が出す `Charge`（statement・expression・operation・invocation・
    /// loop iteration）と、builtin の実行が直接課金する callback の invocation（`call_fn_value`、F-2b Q5 = A）・
    /// host call attempt（`exec_builtin` と `Print`）。execution-control §14 F-1・F-2b・F-2c。
    fn charge(&mut self, kind: ChargeKind, line: usize) -> Result<(), TsumugiError> {
        self.surface_pending_heap_stop(line)?;
        self.budget
            .charge_fuel(FuelSchedule::cost(kind), ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })
    }

    /// collection 要素数の per-item 検査（REV-015 Slice 1）。
    fn check_collection(&mut self, size: usize, line: usize) -> Result<(), TsumugiError> {
        self.budget
            .check_collection_elements(size as u64, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })
    }

    /// budget の [`ControlStop`] を既存の [`TsumugiError`] へ写像する（Slice 1/2 互換）。
    /// 実体は tree/VM 共有の [`crate::budget::control_stop_to_error`]。
    ///
    /// Slice 1/2 で発生し得るのは fuel（= step）・collection・string 超過。cancel /
    /// deadline は ledger の charge 経路にまだ配線しておらず（Slice 4）、
    /// 到達した場合も安全側で step 上限として扱う。
    ///
    /// 監査（§7.2、audit-vm-triple-b）: 畳む前の細粒度 resource を `last` へ退避する（tree の
    /// `Evaluator::control_stop_to_error` と同じ）。
    fn control_stop_to_error(
        budget: &BudgetLedger,
        last: &std::cell::Cell<Option<crate::budget::BudgetResource>>,
        stop: ControlStop,
        line: usize,
    ) -> TsumugiError {
        if let ControlStop::BudgetExceeded(exceeded) = &stop {
            last.set(Some(exceeded.resource));
        }
        crate::budget::control_stop_to_error(stop, budget.usage().committed.fuel, line)
    }

    // --- 内部不変条件の検査（AUD-023） ---
    //
    // 公開APIは `Vm::new` / `Vm::run_repl_chunk` で任意の `Chunk` を受け取れるため、
    // compiler が生成しない命令列でも panic せず internal error を返す。

    /// 実行中のframeを取得する
    fn frame(&self, line: usize) -> Result<&CallFrame, TsumugiError> {
        self.frames
            .last()
            .ok_or_else(|| internal_error(line, "実行中のframeがありません"))
    }

    /// 実行中のframeを可変で取得する
    fn frame_mut(&mut self, line: usize) -> Result<&mut CallFrame, TsumugiError> {
        self.frames
            .last_mut()
            .ok_or_else(|| internal_error(line, "実行中のframeがありません"))
    }

    /// 現在のframeを取り出す（return・暗黙returnでの復帰用）
    fn take_frame(&mut self, line: usize) -> Result<CallFrame, TsumugiError> {
        let frame = self
            .frames
            .pop()
            .ok_or_else(|| internal_error(line, "戻り先のframeがありません"))?;
        // 畳んだ call frame の中で開いていた block の scope の課金を戻す（`return`・暗黙の return。
        // tree の `unwind_to` が関数の活性の frame を畳むのと同じ。vm-parity-for-iter-peak-heap）。
        let depth = self.frames.len();
        let keep = self
            .heap_scopes
            .iter()
            .position(|scope| scope.call_depth > depth)
            .unwrap_or(self.heap_scopes.len());
        self.release_heap_scopes_to(keep);
        Ok(frame)
    }

    /// 開いている block の scope の heap 課金の frame を `len` 個まで畳み、continuation frame と
    /// binding の課金を戻す（vm-parity-for-iter-peak-heap）。すでに `len` 以下なら何もしない。
    fn release_heap_scopes_to(&mut self, len: usize) {
        while self.heap_scopes.len() > len {
            if let Some(scope) = self.heap_scopes.pop() {
                self.release_heap_scope(scope);
            }
        }
    }

    /// 1 つの frame の課金を戻す。tree の `pop_frame` と同じく frame の課金を先に、scope の中の
    /// binding（`truncate_scopes` で落ちる cell）を後に戻す。
    fn release_heap_scope(&mut self, scope: HeapScope) {
        if scope.call_unit {
            self.heap_call_units = self.heap_call_units.saturating_sub(1);
        }
        self.budget.release_heap(scope.frame_bytes);
        // binding の無い frame（本体に `let` の無い block）は走査しない（fix-vm-heap-scope-charge-cost）。
        if scope.bindings.is_empty() {
            return;
        }
        for at in scope.bindings {
            if let Some(charged) = self.binding_charged.get_mut(at)
                && std::mem::take(charged)
            {
                self.budget
                    .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            }
        }
    }

    /// 最も内側から `count` 個の block の scope の frame を閉じる（`HeapFrameExit`）。
    fn exit_heap_scopes(&mut self, count: usize, line: usize) -> Result<(), TsumugiError> {
        let Some(len) = self.heap_scopes.len().checked_sub(count) else {
            return Err(internal_error(
                line,
                "閉じる block の scope の frame がありません",
            ));
        };
        self.release_heap_scopes_to(len);
        Ok(())
    }

    /// block の scope の frame を開き、continuation frame を課金する（`HeapFrameEnter`・catch の入口）。
    fn enter_heap_scope(&mut self, slots: usize, line: usize) -> Result<(), TsumugiError> {
        let bytes = crate::budget::heap_size::continuation_frame(slots as u64);
        self.budget
            .charge_heap(bytes, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        self.heap_scopes.push(HeapScope {
            call_depth: self.frames.len(),
            frame_bytes: bytes,
            bindings: Vec::new(),
            call_unit: false,
        });
        Ok(())
    }

    /// 関数の呼び出しの入口で、積んだ call frame の呼び出しの単位の frame を開き、tree の
    /// `bind_user_call` と同じ順に、(1) 定義の時点の捕捉の名前の rollback journal entry だけ、(2) self-binding
    /// （名前付きの関数だけ）、(3) 引数の、それぞれ cell の 32 を先に、REPL・`ExecutionContext` の journal を
    /// 張っている間は鍵 `(呼び出しの scope の番号, 名前)` が未記録なら entry（48）を後に課金する
    /// （vm-parity-binding-slot-heap・vm-parity-binding-journal-heap）。同じ名前の前の binding（self-binding と
    /// 同じ名前の引数、重複した引数の名前）は、tree の `Env::set` と同じく新しい課金の後に戻す。前の binding は
    /// compiler が決めた積んだ call frame の本体の chunk の [`crate::chunk::Chunk::same_name_params`]（slot の
    /// 昇順。置き場所は判断役が選択（issue #628）Q1=A）を先頭から 1 つずつ進めて引き、
    /// 実行時に名前の文字列を比べず探索もしない（引数 1 つあたりの処理は定数。issue #618 の疑い 2、
    /// 判断役が選択（PR #620）の Q1=A、kamonabe の回答（要確認 6: A））。(1) の名前は、積んだ call frame の
    /// 捕捉の集合（[`CallFrame::captured`]）の印の立った添字で本体の chunk の
    /// [`crate::chunk::Chunk::capture_names`] を引く（名前を比べない。鍵の問い合わせは名前 1 つあたり hash の
    /// 集合への 1 回。判断役が選択（PR #631）Q2=A）。超過のときは、それまでに課金した 32 を戻し、積んだ call
    /// frame を外して呼び出しの line で失敗する（tree は呼び出しを始めずに失敗する）。それまでに課金した entry
    /// と記録した鍵は submission の終わりまで残す（tree の journal と同じ）。
    fn charge_call_bindings(
        &mut self,
        name: &str,
        params: &[String],
        line: usize,
    ) -> Result<(), TsumugiError> {
        let arity = params.len();
        self.heap_scopes.push(HeapScope {
            call_depth: self.frames.len(),
            frame_bytes: 0,
            bindings: Vec::with_capacity(arity + 1),
            call_unit: true,
        });
        self.heap_call_units += 1;
        let base = self.frames.last().map_or(0, |frame| frame.base);
        // 本体の chunk と捕捉の集合の参照を 1 つずつ増やすだけ（O(1)）。列の要素は写さない。
        let body = self.frames.last().map(|frame| Rc::clone(&frame.chunk));
        let captured = self.frames.last().map(|frame| Rc::clone(&frame.captured));
        let same_name_params: &[(usize, usize)] =
            body.as_deref().map_or(&[], |chunk| &chunk.same_name_params);
        // tree の呼び出しの scope の番号（積んだ call frame と呼び出しの単位の frame を開いた後）。
        let scope_index =
            self.frames.len().saturating_sub(1) + self.heap_scopes.len() - self.heap_call_units;
        let journaling = self.repl_stack_checkpoint.is_some();
        // (1) 定義の時点の捕捉の名前（tree の `set_shared`）。cell は作らず entry だけ。
        if journaling && let (Some(body), Some(captured)) = (body.as_deref(), captured.as_deref()) {
            for &index in captured {
                let Some(captured_name) = body.capture_name(index as usize) else {
                    let error =
                        internal_error(line, "捕捉の名前の集合が本体の名前の列と揃いません");
                    self.abort_call_bindings();
                    return Err(error);
                };
                if let Err(stop) = self.charge_scope_entry(scope_index, captured_name) {
                    return Err(self.fail_call_bindings(stop, line));
                }
            }
        }
        // binding の並び: 名前付きの関数は self-binding（slot 0）と引数（slot 1 から）、lambda は引数だけ
        // （lambda の slot 0 は値の slot で、tree は binding を作らない）。
        let first = usize::from(name == "<lambda>");
        let mut pairs = same_name_params.iter().peekable();
        for slot in first..=arity {
            if let Err(stop) = self
                .budget
                .charge_heap(crate::budget::heap_size::CAPTURED_CELL, ExecutionPhase::Run)
            {
                return Err(self.fail_call_bindings(stop, line));
            }
            if journaling {
                let binding_name = if slot == 0 {
                    Some(name)
                } else {
                    params.get(slot - 1).map(String::as_str)
                };
                let charged = match binding_name {
                    Some(binding_name) => self.charge_scope_entry(scope_index, binding_name),
                    None => Ok(()),
                };
                if let Err(stop) = charged {
                    // tree の `Env::set` は作った cell を捨てる（32 が戻る）。
                    self.budget
                        .release_heap(crate::budget::heap_size::CAPTURED_CELL);
                    return Err(self.fail_call_bindings(stop, line));
                }
            }
            let at = base.saturating_add(slot);
            self.mark_binding_charged(at);
            if let Some(scope) = self.heap_scopes.last_mut() {
                scope.bindings.push(at);
            }
            // 同じ名前の前の binding（self-binding か前の引数）の 32 を戻す。
            if let Some(&(_, previous)) = pairs.next_if(|&&(pair_slot, _)| pair_slot == slot)
                && let Some(charged) = self.binding_charged.get_mut(base.saturating_add(previous))
                && std::mem::take(charged)
            {
                self.budget
                    .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            }
        }
        Ok(())
    }

    /// 呼び出しの入口の課金を途中でやめる: 呼び出しの単位の frame の 32 を戻し、積んだ call frame を外す。
    fn abort_call_bindings(&mut self) {
        let keep = self.heap_scopes.len().saturating_sub(1);
        self.release_heap_scopes_to(keep);
        self.frames.pop();
    }

    /// 呼び出しの入口の課金の超過: [`Self::abort_call_bindings`] の後に、呼び出しの line の error を返す。
    fn fail_call_bindings(&mut self, stop: ControlStop, line: usize) -> TsumugiError {
        let error =
            Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line);
        self.abort_call_bindings();
        error
    }

    /// REPL・`ExecutionContext` の journal を張っている間、鍵 `(tree の scope の番号, 名前)` がその submission で
    /// まだ記録されていなければ rollback journal entry（§5.1 の 48）を課金して鍵を記録する（tree の
    /// `Env::journal_scope_entry` と同じ。issue #599 の Q1=A、vm-parity-binding-journal-heap）。課金した entry は
    /// [`ReplStackCheckpoint::entry_tokens`] に積み、commit・rollback でほかの entry と一緒に戻す。超過のときは
    /// 鍵を記録せずに返す。journal を張っていなければ何もしない（鍵の問い合わせもしない）。
    fn charge_scope_entry(&mut self, scope_index: usize, name: &str) -> Result<(), ControlStop> {
        let Some(checkpoint) = self.repl_stack_checkpoint.as_ref() else {
            return Ok(());
        };
        let key = (scope_index, name.to_string());
        if checkpoint.scope_entry_keys.contains(&key) {
            return Ok(());
        }
        let token = Value::new_heap_token(
            crate::budget::heap_size::rollback_journal_entry(0),
            &self.budget.heap_handle(),
            ExecutionPhase::Run,
        )?;
        if let Some(checkpoint) = self.repl_stack_checkpoint.as_mut() {
            checkpoint.scope_entry_keys.insert(key);
            checkpoint.entry_tokens.push(token);
        }
        Ok(())
    }

    /// 最も内側の frame に binding の課金を足す（`HeapBinding`・catch の変数）。
    ///
    /// tree の `Env::set` と同じく、cell の 32 を先に課金し、REPL・`ExecutionContext` の journal を
    /// 張っている間は鍵 `(tree の scope の番号, 名前)` がまだ記録されていなければ rollback journal
    /// entry（48）を後に課金する（issue #599 の Q1=A）。entry の課金で上限を超えたら、先に課金した 32 を
    /// 戻し、鍵を記録せずにこの命令の line で失敗する（tree は作った cell を捨てる）。
    fn charge_heap_binding(
        &mut self,
        name: &str,
        slot: usize,
        previous: Option<usize>,
        line: usize,
    ) -> Result<(), TsumugiError> {
        if self.heap_scopes.is_empty() {
            return Err(internal_error(
                line,
                "binding の課金を持つ frame がありません",
            ));
        }
        self.budget
            .charge_heap(crate::budget::heap_size::CAPTURED_CELL, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        // tree の `Env.scopes` の絶対の位置: global が 0、関数の呼び出しごとに 1、block の frame ごとに 1
        // （呼び出しの単位の frame は call frame で数えているので除く）。
        let scope_index =
            self.frames.len().saturating_sub(1) + self.heap_scopes.len() - self.heap_call_units;
        // 関数の本体の直下の binding も同じ鍵の式で entry を課金する（本体の直下の除外は
        // vm-parity-binding-journal-heap で外した。tree は呼び出しの scope の番号の鍵で課金する）。
        if let Err(stop) = self.charge_scope_entry(scope_index, name) {
            self.budget
                .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            return Err(Self::control_stop_to_error(
                &self.budget,
                &self.last_budget_resource,
                stop,
                line,
            ));
        }
        // 同じ frame の中の同じ名前の再宣言（`let`・block の中の `fn`）: tree の `Env::set` は新しい cell を
        // 課金した後に、同じ scope の古い cell を `insert` で置き換え、捕捉されていなければ古い 32 をその場で
        // 戻す。VM も新しい課金（cell と journal entry）の後に、compiler が静的に見つけた前の宣言の slot
        // （`previous`）の課金が残っていれば戻す（判断役が選択（PR #607）、2 つの Q1=A）。cell へ昇格済みの
        // binding は課金が cell へ移っていて残っておらず、cell の寿命のまま変えない。
        let base = self.frames.last().map_or(0, |frame| frame.base);
        let at = base.saturating_add(slot);
        self.mark_binding_charged(at);
        if let Some(scope) = self.heap_scopes.last_mut() {
            scope.bindings.push(at);
        }
        if let Some(previous) = previous
            && let Some(charged) = self.binding_charged.get_mut(base.saturating_add(previous))
            && std::mem::take(charged)
        {
            self.budget
                .release_heap(crate::budget::heap_size::CAPTURED_CELL);
        }
        Ok(())
    }

    /// `MakeClosure` で、作る closure の定義の時点の捕捉の名前の集合を選ぶ（vm-parity-binding-journal-heap、
    /// 判断役が選択（PR #631）Q1=A・Q3=A、issue #633 の Q2=A、PR #634 の Q1=A）。tree の
    /// `capture_referenced(referenced_names(body))` が、定義の時点で `visible_scopes` に cell のある名前を捕捉
    /// するのと同じ集合を、本体の chunk の [`crate::chunk::Chunk::capture_names`] の要素ごとに (a) compiler の
    /// 印（外側の関数の local に解決できる）、(b) 今の call frame の集合（[`CallFrame::captured`]。添字の昇順で
    /// 重複が無い）に親の添字があるかの二分探索、(c) `globals` の登録の順に見て、捕捉した要素の添字の昇順の
    /// 列として作る。名前どうしを比べない: (b) は整数の比較で要素 1 つあたり高々 ⌈log2(k+1)⌉ 回（k は今の
    /// 集合の長さで、header に 16 × k で課金されるので `max_live_heap_bytes` ÷ 16 以下）、(c) は `globals` の
    /// hash の表への問い合わせ 1 回。journal を張っていないときは空の集合を返す（呼び出しの入口でも課金
    /// しない）。名前表の範囲の外は内部エラーにする（panic しない）。
    fn select_captured_names(&self, chunk: &Chunk, line: usize) -> Result<Rc<[u32]>, TsumugiError> {
        if self.repl_stack_checkpoint.is_none() || chunk.capture_names.is_empty() {
            return Ok(Rc::from(Vec::new()));
        }
        let outer = &self.frame(line)?.captured;
        let mut taken = Vec::new();
        for (index, entry) in chunk.capture_names.iter().enumerate() {
            let by_outer = entry
                .parent
                .is_some_and(|parent| outer.binary_search(&parent).is_ok());
            let captured = entry.outer_local
                || by_outer
                || self.globals.contains_key(
                    chunk.capture_name(index).ok_or_else(|| {
                        internal_error(line, "捕捉の名前の番号が名前表の範囲外です")
                    })?,
                );
            if captured {
                taken.push(index as u32);
            }
        }
        Ok(Rc::from(taken))
    }

    /// 今の call frame の `slot` の binding の課金を取り除いて戻す（cell へ昇格するとき。cell が同じ
    /// 32 を課金するので、二重に数えない）。課金が残っていない slot は何もしない。REPL の入力の開始時点に
    /// あったトップレベルの binding なら、rollback で課金し直すために位置を journal に記録する
    /// （vm-parity-binding-slot-heap）。
    fn take_heap_binding(&mut self, slot: usize) {
        let base = self.frames.last().map_or(0, |frame| frame.base);
        let at = base.saturating_add(slot);
        if let Some(charged) = self.binding_charged.get_mut(at)
            && std::mem::take(charged)
        {
            self.budget
                .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            let top_level = self.frames.len() == 1;
            if top_level
                && let Some(checkpoint) = self.repl_stack_checkpoint.as_mut()
                && at < checkpoint.stack_len
            {
                checkpoint.promoted_globals.push(at);
            }
        }
    }

    /// 命令ポインタを移動する
    fn set_ip(&mut self, target: usize, line: usize) -> Result<(), TsumugiError> {
        self.frame_mut(line)?.ip = target;
        // 飛んだ（飛び先が次の命令と同じ位置でも飛び元として数える。audit-vm-slice-fuel-a）。
        self.jumped = true;
        Ok(())
    }

    /// 定数表から値を取り出す
    fn constant(&self, index: usize, line: usize) -> Result<Value, TsumugiError> {
        self.frame(line)?
            .chunk
            .constants
            .get(index)
            .cloned()
            .ok_or_else(|| internal_error(line, format!("定数表の参照が不正です: {}", index)))
    }

    /// upvalueのセルを取り出す
    fn upvalue_cell(&self, index: usize, line: usize) -> Result<SharedValue, TsumugiError> {
        self.frame(line)?
            .upvalues
            .get(index)
            .map(Rc::clone)
            .ok_or_else(|| internal_error(line, format!("upvalueの参照が不正です: {}", index)))
    }

    /// local slotに対応するstack位置を検査付きで求める
    fn local_stack_index(
        &self,
        base: usize,
        slot: usize,
        line: usize,
    ) -> Result<usize, TsumugiError> {
        let at = base
            .checked_add(slot)
            .ok_or_else(|| internal_error(line, "local slotの計算がオーバーフローしました"))?;
        if at >= self.stack.len() {
            return Err(internal_error(
                line,
                format!("local slotが不正です: {}", slot),
            ));
        }
        Ok(at)
    }

    /// stackから取り出す個数が足りているか検査する（大きすぎるoperandの確保も防ぐ）
    fn require_stack_len(&self, count: usize, line: usize) -> Result<(), TsumugiError> {
        if count > self.stack.len() {
            return Err(internal_error(
                line,
                format!(
                    "スタックの要素数が不足しています (要求: {}, 実際: {})",
                    count,
                    self.stack.len()
                ),
            ));
        }
        Ok(())
    }

    /// エラーにスタックトレース情報を付加する
    fn attach_trace(&self, error: TsumugiError) -> TsumugiError {
        use crate::error::TraceFrame;

        if self.frames.len() <= 1 {
            return error;
        }

        let mut trace = Vec::new();
        for i in (0..self.frames.len() - 1).rev() {
            let caller = &self.frames[i];
            let callee = &self.frames[i + 1];
            // trace生成はエラー整形の途中なので、行番号が引けない場合も panic させない
            let call_line = caller
                .ip
                .checked_sub(1)
                .and_then(|at| caller.chunk.lines.get(at).copied())
                .unwrap_or(1);
            trace.push(TraceFrame {
                name: callee.chunk.name.clone(),
                line: call_line,
            });
        }

        error.with_trace(trace)
    }

    /// ローカル変数を読み取る（セル経由の場合はセルから読む）
    fn get_local(&self, slot: usize, line: usize) -> Result<Value, TsumugiError> {
        let frame = self.frame(line)?;
        // locals_cells にセルがあればそこから読む
        if let Some(Some(cell)) = frame.locals_cells.get(slot) {
            return Ok(cell.borrow().clone());
        }
        // 通常のスタック読み取り
        let at = self.local_stack_index(frame.base, slot, line)?;
        Ok(self.stack[at].clone())
    }

    /// ローカル変数を参照のまま読む。
    ///
    /// `get_local` は値を複製するため、コレクションでは要素数に比例したコストになる。
    /// 長さ取得やインデックスアクセスのように結果だけが必要な場合はこちらを使う。
    fn with_local_ref<R>(
        &self,
        slot: usize,
        line: usize,
        read: impl FnOnce(&Value) -> Result<R, TsumugiError>,
    ) -> Result<R, TsumugiError> {
        let frame = self.frames.last().ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "local参照用のframeがありません",
            )
        })?;
        // cell化済みならcell、未cell化ならstack slotをそのまま参照する
        if let Some(Some(cell)) = frame.locals_cells.get(slot) {
            let cell = Rc::clone(cell);
            return read(&cell.borrow());
        }
        let at = frame.base.checked_add(slot).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "local slotの計算がオーバーフローしました",
            )
        })?;
        let value = self.stack.get(at).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "local slotが不正です",
            )
        })?;
        read(value)
    }

    /// ローカル変数を書き込む（セル経由の場合はセルに書く）
    fn set_local(&mut self, slot: usize, value: Value, line: usize) -> Result<(), TsumugiError> {
        let base = {
            let frame = self.frame(line)?;
            // locals_cells にセルがあればそこに書く
            if let Some(Some(cell)) = frame.locals_cells.get(slot) {
                let cell = Rc::clone(cell);
                self.checkpoint_cell(&cell);
                *cell.borrow_mut() = value;
                return Ok(());
            }
            frame.base
        };
        let at = self.local_stack_index(base, slot, line)?;
        self.checkpoint_stack_slot(at);
        self.stack[at] = value;
        Ok(())
    }

    /// ローカル変数をキャプチャ用セルに昇格させる
    /// 既にセルがあればそれを返す。なければスタックの値からセルを作成し、登録して返す
    fn ensure_local_cell(&mut self, slot: usize, line: usize) -> Result<SharedValue, TsumugiError> {
        let base = self.frame(line)?.base;
        let at = self.local_stack_index(base, slot, line)?;
        {
            let frame = self.frame_mut(line)?;
            // locals_cells を必要なサイズに拡張
            while frame.locals_cells.len() <= slot {
                frame.locals_cells.push(None);
            }
            if let Some(Some(cell)) = frame.locals_cells.get(slot) {
                return Ok(Rc::clone(cell));
            }
        }
        // スタックから現在の値を取り出してセルを作成する。§5.1 captured cell（32 byte）を
        // live heap へ課金し、最後の参照 drop で release する（REV-015 PR-c）。
        //
        // 値は複製せず cell へ移し、stack slot には `Value::Null` を置く（fix-cow-copy-parity-upvalue）。
        // 昇格後の読み書きは `get_local` / `with_local_ref` / `set_local` / `get_global` /
        // `resolve_binding_storage` がどれも cell を先に見るので、stack slot は読まれない。
        // slot に同じ List / Dict の backing の `Rc` を残すと strong が 2 になり、cell 経由の
        // 最初の書き換えが一意所有の backing を複製して tree と COW の複製の有無が食い違う。
        // REPL の rollback に要る元の値は、移す前に journal へ記録する。
        self.checkpoint_stack_slot(at);
        // block の中の binding なら、宣言の時点の課金を cell の課金へ移す（先に戻してから cell を
        // 課金するので peak は増えない。tree は宣言の時点の cell 1 つ分だけを持つ。
        // vm-parity-for-iter-peak-heap）。
        self.take_heap_binding(slot);
        let value = std::mem::replace(&mut self.stack[at], Value::Null);
        let cell =
            crate::value::Value::new_cell(value, &self.budget.heap_handle(), ExecutionPhase::Run)
                .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        if let Some(checkpoint) = self.repl_stack_checkpoint.as_mut() {
            checkpoint.created_cells.insert(Rc::as_ptr(&cell) as usize);
        }
        if let Some(entry) = self.frame_mut(line)?.locals_cells.get_mut(slot) {
            *entry = Some(Rc::clone(&cell));
        }
        Ok(cell)
    }

    /// runtime globalを読み取る。registryはtop-level slotだけを保持し、
    /// cell化済みなら同じSharedValue、未cell化なら同じstack slotから値を得る。
    fn get_global(&self, name: &str, line: usize) -> Result<Value, TsumugiError> {
        let slot = self
            .globals
            .get(name)
            .copied()
            .ok_or_else(|| TsumugiError::undefined_name(line, name))?;
        let frame = self.frames.first().ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "global参照用のtop-level frameがありません",
            )
        })?;
        if let Some(Some(cell)) = frame.locals_cells.get(slot) {
            return Ok(cell.borrow().clone());
        }
        let stack_index = frame.base.checked_add(slot).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "global slotの計算がオーバーフローしました",
            )
        })?;
        self.stack.get(stack_index).cloned().ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                format!("global registryのslotが不正です: {}", name),
            )
        })
    }

    /// runtime globalが定義済みかだけを検査する（値は読み出さない）。
    /// 破壊的更新の対象bindingを、他の被演算子の評価前に検証するために使う。
    fn require_global(&self, name: &str, line: usize) -> Result<(), TsumugiError> {
        if self.globals.contains_key(name) {
            return Ok(());
        }
        Err(TsumugiError::undefined_name(line, name))
    }

    /// binding の値が置かれている場所を解決する（値は複製しない）。
    fn resolve_binding_storage(
        &self,
        target: &MutationTarget,
        line: usize,
    ) -> Result<BindingStorage, TsumugiError> {
        match target {
            MutationTarget::Local(slot) => {
                let frame = self.frames.last().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "local参照用のframeがありません",
                    )
                })?;
                if let Some(Some(cell)) = frame.locals_cells.get(*slot) {
                    return Ok(BindingStorage::Cell(Rc::clone(cell)));
                }
                let stack_index = frame.base.checked_add(*slot).ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "local slotの計算がオーバーフローしました",
                    )
                })?;
                Ok(BindingStorage::Stack(stack_index))
            }
            MutationTarget::Upvalue(index) => {
                let frame = self.frames.last().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "upvalue参照用のframeがありません",
                    )
                })?;
                let cell = frame.upvalues.get(*index).ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        format!("upvalue indexが不正です: {}", index),
                    )
                })?;
                Ok(BindingStorage::Cell(Rc::clone(cell)))
            }
            MutationTarget::Global(name) => {
                let slot = self
                    .globals
                    .get(name)
                    .copied()
                    .ok_or_else(|| TsumugiError::undefined_name(line, name))?;
                let frame = self.frames.first().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "global参照用のtop-level frameがありません",
                    )
                })?;
                if let Some(Some(cell)) = frame.locals_cells.get(slot) {
                    return Ok(BindingStorage::Cell(Rc::clone(cell)));
                }
                let stack_index = frame.base.checked_add(slot).ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "global slotの計算がオーバーフローしました",
                    )
                })?;
                Ok(BindingStorage::Stack(stack_index))
            }
        }
    }

    /// runtime globalを更新する。既存cellがあればcell、なければtop-level stackへ書く。
    fn set_global(&mut self, name: &str, value: Value, line: usize) -> Result<(), TsumugiError> {
        let slot = self
            .globals
            .get(name)
            .copied()
            .ok_or_else(|| TsumugiError::assign_undefined(line, name))?;
        let (base, cell) = {
            let frame = self.frames.first().ok_or_else(|| {
                TsumugiError::runtime_with_kind(
                    line,
                    crate::error::ErrorKind::Internal,
                    "global更新用のtop-level frameがありません",
                )
            })?;
            (
                frame.base,
                frame.locals_cells.get(slot).and_then(|entry| entry.clone()),
            )
        };
        if let Some(cell) = cell {
            self.checkpoint_cell(&cell);
            *cell.borrow_mut() = value;
            return Ok(());
        }
        let stack_index = base.checked_add(slot).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "global slotの計算がオーバーフローしました",
            )
        })?;
        self.checkpoint_stack_slot(stack_index);
        let target = self.stack.get_mut(stack_index).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                format!("global registryのslotが不正です: {}", name),
            )
        })?;
        *target = value;
        Ok(())
    }

    /// 実行済みtop-level宣言をglobal registryへ公開する。
    fn register_global(
        &mut self,
        name: String,
        slot: usize,
        line: usize,
    ) -> Result<(), TsumugiError> {
        if self.frames.len() != 1 {
            return Err(TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "関数frameからglobalを登録しようとしました",
            ));
        }
        let frame = self.frames.first().ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "global登録用のtop-level frameがありません",
            )
        })?;
        let stack_index = frame.base.checked_add(slot).ok_or_else(|| {
            TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                "global slotの計算がオーバーフローしました",
            )
        })?;
        if stack_index >= self.stack.len() {
            return Err(TsumugiError::runtime_with_kind(
                line,
                crate::error::ErrorKind::Internal,
                format!("global登録対象のslotが不正です: {}", name),
            ));
        }
        // tree の `Env::set` と同じく、global の scope の cell の 32 を宣言の時点で課金する
        // （vm-parity-binding-slot-heap）。課金は binding である間持ち、実行の終わりでは戻さない。
        self.budget
            .charge_heap(crate::budget::heap_size::CAPTURED_CELL, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })?;
        // journal を張っている間は、鍵 `(0, 名前)` が未記録なら rollback journal entry（48）を後に課金する
        // （vm-parity-binding-journal-heap）。超過なら先に課金した 32 を戻し、鍵を記録せずに失敗する（tree の
        // `Env::set` は作った cell を捨てる）。
        if let Err(stop) = self.charge_scope_entry(0, &name) {
            self.budget
                .release_heap(crate::budget::heap_size::CAPTURED_CELL);
            return Err(Self::control_stop_to_error(
                &self.budget,
                &self.last_budget_resource,
                stop,
                line,
            ));
        }
        self.mark_binding_charged(stack_index);
        if let Some(previous) = self.globals.insert(name, slot)
            && previous != slot
        {
            self.release_replaced_global(previous);
        }
        self.repl_top_level_initialized = self.repl_top_level_initialized.max(stack_index + 1);
        Ok(())
    }

    /// 再宣言で置き換えたトップレベルの binding（stack の位置 `at`）の 32 を戻す
    /// （vm-parity-binding-slot-heap）。cell へ昇格済みなら課金は cell にあり、何もしない。REPL・context の
    /// 入力の開始時点にあった binding は、tree の undo log と同じく commit まで課金を持つ
    /// （[`ReplStackCheckpoint::replaced_globals`]）。同じ入力で作った binding はその場で戻す。
    fn release_replaced_global(&mut self, at: usize) {
        let Some(charged) = self.binding_charged.get_mut(at) else {
            return;
        };
        if !std::mem::take(charged) {
            return;
        }
        if let Some(checkpoint) = self.repl_stack_checkpoint.as_mut()
            && at < checkpoint.stack_len
        {
            checkpoint.replaced_globals.push(at);
            return;
        }
        self.budget
            .release_heap(crate::budget::heap_size::CAPTURED_CELL);
    }

    /// 命令をディスパッチ（ReturnValue / Return 以外）
    fn dispatch(&mut self, instruction: &OpCode, line: usize) -> Result<(), TsumugiError> {
        match *instruction {
            OpCode::LoadConst(idx) => {
                let value = self.constant(idx, line)?;
                // 文字列・collection リテラルは dispatch を経由しないため、materialize 時に
                // 課金する（REV-015 Slice 2 / Slice 6）。定数表の String / List / Dict は
                // untracked なので track_result が cumulative string accounting と live heap
                // （String は new_str、collection は body の §5.1 論理サイズ）へ昇格させる。
                // 空 collection リテラル `[]` / `{}` も生成時に body を課金し、tree engine
                // （`eval.rs` の `Expr::List`/`Expr::Dict` が `new_list`/`new_dict` で生成時
                // 課金）と一致する。非空リテラルは track_result が空 body を 1 度課金したあと、
                // 後続の `ListPush`/`DictInsert` が tracked backing へ delta 課金するため合計は
                // tree と同じになり二重課金しない。Int / Float / Bool は backing を持たず素通し。
                let value = if matches!(value, Value::Str(_) | Value::List(_) | Value::Dict(_)) {
                    self.budget
                        .track_result(value, ExecutionPhase::Run)
                        .map_err(|stop| {
                            Self::control_stop_to_error(
                                &self.budget,
                                &self.last_budget_resource,
                                stop,
                                line,
                            )
                        })?
                } else {
                    value
                };
                self.stack.push(value);
            }
            OpCode::LoadConstRaw(idx) => {
                // f-string のリテラル部分を課金なしで積む（REV-015 Slice 6）。tree engine は
                // リテラルを push_str で結合し個別課金しないため、ここでも track_result を
                // 通さず素通しし、結合後の最終 body だけを FStrConcat が課金する。
                let value = self.constant(idx, line)?;
                self.stack.push(value);
            }
            OpCode::Add => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.binary_add(left, right, line)?;
                // 文字列結合（`+`）が新規生成する String body を課金する
                // （REV-015 Slice 2）。track_result は untracked な String だけを昇格させ、
                // 数値など他の結果はそのまま返す。
                let result = self
                    .budget
                    .track_result(result, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                self.stack.push(result);
            }
            OpCode::Sub => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.binary_sub(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Mul => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.binary_mul(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Div => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.binary_div(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Mod => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.binary_mod(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Eq => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                // budget-aware な構造比較（REV-001）。共有 DAG の指数時間を fuel +
                // visited pair で有限化する。意味論は tree の values_equal と同一。
                let equal = self
                    .budget
                    .values_equal(&left, &right, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                self.stack.push(Value::Bool(equal));
            }
            OpCode::NotEq => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let equal = self
                    .budget
                    .values_equal(&left, &right, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                self.stack.push(Value::Bool(!equal));
            }
            OpCode::Lt => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.compare_lt(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Gt => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.compare_gt(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::LtEq => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.compare_lteq(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::GtEq => {
                let right = self.pop(line)?;
                let left = self.pop(line)?;
                let result = self.compare_gteq(left, right, line)?;
                self.stack.push(result);
            }
            OpCode::Not => {
                let value = self.pop(line)?;
                self.stack.push(Value::Bool(!value.is_truthy()));
            }
            OpCode::Negate => {
                let value = self.pop(line)?;
                let result = match value {
                    Value::Int(n) => n
                        .checked_neg()
                        .map(Value::Int)
                        .ok_or_else(|| TsumugiError::int_overflow(line, "符号反転"))?,
                    Value::Float(n) => Value::Float(crate::determinism::canonicalize_float(-n)),
                    other => {
                        return Err(TsumugiError::unary_type(
                            line,
                            crate::ast::UnaryOpKind::Neg,
                            &other,
                        ));
                    }
                };
                self.stack.push(result);
            }
            OpCode::GetLocal(slot) => {
                let value = self.get_local(slot, line)?;
                self.stack.push(value);
            }
            OpCode::SetLocal(slot) => {
                let value = self
                    .stack
                    .last()
                    .cloned()
                    .ok_or_else(|| internal_error(line, "内部エラー: スタックが空です"))?;
                self.set_local(slot, value, line)?;
            }
            OpCode::GetGlobal(ref name) => {
                let value = self.get_global(name, line)?;
                self.stack.push(value);
            }
            OpCode::GetGlobalForCall(ref name) => {
                let value = self.get_global(name, line)?;
                self.stack.push(value);
            }
            OpCode::SetGlobal(ref name) => {
                let value = self.stack.last().cloned().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "SetGlobalの値がスタックにありません",
                    )
                })?;
                self.set_global(name, value, line)?;
            }
            OpCode::RegisterGlobal(ref name, slot) => {
                self.register_global(name.clone(), slot, line)?;
            }
            OpCode::JumpIfGlobalDefined(ref name, target) => {
                if self.globals.contains_key(name) {
                    self.set_ip(target, line)?;
                }
            }
            OpCode::JumpIfBuiltinMark(arg_count, target) => {
                let required = arg_count
                    .checked_add(1)
                    .ok_or_else(|| internal_error(line, "JumpIfBuiltinMark の引数数が不正です"))?;
                let mark_pos = self.stack.len().checked_sub(required).ok_or_else(|| {
                    internal_error(line, "JumpIfBuiltinMark のスタック要素が不足しています")
                })?;
                if matches!(self.stack[mark_pos], Value::Null) {
                    // builtin 経路の印を取り除く（引数の位置を詰める）。
                    self.checkpoint_stack_range(mark_pos, self.stack.len());
                    self.stack.remove(mark_pos);
                    self.set_ip(target, line)?;
                }
            }
            OpCode::RequireGlobal(ref name) => {
                self.require_global(name, line)?;
            }
            OpCode::Jump(target) => {
                self.set_ip(target, line)?;
            }
            OpCode::JumpIfFalse(target) => {
                let value = self.pop(line)?;
                if !value.is_truthy() {
                    self.set_ip(target, line)?;
                }
            }
            OpCode::JumpIfFalseKeep(target) => {
                let value = self.stack.last().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "スタックが空です",
                    )
                })?;
                if !value.is_truthy() {
                    self.set_ip(target, line)?;
                }
            }
            OpCode::JumpIfTrueKeep(target) => {
                let value = self.stack.last().ok_or_else(|| {
                    TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Internal,
                        "スタックが空です",
                    )
                })?;
                if value.is_truthy() {
                    self.set_ip(target, line)?;
                }
            }
            OpCode::Charge(kind) => {
                // fuel の論理課金点。compiler が文・式・演算・呼び出し・反復の境界に出す（F-2c）。
                // dispatch 自体は課金せず、種別の値だけを課金する（§4.1）。
                self.charge(kind, line)?;
            }
            OpCode::Loop(target) => {
                // (F1) ループの back-edge。fuel は反復の開始（body の先頭）の `Charge(LoopIteration)` が
                // 課金済みで、`Loop` 自体は課金しない。`Loop` は back-edge 専用（for の continue は前方 Jump）。
                self.set_ip(target, line)?;
            }
            OpCode::GetUpvalue(index) => {
                let value = self.upvalue_cell(index, line)?.borrow().clone();
                self.stack.push(value);
            }
            OpCode::SetUpvalue(index) => {
                let value = self
                    .stack
                    .last()
                    .cloned()
                    .ok_or_else(|| internal_error(line, "内部エラー: スタックが空です"))?;
                let cell = self.upvalue_cell(index, line)?;
                self.checkpoint_cell(&cell);
                *cell.borrow_mut() = value;
            }
            OpCode::MakeClosure(proto_index) => {
                // capture は隣接 opcode 列ではなくプロトタイプの明示記述子から解釈する（REV-005）。
                // operand はプロトタイプ index。範囲は verifier 済みだが、防御的に再検査する。
                let frame = self.frame(line)?;
                let prototype = frame
                    .chunk
                    .prototypes
                    .get(proto_index)
                    .cloned()
                    .ok_or_else(|| {
                        internal_error(line, "MakeClosure のプロトタイプ index が範囲外です")
                    })?;

                // 各 capture 記述子をセルへ解決する。Null フォールバックは持たない。
                let mut upvalue_cells = Vec::with_capacity(prototype.captures.len());
                for cap in &prototype.captures {
                    let cell = match cap {
                        CaptureDesc::Local(slot) => self.ensure_local_cell(*slot, line)?,
                        CaptureDesc::Upvalue(index) => self.upvalue_cell(*index, line)?,
                    };
                    upvalue_cells.push(cell);
                }

                // 定義の時点の捕捉の名前の集合（vm-parity-binding-journal-heap）。
                let captured = self.select_captured_names(&prototype.chunk, line)?;
                // 関数式の評価ごとに一意な FunctionId を発番する（AUD-048）。
                let id = self.allocate_function_id(line)?;
                // VM function instance header（§5.1 vm_function = 48 + 16×upvalue）を
                // live heap へ課金する（REV-015 PR-c）。upvalue cell 実体は
                // ensure_local_cell / upvalue_cell 側で課金済みなので header ぶんだけ。
                let header = crate::value::Value::new_vm_fn_header(
                    upvalue_cells.len() as u64,
                    captured,
                    &self.budget.heap_handle(),
                    ExecutionPhase::Run,
                )
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
                // closure が retain する prototype chunk subtree（自分の chunk ＋ transitive な
                // 子孫 prototype chunk）の retained-code token を side-table から一括で引き、
                // `Rc::clone` した強参照を `VmFn` へ移譲する（A-1、REV-015 Slice 6、§5.3）。
                // 追加課金はしない（adopt 時に 1 回課金済み）。
                let retain_tokens = self.retain_tokens_for_chunk(&prototype.chunk);
                self.stack.push(Value::VmFn {
                    id,
                    name: prototype.name.clone(),
                    arity: prototype.arity,
                    params: prototype.params.clone(),
                    chunk: prototype.chunk.clone(),
                    upvalues: upvalue_cells,
                    header,
                    retain_tokens,
                });
            }
            OpCode::PrepareCall => {
                // (F2) user function 呼び出しの fuel は直前の `Charge(Invocation)` が課金済み（tree と
                // 同じく深度検査の前）。深度上限は PrepareCall と Call の両方で検査する（raw Call でも
                // 迂回させない）。
                if self.active_user_frame_count() >= MAX_USER_CALL_DEPTH {
                    return Err(TsumugiError::call_depth_limit(line, MAX_USER_CALL_DEPTH));
                }
            }
            OpCode::ValidateCall(arg_count) => {
                let fn_value = self
                    .stack
                    .last()
                    .ok_or_else(|| internal_error(line, "ValidateCall のcalleeがありません"))?;
                if let Value::VmFn { name, arity, .. } = fn_value {
                    if arg_count != *arity {
                        return Err(TsumugiError::user_arity(line, name, *arity, arg_count));
                    }
                } else {
                    return Err(TsumugiError::not_callable(line, fn_value));
                }
            }
            OpCode::Call(arg_count) => {
                // PrepareCallを経由しない不正bytecodeでもframe上限を迂回させない。
                // fuel はPrepareCallだけで数え、ここでは二重課金しない。raw Call の停止性は
                // push_call_frame の watchdog (W2) が担う。
                if self.active_user_frame_count() >= MAX_USER_CALL_DEPTH {
                    return Err(TsumugiError::call_depth_limit(line, MAX_USER_CALL_DEPTH));
                }
                let required = arg_count
                    .checked_add(1)
                    .ok_or_else(|| internal_error(line, "Call の引数数が不正です"))?;
                let fn_pos =
                    self.stack.len().checked_sub(required).ok_or_else(|| {
                        internal_error(line, "Call のスタック要素が不足しています")
                    })?;
                let fn_value = self.stack[fn_pos].clone();
                if let Value::VmFn {
                    name,
                    arity,
                    params,
                    chunk,
                    upvalues,
                    header,
                    ..
                } = fn_value
                {
                    // ValidateCall後にcalleeが変化しないことを前提とするが、
                    // 不正bytecodeに対する防御として再検査する。
                    if arg_count != arity {
                        return Err(TsumugiError::user_arity(line, &name, arity, arg_count));
                    }
                    let base = fn_pos;
                    self.push_call_frame(
                        CallFrame {
                            chunk,
                            ip: 0,
                            base,
                            upvalues,
                            locals_cells: Vec::new(),
                            captured: Rc::clone(&**header),
                        },
                        &name,
                        &params,
                        line,
                    )?;
                } else {
                    return Err(TsumugiError::not_callable(line, &fn_value));
                }
            }
            OpCode::Print(arg_count) => {
                self.require_stack_len(arg_count, line)?;
                let mut values = Vec::with_capacity(arg_count);
                for _ in 0..arg_count {
                    values.push(self.pop(line)?);
                }
                values.reverse();
                // budget-aware に描画する（REV-001）。tree engine（builtin.rs の print）と同じく
                // 各複合ノードの fuel と per-item byte 上限で共有 DAG の指数を materialize 前に止める。
                let mut output: Vec<String> = Vec::with_capacity(values.len());
                for v in &values {
                    let rendered =
                        self.budget
                            .render_display(v, ExecutionPhase::Run)
                            .map_err(|stop| {
                                Self::control_stop_to_error(
                                    &self.budget,
                                    &self.last_budget_resource,
                                    stop,
                                    line,
                                )
                            })?;
                    output.push(rendered);
                }
                let payload = output.join(" ");
                // output（stdio host call）を課金する（§6.1、REV-015 Slice 2、I-O accounting）。
                // tree engine（builtin.rs の print）と同じ論理位置で payload を host へ渡す
                // 前に課金する。host call attempt（§4.1、F-2c Q1 = A）は回数の課金の直前。
                // §7.3: host call の開始前に accumulator を flush する（tree の apply_print と同じ位置）。
                self.flush_charges_before_host_call();
                self.charge(ChargeKind::HostCallAttempt, line)?;
                let request_bytes = crate::builtin_core::print_charge_bytes(&payload);
                self.budget
                    .charge_output(request_bytes, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                // C4（CAP-AT-08）: Stdout authority を consult してから adapter へ write する。
                // tree engine（builtin.rs の print）と同じ共有ロジックを通す。
                let result =
                    crate::builtin_core::resolve_print(self.capabilities.stdout(), &payload, line)
                        .map(|()| Value::Null);
                let call = crate::builtin_core::ContextHostCall {
                    name: "print",
                    granted: self.capabilities.stdout().is_some(),
                    print_payload: Some(&payload),
                    exit_code: None,
                    request_bytes,
                };
                self.emit_context_host_call(&call, &result, line)?;
                result?;
            }
            OpCode::Pop => {
                // 単一 pop 時もセルをクリア
                let stack_top = self.stack.len();
                let frame = self.frame_mut(line)?;
                if let Some(slot) = stack_top
                    .checked_sub(1)
                    .and_then(|top| top.checked_sub(frame.base))
                    && slot < frame.locals_cells.len()
                {
                    frame.locals_cells[slot] = None;
                }
                self.pop(line)?;
            }
            OpCode::PopN(count) => {
                // スコープ終了: 対応する locals_cells をクリアしてからスタックを削除
                self.require_stack_len(count, line)?;
                let stack_top = self.stack.len();
                let frame = self.frame_mut(line)?;
                for i in 0..count {
                    if let Some(slot) = stack_top
                        .checked_sub(1)
                        .and_then(|top| top.checked_sub(i))
                        .and_then(|top| top.checked_sub(frame.base))
                        && slot < frame.locals_cells.len()
                    {
                        frame.locals_cells[slot] = None;
                    }
                }
                for _ in 0..count {
                    self.pop(line)?;
                }
            }
            OpCode::LenLocal(slot) => {
                // Str は文字数の数え上げの前に走査の fuel を払う（fuel-bulk-charge-b。tree の `len(識別子)`
                // の fast path と同じ位置・同じ共有 helper）。借用の中で byte 長だけを読み、払ってから数える。
                let scan = self.with_local_ref(slot, line, |value| {
                    Ok(crate::builtin_core::str_scan_bytes(
                        "len",
                        std::slice::from_ref(value),
                    ))
                })?;
                self.charge_str_index_scan(scan, line)?;
                // 判定とエラーは `len` builtin と共有し、engine間で差が出ないようにする
                let length = self.with_local_ref(slot, line, |value| {
                    crate::builtin_core::builtin_len(std::slice::from_ref(value), line)
                })?;
                self.stack.push(length);
            }
            OpCode::Index => {
                let index = self.pop(line)?;
                let collection = self.pop(line)?;
                self.charge_str_index_scan(str_index_scan_bytes(&collection, &index), line)?;
                let str_index = matches!((&collection, &index), (Value::Str(_), Value::Int(_)));
                let result = self.eval_index(&collection, &index, line)?;
                // Str の index 式の結果の 1 文字の copy（範囲の検査の後。版 `6` から。fuel-bulk-charge-b2）。
                self.charge_str_index_result(str_index, &result, line)?;
                self.stack.push(result);
            }
            OpCode::IndexLocal(slot) => {
                let index = self.pop(line)?;
                // `eval_index` は `&self` なので、先に型と byte 長だけを読んで払い、もう一度借りて走査する
                // （fuel-bulk-charge-b。走査の後に払うと範囲外の index で tree と食い違う）。
                let (scan, str_index) = self.with_local_ref(slot, line, |collection| {
                    Ok((
                        str_index_scan_bytes(collection, &index),
                        matches!((collection, &index), (Value::Str(_), Value::Int(_))),
                    ))
                })?;
                self.charge_str_index_scan(scan, line)?;
                let result = self.with_local_ref(slot, line, |collection| {
                    self.eval_index(collection, &index, line)
                })?;
                self.charge_str_index_result(str_index, &result, line)?;
                self.stack.push(result);
            }
            OpCode::ListPush => {
                let value = self.pop(line)?;
                let stack_index = self.stack.len().saturating_sub(1);
                self.checkpoint_stack_slot(stack_index);
                // 候補サイズを先に確定してから collection 検査する（self への
                // mutable borrow を stack 要素 borrow と両立させるため）。
                let candidate = match self.stack.last() {
                    Some(Value::List(v)) => v.len().saturating_add(1),
                    Some(_) => {
                        return Err(internal_error(
                            line,
                            "内部エラー: ListPush の対象がリストではありません",
                        ));
                    }
                    None => return Err(internal_error(line, "内部エラー: スタックが空です")),
                };
                self.check_collection(candidate, line)?;
                // stack 上のリテラル backing へ tracked push する（delta 課金、REV-015 案A）。
                // budget と stack の同時可変借用を避けるため、slot を一旦取り出して戻す。
                value.check_element_depth(line)?;
                let idx = self.stack.len().saturating_sub(1);
                let mut collection = std::mem::replace(&mut self.stack[idx], Value::Null);
                let result =
                    collection.list_push_tracked(value, &mut self.budget, ExecutionPhase::Run);
                self.stack[idx] = collection;
                result.map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
            }
            OpCode::DictInsert(last) => {
                let value = self.pop(line)?;
                let key = self.pop(line)?;
                let stack_index = self.stack.len().saturating_sub(1);
                self.checkpoint_stack_slot(stack_index);
                let k = match key {
                    Value::Str(k) => k.to_string(),
                    other => return Err(TsumugiError::dict_key_type(line, &other)),
                };
                // key の検索と copy の fuel（それぞれ `ceil(key の byte 長 / 64)`。版 `6` から。
                // fuel-bulk-charge-b2。tree と同じ位置: value の評価の後、挿入の直前）。
                self.charge_str_index_scan(Some(k.len() as u64), line)?;
                self.charge_str_index_scan(Some(k.len() as u64), line)?;
                // 新規 key のときだけ候補サイズを確定して collection 検査する。
                let candidate = match self.stack.last() {
                    Some(Value::Dict(map)) => {
                        if map.contains_key(&k) {
                            None
                        } else {
                            Some(map.len().saturating_add(1))
                        }
                    }
                    Some(_) => {
                        return Err(internal_error(
                            line,
                            "内部エラー: DictInsert の対象が辞書ではありません",
                        ));
                    }
                    None => return Err(internal_error(line, "内部エラー: スタックが空です")),
                };
                if let Some(candidate) = candidate {
                    self.check_collection(candidate, line)?;
                }
                // stack 上のリテラル backing へ tracked insert する（delta 課金）。
                value.check_element_depth(line)?;
                let idx = self.stack.len().saturating_sub(1);
                let mut collection = std::mem::replace(&mut self.stack[idx], Value::Null);
                // 深度の要約は途中で読み直さず、最後の組で 1 回だけ要約し直す（課金しない。§4.1）。
                let result = collection.dict_literal_insert(
                    k,
                    value,
                    last,
                    &mut self.budget,
                    ExecutionPhase::Run,
                );
                self.stack[idx] = collection;
                result.map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
            }
            OpCode::SetIndex(ref target) => {
                let value = self.pop(line)?;
                let index = self.pop(line)?;
                self.assign_index_binding(target, &index, value, line)?;
            }
            OpCode::ListPushBinding(ref target) => {
                let value = self.pop(line)?;
                let snapshot = self.pop(line)?;
                self.list_push_binding(target, snapshot, value, line)?;
                self.stack.push(Value::Null);
            }
            OpCode::ToIterList => {
                let value = self.pop(line)?;
                let list = match value {
                    Value::List(ref values) => {
                        let size = values.len();
                        self.check_collection(size, line)?;
                        value
                    }
                    Value::Dict(ref map) => Value::List(
                        Value::new_iter_str_list(
                            map.keys().map(String::as_str),
                            map.len(),
                            &mut self.budget,
                            ExecutionPhase::Run,
                        )
                        .map_err(|stop| {
                            Self::control_stop_to_error(
                                &self.budget,
                                &self.last_budget_resource,
                                stop,
                                line,
                            )
                        })?,
                    ),
                    Value::Str(ref s) => Value::List(
                        Value::new_iter_str_list(
                            s.char_indices().map(|(i, c)| &s[i..i + c.len_utf8()]),
                            s.chars().count(),
                            &mut self.budget,
                            ExecutionPhase::Run,
                        )
                        .map_err(|stop| {
                            Self::control_stop_to_error(
                                &self.budget,
                                &self.last_budget_resource,
                                stop,
                                line,
                            )
                        })?,
                    ),
                    _ => {
                        return Err(TsumugiError::not_iterable(line, &value));
                    }
                };
                self.stack.push(list);
            }
            OpCode::ValidateBuiltinCall(ref name, arg_count, first_arg_is_identifier) => {
                crate::builtin_core::validate_context_builtin_call(
                    name,
                    arg_count,
                    first_arg_is_identifier,
                    line,
                )?;
            }
            OpCode::CallBuiltin(builtin_id, arg_count) => {
                let name = crate::builtin_registry::name_of(builtin_id);
                self.require_stack_len(arg_count, line)?;
                if self.bulk_yields_here(name) {
                    // tree が式 frame で進める `join`・`contains`・`sort`（audit-vm-slice-fuel-b2a）。
                    return self.begin_bulk_call(name, arg_count, line);
                }
                let mut args = Vec::with_capacity(arg_count);
                for _ in 0..arg_count {
                    args.push(self.pop(line)?);
                }
                args.reverse();
                if let Some(builtin) = CallbackBuiltin::from_name(name) {
                    // `map`・`filter`・`each` は要素ループの状態を積み、結果は状態の段が積む
                    // （audit-vm-slice-fuel-b1）。
                    self.begin_callback_builtin(builtin, args, line)?;
                } else {
                    let result = self.exec_builtin(name, args, line)?;
                    self.stack.push(result);
                }
            }
            OpCode::PopBinding(ref target) => {
                self.pop_binding(target, line)?;
            }
            OpCode::FStrConcat(count) => {
                // スタックから count 個の値を取り出して文字列に連結
                self.require_stack_len(count, line)?;
                let start = self.stack.len() - count;
                self.checkpoint_stack_range(start, self.stack.len());
                let parts: Vec<Value> = self.stack.drain(start..).collect();
                let mut result = String::new();
                for val in parts {
                    // budget-aware に描画する（REV-001）。tree engine（eval.rs の FStr）と同じく
                    // 共有 DAG の指数を materialize 前に fuel + per-item byte 上限で止める。
                    let rendered = self
                        .budget
                        .render_display(&val, ExecutionPhase::Run)
                        .map_err(|stop| {
                            Self::control_stop_to_error(
                                &self.budget,
                                &self.last_budget_resource,
                                stop,
                                line,
                            )
                        })?;
                    result.push_str(&rendered);
                }
                // f-string の生成 body も dispatch を経由しないため課金する（REV-015 Slice 2）。
                let value = self
                    .budget
                    .track_result(Value::str_constant(result), ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                self.stack.push(value);
            }
            OpCode::HeapFrameEnter(slots) => {
                self.enter_heap_scope(slots, line)?;
            }
            OpCode::HeapBinding(ref name, slot, previous) => {
                self.charge_heap_binding(name, slot, previous, line)?;
            }
            OpCode::HeapFrameExit(count) => {
                self.exit_heap_scopes(count, line)?;
            }
            OpCode::ReturnValue | OpCode::Return => {
                // 通常は run_frames() が処理する。不正な呼び出しでもpanicさせない。
                return Err(internal_error(
                    line,
                    "内部エラー: return命令がdispatchへ到達しました",
                ));
            }
            OpCode::SetupTry(_)
            | OpCode::TeardownTry
            | OpCode::BreakOutsideLoop
            | OpCode::ContinueOutsideLoop => {
                // 通常は run_frames() が処理する。不正な呼び出しでもpanicさせない。
                return Err(internal_error(
                    line,
                    "内部エラー: try命令がdispatchへ到達しました",
                ));
            }
        }
        Ok(())
    }

    /// rollback journal entry 1 件の §5.1 論理サイズ（固定 overhead 48 byte）を live heap
    /// へ課金するトークンを作る（REV-015 PR-d）。
    ///
    /// checkpoint 記録は `pop` など多数の infallible 経路から呼ばれるため、その場で
    /// `Result` を返さず、超過時は `pending_heap_stop` へ退避して次の per-instruction
    /// step 課金境界（[`Vm::charge`]）で surface する。保持する旧 value の到達
    /// payload（List/Dict/String body）は shared backing の `Tracked` が entry の握る
    /// `Rc` で生き続けるため既に live heap に計上されており、ここで再課金しない（§5.2）。
    /// 台帳を持たない文脈では untracked（無課金）で包む。
    fn charge_journal_entry(&mut self) -> Option<Rc<crate::value::HeapToken>> {
        match Value::new_heap_token(
            crate::budget::heap_size::rollback_journal_entry(0),
            &self.budget.heap_handle(),
            ExecutionPhase::Run,
        ) {
            Ok(token) => Some(token),
            Err(stop) => {
                if self.pending_heap_stop.is_none() {
                    self.pending_heap_stop = Some(stop);
                }
                None
            }
        }
    }

    /// REPL checkpointに含まれる既存stack slotを、最初の書換・削除時だけ記録する。
    fn checkpoint_stack_slot(&mut self, index: usize) {
        let should_record = self
            .repl_stack_checkpoint
            .as_ref()
            .is_some_and(|checkpoint| {
                index < checkpoint.stack_len && !checkpoint.originals.contains_key(&index)
            });
        if !should_record {
            return;
        }

        let Some(value) = self.stack.get(index).cloned() else {
            return;
        };
        // journal entry の live heap を課金する（REV-015 PR-d）。超過は
        // `pending_heap_stop` に退避し、次の step 課金境界で surface する。
        let token = self.charge_journal_entry();
        if let Some(checkpoint) = &mut self.repl_stack_checkpoint
            && checkpoint.originals.insert(index, value).is_none()
            && let Some(token) = token
        {
            checkpoint.entry_tokens.push(token);
        }
    }

    /// REPL開始時点に存在したstack範囲を、削除前にjournalへ退避する。
    fn checkpoint_stack_range(&mut self, start: usize, end: usize) {
        let end = end.min(self.stack.len());
        for index in start.min(end)..end {
            self.checkpoint_stack_slot(index);
        }
    }

    /// stackを短縮する。REPL transaction中は削除される既存slotを記録する。
    fn truncate_stack(&mut self, len: usize) {
        let current_len = self.stack.len();
        if len < current_len {
            self.checkpoint_stack_range(len, current_len);
        }
        self.stack.truncate(len);
    }

    /// 変更済みslot・cellを復元し、REPL開始後に積まれた一時値を破棄する。
    fn restore_repl_stack(&mut self, checkpoint: ReplStackCheckpoint) {
        self.stack.truncate(checkpoint.stack_len);
        if self.stack.len() < checkpoint.stack_len {
            self.stack.resize(checkpoint.stack_len, Value::Null);
        }
        for (index, value) in checkpoint.originals {
            self.stack[index] = value;
        }
        // cellの中身を入力開始時点へ戻す（AUD-024）。frames checkpointでは
        // 戻せない、共有cellの破壊的更新を復元する。
        for (_, (cell, original)) in checkpoint.cell_originals {
            *cell.borrow_mut() = original;
        }
    }

    /// cellの中身を書き換える前に、その元値をREPL journalへ記録する（AUD-024）。
    ///
    /// cellのRcポインタ同一性で判定し、1入力につき最初の1回だけ記録する。
    /// REPL transaction中でなければ何もしない。
    fn checkpoint_cell(&mut self, cell: &SharedValue) {
        let id = Rc::as_ptr(cell) as usize;
        let already_recorded = self
            .repl_stack_checkpoint
            .as_ref()
            .is_some_and(|checkpoint| {
                checkpoint.cell_originals.contains_key(&id)
                    || checkpoint.created_cells.contains(&id)
            });
        if self.repl_stack_checkpoint.is_none() || already_recorded {
            return;
        }
        let original = cell.borrow().clone();
        // journal entry の live heap を課金する（REV-015 PR-d）。超過は
        // `pending_heap_stop` に退避し、次の step 課金境界で surface する。
        let token = self.charge_journal_entry();
        if let Some(checkpoint) = self.repl_stack_checkpoint.as_mut() {
            checkpoint
                .cell_originals
                .insert(id, (Rc::clone(cell), original));
            if let Some(token) = token {
                checkpoint.entry_tokens.push(token);
            }
        }
    }

    /// スタックからpop
    fn pop(&mut self, line: usize) -> Result<Value, TsumugiError> {
        if let Some(index) = self.stack.len().checked_sub(1) {
            self.checkpoint_stack_slot(index);
        }
        self.stack
            .pop()
            .ok_or_else(|| internal_error(line, "内部エラー: スタックが空です"))
    }

    /// インデックスアクセス（コレクションは参照で受け取り複製しない）
    /// Str の走査の fuel（`ceil(bytes / 64)`）を払う。`None` は払わない（fuel-bulk-charge-b）。
    fn charge_str_index_scan(
        &mut self,
        scan: Option<u64>,
        line: usize,
    ) -> Result<(), TsumugiError> {
        let Some(bytes) = scan else {
            return Ok(());
        };
        self.budget
            .charge_utf8_scan(bytes, ExecutionPhase::Run)
            .map_err(|stop| {
                Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
            })
    }

    /// Str の index 式 `s[i]` の結果の 1 文字の copy の fuel（`ceil(bytes / 64)`）を払う。範囲外の error では
    /// 呼ばれない（版 `6` から。fuel-bulk-charge-b2）。
    fn charge_str_index_result(
        &mut self,
        str_index: bool,
        result: &Value,
        line: usize,
    ) -> Result<(), TsumugiError> {
        match (str_index, result) {
            (true, Value::Str(c)) => self.charge_str_index_scan(Some(c.len() as u64), line),
            _ => Ok(()),
        }
    }

    fn eval_index(
        &self,
        collection: &Value,
        index: &Value,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        match collection {
            Value::List(list) => {
                let Value::Int(i) = index else {
                    return Err(TsumugiError::list_index_type(line, index));
                };
                let idx = if *i < 0 {
                    (list.len() as i64 + i) as usize
                } else {
                    *i as usize
                };
                list.get(idx)
                    .cloned()
                    .ok_or_else(|| TsumugiError::list_index_out_of_range(line, *i, list.len()))
            }
            Value::Str(s) => {
                let Value::Int(i) = index else {
                    return Err(TsumugiError::str_index_type(line, index));
                };
                let chars: Vec<char> = s.chars().collect();
                let idx = if *i < 0 {
                    (chars.len() as i64 + i) as usize
                } else {
                    *i as usize
                };
                chars
                    .get(idx)
                    .map(|c| Value::str_constant(c.to_string()))
                    .ok_or_else(|| TsumugiError::str_index_out_of_range(line, *i, chars.len()))
            }
            Value::Dict(map) => {
                let Value::Str(key) = index else {
                    return Err(TsumugiError::dict_key_type(line, index));
                };
                Ok(map.get(key.as_str()).cloned().unwrap_or(Value::Null))
            }
            Value::Error {
                error_type,
                message,
                line: err_line,
            } => {
                let Value::Str(key) = index else {
                    return Err(TsumugiError::dict_key_type(line, index));
                };
                match key.as_str() {
                    "type" => Ok(Value::str_constant(error_type.clone())),
                    "message" => Ok(Value::str_constant(message.clone())),
                    "line" => Ok(Value::Int(*err_line as i64)),
                    _ => Ok(Value::Null),
                }
            }
            _ => Err(TsumugiError::index_read_unsupported(line, collection)),
        }
    }

    /// インデックス代入を対象bindingへin-placeで適用する。
    ///
    /// binding全体を書き戻さないため、index/valueの評価中に同じbindingへ
    /// 加えられた変更を上書きしない。境界判定とエラーメッセージは
    /// `builtin_core::assign_index` に集約し、tree evaluatorと共有する。
    fn assign_index_binding(
        &mut self,
        target: &MutationTarget,
        index: &Value,
        value: Value,
        line: usize,
    ) -> Result<(), TsumugiError> {
        let max_collection = self.budget.max_collection_elements();
        match self.resolve_binding_storage(target, line)? {
            BindingStorage::Cell(cell) => {
                self.checkpoint_cell(&cell);
                // cell は self とは別の Rc なので、cell の借用と &mut self.budget は両立する。
                crate::builtin_core::assign_index(
                    &mut cell.borrow_mut(),
                    index,
                    value,
                    max_collection,
                    &mut self.budget,
                    line,
                )
            }
            BindingStorage::Stack(stack_index) => {
                self.checkpoint_stack_slot(stack_index);
                if stack_index >= self.stack.len() {
                    return Err(internal_error(line, "インデックス代入の対象slotが不正です"));
                }
                // self.stack と self.budget を同時可変借用できないため、slot を一旦
                // 取り出して assign_index へ渡し、書き戻す。
                let mut slot = std::mem::replace(&mut self.stack[stack_index], Value::Null);
                let result = crate::builtin_core::assign_index(
                    &mut slot,
                    index,
                    value,
                    max_collection,
                    &mut self.budget,
                    line,
                );
                self.stack[stack_index] = slot;
                result
            }
        }
    }

    /// `push(var, value)` を対象 binding storage 上で in-place に実行する（REV-015 Slice 6
    /// push charge parity）。tree engine の `builtin_collection("push")` と同じ論理位置・
    /// 同じ primitive（`list_push_tracked`）を通す。
    ///
    /// binding storage を直接書き換えるため、backing の `Rc` を operand stack へ複製しない。
    /// 一意所有の List なら `detach_list` が COW 複製なしで in-place 更新し、delta（+32 byte）
    /// だけを課金する。これにより full-clone 経路（旧 `CallBuiltin(builtin_push)`）の peak_heap
    /// スパイクが消え、tree と一致する。共有 backing は tree と同じく `detach_list` が COW
    /// 複製する。型・上限検査は tree と同じ順序・同じエラー（`builtin_arg_type` /
    /// `collection_limit`）で行う。
    fn list_push_binding(
        &mut self,
        target: &MutationTarget,
        snapshot: Value,
        value: Value,
        line: usize,
    ) -> Result<(), TsumugiError> {
        // 型・上限は第2引数の評価後に、評価前に読んだ snapshot で検査する（tree と同じ順序）。
        let Value::List(v) = &snapshot else {
            return Err(TsumugiError::builtin_arg_type(
                line, "push", 1, "List", &snapshot,
            ));
        };
        self.check_collection(v.len().saturating_add(1), line)?;
        value.check_element_depth(line)?;
        match self.resolve_binding_storage(target, line)? {
            BindingStorage::Cell(cell) => {
                self.checkpoint_cell(&cell);
                cell.borrow_mut()
                    .list_push_snapshot_writeback(
                        snapshot,
                        value,
                        &mut self.budget,
                        ExecutionPhase::Run,
                    )
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })
            }
            BindingStorage::Stack(stack_index) => {
                if stack_index >= self.stack.len() {
                    return Err(internal_error(line, "push の対象slotが不正です"));
                }
                self.checkpoint_stack_slot(stack_index);
                // self.stack と self.budget を同時可変借用できないため、slot を一旦取り出して
                // 書き戻し、戻す。
                let mut slot = std::mem::replace(&mut self.stack[stack_index], Value::Null);
                let result = slot.list_push_snapshot_writeback(
                    snapshot,
                    value,
                    &mut self.budget,
                    ExecutionPhase::Run,
                );
                self.stack[stack_index] = slot;
                result.map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })
            }
        }
    }

    /// `pop(<識別子>)` を対象 binding storage 上で in-place に実行する（fix-cow-copy-parity）。
    /// tree engine の `budget_list_pop` と同じく binding の値を operand stack へ複製しないので、
    /// 一意所有の List の backing は COW で複製されない。
    fn pop_binding(&mut self, target: &MutationTarget, line: usize) -> Result<(), TsumugiError> {
        match self.resolve_binding_storage(target, line)? {
            BindingStorage::Cell(cell) => {
                self.checkpoint_cell(&cell);
                cell.borrow_mut()
                    .list_pop_tracked(&mut self.budget, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })
            }
            BindingStorage::Stack(stack_index) => {
                if stack_index >= self.stack.len() {
                    return Err(internal_error(line, "pop の対象slotが不正です"));
                }
                self.checkpoint_stack_slot(stack_index);
                let mut slot = std::mem::replace(&mut self.stack[stack_index], Value::Null);
                let result = slot.list_pop_tracked(&mut self.budget, ExecutionPhase::Run);
                self.stack[stack_index] = slot;
                result.map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })
            }
        }
    }

    // --- 組み込み関数 ---

    fn exec_builtin(
        &mut self,
        name: &str,
        mut args: Vec<Value>,
        line: usize,
    ) -> Result<Value, TsumugiError> {
        // filesystem host call（14 個すべて）の count + request bytes を、境界へ入る（副作用が始まる）
        // 前に課金する（§6.1、REV-015 Slice 2、I-O accounting）。tree engine（builtin.rs
        // の PureCore wrapper）と同じ論理位置・同じ規則で課金する（14 個すべて。write/append 以外は request 0 byte）。
        let is_host_call = crate::builtin_core::is_host_call_builtin(name);
        let emits_triple = crate::builtin_core::emits_host_call_triple(name);
        let request_bytes_for_audit = if is_host_call {
            if emits_triple {
                // §7.3: host call の開始前に accumulator を flush する（tree の builtin.rs と同じ位置、
                // fix-audit-flush-before-host-call）。host call より前の消費の `BudgetCharged` が
                // この host call の `HostCallStarted` より前に出て、host call 自身の課金（以降の描画・
                // attempt・request・response）は次の flush 点で出る。live heap のグループは残す。
                self.flush_charges_before_host_call();
            }
            // write/append の非 Str 内容は予算付きで 1 回だけ描画してから request を課金する
            // （tree engine の builtin.rs と同じ順序、issue #356）。
            crate::builtin_core::render_fs_content_budgeted(name, &mut args, &mut self.budget)
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
            let request_bytes = crate::builtin_core::host_call_request_bytes(name, &args);
            // host call attempt（§4.1、F-2c Q1 = A）は回数の課金の直前。
            self.charge(ChargeKind::HostCallAttempt, line)?;
            self.budget
                .charge_host_call_request_with_path(
                    request_bytes,
                    crate::builtin_core::host_call_path_bytes(name, &args),
                    ExecutionPhase::Run,
                )
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
            request_bytes
        } else {
            0
        };
        // Str の引数を走査する builtin は、arity・型の検査の後、走査の前に、走査しうる Str 引数の
        // byte 長の合計の `ceil(bytes / 64)` を払う（fuel-bulk-charge-b。tree の `apply_pure_core_builtin`
        // と同じ位置・同じ共有 helper）。
        crate::builtin_core::charge_str_scan(name, &args, &mut self.budget).map_err(|stop| {
            Self::control_stop_to_error(&self.budget, &self.last_budget_resource, stop, line)
        })?;
        // まず共通モジュールで処理を試みる
        let max_collection = self.budget.max_collection_elements();
        // C10: filesystem builtin は grant 有無に関わらず常に capability 経路を通す（tree engine
        // と同じ論理位置・同じ共有ロジック）。未 grant（filesystem() が None）なら dispatch_fs が
        // adapter/OS call 0 で単一の sandbox denial を返す。ambient std::fs fallback へは落ちない。
        let language_revision = self.language_revision();
        // `list_dir` の整列の価格（fuel-bulk-charge-b3）。filesystem builtin のときだけ dispatch_fs が決める。
        let mut list_dir_sort_fuel: u64 = 0;
        let fs_capability_result = if crate::builtin_core::is_filesystem_builtin(name) {
            let dispatched_fs = crate::builtin_core::dispatch_fs(
                name,
                &args,
                self.capabilities.filesystem(),
                self.capabilities.is_legacy_fs_syntax(),
                max_collection,
                language_revision,
                line,
            );
            list_dir_sort_fuel = dispatched_fs.list_dir_sort_fuel;
            let fs_result = dispatched_fs.outcome;
            // Phase 6（§7.2/§8、audit-vm-triple-a）: tree の builtin.rs と同じ位置・同じ共有関数で
            // host-call lifecycle triple を buffer へ積む。deny・host error でも triple を積んでから
            // error を伝播する。label は dispatch_fs が返す canonical label（Deny は None）。
            if emits_triple {
                let op_id = crate::builtin_core::alloc_host_call_operation_id(
                    &mut self.next_host_operation_id,
                    line,
                )?;
                let triple = crate::builtin_core::fs_host_call_triple(
                    op_id,
                    name,
                    &args,
                    &fs_result,
                    request_bytes_for_audit,
                    &self.redaction_policy,
                    dispatched_fs.label.as_deref(),
                    dispatched_fs.destination_label.as_deref(),
                );
                for event in triple {
                    self.push_audit_event(event);
                }
            }
            Some(fs_result?)
        } else {
            None
        };
        // REV-001: to_str / join は budget-aware な render_display 経由で有限化する
        // （tree engine の builtin.rs と同じ論理位置・同じ共有関数）。budget を持てない
        // builtin_core::dispatch へ入れず、境界で先に intercept する。
        let dispatched = if name == "to_str" {
            Some(crate::builtin_core::builtin_to_str_budgeted(
                &args,
                &mut self.budget,
                line,
            )?)
        } else if name == "join" {
            Some(crate::builtin_core::builtin_join_budgeted(
                &args,
                &mut self.budget,
                line,
            )?)
        } else if name == "replace" {
            Some(crate::builtin_core::builtin_replace_budgeted(
                &args,
                &mut self.budget,
                line,
            )?)
        } else if name == "path_join" {
            Some(crate::builtin_core::builtin_path_join_budgeted(
                &args,
                &mut self.budget,
                line,
            )?)
        } else if name == "contains" {
            Some(crate::builtin_core::builtin_contains_budgeted(
                &args,
                &mut self.budget,
                line,
            )?)
        } else if name == "sort" {
            Some(crate::builtin_core::builtin_sort_budgeted(
                &args,
                &mut self.budget,
                language_revision,
                line,
            )?)
        } else {
            match fs_capability_result {
                Some(value) => Some(value),
                None => {
                    // 要素を作る・複製する builtin は、結果の要素数 n を確保の前に 1 回で払う
                    // （fuel-bulk-charge-a。tree の `apply_pure_core_builtin` と同じ位置・同じ共有 helper）。
                    if let Some(count) =
                        crate::builtin_core::result_element_count(name, &args, max_collection)
                    {
                        self.budget
                            .charge_elements(count, ExecutionPhase::Run)
                            .map_err(|stop| {
                                Self::control_stop_to_error(
                                    &self.budget,
                                    &self.last_budget_resource,
                                    stop,
                                    line,
                                )
                            })?;
                    }
                    crate::builtin_core::dispatch(name, &args, max_collection, line)?
                }
            }
        };
        if let Some(result) = dispatched {
            // filesystem host call の response bytes（読み込み内容）を、結果が確定した後に
            // 課金する（§6.1）。write 系は response 0 byte。
            if is_host_call {
                let response_bytes = crate::builtin_core::host_call_response_bytes(name, &result);
                self.budget
                    .charge_host_response_bytes(response_bytes, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                // `list_dir` の整列の価格（版 `7` から。fuel-bulk-charge-b3、tree と同じ位置）。
                self.budget
                    .charge_fuel_amount(list_dir_sort_fuel, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
            }
            // builtin が生成した untracked collection を tracked 化しつつ heap 課金し、
            // 新規 String body も課金する（REV-015 案A / Slice 2）。
            let tracked = self
                .budget
                .track_result(result, ExecutionPhase::Run)
                .map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })?;
            return Ok(tracked);
        }

        // コンテキスト依存のビルトイン（VM固有の実装が必要なもの）
        match name {
            "input" => {
                crate::builtin_core::check_arity(name, &args, 0, line)?;
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定・host からの読み取りより前。
                // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
                self.flush_charges_before_host_call();
                self.charge(ChargeKind::HostCallAttempt, line)?;
                // count の側（`InputCalls`・`HostCalls` +1）は capability 判定・読み取りの前に払う
                // （§6.1、fix-context-host-call-charge。tree と同じ位置）。
                self.budget
                    .charge_input_call(ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                // C4（CAP-AT-07）: Stdin authority を consult する。tree engine と同じ共有
                // ロジック（`resolve_input`）を通す。未 grant は catch 可能な `capability` error、
                // EOF は null、host 失敗は catch 可能な `host` error。
                // triple の結果は byte の側の課金と結果の copy の fuel までを含める
                // （audit-host-boundary-scope。tree と同じ。fuel-bulk-charge-b2 の判断 Q4 = A）。
                let result = crate::builtin_core::resolve_input(self.capabilities.stdin(), line)
                    .and_then(|value| {
                        // byte の側（§6.1、REV-015 Slice 2）。tree engine と同じく受け取った payload の
                        // byte 長を課金する。
                        let payload_bytes = match &value {
                            Value::Str(s) => s.len() as u64,
                            _ => 0,
                        };
                        self.budget
                            .charge_input_bytes(payload_bytes, ExecutionPhase::Run)
                            .map_err(|stop| {
                                Self::control_stop_to_error(
                                    &self.budget,
                                    &self.last_budget_resource,
                                    stop,
                                    line,
                                )
                            })?;
                        // 結果の String body の copy の fuel（tree と同じく byte の側の課金の直後。
                        // 版 `6` から。fuel-bulk-charge-b2）。
                        self.charge_str_index_scan(Some(payload_bytes), line)?;
                        Ok(value)
                    });
                let call = crate::builtin_core::ContextHostCall {
                    name: "input",
                    granted: self.capabilities.stdin().is_some(),
                    print_payload: None,
                    exit_code: None,
                    request_bytes: 0,
                };
                self.emit_context_host_call(&call, &result, line)?;
                result
            }
            "env" => {
                // C3（CAP-AT-05）: arity 1・Str を検査してから Environment authority を
                // consult する。ambient read はせず snapshot だけを引く。個数は `ValidateBuiltinCall` が
                // 引数の評価の前に検査済みで、ここは validator を通らない直接の呼び出しへの防御。
                // 以降は tree engine と同じ共有ロジック（`resolve_env`）を通す。
                crate::builtin_core::check_arity(name, &args, 1, line)?;
                let key = match &args[0] {
                    Value::Str(key) => key.as_str().to_string(),
                    other => {
                        return Err(TsumugiError::builtin_arg_type(line, "env", 1, "Str", other));
                    }
                };
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
                self.charge(ChargeKind::HostCallAttempt, line)?;
                // key の byte 長の fuel（tree と同じ位置。版 `6` から。fuel-bulk-charge-b2）。
                self.charge_str_index_scan(Some(key.len() as u64), line)?;
                // host call の count は key の fuel の後・capability 判定の前（§6.1、fix-context-host-call-charge）。
                self.budget
                    .charge_host_call_request(0, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                let value =
                    crate::builtin_core::resolve_env(self.capabilities.environment(), &key, line)?;
                // env が生成した untracked String body を tracked 化しつつ heap 課金する。
                self.budget
                    .track_result(value, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })
            }
            "now" => {
                // C3（CAP-AT-06）: Clock authority を consult する。system clock へは触れない。
                // 個数は `ValidateBuiltinCall` が検査済み。ここは直接の呼び出しへの防御。
                crate::builtin_core::check_arity(name, &args, 0, line)?;
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
                // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
                self.flush_charges_before_host_call();
                self.charge(ChargeKind::HostCallAttempt, line)?;
                // host call の count は capability 判定の前（§6.1、fix-context-host-call-charge）。
                self.budget
                    .charge_host_call_request(0, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                let result = crate::builtin_core::resolve_now(self.capabilities.clock(), line);
                let call = crate::builtin_core::ContextHostCall {
                    name: "now",
                    granted: self.capabilities.clock().is_some(),
                    print_payload: None,
                    exit_code: None,
                    request_bytes: 0,
                };
                self.emit_context_host_call(&call, &result, line)?;
                result
            }
            "exit" => {
                if args.len() > 1 {
                    return Err(TsumugiError::runtime_with_kind(
                        line,
                        crate::error::ErrorKind::Argument,
                        format!("exit() は引数0〜1個ですが、{}個渡されました", args.len()),
                    ));
                }
                // C7（REV-023）: プロセスを終了せず structured terminal（Exited）へ写す。
                let code = match args.first() {
                    None => None,
                    Some(Value::Int(n)) => Some(*n),
                    Some(other) => {
                        return Err(TsumugiError::builtin_arg_type(
                            line, "exit", 1, "Int", other,
                        ));
                    }
                };
                // host call attempt（§4.1、F-2c Q1 = A）は capability 判定より前。
                // §7.3: host call の開始前に accumulator を flush する（audit-host-boundary-scope）。
                self.flush_charges_before_host_call();
                self.charge(ChargeKind::HostCallAttempt, line)?;
                // host call の count は capability 判定・範囲の検査の前（§6.1、fix-context-host-call-charge）。
                self.budget
                    .charge_host_call_request(0, ExecutionPhase::Run)
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                let has_exit = self.capabilities.process_exit().is_some();
                let resolved = crate::builtin_core::resolve_exit(code, has_exit, line);
                // triple は terminal 信号（Exited）より前に積む（audit-host-boundary-scope）。
                let result = resolved.as_ref().map(|_| Value::Null).map_err(Clone::clone);
                let call = crate::builtin_core::ContextHostCall {
                    name: "exit",
                    granted: has_exit,
                    print_payload: None,
                    exit_code: code,
                    request_bytes: 0,
                };
                self.emit_context_host_call(&call, &result, line)?;
                let code = resolved?;
                // pending_exit を載せ、catch 不可の ProcessExit 信号を返す。
                self.pending_exit = Some(code);
                Err(TsumugiError::process_exit_signal(line))
            }
            "args" => {
                crate::builtin_core::check_arity(name, &args, 0, line)?;
                // process argv ではなく実行 context の snapshot を返す（AUD-018）
                let argv: Vec<Value> = self
                    .script_args
                    .iter()
                    .map(|arg| Value::str_constant(arg.clone()))
                    .collect();
                self.check_collection(argv.len(), line)?;
                // 各要素の String body の copy の fuel（tree と同じ位置。版 `6` から。fuel-bulk-charge-b2）。
                self.budget
                    .charge_fuel_amount(
                        crate::builtin_core::args_copy_fuel(&argv),
                        ExecutionPhase::Run,
                    )
                    .map_err(|stop| {
                        Self::control_stop_to_error(
                            &self.budget,
                            &self.last_budget_resource,
                            stop,
                            line,
                        )
                    })?;
                Value::new_list(argv, &mut self.budget, ExecutionPhase::Run).map_err(|stop| {
                    Self::control_stop_to_error(
                        &self.budget,
                        &self.last_budget_resource,
                        stop,
                        line,
                    )
                })
            }
            _ => Err(internal_error(
                line,
                format!("未定義の組み込み関数: {}", name),
            )),
        }
    }

    /// `map`・`filter`・`each` の要素 1 つの callback 呼び出しを始める（[`Self::callback_step`] 用）。
    ///
    /// 要素の走査 1 と invocation 1 を課金し、深さと呼べるか・arity を検査してから、callback の
    /// `CallFrame` を積む。本体は [`Self::run_frames`] の同じループで回し（Rust の再帰を使わない。
    /// audit-vm-slice-fuel-b1）、`ReturnValue` で呼び出し元の深さへ戻ると戻り値が operand stack に載る。
    fn call_fn_value(
        &mut self,
        builtin: &str,
        func: Value,
        arg: Value,
        line: usize,
    ) -> Result<(), TsumugiError> {
        // 要素の走査 1（§4.1、fuel-bulk-charge-a）。tree の `callback_precheck` と同じく invocation の前。
        self.charge(ChargeKind::Element, line)?;
        // (F3) builtin の callback 呼び出しで fuel を 1 課金する（tree と同じく深度検査の前）。
        self.charge(ChargeKind::Invocation, line)?;
        if self.active_user_frame_count() >= MAX_USER_CALL_DEPTH {
            return Err(TsumugiError::call_depth_limit(line, MAX_USER_CALL_DEPTH));
        }
        let self_value = func.clone();
        if let Value::VmFn {
            name,
            arity,
            params,
            chunk,
            upvalues,
            header,
            ..
        } = func
        {
            // callbackは常に1引数で呼ぶため、arity不一致はcallback専用messageで報告する。
            if arity != 1 {
                return Err(TsumugiError::callback_arity(line, builtin, arity));
            }
            // 関数自身をスタックに積む（slot 0）。direct callback内の自己再帰でも
            // 通常のOpCode::Callと同じself bindingを参照できるようにする。
            let base = self.stack.len();
            self.stack.push(self_value);
            self.stack.push(arg);
            self.push_call_frame(
                CallFrame {
                    chunk,
                    ip: 0,
                    base,
                    upvalues,
                    locals_cells: Vec::new(),
                    captured: Rc::clone(&**header),
                },
                &name,
                &params,
                line,
            )
        } else {
            Err(TsumugiError::callback_not_callable(
                line,
                builtin,
                &self_value,
            ))
        }
    }

    // --- 算術演算 ---

    fn binary_add(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match (&left, &right) {
            (Value::Int(a), Value::Int(b)) => a
                .checked_add(*b)
                .map(Value::Int)
                .ok_or_else(|| TsumugiError::int_overflow(line, "加算")),
            (Value::Float(a), Value::Float(b)) => {
                Ok(Value::Float(crate::determinism::canonicalize_float(a + b)))
            }
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(*a as f64 + b),
            )),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(a + *b as f64),
            )),
            (Value::Str(a), Value::Str(b)) => {
                Ok(Value::str_constant(format!("{}{}", a.as_str(), b.as_str())))
            }
            (Value::Str(a), Value::Error { .. }) => {
                Ok(Value::str_constant(format!("{}{}", a.as_str(), right)))
            }
            (Value::Error { .. }, Value::Str(b)) => {
                Ok(Value::str_constant(format!("{}{}", left, b.as_str())))
            }
            _ => Err(TsumugiError::arithmetic_type(
                line,
                crate::ast::BinOpKind::Add,
                &left,
                &right,
            )),
        }
    }

    fn binary_sub(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match (&left, &right) {
            (Value::Int(a), Value::Int(b)) => a
                .checked_sub(*b)
                .map(Value::Int)
                .ok_or_else(|| TsumugiError::int_overflow(line, "減算")),
            (Value::Float(a), Value::Float(b)) => {
                Ok(Value::Float(crate::determinism::canonicalize_float(a - b)))
            }
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(*a as f64 - b),
            )),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(a - *b as f64),
            )),
            _ => Err(TsumugiError::arithmetic_type(
                line,
                crate::ast::BinOpKind::Sub,
                &left,
                &right,
            )),
        }
    }

    fn binary_mul(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match (&left, &right) {
            (Value::Int(a), Value::Int(b)) => a
                .checked_mul(*b)
                .map(Value::Int)
                .ok_or_else(|| TsumugiError::int_overflow(line, "乗算")),
            (Value::Float(a), Value::Float(b)) => {
                Ok(Value::Float(crate::determinism::canonicalize_float(a * b)))
            }
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(*a as f64 * b),
            )),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(a * *b as f64),
            )),
            _ => Err(TsumugiError::arithmetic_type(
                line,
                crate::ast::BinOpKind::Mul,
                &left,
                &right,
            )),
        }
    }

    fn binary_div(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match (&left, &right) {
            (Value::Int(a), Value::Int(b)) => {
                if *b == 0 {
                    Err(TsumugiError::zero_division(line))
                } else {
                    a.checked_div(*b)
                        .map(Value::Int)
                        .ok_or_else(|| TsumugiError::int_overflow(line, "除算"))
                }
            }
            (Value::Float(a), Value::Float(b)) => {
                Ok(Value::Float(crate::determinism::canonicalize_float(a / b)))
            }
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(*a as f64 / b),
            )),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(a / *b as f64),
            )),
            _ => Err(TsumugiError::arithmetic_type(
                line,
                crate::ast::BinOpKind::Div,
                &left,
                &right,
            )),
        }
    }

    fn binary_mod(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match (&left, &right) {
            (Value::Int(a), Value::Int(b)) => {
                if *b == 0 {
                    Err(TsumugiError::zero_division(line))
                } else {
                    a.checked_rem(*b)
                        .map(Value::Int)
                        .ok_or_else(|| TsumugiError::int_overflow(line, "剰余"))
                }
            }
            (Value::Float(a), Value::Float(b)) => {
                Ok(Value::Float(crate::determinism::canonicalize_float(a % b)))
            }
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(*a as f64 % b),
            )),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(
                crate::determinism::canonicalize_float(a % *b as f64),
            )),
            _ => Err(TsumugiError::arithmetic_type(
                line,
                crate::ast::BinOpKind::Mod,
                &left,
                &right,
            )),
        }
    }

    fn compare_lt(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        // Int/Float は跨いで厳密比較する（REV-003）。tree と同じ NumericOrder を経由。
        match NumericOrder::compare_relational(&left, &right) {
            Some(ord) => Ok(Value::Bool(ord.is_lt())),
            None => Err(TsumugiError::comparison_type(
                line,
                crate::ast::BinOpKind::Lt,
                &left,
                &right,
            )),
        }
    }

    fn compare_gt(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match NumericOrder::compare_relational(&left, &right) {
            Some(ord) => Ok(Value::Bool(ord.is_gt())),
            None => Err(TsumugiError::comparison_type(
                line,
                crate::ast::BinOpKind::Gt,
                &left,
                &right,
            )),
        }
    }

    fn compare_lteq(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match NumericOrder::compare_relational(&left, &right) {
            Some(ord) => Ok(Value::Bool(ord.is_le())),
            None => Err(TsumugiError::comparison_type(
                line,
                crate::ast::BinOpKind::LtEq,
                &left,
                &right,
            )),
        }
    }

    fn compare_gteq(&self, left: Value, right: Value, line: usize) -> Result<Value, TsumugiError> {
        match NumericOrder::compare_relational(&left, &right) {
            Some(ord) => Ok(Value::Bool(ord.is_ge())),
            None => Err(TsumugiError::comparison_type(
                line,
                crate::ast::BinOpKind::GtEq,
                &left,
                &right,
            )),
        }
    }
}

/// Str の index 式 `s[i]` が走査する byte 長（`s` が Str で index が Int のとき `s` の byte 長全体）。
/// 型が合わない index は `None`（`eval_index` が型の error を返す。fuel-bulk-charge-b）。
fn str_index_scan_bytes(collection: &Value, index: &Value) -> Option<u64> {
    match (collection, index) {
        (Value::Str(s), Value::Int(_)) => Some(s.len() as u64),
        // Dict の index `d[k]` の key の検索（版 `6` から。fuel-bulk-charge-b2）。
        (Value::Dict(_), Value::Str(k)) => Some(k.len() as u64),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;
    use crate::opcode::OpCode;
    use std::rc::Rc;

    #[test]
    fn call_without_prepare_still_enforces_depth_limit() {
        let mut recursive = Chunk::new();
        recursive.name = "malformed_recursive".to_string();
        recursive.emit(OpCode::GetLocal(0), 1);
        recursive.emit(OpCode::Call(0), 1);
        recursive.emit(OpCode::ReturnValue, 1);

        let function = Value::VmFn {
            id: FunctionId(0),
            name: "malformed_recursive".to_string(),
            arity: 0,
            params: Vec::new(),
            chunk: Rc::new(recursive),
            upvalues: Vec::new(),
            header: Value::vm_fn_header_untracked(),
            retain_tokens: Vec::new(),
        };
        let mut main = Chunk::new();
        main.emit_constant(function, 1);
        main.emit(OpCode::Call(0), 1);
        main.emit(OpCode::Return, 1);

        let error = Vm::new(VerifiedChunk::from_trusted(main))
            .run()
            .expect_err("PrepareCallなしの再帰Callが成功しました");
        assert_eq!(error.error_type(), "overflow");
        assert!(error.message().contains("スタックオーバーフロー"));
    }

    #[test]
    fn malformed_call_with_missing_stack_returns_internal_error() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Call(0), 1);
        chunk.emit(OpCode::Return, 1);

        let error = Vm::new(VerifiedChunk::from_trusted(chunk))
            .run()
            .expect_err("calleeのないCallが成功しました");
        assert!(error.message().contains("Call のスタック要素が不足"));
    }

    #[test]
    fn malformed_call_with_overflowing_arg_count_returns_internal_error() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::Call(usize::MAX), 1);
        chunk.emit(OpCode::Return, 1);

        let error = Vm::new(VerifiedChunk::from_trusted(chunk))
            .run()
            .expect_err("overflowする引数数のCallが成功しました");
        assert!(error.message().contains("Call の引数数が不正"));
    }

    /// AUD-023: compilerが生成しない命令列でもhost panicさせず internal error を返す。
    ///
    /// 網羅ケースは公開APIだけで書ける `tests/defensive_vm.rs` にある。
    /// ここでは内部実装と一緒に読める最小のケースだけ残す。
    #[test]
    fn out_of_range_local_slot_returns_internal_error() {
        let mut chunk = Chunk::new();
        chunk.emit(OpCode::GetLocal(999), 1);
        chunk.emit(OpCode::Return, 1);

        let error = Vm::new(VerifiedChunk::from_trusted(chunk))
            .run()
            .expect_err("範囲外のlocal読み取りが成功しました");
        assert_eq!(error.error_type(), "internal");
        assert!(
            error.message().contains("local slotが不正です"),
            "想定外のメッセージ: {}",
            error.message()
        );
    }

    #[test]
    fn function_id_is_monotonic_and_starts_at_zero() {
        // AUD-048: allocate_function_id は 0 から単調増加する
        let mut vm = Vm::new(VerifiedChunk::from_trusted(Chunk::new()));
        assert_eq!(vm.allocate_function_id(1).unwrap(), FunctionId(0));
        assert_eq!(vm.allocate_function_id(1).unwrap(), FunctionId(1));
        assert_eq!(vm.allocate_function_id(1).unwrap(), FunctionId(2));
    }

    #[test]
    fn function_id_overflow_reports_internal_error() {
        // AUD-048: u64 を使い切ったら internal error を返す
        let mut vm = Vm::new(VerifiedChunk::from_trusted(Chunk::new()));
        vm.next_function_id = u64::MAX - 1;
        assert_eq!(
            vm.allocate_function_id(7).unwrap(),
            FunctionId(u64::MAX - 1)
        );
        let error = vm
            .allocate_function_id(7)
            .expect_err("FunctionId overflow が成功しました");
        assert_eq!(error.error_type(), "internal");
        assert_eq!(error.line(), 7);
        assert!(
            error.message().contains("FunctionId を割り当てできません"),
            "想定外のメッセージ: {}",
            error.message()
        );
    }

    // --- C3: Environment / Clock を VM 経路でも consult する（tree と parity）---

    use crate::capability::{
        CapabilitySet, DataClassification, EnvironmentSnapshot, EnvironmentValue, FixedClock,
    };
    use std::num::NonZeroU128;
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    /// 指定 capability を注入した VM を作る（空 chunk。exec_builtin を直接呼ぶ）。
    fn vm_with(capabilities: CapabilitySet) -> Vm {
        let mut vm = Vm::new(VerifiedChunk::from_trusted(Chunk::new()));
        vm.capabilities = capabilities;
        vm
    }

    fn env_set(key: &str, value: &str) -> CapabilitySet {
        let snapshot = EnvironmentSnapshot::from_entries([(
            key.to_string(),
            EnvironmentValue::new(value, DataClassification::Public).unwrap(),
        )])
        .unwrap();
        CapabilitySet::builder()
            .environment(snapshot)
            .unwrap()
            .build()
    }

    fn clock_set(secs: u64) -> CapabilitySet {
        let instant = UNIX_EPOCH + Duration::from_secs(secs);
        CapabilitySet::builder()
            .clock(Arc::new(FixedClock::new(
                NonZeroU128::new(1).unwrap(),
                instant,
            )))
            .unwrap()
            .build()
    }

    #[test]
    fn c3_vm_env_granted_reads_snapshot() {
        let mut vm = vm_with(env_set("CODE", "hi"));
        let value = vm
            .exec_builtin("env", vec![Value::str_constant("CODE".into())], 1)
            .expect("env granted");
        assert_eq!(value.to_string(), "hi");
    }

    #[test]
    fn c3_vm_env_granted_missing_key_is_null() {
        let mut vm = vm_with(env_set("CODE", "hi"));
        let value = vm
            .exec_builtin("env", vec![Value::str_constant("MISSING".into())], 1)
            .expect("env granted");
        assert!(matches!(value, Value::Null));
    }

    #[test]
    fn c3_vm_env_ungranted_is_capability_error() {
        let mut vm = vm_with(CapabilitySet::empty());
        let error = vm
            .exec_builtin("env", vec![Value::str_constant("CODE".into())], 1)
            .expect_err("env ungranted");
        assert_eq!(error.error_type(), "capability");
    }

    #[test]
    fn c3_vm_now_granted_reads_fixed_clock() {
        let mut vm = vm_with(clock_set(42));
        let value = vm.exec_builtin("now", vec![], 1).expect("now granted");
        assert!(matches!(value, Value::Int(42)));
    }

    #[test]
    fn c3_vm_now_ungranted_is_capability_error() {
        let mut vm = vm_with(CapabilitySet::empty());
        let error = vm
            .exec_builtin("now", vec![], 1)
            .expect_err("now ungranted");
        assert_eq!(error.error_type(), "capability");
    }

    // --- C4: Stdin / Stdout を VM 経路でも consult する（tree と parity）---

    use crate::capability::{AdapterError, Input, InputLine, Output};
    use std::sync::Mutex;

    struct ScriptedInput(Mutex<std::collections::VecDeque<String>>);
    impl Input for ScriptedInput {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(1).unwrap()
        }
        fn read_line(&self) -> Result<InputLine, AdapterError> {
            match self.0.lock().unwrap().pop_front() {
                Some(line) => Ok(InputLine::Line(line)),
                None => Ok(InputLine::Eof),
            }
        }
    }

    struct CapturingOutput(Arc<Mutex<Vec<u8>>>);
    impl Output for CapturingOutput {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(1).unwrap()
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    fn stdin_set(lines: &[&str]) -> CapabilitySet {
        let queue = lines.iter().map(|s| (*s).to_string()).collect();
        CapabilitySet::builder()
            .stdin(Arc::new(ScriptedInput(Mutex::new(queue))))
            .unwrap()
            .build()
    }

    fn stdout_set(sink: Arc<Mutex<Vec<u8>>>) -> CapabilitySet {
        CapabilitySet::builder()
            .stdout(Arc::new(CapturingOutput(sink)))
            .unwrap()
            .build()
    }

    #[test]
    fn c4_vm_input_granted_reads_from_adapter() {
        let mut vm = vm_with(stdin_set(&["hi"]));
        let value = vm.exec_builtin("input", vec![], 1).expect("input granted");
        assert_eq!(value.to_string(), "hi");
    }

    #[test]
    fn c4_vm_input_granted_eof_is_null() {
        let mut vm = vm_with(stdin_set(&[]));
        let value = vm.exec_builtin("input", vec![], 1).expect("input granted");
        assert!(matches!(value, Value::Null));
    }

    #[test]
    fn c4_vm_input_ungranted_is_capability_error() {
        let mut vm = vm_with(CapabilitySet::empty());
        let error = vm
            .exec_builtin("input", vec![], 1)
            .expect_err("input ungranted");
        assert_eq!(error.error_type(), "capability");
    }

    #[test]
    fn c4_vm_print_granted_writes_to_adapter() {
        // print は OpCode::Print で実行されるため、chunk を組んで interpreter loop を通す。
        let sink = Arc::new(Mutex::new(Vec::new()));
        let mut chunk = Chunk::new();
        chunk.emit_constant(Value::str_constant("hi".into()), 1);
        chunk.emit(OpCode::Print(1), 1);
        let mut vm = Vm::new(VerifiedChunk::from_trusted(chunk));
        vm.capabilities = stdout_set(sink.clone());
        vm.run().expect("print granted");
        assert_eq!(sink.lock().unwrap().as_slice(), b"hi\n");
    }

    #[test]
    fn c4_vm_print_ungranted_is_capability_error() {
        let mut chunk = Chunk::new();
        chunk.emit_constant(Value::str_constant("hi".into()), 1);
        chunk.emit(OpCode::Print(1), 1);
        let mut vm = Vm::new(VerifiedChunk::from_trusted(chunk));
        vm.capabilities = CapabilitySet::empty();
        let error = vm.run().expect_err("print ungranted");
        assert_eq!(error.error_type(), "capability");
    }

    // --- C5-c: filesystem builtin を CapabilitySet 経由で実行（CAP-AT-12/13/14）---
    //
    // secure OS adapter は Unix 限定のため、grant 経路のテストは #[cfg(unix)]。ambient
    // 経路（未 grant → sandbox フォールバック）は既存の integration テストが担保する。
    #[cfg(unix)]
    mod fs_capability {
        use super::*;
        use crate::capability::{
            FilesystemCapability, FilesystemRoot, FsOperation, MountName, OsDirectoryHandle,
            SymlinkPolicy,
        };
        use std::collections::BTreeSet;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU64, Ordering};

        struct TempRoot {
            path: PathBuf,
        }
        impl TempRoot {
            fn new() -> Self {
                static COUNTER: AtomicU64 = AtomicU64::new(0);
                let n = COUNTER.fetch_add(1, Ordering::Relaxed);
                let mut path = std::env::temp_dir();
                path.push(format!("tsumugi-c5c-{}-{}", std::process::id(), n));
                std::fs::create_dir_all(&path).expect("create temp root");
                Self { path }
            }
        }
        impl Drop for TempRoot {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }

        /// 指定 operation 集合を grant した default mount の FilesystemCapability を作る。
        fn fs_set(root: &TempRoot, ops: &[FsOperation]) -> CapabilitySet {
            let pid = NonZeroU128::new(0xC5C).unwrap();
            let handle = OsDirectoryHandle::new(root.path.clone(), pid, SymlinkPolicy::DenyAll);
            let operations: BTreeSet<FsOperation> = ops.iter().copied().collect();
            let fs_root = FilesystemRoot::new(
                MountName::new("default").unwrap(),
                pid,
                operations,
                SymlinkPolicy::DenyAll,
                Arc::new(handle),
            )
            .unwrap();
            let fs = FilesystemCapability::new([fs_root]).unwrap();
            CapabilitySet::builder().filesystem(fs).unwrap().build()
        }

        #[test]
        fn write_then_read_roundtrip() {
            let root = TempRoot::new();
            let mut vm = vm_with(fs_set(
                &root,
                &[FsOperation::Read, FsOperation::Write, FsOperation::Create],
            ));
            let ok = vm
                .exec_builtin(
                    "write_file",
                    vec![
                        Value::str_constant("a.txt".into()),
                        Value::str_constant("hello".into()),
                    ],
                    1,
                )
                .expect("write granted");
            assert_eq!(ok, Value::Bool(true));
            let content = vm
                .exec_builtin("read_file", vec![Value::str_constant("a.txt".into())], 1)
                .expect("read granted");
            assert_eq!(content, Value::str_constant("hello".into()));
        }

        #[test]
        fn qualified_mount_routing() {
            let root = TempRoot::new();
            std::fs::write(root.path.join("m.txt"), b"data").unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let content = vm
                .exec_builtin(
                    "read_file",
                    vec![Value::str_constant("@default/m.txt".into())],
                    1,
                )
                .expect("qualified read");
            assert_eq!(content, Value::str_constant("data".into()));
        }

        #[test]
        fn operation_not_granted_is_sandbox_denial() {
            // Read だけ grant。write_file は Write/Create 不足で adapter call 0 の sandbox denial。
            let root = TempRoot::new();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let err = vm
                .exec_builtin(
                    "write_file",
                    vec![
                        Value::str_constant("x.txt".into()),
                        Value::str_constant("y".into()),
                    ],
                    1,
                )
                .expect_err("write must be denied");
            assert_eq!(err.error_type(), "sandbox");
        }

        #[test]
        fn missing_mount_is_sandbox_denial() {
            // default mount しか無いので @other は mount 未登録 → sandbox denial。
            let root = TempRoot::new();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let err = vm
                .exec_builtin(
                    "read_file",
                    vec![Value::str_constant("@other/f.txt".into())],
                    1,
                )
                .expect_err("missing mount denied");
            assert_eq!(err.error_type(), "sandbox");
        }

        #[test]
        fn existence_oracle_denied_and_missing_are_indistinguishable() {
            // CAP-AT-12: 許可外の存在/不存在を同一 denial にする（null/false へ潰さない）。
            // Metadata 未 grant の root で、実在ファイルと不存在ファイルの file_size を比べる。
            let root = TempRoot::new();
            std::fs::write(root.path.join("real.txt"), b"12345").unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read])); // Metadata なし
            let existing = vm
                .exec_builtin("file_size", vec![Value::str_constant("real.txt".into())], 1)
                .expect_err("existing but unauthorized");
            let missing = vm
                .exec_builtin("file_size", vec![Value::str_constant("nope.txt".into())], 1)
                .expect_err("missing and unauthorized");
            // 存在 path と不存在 path で同じ code/message（存在 oracle 防止）。
            assert_eq!(existing.error_type(), "sandbox");
            assert_eq!(missing.error_type(), "sandbox");
            assert_eq!(existing.message(), missing.message());
        }

        #[test]
        fn lexical_path_error_is_argument() {
            // `..` は capability lookup より先に argument error（authority channel と分離）。
            let root = TempRoot::new();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let err = vm
                .exec_builtin(
                    "read_file",
                    vec![Value::str_constant("../escape.txt".into())],
                    1,
                )
                .expect_err("dotdot rejected");
            assert_eq!(err.error_type(), "argument");
        }

        #[test]
        fn read_missing_file_in_granted_root_is_host_error() {
            // grant 済み root 内の not-found は null へ潰さず catch 可能な host error。
            let root = TempRoot::new();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let err = vm
                .exec_builtin("read_file", vec![Value::str_constant("gone.txt".into())], 1)
                .expect_err("missing read is host error");
            assert_eq!(err.error_type(), "host");
        }

        #[test]
        fn list_dir_and_metadata() {
            let root = TempRoot::new();
            std::fs::write(root.path.join("f1.txt"), b"a").unwrap();
            std::fs::create_dir(root.path.join("d1")).unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::List, FsOperation::Metadata]));
            // root 自身は `@default`（body なし）で指す（空文字列は PathError::Empty）。
            let listed = vm
                .exec_builtin("list_dir", vec![Value::str_constant("@default".into())], 1)
                .expect("list granted");
            match listed {
                Value::List(items) => {
                    let names: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                    assert_eq!(names, vec!["d1".to_string(), "f1.txt".to_string()]);
                }
                other => panic!("list_dir はリストを返す: {other:?}"),
            }
            let is_file = vm
                .exec_builtin("is_file", vec![Value::str_constant("f1.txt".into())], 1)
                .expect("is_file");
            assert_eq!(is_file, Value::Bool(true));
            let is_dir = vm
                .exec_builtin("is_dir", vec![Value::str_constant("d1".into())], 1)
                .expect("is_dir");
            assert_eq!(is_dir, Value::Bool(true));
            // 不存在は false（許可 root 内の benign な不存在）。
            let missing = vm
                .exec_builtin("path_exists", vec![Value::str_constant("nope".into())], 1)
                .expect("path_exists");
            assert_eq!(missing, Value::Bool(false));
        }

        #[test]
        fn remove_requires_delete_operation() {
            let root = TempRoot::new();
            std::fs::write(root.path.join("del.txt"), b"x").unwrap();
            // Delete 未 grant → sandbox denial（adapter call 0、ファイルは残る）。
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Read]));
            let err = vm
                .exec_builtin("remove", vec![Value::str_constant("del.txt".into())], 1)
                .expect_err("delete not granted");
            assert_eq!(err.error_type(), "sandbox");
            assert!(root.path.join("del.txt").exists());
            // Delete grant → 成功。
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Delete]));
            let ok = vm
                .exec_builtin("remove", vec![Value::str_constant("del.txt".into())], 1)
                .expect("delete granted");
            assert_eq!(ok, Value::Bool(true));
            assert!(!root.path.join("del.txt").exists());
        }

        // --- REV-021: remove_dir 空のみ / remove_tree 再帰（§17.6）---

        #[test]
        fn remove_dir_empty_only() {
            let root = TempRoot::new();
            std::fs::create_dir(root.path.join("empty")).unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Delete]));
            let ok = vm
                .exec_builtin("remove_dir", vec![Value::str_constant("empty".into())], 1)
                .expect("empty dir removed");
            assert_eq!(ok, Value::Bool(true));
            assert!(!root.path.join("empty").exists());
        }

        #[test]
        fn remove_dir_non_empty_is_directory_not_empty_host_error() {
            // 非空 directory への remove_dir は再帰削除せず、host category directory_not_empty。
            let root = TempRoot::new();
            std::fs::create_dir(root.path.join("full")).unwrap();
            std::fs::write(root.path.join("full").join("f.txt"), b"x").unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Delete]));
            let err = vm
                .exec_builtin("remove_dir", vec![Value::str_constant("full".into())], 1)
                .expect_err("non-empty remove_dir must error");
            assert_eq!(err.error_type(), "host");
            assert!(
                err.message().contains("directory_not_empty"),
                "category が message に載る: {}",
                err.message()
            );
            // ファイルもディレクトリも残る（再帰削除していない）。
            assert!(root.path.join("full").join("f.txt").exists());
        }

        #[test]
        fn remove_tree_deletes_recursively_with_recursive_delete_grant() {
            let root = TempRoot::new();
            std::fs::create_dir_all(root.path.join("tree").join("sub")).unwrap();
            std::fs::write(root.path.join("tree").join("a.txt"), b"a").unwrap();
            std::fs::write(root.path.join("tree").join("sub").join("b.txt"), b"b").unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::RecursiveDelete]));
            let ok = vm
                .exec_builtin("remove_tree", vec![Value::str_constant("tree".into())], 1)
                .expect("recursive delete granted");
            assert_eq!(ok, Value::Bool(true));
            assert!(!root.path.join("tree").exists());
        }

        #[test]
        fn remove_tree_requires_recursive_delete_not_delete() {
            // Delete（remove/remove_dir 用）では remove_tree できない（暗黙昇格しない、§17.6）。
            let root = TempRoot::new();
            std::fs::create_dir_all(root.path.join("tree").join("sub")).unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::Delete]));
            let err = vm
                .exec_builtin("remove_tree", vec![Value::str_constant("tree".into())], 1)
                .expect_err("remove_tree needs RecursiveDelete");
            assert_eq!(err.error_type(), "sandbox");
            assert!(root.path.join("tree").exists());
        }

        #[test]
        fn remove_dir_requires_delete_not_recursive_delete() {
            // 逆隣接: RecursiveDelete だけでは remove_dir（Delete 要求）できない。
            let root = TempRoot::new();
            std::fs::create_dir(root.path.join("empty")).unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::RecursiveDelete]));
            let err = vm
                .exec_builtin("remove_dir", vec![Value::str_constant("empty".into())], 1)
                .expect_err("remove_dir needs Delete");
            assert_eq!(err.error_type(), "sandbox");
            assert!(root.path.join("empty").exists());
        }

        #[test]
        fn remove_tree_on_symlink_removes_link_not_target() {
            // final symlink はリンク自体を削除し、リンク先ツリーを辿らない（§17.6）。
            let root = TempRoot::new();
            std::fs::create_dir(root.path.join("real")).unwrap();
            std::fs::write(root.path.join("real").join("keep.txt"), b"keep").unwrap();
            std::os::unix::fs::symlink(root.path.join("real"), root.path.join("link")).unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::RecursiveDelete]));
            let ok = vm
                .exec_builtin("remove_tree", vec![Value::str_constant("link".into())], 1)
                .expect("symlink removed");
            assert_eq!(ok, Value::Bool(true));
            // リンクは消え、リンク先ツリーは残る。
            assert!(!root.path.join("link").exists());
            assert!(root.path.join("real").join("keep.txt").exists());
        }

        // --- REV-009: list_dir の部分失敗・非 UTF-8 名（§17.4、capability=safe）---

        #[test]
        fn list_dir_success_returns_sorted_names() {
            let root = TempRoot::new();
            std::fs::write(root.path.join("b.txt"), b"b").unwrap();
            std::fs::write(root.path.join("a.txt"), b"a").unwrap();
            let mut vm = vm_with(fs_set(&root, &[FsOperation::List, FsOperation::Metadata]));
            let listed = vm
                .exec_builtin("list_dir", vec![Value::str_constant("@default".into())], 1)
                .expect("list ok");
            match listed {
                Value::List(items) => {
                    let names: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                    assert_eq!(names, vec!["a.txt".to_string(), "b.txt".to_string()]);
                }
                other => panic!("list はリストを返す: {other:?}"),
            }
        }

        // 非 UTF-8 entry 名 / entry 取得失敗の error 写像は、OS が実際に不正 byte 名の file を
        // 作れるかに依存させず、fake DirectoryHandle が該当 `AdapterError` を返すことで検証する
        // （macOS/APFS は非 UTF-8 名を EILSEQ で拒否するため、実 file 生成に依存しない）。
        // FilesystemCapability/FilesystemRoot/MountName/SymlinkPolicy/FsOperation/BTreeSet と
        // AdapterError は本 module（`use super::*` 経由含む）で既に import 済み。ここでは fake
        // adapter が要する型だけを追加で import する。
        use crate::capability::{
            DirectoryEntry, DirectoryHandle, FileHandle, OpenFileRequest, PublicMetadata,
            RelativePath, RemoveKind,
        };

        /// `list` が指定 `AdapterError` を返す fake adapter（他操作は使わない）。
        struct ListErrorDir {
            policy_id: NonZeroU128,
            error: fn() -> AdapterError,
        }
        impl DirectoryHandle for ListErrorDir {
            fn policy_id(&self) -> NonZeroU128 {
                self.policy_id
            }
            fn symlink_policy(&self) -> SymlinkPolicy {
                SymlinkPolicy::DenyAll
            }
            fn open_file(
                &self,
                _path: &RelativePath,
                _request: OpenFileRequest,
            ) -> Result<Box<dyn FileHandle>, AdapterError> {
                Err(AdapterError::SecureResolutionUnsupported)
            }
            fn create_dir(&self, _path: &RelativePath) -> Result<(), AdapterError> {
                Err(AdapterError::SecureResolutionUnsupported)
            }
            fn metadata(
                &self,
                _path: &RelativePath,
                _follow_final: bool,
            ) -> Result<PublicMetadata, AdapterError> {
                Err(AdapterError::SecureResolutionUnsupported)
            }
            fn list(
                &self,
                _path: &RelativePath,
                _max_entries: Option<std::num::NonZeroU64>,
            ) -> Result<Vec<DirectoryEntry>, AdapterError> {
                Err((self.error)())
            }
            fn remove(&self, _path: &RelativePath, _kind: RemoveKind) -> Result<(), AdapterError> {
                Err(AdapterError::SecureResolutionUnsupported)
            }
            fn rename(
                &self,
                _from: &RelativePath,
                _to_directory: &dyn DirectoryHandle,
                _to: &RelativePath,
                _replace: bool,
            ) -> Result<(), AdapterError> {
                Err(AdapterError::SecureResolutionUnsupported)
            }
        }

        /// `list` が指定 error を返す adapter を default mount へ grant した set。
        fn list_error_set(error: fn() -> AdapterError) -> CapabilitySet {
            let pid = NonZeroU128::new(0x9009).unwrap();
            let mut ops = BTreeSet::new();
            ops.insert(FsOperation::List);
            ops.insert(FsOperation::Metadata);
            let root = FilesystemRoot::new(
                MountName::new("default").unwrap(),
                pid,
                ops,
                SymlinkPolicy::DenyAll,
                Arc::new(ListErrorDir {
                    policy_id: pid,
                    error,
                }),
            )
            .unwrap();
            let fs = FilesystemCapability::new([root]).unwrap();
            CapabilitySet::builder().filesystem(fs).unwrap().build()
        }

        #[test]
        fn list_dir_non_utf8_name_is_invalid_encoding_host_error() {
            // safe（capability）経路: 非 UTF-8 の entry 名は lossy 変換で同一視せず、catch 可能な
            // host error（category invalid_encoding）にする（REV-009 §17.4）。
            let mut vm = vm_with(list_error_set(|| AdapterError::NonUtf8EntryName));
            let err = vm
                .exec_builtin("list_dir", vec![Value::str_constant("@default".into())], 1)
                .expect_err("non-utf8 name must error");
            assert_eq!(err.error_type(), "host");
            assert!(
                err.message().contains("invalid_encoding"),
                "category が message に載る: {}",
                err.message()
            );
        }

        #[test]
        fn list_dir_entry_read_failure_is_directory_read_host_error() {
            // safe（capability）経路: 個別 entry 取得失敗を黙殺せず directory_read host error に
            // する（部分結果を成功 List にしない、REV-009 §17.4）。
            let mut vm = vm_with(list_error_set(|| AdapterError::DirectoryReadFailed));
            let err = vm
                .exec_builtin("list_dir", vec![Value::str_constant("@default".into())], 1)
                .expect_err("entry read failure must error");
            assert_eq!(err.error_type(), "host");
            assert!(
                err.message().contains("directory_read"),
                "category が message に載る: {}",
                err.message()
            );
        }
    }

    /// FPS-AT-03（VM）: legacy の印は filesystem を grant しない set の形式検査の構文だけを変え、
    /// `CapabilitySetId` を変えない。
    #[test]
    fn fps_at_03_vm_legacy_mark_without_grant() {
        let err_type = |set: CapabilitySet, path: &str| {
            let mut vm = vm_with(set);
            vm.exec_builtin("read_file", vec![Value::str_constant(path.into())], 1)
                .expect_err("must fail")
                .error_type()
        };
        let marked = || CapabilitySet::builder().legacy_fs_syntax().build();
        assert_eq!(err_type(marked(), "/etc/passwd"), "sandbox");
        assert_eq!(err_type(marked(), "../x"), "sandbox");
        assert_eq!(err_type(marked(), "a\0b"), "argument");
        // WLC-AT-03: 中間の `<ASCII 1 文字>:` の component は grant の有無に依らず argument。
        assert_eq!(err_type(marked(), "d/a:b"), "argument");
        // 印なし（safe の構文）では同じパスが形式の誤り。
        assert_eq!(err_type(CapabilitySet::empty(), "/etc/passwd"), "argument");
        assert_eq!(err_type(CapabilitySet::empty(), "x.txt"), "sandbox");
        // arity・型の誤りは grant の有無に依らず sandbox にならない。
        let mut vm = vm_with(marked());
        assert_ne!(
            vm.exec_builtin("read_file", vec![], 1)
                .expect_err("arity")
                .error_type(),
            "sandbox"
        );
        assert_ne!(
            vm.exec_builtin("read_file", vec![Value::Int(1)], 1)
                .expect_err("type")
                .error_type(),
            "sandbox"
        );
        // 印は CapabilitySetId に入らない。
        assert_eq!(marked().id(), CapabilitySet::empty().id());
    }
}

// audit-vm-triple-a の tree/VM 比較 test（AVT-AT-01..05）。ambient 走査（tests/ambient_access_audit.rs）
// が `#[cfg(test)] mod` の中を production から除くため、別ファイルにせずここへ置く。
#[cfg(test)]
mod audit_triple_parity {
    //! audit-vm-triple-a: VM の fs host call が tree と同じ監査 event を同じ順序・同じ中身で内部 buffer へ
    //! 積むことの比較 test（`docs/determinism-and-audit.md` §14「audit-vm-triple-a 実装スライス」、
    //! AVT-AT-01..04。決定記録 Q2=A のとおり crate 内の `#[cfg(test)]` で比べる）。
    //!
    //! 同じ source を同じ capability・同じ budget で `Evaluator` と `Vm` に流し、実行の後に accumulator
    //! の残りを flush してから buffer を drain し、event 列（`HostCallStarted`・`CapabilityDecision`・
    //! `HostCallFinished`・`BudgetCharged` の全 field と順序）を exact に比べる。最後の flush は、
    //! host call 自身の課金が「次の flush 点」で出ることを観測するための test 側の flush 点である。

    use std::collections::BTreeSet;
    use std::num::NonZeroU128;
    use std::sync::Arc;

    use crate::audit::{AuditEvent, AuditField, AuditFieldClass, CapabilityDecisionKind};
    use crate::budget::{BudgetConfig, BudgetResource};
    use crate::capability::{
        CapabilitySet, FilesystemCapability, FilesystemRoot, FsOperation, MountName,
        OsDirectoryHandle, SymlinkPolicy,
    };
    use crate::compiler::Compiler;
    use crate::error::TsumugiError;
    use crate::eval::Evaluator;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    use super::Vm;

    /// filesystem の grant の形（AVT-AT-01 の allow・deny の経路を作る）。
    #[derive(Clone, Copy, Debug)]
    enum Grant {
        /// filesystem を grant しない（capability 未 grant の deny）。
        None,
        /// Read だけ grant する（write/append は operation 不足の deny）。
        ReadOnly,
        /// Read + Write + Create を grant する。
        ReadWrite,
    }

    /// 一意な一時 dir を作る（tree と VM で別の dir を使い、互いの書き込みを持ち越さない）。
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!("tsg-avt-{}-{}-{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        path
    }

    fn capabilities(grant: Grant, base: &std::path::Path) -> CapabilitySet {
        let ops: BTreeSet<FsOperation> = match grant {
            Grant::None => return CapabilitySet::empty(),
            Grant::ReadOnly => [FsOperation::Read].into_iter().collect(),
            Grant::ReadWrite => [FsOperation::Read, FsOperation::Write, FsOperation::Create]
                .into_iter()
                .collect(),
        };
        let pid = NonZeroU128::new(1).expect("non-zero");
        let mount = MountName::new("data").expect("mount");
        let handle = OsDirectoryHandle::new(base.to_path_buf(), pid, SymlinkPolicy::DenyAll);
        let root = FilesystemRoot::new(mount, pid, ops, SymlinkPolicy::DenyAll, Arc::new(handle))
            .expect("root");
        let fs = FilesystemCapability::new(vec![root]).expect("fs");
        CapabilitySet::builder()
            .filesystem(fs)
            .expect("grant filesystem")
            .build()
    }

    fn budget() -> BudgetConfig {
        BudgetConfig::for_legacy(1_000_000, 1_000_000)
    }

    fn parse(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗")
    }

    /// 1 回の実行の観測（drain した event 列・`host_effects_may_remain`・結果）。
    #[derive(Debug)]
    struct Observed {
        events: Vec<AuditEvent>,
        host_effects_may_remain: bool,
        result: Result<(), TsumugiError>,
    }

    /// 一時 dir へ `seed` の (相対 path, 内容) を書いてから実行する。
    fn seeded_dir(tag: &str, seed: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = temp_dir(tag);
        for (path, content) in seed {
            std::fs::write(dir.join(path), content).expect("seed");
        }
        dir
    }

    fn run_tree(source: &str, grant: Grant, seed: &[(&str, &str)]) -> Observed {
        let dir = seeded_dir("tree", seed);
        let program = parse(source);
        let mut evaluator = Evaluator::with_budget(budget());
        evaluator.enable_audit_emission();
        evaluator.set_capabilities(capabilities(grant, &dir));
        let result = evaluator.run(&program, source.len() as u64);
        evaluator.flush_charges_into_audit_events();
        let observed = Observed {
            events: evaluator.drain_audit_events(),
            host_effects_may_remain: evaluator.host_effects_may_remain(),
            result,
        };
        let _ = std::fs::remove_dir_all(&dir);
        observed
    }

    fn run_vm(source: &str, grant: Grant, seed: &[(&str, &str)]) -> Observed {
        let dir = seeded_dir("vm", seed);
        let program = parse(source);
        let chunk = Compiler::new().compile(&program).expect("compile に失敗");
        let mut vm = Vm::with_budget(chunk, budget());
        vm.enable_audit_emission();
        vm.set_capabilities(capabilities(grant, &dir));
        // tree の `run()` は root source を link で課金する。VM 単発の入口は通らないため、tree と同じ
        // 課金を先に行って比較を揃える（tests/differential.rs の run_vm_single と同じ対称化）。
        vm.charge_link_graph(source.len() as u64, &program, &[])
            .expect("link 課金");
        let result = vm.run();
        vm.flush_charges_into_audit_events();
        let observed = Observed {
            events: vm.drain_audit_events(),
            host_effects_may_remain: vm.host_effects_may_remain(),
            result,
        };
        let _ = std::fs::remove_dir_all(&dir);
        observed
    }

    /// 比較の対象にする event 列。`BudgetCharged` の `HeapBytes` だけを除き、残りの順序は保つ。
    ///
    /// live heap の数値は engine 固有の artifact・frame 構造（tree の block scope frame・AST token と
    /// VM の bytecode chunk token）で決まり、backend 間で byte 単位に一致しない（§15.5・§5.3 の A-1。
    /// A-2 は採らない）。heap 以外の event（triple・fuel・I/O・string・source の `BudgetCharged`）は全 field と
    /// 順序を exact に比べる。
    fn comparable(events: &[AuditEvent]) -> Vec<&AuditEvent> {
        events
            .iter()
            .filter(|e| {
                !matches!(
                    e,
                    AuditEvent::BudgetCharged {
                        resource: BudgetResource::HeapBytes,
                        ..
                    }
                )
            })
            .collect()
    }

    /// 2 つの観測が一致することを確かめる（event 列は [`comparable`] の範囲で exact）。食い違えば
    /// 最初に食い違う event を示す。
    fn assert_same(case: &str, tree: &Observed, vm: &Observed) {
        let tree_events = comparable(&tree.events);
        let vm_events = comparable(&vm.events);
        if tree_events == vm_events
            && tree.host_effects_may_remain == vm.host_effects_may_remain
            && tree.result == vm.result
        {
            return;
        }
        let first = tree_events.iter().zip(&vm_events).position(|(t, v)| t != v);
        panic!(
            "case {case}: tree と VM の監査 event 列が食い違う\n\
             first diff index: {first:?}\n\
             tree event: {:?}\n\
             vm event:   {:?}\n\
             len tree={} vm={}, flag tree={} vm={}\n\
             result tree={:?}\n\
             result vm={:?}",
            first.map(|i| tree_events[i]),
            first.map(|i| vm_events[i]),
            tree_events.len(),
            vm_events.len(),
            tree.host_effects_may_remain,
            vm.host_effects_may_remain,
            tree.result,
            vm.result,
        );
    }

    /// tree と VM の観測が完全に一致することを確かめ、tree の観測を返す。
    fn assert_parity(case: &str, source: &str, grant: Grant, seed: &[(&str, &str)]) -> Observed {
        let tree = run_tree(source, grant, seed);
        let vm = run_vm(source, grant, seed);
        assert_same(case, &tree, &vm);
        tree
    }

    fn host_call_events(events: &[AuditEvent]) -> Vec<&AuditEvent> {
        events
            .iter()
            .filter(|e| !matches!(e, AuditEvent::BudgetCharged { .. }))
            .collect()
    }

    /// triple ごとの (operation_id, call_id) を Started・Decision・Finished の順に取り出す。
    fn operation_ids(events: &[AuditEvent]) -> Vec<(u64, Option<u64>)> {
        events
            .iter()
            .filter_map(|e| match e {
                AuditEvent::HostCallStarted {
                    operation_id,
                    call_id,
                    ..
                }
                | AuditEvent::HostCallFinished {
                    operation_id,
                    call_id,
                    ..
                } => Some((*operation_id, Some(*call_id))),
                AuditEvent::CapabilityDecision {
                    operation_id,
                    call_id,
                    ..
                } => Some((*operation_id, *call_id)),
                _ => None,
            })
            .collect()
    }

    fn assert_triples_numbered(case: &str, events: &[AuditEvent], count: u64) {
        let expected: Vec<(u64, Option<u64>)> =
            (0..count).flat_map(|id| [(id, Some(id)); 3]).collect();
        assert_eq!(operation_ids(events), expected, "case {case}: operation_id");
        // triple の順序（Started → Decision → Finished）。
        for chunk in host_call_events(events).chunks(3) {
            assert!(
                matches!(
                    chunk,
                    [
                        AuditEvent::HostCallStarted { .. },
                        AuditEvent::CapabilityDecision { .. },
                        AuditEvent::HostCallFinished { .. }
                    ]
                ),
                "case {case}: triple の順序: {chunk:?}"
            );
        }
    }

    fn decisions(events: &[AuditEvent]) -> Vec<CapabilityDecisionKind> {
        events
            .iter()
            .filter_map(|e| match e {
                AuditEvent::CapabilityDecision { decision, .. } => Some(*decision),
                _ => None,
            })
            .collect()
    }

    const ALLOW_SOURCE: &str = "let i = 0\nwhile i < 3\n    i = i + 1\nend\n\
    write_file(\"@data/a.txt\", \"hello\")\n\
    append_file(\"@data/a.txt\", 12)\n\
    let c = read_file(\"@data/a.txt\")\n\
    let ls = read_lines(\"@data/a.txt\")\n";

    /// 4 builtin を try で包んで、deny・host error でも実行を続ける source。
    const ALL_CAUGHT_SOURCE: &str = "let n = 0\n\
    try\n    read_file(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
    try\n    read_lines(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
    try\n    write_file(\"@data/w.txt\", \"x\")\ncatch e\n    n = n + 1\nend\n\
    try\n    append_file(\"@data/w.txt\", [1, 2])\ncatch e\n    n = n + 1\nend\n";

    /// AVT-AT-01・AVT-AT-04: fs 4 builtin を allow・deny（未 grant・operation 不足）・host error の各経路で
    /// 呼び、tree と VM の event 列が全 field・順序まで一致する。
    #[test]
    fn avt_at_01_event_sequences_match_tree() {
        // allow: 4 builtin がすべて Allow で、Committed（書き込み）と None（読み込み）を含む。
        let allow = assert_parity("allow", ALLOW_SOURCE, Grant::ReadWrite, &[]);
        assert!(allow.result.is_ok(), "allow: {:?}", allow.result);
        assert_triples_numbered("allow", &allow.events, 4);
        assert_eq!(
            decisions(&allow.events),
            vec![CapabilityDecisionKind::Allow; 4]
        );

        // deny（capability 未 grant）: 4 builtin がすべて Deny。
        let ungranted = assert_parity("ungranted", ALL_CAUGHT_SOURCE, Grant::None, &[]);
        assert!(
            ungranted.result.is_ok(),
            "ungranted: {:?}",
            ungranted.result
        );
        assert_triples_numbered("ungranted", &ungranted.events, 4);
        assert_eq!(
            decisions(&ungranted.events),
            vec![CapabilityDecisionKind::Deny; 4]
        );

        // deny（operation 不足）と host error: Read だけ grant。read 2 つは存在しないファイルの host
        // error（Allow）、write/append は operation 不足の Deny。
        let read_only = assert_parity("read-only", ALL_CAUGHT_SOURCE, Grant::ReadOnly, &[]);
        assert!(
            read_only.result.is_ok(),
            "read-only: {:?}",
            read_only.result
        );
        assert_triples_numbered("read-only", &read_only.events, 4);
        assert_eq!(
            decisions(&read_only.events),
            vec![
                CapabilityDecisionKind::Allow,
                CapabilityDecisionKind::Allow,
                CapabilityDecisionKind::Deny,
                CapabilityDecisionKind::Deny,
            ]
        );

        // 未捕捉の deny / host error でも triple を積んでから error を伝播する（結果の error も一致）。
        for (case, source, grant) in [
            (
                "uncaught-deny",
                "write_file(\"@data/w.txt\", \"x\")\n",
                Grant::ReadOnly,
            ),
            (
                "uncaught-host-error",
                "read_file(\"@data/missing.txt\")\n",
                Grant::ReadWrite,
            ),
        ] {
            let observed = assert_parity(case, source, grant, &[]);
            assert!(observed.result.is_err(), "case {case}");
            assert_triples_numbered(case, &observed.events, 1);
        }

        // 既存ファイルの読み込み（seed）も一致する。
        let seeded = assert_parity(
            "seeded-read",
            "let c = read_file(\"@data/s.txt\")\nlet ls = read_lines(\"@data/s.txt\")\n",
            Grant::ReadOnly,
            &[("s.txt", "line1\nline2\n")],
        );
        assert!(seeded.result.is_ok(), "seeded: {:?}", seeded.result);
        assert_triples_numbered("seeded-read", &seeded.events, 2);
    }

    /// AVT-AT-02: host call より前の文の消費の `BudgetCharged` が `HostCallStarted` より前に、host call
    /// 自身の課金が次の flush 点以降に出る（VM で確かめ、tree と一致する）。
    #[test]
    fn avt_at_02_flush_before_host_call_matches_tree() {
        let source = "let i = 0\nwhile i < 3\n    i = i + 1\nend\nwrite_file(\"@data/out.txt\", \"hello\")\n";
        let observed = assert_parity("flush", source, Grant::ReadWrite, &[]);
        assert!(observed.result.is_ok(), "flush: {:?}", observed.result);
        let started = observed
            .events
            .iter()
            .position(|e| matches!(e, AuditEvent::HostCallStarted { .. }))
            .expect("HostCallStarted");
        let finished = observed
            .events
            .iter()
            .position(|e| matches!(e, AuditEvent::HostCallFinished { .. }))
            .expect("HostCallFinished");
        // host call より前の fuel 消費が Started より前に flush されている。
        assert!(
            observed.events[..started].iter().any(|e| matches!(
                e,
                AuditEvent::BudgetCharged {
                    resource: BudgetResource::Fuel,
                    ..
                }
            )),
            "Started より前に fuel の BudgetCharged がある: {:?}",
            observed.events
        );
        // host call 自身の課金（request bytes・host call 回数）は Finished の後の flush 点で出る。
        let after: Vec<BudgetResource> = observed.events[finished + 1..]
            .iter()
            .filter_map(|e| match e {
                AuditEvent::BudgetCharged { resource, .. } => Some(*resource),
                _ => None,
            })
            .collect();
        let before: Vec<BudgetResource> = observed.events[..started]
            .iter()
            .filter_map(|e| match e {
                AuditEvent::BudgetCharged { resource, .. } => Some(*resource),
                _ => None,
            })
            .collect();
        assert!(after.contains(&BudgetResource::Fuel), "after: {after:?}");
        assert!(
            after.contains(&BudgetResource::HostRequestBytes),
            "after: {after:?}"
        );
        assert!(
            !before.contains(&BudgetResource::HostRequestBytes),
            "before: {before:?}"
        );
    }

    /// AVT-AT-03（単発）: `host_effects_may_remain` は Committed / Unknown の host call を行った実行で
    /// true、deny だけの実行で false（tree と一致）。
    #[test]
    fn avt_at_03_host_effects_flag_matches_tree() {
        let allow = assert_parity("flag-allow", ALLOW_SOURCE, Grant::ReadWrite, &[]);
        assert!(allow.host_effects_may_remain);
        let deny_only = assert_parity("flag-deny", ALL_CAUGHT_SOURCE, Grant::None, &[]);
        assert!(!deny_only.host_effects_may_remain);
    }

    /// REPL の入力列を tree で回し、入力ごとの観測を返す（`src/main.rs` の tree REPL ループを模す）。
    fn tree_repl(inputs: &[&str], grant: Grant) -> Vec<Observed> {
        let dir = temp_dir("tree-repl");
        let mut evaluator = Evaluator::with_budget(budget());
        evaluator.set_capabilities(capabilities(grant, &dir));
        let mut observed = Vec::new();
        for (index, input) in inputs.iter().enumerate() {
            if index > 0 {
                evaluator.rearm_budget_for_repl(
                    budget(),
                    Arc::new(crate::budget::SystemMonotonicClock::new()),
                    crate::budget::CancellationToken::new(),
                );
            }
            evaluator.enable_audit_emission();
            let program = parse(input);
            let result = evaluator.run_repl_submission(&program, input.len() as u64);
            evaluator.flush_charges_into_audit_events();
            observed.push(Observed {
                events: evaluator.drain_audit_events(),
                host_effects_may_remain: evaluator.host_effects_may_remain(),
                result,
            });
        }
        let _ = std::fs::remove_dir_all(&dir);
        observed
    }

    /// REPL の入力列を VM で回し、入力ごとの観測を返す（`src/main.rs` の VM REPL ループを模す）。
    fn vm_repl(inputs: &[&str], grant: Grant) -> Vec<Observed> {
        let dir = temp_dir("vm-repl");
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(budget());
        vm.set_capabilities(capabilities(grant, &dir));
        let mut observed = Vec::new();
        for input in inputs {
            vm.begin_repl_submission(budget());
            vm.enable_audit_emission();
            let program = parse(input);
            vm.charge_link_graph(input.len() as u64, &program, &[])
                .expect("link 課金");
            let chunk = compiler.compile_repl_line(&program).expect("compile");
            let result = vm.run_repl_chunk(chunk);
            vm.flush_charges_into_audit_events();
            observed.push(Observed {
                events: vm.drain_audit_events(),
                host_effects_may_remain: vm.host_effects_may_remain(),
                result,
            });
        }
        let _ = std::fs::remove_dir_all(&dir);
        observed
    }

    /// AVT-AT-03（REPL）: 入力ごとに operation_id が 0 へ戻り、flag も入力ごとに戻る（tree と一致）。
    #[test]
    fn avt_at_03_repl_resets_operation_id_and_flag_per_submission() {
        let inputs = [
            "write_file(\"@data/r.txt\", \"one\")\nappend_file(\"@data/r.txt\", \"two\")\n",
            "let c = read_file(\"@data/r.txt\")\n",
            "let n = 0\ntry\n    read_file(\"@data/missing.txt\")\ncatch e\n    n = 1\nend\n",
        ];
        // 3 つ目の入力は ReadWrite の grant の下での host error（Allow・Unknown でない読み込み失敗）。
        let tree = tree_repl(&inputs, Grant::ReadWrite);
        let vm = vm_repl(&inputs, Grant::ReadWrite);
        assert_eq!(tree.len(), vm.len());
        for (index, (t, v)) in tree.iter().zip(&vm).enumerate() {
            assert_same(&format!("repl-{index}"), t, v);
        }
        assert_triples_numbered("repl-1", &tree[0].events, 2);
        assert_triples_numbered("repl-2", &tree[1].events, 1);
        assert_triples_numbered("repl-3", &tree[2].events, 1);
        assert!(tree[0].host_effects_may_remain, "書き込みの入力");
        assert!(
            !tree[1].host_effects_may_remain,
            "読み込みだけの入力では戻る"
        );

        // deny だけの入力の列でも flag は false のまま（入力をまたいで持ち越さない）。
        let deny_inputs =
            ["try\n    write_file(\"@data/r.txt\", \"x\")\ncatch e\n    let m = 1\nend\n"];
        let tree = tree_repl(&deny_inputs, Grant::None);
        let vm = vm_repl(&deny_inputs, Grant::None);
        assert_same("repl-deny", &tree[0], &vm[0]);
        assert!(!tree[0].host_effects_may_remain);
    }

    /// AVT-AT-04: Path は canonical label の HMAC、Body は既定 policy で `Omitted`。label を取れない
    /// route 前の拒否（mount の無い path・未 grant）でも tree と同じ `original_bytes`。
    #[test]
    fn avt_at_04_redaction_and_label_match_tree() {
        let allow = assert_parity("redaction-allow", ALLOW_SOURCE, Grant::ReadWrite, &[]);
        let fields: Vec<&AuditField> = allow
            .events
            .iter()
            .filter_map(|e| match e {
                AuditEvent::HostCallStarted { request, .. } => Some(request.fields.values()),
                AuditEvent::CapabilityDecision { resource, .. } => Some(resource.fields.values()),
                AuditEvent::HostCallFinished { response, .. } => Some(response.fields.values()),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(
            fields.iter().any(|f| matches!(
                f,
                AuditField::HmacSha256 {
                    class: AuditFieldClass::Path,
                    ..
                }
            )),
            "Path は HMAC: {fields:?}"
        );
        assert!(
            fields.iter().any(|f| matches!(
                f,
                AuditField::Omitted {
                    class: AuditFieldClass::Body,
                    ..
                }
            )),
            "Body は Omitted: {fields:?}"
        );
        assert!(
            !fields.iter().any(|f| matches!(
                f,
                AuditField::Revealed {
                    class: AuditFieldClass::Path | AuditFieldClass::Body,
                    ..
                }
            )),
            "既定 policy では Path・Body を平文で出さない: {fields:?}"
        );

        // route 前の拒否（mount 形式でない path・存在しない mount）と未 grant。
        let route_denied = "let n = 0\n\
    try\n    read_file(\"plain/relative.txt\")\ncatch e\n    n = n + 1\nend\n\
    try\n    read_file(\"@nomount/x.txt\")\ncatch e\n    n = n + 1\nend\n";
        for grant in [Grant::ReadWrite, Grant::None] {
            let observed = assert_parity("route-denied", route_denied, grant, &[]);
            assert!(observed.result.is_ok(), "{grant:?}: {:?}", observed.result);
            assert_eq!(
                decisions(&observed.events),
                vec![CapabilityDecisionKind::Deny; 2],
                "{grant:?}"
            );
        }
    }

    /// AVT-AT-05（補助）: buffer へ積むことと drain は課金・結果を変えない。sink 無しの経路の観測挙動
    /// 全体は、既存の test（`tests/audit_*.rs`・`tests/differential.rs`・`tests/integration.rs`・golden
    /// fixture）が無改変で緑であることで確かめる（`cargo test`）。
    #[test]
    fn avt_at_05_buffering_does_not_change_usage() {
        let dir = temp_dir("vm-usage");
        let program = parse(ALLOW_SOURCE);
        let chunk = Compiler::new().compile(&program).expect("compile に失敗");
        let mut vm = Vm::with_budget(chunk, budget());
        vm.enable_audit_emission();
        vm.set_capabilities(capabilities(Grant::ReadWrite, &dir));
        vm.run().expect("allow の source は成功する");
        let before = vm.budget_usage();
        let drained = vm.drain_audit_events();
        assert_eq!(host_call_events(&drained).len(), 12, "4 builtin の triple");
        assert_eq!(vm.budget_usage(), before, "drain は課金を変えない");
        assert!(vm.drain_audit_events().is_empty(), "drain の後は空");
        assert!(vm.host_effects_may_remain(), "drain しても flag は戻さない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// AHB-AT-02（VM の CLI 経路。`Compiler`・`Vm` の直呼びは監査を通さない）: `print` 以外の context builtin（未 grant。`env` を含む）・
    /// fs builtin・charge だけの script を 1,000 回以上まわしても、監査の buffer と accumulator の確定済みは
    /// 空のまま。flag を立てた同じ script は buffer に積む（flag が積む・積まないを決める）。
    #[test]
    fn ahb_at_02_vm_without_emission_buffers_nothing() {
        let source = "let i = 0\nlet s = 0\nwhile i < 1100\n\
            try\n  now()\ncatch e\n  s = s + 1\nend\n\
            try\n  input()\ncatch e\n  s = s + 1\nend\n\
            try\n  env(\"K\")\ncatch e\n  s = s + 1\nend\n\
            try\n  read_file(\"@data/missing.txt\")\ncatch e\n  s = s + 1\nend\n\
            i = i + 1\nend\n";
        let run = |enabled: bool| {
            let dir = temp_dir("ahb-vm");
            let program = parse(source);
            let chunk = Compiler::new().compile(&program).expect("compile に失敗");
            let mut vm = Vm::with_budget(chunk, budget());
            if enabled {
                vm.enable_audit_emission();
            }
            vm.set_capabilities(capabilities(Grant::None, &dir));
            vm.run().expect("catch するので成功する");
            let _ = std::fs::remove_dir_all(&dir);
            (vm.audit_buffered_counts(), vm.budget_usage())
        };
        let (off, usage_off) = run(false);
        let (on, usage_on) = run(true);
        assert_eq!(off, (0, 0));
        assert!(on.0 > 4000, "flag を立てた実行は triple を積む: {on:?}");
        assert_eq!(usage_off, usage_on, "flag は課金を変えない");
    }
}

/// audit-vm-slice-fuel-a: side table の chunk の課金と compile の途中の上限（AVSF-AT-05 の (2)・(3)）。
#[cfg(test)]
mod avsf_side_table_tests {
    use super::*;
    use crate::compiler::{Compiler, LimitedCompileError};
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn parse(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗")
    }

    /// local を作らない else の無い if を `d` 段入れ子にした source。
    fn nested_ifs(d: usize) -> String {
        let mut source = String::from("let a = 1\n");
        for _ in 0..d {
            source.push_str("if a == 1\n");
        }
        source.push_str("a = 2\n");
        for _ in 0..d {
            source.push_str("end\n");
        }
        source
    }

    /// chunk 木の課金値を Q1 の式で数える（root と全 prototype）。
    fn expected_chunk_bytes(chunk: &Chunk) -> u64 {
        let own = crate::budget::heap_size::bytecode_chunk_with_capture_names(
            chunk.code.len() as u64,
            chunk.constants.len() as u64,
            chunk.yield_points.len() as u64,
            chunk.yield_jump_source_count() as u64,
            chunk.capture_names.len() as u64,
        );
        own + chunk
            .prototypes
            .iter()
            .map(|proto| expected_chunk_bytes(&proto.chunk))
            .sum::<u64>()
    }

    /// AVSF-AT-05 (2): VM の adopt の直後の live heap が、chunk ごとの要素と飛び元の数から Q1 の式で
    /// 計算した値と一致し、入れ子の段数について単調に増える。
    #[test]
    fn avsf_at_05_adopt_charges_side_table_by_formula() {
        let mut previous = 0;
        for d in [1usize, 16, 200] {
            let chunk = Compiler::new()
                .compile_repl_line(&parse(&nested_ifs(d)))
                .expect("compile");
            let expected = expected_chunk_bytes(chunk.chunk());
            // 飛び元は入れ子の段数とともに増える。vm-parity-for-iter-peak-heap で else の無い `if` の偽の経路に
            // 空の `else` の frame の入口と出口（`HeapFrameEnter`・`HeapFrameExit`）が入り、段ごとの block の
            // 末尾が別の命令の位置に分かれたので、段数の 2 乗ではなく段数に比例して増える（内側の段の
            // `then` の末尾から外側の段の `then` の末尾へ飛ぶ `Jump` が段ごとに 1 つ）。判断役が選択
            // （issue #603）、Q2=A: 「2 乗以上」は AVSF-AT-05 の受入基準ではなく当時の lowering の入力の形の
            // 確かめだったので、今の lowering の値に書き換え、式との一致と単調な増加の検査は残す。
            assert_eq!(chunk.chunk().yield_jump_source_count(), d - 1);
            let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
            let before = vm.budget_usage().live_heap_bytes;
            let root = Rc::new(chunk.into_inner());
            let tokens = vm.charge_chunk_tree(&root).expect("課金");
            let charged = vm.budget_usage().live_heap_bytes - before;
            assert_eq!(charged, expected, "d = {d}");
            assert!(charged > previous, "d = {d} で単調に増える");
            previous = charged;
            drop(tokens);
        }
    }

    /// AVSF-AT-05 (3): 小さな `max_live_heap_bytes` では compile の途中で止まり、積んだ数は上限以下で、
    /// VM は実行の前に `BudgetExceeded(HeapBytes)` を返す。
    #[test]
    fn avsf_at_05_compile_stops_at_side_table_limit() {
        let program = parse(&nested_ifs(200));
        let limit_units = 100;
        let mut compiler = Compiler::new();
        let (result, used) = compiler.compile_repl_line_limited_for_test(&program, limit_units);
        let units = match result {
            Err(LimitedCompileError::SideTableExceeded { units }) => units,
            other => panic!("上限で止まる: {other:?}"),
        };
        assert!(units > limit_units);
        assert!(
            used <= limit_units,
            "積んだ数 {used} は上限 {limit_units} 以下"
        );

        // VM の run の経路の値: limit = max_live_heap_bytes、used・reserved = ledger、requested = 16 × units。
        let mut config = BudgetConfig::for_legacy(1_000_000, 1_000_000);
        config.max_live_heap_bytes = 2_000;
        let vm = Vm::new_repl_with_budget(config);
        let limit = vm.side_table_compile_limit();
        assert_eq!(limit, (2_000 - vm.budget_usage().live_heap_bytes) / 16);
        let mut compiler = Compiler::new();
        let error = match compiler.compile_repl_line_limited(&program, limit) {
            Err(LimitedCompileError::SideTableExceeded { units }) => {
                vm.side_table_exceeded_error(units)
            }
            other => panic!("上限で止まる: {other:?}"),
        };
        assert_eq!(error.kind(), Some(crate::error::ErrorKind::HeapLimit));
        assert_eq!(
            vm.take_pending_budget_resource(),
            Some(crate::budget::BudgetResource::HeapBytes)
        );
        // 上限なしの compile は今までどおり通り、adopt の課金で同じく止まる（新しく落ちる script は増えない）。
        let chunk = Compiler::new()
            .compile_repl_line(&program)
            .expect("上限なしの compile");
        let mut vm = Vm::new_repl_with_budget(config);
        assert!(vm.run_repl_chunk(chunk).is_err());
    }
}

/// audit-vm-slice-fuel-b1: callback の明示の状態の有界性（VSB1-AT-04）。
#[cfg(test)]
mod vsb1_callback_state_tests {
    use super::*;
    use crate::compiler::Compiler;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn compile(source: &str) -> VerifiedChunk {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗");
        Compiler::new()
            .compile_repl_line(&program)
            .expect("compile")
    }

    /// slice fuel 1 で callback の入れ子の中で何度も yield させ、各 yield の時点で callback の状態の数が
    /// frame の数以下で、待っている深さが狭義に増えることを確かめる。完了後は状態が残らない。
    #[test]
    fn vsb1_at_04_callback_states_are_bounded_by_frames() {
        let source = "fn rec(n)\n  if n <= 0\n    return [n]\n  end\n  return map([n, n], fn(x)\n    return len(filter(rec(x - 1), fn(y)\n      return y >= 0\n    end))\n  end)\nend\nlet r = rec(4)\n";
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.set_slice_fuel(Some(1));
        let mut step = vm.run_repl_chunk_resumable(compile(source));
        let mut yields = 0;
        let mut max_states = 0;
        loop {
            match step {
                VmRunStep::Done(result) => {
                    result.expect("完了する");
                    break;
                }
                VmRunStep::Yielded(_) => {
                    yields += 1;
                    let states = vm.callback_states.len();
                    assert!(states <= vm.frames.len(), "{states} > {}", vm.frames.len());
                    assert!(
                        vm.callback_states
                            .windows(2)
                            .all(|pair| pair[0].wait_depth < pair[1].wait_depth)
                    );
                    assert!(
                        vm.callback_states
                            .iter()
                            .all(|state| state.wait_depth <= vm.frames.len())
                    );
                    max_states = max_states.max(states);
                    step = vm.resume_repl_chunk();
                }
            }
        }
        assert!(yields > 0);
        // rec(4) の中で map と filter が交互に入れ子になる。
        assert!(max_states >= 4, "{max_states}");
        assert!(vm.callback_states.is_empty());
    }

    /// callback の外の try で捕まえた error と未捕捉の error の後に、callback の状態が残らない。
    #[test]
    fn vsb1_at_03_callback_states_are_discarded_on_unwind() {
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.run_repl_chunk(compile(
            "let k = 0\ntry\n  let r = map([1, 0], fn(x)\n    return map([x], fn(y)\n      return 1 / y\n    end)\n  end)\ncatch e\n  k = 1\nend\n",
        ))
        .expect("捕まえる");
        assert!(vm.callback_states.is_empty());
        assert!(
            vm.run_repl_chunk(compile("each([1, 0], fn(x)\n  let z = 1 / x\nend)\n"))
                .is_err()
        );
        assert!(vm.callback_states.is_empty());
    }
}

/// audit-vm-slice-fuel-b2a: bulk builtin の途中状態の畳み方と、compiler の印（VSB2A-AT-01・02）。
#[cfg(test)]
mod vsb2a_bulk_state_tests {
    use super::*;
    use crate::compiler::Compiler;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn compile(source: &str) -> VerifiedChunk {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗");
        Compiler::new()
            .compile_repl_line(&program)
            .expect("compile")
    }

    /// 印を置いた `CallBuiltin` の数（root の chunk と関数の chunk の合計）。
    /// 経路の条件を持つ印（builtin 名を大域の束縛が上書きしたときだけ効く印。audit-vm-slice-fuel-b2b）は
    /// 数えない。
    fn bulk_marks(chunk: &Chunk) -> usize {
        chunk
            .bulk_yield_calls
            .iter()
            .filter(|call| call.cond.is_none())
            .count()
            + chunk
                .prototypes
                .iter()
                .map(|prototype| bulk_marks(&prototype.chunk))
                .sum::<usize>()
    }

    /// VSB2A-AT-01: compiler は tree が式 frame で進める `join`・`contains`・`sort` の呼び出しにだけ印を置く
    /// （親が式 frame でない引数の中・静的な束縛で user 関数に解決する呼び出しには置かない）。
    #[test]
    fn vsb2a_at_01_marks_only_framed_bulk_calls() {
        let cases: &[(&str, usize)] = &[
            ("let xs = [1]\nlet s = sort(xs)\n", 1),
            ("let xs = [1]\njoin(xs, \",\")\n", 1),
            ("let xs = [1]\nlet n = len(join(xs, \",\")) + 1\n", 1),
            (
                "let xs = [1]\nlet b = contains(xs, 1) and contains(sort(xs), 1)\n",
                3,
            ),
            ("fn f(xs)\n  return sort(xs)\nend\n", 1),
            ("let xs = [1]\nlet p = pop(sort(xs))\n", 0),
            ("let xs = [1]\nlet p = now(sort(xs))\n", 0),
            ("let xs = [1]\nlet n = len(xs)\n", 0),
            ("fn g(sort)\n  return sort([1])\nend\n", 0),
        ];
        for (source, expected) in cases {
            let chunk = compile(source);
            assert_eq!(bulk_marks(chunk.chunk()), *expected, "{source}");
        }
    }

    /// VSB2A-AT-02: chunk の境界で中断した呼び出しを `abort_suspended_repl_chunk` で畳むと、bulk の途中
    /// 状態が残らない。resume して完了したときも残らない。
    #[test]
    fn vsb2a_at_02_bulk_state_is_discarded_on_abort_and_done() {
        let source = "let s = sort(range(0, 600))\nlet t = join(s, \",\")\n";
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.set_slice_fuel(Some(1));
        let mut step = vm.run_repl_chunk_resumable(compile(source));
        let mut suspended_in_bulk = 0;
        loop {
            match step {
                VmRunStep::Done(result) => {
                    result.expect("完了する");
                    break;
                }
                VmRunStep::Yielded(_) => {
                    if vm.bulk_call.is_some() {
                        suspended_in_bulk += 1;
                    }
                    step = vm.resume_repl_chunk();
                }
            }
        }
        assert!(suspended_in_bulk >= 3, "{suspended_in_bulk}");
        assert!(vm.bulk_call.is_none());

        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.set_slice_fuel(Some(1));
        let mut step = vm.run_repl_chunk_resumable(compile(source));
        while vm.bulk_call.is_none() {
            assert!(matches!(step, VmRunStep::Yielded(_)), "bulk の中で中断する");
            step = vm.resume_repl_chunk();
        }
        vm.abort_suspended_repl_chunk();
        assert!(vm.bulk_call.is_none());
        assert!(vm.callback_states.is_empty());
    }

    /// VSB2A-AT-02: chunk の途中の error（fuel の上限）と、呼び出しの直後の error を try で捕まえた後に、bulk の
    /// 途中状態が残らない。
    #[test]
    fn vsb2a_at_02_bulk_state_is_discarded_on_errors() {
        let run_to_end = |vm: &mut Vm, source: &str| {
            let mut step = vm.run_repl_chunk_resumable(compile(source));
            loop {
                match step {
                    VmRunStep::Done(result) => return result,
                    VmRunStep::Yielded(_) => step = vm.resume_repl_chunk(),
                }
            }
        };
        // `range(0, 600)` までで約 613 の fuel を使い、`sort` の後の chunk で 900 を使い切る。
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(900, 1_000_000));
        vm.set_slice_fuel(Some(1));
        let error = run_to_end(&mut vm, "let s = sort(range(0, 600))\n").expect_err("fuel の上限");
        assert_eq!(error.kind(), Some(crate::error::ErrorKind::StepLimit));
        assert!(vm.bulk_call.is_none());

        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.set_slice_fuel(Some(1));
        run_to_end(
            &mut vm,
            "let k = 0\ntry\n  let n = join(range(0, 600), \",\") - 1\ncatch e\n  k = 1\nend\n",
        )
        .expect("捕まえる");
        assert!(vm.bulk_call.is_none());
    }
}

/// audit-vm-slice-fuel-b2b: 経路の条件の表と、条件を持つ判定点の有界性・課金（VSB2B-AT-02）。
#[cfg(test)]
mod vsb2b_route_cond_tests {
    use super::*;
    use crate::chunk::{BulkYieldCall, RouteCond, YieldPointKind};
    use crate::compiler::{Compiler, LimitedCompileError};
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn parse(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗")
    }

    fn compile(source: &str) -> VerifiedChunk {
        Compiler::new()
            .compile_repl_line(&parse(source))
            .expect("compile")
    }

    /// root と全 prototype の chunk。
    fn chunks(chunk: &Chunk) -> Vec<&Chunk> {
        let mut out = vec![chunk];
        for proto in &chunk.prototypes {
            out.extend(chunks(&proto.chunk));
        }
        out
    }

    fn conditioned(chunk: &Chunk) -> usize {
        chunk
            .yield_points
            .iter()
            .filter(|p| p.cond.is_some())
            .count()
            + chunk
                .bulk_yield_calls
                .iter()
                .filter(|c| c.cond.is_some())
                .count()
    }

    fn route_jumps(chunk: &Chunk) -> usize {
        chunk
            .code
            .iter()
            .filter(|op| matches!(op, OpCode::JumpIfGlobalDefined(..)))
            .count()
    }

    /// 経路の判定が違う呼び出し（式の operand の位置の `pop`・`len`）を `d` 段入れ子にした source。共有の形
    /// （`pop(pop(...))`）と、引数が識別子 1 個だけの形（`pop(ys)`・`len(ys)`）と bulk builtin を含む。
    fn nested_routes(d: usize) -> String {
        let mut body = String::from("join(ys, \",\")");
        for _ in 0..d {
            body = format!("pop({body})");
        }
        format!(
            "fn g(xs)\n  let ys = xs\n  return [{body}, pop(ys)] + len(ys)\nend\nfn h(xs)\n  return [len(pop(ys2(xs)))]\nend\n"
        )
    }

    /// chunk 木の課金値を §5.1 の今の式で数える（条件を持つ判定点も「判定点の要素数」の項に入り、
    /// 条件の表は入らない）。
    fn expected_chunk_bytes(chunk: &Chunk) -> u64 {
        chunks(chunk)
            .into_iter()
            .map(|c| {
                crate::budget::heap_size::bytecode_chunk_with_capture_names(
                    c.code.len() as u64,
                    c.constants.len() as u64,
                    c.yield_points.len() as u64,
                    c.yield_jump_source_count() as u64,
                    c.capture_names.len() as u64,
                )
            })
            .sum()
    }

    /// VSB2B-AT-02 (1): 経路の判定が両方で同じ呼び出しだけの source では、条件を持つ要素と条件の表が
    /// 無く、代表の source の要素の列は条件の導入前と同じである。
    #[test]
    fn vsb2b_at_02_same_route_decision_has_no_conditions() {
        let sources = [
            // 上書きしない形（ユーザー関数・builtin 名でない呼び出し）
            "fn f(n)\n  return n\nend\nlet a = f(1) + f(2)\n",
            // 使う位置より前に宣言した形（静的な束縛）
            "fn g(len)\n  return len(1) + 1\nend\nfn k()\n  let pop = fn(x)\n    return x\n  end\n  return pop(1) + 1\nend\n",
            // 引数が呼び出しを含む `len` など（両経路で式 frame）
            "fn h(n)\n  return [n]\nend\nlet a = len(h(1)) + 1\nlet b = sort(h(2))\n",
            // 文の値の e1 の形でない callback・bulk builtin（両経路で式 frame）
            "fn h(n)\n  return [n]\nend\nlet a = join(h(1), \",\")\n",
        ];
        for source in sources {
            let chunk = compile(source);
            for c in chunks(chunk.chunk()) {
                assert_eq!(conditioned(c), 0, "{source}");
                assert!(c.route_conds.is_empty(), "{source}");
            }
        }
        // 代表の source の要素の列（ip・種類・到着）を固定値と比べる（条件の導入前の lowering と同じ）。
        let chunk = compile("fn h(n)\n  return [n]\nend\nlet a = len(h(1)) + 1\n");
        let points: Vec<String> = chunk
            .chunk()
            .yield_points
            .iter()
            .map(|p| format!("{}:{:?}:{:?}", p.ip, p.kind, p.arrival))
            .collect();
        assert_eq!(
            points.join(" "),
            "0:Statement:Any 3:Statement:Any 4:ExprEntry:Any 5:ExprEntry:Any 14:ExprEntry:Any \
             21:Operand:Counted { fallthrough: true, sources: [], exception: false } \
             22:Operand:Counted { fallthrough: true, sources: [], exception: false } \
             26:Operand:Counted { fallthrough: true, sources: [24], exception: false } \
             28:Operand:Counted { fallthrough: true, sources: [], exception: false } \
             32:BlockEnd:Any"
        );
    }

    /// 1 つの chunk の要素の列（ip・種類・到着）。
    fn point_list(chunk: &Chunk) -> String {
        chunk
            .yield_points
            .iter()
            .map(|p| format!("{}:{:?}:{:?}", p.ip, p.kind, p.arrival))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// chunk 木の課金値（`charge_chunk_tree` の実測）。
    fn charged_bytes(chunk: VerifiedChunk) -> u64 {
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        let before = vm.budget_usage().live_heap_bytes;
        let root = Rc::new(chunk.into_inner());
        let tokens = vm.charge_chunk_tree(&root).expect("課金");
        let charged = vm.budget_usage().live_heap_bytes - before;
        drop(tokens);
        charged
    }

    /// VSB2B-AT-02 (1) の例外（判断役が選択（PR #609）、Q1=A）: 上書きしない共有の形の
    /// `push(識別子, 呼び出しを含む式)` は、条件を持つ要素が 0 件のまま、push の user 経路の第 1 引数の後の
    /// `Operand` が導入前より 1 つだけ増え（user 経路だけの命令列の末尾。builtin 経路から `Jump` で来た到着では
    /// 効かない）、VM の chunk の heap の課金値が 16 増える。`push(識別子, 呼び出しを含まない式)` は変わらない。
    #[test]
    fn vsb2b_at_02_push_user_path_operand_is_the_only_exception() {
        const OPERAND: &str =
            "Operand:Counted { fallthrough: true, sources: [], exception: false }";
        // (source, 調べる chunk の名前, 導入前の列, 導入後の列, 導入前の課金値, 導入後の課金値)。導入前の値は
        // main `9469a8c` で compile して測ったもの。関数 `g` の 2 件は、vm-parity-binding-slot-heap が本体の
        // 直下の `let xs` に `HeapBinding` を 1 つ出すので、導入前・導入後のどちらも、その命令より後ろの ip が
        // 1 ずれ、課金値が 16（§5.1 の opcode 1 つ）増える（決定記録 Q3=A）。
        let cases: [(&str, &str, String, String, u64, u64); 4] = [
            (
                "fn h(n)\n  return n\nend\nlet xs = [1]\npush(xs, h(2))\n",
                "<main>",
                format!(
                    "0:Statement:Any 3:Statement:Any 11:Statement:Any 12:ExprEntry:Any 26:ExprEntry:Any \
                     33:{OPERAND} 34:{OPERAND} 39:BlockEnd:Any"
                ),
                format!(
                    "0:Statement:Any 3:Statement:Any 11:Statement:Any 12:ExprEntry:Any 26:{OPERAND} \
                     26:ExprEntry:Any 33:{OPERAND} 34:{OPERAND} 39:BlockEnd:Any"
                ),
                1184,
                1200,
            ),
            (
                "fn h(n)\n  return n\nend\nfn g()\n  let xs = [1]\n  push(xs, h(2))\nend\n",
                "g",
                format!(
                    "0:Statement:Any 8:Statement:Any 9:ExprEntry:Any 23:ExprEntry:Any 30:{OPERAND} \
                     31:{OPERAND} 36:BlockEnd:Any"
                ),
                format!(
                    "0:Statement:Any 8:Statement:Any 9:ExprEntry:Any 23:{OPERAND} 23:ExprEntry:Any \
                     30:{OPERAND} 31:{OPERAND} 36:BlockEnd:Any"
                ),
                1392,
                1408,
            ),
            (
                "let xs = [1]\npush(xs, 1)\n",
                "<main>",
                "0:Statement:Any 8:Statement:Any 30:BlockEnd:Any".to_string(),
                "0:Statement:Any 8:Statement:Any 30:BlockEnd:Any".to_string(),
                736,
                736,
            ),
            (
                "fn g()\n  let xs = [1]\n  push(xs, 1)\nend\n",
                "g",
                "0:Statement:Any 8:Statement:Any 30:BlockEnd:Any".to_string(),
                "0:Statement:Any 8:Statement:Any 30:BlockEnd:Any".to_string(),
                944,
                944,
            ),
        ];
        for (source, name, before, after, before_bytes, after_bytes) in cases {
            let chunk = compile(source);
            for c in chunks(chunk.chunk()) {
                assert_eq!(conditioned(c), 0, "{source}");
                assert!(c.route_conds.is_empty(), "{source}");
            }
            let target = chunks(chunk.chunk())
                .into_iter()
                .find(|c| c.name == name)
                .expect("chunk");
            assert_eq!(point_list(target), after, "{source}");
            // 導入前の列との差は push の user 経路の `Operand` 1 つだけ（その要素を除くと導入前の列になる）。
            let changed = before != after;
            if changed {
                let removed: Vec<String> = target
                    .yield_points
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| {
                        let next_same_ip =
                            target.yield_points.get(i + 1).is_some_and(|q| q.ip == p.ip);
                        // 増えたのは、同じ ip の `ExprEntry`（共有の引数の入口）の直前の `Operand`。
                        (!(p.kind == YieldPointKind::Operand && next_same_ip))
                            .then(|| format!("{}:{:?}:{:?}", p.ip, p.kind, p.arrival))
                    })
                    .collect();
                assert_eq!(removed.join(" "), before, "{source}");
                assert_eq!(removed.len() + 1, target.yield_points.len(), "{source}");
            }
            // 導入前・導入後の課金値は版 2 の式で測ったもの。版 3（vm-parity-binding-journal-heap）で足した定義の
            // 時点の捕捉の名前の列の要素の項（1 つ 16）は、この比べ方の対象の外なので差し引く。
            let capture_bytes: u64 = chunks(chunk.chunk())
                .iter()
                .map(|c| 16 * c.capture_names.len() as u64)
                .sum();
            assert_eq!(
                charged_bytes(chunk) - capture_bytes,
                after_bytes,
                "{source}"
            );
            assert_eq!(
                after_bytes - before_bytes,
                if changed { 16 } else { 0 },
                "{source}"
            );
        }
    }

    /// VSB2B-AT-02 (2): 経路の判定が違う呼び出しを `d` 段入れ子にしても、各 chunk の条件の表の要素の数は
    /// 2 × `JumpIfGlobalDefined` の数以下で、chunk の heap の課金値は §5.1 の今の式どおりになる。
    #[test]
    fn vsb2b_at_02_route_cond_table_is_bounded_and_charged_by_formula() {
        // 表の要素と印は固定長（`Copy`）。
        fn assert_copy<T: Copy>() {}
        assert_copy::<RouteCond>();
        assert_copy::<BulkYieldCall>();
        for d in [1usize, 8, 64] {
            let chunk = compile(&nested_routes(d));
            let mut total_conditioned = 0;
            for c in chunks(chunk.chunk()) {
                let jumps = route_jumps(c);
                assert!(
                    c.route_conds.len() <= 2 * jumps,
                    "d = {d}: 表 {} ≤ 2 × {jumps}",
                    c.route_conds.len()
                );
                for (index, entry) in c.route_conds.iter().enumerate() {
                    assert!(
                        matches!(
                            c.code.get(entry.jump_ip),
                            Some(OpCode::JumpIfGlobalDefined(..))
                        ),
                        "d = {d}: 条件 {index} の ip は経路を分ける命令"
                    );
                    assert!(entry.outer.is_none_or(|outer| (outer as usize) < index));
                }
                total_conditioned += conditioned(c);
            }
            assert!(total_conditioned >= d, "d = {d}: 条件を持つ要素がある");
            let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 1_000_000));
            let expected = expected_chunk_bytes(chunk.chunk());
            let before = vm.budget_usage().live_heap_bytes;
            let root = Rc::new(chunk.into_inner());
            let tokens = vm.charge_chunk_tree(&root).expect("課金");
            assert_eq!(
                vm.budget_usage().live_heap_bytes - before,
                expected,
                "d = {d}"
            );
            drop(tokens);
        }
    }

    /// VSB2B-AT-02 (3): 小さな上限では、条件を持つ要素も compile の途中の上限に数えて止まる。
    #[test]
    fn vsb2b_at_02_conditioned_points_count_toward_compile_limit() {
        let source = nested_routes(32);
        let chunk = compile(&source);
        let (mut total, mut unconditioned) = (0u64, 0u64);
        for c in chunks(chunk.chunk()) {
            for p in &c.yield_points {
                total += p.units();
                if p.cond.is_none() {
                    unconditioned += p.units();
                }
            }
        }
        assert!(unconditioned < total, "条件を持つ要素がある");
        // 条件を持たない要素だけなら収まる上限で、条件を持つ要素を数えると超える。
        let limit = total - 1;
        assert!(limit >= unconditioned);
        let mut compiler = Compiler::new();
        let (result, used) = compiler.compile_repl_line_limited_for_test(&parse(&source), limit);
        match result {
            Err(LimitedCompileError::SideTableExceeded { units }) => assert!(units > limit),
            other => panic!("上限で止まる: {other:?}"),
        }
        assert!(used <= limit);
    }
}

#[cfg(test)]
mod repl_error_fuel_tests {
    //! vm-parity-repl-error-fuel（RFE-AT-03）: VM の REPL の入力の rollback は language-state だけを戻し、
    //! tree と同じく消費した fuel を committed のまま usage に残す。CLI の VM REPL と同じ組み立て
    //! （`Vm::new_repl_with_budget` をそのまま使う経路）と、監査の失敗で中断を畳む
    //! `abort_suspended_repl_chunk` の経路で確かめる（`Engine::run` の VM 経路は `src/embedding.rs`）。

    use std::sync::Arc;

    use super::*;
    use crate::compiler::Compiler;
    use crate::eval::Evaluator;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn budget() -> BudgetConfig {
        BudgetConfig::for_legacy(1_000_000, 1_000_000)
    }

    fn parse(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗")
    }

    /// 前の入力の `n` が rollback された値（10）で見えなければ runtime error になる入力。
    const PROBE: &str = "if n != 10\n  let fail = 1 / 0\nend\nlet probe = n + 1\n";
    const INPUTS: [&str; 3] = [
        "let n = 10\nlet xs = [1]\n",
        "let i = 0\nwhile i < 20\n  push(xs, i)\n  i = i + 1\nend\nn = 20\nlet boom = 1 / 0\n",
        PROBE,
    ];

    /// tree の REPL（`src/main.rs` の tree REPL ループと同じ組み立て）で入力ごとの結果と committed fuel。
    fn tree_repl(inputs: &[&str]) -> Vec<(bool, u64)> {
        let mut evaluator = Evaluator::with_budget(budget());
        let mut observed = Vec::new();
        for (index, input) in inputs.iter().enumerate() {
            if index > 0 {
                evaluator.rearm_budget_for_repl(
                    budget(),
                    Arc::new(crate::budget::SystemMonotonicClock::new()),
                    crate::budget::CancellationToken::new(),
                );
            }
            let result = evaluator.run_repl_submission(&parse(input), input.len() as u64);
            observed.push((result.is_ok(), evaluator.budget_usage().committed.fuel));
        }
        observed
    }

    /// VM の REPL（`src/main.rs` の `run_repl_vm` と同じ組み立て。error の入力では compiler を入力の
    /// 開始時点へ戻す）で入力ごとの結果と committed fuel。
    fn vm_repl(inputs: &[&str]) -> Vec<(bool, u64)> {
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(budget());
        let mut observed = Vec::new();
        for input in inputs {
            let compiler_checkpoint = compiler.clone();
            vm.begin_repl_submission(budget());
            let program = parse(input);
            vm.charge_link_graph(input.len() as u64, &program, &[])
                .expect("link 課金");
            let chunk = compiler.compile_repl_line(&program).expect("compile");
            let result = vm.run_repl_chunk(chunk);
            if result.is_err() {
                compiler = compiler_checkpoint;
            }
            observed.push((result.is_ok(), vm.budget_usage().committed.fuel));
        }
        observed
    }

    /// RFE-AT-03（CLI と同じ組み立て）: runtime error で終わった入力の後の committed fuel が 0 でなく
    /// tree と同じ値で、次の入力で前の入力の binding が rollback された値で見える。
    #[test]
    fn rfe_at_03_repl_error_keeps_fuel_like_tree() {
        let tree = tree_repl(&INPUTS);
        let vm = vm_repl(&INPUTS);
        assert_eq!(
            tree.iter().map(|(ok, _)| *ok).collect::<Vec<_>>(),
            vec![true, false, true],
            "error の入力の次の入力は rollback された n を読む"
        );
        assert_eq!(vm, tree, "入力ごとの結果と committed fuel");
        assert!(vm[1].1 > 0, "error の入力の消費した fuel が残る: {vm:?}");
    }

    /// RFE-AT-03（中断を畳む経路）: slice fuel の yield で中断した入力を `abort_suspended_repl_chunk` で
    /// 畳んでも、畳む前後の committed fuel が同じで、language-state だけが入力の開始時点へ戻る。
    #[test]
    fn rfe_at_03_abort_suspended_keeps_fuel() {
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(budget());
        let run = |vm: &mut Vm, compiler: &mut Compiler, source: &str| {
            vm.begin_repl_submission(budget());
            let chunk = compiler.compile_repl_line(&parse(source)).expect("compile");
            vm.run_repl_chunk_resumable(chunk)
        };
        let step = run(&mut vm, &mut compiler, INPUTS[0]);
        assert!(matches!(step, VmRunStep::Done(Ok(()))));

        // 埋め込み API の監査付きの VM 経路と同じく、compiler は畳んだ後に入力の開始時点へ戻す。
        let compiler_checkpoint = compiler.clone();
        vm.set_slice_fuel(Some(1));
        let step = run(&mut vm, &mut compiler, "n = 20\nlet m = 1\nlet k = 2\n");
        assert!(
            matches!(step, VmRunStep::Yielded(_)),
            "slice fuel 1 でトップレベル境界で中断する"
        );
        let before = vm.budget_usage().committed.fuel;
        assert!(before > 0);
        vm.abort_suspended_repl_chunk();
        assert_eq!(
            vm.budget_usage().committed.fuel,
            before,
            "畳む前後の committed fuel"
        );
        compiler = compiler_checkpoint;
        vm.set_slice_fuel(None);

        let step = run(&mut vm, &mut compiler, PROBE);
        assert!(
            matches!(step, VmRunStep::Done(Ok(()))),
            "畳んだ入力の n = 20 は残らない"
        );
    }

    /// RFE-AT-03: 経路ごとに rollback で fuel を戻すかを選ぶ flag（vm-engine-run-route で足した field と
    /// その setter）が `src/` に無い。名前は分けて組み立て、この test 自身の文字列には当てない。
    #[test]
    fn rfe_at_03_keeps_fuel_flag_is_removed() {
        let flag = ["repl_rollback", "_keeps_fuel"].concat();
        for (file, text) in [
            ("src/vm.rs", include_str!("vm.rs")),
            ("src/embedding.rs", include_str!("embedding.rs")),
            ("src/main.rs", include_str!("main.rs")),
        ] {
            assert!(!text.contains(&flag), "{file} に {flag} が残っている");
        }
    }
}

#[cfg(test)]
mod heap_scope_charge_cost_tests {
    //! fix-vm-heap-scope-charge-cost（HSC-AT-02）: block の scope の heap の課金と戻しの点が、実行ループと
    //! heap の会計の内部を軽くした前後で変わらない。block の frame の入口・出口・`break`・`continue`・
    //! 例外での巻き戻し・`return` での畳み込みのそれぞれを通る source を、fuel の上限を 1 から最後まで
    //! 1 ずつ変えて流し、止まった点ごとの `BudgetLedger` の live・peak と accumulator の `HeapBytes` の
    //! グループの `charge_count` を足し合わせた値と、最後まで流した値を、実装の前の main（`aaa9d63`）で
    //! 同じ test を流した数値と比べる。

    use super::*;
    use crate::audit::AuditEvent;
    use crate::budget::BudgetResource;
    use crate::compiler::Compiler;
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    /// 1 回の run の後の (live, peak, `HeapBytes` の charge_count, released_delta, 使った fuel)。
    fn observe(source: &str, fuel: u64) -> [u64; 5] {
        let program = Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗");
        let chunk = Compiler::new().compile(&program).expect("compile に失敗");
        let mut vm = Vm::with_budget(chunk, BudgetConfig::for_legacy(fuel, 1_000_000));
        let _ = vm.run();
        let usage = vm.budget_usage();
        let (count, released) = vm
            .drain_budget_charges()
            .into_iter()
            .find_map(|event| match event {
                AuditEvent::BudgetCharged {
                    resource: BudgetResource::HeapBytes,
                    charge_count,
                    released_delta,
                    ..
                } => Some((charge_count, released_delta)),
                _ => None,
            })
            .unwrap_or((0, 0));
        [
            usage.live_heap_bytes,
            usage.peak_heap_bytes,
            count,
            released,
            usage.committed.fuel,
        ]
    }

    /// fuel の上限を 1 から最後まで流したときの (live, peak, charge_count, released_delta) の和と、
    /// 最後まで流した値。
    fn sweep(source: &str) -> ([u64; 4], [u64; 5]) {
        let full = observe(source, 1_000_000);
        let mut sums = [0u64; 4];
        for fuel in 1..=full[4] {
            let at = observe(source, fuel);
            for (sum, value) in sums.iter_mut().zip(at) {
                *sum += value;
            }
        }
        (sums, full)
    }

    /// (名前, source)。各 source は対象の点を何度か通る。
    const SOURCES: &[(&str, &str)] = &[
        (
            "enter_exit",
            "let i = 0\nwhile i < 3\n  if i > 0\n    let a = [i, i]\n  else\n    let b = i\n  end\n  i = i + 1\nend\n",
        ),
        (
            "break",
            "let xs = [1, 2, 3, 4]\nfor x in xs\n  let a = [x]\n  if x == 3\n    let c = x\n    break\n  end\nend\nwhile true\n  let d = 1\n  break\nend\n",
        ),
        (
            "continue",
            "let i = 0\nwhile i < 4\n  i = i + 1\n  let a = [i]\n  if i % 2 == 0\n    let c = i\n    continue\n  end\n  let b = i\nend\n",
        ),
        (
            "unwind",
            "let xs = [1, 2, 3]\ntry\n  for x in xs\n    let a = [x, x]\n    if x == 2\n      let z = x / 0\n    end\n  end\ncatch e\n  let m = e\nend\nlet k = 1\n",
        ),
        (
            "return",
            "fn f(n)\n  while true\n    let a = [n]\n    if n > 0\n      let b = n\n      return a\n    end\n  end\nend\nlet r = f(1)\nlet s = f(2)\n",
        ),
        ("empty_while", "let i = 0\nwhile i < 5\n  i = i + 1\nend\n"),
    ];

    /// 実装の前の main（`aaa9d63`）で同じ test を流した値（名前, 和, 最後まで流した値）。
    ///
    /// vm-parity-binding-slot-heap で、トップレベルの binding（`RegisterGlobal`）と関数の呼び出しの
    /// self-binding・引数の cell の 32 を課金するようになったので、その分だけ更新した（決定記録 Q3=A。
    /// fuel と block の scope の課金の点は変わらない）。最後まで流した値の差の内訳:
    /// `enter_exit`・`continue`・`empty_while` は `i`、`break` は `xs` の 32（live・peak とも +32）。
    /// `unwind` は live が `xs`・`k` の +64、peak は `k` が peak の後なので +32。`return` は live が
    /// `f`・`r`・`s` の +96、peak は `f`・`r` と `f(2)` の self-binding `f`・引数 `n` の +128、
    /// 2 回の呼び出しの self-binding と引数の戻しで charge_count +4・released_delta +128。
    /// 和は fuel の上限ごとの途中の実行の同じ課金の和（更新前は 和 `[100560, 116584, 338, 26112]` など）。
    ///
    /// vm-parity-binding-journal-heap（`HEAP_ACCOUNTING_REVISION` 3）で、bytecode chunk の課金に定義の時点の
    /// 捕捉の名前の列の要素（1 つ 16）が入ったので、`return` の `f` の本体の列（`a`・`b`・`n` の 3 要素）の
    /// 48 だけ live・peak が増えた（和は 55 回の途中の実行それぞれの +48 で +2640。更新前は 和
    /// `[99864, 111344, 320, 16640]`、最後まで流した値 `[1920, 2208, 12, 640, 55]`）。
    ///
    /// fix-heap-charge-audit-notify で、heap の確保（`charge_heap`・`new_via_handle`）と `Tracked` の `Drop` の
    /// 解放も `HeapBytes` の `BudgetCharged` に通知するようになったので、`charge_count`（和の 3 番目・最後まで
    /// 流した値の 3 番目）と `released_delta`（和の 4 番目・最後まで流した値の 4 番目）だけを更新した。live・peak・
    /// fuel と block の scope の課金の点は変わらない（更新前は `enter_exit` が 和 `[102800, 118824, 338, 26112]`・
    /// 最後まで流した値 `[1424, 1736, 9, 672, 72]` など。`return` の released_delta は変わらない）。
    const EXPECTED: &[(&str, [u64; 4], [u64; 5])] = &[
        (
            "enter_exit",
            [102800, 118824, 1006, 29984],
            [1424, 1736, 28, 848, 72],
        ),
        (
            "break",
            [130672, 143688, 1356, 30208],
            [2408, 2784, 46, 1192, 54],
        ),
        (
            "continue",
            [201072, 228120, 2680, 69168],
            [1680, 1992, 46, 1248, 118],
        ),
        (
            "unwind",
            [105056, 118408, 931, 21512],
            [2392, 2832, 39, 1040, 44],
        ),
        (
            "return",
            [102504, 113984, 997, 16640],
            [1968, 2256, 34, 640, 55],
        ),
        (
            "empty_while",
            [52160, 57824, 484, 16800],
            [768, 864, 12, 480, 68],
        ),
    ];

    #[test]
    fn hsc_at_02_scope_charge_points_unchanged() {
        let observed: Vec<(&str, [u64; 4], [u64; 5])> = SOURCES
            .iter()
            .map(|(name, source)| {
                let (sums, full) = sweep(source);
                (*name, sums, full)
            })
            .collect();
        if std::env::var_os("HSC_PRINT").is_some() {
            for (name, sums, full) in &observed {
                println!("        (\"{name}\", {sums:?}, {full:?}),");
            }
        }
        assert_eq!(observed.as_slice(), EXPECTED);
    }
}

#[cfg(test)]
mod binding_slot_heap_repl_stop_tests {
    //! BSH-AT-06（vm-parity-binding-slot-heap。issue #618 の疑い 1）の REPL の側: 前の入力のトップレベルの
    //! binding を closure が捕捉して cell へ昇格させた後に、入力の途中（`print` の中で host が止める）で
    //! cancel・deadline で終わる REPL の入力を流し、続く入力でその binding を読み出す。停止で終わった入力の後の
    //! どの入力の後でも、`live_heap_bytes` の基準との差・committed（journal entry を含まない値）・出力・error の
    //! 種類が tree と一致する。
    //!
    //! VM の REPL の公開の入口（`Vm::begin_repl_submission`）は cancellation token と clock を外から渡す口を
    //! 持たないので、`tests/vm_parity.rs` ではなくここで、埋め込み API と同じ crate 内の入口
    //! （`Vm::begin_execution`）で token と `FakeClock` を据えて REPL の入力を流す。tree は
    //! `Evaluator::rearm_budget_for_repl` に同じ token と clock を渡す。context の側は
    //! `tests/vm_parity.rs` の `bsh_at_06_context_rollback_after_mid_stop`。

    use super::*;
    use crate::budget::{BudgetUsage, CancellationToken, FakeClock, MonotonicClock};
    use crate::capability::{AdapterError, CapabilitySet, Output};
    use crate::compiler::Compiler;
    use crate::error::ErrorKind;
    use crate::eval::Evaluator;
    use crate::lexer::Lexer;
    use crate::parser::Parser;
    use std::num::NonZeroU128;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Stop {
        Cancel,
        Deadline,
    }

    /// 止める入力の止め方・token・clock。
    type Armed = Arc<Mutex<Option<(Stop, CancellationToken, Arc<FakeClock>)>>>;

    /// stdout の書き込みの中で、止める入力なら cancel する、または clock を deadline の後まで進める。
    struct Stdout {
        sink: Arc<Mutex<Vec<u8>>>,
        armed: Armed,
    }

    impl Output for Stdout {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(1).expect("non-zero")
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
            self.sink.lock().expect("lock").extend_from_slice(bytes);
            if let Some((stop, token, clock)) = self.armed.lock().expect("lock").as_ref() {
                match stop {
                    Stop::Cancel => {
                        token.cancel();
                    }
                    Stop::Deadline => clock.advance(u64::MAX / 2),
                }
            }
            Ok(())
        }
        fn flush(&self) -> Result<(), AdapterError> {
            Ok(())
        }
    }

    type Observed = (Option<ErrorKind>, Vec<u8>, BudgetUsage);

    fn program(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("parse に失敗")
    }

    /// `inputs` を 1 つの REPL session で流し、`stop_at` 番目の入力だけ `stop` で止める。
    fn run(vm_backend: bool, inputs: &[&str], stop_at: usize, stop: Stop) -> Vec<Observed> {
        let sink = Arc::new(Mutex::new(Vec::new()));
        let armed: Armed = Arc::new(Mutex::new(None));
        let capabilities = CapabilitySet::builder()
            .stdout(Arc::new(Stdout {
                sink: Arc::clone(&sink),
                armed: Arc::clone(&armed),
            }))
            .expect("stdout grant")
            .build();
        let base = BudgetConfig::for_legacy(1_000_000, 1_000_000);
        let mut evaluator = Evaluator::with_budget(base);
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(base);
        if vm_backend {
            vm.set_capabilities(capabilities);
        } else {
            evaluator.set_capabilities(capabilities);
        }
        inputs
            .iter()
            .enumerate()
            .map(|(i, source)| {
                let fake = Arc::new(FakeClock::new());
                let clock: Arc<dyn MonotonicClock> = Arc::clone(&fake) as Arc<dyn MonotonicClock>;
                let token = CancellationToken::new();
                let config = BudgetConfig {
                    deadline: BudgetConfig::standard(clock.as_ref())
                        .expect("budget")
                        .deadline,
                    ..base
                };
                *armed.lock().expect("lock") =
                    (i == stop_at).then(|| (stop, token.clone(), Arc::clone(&fake)));
                let program = program(source);
                let (result, usage) = if vm_backend {
                    vm.begin_execution(config, clock, token);
                    let result = vm
                        .charge_link_graph(source.len() as u64, &program, &[])
                        .map(|_| ())
                        .and_then(|()| {
                            let checkpoint = compiler.clone();
                            let result = compiler
                                .compile_repl_line(&program)
                                .and_then(|chunk| vm.run_repl_chunk(chunk));
                            if result.is_err() {
                                compiler = checkpoint;
                            }
                            result
                        });
                    (result, vm.budget_usage())
                } else {
                    evaluator.rearm_budget_for_repl(config, clock, token);
                    let result = evaluator.run_repl_submission(&program, source.len() as u64);
                    (result, evaluator.budget_usage())
                };
                let output = std::mem::take(&mut *sink.lock().expect("lock"));
                (result.err().and_then(|e| e.kind()), output, usage)
            })
            .collect()
    }

    #[test]
    fn bsh_at_06_repl_rollback_after_mid_stop() {
        // 止める入力（index 1）は、昇格した開始時点の binding `a`、置き換えた開始時点の binding `b`、
        // その入力で作った binding `k` を含む。基準は、捕捉と再宣言を同じ長さの別の形に替えた列。
        let inputs = [
            "let a = 1\nlet b = 2\n",
            "let w = fn()\n  return a\nend\nlet b = 3\nlet k = 1\nprint(k)\nlet z = 1\n",
            "let y = a\nprint(y)\nprint(b)\n",
            "let x = a + b\nprint(x)\n",
            "print(a)\n",
        ];
        let baseline = [
            "let a = 1\nlet b = 2\n",
            "let w = fn()\n  return 1\nend\nlet c = 3\nlet k = 1\nprint(k)\nlet z = 1\n",
            "let y = a\nprint(y)\nprint(b)\n",
            "let x = a + b\nprint(x)\n",
            "print(a)\n",
        ];
        for stop in [Stop::Cancel, Stop::Deadline] {
            let (tree, vm) = (run(false, &inputs, 1, stop), run(true, &inputs, 1, stop));
            let (bt, bv) = (
                run(false, &baseline, 1, stop),
                run(true, &baseline, 1, stop),
            );
            let expected = match stop {
                Stop::Cancel => ErrorKind::Cancelled,
                Stop::Deadline => ErrorKind::DeadlineExceeded,
            };
            let kinds: Vec<_> = tree.iter().map(|o| o.0).collect();
            assert_eq!(
                kinds,
                vec![None, Some(expected), None, None, None],
                "{stop:?}"
            );
            for (i, ((t, v), (b_t, b_v))) in
                tree.iter().zip(&vm).zip(bt.iter().zip(&bv)).enumerate()
            {
                assert_eq!(t.0, v.0, "{stop:?} {i}: error の種類");
                assert_eq!(t.1, v.1, "{stop:?} {i}: 出力");
                assert_eq!(
                    t.2.committed, v.2.committed,
                    "{stop:?} {i}: committed（journal entry を含まない）"
                );
                // 止めた入力（index 1）は、終わった時点でその入力の code artifact（`return a` と `return 1` の
                // 大きさの差が engine ごとに違う）が live に残るので比べない。
                if i != 1 {
                    let delta = |c: &BudgetUsage, b: &BudgetUsage| {
                        i128::from(c.live_heap_bytes) - i128::from(b.live_heap_bytes)
                    };
                    assert_eq!(
                        delta(&t.2, &b_t.2),
                        delta(&v.2, &b_v.2),
                        "{stop:?} {i}: live の基準との差"
                    );
                }
            }
        }
    }
}

/// vm-parity-binding-journal-heap: 定義の時点の捕捉の名前の列と closure ごとの集合（BJH-AT-05 の `MakeClosure`
/// の集合の形、BJH-AT-06 (1)・(2) の量の上限。needs-design issue #633 の Q1=A・Q2=A・Q3=A）。
#[cfg(test)]
mod binding_journal_capture_tests {
    use super::*;
    use crate::compiler::{Compiler, LimitedCompileError};
    use crate::lexer::Lexer;
    use crate::parser::Parser;

    fn parse(source: &str) -> crate::ast::Program {
        Parser::new(Lexer::new(source).tokenize())
            .parse()
            .expect("パースに失敗")
    }

    fn chunks(chunk: &Chunk) -> Vec<&Chunk> {
        let mut out = vec![chunk];
        let mut i = 0;
        while i < out.len() {
            let c = out[i];
            out.extend(c.prototypes.iter().map(|p| p.chunk.as_ref()));
            i += 1;
        }
        out
    }

    /// REPL の 1 session の VM で入力を順に流す（どの入力も journal を張る）。
    fn run_repl(inputs: &[&str]) -> Vm {
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 64 << 20));
        for source in inputs {
            vm.begin_repl_submission(BudgetConfig::for_legacy(1_000_000, 64 << 20));
            let chunk = compiler.compile_repl_line(&parse(source)).expect("compile");
            vm.run_repl_chunk(chunk).expect("run");
        }
        vm
    }

    /// トップレベルの名前 `name` の VM の関数の値の、本体の chunk と closure ごとの捕捉の集合。
    fn captured_of(vm: &Vm, name: &str) -> (Rc<Chunk>, Rc<[u32]>) {
        let slot = *vm.globals.get(name).expect("global");
        match &vm.stack[slot] {
            Value::VmFn { chunk, header, .. } => (Rc::clone(chunk), Rc::clone(&**header)),
            other => panic!("関数の値: {other:?}"),
        }
    }

    fn captured_names(chunk: &Chunk, set: &[u32]) -> Vec<String> {
        let mut names: Vec<String> = set
            .iter()
            .map(|&i| chunk.capture_name(i as usize).expect("名前").to_string())
            .collect();
        names.sort();
        names
    }

    /// BJH-AT-05: `MakeClosure` が journal を張っている間に作る closure ごとの集合は、本体の列の添字の昇順で
    /// 重複が無い（二分探索の前提）。(a) 外側の local・(b) 今の call frame の集合・(c) `globals` のどれで
    /// 捕捉しても同じ形で、header の課金に 16 × k が入る。journal を張らない実行では空。
    #[test]
    fn bjh_at_05_make_closure_set_is_sorted_and_unique() {
        let vm = run_repl(&[
            "let k = 1\nfn outer(a)\n  let b = a\n  let g = fn(z)\n    return a + b + k + z + outer + later + never\n  end\n  return g\nend\nlet later = 2\n",
            "let made = outer(1)\n",
        ]);
        let (chunk, set) = captured_of(&vm, "made");
        assert!(
            set.windows(2).all(|w| w[0] < w[1]),
            "昇順で重複なし: {set:?}"
        );
        assert!(
            set.iter()
                .all(|&i| (i as usize) < chunk.capture_names.len())
        );
        assert_eq!(
            captured_names(&chunk, &set),
            ["a", "b", "k", "later", "outer"]
        );
        // 外側の関数の集合（トップレベルで定義。`k` は定義の前の global。`later` と自分の名前 `outer` は定義の
        // 時点でまだ無いので入らない）。
        let (outer_chunk, outer_set) = captured_of(&vm, "outer");
        assert!(outer_set.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(captured_names(&outer_chunk, &outer_set), ["k"]);

        // 名前の多い本体: 集合の長さが 300 でも昇順で重複が無い（header の課金の量は BJH-AT-06 (3)）。
        let mut defs = String::new();
        let mut items = Vec::new();
        for i in 0..300 {
            defs.push_str(&format!("let v{i} = {i}\n"));
            items.push(format!("v{i}"));
        }
        let mk = format!(
            "fn mk()\n  return fn()\n    return [{}]\n  end\nend\n",
            items.join(", ")
        );
        let vm = run_repl(&[&defs, &mk, "let c = mk()\n"]);
        let (body, set) = captured_of(&vm, "c");
        assert_eq!(set.len(), 300);
        assert!(set.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(body.capture_names.len(), 300);

        // journal を張らない実行（`Vm::run`）では集合は空。
        let source = format!("{defs}{mk}let c = mk()\n");
        let chunk = Compiler::new().compile(&parse(&source)).expect("compile");
        let mut single = Vm::with_budget(chunk, BudgetConfig::for_legacy(1_000_000, 64 << 20));
        single.run().expect("run");
        let (_, set) = captured_of(&single, "c");
        assert!(set.is_empty());
    }

    /// 入れ子の深さ `depth`、最も内側の本体が `names` 個の名前を参照する source（設計時点の事実の形）。
    fn nested_source(depth: usize, names: usize) -> String {
        let mut source = String::new();
        for i in 0..depth {
            source.push_str(&format!("fn f{i}()\n"));
        }
        let list: Vec<String> = (0..names).map(|i| format!("v{i}")).collect();
        source.push_str(&format!("return [{}]\n", list.join(", ")));
        for _ in 0..depth {
            source.push_str("end\n");
        }
        source
    }

    /// BJH-AT-06 (1): D = 64・N = 500 の source の全 chunk の列の要素の合計は 34,016 で、adopt の直後の
    /// `live_heap_bytes` のうち列の項（16 × 要素）がその合計と一致する（列の項 0 で計算した値との差）。
    #[test]
    fn bjh_at_06_capture_name_entries_are_charged() {
        let chunk = Compiler::new()
            .compile(&parse(&nested_source(64, 500)))
            .expect("compile");
        let all = chunks(chunk.chunk());
        let entries: u64 = all.iter().map(|c| c.capture_names.len() as u64).sum();
        assert_eq!(entries, 34_016);
        let without: u64 = all
            .iter()
            .map(|c| {
                crate::budget::heap_size::bytecode_chunk(
                    c.code.len() as u64,
                    c.constants.len() as u64,
                    c.yield_points.len() as u64,
                    c.yield_jump_source_count() as u64,
                )
            })
            .sum();
        let mut vm = Vm::new_repl_with_budget(BudgetConfig::for_legacy(1_000_000, 64 << 20));
        let before = vm.budget_usage().live_heap_bytes;
        let root = Rc::new(chunk.into_inner());
        let tokens = vm.charge_chunk_tree(&root).expect("課金");
        let charged = vm.budget_usage().live_heap_bytes - before;
        assert_eq!(charged - without, 16 * entries);
        drop(tokens);
    }

    /// BJH-AT-06 (2): 上限つきの compile で、上限を列の要素の合計より小さくすると
    /// `LimitedCompileError::SideTableExceeded` で止まり、積んだ単位の数は上限以下。
    #[test]
    fn bjh_at_06_compile_stops_on_capture_name_entries() {
        let program = parse(&nested_source(64, 500));
        for limit_units in [1_000u64, 34_015] {
            let mut compiler = Compiler::new();
            let (result, used) = compiler.compile_repl_line_limited_for_test(&program, limit_units);
            let units = match result {
                Err(LimitedCompileError::SideTableExceeded { units }) => units,
                other => panic!("上限で止まる: {other:?}"),
            };
            assert!(units > limit_units);
            assert!(used <= limit_units, "積んだ数 {used} ≤ {limit_units}");
        }
        // 上限が合計（列の要素と yield 可能点・飛び元）以上なら通る。
        let mut compiler = Compiler::new();
        let (result, used) = compiler.compile_repl_line_limited_for_test(&program, 1_000_000);
        assert!(result.is_ok());
        assert!(used >= 34_016);
    }
}
