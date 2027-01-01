//! 埋め込み利用向けの最小実行 API。
//!
//! `Engine` はソースをパースして `CompiledScript` を作成し、
//! `ExecutionContext` は実行間で保持する状態を管理する。
//!
//! # 実行モデル（REV-015 Slice 3 PR-a）
//!
//! 実行制御仕様（`docs/execution-control.md`）第9節の state machine surface を公開する。
//! `Engine::create_execution` / `Engine::start` が [`ExecutionHandle`] を返し、host は
//! [`ExecutionHandle::poll`] で実行を進め、[`PollResult`] を観測する。
//!
//! **PR-a の実装範囲**: 公開型と状態機械の骨格を導入する。この PR の `poll` は初回に
//! 既存のツリーウォーク評価器を terminal まで一気に回して [`PollResult::Terminal`] を
//! 返す（continuation 分割・slice fuel での yield は後続 PR-b〜d）。同期
//! [`Engine::execute`] は handle を terminal まで poll する互換 wrapper である。
//!
//! **後続 PR / Phase で扱う範囲**（本 PR では未実装、意図的に公開型へ含めない）:
//! scheduler・admission queue・backpressure（Slice 5）、cancellation / pause / resume の
//! 実効化（Slice 4。型は骨格のみ）、capability set・host injection（Phase 2）、`exit()` の
//! 構造化 [`ExecutionOutcome::Exited`]（REV-023）。これらを表す `CapabilitySet` /
//! `LinkOptions` / admission slot などの型は、実装が伴うまで公開しない。

mod audit_drive;

use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;

use self::audit_drive::{EngineAudit, HandleAudit, SchedulerWait};
use crate::ast::Program;
use crate::audit::{AuditFailure, AuditSink};
use crate::budget::BudgetUsage;
use crate::embedding::ExecutionId;
use crate::error::TsumugiError;
use crate::eval::{Evaluator, RunPhase, SliceOutcome};
use crate::host_pending::{ExecutionWaker, TicketErased};
use crate::lexer::Lexer;
use crate::parser::Parser;
use crate::scheduler::{AdmissionSlot, ExecutionSlotId, SchedulerShared, SlotState};

pub use crate::scheduler::{AdmissionPhase, EngineLimits, StartError};

/// Tsumugi スクリプトをコンパイルして実行するエントリポイント。
///
/// # 協調スケジューラ（REV-015 Slice 5）
///
/// `Engine` は Engine 全体で共有する協調制御層 [`SchedulerShared`] を `Arc` で保持する
/// （有限 active/queue slot の admission と run-turn FIFO、設計 §4.1）。`create_execution` /
/// `start` は handle 生成前に 1 個の slot を予約し、満杯なら [`StartError::Backpressure`] を
/// 返す（handle を作らず context を変更しない）。
#[derive(Clone)]
pub struct Engine {
    shared: Arc<SchedulerShared>,
    /// 監査の設定（[`Self::with_audit_sink`] だけが持つ。clone で共有する）。
    audit: Option<Arc<EngineAudit>>,
}

impl Engine {
    /// 既定の [`EngineLimits`] で新しい実行エンジンを作成する。
    pub fn new() -> Self {
        Self {
            shared: Arc::new(SchedulerShared::new()),
            audit: None,
        }
    }

    /// 指定した [`EngineLimits`] で実行エンジンを作成する（REV-015 Slice 5、設計 §4.1）。
    ///
    /// active/queue 上限と既定 slice fuel をテストや埋め込み host が指定する opt-in 入口。
    pub fn with_limits(limits: EngineLimits) -> Self {
        Self {
            shared: Arc::new(SchedulerShared::with_limits(limits)),
            audit: None,
        }
    }

    /// 監査 sink を持つ実行エンジンを作成する（determinism-and-audit §8・§10）。
    ///
    /// この Engine の [`Self::create_execution`] / [`Self::start`] は
    /// [`ExecutionRequest::with_execution_id`] を必須にし、handle の event を sink へ配送する。ack を
    /// 待つ間の [`ExecutionHandle::poll`] は [`YieldReason::AuditBackpressure`] を返し、監査の失敗は
    /// [`ExecutionOutcome::AuditFailure`] で終わる。同期の [`Self::execute`] 系は ID を渡せないので、
    /// 文を実行せずに `Err` を返す。
    pub fn with_audit_sink(limits: EngineLimits, sink: Arc<dyn AuditSink>) -> Self {
        Self::with_audit(limits, sink, crate::audit::AuditBudget::default())
    }

    fn with_audit(
        limits: EngineLimits,
        sink: Arc<dyn AuditSink>,
        budget: crate::audit::AuditBudget,
    ) -> Self {
        Self {
            shared: Arc::new(SchedulerShared::with_limits(limits)),
            audit: Some(Arc::new(EngineAudit::new(sink, budget))),
        }
    }

    /// ソースをパースし、再利用可能なスクリプトを作成する。
    ///
    /// import の解決は実行コンテキストに依存するため、ここでは行わない。import は handle の初回 poll の
    /// Link フェーズで、context に grant された `module_resolver` を使って解決する（未 grant なら
    /// resolver を呼ばずに `Denied` で失敗する、capability-model §10）。
    ///
    /// root source の lex・parse は compile 専用の台帳で止める（compile-parse-budget）。上限は
    /// §3.1 の既定の上限に固定で、host は選べない（facade の `CompileOptions.budget` が選べる入口）。
    /// source の長さと fuel は lex の前に、AST node の fuel は parse の後に払い、超過は run の
    /// 超過と同じ文言の [`TsumugiError`] 1 件で返す。
    pub fn compile(&self, source: &str) -> Result<CompiledScript, Vec<TsumugiError>> {
        if self.audit.as_ref().is_some_and(|a| a.rejects_reentry()) {
            return Err(vec![TsumugiError::internal(
                0,
                "監査 sink の callback の中から同じ Engine を使えません",
            )]);
        }
        let mut ledger = crate::budget::BudgetLedger::new(
            crate::embedding::CompileOptions::default().budget,
            crate::budget::CancellationToken::new(),
        );
        let result = Self::compile_with_ledger(source, &mut ledger);
        // 未 settle の予約が落ちた印があれば、parse の失敗を含むどの結果も `internal_control` の error 1 件に
        // する（§7 規則 7）。
        if let Some(error) = ledger
            .check_unsettled()
            .err()
            .map(|stop| crate::budget::control_stop_to_error(stop, 0, 0))
        {
            return Err(vec![error]);
        }
        result
    }

    fn compile_with_ledger(
        source: &str,
        ledger: &mut crate::budget::BudgetLedger,
    ) -> Result<CompiledScript, Vec<TsumugiError>> {
        let stop_to_errors = |stop| vec![crate::budget::control_stop_to_error(stop, 0, 0)];
        ledger
            .charge_source(source.len() as u64, crate::budget::ExecutionPhase::Compile)
            .map_err(stop_to_errors)?;
        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize();
        let mut parser = Parser::new(tokens);
        let program = parser.parse()?;
        ledger
            .charge_ast_nodes(
                crate::ast::count_ast_nodes(&program),
                crate::budget::ExecutionPhase::Compile,
            )
            .map_err(stop_to_errors)?;

        Ok(CompiledScript {
            program,
            // root source の生 UTF-8 byte 長（REV-015 Slice 2、source accounting）。
            source_bytes: source.len() as u64,
            // handle の Link フェーズが import を link するために保持する（capability-model §10）。
            source: source.into(),
        })
    }

    /// `CompiledScript` から実行 handle を作る（第9節、Created フェーズから開始）。
    ///
    /// import 解決（Link）を含めて同じ handle で進める入口である。[`ExecutionHandle::poll`] が
    /// 最初の呼び出しで Link と実行を進める。
    ///
    /// # 協調スケジューラ（REV-015 Slice 5、設計 §4.1）
    ///
    /// handle 生成前に [`SchedulerShared::admit`](crate::scheduler::SchedulerShared::admit) で
    /// slot を 1 個予約する（phase は [`AdmissionPhase::Created`]）。active 上限に空きがあれば
    /// active slot を得て `Created` から、満杯なら queue slot を得て
    /// `Yielded(AdmissionQueued { resume_to: Created })` から始まる。active/queue 共に満杯なら
    /// [`StartError::Backpressure`] を返し、**handle を作らず context の `&mut` 借用も発生しない**。
    ///
    /// 仕様 §9.1 の `link_options: LinkOptions` 引数は capability/import 制御（Phase 2）に属し
    /// 現行コードに無いため本 Slice では据え置き、引数は追加しない。`&CompiledScript` を保持し
    /// 初回 poll の `begin_execution` で Link する（`Result` 化のみ行う。設計 §4.1）。
    pub fn create_execution<'e, 's, 'c>(
        &'e self,
        script: &'s CompiledScript,
        context: &'c mut ExecutionContext,
        request: ExecutionRequest,
    ) -> Result<ExecutionHandle<'e, 's, 'c>, StartError> {
        self.check_audit_start(&request)?;
        // admit を context 借用より前に呼ぶ（backpressure => handle 無し・context 不変、AC-1）。
        let slot = self.shared.admit(AdmissionPhase::Created)?;
        self.attach_audit(Self::new_handle(
            Arc::clone(&self.shared),
            slot,
            AdmissionPhase::Created,
            script,
            context,
            request,
        ))
    }

    /// `CompiledScript` から Linked フェーズ開始相当の実行 handle を作る（第9節）。
    ///
    /// 仕様の `Engine::start(&LinkedScript, ...)` に対応する互換入口。本 Slice では
    /// `LinkedScript` 型を導入せず `CompiledScript` を受け取り、poll 時に Link を行う
    /// （`Result` 化のみ、設計 §4.1）。active なら公開状態は [`ExecutionState::Linked`] から、
    /// queue なら `Yielded(AdmissionQueued { resume_to: Linked })` から始まる。
    pub fn start<'e, 's, 'c>(
        &'e self,
        script: &'s CompiledScript,
        context: &'c mut ExecutionContext,
        request: ExecutionRequest,
    ) -> Result<ExecutionHandle<'e, 's, 'c>, StartError> {
        self.check_audit_start(&request)?;
        let slot = self.shared.admit(AdmissionPhase::Linked)?;
        self.attach_audit(Self::new_handle(
            Arc::clone(&self.shared),
            slot,
            AdmissionPhase::Linked,
            script,
            context,
            request,
        ))
    }

    /// admit 済み slot から handle を組み立てる（設計 §4.1）。queue slot なら初期状態は
    /// `Yielded(AdmissionQueued { resume_to })`、active slot なら `resume_to` 相当の
    /// `Created` / `Linked`。
    fn new_handle<'e, 's, 'c>(
        shared: Arc<SchedulerShared>,
        slot: AdmissionSlot,
        resume_to: AdmissionPhase,
        script: &'s CompiledScript,
        context: &'c mut ExecutionContext,
        request: ExecutionRequest,
    ) -> ExecutionHandle<'e, 's, 'c> {
        let slot_id = slot.slot_id();
        let slot_state = slot.slot_state_arc();
        let state = if slot.is_active() {
            match resume_to {
                AdmissionPhase::Created => ExecutionState::Created,
                AdmissionPhase::Linked => ExecutionState::Linked,
            }
        } else {
            ExecutionState::Yielded(YieldReason::AdmissionQueued { resume_to })
        };
        ExecutionHandle {
            script,
            context,
            request,
            state,
            outcome: None,
            repl_submission: false,
            started: false,
            audit: None,
            shared,
            slot_id,
            slot_state,
            waker: None,
            pending_ticket: None,
            run_turn_registered: false,
            run_turn_removed_by_pause: false,
            _engine: PhantomData,
            _not_send: PhantomData,
            slot,
        }
    }

    /// スクリプトを実行コンテキスト内で同期的に実行する。
    ///
    /// 第9節の handle を terminal まで poll する互換 wrapper である（REV-015 Slice 3 PR-a）。
    /// 戻り値契約は従来どおり: 正常完了なら [`ExecutionOutcome::Completed`]、失敗なら
    /// その [`TsumugiError`] を `Err` で返す。構造化 terminal（`RuntimeError` /
    /// `LinkError` の `usage` 付き）は [`ExecutionHandle::poll`] で観測できる。
    /// `Err` を返したときは、context の language-state を execution 開始時点へ戻す（§10）。
    ///
    /// `ExecutionContext` はスレッド局所の評価状態を保持するため、十分なスタックを
    /// 持つ同一スレッド内で生成・利用する。CLI はツリーウォークの再帰評価のために
    /// 8 MiB の実行スレッドを使う。
    pub fn execute(
        &self,
        script: &CompiledScript,
        context: &mut ExecutionContext,
    ) -> Result<ExecutionOutcome, TsumugiError> {
        let request = ExecutionRequest::new();
        // 単一 execution・既定 limits では admit が必ず成功する（active=0<max）。防御的に
        // Backpressure を従来互換の internal error へ写し、Ok(Completed)/Err 契約を保つ（設計 §4.1）。
        let mut handle = self
            .create_execution(script, context, request)
            .map_err(Self::start_error_to_tsumugi_error)?;
        Self::drive_to_outcome(&mut handle)
    }

    /// REPL の1入力をトランザクションとして実行する（AUD-024）。
    ///
    /// 未捕捉ランタイムエラーで終了した入力は、その入力が変更した全 language-state を
    /// 入力開始時点へ巻き戻す。正常完了と catch されて完了した入力は commit する。
    /// stdout やファイル書き込みなどの外部効果は巻き戻さない。
    ///
    /// handle を terminal まで poll する互換 wrapper である。transaction は handle 経路の
    /// すべての execution が張るので [`Self::execute`] と同じで、違いは Link の失敗も
    /// `RuntimeError` の terminal にする点だけである。
    pub fn execute_repl_submission(
        &self,
        script: &CompiledScript,
        context: &mut ExecutionContext,
    ) -> Result<ExecutionOutcome, TsumugiError> {
        let request = ExecutionRequest::new();
        let mut handle = self
            .create_execution(script, context, request)
            .map_err(Self::start_error_to_tsumugi_error)?;
        handle.repl_submission = true;
        Self::drive_to_outcome(&mut handle)
    }

    /// 同期 wrapper 用に [`StartError`] を従来互換の [`TsumugiError`] へ写す（設計 §4.1）。
    ///
    /// 同期経路（単一 execution・既定 limits）は構造的に backpressure に到達しないが、防御的に
    /// internal error へ写して `Ok(Completed)` / `Err` の戻り値契約を保つ。
    fn start_error_to_tsumugi_error(error: StartError) -> TsumugiError {
        TsumugiError::internal(0, format!("実行の受理に失敗しました: {error:?}"))
    }

    /// handle を terminal まで poll し、従来互換の `Result` へ写す。
    fn drive_to_outcome(
        handle: &mut ExecutionHandle<'_, '_, '_>,
    ) -> Result<ExecutionOutcome, TsumugiError> {
        loop {
            match handle.poll(PollSlice::default()) {
                // poll は非 terminal state からは Terminal か Yielded を返す。PR-a の
                // poll は 1 回で terminal へ到達するが、将来 slice fuel で Yielded が
                // 返っても terminal まで駆動できるよう loop で回す。
                Ok(PollResult::Terminal { outcome, .. }) => {
                    return match outcome {
                        ExecutionOutcome::Completed => Ok(ExecutionOutcome::Completed),
                        ExecutionOutcome::RuntimeError { error }
                        | ExecutionOutcome::LinkError { error } => Err(error),
                        // cancel / deadline は既定の同期経路（`execute`）では起きない
                        // （token 未 cancel・clock 未注入）が、防御的に従来互換の Err へ写す。
                        // 構造化 terminal は `poll` で `ExecutionOutcome::Cancelled` /
                        // `DeadlineExceeded` として観測する。
                        ExecutionOutcome::Cancelled => Err(TsumugiError::cancelled(0)),
                        ExecutionOutcome::DeadlineExceeded => {
                            Err(TsumugiError::deadline_exceeded(0))
                        }
                        // sink を持つ Engine の同期経路は handle を作る前に拒否する。
                        ExecutionOutcome::AuditFailure { error } => Err(TsumugiError::internal(
                            0,
                            format!("監査に失敗しました: {error:?}"),
                        )),
                    };
                }
                Ok(PollResult::Yielded { .. }) | Ok(PollResult::Paused { .. }) => continue,
                // terminal 後の poll などの handle 誤用は internal error として surface する。
                Err(handle_error) => {
                    return Err(TsumugiError::internal(
                        0,
                        format!("実行 handle の誤用: {handle_error:?}"),
                    ));
                }
            }
        }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

/// パース済みで、実行可能な Tsumugi スクリプト。
pub struct CompiledScript {
    program: Program,
    /// root source の生 UTF-8 byte 長（REV-015 Slice 2 の source accounting）。
    source_bytes: u64,
    /// root source 本文。handle の初回 poll の Link フェーズが、context の `module_resolver` で
    /// import を link するために使う（capability-model §10、import が無ければ読まない）。
    source: Arc<str>,
}

/// 実行間で維持する Tsumugi の状態。
///
/// 同じコンテキストを再利用すると、変数、関数、import の解決状態を保持する。
///
/// # スレッドとスタック
///
/// 内部の評価状態は `Send` ではないため、コンテキストを別スレッドへ移動できない。
/// `Engine::execute` は caller のスレッドで再帰的に評価するため、埋め込み先は必要な
/// スタック容量を確保したスレッド内でコンテキストを生成・利用する。
pub struct ExecutionContext {
    evaluator: Evaluator,
}

impl ExecutionContext {
    /// 新しい実行コンテキストを作成する。
    pub fn new() -> Self {
        Self {
            evaluator: Evaluator::new(),
        }
    }

    /// deadline clock を注入した実行コンテキストを作成する（REV-015 Slice 5、設計 §4.6）。
    ///
    /// alpha facade で admission queue 待ち・host 待ち中の deadline を機能させる唯一の clock
    /// 注入経路。`checkpoint_deadline` は注入 clock を基準に判定し、clock 未注入（既存
    /// [`Self::new`]）なら no-op のまま（NFR-1、観測挙動不変）。clock の domain は台帳の
    /// `BudgetConfig.deadline` と一致する必要があり、別 domain の clock は
    /// [`crate::budget::ConfigError::ForeignClock`] を [`StartError::Config`] として返す。
    pub fn new_with_clock(
        clock: std::sync::Arc<dyn crate::budget::MonotonicClock>,
    ) -> Result<Self, StartError> {
        let mut evaluator = Evaluator::new();
        evaluator
            .validate_budget_against(clock.as_ref())
            .map_err(StartError::Config)?;
        evaluator.set_deadline_clock(clock);
        Ok(Self { evaluator })
    }

    /// スクリプトファイルの完全なパスを設定する。
    ///
    /// import は link が確かめた graph からだけ展開する（capability-model §10）ので、この値は
    /// import の解決に使われない（相対 import の基準は resolver の mount が決める）。公開 API の
    /// 互換のために引数を受け取るだけで、何も保持しない。
    pub fn set_script_path(&mut self, path: impl AsRef<Path>) {
        let _ = path;
    }

    /// `args()` が返すスクリプト引数の snapshot を設定する（AUD-018）。
    ///
    /// process argv ではなく実行 context に属し、CLI や埋め込み host が実行単位で注入する。
    pub fn set_script_args(&mut self, args: Vec<String>) {
        self.evaluator.set_script_args(args);
    }

    /// 直前の実行が `exit(code)` で終了していれば、その終了コードを取り出す（C7、REV-023）。
    ///
    /// alpha facade は `execute` の `Err` に終了コードを載せられないため、`exit()` terminal の
    /// あとに本メソッドで code を読む。CLI がこの code で process を終了する。
    pub fn take_pending_exit(&mut self) -> Option<u8> {
        self.evaluator.take_pending_exit()
    }

    /// REPL の次の入力を実行する前にステップ予算をリセットする。
    pub fn reset_step_budget(&mut self) {
        self.evaluator.reset_step_budget();
    }

    /// 現在の予算使用量 snapshot を返す（REV-015 Slice 3 PR-a、第9節 `BudgetUsage`）。
    pub fn budget_usage(&self) -> BudgetUsage {
        self.evaluator.budget_usage()
    }

    /// この実行に付与する capability 集合を設定する（Phase 2 C1〜）。
    ///
    /// 既定は ambient 互換 set（`ProcessExit` を grant）。cooperative / 同期 host function を
    /// 呼ぶには、その `HostFunction` authority を grant した frozen set をここで注入する。
    pub fn set_capabilities(&mut self, capabilities: crate::capability::CapabilitySet) {
        self.evaluator.set_capabilities(capabilities);
    }

    /// この実行の host function registry を設定する（Phase 2 C8 / REV-015 Slice 5）。
    ///
    /// cooperative（ブロックしない）host function の登録も含む（設計 §4.4、opt-in、§7）。
    /// registry を設定しなければ cooperative path は一切起きない。
    pub fn set_host_registry(
        &mut self,
        registry: std::sync::Arc<crate::host_function::HostFunctionRegistry>,
    ) {
        self.evaluator.set_host_registry(registry);
    }
}

impl Default for ExecutionContext {
    fn default() -> Self {
        Self::new()
    }
}

/// 1 回の実行に対する不変の設定（第3節 `ExecutionRequest`）。
///
/// PR-a では budget は `ExecutionContext` 内の評価器が既に保持する `BudgetConfig`
/// （legacy 環境変数由来）を使うため、本型は最小の骨格に留める。仕様の
/// `capabilities` / `arguments` / `budget` / `cancellation` は持たない。
#[derive(Debug, Clone, Default)]
pub struct ExecutionRequest {
    /// 監査 event の相関 ID（determinism-and-audit §7.1）。sink を持つ Engine では必須。
    execution_id: Option<ExecutionId>,
}

impl ExecutionRequest {
    /// 既定の実行リクエストを作る。
    pub fn new() -> Self {
        Self::default()
    }

    /// 監査 event の相関に使う execution ID を設定する。
    ///
    /// [`Engine::with_audit_sink`] の Engine では必須で、sink の無い Engine では使わない。
    pub fn with_execution_id(mut self, execution_id: ExecutionId) -> Self {
        self.execution_id = Some(execution_id);
        self
    }
}

/// 1 回の `poll` で実行を許可する量（第9節 `PollSlice`）。
///
/// PR-a では slice fuel を消費しない（poll は 1 回で terminal へ到達する）。`max_fuel`
/// の骨格だけを公開し、slice fuel の実効化は PR-d で行う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PollSlice {
    /// この slice で消費を許す論理 fuel 量（第4.2節。既定 10,000）。PR-a では未使用。
    pub max_fuel: u64,
}

impl Default for PollSlice {
    fn default() -> Self {
        Self { max_fuel: 10_000 }
    }
}

/// 実行 handle の公開状態（第9節 `ExecutionState`）。
///
/// PR-a で観測され得るのは `Created` / `Linked` / `Ready` / `Running` / `Terminal`。
/// `Yielded` / `Paused` は骨格として型に含めるが、PR-a の `poll` は返さない（slice fuel
/// の yield は PR-d、pause は Slice 4）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionState {
    Created,
    Linked,
    Ready,
    Running,
    Yielded(YieldReason),
    Paused(PausedState),
    Terminal,
}

/// yield の理由（第9節 `YieldReason`）。
///
/// `SliceFuelExhausted`（REV-015 Slice 3 で実効化）と `ExplicitYield` に加え、Slice 5 で
/// `AdmissionQueued`（admission queue 待ち）・`HostCallPending`（cooperative host-call 待ち）・
/// `SchedulerPreempted`（run-turn で非 head）を配線する。
///
/// `AuditBackpressure`（仕様 §9 / §10.2）は Phase 6 B-1 で追加した: audit sink が batch を
/// `Pending` にしたとき execution を実際に `Yielded(AuditBackpressure)` へ遷移させ、ack で
/// resume する。[`ExecutionHandle::poll`] がこれを返すのは [`Engine::with_audit_sink`] の Engine
/// だけである（`docs/determinism-and-audit.md` §10）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YieldReason {
    /// admission queue で active slot の空きを待っている（Slice 5、設計 §4.1/§4.6）。
    ///
    /// この yield の間は link を含む semantic work を一切行わない。active slot が空いて FIFO
    /// 先頭へ昇格すると `resume_to` の [`AdmissionPhase`]（`Created` / `Linked`）へ戻る。
    AdmissionQueued { resume_to: AdmissionPhase },
    /// slice fuel を使い切った（第4.2節）。REV-015 Slice 3 PR-d で実効化。
    SliceFuelExhausted,
    /// cooperative host-call が `Pending` を返し結果を待っている（Slice 5、設計 §4.4/§4.7）。
    ///
    /// この yield の間は run-turn FIFO から外れ、ticket へ 1 個の
    /// [`ExecutionWaker`](crate::host_pending::ExecutionWaker) を登録して待つ。adapter executor が
    /// 結果を ticket へ格納して wake すると、次 poll が `try_take_value` で取り出し resume する
    /// （continuation は作成 thread の poll でだけ進む、INV-7）。`call_id` は host-call の識別子。
    HostCallPending { call_id: u64 },
    /// script / host による明示 yield。
    ///
    /// pause/resume の状態機械は Slice 4 (D) で実効化済みだが、この `ExplicitYield` を
    /// 生成する trigger は未配線。script 側に `yield` 構文が無く、surface の追加は言語機能
    /// 拡張になるため据え置く（enum variant だけ用意する）。host からの協調停止は現状
    /// [`ExecutionHandle::pause`] で表現する。
    ExplicitYield,
    /// run-turn FIFO で先頭でないため semantic work をせず譲った（Slice 5、設計 §4.3）。
    ///
    /// これは [`PollResult`] の **reason としてのみ** 返り、この返却自体は `self.state` を遷移させ
    /// ない（Finding 4）。非 head poll は元の `Ready` / `Yielded(..)` を保ったまま、戻り値だけ
    /// `SchedulerPreempted` になる。ただし `Yielded(HostCallPending)` の handle が host call の完了を
    /// 受け取った poll では、step 4 で先に `Ready` へ遷移しており、非 head なら `Ready` のまま
    /// `SchedulerPreempted` を返す。run-turn 内の自分の位置も変えない（FR-3）。
    SchedulerPreempted,
    /// audit sink が batch を `Pending` にしたため execution が停止している（§10.2、Phase 6 B-1）。
    ///
    /// sink の `AuditSubmit::Pending` のほか、audit drain queue が上限に達したときもこの理由で
    /// yield する。ack が ticket へ格納されると handle の waker が鳴り、次の poll で resume する
    /// （再送はしない）。待つ ack の無い queue 上限の yield では、返す前に waker を 1 回鳴らす。
    /// deadline/cancel は待ちの間も poll が監視し、ack の無いまま待ちを終えたら
    /// [`ExecutionOutcome::AuditFailure`]（`BackpressureDeadline`）の terminal になる（§10.2）。
    AuditBackpressure,
}

/// pause の理由（第9節 `PauseReason`）。PR-a では返さない骨格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseReason {
    /// host の明示要求による pause（Slice 4 で実効化）。
    HostRequested,
}

/// pause 中の状態（第9節 `PausedState`）。PR-a では返さない骨格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausedState {
    pub reason: PauseReason,
    pub resume_to: ResumeState,
}

/// pause から戻る先の状態（第9節 `ResumeState`）。PR-a では返さない骨格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeState {
    Created,
    Linked,
    Ready,
    Yielded(YieldReason),
}

/// `poll` の結果（第9節 `PollResult`）。
#[derive(Debug, Clone, PartialEq)]
pub enum PollResult {
    /// 非 terminal の協調停止。PR-a では返さない（PR-d 以降）。
    Yielded {
        reason: YieldReason,
        usage: BudgetUsage,
    },
    /// host 要求による pause。PR-a では返さない（Slice 4）。
    Paused {
        state: PausedState,
        usage: BudgetUsage,
    },
    /// terminal 到達。outcome と最終 usage を公開する。
    Terminal {
        outcome: ExecutionOutcome,
        usage: BudgetUsage,
    },
}

/// handle 操作の誤用エラー（第9節 `HandleError`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandleError {
    /// 作成スレッド以外からの操作（PR-a では `!Send` により型で防ぐ骨格）。
    WrongThread,
    /// その状態では不正な操作。
    InvalidState {
        operation: &'static str,
        state: ExecutionState,
    },
    /// terminal 後の操作。
    Terminal,
}

/// スクリプト実行の terminal payload（第9節 `ExecutionOutcome`）。
///
/// 到達し得るのは、正常完了 `Completed`、実行中失敗 `RuntimeError`、Link 中失敗
/// `LinkError`、協調停止 `Cancelled`、deadline 超過 `DeadlineExceeded` と、sink を持つ Engine の
/// 監査の失敗 `AuditFailure` の 6 種。`Cancelled` /
/// `DeadlineExceeded` は catch 不能 terminal 信号（REV-015 Slice 4）で、tree evaluator が
/// [`crate::error::ErrorKind::Cancelled`] / [`crate::error::ErrorKind::DeadlineExceeded`] を
/// surface したときに [`ExecutionHandle::poll`] がこの専用 variant へ写す（`RuntimeError` に
/// 埋もれさせない）。仕様の他の terminal（`Exited` は REV-023、`Denied` / `HostError` /
/// `BudgetExceeded` などは Slice 5・Phase 2）は対応機構が入る後続 PR で追加する。予算超過
/// （limit 系）は現状 `RuntimeError` に含まれる。
///
/// 最終 `BudgetUsage` は [`PollResult::Terminal`] の `usage` field で観測する。terminal
/// 理由（outcome）と usage を二重に持たせないため、本 enum の error 変種は `error` だけを
/// 保持する（§1.1「state と outcome で terminal 理由を二重定義しない」に倣う）。
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionOutcome {
    /// スクリプトが最後まで実行された。
    Completed,
    /// スクリプト実行中に未捕捉エラーで終了した（予算超過を含む）。
    RuntimeError { error: TsumugiError },
    /// 最初の文を実行する前の Link フェーズ（import 解決・source/heap 課金）で失敗した。
    LinkError { error: TsumugiError },
    /// host が [`ExecutionHandle::cancellation_token`] で要求した協調的 cancel で停止した
    /// （REV-015 Slice 4、§8）。language-state は実行開始時点へ rollback 済み（§10 規則3）。
    Cancelled,
    /// 実行 deadline を超過して停止した（REV-015 Slice 4、§7 / §8）。
    /// language-state は実行開始時点へ rollback 済み（§10 規則3）。
    DeadlineExceeded,
    /// 監査が失敗したため fail-closed で終了した（determinism-and-audit §10.1）。
    ///
    /// script の結果によらず成功として扱わない。language-state は rollback するが、script が完了した
    /// 後の配送の失敗では commit 済みで戻らない。
    AuditFailure { error: AuditFailure },
}

/// 実行を進める handle（第9節 `ExecutionHandle`）。
///
/// 公開 handle は `!Send + !Sync` で、作成したスレッド上からだけ操作する（第9.1節）。
/// PR-a の `poll` は初回に評価器を terminal まで回し、以降の非 poll 操作
/// （`pause` / `resume`）は骨格として `HandleError` を返す。
pub struct ExecutionHandle<'engine, 'script, 'context> {
    script: &'script CompiledScript,
    context: &'context mut ExecutionContext,
    #[allow(dead_code)]
    request: ExecutionRequest,
    /// 監査の状態（sink を持つ Engine の handle だけ）。
    audit: Option<Box<HandleAudit>>,
    state: ExecutionState,
    outcome: Option<ExecutionOutcome>,
    /// REPL の 1 入力（[`Engine::execute_repl_submission`]）か。true なら Link の失敗も
    /// `RuntimeError` の terminal にする（REPL の約束）。language-state の transaction は
    /// この flag と関係なく、handle 経路のすべての execution が張る（§10、AUD-024）。
    repl_submission: bool,
    /// 実行セッションを開始済みか（REV-015 Slice 3 PR-d-2）。初回 poll で `begin_execution`
    /// を呼んで true にし、以降の poll は `run_slice` で resume する。
    started: bool,
    /// Engine 全体で共有する協調制御層（Slice 5、設計 §4.1）。run-turn 登録・head 判定・
    /// AdmissionQueued 昇格の観測に使う。`Arc<SchedulerShared>` は `Send + Sync` だが、handle
    /// 全体は `_not_send` により `!Send + !Sync` のまま。
    shared: Arc<SchedulerShared>,
    /// この execution の slot id（run-turn / admission の識別子）。
    slot_id: ExecutionSlotId,
    /// 昇格通知を poll 時に lock なしで読む read-only ミラー（設計 §4.1/§4.3）。
    slot_state: Arc<SlotState>,
    /// host/ticket 完了・cancel・deadline が state を ready にしたときに鳴らす waker
    /// （REV-015 Slice 5、設計 §4.5）。[`Self::set_waker`] で設定し、host-call pending 進入時に
    /// ticket へ、取得時に `CancellationToken` へ登録する。別 thread から invoke してよい唯一の
    /// handle 由来 handle（`Send + Sync`）。
    waker: Option<ExecutionWaker>,
    /// host-call pending 中のみ `Some` となる型消去 ticket（設計 §4.4/§4.8）。
    ///
    /// `run_slice` が `YieldedHostCall` を返した直後に `evaluator.take_pending_ticket()` から
    /// 移送する（§4.3 step 6）。以後の poll で `try_take_value()` を駆動し、cancel/deadline/drop
    /// 時は `cancel()` で遅着結果を破棄する（§4.6/§4.8）。
    pending_ticket: Option<TicketErased>,
    /// run-turn FIFO へ push 済みか（設計 §4.3 step 5）。
    ///
    /// `pause` は登録済みの handle を run-turn から外してこれを `false` に戻し、`resume` は
    /// 外した handle だけを末尾へ戻す（§9.2/§12.1。他の handle の poll を止めない）。
    run_turn_registered: bool,
    /// `pause` が run-turn から外した handle か。`resume` で末尾へ戻す対象を決める。
    run_turn_removed_by_pause: bool,
    _engine: PhantomData<&'engine Engine>,
    /// `!Send + !Sync` を保証する（第9.1節）。別スレッドへ move させない。
    _not_send: PhantomData<*const ()>,
    /// handle が所有する admission slot の RAII トークン（設計 §4.1/§4.8）。
    ///
    /// Terminal に達した時点で `finish_terminal` が [`AdmissionSlot::release`] で 1 回だけ解放する
    /// （§9.2 `Terminal`）。非 terminal の handle は **末尾 field** の drop で解放する: Rust は
    /// field を宣言順に drop するため、[`Drop`] 本体（§4.8 step 1-4）の後にこの field の drop で
    /// slot が解放される（step 5、§4.1 INV-2）。Terminal 後の drop の解放は Released 判定で no-op。
    slot: AdmissionSlot,
}

impl ExecutionHandle<'_, '_, '_> {
    /// 現在の公開状態を返す。
    pub fn state(&self) -> ExecutionState {
        self.state.clone()
    }

    /// 現在の予算使用量 snapshot を返す。
    pub fn usage(&self) -> BudgetUsage {
        self.context.budget_usage()
    }

    /// terminal に到達済みなら outcome を返す。
    pub fn outcome(&self) -> Option<&ExecutionOutcome> {
        self.outcome.as_ref()
    }

    /// この実行の協調的 cancel token の clone を返す（第9.1節、REV-015 Slice 4）。
    ///
    /// 返る [`CancellationToken`](crate::budget::CancellationToken) は `Arc<AtomicBool>` の
    /// clone で `Send + Sync`。host はこれを別スレッドで保持し、`cancel()` を呼ぶことで実行中
    /// の handle を協調的に停止できる（§8）。cancel は各 fuel charge 前と文/反復境界の
    /// checkpoint で観測され、次の [`Self::poll`] が [`ExecutionState::Terminal`] へ遷移して
    /// [`ExecutionOutcome::Cancelled`] を返す。既に terminal へ到達した後の cancel は outcome を
    /// 変えない（§8「commit 後の cancel は結果を変えない」）。別スレッドへ公開するのはこの
    /// token と waker だけで、continuation や context への参照は渡さない（§9.1）。
    pub fn cancellation_token(&self) -> crate::budget::CancellationToken {
        self.context.evaluator.cancellation_token()
    }

    /// 実行を 1 slice 進める（第9節 `poll`）。
    ///
    /// `Created` / `Linked` / `Ready` / `Yielded` から呼ぶと `Running` を経て、初回は link を
    /// 済ませてから最大 `slice.max_fuel` の fuel ぶん実行を進める（REV-015 Slice 3 PR-d-2、
    /// §4.2）。slice fuel を使い切ると [`PollResult::Yielded`]（`SliceFuelExhausted`）を返し、
    /// 評価器の永続 continuation に状態が残る。次の poll で続きから resume する。terminal に
    /// 達すると [`PollResult::Terminal`] を返す。terminal 後の poll は [`HandleError::Terminal`]。
    ///
    /// sink を持つ Engine では、区切りごとに監査 event を配送し、sink の ack を待つ間は
    /// [`YieldReason::AuditBackpressure`] を返す（determinism-and-audit §10）。
    pub fn poll(&mut self, slice: PollSlice) -> Result<PollResult, HandleError> {
        self.reject_sink_reentry("poll")?;
        // (1) terminal guard / (2) paused guard（設計 §4.3）。
        match &self.state {
            ExecutionState::Terminal => return Err(HandleError::Terminal),
            ExecutionState::Paused(_) => {
                return Err(HandleError::InvalidState {
                    operation: "poll",
                    state: self.state.clone(),
                });
            }
            _ => {}
        }
        if self.audit.is_some() {
            return self.poll_audited(slice);
        }
        self.poll_step(slice)
    }

    /// [`Self::poll`] の step 3 以降。
    fn poll_step(&mut self, slice: PollSlice) -> Result<PollResult, HandleError> {
        // (3) AdmissionQueued: cancel/deadline checkpoint → 昇格確認（設計 §4.3 step 3）。
        if let ExecutionState::Yielded(YieldReason::AdmissionQueued { resume_to }) = self.state {
            // queue 待ち中の cancel/deadline を発火する（§4.6）。AdmissionQueued は
            // begin_execution 前・session 無しのため rollback 不要（§4.6）。
            if let Some(outcome) = self.checkpoint_terminal() {
                return Ok(self.finish_terminal(outcome));
            }
            // 昇格済みか（別 thread の release_active が SlotState を Active へ store したか）。
            if !self.slot_state.is_active() {
                // 未昇格: semantic work をせず AdmissionQueued を返す（FR-2）。
                let usage = self.context.budget_usage();
                return Ok(PollResult::Yielded {
                    reason: YieldReason::AdmissionQueued { resume_to },
                    usage,
                });
            }
            // 昇格済み: resume_to（Created/Linked）へ遷移して step 5 以降へ落とす。昇格直後は
            // まだ run-turn 未登録なので、step 5 の登録ロジックが push_back して head を待つ。
            // sink を持つ handle は、待ちの組の `Resumed` を link より前に積む（Q1=A）。
            self.close_scheduler_wait(SchedulerWait::Admission);
            self.state = match resume_to {
                AdmissionPhase::Created => ExecutionState::Created,
                AdmissionPhase::Linked => ExecutionState::Linked,
            };
        }

        // (4) HostCallPending: cancel/deadline checkpoint を try_take より先に発火（設計 §4.3
        // step 4 / §4.6 linearization）。
        if let ExecutionState::Yielded(YieldReason::HostCallPending { call_id }) = self.state {
            // checkpoint（cancel→deadline）を try_take より先に評価する（host response 対 cancel
            // の linearization、§4.6 Finding 8）。cancel/deadline なら ticket を cancel して遅着
            // response を破棄し、session を rollback（HostCallPending は begin_execution 済みで
            // session 有り、§4.6）してから terminal にする。
            if let Some(outcome) = self.checkpoint_terminal() {
                if let Some(ticket) = &self.pending_ticket {
                    ticket.cancel();
                }
                self.pending_ticket = None;
                self.context.evaluator.abort_session();
                self.shared.run_turn_remove(self.slot_id);
                self.run_turn_registered = false;
                return Ok(self.finish_terminal(outcome));
            }
            // cancel/deadline でなければ ticket の完了を確認する。
            let taken = self
                .pending_ticket
                .as_ref()
                .and_then(|ticket| ticket.try_take_value());
            match taken {
                // 未完了: semantic work せず HostCallPending を返す（work しない、§4.3 step 4）。
                None => {
                    let usage = self.context.budget_usage();
                    return Ok(PollResult::Yielded {
                        reason: YieldReason::HostCallPending { call_id },
                        usage,
                    });
                }
                // 完了: 結果を Evaluator の pending host-call 位置へ注入し resume 可能にする。
                Some(result) => {
                    if let Err(error) = self.context.evaluator.resume_host_call(call_id, result) {
                        // call_id 不整合などの内部不整合は catch 不能 terminal（§4.7）。
                        self.pending_ticket = None;
                        self.context.evaluator.abort_session();
                        self.shared.run_turn_remove(self.slot_id);
                        self.run_turn_registered = false;
                        return Ok(self.finish_terminal(ExecutionOutcome::RuntimeError { error }));
                    }
                    self.pending_ticket = None;
                    // 完了を受け取った handle は `Ready`（link 済みで run-turn queue にいる、
                    // §9.2）へ遷移させ、step 5 で queue 末尾へ登録する。非 head なら `Ready` の
                    // まま `SchedulerPreempted` を返し、以後の poll は step 3・4 に入らず step 5
                    // の head 判定へ進む。
                    self.state = ExecutionState::Ready;
                }
            }
        }

        // (5) run-turn 登録と head 判定（設計 §4.3 step 5）。
        if !self.run_turn_registered {
            self.shared.run_turn_push_back(self.slot_id);
            self.run_turn_registered = true;
        }
        if !self.shared.is_head(self.slot_id) {
            // 非 head: semantic work せず SchedulerPreempted を reason としてだけ返す。
            // self.state は遷移させない（Finding 4。host call の完了を受け取った handle は step 4 で
            // `Ready` になっており、`Ready` のまま残る）。run-turn 内の位置も変えない（FR-3）。
            let usage = self.context.budget_usage();
            return Ok(PollResult::Yielded {
                reason: YieldReason::SchedulerPreempted,
                usage,
            });
        }

        // sink を持つ handle は、非 head の待ちの組の `Resumed` を slice より前に積む（Q1=A）。
        self.close_scheduler_wait(SchedulerWait::Preempted);
        // (6) head 路: 1 slice 進める（設計 §4.3 step 6）。
        self.state = ExecutionState::Running;
        let poll = self.drive_one_slice(slice.max_fuel);
        let usage = self.context.budget_usage();
        match poll {
            // slice fuel を使い切って協調停止した（§4.2）。continuation は評価器の永続 frame
            // stack に残り、run-turn 先頭を末尾へ回して（§12.1 規則 2/3）次 poll で resume する。
            SlicePoll::YieldedSliceFuel => {
                self.shared.run_turn_rotate(self.slot_id);
                self.state = ExecutionState::Yielded(YieldReason::SliceFuelExhausted);
                Ok(PollResult::Yielded {
                    reason: YieldReason::SliceFuelExhausted,
                    usage,
                })
            }
            // audit drain queue が上限に達した。slice 境界の通常 yield と同じく末尾へ回す。
            SlicePoll::YieldedAuditQueue => {
                self.shared.run_turn_rotate(self.slot_id);
                self.state = ExecutionState::Yielded(YieldReason::AuditBackpressure);
                Ok(PollResult::Yielded {
                    reason: YieldReason::AuditBackpressure,
                    usage,
                })
            }
            // cooperative host-call が Pending を返した（設計 §4.3 step 6 host-pending 分岐）。
            // ticket を評価器から移送して handle が保持し、handle の waker を ticket へ登録する。
            // run-turn から外して run_turn_registered=false に戻す（再 Ready は waker 後の次 poll
            // で step 5 が末尾へ再登録する）。
            SlicePoll::YieldedHostCall { call_id } => {
                // 評価器が保持する TicketErased を handle 側へ移す（Finding 3、§4.7）。
                if let Some(ticket) = self.context.evaluator.take_pending_ticket() {
                    // waker が設定済みなら ticket へ登録する（host 完了時に handle を wake、§4.5）。
                    if let Some(waker) = &self.waker {
                        ticket.register_waker(waker);
                    }
                    self.pending_ticket = Some(ticket);
                }
                self.shared.run_turn_remove(self.slot_id);
                self.run_turn_registered = false;
                self.state = ExecutionState::Yielded(YieldReason::HostCallPending { call_id });
                Ok(PollResult::Yielded {
                    reason: YieldReason::HostCallPending { call_id },
                    usage,
                })
            }
            // 明示 yield（本 Slice では未 trigger、§4.7）。通常 yield と同じ扱いで run-turn rotate。
            // SchedulerPreempted にはしない（preempt は非 head poll の reason、Finding 4）。
            SlicePoll::YieldedExplicit => {
                self.shared.run_turn_rotate(self.slot_id);
                self.state = ExecutionState::Yielded(YieldReason::ExplicitYield);
                Ok(PollResult::Yielded {
                    reason: YieldReason::ExplicitYield,
                    usage,
                })
            }
            SlicePoll::Terminal(outcome) => {
                // terminal は 1 回だけセットする（§8 / §15.3）。handle は !Send + !Sync で
                // 単一スレッド運用のため、cancel（別スレッドが token を立てるだけ）と正常
                // 完了の決着は必ずこの poll 内で単一スレッド的に行われる。ここで state を
                // Terminal にすると、以後の poll / pause / resume は先頭の
                // `ExecutionState::Terminal` 分岐で `HandleError::Terminal` になり、後から
                // 到達した cancel は outcome を変えない。
                self.shared.run_turn_remove(self.slot_id);
                Ok(self.finish_terminal(outcome))
            }
        }
    }

    /// handle の wake handle を設定する（REV-015 Slice 5、設計 §4.5）。
    ///
    /// `Some(w)` で以前の waker を置換し、`None` で解除する。host-call ticket 完了・cancel・
    /// deadline・admission 昇格が state を ready にしたときに、この waker を鳴らして host に
    /// 次 poll を促す。設定した waker は [`crate::budget::CancellationToken`] にも登録し、別 thread
    /// の `cancel()` が待機中の handle を wake できるようにする（§8/§4.5）。別 thread から許可する
    /// handle 由来の操作は cancel と waker invocation だけ（§9.1）。terminal state では
    /// [`HandleError::Terminal`]、それ以外（非 pending を含む）は no-op 成功。
    pub fn set_waker(&mut self, waker: Option<ExecutionWaker>) -> Result<(), HandleError> {
        self.reject_sink_reentry("set_waker")?;
        if self.state == ExecutionState::Terminal {
            return Err(HandleError::Terminal);
        }
        if let Some(audit) = &self.audit {
            audit.set_waker(waker.clone());
        }
        // cancel waker 連携: 設定した waker を cancel token へ登録する（解除時は登録しない）。
        if let Some(waker) = &waker {
            self.cancellation_token().register_waker(waker);
            // host-call pending 中に差し替えられた場合は、現在の ticket へも登録し直す（§4.5）。
            if let Some(ticket) = &self.pending_ticket {
                ticket.register_waker(waker);
            }
        }
        self.waker = waker;
        Ok(())
    }

    /// AdmissionQueued 中の cancel/deadline checkpoint（設計 §4.3 step 3 / §4.6）。
    ///
    /// cancel が立っていれば [`ExecutionOutcome::Cancelled`]、deadline 到達なら
    /// [`ExecutionOutcome::DeadlineExceeded`] を返す。どちらでもなければ `None`。clock 未注入の
    /// context では `checkpoint_deadline` は no-op（設計 §4.6、`ExecutionContext::new_with_clock`
    /// で clock を注入した場合のみ deadline 側が機能する）。
    fn checkpoint_terminal(&self) -> Option<ExecutionOutcome> {
        if self.context.evaluator.checkpoint_cancel().is_err() {
            return Some(ExecutionOutcome::Cancelled);
        }
        if self.context.evaluator.checkpoint_deadline().is_err() {
            return Some(ExecutionOutcome::DeadlineExceeded);
        }
        None
    }

    /// sink の callback の中からの handle の操作を拒否する（determinism-and-audit §10）。
    fn reject_sink_reentry(&self, operation: &'static str) -> Result<(), HandleError> {
        if self.audit.as_ref().is_some_and(|a| a.rejects_reentry()) {
            return Err(HandleError::InvalidState {
                operation,
                state: self.state.clone(),
            });
        }
        Ok(())
    }

    /// terminal state をセットして [`PollResult::Terminal`] を組み立てる（§8 / §15.3）。
    ///
    /// Terminal に達した時点で admission slot（active / queue）を 1 回だけ解放する（§9.2 `Terminal`、
    /// §12）。active の解放では同じ lock 下で queue 最古の handle が昇格する。outcome / usage を
    /// 読むために handle を保持しても後続の admission は塞がれない。drop 時の解放は
    /// `SlotState` の Released 判定で no-op になり二重解放しない。
    fn finish_terminal(&mut self, outcome: ExecutionOutcome) -> PollResult {
        // 未 settle の予約が落ちた印のある台帳は、どの outcome（待ちの cancel・deadline を含む）も
        // `internal_control` の error に置き換える（§7 規則 7、budget-reservation-settle）。監査の失敗は
        // 置き換えない。variant は Link フェーズを終える前なら `LinkError`（REPL の入力は `RuntimeError`）、
        // 後なら `RuntimeError`。2 度目の `finish_terminal` も印が残っているので同じ置き換えになる。
        let outcome = match self.context.evaluator.unsettled_error() {
            Some(error) if !matches!(outcome, ExecutionOutcome::AuditFailure { .. }) => {
                if !self.started && !self.repl_submission {
                    ExecutionOutcome::LinkError { error }
                } else {
                    ExecutionOutcome::RuntimeError { error }
                }
            }
            _ => outcome,
        };
        let usage = self.context.budget_usage();
        // 監査付きでは Terminal の配送が済んでから確定する（determinism-and-audit §10）。
        if self.audit.is_none() {
            self.settle_terminal(&outcome);
        }
        PollResult::Terminal { outcome, usage }
    }

    /// Terminal を確定し、admission slot を解放する。
    fn settle_terminal(&mut self, outcome: &ExecutionOutcome) {
        self.state = ExecutionState::Terminal;
        self.outcome = Some(outcome.clone());
        self.slot.release();
    }

    /// host 要求による pause（第9節、REV-015 Slice 4）。
    ///
    /// `Created` / `Linked` / `Ready` / `Yielded` でだけ成功し、直前の状態を
    /// [`PausedState::resume_to`] に保存して `Paused` へ遷移する（§9.2）。`Running` は
    /// poll 中の mutable borrow 内なので到達せず、`Paused` は二重 pause、`Terminal` は
    /// `HandleError::Terminal` になる。pause 中は評価器の永続 continuation（session /
    /// frame stack / transaction journal）を yield と同じくそのまま保持する。run-turn に
    /// 登録済みなら queue から外し（他の handle の poll を止めない）、resume まで戻らない
    /// （§9.2 / §9.3 / §11）。deadline は pause 中も進む（clock を止めない）。
    pub fn pause(&mut self) -> Result<(), HandleError> {
        self.reject_sink_reentry("pause")?;
        if self.state == ExecutionState::Terminal {
            return Err(HandleError::Terminal);
        }
        match Self::resume_target(&self.state) {
            Some(resume_to) => {
                self.state = ExecutionState::Paused(PausedState {
                    reason: PauseReason::HostRequested,
                    resume_to,
                });
                if self.run_turn_registered {
                    self.shared.run_turn_remove(self.slot_id);
                    self.run_turn_registered = false;
                    self.run_turn_removed_by_pause = true;
                }
                // sink を持つ handle は `Yielded(HostPaused)` を buffer に積む（sink は呼ばない）。
                self.record_audited_pause();
                Ok(())
            }
            None => Err(HandleError::InvalidState {
                operation: "pause",
                state: self.state.clone(),
            }),
        }
    }

    /// pause からの resume（第9節、REV-015 Slice 4）。
    ///
    /// `Paused` でだけ成功し、pause 前に保存した [`PausedState::resume_to`] の状態
    /// （`Created` / `Linked` / `Ready` / `Yielded`）へ戻す（§9.2）。その状態から
    /// 次の `poll` が continuation を resume する。pause で run-turn から外した handle は
    /// ここで queue の末尾へ戻す（§9.2 の `Ready`、§12.1 規則 1）。外していない handle は
    /// run-turn に触れず、次の `poll` の step 3〜5 で扱う。`Terminal` は `HandleError::Terminal`、
    /// それ以外の非 Paused は `InvalidState`。
    pub fn resume(&mut self) -> Result<(), HandleError> {
        self.reject_sink_reentry("resume")?;
        match &self.state {
            ExecutionState::Terminal => Err(HandleError::Terminal),
            ExecutionState::Paused(paused) => {
                self.state = match &paused.resume_to {
                    ResumeState::Created => ExecutionState::Created,
                    ResumeState::Linked => ExecutionState::Linked,
                    ResumeState::Ready => ExecutionState::Ready,
                    ResumeState::Yielded(reason) => ExecutionState::Yielded(reason.clone()),
                };
                if self.run_turn_removed_by_pause {
                    self.shared.run_turn_push_back(self.slot_id);
                    self.run_turn_registered = true;
                    self.run_turn_removed_by_pause = false;
                }
                // sink を持つ handle は `Resumed(HostPaused)` を buffer に積む（sink は呼ばない）。
                self.record_audited_resume();
                Ok(())
            }
            _ => Err(HandleError::InvalidState {
                operation: "resume",
                state: self.state.clone(),
            }),
        }
    }

    /// pause 可能な状態なら、pause 中に保存する [`ResumeState`] を返す（§9.2）。
    ///
    /// `Created` / `Linked` / `Ready` / `Yielded` だけが pause でき、その他（`Running` /
    /// `Paused` / `Terminal`）は `None`（pause 不可）。
    fn resume_target(state: &ExecutionState) -> Option<ResumeState> {
        match state {
            ExecutionState::Created => Some(ResumeState::Created),
            ExecutionState::Linked => Some(ResumeState::Linked),
            ExecutionState::Ready => Some(ResumeState::Ready),
            ExecutionState::Yielded(reason) => Some(ResumeState::Yielded(reason.clone())),
            ExecutionState::Running | ExecutionState::Paused(_) | ExecutionState::Terminal => None,
        }
    }

    /// 実行を 1 slice 進める（REV-015 Slice 3 PR-d-2 の poll コア）。
    ///
    /// 初回 poll では `begin_execution` で link と root frame push を済ませ、以降の poll は
    /// 評価器の永続 continuation を `run_slice` で resume する。slice fuel を使い切ると
    /// [`SlicePoll::Yielded`] を返し、terminal に達すると [`SlicePoll::Terminal`] を返す。
    fn drive_one_slice(&mut self, slice_fuel: u64) -> SlicePoll {
        let source_bytes = self.script.source_bytes;
        let repl_submission = self.repl_submission;
        if let Some(audit) = self.audit.as_mut() {
            audit.slice_ran = true;
        }
        if !self.started {
            // 初回 poll: link + Link フェーズ課金 + root frame push。まだ 1 文も実行しない。
            // handle 経路のすべての execution は transaction（submission journal を開始時点で
            // 張り、Completed / exit は commit、それ以外の terminal と drop は rollback。§10）。
            let program = &self.script.program;
            // import は context の `module_resolver` で link し、その graph から展開する
            // （resolver の呼び出しはこの Link フェーズだけ。Running 以降は 0 回、capability-model §10）。
            let graph = match link_graph(self.script, &self.context.evaluator, repl_submission) {
                Ok(graph) => graph,
                Err(outcome) => return SlicePoll::Terminal(outcome),
            };
            let begun = self.context.evaluator.begin_execution_from_graph(
                program,
                source_bytes,
                true,
                &graph,
            );
            if let Some(audit) = self.audit.as_mut() {
                audit.note_link(!matches!(begun, Err((RunPhase::Link, _))), graph.graph_hash);
            }
            match begun {
                Ok(()) => {
                    self.started = true;
                }
                Err((phase, error)) => {
                    // cancel / deadline は catch 不能 terminal 信号。Link フェーズの課金
                    // checkpoint（charge_link）で観測されても専用 terminal へ写す（§8）。
                    let outcome = match error.kind() {
                        Some(crate::error::ErrorKind::Cancelled) => ExecutionOutcome::Cancelled,
                        Some(crate::error::ErrorKind::DeadlineExceeded) => {
                            ExecutionOutcome::DeadlineExceeded
                        }
                        // それ以外の Link 失敗は terminal。REPL の入力は Link/Run を
                        // 区別せず RuntimeError。
                        _ if repl_submission => ExecutionOutcome::RuntimeError { error },
                        _ => match phase {
                            RunPhase::Link => ExecutionOutcome::LinkError { error },
                            RunPhase::Run => ExecutionOutcome::RuntimeError { error },
                        },
                    };
                    return SlicePoll::Terminal(outcome);
                }
            }
        }

        // 1 slice ぶん実行する。SliceOutcome を SlicePoll へ写す（REV-015 Slice 5、設計 §4.7）。
        match self.context.evaluator.run_slice(slice_fuel) {
            SliceOutcome::YieldedSliceFuel => SlicePoll::YieldedSliceFuel,
            SliceOutcome::YieldedHostCall { call_id } => SlicePoll::YieldedHostCall { call_id },
            SliceOutcome::YieldedExplicit => SlicePoll::YieldedExplicit,
            // audit drain queue 上限の yield（Phase 6 B-2）。計器を張る監査付きの handle でだけ起きる。
            SliceOutcome::YieldedAuditQueue => SlicePoll::YieldedAuditQueue,
            SliceOutcome::Terminal(Ok(())) => SlicePoll::Terminal(ExecutionOutcome::Completed),
            // 実行フェーズの失敗（transaction は commit/rollback を run_slice が済ませている）。
            // cancel / deadline は catch 不能 terminal 信号なので専用 outcome へ写し、
            // RuntimeError に埋もれさせない（REV-015 Slice 4、§8）。予算超過（limit 系）を
            // 含む他の未捕捉エラーは RuntimeError。
            SliceOutcome::Terminal(Err(error)) => {
                let outcome = match error.kind() {
                    Some(crate::error::ErrorKind::Cancelled) => ExecutionOutcome::Cancelled,
                    Some(crate::error::ErrorKind::DeadlineExceeded) => {
                        ExecutionOutcome::DeadlineExceeded
                    }
                    _ => ExecutionOutcome::RuntimeError { error },
                };
                SlicePoll::Terminal(outcome)
            }
        }
    }
}

/// handle の Link フェーズで import を link し、展開に使う graph を作る（capability-model §10）。
///
/// import が無ければ空の graph を返す（resolver は呼ばない）。import があれば、context に grant された
/// `module_resolver` で [`crate::embedding::Engine::link`] と同じ規則（cancel の観測 → resolver 未 grant は
/// resolver 呼び出し 0 回の `Denied` → graph の解決・UTF-8 検証・module 単体 compile）を通す。
/// 失敗は terminal outcome にして返し、1 文も実行しない。`BudgetExceeded` の、
/// 畳む前の resource は評価器に控える（監査の Terminal が使う）。
fn link_graph(
    script: &CompiledScript,
    evaluator: &Evaluator,
    repl_submission: bool,
) -> Result<crate::module::GraphModules, ExecutionOutcome> {
    use crate::embedding::{
        CompileOptions, Engine as EmbeddingEngine, ExecutionId, LinkRequest, Source, SourceId,
    };

    let fail = |error: TsumugiError| {
        // REPL の入力は Link/Run を区別せず RuntimeError。
        if repl_submission {
            ExecutionOutcome::RuntimeError { error }
        } else {
            ExecutionOutcome::LinkError { error }
        }
    };
    let internal = |detail: &str| fail(TsumugiError::internal(0, detail));

    let has_imports = script
        .program
        .iter()
        .any(|stmt| matches!(stmt, crate::ast::Stmt::Import { .. }));
    if !has_imports {
        return Ok(crate::module::GraphModules::default());
    }

    // link だけに使う（run は呼ばない）ので、crate 内専用の link 専用の構築で作る（audit-sink-required）。
    let engine = EmbeddingEngine::builder()
        .build_for_link()
        .map_err(|_| internal("import の link 用 Engine を作れません"))?;
    let source_id = SourceId::new("<script>").map_err(|_| internal("source 識別子が不正です"))?;
    let options = CompileOptions {
        retain_source: true,
        ..CompileOptions::default()
    };
    let compiled = engine
        .compile(Source::new(source_id, &script.source), &options)
        .map_err(|errors| {
            // 台帳の不整合（未 settle の予約）は panic と区別が付かない。固定文言の `internal_control` にする。
            if errors
                .diagnostics
                .iter()
                .any(|d| d.code == crate::embedding::CompileDiagnosticCode::InternalFault)
            {
                fail(internal_control_link_error())
            } else {
                internal("import の link 用の compile に失敗しました")
            }
        })?;
    let operation_id = ExecutionId::new(std::num::NonZeroU128::MIN);
    let request = LinkRequest::new(
        operation_id,
        evaluator.capabilities().clone(),
        evaluator.budget_config(),
    )
    .with_cancellation(evaluator.cancellation_token());
    let linked = engine.link(&compiled, request).map_err(|error| {
        if let crate::embedding::LinkError::BudgetExceeded(exceeded) = &error {
            evaluator.note_budget_resource(exceeded.resource);
        }
        link_failure_outcome(error, evaluator.budget_usage().committed.fuel, &fail)
    })?;
    let mut graph = linked
        .graph_modules(&script.program)
        .map_err(|_| internal("link が確かめた graph と import が合いません"))?;
    graph.graph_hash = Some(*linked.import_graph().graph_hash.as_bytes());
    Ok(graph)
}

/// link の失敗を handle の terminal outcome へ写す（execution-control §1.1）。
///
/// cancel / deadline は専用 terminal、それ以外は `fail`（`LinkError`、REPL の入力は `RuntimeError`）。
/// message に host path・specifier 原文を含めない（capability-model §8.5）。
fn link_failure_outcome(
    error: crate::embedding::LinkError,
    committed_fuel: u64,
    fail: &dyn Fn(TsumugiError) -> ExecutionOutcome,
) -> ExecutionOutcome {
    use crate::embedding::LinkError;
    use crate::stable_error::message_id;

    let import_error = |id, message: String| crate::module::import_error(0, id, message);
    let error = match error {
        LinkError::Cancelled => return ExecutionOutcome::Cancelled,
        LinkError::DeadlineExceeded => return ExecutionOutcome::DeadlineExceeded,
        LinkError::Denied(_) => TsumugiError::capability_denied(0, "module_resolver"),
        // `{code}` は host が作る検証済みの `HostErrorCode`（`/`・空白を含まず、host path・specifier を運ばない）。
        LinkError::Resolve(host) => import_error(
            message_id::IMPORT_UNREADABLE,
            format!(
                "import に失敗しました: モジュールを読み込めません: {}",
                host.code.as_str()
            ),
        ),
        // semantic-decisions §3.4 の「import先のparse失敗」のテンプレート。parse の診断は cause として
        // message の末尾に保持する（REV-020。先頭の診断を代表にする）。
        LinkError::InvalidModule {
            module,
            diagnostics,
        } => {
            let cause = diagnostics
                .diagnostics
                .first()
                .map(|d| match d.line {
                    Some(line) => format!(" ({line}行目: {})", d.safe_message),
                    None => format!(" ({})", d.safe_message),
                })
                .unwrap_or_default();
            import_error(
                message_id::IMPORT_SYNTAX,
                format!(
                    "import に失敗しました: モジュールの構文が不正です: {}{cause}",
                    module.as_str()
                ),
            )
        }
        LinkError::Cycle { chain } => {
            let chain: Vec<&str> = chain.iter().map(|id| id.as_str()).collect();
            import_error(
                message_id::IMPORT_CYCLE,
                format!(
                    "import に失敗しました: import が循環しています: {}",
                    chain.join(" -> ")
                ),
            )
        }
        LinkError::DepthExceeded { limit } => import_error(
            message_id::IMPORT_DEPTH,
            format!("import に失敗しました: import のネストが深すぎます (上限: {limit})"),
        ),
        // 予算超過は alpha の慣例どおり budget 系の error にする（超過した resource を保つ）。
        LinkError::BudgetExceeded(exceeded) => crate::budget::control_stop_to_error(
            crate::budget::ControlStop::BudgetExceeded(exceeded),
            committed_fuel,
            0,
        ),
        // 台帳の不整合（未 settle の予約）と panic。Debug 表記は出さず、固定文言の `internal_control` にする。
        LinkError::InternalFailure { .. } => internal_control_link_error(),
        other => TsumugiError::internal(0, format!("import の link に失敗しました: {other:?}")),
    };
    fail(error)
}

/// handle の import の link の内部障害の error（`internal_control`、固定文言）。
fn internal_control_link_error() -> TsumugiError {
    TsumugiError::internal_control(0, "import の link で内部障害が発生しました")
}

/// [`ExecutionHandle::drive_one_slice`] の結果（REV-015 Slice 3 PR-d-2 / Slice 5 §4.3/§4.7）。
enum SlicePoll {
    /// slice fuel を使い切って協調停止した。continuation は評価器に残る。
    YieldedSliceFuel,
    /// audit drain queue が上限に達して協調停止した（監査付きの handle だけ）。
    YieldedAuditQueue,
    /// cooperative host-call が `Pending` を返して停止した（Slice 5、設計 §4.4/§4.7）。
    YieldedHostCall { call_id: u64 },
    /// 明示 yield（本 Slice では未 trigger、設計 §4.7）。
    YieldedExplicit,
    /// terminal に達した。
    Terminal(ExecutionOutcome),
}

/// EMB-AT-04・EGL-AT-01（embedding-api §15。phase1-emb-gate-engine-lifecycle）: 同じ context の同時 start は
/// borrow で拒否される。handle は `&mut ExecutionContext` を保持するので、1 つ目の handle が生きている
/// 間に同じ context で 2 つ目を作ると E0499 で compile できない。
///
/// `compile_fail` の doctest と、1 つ目の handle を drop してから 2 つ目を作る通常の doctest を対にする。
/// 対があるので、`compile_fail` が型の不一致や名前の誤りではなく借用で落ちていることが分かる
/// （`src/audit.rs` の R-AT-07 と同じ形）。どちらの handle も poll しない。
///
/// ```compile_fail,E0499
/// // (1) compile_fail 版: h1 が生きている間に同じ context で 2 つ目を作る。
/// let engine = tsumugi::Engine::new();
/// let script = engine.compile("let a = 1").unwrap();
/// let mut context = tsumugi::ExecutionContext::new();
/// let h1 = engine
///     .create_execution(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// let h2 = engine
///     .start(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h1);
/// drop(h2);
/// ```
///
/// ```
/// // (2) 通常版: h1 を drop してから 2 つ目を作る。同じ形で compile・実行できる。
/// let engine = tsumugi::Engine::new();
/// let script = engine.compile("let a = 1").unwrap();
/// let mut context = tsumugi::ExecutionContext::new();
/// let h1 = engine
///     .create_execution(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h1);
/// let h2 = engine
///     .start(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h2);
/// ```
///
/// ```compile_fail,E0499
/// // (3) compile_fail 版（2 つ目が `create_execution`）: h1 を `start` で作り、生きている間に
/// // 同じ context で 2 つ目を `create_execution` で作る。
/// let engine = tsumugi::Engine::new();
/// let script = engine.compile("let a = 1").unwrap();
/// let mut context = tsumugi::ExecutionContext::new();
/// let h1 = engine
///     .start(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// let h2 = engine
///     .create_execution(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h1);
/// drop(h2);
/// ```
///
/// ```
/// // (4) 通常版（2 つ目が `create_execution`）: h1 を drop してから 2 つ目を作る。
/// let engine = tsumugi::Engine::new();
/// let script = engine.compile("let a = 1").unwrap();
/// let mut context = tsumugi::ExecutionContext::new();
/// let h1 = engine
///     .start(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h1);
/// let h2 = engine
///     .create_execution(&script, &mut context, tsumugi::ExecutionRequest::new())
///     .unwrap();
/// drop(h2);
/// ```
#[cfg(doctest)]
#[allow(dead_code)]
fn emb_at_04_same_context_start_is_rejected_by_borrow() {}

impl Drop for ExecutionHandle<'_, '_, '_> {
    /// 非 terminal handle の drop 時に cancel を linearize し、host-call を detach し、
    /// language-state を rollback する（REV-015 Slice 5、設計 §4.8）。panic / blocking I/O を
    /// しない。監査 event を配送し切れなければ、その Engine の以後の開始を `AuditUnavailable` で
    /// 拒否する（orphan-audit queue は無い）。
    fn drop(&mut self) {
        // terminal に到達済みなら何もしない（slot は finish_terminal で解放済み。field drop は no-op）。
        if self.state == ExecutionState::Terminal {
            return;
        }
        // 1. cancel linearize: cancel()->bool の false->true CAS が linearization point（§4.8 step 1）。
        //    既に cancel 済み / terminal 済みなら no-op。
        self.cancellation_token().cancel();
        // 2. pending host-call を Detached close: ticket cancel で遅着 result を破棄する（step 2）。
        if let Some(ticket) = &self.pending_ticket {
            ticket.cancel();
        }
        self.pending_ticket = None;
        // 3. language-state rollback + continuation 破棄（step 3、Finding 6）。rollback 要否は
        //    abort_session 内部の self.session 有無で自己判定する（started は見ない）。
        self.context.evaluator.abort_session();
        // 4. 監査付きなら、残りの event と Terminal を待たずに配送する（determinism-and-audit §10）。
        //    context は poison しない（正常な cancel 終了、§4.8 step 4 / §10 規則4）。
        if let Some(audit) = self.audit.as_mut() {
            audit.finish_dropped(&mut self.context.evaluator);
            self.context.evaluator.end_handle_audit();
        }
        // 5. slot 解放は末尾 field `slot: AdmissionSlot` の drop で 1 個だけ行われる（step 5、§4.1）。
        //    Terminal の handle は settle_terminal で解放済みで、この drop 経路には来ない。
    }
}

#[cfg(test)]
#[path = "../tests/support/handle_audit_sink.rs"]
mod handle_audit_sink;

/// fix-handle-execution-rollback（HER-AT-01..04）: handle 経路の失敗の terminal と drop で
/// language-state が execution 開始時点へ戻ることを、評価器の binding を直接読んで確かめる。
/// cancel・drop のあとは context の token が cancel 済みのまま残るので、次の `execute` では
/// 読めない。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::{BudgetConfig, CancellationToken, FakeClock};
    use crate::value::Value;

    const PREPARE: &str = "let a = 1\nlet xs = [1]\n";
    /// 途中まで実行した状態（代入・新規 binding・mutation）を残してから、最後に失敗する。
    const FAILING: &str =
        "a = 10\nlet b = 2\npush(xs, 2)\nlet i = 0\nwhile i < 100\n  i = i + 1\nend\nnope\n";

    fn binding(context: &ExecutionContext, name: &str) -> Option<Value> {
        context.evaluator.env.get(name)
    }

    fn assert_rolled_back(context: &ExecutionContext) {
        assert!(matches!(binding(context, "a"), Some(Value::Int(1))), "a");
        match binding(context, "xs") {
            Some(Value::List(xs)) => assert_eq!(xs.len(), 1, "xs"),
            other => panic!("xs を期待: {other:?}"),
        }
        assert!(binding(context, "b").is_none(), "b は未定義");
        assert!(binding(context, "i").is_none(), "i は未定義");
    }

    fn prepared(engine: &Engine, mut context: ExecutionContext) -> ExecutionContext {
        let script = engine.compile(PREPARE).unwrap();
        assert_eq!(
            engine.execute(&script, &mut context),
            Ok(ExecutionOutcome::Completed)
        );
        context
    }

    fn yield_twice(handle: &mut ExecutionHandle<'_, '_, '_>) {
        for _ in 0..2 {
            match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                PollResult::Yielded { .. } => {}
                other => panic!("yield を期待: {other:?}"),
            }
        }
    }

    fn poll_to_terminal(handle: &mut ExecutionHandle<'_, '_, '_>) -> ExecutionOutcome {
        loop {
            if let PollResult::Terminal { outcome, .. } =
                handle.poll(PollSlice { max_fuel: 16 }).unwrap()
            {
                return outcome;
            }
        }
    }

    // HER-AT-01
    #[test]
    fn her_at_01_execute_rolls_back_on_runtime_error_and_budget_exceeded() {
        let engine = Engine::new();
        let mut context = prepared(&engine, ExecutionContext::new());
        let script = engine.compile(FAILING).unwrap();
        assert!(engine.execute(&script, &mut context).is_err());
        assert_rolled_back(&context);

        // 予算超過（fuel）で止まった execution も rollback する。
        let small = ExecutionContext {
            evaluator: Evaluator::with_budget(BudgetConfig::for_legacy(400, 1_000)),
        };
        let mut context = prepared(&engine, small);
        let loops = engine
            .compile("a = 10\nlet b = 2\npush(xs, 2)\nlet i = 0\nwhile true\n  i = i + 1\nend\n")
            .unwrap();
        assert!(engine.execute(&loops, &mut context).is_err());
        assert_rolled_back(&context);
    }

    // HER-AT-02
    #[test]
    fn her_at_02_runtime_error_across_yields_rolls_back_for_create_and_start() {
        let engine = Engine::new();
        let script = engine.compile(FAILING).unwrap();
        for use_start in [false, true] {
            let mut context = prepared(&engine, ExecutionContext::new());
            {
                let mut handle = if use_start {
                    engine.start(&script, &mut context, ExecutionRequest::new())
                } else {
                    engine.create_execution(&script, &mut context, ExecutionRequest::new())
                }
                .expect("admit");
                yield_twice(&mut handle);
                assert!(matches!(
                    poll_to_terminal(&mut handle),
                    ExecutionOutcome::RuntimeError { .. }
                ));
            }
            assert_rolled_back(&context);
        }
    }

    // HER-AT-02
    #[test]
    fn her_at_02_cancel_and_deadline_roll_back() {
        let engine = Engine::new();
        let script = engine.compile(FAILING).unwrap();

        let mut context = prepared(&engine, ExecutionContext::new());
        {
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            yield_twice(&mut handle);
            handle.cancellation_token().cancel();
            assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Cancelled);
        }
        assert_rolled_back(&context);

        let clock = Arc::new(FakeClock::new());
        let config = BudgetConfig::standard(clock.as_ref()).unwrap();
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_deadline_clock(clock.clone());
        let mut context = prepared(&engine, ExecutionContext { evaluator });
        {
            let mut handle = engine
                .start(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            yield_twice(&mut handle);
            clock.advance(31 * 1_000_000_000);
            assert_eq!(
                poll_to_terminal(&mut handle),
                ExecutionOutcome::DeadlineExceeded
            );
        }
        assert_rolled_back(&context);
    }

    // BCY-AT-04（fuel-bulk-chunk-yield）: bulk builtin の chunk の途中の slice yield のあとで cancel すると、
    // yield より前の書き込みも rollback される。
    #[test]
    fn bcy_at_04_cancel_inside_bulk_builtin_rolls_back() {
        let engine = Engine::new();
        let mut context = prepared(&engine, ExecutionContext::new());
        let build = engine
            .compile("let ys = []\nfor k in range(0, 3000)\n  push(ys, [k])\nend\n")
            .unwrap();
        assert_eq!(
            engine.execute(&build, &mut context),
            Ok(ExecutionOutcome::Completed)
        );
        let script = engine
            .compile("a = 10\nlet b = 2\npush(xs, 2)\nlet c = contains(ys, [-1])\n")
            .unwrap();
        {
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            let start = handle.usage().committed.fuel;
            // 前の 3 文（数 fuel）を越え、`contains`（3,000 fuel）の chunk の途中まで進める。
            while handle.usage().committed.fuel - start < 600 {
                match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                    PollResult::Yielded { .. } => {}
                    other => panic!("yield を期待: {other:?}"),
                }
            }
            assert!(
                handle.usage().committed.fuel - start < 3000,
                "contains の途中"
            );
            handle.cancellation_token().cancel();
            assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Cancelled);
        }
        assert_rolled_back(&context);
    }

    /// 一度も完了しない cooperative host function（`h()`）。
    struct PendingHost {
        descriptor: crate::host_function::HostFunctionDescriptor,
    }

    // completer は `Value`（`!Send`）を運ぶので、adapter（`Sync`）には持たせず thread_local に退避する。
    thread_local! {
        static COMPLETERS: std::cell::RefCell<Vec<crate::host_pending::HostCallCompleter<Value>>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    impl crate::host_function::CooperativeHostFunction for PendingHost {
        fn descriptor(&self) -> &crate::host_function::HostFunctionDescriptor {
            &self.descriptor
        }
        fn start(
            &self,
            _context: &mut crate::capability::CapabilityCallContext<'_>,
            _arguments: &[Value],
        ) -> crate::HostCallPoll<Value> {
            let (ticket, completer) = crate::host_pending::new_ticket::<Value>(1);
            COMPLETERS.with(|c| c.borrow_mut().push(completer));
            crate::HostCallPoll::Pending(ticket)
        }
    }

    fn host_context() -> ExecutionContext {
        use crate::host_function::{Arity, HostCost, HostFunctionDescriptor, HostFunctionRegistry};
        let id = crate::HostFunctionId::new(std::num::NonZeroU128::new(1).unwrap());
        let adapter = Arc::new(PendingHost {
            descriptor: HostFunctionDescriptor {
                id,
                name: "h".to_string(),
                arity: Arity::Exact(0),
                cost: HostCost::default(),
                argument_audit: Vec::new(),
                result_audit: crate::AuditValuePolicy::Omit,
                may_block: true,
            },
        });
        let registry = HostFunctionRegistry::builder()
            .register_cooperative(adapter)
            .unwrap()
            .build()
            .unwrap();
        let mut context = ExecutionContext::new();
        context.set_host_registry(Arc::new(registry));
        context.set_capabilities(
            crate::capability::CapabilitySet::builder()
                .grant_host_function(id)
                .unwrap()
                .build(),
        );
        context
    }

    // HER-AT-03
    #[test]
    fn her_at_03_nonterminal_drop_rolls_back() {
        let engine = Engine::new();
        let script = engine.compile(FAILING).unwrap();
        let host_script = engine
            .compile("a = 10\nlet b = 2\npush(xs, 2)\nlet i = 0\nwhile i < 100\n  i = i + 1\nend\nlet r = h()\n")
            .unwrap();

        // Yielded(SliceFuelExhausted)
        let mut context = prepared(&engine, ExecutionContext::new());
        let token = {
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            yield_twice(&mut handle);
            handle.cancellation_token()
        };
        assert!(token.is_cancelled());
        assert_rolled_back(&context);

        // Paused
        let mut context = prepared(&engine, ExecutionContext::new());
        let token = {
            let mut handle = engine
                .start(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            yield_twice(&mut handle);
            handle.pause().unwrap();
            assert!(matches!(handle.state(), ExecutionState::Paused(_)));
            handle.cancellation_token()
        };
        assert!(token.is_cancelled());
        assert_rolled_back(&context);

        // Yielded(HostCallPending)
        let mut context = prepared(&engine, host_context());
        let token = {
            let mut handle = engine
                .create_execution(&host_script, &mut context, ExecutionRequest::new())
                .unwrap();
            loop {
                match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                    PollResult::Yielded {
                        reason: YieldReason::HostCallPending { .. },
                        ..
                    } => break,
                    PollResult::Yielded { .. } => {}
                    other => panic!("yield を期待: {other:?}"),
                }
            }
            handle.cancellation_token()
        };
        assert!(token.is_cancelled());
        assert_rolled_back(&context);

        // Created / Linked で drop しても binding は変わらない（token は cancel される）。
        for use_start in [false, true] {
            let mut context = prepared(&engine, ExecutionContext::new());
            let token = {
                let handle = if use_start {
                    engine.start(&script, &mut context, ExecutionRequest::new())
                } else {
                    engine.create_execution(&script, &mut context, ExecutionRequest::new())
                }
                .unwrap();
                handle.cancellation_token()
            };
            assert!(token.is_cancelled());
            assert_rolled_back(&context);
        }
    }

    // EMB-AT-06・EGL-AT-03（phase1-emb-gate-engine-lifecycle）: poll していない Created・Linked の handle を drop しても、
    // script の命令は 0（fuel 0）で、context の binding は変わらない。
    #[test]
    fn emb_at_06_unpolled_handle_drop_leaves_no_binding() {
        let engine = Engine::new();
        let script = engine.compile(FAILING).unwrap();
        for use_start in [false, true] {
            let mut context = prepared(&engine, ExecutionContext::new());
            // context の fuel は実行をまたいで累積するので、準備の実行が使った分を基準にする。
            let fuel_before = context.budget_usage().committed.fuel;
            {
                let handle = if use_start {
                    engine.start(&script, &mut context, ExecutionRequest::new())
                } else {
                    engine.create_execution(&script, &mut context, ExecutionRequest::new())
                }
                .unwrap();
                let expected = if use_start {
                    ExecutionState::Linked
                } else {
                    ExecutionState::Created
                };
                assert_eq!(handle.state(), expected);
                assert_eq!(
                    handle.usage().committed.fuel,
                    fuel_before,
                    "poll 前の handle は命令を走らせない（fuel 0 増）"
                );
            }
            assert_eq!(context.budget_usage().committed.fuel, fuel_before);
            assert_rolled_back(&context);
        }
    }

    // HER-AT-03（AdmissionQueued）
    #[test]
    fn her_at_03_admission_queued_drop_keeps_bindings() {
        use std::num::{NonZeroU64, NonZeroUsize};
        let engine = Engine::with_limits(EngineLimits {
            max_active_executions: NonZeroUsize::new(1).unwrap(),
            max_queued_executions: 1,
            default_slice_fuel: NonZeroU64::new(10_000).unwrap(),
        });
        let script = engine.compile(FAILING).unwrap();
        let mut active_context = ExecutionContext::new();
        let _active = engine
            .create_execution(&script, &mut active_context, ExecutionRequest::new())
            .unwrap();
        let mut context = prepared_unlimited(&engine);
        let token = {
            let handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            assert!(matches!(
                handle.state(),
                ExecutionState::Yielded(YieldReason::AdmissionQueued { .. })
            ));
            handle.cancellation_token()
        };
        assert!(token.is_cancelled());
        assert_rolled_back(&context);
    }

    /// 同期 `execute` は active slot を使い終えて返すので、別 engine で下準備する。
    fn prepared_unlimited(_engine: &Engine) -> ExecutionContext {
        prepared(&Engine::new(), ExecutionContext::new())
    }

    // =========================================================================
    // budget-reservation-settle（BRS-AT-04: scheduler の handle。故障注入は台帳の `n` 回目の予約を
    // settle せずに落とす）
    // =========================================================================

    fn brs_is_internal_control(error: &TsumugiError) -> bool {
        error.kind() == Some(crate::error::ErrorKind::InternalControl)
    }

    /// 注入した位置ごとに、handle は `internal_control` の error で終わり rollback する。Link フェーズの
    /// 課金なら `LinkError`、実行フェーズなら `RuntimeError`。同じ context の次の execution は script の
    /// 文を 1 つも実行せずに `LinkError`（`internal_control`）で終わる。
    #[test]
    fn brs_at_04_scheduler_handle_internal_control_and_next_execution() {
        let engine = Engine::new();
        let source = "let brs_a = \"x\" + \"y\"\nlet brs_b = brs_a + \"z\"\n";
        let (mut saw_link, mut saw_run) = (false, false);
        let mut n = 1;
        loop {
            let mut context = ExecutionContext::new();
            context.evaluator.inject_unsettled_for_test(n, false);
            match emb_poll(&engine, &mut context, source) {
                ExecutionOutcome::Completed => break,
                ExecutionOutcome::LinkError { error } => {
                    assert!(brs_is_internal_control(&error), "n={n}: {error:?}");
                    saw_link = true;
                }
                ExecutionOutcome::RuntimeError { error } => {
                    assert!(brs_is_internal_control(&error), "n={n}: {error:?}");
                    saw_run = true;
                }
                other => panic!("n={n}: {other:?}"),
            }
            // rollback 済み。
            assert!(binding(&context, "brs_a").is_none(), "n={n}");
            // 同じ context の次の execution は 1 文も実行せず `LinkError`（`internal_control`）。
            match emb_poll(&engine, &mut context, "let brs_next = 1\n") {
                ExecutionOutcome::LinkError { error } => {
                    assert!(brs_is_internal_control(&error), "n={n}: {error:?}");
                }
                other => panic!("n={n}: {other:?}"),
            }
            assert!(binding(&context, "brs_next").is_none(), "n={n}");
            n += 1;
            assert!(n < 500);
        }
        assert!(n > 2 && saw_link && saw_run);
    }

    /// 印のある context は、cancel 済みの execution でも同じ error で終わり、文を実行しない。
    #[test]
    fn brs_at_04_scheduler_marked_context_cancelled_execution() {
        let engine = Engine::new();
        let mut context = ExecutionContext::new();
        context.evaluator.inject_unsettled_for_test(1, false);
        assert!(matches!(
            emb_poll(&engine, &mut context, "let brs_a = 1\n"),
            ExecutionOutcome::LinkError { .. }
        ));
        // cancel 済みでも、印が先に出る（handle の token を poll の前に立てる）。
        let script = engine.compile("let brs_c = 1\n").unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, ExecutionRequest::new())
            .unwrap();
        handle.cancellation_token().cancel();
        match poll_to_terminal(&mut handle) {
            ExecutionOutcome::LinkError { error } => {
                assert!(brs_is_internal_control(&error), "{error:?}");
            }
            other => panic!("{other:?}"),
        }
        drop(handle);
        assert!(binding(&context, "brs_c").is_none());
    }

    /// 印のある context の次の source が 1 本の上限（`max_single_source_bytes`）を超える場合でも、予約を通らない
    /// 課金の error（`BudgetExceeded`）より先に、印の `internal_control` の error になる。印の無い context は
    /// 上限の error になる（対照）。
    #[test]
    fn brs_at_04_scheduler_marked_context_oversized_source_reports_mark() {
        let engine = Engine::new();
        let clock = Arc::new(FakeClock::new());
        let mut config = BudgetConfig::standard(clock.as_ref()).unwrap();
        config.max_single_source_bytes = 16;
        let text = "let brs_big = 1 + 1 + 1\n";
        assert!(text.len() > 16);
        let script = engine.compile(text).unwrap();
        // 対照: 印の無い context は上限で止まる。
        let mut plain = ExecutionContext {
            evaluator: Evaluator::with_budget(config),
        };
        match emb_poll(&engine, &mut plain, text) {
            ExecutionOutcome::LinkError { error } | ExecutionOutcome::RuntimeError { error } => {
                assert!(!brs_is_internal_control(&error), "{error:?}");
            }
            other => panic!("{other:?}"),
        }
        let mut marked = ExecutionContext {
            evaluator: Evaluator::with_budget(config),
        };
        marked.evaluator.inject_unsettled_for_test(1, false);
        // 1 回目の execution で印が付く（注入の予約は上限の検査より前の課金で起きる）。
        let _ = emb_poll(&engine, &mut marked, "let a = 1\n");
        assert!(marked.evaluator.is_unsettled());
        let mut handle = engine
            .create_execution(&script, &mut marked, ExecutionRequest::new())
            .unwrap();
        match poll_to_terminal(&mut handle) {
            ExecutionOutcome::LinkError { error } => {
                assert!(brs_is_internal_control(&error), "{error:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// `AdmissionQueued` の待ちで cancel した場合も、印のある context は同じ error で終わる。
    #[test]
    fn brs_at_04_scheduler_marked_context_cancel_while_admission_queued() {
        use crate::scheduler::EngineLimits;
        let engine = Engine::with_limits(EngineLimits {
            max_active_executions: std::num::NonZeroUsize::new(1).unwrap(),
            max_queued_executions: 1,
            default_slice_fuel: std::num::NonZeroU64::new(10_000).unwrap(),
        });
        let script = engine.compile("let brs_q = 1\n").unwrap();
        let mut ctx_a = ExecutionContext::new();
        let mut ctx_b = ExecutionContext::new();
        ctx_b.evaluator.inject_unsettled_for_test(1, false);
        // 注入で印を付ける（別の execution で先に消費しておく）。
        let _ = emb_poll(&Engine::new(), &mut ctx_b, "let brs_x = 1\n");
        assert!(ctx_b.evaluator.is_unsettled());
        let _active = engine
            .create_execution(&script, &mut ctx_a, ExecutionRequest::new())
            .unwrap();
        let mut queued = engine
            .create_execution(&script, &mut ctx_b, ExecutionRequest::new())
            .unwrap();
        assert!(matches!(
            queued.state(),
            ExecutionState::Yielded(YieldReason::AdmissionQueued { .. })
        ));
        queued.cancellation_token().cancel();
        match poll_to_terminal(&mut queued) {
            ExecutionOutcome::LinkError { error } => {
                assert!(brs_is_internal_control(&error), "{error:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    /// cooperative の host call を始める直前までの課金に注入し、`HostCallPending` の待ちの間に cancel した
    /// handle は、`Cancelled` でなく `RuntimeError`（`internal_control`）になる。
    #[test]
    fn brs_at_04_scheduler_injection_then_cancel_while_host_call_pending() {
        use crate::host_function::{
            Arity, AuditValuePolicy, CooperativeHostFunction, HostCost, HostFunctionDescriptor,
            HostFunctionRegistry,
        };
        use crate::host_pending::{HostCallPoll, new_ticket};
        thread_local! {
            static COMPLETERS: std::cell::RefCell<Vec<crate::host_pending::HostCallCompleter<Value>>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        struct Fetch {
            descriptor: HostFunctionDescriptor,
        }
        impl CooperativeHostFunction for Fetch {
            fn descriptor(&self) -> &HostFunctionDescriptor {
                &self.descriptor
            }
            fn start(
                &self,
                _context: &mut crate::capability::CapabilityCallContext<'_>,
                _arguments: &[Value],
            ) -> HostCallPoll<Value> {
                let (ticket, completer) = new_ticket::<Value>(1);
                COMPLETERS.with(|c| c.borrow_mut().push(completer));
                HostCallPoll::Pending(ticket)
            }
        }
        let id = crate::capability::HostFunctionId::new(std::num::NonZeroU128::new(1).unwrap());
        let engine = Engine::new();
        let script = engine.compile("let brs_r = fetch()\n").unwrap();
        let mut pending_then_internal = 0;
        for n in 1..=12u32 {
            let registry = HostFunctionRegistry::builder()
                .register_cooperative(Arc::new(Fetch {
                    descriptor: HostFunctionDescriptor {
                        id,
                        name: "fetch".to_string(),
                        arity: Arity::Exact(0),
                        cost: HostCost::default(),
                        argument_audit: Vec::new(),
                        result_audit: AuditValuePolicy::Omit,
                        may_block: true,
                    },
                }))
                .unwrap()
                .build()
                .unwrap();
            let mut context = ExecutionContext::new();
            context.set_host_registry(Arc::new(registry));
            context.set_capabilities(
                crate::capability::CapabilitySet::builder()
                    .grant_host_function(id)
                    .unwrap()
                    .build(),
            );
            context.evaluator.inject_unsettled_for_test(n, false);
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            let mut pending_this = false;
            let outcome = loop {
                match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                    PollResult::Terminal { outcome, .. } => break outcome,
                    PollResult::Yielded {
                        reason: YieldReason::HostCallPending { .. },
                        ..
                    } => {
                        pending_this = true;
                        handle.cancellation_token().cancel();
                    }
                    _ => {}
                }
            };
            match outcome {
                ExecutionOutcome::RuntimeError { error }
                | ExecutionOutcome::LinkError { error } => {
                    assert!(brs_is_internal_control(&error), "n={n}: {error:?}");
                    if pending_this {
                        pending_then_internal += 1;
                    }
                }
                ExecutionOutcome::Cancelled => {
                    // 注入が届かない回数。待ちを通った cancel は印が無ければ `Cancelled`。
                    assert!(pending_this, "n={n}");
                    break;
                }
                other => panic!("n={n}: {other:?}"),
            }
        }
        assert!(
            pending_then_internal >= 1,
            "HostCallPending を通って internal_control で終わる位置が無い"
        );
    }

    /// `reset_budget` で据え直した評価器は、印が消えて通常どおり動く。
    #[test]
    fn brs_at_04_scheduler_reset_budget_clears_mark() {
        let engine = Engine::new();
        let clock = Arc::new(FakeClock::new());
        let mut context = ExecutionContext::new();
        context.evaluator.inject_unsettled_for_test(1, false);
        assert!(matches!(
            emb_poll(&engine, &mut context, "let brs_a = 1\n"),
            ExecutionOutcome::LinkError { .. }
        ));
        let config = BudgetConfig::standard(clock.as_ref()).unwrap();
        context
            .evaluator
            .reset_budget(config, clock, crate::budget::CancellationToken::new());
        assert!(!context.evaluator.is_unsettled());
        assert_eq!(
            emb_poll(&engine, &mut context, "let brs_b = 1\n"),
            ExecutionOutcome::Completed
        );
        assert!(binding(&context, "brs_b").is_some());
    }

    /// Link フェーズの最後の課金（`charge_ast_nodes`）への注入は、その後の AST の token の課金が heap の上限を
    /// 超える設定でも `LinkError`（`internal_control`）のままである。
    #[test]
    fn brs_at_04_scheduler_link_charge_injection_with_tiny_heap_limit() {
        let engine = Engine::new();
        let clock = Arc::new(FakeClock::new());
        let mut config = BudgetConfig::standard(clock.as_ref()).unwrap();
        config.max_live_heap_bytes = 64;
        let text = "let brs_h = [1, 2, 3, 4, 5, 6, 7, 8]\n";
        // 対照: 注入しないと heap の上限で止まる。
        let mut plain = ExecutionContext {
            evaluator: Evaluator::with_budget(config),
        };
        let baseline = emb_poll(&engine, &mut plain, text);
        let mut injected = 0;
        for n in 1..=4 {
            let mut context = ExecutionContext {
                evaluator: Evaluator::with_budget(config),
            };
            context.evaluator.inject_unsettled_for_test(n, false);
            match emb_poll(&engine, &mut context, text) {
                ExecutionOutcome::LinkError { error } if brs_is_internal_control(&error) => {
                    injected += 1;
                }
                ExecutionOutcome::LinkError { error } => {
                    // 注入が届かない回数では、heap の上限の error のまま（印が付いていない）。
                    assert_eq!(
                        error.kind(),
                        Some(crate::error::ErrorKind::HeapLimit),
                        "{error:?}"
                    );
                }
                ExecutionOutcome::RuntimeError { error } => {
                    assert!(!brs_is_internal_control(&error), "n={n}: {error:?}");
                }
                other => assert_eq!(other, baseline, "n={n}"),
            }
        }
        assert!(injected >= 2, "injected={injected} baseline={baseline:?}");
    }

    /// handle の import の link の台帳に注入すると、`LinkError` の error は固定文言の `internal_control`
    /// で、message に Debug 表記が出ない（BRS-AT-05 の scheduler の handle の分）。
    #[test]
    fn brs_at_05_scheduler_handle_import_link_internal_control() {
        let engine = Engine::new();
        // link の中で作る台帳は、facade の compile（1 個目）と link（2 個目）の順。
        for (index, n) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
            let mut context = ExecutionContext::new();
            grant_modules(&mut context);
            let script = engine.compile("let mark = 0\nimport \"a.tsg\"\n").unwrap();
            crate::budget::arm_ledger_injection(index, n, false);
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            match poll_to_terminal(&mut handle) {
                ExecutionOutcome::LinkError { error }
                | ExecutionOutcome::RuntimeError { error } => {
                    assert!(brs_is_internal_control(&error), "{index}/{n}: {error:?}");
                    assert!(!error.message().contains("InternalFailure {"), "{error:?}");
                }
                other => panic!("{index}/{n}: {other:?}"),
            }
        }
    }

    /// scheduler の compile の台帳に注入すると、parse の失敗を含めて `internal_control` の error 1 件。
    #[test]
    fn brs_at_05_scheduler_compile_internal_control() {
        let engine = Engine::new();
        for (n, text) in [(1, "let x = 1\n"), (2, "let x = 1\n"), (1, "let = \n")] {
            crate::budget::arm_ledger_injection(1, n, false);
            match engine.compile(text) {
                Err(errors) => {
                    assert_eq!(errors.len(), 1, "{errors:?}");
                    assert!(brs_is_internal_control(&errors[0]), "{errors:?}");
                }
                Ok(_) => panic!("n={n}: compile は失敗するはず"),
            }
        }
    }

    // =========================================================================
    // phase1-emb-gate-rollback-scheduler（embedding-api §15 の EMB-AT-07・EMB-AT-08 を、scheduler の
    // `Engine` の `create_execution`＋`poll` の経路で確かめる単体テスト。ERS-AT-02・ERS-AT-04）
    // =========================================================================

    /// in-memory の module source（`tests/support/counting_resolver.rs` と同じ形）。
    struct MemSource {
        bytes: Vec<u8>,
        offset: usize,
    }

    impl crate::capability::ModuleSource for MemSource {
        fn read_chunk(
            &mut self,
            _context: &mut crate::capability::CapabilityCallContext<'_>,
            max_bytes: std::num::NonZeroUsize,
        ) -> Result<crate::capability::ModuleChunk, crate::capability::AdapterError> {
            if self.offset >= self.bytes.len() {
                return Ok(crate::capability::ModuleChunk::Eof);
            }
            let end = (self.offset + max_bytes.get()).min(self.bytes.len());
            let chunk = self.bytes[self.offset..end].to_vec();
            self.offset = end;
            Ok(crate::capability::ModuleChunk::Bytes(chunk))
        }
    }

    /// in-memory の module resolver。key は正規化済みの specifier（`import "a.tsg"` なら `@default/a.tsg`）。
    struct MemResolver(std::collections::HashMap<String, Vec<u8>>);

    impl crate::capability::ModuleResolver for MemResolver {
        fn policy_id(&self) -> std::num::NonZeroU128 {
            std::num::NonZeroU128::new(98).unwrap()
        }

        fn resolve(
            &self,
            _context: &mut crate::capability::CapabilityCallContext<'_>,
            request: crate::capability::ResolveRequest<'_>,
        ) -> Result<crate::capability::ResolvedModule, crate::capability::AdapterError> {
            let id = crate::embedding::ModuleId::new(request.specifier)
                .map_err(|e| crate::capability::AdapterError::Host(format!("bad id: {e:?}")))?;
            let bytes =
                self.0.get(request.specifier).cloned().ok_or_else(|| {
                    crate::capability::AdapterError::Host("not found".to_string())
                })?;
            Ok(crate::capability::ResolvedModule {
                id,
                source: Box::new(MemSource { bytes, offset: 0 }),
                classification: crate::capability::DataClassification::Public,
            })
        }
    }

    /// module `a`（top-level が `mark = mark + 1`）と `b`（`mark = mark + 10`）を解決する resolver を
    /// grant する。
    fn grant_modules(context: &mut ExecutionContext) {
        let sources = [
            ("@default/a.tsg", "mark = mark + 1\n"),
            ("@default/b.tsg", "mark = mark + 10\n"),
        ]
        .iter()
        .map(|(id, body)| (id.to_string(), body.as_bytes().to_vec()))
        .collect();
        context.set_capabilities(
            crate::capability::CapabilitySet::builder()
                .module_resolver(Arc::new(MemResolver(sources)))
                .unwrap()
                .build(),
        );
    }

    /// 関数の呼び出しの中の `try` の本体の中のループ（`loops` 回）。関数の local に `secret_local` を置く。
    /// `catch` の本体には `Name` の error を起こす文を置かない（handler の probe と見分けるため）。
    fn emb_work(loops: u32) -> String {
        format!(
            "fn work(n)\n  let secret_local = n + 1\n  try\n    let i = 0\n    while i < {loops}\n      i = i + 1\n    end\n  catch e\n    let handled = 1\n  end\n  return secret_local\nend\nwork(1)\n"
        )
    }

    /// `create_execution`＋`poll` で terminal まで回す。
    fn emb_poll(engine: &Engine, context: &mut ExecutionContext, text: &str) -> ExecutionOutcome {
        let script = engine.compile(text).unwrap();
        let mut handle = engine
            .create_execution(&script, context, ExecutionRequest::new())
            .unwrap();
        poll_to_terminal(&mut handle)
    }

    /// 同期 `execute` で前の状態を作る（`Completed` を期待する）。
    fn emb_setup(engine: &Engine, context: &mut ExecutionContext, text: &str) {
        let script = engine.compile(text).unwrap();
        assert_eq!(
            engine.execute(&script, context),
            Ok(ExecutionOutcome::Completed),
            "setup"
        );
    }

    /// handler の probe: `try` の外に `secret_local` の参照だけを置いた別の execution が
    /// `RuntimeError`（`kind` が `Name`）で返ること（前の execution の関数の local が見えず、前の
    /// `try` の handler がその未捕捉 error を捕まえないこと）。続く別の execution が `Completed` に達する。
    fn emb_assert_probe_then_completed(engine: &Engine, context: &mut ExecutionContext) {
        match emb_poll(engine, context, "let probe = secret_local\n") {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(crate::error::ErrorKind::Name),
                    "{error:?}"
                );
            }
            other => panic!("Name の RuntimeError を期待: {other:?}"),
        }
        assert_eq!(
            emb_poll(engine, context, "let ok = 1\n"),
            ExecutionOutcome::Completed
        );
    }

    /// ERT-AT-01・ERT-AT-02: `trace` の要素の観測: `try` の外の関数 `g` の中で `ZeroDivision` を起こす別の execution の
    /// `RuntimeError` の `trace` に `g` があり、前の execution の関数 `work` が無いこと。続く別の
    /// execution が `Completed` に達する。fuel・clock・token を戻したあとの probe なので EMB-AT-07 の (a)
    /// （戻さないまま・同じ token のままの再利用）の裏付けではない。次の 4 つのテストから呼ぶ:
    /// `emb_at_07_scheduler_budget_frame_clean_and_reuse`・`emb_at_07_scheduler_deadline_frame_clean_and_reuse`・
    /// `emb_at_07_scheduler_running_cancel_frame_clean_after_token_replacement`・
    /// `emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state`。
    fn emb_assert_trace_probe_then_completed(engine: &Engine, context: &mut ExecutionContext) {
        match emb_poll(engine, context, "fn g()\n  let z = 1 / 0\nend\ng()\n") {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(crate::error::ErrorKind::ZeroDivision),
                    "{error:?}"
                );
                let crate::error::TsumugiError::Runtime { trace, .. } = &error else {
                    panic!("runtime error を期待: {error:?}");
                };
                let names: Vec<&str> = trace.iter().map(|frame| frame.name.as_str()).collect();
                assert!(names.contains(&"g"), "trace: {names:?}");
                assert!(!names.contains(&"work"), "trace: {names:?}");
            }
            other => panic!("ZeroDivision の RuntimeError を期待: {other:?}"),
        }
        assert_eq!(
            emb_poll(engine, context, "let ok2 = 1\n"),
            ExecutionOutcome::Completed
        );
    }

    /// `loops` 回のループの script を最後まで回したときの committed fuel（関数・`try`・ループの手前の
    /// 部分の fuel を測るのに `loops = 0` で使う）。
    fn emb_full_fuel(engine: &Engine, prefix: &str, loops: u32) -> u64 {
        let mut context = ExecutionContext::new();
        grant_modules(&mut context);
        emb_setup(engine, &mut context, "let mark = 0\nimport \"a.tsg\"\n");
        let before = context.budget_usage().committed.fuel;
        let text = format!("{prefix}{}", emb_work(loops));
        assert_eq!(
            emb_poll(engine, &mut context, &text),
            ExecutionOutcome::Completed
        );
        context.budget_usage().committed.fuel - before
    }

    /// 実行中の `Cancelled`: 関数・`try`・ループの内側（ループの途中）で cancel する。cancel した時点の
    /// execution の fuel を返す。
    fn emb_cancel_mid_loop(
        engine: &Engine,
        context: &mut ExecutionContext,
        text: &str,
        after_fuel: u64,
    ) -> u64 {
        let script = engine.compile(text).unwrap();
        let mut handle = engine
            .create_execution(&script, context, ExecutionRequest::new())
            .unwrap();
        let start = handle.usage().committed.fuel;
        while handle.usage().committed.fuel - start < after_fuel {
            match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                PollResult::Yielded { .. } => {}
                other => panic!("yield を期待: {other:?}"),
            }
        }
        let at = handle.usage().committed.fuel - start;
        handle.cancellation_token().cancel();
        assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Cancelled);
        at
    }

    /// deadline: 関数・`try`・ループの内側（ループの途中）で clock を deadline の先へ進める。
    fn emb_deadline_mid_loop(
        engine: &Engine,
        context: &mut ExecutionContext,
        clock: &FakeClock,
        text: &str,
        after_fuel: u64,
    ) -> u64 {
        let script = engine.compile(text).unwrap();
        let mut handle = engine
            .create_execution(&script, context, ExecutionRequest::new())
            .unwrap();
        let start = handle.usage().committed.fuel;
        while handle.usage().committed.fuel - start < after_fuel {
            match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                PollResult::Yielded { .. } => {}
                other => panic!("yield を期待: {other:?}"),
            }
        }
        let at = handle.usage().committed.fuel - start;
        clock.advance(31 * 1_000_000_000);
        assert_eq!(
            poll_to_terminal(&mut handle),
            ExecutionOutcome::DeadlineExceeded
        );
        at
    }

    /// 関数・`try`・ループの手前の fuel と、ループを最後まで回した fuel の間で止める位置。
    const EMB_LOOPS: u32 = 200;

    fn emb_stop_fuel(engine: &Engine, prefix: &str) -> (u64, u64, u64) {
        let before_loop = emb_full_fuel(engine, prefix, 0);
        let full = emb_full_fuel(engine, prefix, EMB_LOOPS);
        // ループの手前の部分を越え、ループを回し終える前に止める。
        (before_loop, full, before_loop + 100)
    }

    fn deadline_context(clock: &Arc<FakeClock>) -> ExecutionContext {
        let config = BudgetConfig::standard(clock.as_ref()).unwrap();
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_deadline_clock(clock.clone());
        ExecutionContext { evaluator }
    }

    // ERS-AT-02（EMB-AT-07 (b)、scheduler の DeadlineExceeded）
    #[test]
    fn emb_at_07_scheduler_deadline_frame_clean_and_reuse() {
        let engine = Engine::new();
        let clock = Arc::new(FakeClock::new());
        let mut context = deadline_context(&clock);
        grant_modules(&mut context);
        emb_setup(&engine, &mut context, "let mark = 0\nimport \"a.tsg\"\n");
        let (before_loop, full, stop) = emb_stop_fuel(&engine, "");
        let at = emb_deadline_mid_loop(&engine, &mut context, &clock, &emb_work(EMB_LOOPS), stop);
        assert!(
            before_loop < at && at < full,
            "ループの途中: {before_loop} < {at} < {full}"
        );
        // (i) terminal のあと、関数の local は context の binding に無い。
        assert!(binding(&context, "secret_local").is_none());
        assert!(binding(&context, "i").is_none());
        // (ii) clock を deadline より前へ戻す（テストの都合。scheduler は deadline を execution ごとに
        // 据え直さない。execution-control の逸脱一覧の scheduler の deadline の行）。戻したあとの
        // execution は frame clean を観測する手段で、戻さないままの同じ context の再利用の裏付けではない。
        clock.set(0);
        emb_assert_probe_then_completed(&engine, &mut context);
        emb_assert_trace_probe_then_completed(&engine, &mut context);
    }

    // ERS-AT-02（EMB-AT-07 (b)、scheduler の BudgetExceeded）
    #[test]
    fn emb_at_07_scheduler_budget_frame_clean_and_reuse() {
        let engine = Engine::new();
        let small = ExecutionContext {
            evaluator: Evaluator::with_budget(BudgetConfig::for_legacy(400, 1_000)),
        };
        let mut context = prepared(&engine, small);
        match emb_poll(&engine, &mut context, &emb_work(EMB_LOOPS)) {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(crate::error::ErrorKind::StepLimit),
                    "{error:?}"
                );
                // terminal の時点で `work` の frame が call trace にある（あとの probe の trace に
                // `work` が無いことが巻き戻しの観測になる）。
                let crate::error::TsumugiError::Runtime { trace, .. } = &error else {
                    panic!("runtime error を期待: {error:?}");
                };
                assert!(trace.iter().any(|frame| frame.name == "work"), "{trace:?}");
            }
            other => panic!("StepLimit の RuntimeError を期待: {other:?}"),
        }
        // (i) fuel を戻す前に、関数の local が context の binding に無いことを読む。
        assert!(binding(&context, "secret_local").is_none());
        assert!(binding(&context, "i").is_none());
        // (ii) 内部の reset_step_budget で fuel を戻す（テストの都合。公開の
        // ExecutionContext::reset_step_budget は使わない）。戻したあとの execution は frame clean を
        // 観測する手段で、戻さないままの同じ context の再利用の裏付けではない。
        context.evaluator.reset_step_budget();
        emb_assert_probe_then_completed(&engine, &mut context);
        emb_assert_trace_probe_then_completed(&engine, &mut context);
    }

    // ERS-AT-02（EMB-AT-07 (b)、scheduler の実行中の Cancelled）
    #[test]
    fn emb_at_07_scheduler_running_cancel_frame_clean_after_token_replacement() {
        let engine = Engine::new();
        let mut context = ExecutionContext::new();
        grant_modules(&mut context);
        emb_setup(&engine, &mut context, "let mark = 0\nimport \"a.tsg\"\n");
        let (before_loop, full, stop) = emb_stop_fuel(&engine, "");
        let at = emb_cancel_mid_loop(&engine, &mut context, &emb_work(EMB_LOOPS), stop);
        assert!(
            before_loop < at && at < full,
            "ループの途中: {before_loop} < {at} < {full}"
        );
        // (i) terminal のあと、関数の local は context の binding に無い。
        assert!(binding(&context, "secret_local").is_none());
        assert!(binding(&context, "i").is_none());
        // (ii) context の cancel token を新しいものに置き換える（テストの都合）。reset_budget は token
        // だけでなく fuel・heap の台帳と counters も作り直す（BudgetLedger::reset_config_with_token）。
        // 同じ token のままの再利用の裏付けではない（fix-handle-execution-cancel-token の範囲）。
        context.evaluator.reset_budget(
            context.evaluator.budget_config(),
            Arc::new(FakeClock::new()),
            CancellationToken::new(),
        );
        emb_assert_probe_then_completed(&engine, &mut context);
        emb_assert_trace_probe_then_completed(&engine, &mut context);
    }

    /// EMB-AT-08 の 1 回目: 5 種（binding・captured cell・List/Dict・function・module marker）を作る。
    const EMB08_SETUP: &str = "let mark = 0\n\
        import \"a.tsg\"\n\
        fn make()\n  let n = 0\n  fn inc()\n    n = n + 1\n    return n\n  end\n  return inc\nend\n\
        let get = make()\n\
        let x = 1\n\
        let xs = [1, 2]\n\
        let ys = [1, 2]\n\
        let d = {\"a\": 1}\n\
        let nested = [[1], [2]]\n\
        fn f()\n  return 1\nend\n";

    /// EMB-AT-08 の 2 回目の書き換え（5 種すべてと、まだ import していない module `b` の import）。
    const EMB08_MUTATE: &str = "import \"b.tsg\"\n\
        x = 5\n\
        let y = 7\n\
        get()\n\
        xs[0] = 9\n\
        push(xs, 3)\n\
        pop(ys)\n\
        nested[0] = [8, 9]\n\
        d[\"b\"] = 2\n\
        fn f()\n  return 2\nend\n";

    /// 5 種の直接読みの値。
    #[derive(Debug, PartialEq)]
    struct Emb08State {
        x: String,
        y: Option<String>,
        cell: String,
        xs: String,
        ys: String,
        nested: String,
        d: String,
        f_id: crate::value::FunctionId,
    }

    fn emb08_state(context: &ExecutionContext) -> Emb08State {
        let show = |name: &str| format!("{}", binding(context, name).expect(name));
        let cell = match binding(context, "get") {
            Some(Value::Fn { captured, .. }) => {
                format!("{}", captured.get("n").expect("captured n").borrow())
            }
            other => panic!("closure を期待: {other:?}"),
        };
        let f_id = match binding(context, "f") {
            Some(Value::Fn { id, .. }) => id,
            other => panic!("f を期待: {other:?}"),
        };
        Emb08State {
            x: show("x"),
            y: binding(context, "y").map(|v| format!("{v}")),
            cell,
            xs: show("xs"),
            ys: show("ys"),
            nested: show("nested"),
            d: show("d"),
            f_id,
        }
    }

    /// module marker: `b` をもう一度 import する execution で、その top-level が走る（`mark` が 1 → 11）
    /// ことを確かめる（rollback なら `b` の marker は戻っていて、top-level がもう一度走る）。
    fn emb08_assert_module_marker_rolled_back(engine: &Engine, context: &mut ExecutionContext) {
        assert_eq!(format!("{}", binding(context, "mark").unwrap()), "1");
        assert_eq!(
            emb_poll(engine, context, "import \"b.tsg\"\n"),
            ExecutionOutcome::Completed
        );
        assert_eq!(format!("{}", binding(context, "mark").unwrap()), "11");
    }

    /// stdout を buffer へ写す test 用の `Output`（`tests/engine_api.rs` の `EmbGateCapture` と同じ形）。
    struct Emb08Capture(Arc<std::sync::Mutex<Vec<u8>>>);

    impl crate::capability::Output for Emb08Capture {
        fn policy_id(&self) -> std::num::NonZeroU128 {
            std::num::NonZeroU128::new(1).expect("non-zero")
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), crate::capability::AdapterError> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), crate::capability::AdapterError> {
            Ok(())
        }
    }

    /// `emb08_grant_effects` が作る一時 dir。drop で消す（test の最後に残さない）。
    struct Emb08Dir(std::path::PathBuf);

    impl std::ops::Deref for Emb08Dir {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Emb08Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `grant_modules` と同じ module resolver に、stdout の capture と、一時 dir を `@data` に
    /// Read + Write + Create で grant した filesystem を足して渡す（EMB-AT-08 (e) の完了済みの外部 I/O の観測用）。
    /// stdout の buffer と dir を返す。`tag` は test ごとに別にする。
    fn emb08_grant_effects(
        context: &mut ExecutionContext,
        tag: &str,
    ) -> (Arc<std::sync::Mutex<Vec<u8>>>, Emb08Dir) {
        use crate::capability::{
            CapabilitySet, FilesystemCapability, FilesystemRoot, FsOperation, MountName,
            OsDirectoryHandle, SymlinkPolicy,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut dir = std::env::temp_dir();
        dir.push(format!("tsg-emb08-sched-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pid = std::num::NonZeroU128::new(1).expect("non-zero");
        let ops: std::collections::BTreeSet<FsOperation> =
            [FsOperation::Read, FsOperation::Write, FsOperation::Create]
                .into_iter()
                .collect();
        let handle = OsDirectoryHandle::new(dir.clone(), pid, SymlinkPolicy::DenyAll);
        let root = FilesystemRoot::new(
            MountName::new("data").expect("mount"),
            pid,
            ops,
            SymlinkPolicy::DenyAll,
            Arc::new(handle),
        )
        .expect("root");
        let sources = [
            ("@default/a.tsg", "mark = mark + 1\n"),
            ("@default/b.tsg", "mark = mark + 10\n"),
        ]
        .iter()
        .map(|(id, body)| (id.to_string(), body.as_bytes().to_vec()))
        .collect();
        let stdout = Arc::new(std::sync::Mutex::new(Vec::new()));
        context.set_capabilities(
            CapabilitySet::builder()
                .module_resolver(Arc::new(MemResolver(sources)))
                .unwrap()
                .stdout(Arc::new(Emb08Capture(Arc::clone(&stdout))))
                .unwrap()
                .filesystem(FilesystemCapability::new(vec![root]).expect("fs"))
                .unwrap()
                .build(),
        );
        (stdout, Emb08Dir(dir))
    }

    /// ERI-AT-02（EMB-AT-08 (e)）: 2 回目の text の先頭に置く、完了済みの外部 I/O（stdout と filesystem の書き込み）。
    /// ERI-AT-03: production の差分は 0 行で、既存の assert の期待値は変えない。
    const EMB08_EFFECTS: &str = "print(\"side\")\nwrite_file(\"@data/w.txt\", \"w\")\n";

    /// (e) 完了済みの外部 I/O が terminal のあとも残る（stdout の `side` と `@data/w.txt` の `w`）。
    fn emb08_assert_effects_remain(stdout: &Arc<std::sync::Mutex<Vec<u8>>>, dir: &std::path::Path) {
        assert_eq!(
            String::from_utf8(stdout.lock().unwrap().clone()).unwrap(),
            "side\n"
        );
        assert_eq!(std::fs::read_to_string(dir.join("w.txt")).unwrap(), "w");
    }

    /// 文が走らない terminal では、完了済みの外部 I/O が無い（stdout が空で `w.txt` が無い）。
    fn emb08_assert_no_effects(stdout: &Arc<std::sync::Mutex<Vec<u8>>>, dir: &std::path::Path) {
        assert_eq!(stdout.lock().unwrap().len(), 0);
        assert!(!dir.join("w.txt").exists());
    }

    // ERS-AT-04（EMB-AT-08 (d)、scheduler の BudgetExceeded）
    #[test]
    fn emb_at_08_scheduler_budget_rolls_back_all_language_state() {
        let engine = Engine::new();
        // 1 回目を回し終えた fuel に 2 回目の書き換えぶんを足した上限で、2 回目のループで使い切る。
        let mut probe = ExecutionContext::new();
        grant_modules(&mut probe);
        emb_setup(&engine, &mut probe, EMB08_SETUP);
        let setup_fuel = probe.budget_usage().committed.fuel;
        let mut context = ExecutionContext {
            evaluator: Evaluator::with_budget(BudgetConfig::for_legacy(
                setup_fuel + 400,
                1_000_000,
            )),
        };
        let (stdout, dir) = emb08_grant_effects(&mut context, "budget");
        emb_setup(&engine, &mut context, EMB08_SETUP);
        let before = emb08_state(&context);
        let text = format!("{EMB08_EFFECTS}{EMB08_MUTATE}{}", emb_work(EMB_LOOPS));
        match emb_poll(&engine, &mut context, &text) {
            ExecutionOutcome::RuntimeError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(crate::error::ErrorKind::StepLimit),
                    "{error:?}"
                );
            }
            other => panic!("StepLimit の RuntimeError を期待: {other:?}"),
        }
        // 4 種（binding・captured cell・List/Dict・function）は context の直接読みで開始時点の値。
        assert_eq!(emb08_state(&context), before);
        // (e) 完了済みの外部 I/O（stdout の `side` と `@data/w.txt` の `w`）は rollback のあとも残る。
        // この case で `print`・`write_file` が terminal の前に完了したことの裏付けは、この stdout と file の
        // 観測だけで、止めた位置の assert は無い（DeadlineExceeded・実行中の Cancelled と同じ強さではない）。
        emb08_assert_effects_remain(&stdout, &dir);
        // module marker: 内部の reset_step_budget で fuel を戻してから再 import で観測する（テストの都合。
        // 戻したあとの execution は module marker を観測する手段で、戻さないままの再利用の裏付けではない）。
        context.evaluator.reset_step_budget();
        emb08_assert_module_marker_rolled_back(&engine, &mut context);
    }

    // ERS-AT-04（EMB-AT-08 (d)、scheduler の DeadlineExceeded）
    #[test]
    fn emb_at_08_scheduler_deadline_rolls_back_all_language_state() {
        let engine = Engine::new();
        let clock = Arc::new(FakeClock::new());
        let mut context = deadline_context(&clock);
        let (stdout, dir) = emb08_grant_effects(&mut context, "deadline");
        emb_setup(&engine, &mut context, EMB08_SETUP);
        let before = emb08_state(&context);
        let (before_loop, full, stop) = emb08_stop_fuel(&engine);
        let text = format!("{EMB08_EFFECTS}{EMB08_MUTATE}{}", emb_work(EMB_LOOPS));
        let at = emb_deadline_mid_loop(&engine, &mut context, &clock, &text, stop);
        assert!(
            before_loop < at && at < full,
            "ループの途中: {before_loop} < {at} < {full}"
        );
        assert_eq!(emb08_state(&context), before);
        // (e) 完了済みの外部 I/O（stdout の `side` と `@data/w.txt` の `w`）は rollback のあとも残る。
        // `print`・`write_file` はループの手前で、上の `before_loop < at` が terminal の前に完了した裏付け。
        emb08_assert_effects_remain(&stdout, &dir);
        // module marker: clock を deadline より前へ戻してから再 import で観測する（テストの都合）。
        clock.set(0);
        emb08_assert_module_marker_rolled_back(&engine, &mut context);
    }

    /// EMB-AT-08 の 2 回目（書き換えのあとの関数・`try`・ループ）の、ループの手前・最後まで・止める位置の fuel。
    fn emb08_stop_fuel(engine: &Engine) -> (u64, u64, u64) {
        let run = |loops: u32| {
            let mut context = ExecutionContext::new();
            let _effects = emb08_grant_effects(&mut context, "stop");
            emb_setup(engine, &mut context, EMB08_SETUP);
            let before = context.budget_usage().committed.fuel;
            let text = format!("{EMB08_EFFECTS}{EMB08_MUTATE}{}", emb_work(loops));
            assert_eq!(
                emb_poll(engine, &mut context, &text),
                ExecutionOutcome::Completed
            );
            context.budget_usage().committed.fuel - before
        };
        let before_loop = run(0);
        (before_loop, run(EMB_LOOPS), before_loop + 100)
    }

    // ERS-AT-04（EMB-AT-08 (d)、scheduler の実行中の Cancelled）
    #[test]
    fn emb_at_08_scheduler_running_cancel_rolls_back_all_language_state() {
        let engine = Engine::new();
        let mut context = ExecutionContext::new();
        let (stdout, dir) = emb08_grant_effects(&mut context, "cancel");
        emb_setup(&engine, &mut context, EMB08_SETUP);
        let before = emb08_state(&context);
        let (before_loop, full, stop) = emb08_stop_fuel(&engine);
        let text = format!("{EMB08_EFFECTS}{EMB08_MUTATE}{}", emb_work(EMB_LOOPS));
        let at = emb_cancel_mid_loop(&engine, &mut context, &text, stop);
        assert!(
            before_loop < at && at < full,
            "ループの途中: {before_loop} < {at} < {full}"
        );
        // 4 種の直接読みは token の置き換えの前に行う。
        assert_eq!(emb08_state(&context), before);
        // (e) 完了済みの外部 I/O（stdout の `side` と `@data/w.txt` の `w`）は rollback のあとも残る。
        // `print`・`write_file` はループの手前で、上の `before_loop < at` が terminal の前に完了した裏付け。
        emb08_assert_effects_remain(&stdout, &dir);
        // module marker: context の cancel token を新しいものに置き換えてから再 import で観測する
        // （テストの都合。reset_budget は fuel・heap の台帳と counters も作り直す）。同じ token のままの
        // 再利用の裏付けではない（fix-handle-execution-cancel-token の範囲）。
        context.evaluator.reset_budget(
            context.evaluator.budget_config(),
            Arc::new(FakeClock::new()),
            CancellationToken::new(),
        );
        emb08_assert_module_marker_rolled_back(&engine, &mut context);
    }

    // ERS-AT-04（EMB-AT-08 (d)、scheduler の Link フェーズの課金の失敗の LinkError）と、同じ case の
    // EMB-AT-07 (b) の local と handler（frame に入る前の terminal での観測）
    #[test]
    fn emb_at_08_scheduler_link_charge_failure_rolls_back_all_language_state() {
        let engine = Engine::new();
        // 1 回目を回し終えた fuel ちょうどを上限にし、2 回目の Link フェーズの課金で使い切る。
        let mut probe = ExecutionContext::new();
        grant_modules(&mut probe);
        emb_setup(&engine, &mut probe, EMB08_SETUP);
        let setup_fuel = probe.budget_usage().committed.fuel;
        let mut context = ExecutionContext {
            evaluator: Evaluator::with_budget(BudgetConfig::for_legacy(setup_fuel, 1_000_000)),
        };
        let (stdout, dir) = emb08_grant_effects(&mut context, "link-charge");
        emb_setup(&engine, &mut context, EMB08_SETUP);
        let before = emb08_state(&context);
        let text = format!("{EMB08_EFFECTS}{EMB08_MUTATE}{}", emb_work(EMB_LOOPS));
        let script = engine.compile(&text).unwrap();
        // 合わせた上限で link_graph は通り、落ちるのは begin_execution_from_graph の課金である。
        assert!(link_graph(&script, &context.evaluator, false).is_ok());
        let outcome = {
            let mut handle = engine
                .create_execution(&script, &mut context, ExecutionRequest::new())
                .unwrap();
            poll_to_terminal(&mut handle)
        };
        match outcome {
            ExecutionOutcome::LinkError { error } => {
                assert_eq!(
                    error.kind(),
                    Some(crate::error::ErrorKind::StepLimit),
                    "{error:?}"
                );
            }
            other => panic!("StepLimit の LinkError を期待: {other:?}"),
        }
        // 4 種は context の直接読みで開始時点の値。
        assert_eq!(emb08_state(&context), before);
        // (e) の観測: 文が走らないので、terminal の前に完了した外部 I/O が無い（stdout が空で `w.txt` が無い）。
        // 「残る」の裏付けではなく、この落とし方（Link フェーズの課金の失敗）での観測に限る。
        emb08_assert_no_effects(&stdout, &dir);
        // EMB-AT-07 (b) の local: fuel を戻す前に、この execution の script の関数の local が binding に
        // 無いことを読む。課金の失敗では文が走らないので、frame に入る前の terminal での観測で、
        // 実行中の frame の巻き戻しの裏付けではない。
        assert!(binding(&context, "secret_local").is_none());
        // module marker: 内部の reset_step_budget で fuel を戻してから再 import で観測する（テストの都合）。
        context.evaluator.reset_step_budget();
        emb08_assert_module_marker_rolled_back(&engine, &mut context);
        // EMB-AT-07 (b) の handler: もう一度 fuel を戻し（上限の fuel が再 import の execution で累積して
        // probe の Link の課金で落ちないようにするためのテストの都合）、`try` の外の別の execution の probe が
        // Name の RuntimeError で返る。frame に入る前の terminal での観測で、実行中の frame の巻き戻しの
        // 裏付けではない。
        context.evaluator.reset_step_budget();
        emb_assert_probe_then_completed(&engine, &mut context);
        // trace の probe（別の補助の関数）。課金の失敗では文が走らず `work` は呼ばれないので、frame に
        // 入る前の terminal での観測で、実行中の frame の巻き戻しの裏付けではない。fuel を戻したあとの
        // probe で、EMB-AT-07 の (a) の裏付けでもない。
        emb_assert_trace_probe_then_completed(&engine, &mut context);
    }

    // =========================================================================
    // audit-handle-path-sink（HPS-AT-01・03・04・05）: 公開 API から届かない case
    // （予算・deadline・journal・監査の予算）。残りは `tests/audit_handle_path.rs`。
    // =========================================================================

    use crate::audit::{
        AuditBudget, AuditEnvelope, AuditEvent, AuditYieldReason, HostCallOutcome, TerminalOutcome,
    };

    use super::handle_audit_sink::{
        HandleSink, Reply, assert_stream, backpressure_yields, execution_id, outcome_of,
    };

    const HPS_LOOP: &str = "let i = 0\nwhile i < 30\n  i = i + 1\nend\n";

    fn hps_request() -> ExecutionRequest {
        ExecutionRequest::new().with_execution_id(execution_id(7))
    }

    fn hps_engine(sink: &Arc<HandleSink>, change: impl FnOnce(&mut AuditBudget)) -> Engine {
        let mut budget = AuditBudget::default();
        change(&mut budget);
        let sink = Arc::clone(sink) as Arc<dyn AuditSink>;
        Engine::with_audit(EngineLimits::default(), sink, budget)
    }

    /// journal に append した envelope。
    fn journal(engine: &Engine) -> Vec<AuditEnvelope> {
        let audit = engine.audit.as_ref().unwrap();
        audit.journal_log.lock().unwrap().clone()
    }

    fn hps_waiting(result: &PollResult) -> bool {
        matches!(
            result,
            PollResult::Yielded {
                reason: YieldReason::AuditBackpressure,
                ..
            }
        )
    }

    const YDT_SLICE: PollSlice = PollSlice { max_fuel: 1000 };

    fn with_pending_terminal(
        expected: TerminalOutcome,
        check_next: bool,
        check: impl FnOnce(&mut ExecutionHandle<'_, '_, '_>, &HandleSink),
    ) {
        let sink = HandleSink::new(|e| match &e.event {
            AuditEvent::Terminal { .. } => Reply::Pend,
            _ => Reply::Ack,
        });
        let engine = hps_engine(&sink, |_| {});
        let source = if expected == TerminalOutcome::RuntimeError {
            "let x = 1 / 0\n"
        } else {
            "let x = 1\n"
        };
        let script = engine.compile(source).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        if expected == TerminalOutcome::Cancelled {
            handle.cancellation_token().cancel();
        }
        assert!(hps_waiting(&handle.poll(YDT_SLICE).unwrap()));
        assert!(sink.is_waiting());
        assert_eq!(outcome_of(&sink.log()), expected);
        check(&mut handle, &sink);
        drop(handle);
        for log in [journal(&engine), sink.log()] {
            assert_stream(&log);
            assert_eq!(outcome_of(&log), expected);
        }
        if check_next {
            let next = ExecutionRequest::new().with_execution_id(execution_id(8));
            engine
                .create_execution(&script, &mut context, next)
                .unwrap();
        }
    }

    // YDT-AT-01
    #[test]
    fn ydt_at_01_ack_preserves_terminal_outcome() {
        for expected in [
            TerminalOutcome::Completed,
            TerminalOutcome::RuntimeError,
            TerminalOutcome::Cancelled,
        ] {
            for poll in [false, true] {
                with_pending_terminal(expected.clone(), !poll, |handle, sink| {
                    let submits = sink.submits();
                    handle.context.evaluator.exhaust_yield_poll_index_for_test();
                    handle.pause().unwrap();
                    handle.resume().unwrap();
                    assert!(hps_waiting(&handle.poll(YDT_SLICE).unwrap()));
                    assert_eq!(sink.submits(), submits);
                    assert!(sink.is_waiting());
                    assert!(sink.ack());
                    if poll {
                        let result = handle.poll(YDT_SLICE).unwrap();
                        let actual = match result {
                            PollResult::Terminal {
                                outcome: ExecutionOutcome::Completed,
                                ..
                            } => TerminalOutcome::Completed,
                            PollResult::Terminal {
                                outcome: ExecutionOutcome::RuntimeError { .. },
                                ..
                            } => TerminalOutcome::RuntimeError,
                            PollResult::Terminal {
                                outcome: ExecutionOutcome::Cancelled,
                                ..
                            } => TerminalOutcome::Cancelled,
                            other => panic!("unexpected result: {other:?}"),
                        };
                        assert_eq!(actual, expected);
                    }
                });
            }
        }
    }

    // YDT-AT-02
    #[test]
    fn ydt_at_02_pause_resume_leave_audit_unchanged() {
        for exhaust in [false, true] {
            with_pending_terminal(TerminalOutcome::Completed, false, |handle, sink| {
                if exhaust {
                    handle.context.evaluator.exhaust_yield_poll_index_for_test();
                }
                let snapshot = |h: &ExecutionHandle<'_, '_, '_>| {
                    (
                        h.context.evaluator.audit_buffered_counts(),
                        h.context.evaluator.audit_queue_bytes(),
                        sink.submits(),
                        h.audit.as_ref().unwrap().is_marked(),
                    )
                };
                let before = snapshot(handle);
                assert!(!handle.audit.as_ref().unwrap().is_marked());
                for _ in 0..3 {
                    handle.pause().unwrap();
                    assert_eq!(snapshot(handle), before);
                    handle.resume().unwrap();
                    assert_eq!(snapshot(handle), before);
                }
                assert!(sink.ack());
            });
        }
    }

    // YDT-AT-03
    #[test]
    fn ydt_at_03_terminal_delivery_failure_still_fails_closed() {
        for cancel in [false, true] {
            with_pending_terminal(TerminalOutcome::Completed, false, |handle, sink| {
                handle.pause().unwrap();
                handle.resume().unwrap();
                let expected = if cancel {
                    handle.cancellation_token().cancel();
                    BACKPRESSURE_DEADLINE
                } else {
                    assert!(sink.answer(Reply::Fail));
                    ExecutionOutcome::AuditFailure {
                        error: AuditFailure::Sink,
                    }
                };
                let PollResult::Terminal { outcome, .. } = handle.poll(YDT_SLICE).unwrap() else {
                    panic!("expected terminal");
                };
                assert_eq!(outcome, expected);
            });
        }
    }

    const BACKPRESSURE_DEADLINE: ExecutionOutcome = ExecutionOutcome::AuditFailure {
        error: AuditFailure::BackpressureDeadline,
    };

    #[test]
    fn hps_at_01_deadline_and_budget_terminals() {
        // slice の間の deadline。
        let sink = HandleSink::acking();
        let engine = hps_engine(&sink, |_| {});
        let clock = Arc::new(FakeClock::new());
        clock.set(5);
        let mut context = deadline_context(&clock);
        let script = engine.compile(HPS_LOOP).unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        handle.poll(PollSlice { max_fuel: 16 }).unwrap();
        clock.advance(31 * 1_000_000_000);
        assert_eq!(
            poll_to_terminal(&mut handle),
            ExecutionOutcome::DeadlineExceeded
        );
        let log = sink.log();
        assert_eq!(outcome_of(&log), TerminalOutcome::DeadlineExceeded);
        assert!(log.iter().all(|e| e.timestamp.unix_nanoseconds == 5));

        // 実行中の超過と、同じ context の次の execution の link の import の本数の超過。
        let sink = HandleSink::acking();
        let engine = hps_engine(&sink, |_| {});
        let mut config = BudgetConfig::for_legacy(1_000_000, 2);
        config.max_import_count = 1;
        let mut context = ExecutionContext {
            evaluator: Evaluator::with_budget(config),
        };
        grant_modules(&mut context);
        for (text, resource) in [
            (
                "let xs = [1, 2, 3]\n",
                crate::budget::BudgetResource::CollectionElements,
            ),
            (
                "import \"a.tsg\"\nimport \"b.tsg\"\n",
                crate::budget::BudgetResource::ImportCount,
            ),
        ] {
            let before = sink.submits();
            let script = engine.compile(text).unwrap();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            poll_to_terminal(&mut handle);
            assert_eq!(
                outcome_of(&sink.log()[before..]),
                TerminalOutcome::BudgetExceeded(resource)
            );
        }
    }

    #[test]
    fn hps_at_03_queue_limit_yields_audit_backpressure_with_one_pair() {
        #[derive(Default)]
        struct Flag(std::sync::atomic::AtomicBool);
        impl crate::host_pending::Wake for Flag {
            fn wake(&self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        for reply in [Reply::Ack, Reply::Pend] {
            let sink = HandleSink::new(move |_| reply);
            // 1 文ごとに上限へ達する大きさにする。
            let engine = hps_engine(&sink, |budget| budget.max_pending_bytes = 1);
            let mut context = ExecutionContext::new();
            let script = engine.compile(HPS_LOOP).unwrap();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            let flag = Arc::new(Flag::default());
            let wake = Arc::clone(&flag) as Arc<dyn crate::host_pending::Wake>;
            handle.set_waker(Some(ExecutionWaker::new(wake))).unwrap();
            let take = || flag.0.swap(false, std::sync::atomic::Ordering::SeqCst);
            // waker だけで動く host（`AuditBackpressure` は waker が鳴るまで poll しない）。
            let mut backpressure = 0;
            let outcome = loop {
                take();
                match handle.poll(PollSlice::default()).unwrap() {
                    PollResult::Terminal { outcome, .. } => break outcome,
                    result => {
                        assert!(hps_waiting(&result), "{result:?}");
                        backpressure += 1;
                        if !take() {
                            assert!(sink.ack() && take(), "host が起きない");
                        }
                    }
                }
            };
            assert_eq!(outcome, ExecutionOutcome::Completed);
            assert!(backpressure > 1);
            let log = sink.log();
            assert_eq!(outcome_of(&log), TerminalOutcome::Completed);
            // queue 上限の区切りでは、`Pending` でも組は増えない（開始と terminal の区切りの分だけ増える）。
            let pairs = backpressure_yields(&log);
            let sink = HandleSink::acking();
            let engine = hps_engine(&sink, |budget| budget.max_pending_bytes = 1);
            let mut context = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            while !matches!(
                handle.poll(PollSlice::default()).unwrap(),
                PollResult::Terminal { .. }
            ) {}
            let base = backpressure_yields(&sink.log());
            assert!(base > 1);
            let extra = if reply == Reply::Pend { 2 } else { 0 };
            assert_eq!(pairs, base + extra);
        }
    }

    /// 最初の slice の後の、最初の ack の待ちまで進める。
    fn hps_poll_until_slice_wait(handle: &mut ExecutionHandle<'_, '_, '_>, sink: &HandleSink) {
        while handle.usage().committed.fuel == 0 {
            assert!(hps_waiting(
                &handle.poll(PollSlice { max_fuel: 16 }).unwrap()
            ));
            if handle.usage().committed.fuel == 0 {
                assert!(sink.ack());
            }
        }
    }

    #[test]
    fn hps_at_03_deadline_while_waiting() {
        let slice = PollSlice { max_fuel: 16 };
        let past = 31 * 1_000_000_000;
        let run = |drive: &mut dyn FnMut(
            &mut ExecutionHandle<'_, '_, '_>,
            &HandleSink,
            &FakeClock,
        ) -> ExecutionOutcome| {
            let sink = HandleSink::pending();
            let engine = hps_engine(&sink, |_| {});
            let clock = Arc::new(FakeClock::new());
            let mut context = deadline_context(&clock);
            let script = engine.compile(HPS_LOOP).unwrap();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            hps_poll_until_slice_wait(&mut handle, &sink);
            let outcome = drive(&mut handle, &sink, &clock);
            let submitted = sink.submits();
            assert_eq!(handle.poll(slice), Err(HandleError::Terminal));
            drop(handle);
            assert_eq!(sink.submits(), submitted, "終わった後に submit しない");
            let recorded = assert_stream(&journal(&engine));
            (outcome, recorded)
        };
        let terminal = |handle: &mut ExecutionHandle<'_, '_, '_>| match handle.poll(slice) {
            Ok(PollResult::Terminal { outcome, .. }) => outcome,
            other => panic!("terminal を期待: {other:?}"),
        };
        // Terminal が submit されるまで ack を続ける。
        let decide = |handle: &mut ExecutionHandle<'_, '_, '_>, sink: &HandleSink| {
            while !matches!(sink.events().last(), Some(AuditEvent::Terminal { .. })) {
                sink.ack();
                assert!(matches!(handle.poll(slice), Ok(PollResult::Yielded { .. })));
            }
        };

        // 結果が決まる前の deadline。
        let (outcome, recorded) = run(&mut |handle, _, clock| {
            clock.advance(past);
            terminal(handle)
        });
        assert_eq!(outcome, BACKPRESSURE_DEADLINE);
        assert!(matches!(
            recorded,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                context_committed: false,
                error: None,
                ..
            }
        ));

        // `Cancelled` に決まった後は待ち、deadline で終わる。journal の Terminal は増えない。
        let (outcome, recorded) = run(&mut |handle, sink, clock| {
            handle.cancellation_token().cancel();
            decide(handle, sink);
            for _ in 0..3 {
                assert!(hps_waiting(&handle.poll(slice).unwrap()));
            }
            clock.advance(past);
            terminal(handle)
        });
        assert_eq!(outcome, BACKPRESSURE_DEADLINE);
        assert!(matches!(
            recorded,
            AuditEvent::Terminal {
                outcome: TerminalOutcome::Cancelled,
                ..
            }
        ));

        // `DeadlineExceeded` に決まった後は、次の poll までの ack で分かれる。
        for acked in [true, false] {
            let (outcome, _) = run(&mut |handle, sink, clock| {
                sink.ack();
                clock.advance(past);
                decide(handle, sink);
                if acked {
                    assert!(sink.ack());
                }
                terminal(handle)
            });
            let expected = if acked {
                ExecutionOutcome::DeadlineExceeded
            } else {
                BACKPRESSURE_DEADLINE
            };
            assert_eq!(outcome, expected);
        }
    }

    #[test]
    fn hps_at_04_journal_has_one_terminal_after_failure() {
        let is_charge = |e: &AuditEnvelope| matches!(e.event, AuditEvent::BudgetCharged { .. });
        // commit の後の `BudgetCharged` の配送が失敗する。
        let sink = HandleSink::new(move |e| {
            if is_charge(e) {
                Reply::Fail
            } else {
                Reply::Ack
            }
        });
        let engine = hps_engine(&sink, |_| {});
        let mut context = ExecutionContext::new();
        let script = engine.compile("let a = 1\n").unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        assert!(matches!(
            poll_to_terminal(&mut handle),
            ExecutionOutcome::AuditFailure {
                error: AuditFailure::Sink
            }
        ));
        drop(handle);
        assert!(matches!(binding(&context, "a"), Some(Value::Int(1))));
        assert!(matches!(
            assert_stream(&journal(&engine)),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                context_committed: true,
                import_graph_hash: Some(_),
                ..
            }
        ));

        // commit の前の失敗。
        let mut context = prepared(&Engine::new(), ExecutionContext::new());
        let sink = HandleSink::new(move |e| {
            if is_charge(e) {
                Reply::Fail
            } else {
                Reply::Ack
            }
        });
        let engine = hps_engine(&sink, |_| {});
        let script = engine.compile(FAILING).unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        poll_to_terminal(&mut handle);
        drop(handle);
        assert_rolled_back(&context);
        assert!(matches!(
            assert_stream(&journal(&engine)),
            AuditEvent::Terminal {
                outcome: TerminalOutcome::AuditFailure,
                context_committed: false,
                ..
            }
        ));

        // `Yielded(HostCallPending)` の配送が `Pending` のまま cancel する。
        let sink = HandleSink::new(|e| match &e.event {
            AuditEvent::Yielded {
                reason: AuditYieldReason::HostCallPending { .. },
                ..
            } => Reply::Pend,
            _ => Reply::Ack,
        });
        let engine = hps_engine(&sink, |_| {});
        let mut context = host_context();
        let script = engine.compile("let r = h()\n").unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        let slice = PollSlice::default();
        assert!(hps_waiting(&handle.poll(slice).unwrap()));
        let submitted = sink.submits();
        handle.cancellation_token().cancel();
        assert_eq!(poll_to_terminal(&mut handle), BACKPRESSURE_DEADLINE);
        assert_eq!(sink.submits(), submitted);
        let journal = journal(&engine);
        assert_eq!(outcome_of(&journal), TerminalOutcome::AuditFailure);
        assert!(matches!(
            journal[journal.len() - 2].event,
            AuditEvent::HostCallFinished {
                outcome: HostCallOutcome::Detached,
                ..
            }
        ));
    }

    // audit-handle-close-reserve（HCR-AT-02・03）: 開いた host call を閉じる event の予約。

    /// 待ちの間にすること。
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum HcrEnd {
        Complete,
        Cancel,
        Drop,
    }

    /// `h()` と clock を grant した context。
    fn hcr_context() -> ExecutionContext {
        let mut context = host_context();
        let policy = std::num::NonZeroU128::new(5).unwrap();
        let clock = crate::capability::FixedClock::new(policy, std::time::SystemTime::UNIX_EPOCH);
        context.set_capabilities(
            crate::capability::CapabilitySet::builder()
                .grant_host_function(crate::HostFunctionId::new(
                    std::num::NonZeroU128::new(1).unwrap(),
                ))
                .unwrap()
                .clock(Arc::new(clock))
                .unwrap()
                .build(),
        );
        context
    }

    /// `text` を最後まで流す。`h()` の待ちに入ったら `end` のとおりにする。drop なら結果は `None`。
    fn hcr_run(engine: &Engine, text: &str, end: HcrEnd) -> Option<ExecutionOutcome> {
        COMPLETERS.with(|c| c.borrow_mut().clear());
        let mut context = hcr_context();
        let script = engine.compile(text).unwrap();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        for _ in 0..100 {
            match handle.poll(PollSlice::default()).unwrap() {
                PollResult::Terminal { outcome, .. } => return Some(outcome),
                PollResult::Yielded {
                    reason: YieldReason::HostCallPending { .. },
                    ..
                } => match end {
                    HcrEnd::Complete => {
                        if let Some(completer) = COMPLETERS.with(|c| c.borrow_mut().pop()) {
                            completer.complete(Ok(Value::Int(1)));
                        }
                    }
                    HcrEnd::Cancel => {
                        handle.cancellation_token().cancel();
                    }
                    HcrEnd::Drop => return None,
                },
                _ => {}
            }
        }
        panic!("終わらない: {text:?} {end:?}");
    }

    /// 入ったすべての `HostCallStarted` に、同じ `call_id` の Decision・Finished が 1 件ずつこの順で
    /// Terminal より前にある。入った call の数を返す。
    fn hcr_assert_closed(envelopes: &[AuditEnvelope]) -> usize {
        assert_stream(envelopes);
        let kinds: Vec<(u64, u8)> = envelopes
            .iter()
            .filter_map(|e| match &e.event {
                AuditEvent::HostCallStarted { call_id, .. } => Some((*call_id, 0)),
                AuditEvent::CapabilityDecision { call_id, .. } => Some((call_id.unwrap(), 1)),
                AuditEvent::HostCallFinished { call_id, .. } => Some((*call_id, 2)),
                _ => None,
            })
            .collect();
        let calls: std::collections::BTreeSet<u64> = kinds.iter().map(|(id, _)| *id).collect();
        for call in &calls {
            let own: Vec<u8> = kinds
                .iter()
                .filter(|(id, _)| id == call)
                .map(|(_, kind)| *kind)
                .collect();
            assert_eq!(own, [0, 1, 2], "call {call}: {kinds:?}");
        }
        calls.len()
    }

    #[test]
    fn hcr_at_02_open_host_calls_close_before_audit_failure_terminal() {
        const SINGLE: &str = "let r = h()\nlet s = 1\n";
        // 再開で文を評価し直すので、`h()` の待ちの間に `now()` の triple がもう一度入る。
        const NESTED: &str = "let r = [now(), h()]\n";
        // (script, 待ちの間にすること, 予約が無いと閉じずに終わっていた値, 本来の結果になる最小の値)
        let cases: [(&str, HcrEnd, &[u64], u64); 4] = [
            (SINGLE, HcrEnd::Complete, &[8, 9, 10, 11, 12], 15),
            (SINGLE, HcrEnd::Cancel, &[8, 9, 10, 11], 12),
            (SINGLE, HcrEnd::Drop, &[8, 9, 10, 11], 12),
            (NESTED, HcrEnd::Complete, &[13, 14, 15, 16, 17, 18, 21], 25),
        ];
        for (text, end, unclosed, normal_from) in cases {
            for max_events in 4..=normal_from + 2 {
                let what = format!("{text:?} {end:?} max_events {max_events}");
                let sink = HandleSink::acking();
                let engine = hps_engine(&sink, |budget| budget.max_events = max_events);
                let outcome = hcr_run(&engine, text, end);
                let journal = journal(&engine);
                let calls = hcr_assert_closed(&journal);
                assert_eq!(sink.log(), journal, "{what}");
                let terminal = outcome_of(&journal);
                if max_events < normal_from {
                    assert_eq!(terminal, TerminalOutcome::AuditFailure, "{what}");
                    if let Some(outcome) = outcome {
                        let error = AuditFailure::BudgetExceeded;
                        assert_eq!(outcome, ExecutionOutcome::AuditFailure { error }, "{what}");
                    }
                } else {
                    let expected = match end {
                        HcrEnd::Complete => TerminalOutcome::Completed,
                        HcrEnd::Cancel | HcrEnd::Drop => TerminalOutcome::Cancelled,
                    };
                    assert_eq!(terminal, expected, "{what}");
                }
                if max_events == 4 {
                    assert_eq!(calls, 0, "最初の triple も入らない値から: {what}");
                }
                if unclosed.contains(&max_events) {
                    assert!(calls > 0, "{what}");
                }
            }
        }

        // 既定の予算で、内側の call（2 回目の `now()`、operation ID 2）の 3 event のそれぞれに sink が
        // `Failed` を返す。
        for failing in 0..3 {
            let sink = HandleSink::new(move |e| {
                let kind = match &e.event {
                    AuditEvent::HostCallStarted {
                        operation_id: 2, ..
                    } => 0,
                    AuditEvent::CapabilityDecision {
                        operation_id: 2, ..
                    } => 1,
                    AuditEvent::HostCallFinished {
                        operation_id: 2, ..
                    } => 2,
                    _ => return Reply::Ack,
                };
                if kind == failing {
                    Reply::Fail
                } else {
                    Reply::Ack
                }
            });
            let engine = hps_engine(&sink, |_| {});
            let error = AuditFailure::Sink;
            assert_eq!(
                hcr_run(&engine, NESTED, HcrEnd::Complete),
                Some(ExecutionOutcome::AuditFailure { error })
            );
            let journal = journal(&engine);
            assert_eq!(hcr_assert_closed(&journal), 3, "failing {failing}");
            assert_eq!(outcome_of(&journal), TerminalOutcome::AuditFailure);
            // 失敗した sink へは以後 submit しない。
            assert_eq!(sink.log(), journal[..sink.submits()]);
            assert!(sink.submits() < journal.len());
        }
    }

    #[test]
    fn hcr_at_03_unacked_yield_failure_closes_host_call_at_minimum_budget() {
        let is_host_yield = |e: &AuditEnvelope| {
            matches!(
                e.event,
                AuditEvent::Yielded {
                    reason: AuditYieldReason::HostCallPending { .. },
                    ..
                }
            )
        };
        // `Yielded(HostCallPending)` が journal に入る最小の `max_events` で止まる。
        let found = (4..=20).find(|&max_events| {
            let sink = HandleSink::new(move |e| {
                if is_host_yield(e) {
                    Reply::Pend
                } else {
                    Reply::Ack
                }
            });
            let engine = hps_engine(&sink, |budget| budget.max_events = max_events);
            let mut context = host_context();
            let script = engine.compile("let r = h()\n").unwrap();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            let result = handle.poll(PollSlice::default()).unwrap();
            if !journal(&engine).iter().any(is_host_yield) {
                return false;
            }
            assert!(hps_waiting(&result), "{result:?}");
            handle.cancellation_token().cancel();
            assert_eq!(poll_to_terminal(&mut handle), BACKPRESSURE_DEADLINE);
            let journal = journal(&engine);
            assert_eq!(hcr_assert_closed(&journal), 1);
            assert_eq!(outcome_of(&journal), TerminalOutcome::AuditFailure);
            assert!(matches!(
                journal[journal.len() - 2].event,
                AuditEvent::HostCallFinished {
                    outcome: HostCallOutcome::Detached,
                    ..
                }
            ));
            assert_eq!(journal.len() as u64, max_events, "予約ちょうどまで使う");
            true
        });
        assert!(found.is_some(), "Yielded が入る値まで流した");
    }

    #[test]
    fn hps_at_04_audit_budget_overflow_submits_failure_terminal_once() {
        for reply in [Reply::Ack, Reply::Pend] {
            let sink = HandleSink::new(move |_| reply);
            let engine = hps_engine(&sink, |budget| budget.max_events = 8);
            let mut context = ExecutionContext::new();
            let script = engine.compile(HPS_LOOP).unwrap();
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            let outcome = loop {
                match handle.poll(PollSlice { max_fuel: 16 }).unwrap() {
                    PollResult::Terminal { outcome, .. } => break outcome,
                    _ => {
                        sink.ack();
                    }
                }
            };
            assert_eq!(
                outcome,
                ExecutionOutcome::AuditFailure {
                    error: AuditFailure::BudgetExceeded
                }
            );
            assert_eq!(outcome_of(&sink.log()), TerminalOutcome::AuditFailure);
            assert_eq!(sink.log(), journal(&engine));
        }

        // drop の中の超過。届いていた ack を取ってから、残りの event が入り切らない。
        let sink = HandleSink::new(|e| {
            if e.sequence == 1 {
                Reply::Pend
            } else {
                Reply::Ack
            }
        });
        let engine = hps_engine(&sink, |budget| budget.max_events = 3);
        let script = engine.compile(HPS_LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        assert!(hps_waiting(
            &handle.poll(PollSlice { max_fuel: 16 }).unwrap()
        ));
        assert!(sink.ack());
        drop(handle);
        assert_eq!(outcome_of(&sink.log()), TerminalOutcome::AuditFailure);
        let mut fresh = ExecutionContext::new();
        assert!(
            engine
                .create_execution(&script, &mut fresh, hps_request())
                .is_ok(),
            "Engine は続けて使える"
        );
    }

    #[test]
    fn hps_at_04_unwound_poll_drops_as_internal_failure() {
        /// `now()` で panic する clock。
        struct PanicClock(Arc<FakeClock>, std::sync::atomic::AtomicBool);
        impl crate::budget::MonotonicClock for PanicClock {
            fn clock_id(&self) -> u64 {
                self.0.clock_id()
            }
            fn now(&self) -> crate::budget::MonotonicInstant {
                assert!(
                    !self.1.load(std::sync::atomic::Ordering::SeqCst),
                    "injected clock panic (test only)"
                );
                self.0.now()
            }
        }
        let sink = HandleSink::acking();
        let engine = hps_engine(&sink, |_| {});
        let script = engine.compile(HPS_LOOP).unwrap();
        let inner = Arc::new(FakeClock::new());
        let config = BudgetConfig::standard(inner.as_ref()).unwrap();
        let clock = Arc::new(PanicClock(inner, false.into()));
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_deadline_clock(clock.clone());
        let mut context = ExecutionContext { evaluator };
        let mut handle = engine
            .create_execution(&script, &mut context, hps_request())
            .unwrap();
        clock.1.store(true, std::sync::atomic::Ordering::SeqCst);
        let slice = PollSlice { max_fuel: 16 };
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle.poll(slice)));
        assert!(unwound.is_err());
        clock.1.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(
            handle.poll(slice),
            Err(HandleError::InvalidState { .. })
        ));
        drop(handle);
        assert_eq!(outcome_of(&sink.log()), TerminalOutcome::InternalFailure);
    }

    #[test]
    fn hps_at_05_sinkless_engine_keeps_audit_buffer_empty() {
        let mut context = ExecutionContext::new();
        let sink = HandleSink::acking();
        let audited = hps_engine(&sink, |_| {});
        let plain = Engine::new();
        let script = plain.compile(HPS_LOOP).unwrap();
        // 監査付きの execution に使った context（完了と drop）も、sink の無い Engine では溜めない。
        for (engine, polls) in [
            (&plain, None),
            (&audited, None),
            (&audited, Some(1)),
            (&plain, None),
        ] {
            let mut handle = engine
                .create_execution(&script, &mut context, hps_request())
                .unwrap();
            match polls {
                None => {
                    poll_to_terminal(&mut handle);
                }
                Some(_) => {
                    handle.poll(PollSlice { max_fuel: 16 }).unwrap();
                }
            }
            drop(handle);
            assert!(context.evaluator.drain_audit_events().is_empty());
            assert_eq!(context.evaluator.audit_queue_bytes(), None);
        }
    }
}

/// audit-yield-emission-engine-poll（YEP-AT-03・05）: 公開 API から届かない case（評価器の buffer・
/// audit drain queue の計上・記録の失敗）。stream の形は `tests/audit_handle_yield.rs`。
#[cfg(test)]
mod yep_tests {
    use super::handle_audit_sink::{HandleSink, execution_id, outcome_of};
    use super::*;
    use crate::audit::{AuditEvent, AuditYieldReason, TerminalOutcome};

    const LOOP: &str = "let i = 0\nwhile i < 30\n  i = i + 1\nend\n";

    fn limits(active: usize, queued: usize) -> EngineLimits {
        EngineLimits {
            max_active_executions: std::num::NonZeroUsize::new(active).unwrap(),
            max_queued_executions: queued,
            default_slice_fuel: std::num::NonZeroU64::new(10_000).unwrap(),
        }
    }

    fn small() -> PollSlice {
        PollSlice { max_fuel: 16 }
    }

    fn request(id: u128) -> ExecutionRequest {
        ExecutionRequest::new().with_execution_id(execution_id(id))
    }

    fn audited(sink: &Arc<HandleSink>, limits: EngineLimits) -> Engine {
        Engine::with_audit_sink(limits, Arc::clone(sink) as Arc<dyn AuditSink>)
    }

    fn buffered(handle: &ExecutionHandle<'_, '_, '_>) -> Vec<AuditEvent> {
        handle.context.evaluator.audit_buffered_events().to_vec()
    }

    #[test]
    fn yep_at_03_pause_flushes_and_merges_without_growing_buffer() {
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 1));
        let script = engine.compile(LOOP).unwrap();
        let (mut first_context, mut second_context) =
            (ExecutionContext::new(), ExecutionContext::new());
        let _first = engine
            .create_execution(&script, &mut first_context, request(1))
            .unwrap();
        let mut second = engine
            .create_execution(&script, &mut second_context, request(2))
            .unwrap();
        second.poll(small()).unwrap();
        second.pause().unwrap();
        // pause の前に accumulator を flush し、buffer の末尾が Yielded(HostPaused)。
        assert_eq!(second.context.evaluator.audit_buffered_counts().1, 0);
        assert!(matches!(
            buffered(&second).last(),
            Some(AuditEvent::Yielded {
                reason: AuditYieldReason::HostPaused,
                ..
            })
        ));
        second.resume().unwrap();
        let len = buffered(&second).len();
        let bytes = second.context.evaluator.audit_queue_bytes();
        for _ in 0..3 {
            second.pause().unwrap();
            second.resume().unwrap();
            // 何も積まない待ちの poll を挟む。
            second.poll(small()).unwrap();
            assert_eq!(buffered(&second).len(), len);
            assert_eq!(second.context.evaluator.audit_queue_bytes(), bytes);
        }
        let events = buffered(&second);
        let pauses = events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    AuditEvent::Yielded {
                        reason: AuditYieldReason::HostPaused,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(pauses, 1, "{events:#?}");
    }

    #[test]
    fn yep_at_03_record_failure_in_pause_becomes_audit_failure() {
        // 次の poll で AuditFailure。
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 0));
        let script = engine.compile(LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, request(1))
            .unwrap();
        handle.poll(small()).unwrap();
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        handle.resume().unwrap();
        assert_eq!(
            handle.poll(small()).unwrap(),
            PollResult::Terminal {
                outcome: ExecutionOutcome::AuditFailure {
                    error: AuditFailure::InvariantViolation
                },
                usage: handle.context.budget_usage(),
            }
        );
        drop(handle);
        assert_eq!(outcome_of(&sink.log()), TerminalOutcome::AuditFailure);

        // callback の外の drop でも AuditFailure で閉じ、Terminal を 1 回 submit する。Engine は
        // 監査できる状態のまま（issue #833 の Q1=A）。
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 0));
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, request(1))
            .unwrap();
        handle.poll(small()).unwrap();
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        drop(handle);
        assert_eq!(outcome_of(&sink.log()), TerminalOutcome::AuditFailure);
        let terminals = sink
            .events()
            .iter()
            .filter(|e| matches!(e, AuditEvent::Terminal { .. }))
            .count();
        assert_eq!(terminals, 1);
        let mut context = ExecutionContext::new();
        assert!(
            engine
                .create_execution(&script, &mut context, request(2))
                .is_ok()
        );
    }

    fn started_count(sink: &HandleSink) -> usize {
        sink.events()
            .iter()
            .filter(|e| matches!(e, AuditEvent::ExecutionStarted { .. }))
            .count()
    }

    #[test]
    /// YEP-AT-03（issue #840 の Q1=A）: 一度も `poll` していない handle に控えた失敗を立てると、
    /// callback の外の drop でも次の `poll` でも、sink の log は Started（sequence 0）から
    /// `Terminal(AuditFailure)` までで、Started が 1 回だけ届き、sequence に欠番が無い。
    fn yep_at_03_deferred_failure_before_first_poll_keeps_started() {
        use super::handle_audit_sink::assert_stream;
        for poll_instead_of_drop in [false, true] {
            let sink = HandleSink::acking();
            let engine = audited(&sink, limits(1, 0));
            let script = engine.compile(LOOP).unwrap();
            let mut context = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut context, request(1))
                .unwrap();
            handle.context.evaluator.exhaust_yield_poll_index_for_test();
            handle.pause().unwrap();
            assert!(handle.audit.as_ref().unwrap().is_marked());
            assert_eq!(sink.submits(), 0);
            if poll_instead_of_drop {
                handle.resume().unwrap();
                assert!(matches!(
                    handle.poll(small()).unwrap(),
                    PollResult::Terminal {
                        outcome: ExecutionOutcome::AuditFailure { .. },
                        ..
                    }
                ));
            }
            drop(handle);
            let log = sink.log();
            assert!(
                matches!(
                    assert_stream(&log),
                    AuditEvent::Terminal {
                        outcome: TerminalOutcome::AuditFailure,
                        ..
                    }
                ),
                "{:#?}",
                sink.events()
            );
            assert_eq!(log[0].sequence, 0);
            assert_eq!(started_count(&sink), 1);
            // Engine は監査できる状態のまま。
            let mut context = ExecutionContext::new();
            assert!(
                engine
                    .create_execution(&script, &mut context, request(2))
                    .is_ok()
            );
        }
    }

    #[test]
    /// YEP-AT-03（issue #840 の Q1=A）: 一度 `poll` して Started を配送した後に控えた失敗を立てた
    /// handle の drop と `poll` でも、Started は 1 回だけ届く。
    fn yep_at_03_deferred_failure_after_first_poll_sends_started_once() {
        use super::handle_audit_sink::assert_stream;
        for poll_instead_of_drop in [false, true] {
            let sink = HandleSink::acking();
            let engine = audited(&sink, limits(1, 0));
            let script = engine.compile(LOOP).unwrap();
            let mut context = ExecutionContext::new();
            let mut handle = engine
                .create_execution(&script, &mut context, request(1))
                .unwrap();
            handle.poll(small()).unwrap();
            assert_eq!(started_count(&sink), 1);
            handle.context.evaluator.exhaust_yield_poll_index_for_test();
            handle.pause().unwrap();
            if poll_instead_of_drop {
                handle.resume().unwrap();
                handle.poll(small()).unwrap();
            }
            drop(handle);
            let log = sink.log();
            assert!(matches!(
                assert_stream(&log),
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::AuditFailure,
                    ..
                }
            ));
            assert_eq!(started_count(&sink), 1);
        }
    }

    #[test]
    /// YEP-AT-03（issue #840 の Q1=A の (b)）: 一度も `poll` していない handle の Started の submit が
    /// `Pending` なら、控えた失敗を閉じる drop は Terminal を submit せず、Started だけの列で止まる。
    fn yep_at_03_deferred_failure_started_pending_submits_no_terminal() {
        let sink = HandleSink::pending();
        let engine = audited(&sink, limits(1, 0));
        let script = engine.compile(LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, request(1))
            .unwrap();
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        drop(handle);
        let events = sink.events();
        assert_eq!(sink.submits(), 1, "{events:#?}");
        assert!(matches!(events[0], AuditEvent::ExecutionStarted { .. }));
    }

    /// callback の中で、控えた失敗を持つ handle を drop する sink（issue #833 の Q1=A）。
    struct DropInCallback {
        inner: Arc<HandleSink>,
    }

    impl AuditSink for DropInCallback {
        fn submit(
            &self,
            batch: Arc<[crate::audit::AuditEnvelope]>,
            waker: crate::audit::AuditWaker,
        ) -> crate::audit::AuditSubmit {
            drop(DEFERRED_HANDLE.with(|slot| slot.borrow_mut().take()));
            self.inner.submit(batch, waker)
        }
    }

    thread_local! {
        static DEFERRED_HANDLE: std::cell::RefCell<Option<ExecutionHandle<'static, 'static, 'static>>> =
            const { std::cell::RefCell::new(None) };
    }

    #[test]
    /// YEP-AT-03（issue #833 の Q1=A）: 同じ Engine の sink callback の中で、控えた失敗を持つ handle を
    /// drop すると、その drop からの submit は 0 回で、Engine は監査できない状態になる。
    fn yep_at_03_deferred_failure_dropped_in_callback_is_not_submitted() {
        let inner = HandleSink::acking();
        let sink = Arc::new(DropInCallback {
            inner: Arc::clone(&inner),
        });
        let engine: &'static Engine = Box::leak(Box::new(Engine::with_audit_sink(
            limits(4, 0),
            Arc::clone(&sink) as Arc<dyn AuditSink>,
        )));
        let script: &'static CompiledScript = Box::leak(Box::new(engine.compile(LOOP).unwrap()));
        let context: &'static mut ExecutionContext = Box::leak(Box::new(ExecutionContext::new()));
        let mut deferred = engine
            .create_execution(script, context, request(8))
            .unwrap();
        deferred
            .context
            .evaluator
            .exhaust_yield_poll_index_for_test();
        deferred.pause().unwrap();
        assert!(deferred.audit.as_ref().unwrap().is_marked());
        DEFERRED_HANDLE.with(|slot| *slot.borrow_mut() = Some(deferred));

        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(script, &mut context, request(7))
            .unwrap();
        handle.poll(small()).unwrap();
        assert!(DEFERRED_HANDLE.with(|slot| slot.borrow().is_none()));
        assert!(
            inner
                .log()
                .iter()
                .all(|e| e.execution_id == execution_id(7)),
            "callback の中で drop した handle の event は submit しない: {:#?}",
            inner.events()
        );
        drop(handle);
        let mut context = ExecutionContext::new();
        assert_eq!(
            engine
                .create_execution(script, &mut context, request(9))
                .err(),
            Some(StartError::AuditUnavailable)
        );
        let mut context = ExecutionContext::new();
        assert_eq!(
            engine.start(script, &mut context, request(10)).err(),
            Some(StartError::AuditUnavailable)
        );
    }

    #[test]
    /// YEP-AT-05: sink の無い Engine は、待ち・pause・resume を含めても評価器の監査の buffer が 0 のまま。
    fn yep_at_05_sinkless_engine_buffers_nothing() {
        let engine = Engine::with_limits(limits(2, 1));
        let script = engine.compile(LOOP).unwrap();
        let mut contexts = [
            ExecutionContext::new(),
            ExecutionContext::new(),
            ExecutionContext::new(),
        ];
        let [c1, c2, c3] = &mut contexts;
        let mut first = engine.create_execution(&script, c1, request(1)).unwrap();
        let mut second = engine.create_execution(&script, c2, request(2)).unwrap();
        let mut third = engine.create_execution(&script, c3, request(3)).unwrap();
        let zero = (0, 0);
        // admission 待ち・非 head・pause・resume。
        assert!(matches!(
            third.poll(small()).unwrap(),
            PollResult::Yielded {
                reason: YieldReason::AdmissionQueued { .. },
                ..
            }
        ));
        third.pause().unwrap();
        third.resume().unwrap();
        first.poll(small()).unwrap();
        assert!(matches!(
            second.poll(small()).unwrap(),
            PollResult::Yielded {
                reason: YieldReason::SchedulerPreempted,
                ..
            }
        ));
        second.pause().unwrap();
        second.resume().unwrap();
        for handle in [&first, &second, &third] {
            assert_eq!(handle.context.evaluator.audit_buffered_counts(), zero);
        }
        let mut done = [false; 3];
        for _ in 0..100_000 {
            for (i, handle) in [&mut first, &mut second, &mut third]
                .into_iter()
                .enumerate()
            {
                if !done[i] {
                    done[i] = matches!(handle.poll(small()).unwrap(), PollResult::Terminal { .. });
                    assert_eq!(handle.context.evaluator.audit_buffered_counts(), zero);
                }
            }
            if done.iter().all(|d| *d) {
                break;
            }
        }
        assert!(done.iter().all(|d| *d));
    }

    fn backpressured(result: &PollResult) -> bool {
        matches!(
            result,
            PollResult::Yielded {
                reason: YieldReason::AuditBackpressure,
                ..
            }
        )
    }

    fn audit_failure(result: &PollResult, error: AuditFailure) -> bool {
        matches!(
            result,
            PollResult::Terminal {
                outcome: ExecutionOutcome::AuditFailure { error: e },
                ..
            } if *e == error
        )
    }

    fn ends_with_audit_failure(sink: &HandleSink) {
        use super::handle_audit_sink::assert_stream;
        let log = sink.log();
        assert!(
            matches!(
                assert_stream(&log),
                AuditEvent::Terminal {
                    outcome: TerminalOutcome::AuditFailure,
                    ..
                }
            ),
            "{:#?}",
            sink.events()
        );
        let terminals = sink
            .events()
            .iter()
            .filter(|e| matches!(e, AuditEvent::Terminal { .. }))
            .count();
        assert_eq!(terminals, 1);
    }

    /// sequence 2 にだけ `Pend` を返す sink の handle を、ack 待ち（`Yielded(AuditBackpressure)`）まで
    /// 進めて、`pause` の中の記録の失敗の印を立てる。
    fn marked_while_waiting<'e, 's, 'c>(
        engine: &'e Engine,
        script: &'s CompiledScript,
        context: &'c mut ExecutionContext,
        sink: &HandleSink,
    ) -> ExecutionHandle<'e, 's, 'c> {
        let mut handle = engine
            .create_execution(script, context, request(1))
            .unwrap();
        while !backpressured(&handle.poll(small()).unwrap()) {}
        assert!(sink.is_waiting());
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        assert!(handle.audit.as_ref().unwrap().is_marked());
        handle
    }

    fn pend_at_two() -> Arc<HandleSink> {
        HandleSink::new(|envelope| {
            if envelope.sequence == 2 {
                super::handle_audit_sink::Reply::Pend
            } else {
                super::handle_audit_sink::Reply::Ack
            }
        })
    }

    #[test]
    /// YEP-AT-03（issue #844 の Q1=A）: ack 待ちの handle に印を立てると、ack の前の `poll` は
    /// ticket を取り消さずに待ち、ack を取り出した `poll` で `AuditFailure { InvariantViolation }` に
    /// なり、Terminal が 1 件届く。Engine は監査できる状態のまま。
    fn yep_at_03_mark_while_waiting_for_ack_delivers_terminal() {
        for poll_before_ack in [false, true] {
            let sink = pend_at_two();
            let engine = audited(&sink, limits(1, 0));
            let script = engine.compile(LOOP).unwrap();
            let mut context = ExecutionContext::new();
            let mut handle = marked_while_waiting(&engine, &script, &mut context, &sink);
            let submits = sink.submits();
            handle.resume().unwrap();
            if poll_before_ack {
                for _ in 0..3 {
                    assert!(backpressured(&handle.poll(small()).unwrap()));
                }
                assert!(sink.is_waiting(), "ticket は取り消さない");
                assert_eq!(sink.submits(), submits);
            }
            assert!(sink.ack());
            assert!(audit_failure(
                &handle.poll(small()).unwrap(),
                AuditFailure::InvariantViolation
            ));
            drop(handle);
            ends_with_audit_failure(&sink);
            let mut context = ExecutionContext::new();
            assert!(
                engine
                    .create_execution(&script, &mut context, request(2))
                    .is_ok()
            );
        }
    }

    #[test]
    /// YEP-AT-03（issue #844 の Q1=A）: ack 待ちの handle に印を立て、ack の後に callback の外で drop
    /// しても Terminal が 1 件届く。
    fn yep_at_03_mark_while_waiting_then_ack_and_drop() {
        for resumed in [false, true] {
            let sink = pend_at_two();
            let engine = audited(&sink, limits(1, 0));
            let script = engine.compile(LOOP).unwrap();
            let mut context = ExecutionContext::new();
            let mut handle = marked_while_waiting(&engine, &script, &mut context, &sink);
            if resumed {
                handle.resume().unwrap();
            }
            assert!(sink.ack());
            drop(handle);
            ends_with_audit_failure(&sink);
            let mut context = ExecutionContext::new();
            assert!(
                engine
                    .create_execution(&script, &mut context, request(2))
                    .is_ok()
            );
        }
    }

    #[test]
    /// YEP-AT-03（PR #845 の Q2=A）: 印の後に cancel した ack 待ちの handle は、ack の前の `poll` で
    /// `AuditFailure { BackpressureDeadline }` になる。
    fn yep_at_03_cancel_after_mark_fails_with_backpressure_deadline() {
        let sink = pend_at_two();
        let engine = audited(&sink, limits(1, 0));
        let script = engine.compile(LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = marked_while_waiting(&engine, &script, &mut context, &sink);
        handle.resume().unwrap();
        handle.cancellation_token().cancel();
        assert!(audit_failure(
            &handle.poll(small()).unwrap(),
            AuditFailure::BackpressureDeadline
        ));
    }

    #[test]
    /// YEP-AT-03（PR #845 の Q3=A）: cancel で `Cancelled` に決まった Terminal が Terminal でない
    /// event の ack を待っている handle に印を立てると、ack の前の `poll` は（cancel の token が
    /// 立ったままでも）待ち、ack の後の `poll` で `AuditFailure` になる。
    fn yep_at_03_mark_after_cancel_decided_waits_for_ack() {
        let sink = HandleSink::pending();
        let engine = audited(&sink, limits(1, 0));
        let script = engine.compile(LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, request(1))
            .unwrap();
        while handle.usage().committed.fuel == 0 {
            assert!(backpressured(&handle.poll(small()).unwrap()));
            assert!(sink.ack());
        }
        handle.cancellation_token().cancel();
        // `Cancelled` に決まり、Terminal でない event の ack を待つまで進める。
        // 前の区切りの残りの配送を含めて進める（Terminal にはならない）。
        while !handle.audit.as_ref().unwrap().waits_with_cancel_decided() {
            assert!(matches!(
                handle.poll(small()).unwrap(),
                PollResult::Yielded { .. }
            ));
            if !handle.audit.as_ref().unwrap().waits_with_cancel_decided() {
                sink.ack();
            }
        }
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        assert!(handle.audit.as_ref().unwrap().is_marked());
        handle.resume().unwrap();
        let submits = sink.submits();
        for _ in 0..3 {
            assert!(backpressured(&handle.poll(small()).unwrap()));
        }
        assert!(sink.is_waiting(), "ticket は取り消さない");
        assert_eq!(sink.submits(), submits);
        let outcome = loop {
            assert!(sink.ack());
            match handle.poll(small()).unwrap() {
                result @ PollResult::Terminal { .. } => break result,
                result => assert!(backpressured(&result)),
            }
        };
        assert!(audit_failure(&outcome, AuditFailure::InvariantViolation));
        drop(handle);
        ends_with_audit_failure(&sink);
    }

    #[test]
    /// YEP-AT-03（実装範囲 3 の (iv)）: 印の後の `pause`・`resume` は評価器の buffer の件数を変えない。
    fn yep_at_03_pause_after_mark_buffers_nothing() {
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 0));
        let script = engine.compile(LOOP).unwrap();
        let mut context = ExecutionContext::new();
        let mut handle = engine
            .create_execution(&script, &mut context, request(1))
            .unwrap();
        handle.poll(small()).unwrap();
        handle.context.evaluator.exhaust_yield_poll_index_for_test();
        handle.pause().unwrap();
        assert!(handle.audit.as_ref().unwrap().is_marked());
        let counts = handle.context.evaluator.audit_buffered_counts();
        for _ in 0..3 {
            handle.resume().unwrap();
            assert_eq!(handle.context.evaluator.audit_buffered_counts(), counts);
            handle.pause().unwrap();
            assert_eq!(handle.context.evaluator.audit_buffered_counts(), counts);
        }
        handle.resume().unwrap();
        let fuel = handle.usage().committed.fuel;
        assert!(audit_failure(
            &handle.poll(small()).unwrap(),
            AuditFailure::InvariantViolation
        ));
        assert_eq!(handle.usage().committed.fuel, fuel, "script は進まない");
        drop(handle);
        ends_with_audit_failure(&sink);
    }
}
