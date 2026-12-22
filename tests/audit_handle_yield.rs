//! scheduler の handle の経路の `AdmissionQueued`・`SchedulerPreempted`・`HostPaused` の
//! `Yielded`/`Resumed`（audit-yield-emission-engine-poll、YEP-AT-01〜04）。
//!
//! 設計正本は `docs/determinism-and-audit.md` §7.2・§8・§15.3 と同 spec の
//! 「audit-yield-emission-engine-poll 実装スライス」小節。buffer・accumulator・記録の失敗を見る case は
//! 公開 API から届かないので、`src/engine.rs` の `#[cfg(test)]` にある。

use std::num::{NonZeroU64, NonZeroU128, NonZeroUsize};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tsumugi::{
    AdmissionPhase, AuditEnvelope, AuditEvent, AuditSink, AuditValuePolicy, AuditYieldReason,
    CapabilityCallContext, CapabilitySet, CompiledScript, CooperativeHostFunction, Engine,
    EngineLimits, ExecutionContext, ExecutionHandle, ExecutionOutcome, ExecutionRequest, HostArity,
    HostCallPoll, HostCost, HostFunctionDescriptor, HostFunctionId, HostFunctionRegistry,
    PollResult, PollSlice, TerminalOutcome, Value, YieldReason, new_ticket,
};

#[path = "support/handle_audit_sink.rs"]
mod handle_audit_sink;

use handle_audit_sink::{HandleSink, Reply, assert_stream, execution_id, outcome_of, yield_events};

const LOOP: &str = "let i = 0\nwhile i < 30\n  i = i + 1\nend\n";

fn request(id: u128) -> ExecutionRequest {
    ExecutionRequest::new().with_execution_id(execution_id(id))
}

fn limits(active: usize, queued: usize) -> EngineLimits {
    EngineLimits {
        max_active_executions: NonZeroUsize::new(active).unwrap(),
        max_queued_executions: queued,
        default_slice_fuel: NonZeroU64::new(10_000).unwrap(),
    }
}

fn audited(sink: &Arc<HandleSink>, limits: EngineLimits) -> Engine {
    Engine::with_audit_sink(limits, Arc::clone(sink) as Arc<dyn AuditSink>)
}

fn small() -> PollSlice {
    PollSlice { max_fuel: 16 }
}

fn poll_to_terminal(handle: &mut ExecutionHandle<'_, '_, '_>) -> ExecutionOutcome {
    for _ in 0..100_000 {
        if let PollResult::Terminal { outcome, .. } = handle.poll(small()).expect("poll") {
            return outcome;
        }
    }
    panic!("terminal に達しない");
}

/// 2 つの handle を交互に poll して、どちらも terminal まで進める。
fn run_both(first: &mut ExecutionHandle<'_, '_, '_>, second: &mut ExecutionHandle<'_, '_, '_>) {
    let (mut a, mut b) = (false, false);
    for _ in 0..100_000 {
        if !a {
            a = matches!(first.poll(small()).unwrap(), PollResult::Terminal { .. });
        }
        if !b {
            b = matches!(second.poll(small()).unwrap(), PollResult::Terminal { .. });
        }
        if a && b {
            return;
        }
    }
    panic!("terminal に達しない");
}

fn reason_of(result: &PollResult) -> Option<YieldReason> {
    match result {
        PollResult::Yielded { reason, .. } => Some(reason.clone()),
        _ => None,
    }
}

/// `id` の execution の envelope（submit の順）。stream の形（入れ子を含む）を確かめて返す。
fn stream(sink: &HandleSink, id: u128) -> Vec<AuditEnvelope> {
    let log: Vec<_> = sink
        .log()
        .into_iter()
        .filter(|e| e.execution_id == execution_id(id))
        .collect();
    assert_stream(&log);
    log
}

fn count(events: &[(bool, AuditYieldReason)], item: &(bool, AuditYieldReason)) -> usize {
    events.iter().filter(|e| *e == item).count()
}

/// `window` が `events` に連続して現れるか。
fn has_window(events: &[(bool, AuditYieldReason)], window: &[(bool, AuditYieldReason)]) -> bool {
    events.windows(window.len()).any(|w| w == window)
}

fn y(reason: AuditYieldReason) -> (bool, AuditYieldReason) {
    (true, reason)
}

fn r(reason: AuditYieldReason) -> (bool, AuditYieldReason) {
    (false, reason)
}

use AuditYieldReason::{HostPaused, SchedulerPreempted, SliceFuelExhausted};

fn queued(phase: AdmissionPhase) -> AuditYieldReason {
    AuditYieldReason::AdmissionQueued { resume_to: phase }
}

/// 完了済みの ticket を返す cooperative host function `instant`。
struct Instant(HostFunctionDescriptor, AtomicUsize);

impl CooperativeHostFunction for Instant {
    fn descriptor(&self) -> &HostFunctionDescriptor {
        &self.0
    }

    fn start(
        &self,
        _context: &mut CapabilityCallContext<'_>,
        _arguments: &[Value],
    ) -> HostCallPoll<Value> {
        let n = self.1.fetch_add(1, Ordering::SeqCst) as u64 + 1;
        let (ticket, completer) = new_ticket::<Value>(n);
        completer.complete(Ok(Value::Int(1)));
        HostCallPoll::Pending(ticket)
    }
}

fn host_context() -> ExecutionContext {
    let id = HostFunctionId::new(NonZeroU128::new(2).unwrap());
    let descriptor = HostFunctionDescriptor {
        id,
        name: "instant".to_string(),
        arity: HostArity::Exact(0),
        cost: HostCost::default(),
        argument_audit: Vec::new(),
        result_audit: AuditValuePolicy::Omit,
        may_block: false,
    };
    let registry = HostFunctionRegistry::builder()
        .register_cooperative(Arc::new(Instant(descriptor, AtomicUsize::new(0))))
        .unwrap()
        .build()
        .unwrap();
    let mut context = ExecutionContext::new();
    context.set_host_registry(Arc::new(registry));
    context.set_capabilities(
        CapabilitySet::builder()
            .grant_host_function(id)
            .unwrap()
            .build(),
    );
    context
}

fn make<'a>(
    engine: &'a Engine,
    phase: AdmissionPhase,
    script: &'a CompiledScript,
    context: &'a mut ExecutionContext,
    id: u128,
) -> ExecutionHandle<'a, 'a, 'a> {
    match phase {
        AdmissionPhase::Created => engine.create_execution(script, context, request(id)),
        AdmissionPhase::Linked => engine.start(script, context, request(id)),
    }
    .expect("handle")
}

// -----------------------------------------------------------------------------
// YEP-AT-01（AdmissionQueued）
// -----------------------------------------------------------------------------

#[test]
fn yep_at_01_admission_queued_pair_per_wait() {
    for phase in [AdmissionPhase::Created, AdmissionPhase::Linked] {
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 1));
        let script = engine.compile(LOOP).unwrap();
        let (mut first_context, mut second_context) =
            (ExecutionContext::new(), ExecutionContext::new());
        let mut first = make(&engine, phase, &script, &mut first_context, 1);
        let mut second = make(&engine, phase, &script, &mut second_context, 2);
        for _ in 0..3 {
            assert_eq!(
                reason_of(&second.poll(small()).unwrap()),
                Some(YieldReason::AdmissionQueued { resume_to: phase })
            );
        }
        assert_eq!(poll_to_terminal(&mut first), ExecutionOutcome::Completed);
        assert_eq!(poll_to_terminal(&mut second), ExecutionOutcome::Completed);

        // 先の handle は昇格を待たないので組が無い。
        let events = yield_events(&stream(&sink, 1));
        assert_eq!(count(&events, &y(queued(phase))), 0, "{phase:?}");

        let log = stream(&sink, 2);
        let events = yield_events(&log);
        assert_eq!(count(&events, &y(queued(phase))), 1, "{phase:?}");
        assert_eq!(count(&events, &r(queued(phase))), 1, "{phase:?}");
        // Started の直後に Yielded、Resumed は link・script のどの event よりも前。
        assert!(
            matches!(&log[1].event, AuditEvent::Yielded { reason, .. } if *reason == queued(phase)),
            "{:#?}",
            log
        );
        let (AuditEvent::Yielded { poll_index: a, .. }, AuditEvent::Resumed { poll_index: b, .. }) =
            (&log[1].event, &log[2].event)
        else {
            panic!("{log:#?}");
        };
        assert_eq!(a, b);
    }
}

#[test]
fn yep_at_01_promoted_before_first_poll_has_no_pair() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(1, 1));
    let script = engine.compile(LOOP).unwrap();
    let (mut first_context, mut second_context) =
        (ExecutionContext::new(), ExecutionContext::new());
    let mut first = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut first_context,
        1,
    );
    let mut second = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut second_context,
        2,
    );
    poll_to_terminal(&mut first);
    poll_to_terminal(&mut second);
    let events = yield_events(&stream(&sink, 2));
    assert!(
        !events
            .iter()
            .any(|(_, reason)| matches!(reason, AuditYieldReason::AdmissionQueued { .. })),
        "{events:?}"
    );
}

#[test]
fn yep_at_01_cancel_and_drop_while_queued() {
    for cancel in [true, false] {
        let sink = HandleSink::acking();
        let engine = audited(&sink, limits(1, 1));
        let script = engine.compile(LOOP).unwrap();
        let (mut first_context, mut second_context) =
            (ExecutionContext::new(), ExecutionContext::new());
        let _first = make(
            &engine,
            AdmissionPhase::Created,
            &script,
            &mut first_context,
            1,
        );
        let mut second = make(
            &engine,
            AdmissionPhase::Created,
            &script,
            &mut second_context,
            2,
        );
        second.poll(small()).unwrap();
        second.poll(small()).unwrap();
        if cancel {
            second.cancellation_token().cancel();
            assert_eq!(poll_to_terminal(&mut second), ExecutionOutcome::Cancelled);
        } else {
            drop(second);
        }
        let log = stream(&sink, 2);
        assert_eq!(outcome_of(&log), TerminalOutcome::Cancelled);
        let events = yield_events(&log);
        assert_eq!(
            events,
            vec![y(queued(AdmissionPhase::Created))],
            "cancel={cancel}"
        );
        assert!(matches!(&log[1].event, AuditEvent::Yielded { .. }));
    }
}

// -----------------------------------------------------------------------------
// YEP-AT-02（SchedulerPreempted）
// -----------------------------------------------------------------------------

/// 2 つの handle を決まった順で poll し、終わった順（execution の ID）を返す。
fn preempt_scenario(engine: &Engine, sink: Option<&HandleSink>) -> Vec<u128> {
    let script = engine.compile(LOOP).unwrap();
    let (mut first_context, mut second_context) =
        (ExecutionContext::new(), ExecutionContext::new());
    let mut first = make(
        engine,
        AdmissionPhase::Created,
        &script,
        &mut first_context,
        1,
    );
    let mut second = make(
        engine,
        AdmissionPhase::Created,
        &script,
        &mut second_context,
        2,
    );
    let preempted = Some(YieldReason::SchedulerPreempted);
    first.poll(small()).unwrap();
    assert_eq!(reason_of(&second.poll(small()).unwrap()), preempted);
    first.poll(small()).unwrap();
    // head になって 1 slice 進める。
    assert_eq!(
        reason_of(&second.poll(small()).unwrap()),
        Some(YieldReason::SliceFuelExhausted)
    );
    let before = sink.map(HandleSink::submits);
    for _ in 0..3 {
        assert_eq!(reason_of(&second.poll(small()).unwrap()), preempted);
    }
    assert_eq!(
        sink.map(HandleSink::submits),
        before,
        "非 head の poll は submit しない"
    );
    let mut order = Vec::new();
    let mut handles = [(1, Some(first)), (2, Some(second))];
    while order.len() < 2 {
        for (id, slot) in &mut handles {
            if let Some(handle) = slot
                && let PollResult::Terminal { .. } = handle.poll(small()).unwrap()
            {
                order.push(*id);
                *slot = None;
            }
        }
    }
    order
}

#[test]
fn yep_at_02_scheduler_preempted_pair_per_wait() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(2, 0));
    let order = preempt_scenario(&engine, Some(&sink));
    // run-turn の順は sink の無い Engine と同じ。
    assert_eq!(
        order,
        preempt_scenario(&Engine::with_limits(limits(2, 0)), None)
    );

    let events = yield_events(&stream(&sink, 2));
    // 最初の待ち（slice の前）と、slice の yield の後の 3 回の待ちで 2 組。
    assert_eq!(count(&events, &y(SchedulerPreempted)), 2, "{events:?}");
    assert_eq!(count(&events, &r(SchedulerPreempted)), 2, "{events:?}");
    assert!(
        has_window(
            &events,
            &[
                y(SliceFuelExhausted),
                y(SchedulerPreempted),
                r(SchedulerPreempted),
                r(SliceFuelExhausted),
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn yep_at_02_preempted_after_host_call_completion() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(2, 0));
    let host_script = engine
        .compile(&format!("let v = instant()\n{LOOP}"))
        .unwrap();
    let script = engine.compile(LOOP).unwrap();
    let (mut first_context, mut second_context) = (ExecutionContext::new(), host_context());
    let mut first = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut first_context,
        1,
    );
    let mut second = make(
        &engine,
        AdmissionPhase::Created,
        &host_script,
        &mut second_context,
        2,
    );
    let mut reached = false;
    for _ in 0..100 {
        if matches!(
            reason_of(&second.poll(small()).unwrap()),
            Some(YieldReason::HostCallPending { .. })
        ) {
            reached = true;
            break;
        }
    }
    assert!(reached);
    first.poll(small()).unwrap();
    // host call は完了済み。Ready になって非 head。
    assert_eq!(
        reason_of(&second.poll(small()).unwrap()),
        Some(YieldReason::SchedulerPreempted)
    );
    first.poll(small()).unwrap();
    run_both(&mut first, &mut second);

    let events = yield_events(&stream(&sink, 2));
    let host = events
        .iter()
        .find_map(|(_, reason)| {
            matches!(reason, AuditYieldReason::HostCallPending { .. }).then(|| reason.clone())
        })
        .expect("host call の yield");
    assert!(
        has_window(
            &events,
            &[
                y(host.clone()),
                y(SchedulerPreempted),
                r(SchedulerPreempted),
                r(host),
            ]
        ),
        "{events:?}"
    );
}

// -----------------------------------------------------------------------------
// YEP-AT-03（HostPaused）
// -----------------------------------------------------------------------------

#[test]
fn yep_at_03_pause_inside_slice_yield() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(1, 0));
    let script = engine.compile(LOOP).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = make(&engine, AdmissionPhase::Created, &script, &mut context, 1);
    assert_eq!(
        reason_of(&handle.poll(small()).unwrap()),
        Some(YieldReason::SliceFuelExhausted)
    );
    let before = sink.submits();
    handle.pause().unwrap();
    handle.resume().unwrap();
    assert_eq!(sink.submits(), before, "pause・resume は submit しない");
    assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Completed);
    let log = stream(&sink, 1);
    let events = yield_events(&log);
    assert_eq!(count(&events, &y(HostPaused)), 1);
    assert!(
        has_window(
            &events,
            &[
                y(SliceFuelExhausted),
                y(HostPaused),
                r(HostPaused),
                r(SliceFuelExhausted),
            ]
        ),
        "{events:?}"
    );
    // 組の間に BudgetCharged は無い（pause の前に flush した分は Yielded(HostPaused) の前にある）。
    let paused = log
        .iter()
        .position(|e| {
            matches!(
                &e.event,
                AuditEvent::Yielded {
                    reason: HostPaused,
                    ..
                }
            )
        })
        .unwrap();
    assert!(matches!(
        &log[paused + 1].event,
        AuditEvent::Resumed {
            previous_reason: HostPaused,
            ..
        }
    ));
}

#[test]
fn yep_at_03_pause_inside_admission_wait() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(1, 1));
    let script = engine.compile(LOOP).unwrap();
    let (mut first_context, mut second_context) =
        (ExecutionContext::new(), ExecutionContext::new());
    let mut first = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut first_context,
        1,
    );
    let mut second = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut second_context,
        2,
    );
    second.poll(small()).unwrap();
    // pause・resume を 3 回繰り返し、間に何も積まない待ちの poll を挟んでも組は 1 つ。
    for _ in 0..3 {
        second.pause().unwrap();
        second.resume().unwrap();
        second.pause().unwrap();
        second.resume().unwrap();
        assert_eq!(
            reason_of(&second.poll(small()).unwrap()),
            Some(YieldReason::AdmissionQueued {
                resume_to: AdmissionPhase::Created
            })
        );
    }
    poll_to_terminal(&mut first);
    assert_eq!(poll_to_terminal(&mut second), ExecutionOutcome::Completed);
    let events = yield_events(&stream(&sink, 2));
    let wait = queued(AdmissionPhase::Created);
    assert_eq!(
        &events[..4],
        &[y(wait.clone()), y(HostPaused), r(HostPaused), r(wait)],
        "{events:?}"
    );
    assert_eq!(count(&events, &y(HostPaused)), 1);
}

#[test]
fn yep_at_03_pause_inside_preempted_wait() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(2, 0));
    let script = engine.compile(LOOP).unwrap();
    let (mut first_context, mut second_context) =
        (ExecutionContext::new(), ExecutionContext::new());
    let mut first = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut first_context,
        1,
    );
    let mut second = make(
        &engine,
        AdmissionPhase::Created,
        &script,
        &mut second_context,
        2,
    );
    first.poll(small()).unwrap();
    for _ in 0..3 {
        assert_eq!(
            reason_of(&second.poll(small()).unwrap()),
            Some(YieldReason::SchedulerPreempted)
        );
        second.pause().unwrap();
        second.resume().unwrap();
    }
    run_both(&mut first, &mut second);
    let events = yield_events(&stream(&sink, 2));
    assert_eq!(count(&events, &y(HostPaused)), 1, "{events:?}");
    assert_eq!(count(&events, &y(SchedulerPreempted)), 1, "{events:?}");
    assert_eq!(
        &events[..4],
        &[
            y(SchedulerPreempted),
            y(HostPaused),
            r(HostPaused),
            r(SchedulerPreempted)
        ],
        "{events:?}"
    );
}

#[test]
fn yep_at_03_pause_inside_backpressure_wait() {
    let sink = HandleSink::new(|e| {
        if e.sequence == 2 {
            Reply::Pend
        } else {
            Reply::Ack
        }
    });
    let engine = audited(&sink, limits(1, 0));
    let script = engine.compile(LOOP).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = make(&engine, AdmissionPhase::Created, &script, &mut context, 1);
    let mut waiting = false;
    for _ in 0..10 {
        if reason_of(&handle.poll(small()).unwrap()) == Some(YieldReason::AuditBackpressure) {
            waiting = true;
            break;
        }
    }
    assert!(waiting);
    let before = sink.submits();
    handle.pause().unwrap();
    handle.resume().unwrap();
    assert_eq!(sink.submits(), before);
    assert!(sink.ack());
    assert_eq!(poll_to_terminal(&mut handle), ExecutionOutcome::Completed);
    let events = yield_events(&stream(&sink, 1));
    use AuditYieldReason::AuditBackpressure;
    assert!(
        has_window(
            &events,
            &[
                y(AuditBackpressure),
                y(HostPaused),
                r(HostPaused),
                r(AuditBackpressure),
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn yep_at_03_drop_while_paused() {
    let sink = HandleSink::acking();
    let engine = audited(&sink, limits(1, 0));
    let script = engine.compile(LOOP).unwrap();
    let mut context = ExecutionContext::new();
    let mut handle = make(&engine, AdmissionPhase::Created, &script, &mut context, 1);
    handle.poll(small()).unwrap();
    handle.pause().unwrap();
    drop(handle);
    let log = stream(&sink, 1);
    assert_eq!(outcome_of(&log), TerminalOutcome::Cancelled);
    // Yielded(HostPaused) の組は閉じずに Terminal が来る（間に drop の rollback の課金はありうる）。
    let events = yield_events(&log);
    assert_eq!(events.last(), Some(&y(HostPaused)), "{events:?}");
}
