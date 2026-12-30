//! vm-parity-diff-a（VPD-AT-01..06）: tree と VM の網羅的な差分テストの土台と、既知の差分一覧の gate。
//!
//! 仕様: `docs/determinism-and-audit.md`「vm-parity-diff-a 実装スライス」、開発ループ手順書 §6.7。
//!
//! 1 つのケース（単発の source、REPL の入力の列、または埋め込み API の `Engine::run` で `EmbeddingContext` を
//! 使い回す入力の列）を tree と VM で流し、入力ごとに次の軸で比べる。
//!
//! - **値**: 各ケースは観測したい値を `print` で出す。値は出力の比較で比べる。
//! - **error**（`Axis::Error`）: terminal の `TsumugiError` の全 field（kind・message・line・call trace）。
//!   compile error も含む（VM は compile error を、tree と同じく root source を課金した後の terminal とする）。
//! - **出力**（`Axis::Output`）: 出力の byte 列。in-process で byte 列を取れる（`Output` を実装した
//!   capture を両 engine の stdout へ grant する）ので、I/O の counter で代えずに byte 列を exact に比べる。
//! - **fuel**（`Axis::Fuel`）: `committed.fuel` を exact に比べる。REPL は入力ごとの値。
//! - **budget の各カウンタ**（`Axis::Counters` / `Axis::Peaks`）: `committed` と `reserved` の fuel 以外の
//!   counter と、`peaks` を exact に比べる。
//! - **heap**（`Axis::Heap`）: 基準のケース（書き換えをしない対のケース）を持つものは、同じ engine の
//!   中で「ケース − 基準」の `live_heap_bytes`・`peak_heap_bytes`・`reserved_heap_bytes` の差を取り、
//!   その差を engine 間で exact に比べる（code artifact の分は差で打ち消す。`tests/cow_copy_journal.rs`
//!   と同じ方法）。基準を持たないケースは、`tests/differential.rs` と同じ向き（> 0 か）の比較にとどめる。
//! - **経路**（`Axis::Route`）: 片方の engine に実行の経路が無いこと（vm-engine-run-route で `Mode::Context`
//!   の VM に経路ができ、今は経路の欠けを一覧に持たない）。
//!
//! vm-engine-run-route（VRR-AT-02..04）: `Mode::Context` は tree・VM とも埋め込み API の `Engine::run`
//! （`TreeWalk` と `VmExperimental` の engine）で流す。context の継続・transaction・制御と注入のケースは
//! `context/<名前>`（`context_cases`）。
//!
//! VRR-AT-06（非破壊）: alpha facade（`src/engine.rs`）と CLI（`src/main.rs`）は触らない。この file で変えた
//! 既存の期待は、KD-1 と `Mode::Context` の経路なしを前提にした 2 か所（VPD-AT-01 の自己検査の `route`
//! のケースと、`vpd_at_02_matrix_covers_every_combination` の KD-1 の存在の assert）だけで、KD-2〜KD-4 は変えない
//! （`cargo test` と `git diff --stat`）。
//!
//! 差は「ケース・軸・tree の値・VM の値」で報告し、`KNOWN_DIFFS`（既知の差分一覧）と完全一致させる。
//! 一覧に無い差が出ても、一覧の項目に当たる差が 1 件も出なくても test が落ちる（spec の Q2=A）。
//! 差を直すスライスは、同じ PR で一覧の項目を消す。
//!
//! VPD-AT-06（非破壊）: この test は `src/` を変えず、既存の test の期待値も変えない（PR の
//! `git diff --stat` と `cargo test` で確かめる）。
//!
//! capability は stdout だけを grant する（`tests/differential.rs` の `print_capabilities` と同じ範囲）。
//! capability の要る fixture と CLI の byte 比較は vm-parity-diff-b で足した（VPD-AT-07..12）。
//! capability の要る fixture（`FIXTURES_WITH_CAPABILITY`）は `Mode::Linked` で CLI と同じ組み立て
//! （`Engine::link` の結果を両 engine で実行する）で流し、同じ軸で比べる（ケース名 `linked/<stem>`）。
//! すべての fixture を `tsumugi` と `tsumugi --vm` で起動し、stdout・stderr・終了コードを byte で比べる
//! （`Axis::CliStdout`・`Axis::CliStderr`・`Axis::CliExit`、ケース名 `cli/<stem>`）。CLI の引数・環境変数・
//! 時間の上限は `tests/integration.rs` と同じ `tests/support/cli_fixture.rs` を使う。
//!
//! VPD-AT-12（非破壊）: vm-parity-diff-b も `src/` を変えない。`tests/integration.rs` の CLI の組み立ては
//! `tests/support/cli_fixture.rs` へ移しただけで、期待は変えていない（`git diff --stat` と `cargo test`）。

use std::num::NonZeroU128;
use std::sync::{Arc, Mutex};

use tsumugi::CapabilitySet;
use tsumugi::budget::{BudgetConfig, BudgetCounters, BudgetUsage};
use tsumugi::capability::{AdapterError, Output};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;

#[path = "support/cli_fixture.rs"]
mod cli_fixture;

// =============================================================================
// 実行器
// =============================================================================

/// 両 engine に同じ上限を渡す（fuel 1_000_000・collection 1_000_000。CLI の REPL と同じ既定）。
fn config() -> BudgetConfig {
    BudgetConfig::for_legacy(1_000_000, 1_000_000)
}

/// stdout に書かれた byte 列を貯める `Output`。
struct CaptureOutput(Arc<Mutex<Vec<u8>>>);

impl Output for CaptureOutput {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(1).expect("non-zero")
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), AdapterError> {
        Ok(())
    }
}

/// 常に "line" を返す stdin（監査の軸の `context` のケース用）。
struct CannedInput;

impl tsumugi::Input for CannedInput {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(2).expect("non-zero")
    }
    fn read_line(&self) -> Result<tsumugi::capability::InputLine, AdapterError> {
        Ok(tsumugi::capability::InputLine::Line("line".to_string()))
    }
}

/// stdout だけを grant した capability set と、書かれた byte 列の置き場所。
fn capture_capabilities() -> (CapabilitySet, Arc<Mutex<Vec<u8>>>) {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let capabilities = CapabilitySet::builder()
        .stdout(Arc::new(CaptureOutput(Arc::clone(&sink))))
        .expect("stdout grant")
        .build();
    (capabilities, sink)
}

fn take_output(sink: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    std::mem::take(&mut *sink.lock().expect("lock"))
}

/// ケースの流し方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 1 入力の単発実行（tree は `Evaluator::run`、VM は `Vm::with_budget(...).run()`）。
    Single,
    /// [`Mode::Single`] を言語の revision 0.20 で流す（fuel-bulk-charge-b3 の `sort` の 2 つの revision）。
    SingleV020,
    /// REPL の 1 session（tree は `run_repl_submission`、VM は `compile_repl_line` / `run_repl_chunk`）。
    Repl,
    /// 埋め込み API の `Engine::run` で 1 つの `EmbeddingContext` を使い回す（vm-engine-run-route）。
    /// tree は `TreeWalk`、VM は `VmExperimental` の engine で流す。入力ごとに `compile` → `link` →
    /// `run`。`ContextSetup` は request の作り方（budget・cancel・deadline・capability・引数・resolver）。
    Context(ContextSetup),
    /// capability の要る 1 入力の実行を CLI と同じ組み立てで流す（vm-parity-diff-b）。tree は
    /// `Engine::compile` → `Engine::link` → `Engine::run`、VM は同じ link の結果を `expand_for_cli` →
    /// `Compiler` → `Vm::with_budget` → `set_capabilities` → `charge_link_graph` → `run`。
    Linked(LinkedSetup),
}

/// `Mode::Context` の request の作り方（vm-engine-run-route の `context/` のケース）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContextSetup {
    /// どの入力も `config()` の budget・stdout の capability で流す。
    Plain,
    /// `input` 番目の入力だけ fuel の上限を `fuel` にする。
    Fuel { input: usize, fuel: u64 },
    /// `input` 番目の入力を cancel 済みの token で流す（pre-cancel）。
    PreCancel { input: usize },
    /// `input` 番目の入力は request を作った後に `FakeClock` を deadline まで進めてから流す。
    Deadline { input: usize },
    /// `input` 番目の入力を empty の capability で流す（capability を持ち越さないこと）。
    NoCapability { input: usize },
    /// `input` 番目の入力に引数 `["alpha", "beta"]` を渡す。
    Arguments { input: usize },
    /// 標準入力の capability を grant する。`input()` は 65 byte の行、128 byte の行、EOF の順に返す
    /// （fuel-bulk-charge-b2 の `input` のケース）。
    Stdin,
    /// fixtures ディレクトリを `default` mount にした resolver を grant する（`linked/` と同じ組み立て）。
    Import,
    /// どの入力も実行の heap の上限（`max_live_heap_bytes`）を `heap` にする（vm-parity-binding-journal-heap の
    /// BJH-AT-04）。
    Heap { heap: u64 },
    /// どの入力も `max_host_calls` を `max` にする（fix-context-host-call-charge の CHC-AT-05）。`grant` が
    /// true なら Environment（`K`）・Clock・Stdin・stdout・ProcessExit を grant する（false はどれも grant しない）。
    HostCalls { grant: bool, max: u64 },
    /// 名前 `names` を返す fake の adapter を `d` mount に grant する（fix-list-dir-metadata-grant の
    /// LMG-AT-05）。`both` が true なら `Metadata` と `List`、false なら `List` だけ。
    ListDir {
        both: bool,
        names: &'static [&'static str],
    },
}

/// 決まった行を順に返し、尽きたら EOF を返す `Input`（`ContextSetup::Stdin`）。
struct LinesInput {
    policy: NonZeroU128,
    lines: Mutex<Vec<String>>,
}

impl tsumugi::capability::Input for LinesInput {
    fn policy_id(&self) -> NonZeroU128 {
        self.policy
    }
    fn read_line(
        &self,
    ) -> Result<tsumugi::capability::InputLine, tsumugi::capability::AdapterError> {
        Ok(match self.lines.lock().expect("lock").pop() {
            Some(line) => tsumugi::capability::InputLine::Line(line),
            None => tsumugi::capability::InputLine::Eof,
        })
    }
}

/// `list` が決まった名前を返す `DirectoryHandle`（LMG-AT-05）。他の操作は使わない。
struct NamesDir {
    policy: NonZeroU128,
    names: &'static [&'static str],
}

impl tsumugi::DirectoryHandle for NamesDir {
    fn policy_id(&self) -> NonZeroU128 {
        self.policy
    }
    fn symlink_policy(&self) -> tsumugi::SymlinkPolicy {
        tsumugi::SymlinkPolicy::DenyAll
    }
    fn open_file(
        &self,
        _path: &tsumugi::capability::RelativePath,
        _request: tsumugi::capability::OpenFileRequest,
    ) -> Result<Box<dyn tsumugi::capability::FileHandle>, AdapterError> {
        Err(AdapterError::SecureResolutionUnsupported)
    }
    fn create_dir(&self, _path: &tsumugi::capability::RelativePath) -> Result<(), AdapterError> {
        Err(AdapterError::SecureResolutionUnsupported)
    }
    fn metadata(
        &self,
        _path: &tsumugi::capability::RelativePath,
        _follow_final: bool,
    ) -> Result<tsumugi::capability::PublicMetadata, AdapterError> {
        Err(AdapterError::SecureResolutionUnsupported)
    }
    fn list(
        &self,
        _path: &tsumugi::capability::RelativePath,
        _max_entries: Option<std::num::NonZeroU64>,
    ) -> Result<Vec<tsumugi::capability::DirectoryEntry>, AdapterError> {
        Ok(self
            .names
            .iter()
            .map(|name| tsumugi::capability::DirectoryEntry {
                name: (*name).to_string(),
                kind: tsumugi::capability::EntryKind::File,
            })
            .collect())
    }
    fn remove(
        &self,
        _path: &tsumugi::capability::RelativePath,
        _kind: tsumugi::capability::RemoveKind,
    ) -> Result<(), AdapterError> {
        Err(AdapterError::SecureResolutionUnsupported)
    }
    fn rename(
        &self,
        _from: &tsumugi::capability::RelativePath,
        _to_directory: &dyn tsumugi::DirectoryHandle,
        _to: &tsumugi::capability::RelativePath,
        _replace: bool,
    ) -> Result<(), AdapterError> {
        Err(AdapterError::SecureResolutionUnsupported)
    }
}

/// 1 入力の観測。
#[derive(Debug, Clone)]
struct Step {
    result: Result<(), TsumugiError>,
    output: Vec<u8>,
    usage: BudgetUsage,
}

/// 1 つの engine の観測。
#[derive(Debug, Clone)]
enum Run {
    Steps(Vec<Step>),
    /// その engine に、この流し方の経路が無い。
    NoRoute(&'static str),
}

fn parse(source: &str) -> Result<tsumugi::ast::Program, TsumugiError> {
    Parser::new(Lexer::new(source).tokenize())
        .parse()
        .map_err(|mut errors| errors.remove(0))
}

/// parse は両 engine で共有の前段なので、parse error は両方に同じ観測として返す。
fn parse_error_step(error: TsumugiError) -> Step {
    Step {
        result: Err(error),
        output: Vec::new(),
        usage: BudgetUsage::default(),
    }
}

fn run_tree(mode: Mode, inputs: &[String]) -> Run {
    if let Mode::Linked(setup) = mode {
        return run_tree_linked(setup, &inputs[0]);
    }
    let (capabilities, sink) = capture_capabilities();
    let capabilities = match mode {
        Mode::Context(_) => CapabilitySet::empty(),
        _ => capabilities,
    };
    match mode {
        Mode::Single | Mode::SingleV020 => {
            let source = &inputs[0];
            let program = match parse(source) {
                Ok(program) => program,
                Err(error) => return Run::Steps(vec![parse_error_step(error)]),
            };
            let mut evaluator = Evaluator::with_budget(config());
            evaluator.set_capabilities(capabilities);
            if mode == Mode::SingleV020 {
                evaluator.set_language_revision(tsumugi::LanguageRevision::V0_20);
            }
            let result = evaluator.run(&program, source.len() as u64);
            Run::Steps(vec![Step {
                result,
                output: take_output(&sink),
                usage: evaluator.budget_usage(),
            }])
        }
        Mode::Repl => {
            let mut evaluator = Evaluator::with_budget(config());
            evaluator.set_capabilities(capabilities);
            let steps = inputs
                .iter()
                .map(|source| {
                    let program = match parse(source) {
                        Ok(program) => program,
                        Err(error) => return parse_error_step(error),
                    };
                    evaluator.rearm_budget_for_repl(
                        config(),
                        Arc::new(tsumugi::SystemMonotonicClock::new()),
                        tsumugi::CancellationToken::new(),
                    );
                    let result = evaluator.run_repl_submission(&program, source.len() as u64);
                    Step {
                        result,
                        output: take_output(&sink),
                        usage: evaluator.budget_usage(),
                    }
                })
                .collect();
            Run::Steps(steps)
        }
        Mode::Context(setup) => run_context(tsumugi::Backend::TreeWalk, setup, inputs, sink),
        Mode::Linked(_) => unreachable!("先に分けた"),
    }
}

fn run_vm(mode: Mode, inputs: &[String]) -> Run {
    if let Mode::Linked(setup) = mode {
        return run_vm_linked(setup, &inputs[0]);
    }
    let (capabilities, sink) = capture_capabilities();
    let capabilities = match mode {
        Mode::Context(_) => CapabilitySet::empty(),
        _ => capabilities,
    };
    match mode {
        Mode::Single | Mode::SingleV020 => {
            let source = &inputs[0];
            let program = match parse(source) {
                Ok(program) => program,
                Err(error) => return Run::Steps(vec![parse_error_step(error)]),
            };
            // tree の `run` は root source を link で課金してから評価する。VM の compile error も、
            // root source を課金した台帳の上の terminal として観測する（空の chunk で台帳を作る）。
            let (chunk, compile_error) = match Compiler::new().compile(&program) {
                Ok(chunk) => (chunk, None),
                Err(error) => {
                    let empty = parse("").expect("空の source");
                    (
                        Compiler::new().compile(&empty).expect("空の chunk"),
                        Some(error),
                    )
                }
            };
            let mut vm = Vm::with_budget(chunk, config());
            vm.set_capabilities(capabilities);
            if mode == Mode::SingleV020 {
                vm.set_language_revision(tsumugi::LanguageRevision::V0_20);
            }
            let result = match vm.charge_link_graph(source.len() as u64, &program, &[]) {
                Err(error) => Err(error),
                Ok(_tokens) => match compile_error {
                    Some(error) => Err(error),
                    None => vm.run(),
                },
            };
            Run::Steps(vec![Step {
                result,
                output: take_output(&sink),
                usage: vm.budget_usage(),
            }])
        }
        Mode::Repl => {
            let mut compiler = Compiler::new();
            let mut vm = Vm::new_repl_with_budget(config());
            vm.set_capabilities(capabilities);
            let steps = inputs
                .iter()
                .map(|source| {
                    let program = match parse(source) {
                        Ok(program) => program,
                        Err(error) => return parse_error_step(error),
                    };
                    vm.begin_repl_submission(config());
                    let result = vm
                        .charge_link_graph(source.len() as u64, &program, &[])
                        .map(|_| ())
                        .and_then(|()| {
                            // CLI と同じく、失敗した submission の compiler の状態は巻き戻す。
                            let checkpoint = compiler.clone();
                            let result = compiler
                                .compile_repl_line(&program)
                                .and_then(|chunk| vm.run_repl_chunk(chunk));
                            if result.is_err() {
                                compiler = checkpoint;
                            }
                            result
                        });
                    Step {
                        result,
                        output: take_output(&sink),
                        usage: vm.budget_usage(),
                    }
                })
                .collect();
            Run::Steps(steps)
        }
        Mode::Context(setup) => run_context(tsumugi::Backend::VmExperimental, setup, inputs, sink),
        Mode::Linked(_) => unreachable!("先に分けた"),
    }
}

/// `Mode::Context` を `backend` の埋め込み API で流す（vm-engine-run-route）。tree と VM で同じ組み立て
/// （`Engine::builder()` → `retain_source` 付きの `compile` → `link` → `EmbeddingContext` で `run`）にし、
/// 違うのは engine の backend だけにする。
fn run_context(
    backend: tsumugi::Backend,
    setup: ContextSetup,
    inputs: &[String],
    sink: Arc<Mutex<Vec<u8>>>,
) -> Run {
    use tsumugi::{
        CompileOptions, EmbeddingContext, EmbeddingEngine, EmbeddingRequest, EngineConfig,
        ExecutionId, FakeClock, LanguageRevision, LinkRequest, MonotonicClock, Source, SourceId,
    };
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let mut context = EmbeddingContext::new(&engine);
    let capabilities = |granted: bool| {
        let mut builder = CapabilitySet::builder();
        let host_calls_ungranted = matches!(setup, ContextSetup::HostCalls { grant: false, .. });
        if granted && !host_calls_ungranted {
            builder = builder
                .stdout(Arc::new(CaptureOutput(Arc::clone(&sink))))
                .expect("stdout grant")
                .process_exit(tsumugi::capability::ProcessExit::new(policy(3)))
                .expect("exit grant");
        }
        if setup == ContextSetup::Stdin && granted {
            builder = builder
                .stdin(Arc::new(LinesInput {
                    policy: policy(5),
                    lines: Mutex::new(vec!["n".repeat(128), "m".repeat(65)]),
                }))
                .expect("stdin grant");
        }
        if let ContextSetup::HostCalls { grant: true, .. } = setup
            && granted
        {
            use tsumugi::{DataClassification, EnvironmentSnapshot, EnvironmentValue};
            let env = EnvironmentSnapshot::from_entries([(
                "K".to_string(),
                EnvironmentValue::new("v", DataClassification::Public).expect("value"),
            )])
            .expect("snapshot");
            builder = builder
                .environment(env)
                .expect("env grant")
                .clock(Arc::new(tsumugi::capability::FixedClock::new(
                    policy(9),
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(1),
                )))
                .expect("clock grant")
                .stdin(Arc::new(LinesInput {
                    policy: policy(5),
                    lines: Mutex::new(vec!["x".repeat(8); 8]),
                }))
                .expect("stdin grant");
        }
        if setup == ContextSetup::Import {
            use tsumugi::{FilesystemModuleResolver, MountName, OsDirectoryHandle, SymlinkPolicy};
            let pid = policy(7);
            let handle = OsDirectoryHandle::new(fixture_dir(), pid, SymlinkPolicy::DenyAll);
            let resolver = FilesystemModuleResolver::new(
                pid,
                [(MountName::new("default").expect("mount"), Arc::new(handle))],
            )
            .expect("resolver");
            builder = builder
                .module_resolver(Arc::new(resolver))
                .expect("resolver grant");
        }
        if let ContextSetup::ListDir { both, names } = setup {
            use tsumugi::{FilesystemCapability, FilesystemRoot, FsOperation, MountName};
            let pid = policy(30);
            let mut operations = std::collections::BTreeSet::from([FsOperation::List]);
            if both {
                operations.insert(FsOperation::Metadata);
            }
            let root = FilesystemRoot::new(
                MountName::new("d").expect("mount"),
                pid,
                operations,
                tsumugi::SymlinkPolicy::DenyAll,
                Arc::new(NamesDir { policy: pid, names }),
            )
            .expect("root");
            builder = builder
                .filesystem(FilesystemCapability::new(vec![root]).expect("fs"))
                .expect("fs grant");
        }
        builder.build()
    };
    let steps = inputs
        .iter()
        .enumerate()
        .map(|(i, source)| {
            let script = match engine.compile(
                Source::new(SourceId::new("main").expect("id"), source),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            ) {
                Ok(script) => script,
                Err(errors) => {
                    return parse_error_step(TsumugiError::parse(
                        0,
                        format!("compile: {errors:?}"),
                    ));
                }
            };
            let fake = Arc::new(FakeClock::new());
            let clock: Arc<dyn MonotonicClock> = Arc::clone(&fake) as Arc<dyn MonotonicClock>;
            let mut budget = tree_budget(clock.as_ref());
            if let ContextSetup::Fuel { input, fuel } = setup
                && input == i
            {
                budget.total_fuel = fuel;
            }
            if let ContextSetup::Heap { heap } = setup {
                budget.max_live_heap_bytes = heap;
            }
            if let ContextSetup::HostCalls { max, .. } = setup {
                budget.max_host_calls = max;
            }
            let link_request = LinkRequest::new(
                ExecutionId::new(policy(0x4C49_4E4B)),
                capabilities(true),
                tree_budget(clock.as_ref()),
            );
            let linked = match engine.link(&script, link_request) {
                Ok(linked) => linked,
                Err(error) => {
                    return parse_error_step(TsumugiError::parse(0, format!("link: {error:?}")));
                }
            };
            let granted = setup != ContextSetup::NoCapability { input: i };
            let mut request = EmbeddingRequest::new(budget, Arc::clone(&clock))
                .expect("request")
                .with_capabilities(capabilities(granted))
                .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
            if setup == (ContextSetup::Arguments { input: i }) {
                request = request.with_arguments(vec!["alpha".into(), "beta".into()]);
            }
            if setup == (ContextSetup::PreCancel { input: i }) {
                let token = tsumugi::CancellationToken::new();
                token.cancel();
                request = request.cancellation(token);
            }
            if setup == (ContextSetup::Deadline { input: i }) {
                // request の作成後に deadline を過ぎるまで進める。
                fake.advance(u64::MAX / 2);
            }
            let (result, usage) = context_outcome(engine.run(&linked, &mut context, request));
            Step {
                result,
                output: take_output(&sink),
                usage,
            }
        })
        .collect();
    Run::Steps(steps)
}

/// `Engine::run` の outcome を `Step` の形へ写す。`Completed` は `Ok`、それ以外は variant 名を message の
/// 先頭に付けた error（`ExecutionError` を持つ variant はその kind・message・line・trace）にする。
fn context_outcome(outcome: tsumugi::EmbeddingOutcome) -> (Result<(), TsumugiError>, BudgetUsage) {
    use tsumugi::EmbeddingOutcome;
    let tagged = |variant: &str, error: TsumugiError| match error {
        TsumugiError::Runtime {
            line,
            message,
            kind,
            trace,
            message_id,
        } => TsumugiError::Runtime {
            line,
            message: format!("{variant}: {message}"),
            kind,
            trace,
            message_id,
        },
        other => other,
    };
    let plain = |variant: &str, kind| TsumugiError::Runtime {
        line: 0,
        message: variant.to_string(),
        kind,
        trace: Vec::new(),
        message_id: None,
    };
    use tsumugi::error::ErrorKind;
    match outcome {
        EmbeddingOutcome::Completed { usage } => (Ok(()), usage),
        EmbeddingOutcome::Exited { code, usage } => (Err(exit_error(Some(code))), usage),
        EmbeddingOutcome::RuntimeError { error, usage } => (
            Err(tagged("RuntimeError", from_execution_error(error))),
            usage,
        ),
        EmbeddingOutcome::BudgetExceeded { error, usage } => (
            Err(tagged("BudgetExceeded", from_execution_error(error))),
            usage,
        ),
        EmbeddingOutcome::Cancelled { usage } => {
            (Err(plain("Cancelled", ErrorKind::Cancelled)), usage)
        }
        EmbeddingOutcome::DeadlineExceeded { usage } => (
            Err(plain("DeadlineExceeded", ErrorKind::DeadlineExceeded)),
            usage,
        ),
        other => (
            Err(TsumugiError::parse(0, format!("terminal: {other:?}"))),
            BudgetUsage::default(),
        ),
    }
}

// =============================================================================
// 軸ごとの比較
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Route,
    Error,
    Output,
    Fuel,
    Counters,
    Peaks,
    Heap,
    /// CLI の stdout の byte 列（vm-parity-diff-b）。
    CliStdout,
    /// CLI の stderr の byte 列（VM は `WARN_VM_EXPERIMENTAL` の 1 行を除いた後）。
    CliStderr,
    /// CLI の終了コード。
    CliExit,
    /// 監査 sink が受け取った envelope の列と `AuditedOutcome`（audit-vm-triple-c）。
    Audit,
}

/// 1 つの差。軸ごとに、最初に差の出た入力の値を持つ。
#[derive(Debug, Clone)]
struct Diff {
    case: String,
    axis: Axis,
    tree: String,
    vm: String,
}

impl std::fmt::Display for Diff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} [{:?}]\n    tree: {}\n    vm:   {}",
            self.case, self.axis, self.tree, self.vm
        )
    }
}

/// fuel 以外の counter（committed / reserved で同じ並び）。
fn non_fuel_counters(counters: &BudgetCounters) -> BudgetCounters {
    BudgetCounters {
        fuel: 0,
        ..*counters
    }
}

/// heap の観測: (live, peak, reserved)。
fn heap_of(usage: &BudgetUsage) -> [u64; 3] {
    [
        usage.live_heap_bytes,
        usage.peak_heap_bytes,
        usage.reserved_heap_bytes,
    ]
}

fn heap_delta(case: &Step, base: &Step) -> [i128; 3] {
    let (c, b) = (heap_of(&case.usage), heap_of(&base.usage));
    [0, 1, 2].map(|i| i128::from(c[i]) - i128::from(b[i]))
}

/// 1 つのケースの tree と VM の観測（と、あれば基準のケースの観測）を軸ごとに比べる。
fn compare(name: &str, tree: &Run, vm: &Run, base: Option<(&Run, &Run)>) -> Vec<Diff> {
    let diff = |axis: Axis, tree: String, vm: String| Diff {
        case: name.to_string(),
        axis,
        tree,
        vm,
    };
    let (tree_steps, vm_steps) = match (tree, vm) {
        (Run::Steps(t), Run::Steps(v)) if t.len() == v.len() => (t, v),
        _ => {
            let describe = |run: &Run| match run {
                Run::Steps(steps) => format!("{} 入力を実行", steps.len()),
                Run::NoRoute(reason) => format!("経路なし（{reason}）"),
            };
            return vec![diff(Axis::Route, describe(tree), describe(vm))];
        }
    };
    let base_steps = match base {
        Some((Run::Steps(bt), Run::Steps(bv)))
            if bt.len() == tree_steps.len() && bv.len() == tree_steps.len() =>
        {
            Some((bt, bv))
        }
        Some(_) => panic!("[{name}] 基準のケースが両 engine で同じ入力数を実行しない"),
        None => None,
    };

    // 軸ごとに、入力 i の (tree, vm) の表示を作る。None なら一致。
    type Probe<'a> = Box<dyn Fn(usize, &Step, &Step) -> Option<(String, String)> + 'a>;
    let probes: Vec<(Axis, Probe)> = vec![
        (
            Axis::Error,
            Box::new(|_, t, v| {
                (t.result != v.result)
                    .then(|| (format!("{:?}", t.result), format!("{:?}", v.result)))
            }),
        ),
        (
            Axis::Output,
            Box::new(|_, t, v| {
                (t.output != v.output).then(|| {
                    (
                        format!("{:?}", String::from_utf8_lossy(&t.output)),
                        format!("{:?}", String::from_utf8_lossy(&v.output)),
                    )
                })
            }),
        ),
        (
            Axis::Fuel,
            Box::new(|_, t, v| {
                (t.usage.committed.fuel != v.usage.committed.fuel).then(|| {
                    (
                        t.usage.committed.fuel.to_string(),
                        v.usage.committed.fuel.to_string(),
                    )
                })
            }),
        ),
        (
            Axis::Counters,
            Box::new(|_, t, v| {
                let tc = (
                    non_fuel_counters(&t.usage.committed),
                    non_fuel_counters(&t.usage.reserved),
                );
                let vc = (
                    non_fuel_counters(&v.usage.committed),
                    non_fuel_counters(&v.usage.reserved),
                );
                (tc != vc).then(|| (format!("{tc:?}"), format!("{vc:?}")))
            }),
        ),
        (
            Axis::Peaks,
            Box::new(|_, t, v| {
                (t.usage.peaks != v.usage.peaks).then(|| {
                    (
                        format!("{:?}", t.usage.peaks),
                        format!("{:?}", v.usage.peaks),
                    )
                })
            }),
        ),
        (
            Axis::Heap,
            Box::new(move |i, t, v| match base_steps {
                Some((bt, bv)) => {
                    let (td, vd) = (heap_delta(t, &bt[i]), heap_delta(v, &bv[i]));
                    (td != vd).then(|| {
                        (
                            format!("基準との差 [live, peak, reserved] = {td:?}"),
                            format!("基準との差 [live, peak, reserved] = {vd:?}"),
                        )
                    })
                }
                None => {
                    let direction =
                        |s: &Step| [s.usage.live_heap_bytes > 0, s.usage.peak_heap_bytes > 0];
                    (direction(t) != direction(v)).then(|| {
                        (
                            format!("[live > 0, peak > 0] = {:?}", direction(t)),
                            format!("[live > 0, peak > 0] = {:?}", direction(v)),
                        )
                    })
                }
            }),
        ),
    ];

    let mut diffs = Vec::new();
    for (axis, probe) in &probes {
        let first = tree_steps
            .iter()
            .zip(vm_steps)
            .enumerate()
            .find_map(|(i, (t, v))| probe(i, t, v).map(|(a, b)| (i, a, b)));
        if let Some((i, t, v)) = first {
            diffs.push(diff(
                *axis,
                format!("入力{i}: {t}"),
                format!("入力{i}: {v}"),
            ));
        }
    }
    diffs
}

// =============================================================================
// ケース
// =============================================================================

#[derive(Debug, Clone)]
struct Case {
    name: String,
    mode: Mode,
    inputs: Vec<String>,
    /// 書き換えをしない基準のケース（heap の差の比較に使う）。
    baseline: Option<Vec<String>>,
}

impl Case {
    fn run(&self) -> Vec<Diff> {
        let tree = run_tree(self.mode, &self.inputs);
        let vm = run_vm(self.mode, &self.inputs);
        let base = self
            .baseline
            .as_ref()
            .map(|inputs| (run_tree(self.mode, inputs), run_vm(self.mode, inputs)));
        compare(&self.name, &tree, &vm, base.as_ref().map(|(t, v)| (t, v)))
    }
}

// -----------------------------------------------------------------------------
// 書き換えの種類 × 値の持ち方 × 変数の置き場所の matrix（VPD-AT-02）
// -----------------------------------------------------------------------------

/// 書き換えの種類。(名前, List か Dict か, 本体の行)。
const OPS: &[(&str, bool, &[&str])] = &[
    ("push", false, &["push(xs, 1)"]),
    ("pop", false, &["pop(xs)"]),
    ("list_set", false, &["xs[0] = 7"]),
    ("dict_set_existing", true, &["xs[\"k0\"] = 7"]),
    ("dict_set_new", true, &["xs[\"new\"] = 7"]),
    (
        "for_list_mutate",
        false,
        &["for x in xs", "  push(xs, x)", "end"],
    ),
    (
        "for_list_plain",
        false,
        &["let s = 0", "for x in xs", "  s = s + x", "end", "print(s)"],
    ),
    (
        "for_dict_mutate",
        true,
        &["for k in xs", "  xs[k] = 0", "end"],
    ),
    (
        "for_dict_plain",
        true,
        &[
            "let s = 0",
            "for k in xs",
            "  s = s + xs[k]",
            "end",
            "print(s)",
        ],
    ),
    // vm-parity-for-iter-peak-heap（FIH-AT-02）: `for` 以外の scope を作る構文。tree は continuation frame と
    // block の中の binding を課金し、設計時点の main の VM は課金しなかった（試作 2）。
    (
        "while_plain",
        false,
        &["let i = 0", "while i < 3", "  i = i + 1", "end"],
    ),
    (
        "while_let",
        false,
        &[
            "let i = 0",
            "while i < 3",
            "  let w = xs[i]",
            "  i = i + 1",
            "end",
        ],
    ),
    (
        "try_let",
        false,
        &["try", "  let t = xs[0]", "catch e", "  print(e)", "end"],
    ),
    (
        "catch_error",
        false,
        &[
            "try",
            "  let t = xs[0] / 0",
            "catch e",
            "  let m = e[\"type\"]",
            "  print(m)",
            "end",
        ],
    ),
    (
        "nested_if",
        false,
        &[
            "if len(xs) > 0",
            "  let n = xs[0]",
            "  if n == 0",
            "    let k = n",
            "  end",
            "end",
        ],
    ),
    (
        "for_break",
        false,
        &[
            "for x in xs",
            "  let b = x",
            "  if x == 3",
            "    let last = b",
            "    break",
            "  end",
            "end",
        ],
    ),
    (
        "for_continue",
        false,
        &[
            "for x in xs",
            "  if x < 17",
            "    let skip = x",
            "    continue",
            "  end",
            "  let c = x",
            "end",
        ],
    ),
];

/// 値の持ち方。`shared` は `let ys = xs` の後に `xs` を書き換える。
const HOLDINGS: &[&str] = &["unique", "shared"];

/// 変数の置き場所。
const PLACES: &[&str] = &[
    "top",
    "fn_local",
    "upvalue1",
    "upvalue2",
    "repl_prev",
    "context_prev",
];

/// 要素数。複製の有無は基準との差で見るので、小さくてよい。
const ELEMENTS: usize = 20;

fn indent(lines: &[String], depth: usize) -> Vec<String> {
    let pad = " ".repeat(depth);
    lines.iter().map(|line| format!("{pad}{line}")).collect()
}

fn join(lines: &[String]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// matrix の 1 組の入力の列。`enabled` が false なら基準のケース。
///
/// 基準のケースは同じ code（`let on = false` だけが違う）で、書き換えの本体を `if on` で飛ばす。
/// code artifact（tree の AST・VM の chunk）の大きさは同じなので、heap の差を取ると打ち消し合う。
fn matrix_inputs(
    place: &str,
    is_dict: bool,
    shared: bool,
    body: &[&str],
    enabled: bool,
) -> (Mode, Vec<String>) {
    let init = if is_dict {
        let entries = (0..ELEMENTS)
            .map(|i| format!("\"k{i}\": {i}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{{{entries}}}")
    } else {
        format!("range(0, {ELEMENTS})")
    };
    let mut decl = vec![format!("let xs = {init}")];
    let mut tail = vec!["print(xs)".to_string()];
    if shared {
        decl.push("let ys = xs".to_string());
        tail.push("print(ys)".to_string());
    }
    let mut wrapped = vec!["if on".to_string()];
    wrapped.extend(body.iter().map(|line| format!("  {line}")));
    wrapped.push("end".to_string());
    let body = wrapped;
    let switch = format!("let on = {enabled}");
    let mut lines: Vec<String> = vec![switch.clone()];
    match place {
        "top" => {
            lines.extend(decl);
            lines.extend(body);
            lines.extend(tail);
            (Mode::Single, vec![join(&lines)])
        }
        "fn_local" => {
            lines.push("fn f()".into());
            lines.extend(indent(&decl, 2));
            lines.extend(indent(&body, 2));
            lines.extend(indent(&tail, 2));
            lines.extend(["end".into(), "f()".into()]);
            (Mode::Single, vec![join(&lines)])
        }
        "upvalue1" => {
            lines.push("fn outer()".into());
            lines.extend(indent(&decl, 2));
            lines.push("  let g = fn()".into());
            lines.extend(indent(&body, 4));
            lines.extend(["  end".into(), "  g()".into()]);
            lines.extend(indent(&tail, 2));
            lines.extend(["end".into(), "outer()".into()]);
            (Mode::Single, vec![join(&lines)])
        }
        "upvalue2" => {
            lines.push("fn outer()".into());
            lines.extend(indent(&decl, 2));
            lines.push("  let g = fn()".into());
            lines.push("    let h = fn()".into());
            lines.extend(indent(&body, 6));
            lines.extend(["    end".into(), "    h()".into()]);
            lines.extend(["  end".into(), "  g()".into()]);
            lines.extend(indent(&tail, 2));
            lines.extend(["end".into(), "outer()".into()]);
            (Mode::Single, vec![join(&lines)])
        }
        "repl_prev" | "context_prev" => {
            let mode = if place == "repl_prev" {
                Mode::Repl
            } else {
                Mode::Context(ContextSetup::Plain)
            };
            lines.extend(body);
            lines.extend(tail);
            (mode, vec![join(&decl), join(&lines)])
        }
        _ => unreachable!("未知の置き場所 {place}"),
    }
}

fn matrix_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for place in PLACES {
        for (op, is_dict, body) in OPS {
            for holding in HOLDINGS {
                let shared = *holding == "shared";
                let (mode, inputs) = matrix_inputs(place, *is_dict, shared, body, true);
                let (_, baseline) = matrix_inputs(place, *is_dict, shared, body, false);
                cases.push(Case {
                    name: format!("matrix/{place}/{op}/{holding}"),
                    mode,
                    inputs,
                    baseline: Some(baseline),
                });
            }
        }
    }
    cases
}

// -----------------------------------------------------------------------------
// REPL 継続（VPD-AT-03）
// -----------------------------------------------------------------------------

fn repl_cases() -> Vec<Case> {
    let case = |name: &str, inputs: &[&str]| Case {
        name: format!("repl/{name}"),
        mode: Mode::Repl,
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        baseline: None,
    };
    vec![
        // error の入力の途中の書き換え（前の入力の binding・新しい binding）が残らない。
        case(
            "rollback_after_error",
            &[
                "let xs = [1, 2, 3]\nlet n = 10\nlet d = {\"a\": 1}\n",
                "push(xs, 4)\nxs[0] = 99\nd[\"b\"] = 2\nn = 20\nlet fresh = 1\nprint(\"before\")\nlet boom = 1 / 0\n",
                "print(xs)\nprint(d)\nprint(n)\n",
                "print(fresh)\n",
                "let fresh = [5]\npush(fresh, 6)\nprint(fresh)\n",
            ],
        ),
        // 前の入力の closure を呼び、closure の中から前の入力の値を書き換える。
        case(
            "closure_from_previous_input",
            &[
                "fn make()\n  let c = 0\n  return fn()\n    c = c + 1\n    return c\n  end\nend\nlet counter = make()\nlet ys = [0]\nfn add_y(v)\n  push(ys, v)\n  return len(ys)\nend\n",
                "print(counter())\nprint(add_y(5))\n",
                "print(counter())\nprint(add_y(6))\nlet boom = 1 / 0\n",
                "print(counter())\nprint(ys)\n",
                "let again = counter\nprint(again())\nprint(add_y(7))\n",
            ],
        ),
        // 前の入力の変数を書き換える入力が続く。
        case(
            "rewrite_previous_bindings",
            &[
                "let xs = range(0, 5)\nlet d = {\"k\": [1]}\n",
                "push(xs, 5)\nd[\"k\"] = xs\n",
                "let ys = xs\npop(xs)\nprint(xs)\nprint(ys)\nprint(d)\n",
                "for x in xs\n  push(xs, x)\nend\nprint(len(xs))\n",
            ],
        ),
        // loop の外の break・continue（到達時の runtime error）と、compile 時に見つかる error
        // （未定義の名前）の後も session が続く。
        case(
            "compile_error_then_continue",
            &[
                "let a = 1\n",
                "a = 2\nbreak\n",
                "print(a)\n",
                "fn f()\n  continue\nend\nprint(a)\n",
                "print(undefined_name)\n",
                "print(a + 1)\n",
            ],
        ),
        // vm-parity-repl-error-fuel（RFE-AT-02）: error で終わる入力の形を広げる。どの case も error の
        // 入力の次に、前の入力の binding を読む入力と fuel を消費する入力を続け、rollback した入力の
        // 消費した fuel が usage に残ることと、次の入力の fuel の数え直しを同時に見る。
        // (1) `while` で数十回回した後の未捕捉の `1 / 0`。
        case(
            "error_after_while",
            &[
                "let total = 0\nlet xs = [1]\n",
                "let i = 0\nwhile i < 40\n  total = total + i\n  i = i + 1\nend\npush(xs, total)\nlet boom = 1 / 0\n",
                "print(total)\nprint(xs)\n",
                "let j = 0\nwhile j < 10\n  j = j + 1\nend\nprint(j)\n",
            ],
        ),
        // (2) ループの中から関数を呼び、その関数の中の未捕捉の error。
        case(
            "error_in_function_called_from_loop",
            &[
                "let seen = []\nfn check(v)\n  push(seen, v)\n  if v == 3\n    return v / 0\n  end\n  return v\nend\n",
                "for k in range(0, 6)\n  check(k)\nend\n",
                "print(seen)\n",
                "let acc = 0\nfor k in range(0, 3)\n  acc = acc + check(k)\nend\nprint(acc)\nprint(len(seen))\n",
            ],
        ),
        // (3) `try`/`catch` で 1 回捕まえた後の未捕捉の error。
        case(
            "uncaught_after_caught",
            &[
                "let log = []\nlet n = 1\n",
                "try\n  push(log, \"in try\")\n  let bad = 1 / 0\ncatch e\n  push(log, e[\"type\"])\nend\nn = 2\nlet again = 1 / 0\n",
                "print(log)\nprint(n)\n",
                "try\n  let bad = 1 / 0\ncatch e\n  push(log, \"caught\")\nend\nprint(log)\n",
            ],
        ),
        // (4) builtin の引数の型 error。
        case(
            "builtin_type_error",
            &[
                "let words = [\"a\", \"bb\"]\nlet d = {\"k\": 1}\n",
                "push(words, \"ccc\")\nd[\"k\"] = 2\nlet bad = len(1)\n",
                "print(words)\nprint(d)\n",
                "let sizes = []\nfor w in words\n  push(sizes, len(w))\nend\nprint(sizes)\n",
            ],
        ),
        // (5) 前の入力の List を `for` で回している本体の中の error。
        case(
            "error_in_for_over_previous_list",
            &[
                "let items = [3, 2, 1, 0, 5]\nlet out = []\n",
                "for v in items\n  push(out, 6 / v)\nend\n",
                "print(out)\nprint(items)\n",
                "for v in items\n  if v > 0\n    push(out, v * 2)\n  end\nend\nprint(out)\n",
            ],
        ),
        // vm-parity-for-iter-peak-heap（FIH-AT-03、issue #599 の Q1=A）: block の中の binding の rollback
        // journal entry の鍵 (tree の scope の番号, 名前)。基準の入力（`on` が false）との heap の差を比べる。
        // (1) 同じ名前の `let` を本体に持つ `for` を数回回す（鍵は反復をまたいで 1 回）。
        switched_case(
            "repl/",
            "journal_key_for_iterations",
            Mode::Repl,
            &[
                "let xs = [1, 2, 3, 4]\nlet total = 0\n",
                "if on\n  for x in xs\n    let s = x\n    total = total + s\n  end\nend\n",
                "print(total)\nprint(xs)\n",
            ],
        ),
        // (2) 同じ深さに続く 2 つの `if` の本体で同じ名前を `let` する（鍵は 1 回）。
        switched_case(
            "repl/",
            "journal_key_same_depth",
            Mode::Repl,
            &[
                "let xs = [1]\nlet n = 0\n",
                "if on\n  if true\n    let t = 1\n    n = n + t\n  end\n  if true\n    let t = 2\n    n = n + t\n  end\nend\n",
                "print(n)\n",
            ],
        ),
        // (3) 深さの違う block で同じ名前を `let` する（鍵は深さごと）。
        switched_case(
            "repl/",
            "journal_key_depths",
            Mode::Repl,
            &[
                "let n = 0\n",
                "if on\n  let u = 1\n  if true\n    let u = 2\n    if true\n      let u = 3\n      n = u\n    end\n  end\nend\n",
                "print(n)\n",
            ],
        ),
        // (4) 前の入力で定義した関数を呼び、その関数の中の block で `let` する（鍵の scope の番号に call
        // frame が入る）。関数は基準の側でも呼び、block だけを `if on` で分ける（tree は呼び出しごとに関数の
        // 名前の self-binding を課金する。`vm-parity-binding-slot-heap` の範囲）。
        switched_case(
            "repl/",
            "journal_key_in_function",
            Mode::Repl,
            &[
                "let xs = [1, 2]\nlet hits = []\nfn g()\n  if on\n    let v = 1\n    for x in xs\n      let v = x\n      push(hits, v)\n    end\n  end\n  return 1\nend\n",
                "g()\nif true\n  g()\nend\n",
                "print(hits)\n",
            ],
        ),
        // FIH-AT-03: `for` の中の runtime error で終わった入力の次の入力（error の入力の rollback で、
        // block の frame・binding の課金と journal entry が戻る）。
        switched_case(
            "repl/",
            "error_in_for_rolls_back_scope",
            Mode::Repl,
            &[
                "let xs = [1, 2, 3]\nlet seen = []\n",
                "if on\n  for x in xs\n    let q = x\n    push(seen, q)\n    if x == 2\n      let boom = q / 0\n    end\n  end\nend\n",
                "print(seen)\nfor x in xs\n  let r = x\nend\nprint(xs)\n",
            ],
        ),
        // 再宣言（判断役が選択（PR #607）、Q1=A）: REPL の入力の block の中で同じ名前を 2 回 `let` する。
        // journal entry は同じ鍵なので 1 回、古い binding の 32 は置き換えた時点で戻る。
        switched_case(
            "repl/",
            "redeclare_in_block",
            Mode::Repl,
            &[
                "let xs = [1, 2, 3]\nlet out = []\n",
                "if on\n  for x in xs\n    let a = x\n    let a = a + 1\n    let l = [a, a, a, a]\n    push(out, a)\n  end\nend\n",
                "print(out)\n",
            ],
        ),
    ]
}

// -----------------------------------------------------------------------------
// Dict の heap の delta 課金（fix-dict-retrack-key-bytes、DRK-AT-04）
// -----------------------------------------------------------------------------

/// index 代入で作った Dict の既存の key の上書きと、重複した key を含む Dict リテラル。基準のケースは
/// matrix と同じく、変数の宣言（`decl`）はそのままに本体を `if on` で囲み、`on` を false にした同じ形の
/// program（heap の差の比較に使う。宣言を `if` の外に置くのは、tree の binding の slot を差に入れないため）。
fn dict_retrack_cases() -> Vec<Case> {
    let program = |decl: &str, body: &str, enabled: bool| {
        let indented: String = body.lines().map(|line| format!("  {line}\n")).collect();
        format!("let on = {enabled}\n{decl}if on\n{indented}end\n")
    };
    let case = |name: &str, decl: &str, body: String| Case {
        name: format!("dict_retrack/{name}"),
        mode: Mode::Single,
        inputs: vec![program(decl, &body, true)],
        baseline: Some(vec![program(decl, &body, false)]),
    };
    // 重複した key（スカラーの上書き）を先に置く。VM の `DictInsert` は上書きの間 key の文字列を
    // 持ったまま挿入するので、Dict がほぼ作り終わった後の上書きでは peak_heap が tree より key の
    // 文字列 1 つぶん大きくなる（main でも同じ、このスライスの範囲外の lowering の差）。リテラルの評価を
    // `while` で繰り返さないのも、tree の `while` の本体の scope の peak_heap が VM と違う（main でも同じ）ため。
    let literal: Vec<String> = (0..50)
        .map(|j| format!("\"k0\": {j}"))
        .chain([
            "\"\": 1".to_string(),
            "\"\": 2".to_string(),
            "\"あい\": 2".to_string(),
            "\"あい\": 3".to_string(),
        ])
        .chain((1..50).map(|i| format!("\"k{i}\": {i}")))
        .collect();
    let literal = literal.join(", ");
    vec![
        case(
            "index_set_overwrite",
            "let d = {}\nlet e = null\nlet i = 0\nlet j = 0\n",
            String::from(
                "while i < 100\n  d[\"k\" + to_str(i)] = i\n  i = i + 1\nend\nwhile j < 30\n  d[\"k7\"] = j\n  d[\"\"] = j\n  d[\"あい\"] = [j]\n  j = j + 1\nend\ne = d\ne[\"k7\"] = \"shared\"\ne[\"new\"] = 1\nprint(len(d))\nprint(len(e))\nprint(d[\"k7\"])\nprint(e[\"k7\"])\nprint(d[\"あい\"])\n",
            ),
        ),
        case(
            "duplicate_key_literal",
            "let d = null\n",
            format!(
                "d = {{{literal}}}\nd = {{{literal}}}\nd = {{{literal}}}\nprint(len(d))\nprint(d[\"k0\"])\nprint(d[\"あい\"])\n"
            ),
        ),
    ]
}

// -----------------------------------------------------------------------------
// Dict リテラルの深度の要約（fix-vm-dict-literal-depth-settle、VDL-AT-02）
// -----------------------------------------------------------------------------

/// 最も深い値を浅い値で上書きする Dict リテラル（入れ子のものを含む）と、そのリテラルを入れ子にして
/// 深度の上限（256）に届かせる / 超えさせる program。
fn vdl_cases() -> Vec<Case> {
    let deep =
        |n: usize| format!("let e = 1\nlet i = 0\nwhile i < {n}\n  e = [e]\n  i = i + 1\nend\n");
    let wrap = |k: usize| {
        format!("let j = 0\nwhile j < {k}\n  d = [d]\n  j = j + 1\nend\nprint(len(d))\n")
    };
    let case = |name: &str, source: String| Case {
        name: format!("vdl/{name}"),
        mode: Mode::Single,
        inputs: vec![source],
        baseline: None,
    };
    vec![
        case(
            "overwrite_deepest",
            format!(
                "{}let d = {{\"a\": e, \"b\": 1, \"a\": 1, \"a\": e, \"a\": 2}}\nprint(d)\n{}",
                deep(255),
                wrap(255)
            ),
        ),
        case(
            "overwrite_deepest_overflow",
            format!(
                "{}let d = {{\"a\": e, \"b\": 1, \"a\": 1}}\n{}",
                deep(255),
                wrap(256)
            ),
        ),
        case(
            "nested_dict",
            format!(
                "{}let d = {{\"x\": {{\"a\": e, \"a\": 1}}, \"y\": [{{\"b\": e, \"b\": 2}}]}}\nprint(d)\n{}",
                deep(255),
                wrap(253)
            ),
        ),
        case(
            "literal_in_loop",
            format!(
                "{}let n = 0\nwhile n < 20\n  let d = {{\"a\": e, \"a\": n, \"b\": e, \"b\": 0}}\n  n = n + 1\nend\nprint(n)\n",
                deep(100)
            ),
        ),
        case(
            "element_overflow",
            format!("{}let d = {{\"a\": 1, \"a\": e}}\n", deep(256)),
        ),
    ]
}

/// VDL-AT-02: 最も深い値を浅い値で上書きする Dict リテラルが、tree と VM で値・出力・fuel・エラー・heap の
/// 各軸で一致する（`KNOWN_DIFFS` は増やさない）。
#[test]
fn vdl_at_02_dict_literal_depth_matches_known_diffs() {
    assert_eq!(vdl_cases().len(), 5);
    assert_gate("vdl/", vdl_cases);
}

// -----------------------------------------------------------------------------
// remove が通常の directory を空でも消さない（fix-remove-rejects-plain-dir、RRD-AT-02）
// -----------------------------------------------------------------------------

/// 空 directory と file への `remove` を、safe の `d` root（`Delete`・`Metadata`）と legacy の root で流す case 群。
fn rrd_cases() -> Vec<Case> {
    let safe = "try\n  print(remove(\"@d/emptydir\"))\ncatch e\n  print(e[\"type\"])\n  print(e[\"message\"])\nend\n\
print(path_exists(\"@d/emptydir\"))\nprint(remove(\"@d/f.txt\"))\nprint(path_exists(\"@d/f.txt\"))\n";
    let legacy = "let dir = env(\"TSG_TEST_DIR\")\nlet e0 = path_join(dir, \"emptydir\")\nlet f0 = path_join(dir, \"f.txt\")\n\
mkdir(e0)\nwrite_file(f0, \"x\")\ntry\n  print(remove(e0))\ncatch e\n  print(e[\"type\"])\n  print(e[\"message\"])\nend\n\
print(path_exists(e0))\nprint(remove(f0))\nprint(path_exists(f0))\n";
    [
        ("safe", Profile::Safe, safe),
        ("legacy", Profile::Legacy, legacy),
    ]
    .into_iter()
    .map(|(stem, profile, source)| Case {
        name: format!("rrd/{stem}"),
        mode: Mode::Linked(LinkedSetup {
            stem: if stem == "safe" {
                "rrd_safe"
            } else {
                "rrd_legacy"
            },
            profile,
        }),
        inputs: vec![source.to_string()],
        baseline: None,
    })
    .collect()
}

/// RRD-AT-02: 空 directory への `remove` が `host` になって directory が残り、file への `remove` は成功する
/// 流れが、tree と VM で値・error・出力・fuel・budget の各軸で一致する（`KNOWN_DIFFS` は増やさない）。
#[test]
fn rrd_at_02_remove_plain_dir_matches_known_diffs() {
    assert_eq!(rrd_cases().len(), 2);
    let (tree, vm) = with_stack(|| {
        let case = &rrd_cases()[0];
        (
            run_tree(case.mode, &case.inputs),
            run_vm(case.mode, &case.inputs),
        )
    });
    for (engine, run) in [("tree", &tree), ("vm", &vm)] {
        let Run::Steps(steps) = run else {
            panic!("{engine}: 経路が無い")
        };
        assert_eq!(steps[0].result, Ok(()), "{engine}");
        assert_eq!(
            String::from_utf8_lossy(&steps[0].output),
            "host\nhost function の実行に失敗しました: remove (filesystem)\ntrue\ntrue\nfalse\n",
            "{engine}"
        );
    }
    assert_gate("rrd/", rrd_cases);
}

// -----------------------------------------------------------------------------
// block の scope の heap 課金の戻す経路と cell の昇格（vm-parity-for-iter-peak-heap、FIH-AT-03・04）
// -----------------------------------------------------------------------------

/// `prefix` で始まる名前の case を、`let on = true` の入力と、`on` だけを false にした基準の入力
/// （同じ code。heap の差の比較に使う）で作る。各入力は `on` を読む本体を持つ。
fn switched_case(prefix: &str, name: &str, mode: Mode, inputs: &[&str]) -> Case {
    let build = |enabled: bool| {
        inputs
            .iter()
            .enumerate()
            .map(|(i, input)| {
                if i == 0 {
                    format!("let on = {enabled}\n{input}")
                } else {
                    input.to_string()
                }
            })
            .collect::<Vec<_>>()
    };
    Case {
        name: format!("{prefix}{name}"),
        mode,
        inputs: build(true),
        baseline: Some(build(false)),
    }
}

/// 関数の引数・self-binding・関数の本体の直下・トップレベルの binding の cell（§5.1 の 32）の課金の差を出す
/// case 群（vm-parity-binding-slot-heap の BSH-AT-01・02）。
///
/// これらの binding は基準の側にもあって打ち消し合うので、peak の時点が binding の前に来るか（(1)）、binding が
/// `if on` の中の呼び出しで作られる形（(2)〜(6)・(8)〜(11)）にする。(7) は `on` で切り替えられないトップレベルの
/// 再宣言なので、基準を「別の名前の宣言」にした組（名前の長さを揃えて AST と chunk の大きさを打ち消す）で比べる。
fn binding_cases() -> Vec<Case> {
    const BIG: &str = "[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]";
    let single = |name: &str, source: String| {
        switched_case("binding/", name, Mode::Single, &[source.as_str()])
    };
    // (9) の基準は、同じ数の closure（捕捉 2 つ）を作り、捕捉する binding だけを block の中の binding に替える
    // （function instance の大きさは engine ごとに違うので、基準の側でも同じ数を作って打ち消す）。
    let capture = "fn mk(p)\n  let q = p + 1\n  if on\n    return fn()\n      return p + q\n    end\n  end\n  let r = p\n  if true\n    let u = r\n    let v = q\n    return fn()\n      return u + v\n    end\n  end\nend\nlet fs = []\npush(fs, mk(1))\nprint(fs[0]())\nlet tmp = mk(2)\nprint(tmp())\nprint(len(fs))\n";
    vec![
        // (1) block の中で List を作った後にトップレベルの `let` を続ける。
        // tree の `if` の評価は終わった後に 96 の一時的な peak を残すので、`let` は 3 つ（32 × 3 = 96）でなく 4 つに
        // して、基準の peak が `let` の cell の側で決まるようにする。
        single("top_let_after_alloc", "if on\n  let big = range(0, 100)\n  print(len(big))\nend\nlet a = 1\nlet b = 2\nlet c = 3\nlet d = 4\nprint(a + b + c + d)\n".to_string()),
        // (2) 外で定義した名前付きの関数（引数あり・なし。本体の直下に `let` と List）を `if on` の中で呼ぶ。
        single("named_call", "fn g(p)\n  let q = p\n  let l = [p, q, p, q]\n  return len(l)\nend\nfn g0()\n  let l = [1, 2, 3, 4]\n  return len(l)\nend\nif on\n  print(g(1))\n  print(g0())\nend\n".to_string()),
        // (3) lambda の呼び出し（self-binding を作らない）。
        single("lambda_call", "let h = fn(p)\n  let q = [p, p, p]\n  return len(q)\nend\nif on\n  print(h(2))\nend\n".to_string()),
        // (4) 再帰（段ごとに引数と本体の直下の `let`）。
        single("recursion", "fn r(n)\n  let m = n - 1\n  if n == 0\n    return 0\n  end\n  return r(m) + 1\nend\nif on\n  print(r(5))\nend\n".to_string()),
        // (5) `map`・`filter`・`each` の callback（引数と本体の直下の `let`）。
        single("callbacks", "let xs = [1, 2, 3]\nfn cb(v)\n  let w = [v, v, v]\n  return len(w) + v\nend\nfn keep(v)\n  let w = [v, v]\n  return v > 1\nend\nfn note(v)\n  let w = [v]\n  print(len(w))\nend\nif on\n  print(map(xs, cb))\n  print(filter(xs, keep))\n  each(xs, note)\nend\n".to_string()),
        // (6) self-binding と同じ名前の引数（tree は引数の cell が self-binding の cell を置き換える）。
        single("param_shadows_self", "fn g(g)\n  let l = [g, g, g, g]\n  return len(l)\nend\nif on\n  print(g(3))\nend\n".to_string()),
        // (7) トップレベルの再宣言の後に List を作る（基準は別の名前の宣言）。
        Case {
            name: "binding/top_redeclare_then_alloc".to_string(),
            mode: Mode::Single,
            inputs: vec![format!("let a = 1\nlet a = 2\nlet big = {BIG}\nprint(len(big) + a)\n")],
            baseline: Some(vec![format!("let a = 1\nlet b = 2\nlet big = {BIG}\nprint(len(big) + a)\n")]),
        },
        // (8) 関数の本体の直下の再宣言の後に List を作る。
        single("fn_redeclare_then_alloc", format!("fn g(p)\n  let a = 1\n  let a = 2\n  let p = 3\n  let big = {BIG}\n  return len(big) + a + p\nend\nif on\n  print(g(0))\nend\n")),
        // (9) 引数・本体の直下の `let` を closure が捕捉して持ち出す（持ったまま・捨てた後）。
        single("capture_keep", capture.to_string()),
        single("capture_drop", format!("{capture}fs = []\nprint(len(fs))\n")),
        // (10) 引数を持つ関数の中の捕まらない例外が外側の `catch` に届く。
        single("throw_to_outer_catch", "fn bad(p)\n  let q = p\n  let l = [p, p, p, p]\n  return q / 0\nend\nfn mid(p)\n  let r = p\n  return bad(r)\nend\nif on\n  try\n    mid(1)\n  catch e\n    print(e[\"type\"])\n  end\nend\n".to_string()),
        // (11) `return` を本体の直下と block の中から行う。
        single("return_paths", "fn r1(p)\n  let q = [p, p]\n  return len(q)\nend\nfn r2(p)\n  let q = [p]\n  if p > 0\n    let z = [q, q]\n    return len(z)\n  end\n  return 0\nend\nif on\n  print(r1(1))\n  print(r2(1))\nend\n".to_string()),
        // BSH-AT-07: 重複した引数の名前を 3 回以上持つ関数と、self-binding と同じ名前の引数を持つ関数（名前付き・
        // callback）・lambda を `if on` の中で呼ぶ（VM は compile 時に決めた同じ名前の対の列で前の binding を戻す）。
        single("duplicate_params", "fn d(a, b, a, a, b)\n  let l = [a, b, a, b]\n  return len(l) + a + b\nend\nfn s(s, t, s)\n  let l = [s, t]\n  return len(l) + s\nend\nlet h = fn(x, x, x)\n  let l = [x, x]\n  return len(l) + x\nend\nfn cb(cb)\n  let w = [cb, cb]\n  return len(w) + cb\nend\nif on\n  print(d(1, 2, 3, 4, 5))\n  print(s(1, 2, 3))\n  print(h(1, 2, 3))\n  print(map([1, 2], cb))\nend\n".to_string()),
    ]
}

/// REPL・`ExecutionContext` の journal を張っている間の、トップレベル・self-binding・引数・関数の本体の直下の
/// binding と、呼び出しの入口の捕捉した名前の rollback journal entry（§5.1 の 48）の課金の差を出す case 群
/// （vm-parity-binding-journal-heap の BJH-AT-01・02。名前の接頭辞 `binding_journal/`）。
///
/// どの case も `Mode::Repl` と `Mode::Context(Plain)` の両方で流し（名前の末尾 `/repl`・`/context`）、基準との
/// heap の差（live・peak）を含む全軸で tree と一致することを見る。基準の作り方は `binding/` と同じで、entry は
/// `if on` の中の呼び出しで作るか、基準を「同じ長さの別の名前の宣言」にした組で数を変える。関数の値は基準の
/// 側でも同じだけ作る（function instance の大きさは engine ごとに違うので、差に入れない）。
fn binding_journal_cases() -> Vec<Case> {
    const BIG: &str = "[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]";
    let both = |name: &str, inputs: &[&str]| {
        [
            (Mode::Repl, "repl"),
            (Mode::Context(ContextSetup::Plain), "context"),
        ]
        .into_iter()
        .map(|(mode, tag)| {
            switched_case("binding_journal/", &format!("{name}/{tag}"), mode, inputs)
        })
        .collect::<Vec<_>>()
    };
    let pair = |name: &str, inputs: &[&str], baseline: &[&str]| {
        [
            (Mode::Repl, "repl"),
            (Mode::Context(ContextSetup::Plain), "context"),
        ]
        .into_iter()
        .map(|(mode, tag)| Case {
            name: format!("binding_journal/{name}/{tag}"),
            mode,
            inputs: inputs.iter().map(|s| s.to_string()).collect(),
            baseline: Some(baseline.iter().map(|s| s.to_string()).collect()),
        })
        .collect::<Vec<_>>()
    };
    let mut cases = Vec::new();
    // BJH-AT-01: `binding/` の (1)〜(11) と同じ形の入力を REPL・context で流す（1 入力）。
    for case in binding_cases() {
        let suffix = case.name.trim_start_matches("binding/").to_string();
        for (mode, tag) in [
            (Mode::Repl, "repl"),
            (Mode::Context(ContextSetup::Plain), "context"),
        ] {
            cases.push(Case {
                name: format!("binding_journal/{suffix}/{tag}"),
                mode,
                ..case.clone()
            });
        }
    }
    // BJH-AT-01: 観測の表の REPL・context の行（`let a = 1` / `let b = 2`、前の入力の `fn g(p)` を呼ぶ）。基準は
    // 同じ入力の中で同じ名前を宣言し直す列（entry の鍵が 1 つ少ない）。前の入力の関数の呼び出しは両方で同じにする
    // （呼び出しの entry は `same_depth_calls` などが `if on` で見る）。
    cases.extend(pair(
        "observed_rows",
        &[
            "let a = 1\n",
            "let b = 2\nlet c = 3\n",
            "fn g(p)\n  let q = p\n  return q\nend\n",
            "print(g(1))\nprint(g(2))\n",
            "let d = [1, 2]\n",
        ],
        &[
            "let a = 1\n",
            "let b = 2\nlet b = 3\n",
            "fn g(p)\n  let q = p\n  return q\nend\n",
            "print(g(1))\nprint(g(2))\n",
            "let d = [1, 2]\n",
        ],
    ));
    // BJH-AT-01: 同じ入力の中で同じトップレベルの名前を 2 回以上宣言する（前の入力にある名前と無い名前）。
    cases.extend(pair(
        "top_redeclare_many",
        &["let a = 1\n", &format!("let a = 2\nlet a = 3\nlet a = 4\nlet n = 1\nlet n = 2\nlet n = 3\nlet big = {BIG}\nprint(a + n)\n"), "print(a)\n"],
        &["let a = 1\n", &format!("let b = 2\nlet c = 3\nlet d = 4\nlet n = 1\nlet m = 2\nlet o = 3\nlet big = {BIG}\nprint(a + n)\n"), "print(a)\n"],
    ));
    // BJH-AT-01: 同じ深さで別の関数を 2 回ずつ呼ぶ（同じ鍵を 2 回課金しない）、`if` の中から呼ぶ（scope の番号が
    // ずれる）、再帰、callback、self-binding と同じ名前の引数、error で終わる入力とその次の入力。
    cases.extend(both(
        "same_depth_calls",
        &["fn f(p)\n  let q = p\n  return q\nend\nfn g(p)\n  let r = p\n  return r\nend\n", &format!("if on\n  print(f(1))\n  print(g(2))\n  print(f(3))\n  print(g(4))\n  let big = {BIG}\n  print(len(big))\nend\n")],
    ));
    cases.extend(both(
        "call_in_nested_if",
        &[&format!("fn f(p)\n  let q = [p, p]\n  return len(q)\nend\nif on\n  if true\n    print(f(1))\n    if true\n      print(f(2))\n    end\n  end\n  print(f(3))\n  let big = {BIG}\nend\n")],
    ));
    cases.extend(both(
        "recursion_and_callbacks",
        &["fn r(n)\n  let m = n - 1\n  if n == 0\n    return 0\n  end\n  return r(m) + 1\nend\nfn cb(cb)\n  let w = [cb, cb]\n  return len(w) + cb\nend\n", "if on\n  print(r(4))\n  print(map([1, 2, 3], cb))\n  print(filter([1, 2], cb))\n  each([1], cb)\nend\n"],
    ));
    cases.extend(both(
        "error_then_next",
        &["fn f(p)\n  let q = p\n  return q / 0\nend\nfn g(x)\n  let y = x\n  let z = y / 0\nend\nlet a = 1\n", "if on\n  let b = 2\n  let a = 3\n  print(f(a))\nend\n", "if on\n  print(a)\nend\nlet c = [a, a]\n", "let e = 1\nif on\n  g(1)\nend\n", "print(a)\n"],
    ));
    // BJH-AT-02: 定義の時点の捕捉の名前の集合。
    // (1) 定義の前・後に宣言したトップレベルの名前を参照する（後者は捕捉されない）。
    cases.extend(both(
        "capture_before_after",
        &["let x = 1\nfn f(p)\n  return p + x + y\nend\nlet y = 2\nif on\n  print(f(1))\nend\n"],
    ));
    // (2) 前の入力で定義した関数を次の入力で呼ぶ・前の入力の binding を参照する関数を定義する。
    cases.extend(both(
        "capture_across_inputs",
        &[
            "let x = 1\nfn f(p)\n  return p + x\nend\n",
            "fn h(p)\n  return x + f(p)\nend\nif on\n  print(f(1))\n  print(h(2))\nend\n",
            "if on\n  print(h(3))\nend\n",
        ],
    ));
    // (3)・(8) 関数の中で定義した関数（名前付き・lambda）が外側の引数・本体の直下の `let`・block の中の `let`・
    // 外側の関数が捕捉した名前・定義の後に宣言したトップレベルの名前を参照する。名前付きの関数の本体で自分の
    // 名前に代入した後に作る closure が、外側の関数が捕捉した名前を参照する。closure は基準の側でも作り、
    // 呼ぶのは `if on` の中だけにする。
    cases.extend(both(
        "capture_nested",
        &["fn mk(k)\n  fn outer(a)\n    let b = a + k\n    if true\n      let c = b\n      let g = fn(z)\n        return a + b + c + z + k + x\n      end\n      fn named(w)\n        return a + b + w + k + len([outer])\n      end\n      if on and a > 0\n        return g(1) + named(2)\n      end\n    end\n    return 0\n  end\n  fn s2(p)\n    s2 = 1\n    let h = fn()\n      return p + k + s2\n    end\n    if on\n      return h()\n    end\n    return 0\n  end\n  return [outer, s2]\nend\nlet x = 5\nlet fs = mk(3)\n", "print(fs[0](1))\nprint(fs[1](2))\n"],
    ));
    // (4) 捕捉した名前と同じ名前の引数・本体の直下の `let`（鍵が同じ）。
    cases.extend(both(
        "capture_same_key",
        &["let q = 1\nlet r = 2\nfn f(q)\n  let r = q\n  return q + r\nend\nif on\n  print(f(5))\nend\n"],
    ));
    // (5) 定義の時点の自分の名前を参照する再帰（最初の定義と再定義）。
    cases.extend(both(
        "capture_self_recursion",
        &["fn rec(n)\n  if n == 0\n    return 0\n  end\n  return rec(n - 1) + 1\nend\nif on\n  print(rec(3))\nend\n", "fn rec(n)\n  if n == 0\n    return 0\n  end\n  return rec(n - 1) + 2\nend\nif on\n  print(rec(3))\nend\n"],
    ));
    // (6) 本体の中で宣言するだけの名前が外側にもある（tree は捕捉する）。
    cases.extend(both(
        "capture_declared_only",
        &["let t = 1\nlet u = [1]\nfn f()\n  let t = 2\n  for u in [1, 2]\n    print(u)\n  end\n  return t\nend\nif on\n  print(f())\nend\n"],
    ));
    // (7) 代入と添字の代入だけで参照する名前、f-string の中の名前。
    cases.extend(both(
        "capture_assign_fstring",
        &["let u = 0\nlet l = [1, 2]\nlet nm = \"a\"\nfn f()\n  u = 1\n  l[0] = 3\n  return f\"{nm}-x\"\nend\nif on\n  print(f())\nend\nprint(u)\n"],
    ));
    cases
}

/// `return` と捕まらない例外が block の中から関数を抜ける経路（FIH-AT-03）と、ループ変数・block の中の
/// `let` を closure が捕捉して持ち出す経路（FIH-AT-04）。
///
/// 関数の定義は `if on` の外（宣言の側）に置き、引数と関数の本体の直下の `let` を持たない（function
/// instance の大きさの差と、関数の引数・本体の直下の binding の課金の差（`vm-parity-binding-slot-heap`）を
/// 差に入れないため）。closure の捕捉の case は、基準の側でも同じ数の closure（捕捉 1 つ）を作り、
/// 捕捉する binding だけを block の外の binding に替える（function instance の大きさを打ち消すため）。
fn scope_cases() -> Vec<Case> {
    // 関数は基準の側でも同じ回数呼ぶ（tree は呼び出しごとに関数の名前の self-binding を課金する。
    // `vm-parity-binding-slot-heap` の範囲）。block の課金の違いは関数の中の `if on` だけが作る。
    let unwind = "let xs = [1, 2, 3]\nlet trace = []\nfn rf()\n  if on\n    for x in xs\n      let a = x\n      if x == 2\n        return a\n      end\n    end\n  end\n  return 0\nend\nfn rw()\n  if on\n    while true\n      let b = 7\n      if b > 0\n        return b\n      end\n    end\n  end\n  return 0\nend\nfn rt()\n  if on\n    try\n      let c = 5\n      for x in xs\n        return c + x\n      end\n    catch e\n      return 0\n    end\n  end\n  return 0\nend\nfn thrower()\n  if on\n    for x in xs\n      let d = x\n      if x == 2\n        let z = d / 0\n      end\n    end\n  end\n  return 0\nend\npush(trace, rf())\npush(trace, rw())\npush(trace, rt())\ntry\n  thrower()\ncatch e\n  push(trace, e[\"type\"])\nend\nfor y in xs\n  let w = y\n  try\n    thrower()\n  catch e2\n    push(trace, w)\n  end\nend\nprint(trace)\n";
    let capture = "let p = 0\nlet q = 0\nlet keep = fn()\n  return p + q\nend\nlet xs = [1, 2, 3, 4]\nlet fs = []\nfor x in xs\n  let y = x * 2\n  if on\n    let fx = fn()\n      return x\n    end\n    let fy = fn()\n      return y\n    end\n    push(fs, fx)\n    push(fs, fy)\n  else\n    let gx = fn()\n      return p\n    end\n    let gy = fn()\n      return q\n    end\n    push(fs, gx)\n    push(fs, gy)\n  end\nend\nprint(len(fs))\nprint(fs[0]() + fs[1]())\n";
    // callback の case: `map`・`filter`・`each` は呼び出しの間に callback の外でも heap を持つので、基準と
    // 比べた peak が callback の本体の中に来るように、各 callback の本体の直下で大きめの List（`pad`）を持つ。
    // callback の引数と本体の直下の `let` の課金は tree だけにあり（`vm-parity-binding-slot-heap` の範囲）、
    // `pad` が無いと peak の時点が engine で分かれ、block の課金と関係のない差（24）が出るため。
    let callback = "let xs = [1, 2, 3]\nlet t = []\nfn cb(v)\n  let pad = [v, v, v, v, v, v, v, v, v, v, v, v, v, v, v, v]\n  if on\n    for x in xs\n      let a = x + v\n      if x == 2\n        return a + len(pad)\n      end\n    end\n  end\n  return v\nend\nfn keep(v)\n  let pad = [v, v, v, v, v, v, v, v, v, v, v, v, v, v, v, v]\n  if on\n    while true\n      let k = v\n      return k > 1\n    end\n  end\n  return v > len(pad)\nend\nfn bad(v)\n  let pad = [v, v, v, v, v, v, v, v, v, v, v, v, v, v, v, v]\n  if on\n    for x in xs\n      let d = x\n      if x == v\n        let z = d / 0\n      end\n    end\n  end\n  return v + len(pad)\nend\nfn note(v)\n  let pad = [v, v, v, v, v, v, v, v, v, v, v, v, v, v, v, v]\n  if on\n    try\n      let n = v\n      push(t, n)\n    catch e\n      push(t, 0)\n    end\n  end\nend\nlet r = map(xs, cb)\nlet f = filter(xs, keep)\neach(xs, note)\ntry\n  map(xs, bad)\ncatch e\n  push(t, e[\"type\"])\nend\nprint(r)\nprint(f)\nprint(t)\n";
    let single = |name: &str, source: String| {
        switched_case("scope/", name, Mode::Single, &[source.as_str()])
    };
    vec![
        single("unwind", unwind.to_string()),
        single(
            "unwind_in_fn",
            format!(
                "fn host()\n  {}\nend\nhost()\n",
                unwind.trim_end().replace('\n', "\n  ")
            ),
        ),
        // `map`・`filter`・`each` の callback（audit-vm-slice-fuel-b1 の明示の状態で回す呼び出し）の中の
        // block から `return` で抜ける経路と、callback の中の error が block を抜けて外側の `catch` に届く経路
        // （spec の「ほかのスライスとの関係」の、後に入る方が足す戻す経路の test）。
        single("callback_unwind", callback.to_string()),
        // 同じ block の中の同じ名前の再宣言（判断役が選択（PR #607）、Q1=A）。tree の `Env::set` は新しい cell を
        // 課金した後に古い cell を置き換えて 32 を戻すので、VM も同じ順で戻す。再宣言の後に heap を確保して、
        // 古い 32 を持ち続けると peak に出る形にする。捕捉されて cell へ昇格した古い binding は cell の寿命のまま
        // （`redeclare_after_capture`。基準の側で捕捉するトップレベルの `p` は、`keep` で先に cell にしておく。
        // トップレベルの binding の課金の差（`vm-parity-binding-slot-heap`）を差に入れないため）。
        single("redeclare_three", "if on\n  let a = 1\n  let a = 2\n  let a = 3\n  print(a)\nend\n".to_string()),
        single("redeclare_then_alloc", "if on\n  let a = 1\n  let a = 2\n  let big = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  print(len(big) + a)\nend\n".to_string()),
        single("redeclare_in_while", "let i = 0\nwhile i < 3\n  if on\n    let a = i\n    let a = a\n    let l = [a, a, a, a]\n  end\n  i = i + 1\nend\nprint(i)\n".to_string()),
        single("redeclare_loop_var", "let xs = [1, 2, 3]\nif on\n  for x in xs\n    let x = x * 2\n    let l = [x, x, x]\n  end\nend\nprint(xs)\n".to_string()),
        single("redeclare_catch_var", "if on\n  try\n    let z = 1 / 0\n  catch e\n    let e = 1\n    let l = [e, e, e]\n  end\nend\n".to_string()),
        single("redeclare_after_capture", "let p = 0\nlet keep = fn()\n  return p\nend\nlet fs = []\nif on\n  let a = 1\n  let f = fn()\n    return a\n  end\n  push(fs, f)\n  let a = 2\n  let l = [a, a, a, a]\n  print(fs[0]() + a)\nelse\n  let g = fn()\n    return p\n  end\n  push(fs, g)\nend\nprint(len(fs))\n".to_string()),
        single("redeclare_in_fn", "let xs = [1, 2]\nfn h()\n  if on\n    for x in xs\n      let b = x\n      let b = b + 1\n      let l = [b, b, b]\n    end\n  end\n  return 0\nend\nh()\nprint(h())\n".to_string()),
        // 内側の block（別の frame）で同じ名前を宣言した後に、外側の frame で再宣言する形と、`while` の反復ごとの
        // frame で前の反復の binding を再宣言と見なさない形（compiler の静的な探索の範囲が tree の scope と
        // 一致すること。判断役が選択（PR #607）、Q1=A の条件 2）。
        single("redeclare_after_inner_block", "if on\n  let a = 1\n  if true\n    let a = 2\n    let l = [a, a]\n  end\n  let a = 3\n  let big = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]\n  print(len(big) + a)\nend\n".to_string()),
        single("redeclare_per_iteration", "let i = 0\nwhile i < 3\n  if on\n    let a = i\n    let l = [a, a, a, a]\n  end\n  let b = i\n  let b = b + 1\n  i = i + 1\nend\nprint(i)\n".to_string()),
        // 捕捉の後（closure を持ったまま）と、持ち出した closure を捨てた後。
        single("capture_keep", capture.to_string()),
        single("capture_drop", format!("{capture}fs = []\nprint(len(fs))\n")),
        switched_case(
            "scope/",
            "capture_repl",
            Mode::Repl,
            &[
                "let p = 0\nlet q = 0\nlet keep = fn()\n  return p + q\nend\nlet xs = [1, 2, 3, 4]\nlet fs = []\n",
                &capture.replace(
                    "let p = 0\nlet q = 0\nlet keep = fn()\n  return p + q\nend\nlet xs = [1, 2, 3, 4]\nlet fs = []\n",
                    "",
                ),
                "fs[2]()\nfs[3]()\nfs = []\nprint(len(fs))\n",
            ],
        ),
    ]
}

// -----------------------------------------------------------------------------
// 埋め込み API の context の継続（vm-engine-run-route、VRR-AT-03・04）
// -----------------------------------------------------------------------------

/// `list_dir("@d")` の結果か、捕まえた error の type を出力する script（LMG-AT-05）。
const LIST_DIR_CAUGHT: &str =
    "try\n  for x in list_dir(\"@d\")\n    print(x)\n  end\ncatch e\n  print(e[\"type\"])\nend\n";

/// `now`・`env`・`input`・`print`・`exit(256)` を別々の `try` / `catch` で 3 回繰り返し、最後に `exit(3)`
/// （CHC-AT-05）。数える host call は grant の有無によらず 5 × 3 + 1 = 16 回。grant なしでは `print`・`exit` も
/// grant されず、catch の中は `print` を使わない。
const HOST_CALLS_SCRIPT: &str = "fn step()\n  try\n    now()\n  catch e\n    let t = e[\"type\"]\n  end\n  try\n    env(\"K\")\n  catch e\n    let t = e[\"type\"]\n  end\n  try\n    input()\n  catch e\n    let t = e[\"type\"]\n  end\n  try\n    print(\"p\")\n  catch e\n    let t = e[\"type\"]\n  end\n  try\n    exit(256)\n  catch e\n    let t = e[\"type\"]\n  end\nend\nstep()\nstep()\nstep()\nexit(3)\n";

fn context_cases() -> Vec<Case> {
    let case = |name: &str, setup: ContextSetup, inputs: &[&str]| Case {
        name: format!("context/{name}"),
        mode: Mode::Context(setup),
        inputs: inputs.iter().map(|s| s.to_string()).collect(),
        baseline: None,
    };
    vec![
        // VRR-AT-03: RuntimeError は rollback し、次の実行で前の値が戻っている。
        case(
            "runtime_error_rollback",
            ContextSetup::Plain,
            &[
                "let a = 1\nlet xs = [1]\n",
                "push(xs, 2)\na = 5\nprint(\"before\")\nlet b = 1 / 0\n",
                "print(a)\nprint(xs)\n",
                "print(b)\n",
            ],
        ),
        // VRR-AT-03: exit(3) は Exited { code: 3 } で commit し、次の実行でその実行の binding が残る。
        case(
            "exit_commit",
            ContextSetup::Plain,
            &[
                "let x = 0\nlet ys = [0]\n",
                "x = 7\npush(ys, 1)\nlet kept = \"k\"\nprint(\"before\")\nexit(3)\nprint(\"after\")\n",
                "print(x)\nprint(ys)\nprint(kept)\n",
            ],
        ),
        // VRR-AT-03（決定記録 Q3=A の条件 1）: exit の後の let は次の実行で未定義の名前。
        case(
            "exit_boundary_after_let",
            ContextSetup::Plain,
            &[
                "let a = 1\nexit(3)\nlet b = 2\n",
                "print(a)\n",
                "print(b)\n",
                "let b = a + 1\nprint(b)\n",
            ],
        ),
        // VRR-AT-03: 関数の中の exit。exit までに実行した top-level の binding だけが残る。
        case(
            "exit_in_function",
            ContextSetup::Plain,
            &[
                "let a = 1\nfn f()\n  let inner = 5\n  a = 2\n  exit(4)\nend\nlet c = f()\nlet d = 2\n",
                "print(a)\n",
                "print(c)\n",
                "print(inner)\n",
                "print(d)\n",
                "let e = a + 10\nprint(e)\n",
            ],
        ),
        // VRR-AT-03: block の中の exit。block の中の local は残さない。
        case(
            "exit_in_block",
            ContextSetup::Plain,
            &[
                "let a = 1\nif true\n  let blk = 2\n  a = 10\n  exit(5)\nend\nlet z = 3\n",
                "print(a)\n",
                "print(blk)\n",
                "print(z)\n",
                "let w = a + 1\nprint(w)\n",
            ],
        ),
        // VRR-AT-03: fuel の上限を小さくした実行の BudgetExceeded と rollback。
        case(
            "budget_exceeded_rollback",
            ContextSetup::Fuel { input: 1, fuel: 50 },
            &[
                "let n = 0\n",
                "n = 100\nwhile true\n  n = n + 1\nend\n",
                "print(n)\n",
            ],
        ),
        // CHC-AT-05（fix-context-host-call-charge）: `now`・`env`・`input`・`print`・`exit` を繰り返し、
        // grant あり・なしの両方で `max_host_calls` に届く（5 回目で止まる）／届かない（16 回で最後の exit まで進む）
        // 実行の結果・usage が tree と VM で一致する（5 回目の `exit(256)` で止まる／16 回で最後の `exit(3)` まで進む）。
        case(
            "host_calls_granted_limit",
            ContextSetup::HostCalls {
                grant: true,
                max: 4,
            },
            &[HOST_CALLS_SCRIPT, "print(\"after\")\n"],
        ),
        case(
            "host_calls_granted_within",
            ContextSetup::HostCalls {
                grant: true,
                max: 100,
            },
            &[HOST_CALLS_SCRIPT, "print(\"after\")\n"],
        ),
        case(
            "host_calls_ungranted_limit",
            ContextSetup::HostCalls {
                grant: false,
                max: 4,
            },
            &[HOST_CALLS_SCRIPT, "print(\"after\")\n"],
        ),
        case(
            "host_calls_ungranted_within",
            ContextSetup::HostCalls {
                grant: false,
                max: 100,
            },
            &[HOST_CALLS_SCRIPT, "print(\"after\")\n"],
        ),
        // VRR-AT-04: pre-cancel の Cancelled（usage を含む）。language-state を変えない。
        case(
            "pre_cancel",
            ContextSetup::PreCancel { input: 1 },
            &["let a = [1, 2, 3]\n", "a = 2\nprint(a)\n", "print(a)\n"],
        ),
        // VRR-AT-04: run の開始時点で過ぎた deadline の DeadlineExceeded。
        case(
            "deadline_exceeded",
            ContextSetup::Deadline { input: 1 },
            &["let a = [1, 2, 3]\n", "a = 2\nprint(a)\n", "print(a)\n"],
        ),
        // VRR-AT-04: capability を持ち越さない（2 回目は empty の capability で print が拒否される）。
        case(
            "capability_not_carried",
            ContextSetup::NoCapability { input: 1 },
            &[
                "let a = 1\nprint(\"one\")\n",
                "a = 2\nprint(\"two\")\n",
                "print(a)\n",
            ],
        ),
        // VRR-AT-04: ExecutionRequest::with_arguments の引数を args() で読む。
        case(
            "arguments",
            ContextSetup::Arguments { input: 0 },
            &["print(args())\n", "print(args())\n"],
        ),
        // VRR-AT-04: 同じ module を import する実行を 2 回続けたときの 2 回目の import の課金と値。
        case(
            "import_twice",
            ContextSetup::Import,
            &[
                "import \"import_lib.tsg\"\nprint(add(1, 2))\n",
                "import \"import_lib.tsg\"\nprint(greet(\"x\"))\nprint(LIB_VERSION)\n",
            ],
        ),
        // LMG-AT-05（fix-list-dir-metadata-grant）: `List` だけの grant は adapter 0 回で sandbox error。
        case(
            "list_dir_list_only",
            ContextSetup::ListDir {
                both: false,
                names: &["a", "b"],
            },
            &[LIST_DIR_CAUGHT],
        ),
        // LMG-AT-05: 両方 grant した root で整列した List。
        case(
            "list_dir_both",
            ContextSetup::ListDir {
                both: true,
                names: &["b", "c", "a"],
            },
            &[LIST_DIR_CAUGHT],
        ),
        // LMG-AT-05（LMG-AT-03 の名前）: 不正な名前は host error（`invalid_entry_name`）で、成功の List を返さない。
        case(
            "list_dir_invalid_empty",
            ContextSetup::ListDir {
                both: true,
                names: &["a", ""],
            },
            &[LIST_DIR_CAUGHT],
        ),
        case(
            "list_dir_invalid_dot",
            ContextSetup::ListDir {
                both: true,
                names: &["a", "."],
            },
            &[LIST_DIR_CAUGHT],
        ),
        case(
            "list_dir_invalid_dotdot",
            ContextSetup::ListDir {
                both: true,
                names: &["a", ".."],
            },
            &[LIST_DIR_CAUGHT],
        ),
        case(
            "list_dir_invalid_slash",
            ContextSetup::ListDir {
                both: true,
                names: &["a/b"],
            },
            &[LIST_DIR_CAUGHT],
        ),
        case(
            "list_dir_invalid_traversal",
            ContextSetup::ListDir {
                both: true,
                names: &["../../etc/passwd"],
            },
            &[LIST_DIR_CAUGHT],
        ),
        // LMG-AT-05（LMG-AT-04 の名前）: 4 つ以外は拒否しない。
        case(
            "list_dir_odd_names",
            ContextSetup::ListDir {
                both: true,
                names: &["a\\b", "a:b", "...", ".hidden", "a..b", "日本語"],
            },
            &[LIST_DIR_CAUGHT],
        ),
    ]
}

// -----------------------------------------------------------------------------
// fixture（VPD-AT-04）
// -----------------------------------------------------------------------------

fn fixture_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// `tests/fixtures/*.tsg` の stem の一覧（名前順）。
fn fixture_stems() -> Vec<String> {
    let mut stems: Vec<String> = std::fs::read_dir(fixture_dir())
        .expect("tests/fixtures を読めない")
        .filter_map(|entry| {
            let path = entry.expect("entry").path();
            (path.extension().and_then(|e| e.to_str()) == Some("tsg"))
                .then(|| path.file_stem()?.to_str().map(str::to_string))
                .flatten()
        })
        .collect();
    stems.sort();
    stems
}

fn fixture_cases() -> Vec<Case> {
    fixture_stems()
        .into_iter()
        .filter(|stem| {
            !FIXTURES_WITH_CAPABILITY
                .iter()
                .any(|(name, _, _)| name == stem)
        })
        .map(|stem| {
            let source = std::fs::read_to_string(fixture_dir().join(format!("{stem}.tsg")))
                .expect("fixture を読めない");
            Case {
                name: format!("fixture/{stem}"),
                mode: Mode::Single,
                inputs: vec![source],
                baseline: None,
            }
        })
        .collect()
}

// -----------------------------------------------------------------------------
// capability の要る fixture の in-process 比較（vm-parity-diff-b、VPD-AT-07・08）
// -----------------------------------------------------------------------------

/// capability の流し方で渡す capability の組。CLI の profile と同じ範囲にする（spec の Q1=A）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Profile {
    /// CLI の `--profile legacy` に当たる組: stdout・env・clock・fs（legacy の host path 翻訳付き、
    /// `TSUMUGI_SANDBOX` 相当の root 1 つ）。
    Legacy,
    /// CLI の `--allow-import-root default=<fixtures>` に当たる組: stdout・fixtures ディレクトリを
    /// `default` mount にした `FilesystemModuleResolver`。
    Import,
    /// CLI の safe profile の `--fs-root d=<dir> --fs-op d=delete,metadata` に当たる組: stdout・`d` mount の
    /// root（`Delete`・`Metadata` だけを grant）。root には空 directory `emptydir` と file `f.txt` を置く。
    Safe,
}

/// capability の流し方の 1 ケースの設定。`stem` は env の key/value を引く名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinkedSetup {
    stem: &'static str,
    profile: Profile,
}

/// print だけでは動かないため capability の流し方（`linked/<stem>`）で比べる fixture と、渡す capability・
/// 理由。ここに無い `tests/fixtures/*.tsg` は print だけの流し方（`fixture/<stem>`）に自動で入る。
/// import される側（spec の Q3=A）も単体の root として流す。
const FIXTURES_WITH_CAPABILITY: &[(&str, Profile, &str)] = &[
    (
        "env_allow",
        Profile::Legacy,
        "env（allow-list で見える key と見えない key）",
    ),
    (
        "env_protected_windows",
        Profile::Legacy,
        "env（TSUMUGI_ の保護された key が読めない）",
    ),
    (
        "error_sandbox",
        Profile::Legacy,
        "fs（root の外の read_file の拒否）",
    ),
    ("file_io", Profile::Legacy, "env・fs"),
    ("filesystem", Profile::Legacy, "env・fs"),
    (
        "local_utils",
        Profile::Legacy,
        "env・clock（now）・fs（path_exists）",
    ),
    ("string_utils", Profile::Legacy, "env・fs"),
    (
        "error_import_before_side_effects",
        Profile::Import,
        "import（解決の失敗が副作用より前）",
    ),
    ("error_import_non_top_level", Profile::Import, "import"),
    ("error_import_not_found", Profile::Import, "import"),
    ("function_id_import", Profile::Import, "import"),
    (
        "function_id_import_lib",
        Profile::Import,
        "import（import される側）",
    ),
    (
        "import_bad_syntax",
        Profile::Import,
        "import（import される側）",
    ),
    ("import_basic", Profile::Import, "import"),
    ("import_circular", Profile::Import, "import"),
    (
        "import_circular_a",
        Profile::Import,
        "import（import される側）",
    ),
    (
        "import_circular_b",
        Profile::Import,
        "import（import される側）",
    ),
    ("import_lib", Profile::Import, "import（import される側）"),
    ("import_nested", Profile::Import, "import"),
    (
        "import_nested_base",
        Profile::Import,
        "import（import される側）",
    ),
    (
        "import_nested_mid",
        Profile::Import,
        "import（import される側）",
    ),
    ("import_static_resolution", Profile::Import, "import"),
    ("runtime_global_failed_import", Profile::Import, "import"),
    ("runtime_global_import", Profile::Import, "import"),
    (
        "runtime_global_import_lib",
        Profile::Import,
        "import（import される側）",
    ),
];

/// `env_protected_windows` の専用 test（`tests/integration.rs`）と同じ secret marker と key。
const SECRET_MARKER: &str = "AUD031_WINDOWS_SECRET_MUST_NOT_LEAK";
const SECRET_KEYS: &[&str] = &[
    "TSUMUGI_AUD031_SECRET",
    "tsumugi_aud031_secret",
    "TsUmUgI_AuD031_SeCrEt",
    "TſUMUGI_AUD031_SECRET",
    "TSUMUGı_AUD031_SECRET",
];

/// fixture ごとの env の key/value（`tests/integration.rs` の `fixture_envs` と専用 test と同じ key）。
/// CLI は host の env 全体を snapshot に入れるので、fixture が読む host の key（`PATH`）は固定の値で入れる。
fn linked_env(stem: &str, dir: &std::path::Path) -> Vec<(String, String)> {
    let dir = dir.to_str().expect("UTF-8 パス").to_string();
    let mut entries = vec![
        (cli_fixture::TEST_DIR_ENV.to_string(), dir),
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
    ];
    match stem {
        // `TSUMUGI_ENV_ALLOW=TSG_TEST_ALLOWED,TSUMUGI_*` を通した後の snapshot（SECRET_DB_PASS は入らない）。
        "env_allow" => entries.push(("TSG_TEST_ALLOWED".into(), "visible_value".into())),
        // 保護された key を snapshot に入れても `env()` が読めないことを両 engine で比べる。
        "env_protected_windows" => entries.extend(
            SECRET_KEYS
                .iter()
                .map(|key| (key.to_string(), SECRET_MARKER.to_string())),
        ),
        _ => {}
    }
    entries
}

/// CLI の legacy profile が snapshot から外す `TSUMUGI_` の key（`src/cli_capability.rs` の
/// `tsumugi_is_protected` と同じ規則。Windows は大文字小文字を区別しない）。保護は engine ではなく
/// CLI が snapshot を組むときに行うので、in-process でも同じ規則で外してから両 engine に渡す。
fn cli_env_protected(key: &str) -> bool {
    if cfg!(windows) {
        key.to_uppercase().starts_with("TSUMUGI_")
    } else {
        key.starts_with("TSUMUGI_")
    }
}

/// snapshot に入れられない key（CLI が保護する key・形式の検査で落ちるもの）は CLI と同じく入れない。
fn environment_snapshot(entries: Vec<(String, String)>) -> tsumugi::EnvironmentSnapshot {
    use tsumugi::{DataClassification, EnvironmentSnapshot, EnvironmentValue};
    let mut values = Vec::new();
    for (key, value) in entries {
        if cli_env_protected(&key) {
            continue;
        }
        let key = if cfg!(windows) {
            key.to_uppercase()
        } else {
            key
        };
        let Ok(value) = EnvironmentValue::new(value, DataClassification::Public) else {
            continue;
        };
        if EnvironmentSnapshot::from_entries([(key.clone(), value.clone())]).is_ok() {
            values.push((key, value));
        }
    }
    EnvironmentSnapshot::from_entries(values).expect("env snapshot")
}

fn policy(n: u128) -> NonZeroU128 {
    NonZeroU128::new(n).expect("non-zero")
}

/// legacy の filesystem。CLI の `TSUMUGI_SANDBOX` に path を 1 つ渡したときと同じ形（`dir` を root にした
/// `legacy0` と `default` の 2 つの mount、host path 翻訳は `legacy0`）。`local_utils` だけは CLI が
/// `TSUMUGI_SANDBOX` を渡さない（`tests/support/cli_fixture.rs` の `fixture_envs`）ので、CLI の unrestricted と
/// 同じく `/` を `default` mount にし、host path 翻訳も `default` にする。
fn legacy_filesystem(stem: &str, dir: &std::path::Path) -> tsumugi::FilesystemCapability {
    use tsumugi::{
        FilesystemCapability, FilesystemRoot, FsOperation, MountName, OsDirectoryHandle,
        SymlinkPolicy,
    };
    let operations: std::collections::BTreeSet<FsOperation> = [
        FsOperation::Read,
        FsOperation::Write,
        FsOperation::Create,
        FsOperation::Delete,
        FsOperation::Metadata,
        FsOperation::List,
        FsOperation::RecursiveDelete,
    ]
    .into_iter()
    .collect();
    if stem == "local_utils" && cfg!(unix) {
        let root = std::path::PathBuf::from("/");
        let pid = policy(22);
        let handle = OsDirectoryHandle::new(root.clone(), pid, SymlinkPolicy::FollowWithinRoot);
        let mount = MountName::new("default").expect("mount");
        let fs_root = FilesystemRoot::new(
            mount.clone(),
            pid,
            operations,
            SymlinkPolicy::FollowWithinRoot,
            Arc::new(handle),
        )
        .expect("root");
        return FilesystemCapability::new_legacy([fs_root], [(mount, root)])
            .expect("legacy filesystem");
    }
    let mut roots = Vec::new();
    for (index, name) in ["legacy0", "default"].iter().enumerate() {
        let pid = policy(20 + index as u128);
        let handle =
            OsDirectoryHandle::new(dir.to_path_buf(), pid, SymlinkPolicy::FollowWithinRoot);
        roots.push(
            FilesystemRoot::new(
                MountName::new(*name).expect("mount"),
                pid,
                operations.clone(),
                SymlinkPolicy::FollowWithinRoot,
                Arc::new(handle),
            )
            .expect("root"),
        );
    }
    FilesystemCapability::new_legacy(
        roots,
        [(MountName::new("legacy0").expect("mount"), dir.to_path_buf())],
    )
    .expect("legacy filesystem")
}

/// 両 engine に渡す capability set を組む。同じ setup と dir からは同じ内容の set ができる。
fn linked_capabilities(
    setup: LinkedSetup,
    dir: &std::path::Path,
) -> (CapabilitySet, Arc<Mutex<Vec<u8>>>) {
    use tsumugi::{FilesystemModuleResolver, MountName, OsDirectoryHandle, SymlinkPolicy};
    let sink = Arc::new(Mutex::new(Vec::new()));
    let mut builder = CapabilitySet::builder()
        .stdout(Arc::new(CaptureOutput(Arc::clone(&sink))))
        .expect("stdout grant");
    match setup.profile {
        Profile::Legacy => {
            let clock = tsumugi::capability::FixedClock::new(
                policy(11),
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
            );
            builder = builder
                .legacy_fs_syntax()
                .environment(environment_snapshot(linked_env(setup.stem, dir)))
                .expect("env grant")
                .clock(Arc::new(clock))
                .expect("clock grant")
                .filesystem(legacy_filesystem(setup.stem, dir))
                .expect("fs grant");
        }
        Profile::Safe => {
            use tsumugi::{FilesystemCapability, FilesystemRoot, FsOperation};
            std::fs::create_dir_all(dir.join("emptydir")).expect("emptydir");
            std::fs::write(dir.join("f.txt"), b"x").expect("f.txt");
            let pid = policy(30);
            let handle = OsDirectoryHandle::new(dir.to_path_buf(), pid, SymlinkPolicy::DenyAll);
            let operations: std::collections::BTreeSet<FsOperation> =
                [FsOperation::Delete, FsOperation::Metadata]
                    .into_iter()
                    .collect();
            let root = FilesystemRoot::new(
                MountName::new("d").expect("mount"),
                pid,
                operations,
                SymlinkPolicy::DenyAll,
                Arc::new(handle),
            )
            .expect("root");
            builder = builder
                .filesystem(FilesystemCapability::new([root]).expect("safe filesystem"))
                .expect("fs grant");
        }
        Profile::Import => {
            let pid = policy(7);
            let handle = OsDirectoryHandle::new(fixture_dir(), pid, SymlinkPolicy::DenyAll);
            let resolver = FilesystemModuleResolver::new(
                pid,
                [(MountName::new("default").expect("mount"), Arc::new(handle))],
            )
            .expect("resolver");
            builder = builder
                .module_resolver(Arc::new(resolver))
                .expect("resolver grant");
        }
    }
    (builder.build(), sink)
}

/// fs を書くケースのディレクトリ。tree と VM は同じ path を使い、engine を流す前に毎回空にする。
fn linked_dir(stem: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("tsumugi-vm-parity-{}-{stem}", std::process::id()))
}

/// engine の 1 回の実行のあいだだけ置く空のディレクトリ。drop で消す（`tests/integration.rs` の `TestDir`
/// と同じ）。作るときにも消してから作り直すので、後に流す engine から前の engine のファイルは見えない。
struct FreshDir(std::path::PathBuf);

impl std::ops::Deref for FreshDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for FreshDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn fresh_dir(stem: &str) -> FreshDir {
    let dir = linked_dir(stem);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("一時ディレクトリの作成に失敗");
    FreshDir(dir)
}

/// CLI と同じ組み立てで compile → link する。compile・link の error は両 engine に同じ観測
/// （parse error と同じ扱い）として返す。
fn link_linked(
    source: &str,
    capabilities: &CapabilitySet,
) -> Result<(tsumugi::EmbeddingEngine, tsumugi::LinkedScript), TsumugiError> {
    use tsumugi::{
        CompileOptions, EmbeddingEngine, ExecutionId, LinkRequest, Source, SourceId,
        SystemMonotonicClock,
    };
    let engine = EmbeddingEngine::builder()
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), source),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .map_err(|errors| TsumugiError::parse(0, format!("compile: {errors:?}")))?;
    let clock = SystemMonotonicClock::new();
    let request = LinkRequest::new(
        ExecutionId::new(policy(0x4C49_4E4B)),
        capabilities.clone(),
        tree_budget(&clock),
    );
    let linked = engine
        .link(&script, request)
        .map_err(|error| TsumugiError::parse(0, format!("link: {error:?}")))?;
    Ok((engine, linked))
}

/// `Engine::run` は budget の deadline を request の clock と同じ domain に求めるので、上限は `config()`
/// のまま deadline だけをその clock のものにする（ledger は deadline 以外の上限で両 engine 同じ）。
fn tree_budget(clock: &dyn tsumugi::MonotonicClock) -> BudgetConfig {
    BudgetConfig {
        deadline: BudgetConfig::standard(clock).expect("budget").deadline,
        ..config()
    }
}

/// `exit(code)` の terminal を、両 engine で同じ形の error として観測する。
fn exit_error(code: Option<u8>) -> TsumugiError {
    TsumugiError::Runtime {
        line: 0,
        message: format!("exit({code:?})"),
        kind: tsumugi::error::ErrorKind::ProcessExit,
        trace: Vec::new(),
        message_id: None,
    }
}

/// 公開 `ExecutionError` と同じ field（kind・message・line・trace）だけを残す。tree は `Engine::run` が
/// 返す `ExecutionError` からしか観測できないので、VM の error も同じ field に揃えてから比べる。
fn public_fields(error: TsumugiError) -> TsumugiError {
    match error {
        TsumugiError::Runtime {
            line,
            message,
            kind,
            trace,
            ..
        } => TsumugiError::Runtime {
            line,
            message,
            kind,
            trace,
            message_id: None,
        },
        TsumugiError::Parse { line, message } => TsumugiError::Runtime {
            line,
            message,
            kind: tsumugi::error::ErrorKind::Internal,
            trace: Vec::new(),
            message_id: None,
        },
    }
}

fn from_execution_error(error: tsumugi::ExecutionError) -> TsumugiError {
    TsumugiError::Runtime {
        line: error.line.map_or(0, |line| line as usize),
        message: error.safe_message,
        kind: error.code,
        trace: error
            .trace
            .into_iter()
            .map(|frame| tsumugi::error::TraceFrame {
                name: frame.function,
                line: frame.line.map_or(0, |line| line as usize),
            })
            .collect(),
        message_id: None,
    }
}

fn run_tree_linked(setup: LinkedSetup, source: &str) -> Run {
    use tsumugi::{EmbeddingContext, EmbeddingOutcome, EmbeddingRequest, MonotonicClock};
    let dir = fresh_dir(setup.stem);
    let (capabilities, sink) = linked_capabilities(setup, &dir);
    let (engine, linked) = match link_linked(source, &capabilities) {
        Ok(pair) => pair,
        Err(error) => return Run::Steps(vec![parse_error_step(error)]),
    };
    let clock: Arc<dyn MonotonicClock> = Arc::new(tsumugi::SystemMonotonicClock::new());
    let request = EmbeddingRequest::new(tree_budget(clock.as_ref()), Arc::clone(&clock))
        .expect("request")
        .with_capabilities(capabilities)
        .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
    let mut context = EmbeddingContext::new(&engine);
    let (result, usage) = match engine.run(&linked, &mut context, request) {
        EmbeddingOutcome::Completed { usage } => (Ok(()), usage),
        EmbeddingOutcome::Exited { code, usage } => (Err(exit_error(Some(code))), usage),
        EmbeddingOutcome::RuntimeError { error, usage }
        | EmbeddingOutcome::BudgetExceeded { error, usage } => {
            (Err(from_execution_error(error)), usage)
        }
        other => (
            Err(TsumugiError::parse(0, format!("terminal: {other:?}"))),
            BudgetUsage::default(),
        ),
    };
    Run::Steps(vec![Step {
        result,
        output: take_output(&sink),
        usage,
    }])
}

fn run_vm_linked(setup: LinkedSetup, source: &str) -> Run {
    let dir = fresh_dir(setup.stem);
    let (capabilities, sink) = linked_capabilities(setup, &dir);
    let (_engine, linked) = match link_linked(source, &capabilities) {
        Ok(pair) => pair,
        Err(error) => return Run::Steps(vec![parse_error_step(error)]),
    };
    // `src/main.rs` の `execute_vm_with_path` と同じ組み立て。expand・compile の error は、root
    // source を課金した台帳の上の terminal として観測する（vm-parity-diff-a の `Mode::Single` と同じ）。
    // fuel の AST node は root の parse 済みの program（import 文を含む）を数えるので、linked program ではなく
    // `expand_for_cli` が返す root の program を `Vm::charge_link_graph` に渡す（fuel-bulk-charge-c）。
    let (chunk, root_program, expanded, early_error) = match linked.expand_for_cli() {
        Ok((root_program, linked_program, expanded)) => {
            match Compiler::new().compile(linked_program.as_ref().unwrap_or(&root_program)) {
                Ok(chunk) => (chunk, root_program, expanded, None),
                Err(error) => (empty_chunk(), root_program, expanded, Some(error)),
            }
        }
        // link が成功した root なので parse は通る。
        Err(error) => (
            empty_chunk(),
            parse(source).expect("root の parse"),
            Vec::new(),
            Some(error),
        ),
    };
    let mut vm = Vm::with_budget(chunk, config());
    vm.set_capabilities(capabilities);
    let result = match vm.charge_link_graph(source.len() as u64, &root_program, &expanded) {
        Err(error) => Err(error),
        Ok(_tokens) => match early_error {
            Some(error) => Err(error),
            None => vm.run(),
        },
    };
    let result = match result {
        Err(error) if error.kind() == Some(tsumugi::error::ErrorKind::ProcessExit) => {
            Err(exit_error(vm.take_pending_exit()))
        }
        other => other.map_err(public_fields),
    };
    Run::Steps(vec![Step {
        result,
        output: take_output(&sink),
        usage: vm.budget_usage(),
    }])
}

fn empty_chunk() -> tsumugi::verifier::VerifiedChunk {
    Compiler::new()
        .compile(&parse("").expect("空の source"))
        .expect("空の chunk")
}

fn linked_cases() -> Vec<Case> {
    FIXTURES_WITH_CAPABILITY
        .iter()
        .map(|&(stem, profile, _)| Case {
            name: format!("linked/{stem}"),
            mode: Mode::Linked(LinkedSetup { stem, profile }),
            inputs: vec![
                std::fs::read_to_string(fixture_dir().join(format!("{stem}.tsg")))
                    .expect("fixture を読めない"),
            ],
            baseline: None,
        })
        .collect()
}

// -----------------------------------------------------------------------------
// CLI の stdout・stderr・終了コードの byte 比較（vm-parity-diff-b、VPD-AT-09）
// -----------------------------------------------------------------------------

/// CLI の 1 回の起動の観測。
#[derive(Debug, Clone, PartialEq, Eq)]
struct CliRun {
    stdout: Vec<u8>,
    /// VM は `WARN_VM_EXPERIMENTAL` の 1 行を除いた後（spec の Q2=A）。
    stderr: Vec<u8>,
    exit: Option<i32>,
}

/// CLI の 1 ケース。引数と環境変数は `tests/integration.rs` と同じ組み立て（`tests/support/cli_fixture.rs`）。
#[derive(Debug, Clone)]
struct CliCase {
    name: String,
    stem: String,
    /// `env_protected_windows` の `TSUMUGI_ENV_ALLOW` の有無（専用 test と同じ 2 通り）。
    allow_all: Option<bool>,
}

fn cli_cases() -> Vec<CliCase> {
    let mut cases = Vec::new();
    for stem in fixture_stems() {
        if stem == "env_protected_windows" {
            for (allow_all, label) in [(false, "allow_unset"), (true, "allow_all")] {
                cases.push(CliCase {
                    name: format!("cli/{stem}/{label}"),
                    stem: stem.clone(),
                    allow_all: Some(allow_all),
                });
            }
        } else {
            cases.push(CliCase {
                name: format!("cli/{stem}"),
                stem,
                allow_all: None,
            });
        }
    }
    cases
}

fn cli_dir(case: &CliCase) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tsumugi-vm-parity-cli-{}-{}",
        std::process::id(),
        case.name.replace('/', "-")
    ))
}

fn run_cli(case: &CliCase, use_vm: bool) -> CliRun {
    use std::process::{Command, Stdio};
    let stem = case.stem.as_str();
    // fs を書く fixture のために、tree と VM で同じ path の空のディレクトリを作り直す。
    let dir = cli_dir(case);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).expect("一時ディレクトリの作成に失敗");
    let dir_str = dir.to_str().expect("UTF-8 パス");

    let mut command = Command::new(env!("CARGO_BIN_EXE_tsumugi"));
    if use_vm {
        command.arg("--vm");
    }
    let custom_legacy = matches!(stem, "env_allow" | "env_protected_windows");
    if cli_fixture::fixture_needs_legacy(stem) || custom_legacy {
        command.arg("--profile").arg("legacy");
    }
    if cli_fixture::fixture_has_import(stem) {
        let root = format!("default={}", fixture_dir().to_str().expect("UTF-8 パス"));
        command.arg("--allow-import-root").arg(root);
    }
    command
        .arg(fixture_dir().join(format!("{stem}.tsg")))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match stem {
        // `tests/integration.rs` の `env_allow_list` と同じ環境変数。
        "env_allow" => {
            command
                .env("TSUMUGI_ENV_ALLOW", "TSG_TEST_ALLOWED,TSUMUGI_*")
                .env("TSG_TEST_ALLOWED", "visible_value")
                .env("SECRET_DB_PASS", "hunter2");
        }
        // `run_windows_protected_env_keys` と同じ環境変数（OS を問わず流す）。
        "env_protected_windows" => {
            command.env("TSUMUGI_SANDBOX", fixture_dir());
            for key in SECRET_KEYS {
                command.env(key, SECRET_MARKER);
            }
            if case.allow_all == Some(true) {
                command.env("TSUMUGI_ENV_ALLOW", "*");
            } else {
                command.env_remove("TSUMUGI_ENV_ALLOW");
            }
        }
        _ => {
            for (key, value) in cli_fixture::fixture_envs(stem, dir_str) {
                command.env(key, value);
            }
        }
    }
    let context = format!("{} [{}]", case.name, if use_vm { "vm" } else { "tree" });
    let child = command
        .spawn()
        .unwrap_or_else(|error| panic!("{context}: tsumugi の起動に失敗: {error}"));
    // 時間の上限を超えたら差ではなく test の失敗にする（wait_with_timeout が panic する）。
    let output =
        cli_fixture::wait_with_timeout(child, cli_fixture::fixture_timeout(stem), &context);
    std::fs::remove_dir_all(&dir).ok();
    let stderr = if use_vm {
        strip_vm_warning(&output.stderr)
    } else {
        output.stderr
    };
    CliRun {
        stdout: output.stdout,
        stderr,
        exit: output.status.code(),
    }
}

/// VM の stderr から `WARN_VM_EXPERIMENTAL` の最初の 1 行だけを byte のまま除く
/// （`cli_fixture::stderr_without_vm_warning` と同じ規則。改行の正規化はしない）。
fn strip_vm_warning(raw: &[u8]) -> Vec<u8> {
    let warning = cli_fixture::WARN_VM_EXPERIMENTAL.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut removed = false;
    for line in raw.split_inclusive(|&b| b == b'\n') {
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        if !removed && body == warning {
            removed = true;
            continue;
        }
        out.extend_from_slice(line);
    }
    out
}

/// byte 列の差を、長さ・最初に違う位置・その前後（前 40 byte・後 80 byte）で読める形にする。
fn describe_bytes(tree: &[u8], vm: &[u8]) -> (String, String) {
    let at = tree
        .iter()
        .zip(vm)
        .position(|(a, b)| a != b)
        .unwrap_or(tree.len().min(vm.len()));
    let window = |bytes: &[u8]| {
        let start = at.saturating_sub(40);
        let end = (at + 80).min(bytes.len());
        let start = start.min(end);
        format!(
            "{} bytes, 最初の差 @{at}: {:?}",
            bytes.len(),
            String::from_utf8_lossy(&bytes[start..end])
        )
    };
    (window(tree), window(vm))
}

fn compare_cli(name: &str, tree: &CliRun, vm: &CliRun) -> Vec<Diff> {
    let mut diffs = Vec::new();
    let mut push = |axis, (tree, vm): (String, String)| {
        diffs.push(Diff {
            case: name.to_string(),
            axis,
            tree,
            vm,
        })
    };
    if tree.stdout != vm.stdout {
        push(Axis::CliStdout, describe_bytes(&tree.stdout, &vm.stdout));
    }
    if tree.stderr != vm.stderr {
        push(Axis::CliStderr, describe_bytes(&tree.stderr, &vm.stderr));
    }
    if tree.exit != vm.exit {
        push(
            Axis::CliExit,
            (format!("{:?}", tree.exit), format!("{:?}", vm.exit)),
        );
    }
    diffs
}

/// CLI の全ケースを流す。起動の数が多いので、ケースを thread に分ける（1 ケースの tree と VM は
/// 同じ thread で順に流す。同じ path のディレクトリを作り直して使うため）。
fn cli_diffs(cases: Vec<CliCase>) -> Vec<Diff> {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let queue = Mutex::new(cases.into_iter());
    let diffs = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let Some(case) = queue.lock().expect("lock").next() else {
                        break;
                    };
                    let tree = run_cli(&case, false);
                    let vm = run_cli(&case, true);
                    diffs
                        .lock()
                        .expect("lock")
                        .extend(compare_cli(&case.name, &tree, &vm));
                }
            });
        }
    });
    let mut diffs = diffs.into_inner().expect("lock");
    diffs.sort_by(|a, b| (&a.case, a.axis as u8).cmp(&(&b.case, b.axis as u8)));
    diffs
}

// =============================================================================
// 既知の差分一覧と gate（VPD-AT-05）
// =============================================================================

/// 既知の差分の 1 項目。`pattern` は case の名前で、`*` は任意の文字列（空を含む）に当たる。
#[derive(Debug, Clone, Copy)]
struct KnownDiff {
    id: &'static str,
    axis: Axis,
    pattern: &'static str,
    description: &'static str,
}

/// `*` だけを特別扱いする glob。
fn glob_match(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((head, rest)) => {
            let Some(text) = text.strip_prefix(head) else {
                return false;
            };
            (0..=text.len())
                .filter(|&i| text.is_char_boundary(i))
                .any(|i| glob_match(rest, &text[i..]))
        }
    }
}

impl KnownDiff {
    fn matches(&self, diff: &Diff) -> bool {
        self.axis == diff.axis && glob_match(self.pattern, &diff.case)
    }
}

/// 今ある tree と VM の差（vm-parity-diff-a の実装 PR で test を流して作った）。
/// 差を直すスライスは、同じ PR でその項目を消す。0 件になったらフェーズの終わり（手順書 §6.7）。
const KNOWN_DIFFS: &[KnownDiff] = &[];

/// `diffs` を `known` と突き合わせ、問題（一覧に無い差・差の出ない項目）を返す。
/// `scope` は今回流したケースの名前の接頭辞で、その範囲の項目だけを「差の出ない項目」の対象にする。
fn gate(diffs: &[Diff], known: &[KnownDiff], scope: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for diff in diffs {
        if !known.iter().any(|item| item.matches(diff)) {
            problems.push(format!("一覧に無い差: {diff}"));
        }
    }
    for item in known.iter().filter(|item| item.pattern.starts_with(scope)) {
        if !diffs.iter().any(|diff| item.matches(diff)) {
            problems.push(format!(
                "差の出なくなった項目が一覧に残っている: {} [{:?}] {} — {}",
                item.id, item.axis, item.pattern, item.description
            ));
        }
    }
    problems
}

/// tree の再帰評価のため、大きいスタックの thread で流す。
fn with_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(f)
        .expect("thread")
        .join()
        .expect("thread panicked")
}

/// ケースを流して gate にかけ、問題があれば全件を出して落とす。
fn assert_gate(scope: &'static str, cases: fn() -> Vec<Case>) {
    let diffs = with_stack(move || cases().iter().flat_map(Case::run).collect::<Vec<_>>());
    let problems = gate(&diffs, KNOWN_DIFFS, scope);
    assert!(
        problems.is_empty(),
        "{scope}: 既知の差分一覧と実際の差が一致しない（{} 件）\n{}",
        problems.len(),
        problems.join("\n")
    );
}

// =============================================================================
// テスト
// =============================================================================

/// VPD-AT-01: わざと差を作った組（tree と VM に違う source を渡す）で、各軸の差を
/// 「ケース・軸・tree の値・VM の値」で報告する。経路の欠けも報告する。
#[test]
fn vpd_at_01_compare_reports_each_axis() {
    let diffs = with_stack(|| {
        let tree_src = vec!["let xs = range(0, 3)\nprint(1)\n".to_string()];
        let vm_src = vec![
            "let xs = range(0, 300)\nlet s = upper(\"ab\")\nfor i in range(0, 3)\nend\nprint(22)\nlet z = 1 / 0\n"
                .to_string(),
        ];
        let base = vec!["let q = 0\n".to_string()];
        let tree = run_tree(Mode::Single, &tree_src);
        let vm = run_vm(Mode::Single, &vm_src);
        let (tree_base, vm_base) = (run_tree(Mode::Single, &base), run_vm(Mode::Single, &base));
        let mut diffs = compare("probe", &tree, &vm, Some((&tree_base, &vm_base)));
        // 同じ source なら差は出ない。
        assert!(compare("same", &tree, &run_tree(Mode::Single, &tree_src), None).is_empty());
        // 経路の欠け（vm-engine-run-route で `Mode::Context` の VM にも経路ができたので、経路なしは
        // 合成した `Run::NoRoute` で作る。後のスライスで経路の欠けを一覧へ載せられるよう軸は残す）。
        let inputs = vec!["print(1)\n".to_string()];
        diffs.extend(compare(
            "route",
            &run_tree(Mode::Context(ContextSetup::Plain), &inputs),
            &Run::NoRoute("合成した経路の欠け"),
            None,
        ));
        diffs
    });
    for axis in [
        Axis::Error,
        Axis::Output,
        Axis::Fuel,
        Axis::Counters,
        Axis::Peaks,
        Axis::Heap,
    ] {
        let diff = diffs
            .iter()
            .find(|d| d.case == "probe" && d.axis == axis)
            .unwrap_or_else(|| panic!("{axis:?} の差を報告しない: {diffs:#?}"));
        assert_ne!(diff.tree, diff.vm);
        assert!(diff.tree.starts_with("入力0: "), "{diff}");
    }
    let route = diffs.iter().find(|d| d.case == "route").expect("経路の差");
    assert_eq!(route.axis, Axis::Route);
    assert!(route.vm.contains("経路なし"), "{route}");
}

/// VPD-AT-02: matrix のケースが、書き換えの種類 × 値の持ち方 × 変数の置き場所の全組で生成され、
/// 各ケースが基準のケースを対で持つ。
#[test]
fn vpd_at_02_matrix_covers_every_combination() {
    let cases = matrix_cases();
    assert_eq!(OPS.len(), 16);
    assert_eq!(HOLDINGS.len(), 2);
    assert_eq!(PLACES.len(), 6);
    assert_eq!(cases.len(), OPS.len() * HOLDINGS.len() * PLACES.len());
    let mut names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), cases.len(), "ケースの名前が重複している");
    for case in &cases {
        let baseline = case.baseline.as_ref().expect("基準のケース");
        assert_eq!(baseline.len(), case.inputs.len(), "{}", case.name);
        assert_ne!(baseline, &case.inputs, "{}", case.name);
    }
    // context の置き場所は、tree・VM とも `Engine::run` で流す（vm-engine-run-route で KD-1 を消した）。
    assert!(
        cases
            .iter()
            .filter(|c| c.name.starts_with("matrix/context_prev/"))
            .all(|c| c.mode == Mode::Context(ContextSetup::Plain))
    );
    assert!(
        !KNOWN_DIFFS
            .iter()
            .any(|k| k.axis == Axis::Route
                && glob_match(k.pattern, "matrix/context_prev/push/unique")),
        "context の置き場所の経路なしが一覧に残っている"
    );
}

/// VPD-AT-02・05: matrix の全ケースを全軸で比べ、差が既知の差分一覧と完全一致する。
/// VRR-AT-02: `matrix/context_prev/*` は tree・VM とも `Engine::run` で流し、KD-1 の無い一覧で gate が通る。
#[test]
fn vpd_at_02_matrix_matches_known_diffs() {
    assert_gate("matrix/", matrix_cases);
}

/// VPD-AT-03・05: REPL 継続のケースを入力ごとに全軸で比べ、差が既知の差分一覧と完全一致する。
/// RFE-AT-01・RFE-AT-02・RFE-AT-04（vm-parity-repl-error-fuel）: 一覧に `repl/` の項目は無く、error で終わる入力の
/// case を足しても差は出ない（この file の `cli/` の case も一覧に項目を足さずに緑）。
#[test]
fn vpd_at_03_repl_continuation_matches_known_diffs() {
    let cases = repl_cases();
    // error の入力・前の入力の変数の書き換え・前の入力の closure の呼び出しを含む。
    assert!(cases.iter().any(|c| c.name == "repl/rollback_after_error"));
    assert!(
        cases
            .iter()
            .any(|c| c.name == "repl/closure_from_previous_input")
    );
    assert!(
        cases
            .iter()
            .any(|c| c.name == "repl/rewrite_previous_bindings")
    );
    // RFE-AT-01（vm-parity-repl-error-fuel）: REPL の error の入力の fuel の差（旧 KD-4）は一覧に無く、
    // error で終わった入力の committed fuel も tree と一致する。
    assert!(KNOWN_DIFFS.iter().all(|k| k.id != "KD-4"));
    assert!(KNOWN_DIFFS.iter().all(|k| !k.pattern.starts_with("repl/")));
    // RFE-AT-02: error で終わる入力の形を広げた (1)〜(5) の case も、項目を足さずに全軸で一致する。
    for name in [
        "repl/error_after_while",
        "repl/error_in_function_called_from_loop",
        "repl/uncaught_after_caught",
        "repl/builtin_type_error",
        "repl/error_in_for_over_previous_list",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    assert_gate("repl/", repl_cases);
}

// -----------------------------------------------------------------------------
// UTF-8 payload の copy・scan と I/O の fuel（fuel-bulk-charge-b、FBCb-AT-04）
// -----------------------------------------------------------------------------

fn fuel_bulk_charge_b_cases() -> Vec<Case> {
    let long = "a".repeat(130);
    let single = |name: &str, source: String| Case {
        name: format!("fbcb/{name}"),
        mode: Mode::Single,
        inputs: vec![source],
        baseline: None,
    };
    vec![
        // 新しい String body の copy（literal・連結・f-string・to_str・slice・replace・split・join・for の Str）。
        single(
            "copy",
            format!(
                "let s = \"{long}\"\nlet t = s + s\nlet f = f\"{{s}}-{{t}}\"\nlet r = to_str([s, 1])\nlet c = slice(s, 0, 65)\nlet p = replace(t, \"a\", \"bb\")\nlet xs = split(f, \"-\")\nlet j = join(xs, \"+\")\nlet n = 0\nfor ch in \"あいう{long}\"\n  n = n + 1\nend\nprint(len(t))\nprint(len(p))\nprint(n)\n"
            ),
        ),
        // Str の走査（builtin・`len(識別子)` の fast path・式の引数の len・Str の index 式（範囲外を含む））。
        single(
            "scan",
            format!(
                "let s = \"{long}\"\nlet xs = [s]\nprint(len(s))\nprint(len(xs[0]))\nprint(contains(s, \"b\"))\nprint(starts_with(s, \"aa\"))\nprint(ends_with(s, s))\nprint(to_int(\"0000000000\"))\nprint(upper(s) == lower(upper(s)))\nprint(trim(s) == s)\nprint(reverse(s) == s)\nprint(path_join(s, \"b\"))\nprint(format_time(0, s))\nprint(s[0])\nprint(s[-1])\nfn at(i)\n  let local = s\n  return local[i]\nend\nprint(at(3))\ntry\n  print(s[200])\ncatch e\n  print(e[\"type\"])\nend\n"
            ),
        ),
        // I/O（print の payload）。
        single(
            "print",
            format!("let s = \"{long}\"\nprint(s)\nprint([s, s])\nprint(s, 1, s)\n"),
        ),
        Case {
            name: "fbcb/fs".to_string(),
            mode: Mode::Linked(LinkedSetup {
                stem: "fbcb_fs",
                profile: Profile::Legacy,
            }),
            inputs: vec![format!(
                "let dir = env(\"TSG_TEST_DIR\")\nlet path = path_join(dir, \"fbcb.txt\")\nwrite_file(path, \"{long}\")\nappend_file(path, [1, \"{long}\"])\nlet c = read_file(path)\nprint(len(c))\nprint(len(read_lines(path)))\n"
            )],
            baseline: None,
        },
    ]
}

/// FBCb-AT-04: UTF-8 payload の copy・scan（Str の index 式 `s[i]` と `len(識別子)` の fast path を含む）・I/O の
/// 課金を通るケースで、値・出力・fuel・budget の各カウンタ・heap の軸が tree と VM で一致する（`KNOWN_DIFFS` は 0 件）。
#[test]
fn fbcb_at_04_utf8_payload_matches_known_diffs() {
    assert!(KNOWN_DIFFS.is_empty());
    let cases = fuel_bulk_charge_b_cases();
    for name in ["fbcb/copy", "fbcb/scan", "fbcb/print", "fbcb/fs"] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    assert_gate("fbcb/", fuel_bulk_charge_b_cases);
}

// -----------------------------------------------------------------------------
// Dict の key の copy・検索と env の key の fuel（fuel-bulk-charge-b2、FBCb2-AT-04）
// -----------------------------------------------------------------------------

fn fuel_bulk_charge_b2_cases() -> Vec<Case> {
    let k64 = "k".repeat(64);
    let k65 = "m".repeat(65);
    let single = |name: &str, source: String| Case {
        name: format!("fbcb2/{name}"),
        mode: Mode::Single,
        inputs: vec![source],
        baseline: None,
    };
    vec![
        // Dict literal の key（変数・literal）、index 代入（新しい key・既にある key）、共有 Dict の最初の書き込み（detach）。
        single(
            "dict_key_copy",
            format!(
                "let k = \"{k64}\"\nlet j = \"{k65}\"\nlet d = {{k: 1, j: 2, \"x\": 3}}\nlet e = d\ne[\"y\"] = 4\nd[k] = 5\nd[\"{k64}z\"] = 6\nprint(len(keys(d)))\nprint(len(keys(e)))\nprint(d[j])\n"
            ),
        ),
        // Dict の key の検索（index・`has_key`・`contains`。key があるときと無いとき）。
        single(
            "dict_key_lookup",
            format!(
                "let k = \"{k65}\"\nlet d = {{\"a\": 1}}\nd[k] = 2\nprint(d[k])\nprint(d[\"zz\"])\nprint(has_key(d, k))\nprint(has_key(d, \"{k64}\"))\nprint(contains(d, k))\nprint(contains(d, \"q\"))\nfn at(key)\n  let local = d\n  return local[key]\nend\nprint(at(k))\n"
            ),
        ),
        // key が Str でない Dict の index・`has_key` は検索の fuel を払わずに今の error。
        single(
            "dict_key_type_error",
            "let d = {\"a\": 1}\ntry\n  print(d[1])\ncatch e\n  print(e[\"type\"])\nend\ntry\n  print(has_key(d, 1))\ncatch e\n  print(e[\"type\"])\nend\n"
                .to_string(),
        ),
        // `s[i]` の結果の 1 文字（範囲外を含む）。
        single(
            "str_index_result",
            "let s = \"あいう\"\nprint(s[0])\nprint(s[-1])\ntry\n  print(s[3])\ncatch e\n  print(e[\"type\"])\nend\n"
                .to_string(),
        ),
        // `input()`（65 byte・128 byte の行と EOF）の結果の copy。
        Case {
            name: "fbcb2/input".to_string(),
            mode: Mode::Context(ContextSetup::Stdin),
            inputs: vec![
                "let a = input()\nlet b = input()\nlet c = input()\nprint(len(a))\nprint(len(b))\nprint(c)\n"
                    .to_string(),
            ],
            baseline: None,
        },
        // `args()`（2 要素）の結果の copy。
        Case {
            name: "fbcb2/args".to_string(),
            mode: Mode::Context(ContextSetup::Arguments { input: 0 }),
            inputs: vec!["let a = args()\nprint(len(a))\nprint(a[1])\n".to_string()],
            baseline: None,
        },
        Case {
            name: "fbcb2/env".to_string(),
            mode: Mode::Linked(LinkedSetup {
                stem: "fbcb2_env",
                profile: Profile::Legacy,
            }),
            inputs: vec![format!(
                "let dir = env(\"TSG_TEST_DIR\")\nlet missing = env(\"{k65}\")\nprint(len(dir) > 0)\nprint(missing)\n"
            )],
            baseline: None,
        },
    ]
}

/// FBCb2-AT-04: Dict の key の copy・検索、`env` の key、Str の index 式の結果のケースで、値・出力・fuel・budget の各カウンタ・
/// heap の軸が tree と VM で一致する（`KNOWN_DIFFS` は 0 件のまま）。
#[test]
fn fbcb2_at_04_dict_key_fuel_matches_known_diffs() {
    assert!(KNOWN_DIFFS.is_empty());
    let cases = fuel_bulk_charge_b2_cases();
    for name in [
        "fbcb2/dict_key_copy",
        "fbcb2/dict_key_lookup",
        "fbcb2/dict_key_type_error",
        "fbcb2/str_index_result",
        "fbcb2/input",
        "fbcb2/args",
        "fbcb2/env",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    // input・args() のケースは error で揃っているのではなく、どちらの engine でも成功して期待の出力を出す。
    with_stack(|| {
        for (name, expected) in [
            ("fbcb2/input", "65\n128\nnull\n"),
            ("fbcb2/args", "2\nbeta\n"),
        ] {
            let case = fuel_bulk_charge_b2_cases()
                .into_iter()
                .find(|c| c.name == name)
                .expect(name);
            for run in [
                run_tree(case.mode, &case.inputs),
                run_vm(case.mode, &case.inputs),
            ] {
                let Run::Steps(steps) = run else {
                    panic!("{name}: 経路が無い")
                };
                assert!(steps[0].result.is_ok(), "{name}: {:?}", steps[0].result);
                assert_eq!(
                    String::from_utf8_lossy(&steps[0].output),
                    expected,
                    "{name}"
                );
            }
        }
    });
    assert_gate("fbcb2/", fuel_bulk_charge_b2_cases);
}

// -----------------------------------------------------------------------------
// 値どうしの比較・等価判定の中の Str・Dict の key・error 値の文字列と `sort` の fuel（fuel-bulk-charge-b3、FBCb3-AT-04）
// -----------------------------------------------------------------------------

fn fuel_bulk_charge_b3_cases() -> Vec<Case> {
    let s64 = "a".repeat(64);
    let s65 = "b".repeat(65);
    let case = |name: &str, mode: Mode, source: String| Case {
        name: format!("fbcb3/{name}"),
        mode,
        inputs: vec![source],
        baseline: None,
    };
    // 要素 64 個の Str の List（`sort` の比較の途中を含む）。
    let str_list = format!(
        "let p = \"{s65}\"\nlet ys = []\nfor i in range(0, 64)\n  push(ys, p + to_str((i * 37) % 64))\nend\n"
    );
    vec![
        // Str の `==` / `!=`（同じ長さ・違う長さ・共有 backing）。
        case(
            "str_eq",
            Mode::Single,
            format!(
                "let a = \"{s64}\"\nlet b = \"{s65}\"\nlet c = a\nlet d = \"{s64}\"\nprint(a == b)\nprint(a != b)\nprint(a == c)\nprint(a == d)\nprint(b != \"x\")\n"
            ),
        ),
        // Dict どうしの `==` / `!=`（key と値の Str）。
        case(
            "dict_eq",
            Mode::Single,
            format!(
                "let k = \"{s65}\"\nlet d1 = {{k: \"{s64}\", \"z\": [1, \"q\"]}}\nlet d2 = {{k: \"{s64}\", \"z\": [1, \"q\"]}}\nlet d3 = {{k: 1}}\nprint(d1 == d2)\nprint(d1 != d3)\n"
            ),
        ),
        // error 値どうしの `==` / `!=`。
        case(
            "error_eq",
            Mode::Single,
            "let e1 = 0\nlet e2 = 0\nlet e3 = 0\ntry\n  let z = undefined_one\ncatch e\n  e1 = e\nend\ntry\n  let z = undefined_one\ncatch e\n  e2 = e\nend\ntry\n  let z = to_int(\"x\")\ncatch e\n  e3 = e\nend\nprint(e1 == e2)\nprint(e1 != e3)\n"
                .to_string(),
        ),
        // List の `contains`（Str・Dict の要素。見つかる場合と見つからない場合）。
        case(
            "contains",
            Mode::Single,
            format!(
                "let l = [\"{s64}\", {{\"{s65}\": 1}}, \"x\", 3]\nprint(contains(l, \"x\"))\nprint(contains(l, \"{s65}\"))\nprint(contains(l, {{\"{s65}\": 1}}))\n"
            ),
        ),
        // `sort`（revision 0.21 以降）: Str・Dict・List の要素、要素 64 個。
        case(
            "sort_v021",
            Mode::Single,
            format!(
                "{str_list}let s = sort(ys)\nprint(s[0])\nprint(s[63])\nprint(sort([{{\"{s65}\": 2}}, {{\"{s65}\": 1}}]))\nprint(sort([[\"b\", 1], [\"a\", 2], [\"b\", 0]]))\n"
            ),
        ),
        // `sort`（revision 0.20 以下）: 描画キーの比較。
        case(
            "sort_v020",
            Mode::SingleV020,
            format!("{str_list}let s = sort(ys)\nprint(s[0])\nprint(s[63])\nprint(sort([3, \"a\", 1.5, null]))\n"),
        ),
    ]
}

/// FBCb3-AT-04: Str・Dict・error 値の `==` / `!=`、`contains`、`sort`（2 つの revision）のケースで、値・出力・fuel・
/// budget の各カウンタ・heap の軸が tree と VM で一致する（`KNOWN_DIFFS` は 0 件のまま）。
#[test]
fn fbcb3_at_04_comparison_fuel_matches_known_diffs() {
    assert!(KNOWN_DIFFS.is_empty());
    let cases = fuel_bulk_charge_b3_cases();
    for name in [
        "fbcb3/str_eq",
        "fbcb3/dict_eq",
        "fbcb3/error_eq",
        "fbcb3/contains",
        "fbcb3/sort_v021",
        "fbcb3/sort_v020",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    // どのケースも error で揃っているのではなく、どちらの engine でも成功する。
    with_stack(|| {
        for case in fuel_bulk_charge_b3_cases() {
            for run in [
                run_tree(case.mode, &case.inputs),
                run_vm(case.mode, &case.inputs),
            ] {
                let Run::Steps(steps) = run else {
                    panic!("{}: 経路が無い", case.name)
                };
                assert!(
                    steps[0].result.is_ok(),
                    "{}: {:?}",
                    case.name,
                    steps[0].result
                );
            }
        }
    });
    assert_gate("fbcb3/", fuel_bulk_charge_b3_cases);
}

/// DRK-AT-04: index 代入で作った Dict の既存の key の上書きと、重複した key を含む Dict リテラルで、
/// 値・出力・fuel・budget の各カウンタ・heap の軸が tree と VM で一致する（`KNOWN_DIFFS` は増やさない）。
#[test]
fn drk_at_04_dict_retrack_matches_known_diffs() {
    let cases = dict_retrack_cases();
    assert!(
        cases
            .iter()
            .any(|c| c.name == "dict_retrack/index_set_overwrite")
    );
    assert!(
        cases
            .iter()
            .any(|c| c.name == "dict_retrack/duplicate_key_literal")
    );
    assert_gate("dict_retrack/", dict_retrack_cases);
}

/// ENA-AT-02 のケース（fix-env-now-arity-precheck）。`env`・`now` の個数の誤りは、tree・VM とも引数を評価せずに
/// `argument` になる。対照の `env(print("A"))` は個数が正しく、引数を評価してから型の誤りになる。
fn env_now_arity_cases() -> Vec<Case> {
    let programs = [
        ("now_extra_arg", "now(print(\"A\"))"),
        ("env_extra_args", "env(print(\"A\"), 1, 2)"),
        ("env_no_arg", "env()"),
        ("env_valid_arity_control", "env(print(\"A\"))"),
    ];
    let mut cases = Vec::new();
    for (name, call) in programs {
        let source = format!("try\n  {call}\ncatch e\n  print(e[\"type\"])\nend\n");
        for (mode, tag) in [
            (Mode::Single, "single"),
            (Mode::Context(ContextSetup::Plain), "context"),
        ] {
            cases.push(Case {
                name: format!("ena/{name}/{tag}"),
                mode,
                inputs: vec![source.clone()],
                baseline: None,
            });
        }
    }
    cases
}

/// ENA-AT-02: `env`・`now` の個数の誤りで、値・error・出力・fuel・budget の各軸が tree（同期・poll）と VM で一致する
/// （`KNOWN_DIFFS` は増やさない）。
#[test]
fn ena_at_02_env_now_arity_precheck_matches_known_diffs() {
    assert!(KNOWN_DIFFS.is_empty());
    assert_eq!(env_now_arity_cases().len(), 8);
    assert_gate("ena/", env_now_arity_cases);
}

/// FIH-AT-01（vm-parity-for-iter-peak-heap）: `KNOWN_DIFFS` に KD-2・KD-3（`for` の反復の peak_heap の差）が無く、
/// matrix の `for_list_*`・`for_dict_*` は全ての置き場所と持ち方で一致する（`vpd_at_02_matrix_matches_known_diffs`）。
/// FIH-AT-02: matrix に足した `for` 以外の scope の構文（`while`・`try`・`catch`・入れ子の `if`・`break`・
/// `continue`）も、全ての置き場所と持ち方で一致する。
#[test]
fn fih_at_01_02_scope_heap_ops_in_matrix() {
    assert!(KNOWN_DIFFS.iter().all(|k| k.id != "KD-2" && k.id != "KD-3"));
    assert!(KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Heap));
    let cases = matrix_cases();
    for op in [
        "for_list_mutate",
        "for_list_plain",
        "for_dict_mutate",
        "for_dict_plain",
        "while_plain",
        "while_let",
        "try_let",
        "catch_error",
        "nested_if",
        "for_break",
        "for_continue",
    ] {
        for place in PLACES {
            for holding in HOLDINGS {
                let name = format!("matrix/{place}/{op}/{holding}");
                assert!(cases.iter().any(|c| c.name == name), "{name}");
            }
        }
    }
    assert_gate("matrix/", matrix_cases);
}

/// BSH-AT-01・BSH-AT-02（vm-parity-binding-slot-heap）: トップレベル・関数の呼び出し（名前付き・lambda・再帰・
/// callback・self-binding と同じ名前の引数）・再宣言の binding の cell の課金と、closure の捕捉・例外の
/// unwind・`return` で戻す経路で、基準との heap の差を含む全軸が tree と一致する（`KNOWN_DIFFS` は 0 件のまま）。
#[test]
fn bsh_at_01_02_binding_cells_match() {
    assert!(KNOWN_DIFFS.is_empty());
    let cases = binding_cases();
    for name in [
        "binding/top_let_after_alloc",
        "binding/named_call",
        "binding/lambda_call",
        "binding/recursion",
        "binding/callbacks",
        "binding/param_shadows_self",
        "binding/top_redeclare_then_alloc",
        "binding/fn_redeclare_then_alloc",
        "binding/capture_keep",
        "binding/capture_drop",
        "binding/throw_to_outer_catch",
        "binding/return_paths",
        "binding/duplicate_params",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    assert_gate("binding/", binding_cases);
}

/// BJH-AT-01・02（vm-parity-binding-journal-heap）: REPL・context の journal を張っている間の、トップレベル・
/// self-binding・引数・本体の直下の binding と、呼び出しの入口の捕捉した名前の rollback journal entry の課金が、
/// 基準との heap の差（live・peak）を含む全軸で tree と一致する（`KNOWN_DIFFS` は 0 件のまま）。
#[test]
fn bjh_at_01_02_binding_journal_entries_match() {
    assert!(KNOWN_DIFFS.is_empty());
    let cases = binding_journal_cases();
    for name in [
        "binding_journal/top_let_after_alloc/repl",
        "binding_journal/return_paths/context",
        "binding_journal/observed_rows/repl",
        "binding_journal/same_depth_calls/context",
        "binding_journal/error_then_next/repl",
        "binding_journal/capture_before_after/repl",
        "binding_journal/capture_across_inputs/context",
        "binding_journal/capture_nested/repl",
        "binding_journal/capture_same_key/context",
        "binding_journal/capture_self_recursion/repl",
        "binding_journal/capture_declared_only/context",
        "binding_journal/capture_assign_fstring/repl",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    assert_gate("binding_journal/", binding_journal_cases);
}

/// REPL の 1 session を heap の上限 `heap` で流す（BJH-AT-04）。`vm` が真なら VM、偽なら tree。組み立ては
/// `run_tree`・`run_vm` の `Mode::Repl` と同じで、違うのは budget の `max_live_heap_bytes` だけ。
fn run_repl_heap_limited(vm: bool, inputs: &[String], heap: u64) -> Vec<Step> {
    let limited = || {
        let mut config = config();
        config.max_live_heap_bytes = heap;
        config
    };
    let (capabilities, sink) = capture_capabilities();
    if vm {
        let mut compiler = Compiler::new();
        let mut machine = Vm::new_repl_with_budget(limited());
        machine.set_capabilities(capabilities);
        inputs
            .iter()
            .map(|source| {
                let program = parse(source).expect("parse");
                machine.begin_repl_submission(limited());
                let result = machine
                    .charge_link_graph(source.len() as u64, &program, &[])
                    .map(|_| ())
                    .and_then(|()| {
                        let checkpoint = compiler.clone();
                        let result = compiler
                            .compile_repl_line(&program)
                            .and_then(|chunk| machine.run_repl_chunk(chunk));
                        if result.is_err() {
                            compiler = checkpoint;
                        }
                        result
                    });
                Step {
                    result,
                    output: take_output(&sink),
                    usage: machine.budget_usage(),
                }
            })
            .collect()
    } else {
        let mut evaluator = Evaluator::with_budget(limited());
        evaluator.set_capabilities(capabilities);
        inputs
            .iter()
            .map(|source| {
                let program = parse(source).expect("parse");
                evaluator.rearm_budget_for_repl(
                    limited(),
                    Arc::new(tsumugi::SystemMonotonicClock::new()),
                    tsumugi::CancellationToken::new(),
                );
                let result = evaluator.run_repl_submission(&program, source.len() as u64);
                Step {
                    result,
                    output: take_output(&sink),
                    usage: evaluator.budget_usage(),
                }
            })
            .collect()
    }
}

/// BJH-AT-04（vm-parity-binding-journal-heap）: `Mode::Repl`・`Mode::Context(Plain)` で、heap の上限を (1) トップ
/// レベルの `let` の entry、(2) 呼び出しの入口の捕捉した名前の entry、(3) 引数の entry、(4) 本体の直下の `let` の
/// entry のちょうどで超える値にした入力で、error の種類・resource・line、その入力の後の `live_heap_bytes`・
/// committed、次の入力の結果が tree と一致する。
///
/// 入力の列は「準備（関数の値を作る）」「対象（その entry が peak を決める）」「次の入力（対象より軽い）」。code artifact（tree の
/// AST・VM の chunk）と function instance の大きさは engine ごとに違うので、上限の絶対値は揃えず、engine ごとに
/// 準備と対象の入力が完了する最小の上限 `L*` を tree・VM それぞれの観測から求め、`L* - d`（d = 1..=48）の上限で流した
/// 結果を d ごとに比べる。どの d も、対象の entry の課金だけが上限を超える（その前の cell の 32 は収まる）値で、
/// 失敗の時点の `peak_heap_bytes - 上限` が、どの課金で止まったか（entry の 48 の手前で止まれば `d - 48`）を
/// engine に依らず表す。live は上限の無い実行の同じ入力の後の live との差で比べる。
#[test]
fn bjh_at_04_journal_entry_heap_limit() {
    const WINDOW: u64 = 48;
    let targets: [(&str, [&str; 3]); 4] = [
        ("top_let", ["let s = 1\n", "let t = 1\nlet a = 1\n", "s\n"]),
        (
            "captured",
            [
                "let x = 1\nlet f = fn()\n  return x\nend\n",
                "let t = 1\nf()\n",
                "x\n",
            ],
        ),
        (
            "param",
            [
                "let f = fn(p)\n  return p\nend\n",
                "let t = 1\nf(1)\n",
                "f\n",
            ],
        ),
        (
            "body_let",
            [
                "let f = fn()\n  let q = 1\n  return q\nend\n",
                "let t = 1\nf()\n",
                "f\n",
            ],
        ),
    ];
    type Runner = Box<dyn Fn(bool, &[String], u64) -> Vec<Step> + Send>;
    let runners: Vec<(&str, Runner)> = vec![
        (
            "repl",
            Box::new(|vm, inputs: &[String], heap| run_repl_heap_limited(vm, inputs, heap)),
        ),
        (
            "context",
            Box::new(|vm, inputs: &[String], heap| {
                let mode = Mode::Context(ContextSetup::Heap { heap });
                match if vm {
                    run_vm(mode, inputs)
                } else {
                    run_tree(mode, inputs)
                } {
                    Run::Steps(steps) => steps,
                    Run::NoRoute(reason) => panic!("経路なし: {reason}"),
                }
            }),
        ),
    ];
    for (mode, run) in runners {
        for (target, inputs) in targets {
            let inputs: Vec<String> = inputs.iter().map(|s| s.to_string()).collect();
            // engine ごとの観測: d ごとの（error の種類・line、各入力の後の live の上限なしとの差、失敗の時点の
            // peak - 上限、committed、次の入力の出力）。
            let observe = |vm: bool| {
                // 準備と対象の入力が完了する最小の上限（次の入力は対象より軽い）。
                let all_ok = |heap| {
                    run(vm, &inputs, heap)
                        .iter()
                        .take(2)
                        .all(|s| s.result.is_ok())
                };
                let (mut lo, mut hi) = (0u64, 1_000_000u64);
                assert!(all_ok(hi), "{mode}/{target}: 上限なしで完了しない");
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    if all_ok(mid) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                let limit_ok = hi;
                let free = run(vm, &inputs, 1_000_000);
                (1..=WINDOW)
                    .map(|d| {
                        let heap = limit_ok - d;
                        let steps = run(vm, &inputs, heap);
                        steps
                            .iter()
                            .zip(&free)
                            .map(|(s, f)| {
                                let error = s.result.as_ref().err().map(|e| (e.kind(), e.line()));
                                (
                                    error,
                                    i128::from(s.usage.live_heap_bytes)
                                        - i128::from(f.usage.live_heap_bytes),
                                    s.result.is_err().then(|| {
                                        i128::from(s.usage.peak_heap_bytes) - i128::from(heap)
                                    }),
                                    s.usage.committed,
                                    String::from_utf8_lossy(&s.output).to_string(),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            };
            let (tree, vm) = (observe(false), observe(true));
            // d = 1 は対象の入力（2 つ目）だけが heap の上限で失敗し、準備と次の入力は完了する。
            let first = &tree[0];
            assert_eq!(
                first[1].0.map(|(kind, _)| kind),
                Some(Some(tsumugi::error::ErrorKind::HeapLimit)),
                "{mode}/{target}: d = 1 で対象の入力が heap の上限で失敗しない: {first:?}"
            );
            assert!(
                first[0].0.is_none() && first[2].0.is_none(),
                "{mode}/{target}: {first:?}"
            );
            // 対象の entry の 48 の手前で止まっている（cell の 32 などは収まっている）。
            assert_eq!(first[1].2, Some(-47), "{mode}/{target}: {first:?}");
            for (d, (t, v)) in tree.iter().zip(&vm).enumerate() {
                // 準備の入力はどの d でも完了し、対象の入力は entry の 48 の手前（peak - 上限 = d - 48）で止まる。
                assert!(t[0].0.is_none(), "{mode}/{target}: d = {}: {t:?}", d + 1);
                assert_eq!(
                    t[1].2,
                    Some(d as i128 + 1 - 48),
                    "{mode}/{target}: d = {}",
                    d + 1
                );
                assert_eq!(t, v, "{mode}/{target}: d = {}", d + 1);
            }
        }
    }
}

/// BSH-AT-03（vm-parity-binding-slot-heap）: REPL と `ExecutionContext` で、トップレベルの `let`・`fn` の定義、
/// 前の入力の binding の再宣言、同じ入力の中での 2 回以上の再宣言（前の入力にその binding がある場合と無い場合）、
/// 前の入力の関数の呼び出し、error で終わる入力（新しい binding と再宣言を含む。前の入力のトップレベルの binding を
/// closure で捕捉して cell へ昇格させてから error で終わる入力を含む）、次の入力での読み出しを流し、
/// 入力ごとの値・出力・error・fuel・budget の各カウンタと、`live_heap_bytes` の基準との差が tree と一致する。
///
/// 基準は、再宣言を同じ長さの別の名前の宣言に替えた列（AST と chunk の大きさを打ち消す）。
///
/// BJH-AT-05（vm-parity-binding-journal-heap）: rollback journal entry の課金を tree に揃えたので、入力ごとの
/// `peak_heap_bytes` の基準との差も tree と一致することを確かめる（live と同じく、code artifact の大きさが残る
/// index 8 は除く）。
#[test]
fn bsh_at_03_repl_and_context_binding_lifetime() {
    let inputs = [
        "let a = 1\nfn g(p)\n  let q = p\n  return q\nend\n",
        "let a = 2\n",
        "let c = 1\nlet c = 2\nlet c = 3\n",
        "let a = 4\nlet a = 5\n",
        "print(g(a))\n",
        "let k = 1\nlet a = 6\nlet z = 1 / 0\n",
        "print(a)\nprint(c)\n",
        "let a = 7\nprint(g(a))\n",
        "let w = fn()\n  return a\nend\nlet z = 1 / 0\n",
        "let y = a\nprint(y)\n",
    ];
    let baseline = [
        "let a = 1\nfn g(p)\n  let q = p\n  return q\nend\n",
        "let b = 2\n",
        "let c = 1\nlet d = 2\nlet e = 3\n",
        "let f = 4\nlet h = 5\n",
        "print(g(a))\n",
        "let k = 1\nlet m = 6\nlet z = 1 / 0\n",
        "print(a)\nprint(c)\n",
        "let n = 7\nprint(g(a))\n",
        "let w = fn()\n  return 1\nend\nlet z = 1 / 0\n",
        "let y = a\nprint(y)\n",
    ];
    let inputs: Vec<String> = inputs.iter().map(|s| s.to_string()).collect();
    let baseline: Vec<String> = baseline.iter().map(|s| s.to_string()).collect();
    for mode in [Mode::Repl, Mode::Context(ContextSetup::Plain)] {
        let (inputs, baseline) = (inputs.clone(), baseline.clone());
        let (problems, live, peak) = with_stack(move || {
            let (tree, vm) = (run_tree(mode, &inputs), run_vm(mode, &inputs));
            let (bt, bv) = (run_tree(mode, &baseline), run_vm(mode, &baseline));
            let problems: Vec<String> = compare("binding/lifetime", &tree, &vm, None)
                .into_iter()
                .filter(|d| d.axis != Axis::Heap && d.axis != Axis::Peaks)
                .map(|d| format!("{d:?}"))
                .collect();
            let live = |run: &Run| match run {
                Run::Steps(steps) => steps.iter().map(|s| s.usage.live_heap_bytes).collect(),
                Run::NoRoute(_) => Vec::new(),
            };
            let peak = |run: &Run| match run {
                Run::Steps(steps) => steps.iter().map(|s| s.usage.peak_heap_bytes).collect(),
                Run::NoRoute(_) => Vec::new(),
            };
            let delta = |c: Vec<u64>, b: Vec<u64>| {
                c.iter()
                    .zip(&b)
                    .map(|(c, b)| i128::from(*c) - i128::from(*b))
                    .collect::<Vec<_>>()
            };
            (
                problems,
                (delta(live(&tree), live(&bt)), delta(live(&vm), live(&bv))),
                (delta(peak(&tree), peak(&bt)), delta(peak(&vm), peak(&bv))),
            )
        });
        assert!(problems.is_empty(), "{mode:?}: {problems:#?}");
        let (tree_live, vm_live) = live;
        let (tree_peak, vm_peak) = peak;
        assert_eq!(tree_live.len(), 10, "{mode:?}");
        // 9 番目（index 8）の error の入力は、終わった時点でその入力の code artifact（tree の AST・VM の chunk）が
        // まだ live に残り、`return a` と `return 1` の大きさの差が engine ごとに違う（§15.5 の engine 固有の値。
        // 次の入力の開始で戻る）ので比べない。捕捉で昇格した前の入力の binding の 32 が rollback で持ち越される
        // ことは、次の入力（index 9）の live で確かめる。
        let skip_artifact = |live: &[i128]| {
            live.iter()
                .enumerate()
                .filter(|(i, _)| *i != 8)
                .map(|(_, d)| *d)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            skip_artifact(&tree_live),
            skip_artifact(&vm_live),
            "{mode:?}: 入力ごとの live の基準との差"
        );
        assert_eq!(tree_peak.len(), 10, "{mode:?}");
        assert_eq!(
            skip_artifact(&tree_peak),
            skip_artifact(&vm_peak),
            "{mode:?}: 入力ごとの peak の基準との差（BJH-AT-05）"
        );
        assert_eq!(tree_live[9], tree_live[7], "{mode:?}");
        // 再宣言で置き換えた前の入力の binding は commit で戻る（基準は binding が 1 つ多い）。
        assert_eq!(tree_live[1], -32, "{mode:?}");
    }
}

/// BSH-AT-03（vm-parity-binding-slot-heap）: REPL で、前の入力のトップレベルの binding を closure で捕捉して cell へ
/// 昇格させた入力が heap の上限で失敗して rollback したとき、上限の近くでも、その binding の 32 が次の入力へ
/// 正しく持ち越される（PR #613 の Gemini 対応 G1・G2）。
///
/// 入力の列は「`let x = 1`」「x を捕捉する lambda の後に `let` を 60 個（上限で失敗する）」「`let y = x`」。基準は
/// lambda が x を捕捉しない同じ長さの列。engine ごとに上限を 1 ずつ動かし、入力 1・3 が完了して入力 2 が
/// `HeapLimit` で失敗するどの上限でも、入力 3 の後の `live_heap_bytes` が基準と等しいことを確かめる（tree は cell を
/// drop した後に binding を戻すので常に等しい）。上限は engine ごとに、入力 1 だけの列が完了する最小の上限から、
/// 列全体が完了する最小の上限までを動かす（code artifact の大きさが engine で違うため、絶対値は揃えない）。
#[test]
fn bsh_at_03_repl_capture_rollback_near_heap_limit() {
    type ReplRun = fn(&[String], u64) -> Vec<(Result<(), TsumugiError>, u64)>;
    fn limited(heap: u64) -> BudgetConfig {
        let mut config = config();
        config.max_live_heap_bytes = heap;
        config
    }
    fn tree_repl(inputs: &[String], heap: u64) -> Vec<(Result<(), TsumugiError>, u64)> {
        let mut evaluator = Evaluator::with_budget(limited(heap));
        inputs
            .iter()
            .map(|source| {
                let program = parse(source).expect("parse");
                evaluator.rearm_budget_for_repl(
                    limited(heap),
                    Arc::new(tsumugi::SystemMonotonicClock::new()),
                    tsumugi::CancellationToken::new(),
                );
                let result = evaluator.run_repl_submission(&program, source.len() as u64);
                (result, evaluator.budget_usage().live_heap_bytes)
            })
            .collect()
    }
    fn vm_repl(inputs: &[String], heap: u64) -> Vec<(Result<(), TsumugiError>, u64)> {
        let mut compiler = Compiler::new();
        let mut vm = Vm::new_repl_with_budget(limited(heap));
        inputs
            .iter()
            .map(|source| {
                let program = parse(source).expect("parse");
                vm.begin_repl_submission(limited(heap));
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
                (result, vm.budget_usage().live_heap_bytes)
            })
            .collect()
    }
    fn min_ok(run: ReplRun, inputs: &[String]) -> u64 {
        let all_ok = |heap| run(inputs, heap).iter().all(|(r, _)| r.is_ok());
        let (mut lo, mut hi) = (0u64, 1_000_000u64);
        assert!(all_ok(hi));
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if all_ok(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }
    let lets: String = (0..60).map(|i| format!("let v{i} = {i}\n")).collect();
    let capture = vec![
        "let x = 1\n".to_string(),
        format!("let f = fn()\n  return x\nend\n{lets}"),
        "let y = x\n".to_string(),
    ];
    let baseline = vec![
        "let x = 1\n".to_string(),
        format!("let f = fn()\n  return 1\nend\n{lets}"),
        "let y = x\n".to_string(),
    ];
    for (engine, run) in [("tree", tree_repl as ReplRun), ("vm", vm_repl as ReplRun)] {
        let (capture, baseline) = (capture.clone(), baseline.clone());
        let (checked, mismatches) = with_stack(move || {
            let lo = min_ok(run, &capture[..1]).max(min_ok(run, &baseline[..1]));
            let hi = min_ok(run, &capture).min(min_ok(run, &baseline));
            let shape = |steps: &[(Result<(), TsumugiError>, u64)]| {
                steps[0].0.is_ok()
                    && steps[1].0.as_ref().err().and_then(|e| e.kind())
                        == Some(tsumugi::error::ErrorKind::HeapLimit)
                    && steps[2].0.is_ok()
            };
            let (mut checked, mut mismatches) = (0usize, Vec::new());
            for heap in lo..hi {
                let (c, b) = (run(&capture, heap), run(&baseline, heap));
                if !(shape(&c) && shape(&b)) {
                    continue;
                }
                checked += 1;
                if c[2].1 != b[2].1 {
                    mismatches.push((heap, c[2].1, b[2].1));
                }
            }
            (checked, mismatches)
        });
        assert!(checked >= 64, "{engine}: 確かめた上限の数 {checked}");
        assert!(
            mismatches.is_empty(),
            "{engine}: 入力 3 の後の live が基準と違う (上限, 捕捉, 基準): {mismatches:?}"
        );
    }
}

/// BSH-AT-06（vm-parity-binding-slot-heap）で入力を途中で止める方法。止める入力の stdout への書き込み
/// （`print`）の中で host が止める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MidStop {
    /// host が request の cancellation token を cancel する。
    Cancel,
    /// host が request の `FakeClock` を deadline の後まで進める。
    Deadline,
}

/// 書き込みの中で cancel する、または `FakeClock` を進める stdout（BSH-AT-06）。書いた byte 列は残す。
struct StoppingOutput {
    sink: Arc<Mutex<Vec<u8>>>,
    token: tsumugi::CancellationToken,
    clock: Arc<tsumugi::FakeClock>,
    stop: MidStop,
}

impl Output for StoppingOutput {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(1).expect("non-zero")
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
        self.sink.lock().expect("lock").extend_from_slice(bytes);
        match self.stop {
            MidStop::Cancel => {
                self.token.cancel();
            }
            MidStop::Deadline => self.clock.advance(u64::MAX / 2),
        }
        Ok(())
    }
    fn flush(&self) -> Result<(), AdapterError> {
        Ok(())
    }
}

/// `backend` の埋め込み API で 1 つの `EmbeddingContext` を使い回して `inputs` を流し、`stop_at` 番目の入力だけ
/// stdout の書き込みの中で `stop` で止める（BSH-AT-06。組み立ては `run_context` の `Plain` と同じ）。
fn run_context_mid_stop(
    backend: tsumugi::Backend,
    inputs: &[String],
    stop_at: usize,
    stop: MidStop,
) -> Run {
    use tsumugi::{
        CompileOptions, EmbeddingContext, EmbeddingEngine, EmbeddingRequest, EngineConfig,
        ExecutionId, FakeClock, LanguageRevision, LinkRequest, MonotonicClock, Source, SourceId,
    };
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(std::sync::Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine");
    let mut context = EmbeddingContext::new(&engine);
    let sink = Arc::new(Mutex::new(Vec::new()));
    let steps = inputs
        .iter()
        .enumerate()
        .map(|(i, source)| {
            let script = engine
                .compile(
                    Source::new(SourceId::new("main").expect("id"), source),
                    &CompileOptions {
                        retain_source: true,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile");
            let fake = Arc::new(FakeClock::new());
            let clock: Arc<dyn MonotonicClock> = Arc::clone(&fake) as Arc<dyn MonotonicClock>;
            let token = tsumugi::CancellationToken::new();
            let stdout: Arc<dyn Output> = if i == stop_at {
                Arc::new(StoppingOutput {
                    sink: Arc::clone(&sink),
                    token: token.clone(),
                    clock: Arc::clone(&fake),
                    stop,
                })
            } else {
                Arc::new(CaptureOutput(Arc::clone(&sink)))
            };
            let capabilities = CapabilitySet::builder()
                .stdout(stdout)
                .expect("stdout grant")
                .build();
            let link_request = LinkRequest::new(
                ExecutionId::new(policy(1)),
                CapabilitySet::empty(),
                tree_budget(clock.as_ref()),
            );
            let linked = engine.link(&script, link_request).expect("link");
            let request = EmbeddingRequest::new(tree_budget(clock.as_ref()), Arc::clone(&clock))
                .expect("request")
                .with_capabilities(capabilities)
                .cancellation(token)
                .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
            let (result, usage) = context_outcome(engine.run(&linked, &mut context, request));
            Step {
                result,
                output: take_output(&sink),
                usage,
            }
        })
        .collect();
    Run::Steps(steps)
}

/// BSH-AT-06（vm-parity-binding-slot-heap。issue #618 の疑い 1）: `ExecutionContext` で、前の入力のトップレベルの
/// binding を closure が捕捉して cell へ昇格させた後に、入力の途中（`print` の中で host が止める）で cancel・
/// deadline で終わる入力を流し、続く入力でその binding を読み出す。停止で終わった入力の後のどの入力の後でも、
/// `live_heap_bytes` の基準との差・budget の各カウンタ（journal entry を含まない committed）・出力・error・停止の
/// 種類（`ExecutionOutcome` の `Cancelled`・`DeadlineExceeded`）が tree と一致する。
///
/// 止める入力は、昇格した開始時点の binding（`a`）、置き換えた開始時点の binding（`b` の再宣言）、その入力で
/// 作った binding（`k`）の 3 つを含む。基準は、捕捉と再宣言を同じ長さの捕捉しない・別の名前の宣言に替えた列。
/// REPL（`Mode::Repl`）の VM の入口（`Vm::begin_repl_submission`）は cancellation token と clock を外から
/// 渡す口を持たないので、REPL の側は crate 内の test（`src/vm.rs` の
/// `bsh_at_06_repl_rollback_after_mid_stop`）で、同じ REPL の rollback の経路を tree と比べる。
#[test]
fn bsh_at_06_context_rollback_after_mid_stop() {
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
    let inputs: Vec<String> = inputs.iter().map(|s| s.to_string()).collect();
    let baseline: Vec<String> = baseline.iter().map(|s| s.to_string()).collect();
    for stop in [MidStop::Cancel, MidStop::Deadline] {
        let (inputs, baseline) = (inputs.clone(), baseline.clone());
        let (problems, tree, vm, kinds) = with_stack(move || {
            use tsumugi::Backend::{TreeWalk, VmExperimental};
            let tree = run_context_mid_stop(TreeWalk, &inputs, 1, stop);
            let vm = run_context_mid_stop(VmExperimental, &inputs, 1, stop);
            let bt = run_context_mid_stop(TreeWalk, &baseline, 1, stop);
            let bv = run_context_mid_stop(VmExperimental, &baseline, 1, stop);
            let problems: Vec<String> = compare("binding/mid_stop", &tree, &vm, None)
                .into_iter()
                .filter(|d| d.axis != Axis::Heap && d.axis != Axis::Peaks)
                .map(|d| format!("{d:?}"))
                .collect();
            let steps = |run: &Run| match run {
                Run::Steps(steps) => steps.clone(),
                Run::NoRoute(_) => Vec::new(),
            };
            let delta = |c: &Run, b: &Run| {
                steps(c)
                    .iter()
                    .zip(&steps(b))
                    .map(|(c, b)| {
                        i128::from(c.usage.live_heap_bytes) - i128::from(b.usage.live_heap_bytes)
                    })
                    .collect::<Vec<_>>()
            };
            let kinds: Vec<_> = steps(&tree)
                .iter()
                .map(|s| s.result.as_ref().err().and_then(|e| e.kind()))
                .collect();
            (problems, delta(&tree, &bt), delta(&vm, &bv), kinds)
        });
        assert!(problems.is_empty(), "{stop:?}: {problems:#?}");
        let expected_kind = match stop {
            MidStop::Cancel => tsumugi::error::ErrorKind::Cancelled,
            MidStop::Deadline => tsumugi::error::ErrorKind::DeadlineExceeded,
        };
        assert_eq!(
            kinds,
            vec![None, Some(expected_kind), None, None, None],
            "{stop:?}"
        );
        // 止めた入力（index 1）は、終わった時点でその入力の code artifact（`return a` と `return 1` の大きさの差が
        // engine ごとに違う）が live に残るので比べず、その後のどの入力の後でも比べる。
        assert_eq!(tree.len(), 5, "{stop:?}");
        assert_eq!(
            tree[2..],
            vm[2..],
            "{stop:?}: 停止の後の入力ごとの live の基準との差"
        );
        assert_eq!(tree[0], vm[0], "{stop:?}");
    }
}

/// FIH-AT-03・04（vm-parity-for-iter-peak-heap）: `return`・捕まらない例外で block の中から関数を抜ける経路、
/// ループ変数と block の中の `let` を closure が捕捉して持ち出す経路（捕捉の後と、捨てた後）で、基準との
/// heap の差を含む全軸が tree と一致する。REPL の journal entry の鍵と error の入力の rollback の case は
/// `vpd_at_03_repl_continuation_matches_known_diffs` が流す。
#[test]
fn fih_at_03_04_scope_unwind_and_capture() {
    let cases = scope_cases();
    for name in [
        "scope/unwind",
        "scope/unwind_in_fn",
        "scope/callback_unwind",
        "scope/redeclare_three",
        "scope/redeclare_then_alloc",
        "scope/redeclare_in_while",
        "scope/redeclare_loop_var",
        "scope/redeclare_catch_var",
        "scope/redeclare_after_capture",
        "scope/redeclare_in_fn",
        "scope/redeclare_after_inner_block",
        "scope/redeclare_per_iteration",
        "scope/capture_keep",
        "scope/capture_drop",
        "scope/capture_repl",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name}");
    }
    let repl = repl_cases();
    for name in [
        "repl/journal_key_for_iterations",
        "repl/journal_key_same_depth",
        "repl/journal_key_depths",
        "repl/journal_key_in_function",
        "repl/error_in_for_rolls_back_scope",
        "repl/redeclare_in_block",
    ] {
        assert!(
            repl.iter().any(|c| c.name == name && c.baseline.is_some()),
            "{name}"
        );
    }
    assert_gate("scope/", scope_cases);
}

/// VPD-AT-04: 外す一覧はすべて実在する fixture を指し、外した理由（要る capability）を持つ。
/// 外す一覧に無い fixture は、ファイルの一覧から自動で比べる対象に入る。
#[test]
fn vpd_at_04_fixture_selection() {
    let stems = fixture_stems();
    for (name, _, reason) in FIXTURES_WITH_CAPABILITY {
        assert!(
            stems.iter().any(|s| s == name),
            "外す一覧の {name} が tests/fixtures に無い"
        );
        assert!(!reason.is_empty(), "{name} に外す理由が無い");
    }
    let cases = fixture_cases();
    assert_eq!(cases.len() + FIXTURES_WITH_CAPABILITY.len(), stems.len());
    // print だけの capability で実際に出力が取れている（期待ファイルと一致する）。
    let hello = cases
        .iter()
        .find(|c| c.name == "fixture/hello")
        .expect("hello");
    let expected = std::fs::read(fixture_dir().join("hello.expected")).expect("hello.expected");
    for run in [
        run_tree(hello.mode, &hello.inputs),
        run_vm(hello.mode, &hello.inputs),
    ] {
        let Run::Steps(steps) = run else {
            panic!("hello に経路が無い")
        };
        assert_eq!(steps[0].result, Ok(()));
        assert_eq!(steps[0].output, expected);
    }
}

/// VPD-AT-04・05: print だけで動く fixture のすべてを全軸で比べ、差が既知の差分一覧と完全一致する。
#[test]
fn vpd_at_04_fixtures_match_known_diffs() {
    assert_gate("fixture/", fixture_cases);
}

/// VPD-AT-05: gate は一覧に無い差と、差の出なくなった項目の両方で落ちる。
#[test]
fn vpd_at_05_gate_requires_exact_match() {
    let diff = |case: &str, axis| Diff {
        case: case.to_string(),
        axis,
        tree: "1".into(),
        vm: "2".into(),
    };
    let item = |id, axis, pattern| KnownDiff {
        id,
        axis,
        pattern,
        description: "test",
    };
    let diffs = vec![
        diff("matrix/top/push/unique", Axis::Heap),
        diff("matrix/top/pop/unique", Axis::Heap),
        diff("matrix/fn_local/push/shared", Axis::Fuel),
    ];
    let known = [
        item("KD-T1", Axis::Heap, "matrix/top/*"),
        item("KD-T2", Axis::Fuel, "matrix/fn_local/push/shared"),
    ];
    // 完全一致なら通る。
    assert!(gate(&diffs, &known, "matrix/").is_empty());
    // 一覧から 1 項目を消すと落ちる。
    let problems = gate(&diffs, &known[..1], "matrix/");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("一覧に無い差"));
    // 軸が違えば当たらない。
    let problems = gate(
        &diffs,
        &[
            known[0],
            item("KD-T2", Axis::Heap, "matrix/fn_local/push/shared"),
        ],
        "matrix/",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    // 差の出ない項目を 1 つ足すと落ちる。
    let mut extra = known.to_vec();
    extra.push(item("KD-T3", Axis::Output, "matrix/upvalue1/*"));
    let problems = gate(&diffs, &extra, "matrix/");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("KD-T3"));
    // `*` は途中にも置ける。
    assert!(
        gate(
            &diffs[..2],
            &[item("KD-T5", Axis::Heap, "matrix/*/p*/unique")],
            "matrix/"
        )
        .is_empty()
    );
    // 範囲外の項目は、その範囲の gate では数えない。
    let mut other = known.to_vec();
    other.push(item("KD-T4", Axis::Output, "repl/*"));
    assert!(gate(&diffs, &other, "matrix/").is_empty());
    // 実際の一覧の ID は重複しない。
    let mut ids: Vec<&str> = KNOWN_DIFFS.iter().map(|k| k.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(
        ids.len(),
        KNOWN_DIFFS.len(),
        "既知の差分一覧の ID が重複している"
    );
}

// -----------------------------------------------------------------------------
// vm-engine-run-route（VRR-AT-02..04）
// -----------------------------------------------------------------------------

/// VRR-AT-03・04: context のケースを入力ごとに全軸で比べ、差が既知の差分一覧と完全一致する。
#[test]
fn vrr_at_03_04_context_cases_match_known_diffs() {
    assert_gate("context/", context_cases);
}

/// VRR-AT-03・04: context のケースが期待どおりの terminal を観測している（両 engine で一致するだけでなく、
/// 各ケースが狙いの outcome を出している）。
#[test]
fn vrr_at_03_04_context_cases_observe_intended_outcomes() {
    let observed = with_stack(|| {
        context_cases()
            .into_iter()
            .map(|case| (case.name.clone(), run_vm(case.mode, &case.inputs)))
            .collect::<Vec<_>>()
    });
    let steps = |name: &str| -> Vec<Step> {
        match &observed.iter().find(|(n, _)| n == name).expect(name).1 {
            Run::Steps(steps) => steps.clone(),
            Run::NoRoute(reason) => panic!("{name}: 経路なし {reason}"),
        }
    };
    let out = |step: &Step| String::from_utf8_lossy(&step.output).into_owned();
    let message = |step: &Step| match &step.result {
        Err(TsumugiError::Runtime { message, kind, .. }) => format!("{kind:?}: {message}"),
        other => format!("{other:?}"),
    };

    let s = steps("context/runtime_error_rollback");
    assert!(
        message(&s[1]).starts_with("DivisionByZero: RuntimeError")
            || message(&s[1]).contains("RuntimeError"),
        "{}",
        message(&s[1])
    );
    assert_eq!(out(&s[2]), "1\n[1]\n");
    assert!(
        message(&s[3]).contains("RuntimeError"),
        "{}",
        message(&s[3])
    );

    // CHC-AT-05: 上限 4 は grant の有無によらず 5 回目（`exit(256)`）で止まり、100 なら最後の `exit(3)` まで進む
    // （5 × 3 + 1 = 16 回）。grant なしの最後の `exit(3)` は capability error になる。
    for name in ["host_calls_granted_limit", "host_calls_ungranted_limit"] {
        let s = steps(&format!("context/{name}"));
        assert!(
            message(&s[0]).contains("host call の呼び出し回数が上限を超えました"),
            "{name}: {}",
            message(&s[0])
        );
        assert_eq!(s[0].usage.committed.host_calls, 4, "{name}");
    }
    let s = steps("context/host_calls_granted_within");
    assert_eq!(s[0].result, Err(exit_error(Some(3))));
    assert_eq!(s[0].usage.committed.host_calls, 16);
    let s = steps("context/host_calls_ungranted_within");
    assert!(
        s[0].result.is_err() && s[0].result != Err(exit_error(Some(3))),
        "{}",
        message(&s[0])
    );
    assert_eq!(s[0].usage.committed.host_calls, 16);

    let s = steps("context/exit_commit");
    assert_eq!(s[1].result, Err(exit_error(Some(3))));
    assert_eq!(out(&s[1]), "before\n");
    assert_eq!(out(&s[2]), "7\n[0, 1]\nk\n");

    let s = steps("context/exit_boundary_after_let");
    assert_eq!(s[0].result, Err(exit_error(Some(3))));
    assert_eq!(out(&s[1]), "1\n");
    assert!(
        message(&s[2]).contains("RuntimeError"),
        "{}",
        message(&s[2])
    );
    assert_eq!(out(&s[3]), "2\n");

    let s = steps("context/exit_in_function");
    assert_eq!(s[0].result, Err(exit_error(Some(4))));
    assert_eq!(out(&s[1]), "2\n");
    for i in [2, 3, 4] {
        assert!(
            message(&s[i]).contains("RuntimeError"),
            "{i}: {}",
            message(&s[i])
        );
    }
    assert_eq!(out(&s[5]), "12\n");

    let s = steps("context/exit_in_block");
    assert_eq!(s[0].result, Err(exit_error(Some(5))));
    assert_eq!(out(&s[1]), "10\n");
    assert!(
        message(&s[2]).contains("RuntimeError"),
        "{}",
        message(&s[2])
    );
    assert!(
        message(&s[3]).contains("RuntimeError"),
        "{}",
        message(&s[3])
    );
    assert_eq!(out(&s[4]), "11\n");

    let s = steps("context/budget_exceeded_rollback");
    assert!(
        message(&s[1]).contains("BudgetExceeded"),
        "{}",
        message(&s[1])
    );
    assert_eq!(out(&s[2]), "0\n");

    for name in ["context/pre_cancel", "context/deadline_exceeded"] {
        let s = steps(name);
        let tag = if name.ends_with("pre_cancel") {
            "Cancelled"
        } else {
            "DeadlineExceeded"
        };
        assert!(message(&s[1]).contains(tag), "{name}: {}", message(&s[1]));
        assert_eq!(out(&s[1]), "", "{name}");
        assert_eq!(out(&s[2]), "[1, 2, 3]\n", "{name}");
    }
    let s = steps("context/pre_cancel");
    assert_eq!(s[1].usage.committed.fuel, 0);

    let s = steps("context/capability_not_carried");
    assert_eq!(out(&s[0]), "one\n");
    assert!(
        message(&s[1]).contains("RuntimeError"),
        "{}",
        message(&s[1])
    );
    assert_eq!(out(&s[1]), "");
    assert_eq!(out(&s[2]), "1\n");

    let s = steps("context/arguments");
    assert_eq!(out(&s[0]), "[\"alpha\", \"beta\"]\n");
    assert_eq!(out(&s[1]), "[]\n");

    let s = steps("context/import_twice");
    assert_eq!(s[0].result, Ok(()));
    assert_eq!(s[1].result, Ok(()));
    assert_eq!(out(&s[0]), "3\n");
    assert_eq!(out(&s[1]), "hello, x\n1\n");
    // 2 回目は展開済みの module を課金しない（root source だけ）。
    assert!(s[0].usage.committed.import_count >= 1, "{:?}", s[0].usage);
    assert_eq!(s[1].usage.committed.import_count, 0, "{:?}", s[1].usage);
}

// -----------------------------------------------------------------------------
// vm-parity-diff-b（VPD-AT-07..12）
// -----------------------------------------------------------------------------

/// VPD-AT-07・VPD-AT-11: capability の要る fixture のすべてを CLI と同じ入口で両 engine に流し、
/// vm-parity-diff-a と同じ軸で比べ、差が既知の差分一覧と完全一致する。
#[test]
fn vpd_at_07_linked_fixtures_match_known_diffs() {
    let cases = linked_cases();
    assert_eq!(cases.len(), FIXTURES_WITH_CAPABILITY.len());
    // import される側（spec の Q3=A）も単体の root として入る。
    for helper in [
        "import_lib",
        "import_circular_a",
        "runtime_global_import_lib",
    ] {
        assert!(cases.iter().any(|c| c.name == format!("linked/{helper}")));
    }
    assert_gate("linked/", linked_cases);
}

/// VPD-AT-08: 両 engine に同じ内容の capability（env・clock・fs・import resolver・stdout）が渡り、
/// fs を書くケースは engine ごとに同じ path の空のディレクトリで流れる。
#[test]
fn vpd_at_08_linked_capabilities_are_identical() {
    let setup = LinkedSetup {
        stem: "vpd_at_08_probe",
        profile: Profile::Legacy,
    };
    let source = [
        "let dir = env(\"TSG_TEST_DIR\")",
        "print(env(\"PATH\"))",
        "print(now())",
        "let path = path_join(dir, \"probe.txt\")",
        "print(path_exists(path))",
        "write_file(path, \"x\")",
        "print(path_exists(path))",
        "print(read_file(path))",
    ]
    .join("\n");
    let (tree, vm) = with_stack(move || {
        let inputs = vec![source];
        (
            run_tree(Mode::Linked(setup), &inputs),
            run_vm(Mode::Linked(setup), &inputs),
        )
    });
    let dir = linked_dir(setup.stem);
    let expected_prefix = "/usr/bin:/bin\n";
    for (engine, run) in [("tree", &tree), ("vm", &vm)] {
        let Run::Steps(steps) = run else {
            panic!("{engine}: 経路が無い")
        };
        assert_eq!(steps[0].result, Ok(()), "{engine}");
        let out = String::from_utf8_lossy(&steps[0].output).to_string();
        assert!(out.starts_with(expected_prefix), "{engine}: {out}");
        // 後に流した engine（VM）からも、前の engine（tree）の書いたファイルは見えない。
        assert!(out.ends_with("\nfalse\ntrue\nx\n"), "{engine}: {out}");
    }
    assert!(
        compare("probe", &tree, &vm, None).is_empty(),
        "{:#?}",
        compare("probe", &tree, &vm, None)
    );
    // 両 engine は同じ path のディレクトリを使う（出力に path が出ても一致する）。
    assert_eq!(dir, linked_dir(setup.stem));
    // 実行の後にディレクトリは残らない。
    assert!(!dir.exists(), "{dir:?} が残っている");

    // import resolver も同じ内容で両 engine に渡る（fixtures ディレクトリの default mount）。
    let import = LinkedSetup {
        stem: "vpd_at_08_import",
        profile: Profile::Import,
    };
    let (tree, vm) = with_stack(move || {
        let inputs = vec!["import \"import_lib.tsg\"\nprint(\"ok\")\n".to_string()];
        (
            run_tree(Mode::Linked(import), &inputs),
            run_vm(Mode::Linked(import), &inputs),
        )
    });
    for run in [&tree, &vm] {
        let Run::Steps(steps) = run else {
            panic!("経路が無い")
        };
        assert_eq!(steps[0].result, Ok(()));
        assert!(String::from_utf8_lossy(&steps[0].output).ends_with("ok\n"));
    }
}

/// VPD-AT-09・VPD-AT-11: すべての fixture を `tsumugi` と `tsumugi --vm` で流し、stdout・stderr・終了コードを
/// byte で比べ、差が既知の差分一覧と完全一致する。
#[test]
fn vpd_at_09_cli_matches_known_diffs() {
    let diffs = cli_diffs(cli_cases());
    let problems = gate(&diffs, KNOWN_DIFFS, "cli/");
    assert!(
        problems.is_empty(),
        "cli/: 既知の差分一覧と実際の差が一致しない（{} 件）\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// VPD-AT-09: わざと差を作った組（tree と VM に違う fixture を渡す）で、3 つの軸それぞれの差を
/// 「ケース・軸・tree の値・VM の値」で報告する。VM の警告の 1 行だけを除く。
#[test]
fn vpd_at_09_cli_compare_reports_each_axis() {
    // gate のケース（`cli/<stem>`）と名前を分け、並列に走る test と同じディレクトリを共有しない。
    let case = |stem: &str| CliCase {
        name: format!("probe/{stem}"),
        stem: stem.to_string(),
        allow_all: None,
    };
    let tree = run_cli(&case("hello"), false);
    let vm = run_cli(&case("error_zero_division"), true);
    let diffs = compare_cli("probe", &tree, &vm);
    for axis in [Axis::CliStdout, Axis::CliStderr, Axis::CliExit] {
        let diff = diffs
            .iter()
            .find(|d| d.case == "probe" && d.axis == axis)
            .unwrap_or_else(|| panic!("{axis:?} の差を報告しない: {diffs:#?}"));
        assert_ne!(diff.tree, diff.vm, "{diff}");
    }
    let stdout = diffs.iter().find(|d| d.axis == Axis::CliStdout).unwrap();
    assert!(stdout.tree.contains("最初の差 @0"), "{stdout}");
    // 同じ fixture なら差は出ない（VM の stderr の先頭の警告は除かれている）。
    let again = run_cli(&case("hello"), true);
    assert!(compare_cli("same", &tree, &again).is_empty());
    assert!(!again.stderr.windows(6).any(|w| w == "--vm は".as_bytes()));
    // 警告は最初の 1 行だけを除く。
    let warning = format!("{}\n", cli_fixture::WARN_VM_EXPERIMENTAL);
    let twice = format!("{warning}{warning}rest\n");
    assert_eq!(
        strip_vm_warning(twice.as_bytes()),
        format!("{warning}rest\n").as_bytes()
    );
}

/// VPD-AT-10: すべての fixture が in-process の流し方のどちらか 1 つと CLI の比較に入る。
/// 表の名前は実在のファイルに当たり、表に無い fixture は print だけの流し方と CLI の比較に自動で入る。
#[test]
fn vpd_at_10_fixture_distribution() {
    let stems = fixture_stems();
    for (name, _, reason) in FIXTURES_WITH_CAPABILITY {
        assert!(
            stems.iter().any(|s| s == name),
            "表の {name} が tests/fixtures に無い"
        );
        assert!(!reason.is_empty(), "{name} に理由が無い");
    }
    let print_only: Vec<String> = fixture_cases().into_iter().map(|c| c.name).collect();
    let linked: Vec<String> = linked_cases().into_iter().map(|c| c.name).collect();
    let cli = cli_cases();
    for stem in &stems {
        let in_print = print_only.contains(&format!("fixture/{stem}"));
        let in_linked = linked.contains(&format!("linked/{stem}"));
        assert!(
            in_print ^ in_linked,
            "{stem} が in-process の流し方のちょうど 1 つに入らない"
        );
        assert!(
            cli.iter().any(|c| &c.stem == stem),
            "{stem} が CLI の比較に入らない"
        );
    }
    assert_eq!(print_only.len() + linked.len(), stems.len());
    // CLI は全 fixture（env_protected_windows は allow の有無の 2 ケース）。
    assert_eq!(cli.len(), stems.len() + 1);
    let mut names: Vec<&str> = cli.iter().map(|c| c.name.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), cli.len(), "CLI のケースの名前が重複している");
    // 表に無い名前は print だけの流し方に入る（作り方の確認: 表への所属だけで振り分ける）。
    assert!(print_only.contains(&"fixture/hello".to_string()));
    assert!(
        !FIXTURES_WITH_CAPABILITY
            .iter()
            .any(|(n, _, _)| *n == "hello")
    );
}

// =============================================================================
// 監査の軸（audit-vm-triple-c、AVT-AT-13・15）
// =============================================================================
//
// 監査 sink 付きの `TreeWalk` と `VmExperimental` の engine に、同じ source・capability・budget・
// `execution_id`・`FakeClock` を流し、sink が受け取った envelope の列を比べる（ケース名 `audit/<名前>`）。
// 比べる前に除くのは、`BudgetCharged { resource: HeapBytes }`（後ろの sequence を詰める）、
// `ExecutionStarted` の `backend`、`Terminal`・`Yielded`・`Resumed` の usage の heap の数値だけである
// （audit-vm-triple-a の決定記録 Q1=A（PR #531）、audit-vm-triple-b の比較 test の `comparable` と同じ）。
// 差は `Axis::Audit` として既存の差と同じ gate（`KNOWN_DIFFS`）にかける。

/// 監査の軸のケースの filesystem の grant。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuditGrant {
    None,
    ReadOnly,
    ReadWrite,
    /// Read・Write・Create・Delete・Metadata・List・RecursiveDelete（audit-fs-builtin-scope）。
    Full,
}

/// 監査の軸の 1 ケース。
struct AuditCase {
    name: String,
    source: &'static str,
    grant: AuditGrant,
    /// `import` の module を解決する resolver（`tests/fixtures` を root にする）を grant するか。
    import: bool,
    /// sink の応答の計画（Started を含む submit の順）。尽きたら Ack を返す。
    plan: Vec<tsumugi::ScriptedResponse>,
    /// audit drain queue の上限（`max_pending_bytes`）。`None` は既定。
    limit: Option<u64>,
    /// 公開の `audit_slice_fuel`（audit-vm-slice-fuel-b2b の VSB2B-AT-04）。`None` は設定しない。
    slice_fuel: Option<u64>,
    /// run の request の fuel の上限（fix-vm-heap-scope-charge-cost の HSC-AT-01）。`None` は既定。
    fuel: Option<u64>,
    /// 注入する redaction policy（audit-strict-cbor-c3 の SC-AT-14）。`None` は既定の policy。
    redaction: Option<tsumugi::RedactionPolicy>,
    /// stdout（出力を捨てる [`CaptureOutput`]）を grant するか（fix-heap-charge-audit-notify の HCN-AT-05。
    /// `print` を使う script 用）。
    stdout: bool,
    /// `input`・`env`・`now`・`exit` の authority（stdout を含む）を grant するか
    /// （audit-host-boundary-scope の AHB-AT-05）。
    context: bool,
    /// 監査の event 数の上限（`max_events`。audit-handle-close-reserve の HCR-AT-04）。`None` は既定。
    max_events: Option<u64>,
}

/// 1 回の監査付き run の観測（比較の対象にした envelope 列と outcome）。
struct AuditRun {
    envelopes: Vec<String>,
    outcome: String,
    /// 比較の除外を当てる前の envelope 列（HQK-AT-02・03 の確かめ用）。
    raw: Vec<tsumugi::AuditEnvelope>,
}

/// 監査の軸の比較の除外（上の節の説明のとおり）を当てた envelope 列。
fn comparable_audit(envelopes: &[tsumugi::AuditEnvelope]) -> Vec<String> {
    use tsumugi::{AuditEvent, BudgetResource};
    let is_heap = |env: &tsumugi::AuditEnvelope| {
        matches!(
            env.event,
            AuditEvent::BudgetCharged {
                resource: BudgetResource::HeapBytes,
                ..
            }
        )
    };
    let heap_seqs: Vec<u64> = envelopes
        .iter()
        .filter(|env| is_heap(env))
        .map(|env| env.sequence)
        .collect();
    envelopes
        .iter()
        .filter(|env| !is_heap(env))
        .cloned()
        .map(|mut env| {
            let removed = heap_seqs.iter().filter(|&&seq| seq < env.sequence).count();
            env.sequence -= removed as u64;
            match &mut env.event {
                AuditEvent::ExecutionStarted { backend, .. } => {
                    *backend = tsumugi::Backend::TreeWalk;
                }
                AuditEvent::Terminal { usage, .. }
                | AuditEvent::Yielded { usage, .. }
                | AuditEvent::Resumed { usage, .. } => mask_audit_heap(usage),
                _ => {}
            }
            format!("{env:?}")
        })
        .collect()
}

fn mask_audit_heap(usage: &mut BudgetUsage) {
    usage.live_heap_bytes = 0;
    usage.reserved_heap_bytes = 0;
    usage.peak_heap_bytes = 0;
}

/// `AuditedOutcome` の比較用の表現（usage の heap の数値だけを揃える）。
fn comparable_audited(outcome: &tsumugi::AuditedOutcome) -> String {
    use tsumugi::EmbeddingOutcome as O;
    match outcome {
        tsumugi::AuditedOutcome::Outcome(outcome) => {
            let mut outcome = (**outcome).clone();
            match &mut outcome {
                O::Completed { usage }
                | O::Exited { usage, .. }
                | O::RuntimeError { usage, .. }
                | O::BudgetExceeded { usage, .. }
                | O::DeadlineExceeded { usage }
                | O::Cancelled { usage }
                | O::InternalFailure { usage, .. } => mask_audit_heap(usage),
                _ => {}
            }
            format!("Outcome({outcome:?})")
        }
        other => format!("{other:?}"),
    }
}

/// 監査付きの engine で 1 回 run する（公開 API だけを使う）。
fn run_audited_case(
    case: &AuditCase,
    backend: tsumugi::Backend,
    tag: &str,
    clock: &Arc<dyn tsumugi::MonotonicClock>,
) -> AuditRun {
    use tsumugi::{
        AuditBudget, AuditSink, CompileOptions, EmbeddingContext, EmbeddingEngine,
        EmbeddingRequest, EngineConfig, ExecutionId, FilesystemCapability,
        FilesystemModuleResolver, FilesystemRoot, FsOperation, LanguageRevision, LinkRequest,
        MountName, OsDirectoryHandle, ScriptedAuditSink, Source, SourceId, SymlinkPolicy,
    };
    // 同じ case を別の test（例: VBE-AT-01 と AVT-AT-15 の `audit_diffs`）が並列に流しても、互いの
    // ディレクトリを消さないよう、実行ごとに通し番号を付ける（同じ path の共有で host error が出る競合）。
    static RUN_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run_index = RUN_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = FreshDir({
        let mut path = std::env::temp_dir();
        path.push(format!(
            "tsg-vm-parity-audit-{}-{}-{tag}-{run_index}",
            std::process::id(),
            case.name.replace('/', "_")
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        path
    });
    let sink = Arc::new(ScriptedAuditSink::new(case.plan.clone()));
    let mut builder = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(Arc::clone(&sink) as Arc<dyn AuditSink>);
    if case.limit.is_some() || case.max_events.is_some() {
        let default = AuditBudget::default();
        builder = builder.audit_budget_for_test(AuditBudget {
            max_pending_bytes: case.limit.unwrap_or(default.max_pending_bytes),
            max_events: case.max_events.unwrap_or(default.max_events),
            ..default
        });
    }
    if let Some(slice_fuel) = case.slice_fuel {
        builder = builder.audit_slice_fuel(slice_fuel);
    }
    if let Some(redaction) = &case.redaction {
        builder = builder.audit_redaction_policy_for_test(redaction.clone());
    }
    // AVT-AT-14: 公開の build が監査 sink と VmExperimental の同時設定を通す（VSB2B-AT-03 で
    // `audit_slice_fuel` との同時設定も通す）。
    let engine = builder.build().expect("監査付きの engine");
    let capabilities = || {
        let mut builder = CapabilitySet::builder();
        let ops: Option<Vec<FsOperation>> = match case.grant {
            AuditGrant::None => None,
            AuditGrant::ReadOnly => Some(vec![FsOperation::Read]),
            AuditGrant::ReadWrite => Some(vec![
                FsOperation::Read,
                FsOperation::Write,
                FsOperation::Create,
            ]),
            AuditGrant::Full => Some(vec![
                FsOperation::Read,
                FsOperation::Write,
                FsOperation::Create,
                FsOperation::Delete,
                FsOperation::Metadata,
                FsOperation::List,
                FsOperation::RecursiveDelete,
            ]),
        };
        if let Some(ops) = ops {
            let pid = policy(11);
            let handle = OsDirectoryHandle::new(dir.0.clone(), pid, SymlinkPolicy::DenyAll);
            let root = FilesystemRoot::new(
                MountName::new("data").expect("mount"),
                pid,
                ops.into_iter().collect(),
                SymlinkPolicy::DenyAll,
                Arc::new(handle),
            )
            .expect("root");
            builder = builder
                .filesystem(FilesystemCapability::new(vec![root]).expect("fs"))
                .expect("fs grant");
        }
        if case.stdout || case.context {
            builder = builder
                .stdout(Arc::new(CaptureOutput(Arc::new(Mutex::new(Vec::new())))))
                .expect("stdout grant");
        }
        if case.context {
            builder = builder
                .stdin(Arc::new(CannedInput))
                .expect("stdin grant")
                .environment(
                    tsumugi::EnvironmentSnapshot::from_entries([
                        (
                            "PUB".to_string(),
                            tsumugi::EnvironmentValue::new(
                                "pub-value",
                                tsumugi::DataClassification::Public,
                            )
                            .expect("env value"),
                        ),
                        (
                            "SEC".to_string(),
                            tsumugi::EnvironmentValue::new(
                                "secret-value",
                                tsumugi::DataClassification::Secret,
                            )
                            .expect("env value"),
                        ),
                    ])
                    .expect("snapshot"),
                )
                .expect("env grant")
                .clock(Arc::new(tsumugi::capability::FixedClock::new(
                    policy(5),
                    std::time::SystemTime::UNIX_EPOCH
                        + std::time::Duration::from_secs(1_700_000_000),
                )))
                .expect("clock grant")
                .process_exit(tsumugi::ProcessExit::new(policy(6)))
                .expect("exit grant");
        }
        if case.import {
            let pid = policy(7);
            let handle = OsDirectoryHandle::new(fixture_dir(), pid, SymlinkPolicy::DenyAll);
            let resolver = FilesystemModuleResolver::new(
                pid,
                [(MountName::new("default").expect("mount"), Arc::new(handle))],
            )
            .expect("resolver");
            builder = builder
                .module_resolver(Arc::new(resolver))
                .expect("resolver grant");
        }
        builder.build()
    };
    let script = engine
        .compile(
            Source::new(SourceId::new("main").expect("id"), case.source),
            &CompileOptions {
                retain_source: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile");
    let linked = engine
        .link(
            &script,
            LinkRequest::new(
                ExecutionId::new(policy(0x4C49_4E4B)),
                capabilities(),
                tree_budget(clock.as_ref()),
            ),
        )
        .expect("link");
    let mut run_budget = tree_budget(clock.as_ref());
    if let Some(fuel) = case.fuel {
        run_budget.total_fuel = fuel;
    }
    let request = EmbeddingRequest::new(run_budget, Arc::clone(clock))
        .expect("request")
        .with_capabilities(capabilities())
        .with_execution_id(ExecutionId::new(policy(77)));
    let mut context = EmbeddingContext::new(&engine);
    let outcome = engine.run_audited(&linked, &mut context, request);
    let raw = sink.snapshot();
    AuditRun {
        envelopes: comparable_audit(&raw),
        outcome: comparable_audited(&outcome),
        raw,
    }
}

fn fake_clock() -> Arc<dyn tsumugi::MonotonicClock> {
    Arc::new(tsumugi::FakeClock::new())
}

/// 監査の軸で比べる。最初に違った envelope（または件数・outcome）を報告する。
fn compare_audit(name: &str, tree: &AuditRun, vm: &AuditRun) -> Vec<Diff> {
    let diff = |tree: String, vm: String| Diff {
        case: name.to_string(),
        axis: Axis::Audit,
        tree,
        vm,
    };
    if let Some(i) = (0..tree.envelopes.len().max(vm.envelopes.len()))
        .find(|&i| tree.envelopes.get(i) != vm.envelopes.get(i))
    {
        let at = |run: &AuditRun| {
            format!(
                "envelope{i}（全 {} 件）: {}",
                run.envelopes.len(),
                run.envelopes.get(i).map_or("なし", String::as_str)
            )
        };
        return vec![diff(at(tree), at(vm))];
    }
    if tree.outcome != vm.outcome {
        return vec![diff(tree.outcome.clone(), vm.outcome.clone())];
    }
    Vec::new()
}

/// 1 回の host-call triple より小さく、`Resumed` 1 件より大きい queue の上限（AVT-AT-13）。
const AUDIT_TINY_LIMIT: u64 = 400;
/// 数回の host call で上限に達する queue の上限（AVT-AT-13 の中くらいの上限）。
const AUDIT_MEDIUM_LIMIT: u64 = 1000;
/// 中くらいの上限を数段階に変えたケースの上限（HQK-AT-02 の (1)。`AUDIT_MEDIUM_LIMIT` を含む）。
const AUDIT_MEDIUM_LIMITS: [u64; 3] = [600, AUDIT_MEDIUM_LIMIT, 2000];

const AUDIT_FS_SOURCE: &str = "write_file(\"@data/a.txt\", \"hello\")\n\
append_file(\"@data/a.txt\", 12)\n\
let c = read_file(\"@data/a.txt\")\n\
let ls = read_lines(\"@data/a.txt\")\n";

const AUDIT_CAUGHT_SOURCE: &str = "let n = 0\n\
try\n    read_file(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
try\n    read_lines(\"@data/missing.txt\")\ncatch e\n    n = n + 1\nend\n\
try\n    write_file(\"@data/w.txt\", \"x\")\ncatch e\n    n = n + 1\nend\n\
try\n    append_file(\"@data/w.txt\", [1, 2])\ncatch e\n    n = n + 1\nend\n";

/// audit-fs-builtin-scope（AFS-AT-05）: 10 個の fs builtin を Allow で呼ぶ。
const AUDIT_FS_TEN_SOURCE: &str = "write_file(\"@data/seed\", \"hello\")\n\
let a = path_exists(\"@data/seed\")\n\
let b = is_file(\"@data/seed\")\n\
let c = is_dir(\"@data\")\n\
let d = file_size(\"@data/seed\")\n\
let e = list_dir(\"@data\")\n\
mkdir(\"@data/nd\")\n\
rename(\"@data/seed\", \"@data/seed2\")\n\
remove(\"@data/seed2\")\n\
remove_dir(\"@data/nd\")\n\
mkdir(\"@data/tr\")\n\
remove_tree(\"@data/tr\")\n";

/// audit-fs-builtin-scope（AFS-AT-05）: 10 個すべてを catch して続ける（Deny・host error のケース用）。
const AUDIT_FS_TEN_CAUGHT_SOURCE: &str = "let n = 0\n\
try\n    path_exists(\"@data/x\")\ncatch e\n    n = n + 1\nend\n\
try\n    is_file(\"@data/x\")\ncatch e\n    n = n + 1\nend\n\
try\n    is_dir(\"@data/x\")\ncatch e\n    n = n + 1\nend\n\
try\n    file_size(\"@data/x\")\ncatch e\n    n = n + 1\nend\n\
try\n    list_dir(\"@data\")\ncatch e\n    n = n + 1\nend\n\
try\n    mkdir(\"@data/nd\")\ncatch e\n    n = n + 1\nend\n\
try\n    rename(\"@data/x\", \"@data/y\")\ncatch e\n    n = n + 1\nend\n\
try\n    remove(\"@data/x\")\ncatch e\n    n = n + 1\nend\n\
try\n    remove_dir(\"@data/nd\")\ncatch e\n    n = n + 1\nend\n\
try\n    remove_tree(\"@data/nd\")\ncatch e\n    n = n + 1\nend\n";

/// audit-fs-builtin-scope（AFS-AT-05）: host error（既にある path・無い file・空でない directory）。
const AUDIT_FS_TEN_HOST_ERROR_SOURCE: &str = "mkdir(\"@data/d\")\n\
write_file(\"@data/d/f\", \"x\")\n\
let n = 0\n\
try\n    mkdir(\"@data/d\")\ncatch e\n    n = n + 1\nend\n\
try\n    remove_dir(\"@data/d\")\ncatch e\n    n = n + 1\nend\n\
try\n    remove(\"@data/missing\")\ncatch e\n    n = n + 1\nend\n\
try\n    file_size(\"@data/missing\")\ncatch e\n    n = n + 1\nend\n\
try\n    rename(\"@data/missing\", \"@data/z\")\ncatch e\n    n = n + 1\nend\n";

const AUDIT_LOOP_SOURCE: &str = "let i = 0\nwhile i < 6\n    append_file(\"@data/a.txt\", \"x\")\n    i = i + 1\nend\n\
for x in [1, 2, 3]\n    append_file(\"@data/a.txt\", \"y\")\n    if x == 2\n        continue\n    end\n    let y = x\nend\n\
if true\n    append_file(\"@data/a.txt\", \"z\")\nend\n\
try\n    read_file(\"@data/missing.txt\")\ncatch e\n    let m = 2\nend\n\
while read_file(\"@data/a.txt\") == \"\"\n    let q = 1\nend\n\
let done = 1\n";

/// host call と host call のあいだのトップレベルで、tree の `HeapBytes` のグループが 256 charge を
/// 超える source（HQK-AT-02 の (2)。`pop` の縮小が tree の live heap の release を通知する）。
const AUDIT_HEAP_CHURN_SOURCE: &str = "let xs = []\n\
append_file(\"@data/a.txt\", \"a\")\n\
for k in range(0, 300)\n    push(xs, k)\n    pop(xs)\nend\n\
append_file(\"@data/a.txt\", \"b\")\n\
for k in range(0, 300)\n    push(xs, k)\n    pop(xs)\nend\n\
append_file(\"@data/a.txt\", \"c\")\n\
append_file(\"@data/a.txt\", \"d\")\n\
let done = 1\n";

/// `Resumed` 1 件の計上 byte 数より小さい queue の上限（VBE-AT-01・02。`audit_budget_for_test` でだけ届く）。
const AUDIT_BELOW_RESUMED_LIMITS: [u64; 3] = [0, 1, 64];

/// VBE-AT-01 の block の matrix（名前, source）。どれも上限 0 の tree の列に、
/// `Resumed(AuditBackpressure)` の直後に `Yielded(AuditBackpressure)` が来る対を 1 つ以上持つ。
const VBE_BLOCK_SOURCES: &[(&str, &str)] = &[
    ("loop", AUDIT_LOOP_SOURCE),
    (
        "while3",
        "let i = 0\nwhile i < 3\n    append_file(\"@data/a.txt\", \"x\")\n    i = i + 1\nend\nlet done = 1\n",
    ),
    (
        "if_false_no_else",
        "append_file(\"@data/a.txt\", \"x\")\nlet a = 1\nif a == 2\n    a = 3\nend\nlet b = 1\n",
    ),
    (
        "nested_inner_false",
        "let a = 1\nif a == 1\n    append_file(\"@data/a.txt\", \"x\")\n    if a == 2\n        a = 5\n    end\nend\nlet b = 1\n",
    ),
    (
        "empty_bodies",
        "append_file(\"@data/a.txt\", \"x\")\nlet a = 1\nif a == 1\nend\nif a == 2\nelse\nend\nlet b = 1\n",
    ),
    (
        "local_and_plain_bodies",
        "let a = 1\nif a == 1\n    append_file(\"@data/a.txt\", \"x\")\n    let c = 2\nend\nif a == 1\n    append_file(\"@data/a.txt\", \"y\")\n    a = 2\nend\nlet b = 1\n",
    ),
    (
        "loop_last_if_continue_break",
        "let i = 0\nwhile i < 3\n    append_file(\"@data/a.txt\", \"x\")\n    i = i + 1\n    if i == 2\n        continue\n    end\nend\nfor x in [1, 2, 3]\n    append_file(\"@data/a.txt\", \"y\")\n    if x == 2\n        break\n    end\nend\nlet b = 1\n",
    ),
    (
        "branch_last_while",
        "let a = 1\nif a == 1\n    append_file(\"@data/a.txt\", \"x\")\n    let i = 0\n    while i < 2\n        i = i + 1\n    end\nend\nlet b = 1\n",
    ),
    (
        "branch_last_short_circuit",
        "let a = true\nif a\n    append_file(\"@data/a.txt\", \"x\")\n    let b = a and false\nend\nif a\n    append_file(\"@data/a.txt\", \"y\")\n    a = a or false\nend\nlet c = 1\n",
    ),
    (
        "empty_catch",
        "append_file(\"@data/a.txt\", \"x\")\ntry\n    read_file(\"@data/missing.txt\")\ncatch e\nend\nlet b = 1\n",
    ),
    (
        "try_catch_last_if",
        "try\n    append_file(\"@data/a.txt\", \"x\")\n    let a = 1\n    if a == 2\n        a = 3\n    end\ncatch e\nend\ntry\n    read_file(\"@data/missing.txt\")\ncatch e\n    append_file(\"@data/a.txt\", \"y\")\n    if false\n        let c = 1\n    end\nend\nlet b = 1\n",
    ),
    (
        "root_end",
        "let a = 1\nif a == 1\n    append_file(\"@data/a.txt\", \"x\")\nend\n",
    ),
];

/// VBE-AT-02 の判定しない位置の source（名前, source）。式の中のユーザー関数の呼び出し・関数本体の中の
/// block の末尾・callback の中の host call。
const VBE_NO_YIELD_SOURCES: &[(&str, &str)] = &[
    (
        "expr_calls",
        "fn f(n)\n    append_file(\"@data/a.txt\", \"f\")\n    if n == 1\n        let z = 1\n    end\n    return n\nend\nfn g(n)\n    append_file(\"@data/a.txt\", \"g\")\n    if n == 1\n        let z = 1\n    end\n    return n\nend\nlet a = f(1) + g(2)\nlet b = 1\n",
    ),
    (
        "fn_body_blocks",
        "fn w(n)\n    append_file(\"@data/a.txt\", \"a\")\n    if n == 1\n        append_file(\"@data/a.txt\", \"b\")\n    end\n    let i = 0\n    while i < 2\n        append_file(\"@data/a.txt\", \"c\")\n        i = i + 1\n    end\nend\nw(1)\nw(2)\nlet b = 1\n",
    ),
    (
        "callbacks",
        "let r = map([1, 2], fn(x)\n    append_file(\"@data/a.txt\", \"z\")\n    if x == 1\n        let q = 1\n    end\n    return x\nend)\neach([1, 2], fn(x)\n    append_file(\"@data/a.txt\", \"w\")\nend)\nlet done = 1\n",
    ),
];

/// VBE-AT-01・02 のケース名。
fn vbe_case_name(group: &str, name: &str, limit: u64) -> String {
    format!("vbe_{group}_{name}_{limit}")
}

fn audit_case(
    name: &str,
    source: &'static str,
    grant: AuditGrant,
    plan: Vec<tsumugi::ScriptedResponse>,
    limit: Option<u64>,
) -> AuditCase {
    AuditCase {
        name: format!("audit/{name}"),
        source,
        grant,
        import: false,
        plan,
        limit,
        slice_fuel: None,
        fuel: None,
        redaction: None,
        stdout: false,
        context: false,
        max_events: None,
    }
}

/// VSB2B-AT-04 の slice fuel のケースの source（名前, source, grant）。トップレベル・関数本体・式の operand・
/// `map`・`filter`・`each` の callback・`join`・`contains`・`sort`（256 要素を超える List）・builtin 名の上書き・
/// fs の host call（allow・deny）を含む。
const SLICE_FUEL_SOURCES: &[(&str, &str, AuditGrant)] = &[
    (
        "top_fn_operand",
        "fn f(n)\n    if n <= 0\n        return 0\n    end\n    return f(n - 1) + 1\nend\nlet i = 0\nwhile i < 3\n    i = i + f(2)\nend\nlet a = [f(1), 2] + [len([f(2)]) * 2]\n",
        AuditGrant::None,
    ),
    (
        "callbacks",
        "let r = map([1, 2, 3], fn(x)\n    let y = x * 2\n    return y\nend)\nlet s = filter(r, fn(x)\n    return x > 2\nend)\neach(s, fn(x)\n    let z = x\nend)\nlet n = len(map(s, fn(x)\n    return x\nend)) + 1\n",
        AuditGrant::None,
    ),
    (
        "bulk",
        "let xs = range(0, 600)\nlet s = join(sort(xs), \",\")\nlet c = contains(xs, 599) and contains(xs, 300)\nlet n = len(sort(xs)) + 1\n",
        AuditGrant::None,
    ),
    (
        "override",
        "fn h(n)\n    return [n, n]\nend\nfn g(xs)\n    map(1, 2)\n    let a = len(2) + 1\n    let b = pop(h(1)) + 1\n    return len(pop(h(1))) + pop(join(xs, \",\"))\nend\nfn map(a, b)\n    return a\nend\nfn len(x)\n    return 3\nend\nfn pop(x)\n    return 4\nend\nlet r = g(range(0, 600))\n",
        AuditGrant::None,
    ),
    (
        "fs_allow",
        "fn w(n)\n    write_file(\"@data/a.txt\", \"x\")\n    return n\nend\nlet i = 0\nwhile i < 2\n    i = i + w(1)\nend\nlet c = read_file(\"@data/a.txt\") + f\"{w(2)}\"\nlet r = map([1, 2], fn(x)\n    append_file(\"@data/a.txt\", \"y\")\n    return x\nend)\n",
        AuditGrant::ReadWrite,
    ),
    ("fs_deny", AUDIT_CAUGHT_SOURCE, AuditGrant::None),
];

/// VSB2B-AT-04 の `audit_slice_fuel`（1 と数段階）。
const SLICE_FUEL_STEPS: [u64; 4] = [1, 2, 7, 50];

/// VSB2B-AT-04 の queue の上限（無し・0・1・64）。
const SLICE_FUEL_QUEUE_LIMITS: [Option<u64>; 4] = [None, Some(0), Some(1), Some(64)];

/// VSB2B-AT-04 のケース名。
fn slice_fuel_case_name(name: &str, slice_fuel: u64, limit: Option<u64>) -> String {
    match limit {
        Some(limit) => format!("slice_{name}_{slice_fuel}_q{limit}"),
        None => format!("slice_{name}_{slice_fuel}_qdefault"),
    }
}

/// AHB-AT-05: context builtin を Allow で呼ぶ（`exit` は別のケース）。`env` は tree と VM とも triple を出さないことの一致を見る。
const AUDIT_CTX_ALLOW_SOURCE: &str = "print(\"hi\", 1)\nlet l = input()\nlet a = env(\"PUB\")\nlet b = env(\"SEC\")\nlet c = env(\"NONE\")\nlet n = now()\nprint(l, a, n)\n";

/// AHB-AT-05: context builtin を未 grant で呼ぶ（catch する）。範囲外の code の `exit` と、`env` の型エラー（triple なし）を含む。
const AUDIT_CTX_DENY_SOURCE: &str = "try\n    print(\"a\")\ncatch e\n    let x = 1\nend\ntry\n    input()\ncatch e\n    let x = 1\nend\ntry\n    env(\"PUB\")\ncatch e\n    let x = 1\nend\ntry\n    env(1)\ncatch e\n    let x = 1\nend\ntry\n    now()\ncatch e\n    let x = 1\nend\ntry\n    exit(300)\ncatch e\n    let x = 1\nend\ntry\n    exit(1)\ncatch e\n    let x = 1\nend\n";

/// 監査の軸のケース（ケース名 `audit/<名前>`）。
fn audit_cases() -> Vec<AuditCase> {
    use tsumugi::ScriptedResponse::{AckCorrect, Fail, PendingThenAck};
    let ack = |n: usize| vec![AckCorrect; n];
    let then = |mut plan: Vec<tsumugi::ScriptedResponse>, last| {
        plan.push(last);
        plan
    };
    let mut cases = vec![
        audit_case(
            "fs_allow",
            AUDIT_FS_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_deny_ungranted",
            AUDIT_CAUGHT_SOURCE,
            AuditGrant::None,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_deny_operation",
            AUDIT_CAUGHT_SOURCE,
            AuditGrant::ReadOnly,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_host_error",
            AUDIT_CAUGHT_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_ten_allow",
            AUDIT_FS_TEN_SOURCE,
            AuditGrant::Full,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_ten_deny_ungranted",
            AUDIT_FS_TEN_CAUGHT_SOURCE,
            AuditGrant::None,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_ten_deny_operation",
            AUDIT_FS_TEN_CAUGHT_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            None,
        ),
        audit_case(
            "fs_ten_host_error",
            AUDIT_FS_TEN_HOST_ERROR_SOURCE,
            AuditGrant::Full,
            Vec::new(),
            None,
        ),
        // 途中（rename・list_dir を含む host call）で sink が Pending を 1 回返す。
        // ack(14) の根拠: submit は 0 始まりで、0 = ExecutionStarted、1..=5 = source の BudgetCharged、
        // 6..=8 = write_file の triple、9..=14 = rename の引数の BudgetCharged（HostCalls・HostRequestBytes・
        // HostCallBytes）、15 = rename の HostCallStarted、22 = list_dir の HostCallStarted。先頭 14 件を
        // ack すると 14 番目（rename 直前の BudgetCharged）で Pending になり、rename と list_dir の triple が
        // backpressure の後ろに続く。
        audit_case(
            "fs_ten_pending_rename_list_dir",
            "write_file(\"@data/a\", \"x\")\nrename(\"@data/a\", \"@data/b\")\nlet l = list_dir(\"@data\")\n",
            AuditGrant::Full,
            then(ack(14), PendingThenAck { pending_times: 1 }),
            None,
        ),
        // audit-host-boundary-scope（AHB-AT-05）: print / input / now / exit（env は tree と VM とも triple を出さないことの一致）。
        AuditCase {
            context: true,
            ..audit_case(
                "ctx_allow",
                AUDIT_CTX_ALLOW_SOURCE,
                AuditGrant::None,
                Vec::new(),
                None,
            )
        },
        AuditCase {
            context: true,
            ..audit_case(
                "ctx_exit",
                "print(\"a\")\nlet n = now()\nexit(7)\nprint(\"unreachable\")\n",
                AuditGrant::None,
                Vec::new(),
                None,
            )
        },
        audit_case(
            "ctx_deny_ungranted",
            AUDIT_CTX_DENY_SOURCE,
            AuditGrant::None,
            Vec::new(),
            None,
        ),
        // print を繰り返して sink が途中で Pending を 1 回返す（ack(8) は ExecutionStarted・source の
        // BudgetCharged・最初の print の triple あたりまで。位置は tree と VM で同じになる）。
        AuditCase {
            context: true,
            ..audit_case(
                "ctx_pending_print",
                "let i = 0\nwhile i < 4\n    print(i)\n    i = i + 1\nend\n",
                AuditGrant::None,
                then(ack(8), PendingThenAck { pending_times: 1 }),
                None,
            )
        },
        audit_case(
            "no_host_call",
            "let i = 0\nwhile i < 3\n    i = i + 1\nend\nlet s = upper(\"ab\")\n",
            AuditGrant::None,
            Vec::new(),
            None,
        ),
        // Started の次（0 始まりで 1 番目以降）の submit で Pending を 1 回返す。どの位置でも tree と
        // 同じ backpressure の対が入る（host-call event・BudgetCharged・Terminal を含む）。
        audit_case(
            "pending_host_call",
            "write_file(\"@data/a.txt\", \"x\")\n",
            AuditGrant::ReadWrite,
            then(ack(6), PendingThenAck { pending_times: 1 }),
            None,
        ),
        audit_case(
            "pending_terminal",
            "write_file(\"@data/a.txt\", \"x\")\n",
            AuditGrant::ReadWrite,
            then(ack(13), PendingThenAck { pending_times: 1 }),
            None,
        ),
        audit_case(
            "sink_failed",
            "write_file(\"@data/a.txt\", \"x\")\nlet y = 1\n",
            AuditGrant::ReadWrite,
            then(ack(6), Fail),
            None,
        ),
        audit_case(
            "queue_tiny_limit",
            AUDIT_LOOP_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            Some(AUDIT_TINY_LIMIT),
        ),
        audit_case(
            "queue_medium_limit",
            AUDIT_LOOP_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            Some(AUDIT_MEDIUM_LIMIT),
        ),
    ];
    // HQK-AT-02 (1): 中くらいの上限を数段階に変える（KD-5 の解消を resume の後の位置まで確かめる）。
    for limit in AUDIT_MEDIUM_LIMITS {
        cases.push(audit_case(
            &format!("queue_medium_limit_{limit}"),
            AUDIT_LOOP_SOURCE,
            AuditGrant::ReadWrite,
            Vec::new(),
            Some(limit),
        ));
    }
    // HQK-AT-02 (2): host call のあいだで tree の HeapBytes のグループが 256 charge を超える。
    cases.push(audit_case(
        "queue_medium_heap_churn",
        AUDIT_HEAP_CHURN_SOURCE,
        AuditGrant::ReadWrite,
        Vec::new(),
        Some(AUDIT_MEDIUM_LIMIT),
    ));
    // VBE-AT-01・02: `Resumed` より小さい上限（audit-vm-block-end-boundary）。
    for (group, sources) in [
        ("block", VBE_BLOCK_SOURCES),
        ("noyield", VBE_NO_YIELD_SOURCES),
    ] {
        for &(name, source) in sources {
            for limit in AUDIT_BELOW_RESUMED_LIMITS {
                cases.push(audit_case(
                    &vbe_case_name(group, name, limit),
                    source,
                    AuditGrant::ReadWrite,
                    Vec::new(),
                    Some(limit),
                ));
            }
        }
    }
    // VSB2B-AT-04: 公開の `audit_slice_fuel` を設定したケース（audit-vm-slice-fuel-b2b）。
    for &(name, source, grant) in SLICE_FUEL_SOURCES {
        for slice_fuel in SLICE_FUEL_STEPS {
            for limit in SLICE_FUEL_QUEUE_LIMITS {
                cases.push(AuditCase {
                    slice_fuel: Some(slice_fuel),
                    ..audit_case(
                        &slice_fuel_case_name(name, slice_fuel, limit),
                        source,
                        grant,
                        Vec::new(),
                        limit,
                    )
                });
            }
        }
    }
    cases.extend(redaction_audit_cases());
    cases.push(AuditCase {
        import: true,
        ..audit_case(
            "import",
            "import \"import_lib.tsg\"\nlet v = add(1, 2)\nwrite_file(\"@data/a.txt\", \"x\")\n",
            AuditGrant::ReadWrite,
            Vec::new(),
            None,
        )
    });
    cases
}

/// FBP-AT-05（audit-facade-backpressure-pair）: Started を含む全 event の最初の submit に `Pending` を
/// 返すケース（ケース名 `audit/pending_all_<名前>_<slice fuel>_<queue の上限>`）。位置で決まる plan でも
/// 全 event が対象なので、`HeapBytes` の `BudgetCharged` の件数が違う tree と VM で同じ組の位置になる。
fn pending_all_audit_cases() -> Vec<AuditCase> {
    // どのケースの event 数よりも多い（`fbp_at_05_pending_all_cases_are_not_vacuous` で確かめる）。
    let plan = vec![tsumugi::ScriptedResponse::PendingThenAck { pending_times: 1 }; 4096];
    let mut cases = Vec::new();
    for (name, source, grant) in [
        ("fs", AUDIT_FS_SOURCE, AuditGrant::ReadWrite),
        ("caught", AUDIT_CAUGHT_SOURCE, AuditGrant::None),
        ("loop", AUDIT_LOOP_SOURCE, AuditGrant::ReadWrite),
        (
            "runtime_error",
            "let a = 1\nlet b = [1][5]\n",
            AuditGrant::None,
        ),
    ] {
        for slice_fuel in [None, Some(7)] {
            for limit in [None, Some(0), Some(AUDIT_MEDIUM_LIMIT)] {
                let label = |value: Option<u64>| value.map_or("default".into(), |v| v.to_string());
                cases.push(AuditCase {
                    slice_fuel,
                    ..audit_case(
                        &format!("pending_all_{name}_{}_{}", label(slice_fuel), label(limit)),
                        source,
                        grant,
                        plan.clone(),
                        limit,
                    )
                });
            }
        }
    }
    cases
}

/// FBP-AT-05: 全 event に `Pending` を返すケースの監査の列と outcome が tree と VM で一致する
/// （`KNOWN_DIFFS` に項目を足さない）。どのケースも Started の直後に組が入り、監査が成立する。
#[test]
fn fbp_at_05_pending_all_cases_match() {
    assert!(KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Audit));
    let diffs = with_stack(|| audit_diffs(pending_all_audit_cases()));
    let problems = gate(&diffs, KNOWN_DIFFS, "audit/pending_all_");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// FBP-AT-05: 上のケースが空振りでないこと（plan が尽きず、Started の組と区切りの組が入る）。
#[test]
fn fbp_at_05_pending_all_cases_are_not_vacuous() {
    use tsumugi::{AuditEvent, AuditYieldReason};
    with_stack(|| {
        for case in pending_all_audit_cases() {
            for backend in [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental] {
                let run = run_audited_case(&case, backend, "fbp", &fake_clock());
                let label = format!("{} {backend:?}: {}", case.name, run.outcome);
                assert!(run.outcome.starts_with("Outcome("), "{label}");
                assert!(run.raw.len() < case.plan.len(), "{label}");
                assert!(
                    matches!(
                        run.raw[1].event,
                        AuditEvent::Yielded {
                            reason: AuditYieldReason::AuditBackpressure,
                            ..
                        }
                    ),
                    "{label}"
                );
                let pairs = run
                    .envelopes
                    .iter()
                    .filter(|e| e.contains("Yielded { reason: AuditBackpressure"))
                    .count();
                assert!(pairs >= 2, "{label}: Started の組と terminal の区切りの組");
            }
        }
    });
}

/// HCN-AT-05（fix-heap-charge-audit-notify）: HCN-AT-01・02 の script の監査の軸のケース（名前, source,
/// `audit_slice_fuel`）。source は `tests/audit_core.rs` の HCN の script と同じ。
const HCN_AUDIT_SOURCES: &[(&str, &str, Option<u64>)] = &[
    (
        "hcn_mixed",
        "let xs = [1, 2, 3]\nlet s = \"ab\" + \"cd\"\nlet d = {\"a\": 1, \"b\": [2]}\nlet k = 5\nlet f = fn(x)\n    return x + k\nend\nlet n = len(xs) + f(1) + len(s) + len(d)\nprint(n)\n",
        None,
    ),
    ("hcn_concat", "print(len([1, 2, 3] + [4]))\n", None),
    (
        "hcn_push",
        "let xs = [1, 2, 3]\npush(xs, 4)\nprint(len(xs))\n",
        None,
    ),
    (
        "hcn_return",
        "fn f(n)\n    let a = [n, n, n]\n    let s = \"x\" + \"y\"\n    return len(a) + len(s)\nend\nlet t = 0\nlet i = 0\nwhile i < 5\n    t = t + f(i)\n    i = i + 1\nend\n",
        None,
    ),
    ("hcn_many_locals", HCN_MANY_LOCALS_SOURCE, None),
    ("hcn_many_locals_slice7", HCN_MANY_LOCALS_SOURCE, Some(7)),
];

/// HCN-AT-02 の決定性の script（大きさの違う local を 8 個以上持つ関数を 60 回以上呼ぶ）。
const HCN_MANY_LOCALS_SOURCE: &str = "fn f(n)\n    let a = [n]\n    let b = [n, n]\n    let c = \"ab\" + \"c\"\n    let d = {\"k\": n}\n    let e = [n, n, n, n]\n    let g = \"long-\" + \"string-value\"\n    let h = [[n], [n, n]]\n    let j = {\"x\": [n], \"y\": \"z\"}\n    let m = n * 2\n    return len(a) + len(b) + len(e) + m\nend\nlet t = 0\nlet i = 0\nwhile i < 64\n    t = t + f(i)\n    i = i + 1\nend\nprint(t)\n";

/// HCN-AT-05 のケース（ケース名 `audit/hcn_<名前>`）。
fn hcn_audit_cases() -> Vec<AuditCase> {
    HCN_AUDIT_SOURCES
        .iter()
        .map(|&(name, source, slice_fuel)| AuditCase {
            slice_fuel,
            stdout: true,
            ..audit_case(name, source, AuditGrant::None, Vec::new(), None)
        })
        .collect()
}

/// HCN-AT-05（fix-heap-charge-audit-notify）: heap の増減を全経路で `BudgetCharged` へ通知するようにした後も、
/// HCN-AT-01・02 の script の監査の軸（`HeapBytes` の `BudgetCharged` を除く既存の比較）が tree と VM で一致し、
/// `KNOWN_DIFFS` が増えない。どの case も `HeapBytes` の `BudgetCharged` を両 backend で 1 件以上出す
/// （除外が空振りでない）。
#[test]
fn hcn_at_05_heap_notify_audit_cases_match() {
    assert!(KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Audit));
    let diffs = with_stack(|| audit_diffs(hcn_audit_cases()));
    let problems = gate(&diffs, KNOWN_DIFFS, "audit/hcn_");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    with_stack(|| {
        for case in hcn_audit_cases() {
            for backend in [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental] {
                let clock = fake_clock();
                let run = run_audited_case(&case, backend, "hcn", &clock);
                let heap = run
                    .raw
                    .iter()
                    .filter(|env| {
                        matches!(
                            env.event,
                            tsumugi::AuditEvent::BudgetCharged {
                                resource: tsumugi::BudgetResource::HeapBytes,
                                committed_delta: 1..,
                                ..
                            }
                        )
                    })
                    .count();
                assert!(
                    heap >= 1,
                    "{} {backend:?}: heap の確保の通知が無い",
                    case.name
                );
            }
        }
    });
}

/// audit-strict-cbor-c3（SC-AT-14）: redaction policy を注入するケース。Path の Allow・Deny、型エラーの
/// 引数を含む `arguments`、`max_revealed_body_bytes` とちょうど等しい `original_bytes`（CBOR header 込み）の
/// body の Reveal と、1 byte 超えたときの Omitted。tree と VM の envelope 列が一致することを `KNOWN_DIFFS` の
/// gate にかける（`original_bytes` と Path の digest は同じ `fs_host_call_triple` が組む）。
fn redaction_audit_cases() -> Vec<AuditCase> {
    use tsumugi::{AuditDirection, AuditFieldKey, RedactionMode, RedactionPolicy};
    let key = |op: &str, direction, field: &str| AuditFieldKey {
        operation: op.to_string(),
        direction,
        field: field.to_string(),
    };
    let policy = |limit: u64| RedactionPolicy {
        body_mode: RedactionMode::Reveal,
        reveal_body_fields: [
            key("write_file", AuditDirection::Request, "body"),
            key("write_file", AuditDirection::Request, "1"),
            key("read_file", AuditDirection::Response, "body"),
            key("read_lines", AuditDirection::Response, "body"),
        ]
        .into_iter()
        .collect(),
        max_revealed_body_bytes: limit,
        ..RedactionPolicy::default()
    };
    // "hello" の redaction 前の値 `[0,[4,"hello"]]` は 10 byte（CBOR header 込み）。
    const SOURCE: &str = "write_file(\"@data/a.txt\", \"hello\")\n\
let c = read_file(\"@data/a.txt\")\n\
let ls = read_lines(\"@data/a.txt\")\n";
    // Deny（未登録の mount・path の文法エラー）と、型エラーの引数（文字列でない path）。
    const DENY_SOURCE: &str = "let n = 0\n\
try\n    read_file(\"@other/x.txt\")\ncatch e\n    n = n + 1\nend\n\
try\n    write_file(\"/etc/passwd\", \"hello\")\ncatch e\n    n = n + 1\nend\n\
try\n    read_file(5)\ncatch e\n    n = n + 1\nend\n\
try\n    write_file(5, \"hello\")\ncatch e\n    n = n + 1\nend\n";
    let mut cases = Vec::new();
    for (name, source, grant, limit) in [
        ("redaction_default", SOURCE, AuditGrant::ReadWrite, 0),
        ("redaction_limit_equal", SOURCE, AuditGrant::ReadWrite, 10),
        ("redaction_limit_below", SOURCE, AuditGrant::ReadWrite, 9),
        (
            "redaction_deny_default",
            DENY_SOURCE,
            AuditGrant::ReadWrite,
            0,
        ),
        (
            "redaction_deny_reveal",
            DENY_SOURCE,
            AuditGrant::ReadWrite,
            10,
        ),
    ] {
        cases.push(AuditCase {
            redaction: Some(policy(limit)),
            ..audit_case(name, source, grant, Vec::new(), None)
        });
    }
    // audit-strict-cbor-c4（SC-AT-20）: 60 KiB を超える file を書いて読む。Body を Reveal できる上限を
    // 60 KiB より大きくするので、request・response の host-call event が 60 KiB を超えて Body が縮退する。
    let big: &'static str = Box::leak(
        format!(
            "write_file(\"@data/a.txt\", \"{}\")\nlet c = read_file(\"@data/a.txt\")\n",
            "a".repeat(70 * 1024)
        )
        .into_boxed_str(),
    );
    cases.push(AuditCase {
        redaction: Some(policy(1 << 20)),
        ..audit_case(
            "redaction_oversize_body",
            big,
            AuditGrant::ReadWrite,
            Vec::new(),
            None,
        )
    });
    cases
}

fn audit_diffs(cases: Vec<AuditCase>) -> Vec<Diff> {
    cases
        .iter()
        .flat_map(|case| {
            // tree と VM で同じ FakeClock を使う（budget の deadline の clock_id も一致させる）。
            let clock = fake_clock();
            let tree = run_audited_case(case, tsumugi::Backend::TreeWalk, "tree", &clock);
            let vm = run_audited_case(case, tsumugi::Backend::VmExperimental, "vm", &clock);
            compare_audit(&case.name, &tree, &vm)
        })
        .collect()
}

/// SC-AT-14: redaction policy のケースが空振りでないこと。上限とちょうど等しい body は tree・VM とも
/// Reveal され、1 byte 超えると Omitted（`original_bytes` は header 込みの 10）、既定 policy では Reveal しない。
/// Deny のケースでも raw の path・label は出ない。
#[test]
fn sc_at_14_redaction_cases_reveal_at_the_boundary() {
    with_stack(|| {
        let cases = redaction_audit_cases();
        let run = |name: &str, backend| {
            let case = cases
                .iter()
                .find(|c| c.name == format!("audit/{name}"))
                .expect("case");
            run_audited_case(case, backend, "sc14", &fake_clock())
                .envelopes
                .join("\n")
        };
        for backend in [tsumugi::Backend::TreeWalk, tsumugi::Backend::VmExperimental] {
            let equal = run("redaction_limit_equal", backend);
            assert!(
                equal.contains(
                    "Revealed { class: Body, value: Scalar(Utf8(\"hello\")), original_bytes: 10 }"
                ),
                "{backend:?}: 上限と等しい body は Reveal される"
            );
            let below = run("redaction_limit_below", backend);
            assert!(
                !below.contains("hello"),
                "{backend:?}: 1 byte 超えは Omitted"
            );
            assert!(below.contains("Omitted { class: Body, original_bytes: 10 }"));
            // SC-AT-20: 60 KiB を超える Body は tree・VM とも Omitted になり original_bytes を保つ。
            let big = run("redaction_oversize_body", backend);
            assert!(
                !big.contains("aaaaaaaa")
                    && big.contains("Omitted { class: Body, original_bytes: 7"),
                "{backend:?}: 60 KiB 超の Body は縮退する"
            );
            let default = run("redaction_default", backend);
            assert!(
                !default.contains("hello"),
                "{backend:?}: 既定 policy は Reveal しない"
            );
            let deny = run("redaction_deny_reveal", backend);
            assert!(!deny.contains("etc/passwd") && !deny.contains("@other"));
            // 型エラーの引数は Omitted { class: Path, original_bytes: 0 }。
            assert!(deny.contains("Omitted { class: Path, original_bytes: 0 }"));
        }
    });
}

/// AVT-AT-15: 監査の軸のケースを tree と VM で流し、差が既知の差分一覧と完全一致する。
#[test]
fn avt_at_15_audit_axis_matches_known_diffs() {
    let cases = audit_cases();
    for name in [
        "audit/fs_allow",
        "audit/fs_deny_ungranted",
        "audit/fs_deny_operation",
        "audit/fs_host_error",
        "audit/no_host_call",
        "audit/import",
        "audit/pending_host_call",
        "audit/pending_terminal",
        "audit/sink_failed",
        "audit/queue_tiny_limit",
        "audit/queue_medium_limit",
    ] {
        assert!(cases.iter().any(|c| c.name == name), "{name} が無い");
    }
    let diffs = with_stack(|| audit_diffs(audit_cases()));
    let problems = gate(&diffs, KNOWN_DIFFS, "audit/");
    assert!(
        problems.is_empty(),
        "audit/: 既知の差分一覧と実際の差が一致しない（{} 件）\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// AVT-AT-13: 小さい上限のケースでは queue の上限の yield が実際に起き、その列が tree と一致する
/// （上の gate で差が出ないことに加え、yield が 1 回以上あることを確かめる）。
#[test]
fn avt_at_13_tiny_limit_case_yields_on_both_backends() {
    let case = audit_cases()
        .into_iter()
        .find(|c| c.name == "audit/queue_tiny_limit")
        .expect("case");
    let (tree, vm) = with_stack(move || {
        let clock = fake_clock();
        (
            run_audited_case(&case, tsumugi::Backend::TreeWalk, "tree-y", &clock),
            run_audited_case(&case, tsumugi::Backend::VmExperimental, "vm-y", &clock),
        )
    });
    let yields = |run: &AuditRun| {
        run.envelopes
            .iter()
            .filter(|e| e.contains("Yielded { reason: AuditBackpressure"))
            .count()
    };
    assert!(yields(&tree) >= 10, "tree の yield: {}", yields(&tree));
    assert_eq!(yields(&tree), yields(&vm));
    assert_eq!(tree.envelopes, vm.envelopes);
}

/// VSB2B-AT-04: `audit_slice_fuel` を設定した監査の軸のケースが揃い（gate は上の AVT-AT-15 が
/// `KNOWN_DIFFS` にかける。`Axis::Audit` の項目は 0 件のまま）、公開の VM の監査付き実行でも slice fuel の
/// yield でホストへ制御を返し（TM-005）、列が tree と一致する。
#[test]
fn vsb2b_at_04_slice_fuel_cases_yield_and_match_tree() {
    assert!(KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Audit));
    let cases: Vec<AuditCase> = audit_cases()
        .into_iter()
        .filter(|c| c.slice_fuel.is_some())
        .collect();
    assert_eq!(
        cases.len(),
        SLICE_FUEL_SOURCES.len() * SLICE_FUEL_STEPS.len() * SLICE_FUEL_QUEUE_LIMITS.len()
    );
    // slice fuel 1 で、queue の上限を設定しないケースは、どれも slice fuel の yield が tree・VM で同じ数だけ起きる。
    let one: Vec<AuditCase> = cases
        .into_iter()
        .filter(|c| c.slice_fuel == Some(1) && c.limit.is_none())
        .collect();
    assert_eq!(one.len(), SLICE_FUEL_SOURCES.len());
    let runs = with_stack(move || {
        one.iter()
            .map(|case| {
                let clock = fake_clock();
                (
                    case.name.clone(),
                    run_audited_case(case, tsumugi::Backend::TreeWalk, "tree-s", &clock),
                    run_audited_case(case, tsumugi::Backend::VmExperimental, "vm-s", &clock),
                )
            })
            .collect::<Vec<_>>()
    });
    let slice_yields = |run: &AuditRun| {
        run.envelopes
            .iter()
            .filter(|e| e.contains("Yielded { reason: SliceFuelExhausted"))
            .count()
    };
    for (name, tree, vm) in &runs {
        assert!(
            slice_yields(tree) > 0,
            "{name}: tree の slice fuel の yield"
        );
        assert_eq!(slice_yields(tree), slice_yields(vm), "{name}");
        assert_eq!(tree.envelopes, vm.envelopes, "{name}");
        assert_eq!(tree.outcome, vm.outcome, "{name}");
    }
}

/// `Yielded(AuditBackpressure)` の件数。
fn audit_backpressure_yields(run: &AuditRun) -> usize {
    run.envelopes
        .iter()
        .filter(|e| e.contains("Yielded { reason: AuditBackpressure"))
        .count()
}

/// 比較の除外の前の列にある `HeapBytes` の `BudgetCharged` の (位置, released_delta, charge_count)。
fn raw_heap_charges(run: &AuditRun) -> Vec<(usize, u64, u64)> {
    use tsumugi::{AuditEvent, BudgetResource};
    run.raw
        .iter()
        .enumerate()
        .filter_map(|(i, env)| match env.event {
            AuditEvent::BudgetCharged {
                resource: BudgetResource::HeapBytes,
                released_delta,
                charge_count,
                ..
            } => Some((i, released_delta, charge_count)),
            _ => None,
        })
        .collect()
}

// fix-audit-vm-heap-queue-kd5（HQK-AT-01..04）。HQK-AT-04（非破壊）は、`tests/` の既存の期待値と
// golden fixture を変えずに `cargo test` 全体が緑であること（このファイルの変更は KD-5 の削除と
// ケース・test の追加だけ）で確かめる。

/// HQK-AT-01: 既知の差分一覧に KD-5 が無く、KD-5 の対象だった `audit/queue_medium_limit` が
/// 監査の軸のケースに残ったまま tree と VM で一致する（一覧との完全一致は AVT-AT-15 の gate）。
#[test]
fn hqk_at_01_kd5_removed_and_medium_limit_matches() {
    assert!(
        KNOWN_DIFFS.iter().all(|k| k.id != "KD-5"),
        "既知の差分一覧に KD-5 が残っている"
    );
    assert!(
        KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Audit),
        "監査の軸の既知の差が残っている"
    );
    let case = audit_cases()
        .into_iter()
        .find(|c| c.name == "audit/queue_medium_limit")
        .expect("case");
    let diffs = with_stack(move || audit_diffs(vec![case]));
    assert!(diffs.is_empty(), "audit/queue_medium_limit の差: {diffs:?}");
}

/// HQK-AT-02: 中くらいの上限の (1) 数段階の上限・(2) heap の churn のケースで、
/// `Yielded`/`Resumed(AuditBackpressure)` の位置と数を含む列と outcome が tree と一致し、
/// tree の `Yielded(AuditBackpressure)` が 1 回以上ある。(2) では tree の `HeapBytes` の
/// `BudgetCharged` の `charge_count` が 256 を超える（256 charge で切り出していない）。
#[test]
fn hqk_at_02_medium_limits_match_with_yields() {
    let names: Vec<String> = AUDIT_MEDIUM_LIMITS
        .iter()
        .map(|limit| format!("audit/queue_medium_limit_{limit}"))
        .chain(["audit/queue_medium_heap_churn".to_string()])
        .collect();
    let cases: Vec<AuditCase> = audit_cases()
        .into_iter()
        .filter(|c| names.contains(&c.name))
        .collect();
    assert_eq!(cases.len(), names.len(), "ケースが足りない");
    let runs = with_stack(move || {
        cases
            .iter()
            .map(|case| {
                let clock = fake_clock();
                let tree = run_audited_case(case, tsumugi::Backend::TreeWalk, "tree-h", &clock);
                let vm = run_audited_case(case, tsumugi::Backend::VmExperimental, "vm-h", &clock);
                (case.name.clone(), tree, vm)
            })
            .collect::<Vec<_>>()
    });
    for (name, tree, vm) in &runs {
        assert!(
            audit_backpressure_yields(tree) >= 1,
            "{name}: tree が AuditBackpressure で yield していない"
        );
        assert_eq!(
            audit_backpressure_yields(tree),
            audit_backpressure_yields(vm),
            "{name}: yield の数"
        );
        assert_eq!(tree.envelopes, vm.envelopes, "{name}: envelope 列");
        assert_eq!(tree.outcome, vm.outcome, "{name}: outcome");
    }
    let (_, churn, _) = runs
        .iter()
        .find(|(name, _, _)| name == "audit/queue_medium_heap_churn")
        .expect("churn");
    let heap = raw_heap_charges(churn);
    assert!(
        heap.iter().any(|&(_, _, count)| count > 256),
        "tree の HeapBytes の charge_count が 256 を超えていない: {heap:?}"
    );
}

/// HQK-AT-03（tree の列）: host call の `HostCallStarted` の直前に `HeapBytes` の `BudgetCharged`
/// が無い（host call の開始前の flush で heap のグループを出さない）。
#[test]
fn hqk_at_03_no_heap_charge_right_before_host_call_started() {
    use tsumugi::AuditEvent;
    let names = ["audit/queue_medium_heap_churn", "audit/queue_medium_limit"];
    let cases: Vec<AuditCase> = audit_cases()
        .into_iter()
        .filter(|c| names.contains(&c.name.as_str()))
        .collect();
    let runs = with_stack(move || {
        cases
            .iter()
            .map(|case| {
                let clock = fake_clock();
                let run = run_audited_case(case, tsumugi::Backend::TreeWalk, "tree-s", &clock);
                (case.name.clone(), run)
            })
            .collect::<Vec<_>>()
    });
    for (name, run) in &runs {
        let heap = raw_heap_charges(run);
        assert!(
            !heap.is_empty(),
            "{name}: tree に HeapBytes の event が無い"
        );
        for (i, env) in run.raw.iter().enumerate() {
            if matches!(env.event, AuditEvent::HostCallStarted { .. }) {
                // 直前の BudgetCharged の並び（host call の開始前の flush の出力）に heap が無い。
                let mut j = i;
                while j > 0 && matches!(run.raw[j - 1].event, AuditEvent::BudgetCharged { .. }) {
                    j -= 1;
                    assert!(
                        heap.iter().all(|&(pos, _, _)| pos != j),
                        "{name}: envelope {j} の HeapBytes が HostCallStarted（{i}）の直前にある"
                    );
                }
            }
        }
    }
}

/// HQK-AT-03（tree の列の突合）: flush の時点が変わっても、Terminal より前の列の `HeapBytes` の
/// `released_delta` の合計は変わらない（heap の event は捨てず、yield 前・terminal 前に出るだけ）。
/// 上限を変えて flush の回数が違う run（既定の上限・中くらいの上限の各段階）で合計が一致する。
#[test]
fn hqk_at_03_tree_heap_released_total_is_flush_independent() {
    use tsumugi::AuditEvent;
    let limits: Vec<Option<u64>> = std::iter::once(None)
        .chain(AUDIT_MEDIUM_LIMITS.iter().copied().map(Some))
        .collect();
    let totals = with_stack(move || {
        limits
            .iter()
            .map(|&limit| {
                let case = audit_case(
                    "heap_total",
                    AUDIT_HEAP_CHURN_SOURCE,
                    AuditGrant::ReadWrite,
                    Vec::new(),
                    limit,
                );
                let run =
                    run_audited_case(&case, tsumugi::Backend::TreeWalk, "tree-t", &fake_clock());
                let terminal = run
                    .raw
                    .iter()
                    .position(|env| matches!(env.event, AuditEvent::Terminal { .. }))
                    .expect("Terminal");
                let total: u64 = raw_heap_charges(&run)
                    .iter()
                    .filter(|&&(pos, _, _)| pos < terminal)
                    .map(|&(_, released, _)| released)
                    .sum();
                (limit, total)
            })
            .collect::<Vec<_>>()
    });
    assert!(totals[0].1 > 0, "heap の release が無い: {totals:?}");
    assert!(
        totals.iter().all(|&(_, total)| total == totals[0].1),
        "HeapBytes の released_delta の合計が上限で変わる: {totals:?}"
    );
}

/// VPD-AT-01（監査の軸の自己検査）: わざと差を作った組（tree と VM に違う source を渡す）で、
/// `Axis::Audit` の差を「ケース・軸・tree の値・VM の値」で報告する。
#[test]
fn vpd_at_01_compare_reports_audit_axis() {
    let diffs = with_stack(|| {
        let tree_case = audit_case("probe", "let x = 1\n", AuditGrant::None, Vec::new(), None);
        let vm_case = audit_case(
            "probe",
            "let x = 1\nlet y = 2\n",
            AuditGrant::None,
            Vec::new(),
            None,
        );
        let clock = fake_clock();
        let tree = run_audited_case(&tree_case, tsumugi::Backend::TreeWalk, "probe-t", &clock);
        let vm = run_audited_case(
            &vm_case,
            tsumugi::Backend::VmExperimental,
            "probe-v",
            &clock,
        );
        // 同じ source なら差は出ない。
        let vm_same = run_audited_case(
            &tree_case,
            tsumugi::Backend::VmExperimental,
            "probe-s",
            &clock,
        );
        assert!(compare_audit("same", &tree, &vm_same).is_empty());
        compare_audit("probe", &tree, &vm)
    });
    let diff = diffs.first().expect("Audit の差を報告する");
    assert_eq!(diff.axis, Axis::Audit);
    assert_ne!(diff.tree, diff.vm);
    assert!(diff.tree.starts_with("envelope"), "{diff}");
}

// audit-vm-block-end-boundary（VBE-AT-01・02。VBE-AT-03・04 は `src/embedding.rs` の crate 内の test）。
// VBE-AT-05（非破壊）は、`tests/` の既存の期待値と golden fixture を変えずに `cargo test` 全体が緑で
// あること（このファイルの変更はケースと test の追加だけ）で確かめる。

/// 比較の除外（`HeapBytes` の `BudgetCharged`）を当てた後の列で、`Resumed(AuditBackpressure)` の直後に
/// `Yielded(AuditBackpressure)` が来る対の数。
fn resumed_then_yielded(run: &AuditRun) -> usize {
    run.envelopes
        .windows(2)
        .filter(|w| {
            w[0].contains("Resumed { previous_reason: AuditBackpressure")
                && w[1].contains("Yielded { reason: AuditBackpressure")
        })
        .count()
}

fn vbe_cases(group: &str) -> Vec<AuditCase> {
    let prefix = format!("audit/vbe_{group}_");
    audit_cases()
        .into_iter()
        .filter(|c| c.name.starts_with(&prefix))
        .collect()
}

/// VBE-AT-01: `Resumed` より小さい上限（0・1・64 byte）で block の matrix の source が tree と一致し
/// （`KNOWN_DIFFS` に項目を足さない。一覧との完全一致は AVT-AT-15 の gate）、上限 0 の tree の列には
/// resume の直後の同じ位置で yield する対が 1 つ以上ある。
#[test]
fn vbe_at_01_below_resumed_limits_match_tree() {
    assert!(
        KNOWN_DIFFS.iter().all(|k| k.axis != Axis::Audit),
        "監査の軸の既知の差を足さない"
    );
    let cases = vbe_cases("block");
    assert_eq!(
        cases.len(),
        VBE_BLOCK_SOURCES.len() * AUDIT_BELOW_RESUMED_LIMITS.len()
    );
    let diffs = with_stack(move || audit_diffs(cases));
    assert!(diffs.is_empty(), "VBE-AT-01 の差: {diffs:#?}");
    let zero: Vec<AuditCase> = vbe_cases("block")
        .into_iter()
        .filter(|c| c.limit == Some(0))
        .collect();
    let runs = with_stack(move || {
        zero.iter()
            .map(|case| {
                let clock = fake_clock();
                let run = run_audited_case(case, tsumugi::Backend::TreeWalk, "tree-vbe", &clock);
                (case.name.clone(), run)
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(runs.len(), VBE_BLOCK_SOURCES.len());
    for (name, run) in &runs {
        assert!(
            resumed_then_yielded(run) >= 1,
            "{name}: 上限 0 の tree に Resumed の直後の Yielded が無い（matrix の確かめにならない）\n{:#?}",
            run.envelopes
        );
        assert!(
            run.outcome.contains("Completed"),
            "{name}: 完了する: {}",
            run.outcome
        );
    }
}

/// VBE-AT-02: 式の中のユーザー関数の呼び出し・関数本体の中の block の末尾・callback の中の host call は、
/// `Resumed` より小さい上限でも tree と一致し、関数・callback の中では queue の上限で yield しない。
#[test]
fn vbe_at_02_no_yield_positions_match_tree() {
    let cases = vbe_cases("noyield");
    assert_eq!(
        cases.len(),
        VBE_NO_YIELD_SOURCES.len() * AUDIT_BELOW_RESUMED_LIMITS.len()
    );
    let diffs = with_stack(move || audit_diffs(cases));
    assert!(diffs.is_empty(), "VBE-AT-02 の差: {diffs:#?}");
    // 関数・callback の中の host call のあいだには、queue の上限の yield が入らない。
    let zero: Vec<AuditCase> = vbe_cases("noyield")
        .into_iter()
        .filter(|c| c.limit == Some(0))
        .collect();
    let runs = with_stack(move || {
        zero.iter()
            .map(|case| {
                let clock = fake_clock();
                let run =
                    run_audited_case(case, tsumugi::Backend::VmExperimental, "vm-vbe", &clock);
                (case.name.clone(), run)
            })
            .collect::<Vec<_>>()
    });
    // (ケース, 最初のトップレベル文の中の host call の数): その文の最初の `HostCallStarted` から
    // 最後の `HostCallFinished` までのあいだに、queue の上限の yield が入らない。
    let expected = [
        ("audit/vbe_noyield_expr_calls_0", 2),
        ("audit/vbe_noyield_fn_body_blocks_0", 4),
        ("audit/vbe_noyield_callbacks_0", 2),
    ];
    for (name, calls) in expected {
        let (_, run) = runs.iter().find(|(n, _)| n == name).expect(name);
        let first_started = run
            .envelopes
            .iter()
            .position(|e| e.contains("HostCallStarted"))
            .expect("host call");
        let last_finished = run
            .envelopes
            .iter()
            .enumerate()
            .filter(|(_, e)| e.contains("HostCallFinished"))
            .map(|(i, _)| i)
            .nth(calls - 1)
            .expect("host call");
        assert!(
            run.envelopes[first_started..last_finished]
                .iter()
                .all(|e| !e.contains("Yielded { reason: AuditBackpressure")),
            "{name}: 関数・callback の中では yield しない\n{:#?}",
            run.envelopes
        );
        assert!(run.outcome.contains("Completed"), "{name}: {}", run.outcome);
    }
}

/// BSH-AT-04（vm-parity-binding-slot-heap）: トップレベルの `let`・引数の束縛・関数の本体の直下の `let` のそれぞれで
/// ちょうど上限を超える `max_live_heap_bytes`（engine ごとに、完了する最小の上限から 1 引いた値。どの source も
/// peak がその binding の課金の時点に来る形）を与えると、`BudgetExceeded(HeapBytes)` の種類・行と、終わった後の
/// `live_heap_bytes` の完了した実行との差が tree と一致する。
#[test]
fn bsh_at_04_binding_charge_exceeds_heap_limit() {
    type LimitedRun = fn(&str, u64) -> (Result<(), TsumugiError>, u64);
    fn limited(heap: u64) -> BudgetConfig {
        let mut config = config();
        config.max_live_heap_bytes = heap;
        config
    }
    fn tree_at(source: &str, heap: u64) -> (Result<(), TsumugiError>, u64) {
        let program = parse(source).expect("parse");
        let mut evaluator = Evaluator::with_budget(limited(heap));
        let result = evaluator.run(&program, source.len() as u64).map(|_| ());
        (result, evaluator.budget_usage().live_heap_bytes)
    }
    fn vm_at(source: &str, heap: u64) -> (Result<(), TsumugiError>, u64) {
        let program = parse(source).expect("parse");
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::with_budget(chunk, limited(heap));
        let result = vm.run().map(|_| ());
        (result, vm.budget_usage().live_heap_bytes)
    }
    /// 完了する最小の上限（二分探索）。
    fn min_ok(run: LimitedRun, source: &str) -> u64 {
        let (mut lo, mut hi) = (0u64, 1_000_000u64);
        assert!(run(source, hi).0.is_ok(), "{source}");
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if run(source, mid).0.is_ok() {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    }
    let cases = [
        ("top_level_let", "let a = 1\nlet b = 2\n", 2),
        ("argument", "fn g(p)\n  return p\nend\ng(1)\n", 4),
        ("body_let", "fn g()\n  let q = 1\n  return q\nend\ng()\n", 2),
    ];
    for (name, source, line) in cases {
        let outcome = with_stack(move || {
            let observe = |run: LimitedRun| {
                let ok = min_ok(run, source);
                let (_, ok_live) = run(source, ok);
                let (result, live) = run(source, ok - 1);
                let error = result.expect_err("上限の 1 下では失敗する");
                (
                    error.kind(),
                    error.line(),
                    i128::from(live) - i128::from(ok_live),
                )
            };
            (observe(tree_at), observe(vm_at))
        });
        let (tree, vm) = outcome;
        assert_eq!(tree.0, Some(tsumugi::error::ErrorKind::HeapLimit), "{name}");
        assert_eq!(tree.1, line, "{name}: tree の行");
        assert_eq!(tree, vm, "{name}: (種類, 行, live の差)");
    }
}

// -----------------------------------------------------------------------------
// fix-vm-heap-scope-charge-cost（HSC-AT-01）
// -----------------------------------------------------------------------------
// HSC-AT-02 は `src/vm.rs` の `heap_scope_charge_cost_tests`。HSC-AT-03（テストを緩めていない）・
// HSC-AT-04（命令数）・HSC-AT-05（計装ビルドの時間）は test にせず、spec の小節の「時間の測り方」の
// 手順で確かめた結果を実装 PR 本文と小節の後の「実装の結果」に残す（壁時計の assert は CI を揺らすため）。

/// HSC-AT-01 の source（名前, source）。どれも fuel の上限で止まる。本体が空の `while`・本体に `let` の
/// ある `while`・`for`・`try` の中の `while`。
const HEAP_COST_SOURCES: &[(&str, &str)] = &[
    ("empty_while", "while true\nend\n"),
    (
        "let_while",
        "let i = 0\nwhile true\n  let a = i\n  i = i + 1\nend\n",
    ),
    (
        "for",
        "let xs = [1, 2, 3]\nwhile true\n  for x in xs\n    let a = x\n  end\nend\n",
    ),
    (
        "try_while",
        "try\n  while true\n  end\ncatch e\n  print(\"caught\")\nend\nprint(\"after\")\n",
    ),
];

/// HSC-AT-01 の fuel の上限（止まる点を変えて 2 通り）。
const HEAP_COST_FUELS: [u64; 2] = [5000, 5003];

/// HSC-AT-01: fuel の上限で止まる 4 つの source を埋め込み API の context で流すケース。
fn heap_cost_cases() -> Vec<Case> {
    HEAP_COST_SOURCES
        .iter()
        .flat_map(|&(name, source)| {
            HEAP_COST_FUELS.iter().map(move |&fuel| Case {
                name: format!("heapcost/{name}/{fuel}"),
                mode: Mode::Context(ContextSetup::Fuel { input: 0, fuel }),
                inputs: vec![source.to_string()],
                baseline: None,
            })
        })
        .collect()
}

/// HSC-AT-01: 同じ 4 つの source を監査付きで流すケース（fuel の上限 3000）。
fn heap_cost_audit_cases() -> Vec<AuditCase> {
    HEAP_COST_SOURCES
        .iter()
        .map(|&(name, source)| AuditCase {
            fuel: Some(3000),
            ..audit_case(
                &format!("heap_cost_{name}"),
                source,
                AuditGrant::None,
                Vec::new(),
                None,
            )
        })
        .collect()
}

/// VM の raw の envelope 列の中の `BudgetCharged { resource: HeapBytes }` の (列の中の位置,
/// charge_count, released_delta, usage_after, peak_after)。
fn heap_charged_in_raw(raw: &[tsumugi::AuditEnvelope]) -> Vec<[u64; 5]> {
    use tsumugi::{AuditEvent, BudgetResource};
    raw.iter()
        .enumerate()
        .filter_map(|(i, env)| match env.event {
            AuditEvent::BudgetCharged {
                resource: BudgetResource::HeapBytes,
                charge_count,
                released_delta,
                usage_after,
                peak_after,
                ..
            } => Some([
                i as u64,
                charge_count,
                released_delta,
                usage_after,
                peak_after.unwrap_or(u64::MAX),
            ]),
            _ => None,
        })
        .collect()
}

/// HSC-AT-01 の VM の raw 列の `HeapBytes` の期待値（実装の前の main `aaa9d63` で同じケースを流した値。
/// ケースの名前, raw 列の件数, `heap_charged_in_raw` の値）。
///
/// vm-parity-binding-slot-heap で、VM もトップレベルの binding の cell（§5.1 の 32）を `RegisterGlobal` で
/// 課金するようになったので、その分だけ更新した（決定記録 Q3=A）。`let_while` の `i` と `for` の `xs` の
/// 1 つずつで、charge_count +1、peak_after +32。fuel で止まった context の入力は rollback され、作った
/// binding の 32 が戻るので released_delta +32、usage_after は変わらない（更新前は `let_while` が
/// `[12, 500, 32000, 816, 944]`、`for` が `[11, 1496, 100576, 1544, 1832]`）。トップレベルの binding を
/// 持たない `empty_while`・`try_while` は変わらない。
///
/// vm-parity-binding-journal-heap で、VM も context の journal を張っている間、トップレベルの binding の
/// rollback journal entry（§5.1 の 48）を `RegisterGlobal` で課金するようになったので（tree の `Env::set` と同じ）、
/// その分だけ更新した。`let_while` の `i` と `for` の `xs` の entry は submission の終わりまで持つので、
/// usage_after と peak_after が +48（更新前は `let_while` が `[12, 501, 32032, 816, 976]`、`for` が
/// `[11, 1497, 100608, 1544, 1864]`）。tree との比較（`comparable_audit`）はこの更新の前後とも一致する。
///
/// fix-heap-charge-audit-notify で、heap の確保（`charge_heap`・`new_via_handle`）と `Tracked` の `Drop` の解放、
/// rollback の付け直しも `HeapBytes` の `BudgetCharged` に通知するようになったので、charge_count・released_delta・
/// usage_after を更新した（位置・件数・peak_after は変わらない）。charge_count は確保の通知の分だけ増え、
/// released_delta は rollback で cell・journal entry が drop されるときの解放の分だけ増え（`let_while` +96、
/// `for` +264）、usage_after は最後の通知の時点の live（Terminal の live）になった（更新前は `empty_while` が
/// `[9, 999, 95904, 304, 400]`、`let_while` が `[12, 501, 32032, 864, 1024]`、`for` が
/// `[11, 1497, 100608, 1592, 1912]`、`try_while` が `[9, 1000, 96000, 928, 1120]`）。
///
/// fuel-bulk-charge-c（版 5）で、Link フェーズが source の `ceil(bytes / 64)` と AST node の fuel を先に払うので、
/// fuel の上限で止まるまでの反復が減り、usage_after（`HeapBytes` の通知の時点の live）の位置が前へずれた
/// （件数・peak_after・released_delta は変わらない。更新前は `empty_while` が `[9, 1999, 95904, 304, 400]`、
/// `let_while` が `[12, 1007, 32128, 768, 1024]`、`for` が `[11, 3006, 100872, 1328, 1912]`、`try_while` が
/// `[9, 2001, 96000, 928, 1120]`）。tree との比較（`comparable_audit`）はこの更新の前後とも一致する。
const HEAP_COST_VM_RAW: &[(&str, usize, &[[u64; 5]])] = &[
    (
        "audit/heap_cost_empty_while",
        13,
        &[[9, 1997, 95808, 304, 400]],
    ),
    (
        "audit/heap_cost_let_while",
        16,
        &[[12, 1003, 32000, 768, 1024]],
    ),
    ("audit/heap_cost_for", 15, &[[11, 2994, 100424, 1328, 1912]]),
    (
        "audit/heap_cost_try_while",
        13,
        &[[9, 1993, 95616, 928, 1120]],
    ),
];

/// HSC-AT-01（fix-vm-heap-scope-charge-cost）: fuel の上限で止まる本体が空の `while`・本体に `let` のある
/// `while`・`for`・`try` の中の `while` が、全軸で tree と VM で一致する。監査付きでも、`comparable_audit`
/// で比べて一致し、VM の raw 列の `HeapBytes` の 4 つの field と位置が実装の前の main の値と一致する。
#[test]
fn hsc_at_01_heap_scope_cost_cases_match() {
    assert!(KNOWN_DIFFS.is_empty());
    assert_gate("heapcost/", heap_cost_cases);
    let diffs = with_stack(|| audit_diffs(heap_cost_audit_cases()));
    let problems = gate(&diffs, KNOWN_DIFFS, "audit/heap_cost_");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let observed = with_stack(|| {
        heap_cost_audit_cases()
            .iter()
            .map(|case| {
                let clock = fake_clock();
                let vm = run_audited_case(case, tsumugi::Backend::VmExperimental, "vm-raw", &clock);
                (
                    case.name.clone(),
                    vm.raw.len(),
                    heap_charged_in_raw(&vm.raw),
                )
            })
            .collect::<Vec<_>>()
    });
    if std::env::var_os("HSC_PRINT").is_some() {
        for (name, len, heap) in &observed {
            println!("    (\"{name}\", {len}, &{heap:?}),");
        }
    }
    let expected: Vec<(String, usize, Vec<[u64; 5]>)> = HEAP_COST_VM_RAW
        .iter()
        .map(|(name, len, heap)| (name.to_string(), *len, heap.to_vec()))
        .collect();
    assert_eq!(observed, expected);
}

/// 入れ子の深さ `depth`、最も内側の本体が `names` 個の名前を参照する source（BJH-AT-06。設計時点の事実の形）。
fn bjh_nested_source(depth: usize, names: usize) -> String {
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

/// BJH-AT-06 (2) の `ExecutionContext` の経路（vm-parity-binding-journal-heap、needs-design issue #633 の Q1=A）:
/// `Mode::Context(Plain)` に当たる `Engine::run` で、`max_live_heap_bytes` を D = 64・N = 500 の source の chunk の
/// 課金（列の要素 34,016 × 16 を含む）より小さくすると、実行の前（compile の途中の上限か adopt。どちらも
/// `ExecutionPhase::Compile`）に `BudgetExceeded(HeapBytes)` で終わる（文を 1 つも実行せず fuel を使わない）。
#[test]
fn bjh_at_06_context_compile_stops_on_capture_name_entries() {
    let source = bjh_nested_source(64, 500);
    for heap in [200_000u64, 500_000] {
        let steps = match run_vm(
            Mode::Context(ContextSetup::Heap { heap }),
            std::slice::from_ref(&source),
        ) {
            Run::Steps(steps) => steps,
            Run::NoRoute(reason) => panic!("経路なし: {reason}"),
        };
        let step = &steps[0];
        let error = step.result.as_ref().expect_err("上限で止まる");
        assert_eq!(
            error.kind(),
            Some(tsumugi::error::ErrorKind::HeapLimit),
            "heap = {heap}: {error:?}"
        );
        // 文を 1 つも実行しない: fuel は Link フェーズの source の `ceil(bytes / 64)` と AST node（版 5、
        // fuel-bulk-charge-c。`fn` 64・`return` 1・List 1・名前 500）だけ。
        let link_fuel = (source.len() as u64).div_ceil(64) + (64 + 1 + 1 + 500);
        assert_eq!(
            step.usage.committed.fuel, link_fuel,
            "heap = {heap}: 実行の前に止まる"
        );
    }
    // 上限が十分なら通る。
    match run_vm(
        Mode::Context(ContextSetup::Heap { heap: 4_000_000 }),
        std::slice::from_ref(&source),
    ) {
        Run::Steps(steps) => assert!(steps[0].result.is_ok(), "{:?}", steps[0].result),
        Run::NoRoute(reason) => panic!("経路なし: {reason}"),
    }
}

/// BJH-AT-06 (3)（vm-parity-binding-journal-heap、needs-design issue #633 の Q2=A・Q3=A）: 列の長い関数（本体が
/// 200 個の名前を参照する closure を返す `mk`）を前の入力で定義し、次の入力でその関数の中で作る closure を List に
/// 溜め続ける入力が、`Mode::Repl`・`Mode::Context(Plain)` で `max_live_heap_bytes` の `BudgetExceeded(HeapBytes)` で
/// 止まる。closure 1 つあたりの live の増分は、journal を張る `Mode::Repl`・`Mode::Context(Plain)` では
/// `vm_function(0) + 16 × 200`（捕捉した名前 k = 200）を含み、journal を張らない `Mode::Single` の増分との差は
/// ちょうど `16 × 200` である（`Mode::Single` では集合を作らず `16 × k` が入らない）。
#[test]
fn bjh_at_06_closure_capture_sets_are_charged_and_bounded() {
    const K: u64 = 200;
    let mut defs = String::new();
    let mut items = Vec::new();
    for i in 0..K {
        defs.push_str(&format!("let v{i} = {i}\n"));
        items.push(format!("v{i}"));
    }
    defs.push_str(&format!(
        "fn mk()\n  return fn()\n    return [{}]\n  end\nend\n",
        items.join(", ")
    ));
    let fill = |n: &str| {
        format!("let acc = []\nlet i = 0\nwhile i < {n}\n  push(acc, mk())\n  i = i + 1\nend\n")
    };
    let live_after = |mode: Mode, n: u64| -> u64 {
        let inputs: Vec<String> = match mode {
            Mode::Single => vec![format!("{defs}{}", fill(&n.to_string()))],
            _ => vec![defs.clone(), fill(&n.to_string())],
        };
        let steps = match run_vm(mode, &inputs) {
            Run::Steps(steps) => steps,
            Run::NoRoute(reason) => panic!("経路なし: {reason}"),
        };
        let last = steps.last().expect("step");
        assert!(last.result.is_ok(), "{:?}", last.result);
        last.usage.live_heap_bytes
    };
    let per_closure = |mode: Mode| live_after(mode, 4) - live_after(mode, 3);
    let single = per_closure(Mode::Single);
    let repl = per_closure(Mode::Repl);
    let context = per_closure(Mode::Context(ContextSetup::Plain));
    let header = 48 + 16 * K; // vm_function(0) + 16 × k
    assert!(
        single >= 48,
        "Mode::Single の増分 {single} は header の 48 を含む"
    );
    assert_eq!(
        repl - single,
        16 * K,
        "Mode::Repl の増分 {repl}・Mode::Single {single}"
    );
    assert_eq!(context - single, 16 * K, "Mode::Context の増分 {context}");
    assert!(repl >= header && context >= header);
    // 溜め続けると max_live_heap_bytes で止まる。
    let forever = fill("1000000000");
    let inputs = vec![defs.clone(), forever];
    let heap = 400_000;
    let repl_steps = run_repl_heap_limited(true, &inputs, heap);
    let context_steps = match run_vm(Mode::Context(ContextSetup::Heap { heap }), &inputs) {
        Run::Steps(steps) => steps,
        Run::NoRoute(reason) => panic!("経路なし: {reason}"),
    };
    for (label, steps) in [("repl", repl_steps), ("context", context_steps)] {
        assert!(steps[0].result.is_ok(), "{label}: 定義は通る");
        let error = steps[1].result.as_ref().expect_err("上限で止まる");
        assert_eq!(
            error.kind(),
            Some(tsumugi::error::ErrorKind::HeapLimit),
            "{label}: {error:?}"
        );
        assert!(steps[1].usage.peak_heap_bytes <= heap, "{label}");
    }
}

/// LMG-AT-05: `list_dir_*` のケースが狙いの出力を出している（両 engine で一致するだけでなく、
/// 全部が同じ error で一致している、という空振りを防ぐ）。
#[test]
fn lmg_at_05_list_dir_cases_observe_intended_outputs() {
    let expected = [
        ("list_dir_list_only", "sandbox\n"),
        ("list_dir_both", "a\nb\nc\n"),
        ("list_dir_invalid_empty", "host\n"),
        ("list_dir_invalid_dot", "host\n"),
        ("list_dir_invalid_dotdot", "host\n"),
        ("list_dir_invalid_slash", "host\n"),
        ("list_dir_invalid_traversal", "host\n"),
        (
            "list_dir_odd_names",
            "...\n.hidden\na..b\na:b\na\\b\n日本語\n",
        ),
    ];
    let cases = context_cases();
    for (name, output) in expected {
        let case = cases
            .iter()
            .find(|c| c.name == format!("context/{name}"))
            .unwrap_or_else(|| panic!("{name} が無い"));
        for run in [
            with_stack({
                let (mode, inputs) = (case.mode, case.inputs.clone());
                move || run_tree(mode, &inputs)
            }),
            with_stack({
                let (mode, inputs) = (case.mode, case.inputs.clone());
                move || run_vm(mode, &inputs)
            }),
        ] {
            match run {
                Run::Steps(steps) => {
                    assert!(steps[0].result.is_ok(), "{name}: {:?}", steps[0].result);
                    assert_eq!(String::from_utf8_lossy(&steps[0].output), output, "{name}");
                }
                Run::NoRoute(reason) => panic!("{name}: 経路なし {reason}"),
            }
        }
    }
}

/// audit-sink-required ASR-AT-04: sink を設定しない `EngineBuilder::build` は、tree（`TreeWalk`）と
/// VM（`VmExperimental`、許可あり）で同じ `ConfigError::AuditSinkRequired` になる（差分テストの 1 件）。
/// 差分の比較の engine の組み立ては sink あり（`SyncAuditSink`）にしてあり、既知の差分一覧
/// （`KNOWN_DIFFS`）は空のまま増えない（`vpd_at_02_matrix_matches_known_diffs` ほか）。
#[test]
fn asr_at_04_build_without_sink_is_rejected_identically_on_both_backends() {
    let build = |backend: tsumugi::Backend| {
        tsumugi::EmbeddingEngine::builder()
            .config(tsumugi::EngineConfig {
                backend,
                language_revision: tsumugi::LanguageRevision::CURRENT,
                audit_sink: None,
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .build()
            .err()
    };
    let tree = build(tsumugi::Backend::TreeWalk);
    let vm = build(tsumugi::Backend::VmExperimental);
    assert_eq!(
        tree, vm,
        "sink 未設定の build の結果が tree と VM で分かれた"
    );
    assert_eq!(tree, Some(tsumugi::ConfigError::AuditSinkRequired));
}

/// FBCc-AT-04（fuel-bulk-charge-c）: import を含む script の source と AST node の課金を、tree（`Engine::run`）と
/// VM（`src/main.rs` の `execute_vm_with_path` を写したハーネス。`expand_for_cli` が返す root の program を
/// `Vm::charge_link_graph` に渡す）で通し、両 engine の usage（fuel を含む）が一致して、期待する fuel は import 文の
/// node を含む数え方（root と新しく展開した module の parse 済みの program の node 数の和）になる。ハーネスの写しの
/// 取り違え（linked program を渡す）は、import 文の数だけ VM の fuel が小さくなってここで落ちる。
#[test]
fn fbcc_at_04_import_graph_fuel_matches() {
    let setup = LinkedSetup {
        stem: "fbcc_at_04_import",
        profile: Profile::Import,
    };
    let source = "import \"import_lib.tsg\"\nprint(\"ok\")\n";
    let (tree, vm) = with_stack(move || {
        let inputs = vec![source.to_string()];
        (
            run_tree(Mode::Linked(setup), &inputs),
            run_vm(Mode::Linked(setup), &inputs),
        )
    });
    let fuel_of = |run: &Run| match run {
        Run::Steps(steps) => {
            assert_eq!(steps[0].result, Ok(()));
            steps[0].usage.committed.fuel
        }
        Run::NoRoute(reason) => panic!("経路なし: {reason}"),
    };
    let module = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_lib.tsg"),
    )
    .expect("fixture");
    // source: root と module の `ceil(bytes / 64)`。
    let source_fuel = (source.len() as u64).div_ceil(64) + (module.len() as u64).div_ceil(64);
    // AST node（import 文を含む）: root 5（import 1・式文 1・call 1・`print` 1・"ok" 1）、module 12（`add` 5・`greet` 5・
    // `let LIB_VERSION = 1` 2）。linked program（import 文を含まない）なら 16。
    let ast_fuel = 5 + 12;
    // 実行: module の `fn` 文 1 × 2 と `let` 3、root の `print("ok")` 20（文 1・call 式 1・invocation 5・引数 1・
    // host call attempt 10・literal の copy 1・出力の payload 1）。
    let exec_fuel = 1 + 1 + 3 + 20;
    let expected = source_fuel + ast_fuel + exec_fuel;
    assert_eq!(fuel_of(&tree), expected, "tree");
    assert_eq!(fuel_of(&vm), expected, "vm");
    assert!(compare("fbcc_at_04", &tree, &vm, None).is_empty());
}

/// FBCb2-AT-03: `input()`・`args()` の結果の copy は heap の軸に載らない。`string_allocations`・`string_bytes`・`peak_heap_bytes` は
/// 版 5（10c606b）で同じ script を流して測った値のまま（tree・VM の順）。
#[test]
fn fbcb2_at_03_untracked_copy_leaves_heap_axes_input_args() {
    let cases: [(&str, Mode, &str, u64, u64); 2] = [
        (
            "input",
            Mode::Context(ContextSetup::Stdin),
            "let a = input()\nlet b = input()\nlet c = input()\nprint(len(a))\nprint(len(b))\nprint(c)\n",
            1946,
            2336,
        ),
        (
            "args",
            Mode::Context(ContextSetup::Arguments { input: 0 }),
            "let a = args()\nprint(len(a))\nprint(a[1])\n",
            1212,
            1288,
        ),
    ];
    for (name, mode, src, tree_peak, vm_peak) in cases {
        let inputs = vec![src.to_string()];
        for (engine, run, peak) in [
            ("tree", run_tree(mode, &inputs), tree_peak),
            ("vm", run_vm(mode, &inputs), vm_peak),
        ] {
            let Run::Steps(steps) = run else {
                panic!("[{engine}] {name}: no route");
            };
            assert!(steps[0].result.is_ok(), "[{engine}] {name}");
            let usage = &steps[0].usage;
            assert_eq!(usage.committed.string_allocations, 0, "[{engine}] {name}");
            assert_eq!(usage.committed.string_bytes, 0, "[{engine}] {name}");
            assert_eq!(
                usage.peak_heap_bytes, peak,
                "[{engine}] {name}: peak_heap_bytes"
            );
        }
    }
}

/// CPB-AT-05（compile-parse-budget）: compile は backend に依らない共有の入口。`TreeWalk` と
/// `VmExperimental` の engine で同じ source・同じ budget を compile し、成功する上限と超える上限
/// （`SingleSourceBytes` と `Fuel`）で `CompileErrors`（code と `safe_message`）が一致する。
#[test]
fn cpb_at_05_compile_budget_matches_on_both_backends() {
    let build = |backend: tsumugi::Backend| {
        tsumugi::EmbeddingEngine::builder()
            .config(tsumugi::EngineConfig {
                backend,
                language_revision: tsumugi::LanguageRevision::CURRENT,
                audit_sink: Some(Arc::new(tsumugi::SyncAuditSink::new())),
                audit_slice_fuel: None,
            })
            .allow_experimental_backend(true)
            .build()
            .expect("engine")
    };
    let tree = build(tsumugi::Backend::TreeWalk);
    let vm = build(tsumugi::Backend::VmExperimental);
    let source = "let x = 1\nlet y = 2\n";
    let nodes = 4u64; // let 2・値 2
    let fuel = (source.len() as u64).div_ceil(64) + nodes;
    let run = |engine: &tsumugi::EmbeddingEngine, edit: &dyn Fn(&mut BudgetConfig)| {
        let mut budget = BudgetConfig::for_legacy(tsumugi::budget::DEFAULT_TOTAL_FUEL, 1_000_000);
        edit(&mut budget);
        engine
            .compile(
                tsumugi::Source::new(tsumugi::SourceId::new("main").expect("id"), source),
                &tsumugi::CompileOptions {
                    budget,
                    ..tsumugi::CompileOptions::default()
                },
            )
            .map(|_| ())
    };
    type Edit<'a> = &'a dyn Fn(&mut BudgetConfig);
    let cases: [(&str, bool, Edit); 4] = [
        ("single_source_bytes 長さ", true, &|b| {
            b.max_single_source_bytes = source.len() as u64
        }),
        ("single_source_bytes 長さ − 1", false, &|b| {
            b.max_single_source_bytes = source.len() as u64 - 1
        }),
        ("fuel 最小", true, &|b| b.total_fuel = fuel),
        ("fuel 最小 − 1", false, &|b| b.total_fuel = fuel - 1),
    ];
    for (label, succeeds, edit) in cases {
        let (t, v) = (run(&tree, edit), run(&vm, edit));
        assert_eq!(t.is_ok(), succeeds, "[{label}] tree");
        assert_eq!(t, v, "[{label}] code と safe_message が tree と VM で違う");
    }
}

// FHB-AT-04: same safe CLI inputs, including operations on the mount itself.
#[cfg(unix)]
#[test]
fn fhb_at_04_safe_cli() {
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        process::Command,
    };
    let dir = fresh_dir("fhb_safe");
    let script = dir.join("case.tsg");
    let root = dir.join("root");
    fs::create_dir(&root).unwrap();
    let check = |case: &str, path: &std::path::Path, ops: &[(&str, &str)]| {
        let mut source = String::new();
        let mut expected = String::new();
        for (expr, want) in ops {
            source.push_str(&format!(
                "try\n print({expr})\ncatch e\n print(e[\"type\"])\nend\n"
            ));
            expected.push_str(want);
            expected.push('\n');
        }
        fs::write(&script, source).unwrap();
        for vm in [false, true] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsumugi"));
            if vm {
                cmd.arg("--vm");
            }
            let out = cmd
                .args([
                    "--fs-root",
                    &format!("r={}", path.display()),
                    "--fs-op",
                    "r=read,write,create,delete,metadata,list",
                ])
                .arg(&script)
                .output()
                .unwrap();
            assert!(out.status.success(), "fhb/{case} vm={vm}");
            assert_eq!(
                String::from_utf8(out.stdout).unwrap(),
                expected,
                "fhb/{case} vm={vm}"
            );
        }
    };
    let alias = dir.join("alias");
    symlink(&root, &alias).unwrap();
    check(
        "alias",
        &alias,
        &[(r#"list_dir("@r")"#, "[]"), (r#"remove("@r")"#, "host")],
    );
    check(
        "empty",
        &root,
        &[
            (r#"remove_dir("@r")"#, "host"),
            (r#"rename("@r", "@r")"#, "host"),
        ],
    );
    assert!(alias.is_symlink() && root.is_dir());
    let file = dir.join("file");
    fs::write(&file, "keep").unwrap();
    check(
        "file",
        &file,
        &[
            (r#"path_exists("@r")"#, "false"),
            (r#"is_file("@r")"#, "false"),
            (r#"file_size("@r")"#, "host"),
            (r#"read_file("@r")"#, "host"),
            (r#"read_lines("@r")"#, "host"),
            (r#"write_file("@r", "x")"#, "host"),
            (r#"append_file("@r", "x")"#, "host"),
            (r#"remove("@r")"#, "host"),
        ],
    );
    assert_eq!(fs::read(&file).unwrap(), b"keep");
    let missing = dir.join("missing");
    check(
        "missing",
        &missing,
        &[
            (r#"path_exists("@r")"#, "false"),
            (r#"mkdir("@r")"#, "host"),
            (r#"write_file("@r", "x")"#, "host"),
            (r#"append_file("@r", "x")"#, "host"),
        ],
    );
    assert!(!missing.exists());
    if cfg!(any(target_os = "linux", target_os = "macos"))
        && std::env::var_os("USER").as_deref() != Some(std::ffi::OsStr::new("root"))
    {
        for mode in [0o444, 0o000] {
            fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
            let exists = if cfg!(target_os = "linux") {
                "true"
            } else {
                "false"
            };
            let size = fs::metadata(&root).unwrap().len().to_string();
            check(
                "no_search",
                &root,
                &[
                    (r#"path_exists("@r")"#, exists),
                    (r#"is_dir("@r")"#, exists),
                    (
                        r#"file_size("@r")"#,
                        if cfg!(target_os = "linux") {
                            &size
                        } else {
                            "host"
                        },
                    ),
                    (r#"list_dir("@r")"#, "host"),
                ],
            );
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    fs::write(root.join("f"), "inside").unwrap();
    fs::create_dir(root.join("d")).unwrap();
    for name in ["f", "d"] {
        let link = root.join("link");
        symlink(root.join(name), &link).unwrap();
        check(
            "metadata",
            &root,
            &[
                (r#"path_exists("@r/link")"#, "false"),
                (r#"is_file("@r/link")"#, "false"),
                (r#"is_dir("@r/link")"#, "false"),
                (r#"file_size("@r/link")"#, "host"),
            ],
        );
        fs::remove_file(link).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn fhb_at_04_recursive_delete() {
    with_stack(|| {
        let mut case = audit_case(
            "root_delete",
            "write_file(\"@data/keep\", \"ok\")\nremove_tree(\"@data\")\n",
            AuditGrant::Full,
            vec![],
            None,
        );
        case.name = "fhb/root_delete".into();
        let clock = fake_clock();
        let tree = run_audited_case(&case, tsumugi::Backend::TreeWalk, "tree", &clock);
        let vm = run_audited_case(&case, tsumugi::Backend::VmExperimental, "vm", &clock);
        assert!(compare_audit(&case.name, &tree, &vm).is_empty());
        // Debug 文字列は `host_calls` などの field 名を含むので、error の code まで照合する。
        assert!(
            tree.outcome
                .starts_with("Outcome(RuntimeError { error: ExecutionError { code: Host,"),
            "{}",
            tree.outcome
        );
    });
}

#[path = "support/audit_prefix.rs"]
mod audit_prefix;

/// HCR-AT-04 (a)(b)（audit-handle-close-reserve）: 開いた call が無いまま 3 event を続けて積む fs・context の
/// 経路は、閉じる event の予約を journal に置いても、監査の event 数が尽きる境界が変わらない。
/// tree と VM で列と outcome が一致する。
#[test]
fn hcr_at_04_contiguous_fs_and_context_triples_keep_budget_boundary() {
    use audit_prefix::{assert_triples_contiguous, cut_prefix, kinds};
    with_stack(|| {
        let case = |max_events: Option<u64>, context: bool| {
            let (name, source, grant) = if context {
                ("hcr_ctx", AUDIT_CTX_ALLOW_SOURCE, AuditGrant::None)
            } else {
                ("hcr_fs", AUDIT_FS_SOURCE, AuditGrant::ReadWrite)
            };
            AuditCase {
                context,
                max_events,
                ..audit_case(name, source, grant, Vec::new(), None)
            }
        };
        for context in [false, true] {
            let clock = fake_clock();
            let run = |max_events, backend, tag| {
                run_audited_case(&case(max_events, context), backend, tag, &clock)
            };
            let full = kinds(&run(None, tsumugi::Backend::TreeWalk, "tree").raw);
            assert_eq!(full.last(), Some(&"Terminal"));
            let first = full
                .iter()
                .position(|kind| *kind == "HostCallStarted")
                .expect("triple がある");
            let mut completed = 0;
            // 最初の triple が 3 件とも入る最小の値は first + 4（Terminal の予約を含む）。
            for max_events in (first as u64 + 1)..=(full.len() as u64 + 1) {
                let tree = run(Some(max_events), tsumugi::Backend::TreeWalk, "tree");
                let vm = run(Some(max_events), tsumugi::Backend::VmExperimental, "vm");
                let got = kinds(&tree.raw);
                assert_triples_contiguous(&got);
                assert_eq!(got, kinds(&vm.raw), "max_events {max_events}");
                assert_eq!(tree.outcome, vm.outcome, "max_events {max_events}");
                match cut_prefix(&full, max_events) {
                    Some(expected) => {
                        assert_eq!(got, expected, "max_events {max_events}");
                        assert!(tree.outcome.contains("BudgetExceeded"), "{}", tree.outcome);
                    }
                    None => {
                        assert_eq!(got, full, "max_events {max_events}");
                        assert!(tree.outcome.starts_with("Outcome(Completed"));
                        completed += 1;
                    }
                }
            }
            assert_eq!(completed, 2, "正常に終わる値まで流した");
        }
    });
}
