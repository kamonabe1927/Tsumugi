//! fix-remove-rejects-plain-dir（RRD-AT-02）: `remove` が通常の directory を空でも消さないことを、
//! tree・`--vm` の safe profile と legacy profile の 4 通りで同じ stdout として固定する。

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!("tsumugi-rrd-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

const EXPECTED: &str =
    "host\nhost function の実行に失敗しました: remove (filesystem)\ntrue\ntrue\nfalse";

const TAIL: &str = "try\n  print(remove(e0))\ncatch e\n  print(e[\"type\"])\n  print(e[\"message\"])\nend\n\
print(path_exists(e0))\nprint(remove(f0))\nprint(path_exists(f0))\n";

fn safe_script() -> String {
    format!("let e0 = \"@d/emptydir\"\nlet f0 = \"@d/f.txt\"\n{TAIL}")
}

fn legacy_script() -> String {
    format!(
        "let dir = env(\"TSG_TEST_DIR\")\nlet e0 = path_join(dir, \"emptydir\")\nlet f0 = path_join(dir, \"f.txt\")\n{TAIL}"
    )
}

fn run(use_vm: bool, legacy: bool) -> String {
    let root = TestDir::new("root");
    std::fs::create_dir(root.path.join("emptydir")).expect("emptydir");
    std::fs::write(root.path.join("f.txt"), b"x").expect("f.txt");
    let work = TestDir::new("work");
    let script_path = work.path.join("s.tsg");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsumugi"));
    if use_vm {
        cmd.arg("--vm");
    }
    let root_str = root.path.to_str().expect("UTF-8 path").to_string();
    if legacy {
        std::fs::write(&script_path, legacy_script()).expect("write script");
        cmd.arg("--profile").arg("legacy").arg(&script_path);
        cmd.env("TSUMUGI_SANDBOX", &root_str);
        cmd.env("TSG_TEST_DIR", &root_str);
        cmd.env("TSUMUGI_ENV_ALLOW", "TSG_TEST_DIR");
    } else {
        std::fs::write(&script_path, safe_script()).expect("write script");
        cmd.arg("--fs-root")
            .arg(format!("d={root_str}"))
            .arg("--fs-op")
            .arg("d=delete,metadata")
            .arg(&script_path);
    }
    let output = cmd.output().expect("spawn tsumugi");
    assert!(
        output.status.success(),
        "[vm={use_vm} legacy={legacy}] stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // 実行後の実体: directory は残り、file は消えている。
    assert!(root.path.join("emptydir").is_dir());
    assert!(!root.path.join("f.txt").exists());
    String::from_utf8_lossy(&output.stdout)
        .replace("\r\n", "\n")
        .trim_end()
        .to_string()
}

#[test]
fn rrd_at_02_remove_rejects_plain_dir_in_four_configurations() {
    for legacy in [false, true] {
        for use_vm in [false, true] {
            assert_eq!(
                run(use_vm, legacy),
                EXPECTED,
                "[vm={use_vm} legacy={legacy}]"
            );
        }
    }
}
