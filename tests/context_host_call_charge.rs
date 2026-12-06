//! fix-context-host-call-charge（needs-design issue #694）: `env` / `now` / `exit` と `input` を
//! capability 判定の前に host call として `max_host_calls` に数える。受入基準 CHC-AT-01..05
//! （docs/execution-control.md の同名スライス小節）。tree と VM の両方で確かめる。

use std::num::NonZeroU128;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use tsumugi::budget::{BudgetConfig, BudgetUsage};
use tsumugi::capability::{FixedClock, InputLine};
use tsumugi::compiler::Compiler;
use tsumugi::error::TsumugiError;
use tsumugi::eval::Evaluator;
use tsumugi::lexer::Lexer;
use tsumugi::parser::Parser;
use tsumugi::vm::Vm;
use tsumugi::{
    AdapterError, CapabilitySet, DataClassification, EnvironmentSnapshot, EnvironmentValue, Input,
    ProcessExit,
};

const CALLS_MSG: &str = "host call の呼び出し回数が上限を超えました";
const INPUT_CALLS_MSG: &str = "input の呼び出し回数が上限を超えました";
const INPUT_BYTES_MSG: &str = "input の総バイト数が上限を超えました";

fn pid() -> NonZeroU128 {
    NonZeroU128::new(1).expect("non-zero")
}

/// 呼び出し回数を数え、行を順に返す（尽きたら EOF）Input adapter。`fail` なら host error。
struct CountingInput {
    reads: Arc<AtomicU64>,
    lines: Vec<String>,
    fail: bool,
}

impl Input for CountingInput {
    fn policy_id(&self) -> NonZeroU128 {
        pid()
    }

    fn read_line(&self) -> Result<InputLine, AdapterError> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst) as usize;
        if self.fail {
            return Err(AdapterError::Host("boom".to_string()));
        }
        Ok(match self.lines.get(n) {
            Some(line) => InputLine::Line(line.clone()),
            None => InputLine::Eof,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Grant {
    None,
    /// Environment（`K` = "v"）・Clock・ProcessExit・Stdin（行 "hello"）を grant する。
    All,
    /// Stdin だけ grant し、読み取りは host error になる。
    FailingInput,
    /// Stdin だけ grant し、行を持たない（最初の読み取りが EOF になる）。
    EmptyInput,
}

fn capabilities(grant: Grant, reads: &Arc<AtomicU64>) -> CapabilitySet {
    match grant {
        Grant::None => CapabilitySet::empty(),
        Grant::All | Grant::FailingInput | Grant::EmptyInput => {
            let input = CountingInput {
                reads: Arc::clone(reads),
                lines: if grant == Grant::EmptyInput {
                    Vec::new()
                } else {
                    vec!["hello".to_string(); 64]
                },
                fail: grant == Grant::FailingInput,
            };
            let mut builder = CapabilitySet::builder()
                .stdin(Arc::new(input))
                .expect("stdin");
            if grant == Grant::All {
                let env = EnvironmentSnapshot::from_entries([(
                    "K".to_string(),
                    EnvironmentValue::new("v", DataClassification::Public).expect("value"),
                )])
                .expect("snapshot");
                builder = builder
                    .environment(env)
                    .expect("env")
                    .clock(Arc::new(FixedClock::new(
                        pid(),
                        UNIX_EPOCH + Duration::from_secs(1),
                    )))
                    .expect("clock")
                    .process_exit(ProcessExit::new(pid()))
                    .expect("exit");
            }
            builder.build()
        }
    }
}

struct Outcome {
    result: Result<(), TsumugiError>,
    usage: BudgetUsage,
    reads: u64,
}

fn run(source: &str, config: BudgetConfig, grant: Grant, use_vm: bool) -> Outcome {
    let program = Parser::new(Lexer::new(source).tokenize())
        .parse()
        .expect("parse");
    let reads = Arc::new(AtomicU64::new(0));
    let (result, usage) = if use_vm {
        let chunk = Compiler::new().compile(&program).expect("compile");
        let mut vm = Vm::with_budget(chunk, config);
        vm.set_capabilities(capabilities(grant, &reads));
        vm.charge_link_graph(source.len() as u64, &program, &[])
            .expect("charge_link");
        let result = vm.run();
        (result, vm.budget_usage())
    } else {
        let mut evaluator = Evaluator::with_budget(config);
        evaluator.set_capabilities(capabilities(grant, &reads));
        let result = evaluator.run(&program, source.len() as u64);
        (result, evaluator.budget_usage())
    };
    Outcome {
        result,
        usage,
        reads: reads.load(Ordering::SeqCst),
    }
}

fn config() -> BudgetConfig {
    BudgetConfig::for_legacy(10_000_000, 10_000_000)
}

/// `call` を `try` / `catch` で囲んで `n` 回まわす script。`in_fn` なら関数本体の中で。
fn repeat_guarded(call: &str, n: u32, in_fn: bool) -> String {
    let body = format!("try\n    {call}\n  catch e\n    let swallowed = 1\n  end\n");
    if in_fn {
        format!("fn once()\n  {body}end\nlet i = 0\nwhile i < {n}\n  once()\n  i = i + 1\nend\n")
    } else {
        format!(
            "let i = 0\nwhile i < {n}\n  try\n    {call}\n  catch e\n    let swallowed = 1\n  end\n  i = i + 1\nend\n"
        )
    }
}

fn message(outcome: &Outcome) -> String {
    match &outcome.result {
        Ok(()) => String::new(),
        Err(e) => e.to_string(),
    }
}

const FOUR: [&str; 5] = ["now()", "env(\"K\")", "input()", "exit(0)", "exit(256)"];

/// CHC-AT-01: 未 grant の 4 つ（と範囲外の `exit(256)`）は `try` / `catch` で囲んでも、N 回目まで
/// catch でき、N+1 回目で catch 不能の予算超過になる。関数本体の中でも同じ。tree と VM で一致する。
#[test]
fn chc_at_01_ungranted_calls_stop_at_max_host_calls() {
    const N: u32 = 5;
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        for call in FOUR {
            for in_fn in [false, true] {
                let mut cfg = config();
                cfg.max_host_calls = u64::from(N);
                let ok = run(&repeat_guarded(call, N, in_fn), cfg, Grant::None, use_vm);
                assert!(
                    ok.result.is_ok(),
                    "[{mode}] {call} fn={in_fn}: N 回目まで catch できるはず: {}",
                    message(&ok)
                );
                assert_eq!(
                    ok.usage.committed.host_calls,
                    u64::from(N),
                    "[{mode}] {call}"
                );

                let over = run(
                    &repeat_guarded(call, N + 1, in_fn),
                    cfg,
                    Grant::None,
                    use_vm,
                );
                assert!(
                    message(&over).contains(CALLS_MSG),
                    "[{mode}] {call} fn={in_fn}: N+1 回目で止まるはず: {}",
                    message(&over)
                );
            }
        }
        // `input` は max_input_calls も N にすると §7.2 の優先順位で InputCalls が primary。
        let mut cfg = config();
        cfg.max_host_calls = u64::from(N);
        cfg.max_input_calls = u64::from(N);
        let over = run(
            &repeat_guarded("input()", N + 1, false),
            cfg,
            Grant::None,
            use_vm,
        );
        assert!(
            message(&over).contains(INPUT_CALLS_MSG),
            "[{mode}] {}",
            message(&over)
        );
    }
}

/// CHC-AT-02: grant した `env`・`now` は 1 回ごとに host_calls が 1 増え、byte は増えない。
/// 上限 N を超えると N+1 回目で止まる。
#[test]
fn chc_at_02_granted_calls_are_counted_without_bytes() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        for call in ["now()", "env(\"K\")"] {
            let source = format!("{call}\n{call}\n{call}\n");
            let out = run(&source, config(), Grant::All, use_vm);
            out.result
                .unwrap_or_else(|e| panic!("[{mode}] {call}: {e}"));
            let c = out.usage.committed;
            assert_eq!(c.host_calls, 3, "[{mode}] {call}");
            assert_eq!(c.host_request_bytes, 0, "[{mode}] {call}");
            assert_eq!(c.host_response_bytes, 0, "[{mode}] {call}");
            assert_eq!(c.host_call_bytes, 0, "[{mode}] {call}");

            let mut cfg = config();
            cfg.max_host_calls = 3;
            let over = run(&format!("{source}{call}\n"), cfg, Grant::All, use_vm);
            assert!(message(&over).contains(CALLS_MSG), "[{mode}] {call}");
        }
    }
}

/// CHC-AT-03: `input` の count と byte。
#[test]
fn chc_at_03_input_count_and_bytes() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        // grant あり: 2 回読む（"hello" 5 byte × 2）。
        let out = run("input()\ninput()\n", config(), Grant::All, use_vm);
        out.result.unwrap_or_else(|e| panic!("[{mode}]: {e}"));
        let c = out.usage.committed;
        assert_eq!((c.input_calls, c.host_calls), (2, 2), "[{mode}]");
        assert_eq!(c.input_bytes, 10, "[{mode}]");
        assert_eq!(c.host_response_bytes, 10, "[{mode}]");
        assert_eq!(c.host_call_bytes, 10, "[{mode}]");
        assert_eq!(c.host_request_bytes, 0, "[{mode}]");

        // EOF: count は 1 増え、byte は 0（EOF は 0 byte として課金される）。
        let out = run("input()\n", config(), Grant::EmptyInput, use_vm);
        out.result.unwrap_or_else(|e| panic!("[{mode}] EOF: {e}"));
        assert_eq!(out.reads, 1, "[{mode}] EOF");
        let c = out.usage.committed;
        assert_eq!((c.input_calls, c.host_calls), (1, 1), "[{mode}] EOF");
        assert_eq!(
            (c.input_bytes, c.host_response_bytes, c.host_call_bytes),
            (0, 0, 0),
            "[{mode}] EOF"
        );

        // 未 grant と host error: count は増え、byte は増えない。
        for grant in [Grant::None, Grant::FailingInput] {
            let out = run(
                &repeat_guarded("input()", 1, false),
                config(),
                grant,
                use_vm,
            );
            out.result
                .unwrap_or_else(|e| panic!("[{mode}] {grant:?}: {e}"));
            let c = out.usage.committed;
            assert_eq!((c.input_calls, c.host_calls), (1, 1), "[{mode}] {grant:?}");
            assert_eq!(
                (c.input_bytes, c.host_response_bytes, c.host_call_bytes),
                (0, 0, 0),
                "[{mode}] {grant:?}"
            );
        }

        // max_input_bytes = 行の長さ − 1: count を払った後に InputBytes で止まる。
        let mut cfg = config();
        cfg.max_input_bytes = 4;
        let out = run("input()\n", cfg, Grant::All, use_vm);
        assert!(
            message(&out).contains(INPUT_BYTES_MSG),
            "[{mode}] {}",
            message(&out)
        );
        assert_eq!(out.usage.committed.input_calls, 1, "[{mode}]");
        assert_eq!(out.usage.committed.host_calls, 1, "[{mode}]");
    }
}

/// CHC-AT-04: 課金は host 境界の前。`max_host_calls` を使い切った後の `input()` は stdin から読まず、
/// `exit(3)` は `Exited` にならずに予算超過で止まる。
#[test]
fn chc_at_04_charge_precedes_host_boundary() {
    for use_vm in [false, true] {
        let mode = if use_vm { "VM" } else { "tree" };
        let mut cfg = config();
        cfg.max_host_calls = 1;
        let out = run("input()\ninput()\n", cfg, Grant::All, use_vm);
        assert!(message(&out).contains(CALLS_MSG), "[{mode}]");
        assert_eq!(out.reads, 1, "[{mode}] 2 回目は stdin を読まない");

        let out = run("now()\nexit(3)\n", cfg, Grant::All, use_vm);
        assert!(
            message(&out).contains(CALLS_MSG),
            "[{mode}] exit は予算超過で止まるはず: {}",
            message(&out)
        );
    }
}

/// CHC-AT-05（併せて確認）: 同じ script の tree と VM の usage が一致する。
#[test]
fn chc_at_05_tree_and_vm_usage_match() {
    let scripts = [
        "now()\nenv(\"K\")\ninput()\ninput()\n",
        "try\n  input()\ncatch e\n  let x = 1\nend\ntry\n  exit(256)\ncatch e\n  let y = 1\nend\n",
    ];
    for grant in [Grant::None, Grant::All, Grant::FailingInput] {
        for src in scripts {
            let tree = run(src, config(), grant, false);
            let vm = run(src, config(), grant, true);
            assert_eq!(
                tree.result.is_ok(),
                vm.result.is_ok(),
                "{grant:?} {src}: {} / {}",
                message(&tree),
                message(&vm)
            );
            let (t, v) = (tree.usage.committed, vm.usage.committed);
            assert_eq!(t.host_calls, v.host_calls, "{grant:?} {src}");
            assert_eq!(t.input_calls, v.input_calls, "{grant:?} {src}");
            assert_eq!(t.input_bytes, v.input_bytes, "{grant:?} {src}");
            assert_eq!(
                t.host_response_bytes, v.host_response_bytes,
                "{grant:?} {src}"
            );
            assert_eq!(t.host_call_bytes, v.host_call_bytes, "{grant:?} {src}");
            assert_eq!(tree.reads, vm.reads, "{grant:?} {src}");
        }
    }
}
