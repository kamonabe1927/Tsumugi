//! fix-list-dir-metadata-grant: `list_dir` で `Metadata` も事前に要求し、adapter の返す不正な
//! entry 名を `host` error にする。受入基準 LMG-AT-01..04（docs/capability-model.md の同名スライス
//! 小節、§8.4・§12、D-105・D-106・D-156）。LMG-AT-05 は `tests/vm_parity.rs`。
//!
//! 呼び出しを数え、指定した名前を返す `DirectoryHandle` を grant する埋め込み API の test。
//! tree と VM の両方で、同じ script が同じ結果・同じ adapter 呼び出し回数になることを確かめる。

use std::collections::BTreeSet;
use std::num::{NonZeroU64, NonZeroU128};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tsumugi::budget::{BudgetConfig, BudgetUsage};
use tsumugi::capability::{
    DirectoryEntry, EntryKind, FileHandle, OpenFileRequest, Output, PublicMetadata, RelativePath,
    RemoveKind,
};
use tsumugi::compiler::Compiler;
use tsumugi::error::{ErrorKind, TsumugiError};
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;
use tsumugi::{
    AdapterError, CapabilitySet, DirectoryHandle, FilesystemCapability, FilesystemRoot,
    FsOperation, MountName, SymlinkPolicy,
};

/// `list` の呼び出しを数え、決まった名前を返す adapter。
struct Fake {
    policy: NonZeroU128,
    names: Vec<String>,
    lists: AtomicUsize,
    /// `list` 以外の呼び出し（`metadata` / `open_file`）の回数。
    probes: AtomicUsize,
}

impl Fake {
    fn new(names: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            policy: NonZeroU128::new(1).expect("non-zero"),
            names: names.iter().map(|s| s.to_string()).collect(),
            lists: AtomicUsize::new(0),
            probes: AtomicUsize::new(0),
        })
    }
}

struct Shared(Arc<Fake>);

impl DirectoryHandle for Shared {
    fn policy_id(&self) -> NonZeroU128 {
        self.0.policy
    }
    fn symlink_policy(&self) -> SymlinkPolicy {
        SymlinkPolicy::DenyAll
    }
    fn open_file(
        &self,
        _path: &RelativePath,
        _request: OpenFileRequest,
    ) -> Result<Box<dyn FileHandle>, AdapterError> {
        self.0.probes.fetch_add(1, Ordering::SeqCst);
        Err(AdapterError::Host("unused".into()))
    }
    fn create_dir(&self, _path: &RelativePath) -> Result<(), AdapterError> {
        Ok(())
    }
    fn metadata(
        &self,
        _path: &RelativePath,
        _follow_final: bool,
    ) -> Result<PublicMetadata, AdapterError> {
        self.0.probes.fetch_add(1, Ordering::SeqCst);
        Err(AdapterError::Host("not found".into()))
    }
    fn list(
        &self,
        _path: &RelativePath,
        _max_entries: Option<NonZeroU64>,
    ) -> Result<Vec<DirectoryEntry>, AdapterError> {
        self.0.lists.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .0
            .names
            .iter()
            .map(|name| DirectoryEntry {
                name: name.clone(),
                kind: EntryKind::File,
            })
            .collect())
    }
    fn remove(&self, _path: &RelativePath, _kind: RemoveKind) -> Result<(), AdapterError> {
        Ok(())
    }
    fn rename(
        &self,
        _from: &RelativePath,
        _to_directory: &dyn DirectoryHandle,
        _to: &RelativePath,
        _replace: bool,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
}

struct Capture(Arc<Mutex<Vec<u8>>>);

impl Output for Capture {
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

fn caps(adapter: &Arc<Fake>, ops: &[FsOperation], sink: &Arc<Mutex<Vec<u8>>>) -> CapabilitySet {
    let ops: BTreeSet<FsOperation> = ops.iter().copied().collect();
    let root = FilesystemRoot::new(
        MountName::new("d").expect("mount"),
        adapter.policy,
        ops,
        SymlinkPolicy::DenyAll,
        Arc::new(Shared(Arc::clone(adapter))),
    )
    .expect("root");
    let fs = FilesystemCapability::new(vec![root]).expect("fs");
    CapabilitySet::builder()
        .filesystem(fs)
        .expect("grant filesystem")
        .stdout(Arc::new(Capture(Arc::clone(sink))))
        .expect("grant stdout")
        .build()
}

struct Outcome {
    result: Result<(), TsumugiError>,
    stdout: String,
    usage: BudgetUsage,
}

fn run(use_vm: bool, source: &str, adapter: &Arc<Fake>, ops: &[FsOperation]) -> Outcome {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("parse");
    let config = BudgetConfig::for_legacy(1_000_000, 1_000_000);
    let (result, usage) = if use_vm {
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::with_budget(chunk, config);
        vm.set_capabilities(caps(adapter, ops, &sink));
        vm.charge_link_graph(source.len() as u64, &program, &[])
            .expect("charge_link");
        let result = vm.run();
        (result, vm.budget_usage())
    } else {
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_capabilities(caps(adapter, ops, &sink));
        let result = evaluator.run(&program, source.len() as u64);
        (result, evaluator.budget_usage())
    };
    let stdout = String::from_utf8(sink.lock().expect("lock").clone()).expect("utf8");
    Outcome {
        result,
        stdout,
        usage,
    }
}

const LIST: &str = "let xs = list_dir(\"@d\")\nfor x in xs\n  print(x)\nend\n";
const LIST_CAUGHT: &str =
    "try\n  let xs = list_dir(\"@d\")\n  print(\"ok\")\ncatch e\n  print(e[\"type\"])\nend\n";

/// LMG-AT-01: `Metadata` か `List` のどちらかが欠けると adapter 0 回で sandbox error。
/// 対象が有るときと無いときで同じ error。
#[test]
fn lmg_at_01_missing_metadata_or_list_is_denied_before_adapter() {
    use FsOperation::{List, Metadata};
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut messages = Vec::new();
        for (ops, names) in [
            (vec![List], vec!["a"]),
            (vec![List], vec![]),
            (vec![Metadata], vec!["a"]),
            (vec![Metadata], vec![]),
        ] {
            let adapter = Fake::new(&names);
            let out = run(use_vm, LIST, &adapter, &ops);
            let err = out.result.expect_err(&format!("[{mode}] {ops:?}: sandbox"));
            assert_eq!(err.kind(), Some(ErrorKind::Sandbox), "[{mode}] {err:?}");
            assert_eq!(adapter.lists.load(Ordering::SeqCst), 0, "[{mode}] list");
            assert_eq!(adapter.probes.load(Ordering::SeqCst), 0, "[{mode}] probe");
            assert_eq!(out.usage.committed.host_response_bytes, 0, "[{mode}]");
            messages.push(err.to_string());

            // catch できる。
            let adapter = Fake::new(&names);
            let out = run(use_vm, LIST_CAUGHT, &adapter, &ops);
            out.result
                .unwrap_or_else(|e| panic!("[{mode}] catch: {e:?}"));
            assert_eq!(out.stdout, "sandbox\n", "[{mode}]");
            assert_eq!(adapter.lists.load(Ordering::SeqCst), 0, "[{mode}]");
        }
        assert!(
            messages.iter().all(|m| m == &messages[0]),
            "[{mode}] 欠けた authority・対象の有無によらず同じ error: {messages:?}"
        );
    }
}

/// LMG-AT-02: 両方あれば `list` が 1 回呼ばれ、整列した List になる。
#[test]
fn lmg_at_02_both_grants_lists_sorted() {
    use FsOperation::{List, Metadata};
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let adapter = Fake::new(&["b", "c", "a"]);
        let out = run(use_vm, LIST, &adapter, &[Metadata, List]);
        out.result.unwrap_or_else(|e| panic!("[{mode}] {e:?}"));
        assert_eq!(out.stdout, "a\nb\nc\n", "[{mode}]");
        assert_eq!(adapter.lists.load(Ordering::SeqCst), 1, "[{mode}]");
    }
}

/// LMG-AT-02（CLI）: safe profile で `--fs-op d=list` だけなら sandbox error、
/// `--fs-op d=metadata,list` なら成功する。
#[test]
fn lmg_at_02_cli_safe_profile_requires_metadata_and_list() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let dir = std::env::temp_dir().join(format!("tsumugi-lmg-{}-{use_vm}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("f.txt"), "x").expect("write");
        let script = dir.join("s.tsg");
        std::fs::write(&script, "for x in list_dir(\"@d\")\n  print(x)\nend\n").expect("script");
        let invoke = |ops: &str| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_tsumugi"));
            if use_vm {
                command.arg("--vm");
            }
            command
                .arg("--fs-root")
                .arg(format!("d={}", dir.display()))
                .arg("--fs-op")
                .arg(format!("d={ops}"))
                .arg(&script)
                .output()
                .expect("run tsumugi")
        };
        let denied = invoke("list");
        assert!(!denied.status.success(), "[{mode}] list だけは失敗する");
        let stderr = String::from_utf8_lossy(&denied.stderr);
        assert!(
            stderr.contains("ファイルシステム操作が許可されていません"),
            "[{mode}] {stderr}"
        );
        let allowed = invoke("metadata,list");
        assert!(
            allowed.status.success(),
            "[{mode}] {}",
            String::from_utf8_lossy(&allowed.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&allowed.stdout).trim(),
            "f.txt\ns.tsg"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// LMG-AT-03: 不正な名前が 1 つでもあれば catch 可能な host error（`invalid_entry_name`）。
/// 成功の List は返さず、`host_response_bytes` は 0。
#[test]
fn lmg_at_03_invalid_entry_name_is_host_error() {
    use FsOperation::{List, Metadata};
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        for bad in ["", ".", "..", "a/b", "../../etc/passwd"] {
            let adapter = Fake::new(&["good", bad, "zzz"]);
            let out = run(use_vm, LIST, &adapter, &[Metadata, List]);
            let err = out
                .result
                .expect_err(&format!("[{mode}] {bad:?}: host error"));
            assert_eq!(err.error_type(), "host", "[{mode}] {bad:?}");
            assert!(
                err.message().contains("invalid_entry_name"),
                "[{mode}] {bad:?}: {}",
                err.message()
            );
            assert_eq!(out.stdout, "", "[{mode}] {bad:?}: 部分結果を出さない");
            assert_eq!(out.usage.committed.host_response_bytes, 0, "[{mode}]");
            assert_eq!(adapter.lists.load(Ordering::SeqCst), 1, "[{mode}]");

            // catch して実行を続けられる。
            let adapter = Fake::new(&["good", bad]);
            let out = run(use_vm, LIST_CAUGHT, &adapter, &[Metadata, List]);
            out.result
                .unwrap_or_else(|e| panic!("[{mode}] catch: {e:?}"));
            assert_eq!(out.stdout, "host\n", "[{mode}] {bad:?}");
        }
    }
}

/// LMG-AT-04: §8.4 が挙げる 4 つ以外の名前は拒否しない。
#[test]
fn lmg_at_04_other_names_are_not_rejected() {
    use FsOperation::{List, Metadata};
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let names = ["a\\b", "a:b", "...", ".hidden", "a..b", "日本語"];
        let adapter = Fake::new(&names);
        let out = run(use_vm, LIST, &adapter, &[Metadata, List]);
        out.result.unwrap_or_else(|e| panic!("[{mode}] {e:?}"));
        let mut expected: Vec<&str> = names.to_vec();
        expected.sort();
        let printed: Vec<&str> = out.stdout.lines().collect();
        assert_eq!(printed, expected, "[{mode}]");
    }
}
