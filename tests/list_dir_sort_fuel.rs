//! fuel-bulk-charge-b3: `list_dir` の整列の fuel（版 7、execution-control §4.1。受入基準 FBCb3-AT-03、
//! needs-design issue #703 の判断 Q1 = A）。
//!
//! 決まった名前を決まった順で返す test 用の `DirectoryHandle`（`tests/list_dir_metadata_grant.rs` の `Fake`・`Shared`
//! と同じ形）を grant し、tree と VM、revision 0.21 以降と 0.20 以下で、「成功する最小の上限 N」を測る。
//! 整列の価格は整列後の並び `s_1, …, s_n` の `(Σ ceil(min(len(s_i), len(s_{i+1})) / 64)) × ceil(log2 n)` で、
//! adapter が返す順に依らない。

use std::collections::BTreeSet;
use std::num::{NonZeroU64, NonZeroU128};
use std::sync::{Arc, Mutex};

use tsumugi::budget::BudgetConfig;
use tsumugi::capability::{
    DirectoryEntry, EntryKind, FileHandle, OpenFileRequest, Output, PublicMetadata, RelativePath,
    RemoveKind,
};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;
use tsumugi::{
    AdapterError, CapabilitySet, DirectoryHandle, FilesystemCapability, FilesystemRoot,
    FsOperation, LanguageRevision, MountName, SymlinkPolicy,
};

/// 決まった名前を決まった順（重複も含めてそのまま）で返す adapter。
struct Fake {
    names: Vec<String>,
}

struct Shared(Arc<Fake>);

const POLICY: NonZeroU128 = NonZeroU128::MIN;

impl DirectoryHandle for Shared {
    fn policy_id(&self) -> NonZeroU128 {
        POLICY
    }
    fn symlink_policy(&self) -> SymlinkPolicy {
        SymlinkPolicy::DenyAll
    }
    fn open_file(
        &self,
        _path: &RelativePath,
        _request: OpenFileRequest,
    ) -> Result<Box<dyn FileHandle>, AdapterError> {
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
        Err(AdapterError::Host("not found".into()))
    }
    fn list(
        &self,
        _path: &RelativePath,
        _max_entries: Option<NonZeroU64>,
    ) -> Result<Vec<DirectoryEntry>, AdapterError> {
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
        POLICY
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), AdapterError> {
        Ok(())
    }
}

fn caps(names: &[String], sink: &Arc<Mutex<Vec<u8>>>) -> CapabilitySet {
    let ops: BTreeSet<FsOperation> = [FsOperation::Metadata, FsOperation::List]
        .into_iter()
        .collect();
    let adapter = Arc::new(Fake {
        names: names.to_vec(),
    });
    let root = FilesystemRoot::new(
        MountName::new("d").expect("mount"),
        POLICY,
        ops,
        SymlinkPolicy::DenyAll,
        Arc::new(Shared(adapter)),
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

/// `source` を fuel 上限 `fuel` で実行し、(結果, stdout) を返す。
fn run(
    use_vm: bool,
    revision: LanguageRevision,
    source: &str,
    names: &[String],
    fuel: u64,
) -> (Result<(), TsumugiError>, String) {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("parse");
    let config = BudgetConfig::for_legacy(fuel, 1_000_000);
    let result = if use_vm {
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::with_budget(chunk, config);
        vm.set_capabilities(caps(names, &sink));
        vm.set_language_revision(revision);
        vm.charge_link_graph(source.len() as u64, &program, &[])
            .and_then(|_| vm.run())
    } else {
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_capabilities(caps(names, &sink));
        evaluator.set_language_revision(revision);
        evaluator.run(&program, source.len() as u64)
    };
    let stdout = String::from_utf8(sink.lock().expect("lock").clone()).expect("utf8");
    (result, stdout)
}

const LIST: &str = "let xs = list_dir(\"@d\")\n";
const LIST_PRINT: &str = "for x in list_dir(\"@d\")\n  print(x)\nend\n";

/// 「成功する最小の上限 N」を 2 つの engine と 2 つの revision で求め、すべて一致することと、N − 1 では
/// fuel の上限で失敗して error が engine の間で一致することを確かめて返す。
fn min_fuel(label: &str, source: &str, names: &[String]) -> u64 {
    let mut found = Vec::new();
    for revision in [LanguageRevision::CURRENT, LanguageRevision::V0_20] {
        for use_vm in [false, true] {
            let ok = |n: u64| run(use_vm, revision, source, names, n).0.is_ok();
            let (mut lo, mut hi) = (0u64, 1u64 << 16);
            assert!(ok(hi), "[{label}] {hi} で成功しない");
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if ok(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            found.push(hi);
        }
        let n = found[found.len() - 1];
        let tree = run(false, revision, source, names, n - 1)
            .0
            .expect_err("N − 1");
        let vm = run(true, revision, source, names, n - 1)
            .0
            .expect_err("N − 1");
        assert!(
            tree.to_string().contains("ステップ上限に達しました"),
            "[{label}] {tree}"
        );
        assert_eq!(
            tree, vm,
            "[{label} {revision:?}] N − 1 の error が tree/VM で一致"
        );
    }
    assert!(
        found.iter().all(|n| *n == found[0]),
        "[{label}] N が engine・revision で一致: {found:?}"
    );
    found[0]
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// `ceil(bytes / 64)`。
fn ceil64(bytes: usize) -> i64 {
    bytes.div_ceil(64) as i64
}

/// 名前の列の課金のうち、名前の byte 長で変わるもの: response bytes の `ceil(合計 / 64)`（`charge_host_response_bytes`）、
/// 結果の String body の copy（`track_result`、名前ごとの `ceil(bytes / 64)`。版 4 から変わらない）、整列の価格。
fn length_dependent(list: &[String]) -> (i64, i64, i64) {
    let response = ceil64(list.iter().map(String::len).sum());
    let copy = list.iter().map(|s| ceil64(s.len())).sum();
    let mut sorted = list.to_vec();
    sorted.sort();
    let n = sorted.len();
    let price = if n <= 1 {
        0
    } else {
        let pairs: i64 = sorted
            .windows(2)
            .map(|w| ceil64(w[0].len().min(w[1].len())))
            .sum();
        let log2 = (usize::BITS - (n - 1).leading_zeros()) as i64;
        pairs * log2
    };
    (response, copy, price)
}

/// FBCb3-AT-03（並び）: revision 0.21 以降と 0.20 以下の結果の並びが今と同じ（コードポイント順）で互いに一致し、
/// 消費 fuel も 2 つの revision・両 engine で一致する。
#[test]
fn fbcb3_at_03_order_same_across_revisions() {
    let list = names(&["b", "c", "a", "日本語", "B", "a.b", "a..b"]);
    let mut expected: Vec<String> = list.clone();
    expected.sort();
    for revision in [LanguageRevision::CURRENT, LanguageRevision::V0_20] {
        for use_vm in [false, true] {
            let (result, stdout) = run(use_vm, revision, LIST_PRINT, &list, 1_000_000);
            result.unwrap_or_else(|e| panic!("[{revision:?} vm={use_vm}] {e}"));
            let printed: Vec<&str> = stdout.lines().collect();
            assert_eq!(printed, expected, "[{revision:?} vm={use_vm}]");
        }
    }
    min_fuel("並び", LIST_PRINT, &list);
}

/// FBCb3-AT-03（名前の byte 長）: 名前の byte 長だけが違う 2 つの directory（entry 2 つは比較 1 回、entry 3 つは
/// 隣り合う 2 組 × 2）の N の差が、response bytes の fuel の差と、式の値（整列の価格）の差と、結果の String body の
/// copy（版 4 からの `track_result`。本スライスで変えていない）の差の和になる。
#[test]
fn fbcb3_at_03_price_by_name_length() {
    for count in [2usize, 3] {
        let make = |len: usize| -> Vec<String> {
            (0..count)
                .map(|i| ((b'a' + i as u8) as char).to_string().repeat(len))
                .collect()
        };
        let (a, b) = (make(64), make(65));
        let na = min_fuel(&format!("{count} entries 64"), LIST, &a) as i64;
        let nb = min_fuel(&format!("{count} entries 65"), LIST, &b) as i64;
        let (ra, ca, pa) = length_dependent(&a);
        let (rb, cb, pb) = length_dependent(&b);
        // 価格の差は entry 2 つで 1（比較 1 回の Q1 の値の差 2 − 1）、entry 3 つで
        // (2 + 2) × ceil(log2 3) − (1 + 1) × ceil(log2 3) = 4。
        assert_eq!(
            pb - pa,
            if count == 2 { 1 } else { 4 },
            "[{count}] 価格の差"
        );
        assert_eq!(
            nb - na,
            (rb - ra) + (cb - ca) + (pb - pa),
            "[{count}] N の差"
        );
    }
}

/// FBCb3-AT-03（列挙順に依らない、#703-Q1 = A）: 同じ名前の集合を整列済みの順・逆順・それ以外の順で返させると、
/// entry 3 つと 5 つの directory で消費 fuel が順に依らず一致し、2 つの revision と両 engine でも一致する。
/// 同じ名前を 2 回返す adapter でも、返す順に依らず一致する。
#[test]
fn fbcb3_at_03_independent_of_adapter_order() {
    let long = |c: char, len: usize| c.to_string().repeat(len);
    let sets: Vec<Vec<String>> = vec![
        vec![long('a', 70), long('b', 10), long('c', 130)],
        vec![
            long('a', 64),
            long('b', 65),
            long('c', 200),
            long('d', 1),
            long('e', 129),
        ],
        // 重複あり（同じ名前を 2 回返す）。
        vec![long('x', 70), long('y', 3), long('x', 70), long('z', 140)],
    ];
    for set in sets {
        let mut sorted = set.clone();
        sorted.sort();
        let mut reversed = sorted.clone();
        reversed.reverse();
        let mut rotated = sorted.clone();
        rotated.rotate_left(1);
        let mut swapped = sorted.clone();
        swapped.swap(0, sorted.len() - 1);
        let orders = [set.clone(), sorted, reversed, rotated, swapped];
        let base = min_fuel("順 0", LIST, &orders[0]);
        for (i, order) in orders.iter().enumerate().skip(1) {
            assert_eq!(
                min_fuel(&format!("順 {i}"), LIST, order),
                base,
                "[{set:?}] 順 {i}: {order:?}"
            );
        }
        // 価格が入っていること（0 ではない）。
        assert!(length_dependent(&set).2 > 0);
    }
}
