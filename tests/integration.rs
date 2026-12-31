//! 統合テスト: .tsg ファイルを実行して期待出力と比較するゴールデンテスト
//!
//! ツリーウォーク版（デフォルト）と VM 版（--vm）の両方で同じ fixture を回し、
//! 両実行方式で同じ言語仕様を満たすことを保証する。
//!
//! ハーネスの規約:
//! - fixture は `fixture_tests!` に1行宣言すると tree/VM 両方のテストが生成される。
//!   `fixture_declarations_match_directory` がディレクトリとの整合を検査するため、
//!   宣言漏れの fixture は残らない。
//! - 判定は完全一致。正常系は stdout（stderrは空）、エラー系は stderr と stdout の
//!   両方を検証する。OS依存の文字列だけ期待ファイル側で `{*}` に逃がせる。
//! - engine間に差が残る箇所は、期待ファイルを `<name>.<ext>.vm` で上書きして明示する
//!   （`<name>.expected.vm` / `<name>.expected_err.vm`）。`.vm` が無ければ共通の
//!   期待ファイルを使うため、差がある fixture だけが `.vm` を持つ。
//! - 子プロセスは必ず制限時間付きで待つ。ハングはテスト失敗として検出する。
//! - ファイルを触る fixture には実行ごとに専用の一時ディレクトリを渡す
//!   （`TSG_TEST_DIR`）。固定パスを共有しないため並列・連続実行で競合しない。

use std::path::Path;
use std::process::Command;

#[path = "support/asr_at_03.rs"]
mod asr_at_03_fixture;
#[path = "support/cli_fixture.rs"]
mod cli_fixture;

use cli_fixture::{
    DEFAULT_TIMEOUT, fixture_envs, fixture_has_import, fixture_needs_legacy, fixture_timeout,
    stderr_without_vm_warning, wait_with_timeout,
};

/// テストバイナリのパスを取得（Cargo が提供する環境変数を使用）
fn tsumugi_bin() -> &'static str {
    env!("CARGO_BIN_EXE_tsumugi")
}

fn fixtures_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// fixture の判定方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixtureKind {
    /// 終了コード0・stderr空・stdoutが `.expected` と完全一致
    Golden,
    /// 終了コード非0・stderrが `.expected_err` と完全一致・stdoutが `.expected_out`（既定は空）と一致
    Error,
}

/// テスト専用の一時ディレクトリ。tree/VM・テストごとに別パスを使い、
/// 並列実行や連続実行で同じパスを共有しないようにする。
struct TestDir {
    path: std::path::PathBuf,
}

impl TestDir {
    fn new(label: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);

        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tsumugi-it-{}-{}-{}",
            label,
            std::process::id(),
            unique
        ));
        std::fs::remove_dir_all(&path).ok();
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("一時ディレクトリの作成に失敗 {path:?}: {error}"));
        Self { path }
    }

    fn as_str(&self) -> &str {
        self.path
            .to_str()
            .expect("一時ディレクトリのパスがUTF-8ではありません")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).ok();
    }
}

/// 期待ファイルを読む。`<name>.<ext>.vm` があれば VM 版だけそちらを優先する
/// （engine間で意図的に差が残っている箇所を明示するため）。
fn read_expected(name: &str, ext: &str, use_vm: bool) -> Option<String> {
    let dir = fixtures_dir();
    if use_vm {
        let vm_specific = dir.join(format!("{}.{}.vm", name, ext));
        if vm_specific.exists() {
            return Some(normalize(
                &std::fs::read_to_string(&vm_specific)
                    .unwrap_or_else(|e| panic!("期待ファイルが読めません {vm_specific:?}: {e}")),
            ));
        }
    }
    let shared = dir.join(format!("{}.{}", name, ext));
    if !shared.exists() {
        return None;
    }
    Some(normalize(&std::fs::read_to_string(&shared).unwrap_or_else(
        |e| panic!("期待ファイルが読めません {shared:?}: {e}"),
    )))
}

/// 改行を LF に揃え、末尾の空白を落とす
fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end().to_string()
}

/// `tsumugi --help` / usage error 末尾の usage 本文（cli-capability-flags §7.1 の golden。
/// バイナリ crate の `USAGE` は統合テストから参照できないため、同じ本文を置く）。
const USAGE_TEXT: &str = "\
使い方: tsumugi [オプション] [スクリプト [引数...]]

オプション:
  --vm                        experimental なバイトコード VM で実行する
  --profile safe|legacy       capability profile を選ぶ（既定: safe）
  --allow-env KEY             環境変数 KEY を公開する（複数指定可）
  --allow-clock               now() を許可する
  --allow-script-stdin        input() を許可する
  --allow-exit                exit() を許可する
  --deny-stdout               print の標準出力を拒否する
  --fs-root NAME=PATH         ファイルシステム root を mount する（--fs-op と対にする）
  --fs-op NAME=OP[,OP...]     mount NAME に操作を許可する（read|write|create|delete|metadata|list）
  --allow-import-root NAME=PATH  import root を mount し module_resolver を許可する
  --help                      この使い方を表示する
  --version                   バージョンを表示する
  --                          以降をオプションとして解釈しない";

/// 期待テキストと実出力を比較する。
///
/// 既定は完全一致。期待側の `{*}` だけはワイルドカードとして扱い、
/// OS・ロケール依存の文字列（`io::Error` のメッセージ等）を逃がす。
/// 逃がす範囲を期待ファイル上で明示するため、部分一致は導入しない。
fn matches_expected(actual: &str, expected: &str) -> bool {
    const WILDCARD: &str = "{*}";
    if !expected.contains(WILDCARD) {
        return actual == expected;
    }

    let parts: Vec<&str> = expected.split(WILDCARD).collect();
    let last = parts.len() - 1;
    let mut rest = actual;
    for (index, part) in parts.iter().enumerate() {
        if index == 0 {
            let Some(tail) = rest.strip_prefix(part) else {
                return false;
            };
            rest = tail;
        } else if index == last {
            if rest.len() < part.len() || !rest.ends_with(part) {
                return false;
            }
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// fixture を1つ実行して stdout / stderr / 終了コードを検証する
fn run_fixture(name: &str, kind: FixtureKind, use_vm: bool) {
    let mode = if use_vm { "VM" } else { "tree-walk" };
    let label = format!("{}-{}", name, if use_vm { "vm" } else { "tree" });
    let test_dir = TestDir::new(&label);
    let script = fixtures_dir().join(format!("{}.tsg", name));
    assert!(script.exists(), "fixtureがありません: {script:?}");

    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    if fixture_needs_legacy(name) {
        command.arg("--profile").arg("legacy");
    }
    // C6-c/E9: import を含む fixture は tree/VM 両 arm とも `module_resolver` grant が必須（Q2）。
    // bare-path import を fixtures ディレクトリ基準の `default` mount へ routing する。E9 で VM
    // file/stdin も link 層 capability gate（Engine resolver）を通すため、未 grant + import は tree と
    // 同じく terminal `Denied` になる。したがって両 arm で同じ import root を grant する。
    if fixture_has_import(name) {
        let import_root = format!("default={}", fixtures_dir().to_str().expect("UTF-8 パス"));
        command.arg("--allow-import-root").arg(import_root);
    }
    command
        .arg(&script)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in fixture_envs(name, test_dir.as_str()) {
        command.env(key, value);
    }

    let context = format!("{name} [{mode}]");
    let child = command
        .spawn()
        .unwrap_or_else(|error| panic!("{context}: tsumugi バイナリの起動に失敗: {error}"));
    let output = wait_with_timeout(child, fixture_timeout(name), &context);

    let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
    let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
    assert!(
        !stderr.contains("panicked at"),
        "{context}: host panicが発生しました\n--- stderr ---\n{stderr}"
    );

    match kind {
        FixtureKind::Golden => {
            let expected = read_expected(name, "expected", use_vm)
                .unwrap_or_else(|| panic!("{context}: .expected がありません"));
            assert!(
                output.status.success(),
                "{context}: 正常系が異常終了しました\n--- stderr ---\n{stderr}"
            );
            // C10: legacy profile fixture は空 sandbox の security warning が stderr に 1 件
            // 出得る（env 警告は TSUMUGI_ENV_ALLOW で抑止済み）。既知の legacy 警告だけは許容し、
            // それ以外の診断は従来どおり failure とする。
            let stderr_ok = stderr.is_empty()
                || (fixture_needs_legacy(name)
                    && stderr
                        .lines()
                        .all(|l| l.starts_with("警告: TSUMUGI_SANDBOX")));
            assert!(
                stderr_ok,
                "{context}: 正常系で想定外の診断が出力されました\n--- stderr ---\n{stderr}"
            );
            assert!(
                matches_expected(&stdout, &expected),
                "{context}: stdoutが期待出力と一致しません\n--- 実際 ---\n{stdout}\n--- 期待 ---\n{expected}"
            );
        }
        FixtureKind::Error => {
            let expected_err = read_expected(name, "expected_err", use_vm)
                .unwrap_or_else(|| panic!("{context}: .expected_err がありません"));
            let expected_out = read_expected(name, "expected_out", use_vm).unwrap_or_default();
            assert!(
                !output.status.success(),
                "{context}: エラー系が終了コード0で終了しました\n--- stdout ---\n{stdout}"
            );
            assert!(
                matches_expected(&stderr, &expected_err),
                "{context}: stderrが期待エラーと一致しません\n--- 実際 ---\n{stderr}\n--- 期待 ---\n{expected_err}"
            );
            assert!(
                matches_expected(&stdout, &expected_out),
                "{context}: エラー前後のstdout副作用が期待と一致しません\n--- 実際 ---\n{stdout}\n--- 期待 ---\n{expected_out}"
            );
        }
    }
}

/// 既定の fuel 上限付近まで実行する4テストだけ、子プロセスを1本ずつ起動する。
/// 並列起動で CPU を取り合うと子が 30 秒の上限に届くため（issue #890）。
/// 起動前の待機は子の計測に含めない。軽いスクリプトは直接 run_script_process_with_args を使う。
fn run_script_process(
    script: &std::path::Path,
    use_vm: bool,
    envs: &[(&str, &str)],
    context: &str,
) -> std::process::Output {
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    with_heavy_cli_slot(&SLOT, context, || {
        run_script_process_with_args(script, use_vm, &[], envs, context)
    })
}

fn with_heavy_cli_slot<T>(
    slot: &std::sync::Mutex<()>,
    context: &str,
    run: impl FnOnce() -> T,
) -> T {
    use std::sync::TryLockError;
    use std::time::{Duration, Instant};

    // 4テストの子は計12本（2 + 2 + 6 + 2）。ほかの全11本の上限と起動の余裕1本分で打ち切る。
    let started = Instant::now();
    let _slot = loop {
        match slot.try_lock() {
            Ok(guard) => break guard,
            // 保護するデータはない。先行テストの失敗をほかへ波及させない。
            Err(TryLockError::Poisoned(error)) => break error.into_inner(),
            Err(TryLockError::WouldBlock) => {
                assert!(
                    started.elapsed() < DEFAULT_TIMEOUT * 12,
                    "{context}: 重い CLI テストの起動待ちが上限を超えました"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    run()
}

// HCS-AT-01。HCS-AT-02 は差分、HCS-AT-03 は呼び出し箇所とテスト一覧、
// HCS-AT-04 は負荷をかけた比較で確認する（実装 PR 本文）。
#[test]
fn heavy_cli_slot_is_exclusive_even_after_panic() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Barrier, Mutex, TryLockError};
    use std::thread;

    let slot = Mutex::new(());
    for poisoned in [false, true] {
        if poisoned {
            let result = thread::scope(|scope| {
                scope
                    .spawn(|| with_heavy_cli_slot(&slot, "panic", || panic!("intentional")))
                    .join()
            });
            assert!(result.is_err());
            assert!(slot.is_poisoned());
        }

        let start = Barrier::new(4);
        let active = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    start.wait();
                    with_heavy_cli_slot(&slot, "worker", || {
                        assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                        assert!(matches!(slot.try_lock(), Err(TryLockError::WouldBlock)));
                        active.fetch_sub(1, Ordering::SeqCst);
                        completed.fetch_add(1, Ordering::SeqCst);
                    });
                });
            }
        });
        assert_eq!(completed.load(Ordering::SeqCst), 4);
    }
}

/// [`run_script_process`] に script path より前へ渡す追加 CLI 引数（例: `--allow-import-root`）を
/// 足した版。E9 以降、VM file/stdin も link 層 capability gate を通すため、import を含む bespoke
/// テストは `module_resolver` を grant する必要がある。
fn run_script_process_with_args(
    script: &std::path::Path,
    use_vm: bool,
    extra_args: &[&str],
    envs: &[(&str, &str)],
    context: &str,
) -> std::process::Output {
    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    for arg in extra_args {
        command.arg(arg);
    }
    command
        .arg(script)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let child = command
        .spawn()
        .unwrap_or_else(|error| panic!("{context}: tsumugi バイナリの起動に失敗: {error}"));
    wait_with_timeout(child, DEFAULT_TIMEOUT, context)
}

/// fixture 宣言から tree/VM 両方の `#[test]` を生成する。
///
/// 1行の宣言で必ず両engine分が作られるため、片側の登録漏れが起きない。
/// 生成されるテスト名は `<fixture>::tree` / `<fixture>::vm`。
macro_rules! fixture_tests {
    ($table:ident, $kind:expr, [ $($name:ident),* $(,)? ]) => {
        /// このテーブルに宣言された fixture 名（ディレクトリとの整合を検査する）
        const $table: &[&str] = &[ $(stringify!($name)),* ];

        $(
            mod $name {
                #[test]
                fn tree() {
                    super::run_fixture(stringify!($name), $kind, false);
                }

                #[test]
                fn vm() {
                    super::run_fixture(stringify!($name), $kind, true);
                }
            }
        )*
    };
}

// =============================================================
// fixture 宣言（tree/VM 両方が自動生成される）
// =============================================================

fixture_tests!(
    GOLDEN_FIXTURES,
    crate::FixtureKind::Golden,
    [
        and_or_scope,
        arithmetic,
        assign,
        block_scope_semantics,
        break_continue,
        builtins,
        call_validation_order,
        closure,
        closure_capture_scope,
        closure_counter,
        closure_try_catch,
        collection_cow_alias,
        comparison_semantics,
        control_flow,
        deep_closure,
        dict_utils,
        edge_cases,
        error_structured,
        file_io,
        filesystem,
        first_class_fn,
        fizzbuzz,
        float_nan_canonical,
        float_special,
        for_closure_binding,
        for_iter_shared,
        for_iteration_snapshot,
        for_loop,
        format_time_extreme,
        fstring,
        function_id_import,
        hello,
        higher_order,
        import_basic,
        import_nested,
        import_static_resolution,
        index_assign_binding,
        index_read_lowering,
        let_redeclaration_fresh_cell,
        list_dict,
        loop_control_outside_loop_try,
        local_utils,
        logic,
        map_recursion_limit,
        numeric_strict_comparison,
        numeric_utils,
        overflow_edge,
        push_snapshot_writeback,
        runtime_global_import,
        runtime_global_name_resolution,
        scope_isolation,
        slice_edge,
        sort_numeric,
        string_utils,
        total_order_sort,
        try_break_continue,
        try_catch,
    ]
);

fixture_tests!(
    ERROR_FIXTURES,
    crate::FixtureKind::Error,
    [
        error_assign_undefined,
        error_break_outside_loop,
        error_continue_outside_loop,
        error_dict_key_type,
        error_fstring_extra,
        error_import_before_side_effects,
        error_import_non_top_level,
        error_import_not_found,
        error_index_out_of_bounds,
        error_integer_overflow,
        error_parse,
        error_parse_multi,
        error_return_outside_fn,
        error_sandbox,
        error_stack_trace,
        error_step_limit,
        error_type,
        error_unclosed_string,
        error_unclosed_string_eof,
        error_undefined_fn,
        error_undefined_var,
        error_unknown_char,
        error_wrong_arg_count,
        error_zero_division,
        import_circular,
    ]
);

/// 期待ファイルを持たず、専用テストから実行する fixture。
const CUSTOM_FIXTURES: &[&str] = &[
    // 環境変数の組み合わせを複数回すため専用テストで実行する
    "env_allow",
    "env_protected_windows",
    // engine間でtrace frame数が異なる（AUD-017）ため専用テストで検証する
    "error_stack_overflow",
];

/// 他の fixture から import される補助ファイル（単体では実行しない）。
const HELPER_FIXTURES: &[&str] = &[
    "function_id_import_lib",
    "import_bad_syntax",
    "import_circular_a",
    "import_circular_b",
    "import_lib",
    "import_nested_base",
    "import_nested_mid",
    "runtime_global_failed_import",
    "runtime_global_import_lib",
];

/// 期待ファイルを持つ fixture が必ず宣言テーブルに載っていることを検査する。
///
/// 宣言漏れの fixture が誰にも実行されないまま残る状態を防ぐ。
#[test]
fn fixture_declarations_match_directory() {
    let dir = fixtures_dir();
    let entries = std::fs::read_dir(&dir).expect("fixtureディレクトリが読めません");

    let mut golden_files = Vec::new();
    let mut error_files = Vec::new();
    for entry in entries {
        let path = entry.expect("fixtureエントリが読めません").path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        // `.vm` / `.expected_out` は補助ファイルなので一覧の対象にしない
        if let Some(stem) = file_name.strip_suffix(".expected") {
            golden_files.push(stem.to_string());
        } else if let Some(stem) = file_name.strip_suffix(".expected_err") {
            error_files.push(stem.to_string());
        }
    }
    golden_files.sort();
    error_files.sort();

    for (label, files, declared) in [
        ("正常系", &golden_files, GOLDEN_FIXTURES),
        ("エラー系", &error_files, ERROR_FIXTURES),
    ] {
        for file in files {
            assert!(
                declared.contains(&file.as_str()),
                "{label} fixture `{file}` が宣言テーブルに登録されていません。\
                 fixture_tests! へ追加してください"
            );
        }
        for name in declared {
            assert!(
                files.iter().any(|file| file == name),
                "{label} fixture `{name}` が宣言されていますが期待ファイルがありません"
            );
            assert!(
                dir.join(format!("{}.tsg", name)).exists(),
                "{label} fixture `{name}` の .tsg がありません"
            );
        }
    }

    // すべての .tsg がいずれかの分類に属していること（放置された fixture の検出）
    for entry in std::fs::read_dir(&dir).expect("fixtureディレクトリが読めません") {
        let path = entry.expect("fixtureエントリが読めません").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = name.strip_suffix(".tsg") else {
            continue;
        };
        let classified = GOLDEN_FIXTURES.contains(&stem)
            || ERROR_FIXTURES.contains(&stem)
            || CUSTOM_FIXTURES.contains(&stem)
            || HELPER_FIXTURES.contains(&stem);
        assert!(
            classified,
            "fixture `{stem}.tsg` がどのテストからも実行されていません。\
             fixture_tests! / CUSTOM_FIXTURES / HELPER_FIXTURES のいずれかへ登録してください"
        );
    }
    for name in CUSTOM_FIXTURES.iter().chain(HELPER_FIXTURES) {
        assert!(
            dir.join(format!("{}.tsg", name)).exists(),
            "宣言された fixture `{name}.tsg` がありません"
        );
    }
}
// =============================================================
// スタックオーバーフロー（コールフレーム深度制限）テスト
// =============================================================

/// 深度上限エラーとスタックトレースを厳密に検証する。
///
/// AUD-017/AUD-050 の統一後、tree-walk 版と VM 版はどちらも root script frame を数えず
/// active な user frame 数（`MAX_USER_CALL_DEPTH = 128`）で判定する。したがって両 engine
/// とも 128 個の user frame を許可し、129 個目の直前で同じ line/message/trace を返す。
/// trace は内側の再帰 127 フレーム（3行目）＋最外の呼び出し元 1 フレーム（6行目）の
/// 計 128 フレームになる。engine 差が再発した場合はこのテストが落ちる。
#[test]
fn stack_overflow_reports_depth_limit_with_trace() {
    // 両 engine で完全一致する期待出力（root を数えず 128 user frame）。
    const EXPECTED_FRAMES: usize = 128;

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree-walk" };
        let context = format!("error_stack_overflow [{mode}]");
        let script = fixtures_dir().join("error_stack_overflow.tsg");
        let output = run_script_process_with_args(&script, use_vm, &[], &[], &context);
        let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
        let lines: Vec<&str> = stderr.lines().collect();

        assert!(
            !output.status.success(),
            "{context}: 終了コード0で終了しました"
        );
        assert_eq!(stdout, "", "{context}: 予期しないstdout: {stdout}");
        assert_eq!(
            lines.first().copied(),
            Some("3行目: スタックオーバーフロー: 再帰が深すぎます (上限: 128)"),
            "{context}: 先頭のエラー行が一致しません: {stderr}"
        );

        assert_eq!(
            lines.len(),
            EXPECTED_FRAMES + 1,
            "{context}: trace行数が期待と異なります: {}",
            lines.len()
        );
        for line in &lines[1..EXPECTED_FRAMES] {
            assert_eq!(
                *line, "  in recurse() (3行目)",
                "{context}: 再帰フレームの表示が一致しません: {line}"
            );
        }
        assert_eq!(
            lines.last().copied(),
            Some("  in recurse() (6行目)"),
            "{context}: 最外のcall元フレームが一致しません: {stderr}"
        );
    }
}

/// AUD-017/AUD-050: user frame の許容深度が tree/VM で一致することを境界値で検証する。
///
/// `recurse(n)` は自身を含めて (n + 1) 個の user frame を積む。`MAX_USER_CALL_DEPTH = 128`
/// なので、n = 127（= 128 frame）までは成功し、n = 128（= 129 frame目の直前）で拒否される。
/// root script frame は数えないため、この境界は両 engine で完全に一致する。
#[test]
fn user_call_depth_boundary_is_identical_across_engines() {
    // (target_n, should_succeed): 127 frame=126, 128 frame=127 は成功、129 frame目=128 は失敗
    let cases = [(126usize, true), (127usize, true), (128usize, false)];

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree-walk" };
        for (target, should_succeed) in cases {
            let dir = TestDir::new(&format!("call-depth-{}-{}", mode, target));
            let script = dir.path.join("depth.tsg");
            let source = format!(
                "fn recurse(n)\n    if n <= 0\n        return \"ok\"\n    end\n    return recurse(n - 1)\nend\nprint(recurse({target}))\n"
            );
            std::fs::write(&script, source).expect("深度スクリプトの作成に失敗");

            let context = format!("call-depth [{mode}] n={target}");
            let output = run_script_process_with_args(&script, use_vm, &[], &[], &context);
            let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
            let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

            if should_succeed {
                assert!(
                    output.status.success(),
                    "{context}: 成功するはずが失敗しました: {stderr}"
                );
                assert_eq!(stdout, "ok", "{context}: 出力が一致しません");
            } else {
                assert!(
                    !output.status.success(),
                    "{context}: 上限超過が拒否されませんでした"
                );
                assert_eq!(stdout, "", "{context}: 拒否時に予期しないstdout: {stdout}");
                assert_eq!(
                    stderr.lines().next(),
                    Some("5行目: スタックオーバーフロー: 再帰が深すぎます (上限: 128)"),
                    "{context}: 上限エラーの先頭行が一致しません: {stderr}"
                );
            }
        }
    }
}

/// 相互再帰・lambda 再帰・callback 再帰でも同じ user frame 上限で拒否され、
/// tree/VM で挙動が一致することを検証する（AUD-017 の迂回経路がないことの確認）。
#[test]
fn user_call_depth_limit_applies_to_all_call_forms() {
    // 各スクリプトは上限を超える再帰を行い、必ず overflow で停止する。
    let scripts: &[(&str, &str)] = &[
        (
            "mutual",
            "fn ping(n)\n    return pong(n)\nend\nfn pong(n)\n    return ping(n)\nend\nping(0)\n",
        ),
        (
            "lambda",
            "let loop = fn(self, n) return self(self, n) end\nloop(loop, 0)\n",
        ),
        (
            "callback",
            "fn go(n)\n    each([1], fn(x) go(n) end)\nend\ngo(0)\n",
        ),
        (
            // 関数名を直接 builtin の callback に渡す再帰（loop:drift #610 の D-162）。debug build の
            // `--vm` で host stack を使い切って abort（exit 134）していた形で、audit-vm-slice-fuel-b1
            // （#597）の後は tree と同じ構造化 error（exit 1）になる。
            "callback_named_map",
            "fn rec(x)\n    return map([x], rec)\nend\nprint(rec(1))\n",
        ),
    ];

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree-walk" };
        for (label, source) in scripts {
            let dir = TestDir::new(&format!("call-form-{}-{}", mode, label));
            let script = dir.path.join("form.tsg");
            std::fs::write(&script, source).expect("再帰スクリプトの作成に失敗");

            let context = format!("call-form [{mode}] {label}");
            let output = run_script_process_with_args(&script, use_vm, &[], &[], &context);
            let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
            let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

            // host の abort（exit 134 など）ではなく、構造化 error の exit 1 で止まる。
            assert_eq!(
                output.status.code(),
                Some(1),
                "{context}: 上限超過が exit 1 になっていません: {stdout}"
            );
            assert!(
                stderr.contains("スタックオーバーフロー: 再帰が深すぎます (上限: 128)"),
                "{context}: 上限エラーが出ていません: {stderr}"
            );
        }
    }
}

// =============================================================
// REV-015 最終形移行 Slice 1: CLI 既定 budget の有限化（option B）
// =============================================================

/// option B の回帰固定: CLI script は既定で有限 budget（standard の total_fuel=1,000,000）を
/// 受け取り、それを超える重いループは step 上限で停止して exit 1 になる。legacy の
/// unbounded/ambient 既定へ戻っていないことを subprocess で確認する。legacy env を設定しない
/// ので deprecation warning も出ない（execution-control §13）。30s 実時間 deadline は踏ませない
/// （FakeClock ユニットで担保済み）。
#[test]
fn cli_default_budget_is_finite_in_both_engines() {
    // 既定の 20,000,000 fuel を確実に超える重いループ（1 反復 12 fuel、F-2c）。
    let dir = TestDir::new("cli-option-b-heavy");
    let script = dir.path.join("heavy.tsg");
    std::fs::write(
        &script,
        "let i = 0\nwhile i < 100000000\n  i = i + 1\nend\n",
    )
    .expect("重いスクリプトの作成に失敗");

    for use_vm in [false, true] {
        let context = format!("cli option-b heavy [vm={use_vm}]");
        let output = run_script_process(&script, use_vm, &[], &context);
        let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

        assert!(
            !output.status.success(),
            "{context}: 既定 budget が無制限に戻っています（重いループが停止しませんでした）\n--- stderr ---\n{stderr}"
        );
        assert_eq!(stdout, "", "{context}: 予期しないstdout: {stdout}");
        // 停止行は tree（loop 行）と VM（本体行）で異なり得るため、行番号を除いて比べる。
        assert!(
            stderr.lines().count() == 1
                && stderr.ends_with("ステップ上限に達しました (上限: 20000000)"),
            "{context}: 既定上限で停止していないか、想定外の診断が出ています\n--- stderr ---\n{stderr}"
        );
    }
}

/// execution-control §13: legacy `TSUMUGI_MAX_*` は CLI 起動時に 1 回だけ読まれ、file / stdin の
/// tree・VM 全経路へ同じ上限として効き、deprecation warning が 1 回だけ出る。
#[test]
fn legacy_budget_env_applies_to_all_cli_paths_with_one_warning() {
    use std::io::Write;

    let dir = TestDir::new("legacy-budget-env");
    let script = dir.path.join("loop.tsg");
    let source = "let i = 0\nwhile true\n  i = i + 1\nend\n";
    std::fs::write(&script, source).expect("スクリプトの作成に失敗");
    let warning = "警告: 環境変数 TSUMUGI_MAX_STEPS, TSUMUGI_MAX_COLLECTION_SIZE による実行予算の上書きは非推奨であり、将来のバージョンで削除されます";

    for use_vm in [false, true] {
        for from_stdin in [false, true] {
            let context = format!("legacy budget env [vm={use_vm}, stdin={from_stdin}]");
            let mut cmd = Command::new(tsumugi_bin());
            if use_vm {
                cmd.arg("--vm");
            }
            if from_stdin {
                cmd.arg("-").stdin(std::process::Stdio::piped());
            } else {
                cmd.arg(&script);
            }
            cmd.env("TSUMUGI_MAX_STEPS", "100")
                .env("TSUMUGI_MAX_COLLECTION_SIZE", "10")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut child = cmd.spawn().expect("tsumugi の起動に失敗");
            if from_stdin {
                child
                    .stdin
                    .take()
                    .expect("stdin")
                    .write_all(source.as_bytes())
                    .expect("stdin への書き込みに失敗");
            }
            let output = child.wait_with_output().expect("tsumugi の終了待ちに失敗");
            let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

            assert!(!output.status.success(), "{context}: 停止していません");
            let lines: Vec<&str> = stderr.lines().collect();
            assert!(
                lines.len() == 2
                    && lines[0] == warning
                    && lines[1].ends_with("ステップ上限に達しました (上限: 100)"),
                "{context}: env の上限か warning が想定と異なります\n--- stderr ---\n{stderr}"
            );
        }
    }
}

/// ASR-AT-03 の CLI の確かめ: tree と `--vm` の両方で stdout が `done`、exit code が 0、stderr は
/// legacy の上書きの deprecation warning 1 行だけ（sink 必須化の前と同じ）。
fn assert_cli_completes_with_legacy_override(script: &Path, envs: &[(&str, &str)], warning: &str) {
    for use_vm in [false, true] {
        let context = format!("ASR-AT-03 CLI [vm={use_vm}]");
        let output = run_script_process_with_args(script, use_vm, &[], envs, &context);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
        assert_eq!(
            output.status.code(),
            Some(0),
            "{context}: exit code が 0 でない（CLI が監査の予算に掛かった疑い）\n--- stderr ---\n{stderr}"
        );
        assert_eq!(stdout, "done\n", "{context}: stdout が変わった");
        assert_eq!(stderr, warning, "{context}: stderr が変わった");
    }
}

/// audit-sink-required ASR-AT-03（CLI の非破壊。legacy の上書きを含む）: CLI は sink を明示に設定して
/// build するが、実行は監査を通さない（`run_for_cli`・`run_for_repl`・`Compiler`/`Vm` の直接呼び出し）。
///
/// fix-asr-at-03-cli-timeout で 3 つの観測に作り直した（`docs/determinism-and-audit.md` の同名の小節）。
/// 3 つは同じ script・同じ legacy の上書き（`tests/support/asr_at_03.rs`）を使う。
///
/// - FAT-AT-01・FAT-AT-02（bin の `#[cfg(test)]`、`src/main.rs` の
///   `asr_at_03_cli_paths_emit_no_audit_events_while_public_entry_reaches_max_events`）: `max_events` を
///   下げた engine で、公開の入口は監査の予算に届いて `Cancelled` になり、出荷する CLI の tree・`--vm` と
///   同じ関数は完了して envelope を 0 件しか出さない。
/// - FAT-AT-03（このテスト）: 出荷するバイナリの tree と `--vm` が、同じ script・同じ legacy の上書きで
///   従来どおり `done`・exit 0・stderr は deprecation warning 1 行だけで終わる。
///
/// 以前は既定の `max_events`（100,000、§11）に届くまで 150 万回まわし、「CLI が監査付きの経路に入って
/// いれば止まる」ことを間接に裏付けていたが、debug の CLI の実行が 30 秒の上限の近くにあり runner の
/// 速さで結果が変わった（issue #663）。届く・届かないは FAT-AT-01・02 の envelope 数で確かめるので、
/// 反復はそちらで届く数の数倍に留める。FAT-AT-04（変えないもの）: `DEFAULT_TIMEOUT`・`ignore` の有無・
/// [`assert_cli_completes_with_legacy_override`] の 3 つの assert・
/// [`asr_at_03_reviewer_reproduction_script_release`] は変えていない。
/// 既定の `total_fuel` を使い切る無限ループは [`cli_default_budget_is_finite_in_both_engines`] が
/// 無改変で、tree と VM の stderr・exit code が従来どおりであることを固定している。
#[test]
fn asr_at_03_cli_does_not_route_through_audit_with_legacy_override() {
    use asr_at_03_fixture::{ASR_AT_03_ENVS, ASR_AT_03_WARNING, asr_at_03_script};

    let dir = TestDir::new("asr-at-03-legacy-override");
    let path = dir.path.join("loop.tsg");
    std::fs::write(&path, asr_at_03_script()).expect("スクリプトの作成に失敗");
    assert_cli_completes_with_legacy_override(&path, ASR_AT_03_ENVS, ASR_AT_03_WARNING);
}

/// audit-sink-required ASR-AT-03: PR #652 の審査役の再現の script（800 万回の `while` のあと
/// `print("done")`）を `TSUMUGI_MAX_STEPS=100000000` で CLI の tree と `--vm` で流し、両方で stdout が
/// `done`、exit code が 0、stderr が deprecation warning 1 行だけ（sink 必須化の前と同じ）になる。
///
/// debug ビルドの tree は 800 万回が実行 deadline（30 秒）を越えるので、release ビルド
/// （`cargo test --release`）でだけ走らせる。debug ビルドでは
/// [`asr_at_03_cli_does_not_route_through_audit_with_legacy_override`] が同じことを測る。
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "debug ビルドの tree は 800 万回が実行 deadline を越える。release で走らせる"
)]
fn asr_at_03_reviewer_reproduction_script_release() {
    let dir = TestDir::new("asr-at-03-reviewer");
    let path = dir.path.join("loop.tsg");
    std::fs::write(
        &path,
        "let i = 0\nwhile i < 8000000\n  i = i + 1\nend\nprint(\"done\")\n",
    )
    .expect("スクリプトの作成に失敗");
    assert_cli_completes_with_legacy_override(
        &path,
        &[("TSUMUGI_MAX_STEPS", "100000000")],
        "警告: 環境変数 TSUMUGI_MAX_STEPS による実行予算の上書きは非推奨であり、将来のバージョンで削除されます",
    );
}

/// 数値として解釈できない legacy env は従来どおり無視して既定上限を使い、warning も出さない。
#[test]
fn unparsable_legacy_budget_env_is_ignored_without_warning() {
    let dir = TestDir::new("legacy-budget-env-invalid");
    let script = dir.path.join("loop.tsg");
    std::fs::write(&script, "let i = 0\nwhile true\n  i = i + 1\nend\n")
        .expect("スクリプトの作成に失敗");

    for use_vm in [false, true] {
        let context = format!("invalid legacy budget env [vm={use_vm}]");
        let output = run_script_process(&script, use_vm, &[("TSUMUGI_MAX_STEPS", "abc")], &context);
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
        assert!(
            stderr.lines().count() == 1
                && stderr.ends_with("ステップ上限に達しました (上限: 20000000)"),
            "{context}: 不正値が無視されていないか warning が出ています\n--- stderr ---\n{stderr}"
        );
    }
}

/// option B 後も軽量な import なし script は exit 0 のまま（standard budget の範囲内）。
#[test]
fn cli_default_budget_allows_light_import_less_script_tree() {
    let dir = TestDir::new("cli-option-b-light");
    let script = dir.path.join("light.tsg");
    std::fs::write(&script, "let a = 1\nprint(a + 2)\n").expect("軽量スクリプトの作成に失敗");

    let context = "cli option-b light [tree-walk]";
    let output = run_script_process_with_args(&script, false, &[], &[], context);
    let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
    let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

    assert!(
        output.status.success(),
        "{context}: 軽量 script が異常終了しました\n--- stderr ---\n{stderr}"
    );
    assert_eq!(stdout, "3", "{context}: 出力が一致しません");
}

// =============================================================
// サンドボックス境界テスト（import 先の検証）
// =============================================================

/// root 外への import が両 engine で拒否されることを検証する。
///
/// E9 で VM file/stdin も link 層 capability gate（Engine resolver）を通すようになり、tree arm と
/// 遮断 channel が一致した（従来 C6-c の意図的分岐は解消）。両 arm とも
/// `--allow-import-root default=<dir>`（import 元ディレクトリ）を grant し、root 外の絶対 path import
/// は resolver が `invalid_import_specifier`（絶対 path は malformed specifier、設計 §3.2 の 2 channel
/// 分離）として link 段で拒否する。どちらも exit 1 で import 先コードは実行されない（"leaked" が
/// 漏れない）。
#[test]
fn import_outside_sandbox_is_blocked_in_both_engines() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree-walk" };
        let label = format!("sandbox-import-{}", if use_vm { "vm" } else { "tree" });
        let dir = TestDir::new(&label);

        // import 元ディレクトリの外にある実在ファイルと、それを絶対 path で import する root。
        let outside_dir = TestDir::new(&format!("sandbox-import-outside-{label}"));
        let outside = outside_dir.path.join("outside.tsg");
        std::fs::write(&outside, "print(\"leaked\")").expect("import先の作成に失敗");
        let script = dir.path.join("main.tsg");
        std::fs::write(
            &script,
            format!(
                "import \"{}\"",
                outside
                    .to_str()
                    .expect("パスがUTF-8ではありません")
                    .replace('\\', "/")
            ),
        )
        .expect("スクリプトの作成に失敗");

        let context = format!("sandbox import [{mode}]");
        // tree/VM とも resolver 経路。default mount は import 元 dir のみ。root 外絶対 path は
        // resolver が link 段で拒否する（VM も link 層 gate を通すため tree と一致）。
        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command
            .arg("--allow-import-root")
            .arg(format!("default={}", dir.as_str()));
        command
            .arg(&script)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("{context}: 起動失敗: {e}"));
        let output = wait_with_timeout(child, DEFAULT_TIMEOUT, &context);
        let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

        assert!(
            !output.status.success(),
            "{context}: 終了コード0で終了しました\n--- stderr ---\n{stderr}"
        );
        assert!(
            stderr.contains("invalid_import_specifier"),
            "{context}: import の resolver 拒否が出ません\n--- stderr ---\n{stderr}"
        );
        assert_eq!(
            stdout, "",
            "{context}: 許可外のimport先が実行されました\n--- stdout ---\n{stdout}"
        );
        assert!(
            !stderr.contains("leaked"),
            "{context}: import先の出力が漏洩しました\n--- stderr ---\n{stderr}"
        );
    }
}

/// REV-015 Slice 2: import module は import_count へ課金する。上限 0 では初めての import 解決で
/// source 上限エラーになり 1 文も実行しない。
///
/// legacy env budget（`TSUMUGI_MAX_IMPORT_COUNT`）は CLI adapter（execution-control §13）が tree/VM の
/// 両経路へ同じく適用するため、両 engine で同じ結果になる。link 層 capability gate を通すために
/// `--allow-import-root default=<dir>` で `module_resolver` を grant する。
#[test]
fn import_count_limit_gates_file_execution() {
    for use_vm in [false, true] {
        let dir = TestDir::new(if use_vm {
            "import-count-vm"
        } else {
            "import-count-tree"
        });

        let lib = dir.path.join("lib.tsg");
        std::fs::write(&lib, "let helper = 42\n").expect("lib の作成に失敗");
        let script = dir.path.join("main.tsg");
        std::fs::write(&script, "import \"lib.tsg\"\nprint(\"AFTER\")\n")
            .expect("main の作成に失敗");

        let context = format!("import count limit [vm={use_vm}]");
        let import_root = format!("default={}", dir.as_str());
        let output = run_script_process_with_args(
            &script,
            use_vm,
            &["--allow-import-root", &import_root],
            &[
                ("TSUMUGI_SANDBOX", dir.as_str()),
                ("TSUMUGI_MAX_IMPORT_COUNT", "0"),
            ],
            &context,
        );
        let (stdout, stderr) = output_text(&output);

        assert!(
            !output.status.success(),
            "{context}: 終了コード0で終了しました\n--- stderr ---\n{stderr}"
        );
        assert!(
            stderr.contains("import の本数が上限を超えました"),
            "{context}: import count 上限が適用されていません\n--- stderr ---\n{stderr}"
        );
        // 1 文も実行しないため後続の print は出ない。
        assert_eq!(
            stdout, "",
            "{context}: 上限超過後に実行されました\n--- stdout ---\n{stdout}"
        );
    }
}

/// REV-015 Slice 2: import source は source_bytes と import_bytes の両方へ課金する。上限内なら
/// root + import が実行される。legacy env budget は tree/VM の両経路へ同じく適用される（§13）。
#[test]
fn import_source_bytes_charged_allows_execution_within_limit() {
    for use_vm in [false, true] {
        let dir = TestDir::new(if use_vm {
            "import-bytes-ok-vm"
        } else {
            "import-bytes-ok-tree"
        });

        let lib = dir.path.join("lib.tsg");
        std::fs::write(&lib, "let helper = 7\n").expect("lib の作成に失敗");
        let script = dir.path.join("main.tsg");
        std::fs::write(&script, "import \"lib.tsg\"\nprint(helper)\n").expect("main の作成に失敗");

        let context = format!("import bytes within limit [vm={use_vm}]");
        let import_root = format!("default={}", dir.as_str());
        let output = run_script_process_with_args(
            &script,
            use_vm,
            &["--allow-import-root", &import_root],
            &[
                ("TSUMUGI_SANDBOX", dir.as_str()),
                // root + import の合計 byte 数を十分に上回る上限。
                ("TSUMUGI_MAX_SOURCE_BYTES", "1024"),
                ("TSUMUGI_MAX_IMPORT_BYTES", "1024"),
            ],
            &context,
        );
        let (stdout, stderr) = output_text(&output);

        assert!(
            output.status.success(),
            "{context}: 上限内なのに失敗しました\n--- stderr ---\n{stderr}"
        );
        assert!(
            stdout.contains("7"),
            "{context}: import した値が使えていません\n--- stdout ---\n{stdout}"
        );
    }
}

// =============================================================================
// CAP-AT-17: source / import 本数の N-1/N/N+1 境界（tree 経路・standard budget）
// =============================================================================
//
// capability-model.md §19 CAP-AT-17: source 本数 N-1/N は成功し、N+1 は **N+1 番目の chunk を
// 蓄積する前**に拒否される（1 文も実行しない・出力も無い）。execution-control.md §7.2 の固定
// 優先順位（`SingleSourceBytes < SourceCount < SourceBytes`、`ImportCount < ImportBytes`）に従い、
// source 本数超過は `SourceCount`、import 本数超過は `ImportCount` が primary resource になる。
//
// `import_count_limit_gates_file_execution` が CLI の legacy env budget を subprocess で見るのに対し、
// 本テストは tree arm の standard budget 経路を in-process で直接駆動し、N-1/N/N+1 境界と
// 「chunk 蓄積前に拒否」を観測する。`Evaluator::with_budget` + in-memory の graph
// （`begin_execution_from_graph`）で standard budget をそのまま使う。

/// stdout 書き込みを buffer へ写す capturing な [`Output`]。root body が 1 文でも実行されれば
/// buffer に `print` 出力が入るため、「N+1 で 1 文も実行していない」ことを buffer の空で観測できる。
struct CapturingOutput {
    pid: std::num::NonZeroU128,
    buffer: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
}

impl tsumugi::capability::Output for CapturingOutput {
    fn policy_id(&self) -> std::num::NonZeroU128 {
        self.pid
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), tsumugi::AdapterError> {
        self.buffer
            .lock()
            .expect("buffer lock")
            .extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), tsumugi::AdapterError> {
        Ok(())
    }
}

/// stdout を grant した capability set と、その書き込み先 buffer を返す。
fn capturing_stdout_capabilities() -> (
    tsumugi::CapabilitySet,
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
) {
    let pid = std::num::NonZeroU128::new(1).expect("non-zero");
    let buffer = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let caps = tsumugi::CapabilitySet::builder()
        .stdout(std::sync::Arc::new(CapturingOutput {
            pid,
            buffer: std::sync::Arc::clone(&buffer),
        }))
        .expect("stdout grant")
        .build();
    (caps, buffer)
}

/// standard budget を 1 つの per-resource 上限だけ差し替えて作る（他は standard のまま）。
fn standard_budget_with(mutate: impl FnOnce(&mut tsumugi::BudgetConfig)) -> tsumugi::BudgetConfig {
    let clock = tsumugi::FakeClock::new();
    let mut config = tsumugi::BudgetConfig::standard(&clock).expect("standard budget");
    mutate(&mut config);
    config
}

/// `root_source` を in-memory の graph（`imports`: ファイル名→本文、`@default` mount）から展開する
/// `Evaluator::with_budget(config)` で実行して `(結果, stdout buffer 文字列)` を返す。
///
/// link が確かめた graph からの展開（`begin_execution_from_graph`）と Link フェーズの課金を、
/// filesystem も resolver も使わずに観測する。
fn run_tree_in_process(
    _label: &str,
    config: tsumugi::BudgetConfig,
    imports: &[(&str, &str)],
    root_source: &str,
) -> (Result<(), tsumugi::error::TsumugiError>, String) {
    use tsumugi::eval::{Evaluator, SliceOutcome};
    use tsumugi::lexer::Lexer;
    use tsumugi::module::GraphModules;
    use tsumugi::parser::Parser;
    use tsumugi::{ModuleId, SourceHash};

    let tokens = Lexer::new(root_source).tokenize();
    let program = Parser::new(tokens).parse().expect("root のパースに失敗");

    let ids: Vec<ModuleId> = imports
        .iter()
        .map(|(name, _)| ModuleId::new(format!("@default/{name}")).expect("module id"))
        .collect();
    let hash = SourceHash::from_bytes([0; 32]);
    let graph = GraphModules::prepare(
        &program,
        ids.iter()
            .zip(imports)
            .map(|(id, (_, body))| (id, hash, *body)),
    )
    .expect("graph の準備");

    let (caps, buffer) = capturing_stdout_capabilities();
    let mut evaluator = Evaluator::with_budget(config);
    evaluator.set_capabilities(caps);

    let mut result = evaluator
        .begin_execution_from_graph(&program, root_source.len() as u64, true, &graph)
        .map_err(|(_, error)| error);
    while result.is_ok() {
        match evaluator.run_slice(u64::MAX) {
            SliceOutcome::Terminal(outcome) => {
                result = outcome;
                break;
            }
            SliceOutcome::YieldedSliceFuel
            | SliceOutcome::YieldedExplicit
            | SliceOutcome::YieldedAuditQueue => {}
            SliceOutcome::YieldedHostCall { .. } => panic!("host call は起きないはず"),
        }
    }
    let printed =
        String::from_utf8(buffer.lock().expect("buffer lock").clone()).expect("stdout は UTF-8");
    (result, printed)
}

/// CAP-AT-17（source 本数）: `max_source_count = 2`（root が source #1、import 1 本で #2）。
/// N-1（root のみ・import 0 本 = 1 本）と N（root + import 1 本 = 2 本）は成功し、N+1
/// （root + import 2 本 = 3 本）は Link フェーズの `charge_source` で `SourceCount` を超過し、
/// `exec_program` に到達せず 1 文も実行しない（stdout 空）。
#[test]
fn cap_at_17_source_count_boundary_tree() {
    // N-1: root のみ（source 1 本 ≤ 2）。root body は 1 文実行して print する。
    let (result, printed) = run_tree_in_process(
        "cap-at-17-source-n-1",
        standard_budget_with(|c| c.max_source_count = 2),
        &[],
        "print(\"ROOT\")\n",
    );
    assert!(
        result.is_ok(),
        "N-1（source 1 本）は成功するはず: {:?}",
        result.err()
    );
    assert_eq!(printed, "ROOT\n", "N-1 では root body が実行されるはず");

    // N: root + import 1 本（source 2 本 = 上限ちょうど）。
    let (result, printed) = run_tree_in_process(
        "cap-at-17-source-n",
        standard_budget_with(|c| c.max_source_count = 2),
        &[("a.tsg", "let a1 = 1\n")],
        "import \"a.tsg\"\nprint(\"ROOT\")\n",
    );
    assert!(
        result.is_ok(),
        "N（source 2 本 = 上限）は成功するはず: {:?}",
        result.err()
    );
    assert_eq!(printed, "ROOT\n", "N では root body が実行されるはず");

    // N+1: root + import 2 本（source 3 本 > 2）。2 本目の import を蓄積する前に拒否され、
    // 1 文も実行しない（stdout 空）。
    let (result, printed) = run_tree_in_process(
        "cap-at-17-source-n-plus-1",
        standard_budget_with(|c| c.max_source_count = 2),
        &[("a.tsg", "let a1 = 1\n"), ("b.tsg", "let b1 = 2\n")],
        "import \"a.tsg\"\nimport \"b.tsg\"\nprint(\"ROOT\")\n",
    );
    let err = result.expect_err("N+1（source 3 本）は SourceCount 超過で失敗するはず");
    assert_eq!(
        err.error_type(),
        "source_limit",
        "SourceCount 超過は error_type source_limit を返すはず: {err:?}"
    );
    assert!(
        err.message().contains("ソースの本数が上限を超えました"),
        "source 本数超過のメッセージが出るはず: {}",
        err.message()
    );
    assert_eq!(
        printed, "",
        "N+1 は chunk 蓄積前に拒否され 1 文も実行しない（stdout 空）はず: {printed:?}"
    );
}

/// CAP-AT-17（import 本数）: `max_import_count = 1`。root は source だが import ではないため
/// import 本数には数えない。import 1 本（import_count 1 = 上限）は成功し、import 2 本
/// （import_count 2 > 1）は 2 本目の import を蓄積する前に `ImportCount` 超過で拒否される。
/// §7.2 の `ImportCount < ImportBytes` 順序どおり、tiny module では `ImportCount` が primary。
#[test]
fn cap_at_17_import_count_boundary_tree() {
    // N: import 1 本（import_count 1 = 上限）。
    let (result, printed) = run_tree_in_process(
        "cap-at-17-import-n",
        standard_budget_with(|c| c.max_import_count = 1),
        &[("a.tsg", "let a1 = 1\n")],
        "import \"a.tsg\"\nprint(\"ROOT\")\n",
    );
    assert!(
        result.is_ok(),
        "N（import 1 本 = 上限）は成功するはず: {:?}",
        result.err()
    );
    assert_eq!(printed, "ROOT\n", "N では root body が実行されるはず");

    // N+1: import 2 本（import_count 2 > 1）。2 本目の import を蓄積する前に拒否され、1 文も
    // 実行しない（stdout 空）。
    let (result, printed) = run_tree_in_process(
        "cap-at-17-import-n-plus-1",
        standard_budget_with(|c| c.max_import_count = 1),
        &[("a.tsg", "let a1 = 1\n"), ("b.tsg", "let b1 = 2\n")],
        "import \"a.tsg\"\nimport \"b.tsg\"\nprint(\"ROOT\")\n",
    );
    let err = result.expect_err("N+1（import 2 本）は ImportCount 超過で失敗するはず");
    assert_eq!(
        err.error_type(),
        "source_limit",
        "ImportCount 超過は error_type source_limit を返すはず: {err:?}"
    );
    assert!(
        err.message().contains("import の本数が上限を超えました"),
        "import 本数超過のメッセージが出るはず: {}",
        err.message()
    );
    assert_eq!(
        printed, "",
        "N+1 は chunk 蓄積前に拒否され 1 文も実行しない（stdout 空）はず: {printed:?}"
    );
}

#[test]
fn env_allow_list() {
    let dir = fixtures_dir();
    let script = dir.join("env_allow.tsg");

    // C10: TSUMUGI_ENV_ALLOW は legacy profile でのみ適用される（safe は旧 env を無視）。
    // テスト側で制御可能な環境変数を設定して legacy の allow-list 挙動を検証する。
    let mut cmd = Command::new(tsumugi_bin());
    cmd.arg("--profile")
        .arg("legacy")
        .arg(&script)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("TSUMUGI_ENV_ALLOW", "TSG_TEST_ALLOWED,TSUMUGI_*")
        .env("TSG_TEST_ALLOWED", "visible_value")
        .env("SECRET_DB_PASS", "hunter2");
    let child = cmd.spawn().expect("tsumugi バイナリの起動に失敗");
    let output = wait_with_timeout(child, DEFAULT_TIMEOUT, "env allow list");

    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert!(
        stdout.contains("allowed_ok: true"),
        "TSG_TEST_ALLOWED should be accessible: {}",
        stdout
    );
    assert!(
        stdout.contains("secret_blocked: true"),
        "SECRET_DB_PASS should be blocked: {}",
        stdout
    );
    assert!(output.status.success());
}

#[cfg_attr(not(windows), allow(dead_code))]
fn run_windows_protected_env_keys(use_vm: bool) {
    const SECRET_MARKER: &str = "AUD031_WINDOWS_SECRET_MUST_NOT_LEAK";

    let dir = fixtures_dir();
    let script = dir.join("env_protected_windows.tsg");
    let expected = [
        "uppercase: null",
        "lowercase: null",
        "mixed_case: null",
        "long_s: null",
        "dotless_i: null",
        "sandbox_lowercase: null",
    ]
    .join("\n");

    for allow_all in [false, true] {
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        // C10: TSUMUGI_SANDBOX / TSUMUGI_ENV_ALLOW は legacy profile でのみ適用される。
        cmd.arg("--profile")
            .arg("legacy")
            .arg(script.to_str().unwrap())
            .env("TSUMUGI_SANDBOX", &dir);

        for key in [
            "TSUMUGI_AUD031_SECRET",
            "tsumugi_aud031_secret",
            "TsUmUgI_AuD031_SeCrEt",
            "TſUMUGI_AUD031_SECRET",
            "TSUMUGı_AUD031_SECRET",
        ] {
            cmd.env(key, SECRET_MARKER);
        }

        if allow_all {
            cmd.env("TSUMUGI_ENV_ALLOW", "*");
        } else {
            cmd.env_remove("TSUMUGI_ENV_ALLOW");
        }

        let output = cmd.output().expect("tsumugi バイナリの実行に失敗");
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        let stderr = stderr_without_vm_warning(&output.stderr);
        let mode = if use_vm { "VM" } else { "tree-walk" };
        let allow_mode = if allow_all {
            "allow-list=*"
        } else {
            "allow-list未設定"
        };

        assert!(
            output.status.success(),
            "Windows環境変数保護テストが異常終了しました [{mode}, {allow_mode}]\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}"
        );
        assert!(
            !stdout.contains(SECRET_MARKER),
            "保護対象の環境変数値がstdoutへ漏洩しました [{mode}, {allow_mode}]"
        );
        assert!(
            !stderr.contains(SECRET_MARKER),
            "保護対象の環境変数値がstderrへ漏洩しました [{mode}, {allow_mode}]"
        );
        assert_eq!(
            stdout.trim_end(),
            expected,
            "Windows環境変数保護テスト失敗 [{mode}, {allow_mode}]\n--- stdout ---\n{stdout}"
        );
    }
}

#[cfg(windows)]
#[test]
fn windows_protected_env_keys_tree_walk() {
    run_windows_protected_env_keys(false);
}

#[cfg(windows)]
#[test]
fn windows_protected_env_keys_vm() {
    run_windows_protected_env_keys(true);
}

// =============================================================
// リグレッションテスト: user function call validation順序
// =============================================================

/// step 予算が尽きたとき、guard された callee 本体の副作用が観測されないこと（REV-006）と、
/// user function 呼び出しの invocation がちょうど 5 fuel であること（F1-AT-05 を F-2c の課金値へ更新）。
///
/// REV-006 の per-instruction 課金で弱めていた「call = ちょうど 1 step」の検査を、F-1
/// （execution-control §14）で fuel の課金点を tree と揃えたので復元する。F-2c の版 2 では、try の
/// submission は try 文 1・let 文 1・外側の call 式 1 の後に invocation 5 を払う（計 8）。上限 7 では
/// invocation の課金で callee 評価より前に止まる。`print(once())` の submission はちょうど 43
/// （文 1・print の call 式 1・invocation 5・once の call 式 1・invocation 5・本体の print 文 18・
/// return 文 2・print の host call attempt 10）で成功する。版 4（fuel-bulk-charge-b）で UTF-8 payload の
/// `ceil(bytes / 64)` 3（文字列 literal `"once-body"` の copy 1・2 回の出力の payload 各 1）を足して 46。
/// 版 5（fuel-bulk-charge-c）では、submission ごとに Link フェーズで source の `ceil(bytes / 64)` と AST node を
/// 先に払う（try の submission は 85 byte で 2 と node 11 の 13、`print(once())` は 14 byte で 1 と node 5 の 6）ので、
/// 上限はその分を足した 20（13 + 7）と 52（6 + 46）にする。両 engine で stdout・stderr が一致する。
#[test]
fn call_budget_is_checked_before_callee_in_both_engines() {
    let rejected_source = concat!(
        "fn make_step_callee()\n",
        "    print(\"step-callee-ran\")\n",
        "    return fn() null end\n",
        "end\n",
        "try\n",
        "    let unused = make_step_callee()()\n",
        "catch step_error\n",
        "    print(step_error[\"type\"])\n",
        "end\n",
    );
    let normal_source = concat!(
        "fn once()\n",
        "    print(\"once-body\")\n",
        "    return 1\n",
        "end\n",
        "print(once())\n",
    );

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };

        // 予算 20（Link フェーズの 13 + 7）: 呼び出しの invocation の課金で尽き、callee 本体は決して実行されない。fuel 超過は
        // catch できないため、`limit` 診断は捕捉外（stderr）に出る。fn 定義の submission は文 1 だけ。
        let rejected = run_repl_process(rejected_source, use_vm, &[("TSUMUGI_MAX_STEPS", "20")]);
        let (rejected_stdout, rejected_stderr) = output_text(&rejected);

        assert!(
            rejected.status.success(),
            "{mode} REPLが異常終了: {rejected_stderr}"
        );
        assert!(
            !rejected_stdout.contains("step-callee-ran"),
            "{mode}で予算枯渇時にcallee本体を実行した: {rejected_stdout}"
        );
        assert!(
            !rejected_stdout.contains("limit"),
            "{mode}で fuel 超過が catch された: {rejected_stdout}"
        );
        assert!(
            // REPL の行番号は submission（try ブロック）内の行で数える。
            rejected_stderr.contains("エラー: 2行目: ステップ上限に達しました (上限: 20)"),
            "{mode}で呼び出し位置の limit 診断が観測されない: {rejected_stderr}"
        );

        // 上限 52（Link フェーズの 6 + 46）: `print(once())` の submission がちょうど 52 fuel で成功し、本体を 1 回だけ実行する。
        let normal = run_repl_process(normal_source, use_vm, &[("TSUMUGI_MAX_STEPS", "52")]);
        let (normal_stdout, normal_stderr) = output_text(&normal);
        assert!(
            normal.status.success(),
            "{mode} REPLが異常終了: {normal_stderr}"
        );
        assert!(
            !normal_stderr.contains("ステップ上限"),
            "{mode}で呼び出しが §4.1 の表の値を超えて課金された: {normal_stderr}"
        );
        assert_eq!(
            normal_stdout.matches("once-body\n").count(),
            1,
            "{mode}で once 本体の実行回数が不正: {normal_stdout}"
        );
    }
}

#[test]
fn invalid_call_repl_recovers_without_argument_effects() {
    let source = concat!(
        "fn zero()\n",
        "    return 0\n",
        "end\n",
        "zero(print(\"invalid-arg-ran\"))\n",
        "let recovered = \"alive\"\n",
        "fn read_recovered()\n",
        "    return recovered\n",
        "end\n",
        "print(read_recovered())\n",
    );

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("引数"),
            "{mode}でarity errorがない: {stderr}"
        );
        assert!(
            !stdout.contains("invalid-arg-ran"),
            "{mode}でinvalid callの引数副作用が発生: {stdout}"
        );
        assert!(
            stdout.contains("alive\n"),
            "{mode}でvalidation error後の入力を実行できない: {stdout}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "{mode}でhost panic: {stderr}"
        );
    }
}

/// PSW-AT-04（fix-push-snapshot-writeback、REPL）: 同じ入力の中の再代入を伴う `push` が両 backend で
/// snapshot を書き戻し、エラーで終わった入力の後は binding が入力の前の値に戻る（AUD-024）。
#[test]
fn psw_at_04_repl_push_snapshot_writeback_and_rollback() {
    let source = concat!(
        "let xs = [1]\n",
        "fn g()\n",
        "    xs = [7, 8]\n",
        "    return 2\n",
        "end\n",
        "push(xs, g())\n",
        "print(xs)\n",
        "fn h()\n",
        "    xs = [0]\n",
        "    let boom = 1 / 0\n",
        "    return 1\n",
        "end\n",
        "push(xs, h())\n",
        "print(xs)\n",
    );

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            repl_visible_lines(&stdout, use_vm),
            ["[1, 2]", "[1, 2]"],
            "{mode}: snapshot の書き戻しまたは rollback が不正: {stdout}"
        );
        assert!(stderr.contains("ゼロ除算"), "{mode}: {stderr}");
    }
}

// =============================================================
// リグレッションテスト: runtime global name visibility
// =============================================================

#[test]
fn runtime_globals_resolve_across_repl_submissions() {
    let source = concat!(
        "fn repl_read()\n",
        "    return repl_later\n",
        "end\n",
        "fn repl_write(value)\n",
        "    repl_mutable = value\n",
        "end\n",
        "fn repl_even(n)\n",
        "    if n == 0\n",
        "        return true\n",
        "    end\n",
        "    return repl_odd(n - 1)\n",
        "end\n",
        "fn repl_odd(n)\n",
        "    if n == 0\n",
        "        return false\n",
        "    end\n",
        "    return repl_even(n - 1)\n",
        "end\n",
        "let repl_later = \"repl-later\"\n",
        "let repl_mutable = \"before\"\n",
        "print(repl_read())\n",
        "repl_write(\"repl-after\")\n",
        "print(repl_mutable)\n",
        "print(repl_even(6))\n",
    );

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible_output = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(stderr.is_empty(), "{mode} REPLで予期しない診断: {stderr}");
        assert_eq!(
            visible_output,
            ["repl-later", "repl-after", "true"],
            "{mode}で入力間forward globalまたはmutual recursionが不正: {stdout}"
        );
    }
}

#[test]
fn function_id_is_not_reused_after_repl_rollback() {
    // AUD-048: 未捕捉エラーで入力がrollbackされても、FunctionId counterは巻き戻さない。
    // rollback後に生成した関数値は、rollback前の関数値と別の同一性を持つ。
    let source = concat!(
        "let saved = fn(x) return x end\n",
        // この入力は未捕捉エラーでrollbackされる（bindingは残らない）
        "let boom = undefined_variable\n",
        // rollback後に新しい関数値を生成する
        "let again = fn(x) return x end\n",
        "print(saved == saved)\n",
        "print(saved == again)\n",
    );

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible_output = repl_visible_lines(&stdout, use_vm);

        // 未捕捉エラーの診断はstderrへ出るが、REPLは後続入力を続行して正常終了する
        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            visible_output,
            ["true", "false"],
            "{mode}でrollback後にFunctionIdが再利用された疑い: {stdout}"
        );
    }
}

#[test]
fn vm_repl_rolls_back_runtime_global_registry_after_error() {
    let source = concat!(
        "import \"tests/fixtures/runtime_global_failed_import.tsg\"\n",
        "print(failed_global)\n",
        "let failed_global = \"recovered\"\n",
        "print(failed_global)\n",
    );
    let output =
        run_repl_process_with_args(source, true, &[], &["--allow-import-root", "default=."]);
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert_eq!(
        stderr
            .matches("未定義の変数または関数: missing_in_failed_import")
            .count(),
        1,
        "import内の元のruntime errorが不正: {stderr}"
    );
    assert_eq!(
        stderr
            .matches("未定義の変数または関数: failed_global")
            .count(),
        1,
        "失敗入力のglobal registry entryが残留: {stderr}"
    );
    assert!(
        stdout.contains("recovered\n"),
        "rollback後に同名globalを再定義できない: {stdout}"
    );
    assert!(
        !stderr.contains("global registryのslotが不正"),
        "rollback後にstale global slotを参照: {stderr}"
    );
    assert!(!stderr.contains("panicked at"), "host panic: {stderr}");
}

// =============================================================
// リグレッションテスト: レキシカルスコープ・locals_cells リーク防止
// =============================================================

#[test]
fn vm_repl_for_closure_cells_survive_slot_reuse() {
    let source = concat!(
        "let saved = []\n",
        "for i in [1, 2, 3]\n",
        "    push(saved, fn() i end)\n",
        "end\n",
        "let reused_collection = \"reused-collection\"\n",
        "let reused_index = \"reused-index\"\n",
        "let reused_var = \"reused-var\"\n",
        "let reused_reader = fn() reused_var end\n",
        "print(reused_reader())\n",
        "print(saved[0]())\n",
        "print(saved[1]())\n",
        "print(saved[2]())\n",
        "reused_var = \"changed-var\"\n",
        "print(reused_reader())\n",
        "print(saved[0]())\n",
        "print(saved[1]())\n",
        "print(saved[2]())\n",
    );
    let output = run_repl_process(source, true, &[]);
    let (stdout, stderr) = output_text(&output);
    let visible_output = repl_visible_lines(&stdout, true);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(stderr.is_empty(), "VM REPLで予期しない診断: {stderr}");
    assert_eq!(
        visible_output,
        ["reused-var", "1", "2", "3", "changed-var", "1", "2", "3"],
        "loop slotの再利用でescaping closureのcellが変化: {stdout}"
    );
}

#[test]
fn repl_let_redeclaration_uses_fresh_cell_across_submissions() {
    // AUD-016: REPL入力を跨いだ再宣言も新しいcellを割り当てる。
    // 再宣言前に作ったclosureは旧cell（旧値）を保持し、再宣言後のreadと
    // 新closureは新cellを見る。未捕捉error後のrollbackでstale bindingが
    // 残らないこと（次入力で旧cellの値が見えること）も固定する。
    let source = concat!(
        "let x = 1\n",
        "let before = fn() x end\n",
        "let x = 2\n",
        "let after = fn() x end\n",
        "print(before())\n", // 1（旧cell）
        "print(after())\n",  // 2（新cell）
        "print(x)\n",        // 2
        "let x = 1 / 0\n",   // 未捕捉error → この入力はrollback
        "print(x)\n",        // 2（rollback後、再宣言は公開されない）
        "print(before())\n", // 1（旧cellは不変）
        "print(after())\n",  // 2
    );
    let expected_output = ["1", "2", "2", "2", "1", "2"];

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible_output = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr.matches("ゼロ除算").count(),
            1,
            "{mode}で元のruntime errorが正確に報告されていない: {stderr}"
        );
        assert_eq!(
            visible_output, expected_output,
            "{mode}で再宣言のcell identityまたはrollbackが不正: {stdout}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "{mode} host panic: {stderr}"
        );
    }
}

#[test]
fn vm_repl_recovers_structure_after_for_closure_error() {
    let source = concat!(
        "for i in [1]\n",
        "    let doomed = fn() i end\n",
        "    let failed = 1 / 0\n",
        "end\n",
        "let recovered_collection = \"unused-collection-slot\"\n",
        "let recovered_index = \"unused-index-slot\"\n",
        "let recovered_var = \"recovered\"\n",
        "let recovered_reader = fn() recovered_var end\n",
        "print(recovered_reader())\n",
        "print(\"alive\")\n",
    );
    let output = run_repl_process(source, true, &[]);
    let (stdout, stderr) = output_text(&output);
    let visible_output = repl_visible_lines(&stdout, true);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert_eq!(
        stderr.matches("ゼロ除算").count(),
        1,
        "元のruntime errorが正確に報告されていない: {stderr}"
    );
    assert_eq!(
        visible_output,
        ["recovered", "alive"],
        "失敗したforのstack/cell状態が後続入力へ残留: {stdout}"
    );
    assert!(!stderr.contains("panicked at"), "host panic: {stderr}");
}

#[test]
fn repl_control_flow_block_locals_do_not_leak() {
    let source = "let escaped_if = null\n\
                  if true\n    let if_local = \"if-cell\"\n    escaped_if = fn() if_local end\nend\n\
                  let reused_if = \"after-if\"\n\
                  print(reused_if)\n\
                  print(escaped_if())\n\
                  print(if_local)\n\
                  let escaped_try = null\n\
                  try\n    let try_local = \"try-cell\"\n    escaped_try = fn() try_local end\ncatch unused\n    print(\"unexpected-normal-catch\")\nend\n\
                  let reused_try = \"after-try\"\n\
                  print(reused_try)\n\
                  print(escaped_try())\n\
                  print(try_local)\n\
                  let escaped_catch = null\n\
                  try\n    let failed = 1 / 0\ncatch catch_error\n    let catch_local = \"catch-cell\"\n    escaped_catch = fn() catch_local + \":\" + catch_error[\"type\"] end\nend\n\
                  let reused_catch = \"after-catch\"\n\
                  print(reused_catch)\n\
                  print(escaped_catch())\n\
                  print(catch_error)\n\
                  print(catch_local)\n\
                  try\n    let try_only = 4\n    let failed = 1 / 0\ncatch separated\n    print(try_only)\nend\n\
                  let reused_failed = \"after-failed\"\n\
                  print(reused_failed)\n\
                  print(separated)\n\
                  print(\"alive\")\n";
    let expected_output = [
        "after-if",
        "if-cell",
        "after-try",
        "try-cell",
        "after-catch",
        "catch-cell:zero_division",
        "after-failed",
        "alive",
    ];

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible_output = repl_visible_lines(&stdout, use_vm);
        let diagnostics: Vec<_> = stderr
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            visible_output, expected_output,
            "{mode}でslot再利用・escaping closure・後続実行が不正: {stdout}"
        );
        assert_eq!(
            diagnostics.len(),
            6,
            "{mode}で予期しない診断が発生: {stderr}"
        );
        for name in [
            "if_local",
            "try_local",
            "catch_error",
            "catch_local",
            "try_only",
            "separated",
        ] {
            let expected = format!("未定義の変数または関数: {name}");
            assert_eq!(
                stderr.matches(&expected).count(),
                1,
                "{mode}で{name}のscopeまたは診断が不正: {stderr}"
            );
        }
        assert!(!stdout.contains("unexpected-normal-catch"));
        assert!(
            !stderr.contains("panicked at"),
            "{mode}でhost panic: {stderr}"
        );
    }
}

// =============================================================
// 深層監査リグレッション: REPL transaction / 状態回復 / 資源上限
// =============================================================

fn run_repl_process(source: &str, use_vm: bool, envs: &[(&str, &str)]) -> std::process::Output {
    run_repl_process_with_args(source, use_vm, envs, &[])
}

/// [`run_repl_process`] に追加の CLI 引数（例: `--allow-import-root default=.`）を渡す版。
fn run_repl_process_with_args(
    source: &str,
    use_vm: bool,
    envs: &[(&str, &str)],
    args: &[&str],
) -> std::process::Output {
    run_repl_process_in(None, source, use_vm, envs, args)
}

/// [`run_repl_process_with_args`] に作業ディレクトリ（`Some(dir)`）も指定できる版。
fn run_repl_process_in(
    cwd: Option<&str>,
    source: &str,
    use_vm: bool,
    envs: &[(&str, &str)],
    args: &[&str],
) -> std::process::Output {
    use std::io::Write as _;

    let mut command = Command::new(tsumugi_bin());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    if use_vm {
        command.arg("--vm");
    }
    command.args(args);
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }

    let mut child = command.spawn().expect("REPLプロセスの起動に失敗");
    let mut stdin = child.stdin.take().expect("REPL stdinの取得に失敗");
    stdin
        .write_all(source.as_bytes())
        .expect("REPL stdinへの書き込みに失敗");
    drop(stdin); // EOFを送り、REPLを終了させる

    let mode = if use_vm { "VM" } else { "tree-walk" };
    wait_with_timeout(child, DEFAULT_TIMEOUT, &format!("REPL [{mode}]"))
}

/// REPLのstdoutからプロンプトを除いた出力行だけを取り出す。
///
/// tree/VMでプロンプト文字列が異なるため、行の比較にはこの正規化を使う。
fn repl_visible_lines(stdout: &str, use_vm: bool) -> Vec<&str> {
    let prompt = if use_vm { "tsumugi:vm> " } else { "tsumugi> " };
    stdout
        .lines()
        .filter_map(|line| {
            line.rsplit_once(prompt)
                .map(|(_, value)| value)
                .filter(|value| !value.is_empty())
        })
        .collect()
}

fn output_text(output: &std::process::Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        stderr_without_vm_warning(&output.stderr),
    )
}

#[test]
fn vm_repl_recovers_after_compile_error() {
    // ブロック内でlocalを追加した後にcompile errorへ到達させ、Compilerだけが
    // 更新された状態を次入力へ持ち越さないことを検証する。
    let output = run_repl_process(
        "if true\n    let ghost = 1\n    break\nend\n\
         let live = 2\nprint(live)\nprint(ghost)\n",
        true,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(
        stdout.contains("2\n"),
        "正常な次入力が実行されていない: {stdout}"
    );
    assert!(
        stderr.contains("break はループの中でのみ使用できます"),
        "元のcompile errorがない: {stderr}"
    );
    assert!(
        stderr.contains("未定義の変数または関数: ghost"),
        "失敗入力のlocalが残留: {stderr}"
    );
    assert!(
        !stderr.contains("panicked at"),
        "host panicが再発: {stderr}"
    );
}

/// AUD-043: トップレベル`return`を構文エラーとして拒否し、次入力の状態を壊さない。
///
/// 旧実装のVMでは`ReturnValue`がtop-level frameをpopしstackを`base`まで捨てる一方、
/// Compilerの`locals`が残るため、次入力の`GetLocal`が空stackを読みhost panicへ到達した。
/// treeは同じ入力で継続していたため、engine間の挙動差も併せて固定する。
#[test]
fn repl_rejects_top_level_return_without_host_panic() {
    let cases = [
        ("bare", "let x = 1\nreturn 0\nprint(x)\n"),
        (
            "in-try",
            "let x = 1\ntry\n    return 0\ncatch e\n    print(e[\"type\"])\nend\nprint(x)\n",
        ),
        (
            "in-for",
            "let x = 1\nfor i in [1, 2]\n    return 0\nend\nprint(x)\n",
        ),
    ];

    for (label, source) in cases {
        for use_vm in [false, true] {
            let output = run_repl_process(source, use_vm, &[]);
            let (stdout, stderr) = output_text(&output);
            let mode = if use_vm { "VM" } else { "tree" };

            assert!(
                !stderr.contains("panicked at"),
                "{mode}/{label}でhost panicが発生: {stderr}"
            );
            assert!(
                output.status.success(),
                "{mode}/{label}でREPLが異常終了: {stderr}"
            );
            assert_eq!(
                stderr
                    .matches("return は関数の中でのみ使用できます")
                    .count(),
                1,
                "{mode}/{label}でreturnの配置エラーが1件報告されていない: {stderr}"
            );
            assert!(
                repl_visible_lines(&stdout, use_vm).contains(&"1"),
                "{mode}/{label}で失敗入力後にtop-level bindingを読めない: {stdout}"
            );
        }
    }
}

#[test]
fn vm_repl_recovers_after_runtime_error() {
    let output = run_repl_process(
        "fn boom()\n    let temp = 1\n    let bad = 1 / 0\n    print(\"SHOULD_NOT_RUN\")\nend\n\
         boom()\nlet live = 222\nprint(live)\n",
        true,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(
        stderr.contains("ゼロ除算"),
        "runtime errorが報告されていない: {stderr}"
    );
    assert!(
        !stdout.contains("SHOULD_NOT_RUN"),
        "失敗したcalleeが次入力で再開された: {stdout}"
    );
    assert!(
        stdout.contains("222\n"),
        "rollback後のlocal値が不正: {stdout}"
    );
    assert!(
        !stderr.contains("panicked at"),
        "host panicが再発: {stderr}"
    );
}

#[test]
fn vm_repl_preserves_top_level_and_try_cells() {
    let output = run_repl_process(
        "let x = 1\n\
         fn get()\n    return x\nend\n\
         x = 2\nprint(get())\n\
         try\n    let local = 7\n    let capture = fn() local end\n    let bad = 1 / 0\ncatch e\n    print(e[\"type\"])\nend\n",
        true,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(stderr.is_empty(), "捕捉済みエラー以外が発生: {stderr}");
    assert!(
        stdout.contains("2\n"),
        "top-level cellとclosureが分離: {stdout}"
    );
    assert!(
        stdout.contains("zero_division\n"),
        "catch変数slotがtry local cellと衝突: {stdout}"
    );
}

#[test]
fn tree_repl_cleans_loop_scope_after_caught_error() {
    let output = run_repl_process(
        "try\n    while true\n        let leaked = 42\n        print(1 / 0)\n    end\ncatch e\n    print(\"caught\")\nend\n\
         print(leaked)\n",
        false,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "tree REPLが異常終了: {stderr}");
    assert!(
        stdout.contains("caught\n"),
        "エラーがcatchされていない: {stdout}"
    );
    assert!(!stdout.contains("42\n"), "loop localがREPLへ漏洩: {stdout}");
    assert!(
        stderr.contains("未定義の変数または関数: leaked"),
        "漏洩検査が期待どおり失敗しない: {stderr}"
    );
}

#[test]
fn tree_repl_resets_step_budget_per_submission() {
    let output = run_repl_process(
        "fn one()\n    return 1\nend\nprint(one())\nprint(one())\n",
        false,
        // `print(one())` の submission 1 回分（25 fuel、F-2c。版 4 で出力の payload `1` の
        // `ceil(bytes / 64)` 1 を足して 26。版 5 で Link フェーズの source の `ceil` 1 と AST node 5 を足して 32）。
        // 累積すれば 2 回目で超える。
        &[("TSUMUGI_MAX_STEPS", "32")],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "tree REPLが異常終了: {stderr}");
    // legacy env を使うので deprecation warning（§13）だけが 1 回出る。
    assert!(
        !stderr.contains("ステップ上限"),
        "入力間でstep予算が累積: {stderr}"
    );
    assert_eq!(
        stderr.matches("非推奨").count(),
        1,
        "warning は起動時に 1 回: {stderr}"
    );
    assert_eq!(
        stdout.matches("1\n").count(),
        2,
        "各入力が独立予算で実行されていない: {stdout}"
    );
}

#[test]
fn repl_retries_failed_import_in_both_engines() {
    // 構文の不正な module の import は file/stdin と同じ診断（`print_link_error`）で表示され、
    // session は続く。同じ import を再試行でき、後続の import と実行も成功する。
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process_with_args(
            "import \"tests/fixtures/import_bad_syntax.tsg\"\n\
             import \"tests/fixtures/import_bad_syntax.tsg\"\n\
             import \"tests/fixtures/import_lib.tsg\"\n\
             print(add(3, 4))\n",
            use_vm,
            &[],
            &["--allow-import-root", "default=."],
        );
        let (stdout, stderr) = output_text(&output);

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr.matches("import モジュールが不正です:").count(),
            2,
            "{mode}: 失敗したimportの診断が2回出ていません: {stderr}"
        );
        assert_eq!(
            stderr.matches("2行目: 想定外の文字: '@'").count(),
            2,
            "{mode}: 構文エラーの位置が不正: {stderr}"
        );
        assert!(
            stdout.contains("7\n"),
            "{mode}: 失敗後の import または後続実行に失敗: {stdout}\n--- stderr ---\n{stderr}"
        );
    }
}

// =============================================================
// E7: REPL の Engine embedding API 統合（観測挙動不変の担保）
// =============================================================
//
// tree REPL は E7 で Engine embedding API（compile→link→run_for_repl、EmbeddingContext
// 再利用）へ載せ替えた。VM REPL は E9 まで現状維持。下記は統合前と同じ観測挙動を tree/VM 両方で
// 固定する（既存 REPL テストと重複しない観点を 1 テスト 1 観点で）。

#[test]
fn repl_state_continues_across_submissions_in_both_engines() {
    // 複数 submission をまたいだ変数 state の継続（EmbeddingContext 再利用 / VM は従来経路）。
    let source = "let a = 2\nlet b = a + 3\nprint(b)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(stderr.is_empty(), "{mode} REPLで予期しない診断: {stderr}");
        assert!(
            repl_visible_lines(&stdout, use_vm).contains(&"5"),
            "{mode}で submission をまたいだ state 継続が効いていない: {stdout}"
        );
    }
}

#[test]
fn repl_imported_names_resolve_across_submissions_in_both_engines() {
    // import した submission の後、別 submission から import 済み名を参照できること。
    // specifier は worktree 相対（tree_repl_retries_failed_import と同形式）。
    // import 失敗文字列の互換は tree_repl_retries_failed_import が担保するので、ここは
    // 「import 済み名の submission 跨ぎ参照」という別観点に絞る。
    let source = "import \"tests/fixtures/import_lib.tsg\"\n\
                  print(add(3, 4))\n\
                  print(greet(\"tsumugi\"))\n";

    for use_vm in [false, true] {
        let output =
            run_repl_process_with_args(source, use_vm, &[], &["--allow-import-root", "default=."]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(stderr.is_empty(), "{mode} REPLで予期しない診断: {stderr}");
        assert!(
            visible.contains(&"7"),
            "{mode}で import 済み add が submission 跨ぎで解決されていない: {stdout}"
        );
        assert!(
            visible.contains(&"hello, tsumugi"),
            "{mode}で import 済み greet が submission 跨ぎで解決されていない: {stdout}"
        );
    }
}

#[test]
fn repl_capabilities_persist_across_submissions_in_both_engines() {
    // session 開始時に 1 回注入した frozen capability set が submission 間で持ち越されること。
    // safe profile 既定で print（Stdout grant）が最初と後続の submission の両方で機能する。
    let source = "print(\"first\")\nprint(\"second\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(stderr.is_empty(), "{mode} REPLで予期しない診断: {stderr}");
        assert!(
            visible.contains(&"first") && visible.contains(&"second"),
            "{mode}で capability（Stdout grant）が submission 間で持ち越されていない: {stdout}"
        );
    }
}

#[test]
fn repl_continues_session_after_uncaught_error_in_both_engines() {
    // 未捕捉エラーの submission の後、後続の正常な submission が実行されること
    // （function_id_is_not_reused_after_repl_rollback と重複しない具体例）。
    let source = "let x = 10\nprint(undefined_name)\nprint(x + 1)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("未定義の変数または関数: undefined_name"),
            "{mode}で未捕捉エラーの診断がない: {stderr}"
        );
        assert!(
            repl_visible_lines(&stdout, use_vm).contains(&"11"),
            "{mode}でエラー後のセッション継続（後続 submission 実行）が効いていない: {stdout}"
        );
    }
}

#[test]
fn collection_limit_is_consistent_in_both_engines() {
    let source = "print([1, 2, 3])\n\
                  print({\"a\": 1, \"b\": 2, \"c\": 3})\n\
                  let xs = []\npush(xs, 1)\npush(xs, 2)\npush(xs, 3)\nprint(xs)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_COLLECTION_SIZE", "2")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr
                .matches("コレクション要素数が上限を超えました")
                .count(),
            3,
            "{mode}でliteral/pushの上限適用が不一致: {stderr}"
        );
        assert!(
            stdout.contains("[1, 2]\n"),
            "{mode}で失敗したpushが部分commit: {stdout}"
        );
    }
}

#[test]
fn step_limit_env_still_gates_both_engines_via_budget_ledger() {
    // REV-015 Slice 1: step 課金を BudgetLedger の fuel へ移しても、legacy 環境変数
    // TSUMUGI_MAX_STEPS が両 engine で従来どおり上限として機能する。
    let source = "let i = 0\nwhile i < 1000000\n    i = i + 1\nend\nprint(i)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_STEPS", "50")]);
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("ステップ上限に達しました"),
            "{mode}で step 上限が適用されていない: {stderr}"
        );
    }
}

#[test]
fn shared_dag_equality_is_pruned_and_terminates_in_both_engines() {
    // REV-001: 共有 DAG（同じ List を複数箇所から参照するダイヤモンド構造）の `==` は、
    // 素朴な再帰なら参照を辿って 2^depth ノード訪問の指数時間になり、ホストを焼き尽くす。
    // budget-aware な values_equal が visited pair で共有ペアの再訪を枝刈りするため、
    // 指数が多項式（depth 線形）に落ち、深い DAG でも有限時間で正常完了する。
    //
    // `[x, x]` を繰り返してダイヤモンドを深くする（各段が 1 つ下の層を 2 回参照）。
    // depth = 60 は素朴な再帰なら 2^60 訪問で事実上停止しないが、枝刈りありなら瞬時。
    // 正常完了して正しい比較結果（等価な 2 本なので true）を出すこと自体が枝刈りの証明。
    let depth = 60;
    let mut source = String::from("let d0 = [1, 2, 3]\nlet e0 = [1, 2, 3]\n");
    for i in 0..depth {
        source.push_str(&format!("let d{} = [d{}, d{}]\n", i + 1, i, i));
        source.push_str(&format!("let e{} = [e{}, e{}]\n", i + 1, i, i));
    }
    source.push_str(&format!("print(d{depth} == e{depth})\n"));
    // 不等価な枝も検証: 深い DAG の葉だけ違えても、枝刈りしつつ false を返す。
    source.push_str("let f = [1, 2, 4]\n");
    source.push_str("print(d0 == f)\n");

    for use_vm in [false, true] {
        let output = run_repl_process(&source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        // 指数爆発せず正常完了し、正しい比較結果を出す。
        assert!(
            stdout.contains("true"),
            "{mode}で等価な共有 DAG の比較結果が true でない: stdout={stdout} stderr={stderr}"
        );
        assert!(
            stdout.contains("false"),
            "{mode}で不等価な比較結果が false でない: stdout={stdout} stderr={stderr}"
        );
    }
}

#[test]
fn shared_dag_print_is_bounded_by_single_string_limit_in_both_engines() {
    // REV-001: 共有 DAG（同じ List を複数箇所から参照する構造）の print は、各出現を
    // 展開する表示の意味論のため to_string すると指数サイズの文字列を materialize し、
    // OOM につながる。budget-aware な render_display が per-item byte 上限を超えた時点で
    // materialize 前に打ち切るため、per-item string 上限で有限停止する。両 engine で検証する。
    //
    // `[x, x]` を繰り返してダイヤモンドを深くする（展開すると 2^depth の出力）。
    let depth = 30;
    let mut source = String::from("let d0 = [1, 2, 3]\n");
    for i in 0..depth {
        source.push_str(&format!("let d{} = [d{}, d{}]\n", i + 1, i, i));
    }
    source.push_str(&format!("print(d{depth})\n"));

    for use_vm in [false, true] {
        // per-item string 上限を小さくして、指数展開の途中で打ち切らせる。
        let output = run_repl_process(
            &source,
            use_vm,
            &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "1000")],
        );
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        // materialize 前に per-item string 上限で打ち切られる（指数サイズを確保しない）。
        assert!(
            stderr.contains("文字列の長さが上限を超えました"),
            "{mode}で共有 DAG の print が string 上限で止まっていない: {stderr}"
        );
    }
}

#[test]
fn shared_dag_to_str_and_join_are_bounded_in_both_engines() {
    // REV-001: to_str / join も値を表示して文字列化するため、共有 DAG を to_string で
    // 指数サイズに materialize し得る。budget-aware な render_display 経由（fuel + per-item
    // byte 上限）へ移したので、共有 DAG の to_str / join は per-item string 上限で
    // materialize 前に打ち切る。両 engine で検証する。
    let depth = 30;
    let mut prelude = String::from("let d0 = [1, 2, 3]\n");
    for i in 0..depth {
        prelude.push_str(&format!("let d{} = [d{}, d{}]\n", i + 1, i, i));
    }

    // to_str（単一値の表示）と join（List 要素の表示連結）の両方を検証する。
    let to_str_src = format!("{prelude}print(to_str(d{depth}))\n");
    let join_src = format!("{prelude}print(join([d{depth}, d{depth}], \", \"))\n");

    for (label, src) in [("to_str", &to_str_src), ("join", &join_src)] {
        for use_vm in [false, true] {
            let output =
                run_repl_process(src, use_vm, &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "1000")]);
            let (_stdout, stderr) = output_text(&output);
            let mode = if use_vm { "VM" } else { "tree" };

            assert!(
                output.status.success(),
                "{mode} {label} REPLが異常終了: {stderr}"
            );
            assert!(
                stderr.contains("文字列の長さが上限を超えました"),
                "{mode}で共有 DAG の {label} が string 上限で止まっていない: {stderr}"
            );
        }
    }
}

#[test]
fn shared_dag_sort_is_bounded_in_both_engines() {
    // REV-017（revision 0.21）: sort は全順序 TotalOrder で値どうしを直接比較する（描画キーを
    // 作らない）。共有 DAG（1 つの List 値を多数の位置から参照して論理サイズが指数化した値）を
    // 要素に持つ List の sort は、比較の再帰的要素走査ごとに per-element 走査課金（1 / element、
    // charge table の値は不変）が有限に積み上がり、fuel（step）上限で停止する（§17.8.5 /
    // §17.8.6）。描画 byte 上限ではなく fuel 上限が bound になる点が revision 0.20 との観測差。
    // 両 engine で同一に停止することを検証する（manifesto: ホストの安定性）。
    let depth = 30;
    let mut source = String::from("let d0 = [1, 2, 3]\n");
    for i in 0..depth {
        source.push_str(&format!("let d{} = [d{}, d{}]\n", i + 1, i, i));
    }
    // 共有 DAG を要素に持つ List を sort する（比較で指数展開しようとする）。
    source.push_str(&format!("print(sort([d{depth}, d{depth}]))\n"));

    for use_vm in [false, true] {
        // default profile（revision 0.21）。fuel（step）上限が bound になる。
        let output = run_repl_process(&source, use_vm, &[]);
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("ステップ上限に達しました"),
            "{mode}で共有 DAG の sort が fuel 上限で止まっていない: {stderr}"
        );
    }
}

#[test]
fn shared_builtin_range_gates_via_ledger_collection_limit_in_both_engines() {
    // REV-015 Slice 1: 共有 builtin（range）の collection 検査も、engine の
    // BudgetLedger が保持する上限（CLI adapter が legacy env から設定）を単一の正本として使う。
    let source = "print(range(0, 5))\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_COLLECTION_SIZE", "3")]);
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("コレクション要素数が上限を超えました"),
            "{mode}で range の collection 上限が適用されていない: {stderr}"
        );
    }
}

#[test]
fn single_string_limit_gates_shared_builtin_in_both_engines() {
    // REV-015 Slice 2: builtin が新規生成する String body の byte 長が
    // max_single_string_bytes を超えると、両 engine で string 上限エラーになる。
    // to_str が 6 byte の "123456" を生成し、上限 5 で拒否する。
    let source = "print(to_str(123456))\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "5")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の長さが上限を超えました"),
            "{mode}で single string 上限が適用されていない: {stderr}"
        );
        // 拒否された文字列は出力されない。
        assert!(
            !stdout.contains("123456"),
            "{mode}で拒否された文字列が出力された: {stdout}"
        );
    }
}

#[test]
fn string_bytes_cumulative_limit_gates_shared_builtin_in_both_engines() {
    // REV-015 Slice 2: String 生成の byte 数が max_string_bytes で課金される。
    // RSB-AT-04: `print(upper("aaaaa"))` の 1 submission は 10 byte で上限 10 に収まり、累積では
    // 超えてもエラーにならない。2 つを 1 つの submission にまとめると超えてエラーを出し、次の入力へ進む。
    let source = "print(upper(\"aaaaa\"))\nprint(upper(\"bbbbb\"))\n\
                  if true\n    print(upper(\"ccccc\"))\n    print(upper(\"ddddd\"))\nend\n\
                  print(upper(\"eeeee\"))\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_STRING_BYTES", "10")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr
                .matches("文字列の総バイト数が上限を超えました")
                .count(),
            1,
            "{mode}で上限超過の submission だけがエラーになるはず: {stderr}"
        );
        for expected in ["AAAAA\n", "BBBBB\n", "EEEEE\n"] {
            assert!(
                stdout.contains(expected),
                "{mode}で {expected:?} が出ていない: {stdout}"
            );
        }
    }
}

#[test]
fn string_allocations_limit_gates_shared_builtin_in_both_engines() {
    // REV-015 Slice 2: 新規 String body の生成個数が max_string_allocations を
    // 超えると、両 engine で string 上限エラーになる。split は要素ごとに新規 String
    // body を作るため、3 要素で上限 2 を超える。
    let source = "print(split(\"a,b,c\", \",\"))\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_STRING_ALLOCATIONS", "2")]);
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の生成数が上限を超えました"),
            "{mode}で string allocations 上限が適用されていない: {stderr}"
        );
    }
}

#[test]
fn fstring_literal_parts_not_charged_in_both_engines() {
    // REV-015 Slice 6（VM charge parity）: f-string のリテラル部分は、tree engine では
    // push_str で結合され個別課金されず、結合後の最終 body だけが課金される。VM も
    // LoadConstRaw でリテラルを課金なしに積むようにして同じ会計へ揃えた。
    //
    // f"AAAAAAAAAA{1}" はリテラル "AAAAAAAAAA"(10 byte) と式 1 からなり、最終 body
    // "AAAAAAAAAA1"(11 byte) を生成する。cumulative string bytes へ課金されるのは
    // この最終 body の 11 byte だけで、リテラル 10 byte は課金されない。上限 15 は
    // 11 を許すが、リテラルを二重課金すると 21 > 15 で超過する。両 engine が成功
    // すること（＝VM がリテラルを余分課金しないこと）を固定する。
    let source = "print(f\"AAAAAAAAAA{1}\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_STRING_BYTES", "15")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            !stderr.contains("文字列の総バイト数が上限を超えました"),
            "{mode}で f-string のリテラル部分が cumulative string bytes へ余分課金された: {stderr}"
        );
        assert!(
            stdout.contains("AAAAAAAAAA1"),
            "{mode}で f-string が正しく出力されない: stdout={stdout} stderr={stderr}"
        );
    }
}

#[test]
fn fstring_final_body_is_charged_in_both_engines() {
    // REV-015 Slice 6（VM charge parity）: リテラル部分は課金しないが、結合後の最終
    // body は tree/VM とも課金する。上限を最終 body の byte 数未満にすると両 engine で
    // cumulative string bytes 上限に達することを固定する（課金が消えていないことの確認）。
    //
    // f"AAAAAAAAAA{1}" の最終 body は 11 byte。上限 10 は 11 を許さないため超過する。
    let source = "print(f\"AAAAAAAAAA{1}\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_STRING_BYTES", "10")]);
        let (_stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の総バイト数が上限を超えました"),
            "{mode}で f-string の最終 body に cumulative string bytes 上限が適用されていない: {stderr}"
        );
    }
}

#[test]
fn single_string_limit_gates_string_literal_in_both_engines() {
    // REV-015 Slice 2: 文字列リテラルは dispatch を経由しないが、materialize 時に
    // 課金される。6 byte の "123456" を上限 5 で拒否する。
    let source = "print(\"123456\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "5")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の長さが上限を超えました"),
            "{mode}で文字列リテラルに single string 上限が適用されていない: {stderr}"
        );
        assert!(
            !stdout.contains("123456"),
            "{mode}で拒否された文字列リテラルが出力された: {stdout}"
        );
    }
}

#[test]
fn single_string_limit_gates_concatenation_in_both_engines() {
    // REV-015 Slice 2: `+` 連結の結果 body も dispatch を経由しないが課金される。
    // "AAAAA"+"BBBBB" が 10 byte の結果を生成し、上限 8 で拒否する。オペランド
    // リテラルは各 5 byte で上限内なので、超過するのは連結結果である。
    let source = "print(\"AAAAA\" + \"BBBBB\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "8")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の長さが上限を超えました"),
            "{mode}で連結結果に single string 上限が適用されていない: {stderr}"
        );
        assert!(
            !stdout.contains("AAAAABBBBB"),
            "{mode}で拒否された連結結果が出力された: {stdout}"
        );
    }
}

#[test]
fn single_string_limit_gates_fstring_in_both_engines() {
    // REV-015 Slice 2: f-string の生成 body も dispatch を経由しないが課金される。
    // f"{x}{x}" が "123123"(6 byte) を生成し、上限 5 で拒否する。
    let source = "let x = 123\nprint(f\"{x}{x}\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SINGLE_STRING_BYTES", "5")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("文字列の長さが上限を超えました"),
            "{mode}で f-string に single string 上限が適用されていない: {stderr}"
        );
        assert!(
            !stdout.contains("123123"),
            "{mode}で拒否された f-string が出力された: {stdout}"
        );
    }
}

#[test]
fn single_source_limit_gates_root_source_in_both_engines() {
    // REV-015 Slice 2: root source の生 byte 長が max_single_source_bytes を
    // 超えると、両 engine で source 上限エラーになり 1 文も実行しない。
    // 入力は 10 byte 超で、上限 5 で拒否する。
    let source = "print(1234567890)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SINGLE_SOURCE_BYTES", "5")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("ソースの長さが上限を超えました"),
            "{mode}で single source 上限が適用されていない: {stderr}"
        );
        // 拒否された source は 1 文も実行されない。
        assert!(
            !stdout.contains("1234567890"),
            "{mode}で拒否された source が実行された: {stdout}"
        );
    }
}

#[test]
fn source_bytes_cumulative_limit_gates_across_inputs_in_both_engines() {
    // RSB-AT-04（fix-repl-submission-budget）: source の使用量は submission ごとに数える。
    // 1 行ずつの submission（9 byte）は累積で上限 10 を超えてもエラーにならず、
    // 1 つの submission（ブロックで複数行をまとめた入力）が上限を超えるとエラーを出して次の入力へ進む。
    let source = "print(1)\nprint(2)\nprint(3)\n\
                  if true\n    print(4)\nend\nprint(5)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_SOURCE_BYTES", "10")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr
                .matches("ソースの総バイト数が上限を超えました")
                .count(),
            1,
            "{mode}で上限超過の submission だけがエラーになるはず: {stderr}"
        );
        for expected in ["1\n", "2\n", "3\n", "5\n"] {
            assert!(
                stdout.contains(expected),
                "{mode}で {expected:?} が出ていない: {stdout}"
            );
        }
        assert!(
            !stdout.contains("4\n"),
            "{mode}で超過した submission が実行された: {stdout}"
        );
    }
}

#[test]
fn output_calls_limit_gates_print_in_both_engines() {
    // REV-015 Slice 2 (I-O accounting): print は output host call として課金される。
    // RSB-AT-04: 1 行ずつの submission（各 1 回）は累積 3 回でもエラーにならず、
    // 1 つの submission が上限 2 を 3 回の print で超えるとエラーを出して次の入力へ進む。
    let source = "print(1)\nprint(2)\nprint(3)\n\
                  if true\n    print(4)\n    print(5)\n    print(6)\nend\nprint(7)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_OUTPUT_CALLS", "2")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr
                .matches("output の呼び出し回数が上限を超えました")
                .count(),
            1,
            "{mode}で上限超過の submission だけがエラーになるはず: {stderr}"
        );
        for expected in ["1\n", "2\n", "3\n", "7\n"] {
            assert!(
                stdout.contains(expected),
                "{mode}で {expected:?} が出ていない: {stdout}"
            );
        }
    }
}

#[test]
fn output_bytes_limit_gates_print_in_both_engines() {
    // REV-015 Slice 2 (I-O accounting): print の payload byte が output_bytes へ課金される。
    // RSB-AT-04: "aaaaa"・"bbbbb" を 1 行ずつ出す submission は累積で上限 8 を超えてもエラーに
    // ならず、2 つの print を 1 つの submission にまとめると超えてエラーを出し、次の入力へ進む。
    let source = "print(\"aaaaa\")\nprint(\"bbbbb\")\n\
                  if true\n    print(\"ccccc\")\n    print(\"ddddd\")\nend\nprint(\"eeeee\")\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_OUTPUT_BYTES", "8")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert_eq!(
            stderr
                .matches("output の総バイト数が上限を超えました")
                .count(),
            1,
            "{mode}で上限超過の submission だけがエラーになるはず: {stderr}"
        );
        for expected in ["aaaaa\n", "bbbbb\n", "eeeee\n"] {
            assert!(
                stdout.contains(expected),
                "{mode}で {expected:?} が出ていない: {stdout}"
            );
        }
    }
}

#[test]
fn host_calls_limit_gates_filesystem_calls_in_both_engines() {
    // REV-015 Slice 2 (I-O accounting): filesystem builtin は host call として課金される。
    // stdio(print/input) は別 counter だが host_calls にも計上されるため、host_calls
    // 上限 0 では最初の print が host call として拒否される。両 engine で一致する。
    let source = "print(1)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_HOST_CALLS", "0")]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("host call の呼び出し回数が上限を超えました"),
            "{mode}で host calls 上限が適用されていない: {stderr}"
        );
        // host call 拒否は output 前に起きるため 1 は出力されない。
        assert!(
            !stdout.contains("tsumugi> 1") && !stdout.contains("tsumugi:vm> 1"),
            "{mode}で拒否された print が出力された: {stdout}"
        );
    }
}

#[test]
fn index_assign_recovers_and_writes_across_inputs_in_both_engines() {
    // 未定義targetはcompile errorではなくcatch可能なruntime errorとして扱い、
    // 入力をまたいでも同じbindingへ書き込めること。
    let source = "let shared = [1, 2]\n\
                  missing_target[0] = 1\n\
                  shared[0] = 9\nprint(shared)\n\
                  fn write_shared()\n    shared[1] = 8\nend\n\
                  write_shared()\nprint(shared)\n\
                  let capture = fn()\n    shared[0] = 7\nend\n\
                  capture()\nprint(shared)\n";

    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };

        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("未定義の変数または関数: missing_target"),
            "{mode}で未定義targetが報告されていない: {stderr}"
        );
        assert!(
            stdout.contains("[9, 2]\n"),
            "{mode}で失敗入力後のindex代入が実行されていない: {stdout}"
        );
        assert!(
            stdout.contains("[9, 8]\n"),
            "{mode}で関数内からのglobal index代入が反映されていない: {stdout}"
        );
        assert!(
            stdout.contains("[7, 8]\n"),
            "{mode}でclosureが同じbindingを更新していない: {stdout}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "{mode}でhost panic: {stderr}"
        );
    }
}

#[test]
fn context_builtins_reject_invalid_control_flow_and_exit_type() {
    let tree = run_repl_process(
        "fn stop(x)\n    break\nend\nprint(map([1], stop))\n",
        false,
        &[],
    );
    let (_, tree_stderr) = output_text(&tree);
    assert!(tree.status.success(), "tree REPLが異常終了: {tree_stderr}");
    assert!(
        tree_stderr.contains("break はループの中でのみ使用できます"),
        "callback内breakが暗黙nullになった: {tree_stderr}"
    );

    let vm = run_repl_process("exit(\"bad\")\nprint(\"alive\")\n", true, &[]);
    let (vm_stdout, vm_stderr) = output_text(&vm);
    assert!(vm.status.success(), "VM REPLが異常終了: {vm_stderr}");
    assert!(vm_stderr.contains("exit の第 1 引数は Int である必要があります: Str"));
    assert!(
        vm_stdout.contains("alive\n"),
        "不正なexitがprocessを終了した: {vm_stdout}"
    );
}

#[test]
fn vm_direct_recursive_callback_keeps_self_binding() {
    let output = run_repl_process(
        "fn down(n)\n    if n == 0\n        return 0\n    end\n    return down(n - 1)\nend\n\
         print(map([2], down))\n",
        true,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(
        stderr.is_empty(),
        "direct callbackの自己再帰に失敗: {stderr}"
    );
    assert!(stdout.contains("[0]\n"), "callback結果が不正: {stdout}");
}

#[test]
fn vm_try_unwind_preserves_existing_local_cell_promotion() {
    let output = run_repl_process(
        "fn demo()\n    let x = 1\n    let holder = null\n    try\n        holder = fn() x end\n        let bad = 1 / 0\n    catch e\n        print(e[\"type\"])\n    end\n    x = 2\n    return holder()\nend\n\
         print(demo())\n",
        true,
        &[],
    );
    let (stdout, stderr) = output_text(&output);

    assert!(output.status.success(), "VM REPLが異常終了: {stderr}");
    assert!(stderr.is_empty(), "catch済みエラー以外が発生: {stderr}");
    assert!(
        stdout.contains("zero_division\n"),
        "try内エラーがcatchされていない: {stdout}"
    );
    assert!(
        stdout.contains("2\n"),
        "try内で初めてcell化した既存localとescape closureが分離: {stdout}"
    );
}

// =============================================================
// リグレッションテスト: CLI・標準I/Oのhost panic経路（AUD-035）
// =============================================================

/// 出力先が閉じた状態（`tsumugi script.tsg | head -1` 相当）でも
/// `println!`のpanicでホストを落とさず、構造化エラーとして報告する。
#[test]
fn print_reports_closed_output_without_host_panic() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let dir = TestDir::new(&format!(
            "closed-output-{}",
            if use_vm { "vm" } else { "tree" }
        ));
        let script = std::path::Path::new(dir.as_str()).join("many_prints.tsg");
        std::fs::write(&script, "for i in range(0, 100000)\n    print(i)\nend\n")
            .unwrap_or_else(|error| panic!("{mode}: スクリプトを書けません: {error}"));

        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command
            .arg(&script)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{mode}: 起動に失敗: {error}"));

        // 1行だけ読み、残りを読まずに読み取り側を閉じる（パイプ切断）
        {
            use std::io::BufRead as _;
            let stdout = child
                .stdout
                .take()
                .unwrap_or_else(|| panic!("{mode}: stdoutを取得できません"));
            let mut reader = std::io::BufReader::new(stdout);
            let mut first_line = String::new();
            reader.read_line(&mut first_line).ok();
        }

        let output = wait_with_timeout(child, DEFAULT_TIMEOUT, &format!("{mode} closed output"));
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

        assert!(
            !stderr.contains("panicked at"),
            "{mode}: 出力先の切断でhost panicが発生: {stderr}"
        );
        assert!(
            !output.status.success(),
            "{mode}: 出力失敗が成功扱いになっています: {stderr}"
        );
        // C4（Phase 2）以降、print の broken pipe は Stdout adapter 経由の canonical
        // `host` error として報告される（従来の Io error message から変更）。panic せず
        // 構造化エラーになる AUD-035 の意図は不変。
        assert!(
            stderr.contains("host function の実行に失敗しました: print (stdout)"),
            "{mode}: 構造化された出力エラーが報告されていません: {stderr}"
        );
    }
}

/// 非UTF-8のargvで`std::env::args()`がpanicせず、診断して終了する。
#[cfg(unix)]
#[test]
fn rejects_non_utf8_argument_without_host_panic() {
    use std::os::unix::ffi::OsStrExt as _;

    let invalid = std::ffi::OsStr::from_bytes(&[0xff, 0xfe]);
    let child = Command::new(tsumugi_bin())
        .arg(invalid)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("起動に失敗: {error}"));

    let output = wait_with_timeout(child, DEFAULT_TIMEOUT, "non-utf8 argv");
    let stderr = normalize(&stderr_without_vm_warning(&output.stderr));

    assert!(
        !stderr.contains("panicked at"),
        "非UTF-8のargvでhost panicが発生: {stderr}"
    );
    assert!(
        !output.status.success(),
        "非UTF-8のargvが成功扱いになっています: {stderr}"
    );
    assert!(
        stderr.contains("UTF-8"),
        "UTF-8でないことを説明する診断がありません: {stderr}"
    );
}

// =============================================================
// リグレッションテスト: import の評価時点（AUD-030）
// =============================================================

/// 実行前に解決するため、失敗した import の手前で副作用が起きない。
/// また、実行が完了しなかったモジュールは未解決へ戻り、再度 import できる。
#[test]
fn repl_resolves_imports_before_execution_in_both_engines() {
    let dir = TestDir::new("import-timing");
    let module = std::path::Path::new(dir.as_str()).join("boom.tsg");
    std::fs::write(&module, "print(\"MOD-TOP\")\nlet boom = 1 / 0\n")
        .unwrap_or_else(|error| panic!("モジュールを書けません: {error}"));
    let import_root = format!("default={}", dir.as_str());

    let source = "print(\"BEFORE\")\nimport \"boom.tsg\"\nimport \"boom.tsg\"\nprint(\"AFTER\")\n"
        .to_string();

    let mut outputs = Vec::new();
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process_with_args(
            &source,
            use_vm,
            &[],
            &["--allow-import-root", &import_root],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        // 失敗したimportは未解決へ戻るため、2回目のimportで再実行される
        assert_eq!(
            visible.iter().filter(|line| **line == "MOD-TOP").count(),
            2,
            "{mode}: 実行が完了しなかったmoduleを再importできていません: {stdout}"
        );
        assert_eq!(
            stderr.matches("ゼロ除算").count(),
            2,
            "{mode}: 2回目のimportでmoduleが再実行されていません: {stderr}"
        );
        outputs.push(visible.join("\n"));
    }

    assert_eq!(
        outputs[0], outputs[1],
        "treeとVMでimportの観測結果が異なります"
    );
}

// =============================================================
// fix-repl-import-gate（capability-model §10）: REPL の import は submission ごとに link の
// resolver gate を通り、link の graph から展開する。tree と --vm は同じ入力で同じ結果になる。
// =============================================================

/// tree と --vm に同じ REPL 入力を与え、(プロンプトを除いた stdout 行, stderr, exit code) を返す。
/// 2 つの結果が一致することはこの関数が確かめる。
fn run_repl_both_engines(
    cwd: &str,
    source: &str,
    envs: &[(&str, &str)],
    args: &[&str],
) -> (Vec<String>, String, Option<i32>) {
    run_repl_both_engines_with(cwd, source, envs, args, || {})
}

/// [`run_repl_both_engines`] に、各 engine の実行の前に呼ぶ準備（fixture の作り直し）を足した版。
fn run_repl_both_engines_with(
    cwd: &str,
    source: &str,
    envs: &[(&str, &str)],
    args: &[&str],
    prepare: impl Fn(),
) -> (Vec<String>, String, Option<i32>) {
    let mut results = Vec::new();
    for use_vm in [false, true] {
        prepare();
        let output = run_repl_process_in(Some(cwd), source, use_vm, envs, args);
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm)
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        assert!(
            !stderr.contains("panicked at"),
            "[vm={use_vm}] host panic: {stderr}"
        );
        results.push((visible, stderr, output.status.code()));
    }
    assert_eq!(results[0], results[1], "tree と --vm の結果が異なります");
    results.remove(0)
}

/// RIG-AT-01: `--allow-import-root` なしの REPL の import は `Denied`（file/stdin と同じ診断）。
/// module の top-level の効果は出ず、続く submission は実行され、EOF で exit 0。
#[test]
fn rig_at_01_repl_import_without_grant_is_denied_in_both_engines() {
    let dir = TestDir::new("rig01");
    std::fs::write(dir.path.join("m.tsg"), "print(\"MOD-TOP\")\n").unwrap();
    let (visible, stderr, code) =
        run_repl_both_engines(dir.as_str(), "import \"m.tsg\"\nprint(1)\n", &[], &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        stderr.contains("module resolver が許可されていません"),
        "Denied の診断が出ていません: {stderr}"
    );
    assert!(
        stderr.contains("--allow-import-root"),
        "対処の案内がありません: {stderr}"
    );
    assert!(!visible.iter().any(|l| l == "MOD-TOP"), "{visible:?}");
    assert!(visible.iter().any(|l| l == "1"), "{visible:?}");
}

/// RIG-AT-02: grant あり。import した名前が後の submission から使え、同じ import を再度書いても
/// top-level の効果は 1 回だけ。
#[test]
fn rig_at_02_repl_import_with_grant_spans_submissions_in_both_engines() {
    let dir = TestDir::new("rig02");
    std::fs::write(dir.path.join("m.tsg"), "print(\"MOD-TOP\")\nlet v = 5\n").unwrap();
    let root = format!("default={}", dir.as_str());
    let (visible, stderr, code) = run_repl_both_engines(
        dir.as_str(),
        "import \"m.tsg\"\nprint(v)\nimport \"m.tsg\"\nprint(v + 1)\n",
        &[],
        &["--allow-import-root", &root],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.is_empty(), "予期しない診断: {stderr}");
    assert_eq!(visible, ["MOD-TOP", "5", "6"]);
}

/// RIG-AT-03: (a) runtime error で終わった module は巻き戻され再展開される、(b) 展開の途中で
/// 失敗した（compile/実行前に失敗した）module も同様、(c) 展開済みの module の内容が変わると
/// 1 文も実行せずに hash の食い違いで失敗し、session は続く。
#[test]
fn rig_at_03_repl_rolls_back_failed_imports_and_checks_hash_in_both_engines() {
    let dir = TestDir::new("rig03");
    let write_fixtures = || {
        std::fs::write(
            dir.path.join("boom.tsg"),
            "print(\"MOD-TOP\")\nlet boom = 1 / 0\n",
        )
        .unwrap();
        std::fs::write(dir.path.join("brk.tsg"), "let q = 1\nbreak\n").unwrap();
        std::fs::write(dir.path.join("m.tsg"), "print(\"OLD\")\n").unwrap();
    };
    let root = format!("default={}", dir.as_str());
    let data = format!("data={}", dir.as_str());
    let source = concat!(
        // (a) runtime error → 巻き戻し → 再展開で MOD-TOP がもう一度出る
        "import \"boom.tsg\"\n",
        "import \"boom.tsg\"\n",
        // (b) 実行に入る前に失敗する module（VM は compile error、tree は実行の最初で失敗）
        "import \"brk.tsg\"\n",
        "import \"brk.tsg\"\n",
        // (c) 展開済みの m.tsg を書き換えてから再度 import する
        "import \"m.tsg\"\n",
        "write_file(\"@data/m.tsg\", \"print(\\\"NEW\\\")\\n\")\n",
        "import \"m.tsg\"\n",
        "print(\"AFTER\")\n",
    );
    let (visible, stderr, code) = run_repl_both_engines_with(
        dir.as_str(),
        source,
        &[],
        &[
            "--allow-import-root",
            &root,
            "--fs-root",
            &data,
            "--fs-op",
            "data=write,create",
        ],
        write_fixtures,
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        visible.iter().filter(|l| *l == "MOD-TOP").count(),
        2,
        "(a): {visible:?}"
    );
    assert_eq!(stderr.matches("ゼロ除算").count(), 2, "(a): {stderr}");
    assert_eq!(
        stderr
            .matches("break はループの中でのみ使用できます")
            .count(),
        2,
        "(b): {stderr}"
    );
    assert_eq!(
        visible.iter().filter(|l| *l == "OLD").count(),
        1,
        "(c): {visible:?}"
    );
    assert!(!visible.iter().any(|l| l == "NEW"), "(c): {visible:?}");
    assert!(
        stderr.contains("別の内容で既に展開されています"),
        "(c) hash の食い違いの失敗が出ていません: {stderr}"
    );
    assert!(visible.iter().any(|l| l == "AFTER"), "{visible:?}");
}

/// RIG-AT-05（subprocess 部分）: `TSUMUGI_SANDBOX` を import root と関係の無いディレクトリにしても、
/// REPL の import の成否は `--allow-import-root` だけで決まる（tree と --vm で一致）。
#[test]
fn rig_at_05_repl_import_ignores_tsumugi_sandbox_in_both_engines() {
    let dir = TestDir::new("rig05");
    std::fs::write(dir.path.join("m.tsg"), "let v = 42\n").unwrap();
    let unrelated = TestDir::new("rig05-unrelated");
    let root = format!("default={}", dir.as_str());
    let envs = [("TSUMUGI_SANDBOX", unrelated.as_str())];
    // grant あり: sandbox が無関係なディレクトリでも import は成功する。
    let (visible, stderr, code) = run_repl_both_engines(
        dir.as_str(),
        "import \"m.tsg\"\nprint(v)\n",
        &envs,
        &["--allow-import-root", &root],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        !stderr.contains("sandbox") && !stderr.contains("サンドボックス"),
        "{stderr}"
    );
    assert_eq!(visible, ["42"]);
    // grant なし: sandbox が CWD を含んでいても import は Denied。
    let envs = [("TSUMUGI_SANDBOX", dir.as_str())];
    let (visible, stderr, _) =
        run_repl_both_engines(dir.as_str(), "import \"m.tsg\"\nprint(1)\n", &envs, &[]);
    assert!(
        stderr.contains("module resolver が許可されていません"),
        "{stderr}"
    );
    assert_eq!(visible, ["1"]);
}

// =============================================================
// AUD-024: REPL submission transaction
//
// 未捕捉ランタイムエラーで終了した入力は、その入力が変更した全 language-state を
// 入力開始時点へ巻き戻す。正常完了と catch されて完了した入力は commit する。
// stdout・ファイル書き込み等の外部効果は巻き戻さない。tree/VM で挙動を揃える。
//
// 1入力を1 submission にするため、変更文と失敗文を `if true ... end` ブロックへ
// まとめる（REPL は未閉じブロックを継続入力として1 submission に束ねる）。
// =============================================================

/// 未捕捉エラーが binding（新規let・再宣言・代入・fn）の変更を巻き戻す。
#[test]
fn aud024_repl_rolls_back_bindings_on_uncaught_error() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let x = 1\n\
             let y = 10\n\
             fn f()\n    return 100\nend\n\
             if true\n\
                 x = 2\n\
                 let y = 20\n\
                 fn f()\n    return 200\nend\n\
                 let z = 3\n\
                 let bad = undefined_var\n\
             end\n\
             print(x)\n\
             print(y)\n\
             print(f())\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("未定義の変数または関数: undefined_var"),
            "{mode}: 元のruntime errorがない: {stderr}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        // 代入・再宣言・fn再定義がすべて巻き戻る。新規let zは公開されない。
        assert_eq!(
            visible,
            vec!["1", "10", "100"],
            "{mode}: bindingが巻き戻っていない: {stdout}"
        );
    }
}

/// 未捕捉エラーが collection（list/dict/index代入/push/pop/ネスト）の変更を巻き戻す。
#[test]
fn aud024_repl_rolls_back_collections_on_uncaught_error() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let xs = [1, 2, 3]\n\
             let d = {\"a\": 1}\n\
             let nested = [[0], [0]]\n\
             if true\n\
                 xs[0] = 99\n\
                 push(xs, 4)\n\
                 pop(xs)\n\
                 d[\"b\"] = 2\n\
                 nested[0][0] = 5\n\
                 let bad = undefined_var\n\
             end\n\
             print(xs)\n\
             print(d)\n\
             print(nested)\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        assert_eq!(
            visible,
            vec!["[1, 2, 3]", "{\"a\": 1}", "[[0], [0]]"],
            "{mode}: collectionが巻き戻っていない: {stdout}"
        );
    }
}

/// 未捕捉エラーが closure と共有する cell（captured/upvalue）の変更を巻き戻す。
/// binding と closure の両方が入力開始時点の値を見る。
#[test]
fn aud024_repl_rolls_back_captured_cell_on_uncaught_error() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let count = 0\n\
             let get = fn() count end\n\
             if true\n\
                 count = 100\n\
                 let bad = undefined_var\n\
             end\n\
             print(count)\n\
             print(get())\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        assert_eq!(
            visible,
            vec!["0", "0"],
            "{mode}: 共有cellが巻き戻らず、bindingとclosureで値がずれた: {stdout}"
        );
    }
}

/// catch されて正常完了した入力は commit する（binding・collection とも保持）。
#[test]
fn aud024_repl_commits_caught_then_completed() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let xs = [1, 2, 3]\n\
             let a = 10\n\
             try\n\
                 xs[0] = 99\n\
                 a = 999\n\
                 let bad = undefined_var\n\
             catch e\n\
                 a = 555\n\
             end\n\
             print(xs)\n\
             print(a)\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            stderr.is_empty(),
            "{mode}: 捕捉済みエラー以外が発生: {stderr}"
        );
        // catch前の変更(xs[0]=99)もcatch内の代入(a=555)も残る。
        assert_eq!(
            visible,
            vec!["[99, 2, 3]", "555"],
            "{mode}: caught後の状態がcommitされていない: {stdout}"
        );
    }
}

/// 正常完了した入力は commit し、次入力から変更が見える。
#[test]
fn aud024_repl_commits_normal_completion() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let x = [1, 2, 3]\n\
             x[0] = 42\n\
             push(x, 4)\n\
             print(x)\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(stderr.is_empty(), "{mode}: 予期しないエラー: {stderr}");
        assert_eq!(
            visible,
            vec!["[42, 2, 3, 4]"],
            "{mode}: 正常入力がcommitされていない: {stdout}"
        );
    }
}

/// 関数呼び出し内で発生した未捕捉エラーも、呼び出し前の top-level 変更を巻き戻す。
#[test]
fn aud024_repl_rolls_back_when_error_in_function_call() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let g = 1\n\
             fn boom()\n    let bad = 1 / 0\nend\n\
             if true\n\
                 g = 2\n\
                 boom()\n\
             end\n\
             print(g)\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            stderr.contains("ゼロ除算"),
            "{mode}: runtime errorがない: {stderr}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        assert_eq!(
            visible,
            vec!["1"],
            "{mode}: 呼び出し前のtop-level変更が巻き戻っていない: {stdout}"
        );
    }
}

/// 外部効果（stdout）は巻き戻さない。失敗入力中の print 出力は残る。
#[test]
fn aud024_repl_does_not_roll_back_external_effects() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(
            "let x = 1\n\
             if true\n\
                 print(\"SIDE_EFFECT\")\n\
                 x = 2\n\
                 let bad = undefined_var\n\
             end\n\
             print(x)\n",
            use_vm,
            &[],
        );
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        assert!(output.status.success(), "{mode}: REPLが異常終了: {stderr}");
        assert!(
            !stderr.contains("panicked at"),
            "{mode}: host panicが発生: {stderr}"
        );
        // language-state（x）は巻き戻るが、既に出力したstdoutは残る。
        // SIDE_EFFECT は継続入力中の print なので継続プロンプトと同じ行に出る。
        // 行分割せず stdout 全体で出力の有無を確認する。
        assert!(
            stdout.contains("SIDE_EFFECT"),
            "{mode}: 完了済みの外部効果が消えた: {stdout}"
        );
        assert!(
            visible.contains(&"1"),
            "{mode}: language-stateが巻き戻っていない: {stdout}"
        );
        assert!(
            !visible.contains(&"2"),
            "{mode}: 失敗入力の変更が残留: {stdout}"
        );
    }
}

// =============================================================
// リグレッションテスト: CLI script 引数と args()（AUD-018）
// =============================================================

/// スクリプトファイルを引数付きで実行し、tree/VM 両方の stdout を返す。
fn run_file_with_args(dir: &TestDir, source: &str, script_args: &[&str]) -> (String, String) {
    let script = std::path::Path::new(dir.as_str()).join("prog.tsg");
    std::fs::write(&script, source)
        .unwrap_or_else(|error| panic!("スクリプトを書けません: {error}"));

    let mut outputs = Vec::new();
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command.arg(&script);
        for arg in script_args {
            command.arg(arg);
        }
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{mode}: 起動に失敗: {error}"));
        let output = wait_with_timeout(child, DEFAULT_TIMEOUT, &format!("cli-args [{mode}]"));
        assert!(
            output.status.success(),
            "{mode}: 実行に失敗しました: {}",
            normalize(&stderr_without_vm_warning(&output.stderr))
        );
        outputs.push(normalize(&String::from_utf8_lossy(&output.stdout)));
    }
    (outputs.remove(0), outputs.remove(0))
}

/// `args()` はスクリプトパスの後ろに続く引数を順序どおり返し、tree/VM で一致する。
#[test]
fn args_returns_script_arguments_in_both_engines() {
    let dir = TestDir::new("cli-args-basic");
    let source = "let a = args()\nprint(len(a))\nfor x in a\n    print(x)\nend\n";
    let (tree, vm) = run_file_with_args(&dir, source, &["alpha", "beta", "gamma"]);

    assert_eq!(tree, "3\nalpha\nbeta\ngamma", "tree の args() が不正");
    assert_eq!(tree, vm, "tree/VM で args() の結果が一致しません");
}

/// 引数なしのときは空リストを返す。
#[test]
fn args_is_empty_without_script_arguments() {
    let dir = TestDir::new("cli-args-empty");
    let source = "print(len(args()))\n";
    let (tree, vm) = run_file_with_args(&dir, source, &[]);

    assert_eq!(tree, "0", "引数なしで空リストになりません");
    assert_eq!(tree, vm, "tree/VM で args() の結果が一致しません");
}

/// スクリプトパスより後ろの `--vm` は backend option ではなく script arg として渡す。
#[test]
fn tokens_after_script_are_passed_verbatim() {
    let dir = TestDir::new("cli-args-verbatim");
    let source = "for x in args()\n    print(x)\nend\n";
    // tree で実行しつつ、script arg として "--vm" と "--" を渡す
    let (tree, vm) = run_file_with_args(&dir, source, &["--vm", "--", "-"]);

    assert_eq!(
        tree, "--vm\n--\n-",
        "script 後の token が verbatim に渡りません"
    );
    assert_eq!(tree, vm, "tree/VM で args() の結果が一致しません");
}

/// `-` は stdin から source 全体を読み、続く token を script args とする。
#[test]
fn dash_reads_source_from_stdin_with_args() {
    use std::io::Write as _;

    let source = "for x in args()\n    print(x)\nend\n";

    let mut outputs = Vec::new();
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut command = Command::new(tsumugi_bin());
        if use_vm {
            command.arg("--vm");
        }
        command
            .arg("-")
            .arg("one")
            .arg("two")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{mode}: 起動に失敗: {error}"));
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(source.as_bytes())
            .unwrap_or_else(|error| panic!("{mode}: stdin へ書けません: {error}"));

        let output = wait_with_timeout(child, DEFAULT_TIMEOUT, &format!("cli-stdin [{mode}]"));
        assert!(
            output.status.success(),
            "{mode}: stdin script の実行に失敗: {}",
            normalize(&stderr_without_vm_warning(&output.stderr))
        );
        outputs.push(normalize(&String::from_utf8_lossy(&output.stdout)));
    }

    assert_eq!(outputs[0], "one\ntwo", "stdin script の args() が不正");
    assert_eq!(outputs[0], outputs[1], "tree/VM で args() が一致しません");
}

// =============================================================
// phase1-emb-gate-cli-args-exit: Phase 1 の gate の EMB-AT-15・EMB-AT-16（embedding-api §15）
// =============================================================

/// CLI を 1 回起動した結果（exit code・正規化した stdout・`--vm` の warning を除いた stderr）。
struct CliRun {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    elapsed: std::time::Duration,
}

/// `tsumugi [--vm] <args...>` を起動する。`stdin` を渡すとその bytes を書いて閉じる。
fn run_cli(
    use_vm: bool,
    args: &[&std::ffi::OsStr],
    envs: &[(&str, &str)],
    stdin: Option<&[u8]>,
    timeout: std::time::Duration,
    context: &str,
) -> CliRun {
    use std::io::Write as _;

    let mut command = Command::new(tsumugi_bin());
    if use_vm {
        command.arg("--vm");
    }
    command
        .args(args)
        .stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let started = std::time::Instant::now();
    let mut child = command
        .spawn()
        .unwrap_or_else(|error| panic!("{context}: 起動に失敗: {error}"));
    if let Some(bytes) = stdin {
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(bytes)
            .unwrap_or_else(|error| panic!("{context}: stdin へ書けません: {error}"));
    }
    // 制限時間を超えたら `wait_with_timeout` が子 process を kill して wait し、テストを失敗させる。
    let output = wait_with_timeout(child, timeout, context);
    CliRun {
        code: output.status.code(),
        stdout: normalize(&String::from_utf8_lossy(&output.stdout)),
        stderr: normalize(&stderr_without_vm_warning(&output.stderr)),
        elapsed: started.elapsed(),
    }
}

fn os(arg: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(arg)
}

/// ECA-AT-01（EMB-AT-15 の (a)〜(e)）: 引数 0・1・複数・`--`・stdin・非 UTF-8 が `args()` と exit code に
/// 写る。tree と `--vm` の両方で exit code・stdout・stderr を完全一致で確かめる。
#[test]
fn eca_at_01_cli_arguments_reach_args_in_both_engines() {
    let dir = TestDir::new("eca-at-01");
    let script = dir.path.join("s.tsg");
    std::fs::write(&script, "print(args())\n").expect("スクリプトの作成に失敗");
    let script = script.to_str().expect("utf8 path").to_string();

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        // (引数列, stdin, 期待する stdout)
        type ArgCase<'a> = (Vec<&'a str>, Option<&'a [u8]>, &'a str);
        let cases: Vec<ArgCase<'_>> = vec![
            // (a) 0 個
            (vec![&script], None, "[]"),
            // (b) 1 個
            (vec![&script, "one"], None, "[\"one\"]"),
            // (c) 複数
            (
                vec![&script, "alpha", "beta", "gamma"],
                None,
                "[\"alpha\", \"beta\", \"gamma\"]",
            ),
            // (d) SCRIPT の前の `--` は option 解析を終え、次の token を SCRIPT にする
            (vec!["--", &script, "--help"], None, "[\"--help\"]"),
            // (d) SCRIPT の後ろの `--` は再解釈されず引数になる
            (
                vec![&script, "--", "--vm", "-"],
                None,
                "[\"--\", \"--vm\", \"-\"]",
            ),
            // stdin の script と 2 個
            (
                vec!["-", "one", "two"],
                Some(b"print(args())\n".as_slice()),
                "[\"one\", \"two\"]",
            ),
        ];
        for (args, stdin, expected) in cases {
            let os_args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
            let context = format!("eca_at_01 [{mode}] {args:?}");
            let run = run_cli(use_vm, &os_args, &[], stdin, DEFAULT_TIMEOUT, &context);
            assert_eq!(run.code, Some(0), "{context}: exit code");
            assert_eq!(run.stdout, expected, "{context}: stdout");
            assert_eq!(run.stderr, "", "{context}: stderr");
        }
    }
}

/// ECA-AT-01 の (e): 非 UTF-8 の token は SCRIPT の位置でも script 引数の位置でも、script 開始前に
/// stderr へ診断して exit 1（§12 の結果表の UTF-8 の行）。
#[cfg(unix)]
#[test]
fn eca_at_01_cli_non_utf8_argument_exits_one_before_script_starts() {
    use std::os::unix::ffi::OsStrExt as _;

    let dir = TestDir::new("eca-at-01-non-utf8");
    let script = dir.path.join("s.tsg");
    std::fs::write(&script, "print(1)\n").expect("スクリプトの作成に失敗");
    let invalid = std::ffi::OsStr::from_bytes(&[0xff, 0xfe]);

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let positions: [(&str, Vec<&std::ffi::OsStr>); 2] = [
            ("SCRIPT の位置", vec![invalid]),
            ("script 引数の位置", vec![script.as_os_str(), invalid]),
        ];
        for (label, args) in positions {
            let context = format!("eca_at_01 non-utf8 [{mode}] {label}");
            let run = run_cli(use_vm, &args, &[], None, DEFAULT_TIMEOUT, &context);
            assert_eq!(run.code, Some(1), "{context}: exit code");
            assert_eq!(run.stdout, "", "{context}: script が始まっていない");
            assert_eq!(
                run.stderr, "エラー: コマンドライン引数はUTF-8で指定してください",
                "{context}: stderr"
            );
        }
    }
}

/// ECA-AT-03（EMB-AT-16 の、今の CLI で起こせる outcome と結果表の下 2 行）: 入力ごとの exit code を
/// `Some(N)` で、stdout と stderr を完全一致（OS の文言だけ `{*}`）で確かめる。tree と `--vm` の両方。
#[test]
fn eca_at_03_cli_exit_codes_match_outcome_mapping() {
    let dir = TestDir::new("eca-at-03");
    let write = |name: &str, source: &str| -> String {
        let path = dir.path.join(name);
        std::fs::write(&path, source).expect("スクリプトの作成に失敗");
        path.to_str().expect("utf8 path").to_string()
    };
    let completed = write("completed.tsg", "print(1)\n");
    let exited = write("exited.tsg", "exit(7)\n");
    let runtime = write("runtime.tsg", "print(1 / 0)\n");
    let budget = write("budget.tsg", "let i = 0\nwhile true\n  i = i + 1\nend\n");
    let import = write("import.tsg", "import \"./nope.tsg\"\n");
    let compile = write("compile.tsg", "let =\n");
    let missing = dir
        .path
        .join("missing.tsg")
        .to_str()
        .expect("utf8")
        .to_string();
    let import_root = format!("m={}", dir.as_str());
    let steps_warning = "警告: 環境変数 TSUMUGI_MAX_STEPS による実行予算の上書きは非推奨であり、将来のバージョンで削除されます";

    struct Case {
        label: &'static str,
        args: Vec<String>,
        envs: Vec<(&'static str, &'static str)>,
        stdin: Option<&'static [u8]>,
        code: i32,
        stdout: &'static str,
        stderr: String,
    }
    let cases = vec![
        Case {
            label: "Completed",
            args: vec![completed],
            envs: vec![],
            stdin: None,
            code: 0,
            stdout: "1",
            stderr: String::new(),
        },
        Case {
            label: "Exited",
            args: vec!["--allow-exit".into(), exited],
            envs: vec![],
            stdin: None,
            code: 7,
            stdout: "",
            stderr: String::new(),
        },
        Case {
            label: "RuntimeError",
            args: vec![runtime],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: "1行目: ゼロ除算".into(),
        },
        Case {
            label: "BudgetExceeded",
            args: vec![budget],
            envs: vec![("TSUMUGI_MAX_STEPS", "1000")],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: format!("{steps_warning}\n3行目: ステップ上限に達しました (上限: 1000)"),
        },
        Case {
            label: "Denied",
            args: vec![import.clone()],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: "エラー: import がありますが module resolver が許可されていません。`--allow-import-root NAME=PATH` で import root を指定してください。".into(),
        },
        Case {
            label: "LinkError",
            args: vec!["--allow-import-root".into(), import_root, import],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: "import 解決エラー: invalid_import_specifier".into(),
        },
        Case {
            label: "compile error",
            args: vec![compile],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: "1行目: let の後に識別子が必要です。got: Assign".into(),
        },
        Case {
            label: "CLI usage error",
            args: vec!["--no-such-option".into()],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: format!("エラー: 不明なオプションです: --no-such-option\n{USAGE_TEXT}"),
        },
        Case {
            label: "file read error",
            args: vec![missing.clone()],
            envs: vec![],
            stdin: None,
            code: 1,
            stdout: "",
            stderr: format!("エラー: ファイルを開けません: {missing} ({{*}})"),
        },
        Case {
            label: "stdin read error",
            args: vec!["-".into()],
            envs: vec![],
            stdin: Some(&[0xff, 0xfe]),
            code: 1,
            stdout: "",
            stderr: "エラー: 標準入力から読み取れません: {*}".into(),
        },
    ];

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        for case in &cases {
            let context = format!("eca_at_03 [{mode}] {}", case.label);
            let os_args: Vec<&std::ffi::OsStr> = case.args.iter().map(|a| os(a)).collect();
            let run = run_cli(
                use_vm,
                &os_args,
                &case.envs,
                case.stdin,
                DEFAULT_TIMEOUT,
                &context,
            );
            assert_eq!(run.code, Some(case.code), "{context}: exit code");
            assert_eq!(run.stdout, case.stdout, "{context}: stdout");
            assert!(
                matches_expected(&run.stderr, &case.stderr),
                "{context}: stderr\n--- 実際 ---\n{}\n--- 期待 ---\n{}",
                run.stderr,
                case.stderr
            );
        }
    }
}

/// ECA-AT-04（Q2=A、EMB-AT-16 の `DeadlineExceeded`）: tree の CLI は `BudgetConfig::standard` の
/// 30 秒の deadline で止まり exit 1。待つ上限は 90 秒で、超えたら `wait_with_timeout` が子 process を
/// kill して wait し、テストを失敗させる。`--vm` は deadline を持たない（cli-vm-engine-route の範囲）ので
/// tree だけ。
#[test]
fn eca_at_04_tree_cli_deadline_exceeded_exits_one() {
    let dir = TestDir::new("eca-at-04");
    let script = dir.path.join("loop.tsg");
    std::fs::write(&script, "let i = 0\nwhile true\n  i = i + 1\nend\n")
        .expect("スクリプトの作成に失敗");
    let script = script.to_str().expect("utf8 path").to_string();
    let context = "eca_at_04 [tree] DeadlineExceeded";

    let run = run_cli(
        false,
        &[os(&script)],
        &[("TSUMUGI_MAX_STEPS", "18000000000000000000")],
        None,
        std::time::Duration::from_secs(90),
        context,
    );
    assert_eq!(run.code, Some(1), "{context}: exit code");
    assert_eq!(run.stdout, "", "{context}: stdout");
    assert_eq!(
        run.stderr,
        "警告: 環境変数 TSUMUGI_MAX_STEPS による実行予算の上書きは非推奨であり、将来のバージョンで削除されます\n実行 deadline を超過しました",
        "{context}: stderr"
    );
    assert!(
        run.elapsed >= std::time::Duration::from_secs(30),
        "{context}: 30 秒の deadline より前に止まりました: {:?}",
        run.elapsed
    );
}

// =============================================================
// AUD-033: 未完結REPL入力でのEOF診断（semantic-decisions §8）
// =============================================================

/// 継続入力 buffer を残したまま EOF（stdin 切断）を送る REPL の終了コードと
/// stderr 診断を取得する。tree/VM 両方で呼ぶ。
fn repl_eof_result(source: &str, use_vm: bool) -> (i32, String) {
    let output = run_repl_process(source, use_vm, &[]);
    let (_stdout, stderr) = output_text(&output);
    let code = output.status.code().unwrap_or(-1);
    (code, stderr)
}

#[test]
fn aud033_incomplete_block_at_eof_reports_and_fails() {
    // if/fn/while/for/try と複数行 lambda を未完結のまま EOF する。
    // tree/VM とも parse 診断を stderr へ出し、終了コード 1 で終了する。
    let cases = [
        ("if", "if true\n"),
        ("fn", "fn f()\n"),
        ("while", "while x\n"),
        ("for", "for x in [1, 2]\n"),
        ("try", "try\n"),
        ("multiline_lambda", "let g = fn(x)\n"),
    ];

    for (label, source) in cases {
        let (tree_code, tree_err) = repl_eof_result(source, false);
        let (vm_code, vm_err) = repl_eof_result(source, true);

        assert_eq!(
            tree_code, 1,
            "tree [{label}] は終了コード 1 であるべき: {tree_err}"
        );
        assert_eq!(
            vm_code, 1,
            "VM [{label}] は終了コード 1 であるべき: {vm_err}"
        );

        assert!(
            tree_err.contains("入力が未完結です"),
            "tree [{label}] に未完結診断がない: {tree_err}"
        );
        // tree/VM で診断全文が一致する（§8.7 受入基準）。
        assert_eq!(
            tree_err, vm_err,
            "[{label}] tree/VM の診断が一致しない\ntree: {tree_err}\nvm:   {vm_err}"
        );
    }
}

#[test]
fn aud033_empty_buffer_at_eof_exits_zero() {
    // 空 buffer での EOF は出力を壊さず正常終了（0）。
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let (code, stderr) = repl_eof_result("", use_vm);
        assert_eq!(
            code, 0,
            "{mode}: 空 buffer の EOF は 0 であるべき: {stderr}"
        );
        assert!(
            !stderr.contains("入力が未完結です"),
            "{mode}: 空 buffer で未完結診断を出してはならない: {stderr}"
        );
    }
}

#[test]
fn aud033_comment_only_buffer_at_eof_exits_zero() {
    // コメントのみの入力は完結扱い（継続 buffer にならない）。EOF で正常終了する。
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let (code, stderr) = repl_eof_result("# just a comment\n", use_vm);
        assert_eq!(code, 0, "{mode}: コメントのみは 0 であるべき: {stderr}");
        assert!(
            !stderr.contains("入力が未完結です"),
            "{mode}: コメントのみで未完結診断を出してはならない: {stderr}"
        );
    }
}

#[test]
fn repl_context_baseline_heap_limit_rejects_next_input_before_executing() {
    // REV-015 Slice 2（§5.2 context baseline / §15.2 heap）:
    // 最初の入力で大きな List を変数へ束縛して context state を作る。次の入力は Link
    // フェーズで baseline live heap を走査し、上限を超えるため 1 文も実行せずに拒否される。
    // 拒否された入力の副作用（print）は出ない。tree/VM で観測挙動を一致させる。
    //
    // per-allocation 課金（REV-015 案A）導入後は、100 要素 List（list_body = 24 + 32*100
    // = 3224 byte）を作る `range(0, 100)` の allocation 自体が上限 500 を超えて catch 不能
    // terminal になる。各行は独立した REPL 入力なので:
    //   入力1 `let big = range(0, 100)` … heap 超過で失敗、`big` は rollback される
    //   入力2 `print(len(big))`         … `big` 未定義エラー（len(=数値) は出力されない）
    // heap 上限診断が観測され、`big` の長さ（100）は決して出力されない。REPL は入力単位で
    // 継続し正常終了する。tree/VM で観測挙動を一致させる。
    let source = concat!("let big = range(0, 100)\n", "print(len(big))\n");

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_LIVE_HEAP_BYTES", "500")]);
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);

        // REPL 自体は後続入力を続行して正常終了する（catch 不能 terminal は入力単位）。
        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");

        // heap 超過で `big` は束縛されず、その長さ（100）は決して出力されない。
        assert!(
            !visible.contains(&"100"),
            "{mode}: heap 超過した collection の長さを出力してしまった: stdout={stdout}"
        );
        // heap 上限診断が観測される。
        assert!(
            stderr.contains("ヒープ"),
            "{mode}: heap 上限診断が観測されない: stderr={stderr}"
        );
    }
}

#[test]
fn file_run_default_heap_limit_does_not_change_observable_output() {
    // 既定の heap 上限（64 MiB）では、collection を作る通常スクリプトの観測挙動は
    // 変わらない。per-allocation 課金（REV-015 案A）を入れても、既定上限に対して小さな
    // collection は課金・release されるだけで観測挙動に影響しない。tree/VM で同一出力。
    let script =
        "let xs = range(0, 50)\nprint(len(xs))\nlet d = {\"a\": 1, \"b\": 2}\nprint(len(d))\n";
    let dir = TestDir::new("heap-default");
    let path = std::path::Path::new(dir.as_str()).join("heap_default.tsg");
    std::fs::write(&path, script).expect("スクリプトの書き込みに失敗");

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        cmd.arg(path.to_str().unwrap());
        let output = cmd.output().expect("tsumugi バイナリの実行に失敗");
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        let stderr = stderr_without_vm_warning(&output.stderr);

        assert!(output.status.success(), "{mode}が異常終了: {stderr}");
        assert_eq!(normalize(&stdout), "50\n2", "{mode}の出力が不正: {stdout}");
    }
}

#[test]
fn heap_release_recovers_across_reassignment_in_both_engines() {
    // REV-015 案A / §15.2: 大量 allocate/free で live heap が回復する（per-drop release）。
    // ループの各反復で 100 要素 List（3224 byte）を変数へ再代入する。旧値は上書きで
    // drop され live heap から release される。反復ごとに解放されるなら、総確保量
    // （1000 * 3224 ≒ 3.2 MB）とは無関係に、iterable + 数個ぶんの上限で完走できる。
    //
    // for の iterable range(0, 1000) は 32024 byte なので、上限はそれ + 数個ぶんの
    // 60000 byte に置く。release されなければ 3.2 MB で確実に超過する。tree/VM 一致。
    let script = concat!(
        "let x = []\n",
        "for i in range(0, 1000)\n",
        "  x = range(0, 100)\n",
        "end\n",
        "print(\"done\")\n",
    );
    let dir = TestDir::new("heap-release-reassign");
    let path = std::path::Path::new(dir.as_str()).join("reassign.tsg");
    std::fs::write(&path, script).expect("スクリプトの書き込みに失敗");

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        cmd.arg(path.to_str().unwrap())
            .env("TSUMUGI_MAX_LIVE_HEAP_BYTES", "60000");
        let output = cmd.output().expect("tsumugi バイナリの実行に失敗");
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        let stderr = stderr_without_vm_warning(&output.stderr);
        assert!(
            output.status.success(),
            "{mode}: reassign ループが heap 上限で失敗した（release が効いていない疑い）: {stderr}"
        );
        assert_eq!(normalize(&stdout), "done", "{mode}の出力が不正: {stdout}");
    }
}

#[test]
fn heap_accumulation_trips_limit_in_both_engines() {
    // 対になる負のテスト: 1 つの List へ push し続けて解放しない場合は、live heap が
    // 単調増加して上限を超える。release が「なんでも通す」わけではないことを固定する。
    // iterable range(0, 1000)=32024 + 累積 push。上限 50000 は途中で必ず超える。
    // legacy env `TSUMUGI_MAX_LIVE_HEAP_BYTES` は CLI adapter（execution-control §13）が
    // tree/VM の両経路へ同じく適用する。
    let script = concat!(
        "let x = []\n",
        "for i in range(0, 1000)\n",
        "  push(x, i)\n",
        "end\n",
        "print(\"done\")\n",
    );
    let dir = TestDir::new("heap-accumulate");
    let path = std::path::Path::new(dir.as_str()).join("accum.tsg");
    std::fs::write(&path, script).expect("スクリプトの書き込みに失敗");

    for (mode, use_vm) in [("tree", false), ("VM", true)] {
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        cmd.arg(path.to_str().unwrap())
            .env("TSUMUGI_MAX_LIVE_HEAP_BYTES", "50000");
        let output = cmd.output().expect("tsumugi バイナリの実行に失敗");
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        let stderr = stderr_without_vm_warning(&output.stderr);
        // 累積で上限を超えるため "done" は出ず、heap 診断が出る。
        assert!(
            !normalize(&stdout).contains("done"),
            "{mode}: 累積 push が上限を超えず完走してしまった: {stdout}"
        );
        assert!(
            stderr.contains("ヒープ"),
            "{mode}: 累積 push で heap 診断が出ない: {stderr}"
        );
    }
}

#[test]
fn heap_released_after_repl_rollback_in_both_engines() {
    // §10 / §15.2: 未捕捉エラーで rollback された入力が確保した collection は release
    // される（per-drop release + AUD-024 rollback）。
    //
    // 入力1: 100 要素 List（3224）を束縛 → commit（live=3224）
    // 入力2（1 つの継続入力＝1 submission）: `if true` ブロック内で別の 100 要素 List を
    //   束縛してから未捕捉エラー。ブロック全体が 1 submission なので、未捕捉エラーで
    //   束縛が rollback され、確保した List が drop → release される。
    // 入力3: さらに 100 要素 List を束縛。入力2 が release されていれば 3224*2 で収まる。
    //
    // 上限（≒ 2 * 3224 + 余白）。入力2 が release されないと、入力3 時点で
    // 3224(入力1) + 3224(入力2 の残骸) + 3224(入力3) = 9672 > 上限 で入力3 が失敗する。
    //
    // collection に加えて、tree は実行対象 AST（§5.1）を、VM は bytecode chunk（§5.1）を
    // live heap へ課金する（REV-015 PR-d）。さらに tree は Slice 3 PR-b で `if` ブロックの
    // continuation frame（§5.1、96 バイト）も live heap へ課金するため、入力2 のピーク live は
    // 3224*2（a + b の collection）+ frame + AST/chunk ぶんの余白になる。上限 9600 は
    // 9672 未満なので「入力2 の残骸が release されないと入力3（c）が失敗する」性質を保ちつつ、
    // 入力2 が期待どおりゼロ除算まで到達（heap ではなく除算で失敗）できる余白を両 engine に与える。
    let source = concat!(
        "let a = range(0, 100)\n",
        "if true\n  let b = range(0, 100)\n  let oops = (1 / 0)\nend\n",
        "let c = range(0, 100)\n",
        "print(len(c))\n",
    );

    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let output = run_repl_process(source, use_vm, &[("TSUMUGI_MAX_LIVE_HEAP_BYTES", "9600")]);
        let (stdout, stderr) = output_text(&output);
        let visible = repl_visible_lines(&stdout, use_vm);
        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        // 入力2 のエラー（ゼロ除算）は観測される。
        assert!(
            stderr.contains("ゼロ除算"),
            "{mode}: 入力2 のゼロ除算が観測されない: {stderr}"
        );
        // 入力2 が rollback で release されていれば、入力3 の c は成功して長さ 100 を出す。
        assert!(
            visible.contains(&"100"),
            "{mode}: rollback 後に heap が release されず入力3 が失敗した疑い: stdout={stdout} stderr={stderr}"
        );
    }
}

// =============================================================
// F-1: fuel parity（execution-control §14「F-1 実装スライス」）
// =============================================================

/// F1-AT-04（F2c-AT-04・05 で新しい既定値へ更新）: 既定上限（20,000,000）で、2 文ループ
/// 1,111,108 反復（必要 fuel 18 × 1,111,108 + 29 + 版 5 の Link フェーズの source の `ceil` 2 と AST node 20 の 22
/// = 19,999,995）は両 engine で成功し、1,111,109 反復（20,000,013）はループを終えた後の `print` で両 engine とも
/// 同じ診断で失敗する。fib(27) は両 engine で成功する。
#[test]
fn f1_default_fuel_limit_matches_in_both_engines() {
    let dir = TestDir::new("f1-default-limit");
    let loop_source = |n: u64| {
        format!(
            "let i = 0\nlet s = 0\nwhile i < {n}\n  s = s + i\n  i = i + 1\nend\nprint(\"done\")\n"
        )
    };
    let fib = "fn fib(n)\n  if n < 2\n    return n\n  end\n  return fib(n - 1) + fib(n - 2)\nend\nprint(fib(27))\n";

    let cases: Vec<(&str, String, Result<&str, &str>)> = vec![
        ("loop 1,111,108", loop_source(1_111_108), Ok("done")),
        (
            "loop 1,111,109",
            loop_source(1_111_109),
            Err("7行目: ステップ上限に達しました (上限: 20000000)"),
        ),
        ("fib(27)", fib.to_string(), Ok("196418")),
    ];
    for (label, source, expected) in cases {
        let script = dir.path.join("s.tsg");
        std::fs::write(&script, &source).expect("スクリプトの作成に失敗");
        for use_vm in [false, true] {
            let context = format!("{label} [vm={use_vm}]");
            let output = run_script_process(&script, use_vm, &[], &context);
            let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
            let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
            match expected {
                Ok(out) => {
                    assert!(output.status.success(), "{context}: 失敗しました: {stderr}");
                    assert_eq!(stdout, out, "{context}: 出力が一致しません");
                }
                Err(err) => {
                    assert!(!output.status.success(), "{context}: 成功してしまいました");
                    assert_eq!(stderr, err, "{context}: 診断が一致しません");
                }
            }
        }
    }
}

/// F1-AT-08: REPL では submission ごとに fuel と instruction watchdog が reset され、tree と VM で
/// 同じ入力列が同じ出力になる。上限 50（5 回呼び出す submission の必要 fuel。F-2c の版 2 で呼び出し 1 回
/// 8・`+` 4 個の expression と operation 8・let 文 1・assignment 1）に、版 5（fuel-bulk-charge-c）の Link フェーズ
/// の source の `ceil` 1 と AST node 15（let 1・`+` 4・call 5・ident 5）の 16 を足した 66 を上限にして、その
/// submission を 20 回続けても watchdog が累積しないので VM も止まらない（累積すれば上限 66 × 2 + 16 を超える）。
#[test]
fn f1_repl_resets_fuel_and_watchdog_per_submission() {
    let mut source = String::from("fn f()\n  return 1\nend\n");
    for _ in 0..20 {
        source.push_str("let r = f() + f() + f() + f() + f()\n");
    }
    // 6 回呼ぶ submission（必要 60 + Link の 19 = 79）は上限 66 を超える（両 engine で同じ診断）。
    source.push_str("let over = f() + f() + f() + f() + f() + f()\n");
    source.push_str("print(\"alive\")\n");

    let mut outputs = Vec::new();
    for use_vm in [false, true] {
        let output = run_repl_process(&source, use_vm, &[("TSUMUGI_MAX_STEPS", "66")]);
        let (stdout, stderr) = output_text(&output);
        assert!(
            output.status.success(),
            "[vm={use_vm}] REPL が異常終了: {stderr}"
        );
        assert!(
            stdout.contains("alive"),
            "[vm={use_vm}] 後続の入力が実行されない: {stdout}"
        );
        assert_eq!(
            stderr
                .matches("ステップ上限に達しました (上限: 66)")
                .count(),
            1,
            "[vm={use_vm}] 上限超過は 6 回呼ぶ submission の 1 回だけのはず: {stderr}"
        );
        outputs.push((
            stdout.replace("tsumugi:vm> ", "").replace("tsumugi> ", ""),
            stderr,
        ));
    }
    assert_eq!(
        outputs[0].1, outputs[1].1,
        "REPL の stderr が tree/VM で一致しません"
    );
}

/// F1-AT-09: fuel の上限到達は try/catch で捕捉できない（両 engine）。
#[test]
fn f1_fuel_limit_is_not_catchable_in_both_engines() {
    let dir = TestDir::new("f1-uncatchable");
    let script = dir.path.join("s.tsg");
    std::fs::write(
        &script,
        "try\n  while true\n  end\ncatch e\n  print(\"caught\")\nend\nprint(\"after\")\n",
    )
    .expect("スクリプトの作成に失敗");
    for use_vm in [false, true] {
        let context = format!("uncatchable [vm={use_vm}]");
        let output = run_script_process(&script, use_vm, &[], &context);
        let stdout = normalize(&String::from_utf8_lossy(&output.stdout));
        let stderr = normalize(&stderr_without_vm_warning(&output.stderr));
        assert!(!output.status.success(), "{context}: 正常終了しました");
        assert_eq!(
            stdout, "",
            "{context}: catch された、または後続が実行された: {stdout}"
        );
        assert_eq!(
            stderr, "2行目: ステップ上限に達しました (上限: 20000000)",
            "{context}: 診断が一致しません"
        );
    }
}

// =============================================================
// F-2a: fuel_accounting_revision の field（execution-control §14「F-2a 実装スライス」）
// =============================================================

/// F2a-AT-01（F2c-AT-04 で版 2、FBCa-AT-05 で版 3、FBCb-AT-05 で版 4、FBCc-AT-05 で版 5、FBCb2-AT-05 で版 6、FBCb3-AT-05 で版 7、HFC-AT-05 で版 8 へ更新）: `BudgetConfig::standard` の
/// `fuel_accounting_revision` は 8 で、8 を明示した config は execution 作成の経路
/// （`EmbeddingRequest::new`）で受理され、既定の実行と同じ fuel・同じ成否になる。旧版（1・2・3・4・5・6・7）は同じ経路で
/// 拒否される（旧課金で動くのではない）。`language_revision` は変えない。
#[test]
fn f2c_at_04_explicit_fuel_revision_8_matches_default() {
    use tsumugi::eval::Evaluator;
    use tsumugi::lexer::Lexer;
    use tsumugi::parser::Parser;

    let clock: std::sync::Arc<dyn tsumugi::MonotonicClock> =
        std::sync::Arc::new(tsumugi::FakeClock::new());
    let standard = tsumugi::BudgetConfig::standard(clock.as_ref()).expect("standard budget");
    assert_eq!(standard.fuel_accounting_revision, 8);
    assert_eq!(standard.total_fuel, 20_000_000);

    let mut explicit = standard;
    explicit.fuel_accounting_revision = 8;
    tsumugi::EmbeddingRequest::new(explicit, std::sync::Arc::clone(&clock))
        .expect("明示した版 8 は execution 作成前の検証を通る")
        .with_execution_id(tsumugi::ExecutionId::new(std::num::NonZeroU128::MIN));
    for old in [1u32, 2, 3, 4, 5, 6, 7] {
        let mut unsupported = standard;
        unsupported.fuel_accounting_revision = old;
        assert_eq!(
            tsumugi::EmbeddingRequest::new(unsupported, std::sync::Arc::clone(&clock)).unwrap_err(),
            tsumugi::BudgetConfigError::UnsupportedFuelAccountingRevision(old)
        );
    }

    let source = "let i = 0\nwhile i < 20\n  i = i + 1\nend\n";
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("パース");
    let mut saw_ok = false;
    let mut saw_err = false;
    for total_fuel in [1u64, 10, 30, 40, 60, 1_000] {
        let run = |config: tsumugi::BudgetConfig| {
            let mut config = config;
            config.total_fuel = total_fuel;
            let mut evaluator = Evaluator::with_budget(config);
            let result = evaluator
                .run(&program, source.len() as u64)
                .map_err(|e| e.to_string());
            (result, evaluator.budget_usage().committed.fuel)
        };
        let default_run = run(standard);
        let explicit_run = run(explicit);
        assert_eq!(default_run, explicit_run, "total_fuel={total_fuel}");
        saw_ok |= default_run.0.is_ok();
        saw_err |= default_run.0.is_err();
    }
    assert!(saw_ok && saw_err, "上限の手前と上限の両方を確かめる");
}

// =============================================================
// F-2c: §4.1 の主要 charge point（execution-control §14「F-2c 実装スライス」）
// =============================================================

/// CLI を fuel 上限 `fuel`（legacy の `TSUMUGI_MAX_STEPS`）で実行し、(成否, stdout, stderr) を返す。
fn f2c_run_cli(
    script: &std::path::Path,
    use_vm: bool,
    args: &[&str],
    fuel: u64,
) -> (bool, String, String, Option<i32>) {
    let fuel = fuel.to_string();
    let output = run_script_process_with_args(
        script,
        use_vm,
        args,
        &[("TSUMUGI_MAX_STEPS", fuel.as_str())],
        "f2c",
    );
    (
        output.status.success(),
        normalize(&String::from_utf8_lossy(&output.stdout)),
        normalize(&stderr_without_vm_warning(&output.stderr)),
        output.status.code(),
    )
}

/// 成功する最小の fuel 上限 N を両 engine で二分探索し、一致を確かめて返す（F2c-AT-03 の境界も検査する:
/// N では両 engine とも成功、N − 1 では両 engine とも上限で失敗し、stdout・stderr・exit code が一致する）。
fn f2c_min_fuel_cli(label: &str, source: &str, args: &[&str]) -> u64 {
    let dir = TestDir::new("f2c");
    let script = dir.path.join("s.tsg");
    std::fs::write(&script, source).expect("スクリプトの作成に失敗");
    let search = |use_vm: bool| {
        let ok = |n: u64| f2c_run_cli(&script, use_vm, args, n).0;
        let (mut lo, mut hi) = (0u64, 4096u64);
        assert!(ok(hi), "[{label}] 4096 で成功しない");
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if ok(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    };
    let tree = search(false);
    let vm = search(true);
    assert_eq!(tree, vm, "[{label}] 必要 fuel が tree/VM で違う");
    let at_n: Vec<_> = [false, true]
        .iter()
        .map(|vm| f2c_run_cli(&script, *vm, args, tree))
        .collect();
    assert!(at_n[0].0 && at_n[1].0, "[{label}] N で失敗した");
    assert_eq!(at_n[0], at_n[1], "[{label}] N の出力が tree/VM で違う");
    let below: Vec<_> = [false, true]
        .iter()
        .map(|vm| f2c_run_cli(&script, *vm, args, tree - 1))
        .collect();
    assert!(!below[0].0 && !below[1].0, "[{label}] N − 1 で成功した");
    assert!(
        below[0].2.contains("ステップ上限に達しました"),
        "[{label}] N − 1 が fuel の上限で止まっていない: {}",
        below[0].2
    );
    assert_eq!(
        below[0], below[1],
        "[{label}] N − 1 の stdout・stderr（line を含む）・exit code が tree/VM で違う"
    );
    tree
}

/// F2c-AT-02: filesystem builtin の host call 1 回につき host call attempt 10。許可・拒否・host error の
/// 3 経路それぞれで、呼ぶ文を 1 つ増やした 2 本の N の差から確かめる（両 engine）。F2c-AT-03 の境界も
/// `f2c_min_fuel_cli` が確かめる。
///
/// 増やすのは `try` で囲んだ `read_file(p)` の文で、その内訳は try 文 1・式文 1・call 式 1・invocation 5・
/// 引数 `p` 1・host call attempt 10 = 19（catch 本体は空）。差から host call attempt 以外を引いて 10 を得る。
/// 版 4（fuel-bulk-charge-b）から、UTF-8 payload の `ceil(bytes / 64)` も差に入るので引く: request の path 1
/// （3 経路とも）と、許可の経路だけ response（`"hi"`）1・結果の body の copy 1。
/// 版 5（fuel-bulk-charge-c）からは、増やした文の AST node 5（try・式文・call・callee `read_file`・引数 `p`）と、
/// source の `ceil(bytes / 64)` の増分（script の長さから計算する）も Link フェーズで払うので引く。
#[test]
fn f2c_at_02_filesystem_host_call_attempt_is_10_on_every_path() {
    let dir = TestDir::new("f2c-fs");
    std::fs::write(dir.path.join("x.txt"), "hi").expect("ファイルの作成に失敗");
    let root = format!("data={}", dir.path.display());
    let granted: Vec<&str> = vec!["--fs-root", &root, "--fs-op", "data=read"];
    let call = "try\n  read_file(p)\ncatch e\nend\n";
    let paths: [(&str, &str, &[&str], u64); 3] = [
        ("許可", "@data/x.txt", &granted, 3),
        ("拒否（grant なし）", "@data/x.txt", &[], 1),
        (
            "host error（存在しないファイル）",
            "@data/missing.txt",
            &granted,
            1,
        ),
    ];
    for (label, path, args, utf8_payload) in paths {
        let prelude = format!("let p = \"{path}\"\n");
        let one_source = format!("{prelude}{call}print(1)\n");
        let two_source = format!("{prelude}{call}{call}print(1)\n");
        let one = f2c_min_fuel_cli(label, &one_source, args);
        let two = f2c_min_fuel_cli(label, &two_source, args);
        let source_ceil = |source: &str| (source.len() as u64).div_ceil(64);
        let link_delta = 5 + source_ceil(&two_source) - source_ceil(&one_source);
        let host_call_attempt = (two - one) - (1 + 1 + 1 + 5 + 1) - utf8_payload - link_delta;
        assert_eq!(host_call_attempt, 10, "[{label}] host call attempt");
    }
}

/// F2c-AT-03: F2c-AT-01 の形の script（ループ・呼び出し・`continue` / `break`・出力）で、N は両 engine とも
/// 成功、N − 1 は両 engine とも上限で失敗し、stdout・stderr（line・trace を含む）・exit code が一致する。
#[test]
fn f2c_at_03_boundary_output_matches_in_both_engines() {
    let cases = [
        "let i = 0\nwhile i < 3\n  print(i)\n  i = i + 1\nend\n",
        "let n = 0\nfor x in [1, 2, 3, 4]\n  if x == 2\n    continue\n  end\n  if x == 4\n    break\n  end\n  print(x)\n  n = n + x\nend\nprint(n)\n",
        "fn f(x)\n  print(x)\n  return x * 2\nend\nlet s = 0\nfor y in range(0, 3)\n  s = s + f(y)\nend\nprint(s)\n",
        "fn g(n)\n  if n == 0\n    return 0\n  end\n  return g(n - 1) + 1\nend\nprint(map([1, 2], fn(x) g(x) end))\n",
    ];
    for source in cases {
        f2c_min_fuel_cli(source, source, &[]);
    }
}

/// F2c-AT-04: 新しい既定 total_fuel（20,000,000）で代表 script 集合（`examples/*.tsg`・`benches/interpreter.rs`
/// の workload）が両 engine で成功する。F1-AT-04 相当の 2 文ループと `fib(27)` は
/// `f1_default_fuel_limit_matches_in_both_engines` が確かめる。各 script の消費 fuel は実装 PR の本文に記録した。
#[test]
fn f2c_at_04_representative_scripts_succeed_with_default_fuel() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let import_root = format!("default={}", examples.display());
    for name in ["hello.tsg", "math.tsg", "import_demo.tsg"] {
        for use_vm in [false, true] {
            let context = format!("{name} [vm={use_vm}]");
            let output = run_script_process_with_args(
                &examples.join(name),
                use_vm,
                &["--allow-import-root", &import_root],
                &[],
                &context,
            );
            assert!(
                output.status.success(),
                "{context}: {}",
                stderr_without_vm_warning(&output.stderr)
            );
        }
    }
    let workloads = [
        "fn fib(n)\n  if n < 2\n    return n\n  end\n  return fib(n - 1) + fib(n - 2)\nend\nlet result = fib(20)\n",
        "let d = {}\nfor i in range(0, 500)\n  d[to_str(i)] = i * 2\nend\nlet total = 0\nfor k in d\n  total = total + d[k]\nend\n",
        "let result = \"\"\nfor i in range(0, 300)\n  result = f\"{result}{i},\"\nend\n",
        "let sum = 0\nfor i in range(0, 5000)\n  sum = sum + i\nend\n",
        "let sum = 0\nlet i = 0\nwhile i < 5000\n  sum = sum + i\n  i = i + 1\nend\n",
        "let nums = range(0, 200)\nlet doubled = map(nums, fn(x) return x * 2 end)\nlet evens = filter(doubled, fn(x) return x % 4 == 0 end)\n",
        "let total = 0\nfor i in range(0, 200)\n  let f = fn(x) return x + i end\n  total = total + f(1)\nend\n",
    ];
    let dir = TestDir::new("f2c-workloads");
    for (index, source) in workloads.iter().enumerate() {
        let script = dir.path.join(format!("w{index}.tsg"));
        std::fs::write(&script, source).expect("スクリプトの作成に失敗");
        for use_vm in [false, true] {
            let context = format!("workload {index} [vm={use_vm}]");
            let output = run_script_process_with_args(&script, use_vm, &[], &[], &context);
            assert!(
                output.status.success(),
                "{context}: {}",
                stderr_without_vm_warning(&output.stderr)
            );
        }
    }
}

// ---------------------------------------------------------------------------
// fix-link-request-budget-charge（LRB-AT-04）: `LinkRequest` の budget の超過は link で止まり、
// run の budget 超過と同じ文言で出る（`リンクエラー:` の Debug 表示にならない）。
// ---------------------------------------------------------------------------

#[test]
fn lrb_at_04_link_budget_exceeded_uses_run_wording_in_both_engines() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let dir = TestDir::new(if use_vm {
            "lrb-at-04-vm"
        } else {
            "lrb-at-04-tree"
        });
        std::fs::write(dir.path.join("lib.tsg"), "let helper = 42\n").expect("lib の作成に失敗");
        let script = dir.path.join("main.tsg");
        std::fs::write(&script, "import \"lib.tsg\"\nprint(\"AFTER\")\n")
            .expect("main の作成に失敗");
        let import_root = format!("default={}", dir.as_str());
        let envs = [
            ("TSUMUGI_SANDBOX", dir.as_str()),
            ("TSUMUGI_MAX_IMPORT_BYTES", "1"),
        ];

        // file: exit 1、budget の文言、行番号の接頭辞なし。
        let output = run_script_process_with_args(
            &script,
            use_vm,
            &["--allow-import-root", &import_root],
            &envs,
            &format!("lrb-at-04 file [{mode}]"),
        );
        let (stdout, stderr) = output_text(&output);
        assert_eq!(output.status.code(), Some(1), "{mode} file: {stderr}");
        assert!(
            stderr.contains("import の総バイト数が上限を超えました"),
            "{mode} file: budget の文言が出ていません: {stderr}"
        );
        assert!(!stderr.contains("リンクエラー:"), "{mode} file: {stderr}");
        assert!(!stderr.contains("行目:"), "{mode} file: {stderr}");
        assert_eq!(stdout, "", "{mode} file: 1 文も実行しません");

        // REPL: `  エラー: …` で出て、次の入力へ進む。
        let output = run_repl_process_with_args(
            "import \"lib.tsg\"\nprint(\"NEXT\")\n",
            use_vm,
            &envs,
            &["--allow-import-root", &import_root],
        );
        let (stdout, stderr) = output_text(&output);
        assert!(output.status.success(), "{mode} REPL: {stderr}");
        assert!(
            stderr.contains("  エラー: import の総バイト数が上限を超えました"),
            "{mode} REPL: {stderr}"
        );
        assert!(!stderr.contains("リンクエラー:"), "{mode} REPL: {stderr}");
        assert!(
            stdout.contains("NEXT"),
            "{mode} REPL: 次の入力へ進みません: {stdout}"
        );
    }
}

/// audit-sink-required ASR-AT-05（REPL）: CLI の REPL（tree・VM）は sink を明示に設定して build し、
/// submission は監査を通さない CLI 専用の shim（tree は `run_for_repl`、VM は `Compiler`・`Vm`）で
/// 実行する。入力をまたいで状態が続き、stdout・exit code は従来どおり。既存の REPL の統合テストと、
/// scheduler の import の link（crate 内の link 専用の構築。`tests/scheduler_api.rs` の
/// `hil_at_03_import_uses_resolver_not_filesystem` ほか）は無改変で緑のまま。
#[test]
fn asr_at_05_cli_repl_runs_with_explicit_sink_on_both_backends() {
    let source = "let x = 40\nlet y = x + 2\nprint(y)\n";
    for use_vm in [false, true] {
        let output = run_repl_process(source, use_vm, &[]);
        let (stdout, stderr) = output_text(&output);
        let mode = if use_vm { "VM" } else { "tree" };
        assert!(output.status.success(), "{mode} REPLが異常終了: {stderr}");
        assert!(
            stdout.contains("42\n"),
            "{mode} REPLで入力をまたいだ状態が続かない: {stdout}"
        );
    }
}
