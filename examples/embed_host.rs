//! Rust の host から Tsumugi を組み込む例（embedding-api §15 の EMB-AT-01、スライス embed-host-example）。
//!
//! 実行: `cargo run --example embed_host`
//!
//! crate root で公開された型だけを使う（`tsumugi::eval`・`tsumugi::vm`・`tsumugi::compiler` などの
//! low-level module と `unstable-bytecode` の feature には頼らない。`--no-default-features` でも build できる）。
//!
//! 流れ:
//! 1. `EngineBuilder` で tree-walk の engine を作る（VM は host function を受け付けない）。
//! 2. 外部に作用しない純粋な host function `double` を 1 つ登録し、監査 sink（メモリ）を付ける。
//! 3. capability は stdout（メモリへ書く `Output`）と `double` の呼び出しだけを grant する。`import` は使わない。
//! 4. 有限の `BudgetConfig` と clock で request を作り、`compile` → `link` → `run_audited` で実行する。
//! 5. fuel が足りない script を同じ engine・context で流すと `BudgetExceeded` で止まる。host process は続き、
//!    その後の run も動く。

use std::num::NonZeroU128;
use std::sync::{Arc, Mutex};

use tsumugi::{
    AdapterError, AuditEvent, AuditSink, AuditValuePolicy, Backend, BudgetConfig, CapabilitySet,
    CompileOptions, EmbeddingContext, EmbeddingEngine, EmbeddingOutcome, EmbeddingRequest,
    EngineConfig, ExecutionId, FakeClock, HostArity, HostCallError, HostCost, HostFunction,
    HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry, InMemoryAuditSink, LinkRequest,
    MonotonicClock, Output, Source, SourceId, Value,
};

/// stdout の写し先。メモリの buffer に書き込む `Output`。
struct MemoryOutput(Arc<Mutex<Vec<u8>>>);

impl Output for MemoryOutput {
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

/// 引数の整数を 2 倍にして返す、外部に作用しない host function。
struct Double(HostFunctionDescriptor);

impl HostFunction for Double {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.0
    }

    fn call(&self, arguments: &[Value]) -> Result<Value, HostCallError> {
        match arguments {
            [Value::Int(n)] => Ok(Value::Int(n * 2)),
            _ => Err(HostCallError::Host {
                category: "bad_argument".to_string(),
            }),
        }
    }
}

fn double_id() -> HostFunctionId {
    HostFunctionId::new(NonZeroU128::new(1).expect("non-zero"))
}

/// 例の実行結果。
pub struct ExampleReport {
    /// 1 本目の script の outcome（`Completed` を期待する）。
    pub first_outcome: EmbeddingOutcome,
    /// 2 本目（fuel が足りない script）の outcome（`BudgetExceeded` を期待する）。
    pub exceeded_outcome: EmbeddingOutcome,
    /// 3 本目（2 本目の後に同じ engine・context で流す script）の outcome。
    pub after_outcome: EmbeddingOutcome,
    /// script が stdout へ書いた全文（3 本の合計）。
    pub stdout: String,
    /// 1 本目の監査 event の種類の列。
    pub first_events: Vec<&'static str>,
}

fn event_kind(event: &AuditEvent) -> &'static str {
    match event {
        AuditEvent::ExecutionStarted { .. } => "ExecutionStarted",
        AuditEvent::CapabilityDecision { .. } => "CapabilityDecision",
        AuditEvent::HostCallStarted { .. } => "HostCallStarted",
        AuditEvent::HostCallFinished { .. } => "HostCallFinished",
        AuditEvent::BudgetCharged { .. } => "BudgetCharged",
        AuditEvent::Yielded { .. } => "Yielded",
        AuditEvent::Resumed { .. } => "Resumed",
        AuditEvent::Terminal { .. } => "Terminal",
    }
}

/// 例の本体。`main` から切り分けてあり、テストからも呼ぶ。
pub fn run_example() -> ExampleReport {
    // 1・2. engine（tree-walk）、host function、監査 sink。
    let registry = HostFunctionRegistry::builder()
        .register(Arc::new(Double(HostFunctionDescriptor {
            id: double_id(),
            name: "double".to_string(),
            arity: HostArity::Exact(1),
            cost: HostCost::default(),
            argument_audit: vec![AuditValuePolicy::Omit],
            result_audit: AuditValuePolicy::Omit,
            may_block: false,
        })))
        .expect("register")
        .build()
        .expect("build registry");
    let sink = Arc::new(InMemoryAuditSink::new());
    let engine = EmbeddingEngine::builder()
        .config(EngineConfig {
            backend: Backend::TreeWalk,
            ..EngineConfig::default()
        })
        .host_functions(registry)
        .audit_sink(sink.clone() as Arc<dyn AuditSink>)
        .build()
        .expect("build engine");

    // 3. stdout と host function だけを grant する。
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let capabilities = || {
        CapabilitySet::builder()
            .stdout(Arc::new(MemoryOutput(Arc::clone(&buffer))))
            .expect("stdout grant")
            .grant_host_function(double_id())
            .expect("host function grant")
            .build()
    };

    // 4. 有限の budget と deadline clock。`total_fuel` を `fuel` へ絞れる。
    let clock: Arc<dyn MonotonicClock> = Arc::new(FakeClock::new());
    let request = |id: u128, fuel: Option<u64>| {
        let mut budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        if let Some(fuel) = fuel {
            budget.total_fuel = fuel;
        }
        EmbeddingRequest::new(budget, Arc::clone(&clock))
            .expect("同じ clock の domain")
            .with_execution_id(ExecutionId::new(id.try_into().expect("non-zero")))
            .with_capabilities(capabilities())
    };

    let mut context = EmbeddingContext::new(&engine);
    let mut run = |id: u128, name: &str, text: &str, fuel: Option<u64>| {
        let script = engine
            .compile(
                Source::new(SourceId::new(name).expect("source id"), text),
                &CompileOptions {
                    retain_source: true,
                    ..CompileOptions::default()
                },
            )
            .expect("compile");
        let link_budget = BudgetConfig::standard(clock.as_ref()).expect("budget");
        let linked = engine
            .link(
                &script,
                LinkRequest::new(
                    ExecutionId::new(1u128.try_into().expect("non-zero")),
                    CapabilitySet::empty(),
                    link_budget,
                ),
            )
            .expect("link");
        engine
            .run_audited(&linked, &mut context, request(id, fuel))
            .outcome()
            .cloned()
            .expect("監査は成立する")
    };

    let first_outcome = run(1, "first", "print(double(21))\n", None);
    let first_events = sink
        .snapshot()
        .iter()
        .map(|envelope| event_kind(&envelope.event))
        .collect();
    // fuel の足りない script。`BudgetExceeded` で止まり、host process は続く。
    let exceeded_outcome = run(
        2,
        "exceeded",
        "let i = 0\nwhile true\n  i = i + 1\nend\n",
        Some(1_000),
    );
    let after_outcome = run(3, "after", "print(double(5))\n", None);

    let stdout = String::from_utf8(buffer.lock().expect("lock").clone()).expect("utf-8");
    ExampleReport {
        first_outcome,
        exceeded_outcome,
        after_outcome,
        stdout,
        first_events,
    }
}

/// outcome の種類の名前（usage などの詳細は出さない）。
fn outcome_name(outcome: &EmbeddingOutcome) -> &'static str {
    match outcome {
        EmbeddingOutcome::Completed { .. } => "Completed",
        EmbeddingOutcome::BudgetExceeded { .. } => "BudgetExceeded",
        other => panic!("{other:?}"),
    }
}

fn main() {
    let report = run_example();
    print!("stdout:\n{}", report.stdout);
    println!("first outcome: {}", outcome_name(&report.first_outcome));
    println!("first audit events: {:?}", report.first_events);
    println!(
        "exceeded outcome: {}",
        outcome_name(&report.exceeded_outcome)
    );
    println!("after outcome: {}", outcome_name(&report.after_outcome));
}
