//! compile-parse-budget（CPB-AT-01..03）: `Engine::compile`（facade・scheduler）の root source の lex・parse を
//! compile の台帳で止める。
//!
//! 仕様: `docs/execution-control.md`「compile-parse-budget 実装スライス」。CLI（CPB-AT-04）は
//! `tests/differential.rs`、tree と VM の差分（CPB-AT-05）は `tests/vm_parity.rs`。

use std::sync::Arc;

use tsumugi::budget::{BudgetConfig, DEFAULT_TOTAL_FUEL};
use tsumugi::{
    BudgetResource, CapabilitySet, CompileDiagnosticCode, CompileErrors, CompileOptions,
    EmbeddingEngine, ExecutionId, ExecutionPhase, LinkError, LinkRequest, Source, SourceId,
};

fn engine() -> EmbeddingEngine {
    EmbeddingEngine::builder()
        .audit_sink(Arc::new(tsumugi::SyncAuditSink::new()))
        .build()
        .expect("engine")
}

fn base() -> BudgetConfig {
    BudgetConfig::for_legacy(DEFAULT_TOTAL_FUEL, 1_000_000)
}

fn compile(
    engine: &EmbeddingEngine,
    text: &str,
    budget: BudgetConfig,
) -> Result<tsumugi::EmbeddingCompiledScript, CompileErrors> {
    engine.compile(
        Source::new(SourceId::new("main").expect("id"), text),
        &CompileOptions {
            budget,
            ..CompileOptions::default()
        },
    )
}

/// 診断がちょうど 1 件の `BudgetExceeded` で、その resource と phase `Compile` を返す。
fn exceeded(result: Result<tsumugi::EmbeddingCompiledScript, CompileErrors>) -> BudgetResource {
    let Err(errors) = result else {
        panic!("compile は失敗する");
    };
    assert_eq!(errors.diagnostics.len(), 1, "{errors:?}");
    match &errors.diagnostics[0].code {
        CompileDiagnosticCode::BudgetExceeded(e) => {
            assert_eq!(e.phase, ExecutionPhase::Compile);
            e.resource
        }
        other => panic!("BudgetExceeded ではない: {other:?}"),
    }
}

/// CPB-AT-01: source の上限は lex の前。parse error の source でも budget の 1 件だけ。
#[test]
fn cpb_at_01_source_limits_before_lex() {
    let engine = engine();
    let ok = "let x = 1\n";
    let len = ok.len() as u64;

    let mut b = base();
    b.max_single_source_bytes = len;
    assert!(compile(&engine, ok, b).is_ok(), "長さちょうどは成功");
    b.max_single_source_bytes = len - 1;
    assert_eq!(
        exceeded(compile(&engine, ok, b)),
        BudgetResource::SingleSourceBytes
    );

    // parse error になる source を上限の長さを超えるように伸ばす。
    let bad = format!("let = = =\n#{}\n", "a".repeat(64));
    let mut b = base();
    b.max_single_source_bytes = bad.len() as u64 - 1;
    assert_eq!(
        exceeded(compile(&engine, &bad, b)),
        BudgetResource::SingleSourceBytes
    );

    let mut b = base();
    b.max_source_count = 0;
    assert_eq!(
        exceeded(compile(&engine, &bad, b)),
        BudgetResource::SourceCount
    );
    let mut b = base();
    b.max_source_bytes = bad.len() as u64 - 1;
    assert_eq!(
        exceeded(compile(&engine, &bad, b)),
        BudgetResource::SourceBytes
    );

    // 単一 source の上限と fuel の両方を超えると §7.2 の順で Fuel が primary。
    let big = format!("#{}\n", "a".repeat(200));
    let mut b = base();
    b.max_single_source_bytes = 100;
    b.total_fuel = 3;
    assert_eq!(exceeded(compile(&engine, &big, b)), BudgetResource::Fuel);
}

/// CPB-AT-01（Q6 = A）: import あり・resolver 未 grant・root が上限超過は compile の BudgetExceeded。
/// 同じ root を既定で compile したあと、同じ厳しい budget で link すると `Denied`。
#[test]
fn cpb_at_01_compile_exceeded_precedes_link_denied() {
    let engine = engine();
    let root = "import \"a\"\nlet x = 1\n";
    let mut strict = base();
    strict.max_single_source_bytes = root.len() as u64 - 1;
    assert_eq!(
        exceeded(compile(&engine, root, strict)),
        BudgetResource::SingleSourceBytes
    );

    let script = compile(&engine, root, base()).expect("既定の budget で compile できる");
    let request = LinkRequest::new(
        ExecutionId::new(std::num::NonZeroU128::new(1).unwrap()),
        CapabilitySet::empty(),
        strict,
    );
    assert!(matches!(
        engine.link(&script, request),
        Err(LinkError::Denied(_))
    ));
}

/// 同じ script・同じ budget で `Engine::link` が通る最小の fuel。
fn min_link_fuel(engine: &EmbeddingEngine, text: &str) -> u64 {
    let script = compile(engine, text, base()).expect("compile");
    let try_link = |fuel: u64| {
        let mut b = base();
        b.total_fuel = fuel;
        let request = LinkRequest::new(
            ExecutionId::new(std::num::NonZeroU128::new(1).unwrap()),
            CapabilitySet::empty(),
            b,
        );
        engine.link(&script, request).is_ok()
    };
    (0..1000).find(|f| try_link(*f)).expect("1000 以内で通る")
}

/// CPB-AT-02: fuel は `ceil(b / 64) + n`。link の台帳の最小の fuel と一致する。
#[test]
fn cpb_at_02_fuel_matches_link_ledger() {
    let engine = engine();
    // 'let x = 1\nlet y = 2\n'（20 byte）、AST node は let 2 と値 2 の 4。
    let text = "let x = 1\nlet y = 2\n";
    let n = 4u64;
    let expected = (text.len() as u64).div_ceil(64) + n;

    let mut b = base();
    b.total_fuel = expected;
    assert!(compile(&engine, text, b).is_ok());
    b.total_fuel = expected - 1;
    assert_eq!(exceeded(compile(&engine, text, b)), BudgetResource::Fuel);
    assert_eq!(min_link_fuel(&engine, text), expected);

    // source の fuel が足りなければ parse error の source でも budget の 1 件だけ。
    let bad = format!("let = = =\n#{}\n", "a".repeat(200));
    let mut b = base();
    b.total_fuel = (bad.len() as u64).div_ceil(64) - 1;
    assert_eq!(exceeded(compile(&engine, &bad, b)), BudgetResource::Fuel);
}

/// CPB-AT-03: 既定は §3.1 の 2 MiB。facade と scheduler の両方で同じ境界。
#[test]
fn cpb_at_03_default_limit_facade_and_scheduler() {
    let mib2 = 2 * 1024 * 1024;
    let at = format!("#{}", "a".repeat(mib2 - 1));
    let over = format!("#{}", "a".repeat(mib2));
    assert_eq!((at.len(), over.len()), (mib2, mib2 + 1));

    let engine = engine();
    let compile_default = |text: &str| {
        engine.compile(
            Source::new(SourceId::new("main").expect("id"), text),
            &CompileOptions::default(),
        )
    };
    assert!(compile_default(&at).is_ok());
    assert_eq!(
        exceeded(compile_default(&over)),
        BudgetResource::SingleSourceBytes
    );

    let scheduler = tsumugi::Engine::new();
    assert!(scheduler.compile(&at).is_ok());
    let Err(errors) = scheduler.compile(&over) else {
        panic!("2 MiB + 1 は失敗");
    };
    assert_eq!(errors.len(), 1);
    let expected = |requested: usize| {
        tsumugi::budget::control_stop_to_error(
            tsumugi::ControlStop::BudgetExceeded(tsumugi::BudgetExceeded {
                resource: BudgetResource::SingleSourceBytes,
                limit: mib2 as u64,
                used: 0,
                reserved: 0,
                requested: requested as u64,
                unit: tsumugi::BudgetUnit::Bytes,
                phase: ExecutionPhase::Compile,
            }),
            0,
            0,
        )
    };
    assert_eq!(errors[0].message(), expected(over.len()).message());

    // parse error の source でも budget の 1 件だけ（lex・parse の前に止まる）。
    let bad = format!("let = = =\n#{}", "a".repeat(mib2));
    let Err(errors) = scheduler.compile(&bad) else {
        panic!("失敗");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].message(), expected(bad.len()).message());
}
