//! REV-014: 同じ process で facade の request ごとに policy が分かれることを確かめる。
use std::num::NonZeroU128;
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, UNIX_EPOCH};
use tsumugi::capability::{FixedClock, InputLine, ProcessExit};
use tsumugi::error::ErrorKind;
use tsumugi::{
    AdapterError, Backend, BudgetConfig, BudgetUsage, CapabilitySet, CompileOptions,
    DataClassification, EmbeddingContext as Context, EmbeddingEngine as Engine,
    EmbeddingOutcome as Outcome, EmbeddingRequest as Request, EngineConfig, EnvironmentSnapshot,
    EnvironmentValue, ExecutionId, FakeClock, FilesystemCapability, FilesystemRoot, FsOperation,
    Input, LanguageRevision, LinkError, LinkRequest, MountName, OsDirectoryHandle, Output, Source,
    SourceId, SymlinkPolicy, SyncAuditSink,
};
#[path = "support/counting_resolver.rs"]
mod counting_resolver;

const BACKENDS: [Backend; 2] = [Backend::TreeWalk, Backend::VmExperimental];
const SCRIPT: &str = r#"print(env("K"))
print(env("ONLY_A"))
print(len(args()))
print(args()[0])
print(now())
print(input())
try
  print(read_file("@data/error_break_outside_loop.tsg"))
catch e
  print(e["type"])
end
try
  exit(7)
catch e
  print(e["type"])
end
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tenant {
    A,
    B,
}
use Tenant::*;

#[derive(Default)]
struct Capture(Mutex<Vec<u8>>);
impl Output for Capture {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::MIN
    }
    fn write_all(&self, bytes: &[u8]) -> Result<(), AdapterError> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(())
    }
    fn flush(&self) -> Result<(), AdapterError> {
        Ok(())
    }
}
impl Input for Tenant {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(2 + *self as u128).unwrap()
    }
    fn read_line(&self) -> Result<InputLine, AdapterError> {
        Ok(InputLine::Line(format!("line-{self:?}")))
    }
}

fn engine(backend: Backend) -> Engine {
    Engine::builder()
        .config(EngineConfig {
            backend,
            language_revision: LanguageRevision::CURRENT,
            audit_sink: None,
            audit_slice_fuel: None,
        })
        .allow_experimental_backend(true)
        .audit_sink(Arc::new(SyncAuditSink::new()))
        .build()
        .unwrap()
}
fn link_request(caps: CapabilitySet) -> LinkRequest {
    LinkRequest::new(
        ExecutionId::new(NonZeroU128::MIN),
        caps,
        BudgetConfig::standard(&FakeClock::new()).unwrap(),
    )
}
fn request(t: Tenant) -> Request {
    let clock = Arc::new(FakeClock::new());
    let mut budget = BudgetConfig::standard(clock.as_ref()).unwrap();
    (budget.total_fuel, budget.max_collection_elements) = match t {
        A => (100_000, 256),
        B => (2_000, 32),
    };
    Request::new(budget, clock)
        .unwrap()
        .with_execution_id(ExecutionId::new(NonZeroU128::MIN))
}
fn execute(engine: &Engine, ctx: &mut Context, text: &str, req: Request) -> Outcome {
    let source = Source::new(SourceId::new("main.tsg").unwrap(), text);
    let script = engine
        .compile(
            source,
            &CompileOptions {
                retain_source: true,
                ..Default::default()
            },
        )
        .unwrap();
    let linked = engine
        .link(&script, link_request(CapabilitySet::empty()))
        .unwrap();
    engine.run(&linked, ctx, req)
}
fn tenant_request(t: Tenant, out: Arc<Capture>) -> Request {
    let value = |s: &str| EnvironmentValue::new(s, DataClassification::Public).unwrap();
    let mut entries = vec![("K".to_owned(), value(if t == A { "alpha" } else { "beta" }))];
    let mut args = vec![format!("arg-{t:?}")];
    let mut caps = CapabilitySet::builder()
        .stdout(out)
        .unwrap()
        .stdin(Arc::new(t))
        .unwrap()
        .clock(Arc::new(FixedClock::new(
            NonZeroU128::new(4 + t as u128).unwrap(),
            UNIX_EPOCH + Duration::from_secs(if t == A { 42 } else { 17 }),
        )))
        .unwrap();
    if t == A {
        entries.push(("ONLY_A".to_owned(), value("secret")));
        args.push("private".into());
        let pid = NonZeroU128::new(6).unwrap();
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        assert!(base.is_absolute());
        let handle = OsDirectoryHandle::new(base, pid, SymlinkPolicy::DenyAll);
        let root = FilesystemRoot::new(
            MountName::new("data").unwrap(),
            pid,
            [FsOperation::Read].into_iter().collect(),
            SymlinkPolicy::DenyAll,
            Arc::new(handle),
        )
        .unwrap();
        caps = caps
            .filesystem(FilesystemCapability::new([root]).unwrap())
            .unwrap()
            .process_exit(ProcessExit::new(NonZeroU128::new(7).unwrap()))
            .unwrap();
    }
    request(t).with_arguments(args).with_capabilities(
        caps.environment(EnvironmentSnapshot::from_entries(entries).unwrap())
            .unwrap()
            .build(),
    )
}

// 固定値と照合してから、単独実行との比較用に usage 全体を返す。
fn run(engine: &Engine, ctx: &mut Context, t: Tenant) -> BudgetUsage {
    let out = Arc::new(Capture::default());
    let result = execute(engine, ctx, SCRIPT, tenant_request(t, out.clone()));
    let expected = match t {
        A => "alpha\nsecret\n2\narg-A\n42\nline-A\nbreak\n\n",
        B => "beta\nnull\n1\narg-B\n17\nline-B\nsandbox\ncapability\n",
    };
    assert_eq!(
        std::str::from_utf8(&out.0.lock().unwrap()).unwrap(),
        expected,
        "{result:?}"
    );
    match (t, result) {
        (A, Outcome::Exited { code: 7, usage }) | (B, Outcome::Completed { usage }) => usage,
        other => panic!("{other:?}"),
    }
}
fn fresh(e: &Engine, t: Tenant) -> BudgetUsage {
    run(e, &mut Context::new(e), t)
}
fn baseline(backend: Backend, t: Tenant) -> BudgetUsage {
    let single = fresh(&engine(backend), t);
    assert_eq!(
        single.committed,
        fresh(&engine(Backend::TreeWalk), t).committed
    );
    single
}

// EIS-AT-01
#[test]
fn independent_engines_in_both_orders() {
    for backend in BACKENDS {
        for [x, y] in [[A, B], [B, A]] {
            let first = engine(backend);
            let second = engine(backend);
            let results = [fresh(&first, x), fresh(&second, y), fresh(&first, x)];
            assert_eq!(
                results,
                [
                    baseline(backend, x),
                    baseline(backend, y),
                    baseline(backend, x)
                ]
            );
        }
    }
}

// EIS-AT-02
#[test]
fn reused_context_replaces_grants_arguments_and_limits() {
    for backend in BACKENDS {
        let e = engine(backend);
        let mut ctx = Context::new(&e);
        for t in [A, B, A, B] {
            // context に残る値は heap の baseline に含まれる。
            assert_eq!(
                run(&e, &mut ctx, t).committed,
                baseline(backend, t).committed
            );
        }
        for t in [A, B, A, B] {
            for (script, kind) in [
                ("range(0, 64)\n", ErrorKind::CollectionLimit),
                (
                    "for i in range(0, 20)\n  for j in range(0, 20)\n    i + j\n  end\nend\n",
                    ErrorKind::StepLimit,
                ),
            ] {
                match (t, execute(&e, &mut ctx, script, request(t))) {
                    (A, Outcome::Completed { .. }) => (),
                    (B, Outcome::BudgetExceeded { error, .. }) => assert_eq!(error.code, kind),
                    other => panic!("{script}: {other:?}"),
                }
            }
        }
        for (script, kind) in [
            ("env(\"K\")", ErrorKind::Capability),
            ("now()", ErrorKind::Capability),
            ("input()", ErrorKind::Capability),
            ("print(1)", ErrorKind::Capability),
            (
                "read_file(\"@data/error_break_outside_loop.tsg\")",
                ErrorKind::Sandbox,
            ),
            ("exit(7)", ErrorKind::Capability),
        ] {
            run(&e, &mut ctx, A);
            match execute(
                &e,
                &mut ctx,
                script,
                request(B).with_capabilities(CapabilitySet::empty()),
            ) {
                Outcome::RuntimeError { error, .. } => assert_eq!(error.code, kind),
                other => panic!("{script}: {other:?}"),
            }
        }
    }
}

// EIS-AT-03
#[test]
fn concurrent_requests_share_only_the_engine() {
    for backend in BACKENDS {
        let e = &engine(backend);
        let gate = &Barrier::new(8);
        let singles = [A, B].map(|t| baseline(backend, t));
        std::thread::scope(|scope| {
            for t in [A, B].into_iter().cycle().take(8) {
                let expected = &singles[t as usize];
                scope.spawn(move || {
                    gate.wait();
                    for _ in 0..8 {
                        assert_eq!(&fresh(e, t), expected);
                    }
                });
            }
        });
    }
}

// EIS-AT-04
#[test]
fn resolver_is_selected_for_each_link() {
    let mut committed = [None, None];
    for backend in BACKENDS {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let e = engine(backend);
            let source = Source::new(SourceId::new("main.tsg").unwrap(), "import \"a.tsg\"\n");
            let script = e
                .compile(
                    source,
                    &CompileOptions {
                        retain_source: true,
                        ..Default::default()
                    },
                )
                .unwrap();
            for i in order {
                if i == 2 {
                    assert!(matches!(
                        e.link(&script, link_request(CapabilitySet::empty())),
                        Err(LinkError::Denied(_))
                    ));
                    continue;
                }
                let body = ["exit(1)\n", "exit(2)\n"][i];
                let (resolver, _) =
                    counting_resolver::CountingResolver::new(&[("@default/a.tsg", body)]);
                let linked = e
                    .link(&script, link_request(resolver.capabilities()))
                    .unwrap();
                let req = tenant_request(A, Arc::default());
                match e.run(&linked, &mut Context::new(&e), req) {
                    Outcome::Exited { code, usage } => {
                        assert_eq!(code, i as u8 + 1);
                        assert_eq!(
                            *committed[i].get_or_insert(usage.committed),
                            usage.committed
                        );
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
    }
}
