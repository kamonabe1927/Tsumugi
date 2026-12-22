//! scheduler の handle の経路の監査のテスト（audit-handle-path-sink、HPS-AT-01〜05）が共有する sink。
//!
//! submit ごとの応答を closure で決める。`Pend` の batch は ticket を持ち、テストが後から
//! [`HandleSink::answer`] で結果を入れる。`tests/audit_handle_path.rs` と `src/engine.rs` の
//! `#[cfg(test)]` の両方が使う（後者では crate 自身を `tsumugi` の名前で参照する）。

#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tsumugi::audit::{AuditCompleter, new_audit_ticket};
use tsumugi::{
    AuditAck, AuditEnvelope, AuditEvent, AuditSink, AuditSinkError, AuditSubmit, AuditWaker,
    AuditYieldReason, ExecutionId, TerminalOutcome,
};

pub fn execution_id(id: u128) -> ExecutionId {
    ExecutionId::new(std::num::NonZeroU128::new(id).expect("nonzero"))
}

/// submit の応答と、ticket に入れる結果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    Ack,
    /// ticket を返す（submit の応答だけ）。
    Pend,
    Fail,
    WrongId,
    WrongSequence,
    Panic,
}

type Plan = Box<dyn FnMut(&AuditEnvelope) -> Reply + Send>;

pub struct HandleSink {
    plan: Mutex<Plan>,
    log: Mutex<Vec<AuditEnvelope>>,
    waiting: Mutex<VecDeque<(AuditCompleter, AuditAck)>>,
}

impl HandleSink {
    pub fn new(plan: impl FnMut(&AuditEnvelope) -> Reply + Send + 'static) -> Arc<Self> {
        Arc::new(Self {
            plan: Mutex::new(Box::new(plan)),
            log: Mutex::default(),
            waiting: Mutex::default(),
        })
    }

    pub fn acking() -> Arc<Self> {
        Self::new(|_| Reply::Ack)
    }

    pub fn pending() -> Arc<Self> {
        Self::new(|_| Reply::Pend)
    }

    /// submit された envelope（応答によらず、submit の順）。
    pub fn log(&self) -> Vec<AuditEnvelope> {
        self.log.lock().unwrap().clone()
    }

    pub fn events(&self) -> Vec<AuditEvent> {
        self.log().into_iter().map(|e| e.event).collect()
    }

    pub fn submits(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    /// いちばん古い ticket に結果を入れる。待つ ticket が無ければ `false`。
    pub fn answer(&self, reply: Reply) -> bool {
        let Some((completer, ack)) = self.waiting.lock().unwrap().pop_front() else {
            return false;
        };
        completer.complete(match reply {
            Reply::Fail => Err(AuditSinkError::Permanent),
            reply => Ok(wrong(ack, reply)),
        });
        true
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.lock().unwrap().is_empty()
    }

    pub fn ack(&self) -> bool {
        self.answer(Reply::Ack)
    }
}

fn wrong(mut ack: AuditAck, reply: Reply) -> AuditAck {
    match reply {
        Reply::WrongId => ack.execution_id = execution_id(0xdead),
        Reply::WrongSequence => ack.through_sequence += 1,
        _ => {}
    }
    ack
}

impl AuditSink for HandleSink {
    fn submit(&self, batch: Arc<[AuditEnvelope]>, _waker: AuditWaker) -> AuditSubmit {
        assert_eq!(batch.len(), 1, "1 件ずつ submit する");
        let envelope = batch[0].clone();
        self.log.lock().unwrap().push(envelope.clone());
        let ack = AuditAck {
            execution_id: envelope.execution_id,
            through_sequence: envelope.sequence,
        };
        let reply = (self.plan.lock().unwrap_or_else(|e| e.into_inner()))(&envelope);
        match reply {
            Reply::Pend => {
                let (ticket, completer) = new_audit_ticket();
                self.waiting.lock().unwrap().push_back((completer, ack));
                AuditSubmit::Pending(ticket)
            }
            Reply::Fail => AuditSubmit::Failed(AuditSinkError::Permanent),
            Reply::Panic => panic!("injected sink panic (test only)"),
            reply => AuditSubmit::Ack(wrong(ack, reply)),
        }
    }
}

/// stream の形: Started が sequence 0 に 1 件、Terminal が最後に 1 件、sequence に欠番・重複が無い。
/// Terminal の event を返す。
pub fn assert_stream(envelopes: &[AuditEnvelope]) -> AuditEvent {
    let events: Vec<_> = envelopes.iter().map(|e| &e.event).collect();
    for (i, envelope) in envelopes.iter().enumerate() {
        assert_eq!(envelope.sequence, i as u64, "{events:#?}");
        assert_eq!(envelope.execution_id, envelopes[0].execution_id);
    }
    let started = |e: &&&AuditEvent| matches!(e, AuditEvent::ExecutionStarted { .. });
    let terminal = |e: &&&AuditEvent| matches!(e, AuditEvent::Terminal { .. });
    assert_eq!(events.iter().filter(started).count(), 1, "{events:#?}");
    assert_eq!(events.iter().filter(terminal).count(), 1, "{events:#?}");
    assert!(started(&&events[0]), "{events:#?}");
    let last = *events.last().unwrap();
    assert!(terminal(&&last), "{events:#?}");
    assert_yield_nesting(&events);
    last.clone()
}

/// 同時に開いてよい yield の組の深さ（slice の yield・admission か preempt・pause・backpressure）。
pub const MAX_OPEN_PAIRS: usize = 4;

/// `Yielded`/`Resumed` の入れ子（§8・§15.3、audit-yield-emission-engine-poll YEP-AT-04）:
/// `Resumed` は一番内側の開いた `Yielded` と事由・`poll_index` が一致し、`poll_index` は組ごとに
/// 異なり、開いた組の深さは [`MAX_OPEN_PAIRS`] を超えない。Terminal で開いたままの組は許す。
pub fn assert_yield_nesting(events: &[&AuditEvent]) {
    let mut open: Vec<(AuditYieldReason, u64)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for event in events {
        match event {
            AuditEvent::Yielded {
                reason, poll_index, ..
            } => {
                assert!(seen.insert(*poll_index), "poll_index の重複: {events:#?}");
                open.push((reason.clone(), *poll_index));
                assert!(open.len() <= MAX_OPEN_PAIRS, "深さの超過: {events:#?}");
            }
            AuditEvent::Resumed {
                previous_reason,
                poll_index,
                ..
            } => {
                let top = open.pop();
                assert_eq!(
                    top,
                    Some((previous_reason.clone(), *poll_index)),
                    "Resumed が一番内側の組を閉じない: {events:#?}"
                );
            }
            _ => {}
        }
    }
}

/// `Yielded`・`Resumed` の event を (yield か, 事由) の列にする（stream の順）。
pub fn yield_events(envelopes: &[AuditEnvelope]) -> Vec<(bool, AuditYieldReason)> {
    envelopes
        .iter()
        .filter_map(|e| match &e.event {
            AuditEvent::Yielded { reason, .. } => Some((true, reason.clone())),
            AuditEvent::Resumed {
                previous_reason, ..
            } => Some((false, previous_reason.clone())),
            _ => None,
        })
        .collect()
}

/// 1 つの execution の stream の形を確かめ、Terminal の outcome を返す。
pub fn outcome_of(envelopes: &[AuditEnvelope]) -> TerminalOutcome {
    match assert_stream(envelopes) {
        AuditEvent::Terminal { outcome, .. } => outcome,
        other => panic!("{other:?}"),
    }
}

/// `Yielded(AuditBackpressure)` の event の数。
pub fn backpressure_yields(envelopes: &[AuditEnvelope]) -> usize {
    let reason = AuditYieldReason::AuditBackpressure;
    envelopes
        .iter()
        .filter(|e| matches!(&e.event, AuditEvent::Yielded { reason: r, .. } if *r == reason))
        .count()
}
