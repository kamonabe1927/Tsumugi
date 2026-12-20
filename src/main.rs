// production コードに unsafe を入れない（embedding-api §11 規則 6）。forbid なので下位で allow に戻せない。
#![cfg_attr(not(test), forbid(unsafe_code))]

mod cli_capability;

// fix-asr-at-03-cli-timeout: ASR-AT-03 の 3 つの観測が同じ script・legacy の上書きを使うための共有の定義。
#[cfg(test)]
#[path = "../tests/support/asr_at_03.rs"]
mod asr_at_03_fixture;

use std::env as std_env;
use std::fs;
use std::io::{self, Read, Write};
use std::sync::Arc;

use cli_capability::{
    Backend, CliInvocation, CliOutcome, Profile, Source, USAGE, WARN_VM_EXPERIMENTAL,
    build_legacy_capabilities, build_safe_capabilities, parse_cli,
};
use tsumugi::{
    BudgetConfig, CancellationToken, CapabilitySet, CompileErrors, EmbeddingContext,
    EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest, EmbeddingTraceFrame, ExecutionError,
    ExecutionId, LinkError, LinkRequest, Source as EmbeddingSource, SourceId, SyncAuditSink,
    SystemMonotonicClock,
    compiler::{Compiler, LimitedCompileError},
    embedding::CompileOptions,
    error::TsumugiError,
    lexer::Lexer,
    parser::Parser,
    token::Token,
    value::HeapToken,
    vm::Vm,
};

fn main() {
    // ツリーウォーク版の再帰がスタックを多く消費するため、
    // メインスレッド(Windows: 1MB)では不足する場合がある。
    // 十分なスタックサイズのスレッドで実行する。
    let builder = std::thread::Builder::new()
        .name("tsumugi-main".to_string())
        .stack_size(8 * 1024 * 1024); // 8MB
    let handler = match builder.spawn(run) {
        Ok(handler) => handler,
        Err(error) => {
            eprintln!("エラー: 実行スレッドを作成できません: {}", error);
            std::process::exit(1);
        }
    };
    if handler.join().is_err() {
        // パニック時（スタックオーバーフロー等）はそのまま異常終了
        std::process::exit(1);
    }
}

/// 標準出力へ書き出す。書き込めない場合は診断を出して終了する（AUD-035）
///
/// CLI自身のbannerとpromptに使う。スクリプトの`print`は構造化エラーを返すため、
/// この関数ではなくC4の`builtin_core::resolve_print`経由のStdout adapterを通る。
fn write_stdout(text: &str) {
    let mut out = io::stdout().lock();
    if let Err(error) = out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        eprintln!("エラー: 標準出力へ書き込めません: {}", error);
        std::process::exit(1);
    }
}

/// 標準入力から1行読む。読み取れない場合は診断を出して終了する（AUD-035）
///
/// 戻り値は読み取ったバイト数。0はEOF（Ctrl+D）を表す。
fn read_stdin_line(line: &mut String) -> usize {
    match io::stdin().read_line(line) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("エラー: 標準入力から読み取れません: {}", error);
            std::process::exit(1);
        }
    }
}

fn run() {
    // 非UTF-8のargvでもpanicさせず、診断して終了する（AUD-018 / AUD-035）
    let argv: Vec<String> = match std_env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect()
    {
        Ok(argv) => argv,
        Err(_) => {
            eprintln!("エラー: コマンドライン引数はUTF-8で指定してください");
            std::process::exit(1);
        }
    };

    let invocation = match parse_cli(&argv) {
        Ok(CliOutcome::Run(inv)) => inv,
        Ok(CliOutcome::Help) => {
            write_stdout(USAGE);
            write_stdout("\n");
            std::process::exit(0);
        }
        Ok(CliOutcome::Version) => {
            write_stdout(&format!("tsumugi {}\n", env!("CARGO_PKG_VERSION")));
            std::process::exit(0);
        }
        Err(error) => {
            eprintln!("{}", error);
            eprintln!("{}", USAGE);
            std::process::exit(1);
        }
    };

    // profile / options から frozen capability set を構築する（§3/§4）。構築 error（legacy の
    // secure handle 不能・root 選択曖昧など）は usage error 相当で exit 1。
    let frozen = build_capabilities(&invocation);

    // `--vm` は experimental な VM backend を選ぶ。script の開始前に stderr へ 1 行だけ知らせる
    // （embedding-api §12）。usage error / --help / --version はここへ来る前に終わる。
    if invocation.backend == Backend::Vm {
        eprintln!("{}", WARN_VM_EXPERIMENTAL);
    }

    // legacy budget 環境変数（execution-control §13）は起動時に 1 回だけ読み、全経路で共有する。
    let budget_env = LegacyBudgetEnv::read();
    budget_env.warn_if_used();

    match invocation.source {
        Source::Repl => match invocation.backend {
            Backend::Tree => run_repl(frozen, &budget_env),
            Backend::Vm => run_repl_vm(frozen, &budget_env),
        },
        Source::Stdin => {
            let source = read_stdin_source();
            match invocation.backend {
                Backend::Tree => run_source(
                    &source,
                    "<stdin>",
                    invocation.script_args,
                    frozen,
                    &budget_env,
                ),
                Backend::Vm => run_source_vm(
                    &source,
                    "<stdin>",
                    invocation.script_args,
                    frozen,
                    &budget_env,
                ),
            }
        }
        Source::File(ref path) => {
            let source = read_source_file(path);
            match invocation.backend {
                Backend::Tree => {
                    run_source(&source, path, invocation.script_args, frozen, &budget_env)
                }
                Backend::Vm => {
                    run_source_vm(&source, path, invocation.script_args, frozen, &budget_env)
                }
            }
        }
    }
}

/// legacy budget 環境変数（`TSUMUGI_MAX_*`）の CLI adapter（execution-control §13）。
///
/// 起動時に 1 回だけ process env を読んだ snapshot を持ち、各経路の [`BudgetConfig`] へ同じ
/// 上書きを適用する。library（`Evaluator` / `Vm` / embedding）は env を読まず、この adapter だけが
/// 旧環境変数の入口になる（§14 Slice 1）。`OnceLock` は使わず、execution ごとの config へ copy する。
struct LegacyBudgetEnv {
    values: Vec<(&'static str, String)>,
}

impl LegacyBudgetEnv {
    /// [`BudgetConfig::LEGACY_OVERRIDE_KEYS`] の各 key を process env から読む。
    fn read() -> Self {
        let values = BudgetConfig::LEGACY_OVERRIDE_KEYS
            .iter()
            .filter_map(|&key| std_env::var(key).ok().map(|value| (key, value)))
            .collect();
        Self { values }
    }

    /// snapshot の上書きを `config` へ適用し、適用した key を返す。
    fn apply(&self, config: &mut BudgetConfig) -> Vec<&'static str> {
        config.apply_legacy_overrides(|key| {
            self.values
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, value)| value.clone())
        })
    }

    /// 上書きが 1 つでも効くなら deprecation warning を stderr へ 1 回出す（§13）。
    fn warn_if_used(&self) {
        let applied = self.apply(&mut BudgetConfig::for_legacy(0, 0));
        if !applied.is_empty() {
            eprintln!(
                "警告: 環境変数 {} による実行予算の上書きは非推奨であり、将来のバージョンで削除されます",
                applied.join(", ")
            );
        }
    }

    /// CLI の既定 budget（[`BudgetConfig::standard`]：30s deadline + 標準上限）に上書きを適用する。
    /// deadline は `clock` と同 domain のまま（上書きは deadline を変えない）。
    fn budget(&self, clock: &dyn tsumugi::MonotonicClock) -> BudgetConfig {
        let mut budget = BudgetConfig::standard(clock)
            .expect("standard budget の生成は overflow しない限り成功する");
        self.apply(&mut budget);
        budget
    }

    /// clock を持たない VM 経路向け。§3.1 既定の上限に上書きを適用する。
    fn vm_budget(&self) -> BudgetConfig {
        let mut budget = BudgetConfig::for_legacy(tsumugi::budget::DEFAULT_TOTAL_FUEL, 1_000_000);
        self.apply(&mut budget);
        budget
    }
}

/// profile と options から frozen `CapabilitySet` を構築する。legacy は warning を stderr へ出す。
///
/// 構築に失敗した場合（legacy の secure handle 不能など）は診断を stderr へ出して exit 1。
fn build_capabilities(invocation: &CliInvocation) -> CapabilitySet {
    match invocation.profile {
        Profile::Safe => match build_safe_capabilities(&invocation.capability_options) {
            Ok(set) => set,
            Err(error) => {
                eprintln!("{}", error);
                std::process::exit(1);
            }
        },
        Profile::Legacy => match build_legacy_capabilities() {
            Ok(build) => {
                for warning in &build.warnings {
                    eprintln!("{}", warning);
                }
                build.capabilities
            }
            Err(error) => {
                eprintln!("{}", error);
                std::process::exit(1);
            }
        },
    }
}

/// ファイルから source を読む。開けない場合は診断を出して終了する。
fn read_source_file(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("エラー: ファイルを開けません: {} ({})", path, e);
            std::process::exit(1);
        }
    }
}

/// 標準入力から source 全体を読む（`-` SCRIPT）。読めない場合は診断を出して終了する。
fn read_stdin_source() -> String {
    let mut source = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut source) {
        eprintln!("エラー: 標準入力から読み取れません: {}", e);
        std::process::exit(1);
    }
    source
}

/// CLI が embedding Engine の build に明示に設定する監査 sink（audit-sink-required、PR #652 の Q1=A）。
///
/// 公開の build は sink を必須にする（§1.1、`ConfigError::AuditSinkRequired`）。CLI は envelope を
/// 保持せず `Ack` を返す [`SyncAuditSink`] を host の明示の選択として設定する。CLI の実行は
/// 監査を通さない shim（`run_for_cli`・`run_for_repl`）か `Compiler`・`Vm` の直接呼び出しで行うので、
/// run の envelope はこの sink に届かない（issue #654 の Q1=A。逸脱一覧に記録）。import を含む link は
/// `Engine::link` の監査 stream をこの sink に送る（audit-import-resolver-scope。sink は envelope を捨てる）。
fn cli_audit_sink() -> Arc<dyn tsumugi::AuditSink> {
    Arc::new(SyncAuditSink::new())
}

/// link の `operation_id` を process ごとに 1 から増やして振る（file/stdin は link 1 回で 1、REPL は
/// submission ごとに 1, 2, 3, …）。link の監査 stream の `execution_id` になるので、同じ sink の中で
/// 重ならない値にする（determinism-and-audit §7.1。CLI の run は監査を通さないので run の
/// `execution_id` との衝突は無い）。
fn next_link_operation_id() -> ExecutionId {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let value = NEXT.fetch_add(1, Ordering::Relaxed);
    ExecutionId::new(std::num::NonZeroU128::new(u128::from(value)).expect("1 から増やすので非ゼロ"))
}

/// link の失敗の終了コード（file/stdin）。`AuditFailed` は embedding-api §12 の `AuditFailure` に合わせ 70、
/// それ以外は 1。
fn link_error_exit_code(error: &LinkError) -> i32 {
    match error {
        LinkError::AuditFailed { .. } => 70,
        _ => 1,
    }
}

/// REPL の link の失敗で session を終えるとき、その終了コード。`InternalFailure` と `AuditFailed` は
/// context を信用できない・監査が成立しないので session を終える（embedding-api §12 の REPL 列）。
fn repl_link_error_exit_code(error: &LinkError) -> Option<i32> {
    match error {
        LinkError::InternalFailure { .. } | LinkError::AuditFailed { .. } => Some(70),
        _ => None,
    }
}

/// CLI が実行に使う embedding Engine を build する（[`cli_audit_sink`] を設定する）。
fn cli_engine() -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .audit_sink(cli_audit_sink())
        .build()
        .expect("既定 backend と sink を設定した Engine build は失敗しない")
}

/// ツリーウォーク版で source を実行する（ファイル / stdin 共通、C6-c = E7-import）。
///
/// import の有無によらず embedding Engine API（[`EmbeddingEngine`]）を通す。import があれば
/// `link` が frozen capability の `module_resolver`（CLI が `--allow-import-root` から grant）で
/// 解決する。resolver 未 grant + import あり は terminal `Denied`（exit 1、actionable 診断）。
/// tree REPL も embedding Engine API へ統合済みで、submission ごとに同じ `link` を通す（[`run_repl`] 参照）。
fn run_source(
    source: &str,
    script_path: &str,
    script_args: Vec<String>,
    frozen: CapabilitySet,
    budget_env: &LegacyBudgetEnv,
) {
    // REV-015 最終形移行 Slice 1（option B）: CLI 経路の既定を有限 budget にする。
    // 単一の SystemMonotonicClock を 1 個だけ作り、BudgetConfig::standard の deadline 生成と
    // link/run request への clock 注入で同一 instance を共有する（clock_id を一致させ
    // ForeignClock を避ける）。legacy `TSUMUGI_MAX_*` の上書きは §13 の CLI adapter が適用する。
    let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    match execute_tree_source(
        &cli_engine(),
        source,
        script_path,
        script_args,
        frozen,
        budget_env,
        clock,
    ) {
        TreeSourceRun::CompileFailed(errors) => {
            print_compile_errors(&errors);
            std::process::exit(1);
        }
        TreeSourceRun::LinkFailed(error) => {
            print_link_error(&error);
            std::process::exit(link_error_exit_code(&error));
        }
        TreeSourceRun::Finished(outcome) => {
            let exit_code = exit_code_for_outcome(*outcome);
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
        }
    }
}

/// [`execute_tree_source`] の結果。診断の表示と exit code への写像は呼び出し側（[`run_source`]）が行う。
enum TreeSourceRun {
    /// compile が失敗した（exit 1）。
    CompileFailed(CompileErrors),
    /// link が失敗した（exit 1）。
    LinkFailed(LinkError),
    /// `run_for_cli` が終わった。
    Finished(Box<EmbeddingOutcome>),
}

/// CLI の tree の file/stdin の実行本体（`compile`→`link`→`run_for_cli`）。
///
/// 出荷する CLI は [`run_source`] から [`cli_engine`] と `SystemMonotonicClock` で呼ぶ。engine と
/// clock を引数に取るのは、fix-asr-at-03-cli-timeout の FAT-AT-02 が、envelope を保持する sink と
/// 低い `max_events` を設定した engine でこの同じ関数を呼び、CLI の tree の経路が監査 event を
/// 1 件も出さないことを観測するため（bin の `#[cfg(test)]`）。
fn execute_tree_source(
    engine: &EmbeddingEngine,
    source: &str,
    script_path: &str,
    script_args: Vec<String>,
    frozen: CapabilitySet,
    budget_env: &LegacyBudgetEnv,
    clock: Arc<dyn tsumugi::MonotonicClock>,
) -> TreeSourceRun {
    // source を保持して compile する。embedding の `run` は実行スレッド上で保持 source を
    // 再 parse して Program を得る（案 A）ため、`retain_source=true` が実行の前提になる。
    let source_id = source_id_for(script_path);
    // link・run と同じ budget を compile にも渡す（compile-parse-budget）。
    let budget = budget_env.budget(clock.as_ref());
    let options = CompileOptions {
        retain_source: true,
        budget,
    };
    let script = match engine.compile(EmbeddingSource::new(source_id, source), &options) {
        Ok(script) => script,
        Err(errors) => return TreeSourceRun::CompileFailed(errors),
    };

    // 実行 1 回ぶんの cancellation token を 1 個生成し、link と run の両 request へ同じ clone を
    // 渡す（設計 §4.6。link 開始前 cancel が実 token で機能する）。CLI は別スレッド cancel を
    // 使わないが、link/run で同一計数系を共有する契約に揃える。
    let cancellation = CancellationToken::new();
    // link ごとの operation_id（link の監査 stream の execution_id。同じ sink の中で重ならない値にする）。
    let operation_id = next_link_operation_id();

    // import の有無によらず link を通す。import あり + resolver 未 grant は terminal Denied。
    let link_request = LinkRequest::new(operation_id, frozen.clone(), budget)
        .with_cancellation(cancellation.clone());
    let linked = match engine.link(&script, link_request) {
        Ok(linked) => linked,
        Err(error) => return TreeSourceRun::LinkFailed(error),
    };

    let mut context = EmbeddingContext::new(engine);
    context.set_script_path(script_path);
    // C9/C10: CLI が profile（safe/legacy）から組んだ frozen capability set を注入する。
    let request = EmbeddingRequest::new(budget, Arc::clone(&clock))
        .expect("CLI budget は自身を生成した clock と同 domain なので検証を通る")
        .with_arguments(script_args)
        .with_capabilities(frozen)
        .cancellation(cancellation);

    // CLI の実行は監査を通さない shim で行う（audit-sink-required、issue #654 の Q1=A）。
    TreeSourceRun::Finished(Box::new(engine.run_for_cli(&linked, &mut context, request)))
}

/// CLI の script 識別子（[`SourceId`]）を作る。表示専用で secret を含めない。
///
/// script path は 1..=256 byte・NUL なしの制約に収まらない場合があるため、収まらないときは
/// 固定の表示名へフォールバックする（識別子は診断の見出しにのみ使う）。
fn source_id_for(script_path: &str) -> SourceId {
    SourceId::new(script_path)
        .unwrap_or_else(|_| SourceId::new("<script>").expect("固定 fallback 識別子は常に妥当"))
}

/// embedding の terminal outcome を CLI の exit code へ写す（[組み込みAPI仕様] 第12節）。
///
/// `Completed` は 0、`RuntimeError` は 1、`Cancelled` は 130、`InternalFailure` は 70。
/// エラー系はいずれも診断を stderr へ出してから code を返す。
fn exit_code_for_outcome(outcome: EmbeddingOutcome) -> i32 {
    match outcome {
        EmbeddingOutcome::Completed { .. } => 0,
        // C7（REV-023）: exit(code) は structured terminal。CLI 境界で実際の exit code へ写す。
        EmbeddingOutcome::Exited { code, .. } => code as i32,
        EmbeddingOutcome::RuntimeError { error, .. } => {
            eprintln!("{}", format_execution_error(&error));
            1
        }
        // 予算超過（REV-015 E11）: 診断を出して exit 1（第12節の terminal channel 表）。
        // 既存 CLI の step 上限メッセージと byte 一致させるため RuntimeError と同じ formatter。
        EmbeddingOutcome::BudgetExceeded { error, .. } => {
            eprintln!("{}", format_execution_error(&error));
            1
        }
        // deadline 超過（REV-015 E11）: exit 1（第12節）。tree の CLI は `BudgetConfig::standard`
        // の 30 秒の deadline と `SystemMonotonicClock` を注入するので、この経路に来る（ECA-AT-04）。
        // `--vm` の CLI はこの関数を通らず、run の budget（`for_legacy`）が deadline を持たない
        // （`cli-vm-engine-route` で直す）。
        EmbeddingOutcome::DeadlineExceeded { .. } => {
            eprintln!("実行 deadline を超過しました");
            1
        }
        EmbeddingOutcome::Cancelled { .. } => 130,
        EmbeddingOutcome::InternalFailure { safe_message, .. } => {
            eprintln!("{}", safe_message);
            70
        }
        // `EmbeddingOutcome` は `#[non_exhaustive]`。Phase 1 で到達し得るのは上記4種だが、
        // 将来 variant が増えても未処理を internal failure と同じ扱い（code 70）で拾う。
        other => {
            eprintln!("内部エラー: 未対応の実行結果です: {:?}", other);
            70
        }
    }
}

/// [`ExecutionError`] を現行 CLI の診断形式へ整形する。
///
/// 現行の `TsumugiError` Display（`"{line}行目: {message}"` と、trace 各行の
/// `"\n  in {name}() ({line}行目)"`）と byte 単位で一致させ、ゴールデンエラー fixture を
/// 維持する。
fn format_execution_error(error: &ExecutionError) -> String {
    let mut out = format_line_message(error.line, &error.safe_message);
    for frame in &error.trace {
        out.push_str(&format_trace_frame(frame));
    }
    out
}

/// trace の1フレームを `"\n  in {name}() ({line}行目)"` 形式へ整形する。
fn format_trace_frame(frame: &EmbeddingTraceFrame) -> String {
    match frame.line {
        Some(line) => format!("\n  in {}() ({}行目)", frame.function, line),
        None => format!("\n  in {}()", frame.function),
    }
}

/// `"{line}行目: {message}"` を作る。行番号が不明なら message だけを返す。
fn format_line_message(line: Option<u32>, message: &str) -> String {
    match line {
        Some(line) => format!("{}行目: {}", line, message),
        None => message.to_string(),
    }
}

/// compile 診断を stderr へ出す。source 位置順に1件以上あり、各行を現行形式で表示する。
fn print_compile_errors(errors: &CompileErrors) {
    for diagnostic in &errors.diagnostics {
        eprintln!(
            "{}",
            format_line_message(diagnostic.line, &diagnostic.safe_message)
        );
    }
}

/// link 失敗を stderr へ出す（exit 1）。
///
/// import あり + resolver 未 grant（`Denied`）は原因と対処を明示する actionable 診断にする
/// （Q2、設計 §8.5 の存在 oracle 回避のため絶対 path・specifier 原文は漏らさない）。
fn print_link_error(error: &LinkError) {
    match error {
        LinkError::Denied(_) => {
            eprintln!(
                "エラー: import がありますが module resolver が許可されていません。\
                 `--allow-import-root NAME=PATH` で import root を指定してください。"
            );
        }
        LinkError::Resolve(host) => {
            // code は固定の安全文字列。specifier 原文・絶対 path は含めない（§8.5）。
            eprintln!("import 解決エラー: {}", host.code.as_str());
        }
        LinkError::InvalidModule { diagnostics, .. } => {
            eprintln!("import モジュールが不正です:");
            print_compile_errors(diagnostics);
        }
        LinkError::Cycle { chain } => {
            let path: Vec<&str> = chain.iter().map(|m| m.as_str()).collect();
            eprintln!("import の循環を検出しました: {}", path.join(" -> "));
        }
        LinkError::DepthExceeded { limit } => {
            eprintln!("import のネストが深すぎます (上限: {})", limit);
        }
        LinkError::Cancelled => {
            eprintln!("link がキャンセルされました");
        }
        LinkError::DeadlineExceeded => {
            eprintln!("link の deadline を超過しました");
        }
        LinkError::BudgetExceeded(exceeded) => {
            // run の BudgetExceeded と同じ文言（行番号は持たないので付けない）。
            eprintln!("{}", link_budget_message(exceeded));
        }
        LinkError::AuditFailed { failure } => {
            // 原因の名前だけを出す。envelope の中身・path は出さない。
            eprintln!("監査に失敗しました: {:?}", failure);
        }
        other => {
            // engine/revision/backend 不一致・budget・backend・internal は防御的に表示する。
            eprintln!("リンクエラー: {:?}", other);
        }
    }
}

/// link の `BudgetExceeded` を run の budget 超過と同じ文言にする（`control_stop_to_error` を共有）。
fn link_budget_message(exceeded: &tsumugi::budget::BudgetExceeded) -> String {
    tsumugi::budget::control_stop_to_error(
        tsumugi::budget::ControlStop::BudgetExceeded(*exceeded),
        0,
        0,
    )
    .message()
    .to_string()
}

/// REPL（対話実行モード、tree-walk）。
///
/// E7 で Engine embedding API（[`EmbeddingEngine`]）へ統合済み。session で [`EmbeddingContext`] を
/// 1 つ保持して submission 間で**再利用**することで language-state（変数・関数・import 解決状態）を
/// 継続する（`clear_user_state` は呼ばない）。frozen capability set は session 変数として保持し、
/// 各 submission の [`EmbeddingRequest::with_capabilities`] へ毎回載せることで「session 開始時に 1 回
/// 注入して全 submission へ持ち越す」観測挙動を再現する（REPL は capability の clear を呼ばない、§1(f)）。
/// transaction（エラー後の language-state 巻き戻し、AUD-024）と `exit()` 写像は embedding `run` が担う。
///
/// import は file/stdin と同じく、submission ごとに `link`（frozen set の `module_resolver`）を通し、
/// `run_for_repl` が link の graph から展開する（capability-model §10、fix-repl-import-gate）。
/// `--allow-import-root` が無ければ import は `Denied` の診断になり、session は続く。
fn run_repl(frozen: CapabilitySet, budget_env: &LegacyBudgetEnv) {
    write_stdout(&format!(
        "Tsumugi v{} — 終了するには Ctrl+D\n",
        env!("CARGO_PKG_VERSION")
    ));
    let engine = EmbeddingEngine::builder()
        .audit_sink(cli_audit_sink())
        .build()
        .expect("既定 backend と sink を設定した Engine build は失敗しない");
    // session で 1 つの context を保持して再利用する（state 継続）。REPL は script path を
    // 持たないので set_script_path は呼ばない（相対 import の基準は未設定＝統合前と同じ）。
    let mut context = EmbeddingContext::new(&engine);
    let mut input = String::new();

    loop {
        // プロンプト表示
        write_stdout(if input.is_empty() {
            "tsumugi> "
        } else {
            "      .. "
        });

        // 1行読み取り
        let mut line = String::new();
        let bytes = read_stdin_line(&mut line);
        if bytes == 0 {
            // Ctrl+D (EOF)。継続入力 buffer が残っていれば診断して終了する（AUD-033）。
            finish_repl_at_eof(&input);
        }

        input.push_str(&line);

        // 入力が完結しているか判定（未閉じブロックがあれば継続入力）
        if is_incomplete(&input) {
            continue;
        }

        // submission を 1 件実行する。budget の使用量は submission ごとに 0 から数え（`run_for_repl`
        // が実施）、context に残る live heap だけを持ち越す。未捕捉
        // エラーは入力が変更した language-state を巻き戻す（AUD-024、embedding の transaction）。
        execute_repl_submission(&engine, &input, &mut context, &frozen, budget_env);

        input.clear();
    }
}

/// REPL の1入力を embedding Engine API（`compile`→`link`→`run_for_repl`）で実行する（E7）。
///
/// frozen capability set を各 submission の request へ毎回載せて持ち越す（REPL は clear を呼ばない）。
/// outcome を統合前と同じ観測挙動へ写す:
/// - `Completed`: 何も出さず次入力へ。
/// - `Exited { code }`: `std::process::exit(code)`（C7、REV-023）。
/// - `RuntimeError`/`BudgetExceeded`/`DeadlineExceeded`/`Cancelled`: `"  エラー: ..."` を stderr へ
///   出して次入力へ（language-state は run 側で rollback 済み）。
/// - `InternalFailure`: 診断を stderr へ出して session を終了（exit 70。context は poison 済み）。
/// - compile error: `"  エラー: ..."` を各行へ出して次入力へ（session 継続）。
fn execute_repl_submission(
    engine: &EmbeddingEngine,
    source: &str,
    context: &mut EmbeddingContext,
    frozen: &CapabilitySet,
    budget_env: &LegacyBudgetEnv,
) {
    // REPL 用の固定表示名で compile する。run は保持 source を再 parse するため retain_source 必須。
    let source_id = SourceId::new("<repl>")
        .unwrap_or_else(|_| SourceId::new("<script>").expect("固定 fallback"));
    // link・run と同じ budget を compile にも渡す（compile-parse-budget）。
    let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let budget = budget_env.budget(clock.as_ref());
    let options = CompileOptions {
        retain_source: true,
        budget,
    };
    let script = match engine.compile(EmbeddingSource::new(source_id, source), &options) {
        Ok(script) => script,
        Err(errors) => {
            report_repl_compile_errors(&errors);
            return;
        }
    };

    // cancellation / operation_id は submission ごとに用意する（clock と budget config は compile の前に作った）。
    // `run_for_repl` は各 submission で、この budget の使用量を 0 から数えて実行する。
    let cancellation = CancellationToken::new();
    let operation_id = next_link_operation_id();

    // submission ごとに file/stdin と同じ link（resolver gate）を通す。失敗は診断を出して
    // language-state を変えずに次入力へ進む（`InternalFailure` だけは session を終える）。
    let link_request = LinkRequest::new(operation_id, frozen.clone(), budget)
        .with_cancellation(cancellation.clone());
    let linked = match engine.link(&script, link_request) {
        Ok(linked) => linked,
        Err(error) => {
            report_repl_link_error(&error);
            return;
        }
    };

    // C9/C10: frozen set を各 submission の request へ載せて持ち越す（REPL は clear を呼ばない）。
    let request = EmbeddingRequest::new(budget, Arc::clone(&clock))
        .expect("CLI budget は自身を生成した clock と同 domain なので検証を通る")
        .with_capabilities(frozen.clone())
        .cancellation(cancellation);

    match engine.run_for_repl(&linked, context, request) {
        EmbeddingOutcome::Completed { .. } => {}
        // C7（REV-023）: REPL 入力の exit() は REPL を終了コード付きで終える。
        EmbeddingOutcome::Exited { code, .. } => std::process::exit(code as i32),
        EmbeddingOutcome::RuntimeError { error, .. }
        | EmbeddingOutcome::BudgetExceeded { error, .. } => report_repl_error(&error),
        EmbeddingOutcome::DeadlineExceeded { .. } => {
            eprintln!("  エラー: 実行 deadline を超過しました");
        }
        // REPL では通常 cancel は発生しないが、防御的に写す。
        EmbeddingOutcome::Cancelled { .. } => {
            eprintln!("  エラー: 実行がキャンセルされました");
        }
        // context は poison 済み。これ以上の継続は不整合になるため session を終了する
        // （組み込みAPI仕様 §12 の REPL 列に従う）。
        EmbeddingOutcome::InternalFailure { safe_message, .. } => {
            eprintln!("{}", safe_message);
            std::process::exit(70);
        }
        // `EmbeddingOutcome` は `#[non_exhaustive]`。将来 variant が増えても internal failure と
        // 同じ扱い（session 終了・code 70）で拾う。
        other => {
            eprintln!("内部エラー: 未対応の実行結果です: {:?}", other);
            std::process::exit(70);
        }
    }
}

/// REPL の runtime error を統合前と同じ `"  エラー: {line}行目: {message}"`（+ trace）で stderr へ出す。
///
/// file/stdin 経路（`exit_code_for_outcome`）が prefix 無しで出すのに対し、REPL は `"  エラー: "`
/// prefix を付ける差だけが残るよう、整形本体は `format_execution_error` を共有する。
fn report_repl_error(error: &ExecutionError) {
    eprintln!("  エラー: {}", format_execution_error(error));
}

/// REPL の compile error を統合前と同じ `"  エラー: {line}行目: {message}"` で各行へ出す。
fn report_repl_compile_errors(errors: &CompileErrors) {
    for diagnostic in &errors.diagnostics {
        eprintln!(
            "  エラー: {}",
            format_line_message(diagnostic.line, &diagnostic.safe_message)
        );
    }
}

/// REPL の link 失敗を stderr へ出す（file/stdin と同じ [`print_link_error`]）。
///
/// `InternalFailure`（panic 等）は context を信用できないので、診断を出して session を終える
/// （組み込みAPI仕様 §12 の REPL 列）。それ以外は表示して呼び出し側が次入力へ進む。
fn report_repl_link_error(error: &LinkError) {
    if let Some(code) = repl_link_error_exit_code(error) {
        match error {
            LinkError::InternalFailure { safe_message, .. } => eprintln!("{}", safe_message),
            other => print_link_error(other),
        }
        std::process::exit(code);
    }
    // budget 超過は run の REPL error と同じ `  エラー: …` の形で出す（次の入力へ進む）。
    if let LinkError::BudgetExceeded(exceeded) = error {
        eprintln!("  エラー: {}", link_budget_message(exceeded));
        return;
    }
    print_link_error(error);
}

/// 入力が未完結か判定（if/fn/while/for が end で閉じられていない）
/// レキサーを通してトークン列で判定するため、文字列リテラル内の "if" や
/// コメント中の "end" に影響されない。
fn is_incomplete(input: &str) -> bool {
    let mut lexer = Lexer::new(input);
    let tokens = lexer.tokenize();
    let mut depth: i32 = 0;
    for spanned in &tokens {
        match &spanned.token {
            Token::If | Token::Fn | Token::While | Token::For | Token::Try => depth += 1,
            Token::End => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

/// REPL で EOF（Ctrl+D）を受けたときの終了処理（AUD-033, semantic-decisions §8）。
///
/// tree / VM の両 REPL loop で共通に使う。継続入力 buffer が空でなければ、
/// buffer を破棄して正常終了せず、実 Lexer/Parser へ渡した parse 診断を stderr へ出して
/// 終了コード 1 で終了する。buffer が空の EOF だけを正常終了（0）とする。
///
/// `is_incomplete` の判定だけで message を合成せず、実 Parser の結果を表示する。
fn finish_repl_at_eof(buffer: &str) -> ! {
    // プロンプト行から改行して診断・シェルへ戻す。
    write_stdout("\n");

    if buffer.trim().is_empty() {
        // 空 buffer（未完結の実体がない）は正常終了。
        std::process::exit(0);
    }

    let tokens = Lexer::new(buffer).tokenize();
    match Parser::new(tokens).parse() {
        Ok(_) => {
            // is_incomplete が継続と判定したが Parser は完結として受理した場合。
            // buffer を黙って捨てないよう、診断を出して失敗扱いにする。
            eprintln!("  エラー: 入力が未完結です");
            std::process::exit(1);
        }
        Err(errors) => {
            for e in &errors {
                eprintln!("  エラー: {}", e);
            }
            std::process::exit(1);
        }
    }
}

// =============================================
// VM モード
// =============================================

/// VMモードで source を実行する（ファイル / stdin 共通）。
fn run_source_vm(
    source: &str,
    script_path: &str,
    script_args: Vec<String>,
    frozen: CapabilitySet,
    budget_env: &LegacyBudgetEnv,
) {
    let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    match execute_vm_with_path(
        &cli_engine(),
        source,
        script_path,
        script_args,
        frozen,
        budget_env,
        clock,
    ) {
        Ok(0) => {}
        // C7（REV-023）: VM の exit() は structured terminal。CLI 境界で実際の exit code へ写す。
        Ok(code) => std::process::exit(code),
        Err(errors) => {
            for e in &errors {
                eprintln!("{}", e);
            }
            std::process::exit(1);
        }
    }
}

/// VM REPL が session で持つ、展開済みの module の表（capability-model §10）。
///
/// `ModuleId → source_hash`（展開の照合用）と、imported module record の live heap token を
/// 同じ寿命で持つ。`Compiler` と同じ transaction に入れ、完了しなかった submission が足した行は
/// checkpoint へ戻して巻き戻す（token も drop され heap が release される）。
#[derive(Clone, Default)]
struct VmReplImports {
    expanded: std::collections::HashMap<tsumugi::ModuleId, tsumugi::SourceHash>,
    tokens: std::collections::HashMap<tsumugi::ModuleId, std::rc::Rc<HeapToken>>,
}

/// VMモードのREPL。
///
/// tree REPL（[`run_repl`]）と同じく、submission ごとに `compile`→`link`（frozen set の
/// `module_resolver`）を通す。gate 専用に `Backend::TreeWalk` の [`EmbeddingEngine`] を使い、
/// link が確かめた graph から import を展開した program を `Compiler` + `Vm::new_repl()` で実行する
/// （capability-model §10、fix-repl-import-gate）。展開済みの表は `Compiler` と同じ transaction で
/// 巻き戻す。VM backend adapter 本体（run 経路の Engine 統合）は E9 残。
fn run_repl_vm(frozen: CapabilitySet, budget_env: &LegacyBudgetEnv) {
    write_stdout(&format!(
        "Tsumugi v{} [VM mode] — 終了するには Ctrl+D\n",
        env!("CARGO_PKG_VERSION")
    ));
    let engine = EmbeddingEngine::builder()
        .audit_sink(cli_audit_sink())
        .build()
        .expect("既定 backend と sink を設定した Engine build は失敗しない");
    let mut input = String::new();
    let mut compiler = Compiler::new();
    let mut vm = Vm::new_repl_with_budget(budget_env.vm_budget());
    // C9/C10: session 開始時に frozen set を 1 回注入する（§1(f)）。
    vm.set_capabilities(frozen.clone());
    let mut imports = VmReplImports::default();

    loop {
        write_stdout(if input.is_empty() {
            "tsumugi:vm> "
        } else {
            "         .. "
        });

        let mut line = String::new();
        let bytes = read_stdin_line(&mut line);
        if bytes == 0 {
            // Ctrl+D (EOF)。継続入力 buffer が残っていれば診断して終了する（AUD-033）。
            finish_repl_at_eof(&input);
        }

        input.push_str(&line);

        if is_incomplete(&input) {
            continue;
        }

        execute_repl_submission_vm(
            &engine,
            &input,
            &frozen,
            budget_env,
            &mut compiler,
            &mut vm,
            &mut imports,
        );

        input.clear();
    }
}

/// VM REPL の1入力を `compile`→`link`→展開→課金→`Compiler`/`Vm` で実行する。
///
/// Compiler・展開済みの表・VM の実行を 1 つの REPL transaction として扱う。link・展開・課金・
/// compile・runtime のどこで終わっても、完了しなかった submission が足した binding/import は残さない。
fn execute_repl_submission_vm(
    engine: &EmbeddingEngine,
    source: &str,
    frozen: &CapabilitySet,
    budget_env: &LegacyBudgetEnv,
    compiler: &mut Compiler,
    vm: &mut Vm,
    imports: &mut VmReplImports,
) {
    let source_id = SourceId::new("<repl>")
        .unwrap_or_else(|_| SourceId::new("<script>").expect("固定 fallback"));
    // link・run と同じ budget を compile にも渡す（compile-parse-budget）。
    let clock: Arc<dyn tsumugi::MonotonicClock> = Arc::new(SystemMonotonicClock::new());
    let budget = budget_env.budget(clock.as_ref());
    let options = CompileOptions {
        retain_source: true,
        budget,
    };
    let script = match engine.compile(EmbeddingSource::new(source_id, source), &options) {
        Ok(script) => script,
        Err(errors) => {
            report_repl_compile_errors(&errors);
            return;
        }
    };

    // link 用の budget は gate の器（tree REPL と同じ。compile の前に作った）。実行の budget は session の Vm が持つ。
    let operation_id = next_link_operation_id();
    let link_request = LinkRequest::new(operation_id, frozen.clone(), budget)
        .with_cancellation(CancellationToken::new());
    let linked = match engine.link(&script, link_request) {
        Ok(linked) => linked,
        Err(error) => {
            report_repl_link_error(&error);
            return;
        }
    };
    let (root_program, linked_program, newly) = match linked.expand_for_repl(&imports.expanded) {
        Ok(expanded) => expanded,
        Err(e) => {
            eprintln!("  エラー: {}", e);
            return;
        }
    };

    let compiler_checkpoint = compiler.clone();
    let imports_checkpoint = imports.clone();
    // submission ごとの budget で使用量を 0 から数える（link の課金より前に据え直す）。
    vm.begin_repl_submission(budget_env.vm_budget());
    // source/import 予算を Link フェーズで課金する。超過なら compile も実行もしない。
    match vm.charge_link_graph(source.len() as u64, &root_program, &newly) {
        Ok(tokens) => {
            for (module, token) in newly.iter().zip(tokens) {
                imports
                    .expanded
                    .insert(module.id.clone(), module.source_hash);
                imports.tokens.insert(module.id.clone(), token);
            }
        }
        Err(e) => {
            eprintln!("  エラー: {}", e);
            return;
        }
    }
    // compile の途中の side table の上限（audit-vm-slice-fuel-a、決定記録 Q2=A（PR #576））。
    let limit_units = vm.side_table_compile_limit();
    let program = linked_program.as_ref().unwrap_or(&root_program);
    let compiled = compiler
        .compile_repl_line_limited(program, limit_units)
        .map_err(|error| match error {
            LimitedCompileError::Compile(error) => error,
            LimitedCompileError::SideTableExceeded { units } => vm.side_table_exceeded_error(units),
        });
    match compiled {
        Ok(chunk) => {
            if let Err(e) = vm.run_repl_chunk(chunk) {
                // C7（REV-023）: exit() は REPL を終了コード付きで終える。
                if matches!(e.kind(), Some(tsumugi::error::ErrorKind::ProcessExit)) {
                    let code = vm.take_pending_exit().unwrap_or(0);
                    std::process::exit(code as i32);
                }
                *compiler = compiler_checkpoint;
                *imports = imports_checkpoint;
                eprintln!("  エラー: {}", e);
            }
        }
        // compile_repl_line自身もrollbackするが、入力開始時のcheckpointでtransaction境界を明示する。
        Err(e) => {
            *compiler = compiler_checkpoint;
            *imports = imports_checkpoint;
            eprintln!("  エラー: {}", e);
        }
    }
}

/// VMモードの実行関数（ファイルパス付き）
///
/// import 解決の capability gate（link 層）は tree file/stdin（[`run_source`]）と同じ Engine
/// resolver 経路へ統合済み（E9 / Phase 5 の一片）。実行本体の前に `Backend::TreeWalk` の
/// [`EmbeddingEngine`] を gate 専用に build し、`compile`→`link` を通す。`link` は frozen
/// capability の `module_resolver`（CLI が `--allow-import-root` から grant）で import を解決し、
/// resolver 未 grant + import あり なら terminal `Denied`（exit 1、actionable 診断）になる。
/// import 0 件の script は resolver 不問で gate を通過する。
///
/// link の結果（[`tsumugi::LinkedScript`]）は捨てずに持ち、run 層の import は tree の
/// `Engine::run` と同じ関数で、link が resolver で読んだ source だけから展開する（capability-model
/// §10、fix-import-run-from-link-graph）。script 本体の実行は `Compiler` + `Vm` の alpha 経路で、
/// VM backend adapter 本体（run 経路の Engine 統合）は E9 残。
///
/// 出荷する CLI は [`run_source_vm`] から [`cli_engine`] と `SystemMonotonicClock` で呼ぶ。engine と
/// clock を引数に取るのは、fix-asr-at-03-cli-timeout の FAT-AT-02 が、envelope を保持する sink と
/// 低い `max_events` を設定した engine でこの同じ関数を呼び、engine を link の gate にしか使わない
/// `--vm` の経路が監査 event を 1 件も出さないことを観測するため（bin の `#[cfg(test)]`）。
fn execute_vm_with_path(
    engine: &EmbeddingEngine,
    source: &str,
    path: &str,
    script_args: Vec<String>,
    frozen: CapabilitySet,
    budget_env: &LegacyBudgetEnv,
    clock: Arc<dyn tsumugi::MonotonicClock>,
) -> Result<i32, Vec<TsumugiError>> {
    // --- link 層 capability gate（tree file/stdin と対称）---
    // VM backend adapter は作らず、gate 専用に TreeWalk engine（呼び出し側が build）で compile→link を
    // 通す。gate は import の有無で分岐しない（import 0 件は空 graph で必ず通過）。gate 通過後は
    // link の graph から展開した program を Compiler + Vm で実行する。
    let source_id = source_id_for(path);
    let budget = budget_env.budget(clock.as_ref());
    let options = CompileOptions {
        retain_source: true,
        budget,
    };
    let script = match engine.compile(EmbeddingSource::new(source_id, source), &options) {
        Ok(script) => script,
        Err(errors) => {
            print_compile_errors(&errors);
            std::process::exit(1);
        }
    };
    // tree `run_source` と同一構成の clock/budget/cancellation/operation_id で LinkRequest を組む。
    let cancellation = CancellationToken::new();
    let operation_id = next_link_operation_id();
    let link_request = LinkRequest::new(operation_id, frozen.clone(), budget)
        .with_cancellation(cancellation.clone());
    // run 層は link が resolver で確かめた source だけを実行する（capability-model §10）。
    // LinkedScript を捨てずに持ち、tree の Engine::run と同じ展開関数で import を展開する。
    let linked = match engine.link(&script, link_request) {
        Ok(linked) => linked,
        Err(error) => {
            print_link_error(&error);
            std::process::exit(link_error_exit_code(&error));
        }
    };
    let (root_program, linked_program, expanded) = linked.expand_for_cli().map_err(|e| vec![e])?;
    let linked_program = linked_program.as_ref().unwrap_or(&root_program);

    let compiler = Compiler::new();
    // compile の途中の side table の上限（audit-vm-slice-fuel-a）。ledger を作る前なので、config の
    // `max_live_heap_bytes` を残りとし、`used`・`reserved` を 0 とする。
    let vm_budget = budget_env.vm_budget();
    let chunk = compiler
        .compile_limited(linked_program, Vm::side_table_compile_limit_for(&vm_budget))
        .map_err(|error| match error {
            LimitedCompileError::Compile(error) => vec![error],
            LimitedCompileError::SideTableExceeded { units } => {
                vec![Vm::side_table_exceeded_error_for(&vm_budget, units)]
            }
        })?;
    let mut vm = Vm::with_budget(chunk, vm_budget);
    // C9/C10: VM 経路へ frozen set を注入する（Vm::set_capabilities）。
    vm.set_capabilities(frozen);
    vm.set_script_args(script_args);
    // source/import 予算を Link フェーズで課金する（REV-015 Slice 2）。imported module record
    // token（REV-015 PR-d）はこの実行のあいだ生かしておく（関数終了で drop され release される）。
    let _record_tokens = vm
        .charge_link_graph(source.len() as u64, &root_program, &expanded)
        .map_err(|e| vec![e])?;
    match vm.run() {
        Ok(()) => Ok(0),
        Err(error) => {
            // C7（REV-023）: exit() は structured terminal。error として表示せず exit code へ写す。
            if matches!(error.kind(), Some(tsumugi::error::ErrorKind::ProcessExit)) {
                Ok(vm.take_pending_exit().unwrap_or(0) as i32)
            } else {
                Err(vec![error])
            }
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    // parse_cli / CLI grammar の単体テストは cli_capability モジュール（§9）が持つ。
    // ここでは E8a の embedding outcome → CLI 診断・exit code 写像だけを固定する。

    // --- E8a: embedding outcome → CLI 診断・exit code の写像 ---

    use tsumugi::error::ErrorKind;

    fn exec_error(
        line: Option<u32>,
        message: &str,
        trace: Vec<EmbeddingTraceFrame>,
    ) -> ExecutionError {
        ExecutionError {
            code: ErrorKind::Runtime,
            safe_message: message.to_string(),
            line,
            trace,
        }
    }

    #[test]
    fn runtime_error_without_trace_matches_display_format() {
        // 現行 TsumugiError Display の `"{line}行目: {message}"` と一致する。
        let error = exec_error(Some(1), "ゼロ除算", Vec::new());
        assert_eq!(format_execution_error(&error), "1行目: ゼロ除算");
    }

    #[test]
    fn runtime_error_with_trace_matches_display_format() {
        // trace 各行は `"\n  in {name}() ({line}行目)"`。error_stack_trace fixture と同形式。
        let error = exec_error(
            Some(2),
            "ゼロ除算",
            vec![
                EmbeddingTraceFrame {
                    function: "divide".to_string(),
                    line: Some(6),
                },
                EmbeddingTraceFrame {
                    function: "calc".to_string(),
                    line: Some(9),
                },
            ],
        );
        assert_eq!(
            format_execution_error(&error),
            "2行目: ゼロ除算\n  in divide() (6行目)\n  in calc() (9行目)"
        );
    }

    #[test]
    fn line_message_falls_back_to_message_when_line_unknown() {
        assert_eq!(format_line_message(None, "詳細不明"), "詳細不明");
        assert_eq!(format_line_message(Some(3), "x"), "3行目: x");
    }

    #[test]
    fn completed_outcome_maps_to_exit_zero() {
        assert_eq!(
            exit_code_for_outcome(EmbeddingOutcome::Completed {
                usage: Default::default(),
            }),
            0
        );
    }

    #[test]
    fn runtime_error_outcome_maps_to_exit_one() {
        let outcome = EmbeddingOutcome::RuntimeError {
            error: exec_error(Some(1), "ゼロ除算", Vec::new()),
            usage: Default::default(),
        };
        assert_eq!(exit_code_for_outcome(outcome), 1);
    }

    #[test]
    fn cancelled_outcome_maps_to_exit_130() {
        // 第12節: Cancelled は 130（現行 CLI では pre-cancel を発火しないが写像は固定する）。
        assert_eq!(
            exit_code_for_outcome(EmbeddingOutcome::Cancelled {
                usage: Default::default(),
            }),
            130
        );
    }

    #[test]
    fn internal_failure_outcome_maps_to_exit_70() {
        let outcome = EmbeddingOutcome::InternalFailure {
            fault_id: 1,
            safe_message: "内部障害が発生しました (fault_id=1)".to_string(),
            usage: Default::default(),
        };
        assert_eq!(exit_code_for_outcome(outcome), 70);
    }

    // --- fix-asr-at-03-cli-timeout FAT-AT-01・FAT-AT-02: ASR-AT-03 の (1)(2) ---

    use crate::asr_at_03_fixture::{ASR_AT_03_ENVS, ASR_AT_03_TEST_MAX_EVENTS, asr_at_03_script};
    use std::sync::Mutex;
    use tsumugi::{AuditSink, FakeClock, InMemoryAuditSink, MonotonicClock};

    /// print の出力を集める stdout adapter（CLI の `SystemOutput` の代わりに frozen set へ入れる）。
    struct CapturingStdout(Arc<Mutex<Vec<u8>>>);

    impl tsumugi::capability::Output for CapturingStdout {
        fn policy_id(&self) -> std::num::NonZeroU128 {
            std::num::NonZeroU128::new(0xA503).expect("非ゼロ")
        }
        fn write_all(&self, bytes: &[u8]) -> Result<(), tsumugi::AdapterError> {
            self.0.lock().expect("lock").extend_from_slice(bytes);
            Ok(())
        }
        fn flush(&self) -> Result<(), tsumugi::AdapterError> {
            Ok(())
        }
    }

    fn capturing_frozen(stdout: &Arc<Mutex<Vec<u8>>>) -> CapabilitySet {
        CapabilitySet::builder()
            .stdout(Arc::new(CapturingStdout(Arc::clone(stdout))))
            .expect("stdout の grant")
            .build()
    }

    fn take_stdout(stdout: &Arc<Mutex<Vec<u8>>>) -> String {
        String::from_utf8(std::mem::take(&mut *stdout.lock().expect("lock"))).expect("utf8")
    }

    /// fix-asr-at-03-cli-timeout FAT-AT-01・FAT-AT-02（audit-sink-required ASR-AT-03 の (1)(2)）。
    ///
    /// envelope を保持する sink（[`InMemoryAuditSink`]）と、test 専用 shim `audit_budget_for_test` で
    /// `max_events` を [`ASR_AT_03_TEST_MAX_EVENTS`] に下げた 1 つの engine に、ASR-AT-03 の script と
    /// legacy の上書き（[`ASR_AT_03_ENVS`]。CLI と同じ [`LegacyBudgetEnv`] で適用する）を流す。clock は
    /// `FakeClock` で、壁時計に依らない。
    ///
    /// - FAT-AT-02: 出荷する CLI の tree（[`run_source`]）・`--vm`（[`run_source_vm`]）が呼ぶのと同じ関数
    ///   [`execute_tree_source`]・[`execute_vm_with_path`] にこの engine を渡すと、どちらも完了して
    ///   stdout が `done`、sink の envelope は 0 件のまま（CLI の経路は監査 event を 1 件も出さない）。
    /// - FAT-AT-01: 同じ engine・同じ script・同じ budget を公開の入口（`Engine::run`、監査付き）で流すと
    ///   監査の予算に届いて `Cancelled` になる（この script と budget で監査 event が出ることの裏付け）。
    ///
    /// 「CLI の tree が監査付きの経路に入っていれば `max_events` に届いて止まる」という届くまで回す
    /// 間接の裏付けを、envelope 数（script と budget だけで決まる値）の直接の観測に置き換えた。
    /// CLI のバイナリの非破壊（FAT-AT-03）は `tests/integration.rs` の
    /// `asr_at_03_cli_does_not_route_through_audit_with_legacy_override` が同じ script で測る。
    #[test]
    fn asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events() {
        let budget_env = LegacyBudgetEnv {
            values: ASR_AT_03_ENVS
                .iter()
                .map(|&(key, value)| {
                    let key = BudgetConfig::LEGACY_OVERRIDE_KEYS
                        .iter()
                        .copied()
                        .find(|k| *k == key)
                        .expect("legacy の key");
                    (key, value.to_string())
                })
                .collect(),
        };
        assert_eq!(
            budget_env.apply(&mut BudgetConfig::for_legacy(0, 0)).len(),
            ASR_AT_03_ENVS.len(),
            "legacy の上書きが効く"
        );
        let source = asr_at_03_script();
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>)
            .audit_budget_for_test(tsumugi::audit::AuditBudget {
                max_events: ASR_AT_03_TEST_MAX_EVENTS,
                ..tsumugi::audit::AuditBudget::default()
            })
            .build()
            .expect("sink を設定した build");
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let stdout = Arc::new(Mutex::new(Vec::new()));

        // FAT-AT-02（tree）: 出荷する `run_source` と同じ関数。
        let outcome = execute_tree_source(
            &engine,
            &source,
            "loop.tsg",
            Vec::new(),
            capturing_frozen(&stdout),
            &budget_env,
            Arc::clone(&clock),
        );
        assert!(
            matches!(&outcome, TreeSourceRun::Finished(outcome)
                if matches!(**outcome, EmbeddingOutcome::Completed { .. })),
            "CLI の tree の経路は完了する"
        );
        assert_eq!(take_stdout(&stdout), "done\n", "CLI の tree の stdout");
        assert_eq!(sink.len(), 0, "CLI の tree の経路は監査 event を出さない");

        // FAT-AT-02（--vm）: 出荷する `run_source_vm` と同じ関数。engine は link の gate にだけ使う。
        let result = execute_vm_with_path(
            &engine,
            &source,
            "loop.tsg",
            Vec::new(),
            capturing_frozen(&stdout),
            &budget_env,
            Arc::clone(&clock),
        );
        assert!(matches!(result, Ok(0)), "CLI の --vm の経路は完了する");
        assert_eq!(take_stdout(&stdout), "done\n", "CLI の --vm の stdout");
        assert_eq!(sink.len(), 0, "CLI の --vm の経路は監査 event を出さない");

        // FAT-AT-01: 同じ engine・script・budget を公開の入口で流すと監査の予算に届いて Cancelled。
        let script = engine
            .compile(
                EmbeddingSource::new(SourceId::new("main").expect("id"), &source),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let budget = budget_env.budget(clock.as_ref());
        let linked = engine
            .link(
                &script,
                LinkRequest::new(
                    ExecutionId::new(std::num::NonZeroU128::new(1).expect("非ゼロ")),
                    capturing_frozen(&stdout),
                    budget,
                ),
            )
            .expect("link");
        let mut context = EmbeddingContext::new(&engine);
        let request = EmbeddingRequest::new(budget, Arc::clone(&clock))
            .expect("request")
            .with_capabilities(capturing_frozen(&stdout))
            .with_execution_id(ExecutionId::new(
                std::num::NonZeroU128::new(2).expect("非ゼロ"),
            ));
        let outcome = engine.run(&linked, &mut context, request);
        assert!(
            matches!(outcome, EmbeddingOutcome::Cancelled { .. }),
            "公開の入口では監査の予算に届いて Cancelled になる: {outcome:?}（envelope {} 件）",
            sink.len()
        );
        assert!(!sink.is_empty(), "公開の入口は監査 event を出す");
    }

    /// phase1-emb-gate-cli-args-exit ECA-AT-02（EMB-AT-15 の (f)、tree 側）。
    ///
    /// 出荷する CLI の tree が呼ぶ [`execute_tree_source`] に引数を渡すと、`args()` がその値を返す。
    /// テスト process の argv は `args()` に現れないので、引数は Engine API の
    /// `ExecutionRequest.arguments`（`with_arguments`）だけを通って届く。
    #[test]
    fn eca_at_02_tree_cli_forwards_arguments_through_execution_request() {
        let engine = cli_engine();
        let budget_env = LegacyBudgetEnv { values: Vec::new() };
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let cases: [(&[&str], &str); 4] = [
            (&[], "[]\n"),
            (&["one"], "[\"one\"]\n"),
            (
                &["alpha", "beta", "gamma"],
                "[\"alpha\", \"beta\", \"gamma\"]\n",
            ),
            (&["--", "--vm", "-"], "[\"--\", \"--vm\", \"-\"]\n"),
        ];
        for (arguments, expected) in cases {
            let outcome = execute_tree_source(
                &engine,
                "print(args())\n",
                "args.tsg",
                arguments.iter().map(|a| a.to_string()).collect(),
                capturing_frozen(&stdout),
                &budget_env,
                Arc::clone(&clock),
            );
            assert!(
                matches!(&outcome, TreeSourceRun::Finished(outcome)
                    if matches!(**outcome, EmbeddingOutcome::Completed { .. })),
                "{arguments:?}: 完了する"
            );
            assert_eq!(take_stdout(&stdout), expected, "{arguments:?}: args() の値");
        }
    }
}

/// audit-import-resolver-scope AIR-AT-05: CLI の link が送る監査 stream の id・出力・失敗の扱い。
#[cfg(test)]
mod air_at_05_tests {
    use super::*;
    use std::num::{NonZeroU128, NonZeroUsize};
    use tsumugi::{
        AdapterError, AuditEvent, AuditFailure, AuditSink, CapabilityCallContext,
        DataClassification, FakeClock, InMemoryAuditSink, ModuleChunk, ModuleId, ModuleResolver,
        ModuleSource, MonotonicClock, ResolveRequest, ResolvedModule,
    };

    struct OnceSource(Option<Vec<u8>>);

    impl ModuleSource for OnceSource {
        fn read_chunk(
            &mut self,
            _context: &mut CapabilityCallContext<'_>,
            _max_bytes: NonZeroUsize,
        ) -> Result<ModuleChunk, AdapterError> {
            Ok(self.0.take().map_or(ModuleChunk::Eof, ModuleChunk::Bytes))
        }
    }

    /// どの specifier にも `let m1 = 1` を返す in-memory resolver。
    struct MemResolver;

    impl ModuleResolver for MemResolver {
        fn policy_id(&self) -> NonZeroU128 {
            NonZeroU128::new(7).expect("非ゼロ")
        }

        fn resolve(
            &self,
            _context: &mut CapabilityCallContext<'_>,
            request: ResolveRequest<'_>,
        ) -> Result<ResolvedModule, AdapterError> {
            Ok(ResolvedModule {
                id: ModuleId::new(request.specifier)
                    .map_err(|e| AdapterError::Host(format!("{e:?}")))?,
                source: Box::new(OnceSource(Some(b"let m1 = 1\n".to_vec()))),
                classification: DataClassification::Public,
            })
        }
    }

    fn frozen() -> CapabilitySet {
        CapabilitySet::builder()
            .module_resolver(Arc::new(MemResolver))
            .expect("resolver の grant")
            .build()
    }

    fn started_ids(sink: &InMemoryAuditSink) -> Vec<ExecutionId> {
        sink.snapshot()
            .iter()
            .filter(|e| matches!(e.event, AuditEvent::ExecutionStarted { .. }))
            .map(|e| e.execution_id)
            .collect()
    }

    /// (a) id・(b) 出力と成否: import を含む file を 1 回、REPL の submission を 2 回（tree と VM）流すと、
    /// link の stream の `execution_id` は同じ sink の中ですべて違い、どの経路も今までどおり完了する。
    #[test]
    fn air_at_05_a_b_link_streams_have_distinct_ids_and_paths_still_succeed() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>)
            .build()
            .expect("build");
        let budget_env = LegacyBudgetEnv { values: Vec::new() };
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let source = "import \"m.tsg\"\nlet z = m1 + 1\n";

        // tree の file/stdin。
        let run = execute_tree_source(
            &engine,
            source,
            "t.tsg",
            Vec::new(),
            frozen(),
            &budget_env,
            Arc::clone(&clock),
        );
        assert!(
            matches!(&run, TreeSourceRun::Finished(outcome)
                if matches!(**outcome, EmbeddingOutcome::Completed { .. })),
            "tree の file は完了する"
        );
        // VM の file/stdin。
        let result = execute_vm_with_path(
            &engine,
            source,
            "v.tsg",
            Vec::new(),
            frozen(),
            &budget_env,
            Arc::clone(&clock),
        );
        assert!(matches!(result, Ok(0)), "VM の file は完了する: {result:?}");
        // tree の REPL（submission 2 回）。
        let mut context = EmbeddingContext::new(&engine);
        let repl_frozen = frozen();
        for _ in 0..2 {
            execute_repl_submission(&engine, source, &mut context, &repl_frozen, &budget_env);
        }
        // VM の REPL（submission 2 回）。
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(budget_env.vm_budget());
        vm.set_capabilities(repl_frozen.clone());
        let mut imports = VmReplImports::default();
        for _ in 0..2 {
            execute_repl_submission_vm(
                &engine,
                source,
                &repl_frozen,
                &budget_env,
                &mut compiler,
                &mut vm,
                &mut imports,
            );
        }

        let ids = started_ids(&sink);
        assert_eq!(ids.len(), 6, "link 6 回ぶんの stream: {ids:?}");
        let distinct: std::collections::HashSet<_> = ids.iter().copied().collect();
        assert_eq!(
            distinct.len(),
            ids.len(),
            "execution_id はすべて違う: {ids:?}"
        );
    }

    /// (c) `AuditFailed`: `max_events` を小さくした Engine では link が `AuditFailed` になり、file/stdin の
    /// 終了コードは 70、REPL は session を終える（70）。それ以外の link の失敗は今までどおり 1・続行。
    #[test]
    fn air_at_05_c_audit_failed_exits_70_and_ends_repl_session() {
        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>)
            .audit_budget_for_test(tsumugi::audit::AuditBudget {
                max_events: 2,
                ..tsumugi::audit::AuditBudget::default()
            })
            .build()
            .expect("build");
        let budget_env = LegacyBudgetEnv { values: Vec::new() };
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let run = execute_tree_source(
            &engine,
            "import \"m.tsg\"\n",
            "t.tsg",
            Vec::new(),
            frozen(),
            &budget_env,
            clock,
        );
        let TreeSourceRun::LinkFailed(error) = run else {
            panic!("link が失敗するはず");
        };
        assert!(
            matches!(
                error,
                LinkError::AuditFailed {
                    failure: AuditFailure::BudgetExceeded
                }
            ),
            "{error:?}"
        );
        assert_eq!(link_error_exit_code(&error), 70, "file/stdin は 70");
        assert_eq!(
            repl_link_error_exit_code(&error),
            Some(70),
            "REPL は session を終える"
        );
        assert_eq!(link_error_exit_code(&LinkError::Cancelled), 1);
        assert_eq!(repl_link_error_exit_code(&LinkError::Cancelled), None);
    }

    /// audit-import-resolver-deny AID-AT-05: `--allow-import-root` の無い CLI と同じ経路（resolver 未 grant）の
    /// link は、`Denied` のまま（終了コード 1）で、拒否の stream（Started・拒否の triple・Terminal の 5 件）を
    /// sink に送る。CLI の `SyncAuditSink` は常に `Ack` なので、CLI の結果・stderr・終了コードは変わらない。
    #[test]
    fn aid_at_05_cli_denied_import_sends_denial_stream() {
        let budget_env = LegacyBudgetEnv { values: Vec::new() };
        let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
        let source = "import \"m.tsg\"\n";

        let sink = Arc::new(InMemoryAuditSink::new());
        let engine = EmbeddingEngine::builder()
            .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>)
            .build()
            .expect("build");
        let run = execute_tree_source(
            &engine,
            source,
            "t.tsg",
            Vec::new(),
            CapabilitySet::empty(),
            &budget_env,
            Arc::clone(&clock),
        );
        let TreeSourceRun::LinkFailed(error) = run else {
            panic!("link が拒否されるはず");
        };
        assert!(matches!(error, LinkError::Denied(_)), "{error:?}");
        assert_eq!(link_error_exit_code(&error), 1);
        assert_eq!(sink.len(), 5, "tree: Started + 拒否の triple + Terminal");

        // VM の file は同じ `Engine::link` を通り、`process::exit` するのでここでは流さない
        // （tree と VM の stream の一致は AID-AT-01）。

        // CLI と同じ `SyncAuditSink` の Engine では結果は同じ（envelope は捨てられる）。
        let engine = cli_engine();
        let run = execute_tree_source(
            &engine,
            source,
            "t.tsg",
            Vec::new(),
            CapabilitySet::empty(),
            &budget_env,
            Arc::new(FakeClock::new()),
        );
        assert!(matches!(
            run,
            TreeSourceRun::LinkFailed(LinkError::Denied(_))
        ));
    }
}
