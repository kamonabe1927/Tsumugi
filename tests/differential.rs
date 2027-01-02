//! tree/VM differential charge-parity matrix（REV-015 Slice 6 PR-6c）。
//!
//! 設計正本 `docs/determinism-and-audit.md` §15.5 / `docs/execution-control.md` §15.5 の
//! differential gate のうち、**PR-6c の射程 = charge/budget parity matrix** を自動化する。
//! 1 つの fixture（source 群 + 上限設定）を宣言すると、tree と VM の両 engine で実行し、
//! budget usage・terminal reason・stdout/stderr を突合する。
//!
//! ## 比較契約: 軸別比較ポリシー（最重要・設計 §5.3 と整合）
//!
//! **`BudgetUsage` の全 field byte-exact 一致は tree/VM 間の不変量として成立しない。** これは
//! prod のバグや usage API の不足ではなく、設計上の既知差である。設計正本
//! `docs/execution-control.md` §5.3 が明記するとおり、A-1 で backend 間で揃えるのは
//! **「課金の有無と release 寿命」** であって `live_heap` / `peak_heap` の byte 単位の数値一致
//! ではない（byte-exact を狙う案 A-2 は却下済み）。tree は AST を・VM は bytecode chunk を
//! 課金するため code artifact のサイズは engine 固有に異なってよい。fuel は F-1
//! （execution-control §14）で課金点を揃えたため、消費量を engine 間で exact 一致させる。
//!
//! よって本 harness は **軸ごとに比較ポリシーを変える**:
//!
//! - **(A) engine 間不変な軸 → exact 突合**:
//!   - terminal reason（`TsumugiError` 全 field: kind/message/line/trace）。`PartialEq` derive 済みで
//!     `Option<TsumugiError>` を `assert_eq!` 一発。既存 `canonical_error_inventory.rs` と同じ契約。
//!   - I/O counter（`output_calls`/`output_bytes`/`host_calls`/`host_request_bytes`/
//!     `host_response_bytes`/`host_call_bytes`/`input_calls`/`input_bytes`）。
//!   - string/source/import の count 系（`string_allocations`/`string_bytes`/`source_count`/
//!     `source_bytes`/`import_count`/`import_bytes`）。
//!   - per-item peak（`single_string_bytes`/`single_source_bytes`/`collection_elements`）。
//! - **(B) engine 間で非可換な軸 → 向き・符号・release 寿命の一致（または比較対象外）**:
//!   - `live_heap_bytes` / `peak_heap_bytes`（code artifact の engine 固有サイズ差）→ 単発では
//!     「課金の有無（>0 か）の向き」、REPL 継続では「入力間増減の符号」を両 engine で突合する。
//!     byte 単位の絶対値一致は要求しない。既存 `scaling.rs`（線形性のみ突合）・`closure_retain.rs`
//!     （符号の向きのみ突合）と同じ粒度。
//!   - `committed.fuel`（step 課金）→ usage では比較しない。tree は成功 path で committed.fuel=0 を
//!     snapshot する（fuel は入力ごとに reset され committed へ積まない）ため。fuel 量そのものは
//!     F-1（execution-control §14）で tree/VM の課金点を揃えたので、末尾「F-1: fuel parity」節で
//!     「成功する最小の上限 N」を両 engine で exact 突合し、N−1 の terminal 全 field も一致させる。
//!
//! この軸別ポリシーは設計 §5.3 の A-1（byte-exact 一致は backend 間で成立しないため要求しない）
//! と整合する。`docs/execution-control.md` Slice 6 / `docs/determinism-and-audit.md` §15.5 の
//! 線引きにも同じ方針を明文化してある（後から「なぜ全 field exact にしていないのか」を追える）。
//!
//! stdout/stderr の文字列 byte 一致は subprocess 層で突合する（in-process では VM の capability
//! setter が public でないため、in-process は I/O counter の exact 一致で代替し、byte 一致は
//! subprocess で見る。調査 §stdout 取得を参照）。
//!
//! ## PR-6c の線引き（harness の射程外・defer 先）
//!
//! この harness が **やらない**こと（`docs/execution-control.md` Slice 6 / §15.5・
//! `docs/determinism-and-audit.md` §15.5 の線引きと対応）:
//! - execution-trace determinism（yield 位置 / host-effect 順序ログ / audit payload /
//!   charge 系列 trace の完全一致）→ Phase 5/6 の differential gate。
//! - pause/resume・cancel・host pending → VM は scheduler 非経由（Ready フォールバック・
//!   `vm.rs` 不変）で実行経路が無く differential が原理的に成立しない。**VM 対象外**。
//!   tree 側は `tests/scheduler_api.rs` で担保済み。
//! - fuzz/stress/生成 matrix → AUD-022 / REV-024 / Phase 7。
//!
//! **PR-6c-min 完了 = Slice 6 charge-parity-matrix 自動化の完了であって、VM の experimental
//! 卒業ではない。** 卒業 gate は determinism/audit conformance（後続フェーズの管轄）。
//!
//! ## 上限注入経路の非対称性（2 層構成の根拠）
//!
//! configured per-resource 上限の注入経路は engine 間で非対称:
//! - tree は in-process で `Evaluator::with_budget(BudgetConfig)` で任意の per-resource 上限を
//!   注入できる。
//! - VM も `Vm::with_budget(chunk, BudgetConfig)` で in-process 注入できるが、本 harness は
//!   既存の subprocess 層の行をそのまま維持している。
//!
//! よって:
//! - 既定上限 + fuel だけで足りる行は **in-process 層**で usage 数値まで突合する（`Limits::Default`
//!   / `Limits::Fuel`）。両 engine とも §3.1 既定（`for_legacy(1_000_000, 1_000_000)`。fuel は
//!   `for_legacy`/`set_max_steps` で対称に注入）で回せる。
//! - configured per-resource 上限（collection/string/source/I-O/heap など）を使う行は
//!   **subprocess 層**で `TSUMUGI_MAX_*` env を注入する（env は CLI adapter（execution-control §13）
//!   が tree/VM 両方へ対称に適用する）。`Limits::Env`。

use std::process::Command;

use std::num::NonZeroU128;
use std::sync::Arc;

use tsumugi::budget::{BudgetConfig, BudgetUsage};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;
use tsumugi::{CapabilitySet, SystemOutput};

/// 差分 fixture は `print` と算術のみを使う。C10 後の deny-by-default（empty）既定では `print` が
/// 拒否されるため、stdout だけを grant した capability set を両 engine へ注入して従来の観測挙動を
/// 保つ（他 authority は使わないので grant しない）。
fn print_capabilities() -> CapabilitySet {
    let pid = NonZeroU128::new(1).expect("non-zero");
    CapabilitySet::builder()
        .stdout(Arc::new(SystemOutput::new(pid)))
        .expect("stdout grant")
        .build()
}

// =============================================================================
// 上限の宣言
// =============================================================================

/// fixture に適用する実行予算上限と、それに対応する実行層。
#[derive(Debug, Clone, Copy)]
enum Limits {
    /// §3.1 既定上限。両 engine を in-process で回して usage を数値突合する。
    Default,
    /// fuel 上限のみ注入。in-process で回す。tree は `with_budget(for_legacy(fuel, 1_000_000))`、
    /// VM は `new`/`new_repl` + `set_max_steps(fuel)`。collection 上限は既定（1_000_000）で両者一致。
    Fuel(u64),
}

/// subprocess 層で `TSUMUGI_MAX_*` env により per-resource 上限を注入する fixture の宣言。
#[derive(Debug, Clone)]
struct EnvLimits {
    envs: Vec<(&'static str, &'static str)>,
}

// =============================================================================
// in-process ランナー: 単発実行
// =============================================================================

/// 単発実行の宣言。
struct SingleFixture {
    /// 失敗時のメッセージに使うラベル。
    label: &'static str,
    /// 実行する 1 入力の source。
    source: &'static str,
    /// 適用する上限（in-process で回せる `Default` / `Fuel` のみ）。
    limits: Limits,
    /// 期待する実行結果。`Ok` は成功、`Err` は両 engine が同一 `TsumugiError` で terminal。
    expect: ExpectOutcome,
}

/// 単発 fixture の期待結果の分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpectOutcome {
    /// 両 engine が成功する（usage は engine 間で全一致）。
    Success,
    /// 両 engine が失敗する（同一 `TsumugiError` で terminal）。
    Failure,
}

/// in-process で 1 入力を tree 実行し、`(usage, result)` を返す。
///
/// tree 単発入口 `Evaluator::run(&program, source_len)`（`src/eval.rs:753`）を模す。
fn run_tree_single(source: &str, limits: Limits) -> (BudgetUsage, Result<(), TsumugiError>) {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("パースに失敗");
    let mut evaluator = match limits {
        Limits::Default => Evaluator::new(),
        // VM の既定 collection 上限（1_000_000）に合わせる。
        Limits::Fuel(fuel) => Evaluator::with_budget(BudgetConfig::for_legacy(fuel, 1_000_000)),
    };
    evaluator.set_capabilities(print_capabilities());
    let result = evaluator.run(&program, source.len() as u64);
    (evaluator.budget_usage(), result)
}

/// in-process で 1 入力を VM 実行し、`(usage, result)` を返す。
///
/// VM 単発入口 `Vm::new(Compiler::new().compile(&program)?).run()` を模す。
fn run_vm_single(source: &str, limits: Limits) -> (BudgetUsage, Result<(), TsumugiError>) {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("パースに失敗");
    // compile は tree の link と同じく実行前段。compile error も terminal reason として突合する。
    let chunk = match Compiler::new().compile(&program) {
        Ok(chunk) => chunk,
        Err(error) => {
            // compile error 時は VM を生成していないので usage は既定の空 snapshot を返す。
            // この経路に乗る fixture は budget 境界 matrix には現状無い（compile error 突合は
            // canonical_error_inventory.rs の管轄）。安全側に空 usage を返す。
            return (BudgetUsage::default(), Err(error));
        }
    };
    let mut vm = Vm::new(chunk);
    vm.set_capabilities(print_capabilities());
    if let Limits::Fuel(fuel) = limits {
        vm.set_max_steps(fuel);
    }
    // tree の `run()` は root source を `charge_link` で課金する。VM 単発の `Vm::new().run()` は
    // この経路を通らず source counter が 0 のままになるため、tree と対称に root source を課金して
    // 比較を apples-to-apples にする（harness 側だけの対称化で prod 変更は無い）。
    if vm
        .charge_link_graph(source.len() as u64, &program, &[])
        .is_err()
    {
        return (
            vm.budget_usage(),
            Err(TsumugiError::runtime_with_kind(
                0,
                tsumugi::error::ErrorKind::SourceLimit,
                "harness: charge_link 失敗",
            )),
        );
    }
    let result = vm.run();
    (vm.budget_usage(), result)
}

/// 軸(A): engine 間不変な usage 軸を exact 突合する。
///
/// I/O counter・string/source/import の count 系・per-item peak を両 engine で完全一致させる。
/// fuel（committed/reserved とも）・live/peak heap は軸(B) で別途扱うため、ここでは比較しない。
fn assert_invariant_axes(label: &str, tree: &BudgetUsage, vm: &BudgetUsage) {
    // committed/reserved の fuel 以外の counter を突合する。fuel は軸(B)。
    type CounterAccessor = fn(&tsumugi::budget::BudgetCounters) -> u64;
    let axes: &[(&str, CounterAccessor)] = &[
        ("string_allocations", |c| c.string_allocations),
        ("string_bytes", |c| c.string_bytes),
        ("source_count", |c| c.source_count as u64),
        ("source_bytes", |c| c.source_bytes),
        ("import_count", |c| c.import_count as u64),
        ("import_bytes", |c| c.import_bytes),
        ("input_calls", |c| c.input_calls),
        ("input_bytes", |c| c.input_bytes),
        ("output_calls", |c| c.output_calls),
        ("output_bytes", |c| c.output_bytes),
        ("host_calls", |c| c.host_calls),
        ("host_request_bytes", |c| c.host_request_bytes),
        ("host_response_bytes", |c| c.host_response_bytes),
        ("host_call_bytes", |c| c.host_call_bytes),
    ];
    for (name, get) in axes {
        assert_eq!(
            get(&tree.committed),
            get(&vm.committed),
            "[{label}] committed.{name} が tree/VM で不一致（engine 間不変軸）"
        );
        assert_eq!(
            get(&tree.reserved),
            get(&vm.reserved),
            "[{label}] reserved.{name} が tree/VM で不一致（engine 間不変軸）"
        );
    }
    // per-item peak（single_string_bytes/single_source_bytes/collection_elements）。
    assert_eq!(
        tree.peaks, vm.peaks,
        "[{label}] per-item peak が tree/VM で不一致（engine 間不変軸）\n tree={:#?}\n vm={:#?}",
        tree.peaks, vm.peaks
    );
}

/// 単発 fixture を両 engine で回し、terminal reason と usage を軸別ポリシーで突合する。
fn assert_single(fixture: &SingleFixture) {
    let (tree_usage, tree_result) = run_tree_single(fixture.source, fixture.limits);
    let (vm_usage, vm_result) = run_vm_single(fixture.source, fixture.limits);

    // (A) terminal reason（TsumugiError 全 field）の構造一致。Option<TsumugiError> を一括突合する。
    let tree_err = tree_result.err();
    let vm_err = vm_result.err();
    assert_eq!(
        tree_err, vm_err,
        "[{}] terminal reason（kind/message/line/trace）が tree/VM で不一致",
        fixture.label
    );

    // 期待した成功/失敗の分類と実際が一致するか。
    match fixture.expect {
        ExpectOutcome::Success => assert!(
            tree_err.is_none(),
            "[{}] 成功を期待したが terminal error: {:?}",
            fixture.label,
            tree_err
        ),
        ExpectOutcome::Failure => assert!(
            tree_err.is_some(),
            "[{}] 失敗を期待したが両 engine とも成功",
            fixture.label
        ),
    }

    // (A) engine 間不変な usage 軸を exact 突合する。
    assert_invariant_axes(fixture.label, &tree_usage, &vm_usage);

    // (B) absolute heap は engine 間で非可換。単発では「課金の有無（> 0 か）」の向きが両 engine で
    // 揃うことだけ突合する（絶対値は要求しない。設計 §5.3 A-1）。
    assert_eq!(
        tree_usage.live_heap_bytes > 0,
        vm_usage.live_heap_bytes > 0,
        "[{}] live_heap 課金の有無の向きが tree/VM で不一致 (tree={}, vm={})",
        fixture.label,
        tree_usage.live_heap_bytes,
        vm_usage.live_heap_bytes
    );

    // 注: `committed.fuel` は tree が成功 path で 0 を snapshot する（fuel は入力ごとに reset され
    // committed へ積まない）ため、ここでは比較しない。fuel 量の exact 突合は末尾「F-1: fuel
    // parity」節が「成功する最小の上限 N」で行う。
}

// =============================================================================
// in-process ランナー: REPL 継続（複数入力を 1 台帳で回す）
// =============================================================================

/// engine 間の usage 比較ポリシー（軸別ポリシーの REPL 版）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParityMode {
    /// 各入力完了後に、engine 間不変な軸（I/O counter・string/source/import counts・per-item peak）を
    /// exact 突合し、加えて fuel/live_heap の **入力間増減の向き（符号）** を両 engine で突合する。
    /// 跨入力の usage 累積・rollback/release を見る fixture（source_bytes 累積・index recover・
    /// rollback release）に使う。byte-exact な heap 絶対値一致は設計 §5.3 A-1 により要求しない。
    InvariantAxesAndTrend,
}

/// REPL 継続 fixture の宣言。
struct ReplFixture {
    label: &'static str,
    /// 1 台帳で順に流す入力列。
    inputs: &'static [&'static str],
    /// 入力ごとの usage 比較ポリシー。
    parity: ParityMode,
}

/// tree engine で REPL 入力列を 1 台帳で回し、各入力完了後の `BudgetUsage` を返す。
///
/// `src/main.rs` の tree REPL ループを模す（`run_repl_submission` が内部で link する）。2 回目以降の
/// submission は開始で台帳を据え直す（使用量は submission ごと、live heap は持ち越し）。
/// `closure_retain.rs` の `tree_live_heap_per_input` を全 usage snapshot へ一般化したもの。
fn tree_usage_per_input(inputs: &[&str]) -> Vec<BudgetUsage> {
    let mut evaluator = Evaluator::new();
    evaluator.set_capabilities(print_capabilities());
    let mut snapshots = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        let tokens = Lexer::new(input).tokenize();
        let program = Parser::new(tokens).parse().expect("パースに失敗");
        // CLI の流れのとおり、2 回目以降の submission は開始で budget を据え直す
        // （使用量は submission ごとに 0 から数え、live heap は持ち越す）。
        if index > 0 {
            evaluator.rearm_budget_for_repl(
                BudgetConfig::for_legacy(1_000_000, 1_000_000),
                Arc::new(tsumugi::SystemMonotonicClock::new()),
                tsumugi::CancellationToken::new(),
            );
        }
        // エラー入力も REPL は継続する（rollback して次入力へ）。結果は捨て、usage を snapshot
        // することで入力間 rollback/release の効果を観測する。
        let _ = evaluator.run_repl_submission(&program, input.len() as u64);
        snapshots.push(evaluator.budget_usage());
    }
    snapshots
}

/// VM engine で REPL 入力列を 1 台帳で回し、各入力完了後の `BudgetUsage` を返す。
///
/// `src/main.rs` の VM REPL ループを模す: 永続 `Compiler` + `Vm::new_repl()` で、入力ごとに
/// `begin_repl_submission`（据え直し）→ `charge_link`（source 会計）→ `compile_repl_line` → `run_repl_chunk` を回す。
/// `closure_retain.rs` の `vm_live_heap_per_input` を全 usage snapshot へ一般化したもの。
fn vm_usage_per_input(inputs: &[&str]) -> Vec<BudgetUsage> {
    let mut compiler = Compiler::new();
    let mut vm = Vm::new_repl();
    vm.set_capabilities(print_capabilities());
    let mut snapshots = Vec::with_capacity(inputs.len());
    for input in inputs {
        let tokens = Lexer::new(input).tokenize();
        let program = Parser::new(tokens).parse().expect("パースに失敗");
        // CLI の流れのとおり、submission の開始で budget を据え直してから link を課金する。
        vm.begin_repl_submission(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        // source 会計は実行可否と独立に行う（charge_link が超過なら以降は skip）。
        if vm
            .charge_link_graph(input.len() as u64, &program, &[])
            .is_err()
        {
            snapshots.push(vm.budget_usage());
            continue;
        }
        match compiler.compile_repl_line(&program) {
            Ok(chunk) => {
                let _ = vm.run_repl_chunk(chunk);
            }
            Err(_) => {
                // compile error も REPL は継続する（次入力へ）。
            }
        }
        snapshots.push(vm.budget_usage());
    }
    snapshots
}

/// 両 engine で入力列を回し、`(tree_snapshots, vm_snapshots)` を返す。
/// `closure_retain.rs` の `both_engines_per_input` を全 usage snapshot へ一般化した harness コア。
fn both_engines_per_input(inputs: &[&str]) -> (Vec<BudgetUsage>, Vec<BudgetUsage>) {
    (tree_usage_per_input(inputs), vm_usage_per_input(inputs))
}

/// REPL 継続 fixture を両 engine で回し、parity ポリシーに従って突合する。
fn assert_repl(fixture: &ReplFixture) {
    let (tree, vm) = both_engines_per_input(fixture.inputs);
    assert_eq!(
        tree.len(),
        vm.len(),
        "[{}] snapshot 本数が tree/VM で不一致",
        fixture.label
    );
    match fixture.parity {
        ParityMode::InvariantAxesAndTrend => {
            // 各入力完了後に (A) engine 間不変な軸を exact 突合する。
            for (i, (t, v)) in tree.iter().zip(vm.iter()).enumerate() {
                assert_invariant_axes(&format!("{} 入力{i}", fixture.label), t, v);
            }
            // (B) live_heap は入力間増減の向き（符号）を両 engine で突合する。
            // committed.fuel は tree が成功 path で 0 を snapshot するため、ここでは比較しない
            // （fuel 量の exact 突合は末尾「F-1: fuel parity」節）。
            assert_heap_trend_agrees(fixture.label, &tree, &vm);
        }
    }
}

// =============================================================================
// in-process ランナー: retained-closure 課金（paired retained-vs-dropped）
// =============================================================================
//
// retained-closure 系は「入力間増減の符号が両 engine で一致」だけでは **同方向の回帰**
// （両 engine が同時に retained code を誤って release する / drop しても誰も release しない）を
// 取りこぼす。削除した `closure_retain.rs` は 2 系列（retained vs dropped）を回し各 engine で
// `retained > dropped` という **engine 内の絶対不変量** を assert していた。これを harness にも
// 戻す: paired fixture で (1) 各 engine 内の `retained[cmp] > dropped[cmp]`（不変量 1/3）、
// (2) 各 engine 内の drop 後の release = `post_drop < pre_drop`（不変量 2）、(3) engine 間の
// 符号一致（不変量 4）を同時に固定する。live_heap 絶対値の engine 間 byte-exact 一致は
// 設計 §5.3 A-1 により要求しない（engine 内の大小関係のみ使う）。

/// retained-closure 課金の paired fixture 宣言。
///
/// `retained` と `dropped` は入力列。両列の先頭入力は closure を定義する共通 prefix で、
/// 末尾（または指定遷移）で retained 列は closure を保持し続け、dropped 列は closure を drop する。
struct PairedClosureFixture {
    label: &'static str,
    /// closure を保持し続ける入力列。
    retained: &'static [&'static str],
    /// 同じ prefix で最後に closure を drop する対照入力列。
    dropped: &'static [&'static str],
    /// `retained[cmp] > dropped[cmp]` を比較する入力 index（closure 保持 vs drop が分岐した後）。
    cmp: usize,
    /// drop による release を見る遷移: `pre` 入力後 > `post` 入力後（同一 dropped 列内の release）。
    /// `None` のとき release 遷移の assert を省く（dropped 列が単純再束縛でないなど）。
    release: Option<(usize, usize)>,
}

/// paired retained-vs-dropped fixture を両 engine で回し、engine 内の絶対不変量 +
/// engine 間の符号一致を突合する。
fn assert_paired_closure(fixture: &PairedClosureFixture) {
    let (tree_retained, vm_retained) = both_engines_per_input(fixture.retained);
    let (tree_dropped, vm_dropped) = both_engines_per_input(fixture.dropped);

    let cmp = fixture.cmp;
    let tree_r = tree_retained[cmp].live_heap_bytes;
    let tree_d = tree_dropped[cmp].live_heap_bytes;
    let vm_r = vm_retained[cmp].live_heap_bytes;
    let vm_d = vm_dropped[cmp].live_heap_bytes;

    // 不変量 1/3（engine 内の絶対不変量）: closure を保持する列は、drop する列より入力 cmp 完了後の
    // live_heap が厳密に大きい。これを **各 engine 内で独立に** assert する。両 engine が同方向に
    // 誤って release する回帰（符号一致だけでは通ってしまう）をここで落とす。
    assert!(
        tree_r > tree_d,
        "[{}] tree: 保持 closure の retained code が入力{cmp} 後も課金され続けるはず \
         (retained={tree_r}, dropped={tree_d})",
        fixture.label
    );
    assert!(
        vm_r > vm_d,
        "[{}] VM: 保持 closure の retained code が入力{cmp} 後も課金され続けるはず \
         (retained={vm_r}, dropped={vm_d})",
        fixture.label
    );

    // 不変量 2（engine 内の release 寿命）: drop 列で closure を捨てる入力の後は、retained code が
    // release され live_heap が減る（`post < pre`）。各 engine 内で独立に assert する。drop しても
    // 誰も release しない回帰をここで落とす。
    if let Some((pre, post)) = fixture.release {
        let tree_pre = tree_dropped[pre].live_heap_bytes;
        let tree_post = tree_dropped[post].live_heap_bytes;
        let vm_pre = vm_dropped[pre].live_heap_bytes;
        let vm_post = vm_dropped[post].live_heap_bytes;
        assert!(
            tree_post < tree_pre,
            "[{}] tree: closure を drop した入力後は retained code が release されるはず \
             (pre={tree_pre}, post={tree_post})",
            fixture.label
        );
        assert!(
            vm_post < vm_pre,
            "[{}] VM: closure を drop した入力後は retained code が release されるはず \
             (pre={vm_pre}, post={vm_post})",
            fixture.label
        );
    }

    // 不変量 4（engine 間の符号一致）: `retained[cmp] - dropped[cmp]` の符号が両 engine で揃う。
    // 絶対値は engine 固有（tree=ast_node / VM=bytecode_chunk）で異なってよい（§5.3 A-1）が、
    // 「保持列が drop 列より多い」という向きは両 engine で一致する。片方だけ落ちる非対称を禁じる。
    let tree_delta = tree_r as i128 - tree_d as i128;
    let vm_delta = vm_r as i128 - vm_d as i128;
    assert_eq!(
        tree_delta.signum(),
        vm_delta.signum(),
        "[{}] retained-dropped の符号が tree/VM で不一致 \
         (tree_delta={tree_delta}, vm_delta={vm_delta})",
        fixture.label
    );
}

/// 入力間の live_heap 増減の向き（符号）が両 engine で揃うことを突合する（軸(B)・設計 §5.3 A-1）。
fn assert_heap_trend_agrees(label: &str, tree: &[BudgetUsage], vm: &[BudgetUsage]) {
    for i in 1..tree.len() {
        let tree_delta = tree[i].live_heap_bytes as i128 - tree[i - 1].live_heap_bytes as i128;
        let vm_delta = vm[i].live_heap_bytes as i128 - vm[i - 1].live_heap_bytes as i128;
        assert_eq!(
            tree_delta.signum(),
            vm_delta.signum(),
            "[{label}] 入力{i} での live_heap 増減の向きが tree/VM で不一致 \
             (tree_delta={tree_delta}, vm_delta={vm_delta})"
        );
    }
}

// =============================================================================
// subprocess ランナー: configured per-resource 上限 + observable byte 一致
// =============================================================================

/// 統合テストが使うバイナリ path（`tests/integration.rs:23` と同形）。
fn tsumugi_bin() -> &'static str {
    env!("CARGO_BIN_EXE_tsumugi")
}

/// REPL subprocess を起動し stdin へ source を流して `Output` を得る
/// （`tests/integration.rs:1347` の `run_repl_process` を最小複製。cross-crate 共有は
/// 統合テストでは困難なため、本 harness で必要な範囲だけ複製する）。
fn run_repl_process(source: &str, use_vm: bool, envs: &[(&str, &str)]) -> std::process::Output {
    use std::io::Write as _;

    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }

    let mut child = command.spawn().expect("REPL プロセスの起動に失敗");
    let mut stdin = child.stdin.take().expect("REPL stdin の取得に失敗");
    stdin
        .write_all(source.as_bytes())
        .expect("REPL stdin への書き込みに失敗");
    drop(stdin); // EOF を送り REPL を終了させる
    child.wait_with_output().expect("REPL プロセスの待機に失敗")
}

/// `--vm` が stderr の先頭に出す experimental の警告（`src/cli_capability.rs` の `WARN_VM_EXPERIMENTAL`、
/// fix-cli-vm-experimental-warning、CVW-AT-03）。
const WARN_VM_EXPERIMENTAL: &str =
    "警告: --vm は experimental な VM backend を選びます。規範の backend は tree-walk です";

/// stderr を文字列にし、`WARN_VM_EXPERIMENTAL` の 1 行を除く。残りに対して、各 test は今までと同じ
/// 確認（空・完全一致・tree との比較）を行う。警告の有無そのものは `tests/cli_vm_warning.rs` が確かめる。
fn stderr_without_vm_warning(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw).replace("\r\n", "\n");
    let mut removed = false;
    text.split_inclusive('\n')
        .filter(|line| {
            let hit = !removed && line.trim_end_matches('\n') == WARN_VM_EXPERIMENTAL;
            removed |= hit;
            !hit
        })
        .collect()
}

/// subprocess の stdout/stderr を CRLF 正規化して取り出す（`integration.rs` の `output_text` と同形）。
fn output_text(output: &std::process::Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        stderr_without_vm_warning(&output.stderr),
    )
}

/// REPL のプロンプト（tree/VM で異なる）を除いた可視出力行を取り出す
/// （`integration.rs:1375` の `repl_visible_lines` と同形）。stdout 文字列は tree=`tsumugi> `、
/// VM=`tsumugi:vm> ` のプロンプト差があるため、byte 一致はこの正規化後に突合する。
fn repl_visible_lines(stdout: &str, use_vm: bool) -> Vec<String> {
    let prompt = if use_vm { "tsumugi:vm> " } else { "tsumugi> " };
    stdout
        .lines()
        .filter_map(|line| {
            line.rsplit_once(prompt)
                .map(|(_, value)| value.to_string())
                .filter(|value| !value.is_empty())
        })
        .collect()
}

/// subprocess 層の budget 境界 fixture の宣言。
struct SubprocessFixture {
    label: &'static str,
    /// REPL stdin へ流す source。
    source: &'static str,
    /// per-resource 上限を注入する env。
    limits: EnvLimits,
    /// 両 engine で成功するか（exact-limit 行）/ 両 engine で同一の超過メッセージが出るか（+1 行）。
    expect: SubprocessExpect,
}

/// subprocess fixture の期待結果。
enum SubprocessExpect {
    /// 両 engine が成功し、可視出力行が byte 一致する。
    Success,
    /// 両 engine が（exit は成功しつつ）stderr に指定部分文字列を含む超過を出す。REPL は 1 入力の
    /// budget 超過でプロセス自体は正常終了する（`integration.rs` の既存 budget 群と同じ観測）。
    Exceeded { stderr_contains: &'static str },
}

/// subprocess fixture を両 engine で回し、observable（stdout 可視行 / stderr 超過）を突合する。
fn assert_subprocess(fixture: &SubprocessFixture) {
    let mut tree_lines: Option<Vec<String>> = None;
    for use_vm in [false, true] {
        let output = run_repl_process(fixture.source, use_vm, &fixture.limits.envs);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(
            output.status.success(),
            "[{}] {mode} REPL が異常終了: {stderr}",
            fixture.label
        );

        match fixture.expect {
            SubprocessExpect::Success => {
                let lines = repl_visible_lines(&stdout, use_vm);
                match &tree_lines {
                    None => tree_lines = Some(lines),
                    Some(expected) => assert_eq!(
                        expected, &lines,
                        "[{}] 可視出力行が tree/VM で byte 不一致",
                        fixture.label
                    ),
                }
            }
            SubprocessExpect::Exceeded { stderr_contains } => {
                assert!(
                    stderr.contains(stderr_contains),
                    "[{}] {mode} で期待した budget 超過メッセージ `{stderr_contains}` が無い: {stderr}",
                    fixture.label
                );
            }
        }
    }
}

// =============================================================================
// 疎通 fixture（harness の土台確認）
// =============================================================================

/// 既定上限で成功する単発 fixture。harness の in-process 単発経路が tree/VM 一致で緑であることを
/// 確認する疎通テスト（matrix の基礎疎通）。
#[test]
fn smoke_default_single_fixture_agrees() {
    assert_single(&SingleFixture {
        label: "疎通: 算術と print（既定上限で成功）",
        source: "let a = 1 + 2\nlet b = a * 3\nprint(b)\n",
        limits: Limits::Default,
        expect: ExpectOutcome::Success,
    });
}

/// 疎通（失敗側）: 非 fuel の runtime error（未定義名）は両 engine が **terminal reason 全 field
/// （kind/message/line/trace）exact 一致**で terminal になる。fuel 枯渇と違い line も engine 間
/// 不変であることを固定する（canonical_error_inventory.rs と同じ契約を harness で押さえる）。
#[test]
fn smoke_default_single_failure_agrees() {
    assert_single(&SingleFixture {
        label: "疎通: 未定義名で両 engine 同一 terminal",
        source: "let a = 1\nprint(missing)\n",
        limits: Limits::Default,
        expect: ExpectOutcome::Failure,
    });
}

/// `for` の反復列の課金（fix-for-iter-snapshot-charge、FIS-AT-03 の軸 (A)）: 長さの違う key の Dict と、
/// 複数 byte の文字を含む Str を `for` する script は、両 engine で成功し、string の累積・per-item peak
/// が exact 一致する。
#[test]
fn for_iteration_list_of_dict_and_str_charges_agree() {
    assert_single(&SingleFixture {
        label: "for: Dict（長さの違う key）の反復列",
        source: "let d = {\"a\": 1, \"bcd\": 2, \"é\": 3, \"日本語\": 4}\n\
                 let n = 0\nfor k in d\n    n = n + len(k)\nend\nprint(n)\n",
        limits: Limits::Default,
        expect: ExpectOutcome::Success,
    });
    assert_single(&SingleFixture {
        label: "for: Str（複数 byte の文字）の反復列",
        source: "let s = \"aé日😀bc\"\n\
                 let n = 0\nfor c in s\n    n = n + len(c)\nend\nprint(n)\n",
        limits: Limits::Default,
        expect: ExpectOutcome::Success,
    });
}

/// 上限側（FIS-AT-04 の軸 (A)）: 反復列の文字列が `max_string_allocations`（既定 1,000,000）を超える
/// と、両 engine で `StringAllocations` の terminal（全 field 一致）で止まる。文字数が
/// `max_collection_elements` を超える Str は、要素を作る前に collection の上限で止まる。
#[test]
fn for_iteration_list_limits_agree() {
    let doubled = "let s = \"ab\"\nfor i in range(0, {n})\n    s = s + s\nend\n";
    // 2^19 文字を 2 回 `for` する（各回 1 要素目で break）。反復列の文字列が累積で 100 万個を超える。
    assert_single(&SingleFixture {
        label: "for: Str の反復列が StringAllocations で止まる",
        source: Box::leak(
            format!(
                "{}for c in s\n    break\nend\nfor c in s\n    break\nend\n",
                doubled.replace("{n}", "18")
            )
            .into_boxed_str(),
        ),
        limits: Limits::Default,
        expect: ExpectOutcome::Failure,
    });
    // 2^20 文字 > max_collection_elements（既定 1,000,000）。
    assert_single(&SingleFixture {
        label: "for: Str の文字数が collection の上限を超える",
        source: Box::leak(
            format!(
                "{}for c in s\n    break\nend\n",
                doubled.replace("{n}", "19")
            )
            .into_boxed_str(),
        ),
        limits: Limits::Default,
        expect: ExpectOutcome::Failure,
    });
}

// =============================================================================
// matrix: budget 境界（exact-limit 成功 / +1 で BudgetExceeded）
// =============================================================================
//
// 注入経路は Limits 制約に従う:
// - fuel は in-process `Fuel(n)` で両 engine を数値突合（集約元: integration.rs:1622
//   step_limit_env_still_gates_both_engines_via_budget_ledger の in-process 格上げ）。
// - collection/string/source/I-O/heap は VM に in-process の per-resource 注入 API が無いため
//   subprocess 層 `TSUMUGI_MAX_*` で宣言する。各行の doc に集約元 integration.rs 行を明記する。

/// fuel 境界（exact-limit 成功）: in-process で fuel 上限を注入し、十分な上限なら両 engine が
/// 成功して engine 間不変軸が一致する。集約元: integration.rs:1622。
///
/// N−1 での失敗（StepLimit terminal の全 field 一致）は、末尾「F-1: fuel parity」節の
/// `assert_fuel_parity` が各 script について検査する（F-1 で tree/VM の課金点と line を揃えた）。
#[test]
fn budget_boundary_fuel_exact_limit_in_process() {
    // 既定上限で成功する基準（fuel を十分大きく取り、両 engine が成功 + 不変軸一致）。
    assert_single(&SingleFixture {
        label: "fuel: 十分な上限で成功",
        source: "let i = 0\nwhile i < 10\n    i = i + 1\nend\nprint(i)\n",
        limits: Limits::Fuel(100_000),
        expect: ExpectOutcome::Success,
    });
}

/// collection 要素数境界（集約元: integration.rs:1596
/// collection_limit_is_consistent_in_both_engines）。
#[test]
fn budget_boundary_collection_subprocess() {
    // exact-limit: 上限 3 で 3 要素 literal は両 engine で成功し、同じ出力。
    assert_subprocess(&SubprocessFixture {
        label: "collection: 上限ちょうど(3)で成功",
        source: "print([1, 2, 3])\n",
        limits: EnvLimits {
            envs: vec![("TSUMUGI_MAX_COLLECTION_SIZE", "3")],
        },
        expect: SubprocessExpect::Success,
    });
    // +1: 上限 2 で 3 要素 literal は両 engine で CollectionLimit 超過。
    assert_subprocess(&SubprocessFixture {
        label: "collection: 上限+1(2<3)で両 engine 超過",
        source: "print([1, 2, 3])\n",
        limits: EnvLimits {
            envs: vec![("TSUMUGI_MAX_COLLECTION_SIZE", "2")],
        },
        expect: SubprocessExpect::Exceeded {
            stderr_contains: "コレクション要素数が上限を超えました",
        },
    });
}

/// step 上限 env 境界（集約元: integration.rs:1622）。subprocess 層でも env が両 engine へ
/// 対称に効くことを固定する（in-process `Fuel` 行と相補的: env 注入経路の parity）。
#[test]
fn budget_boundary_step_env_subprocess() {
    assert_subprocess(&SubprocessFixture {
        label: "step: TSUMUGI_MAX_STEPS=50 で両 engine 超過",
        source: "let i = 0\nwhile i < 1000000\n    i = i + 1\nend\nprint(i)\n",
        limits: EnvLimits {
            envs: vec![("TSUMUGI_MAX_STEPS", "50")],
        },
        expect: SubprocessExpect::Exceeded {
            stderr_contains: "ステップ上限に達しました",
        },
    });
}

/// heap 累積境界（集約元: integration.rs:2918
/// heap_accumulation_trips_limit_in_both_engines）。live_heap 上限を跨入力で積み上げ、
/// 両 engine で HeapLimit 超過に至る。
#[test]
fn budget_boundary_heap_subprocess() {
    assert_subprocess(&SubprocessFixture {
        label: "heap: live_heap 上限を跨入力で超過",
        source: "let a = \"xxxxxxxxxxxxxxxx\"\n\
                 let b = a + a\n\
                 let c = b + b\n\
                 let d = c + c\n\
                 let e = d + d\n",
        limits: EnvLimits {
            // 小さな live heap 上限。文字列連結で積み上げると超過する。
            envs: vec![("TSUMUGI_MAX_LIVE_HEAP_BYTES", "256")],
        },
        expect: SubprocessExpect::Exceeded {
            stderr_contains: "ヒープ",
        },
    });
}

/// output_calls 境界（集約元: integration.rs:2031 output_calls_limit_*）。
#[test]
fn budget_boundary_output_calls_subprocess() {
    assert_subprocess(&SubprocessFixture {
        label: "output_calls: 1 つの submission が上限を超えると両 engine 停止",
        // REPL は submission ごとに数える（fix-repl-submission-budget）ので、3 回の print を 1 つの
        // submission（ブロック）にまとめて上限 2 を超えさせる。
        source: "if true\n    print(1)\n    print(2)\n    print(3)\nend\n",
        limits: EnvLimits {
            envs: vec![("TSUMUGI_MAX_OUTPUT_CALLS", "2")],
        },
        expect: SubprocessExpect::Exceeded {
            stderr_contains: "上限",
        },
    });
}

// =============================================================================
// matrix: REPL 継続（複数入力を 1 台帳で回し入力間 usage を突合）
// =============================================================================

/// 跨入力の source_bytes 累積（集約元: integration.rs:2011
/// source_bytes_cumulative_limit_gates_across_inputs_in_both_engines の in-process 数値格上げ）。
/// 複数入力を 1 台帳で回し、各入力後の usage が両 engine で全一致することを突合する。
#[test]
fn repl_continuation_cumulative_usage_agrees() {
    assert_repl(&ReplFixture {
        label: "REPL: 跨入力の usage 累積一致",
        inputs: &[
            "let x = 1\n",
            "let y = x + 2\n",
            "print(x + y)\n",
            "let z = [1, 2, 3]\n",
        ],
        parity: ParityMode::InvariantAxesAndTrend,
    });
}

/// index 代入の recover + 次入力での書き込み継続（集約元: integration.rs:2094
/// index_assign_recovers_and_writes_across_inputs_in_both_engines）。
/// 失敗入力後に language-state が巻き戻り、次入力の書き込みが継続することを usage で突合する。
#[test]
fn repl_continuation_index_assign_recover_agrees() {
    assert_repl(&ReplFixture {
        label: "REPL: index 代入 recover 後の継続",
        inputs: &[
            "let xs = [10, 20, 30]\n",
            "xs[9] = 1\n",  // 範囲外: エラーで rollback
            "xs[0] = 99\n", // 次入力で正常書き込み
            "print(xs[0])\n",
        ],
        parity: ParityMode::InvariantAxesAndTrend,
    });
}

/// エラー入力後の rollback/release で live_heap が回復する（集約元: integration.rs:2957
/// heap_released_after_repl_rollback_in_both_engines / :2879 reassignment release）。
/// エラー入力の前後で live_heap が巻き戻る向きが両 engine で一致することを突合する。
#[test]
fn repl_continuation_rollback_release_agrees() {
    assert_repl(&ReplFixture {
        label: "REPL: エラー入力後の rollback release",
        inputs: &[
            "let base = [1, 2, 3]\n",
            "let big = [1, 2, 3, 4, 5]\nundefined_name\n", // 大きな確保のあとエラー → rollback
            "print(len(base))\n",
        ],
        parity: ParityMode::InvariantAxesAndTrend,
    });
}

/// retained closure code の課金持続/解放（集約元: closure_retain.rs の 4 不変量）。
///
/// closure が retain する code（tree=`FnDef.body`、VM=prototype `Rc<Chunk>`）は、engine 固有の
/// 表現差で live_heap/peak の絶対値が異なってよい（§5.3 A-1）。よって byte-exact な engine 間
/// 数値一致は求めず、**engine 内の大小関係（絶対不変量）+ engine 間の符号一致**で突合する。
///
/// 単純な「入力間増減の符号が両 engine で一致」だけだと、両 engine が同方向に誤って release する
/// 回帰（例: 無関係入力で retained code を落とす / drop しても release しない）が符号一致のまま
/// 通ってしまう。そこで paired fixture（retained 列 vs dropped 列）で各 engine 内の絶対不変量を
/// assert する。削除した `closure_retain.rs` の以下 4 不変量を移植する。
///
/// - 不変量1: closure を保持したまま無関係入力を回しても retained code は課金され続ける（保持列 > drop 列、各 engine 内で独立に）。
/// - 不変量2: closure を drop する入力の後は retained code が release される（post < pre、各 engine 内）。
/// - 不変量3: （ネスト版・下の test）跨入力生成した内側 closure も保持列 > drop 列。
/// - 不変量4: 保持列 - drop 列の符号が両 engine で一致する（片方だけ落ちる非対称を禁じる）。
#[test]
fn repl_continuation_retained_closure_charge_agrees() {
    // retained 列: 入力1 で closure 定義 → 入力2 で無関係入力（closure 保持）。
    // dropped 列: 入力1 で同じ closure 定義 → 入力2 で closure を drop（Int 再束縛）。
    // 入力2 完了後（index 1）で retained[1] > dropped[1] を各 engine で assert（不変量 1）。
    // dropped 列単体では input1(保持) > input2(drop 後) で release を assert（不変量 2）。
    assert_paired_closure(&PairedClosureFixture {
        label: "REPL: retained closure の課金持続と解放",
        retained: &["let f = fn(x) x + 1 end\n", "let y = 1\n"],
        dropped: &["let f = fn(x) x + 1 end\n", "f = 0\n"],
        cmp: 1,
        release: Some((0, 1)),
    });
}

/// ネスト closure の跨入力生成（集約元: closure_retain.rs:148
/// nested_closure_cross_input_creation_stays_charged）。
/// 外側を入力1 で定義 → 入力2 で呼んで内側を生成し保持 → 内側 retained code の課金持続。
#[test]
fn repl_continuation_nested_closure_charge_agrees() {
    // retained 列: 入力3 で無関係入力（内側 closure を保持）。
    // dropped 列: 入力3 で g を drop（内側 closure を落とす）。
    // 入力3 完了後（index 2）で retained[2] > dropped[2] を各 engine で assert（不変量 3）。
    // dropped 列単体では input2(内側保持) > input3(drop 後) で release を assert（不変量 2）。
    assert_paired_closure(&PairedClosureFixture {
        label: "REPL: ネスト closure 跨入力生成の課金",
        retained: &[
            "fn outer()\n  return fn(x) return x + 1 end\nend\n",
            "let g = outer()\n", // 内側生成 + 保持
            "let z = 2\n",       // 無関係入力: 内側 closure 保持
        ],
        dropped: &[
            "fn outer()\n  return fn(x) return x + 1 end\nend\n",
            "let g = outer()\n", // 内側生成 + 保持
            "g = 0\n",           // 内側 closure を drop
        ],
        cmp: 2,
        release: Some((1, 2)),
    });
}

// =============================================================================
// CAP-AT-17: source / import 本数会計の tree/VM parity（import graph staging）
// =============================================================================
//
// CAP-AT-17（capability-model.md §19）の N-1/N/N+1 境界は、source/import **本数** という
// engine 間不変軸（軸(A)）に効く。本 harness は「同じ import graph を tree と VM の両 engine で
// link/charge したとき、`source_count` / `import_count` / `source_bytes` / `import_bytes` が
// 完全一致する」ことを固定し、CAP-AT-17 の会計面で tree/VM 差を新たに生まないことを担保する。
//
// **本数の上限 trip（N+1 の BudgetExceeded）そのもの**は別テストで担保する:
// - tree arm: `tests/integration.rs::cap_at_17_source_count_boundary_tree` /
//   `cap_at_17_import_count_boundary_tree`（standard budget を in-process で N まで絞る）。
// - CLI（tree/VM 両 arm）: `tests/integration.rs::import_count_limit_gates_file_execution`（legacy env budget）。
// ここ（differential）が担保するのは、その両者が前提にする **会計の一致**（同じ graph なら同じ
// count/bytes を積む）であり、trip 値そのものではない。これは §5.3 の「backend 間で揃えるのは
// 課金の有無」という線引きと整合する。

/// import graph を staging し、tree / VM 両 engine の link/charge 後 usage を突合する fixture。
struct ImportGraphFixture {
    label: &'static str,
    /// tempdir に書き出す import module（ファイル名, 本文）。
    imports: &'static [(&'static str, &'static str)],
    /// root（`main.tsg`）の本文。import 文は相対ファイル名で書く。
    root: &'static str,
}

/// tree/VM・テストごとに別パスを使う一時ディレクトリ（`integration.rs::TestDir` と同形の最小複製。
/// cross-crate 共有は統合テストでは困難なため本 harness で必要な範囲だけ複製する）。
struct ImportTestDir {
    path: std::path::PathBuf,
}

impl ImportTestDir {
    /// `label` は失敗メッセージ（`assert_invariant_axes`）側で使う識別子で、ディレクトリ名には
    /// 使わない。label には日本語・コロン・括弧が含まれ、Windows ではコロンがパスの特殊文字扱い
    /// となり `create_dir_all` が `NotADirectory` で失敗するため（OS 依存回避）、ディレクトリ名は
    /// PID と連番だけで一意化する。
    fn new(_label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("tsumugi-diff-{}-{}", std::process::id(), unique));
        std::fs::remove_dir_all(&path).ok();
        std::fs::create_dir_all(&path).expect("一時ディレクトリの作成に失敗");
        Self { path }
    }
}

impl Drop for ImportTestDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).ok();
    }
}

/// import graph を staging し、`(root_path, dir)` を返す。`dir` は返り値が生きている間ファイルを保つ。
fn stage_import_graph(fixture: &ImportGraphFixture) -> (std::path::PathBuf, ImportTestDir) {
    let dir = ImportTestDir::new(fixture.label);
    for (name, body) in fixture.imports {
        std::fs::write(dir.path.join(name), body).expect("import module の作成に失敗");
    }
    let root_path = dir.path.join("main.tsg");
    std::fs::write(&root_path, fixture.root).expect("root script の作成に失敗");
    (root_path, dir)
}

/// staging したディレクトリを `@default` mount にした resolver で root を link する（capability-model §10）。
fn link_import_graph(
    dir: &std::path::Path,
    root_source: &str,
) -> (tsumugi::embedding::Engine, tsumugi::LinkedScript) {
    use tsumugi::embedding::Engine;
    use tsumugi::{
        CompileOptions, ExecutionId, FilesystemModuleResolver, LinkRequest, MonotonicClock,
        MountName, OsDirectoryHandle, Source, SourceId, SymlinkPolicy, SystemMonotonicClock,
    };

    let pid = NonZeroU128::new(7).expect("non-zero");
    let handle = OsDirectoryHandle::new(dir.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let resolver = FilesystemModuleResolver::new(
        pid,
        [(MountName::new("default").expect("mount"), Arc::new(handle))],
    )
    .expect("resolver");
    let caps = CapabilitySet::builder()
        .module_resolver(Arc::new(resolver))
        .expect("grant resolver")
        .build();
    let engine = Engine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), root_source),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(0x4C49_4E4B).expect("non-zero")),
                caps,
                budget,
            ),
        )
        .expect("link は成功するはず");
    (engine, linked)
}

/// tree arm: `Engine::link` → `Engine::run`（link の graph から展開し、Link フェーズで source/import を課金する）。
fn run_tree_import_graph(dir: &std::path::Path, root_source: &str) -> BudgetUsage {
    use tsumugi::embedding::{ExecutionContext, ExecutionOutcome, ExecutionRequest};
    use tsumugi::{MonotonicClock, SystemMonotonicClock};

    let (engine, linked) = link_import_graph(dir, root_source);
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    let request = ExecutionRequest::new(budget, Arc::clone(&clock))
        .expect("request")
        .with_capabilities(print_capabilities())
        .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
    let mut context = ExecutionContext::new(&engine);
    match engine.run(&linked, &mut context, request) {
        ExecutionOutcome::Completed { usage } => usage,
        other => panic!("tree 実行は成功するはず: {other:?}"),
    }
}

/// VM arm: 同じ link の graph を `expand_for_cli` で展開して compile し、`Vm::charge_link_graph` で
/// tree と対称に source/import を課金してから `run`。
fn run_vm_import_graph(dir: &std::path::Path, root_source: &str) -> BudgetUsage {
    let (_engine, linked) = link_import_graph(dir, root_source);
    let (root_program, linked_program, expanded) = linked.expand_for_cli().expect("expand");
    let chunk = Compiler::new()
        .compile(linked_program.as_ref().unwrap_or(&root_program))
        .expect("linked program の compile に失敗");
    let mut vm = Vm::new(chunk);
    vm.set_capabilities(print_capabilities());
    let _tokens = vm
        .charge_link_graph(root_source.len() as u64, &root_program, &expanded)
        .expect("VM arm の charge は成功するはず");
    vm.run().expect("VM 実行は成功するはず");
    vm.budget_usage()
}

/// import graph を両 engine で link/charge し、source/import 会計軸が一致することを突合する。
fn assert_import_graph_parity(fixture: &ImportGraphFixture) {
    let (root_path, _dir) = stage_import_graph(fixture);
    let dir_path = root_path.parent().expect("root の親ディレクトリ");
    let tree = run_tree_import_graph(dir_path, fixture.root);
    let vm = run_vm_import_graph(dir_path, fixture.root);
    // source_count / import_count / source_bytes / import_bytes は engine 間不変軸（軸(A)）。
    assert_invariant_axes(fixture.label, &tree, &vm);
}

/// CAP-AT-17（source 本数）: root のみ（source 1 本）/ root + import 1 本（source 2 本）/
/// root + import 2 本（source 3 本）の各 graph で、tree と VM が同じ source/import 会計を積む。
/// standard 既定の上限（source_count=1_025 等）では trip しないため成功し、会計軸が一致する。
#[test]
fn cap_at_17_source_count_charge_parity() {
    // N-1 相当: root のみ（source 1 本・import 0 本）。
    assert_import_graph_parity(&ImportGraphFixture {
        label: "CAP-AT-17: source 1 本（root のみ）の会計一致",
        imports: &[],
        root: "print(\"ROOT\")\n",
    });
    // N 相当: root + import 1 本（source 2 本・import 1 本）。
    assert_import_graph_parity(&ImportGraphFixture {
        label: "CAP-AT-17: source 2 本（root + import 1 本）の会計一致",
        imports: &[("a.tsg", "let a1 = 1\n")],
        root: "import \"a.tsg\"\nprint(\"ROOT\")\n",
    });
    // N+1 相当: root + import 2 本（source 3 本・import 2 本）。
    assert_import_graph_parity(&ImportGraphFixture {
        label: "CAP-AT-17: source 3 本（root + import 2 本）の会計一致",
        imports: &[("a.tsg", "let a1 = 1\n"), ("b.tsg", "let b1 = 2\n")],
        root: "import \"a.tsg\"\nimport \"b.tsg\"\nprint(\"ROOT\")\n",
    });
}

// =============================================================================
// E9: VM file/stdin の import・resolver gate が tree file/stdin と観測一致する（CLI subprocess）
// =============================================================================
//
// E9 で VM file/stdin（`execute_vm_with_path`）は link 層 capability gate（Engine resolver、
// `module_resolver` capability、`--allow-import-root` で grant）へ統合された。本テストは同一の
// import graph を tree と VM の CLI subprocess で実行し、観測挙動が一致することを固定する:
//   (a) import root 無し → 両 engine とも exit≠0 かつ stderr に `--allow-import-root` の Denied 診断。
//   (b) import root 指定 → 両 engine とも exit=0 かつ stdout 一致（import した値が使える）。
// `@NAME/...` の両 engine 成功は `cli_safe_profile.rs::at_syntax_import_runs_in_both_engines`
// が既にカバーしているため重複させない。

/// 同一 script を tree/VM の CLI subprocess で実行し `Output` を返す。
fn run_file_subprocess(
    root_path: &std::path::Path,
    use_vm: bool,
    import_root: Option<&str>,
) -> std::process::Output {
    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    if let Some(root) = import_root {
        command.arg("--allow-import-root").arg(root);
    }
    command
        .arg(root_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command.output().expect("tsumugi プロセスの起動に失敗")
}

/// E9 差分 parity: 同一 import graph を tree/VM で実行したとき、未 grant の Denied と
/// grant 時の成功・stdout が tree/VM で一致する。
#[test]
fn vm_import_gate_matches_tree_file_stdin() {
    let dir = ImportTestDir::new("E9: VM import gate parity");
    std::fs::write(dir.path.join("lib.tsg"), "let helper = 42\n")
        .expect("import module の作成に失敗");
    let root_path = dir.path.join("main.tsg");
    std::fs::write(&root_path, "import \"lib.tsg\"\nprint(helper)\n")
        .expect("root script の作成に失敗");

    // (a) import root 無し → 両 engine terminal Denied（exit≠0、`--allow-import-root` 診断）。
    let tree_denied = run_file_subprocess(&root_path, false, None);
    let vm_denied = run_file_subprocess(&root_path, true, None);
    let (_, tree_denied_err) = output_text(&tree_denied);
    let (_, vm_denied_err) = output_text(&vm_denied);
    assert!(
        !tree_denied.status.success() && !vm_denied.status.success(),
        "未 grant + import は tree/VM とも拒否される (tree={:?}, vm={:?})",
        tree_denied.status,
        vm_denied.status
    );
    assert!(
        tree_denied_err.contains("--allow-import-root")
            && vm_denied_err.contains("--allow-import-root"),
        "両 engine の Denied 診断が対処方法を示す\n--- tree ---\n{tree_denied_err}\n--- vm ---\n{vm_denied_err}"
    );
    assert_eq!(
        tree_denied_err, vm_denied_err,
        "未 grant の Denied 診断は tree/VM で byte 一致する"
    );

    // (b) import root 指定 → 両 engine 成功・stdout 一致。
    let import_root = format!("default={}", dir.path.to_str().expect("UTF-8 パス"));
    let tree_ok = run_file_subprocess(&root_path, false, Some(&import_root));
    let vm_ok = run_file_subprocess(&root_path, true, Some(&import_root));
    let (tree_ok_out, tree_ok_err) = output_text(&tree_ok);
    let (vm_ok_out, vm_ok_err) = output_text(&vm_ok);
    assert!(
        tree_ok.status.success() && vm_ok.status.success(),
        "import root 指定で tree/VM とも成功する\n--- tree stderr ---\n{tree_ok_err}\n--- vm stderr ---\n{vm_ok_err}"
    );
    assert_eq!(
        tree_ok_out, vm_ok_out,
        "grant 時の import 実行結果（stdout）は tree/VM で一致する"
    );
    assert!(
        tree_ok_out.contains("42"),
        "import した値が使える: {tree_ok_out}"
    );
}

// =============================================================================
// F-1: fuel parity（execution-control §14「F-1 実装スライス」）
// =============================================================================
//
// VM の fuel は tree と同じ (F1) ループの back-edge・(F2) user function 呼び出し・(F3) callback で
// だけ課金する。tree は成功 path で `committed.fuel` を 0 として snapshot する（入力ごとに reset）
// ため、usage の直接比較ではなく「成功する最小の fuel 上限 N」を二分探索で求め、これを消費 fuel
// として両 engine で exact 突合する。N では両 engine とも成功し、N−1 では両 engine とも同じ
// `TsumugiError`（kind/message/line/trace の全 field）で止まることも確かめる（F1-AT-03）。

/// in-process で VM を 1 回実行し、`(result, watchdog の tick 数)` を返す（F1-AT-07 用）。
fn run_vm_with_watchdog(source: &str, fuel: u64) -> (Result<(), TsumugiError>, u64) {
    let tokens = Lexer::new(source).tokenize();
    let program = Parser::new(tokens).parse().expect("パースに失敗");
    let chunk = Compiler::new().compile(&program).expect("compile に失敗");
    let mut vm = Vm::new(chunk);
    vm.set_capabilities(print_capabilities());
    vm.set_max_steps(fuel);
    let result = vm.run();
    (result, vm.watchdog_ticks())
}

/// `run` が fuel 上限 `n` で成功する最小の `n` を二分探索で求める（上限 2^22 まで）。
fn min_fuel(label: &str, run: impl Fn(u64) -> bool) -> u64 {
    const MAX: u64 = 1 << 22;
    assert!(run(MAX), "[{label}] fuel {MAX} でも成功しません");
    if run(0) {
        return 0;
    }
    let (mut lo, mut hi) = (0u64, MAX); // run(lo) == false, run(hi) == true
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if run(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// F1-AT-01/02/03/07、F2b-AT-01（課金点を `Charge` / `FuelSchedule` へ寄せても観測が変わらない）: 消費 fuel・上限境界・watchdog の非干渉を 1 script について検査する。
/// 両 engine で一致した消費 fuel（成功する最小の上限 N）を返す。
fn assert_fuel_parity(label: &str, source: &str) -> u64 {
    let tree_ok = |n: u64| run_tree_single(source, Limits::Fuel(n)).1.is_ok();
    let vm_ok = |n: u64| run_vm_single(source, Limits::Fuel(n)).1.is_ok();
    let tree_fuel = min_fuel(&format!("{label} [tree]"), tree_ok);
    let vm_fuel = min_fuel(&format!("{label} [vm]"), vm_ok);
    assert_eq!(
        tree_fuel, vm_fuel,
        "[{label}] 消費 fuel が tree/VM で不一致 (F1-AT-01/02)"
    );

    // F1-AT-03: N で両方成功、N−1 で両方が同じ terminal で失敗する。
    if tree_fuel > 0 {
        let below = Limits::Fuel(tree_fuel - 1);
        let tree_err = run_tree_single(source, below).1.err();
        let vm_err = run_vm_single(source, below).1.err();
        assert!(tree_err.is_some(), "[{label}] N−1 で tree が失敗しません");
        assert_eq!(
            tree_err, vm_err,
            "[{label}] N−1 の terminal（kind/message/line/trace）が tree/VM で不一致 (F1-AT-03)"
        );
    }

    // F1-AT-07: 正規 compiler 出力では watchdog の tick 数は「fuel 課金数 + root frame 数」以下。
    let (result, ticks) = run_vm_with_watchdog(source, tree_fuel);
    assert!(result.is_ok(), "[{label}] VM が N で成功しません");
    assert!(
        ticks <= tree_fuel + 1,
        "[{label}] watchdog の tick 数 {ticks} が fuel 課金数 {tree_fuel} + 1 を超えています (F1-AT-07)"
    );
    tree_fuel
}

/// F1-AT-01: ループ系の消費 fuel が tree/VM で一致する。
#[test]
fn f1_fuel_parity_loops() {
    let cases: &[(&str, &str)] = &[
        ("while", "let i = 0\nwhile i < 20\n  i = i + 1\nend\n"),
        (
            "for",
            "let s = 0\nfor x in range(0, 20)\n  s = s + x\nend\n",
        ),
        (
            "入れ子ループ",
            "let s = 0\nfor x in range(0, 5)\n  let j = 0\n  while j < 4\n    s = s + j\n    j = j + 1\n  end\nend\n",
        ),
        (
            "while + continue",
            "let i = 0\nwhile i < 20\n  i = i + 1\n  if i % 2 == 0\n    continue\n  end\nend\n",
        ),
        (
            "for + continue",
            "let s = 0\nfor x in range(0, 20)\n  if x % 3 == 0\n    continue\n  end\n  s = s + x\nend\n",
        ),
        (
            "break",
            "let i = 0\nwhile true\n  i = i + 1\n  if i == 15\n    break\n  end\nend\n",
        ),
        (
            "try 内のループ",
            "try\n  let i = 0\n  while i < 10\n    i = i + 1\n  end\ncatch e\n  let x = 1\nend\n",
        ),
        ("ループなし", "let a = 1\nlet b = a + 2\n"),
    ];
    for (label, source) in cases {
        assert_fuel_parity(label, source);
    }
}

/// F1-AT-02: 呼び出し・callback 系の消費 fuel が tree/VM で一致する。
#[test]
fn f1_fuel_parity_calls_and_callbacks() {
    let cases: &[(&str, &str)] = &[
        (
            "再帰",
            "fn fib(n)\n  if n < 2\n    return n\n  end\n  return fib(n - 1) + fib(n - 2)\nend\nlet r = fib(10)\n",
        ),
        (
            "相互再帰",
            "fn ev(n)\n  if n == 0\n    return true\n  end\n  return od(n - 1)\nend\nfn od(n)\n  if n == 0\n    return false\n  end\n  return ev(n - 1)\nend\nlet r = ev(12)\n",
        ),
        (
            "closure",
            "fn make(k)\n  return fn(x) x + k end\nend\nlet f = make(3)\nlet s = 0\nfor x in range(0, 6)\n  s = s + f(x)\nend\n",
        ),
        (
            "map / filter / each",
            "let xs = range(0, 12)\nlet ys = map(xs, fn(x) x * 2 end)\nlet zs = filter(ys, fn(x) x > 4 end)\neach(zs, fn(x) x end)\n",
        ),
        (
            "callback 内の呼び出しとループ",
            "fn sq(x)\n  return x * x\nend\nlet ys = map(range(0, 5), fn(x)\n  let t = 0\n  let i = 0\n  while i < x\n    t = t + sq(i)\n    i = i + 1\n  end\n  return t\nend)\n",
        ),
    ];
    for (label, source) in cases {
        assert_fuel_parity(label, source);
    }
}

/// fix-vm-loop-control-outside-loop VLC-AT-01: 到達しない / 関数の境界で catch される
/// ループの外の `break` / `continue` でも、消費 fuel と N−1 の terminal が tree/VM で一致する。
#[test]
fn f1_fuel_parity_loop_control_outside_loop() {
    let cases: &[(&str, &str)] = &[
        (
            "到達しない break / continue",
            "let s = 0\nfor x in range(0, 6)\n  s = s + x\nend\nif false\n  break\nend\nfn f()\n  continue\nend\nfn g()\n  break\nend\nlet h = fn()\n  continue\nend\nlet t = 0\nwhile t < 3\n  t = t + 1\nend\n",
        ),
        (
            "関数の境界で catch される break",
            "fn g()\n  break\nend\nlet n = 0\nfor i in range(0, 4)\n  try\n    g()\n  catch e\n    n = n + 1\n  end\nend\n",
        ),
        (
            "関数の境界で catch される continue",
            "fn g()\n  try\n    continue\n  catch e\n    let z = 0\n  end\nend\nlet n = 0\nfor i in range(0, 4)\n  try\n    g()\n  catch e\n    n = n + 1\n  end\nend\n",
        ),
        (
            "callback の break を catch",
            "let n = 0\nfor i in range(0, 3)\n  try\n    map([1, 2], fn(x)\n      break\n    end)\n  catch e\n    n = n + 1\n  end\nend\n",
        ),
        (
            "callback の continue を catch",
            "let n = 0\nfor i in range(0, 3)\n  try\n    map([1, 2], fn(x)\n      continue\n    end)\n  catch e\n    n = n + 1\n  end\nend\n",
        ),
    ];
    for (label, source) in cases {
        assert_fuel_parity(label, source);
    }
}

// =============================================================================
// ILG-AT-05: link が確かめた graph から展開する新しい 2 経路の source/import 会計が tree/VM で一致する
// （capability-model §10、fix-import-run-from-link-graph）
// =============================================================================

/// tree は `Engine::link` → `Engine::run`、VM は同じ `LinkedScript` を `expand_for_cli` で展開して
/// `Compiler` に渡し、`Vm::charge_link_graph` で課金して `Vm::run` する（main.rs の
/// `execute_vm_with_path` と同じ組み立て）。source/import の 4 軸が一致することを照合する。
#[test]
fn ilg_at_05_graph_expansion_charge_parity() {
    use tsumugi::embedding::{Engine, ExecutionContext, ExecutionOutcome, ExecutionRequest};
    use tsumugi::{
        CompileOptions, ExecutionId, FilesystemModuleResolver, LinkRequest, MonotonicClock,
        MountName, OsDirectoryHandle, Source, SourceId, SymlinkPolicy, SystemMonotonicClock,
    };

    let dir = ImportTestDir::new("ILG-AT-05: graph expansion parity");
    std::fs::write(dir.path.join("a.tsg"), "let a1 = 1\n").expect("a.tsg");
    std::fs::write(dir.path.join("b.tsg"), "let b1 = 22\n").expect("b.tsg");
    let root = "import \"a.tsg\"\nimport \"b.tsg\"\nlet z = a1 + b1\n";

    let pid = NonZeroU128::new(7).expect("non-zero");
    let handle = OsDirectoryHandle::new(dir.path.clone(), pid, SymlinkPolicy::DenyAll);
    let resolver = FilesystemModuleResolver::new(
        pid,
        [(MountName::new("default").expect("mount"), Arc::new(handle))],
    )
    .expect("resolver");
    let caps = CapabilitySet::builder()
        .module_resolver(Arc::new(resolver))
        .expect("grant resolver")
        .build();

    let engine = Engine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), root),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let link_budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(0x4C49_4E4B).expect("non-zero")),
                caps,
                link_budget,
            ),
        )
        .expect("link");

    // tree arm: Engine::run（graph から展開）。
    let mut context = ExecutionContext::new(&engine);
    let run_budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    let request = ExecutionRequest::new(run_budget, Arc::clone(&clock))
        .expect("request")
        .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
    let tree = match engine.run(&linked, &mut context, request) {
        ExecutionOutcome::Completed { usage } => usage,
        other => panic!("tree 実行は成功するはず: {other:?}"),
    };

    // VM arm: 同じ LinkedScript を CLI 内部 shim で展開し、ModuleId 版の入口で課金する。
    let (root_program, linked_program, expanded) = linked.expand_for_cli().expect("expand");
    let chunk = Compiler::new()
        .compile(linked_program.as_ref().unwrap_or(&root_program))
        .expect("linked program の compile に失敗");
    let mut vm = Vm::new(chunk);
    let _tokens = vm
        .charge_link_graph(root.len() as u64, &root_program, &expanded)
        .expect("VM arm の charge は成功するはず");
    vm.run().expect("VM 実行は成功するはず");
    let vm_usage = vm.budget_usage();

    let a_len = "let a1 = 1\n".len() as u64;
    let b_len = "let b1 = 22\n".len() as u64;
    for (label, usage) in [("tree", &tree), ("vm", &vm_usage)] {
        assert_eq!(usage.committed.source_count, 3, "{label}");
        assert_eq!(
            usage.committed.source_bytes,
            root.len() as u64 + a_len + b_len,
            "{label}"
        );
        assert_eq!(usage.committed.import_count, 2, "{label}");
        assert_eq!(usage.committed.import_bytes, a_len + b_len, "{label}");
    }
    assert_eq!(tree.committed.source_count, vm_usage.committed.source_count);
    assert_eq!(tree.committed.source_bytes, vm_usage.committed.source_bytes);
    assert_eq!(tree.committed.import_count, vm_usage.committed.import_count);
    assert_eq!(tree.committed.import_bytes, vm_usage.committed.import_bytes);
}

// =============================================================================
// F-2c: §4.1 の主要 charge point（execution-control §14「F-2c 実装スライス」）
// =============================================================================
//
// 版 2 の課金: statement 1・expression 1・operation 1・invocation 5・loop iteration 2・host call attempt 10。
// どのノードをいつ数えるかは F-2c の判断 Q3 = A（実行した分だけを前順で数える）。期待値は §4.1 の表から
// 手計算した値で、`assert_fuel_parity` が両 engine の N の一致・N−1 の terminal の一致・watchdog の
// 非干渉もあわせて確かめる。

/// F2c-AT-01: `while` / `for` / 入れ子 / `continue` / `break` の必要 fuel が §4.1 の表から手計算した値と
/// 一致し、両 engine で同じ。
#[test]
fn f2c_at_01_loop_fuel_matches_hand_computed_table() {
    // 各期待値の末尾の「+ N + M」は版 5（fuel-bulk-charge-c）の Link フェーズの課金で、N は script の AST node 数
    // （import 文を含む parse 済みの program の Stmt・Expr の数）、M は source の `ceil(bytes / 64)`。
    let cases: &[(&str, &str, u64)] = &[
        // let 3（文 1・式 1・代入 1）+ while 文 1 + 条件 4（式 3・比較 1）× 4 回 + 反復 3 ×（2 + 代入文 6）。
        (
            "while",
            "let i = 0\nwhile i < 3\n  i = i + 1\nend\n",
            3 + 1 + 4 * 4 + 3 * (2 + 6) + 10 + 1,
        ),
        // let 3 + for 文 1 + 反復元の List 式 4（1 回だけ）+ 反復 3 ×（2 + 代入文 6）。
        (
            "for",
            "let s = 0\nfor x in [1, 2, 3]\n  s = s + x\nend\n",
            3 + 1 + 4 + 3 * (2 + 6) + 11 + 1,
        ),
        // 外側 for: 文 1 + List 3。外側の反復ごとに 2 + let 3 + while 文 1 + 条件 4 × 3 + 内側の反復 2 ×（2 + 6）。
        (
            "入れ子",
            "let s = 0\nfor x in [1, 2]\n  let j = 0\n  while j < 2\n    j = j + 1\n  end\nend\n",
            3 + (1 + 3) + 2 * (2 + 3 + 1 + 4 * 3 + 2 * (2 + 6)) + 16 + 2,
        ),
        // while の continue は文 1 だけを払い、次の反復の開始で 2 を払う（条件は毎回 4）。
        // 反復 3 回 × (2 + 代入文 6 + if 文 5)、continue 文 1 回、条件 4 回。
        (
            "while + continue",
            "let i = 0\nwhile i < 3\n  i = i + 1\n  if i == 2\n    continue\n  end\nend\n",
            3 + 1 + 4 * 4 + 3 * (2 + 6 + 5) + 1 + 15 + 2,
        ),
        // for 文 1 + List 5。x=1・3: 2 + if 5 + if 5 + 代入文 6、x=2: 2 + if 5 + continue 1、
        // x=4: 2 + if 5 + if 5 + break 1（break で抜ける反復も 2 を払う）。
        (
            "for + continue + break",
            "let n = 0\nfor x in [1, 2, 3, 4]\n  if x == 2\n    continue\n  end\n  if x == 4\n    break\n  end\n  n = n + x\nend\n",
            3 + (1 + 5) + 2 * (2 + 5 + 5 + 6) + (2 + 5 + 1) + (2 + 5 + 5 + 1) + 22 + 2,
        ),
    ];
    for (label, source, expected) in cases {
        assert_eq!(
            assert_fuel_parity(label, source),
            *expected,
            "[{label}] §4.1 の表から手計算した必要 fuel と違う"
        );
    }
}

/// F2c-AT-01: invocation は呼び出しの有無だけが違う 2 本の N の差が 5、loop iteration は反復回数だけが
/// 違う 2 本の N の差が「反復数差 ×（2 + 1 反復分の condition / iterable と body の課金）」。
#[test]
fn f2c_at_01_invocation_and_iteration_differences() {
    // `f` と `f()` はどちらも expression 1（callee が名前の call 式は callee を別に数えない）なので、
    // 差は invocation 5 だけ（本体は空）。
    let prelude = "fn f()\nend\n";
    let plain = assert_fuel_parity("参照", &format!("{prelude}let g = f\n"));
    let called = assert_fuel_parity("呼び出し", &format!("{prelude}let g = f()\n"));
    // call 式の node が 1 つ増える（版 5 の AST node。`f` は ident 1、`f()` は call 1 + ident 1）。
    assert_eq!(called - plain, 5 + 1, "user function の invocation");
    // lambda も invocation 5。lambda の本体は空にできないので、本体の return 文 2（文 1・式 1）が加わる。
    let plain = assert_fuel_parity("lambda 参照", "let h = fn() null end\nlet g = h\n");
    let called = assert_fuel_parity("lambda 呼び出し", "let h = fn() null end\nlet g = h()\n");
    assert_eq!(called - plain, 5 + 2 + 1, "lambda の invocation");
    // callback は要素 1 つにつき invocation 5 と、`map` の走査 1・`range` の生成 1（版 3、fuel-bulk-charge-a。
    // `range` の引数だけが違い、AST の大きさは同じ）。
    let cb = "fn f(x)\nend\n";
    let two = assert_fuel_parity("callback 2", &format!("{cb}let r = map(range(0, 2), f)\n"));
    let five = assert_fuel_parity("callback 5", &format!("{cb}let r = map(range(0, 5), f)\n"));
    assert_eq!(five - two, 3 * (5 + 1 + 1), "callback の invocation");

    // while: 1 反復 = 2 + 条件 4 + 本体の代入文 6。
    let w = |n: u32| format!("let i = 0\nwhile i < {n}\n  i = i + 1\nend\n");
    let diff = assert_fuel_parity("while 5", &w(5)) - assert_fuel_parity("while 3", &w(3));
    assert_eq!(diff, 2 * (2 + 4 + 6), "while の反復");
    // for: 反復元は 1 回だけ評価するので、1 反復 = 2 + 本体の代入文 6 + `range` の生成 1（版 3）。
    let f = |n: u32| format!("let s = 0\nfor x in range(0, {n})\n  s = s + x\nend\n");
    let diff = assert_fuel_parity("for 7", &f(7)) - assert_fuel_parity("for 3", &f(3));
    assert_eq!(diff, 4 * (2 + 6 + 1), "for の反復");
}

// =============================================================================
// fix-repl-submission-budget: REPL の使用量は submission ごとに数える（RSB-AT-03 の VM、RSB-AT-05）
// =============================================================================

/// RSB-AT-05: VM REPL を（据え直し → `charge_link_graph` → `run_repl_chunk`）で 2 回回したあとの
/// 台帳の `committed`・`peaks` は 2 回目の submission の分だけになり、tree と fuel 以外が一致する。
#[test]
fn rsb_at_05_vm_repl_usage_is_per_submission_and_matches_tree() {
    let src = "let t = upper(\"abc\") + \"def\"\nprint(t)\n";
    let (tree, vm) = both_engines_per_input(&[src, src]);

    let mut vm_first = vm[0].committed;
    let mut vm_second = vm[1].committed;
    let mut tree_first = tree[0].committed;
    let mut tree_second = tree[1].committed;
    for counters in [
        &mut vm_first,
        &mut vm_second,
        &mut tree_first,
        &mut tree_second,
    ] {
        counters.fuel = 0;
    }
    assert!(vm_second.source_bytes > 0 && vm_second.output_calls == 1);
    assert_eq!(vm_second, vm_first, "VM: 2 回目は 1 回目と同じ使用量");
    assert_eq!(tree_second, tree_first, "tree: 2 回目は 1 回目と同じ使用量");
    assert_eq!(vm_second, tree_second, "fuel 以外の counter が tree と一致");
    assert_eq!(vm[1].peaks, vm[0].peaks);
    assert_eq!(vm[1].peaks, tree[1].peaks);
}

/// RSB-AT-03（VM）: live heap は持ち越して baseline とし、peak は前の submission の最大値を含まない。
/// baseline が上限を超えるなら 1 文も実行せず `BudgetExceeded`（heap）、次の submission で変数を読める。
#[test]
fn rsb_at_03_vm_repl_carries_live_heap_as_baseline() {
    fn submit(
        vm: &mut Vm,
        compiler: &mut Compiler,
        src: &str,
        config: BudgetConfig,
    ) -> Result<(), TsumugiError> {
        let tokens = Lexer::new(src).tokenize();
        let program = Parser::new(tokens).parse().expect("パースに失敗");
        vm.begin_repl_submission(config);
        vm.charge_link_graph(src.len() as u64, &program, &[])?;
        // CLI と同じく、失敗した submission の compiler の状態は巻き戻す。
        let checkpoint = compiler.clone();
        let chunk = compiler.compile_repl_line(&program).expect("compile");
        let result = vm.run_repl_chunk(chunk);
        if result.is_err() {
            *compiler = checkpoint;
        }
        result
    }

    let loose = BudgetConfig::for_legacy(1_000_000, 1_000_000);
    let mut compiler = Compiler::new();
    let mut vm = Vm::new_repl();
    vm.set_capabilities(print_capabilities());

    submit(
        &mut vm,
        &mut compiler,
        "let big = range(0, 2000)\nlet tmp = range(0, 4000)\ntmp = null\n",
        loose,
    )
    .expect("submission 1");
    let first = vm.budget_usage();

    submit(&mut vm, &mut compiler, "let n = len(big)\n", loose).expect("submission 2");
    let second = vm.budget_usage();
    assert!(second.live_heap_bytes > 0);
    assert!(
        second.peak_heap_bytes < first.peak_heap_bytes,
        "peak は前の submission の最大値を含まない: {} vs {}",
        second.peak_heap_bytes,
        first.peak_heap_bytes
    );

    let mut tight = loose;
    tight.max_live_heap_bytes = second.live_heap_bytes / 2;
    let error = submit(&mut vm, &mut compiler, "let ran = 1\n", tight)
        .expect_err("baseline が上限を超えるので実行しない");
    assert!(
        error.message().contains("ヒープ") || error.message().contains("heap"),
        "{}",
        error.message()
    );

    submit(&mut vm, &mut compiler, "let m = len(big)\n", loose).expect("緩い budget で読める");
}

/// RSB-AT-03（VM の chunk）: submission 1 の chunk が大きいとき、submission 2 の `peak_heap_bytes` は
/// その chunk の分を含まない（前の chunk token を据え直しの前に release する）。
#[test]
fn rsb_at_03_vm_repl_previous_chunk_is_not_in_next_peak() {
    let loose = BudgetConfig::for_legacy(1_000_000, 1_000_000);
    let mut compiler = Compiler::new();
    let mut vm = Vm::new_repl();
    vm.set_capabilities(print_capabilities());
    let mut run = |src: &str| {
        let program = Parser::new(Lexer::new(src).tokenize())
            .parse()
            .expect("パースに失敗");
        vm.begin_repl_submission(loose);
        vm.charge_link_graph(src.len() as u64, &program, &[])
            .expect("link");
        let chunk = compiler.compile_repl_line(&program).expect("compile");
        vm.run_repl_chunk(chunk).expect("run");
        vm.budget_usage()
    };
    let big: String = (0..300).map(|i| format!("let v{i} = 1\n")).collect();
    let first = run(&big);
    let second = run("let z = 1\n");
    assert!(
        second.peak_heap_bytes <= second.live_heap_bytes + 200
            && first.peak_heap_bytes > second.live_heap_bytes + 2000,
        "peak={} live={}（前の chunk が peak に入っている）",
        second.peak_heap_bytes,
        second.live_heap_bytes
    );
    assert!(second.peak_heap_bytes < first.peak_heap_bytes);
}

// =============================================================================
// fix-cow-copy-parity: COW の複製の有無（pop・for の中の Dict 代入）の parity
// =============================================================================

/// `pop` を `count` 回呼ぶ script（要素数 `n` の List、`place` の binding）を組み立てる。
fn ccp_pop_source(place: &str, n: usize, count: usize) -> String {
    let pops = "pop(xs)\n".repeat(count);
    match place {
        "global" => format!("let xs = range(0, {n})\n{pops}print(len(xs))\n"),
        "local" => {
            format!(
                "fn f()\n  let xs = range(0, {n})\n  {body}  return len(xs)\nend\nprint(f())\n",
                body = "pop(xs)\n  ".repeat(count)
            )
        }
        "upvalue" => format!(
            "let xs = range(0, {n})\nfn f()\n  {body}return len(xs)\nend\nprint(f())\n",
            body = "pop(xs)\n  ".repeat(count)
        ),
        "upvalue_captured_local" => format!(
            "fn outer()\n  let xs = range(0, {n})\n  fn g()\n    {body}return 0\n  end\n  g()\n  return len(xs)\nend\nprint(outer())\n",
            body = "pop(xs)\n    ".repeat(count)
        ),
        _ => unreachable!(),
    }
}

/// CCP-AT-01: `pop(<識別子>)` の消費 fuel と上限 N / N−1 の境界が tree/VM で完全に一致する。
#[test]
fn ccp_at_01_pop_fuel_parity() {
    for place in ["global", "local", "upvalue", "upvalue_captured_local"] {
        for n in [10usize, 1000] {
            for count in [1usize, 2, 3] {
                let source = ccp_pop_source(place, n, count);
                assert_fuel_parity(&format!("pop {place} n={n} x{count}"), &source);
            }
        }
    }
    // 深度の読み直しが起きる形（最も深い要素が 1 つだけで、それを取り除く）。複製の有無で
    // 読み直しの fuel と順序が変わっていた（issue #502）。
    for n in [10usize, 200] {
        let flat = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
        for pops in [1usize, 2, 3] {
            let body = "pop(xs)\n".repeat(pops);
            assert_fuel_parity(
                &format!("pop 深度の読み直し global n={n} x{pops}"),
                &format!("let xs = [{flat}, [[1]]]\n{body}print(len(xs))\n"),
            );
            let body = "pop(xs)\n  ".repeat(pops);
            assert_fuel_parity(
                &format!("pop 深度の読み直し local n={n} x{pops}"),
                &format!(
                    "fn f()\n  let xs = [{flat}, [[1]], [2]]\n  {body}return len(xs)\nend\nprint(f())\n"
                ),
            );
        }
    }
    // 取り出した要素を使う式
    assert_fuel_parity(
        "pop の戻り値",
        "let xs = range(0, 10)\nlet a = pop(xs)\nlet b = pop(xs)\nprint(a + b)\n",
    );
}

/// CCU-AT-02 の script（`tests/scaling.rs` の `ccu_source` と同じ形）。
fn ccu_source(place: &str, op: &str, k: usize, n: usize) -> String {
    let init = if op == "dict_set" {
        let entries = (0..n)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{{{entries}}}")
    } else {
        format!("range(0, {n})")
    };
    let stmt = match op {
        "push" => "push(xs, 1)",
        "pop" => "pop(xs)",
        "list_set" => "xs[0] = 7",
        "dict_set" => "xs[\"k0\"] = 7",
        _ => unreachable!(),
    };
    let body = |indent: &str| {
        (0..k)
            .map(|_| format!("{indent}{stmt}\n"))
            .collect::<String>()
    };
    match place {
        "global" => format!(
            "let xs = {init}\nfn f()\n{}  return len(xs)\nend\nprint(f())\nprint(f())\n",
            body("  ")
        ),
        "inner" => format!(
            "fn outer()\n  let xs = {init}\n  fn g()\n{}    return len(xs)\n  end\n  return g()\nend\nprint(outer())\n",
            body("    ")
        ),
        "outer" => format!(
            "fn outer()\n  let xs = {init}\n  fn g()\n    return len(xs)\n  end\n{}  return g()\nend\nprint(outer())\n",
            body("  ")
        ),
        _ => unreachable!(),
    }
}

/// CCU-AT-02: cell 経由の書き換えの消費 fuel と上限 N / N−1 の境界が tree/VM で一致する
/// （関数を複数回呼ぶ形、深度の読み直しが起きる `pop` を含む）。
#[test]
fn ccu_at_02_cell_write_fuel_parity() {
    for place in ["global", "inner", "outer"] {
        for op in ["push", "pop", "list_set", "dict_set"] {
            for n in [10usize, 1000] {
                for k in [1usize, 2, 3] {
                    assert_fuel_parity(
                        &format!("cell {place} {op} n={n} x{k}"),
                        &ccu_source(place, op, k, n),
                    );
                }
            }
        }
    }
    // 深度の読み直しが起きる形（最も深い要素を cell 経由で `pop` で取り除く）。
    for n in [10usize, 200] {
        let flat = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
        for pops in [1usize, 2, 3] {
            assert_fuel_parity(
                &format!("cell pop 深度の読み直し global n={n} x{pops}"),
                &format!(
                    "let xs = [{flat}, [[1]]]\nfn f()\n  {}return len(xs)\nend\nprint(f())\n",
                    "pop(xs)\n  ".repeat(pops)
                ),
            );
            assert_fuel_parity(
                &format!("cell pop 深度の読み直し captured local n={n} x{pops}"),
                &format!(
                    "fn outer()\n  let xs = [{flat}, [[1]], [2]]\n  fn g()\n    return len(xs)\n  end\n  {}return g()\nend\nprint(outer())\n",
                    "pop(xs)\n  ".repeat(pops)
                ),
            );
        }
    }
}

/// CCU-AT-02（CLI）: cell 経由の書き換えの stdout・stderr・exit code が tree と `--vm` で一致する。
#[test]
fn ccu_at_02_cli_stdout_stderr_exit_code_match() {
    let dir = std::env::temp_dir().join(format!("tsumugi_ccu_at_02_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let mut cases = Vec::new();
    for place in ["global", "inner", "outer"] {
        for op in ["push", "pop", "list_set", "dict_set"] {
            cases.push((format!("{place}_{op}"), ccu_source(place, op, 2, 50)));
        }
    }
    for (label, source) in &cases {
        let path = dir.join(format!("{label}.tsu"));
        std::fs::write(&path, source).expect("write script");
        let run = |vm: bool| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_tsumugi"));
            if vm {
                cmd.arg("--vm");
            }
            cmd.arg(&path).output().expect("run")
        };
        let (tree, vm) = (run(false), run(true));
        assert_eq!(
            tree.status.code(),
            vm.status.code(),
            "[{label}] exit code (CCU-AT-02)"
        );
        assert_eq!(tree.stdout, vm.stdout, "[{label}] stdout (CCU-AT-02)");
        let strip = |b: &[u8]| {
            String::from_utf8_lossy(b)
                .lines()
                .filter(|l| !l.contains("VM"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(
            strip(&tree.stderr),
            strip(&vm.stderr),
            "[{label}] stderr (CCU-AT-02)"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// CCU-AT-03: VM の REPL で、top-level の List を入力の中で closure に捕捉して昇格し、cell 経由で
/// 書き換えた後に失敗する入力は、昇格前の値と binding へ戻る。前の入力で昇格済みの binding を
/// 書き換えて失敗する入力も元の値へ戻る。
#[test]
fn ccu_at_03_vm_repl_rollback_after_promotion() {
    fn submit(vm: &mut Vm, compiler: &mut Compiler, src: &str) -> Result<(), TsumugiError> {
        let program = Parser::new(Lexer::new(src).tokenize())
            .parse()
            .expect("パースに失敗");
        vm.begin_repl_submission(BudgetConfig::for_legacy(1_000_000, 1_000_000));
        vm.charge_link_graph(src.len() as u64, &program, &[])?;
        let checkpoint = compiler.clone();
        let chunk = compiler.compile_repl_line(&program).expect("compile");
        let result = vm.run_repl_chunk(chunk);
        if result.is_err() {
            *compiler = checkpoint;
        }
        result
    }

    let mut compiler = Compiler::new();
    let mut vm = Vm::new_repl();
    vm.set_capabilities(print_capabilities());
    submit(
        &mut vm,
        &mut compiler,
        "let xs = range(0, 100)
",
    )
    .expect("入力 1");

    // 入力の中で昇格し、cell 経由で書き換えてから失敗する。
    submit(
        &mut vm,
        &mut compiler,
        "fn f()
  push(xs, 1)
  pop(xs)
  pop(xs)
  return len(xs)
end
f()
let z = 1 / 0
",
    )
    .expect_err("入力 2 は失敗する");
    // 昇格前の値（要素数 100）へ戻り、binding を読める・書き換えられる。
    submit(
        &mut vm,
        &mut compiler,
        "if len(xs) != 100
  let z = 1 / 0
end
if xs[99] != 99
  let z = 1 / 0
end
xs[0] = 5
",
    )
    .expect("入力 3: 元の値を読めて書き換えられる");

    // 前の入力で昇格済みの binding（closure が捕捉）。
    submit(
        &mut vm,
        &mut compiler,
        "fn g()
  return len(xs)
end
",
    )
    .expect("入力 4");
    submit(
        &mut vm,
        &mut compiler,
        "push(xs, 1)
pop(xs)
pop(xs)
let z = 1 / 0
",
    )
    .expect_err("入力 5 は失敗する");
    submit(
        &mut vm,
        &mut compiler,
        "if g() != 100
  let z = 1 / 0
end
if xs[0] != 5
  let z = 1 / 0
end
push(xs, 1)
if g() != 101
  let z = 1 / 0
end
",
    )
    .expect("入力 6: 昇格済みの binding も元の値へ戻っている");
}

/// CCP-AT-03: `for k in d` の中の `d[k] = …` の消費 fuel と境界が tree/VM で一致する（`break` を含む）。
#[test]
fn ccp_at_03_for_dict_assign_fuel_parity() {
    let entries = |n: usize| {
        (0..n)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for n in [1usize, 5, 200, 1000] {
        let dict = entries(n);
        assert_fuel_parity(
            &format!("for dict assign n={n}"),
            &format!("let d = {{{dict}}}\nfor k in d\n  d[k] = 2\nend\nprint(len(d))\n"),
        );
        assert_fuel_parity(
            &format!("for dict assign break n={n}"),
            &format!("let d = {{{dict}}}\nfor k in d\n  d[k] = 2\n  break\nend\nprint(len(d))\n"),
        );
        assert_fuel_parity(
            &format!("for dict 関数内 n={n}"),
            &format!(
                "fn f()\n  let d = {{{dict}}}\n  for k in d\n    d[k] = 2\n  end\n  return len(d)\nend\nprint(f())\n"
            ),
        );
    }
    assert_fuel_parity(
        "for str",
        "let s = \"abc\"\nlet d = {\"a\": 1}\nfor c in s\n  d[c] = 1\nend\nprint(len(d))\n",
    );
}

/// CCP-AT-01・03（CLI）: `pop` と `for` の中の Dict 代入の script で、tree と `--vm` の stdout・stderr
/// （experimental 警告を除く）・exit code が一致する（失敗する script を含む）。
#[test]
fn ccp_at_01_03_cli_stdout_stderr_exit_code_match() {
    let dict = |n: usize| {
        (0..n)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut sources: Vec<(String, String)> = Vec::new();
    for place in ["global", "local", "upvalue", "upvalue_captured_local"] {
        for n in [10usize, 1000] {
            for count in [1usize, 2] {
                sources.push((
                    format!("pop {place} n={n} x{count}"),
                    ccp_pop_source(place, n, count),
                ));
            }
        }
    }
    sources.push((
        "pop の戻り値".into(),
        "let xs = range(0, 10)\nlet a = pop(xs)\nlet b = pop(xs)\nprint(a + b)\nprint(len(xs))\n"
            .into(),
    ));
    sources.push((
        "共有中の pop".into(),
        "let xs = range(0, 10)\nlet ys = xs\npop(xs)\nprint(len(xs))\nprint(len(ys))\n".into(),
    ));
    sources.push((
        "空 List の pop（失敗）".into(),
        "let xs = [1]\npop(xs)\npop(xs)\nprint(\"unreachable\")\n".into(),
    ));
    for n in [1usize, 1000] {
        let d = dict(n);
        sources.push((
            format!("for dict assign n={n}"),
            format!(
                "let d = {{{d}}}\nfor k in d\n  d[k] = 2\nend\nprint(len(d))\nprint(d[\"k0\"])\n"
            ),
        ));
        sources.push((
            format!("for dict assign break n={n}"),
            format!("let d = {{{d}}}\nfor k in d\n  d[k] = 2\n  break\nend\nprint(d[\"k0\"])\n"),
        ));
    }
    sources.push((
        "for dict の反復は開始時の key（途中で足した key は回らない）".into(),
        "let d = {\"a\": 1, \"b\": 2}\nfor k in d\n  d[k + \"x\"] = 0\n  print(k)\nend\nprint(len(d))\n"
            .into(),
    ));

    let dir = ImportTestDir::new("CCP CLI parity");
    for (label, source) in &sources {
        let script = dir.path.join("ccp.tsg");
        std::fs::write(&script, source).expect("script の書き込みに失敗");
        let tree = run_file_subprocess(&script, false, None);
        let vm = run_file_subprocess(&script, true, None);
        assert_eq!(
            tree.status.code(),
            vm.status.code(),
            "[{label}] exit code が tree/VM で不一致 (CCP-AT-01/03)"
        );
        assert_eq!(
            output_text(&tree),
            output_text(&vm),
            "[{label}] stdout/stderr が tree/VM で不一致 (CCP-AT-01/03)"
        );
    }
    // 失敗する script が本当に失敗として比較されていること（両 engine で非 0）。
    let script = dir.path.join("ccp.tsg");
    std::fs::write(&script, "let xs = [1]\npop(xs)\npop(xs)\n").expect("write");
    assert_ne!(
        run_file_subprocess(&script, false, None).status.code(),
        Some(0)
    );
}

// =============================================================================
// fuel-bulk-charge-a: map / filter / each と要素を作る・複製する操作の per-element fuel（版 3）
// =============================================================================

/// `with` と `without`（`with` から対象の 1 文を除いたもの）の「成功する最小の上限 N」の差を返す。
/// どちらも tree/VM の N が一致し（N−1 の terminal も一致）、差が両 engine で同じであることを確かめる。
fn fbca_marginal(label: &str, with: &str, without: &str) -> u64 {
    let a = assert_fuel_parity(&format!("{label} [with]"), with);
    let b = assert_fuel_parity(&format!("{label} [without]"), without);
    // 版 5（fuel-bulk-charge-c）から Link フェーズで払う source の `ceil(bytes / 64)` は、script の長さで
    // 64 byte の境界をまたぐかが変わるので差から除く（対象の文の AST node の分は n によらず同じで、
    // n を変えた差では打ち消し合う。絶対値で比べるときはその分を含める）。
    let ceil = |source: &str| (source.len() as u64).div_ceil(64);
    a - b - (ceil(with) - ceil(without))
}

/// tree の poll 経路（埋め込みの `Engine::run`。`run_slice` の driver で、callback は式 frame の
/// `step_callback_call` を通る）で、`total_fuel = fuel` の実行が完了するか。
fn tree_poll_ok(source: &str, fuel: u64) -> bool {
    use tsumugi::embedding::CompileOptions;
    use tsumugi::{
        EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, ExecutionId,
        FakeClock, LinkRequest, MonotonicClock, Source, SourceId,
    };
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    budget.total_fuel = fuel;
    let execution_id = || ExecutionId::new(7u128.try_into().expect("nonzero"));
    let engine = EmbeddingEngine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("build");
    let script = engine
        .compile(
            Source::new(SourceId::new("m").expect("source id"), source),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let linked = match engine.link(
        &script,
        LinkRequest::new(execution_id(), CapabilitySet::empty(), budget),
    ) {
        Ok(linked) => linked,
        Err(_) => return false,
    };
    let mut context = EmbeddingContext::new(&engine);
    let request = EmbeddingRequest::new(budget, clock)
        .expect("同じ clock")
        .with_execution_id(execution_id())
        .with_capabilities(print_capabilities());
    matches!(
        engine.run(&linked, &mut context, request),
        EmbeddingOutcome::Completed { .. }
    )
}

/// FBCa-AT-01: `map` / `filter` / `each` の要素数が 1 増えたときの N の差が 1（走査）+ callback 1 回分で、
/// 両 engine で一致する。tree は同期経路（`Evaluator::run`。`assert_fuel_parity` で VM と突合）と
/// poll 経路（`tree_poll_ok`。callback は式 frame を通る）の両方で同じ N になる。
#[test]
fn fbca_at_01_map_filter_each_per_element() {
    // callback 1 回分 = invocation 5 + 本体（1 式の本体 = statement 1 + expression 1）。
    // 要素の走査 1（版 3 で足した課金）を足した 8 が要素 1 つぶんの増分。
    let per_element = 1 + 5 + 2;
    // (builtin, callback) の組。文・let の右辺・式の中に入れ子・関数の中の 4 つの形を作る。
    let cases: &[(&str, &str)] = &[
        ("map", "fn(x) x end"),
        ("filter", "fn(x) true end"),
        ("each", "fn(x) x end"),
    ];
    for (name, cb) in cases {
        let forms: &[(&str, String, String)] = &[
            (
                "let 右辺",
                format!("let r = {name}(xs, {cb})\n"),
                String::new(),
            ),
            ("文", format!("{name}(xs, {cb})\n"), String::new()),
            (
                "式の中",
                format!("let r = len([{name}(xs, {cb}), 1])\n"),
                String::new(),
            ),
            (
                "関数の中",
                format!("fn f(ys)\n  return {name}(ys, {cb})\nend\nlet r = f(xs)\n"),
                "fn f(ys)\n  return 0\nend\nlet r = 0\n".to_string(),
            ),
        ];
        for (form, stmt, base) in forms {
            // 同期経路・VM の N（`assert_fuel_parity` で一致済み）と、tree の poll 経路（式 frame）の
            // N が with・without のそれぞれで等しいことを確かめ、要素数による N の差を返す。
            let margin = |m: usize| {
                let pre = format!("let xs = range(0, {m})\n");
                let mut ns = [0u64; 2];
                for (i, (kind, src)) in [
                    ("with", format!("{pre}{stmt}")),
                    ("without", format!("{pre}{base}")),
                ]
                .iter()
                .enumerate()
                {
                    let label = format!("{name} {form} m={m} [{kind}]");
                    let sync_n = assert_fuel_parity(&label, src);
                    let poll_n = min_fuel(&format!("{label} [poll]"), |n| tree_poll_ok(src, n));
                    assert_eq!(
                        poll_n, sync_n,
                        "[{label}] tree の poll 経路（式 frame）の N が同期経路・VM と一致しません"
                    );
                    ns[i] = sync_n;
                }
                ns[0] - ns[1]
            };
            let (m3, m4, m10) = (margin(3), margin(4), margin(10));
            assert_eq!(
                m4 - m3,
                per_element,
                "[{name} {form}] 要素 1 つぶんの N の差が 1 + callback 1 回分ではありません"
            );
            assert_eq!(
                m10 - m3,
                7 * per_element,
                "[{name} {form}] 線形ではありません"
            );
        }
    }
}

/// FBCa-AT-02: `range` / `keys` / `values` / List の `slice` / List の `reverse` / `split` で、結果の
/// 要素数が k 増えたときの N の差が k で、両 engine で一致する。
#[test]
fn fbca_at_02_element_producing_builtins() {
    // range: 結果の要素数だけが違う。
    for (n, k) in [(5usize, 1usize), (5, 7), (100, 50)] {
        let a = fbca_marginal("range", &format!("let r = range(0, {n})\n"), "let r = 0\n");
        let b = fbca_marginal(
            "range",
            &format!("let r = range(0, {})\n", n + k),
            "let r = 0\n",
        );
        assert_eq!(b - a, k as u64, "range n={n} k={k}");
    }
    // keys / values / reverse: 入力は同じ大きさで、結果の呼び出しの有無だけを変える。
    let dict = |n: usize| {
        let entries = (0..n)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("let d = {{{entries}}}\n")
    };
    // 版 4（fuel-bulk-charge-b）から、`keys` の結果の各 key（新しい String body、64 byte 未満）は copy の
    // `ceil(bytes / 64)` = 1 も払うので、要素 1 つあたり 2 になる。`values` の値は Int なので 1 のまま。
    for (name, per) in [("keys", 2u64), ("values", 1)] {
        let at = |n: usize| {
            fbca_marginal(
                name,
                &format!("{}let r = {name}(d)\n", dict(n)),
                &format!("{}let r = 0\n", dict(n)),
            )
        };
        assert_eq!(at(9) - at(2), 7 * per, "{name}");
    }
    let at_reverse = |n: usize| {
        fbca_marginal(
            "reverse",
            &format!("let xs = range(0, {n})\nlet r = reverse(xs)\n"),
            &format!("let xs = range(0, {n})\nlet r = 0\n"),
        )
    };
    assert_eq!(at_reverse(12) - at_reverse(5), 7, "reverse");
    // slice: 入力は同じ大きさ（20）で、切り出す長さだけを変える。
    let at_slice = |len: usize| {
        fbca_marginal(
            "slice",
            &format!("let xs = range(0, 20)\nlet r = slice(xs, 2, {})\n", 2 + len),
            "let xs = range(0, 20)\nlet r = 0\n",
        )
    };
    assert_eq!(at_slice(10) - at_slice(3), 7, "slice");
    // split: 区切りで分かれる要素数だけが違う。
    let at_split = |parts: usize| {
        let s = vec!["a"; parts].join(",");
        fbca_marginal(
            "split",
            &format!("let s = \"{s}\"\nlet r = split(s, \",\")\n"),
            &format!("let s = \"{s}\"\nlet r = 0\n"),
        )
    };
    // 版 4（fuel-bulk-charge-b）から、各要素（新しい String body、64 byte 未満）の copy の `ceil(bytes / 64)` = 1
    // も払うので要素 1 つあたり 2。入力の走査（64 byte 未満）は両方 1 で差に出ない。
    assert_eq!(at_split(11) - at_split(4), 14, "split");
}

/// FBCa-AT-03: 共有中の List / Dict への `push`・`pop`・index 代入と、Dict・Str の `for` で、複製・生成する
/// 要素数が k 増えたときの N の差が k。一意所有（tracked）では 0。tree と VM で複製の有無が揃っている。
#[test]
fn fbca_at_03_cow_copy_and_for_iteration() {
    let dict = |n: usize| {
        let entries = (0..n)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{{{entries}}}")
    };
    // 共有中の List: 書き換えるたびではなく最初の 1 回で複製する。複製する要素数ぶんだけ増える。
    for (op, stmt) in [
        ("push", "push(xs, 1)"),
        ("pop", "pop(xs)"),
        ("list_set", "xs[0] = 7"),
    ] {
        let shared = |n: usize| {
            fbca_marginal(
                &format!("共有 {op}"),
                &format!("let xs = range(0, {n})\nlet ys = xs\n{stmt}\n"),
                &format!("let xs = range(0, {n})\nlet ys = xs\n"),
            )
        };
        assert_eq!(shared(30) - shared(5), 25, "共有中の List の {op}");
        let unique = |n: usize| {
            fbca_marginal(
                &format!("一意 {op}"),
                &format!("let xs = range(0, {n})\n{stmt}\n"),
                &format!("let xs = range(0, {n})\n"),
            )
        };
        assert_eq!(
            unique(30),
            unique(5),
            "一意所有の List の {op} は複製しない"
        );
    }
    // 共有中の Dict の index 代入。
    let shared_dict = |n: usize| {
        fbca_marginal(
            "共有 dict_set",
            &format!("let d = {}\nlet e = d\nd[\"k0\"] = 7\n", dict(n)),
            &format!("let d = {}\nlet e = d\n", dict(n)),
        )
    };
    // 複製する entry 数 25 と、各 key（`k0`〜`k29`、64 byte 以下）の body の copy の `ceil(bytes / 64)` の和 25
    // （版 6 から。FBCb2-AT-01）で 50。
    assert_eq!(shared_dict(30) - shared_dict(5), 50, "共有中の Dict の代入");
    let unique_dict = |n: usize| {
        fbca_marginal(
            "一意 dict_set",
            &format!("let d = {}\nd[\"k0\"] = 7\n", dict(n)),
            &format!("let d = {}\n", dict(n)),
        )
    };
    assert_eq!(
        unique_dict(30),
        unique_dict(5),
        "一意所有の Dict の代入は複製しない"
    );
    // 一意所有のはずの値の最初の書き換え（range の結果・List / Dict リテラル・binding の種類違い・
    // REPL でない単発）で、tree と VM が同じ N になる（複製の有無が揃っている）。
    for place in ["global", "inner", "outer"] {
        for op in ["push", "pop", "list_set", "dict_set"] {
            let d = |n: usize| {
                fbca_marginal(
                    &format!("{place} {op}"),
                    &ccu_source(place, op, 1, n),
                    &ccu_source(place, op, 0, n),
                )
            };
            assert_eq!(d(40), d(8), "一意所有の {place} {op} は n に依らない");
        }
    }
    for place in ["global", "local", "upvalue", "upvalue_captured_local"] {
        let d = |n: usize| {
            fbca_marginal(
                &format!("pop {place}"),
                &ccp_pop_source(place, n, 1),
                &ccp_pop_source(place, n, 0),
            )
        };
        assert_eq!(d(40), d(8), "一意所有の pop {place} は n に依らない");
    }
    // List リテラル・Dict リテラルへの最初の書き換え。
    for lit in ["[1, 2, 3, 4, 5, 6, 7, 8]", "[[1], [2]]"] {
        let with = format!("let xs = {lit}\npush(xs, 1)\nprint(len(xs))\n");
        assert_fuel_parity("リテラルへの push", &with);
    }
    // for の反復列: Dict・Str は要素数ぶんの反復列を作る。List は共有するので 0。
    let for_dict = |n: usize| {
        fbca_marginal(
            "for dict",
            &format!("let d = {}\nfor k in d\n  break\nend\n", dict(n)),
            &format!("let d = {}\n", dict(n)),
        )
    };
    // 反復列の各要素（Str の key・1 文字）は新しい String body なので、版 4（fuel-bulk-charge-b）から
    // 要素 1 に copy の `ceil(bytes / 64)` = 1 を足して 2 ずつ払う。
    assert_eq!(for_dict(30) - for_dict(5), 50, "for の Dict の反復列");
    let for_str = |n: usize| {
        let s = "a".repeat(n);
        fbca_marginal(
            "for str",
            &format!("let s = \"{s}\"\nfor c in s\n  break\nend\n"),
            &format!("let s = \"{s}\"\n"),
        )
    };
    assert_eq!(for_str(30) - for_str(5), 50, "for の Str の反復列");
    let for_list = |n: usize| {
        fbca_marginal(
            "for list",
            &format!("let xs = range(0, {n})\nfor x in xs\n  break\nend\n"),
            &format!("let xs = range(0, {n})\n"),
        )
    };
    assert_eq!(
        for_list(30),
        for_list(5),
        "for の List の反復列は共有する（0）"
    );
}

/// FBCa-AT-04: 上の script の N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、terminal が
/// 一致する（`assert_fuel_parity` が検査する）。CLI の stdout・stderr・exit code も一致する。
/// `max_collection_elements` と fuel の両方を超える `range` は collection の上限の error になる。
#[test]
fn fbca_at_04_boundary_and_cli_parity() {
    let sources: Vec<(&str, String)> = vec![
        (
            "map",
            "let xs = range(0, 6)\nlet r = map(xs, fn(x) x * 2 end)\nprint(len(r))\n".into(),
        ),
        (
            "filter",
            "let xs = range(0, 6)\nlet r = filter(xs, fn(x) x > 2 end)\nprint(len(r))\n".into(),
        ),
        (
            "each",
            "let xs = range(0, 6)\neach(xs, fn(x) print(x) end)\n".into(),
        ),
        (
            "range・keys・values",
            "let d = {\"a\": 1, \"b\": 2}\nprint(len(keys(d)))\nprint(len(values(d)))\nprint(len(range(0, 9)))\n"
                .into(),
        ),
        (
            "slice・reverse・split",
            "let xs = range(0, 9)\nprint(len(slice(xs, 1, 5)))\nprint(len(reverse(xs)))\nprint(len(split(\"a,b,c\", \",\")))\n"
                .into(),
        ),
        (
            "共有中の push と for",
            "let xs = range(0, 9)\nlet ys = xs\npush(xs, 1)\nprint(len(ys))\nlet d = {\"a\": 1}\nfor k in d\n  print(k)\nend\nfor c in \"xyz\"\n  print(c)\nend\n"
                .into(),
        ),
    ];
    for (label, source) in &sources {
        assert_fuel_parity(&format!("FBCa-AT-04 {label}"), source);
    }
    let dir = ImportTestDir::new("FBCa CLI parity");
    for (label, source) in &sources {
        let script = dir.path.join("fbca.tsg");
        std::fs::write(&script, source).expect("script の書き込みに失敗");
        let tree = run_file_subprocess(&script, false, None);
        let vm = run_file_subprocess(&script, true, None);
        assert_eq!(tree.status.code(), vm.status.code(), "[{label}] exit code");
        assert_eq!(
            output_text(&tree),
            output_text(&vm),
            "[{label}] stdout/stderr"
        );
    }
    // collection の上限と fuel の両方を超える range は、collection の上限の error になる（検査の順）。
    let source = "let r = range(0, 5000000)\n";
    let tree = run_tree_single(source, Limits::Fuel(100)).1.err();
    let vm = run_vm_single(source, Limits::Fuel(100)).1.err();
    let tree = tree.expect("tree は失敗するはず");
    assert_eq!(
        Some(tree.clone()),
        vm,
        "上限超過の terminal が tree/VM で一致"
    );
    assert!(
        tree.kind() == Some(tsumugi::error::ErrorKind::CollectionLimit),
        "fuel でなく collection の上限の error: {tree:?}"
    );
}

/// FBCa-AT-03（REPL）: REPL の入力の中の最初の書き換えの形（前の入力で作った値と、その入力で作った値への `push` など）で、
/// 2 入力目の「成功する最小の上限 N」が tree と VM で一致する（複製の有無が揃っている）。
#[test]
fn fbca_at_03_repl_first_write_in_input_parity() {
    fn tree_ok(first: &str, second: &str, fuel: u64) -> bool {
        let mut evaluator = Evaluator::new();
        evaluator.set_capabilities(print_capabilities());
        let parse = |s: &str| {
            Parser::new(Lexer::new(s).tokenize())
                .parse()
                .expect("parse")
        };
        evaluator
            .run_repl_submission(&parse(first), first.len() as u64)
            .expect("入力 1");
        evaluator.rearm_budget_for_repl(
            BudgetConfig::for_legacy(fuel, 1_000_000),
            Arc::new(tsumugi::SystemMonotonicClock::new()),
            tsumugi::CancellationToken::new(),
        );
        evaluator
            .run_repl_submission(&parse(second), second.len() as u64)
            .is_ok()
    }
    fn vm_ok(first: &str, second: &str, fuel: u64) -> bool {
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl();
        vm.set_capabilities(print_capabilities());
        let mut submit = |src: &str, config: BudgetConfig| -> bool {
            let program = Parser::new(Lexer::new(src).tokenize())
                .parse()
                .expect("parse");
            vm.begin_repl_submission(config);
            if vm
                .charge_link_graph(src.len() as u64, &program, &[])
                .is_err()
            {
                return false;
            }
            let chunk = compiler.compile_repl_line(&program).expect("compile");
            vm.run_repl_chunk(chunk).is_ok()
        };
        assert!(submit(
            first,
            BudgetConfig::for_legacy(1_000_000, 1_000_000)
        ));
        submit(second, BudgetConfig::for_legacy(fuel, 1_000_000))
    }
    let dict: String = (0..40)
        .map(|i| format!("\"k{i}\": {i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let cases: Vec<(String, &str, &str)> = vec![
        ("push".into(), "let xs = range(0, 40)\n", "push(xs, 1)\n"),
        ("pop".into(), "let xs = range(0, 40)\n", "pop(xs)\n"),
        (
            "index 代入".into(),
            "let xs = range(0, 40)\n",
            "xs[0] = 7\n",
        ),
        (
            "closure 経由".into(),
            "let xs = range(0, 40)\n",
            "fn f()\n  push(xs, 1)\n  return len(xs)\nend\nf()\n",
        ),
        (
            "共有中".into(),
            "let xs = range(0, 40)\nlet ys = xs\n",
            "push(xs, 1)\n",
        ),
        ("dict".into(), "let d = {DICT}\n", "d[\"k0\"] = 7\n"),
        // その入力で作った値への最初の書き換え（両 engine とも複製しない。issue #517）。
        (
            "同じ入力の push".into(),
            "let z = 1\n",
            "let xs = range(0, 400)\npush(xs, 1)\n",
        ),
        (
            "同じ入力の pop".into(),
            "let z = 1\n",
            "let xs = range(0, 400)\npop(xs)\n",
        ),
        (
            "同じ入力の index 代入".into(),
            "let z = 1\n",
            "let xs = range(0, 400)\nxs[0] = 7\n",
        ),
        (
            "同じ入力の closure 経由".into(),
            "let z = 1\n",
            "let xs = range(0, 400)\nfn f()\n  push(xs, 1)\n  return len(xs)\nend\nf()\n",
        ),
        (
            "同じ入力の dict".into(),
            "let z = 1\n",
            "let d = {DICT}\nd[\"k0\"] = 7\n",
        ),
    ];
    for (label, first, second) in &cases {
        let first = first.replace("DICT", &dict);
        let second = &second.replace("DICT", &dict);
        let tree = min_fuel(&format!("{label} [tree]"), |n| tree_ok(&first, second, n));
        let vm = min_fuel(&format!("{label} [vm]"), |n| vm_ok(&first, second, n));
        assert_eq!(tree, vm, "[REPL {label}] 2 入力目の N が tree/VM で不一致");
    }
}

// =============================================================================
// fuel-bulk-charge-b: UTF-8 payload の copy・scan と I/O・host payload の fuel（版 4）
// =============================================================================

/// `c` を `n` 個並べた文字列（Tsumugi の文字列 literal の中身）。
fn fbcb_rep(c: &str, n: usize) -> String {
    c.repeat(n)
}

/// `a` と `b` の「成功する最小の上限 N」（両 engine で一致、N − 1 の terminal も一致）の差 `N(b) − N(a)`。
fn fbcb_diff(label: &str, a: &str, b: &str) -> i64 {
    let na = assert_fuel_parity(&format!("{label} [a]"), a) as i64;
    let nb = assert_fuel_parity(&format!("{label} [b]"), b) as i64;
    // 版 5（fuel-bulk-charge-c）から Link フェーズで払う source の `ceil(bytes / 64)` の差は、文字列 literal の
    // 長さを変えると入るので除く（この関数が見るのは新しい String body の copy・走査の差）。
    let ceil = |source: &str| (source.len() as i64 + 63) / 64;
    nb - na - (ceil(b) - ceil(a))
}

/// FBCb-AT-01: 新しい String body を作る操作で、結果の byte 長だけが違う 2 本の N の差が、結果の
/// `ceil(bytes / 64)` の差 k で、両 engine で一致する。0 byte は 0、64 / 65 byte の境界で 1 / 2。
#[test]
fn fbcb_at_01_new_string_body_copy() {
    let s64 = fbcb_rep("a", 64);
    let pre = format!("let s = \"{s64}\"\nlet e = \"\"\n");
    // Str の slice: 同じ s（100 byte）から m byte を切り出す。走査は同じで、結果だけが違う。
    let s100 = fbcb_rep("a", 100);
    let slice = |m: usize| format!("let s = \"{s100}\"\nlet r = slice(s, 0, {m})\n");
    assert_eq!(fbcb_diff("slice 0→1", &slice(0), &slice(1)), 1);
    assert_eq!(fbcb_diff("slice 0→64", &slice(0), &slice(64)), 1);
    assert_eq!(fbcb_diff("slice 64→65", &slice(64), &slice(65)), 1);
    assert_eq!(fbcb_diff("slice 65→100", &slice(65), &slice(100)), 0);
    // replace: 同じ長さの入力（64 byte）で、一致の有無だけを変える（結果 64 byte と 128 byte）。
    let b64 = fbcb_rep("b", 64);
    let replace = |x: &str| format!("let s = \"{x}\"\nlet r = replace(s, \"a\", \"aa\")\n");
    assert_eq!(fbcb_diff("replace", &replace(&b64), &replace(&s64)), 1);
    // join / 連結 `+` / f-string / to_str: 引数の識別子だけを変える（結果 64 byte と 128 byte）。
    for (label, a, b) in [
        (
            "join",
            "let xs = [s, e]\nlet r = join(xs, \"\")\n",
            "let xs = [s, s]\nlet r = join(xs, \"\")\n",
        ),
        ("連結 +", "let r = s + e\n", "let r = s + s\n"),
        ("f-string", "let r = f\"{s}{e}\"\n", "let r = f\"{s}{s}\"\n"),
        // `["a…a"]`（68 byte）と `[""]`（4 byte）。
        ("to_str", "let r = to_str([e])\n", "let r = to_str([s])\n"),
    ] {
        assert_eq!(
            fbcb_diff(label, &format!("{pre}{a}"), &format!("{pre}{b}")),
            1,
            "{label}"
        );
    }
    // split の各要素: 入力の byte 長（131）と要素数（2）は同じで、要素の byte 長の ceil の和だけが違う
    // （130 + 0 → 3、65 + 65 → 4）。
    let split = |x: &str| format!("let s = \"{x}\"\nlet r = split(s, \",\")\n");
    let one = format!("{},", fbcb_rep("a", 130));
    let two = format!("{0},{0}", fbcb_rep("a", 65));
    assert_eq!(fbcb_diff("split", &split(&one), &split(&two)), 1);
    // for の Str の反復列: 1 文字ごとに要素 1（fuel-bulk-charge-a）と copy 1。
    let for_str = |n: usize| format!("let s = \"{}\"\nfor c in s\nend\n", fbcb_rep("a", n));
    let per_char = fbcb_diff("for str", &for_str(10), &for_str(20));
    // 1 反復の loop の課金（2）と要素 1・copy 1。
    assert_eq!(per_char, 10 * (2 + 1 + 1), "for の Str の反復列");
    // 文字列 literal の評価: loop の中の 64 byte と 65 byte の literal（3 回評価する）。
    let lit = |n: usize| {
        format!(
            "let i = 0\nwhile i < 3\n  let t = \"{}\"\n  i = i + 1\nend\n",
            fbcb_rep("a", n)
        )
    };
    assert_eq!(fbcb_diff("literal 0→64", &lit(0), &lit(64)), 3);
    assert_eq!(fbcb_diff("literal 64→65", &lit(64), &lit(65)), 3);
    // List の collection literal の中の Str。
    let list = |n: usize| format!("let xs = [\"{}\"]\n", fbcb_rep("a", n));
    assert_eq!(fbcb_diff("list literal", &list(64), &list(65)), 1);
    // f-string の literal 部分は最終 body の分だけ（literal 部分の 65 byte と 64 byte は最終 body で 1 回）。
    let flit = |n: usize| format!("let x = 1\nlet r = f\"{}{{x}}\"\n", fbcb_rep("a", n));
    assert_eq!(fbcb_diff("f-string literal", &flit(62), &flit(63)), 0);
    assert_eq!(fbcb_diff("f-string literal 境界", &flit(63), &flit(64)), 1);
}

/// FBCb-AT-02: Str の引数を走査する builtin と Str の index 式で、走査する Str 引数の byte 長だけが違う
/// 2 本の N の差が走査の `ceil(bytes / 64)` の差で、両 engine で一致する。
#[test]
fn fbcb_at_02_str_scan() {
    // `let s = <n byte>` を前置きにした `stmt` と `let r = 0` の N の差（呼び出しの課金 + 走査 + 結果の copy）。
    let marginal = |label: &str, c: &str, n: usize, stmt: &str| -> i64 {
        let pre = format!("let s = \"{}\"\nlet xs = [s]\n", fbcb_rep(c, n));
        fbcb_diff(label, &format!("{pre}let r = 0\n"), &format!("{pre}{stmt}"))
    };
    // 走査だけで結果の body を作らない（または結果が 0 byte・Str でない）もの: 64 → 65 → 128 → 192 byte で
    // 増分は 1 → 2 → 2 → 3（走査する byte が s の 1 倍）。
    let scan_1x: &[(&str, &str, &str)] = &[
        ("len", "a", "let r = len(s)\n"),
        ("len 式の引数", "a", "let r = len(xs[0])\n"),
        ("contains", "a", "let r = contains(s, \"z\")\n"),
        ("starts_with", "a", "let r = starts_with(s, s)\n"),
        ("ends_with", "a", "let r = ends_with(s, s)\n"),
        ("to_int", "0", "let r = to_int(s)\n"),
        ("to_float", "0", "let r = to_float(s)\n"),
        ("slice 0 byte", "a", "let r = slice(s, 0, 0)\n"),
        ("trim 空白だけ", " ", "let r = trim(s)\n"),
        ("join 区切り", "a", "let r = join([], s)\n"),
        ("index s[0]", "a", "let r = s[0]\n"),
    ];
    for (label, c, stmt) in scan_1x {
        let at = |n: usize| marginal(label, c, n, stmt);
        let base = at(64);
        assert_eq!(at(65) - base, 1, "[{label}] 64 → 65");
        assert_eq!(at(128) - base, 1, "[{label}] 64 → 128");
        assert_eq!(at(192) - base, 2, "[{label}] 64 → 192");
    }
    // 走査する byte が s の 2 倍（第 1・第 2 引数の合計）: 128・130・256 byte で 2・3・4。
    for (label, stmt) in [
        ("replace", "let r = replace(s, s, \"\")\n"),
        ("split", "let r = split(s, s)\n"),
    ] {
        let at = |n: usize| marginal(label, "a", n, stmt);
        let base = at(64);
        assert_eq!(at(65) - base, 1, "[{label}] 64 → 65");
        assert_eq!(at(128) - base, 2, "[{label}] 64 → 128");
    }
    // 範囲外の index も同じ分を払ってから `str_index_out_of_range` になる（try で捕捉して完了させる）。
    let oob = |n: usize| {
        let pre = format!("let s = \"{}\"\n", fbcb_rep("a", n));
        fbcb_diff(
            "index 範囲外",
            &format!("{pre}try\n  let r = 0\ncatch e\nend\n"),
            &format!("{pre}try\n  let r = s[{n}]\ncatch e\nend\n"),
        )
    };
    let base = oob(64);
    assert_eq!(oob(65) - base, 1, "index 範囲外 64 → 65");
    assert_eq!(oob(128) - base, 1, "index 範囲外 64 → 128");
    assert_eq!(oob(192) - base, 2, "index 範囲外 64 → 192");
    // 新しい String body を作る builtin は走査と copy を別に払う（入力 = 結果の byte 長の `ceil` が k 違えば 2k）。
    for (label, c, stmt) in [
        ("upper", "a", "let r = upper(s)\n"),
        ("lower", "A", "let r = lower(s)\n"),
        ("trim", "a", "let r = trim(s)\n"),
        ("reverse", "a", "let r = reverse(s)\n"),
        ("path_join", "a", "let r = path_join(s)\n"),
        ("format_time", "a", "let r = format_time(0, s)\n"),
    ] {
        let at = |n: usize| marginal(label, c, n, stmt);
        let base = at(64);
        assert_eq!(at(65) - base, 2, "[{label}] 64 → 65");
        assert_eq!(at(192) - base, 4, "[{label}] 64 → 192");
    }
}

/// CLI で `source` を実行する（`args` は capability の引数、`stdin_file` は標準入力にするファイル）。
/// `(成功, stdout, stderr, exit code)`。
///
/// 標準入力は pipe でなくファイルから渡す。子プロセスは `input` の前（fuel の上限など）や `input` を呼ばずに
/// 終わることがあり、pipe への書き込みはその時機によって `BrokenPipe` になりうる（runner の速さで結果が
/// 変わる）。ファイルなら子プロセスが読む量にかかわらず、渡す内容と結果が実行ごとに同じになる。
fn fbcb_run_cli(
    script: &std::path::Path,
    use_vm: bool,
    args: &[&str],
    script_args: &[&str],
    stdin_file: &std::path::Path,
    envs: &[(&str, &str)],
    fuel: u64,
) -> (bool, String, String, Option<i32>) {
    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    let stdin = std::fs::File::open(stdin_file).expect("標準入力のファイルを開けない");
    command
        .args(args)
        .arg(script)
        .args(script_args)
        .envs(envs.iter().copied())
        .env("TSUMUGI_MAX_STEPS", fuel.to_string())
        .stdin(std::process::Stdio::from(stdin))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let output = command.output().expect("tsumugi プロセスの起動に失敗");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr_without_vm_warning(&output.stderr),
        output.status.code(),
    )
}

/// CLI の「成功する最小の上限 N」を両 engine で求め、一致を確かめて返す。N では両 engine とも成功、
/// N − 1 では両 engine とも fuel の上限で失敗し、stdout・stderr・exit code が一致する（FBCb-AT-04）。
/// `setup` は実行のたびに呼び、filesystem の状態を揃える。
fn fbcb_min_fuel_cli(
    label: &str,
    source: &str,
    args: &[&str],
    stdin: &str,
    setup: &dyn Fn(),
) -> u64 {
    fbcb_min_fuel_cli_args(label, source, args, &[], &[], stdin, setup)
}

/// [`fbcb_min_fuel_cli`] に script の引数（`args()` が返す値）を渡せる版（fuel-bulk-charge-b2）。
fn fbcb_min_fuel_cli_args(
    label: &str,
    source: &str,
    args: &[&str],
    script_args: &[&str],
    envs: &[(&str, &str)],
    stdin: &str,
    setup: &dyn Fn(),
) -> u64 {
    let dir = ImportTestDir::new("FBCb CLI");
    let script = dir.path.join("fbcb.tsg");
    std::fs::write(&script, source).expect("script の書き込みに失敗");
    let stdin_file = dir.path.join("fbcb.stdin");
    std::fs::write(&stdin_file, stdin).expect("標準入力のファイルの書き込みに失敗");
    let run = |use_vm: bool, fuel: u64| {
        setup();
        fbcb_run_cli(&script, use_vm, args, script_args, &stdin_file, envs, fuel)
    };
    let search = |use_vm: bool| {
        let (mut lo, mut hi) = (0u64, 4096u64);
        assert!(run(use_vm, hi).0, "[{label}] 4096 で成功しない");
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if run(use_vm, mid).0 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    };
    let tree = search(false);
    assert_eq!(tree, search(true), "[{label}] N が tree/VM で違う");
    let at_n = (run(false, tree), run(true, tree));
    assert!(at_n.0.0, "[{label}] N で失敗した");
    assert_eq!(at_n.0, at_n.1, "[{label}] N の出力が tree/VM で違う");
    let below = (run(false, tree - 1), run(true, tree - 1));
    assert!(!below.0.0, "[{label}] N − 1 で成功した");
    assert!(
        below.0.2.contains("ステップ上限に達しました"),
        "[{label}] N − 1 が fuel の上限で止まっていない: {}",
        below.0.2
    );
    assert_eq!(
        below.0, below.1,
        "[{label}] N − 1 の stdout・stderr・exit code が tree/VM で違う"
    );
    tree
}

/// FBCb-AT-03: `print`・`input`・`write_file`（Str と非 Str の第 2 引数）・`read_file` で、payload の byte 長
/// だけが違う 2 本の N の差が payload の `ceil(bytes / 64)` の差で、両 engine で一致する。capability を拒否した
/// `write_file` も request の分を払い、response の分は 0。
#[test]
fn fbcb_at_03_io_and_host_payload() {
    let s64 = fbcb_rep("a", 64);
    let s65 = fbcb_rep("a", 65);
    // write_file の request の fuel は内容と path（`@data/w.txt` の 11 byte）の合計の `ceil` なので、内容 53 byte
    // と 54 byte（合計 64 byte と 65 byte）で境界をまたぐ。
    let pre = format!(
        "let s = \"{s64}\"\nlet t = \"{s65}\"\nlet e = \"\"\nlet w = \"{}\"\nlet x = \"{}\"\n",
        fbcb_rep("a", 53),
        fbcb_rep("a", 54)
    );
    let none: &dyn Fn() = &|| {};
    let n = |label: &str, body: &str, args: &[&str], stdin: &str, setup: &dyn Fn()| {
        fbcb_min_fuel_cli(label, &format!("{pre}{body}"), args, stdin, setup) as i64
    };
    // print: 出力の payload（改行を含む）64 byte と 65 byte。
    let u = format!("let u = \"{}\"\n", fbcb_rep("a", 63));
    assert_eq!(
        n("print s", &format!("{u}print(s)\n"), &[], "", none)
            - n("print u", &format!("{u}print(u)\n"), &[], "", none),
        1,
        "print"
    );
    // input: 受け取った payload（改行を除く）64 byte と 65 byte。
    let input_args = ["--allow-script-stdin"];
    assert_eq!(
        n(
            "input 65",
            "let x = input()\n",
            &input_args,
            &format!("{s65}\n"),
            none
        ) - n(
            "input 64",
            "let x = input()\n",
            &input_args,
            &format!("{s64}\n"),
            none
        ),
        // 受け取った payload 1 と結果の String body の copy 1（版 6 から。FBCb2-AT-03）。
        2,
        "input"
    );
    // filesystem: write_file（Str・非 Str）と read_file。
    let dir = ImportTestDir::new("FBCb fs");
    let root = format!("data={}", dir.path.display());
    let granted = [
        "--fs-root",
        root.as_str(),
        "--fs-op",
        "data=read,write,create",
    ];
    let file = dir.path.join("w.txt");
    let reset = || {
        let _ = std::fs::remove_file(&file);
    };
    let write = |x: &str| format!("write_file(\"@data/w.txt\", {x})\n");
    assert_eq!(
        n("write x", &write("x"), &granted, "", &reset)
            - n("write w", &write("w"), &granted, "", &reset),
        1,
        "write_file Str"
    );
    // 非 Str の第 2 引数は描画結果（`["a…a"]` 68 byte と `[""]` 4 byte）が payload（path と合わせて 79 byte と 15 byte）。
    assert_eq!(
        n("write [s]", &write("[s]"), &granted, "", &reset)
            - n("write [e]", &write("[e]"), &granted, "", &reset),
        1,
        "write_file 非 Str"
    );
    // read_file: 読む内容 64 byte と 65 byte（response 1 と結果の body の copy 1 で 2）。
    let read = "let c = read_file(\"@data/r.txt\")\n";
    let r64 = || std::fs::write(dir.path.join("r.txt"), &s64).expect("r.txt");
    let r65 = || std::fs::write(dir.path.join("r.txt"), &s65).expect("r.txt");
    assert_eq!(
        n("read 65", read, &granted, "", &r65) - n("read 64", read, &granted, "", &r64),
        2,
        "read_file"
    );
    // 拒否した write_file（grant なし）も request の分を払う。response は 0。
    let denied = |x: &str| format!("try\n  write_file(\"@data/w.txt\", {x})\ncatch err\nend\n");
    assert_eq!(
        n("denied x", &denied("x"), &[], "", none) - n("denied w", &denied("w"), &[], "", none),
        1,
        "拒否した write_file"
    );
}

/// in-process で `source` を `fuel`・`max_single_string_bytes = max_single` の上限で両 engine に流し、
/// 両方の terminal を返す。
fn fbcb_run_limits(
    source: &str,
    fuel: u64,
    max_single: u64,
) -> (Result<(), TsumugiError>, Result<(), TsumugiError>) {
    let config = || {
        let mut c = BudgetConfig::for_legacy(fuel, 1_000_000);
        c.max_single_string_bytes = max_single;
        c
    };
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("parse");
    let mut ev = Evaluator::with_budget(config());
    ev.set_capabilities(print_capabilities());
    let tree = ev.run(&program, source.len() as u64);
    let chunk = Compiler::new().compile(&program).expect("compile");
    let mut vm = Vm::with_budget(chunk, config());
    vm.set_capabilities(print_capabilities());
    let vm_result = vm
        .charge_link_graph(source.len() as u64, &program, &[])
        .and_then(|_tokens| vm.run());
    (tree, vm_result)
}

/// FBCb-AT-04: `max_single_string_bytes` と fuel の両方を超える新しい String body は、`charge_string` で初めて
/// 長さを見る経路（連結 `+`・`upper`・f-string）では §7.2 の順で fuel の error、結果を作る前に長さを検査する
/// 経路（`replace`）では `SingleStringBytes` の error のまま。N / N − 1 の一致は FBCb-AT-01〜03 の
/// `assert_fuel_parity`・`fbcb_min_fuel_cli` が確かめる。
#[test]
fn fbcb_at_04_fuel_and_single_string_priority() {
    use tsumugi::error::ErrorKind;
    let s60 = fbcb_rep("a", 60);
    // 結果は 120 byte（上限 100 を超え、copy の fuel は 2）。
    for (label, stmt, copy_first) in [
        ("連結 +", "let r = s + s\n", true),
        // `ɐ`（2 byte）の大文字 `Ɐ` は 3 byte なので、80 byte の入力が 120 byte の結果になる。
        (
            "upper",
            "let u = \"ɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐɐ\"\nlet r = upper(u)\n",
            true,
        ),
        ("f-string", "let r = f\"{s}{s}\"\n", true),
        ("replace", "let r = replace(s, \"a\", \"aa\")\n", false),
    ] {
        let source = format!("let s = \"{s60}\"\n{stmt}");
        // 長さの上限で止まる最小の fuel f。f − 1 では fuel の上限で止まる。
        let kind_at = |fuel: u64| {
            let (tree, vm) = fbcb_run_limits(&source, fuel, 100);
            assert_eq!(
                tree, vm,
                "[{label}] fuel {fuel} の terminal が tree/VM で違う"
            );
            tree.expect_err(&format!("[{label}] 上限 100 を超えるので失敗する"))
                .kind()
        };
        let mut f = 1;
        while kind_at(f) != Some(ErrorKind::StringLimit) {
            assert!(f < 200, "[{label}] 長さの上限の error にならない");
            f += 1;
        }
        // f は最小なので、f − 1 では長さの error の位置まで届かない（fuel の上限で止まる）。
        let below = kind_at(f - 1);
        assert_ne!(below, Some(ErrorKind::StringLimit), "[{label}]");
        let (tree, _) = fbcb_run_limits(&source, f - 1, 100);
        let tree = tree.unwrap_err();
        assert!(
            tree.to_string().contains("ステップ上限に達しました"),
            "[{label}] {tree}"
        );
        // `charge_string` で初めて長さを見る経路（copy_first）: f で長さの error なので copy の手前までに f − 2 を
        // 払っている（f − 1 でも長さの error なら f が最小でない）。f − 1 では copy の fuel 2 のうち 1 しか残らず、
        // 長さも fuel も超える状態で §7.2 の順の fuel が primary になる（上の assert）。
        // 結果を作る前に長さを検査する経路（`replace`）: f は走査の fuel を払いきるちょうどの上限で、長さの検査の
        // 時点で copy の fuel 2 は残っていないが、`SingleStringBytes` のまま（判断 Q4 = A）。f − 1 では走査の位置の
        // fuel の error（上の assert）。
        assert_eq!(
            kind_at(f),
            Some(ErrorKind::StringLimit),
            "[{label} copy_first={copy_first}]"
        );
    }
}

/// FBCb-AT-05・FBCc-AT-05・FBCb2-AT-05・FBCb3-AT-05・HFC-AT-05: `fuel_accounting_revision` の既定は 8 で、7・6・5・4・3 は execution 作成前に
/// 拒否される。
#[test]
fn fbcb_at_05_revision_current() {
    let clock = tsumugi::FakeClock::new();
    let standard = BudgetConfig::standard(&clock).expect("standard");
    assert_eq!(standard.fuel_accounting_revision, 8);
    for old_revision in [3u32, 4, 5, 6, 7] {
        let mut old = standard;
        old.fuel_accounting_revision = old_revision;
        assert_eq!(
            old.validate(&clock),
            Err(tsumugi::budget::ConfigError::UnsupportedFuelAccountingRevision(old_revision))
        );
    }
}

// =============================================================================
// fuel-bulk-charge-b2: Dict の key の copy・検索、`env` の key、`input`・`args()`・Str の index 式の結果の copy の fuel
// （版 6、execution-control §4.1。FBCb2-AT-01〜05）
// =============================================================================

/// FBCb2-AT-01: Dict の key の copy。key の byte 長だけが違う 2 本の N の差が、index 代入（新しい key・既にある
/// key）と Dict literal では key の byte 長 64・65・`64 × j` で 2・4・2j（検索と copy）、共有した Dict への最初の
/// 書き込み（`detach_dict`）では `d` の key の `ceil(bytes / 64)` の和の差になる。両 engine で一致する。
#[test]
fn fbcb2_at_01_dict_key_copy() {
    // key は変数から渡す（literal の評価の `charge_string` が前置きの両方に同じく入り、差に混ざらない）。
    let marginal = |label: &str, n: usize, pre: &str, stmt: &str| -> i64 {
        let pre = format!("let k = \"{}\"\n{pre}", fbcb_rep("k", n));
        fbcb_diff(label, &format!("{pre}let r = 0\n"), &format!("{pre}{stmt}"))
    };
    for (label, pre, stmt) in [
        ("index 代入（新しい key）", "let d = {}\n", "d[k] = 1\n"),
        (
            "index 代入（既にある key）",
            "let d = {}\nd[k] = 0\n",
            "d[k] = 1\n",
        ),
        ("Dict literal", "", "let r = {k: 1}\n"),
    ] {
        let at = |n: usize| marginal(label, n, pre, stmt);
        let base = at(64);
        assert_eq!(at(65) - base, 2, "[{label}] 64 → 65");
        assert_eq!(at(128) - base, 2, "[{label}] 64 → 128");
        assert_eq!(at(192) - base, 4, "[{label}] 64 → 192");
        assert_eq!(at(256) - base, 6, "[{label}] 64 → 256");
    }
    // 共有した Dict への最初の書き込みの `detach_dict`: key の `ceil(bytes / 64)` の和（64 byte と 65 byte の key を
    // 1 つずつ持つ Dict は 1 + 2 = 3、64 byte の key を 2 つ持つ Dict は 1 + 1 = 2 で、差 1）。entry 数は同じ 2。
    let detach = |keys: [String; 2]| {
        let d = format!("{{\"{}\": 1, \"{}\": 2}}", keys[0], keys[1]);
        let pre = format!("let d = {d}\nlet e = d\n");
        fbcb_diff(
            "detach_dict",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}e[\"x\"] = 1\n"),
        )
    };
    let a = detach([fbcb_rep("a", 64), fbcb_rep("b", 65)]);
    let b = detach([fbcb_rep("a", 64), fbcb_rep("b", 64)]);
    assert_eq!(a - b, 1, "detach_dict の key の和");
    // 一意所有の Dict の最初の書き込みは複製しないので key の copy を払わない（key の byte 長に依らない）。
    let unique = |n: usize| {
        let d = format!(
            "{{\"{}\": 1, \"{}\": 2}}",
            fbcb_rep("a", n),
            fbcb_rep("b", n)
        );
        fbcb_diff(
            "一意の Dict",
            &format!("let d = {d}\nlet r = 0\n"),
            &format!("let d = {d}\nd[\"x\"] = 1\n"),
        )
    };
    assert_eq!(unique(64), unique(192), "一意所有の Dict は複製しない");
}

/// FBCb2-AT-02: Dict の key の検索。Dict の index `d[k]`（key があるときと無いとき）・`has_key`・Dict の `contains` で、
/// `k` の byte 長 64・65・`64 × j` で N が 1・2・j 増え、両 engine で一致する。key が Str でない Dict の index・
/// `has_key` は検索の fuel を払わずに今の error になる。`env` の key は CLI で確かめる。
#[test]
fn fbcb2_at_02_dict_key_lookup() {
    let marginal = |label: &str, n: usize, pre: &str, stmt: &str| -> i64 {
        let pre = format!("let k = \"{}\"\n{pre}", fbcb_rep("k", n));
        fbcb_diff(label, &format!("{pre}let r = 0\n"), &format!("{pre}{stmt}"))
    };
    for (label, pre, stmt) in [
        (
            "index（key あり）",
            "let d = {}\nd[k] = 0\n",
            "let r = d[k]\n",
        ),
        ("index（key なし）", "let d = {}\n", "let r = d[k]\n"),
        (
            "has_key",
            "let d = {}\nd[k] = 0\n",
            "let r = has_key(d, k)\n",
        ),
        (
            "has_key（key なし）",
            "let d = {}\n",
            "let r = has_key(d, k)\n",
        ),
        (
            "contains",
            "let d = {}\nd[k] = 0\n",
            "let r = contains(d, k)\n",
        ),
        (
            "contains（key なし）",
            "let d = {}\n",
            "let r = contains(d, k)\n",
        ),
        (
            "関数の local の Dict の index",
            "let d = {}\nfn at(key)\n  let local = d\n  return local[key]\nend\n",
            "let r = at(k)\n",
        ),
    ] {
        let at = |n: usize| marginal(label, n, pre, stmt);
        let base = at(64);
        assert_eq!(at(65) - base, 1, "[{label}] 64 → 65");
        assert_eq!(at(128) - base, 1, "[{label}] 64 → 128");
        assert_eq!(at(192) - base, 2, "[{label}] 64 → 192");
    }
    // key が Str でない Dict の index・`has_key` は検索の fuel を払わない（key の byte 長を持たないので、同じ Dict で
    // key の型だけを変えても、Dict が持つ key の長さに依らず同じ N で今の error になる）。
    for (label, stmt) in [
        ("index", "let r = d[1]\n"),
        ("has_key", "let r = has_key(d, 1)\n"),
    ] {
        let at = |n: usize| {
            let d = format!("{{\"{}\": 1}}", fbcb_rep("k", n));
            let src = format!("let d = {d}\ntry\n  {stmt}catch e\nend\n");
            let base = format!("let d = {d}\ntry\n  let r = 0\ncatch e\nend\n");
            fbcb_diff(label, &base, &src)
        };
        assert_eq!(at(64), at(192), "[{label}] key が Str でない呼び出し");
    }
}

/// FBCb2-AT-02（`env`）: `env(k)` の key の byte 長 64・65・`64 × j` で N が 1・2・j 増える（Environment を grant した
/// とき・拒否したとき・key が無いとき）。両 engine で一致し、N − 1 は fuel の上限で止まる。
#[test]
fn fbcb2_at_02_env_key() {
    let none: &dyn Fn() = &|| {};
    let n = |label: &str, key_len: usize, args: &[&str], envs: &[(&str, &str)]| {
        let src = format!(
            "let k = \"{}\"\ntry\n  let r = env(k)\ncatch e\nend\n",
            fbcb_rep("k", key_len)
        );
        // key の literal の `ceil(bytes / 64)`（copy と source の分）は env の差から除く。
        let literal = (key_len as i64 + 63) / 64;
        let source = (src.len() as i64 + 63) / 64;
        fbcb_min_fuel_cli_args(label, &src, args, &[], envs, "", none) as i64 - literal - source
    };
    for (label, args) in [
        ("env 拒否", &[][..]),
        ("env grant・key なし", &["--allow-env", "B2_UNSET_KEY"][..]),
    ] {
        let base = n(label, 64, args, &[]);
        assert_eq!(n(label, 65, args, &[]) - base, 1, "[{label}] 64 → 65");
        assert_eq!(n(label, 128, args, &[]) - base, 1, "[{label}] 64 → 128");
        assert_eq!(n(label, 192, args, &[]) - base, 2, "[{label}] 64 → 192");
    }
    // grant して key があり、値を返す場合: key と同じ名前の環境変数を子 process に渡し、その key を allow する。
    let label = "env grant・key あり";
    let with_key = |key_len: usize| {
        let key = fbcb_rep("k", key_len);
        let allow = ["--allow-env", key.as_str()];
        n(label, key_len, &allow, &[(key.as_str(), "v")])
    };
    let base = with_key(64);
    assert_eq!(with_key(65) - base, 1, "[{label}] 64 → 65");
    assert_eq!(with_key(128) - base, 1, "[{label}] 64 → 128");
    assert_eq!(with_key(192) - base, 2, "[{label}] 64 → 192");
    // 値を返したことを確かめる（key が無いときの null と区別できる）。
    let dir = ImportTestDir::new("FBCb2 env value");
    let script = dir.path.join("env.tsg");
    let key = fbcb_rep("k", 65);
    std::fs::write(&script, format!("print(env(\"{key}\"))\n")).expect("script");
    let stdin_file = dir.path.join("env.stdin");
    std::fs::write(&stdin_file, "").expect("stdin");
    for vm in [false, true] {
        let allow = ["--allow-env", key.as_str()];
        let out = fbcb_run_cli(
            &script,
            vm,
            &allow,
            &[],
            &stdin_file,
            &[(key.as_str(), "v")],
            100_000,
        );
        assert!(out.0, "[vm={vm}] {}", out.2);
        assert_eq!(out.1, "v\n", "[vm={vm}] env が値を返す");
    }
}

/// FBCb2-AT-03: `track_result` を通らない結果の copy。`input` の byte 長だけが違い `ceil(bytes / 64)` が k 違う 2 本の
/// N の差は 2k（受け取った payload と結果の copy）、`args()` は各引数の byte 長 64・65・`64 × j` で要素ごとに 1・2・j 増える。
/// Str の index 式 `s[0]` の結果の 1 文字の copy は `s` の byte 長によらず 1 で、範囲外の index では払わない。
#[test]
fn fbcb2_at_03_untracked_result_copy() {
    let none: &dyn Fn() = &|| {};
    let input_args = ["--allow-script-stdin"];
    let input = |len: usize| {
        fbcb_min_fuel_cli(
            "input",
            "let x = input()\n",
            &input_args,
            &format!("{}\n", fbcb_rep("a", len)),
            none,
        ) as i64
    };
    let base = input(64);
    assert_eq!(input(65) - base, 2, "input 64 → 65");
    assert_eq!(input(128) - base, 2, "input 64 → 128");
    assert_eq!(input(192) - base, 4, "input 64 → 192");
    // EOF の `input`（null）は 0。
    let eof = fbcb_min_fuel_cli("input EOF", "let x = input()\n", &input_args, "", none) as i64;
    let empty =
        fbcb_min_fuel_cli("input 空行", "let x = input()\n", &input_args, "\n", none) as i64;
    assert_eq!(eof, empty, "EOF と空行は 0 byte");
    // args(): 要素 1 つの引数の byte 長 64・65・128・192 で 1・2・2・3 の payload と同じ形（結果の copy だけが増える）。
    let args_n = |lens: &[usize]| {
        let owned: Vec<String> = lens.iter().map(|l| fbcb_rep("a", *l)).collect();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        fbcb_min_fuel_cli_args("args", "let a = args()\n", &[], &refs, &[], "", none) as i64
    };
    let base = args_n(&[64]);
    assert_eq!(args_n(&[65]) - base, 1, "args 64 → 65");
    assert_eq!(args_n(&[128]) - base, 1, "args 64 → 128");
    assert_eq!(args_n(&[192]) - base, 2, "args 64 → 192");
    assert_eq!(
        args_n(&[64, 64, 65]) - args_n(&[64, 64, 64]),
        1,
        "args は要素ごとの ceil の和"
    );
    // Str の index 式: 結果の 1 文字の copy は `s` の byte 長によらず 1。範囲外では払わず `str_index_out_of_range`。
    let at = |n: usize| {
        let pre = format!("let s = \"{}\"\n", fbcb_rep("a", n));
        fbcb_diff(
            "s[0]",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}let r = s[0]\n"),
        )
    };
    let with_copy = at(64);
    // 版 5 の値（6）より結果の 1 文字の copy の 1 だけ大きい（`s` の byte 長 64 の走査 1 を含む）。
    assert_eq!(with_copy, 7, "s[0] の marginal");
    assert_eq!(
        at(192),
        with_copy + 2,
        "走査は s の byte 長に比例し、結果の copy は 1 で一定"
    );
    // 範囲外の index（`s[64]`、64 byte の `s`）は結果の copy の 1 を払わない: `try` の中の `s[i]` の marginal
    // （`let r = 0` との N の差）は、範囲内の `s[0]`・`s[-1]` が版 5 の 6・9 より 1 大きい 7・10、範囲外は版 5 の 5 のまま。
    let pre64 = format!("let s = \"{}\"\n", fbcb_rep("a", 64));
    let probe = |index: &str| {
        fbcb_diff(
            "s[i] in try",
            &format!("{pre64}try\n  let r = 0\ncatch e\nend\n"),
            &format!("{pre64}try\n  let r = s[{index}]\ncatch e\nend\n"),
        )
    };
    assert_eq!(probe("0"), 7, "s[0]（範囲内）");
    assert_eq!(probe("-1"), 10, "s[-1]（範囲内）");
    assert_eq!(
        probe("64"),
        5,
        "s[64]（範囲外）は結果の copy を払わない（版 5 の値）"
    );
    for vm in [false, true] {
        let src = "let s = \"abc\"\ntry\n  let r = s[3]\ncatch e\n  print(e[\"type\"])\nend\n";
        let (_, result) = if vm {
            run_vm_single(src, Limits::Fuel(10_000))
        } else {
            run_tree_single(src, Limits::Fuel(10_000))
        };
        assert!(result.is_ok(), "[vm={vm}] 範囲外は catch できる");
    }
}

/// FBCb2-AT-03（heap の軸）: Str の index 式の結果の copy は fuel だけを払い、`StringAllocations`・`StringBytes`・
/// `peak_heap_bytes` は版 5 の main の値のまま（版 5 の src で同じ script を流して得た値を固定する）。tree・VM の両方。
#[test]
fn fbcb2_at_03_untracked_copy_leaves_heap_axes() {
    let pre = format!("let s = \"{}\"\n", fbcb_rep("a", 64));
    // (stmt, tree の peak_heap_bytes, VM の peak_heap_bytes)
    for (stmt, tree_peak, vm_peak) in [
        ("let r = s[0]", 828, 872),
        ("let r = s[-1]", 892, 920),
        ("let r = s[64]", 860, 904),
    ] {
        let src = format!("{pre}try\n  {stmt}\ncatch e\nend\n");
        for (engine, run, peak) in [
            (
                "tree",
                run_tree_single as fn(&str, Limits) -> (BudgetUsage, Result<(), TsumugiError>),
                tree_peak,
            ),
            ("vm", run_vm_single, vm_peak),
        ] {
            let (usage, result) = run(&src, Limits::Default);
            assert!(result.is_ok(), "[{engine}] {stmt}");
            assert_eq!(usage.committed.string_allocations, 1, "[{engine}] {stmt}");
            assert_eq!(usage.committed.string_bytes, 64, "[{engine}] {stmt}");
            assert_eq!(usage.peaks.single_string_bytes, 64, "[{engine}] {stmt}");
            assert_eq!(
                usage.peak_heap_bytes, peak,
                "[{engine}] {stmt}: peak_heap_bytes"
            );
        }
    }
}

/// FBCb2-AT-04: FBCb2-AT-01〜03 の各 script で N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗し、
/// stdout・stderr・exit code が一致する（`assert_fuel_parity`・`fbcb_min_fuel_cli` が確かめる）。value が副作用を持つ Dict
/// literal では、key の fuel が最後の課金になる上限でも `side` を出力してから fuel の error になる。
#[test]
fn fbcb2_at_04_boundaries_and_side_effect_order() {
    for (label, src) in [
        (
            "index 代入",
            format!(
                "let k = \"{}\"\nlet d = {{}}\nd[k] = 1\n",
                fbcb_rep("k", 65)
            ),
        ),
        (
            "Dict literal",
            format!("let k = \"{}\"\nlet d = {{k: 1}}\n", fbcb_rep("k", 65)),
        ),
        (
            "detach",
            format!(
                "let d = {{\"{}\": 1, \"{}\": 2}}\nlet e = d\ne[\"x\"] = 1\n",
                fbcb_rep("a", 64),
                fbcb_rep("b", 65)
            ),
        ),
        (
            "index・has_key・contains",
            format!(
                "let k = \"{}\"\nlet d = {{}}\nd[k] = 1\nlet a = d[k]\nlet b = has_key(d, k)\nlet c = contains(d, k)\nlet s = \"xyz\"\nlet ch = s[1]\n",
                fbcb_rep("k", 130)
            ),
        ),
    ] {
        assert_fuel_parity(label, &src);
    }
    // value が副作用を持つ Dict literal: value の評価（print）の後に key の fuel を払う。
    let dir = ImportTestDir::new("FBCb2 side");
    let script = dir.path.join("side.tsg");
    let src = format!(
        "let k = \"{}\"\nlet d = {{k: print(\"side\")}}\n",
        fbcb_rep("k", 130)
    );
    std::fs::write(&script, &src).expect("script");
    let stdin_file = dir.path.join("side.stdin");
    std::fs::write(&stdin_file, "").expect("stdin");
    let run =
        |use_vm: bool, fuel: u64| fbcb_run_cli(&script, use_vm, &[], &[], &stdin_file, &[], fuel);
    let min = |use_vm: bool| {
        (1u64..4096)
            .find(|f| run(use_vm, *f).0)
            .expect("成功する上限がある")
    };
    let n = min(false);
    assert_eq!(n, min(true), "N が tree/VM で一致");
    let (tree, vm) = (run(false, n - 1), run(true, n - 1));
    assert!(!tree.0, "N − 1 は失敗する");
    assert_eq!(tree, vm, "N − 1 の stdout・stderr・exit code が一致");
    assert_eq!(tree.1, "side\n", "key の fuel の前に value の副作用が出る");
    assert!(tree.2.contains("ステップ上限に達しました"), "{}", tree.2);
}

/// FBCb2-AT-05: `BudgetConfig::standard` の `fuel_accounting_revision` は 6 で、5 は execution 作成前に
/// `UnsupportedFuelAccountingRevision(5)` で拒否される（FBCb3-AT-05 で版 7、HFC-AT-05 で版 8 へ更新。6・7 も拒否される）。既定 `total_fuel` で、Dict の key・`env`・`input`・`args()`・
/// Str の index 式を使う代表 script が両 engine で成功する。
#[test]
fn fbcb2_at_05_revision_and_default_total_fuel() {
    let clock = tsumugi::FakeClock::new();
    let standard = BudgetConfig::standard(&clock).expect("standard");
    assert_eq!(standard.fuel_accounting_revision, 8);
    assert_eq!(standard.total_fuel, 20_000_000);
    let mut old = standard;
    old.fuel_accounting_revision = 5;
    assert_eq!(
        old.validate(&clock),
        Err(tsumugi::budget::ConfigError::UnsupportedFuelAccountingRevision(5))
    );
    let src = "let d = {\"a\": 1, \"b\": 2}\nlet e = d\ne[\"c\"] = 3\nlet s = \"xyz\"\nlet i = 0\nlet n = 0\nwhile i < 1000\n  n = n + d[\"a\"] + len(s[1])\n  if has_key(d, \"b\")\n    i = i + 1\n  end\nend\n";
    let fuel = assert_fuel_parity("代表 script", src);
    assert!(fuel < standard.total_fuel, "消費 fuel {fuel}");
}

// =============================================================================
// fuel-bulk-charge-c: source の UTF-8 payload（`ceil(bytes / 64)`）と AST node（1 / node）の fuel
// （版 5、execution-control §4.1。FBCc-AT-01〜04）
// =============================================================================

/// tree と VM の 2 つの backend で、link した script を `total_fuel` の上限で `runs` 回、同じ context で流す。
/// 各回の結果は `Ok(committed fuel)` か `Err(超過した resource と phase の Debug)`。
fn fbcc_runs(
    dir: &std::path::Path,
    root: &str,
    backend: tsumugi::Backend,
    total_fuel: u64,
    runs: usize,
) -> Vec<Result<u64, String>> {
    use tsumugi::embedding::{ExecutionContext, ExecutionOutcome, ExecutionRequest};
    use tsumugi::{
        CompileOptions, EmbeddingEngine, EngineConfig, ExecutionId, FilesystemModuleResolver,
        LanguageRevision, LinkRequest, MonotonicClock, MountName, OsDirectoryHandle, Source,
        SourceId, SymlinkPolicy, SystemMonotonicClock,
    };

    let pid = NonZeroU128::new(7).expect("non-zero");
    let handle = OsDirectoryHandle::new(dir.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let resolver = FilesystemModuleResolver::new(
        pid,
        [(MountName::new("default").expect("mount"), Arc::new(handle))],
    )
    .expect("resolver");
    let caps = CapabilitySet::builder()
        .module_resolver(Arc::new(resolver))
        .expect("grant resolver")
        .build();
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), root),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    // link は十分な budget で通す（link の台帳の fuel は FBCc-AT-03 が確かめる）。
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(0x4C49_4E4B).expect("non-zero")),
                caps,
                BudgetConfig::standard(clock.as_ref()).expect("budget"),
            ),
        )
        .expect("link は成功するはず");
    let mut context = ExecutionContext::new(&engine);
    (0..runs)
        .map(|_| {
            let mut budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
            budget.total_fuel = total_fuel;
            let request = ExecutionRequest::new(budget, Arc::clone(&clock))
                .expect("request")
                .with_capabilities(print_capabilities())
                .with_execution_id(tsumugi::ExecutionId::new(NonZeroU128::MIN));
            match engine.run(&linked, &mut context, request) {
                ExecutionOutcome::Completed { usage } => Ok(usage.committed.fuel),
                ExecutionOutcome::BudgetExceeded { error, usage } => {
                    Err(format!("{:?} fuel={}", error.code, usage.committed.fuel))
                }
                other => panic!("想定外の terminal: {other:?}"),
            }
        })
        .collect()
}

/// `root`（と `dir` の module）の最初の run の fuel N を両 backend で求める。N で成功、N − 1 で fuel の上限
/// （`StepLimit`）の失敗になり、tree と VM が一致することを確かめて N を返す（FBCc-AT-04）。
fn fbcc_fuel(dir: &std::path::Path, root: &str) -> u64 {
    use tsumugi::Backend::{TreeWalk, VmExperimental};
    let big = 1_000_000;
    let tree = fbcc_runs(dir, root, TreeWalk, big, 1)[0]
        .clone()
        .expect("tree");
    let vm = fbcc_runs(dir, root, VmExperimental, big, 1)[0]
        .clone()
        .expect("vm");
    assert_eq!(tree, vm, "N が tree/VM で違う\n{root}");
    for backend in [TreeWalk, VmExperimental] {
        assert_eq!(
            fbcc_runs(dir, root, backend, tree, 1)[0],
            Ok(tree),
            "{backend:?} N"
        );
        let below = fbcc_runs(dir, root, backend, tree - 1, 1)[0]
            .clone()
            .expect_err("N − 1 は失敗する");
        assert!(below.starts_with("StepLimit"), "{backend:?} {below}");
    }
    tree
}

/// 2 回目の run（同じ context。module は cache hit）の fuel を両 backend で求め、一致を確かめて返す。
fn fbcc_second_run_fuel(dir: &std::path::Path, root: &str) -> u64 {
    use tsumugi::Backend::{TreeWalk, VmExperimental};
    let tree = fbcc_runs(dir, root, TreeWalk, 1_000_000, 2)[1]
        .clone()
        .expect("tree");
    let vm = fbcc_runs(dir, root, VmExperimental, 1_000_000, 2)[1]
        .clone()
        .expect("vm");
    assert_eq!(tree, vm, "2 回目の N が tree/VM で違う\n{root}");
    tree
}

/// 行末のコメントで丁度 `len` byte にした source（`body` が `len` 以下であること）。
fn fbcc_pad(body: &str, len: usize) -> String {
    assert!(body.len() <= len, "body が長い: {body:?}");
    if body.len() == len {
        return body.to_string();
    }
    // `#` と改行で最低 2 byte。残りは `a`。
    assert!(len - body.len() >= 2, "padding に 2 byte 要る");
    format!("{body}#{}\n", "a".repeat(len - body.len() - 2))
}

/// FBCc-AT-01: AST node の数が同じで（コメントの長さだけが違う）root source の byte 長の `ceil(bytes / 64)` が
/// k 違う 2 本の N の差が k で、両 engine で一致する。import の module の source を同じように変えた 2 本も差が k で、
/// 同じ context の 2 回目の run（module は cache hit）では module の分を払わない。
#[test]
fn fbcc_at_01_source_utf8_payload_ceil() {
    let dir = ImportTestDir::new("FBCc-AT-01");
    let empty = std::path::Path::new(&dir.path);
    // root: 0 byte は 0、1・64 byte は 1、65 byte は 2（AST node は 0・コメントだけ）。
    assert_eq!(fbcc_fuel_allow_zero(empty, ""), 0);
    for (len, expected) in [(1usize, 1u64), (64, 1), (65, 2), (128, 2), (129, 3)] {
        let source = if len == 1 {
            "\n".to_string()
        } else {
            fbcc_pad("", len)
        };
        assert_eq!(source.len(), len);
        assert_eq!(fbcc_fuel(empty, &source), expected, "root {len} byte");
    }
    // 同じ AST（let 1 つ）で、コメントの長さだけを変える。
    let a = fbcc_fuel(empty, &fbcc_pad("let a = 1\n", 64));
    let b = fbcc_fuel(empty, &fbcc_pad("let a = 1\n", 65));
    let c = fbcc_fuel(empty, &fbcc_pad("let a = 1\n", 200));
    assert_eq!((b - a, c - b), (1, 2));

    // import の module の source。root は `import "m.tsg"\n` で固定。
    let root = "import \"m.tsg\"\n";
    let module = |len: usize| fbcc_pad("let m = 1\n", len);
    std::fs::write(dir.path.join("m.tsg"), module(64)).expect("m.tsg");
    let m64 = fbcc_fuel(&dir.path, root);
    std::fs::write(dir.path.join("m.tsg"), module(65)).expect("m.tsg");
    let m65 = fbcc_fuel(&dir.path, root);
    std::fs::write(dir.path.join("m.tsg"), module(200)).expect("m.tsg");
    let m200 = fbcc_fuel(&dir.path, root);
    assert_eq!((m65 - m64, m200 - m65), (1, 2), "module の source の ceil");
    // 同じ context の 2 回目の run は module が cache hit で、module の分（source・AST node・実行）を払わない:
    // root の source の `ceil` 1 と import 文の node 1 だけ。
    for len in [64, 65, 200] {
        std::fs::write(dir.path.join("m.tsg"), module(len)).expect("m.tsg");
        assert_eq!(fbcc_second_run_fuel(&dir.path, root), 1 + 1, "module {len}");
    }
}

/// 0 fuel の script は「N − 1」が無いので `fbcc_fuel` を通さず、両 backend の fuel だけ確かめる。
fn fbcc_fuel_allow_zero(dir: &std::path::Path, root: &str) -> u64 {
    use tsumugi::Backend::{TreeWalk, VmExperimental};
    let tree = fbcc_runs(dir, root, TreeWalk, 0, 1)[0]
        .clone()
        .expect("tree");
    let vm = fbcc_runs(dir, root, VmExperimental, 0, 1)[0]
        .clone()
        .expect("vm");
    assert_eq!(tree, vm);
    tree
}

/// FBCc-AT-02（in-process）: 実行しない部分（呼ばない関数の body・`if false` の枝）の node の数だけが k 違い、
/// source の `ceil` が同じ（コメントで揃える）2 本の N の差が k で、両 engine で一致する。import の module の中の node
/// も数え、cache hit の module は 2 回目の run で数えない。import を含む script の期待値は、import 文の node を含む
/// 数え方（root と新しく展開した各 module の parse 済みの program の node 数の和）で求める。
#[test]
fn fbcc_at_02_ast_node_count() {
    let dir = ImportTestDir::new("FBCc-AT-02");
    let empty = std::path::Path::new(&dir.path);
    // 呼ばない関数の body: `let a = 1` は node 2。
    let fn_body = |n: usize| {
        let body = format!("fn f()\n{}end\n", "  let a = 1\n".repeat(n));
        fbcc_pad(&body, 200)
    };
    let (f1, f4) = (fbcc_fuel(empty, &fn_body(1)), fbcc_fuel(empty, &fn_body(4)));
    // `fn f` 文の実行 1 は同じ。node は 1 つあたり 2 が 3 つ増える。
    assert_eq!(f4 - f1, 3 * 2, "呼ばない関数の body の node");
    // `if false` の枝。
    let if_body = |n: usize| {
        let body = format!("if false\n{}end\n", "  let a = 1\n".repeat(n));
        fbcc_pad(&body, 200)
    };
    let (i1, i5) = (fbcc_fuel(empty, &if_body(1)), fbcc_fuel(empty, &if_body(5)));
    assert_eq!(i5 - i1, 4 * 2, "`if false` の枝の node");

    // import の module の中の node（呼ばない関数の body）。module の source の `ceil` は 200 byte で揃える。
    let root = "import \"m.tsg\"\n";
    let write_module = |n: usize| {
        let body = format!("fn g()\n{}end\n", "  let a = 1\n".repeat(n));
        std::fs::write(dir.path.join("m.tsg"), fbcc_pad(&body, 200)).expect("m.tsg");
    };
    write_module(1);
    let m1 = fbcc_fuel(&dir.path, root);
    write_module(4);
    let m4 = fbcc_fuel(&dir.path, root);
    assert_eq!(m4 - m1, 3 * 2, "module の中の node");
    // 2 回目の run は module の node も実行も払わない（root の source 1 と import 文 1 だけ）。
    assert_eq!(fbcc_second_run_fuel(&dir.path, root), 2);

    // import 文の node を含む数え方: root `import "m.tsg"` + `let z = 2`（node 3: import 1・let 1・値 1。source 27 byte で
    // `ceil` 1）と、module `let m = 1`（node 2、10 byte で `ceil` 1）。実行は module の `let` 3 と root の `let` 3。
    // 合計 = (1 + 3) + (1 + 2) + 6 = 13。linked program（import 文を含まない。node 2 + 2 = 4）を数えると 12 になる。
    std::fs::write(dir.path.join("m.tsg"), "let m = 1\n").expect("m.tsg");
    assert_eq!(fbcc_fuel(&dir.path, "import \"m.tsg\"\nlet z = 2\n"), 13);
}

/// FBCc-AT-02（CLI の binary）: file 実行。import を含む script を tree と `--vm` の両方に subprocess で流し、
/// 上限は legacy の環境変数 `TSUMUGI_MAX_STEPS`（`fbcb_min_fuel_cli`）で渡す。N で両 engine とも成功し、N − 1 で両
/// engine とも fuel の超過になり、stdout・stderr・exit code が一致する。`src/main.rs` の `expand_for_cli` の戻り値
/// を取り違えて linked program を `charge_link_graph` に渡すと、`--vm` だけ N が import 文の数だけ小さくなって
/// 期待値（link の台帳 L = 7 と run の `Link` フェーズ・`Run` フェーズ E のあわせた 13）と合わず落ちる。
#[test]
fn fbcc_at_02_cli_file_import() {
    let dir = ImportTestDir::new("FBCc-AT-02 CLI");
    std::fs::write(dir.path.join("m.tsg"), "let m = 1\n").expect("m.tsg");
    let root_mount = format!("default={}", dir.path.display());
    let n = fbcb_min_fuel_cli(
        "FBCc import",
        "import \"m.tsg\"\nlet z = 2\n",
        &["--allow-import-root", &root_mount],
        "",
        &|| {},
    );
    // root の source 1 + node 3、module の source 1 + node 2、module の `let` 3 と root の `let` 3。
    assert_eq!(n, 13);
}

/// FBCc-AT-02（CLI の binary）: REPL。stdin に import を含む 1 submission を流し（`--allow-import-root default=.`、cwd は
/// 一時 directory）、N では両 engine とも fuel の超過の診断を出さず、N − 1 では両 engine とも `  エラー:` の fuel の超過の
/// 診断を stderr に出して、プロンプトを除いた可視の出力・stderr・exit code が一致する。
#[test]
fn fbcc_at_02_cli_repl_import() {
    let dir = ImportTestDir::new("FBCc-AT-02 REPL");
    std::fs::write(dir.path.join("m.tsg"), "let m = 1\nprint(m)\n").expect("m.tsg");
    let run = |use_vm: bool, fuel: u64| {
        use std::io::Write as _;
        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command
            .args(["--allow-import-root", "default=."])
            .current_dir(&dir.path)
            .env("TSUMUGI_MAX_STEPS", fuel.to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().expect("REPL の起動に失敗");
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(b"import \"m.tsg\"\n").expect("stdin");
        drop(stdin);
        let output = child.wait_with_output().expect("待機に失敗");
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        (
            repl_visible_lines(&stdout, use_vm),
            stderr_without_vm_warning(&output.stderr),
            output.status.code(),
        )
    };
    let exceeded = |stderr: &str| stderr.contains("  エラー:") && stderr.contains("ステップ上限");
    // root `import "m.tsg"`（15 byte で `ceil` 1・node 1）と module（`let m = 1\nprint(m)\n` 20 byte で `ceil` 1・node 2 + 4）
    // の Link の fuel は link の台帳と run の `Link` フェーズのどちらも 1 + 1 + 1 + 6 = 9。run の `Run` フェーズは module の
    // `let` 3 と `print(m)` 文（文 1・call 1・invocation 5・引数 1・host call attempt 10・payload 1 = 19）の 22。
    // 上限 N = max(L, L + E) = 9 + 22 = 31。
    let n = 31;
    let (tree_ok, vm_ok) = (run(false, n), run(true, n));
    assert!(!exceeded(&tree_ok.1), "tree N: {}", tree_ok.1);
    assert!(!exceeded(&vm_ok.1), "vm N: {}", vm_ok.1);
    assert_eq!(tree_ok, vm_ok, "N の出力が tree/VM で違う");
    let (tree_ng, vm_ng) = (run(false, n - 1), run(true, n - 1));
    assert!(exceeded(&tree_ng.1), "tree N − 1: {}", tree_ng.1);
    assert!(exceeded(&vm_ng.1), "vm N − 1: {}", vm_ng.1);
    assert_eq!(tree_ng, vm_ng, "N − 1 の出力が tree/VM で違う");
}

/// `Engine::link` を `total_fuel`（と `max_single_source_bytes`）の上限の budget で行う。
fn fbcc_link(
    dir: &std::path::Path,
    root: &str,
    total_fuel: u64,
    max_single_source_bytes: Option<u64>,
) -> Result<(), tsumugi::LinkError> {
    use tsumugi::{
        CompileOptions, EmbeddingEngine, ExecutionId, FilesystemModuleResolver, LinkRequest,
        MonotonicClock, MountName, OsDirectoryHandle, Source, SourceId, SymlinkPolicy,
        SystemMonotonicClock,
    };
    let pid = NonZeroU128::new(7).expect("non-zero");
    let handle = OsDirectoryHandle::new(dir.to_path_buf(), pid, SymlinkPolicy::DenyAll);
    let resolver = FilesystemModuleResolver::new(
        pid,
        [(MountName::new("default").expect("mount"), Arc::new(handle))],
    )
    .expect("resolver");
    let caps = CapabilitySet::builder()
        .module_resolver(Arc::new(resolver))
        .expect("grant resolver")
        .build();
    let engine = EmbeddingEngine::builder()
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), root),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    budget.total_fuel = total_fuel;
    if let Some(limit) = max_single_source_bytes {
        budget.max_single_source_bytes = limit;
    }
    engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(1).expect("non-zero")),
                caps,
                budget,
            ),
        )
        .map(|_| ())
}

/// link の失敗が fuel の超過（resource `Fuel`、phase `Link`）か。
fn fbcc_is_fuel_exceeded(result: &Result<(), tsumugi::LinkError>) -> bool {
    matches!(
        result,
        Err(tsumugi::LinkError::BudgetExceeded(exceeded))
            if exceeded.resource == tsumugi::budget::BudgetResource::Fuel
                && exceeded.phase == tsumugi::budget::ExecutionPhase::Link
    )
}

/// FBCc-AT-03: `Engine::link` に `LinkRequest` の budget の `total_fuel` を N（root と import の source の `ceil` と
/// AST node の和）で渡すと成功し、N − 1 は `LinkError::BudgetExceeded`（resource `Fuel`、phase `Link`）になる。N は
/// 同じ script の run の `Link` フェーズの execution の台帳の source と AST node の fuel（最初の run）と等しい。root に
/// import 文があり、module が子の import を持ち、同じ module への 2 回目の import 文がある script で確かめる。
#[test]
fn fbcc_at_03_link_ledger() {
    let dir = ImportTestDir::new("FBCc-AT-03");
    std::fs::write(dir.path.join("a.tsg"), "import \"b.tsg\"\nlet a = 1\n").expect("a.tsg");
    std::fs::write(dir.path.join("b.tsg"), "let b = 1\n").expect("b.tsg");
    // root は a と b を import し（b は a の子としても import されるので 2 回目）、`let` を持つ。
    let root = "import \"a.tsg\"\nimport \"b.tsg\"\nlet r = 1\n";
    // source: root 40 byte・a 25 byte・b 10 byte でそれぞれ `ceil` 1 の 3。AST node（import 文を含む）: root 4
    // （import 2・let 1・値 1）、a 3（import 1・let 1・値 1）、b 2 の 9。同じ module への 2 回目の import 文は、それを
    // 含む program の 1 node で、module の program は 1 回だけ数える。
    let n = 3 + 9;
    assert!(fbcc_link(&dir.path, root, n, None).is_ok(), "N で成功");
    assert!(
        fbcc_is_fuel_exceeded(&fbcc_link(&dir.path, root, n - 1, None)),
        "N − 1 は fuel の超過"
    );
    // N は最初の run の `Link` フェーズの source と AST node の fuel と等しい。run の fuel の合計は、それに実行（module b の
    // `let` 3・module a の `let` 3・root の `let` 3 の 9）を足した値で、両 engine で同じ。
    assert_eq!(fbcc_fuel(&dir.path, root), n + 9);
}

/// FBCc-AT-03: module の source の fuel で超える場合は、その module の parse と子の import の resolver を呼ばない。
/// AST node の fuel で超える場合は、その module の子の import の resolver を呼ばない。
#[test]
fn fbcc_at_03_link_stops_before_parse_and_child_resolve() {
    let dir = ImportTestDir::new("FBCc-AT-03 stop");
    // root `import "a.tsg"`（15 byte で `ceil` 1・node 1）の 2。
    let root = "import \"a.tsg\"\n";
    // module の source が構文エラーで 128 byte 超（`ceil` 3）。fuel が足りなければ parse に進まず fuel の超過、
    // 足りれば parse して `InvalidModule`。
    let invalid = format!("let = \n#{}\n", "a".repeat(130));
    std::fs::write(dir.path.join("a.tsg"), &invalid).expect("a.tsg");
    let source_ceil = (invalid.len() as u64).div_ceil(64);
    assert!(
        fbcc_is_fuel_exceeded(&fbcc_link(&dir.path, root, 2 + source_ceil - 1, None)),
        "module の source の fuel で超える"
    );
    assert!(matches!(
        fbcc_link(&dir.path, root, 2 + source_ceil, None),
        Err(tsumugi::LinkError::InvalidModule { .. })
    ));
    // module `import "missing.tsg"`（import 1 node・source 1）: AST node の fuel で超えれば子の resolver を呼ばず
    // fuel の超過、足りれば子を解決して存在しないので `Resolve`。
    std::fs::write(dir.path.join("a.tsg"), "import \"missing.tsg\"\n").expect("a.tsg");
    assert!(
        fbcc_is_fuel_exceeded(&fbcc_link(&dir.path, root, 2 + 1 + 1 - 1, None)),
        "module の node の fuel で超える"
    );
    assert!(matches!(
        fbcc_link(&dir.path, root, 2 + 1 + 1, None),
        Err(tsumugi::LinkError::Resolve(_))
    ));
}

/// FBCc-AT-04: N は両 engine とも成功、N − 1 は両 engine とも fuel の上限で失敗する（FBCc-AT-01・02 の各 script は
/// `fbcc_fuel` が確かめる）。`max_single_source_bytes` と fuel の両方を超える source は、link の台帳と両 engine の run で
/// §7.2 の順の `Fuel` の error になる。
#[test]
fn fbcc_at_04_fuel_before_single_source_bytes() {
    use tsumugi::Backend::{TreeWalk, VmExperimental};
    let dir = ImportTestDir::new("FBCc-AT-04");
    // 200 byte の root（fuel は `ceil` 4）を、`max_single_source_bytes` 100・fuel 3 で流す。
    let root = fbcc_pad("", 200);
    // link の台帳。
    let link = fbcc_link(&dir.path, &root, 3, Some(100));
    assert!(fbcc_is_fuel_exceeded(&link), "{link:?}");
    // fuel が足りていれば、`SingleSourceBytes` になる。
    assert!(matches!(
        fbcc_link(&dir.path, &root, 4, Some(100)),
        Err(tsumugi::LinkError::BudgetExceeded(e))
            if e.resource == tsumugi::budget::BudgetResource::SingleSourceBytes
    ));
    // run（link は十分な budget で通し、run の budget だけを絞る）。
    for backend in [TreeWalk, VmExperimental] {
        let result = fbcc_runs_limited(&dir.path, &root, backend, 3, 100);
        assert!(result.starts_with("StepLimit"), "{backend:?}: {result}");
        let result = fbcc_runs_limited(&dir.path, &root, backend, 4, 100);
        assert!(result.starts_with("SourceLimit"), "{backend:?}: {result}");
    }
}

/// run の budget の `total_fuel` と `max_single_source_bytes` を絞った最初の run の結果（`Debug` の文字列）。
fn fbcc_runs_limited(
    dir: &std::path::Path,
    root: &str,
    backend: tsumugi::Backend,
    total_fuel: u64,
    max_single_source_bytes: u64,
) -> String {
    use tsumugi::embedding::{ExecutionContext, ExecutionOutcome, ExecutionRequest};
    use tsumugi::{
        CompileOptions, EmbeddingEngine, EngineConfig, ExecutionId, LanguageRevision, LinkRequest,
        MonotonicClock, Source, SourceId, SystemMonotonicClock,
    };
    let _ = dir;
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), root),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let clock: Arc<dyn MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(NonZeroU128::new(1).expect("non-zero")),
                CapabilitySet::empty(),
                BudgetConfig::standard(clock.as_ref()).expect("budget"),
            ),
        )
        .expect("link");
    let mut context = ExecutionContext::new(&engine);
    let mut budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
    budget.total_fuel = total_fuel;
    budget.max_single_source_bytes = max_single_source_bytes;
    let request = ExecutionRequest::new(budget, Arc::clone(&clock))
        .expect("request")
        .with_execution_id(tsumugi::ExecutionId::new(NonZeroU128::MIN));
    match engine.run(&linked, &mut context, request) {
        ExecutionOutcome::BudgetExceeded { error, .. } => format!("{:?}", error.code),
        other => format!("{other:?}"),
    }
}

// =============================================================================
// fuel-bulk-charge-b3: 値どうしの比較・等価判定の中の Str・Dict の key・error 値の文字列の走査と `sort` の整列の fuel
// （版 7、execution-control §4.1。FBCb3-AT-01・02・04・05。FBCb3-AT-03（`list_dir`）は `tests/list_dir_sort_fuel.rs`）
// =============================================================================

/// 言語の revision を指定して、tree か VM で `source` を fuel 上限 `fuel` で実行する（VM は tree の `run` と同じく
/// Link フェーズの source・AST node を払う）。
fn fbcb3_run(
    source: &str,
    use_vm: bool,
    revision: tsumugi::LanguageRevision,
    fuel: u64,
) -> Result<(), TsumugiError> {
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("パースに失敗");
    let config = BudgetConfig::for_legacy(fuel, 1_000_000);
    if use_vm {
        let chunk = Compiler::new().compile(&program).expect("compile に失敗");
        let mut vm = Vm::with_budget(chunk, config);
        vm.set_capabilities(print_capabilities());
        vm.set_language_revision(revision);
        vm.charge_link_graph(source.len() as u64, &program, &[])?;
        vm.run()
    } else {
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_capabilities(print_capabilities());
        evaluator.set_language_revision(revision);
        evaluator.run(&program, source.len() as u64)
    }
}

/// revision を指定した「成功する最小の上限 N」。両 engine で一致し、N − 1 では両 engine とも fuel の上限で失敗して
/// error（kind・message・line・trace）が一致することを確かめて返す（FBCb3-AT-04）。
fn fbcb3_min(label: &str, source: &str, revision: tsumugi::LanguageRevision) -> u64 {
    let tree = min_fuel(&format!("{label} [tree]"), |n| {
        fbcb3_run(source, false, revision, n).is_ok()
    });
    let vm = min_fuel(&format!("{label} [vm]"), |n| {
        fbcb3_run(source, true, revision, n).is_ok()
    });
    assert_eq!(tree, vm, "[{label}] N が tree/VM で不一致");
    if tree > 0 {
        let tree_err = fbcb3_run(source, false, revision, tree - 1).expect_err("N − 1 は失敗する");
        let vm_err = fbcb3_run(source, true, revision, tree - 1).expect_err("N − 1 は失敗する");
        assert!(
            tree_err.to_string().contains("ステップ上限に達しました"),
            "[{label}] {tree_err}"
        );
        assert_eq!(
            tree_err, vm_err,
            "[{label}] N − 1 の error が tree/VM で不一致"
        );
    }
    tree
}

/// [`fbcb_diff`] の revision 指定版（source の `ceil(bytes / 64)` の差を除く）。
fn fbcb3_diff(label: &str, a: &str, b: &str, revision: tsumugi::LanguageRevision) -> i64 {
    let na = fbcb3_min(&format!("{label} [a]"), a, revision) as i64;
    let nb = fbcb3_min(&format!("{label} [b]"), b, revision) as i64;
    let ceil = |source: &str| (source.len() as i64 + 63) / 64;
    nb - na - (ceil(b) - ceil(a))
}

/// FBCb3-AT-01: `==` / `!=` の Str。同じ byte 長の 2 つの Str（変数から渡す）の byte 長を 64・65・`64 × j` と変えると
/// N が 1・2・j 増え、長さの違う 2 つ（64 byte と 200 byte）は短い方で決まる（1）。同じ値を代入した 2 つの変数
/// （`let b = a`）と別々に作った同じ中身の Str で N の差が同じ（Q4 = A）。両 engine で一致する。
#[test]
fn fbcb3_at_01_str_equality() {
    for op in ["==", "!="] {
        // 比較の文の N から、比較しない文（`let r = 0`）の N を引いた値。
        let separate = |n: usize, m: usize| {
            let pre = format!(
                "let a = \"{}\"\nlet b = \"{}\"\n",
                fbcb_rep("a", n),
                fbcb_rep("a", m)
            );
            fbcb_diff(
                &format!("Str {op} {n}/{m}"),
                &format!("{pre}let r = 0\n"),
                &format!("{pre}let r = a {op} b\n"),
            )
        };
        let shared = |n: usize| {
            let pre = format!("let a = \"{}\"\nlet b = a\n", fbcb_rep("a", n));
            fbcb_diff(
                &format!("共有 Str {op} {n}"),
                &format!("{pre}let r = 0\n"),
                &format!("{pre}let r = a {op} b\n"),
            )
        };
        let base = separate(0, 0);
        assert_eq!(separate(64, 64) - base, 1, "[{op}] 64");
        assert_eq!(separate(65, 65) - base, 2, "[{op}] 65");
        for j in [3usize, 4] {
            assert_eq!(separate(64 * j, 64 * j) - base, j as i64, "[{op}] 64 × {j}");
        }
        assert_eq!(separate(64, 200) - base, 1, "[{op}] 短い方で決まる");
        assert_eq!(separate(200, 64) - base, 1, "[{op}] 短い方で決まる（逆）");
        // Q4 = A: 共有 backing でも長さで同じ値を払う。
        let shared_base = shared(0);
        for n in [64usize, 65, 130] {
            assert_eq!(
                shared(n) - shared_base,
                separate(n, n) - base,
                "[{op}] 共有 {n}"
            );
        }
    }
}

/// FBCb3-AT-02: collection の中の比較。Dict どうしの `==` の key、Str の要素を持つ List の `contains`（見つからない
/// 場合）、error 値どうしの `==`、要素 2 つの `sort`（Str は revision 0.21 以降と 0.20 以下、Dict は 0.21 以降）で、
/// 比較の Q1 の値が N に現れる。両 engine で一致する。
#[test]
fn fbcb3_at_02_collection_comparisons() {
    use tsumugi::LanguageRevision;
    // Dict どうしの `==`: key の byte 長 64 → 65 で 1。
    let dict = |n: usize| {
        let pre = format!(
            "let k = \"{}\"\nlet d1 = {{k: 1}}\nlet d2 = {{k: 1}}\n",
            fbcb_rep("k", n)
        );
        fbcb_diff(
            "Dict ==",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}let r = d1 == d2\n"),
        )
    };
    assert_eq!(dict(65) - dict(64), 1, "Dict の key 64 → 65");
    assert_eq!(dict(192) - dict(64), 2, "Dict の key 64 → 192");
    // List の `contains`（見つからない）: 要素 3 つの Q1 の値の和。
    let contains = |n: usize| {
        let pre = format!(
            "let x = \"{}\"\nlet y = \"{}\"\nlet z = \"{}\"\nlet w = \"{}\"\nlet l = [x, y, z]\n",
            fbcb_rep("x", n),
            fbcb_rep("y", n),
            fbcb_rep("z", n),
            fbcb_rep("w", n)
        );
        fbcb_diff(
            "contains",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}let r = contains(l, w)\n"),
        )
    };
    assert_eq!(contains(65) - contains(64), 3, "contains 64 → 65");
    assert_eq!(contains(192) - contains(64), 6, "contains 64 → 192");
    // error 値どうしの `==`（`catch` で束縛した 2 つ）: `type`（"name"、1）と `message` の組の Q1 の値の和。
    // message は「未定義の変数または関数: 」（35 byte）+ 名前なので、名前 29 byte で 64、30 byte で 65、94 byte で 129。
    let error = |len: usize| {
        let pre = format!(
            "let e1 = 0\nlet e2 = 0\ntry\n  let z = {}\ncatch e\n  e1 = e\nend\ntry\n  let z = {}\ncatch e\n  e2 = e\nend\n",
            fbcb_rep("p", len),
            fbcb_rep("q", len)
        );
        fbcb_diff(
            "error ==",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}let r = e1 == e2\n"),
        )
    };
    let e29 = error(29);
    assert_eq!(error(30) - e29, 1, "error の message 64 → 65");
    assert_eq!(error(94) - e29, 2, "error の message 64 → 129");
    // `type` の組も N に入ることを値で確かめる: 同じ形の script で Int どうしの `==`（走査なし）との差が、
    // `type` の組（"name" 4 byte、1）と `message` の組（64 byte で 1、65 byte で 2、129 byte で 3）の和になる。
    let error_vs_int = |len: usize| {
        let pre = format!(
            "let i1 = 1\nlet i2 = 2\nlet e1 = 0\nlet e2 = 0\ntry\n  let z = {}\ncatch e\n  e1 = e\nend\ntry\n  let z = {}\ncatch e\n  e2 = e\nend\n",
            fbcb_rep("p", len),
            fbcb_rep("q", len)
        );
        fbcb_diff(
            "error == と Int ==",
            &format!("{pre}let r = i1 == i2\n"),
            &format!("{pre}let r = e1 == e2\n"),
        )
    };
    assert_eq!(
        error_vs_int(29),
        1 + 1,
        "error == の type と message 64 の和"
    );
    assert_eq!(
        error_vs_int(30),
        1 + 2,
        "error == の type と message 65 の和"
    );
    assert_eq!(
        error_vs_int(94),
        1 + 3,
        "error == の type と message 129 の和"
    );
    // `sort` の要素 2 つ（比較 1 回）。
    for revision in [LanguageRevision::CURRENT, LanguageRevision::V0_20] {
        let sort_str = |n: usize| {
            let pre = format!(
                "let a = \"{}\"\nlet b = \"{}\"\nlet l = [a, b]\n",
                fbcb_rep("b", n),
                fbcb_rep("a", n)
            );
            fbcb3_diff(
                "sort Str",
                &format!("{pre}let r = 0\n"),
                &format!("{pre}let r = sort(l)\n"),
                revision,
            )
        };
        let base = sort_str(64);
        assert_eq!(sort_str(65) - base, 1, "[{revision:?}] sort Str 64 → 65");
        assert_eq!(sort_str(192) - base, 2, "[{revision:?}] sort Str 64 → 192");
    }
    let sort_dict = |n: usize| {
        let pre = format!(
            "let k = \"{}\"\nlet d1 = {{k: 2}}\nlet d2 = {{k: 1}}\nlet l = [d1, d2]\n",
            fbcb_rep("k", n)
        );
        fbcb3_diff(
            "sort Dict",
            &format!("{pre}let r = 0\n"),
            &format!("{pre}let r = sort(l)\n"),
            LanguageRevision::CURRENT,
        )
    };
    assert_eq!(sort_dict(65) - sort_dict(64), 1, "sort Dict の key 64 → 65");
}

/// `sort` の比較の途中で尽きる script（要素 64 個）。`lists` なら 41 要素の List を 64 個、そうでなければ 102〜103 byte の
/// Str を 64 個並べた List を作り、`sort` する。`with_sort` が false なら `sort` の文を除く（整列の前までの N を測る）。
fn fbcb3_sort_script(lists: bool, with_sort: bool) -> String {
    let build = if lists {
        "let ys = []\nfor i in range(0, 64)\n  let inner = []\n  for j in range(0, 40)\n    push(inner, j)\n  end\n  push(inner, (i * 37) % 64)\n  push(ys, inner)\nend\n".to_string()
    } else {
        format!(
            "let p = \"{}\"\nlet ys = []\nfor i in range(0, 64)\n  push(ys, p + to_str((i * 37) % 64))\nend\n",
            fbcb_rep("s", 101)
        )
    };
    if with_sort {
        format!("{build}let s = sort(ys)\nprint(len(s))\n")
    } else {
        build
    }
}

/// FBCb3-AT-04: `sort` の比較の途中で fuel が尽きる場合（#705-Q1 = A）。要素 21 個以上の List の `sort` で、上限を
/// 「整列の前の段は終わり、比較の途中で尽きる」16 通りの値に振っても、両 engine とも panic・内部障害にならず、
/// error（kind・message・line・trace）が一致する fuel の上限で止まる。CLI（tree と `--vm`）でも stdout・stderr・
/// exit code が一致する。
#[test]
fn fbcb3_at_04_sort_stops_mid_compare_without_panic() {
    use tsumugi::LanguageRevision;
    let cases = [
        ("List の List", true, LanguageRevision::CURRENT),
        ("Str（0.21 以降）", false, LanguageRevision::CURRENT),
        ("Str（0.20 以下）", false, LanguageRevision::V0_20),
    ];
    let dir = ImportTestDir::new("FBCb3 sort");
    let stdin_file = dir.path.join("empty.stdin");
    std::fs::write(&stdin_file, "").expect("stdin");
    for (label, lists, revision) in cases {
        let full = fbcb3_sort_script(lists, true);
        let n = fbcb3_min(label, &full, revision);
        let pre = fbcb3_min(
            &format!("{label} 整列の前"),
            &fbcb3_sort_script(lists, false),
            revision,
        );
        // 整列の前の段（`sort` の文の主要 charge point と走査 64）は 100 未満。比較の段の消費の範囲で 16 通り。
        let lo = pre + 100;
        let hi = n - 10;
        assert!(
            hi > lo + 16,
            "[{label}] 比較の段の消費が小さすぎる（{pre}..{n}）"
        );
        let limits: Vec<u64> = (0..16).map(|i| lo + (hi - lo) * i / 15).collect();
        for &limit in &limits {
            let tree = fbcb3_run(&full, false, revision, limit);
            let vm = fbcb3_run(&full, true, revision, limit);
            let tree = tree.expect_err("比較の途中で尽きる");
            let vm = vm.expect_err("比較の途中で尽きる");
            assert!(
                tree.to_string().contains("ステップ上限に達しました"),
                "[{label} {limit}] {tree}"
            );
            assert_eq!(tree, vm, "[{label} {limit}] tree/VM の error が一致");
        }
        // CLI は既定の revision（0.21 以降）だけ。
        if revision == LanguageRevision::CURRENT {
            let script = dir.path.join(format!("sort_{lists}.tsg"));
            std::fs::write(&script, &full).expect("script");
            for &limit in &limits {
                let tree = fbcb_run_cli(&script, false, &[], &[], &stdin_file, &[], limit);
                let vm = fbcb_run_cli(&script, true, &[], &[], &stdin_file, &[], limit);
                assert!(!tree.0, "[{label} CLI {limit}] 失敗する");
                assert_eq!(
                    tree.3,
                    Some(1),
                    "[{label} CLI {limit}] exit code: {}",
                    tree.2
                );
                assert!(tree.2.contains("ステップ上限に達しました"), "{}", tree.2);
                assert_eq!(tree, vm, "[{label} CLI {limit}] tree/VM で一致");
            }
        }
    }
}

/// FBCb3-AT-05: `BudgetConfig::standard` の `fuel_accounting_revision` は 7 で（HFC-AT-05 で 8 へ更新）、6 は execution 作成前に
/// `UnsupportedFuelAccountingRevision(6)` で拒否される。既定 `total_fuel` は 20,000,000 のままで、比較・等価判定と
/// `sort` を使う代表 script が両 engine で成功する。`language_revision` の既定は変わらない。
#[test]
fn fbcb3_at_05_revision_7_and_default_total_fuel() {
    let clock = tsumugi::FakeClock::new();
    let standard = BudgetConfig::standard(&clock).expect("standard");
    assert_eq!(standard.fuel_accounting_revision, 8);
    assert_eq!(standard.total_fuel, 20_000_000);
    let mut old = standard;
    old.fuel_accounting_revision = 6;
    assert_eq!(
        old.validate(&clock),
        Err(tsumugi::budget::ConfigError::UnsupportedFuelAccountingRevision(6))
    );
    assert_eq!(
        tsumugi::LanguageRevision::CURRENT,
        tsumugi::LanguageRevision::V0_21
    );
    let src = "let names = []\nfor i in range(0, 500)\n  push(names, \"name-\" + to_str((i * 37) % 500))\nend\nlet sorted = sort(names)\nlet hits = 0\nfor x in sorted\n  if x == \"name-7\"\n    hits = hits + 1\n  end\nend\nlet d1 = {\"a\": [1, \"x\"], \"b\": \"y\"}\nlet d2 = {\"a\": [1, \"x\"], \"b\": \"y\"}\nlet same = d1 == d2 and contains(sorted, \"name-499\")\n";
    let fuel = assert_fuel_parity("代表 script（比較）", src);
    assert!(fuel < standard.total_fuel, "消費 fuel {fuel}");
}

/// CPB-AT-04（compile-parse-budget）: file 実行の `TSUMUGI_MAX_SINGLE_SOURCE_BYTES`（長さ − 1）と
/// `TSUMUGI_MAX_STEPS`（compile の最小の fuel − 1）は、compile の台帳で止まり、tree と `--vm` で
/// exit code 1・stdout 空・stderr 一致、文言は link・run の超過と同じ。
#[test]
fn cpb_at_04_cli_file_compile_budget_matches_in_both_engines() {
    let dir = ImportTestDir::new("CPB-AT-04");
    let source = "let x = 1\nprint(x)\n";
    let script = dir.path.join("cpb.tsg");
    std::fs::write(&script, source).expect("script");
    let engine = tsumugi::EmbeddingEngine::builder()
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    // 期待する文言は facade の compile が返す位置なしの診断（CLI と同じ台帳・同じ写像）。
    let compile_message = |budget: BudgetConfig| {
        let errors = engine
            .compile(
                tsumugi::Source::new(tsumugi::SourceId::new("main").expect("id"), source),
                &tsumugi::CompileOptions {
                    budget,
                    ..tsumugi::CompileOptions::default()
                },
            )
            .expect_err("budget 超過で compile が止まる");
        assert_eq!(errors.diagnostics.len(), 1);
        errors.diagnostics[0].safe_message.clone()
    };
    // 環境変数の非推奨警告の行を除いた stderr。
    let without_warnings = |stderr: &str| -> String {
        stderr
            .lines()
            .filter(|l| !l.starts_with("警告:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let run = |use_vm: bool, envs: &[(&str, String)]| {
        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command.arg(&script);
        for (k, v) in envs {
            command.env(k, v);
        }
        let output = command.output().expect("tsumugi プロセスの起動に失敗");
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr_without_vm_warning(&output.stderr),
            output.status.code(),
        )
    };

    // source の上限: 長さちょうどは通り、− 1 は compile で止まる。
    let ok = (
        run(
            false,
            &[("TSUMUGI_MAX_SINGLE_SOURCE_BYTES", source.len().to_string())],
        ),
        run(
            true,
            &[("TSUMUGI_MAX_SINGLE_SOURCE_BYTES", source.len().to_string())],
        ),
    );
    assert_eq!(ok.0.2, Some(0), "長さちょうどは成功: {}", ok.0.1);
    assert_eq!(ok.0, ok.1);
    let envs = [(
        "TSUMUGI_MAX_SINGLE_SOURCE_BYTES",
        (source.len() - 1).to_string(),
    )];
    let (tree, vm) = (run(false, &envs), run(true, &envs));
    assert_eq!(tree.2, Some(1));
    assert_eq!(tree.0, "", "stdout は空");
    let mut budget = BudgetConfig::for_legacy(tsumugi::budget::DEFAULT_TOTAL_FUEL, 1_000_000);
    budget.max_single_source_bytes = source.len() as u64 - 1;
    let expected = compile_message(budget);
    assert!(
        expected.contains("ソースの長さが上限を超えました"),
        "{expected}"
    );
    assert_eq!(
        without_warnings(&tree.1),
        expected,
        "stderr が compile の文言と一致"
    );
    assert_eq!(tree, vm, "tree と VM の出力が一致する");

    // fuel: compile の最小の fuel C（facade の compile で求める）− 1 を渡すと、compile で止まる。
    let compiles = |fuel: u64| {
        let mut budget = BudgetConfig::for_legacy(tsumugi::budget::DEFAULT_TOTAL_FUEL, 1_000_000);
        budget.total_fuel = fuel;
        engine
            .compile(
                tsumugi::Source::new(tsumugi::SourceId::new("main").expect("id"), source),
                &tsumugi::CompileOptions {
                    budget,
                    ..tsumugi::CompileOptions::default()
                },
            )
            .is_ok()
    };
    let c = (0..1000u64).find(|f| compiles(*f)).expect("C");
    let n = c;
    let envs = [("TSUMUGI_MAX_STEPS", (n - 1).to_string())];
    let (tree, vm) = (run(false, &envs), run(true, &envs));
    assert_eq!(tree.2, Some(1));
    assert_eq!(tree.0, "");
    let mut budget = BudgetConfig::for_legacy(tsumugi::budget::DEFAULT_TOTAL_FUEL, 1_000_000);
    budget.total_fuel = n - 1;
    let expected = compile_message(budget);
    assert!(expected.contains("ステップ上限に達しました"), "{expected}");
    assert_eq!(
        without_warnings(&tree.1),
        expected,
        "stderr が compile の文言と一致"
    );
    assert_eq!(tree, vm);
}

// CUC-AT-04
#[test]
fn checked_slice_and_range_output_matches() {
    let dir = ImportTestDir::new("CUC-AT-04");
    let script = dir.path.join("bounds.tsg");
    std::fs::write(
        &script,
        r#"
print(slice([1, 2], 0, 4294967296))
print(slice("あb", 0, 4294967296))
print(slice([1, 2], 4294967296, 9223372036854775807))
print(len(slice("あb", 4294967296, 9223372036854775807)))
try
    print(range(-9223372036854775807, 9223372036854775807))
catch e
    print(e)
end
"#,
    )
    .unwrap();
    let run = |vm| fbcb_run_cli(&script, vm, &[], &[], &script, &[], 10000);
    let tree = run(false);
    assert_eq!(tree, run(true));
    assert!(tree.0, "{tree:?}");
    assert_eq!(
        tree.1,
        "[1, 2]\nあb\n[]\n0\n整数オーバーフロー: range の範囲が大きすぎます\n"
    );
}

// CUC-AT-04
#[test]
fn checked_index_and_range_errors_match() {
    use tsumugi::error::ErrorKind;
    for i in ["4294967296", "-4294967297", "-9223372036854775807 - 1"] {
        for expr in ["let y = xs[I]", "let y = s[I]", "xs[I] = 1"] {
            let source = format!(
                "let xs = [1, 2]\nlet s = \"あb\"\n{}\n",
                expr.replace('I', i)
            );
            let err = run_tree_single(&source, Limits::Default).1.unwrap_err();
            assert_eq!(err, run_vm_single(&source, Limits::Default).1.unwrap_err());
            assert_eq!(err.kind(), Some(ErrorKind::Index));
        }
    }
    let overflow = "let r = range(-9223372036854775807, 9223372036854775807)\n";
    let err = run_tree_single(overflow, Limits::Default).1.unwrap_err();
    assert_eq!(err, run_vm_single(overflow, Limits::Default).1.unwrap_err());
    assert_eq!(err.kind(), Some(ErrorKind::IntOverflow));

    for (end, limit, requested, fuel) in [
        (4294967296u64, 1_000_000, 4294967296u64, 100),
        (1 << 62, u64::MAX, u64::MAX, 100),
        (1 << 62, u64::MAX, u64::MAX, u64::MAX),
    ] {
        let source = format!("try\n let r = range(0, {end})\ncatch e\n let caught = 1\nend\n");
        let program = Parser::new(Lexer::new(&source).tokenize()).parse().unwrap();
        let config = BudgetConfig::for_legacy(fuel, limit);
        let mut tree = Evaluator::with_budget(config);
        let mut vm = Vm::with_budget(Compiler::new().compile(&program).unwrap(), config);
        let err = tree.run(&program, source.len() as u64).unwrap_err();
        assert_eq!(err, vm.run().unwrap_err());
        assert_eq!(err.kind(), Some(ErrorKind::CollectionLimit));
        assert_eq!(
            err.message(),
            TsumugiError::collection_limit(2, requested, limit).message()
        );
    }
}
