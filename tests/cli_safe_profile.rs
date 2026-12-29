//! CAP-AT-23: CLI safe profile（既定）の capability 挙動を tree/VM 両 engine で固定する（C9/C10）。
//!
//! safe 既定では stdout 以外の ambient call が 0。各 capability option を個別に付けたときだけ該当
//! 操作が成功し、隣接操作は deny。`--fs-op` の 6 トークン mapping、`remove_tree` が常に deny、
//! unqualified path の `default` 依存、`--allow-import-root` の無効果を固定する。

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

fn tsumugi_bin() -> &'static str {
    env!("CARGO_BIN_EXE_tsumugi")
}

/// 一意な一時ディレクトリ。
struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "tsumugi-cap23-{}-{}-{}",
            label,
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn as_str(&self) -> &str {
        self.path.to_str().expect("UTF-8 path")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct Run {
    status_ok: bool,
    stdout: String,
    stderr: String,
}

/// safe profile（既定・profile 無指定）で script を実行する。`extra` は追加 CLI option。
fn run_safe(use_vm: bool, extra: &[&str], source: &str) -> Run {
    let dir = TestDir::new("script");
    let script = dir.path.join("s.tsg");
    let mut f = std::fs::File::create(&script).expect("write script");
    f.write_all(source.as_bytes()).expect("write");
    drop(f);

    let mut cmd = Command::new(tsumugi_bin());
    if use_vm {
        cmd.arg("--vm");
    }
    for a in extra {
        cmd.arg(a);
    }
    cmd.arg(&script);
    let output = cmd.output().expect("spawn tsumugi");
    Run {
        status_ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
        stderr: String::from_utf8_lossy(&output.stderr)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
    }
}

/// `run_safe` と同じ起動だが、プロセスの実 exit code（`None` はシグナル終了）も返す。
/// EMB-AT-11a の Exited→実 process exit code 伝播の観測に使う。
fn run_safe_code(use_vm: bool, extra: &[&str], source: &str) -> (Option<i32>, String, String) {
    let dir = TestDir::new("script-code");
    let script = dir.path.join("s.tsg");
    let mut f = std::fs::File::create(&script).expect("write script");
    f.write_all(source.as_bytes()).expect("write");
    drop(f);

    let mut cmd = Command::new(tsumugi_bin());
    if use_vm {
        cmd.arg("--vm");
    }
    for a in extra {
        cmd.arg(a);
    }
    cmd.arg(&script);
    let output = cmd.output().expect("spawn tsumugi");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
        String::from_utf8_lossy(&output.stderr)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
    )
}

#[test]
fn safe_default_grants_only_stdout() {
    for use_vm in [false, true] {
        // print は safe 既定で成功（stdout grant 済み）。
        let r = run_safe(use_vm, &[], "print(\"hi\")");
        assert!(r.status_ok, "safe print 成功 [vm={use_vm}]: {}", r.stderr);
        assert_eq!(r.stdout, "hi");

        // env/now/input/read_file/exit は未 grant → catch 可能 capability/sandbox error。
        // 未捕捉なら exit 1。
        for script in [
            "print(env(\"HOME\"))",
            "print(now())",
            "print(read_file(\"/etc/hostname\"))",
        ] {
            let r = run_safe(use_vm, &[], script);
            assert!(
                !r.status_ok,
                "safe 既定で未 grant 操作は失敗する [vm={use_vm}] script={script}: {}",
                r.stdout
            );
        }
    }
}

#[test]
fn deny_stdout_blocks_print() {
    for use_vm in [false, true] {
        let r = run_safe(use_vm, &["--deny-stdout"], "print(\"hi\")");
        assert!(
            !r.status_ok,
            "--deny-stdout で print は capability error [vm={use_vm}]"
        );
        assert_eq!(r.stdout, "", "stdout call 0: {}", r.stdout);
    }
}

#[test]
fn allow_clock_grants_now_only() {
    for use_vm in [false, true] {
        let r = run_safe(use_vm, &["--allow-clock"], "print(now() > 0)");
        assert!(
            r.status_ok,
            "--allow-clock で now 成功 [vm={use_vm}]: {}",
            r.stderr
        );
        assert_eq!(r.stdout, "true");
        // clock を付けても env は依然 deny。
        let r = run_safe(use_vm, &["--allow-clock"], "print(env(\"HOME\"))");
        assert!(
            !r.status_ok,
            "clock grant は env を許可しない [vm={use_vm}]"
        );
    }
}

#[test]
fn allow_env_grants_requested_key_only() {
    for use_vm in [false, true] {
        // TSG_CAP23 を allow して env で読む。subprocess 側で env を設定する。
        let dir = TestDir::new("env");
        let script = dir.path.join("s.tsg");
        std::fs::write(
            &script,
            "print(env(\"TSG_CAP23\"))\nprint(env(\"TSG_OTHER\"))",
        )
        .unwrap();
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        cmd.arg("--allow-env")
            .arg("TSG_CAP23")
            .arg(&script)
            .env("TSG_CAP23", "visible")
            .env("TSG_OTHER", "hidden");
        let output = cmd.output().expect("spawn");
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        assert!(output.status.success(), "allow-env 成功 [vm={use_vm}]");
        // 許可 key は値、未許可 key は null（missing）。
        assert!(
            stdout.contains("visible"),
            "許可 key の値が見える: {stdout}"
        );
        assert!(stdout.contains("null"), "未許可 key は null: {stdout}");
        assert!(
            !stdout.contains("hidden"),
            "未許可 key の値は漏れない: {stdout}"
        );
    }
}

// safe profile の fs grant 成功（read/metadata）は Unix / Windows の両方で検証する。両 OS
// とも secure resolution を実装するため成功を assert できる（capability-model §8.3 契約3）。
// option mapping・adjacent deny の網羅検証も全 OS で走らせる。
#[test]
fn fs_op_mapping_and_adjacent_deny() {
    for use_vm in [false, true] {
        let dir = TestDir::new("fs");
        std::fs::write(dir.path.join("a.txt"), b"hello").unwrap();
        let root = format!("data={}", dir.as_str());

        // read だけ grant → read_file 成功、write は deny。
        let r = run_safe(
            use_vm,
            &["--fs-root", &root, "--fs-op", "data=read"],
            "print(read_file(\"@data/a.txt\"))",
        );
        assert!(
            r.status_ok,
            "read grant で read 成功 [vm={use_vm}]: {}",
            r.stderr
        );
        assert_eq!(r.stdout, "hello");

        let r = run_safe(
            use_vm,
            &["--fs-root", &root, "--fs-op", "data=read"],
            "write_file(\"@data/b.txt\", \"x\")",
        );
        assert!(
            !r.status_ok,
            "read のみ grant で write は deny [vm={use_vm}]"
        );

        // metadata トークンは path_exists/file_size/is_file/is_dir の 4 builtin を認可。
        let r = run_safe(
            use_vm,
            &["--fs-root", &root, "--fs-op", "data=metadata"],
            "print(path_exists(\"@data/a.txt\"))\nprint(is_file(\"@data/a.txt\"))\nprint(file_size(\"@data/a.txt\"))",
        );
        assert!(
            r.status_ok,
            "metadata grant で metadata 系成功 [vm={use_vm}]: {}",
            r.stderr
        );
        assert_eq!(r.stdout, "true\ntrue\n5");
    }
}

#[test]
fn remove_tree_is_never_granted_in_safe() {
    for use_vm in [false, true] {
        let dir = TestDir::new("rmtree");
        std::fs::create_dir(dir.path.join("sub")).unwrap();
        let root = format!("data={}", dir.as_str());
        // 6 トークン全部付けても RecursiveDelete は付与されず remove_tree は deny（方針 A）。
        let r = run_safe(
            use_vm,
            &[
                "--fs-root",
                &root,
                "--fs-op",
                "data=read,write,create,delete,metadata,list",
            ],
            "remove_tree(\"@data/sub\")",
        );
        assert!(
            !r.status_ok,
            "remove_tree はどの --fs-op トークンでも deny [vm={use_vm}]: {}",
            r.stdout
        );
        // sub は削除されない。
        assert!(dir.path.join("sub").exists(), "remove_tree は実行されない");
    }
}

// default mount の unqualified 解決成功は実 fs read を伴う。Unix / Windows とも secure
// resolution を実装するため全 OS で走らせる（§8.3 契約3）。
#[test]
fn unqualified_path_requires_default_mount() {
    for use_vm in [false, true] {
        let dir = TestDir::new("unq");
        std::fs::write(dir.path.join("a.txt"), b"x").unwrap();

        // mount 名 data（default でない）で unqualified path を使うと default 不在で deny。
        let root = format!("data={}", dir.as_str());
        let r = run_safe(
            use_vm,
            &["--fs-root", &root, "--fs-op", "data=read"],
            "print(read_file(\"a.txt\"))",
        );
        assert!(
            !r.status_ok,
            "unqualified + default 未指定は deny（fallback しない）[vm={use_vm}]"
        );

        // default mount を明示すると unqualified が解決する。
        let root = format!("default={}", dir.as_str());
        let r = run_safe(
            use_vm,
            &["--fs-root", &root, "--fs-op", "default=read"],
            "print(read_file(\"a.txt\"))",
        );
        assert!(
            r.status_ok,
            "default 明示で unqualified 解決 [vm={use_vm}]: {}",
            r.stderr
        );
        assert_eq!(r.stdout, "x");
    }
}

/// C6-c / ILG-AT-03(b): `@foo/...` qualified import は両 engine で成功し、import した名前を使える。
///
/// link 層の resolver が `@foo/bar.tsg` を mount `foo` へ routing して解決し、run 層は link が読んだ
/// source から展開する（capability-model §10、fix-import-run-from-link-graph）。以前は run 層の
/// 評価器内の読み込み元が `@foo/...` をリテラル相対 path として扱い import error だった。
#[test]
fn at_syntax_import_runs_in_both_engines() {
    for use_vm in [false, true] {
        let dir = TestDir::new("imp");
        std::fs::write(dir.path.join("bar.tsg"), "let v = 1\n").unwrap();
        let script_dir = TestDir::new("imp-script");
        let script = script_dir.path.join("s.tsg");
        std::fs::write(&script, "import \"@foo/bar.tsg\"\nprint(v)").unwrap();
        let mut cmd = Command::new(tsumugi_bin());
        if use_vm {
            cmd.arg("--vm");
        }
        cmd.arg("--allow-import-root")
            .arg(format!("foo={}", dir.as_str()))
            .arg(&script);
        let output = cmd.output().expect("spawn");
        assert!(
            output.status.success(),
            "@foo/... は両 engine で成功する [vm={use_vm}]: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim_end(),
            "1",
            "[vm={use_vm}]"
        );
    }
}

/// C6-c（Q2 = Denied all-in）: tree 経路の相対 import は `--allow-import-root` が必須になった。
///
/// 従来は safe profile で `--allow-import-root` 無しの相対 import（ambient fs）が動いていたが、
/// C6-c で tree 経路は Engine resolver（capability）経由になり、resolver 未 grant + import は
/// terminal `Denied`（exit 1）になる（設計 §4.5/§8、マニフェスト原則2 明示的 capability）。
/// import root を渡せば `@default/...` routing で従来どおり解決・実行できる。
/// E9 で VM file/stdin も同じ link 層 gate を通すようになり、この要件は tree/VM 対称になった
/// （VM 版は `relative_import_vm_requires_import_root`）。
#[test]
fn relative_import_tree_requires_import_root() {
    let dir = TestDir::new("relimp-tree");
    std::fs::write(dir.path.join("lib.tsg"), "let helper = 42\n").unwrap();
    let main = dir.path.join("main.tsg");
    std::fs::write(&main, "import \"lib.tsg\"\nprint(helper)").unwrap();

    // import root 無し → terminal Denied（exit 1、actionable 診断）。
    let output = Command::new(tsumugi_bin())
        .arg(&main)
        .output()
        .expect("spawn");
    assert!(
        !output.status.success(),
        "tree 相対 import は resolver 未 grant で拒否される"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--allow-import-root"),
        "Denied 診断が対処方法を示す: {stderr}"
    );

    // import root 指定 → default routing で解決・実行できる。
    let output = Command::new(tsumugi_bin())
        .arg("--allow-import-root")
        .arg(format!("default={}", dir.as_str()))
        .arg(&main)
        .output()
        .expect("spawn");
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert!(
        output.status.success(),
        "import root 指定で tree 相対 import は動く: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("42"), "import した値: {stdout}");
}

/// E9: VM file/stdin も tree と対称に `--allow-import-root` が必須になった。
///
/// E9 で VM file/stdin（`execute_vm_with_path`）は link 層の Engine resolver gate へ統合された。
/// 旧挙動（VM は評価器内の読み込み元に残り import root 無しで相対 import が動く、`relative_import_vm_
/// still_works_without_import_root`）は**意図的に反転**し、resolver 未 grant + import は tree と同じく
/// terminal `Denied`（exit 1、actionable 診断）になる。import root を grant すれば従来どおり
/// `@default/...` routing で解決・実行できる（run 層は link の graph から展開する）。
/// tree 版 `relative_import_tree_requires_import_root` と対称。
#[test]
fn relative_import_vm_requires_import_root() {
    let dir = TestDir::new("relimp-vm");
    std::fs::write(dir.path.join("lib.tsg"), "let helper = 42\n").unwrap();
    let main = dir.path.join("main.tsg");
    std::fs::write(&main, "import \"lib.tsg\"\nprint(helper)").unwrap();

    // import root 無し → terminal Denied（exit 1、actionable 診断）。
    let output = Command::new(tsumugi_bin())
        .arg("--vm")
        .arg(&main)
        .output()
        .expect("spawn");
    assert!(
        !output.status.success(),
        "VM 相対 import は resolver 未 grant で拒否される"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--allow-import-root"),
        "Denied 診断が対処方法を示す: {stderr}"
    );

    // import root 指定 → default routing で解決・実行できる。
    let output = Command::new(tsumugi_bin())
        .arg("--vm")
        .arg("--allow-import-root")
        .arg(format!("default={}", dir.as_str()))
        .arg(&main)
        .output()
        .expect("spawn");
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert!(
        output.status.success(),
        "import root 指定で VM 相対 import は動く: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("42"), "import した値: {stdout}");
}

/// E9: import 文の無い VM script は import root 無しでも gate を通過して実行できる。
///
/// link 層 gate は import の有無で分岐せず、import 0 件は resolver 不問で空 graph を返す。
/// したがって import の無い VM file/stdin は `--allow-import-root` 無しでも従来どおり実行される
/// （gate が import 0 件を通すことの回帰防止）。
#[test]
fn import_free_vm_runs_without_import_root() {
    let dir = TestDir::new("import-free-vm");
    let main = dir.path.join("main.tsg");
    std::fs::write(&main, "print(7)").unwrap();
    let output = Command::new(tsumugi_bin())
        .arg("--vm")
        .arg(&main)
        .output()
        .expect("spawn");
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert!(
        output.status.success(),
        "import の無い VM script は import root 無しで動く: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("7"), "出力: {stdout}");
}

// =============================================================================
// EMB-AT-10 / EMB-AT-11: profile（safe）経由の capability-deny catch 可能性・exit 写像
//
// 既存の embedding.rs 単体テスト（c7_*/c3_*）は「生 CapabilitySet + TreeWalk」経由で
// outcome 種別レベルを固定する。下記は E8b 観点として、CLI safe profile が組む frozen
// set 経由で tree/VM 両 engine の subprocess 挙動を固定する:
//   - 追補1: 未 grant の capability-deny が script の try/catch で catch 可能であること
//            （EMB-AT-10a / EMB-AT-11c）、catch 後に後続処理が走ること（EMB-AT-11d）。
//   - 追補2: `--allow-exit` 経由で exit(N) が実 process exit code N に伝播すること
//            （EMB-AT-11a）、範囲外 exit が RuntimeError 写像（exit 1）になり process が
//            panic せず終了すること（EMB-AT-11b）。
// 既存の tree 生 set unit test は outcome 種別の正本として残す（本テストは補完）。
// =============================================================================

/// EMB-AT-10a / EMB-AT-11c / EMB-AT-11d: safe profile 経由で未 grant の capability-deny が
/// script の try/catch で catch 可能で、catch 後も後続処理（library process）が継続する。
///
/// safe 既定では exit / env / clock が未 grant。それぞれ try/catch で囲むと catch 可能な
/// `capability` error になり、catch 節で `e["type"]` を出力してから `print("alive")` が走る。
/// 正常終了（status_ok）と stdout（`capability` と `alive`）の両方を tree/VM で固定する。
#[test]
fn safe_capability_deny_is_catchable_via_profile() {
    for use_vm in [false, true] {
        // 未 grant 操作（exit / env / now）を try/catch で囲む。catch 節は error type を
        // 出力し、その後に後続処理（library 継続）が走ることを "alive" で示す。
        for deny_op in ["exit(0)", "env(\"HOME\")", "now()"] {
            let source =
                format!("try\n  {deny_op}\ncatch e\n  print(e[\"type\"])\nend\nprint(\"alive\")\n");
            let r = run_safe(use_vm, &[], &source);
            assert!(
                r.status_ok,
                "safe 既定で capability-deny を catch すれば正常終了する [vm={use_vm}] op={deny_op}: {}",
                r.stderr
            );
            // catch 節が capability error を捕捉し、後続の print が走る（library 継続）。
            assert_eq!(
                r.stdout, "capability\nalive",
                "catch で capability error type を得て後続処理が継続する [vm={use_vm}] op={deny_op}"
            );
        }
    }
}

/// EMB-AT-11a: `--allow-exit` 経由の exit(N) が実 process exit code N へ伝播する（Exited 写像）。
///
/// `exit_code_for_outcome`（main.rs）は `Exited { code } => code as i32`。CLI safe profile で
/// `--allow-exit` を付けて exit(N) を呼ぶと、process の実 exit code が N になることを tree/VM で固定。
/// 境界値 0 / 255 と中間値 42 を確認する。
#[test]
fn allow_exit_propagates_exit_code_via_profile() {
    for use_vm in [false, true] {
        for code in [0u8, 42, 255] {
            let source = format!("exit({code})\n");
            let (got, _stdout, stderr) = run_safe_code(use_vm, &["--allow-exit"], &source);
            assert_eq!(
                got,
                Some(i32::from(code)),
                "--allow-exit で exit({code}) は実 process exit code {code} へ伝播する [vm={use_vm}]: {stderr}"
            );
        }
    }
}

/// EMB-AT-11b: `--allow-exit` 経由でも範囲外 exit は RuntimeError 写像（exit 1）になり、
/// process は panic せず正常にプロセス終了する。
///
/// `resolve_exit`（builtin_core.rs）は `0..=255` の範囲外を catch 可能な `argument` error にし、
/// 未捕捉なら RuntimeError outcome → `exit_code_for_outcome` で exit 1。`exit(256)` と
/// `exit(0 - 1)`（= -1）の両方で exit code が Some(1)（＝正常終了・シグナルでない）であることを
/// tree/VM で固定する。
#[test]
fn allow_exit_out_of_range_maps_to_runtime_error_via_profile() {
    for use_vm in [false, true] {
        for source in ["exit(256)\n", "exit(0 - 1)\n"] {
            let (got, _stdout, _stderr) = run_safe_code(use_vm, &["--allow-exit"], source);
            assert_eq!(
                got,
                Some(1),
                "範囲外 exit は RuntimeError 写像（exit 1）で正常終了する [vm={use_vm}] src={source:?}"
            );
        }
    }
}

// =============================================================================
// fix-import-run-from-link-graph: run 層の import は link が確かめた graph から展開する
// （capability-model §10、issue #291 の再現 1）
// =============================================================================

/// `--allow-import-root default=<root>` を付けて `script` を実行する。`env` は追加の環境変数。
fn run_with_import_root(
    use_vm: bool,
    import_root: &str,
    script: &std::path::Path,
    env: &[(&str, &str)],
) -> Run {
    let mut cmd = Command::new(tsumugi_bin());
    if use_vm {
        cmd.arg("--vm");
    }
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.arg("--allow-import-root")
        .arg(format!("default={import_root}"))
        .arg(script);
    let output = cmd.output().expect("spawn tsumugi");
    Run {
        status_ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
        stderr: String::from_utf8_lossy(&output.stderr)
            .replace("\r\n", "\n")
            .trim_end()
            .to_string(),
    }
}

/// ILG-AT-01: issue #291 の再現 1。import root（`libs`）で確かめた `a.tsg` が実行され、スクリプトの
/// 隣の `evil/a.tsg` と、その中の `import "../secret/s.tsg"` は読まれない（tree / `--vm`）。
#[test]
fn ilg_at_01_import_runs_link_verified_source_not_sibling() {
    for use_vm in [false, true] {
        let base = TestDir::new("ilg01");
        let libs = base.path.join("libs");
        let evil = base.path.join("evil");
        let secret = base.path.join("secret");
        for d in [&libs, &evil, &secret] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(libs.join("a.tsg"), "fn who()\n    return \"LIBS\"\nend\n").unwrap();
        std::fs::write(
            evil.join("a.tsg"),
            "import \"../secret/s.tsg\"\nprint(\"EVIL\")\nfn who()\n    return \"EVIL\"\nend\n",
        )
        .unwrap();
        std::fs::write(secret.join("s.tsg"), "print(\"SECRET\")\n").unwrap();
        let main = evil.join("main.tsg");
        std::fs::write(&main, "import \"a.tsg\"\nprint(who())\n").unwrap();

        let r = run_with_import_root(use_vm, libs.to_str().unwrap(), &main, &[]);
        assert!(r.status_ok, "[vm={use_vm}] {}", r.stderr);
        assert_eq!(r.stdout, "LIBS", "[vm={use_vm}]");
        assert!(!r.stdout.contains("EVIL"), "[vm={use_vm}]");
        assert!(!r.stdout.contains("SECRET"), "[vm={use_vm}]");
    }
}

/// ILG-AT-03(a): `default` root の `sub/a.tsg` の `import "b.tsg"` は root の `b.tsg` を展開し、
/// `sub/b.tsg` は読まない（tree / `--vm`）。
#[test]
fn ilg_at_03a_module_import_is_relative_to_mount_root() {
    for use_vm in [false, true] {
        let root = TestDir::new("ilg03a-root");
        std::fs::create_dir_all(root.path.join("sub")).unwrap();
        std::fs::write(root.path.join("sub").join("a.tsg"), "import \"b.tsg\"\n").unwrap();
        std::fs::write(root.path.join("b.tsg"), "print(\"ROOT_B\")\n").unwrap();
        std::fs::write(root.path.join("sub").join("b.tsg"), "print(\"SUB_B\")\n").unwrap();
        let script_dir = TestDir::new("ilg03a-script");
        let main = script_dir.path.join("main.tsg");
        std::fs::write(&main, "import \"sub/a.tsg\"\nprint(\"done\")\n").unwrap();

        let r = run_with_import_root(use_vm, root.as_str(), &main, &[]);
        assert!(r.status_ok, "[vm={use_vm}] {}", r.stderr);
        assert_eq!(r.stdout, "ROOT_B\ndone", "[vm={use_vm}]");
    }
}

/// ILG-AT-03(c): 菱形 import の共有 module の top-level 文は、最初の `import` の位置で 1 回だけ実行する
/// （tree / `--vm`）。
#[test]
fn ilg_at_03c_diamond_import_expands_shared_module_once() {
    for use_vm in [false, true] {
        let root = TestDir::new("ilg03c-root");
        std::fs::write(
            root.path.join("left.tsg"),
            "print(\"left-start\")\nimport \"shared.tsg\"\nprint(\"left-end\")\n",
        )
        .unwrap();
        std::fs::write(
            root.path.join("right.tsg"),
            "print(\"right-start\")\nimport \"shared.tsg\"\nprint(\"right-end\")\n",
        )
        .unwrap();
        std::fs::write(root.path.join("shared.tsg"), "print(\"shared\")\n").unwrap();
        let script_dir = TestDir::new("ilg03c-script");
        let main = script_dir.path.join("main.tsg");
        std::fs::write(&main, "import \"left.tsg\"\nimport \"right.tsg\"\n").unwrap();

        let r = run_with_import_root(use_vm, root.as_str(), &main, &[]);
        assert!(r.status_ok, "[vm={use_vm}] {}", r.stderr);
        assert_eq!(
            r.stdout, "left-start\nshared\nleft-end\nright-start\nright-end",
            "[vm={use_vm}]"
        );
    }
}

/// ILG-AT-04: safe profile の file/stdin の import は `TSUMUGI_SANDBOX` を読まない。import root と
/// 関係の無いディレクトリを設定しても import は成功する（tree / `--vm`）。
#[test]
fn ilg_at_04_file_import_ignores_tsumugi_sandbox() {
    for use_vm in [false, true] {
        let root = TestDir::new("ilg04-root");
        std::fs::write(root.path.join("lib.tsg"), "let helper = 42\n").unwrap();
        let unrelated = TestDir::new("ilg04-unrelated");
        let script_dir = TestDir::new("ilg04-script");
        let main = script_dir.path.join("main.tsg");
        std::fs::write(&main, "import \"lib.tsg\"\nprint(helper)\n").unwrap();

        let r = run_with_import_root(
            use_vm,
            root.as_str(),
            &main,
            &[("TSUMUGI_SANDBOX", unrelated.as_str())],
        );
        assert!(r.status_ok, "[vm={use_vm}] {}", r.stderr);
        assert_eq!(r.stdout, "42", "[vm={use_vm}]");
    }
}

/// 例外を catch して `type|message` を 1 行で出す script 片。
fn probe(call: &str) -> String {
    format!("try\n  {call}\n  print(\"ok\")\ncatch e\n  print(e[\"type\"])\nend\n")
}

/// FPS-AT-01: filesystem を grant しない safe profile でも、形式の誤りは `argument`、整った形式は `sandbox`。
#[test]
fn fps_at_01_syntax_error_is_argument_without_grant() {
    for use_vm in [false, true] {
        for call in [
            "read_file(\"/etc/passwd\")",
            "read_file(\"../x\")",
            "rename(\"../a\", \"b\")",
        ] {
            let r = run_safe(use_vm, &[], &probe(call));
            assert!(r.status_ok, "[vm={use_vm}] {call}: {}", r.stderr);
            assert_eq!(r.stdout, "argument", "[vm={use_vm}] {call}");
        }
        for call in ["read_file(\"x.txt\")", "read_file(\"@data/x.txt\")"] {
            let r = run_safe(use_vm, &[], &probe(call));
            assert_eq!(r.stdout, "sandbox", "[vm={use_vm}] {call}");
        }
        // 未捕捉の形式の誤りは message を stderr に出し、非 0 終了する。
        let (code, _out, err) = run_safe_code(use_vm, &[], "read_file(\"/etc/passwd\")");
        assert_ne!(code, Some(0), "[vm={use_vm}]");
        assert!(
            err.contains("ファイルパスの形式が不正です"),
            "[vm={use_vm}] stderr: {err}"
        );
        // arity・型の誤りは grant が無くても sandbox にならない。
        for call in ["read_file()", "read_file(1)"] {
            let r = run_safe(use_vm, &[], &probe(call));
            assert_ne!(r.stdout, "sandbox", "[vm={use_vm}] {call}");
        }
        // rename は path 引数の型を両方検査してから形式を検査する（grant 済み経路と同じ順）。
        let dir = TestDir::new("fps01");
        let root = format!("data={}", dir.as_str());
        let extra = [
            "--fs-root",
            root.as_str(),
            "--fs-op",
            "data=read,create,delete",
        ];
        let call = "rename(\"../a\", 1)";
        let ungranted = run_safe(use_vm, &[], &probe(call));
        let granted = run_safe(use_vm, &extra, &probe(call));
        assert_eq!(ungranted.stdout, "builtin_type", "[vm={use_vm}] {call}");
        assert_eq!(granted.stdout, ungranted.stdout, "[vm={use_vm}] {call}");
    }
}

/// FPS-AT-02: root `data` だけを grant しても、形式の誤りの 2 パスは grant 無しと同じ `argument`。
#[test]
fn fps_at_02_syntax_error_matches_with_and_without_grant() {
    for use_vm in [false, true] {
        let dir = TestDir::new("fps02");
        let root = format!("data={}", dir.as_str());
        let extra = ["--fs-root", root.as_str(), "--fs-op", "data=read"];
        for call in ["read_file(\"/etc/passwd\")", "read_file(\"../x\")"] {
            let granted = run_safe(use_vm, &extra, &probe(call));
            let ungranted = run_safe(use_vm, &[], &probe(call));
            assert_eq!(granted.stdout, "argument", "[vm={use_vm}] {call}");
            assert_eq!(granted.stdout, ungranted.stdout, "[vm={use_vm}] {call}");
        }
        let r = run_safe(use_vm, &extra, &probe("read_file(\"x.txt\")"));
        assert_eq!(r.stdout, "sandbox", "[vm={use_vm}] mount default 未登録");
        let r = run_safe(use_vm, &extra, &probe("read_file(\"@data/x.txt\")"));
        assert_eq!(r.stdout, "host", "[vm={use_vm}] root 内の not-found");
    }
}

/// DSW-AT-02: root 外の存在しない path を指す dangling final symlink への `write_file` /
/// `append_file` は、safe profile（`--fs-op data=write,create`）でも catch 可能な host error で
/// 止まり、root 外の target は作られない。tree-walk と VM の両方で確かめる。Unix だけ（Windows は未検証）。
#[cfg(unix)]
#[test]
fn dangling_final_symlink_write_and_append_are_denied() {
    for use_vm in [false, true] {
        for func in ["write_file", "append_file"] {
            let dir = TestDir::new("dsw-root");
            let outside = TestDir::new("dsw-outside");
            let target = outside.path.join("created.txt");
            let link = dir.path.join("link.txt");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let root = format!("data={}", dir.as_str());
            let extra = ["--fs-root", &root, "--fs-op", "data=write,create"];

            // 未捕捉なら exit 非 0。
            let r = run_safe(
                use_vm,
                &extra,
                &format!("{func}(\"@data/link.txt\", \"x\")"),
            );
            assert!(
                !r.status_ok,
                "{func}: dangling final symlink は拒否 [vm={use_vm}]: {}",
                r.stdout
            );
            assert!(
                !target.exists(),
                "{func}: root 外の target が作られない [vm={use_vm}]"
            );

            // catch 可能な host error。
            let script = format!(
                "try\n    {func}(\"@data/link.txt\", \"x\")\n    print(\"written\")\ncatch e\n    print(e)\nend"
            );
            let r = run_safe(use_vm, &extra, &script);
            assert!(
                r.status_ok,
                "{func}: catch できる [vm={use_vm}]: {}",
                r.stderr
            );
            assert!(
                r.stdout.contains("host function") && !r.stdout.contains("written"),
                "{func}: host error [vm={use_vm}]: {}",
                r.stdout
            );
            assert!(
                !target.exists(),
                "{func}: root 外の target が作られない（catch 後）[vm={use_vm}]"
            );
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "{func}: symlink は symlink のまま [vm={use_vm}]"
            );
        }
    }
}

// FHB-AT-03
#[cfg(unix)]
#[test]
fn fhb_at_03_safe_read() {
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::{Arc, atomic::AtomicBool, mpsc},
        thread,
    };
    let mut leaks = 0;
    for middle in [false, true] {
        for vm in [false, true] {
            let root = TestDir::new("fhb");
            let outside = TestDir::new("outside");
            fs::write(outside.path.join("f"), "outside").unwrap();
            let name = root.path.join("entry");
            let saved = root.path.join("saved");
            let link = root.path.join("link");
            if middle {
                fs::create_dir(&name).unwrap();
                fs::write(name.join("f"), "inside").unwrap();
                symlink(&outside.path, &link).unwrap();
            } else {
                fs::write(&name, "inside").unwrap();
                symlink(outside.path.join("f"), &link).unwrap();
            }
            let target = outside.path.join("f");
            let done = Arc::new(AtomicBool::new(false));
            let stop = done.clone();
            let (tx, rx) = mpsc::channel();
            let worker = thread::spawn(move || {
                let mut ready = Some(tx);
                while !stop.load(Ordering::Relaxed) {
                    if middle {
                        fs::rename(&name, &saved).unwrap();
                    } else {
                        fs::write(&saved, "inside").unwrap();
                    }
                    fs::rename(&link, &name).unwrap();
                    if let Some(tx) = ready.take() {
                        tx.send(()).unwrap();
                    }
                    if middle {
                        fs::rename(&name, &link).unwrap();
                    } else {
                        symlink(&target, &link).unwrap();
                    }
                    fs::rename(&saved, &name).unwrap();
                }
            });
            rx.recv().unwrap();
            let suffix = if middle { "/f" } else { "" };
            let script = format!(
                "for i in range(0, 2000)\n try\n print(read_file(\"@data/entry{suffix}\"))\n catch e\n print(e[\"type\"])\n end\nend\n"
            );
            let r = run_safe(
                vm,
                &[
                    "--fs-root",
                    &format!("data={}", root.as_str()),
                    "--fs-op",
                    "data=read",
                ],
                &script,
            );
            done.store(true, Ordering::Relaxed);
            worker.join().unwrap();
            assert!(r.status_ok);
            assert_eq!(r.stdout.lines().count(), 2000);
            for line in r.stdout.lines() {
                match line {
                    "inside" | "host" => (),
                    "outside" => leaks += 1,
                    _ => panic!("unexpected result"),
                }
            }
            // 差し替えを止めた後は、同じ path から中の中身を読める（拒否し続ける実装を通さない）。
            let r = run_safe(
                vm,
                &[
                    "--fs-root",
                    &format!("data={}", root.as_str()),
                    "--fs-op",
                    "data=read",
                ],
                &format!("print(read_file(\"@data/entry{suffix}\"))\n"),
            );
            assert!(r.status_ok);
            assert_eq!(r.stdout.trim_end(), "inside", "middle={middle} vm={vm}");
        }
    }
    assert_eq!(leaks, 0);
}
