//! scheduler の handle の経路の監査の駆動（audit-handle-path-sink、`docs/determinism-and-audit.md`
//! §8・§10・§10.1・§10.2）。
//!
//! [`ExecutionHandle::poll`] は 1 slice 以内に host へ戻るので、facade の `AuditDelivery` のように
//! 呼び出しの中で ack を待たない。未配送の event の列と、ack を待つ 1 件を handle が持ち、区切り
//! （開始・slice・terminal・cancel）ごとに [`HandleAudit::pump`] が 1 件ずつ append・submit する。
//! 評価器の buffer・queue の計器・Terminal の写し・再入の guard は facade と同じ関数を使う。

use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::{Engine, ExecutionHandle, ExecutionOutcome, ExecutionRequest, ExecutionState};
use super::{HandleError, PollResult, PollSlice, YieldReason};
use crate::audit::{
    AuditBudget, AuditEnvelope, AuditErrorPayload, AuditEvent, AuditFailure, AuditJournal,
    AuditSink, AuditSubmit, AuditTicket, AuditWaker, HostTimestamp, RedactionPolicy,
    TerminalOutcome,
};
use crate::embedding::{self, EngineId, ExecutionId};
use crate::error::ErrorKind;
use crate::eval::Evaluator;
use crate::host_pending::{ExecutionWaker, Wake};
use crate::scheduler::StartError;

/// sink を持つ [`super::Engine`] の監査の設定（clone で共有する）。
pub(super) struct EngineAudit {
    /// 再入 guard（§10）に渡す Engine の ID。
    id: EngineId,
    /// `Engine` の `UnwindSafe` を変えないよう包む（sink の panic は submit の口で捕捉する）。
    sink: AssertUnwindSafe<Arc<dyn AuditSink>>,
    budget: AuditBudget,
    redaction_policy: RedactionPolicy,
    /// drop で配送し切れなかった event がある（以後の開始を `AuditUnavailable` で拒否する）。
    unavailable: AtomicBool,
    /// journal へ append した envelope の控え（テスト用。handle の drop の後も読める）。
    #[cfg(test)]
    pub(super) journal_log: Mutex<Vec<AuditEnvelope>>,
}

impl EngineAudit {
    pub(super) fn new(sink: Arc<dyn AuditSink>, budget: AuditBudget) -> Self {
        Self {
            id: EngineId::allocate(),
            sink: AssertUnwindSafe(sink),
            budget,
            redaction_policy: RedactionPolicy::default(),
            unavailable: AtomicBool::new(false),
            #[cfg(test)]
            journal_log: Mutex::new(Vec::new()),
        }
    }

    /// sink の callback の中からの呼び出しなら、外側の execution に印を立てて `true` を返す。
    pub(super) fn rejects_reentry(&self) -> bool {
        crate::audit::reject_sink_callback_reentry(self.id)
    }
}

fn internal_start_error() -> StartError {
    let fault_id = embedding::next_fault_id();
    StartError::InternalFailure {
        fault_id,
        safe_message: embedding::internal_fault_message(fault_id),
    }
}

/// `set_waker` の差し替えを、submit 済みの batch にも反映するための waker の置き場所。
#[derive(Default)]
struct WakerCell(Mutex<Option<ExecutionWaker>>);

impl Wake for WakerCell {
    fn wake(&self) {
        // lock を放してから鳴らす。
        let waker = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// 配送が終わるまで保留する、その区切りの本来の結果。
enum Held {
    /// 開始の区切り。配送の後は、保存した state から同じ `poll` で通常の段へ入る。
    Start(ExecutionState),
    /// slice の yield。
    Yield(YieldReason),
    /// 決まった Terminal。
    Terminal {
        outcome: ExecutionOutcome,
        audit: TerminalOutcome,
        error: Option<AuditErrorPayload>,
    },
}

/// 開いている scheduler の待ち（audit-yield-emission-engine-poll Q1=A）。ひと続きの待ちごとに
/// `Yielded`/`Resumed` を 1 組積むため、最初の `Yielded` を積んだ待ちを控える。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SchedulerWait {
    /// admission queue 待ち（`AdmissionQueued`）。昇格を見た step 3 で終わる。
    Admission,
    /// run-turn の非 head（`SchedulerPreempted`）。head になった step 5 で終わる。
    Preempted,
}

/// sink が `Pending` を返した batch。
struct Waiting {
    ticket: AuditTicket,
    batch: Arc<[AuditEnvelope]>,
    /// この待ちで `Yielded(AuditBackpressure)` を積んだか（ack で対の `Resumed` を積む）。
    paired: bool,
}

/// handle 1 つの監査の状態。
pub(super) struct HandleAudit {
    engine: Arc<EngineAudit>,
    execution_id: ExecutionId,
    source_hash: [u8; 32],
    timestamp: HostTimestamp,
    journal: AuditJournal,
    /// append 済みで、まだ submit していない Started（最初の `poll` か drop で submit する）。
    started: Option<AuditEnvelope>,
    /// 評価器から移した、まだ append していない event。
    queue: VecDeque<AuditEvent>,
    waiting: Option<Waiting>,
    held: Option<Held>,
    /// この区切りで backpressure の組をまだ積めるか（1 回の区切りにつき高々 1 組）。
    pair_available: bool,
    /// submit した batch がすべて ack 済み（待ちの 1 件を除く）か。偽なら以後 submit しない。
    can_submit: bool,
    /// ack を待たない配送（drop と監査の失敗の後）。`Ack` 以外が返ったら submit だけを止める。
    detached: bool,
    /// journal に `HostCallStarted` があり `HostCallFinished` がまだの call の operation ID（開いた順）。
    /// 高々 2 つ: `Pending` を待つ外側の call と、再開で文を評価し直す間に 3 event を続けて積む内側の
    /// call（audit-handle-close-reserve Q2=A）。
    open_calls: Vec<u64>,
    /// graph の hash。link が成功した execution だけ `Some`（`ExecutionOutcome` へ写す前の段で決める）。
    import_graph_hash: Option<[u8; 32]>,
    /// この `poll` で slice を進めたか。
    pub(super) slice_ran: bool,
    /// language-state を実際に commit したか。
    committed: bool,
    /// `poll` の途中か（unwind で抜けると真のまま残る）。
    in_poll: bool,
    waker: Arc<WakerCell>,
    /// `Yielded` を積んで、まだ `Resumed` を積んでいない scheduler の待ち。
    open_wait: Option<SchedulerWait>,
    /// `pause`・`resume` の中で記録に失敗し、`held` を `Terminal(AuditFailure)` の印にしたか
    /// （Q3=A、issue #844 の Q1=A）。印は次の `poll`・drop のいつもの配送の順で閉じる。
    marked: bool,
    /// 印を立てる前に cancel で結果が決まっていたか（PR #845 の Q3=A）。`cancel_decided` が読む。
    cancel_decided_before_mark: bool,
}

impl HandleAudit {
    /// Started を journal に append し、評価器の監査の状態を execution の開始の値へ戻す。
    pub(super) fn start(
        engine: Arc<EngineAudit>,
        handle: &mut ExecutionHandle<'_, '_, '_>,
    ) -> Result<Self, StartError> {
        let evaluator = &mut handle.context.evaluator;
        let execution_id = handle.request.execution_id;
        let mut audit = Self {
            execution_id: execution_id.ok_or_else(internal_start_error)?,
            source_hash: embedding::hash::sha256(handle.script.source.as_bytes()),
            timestamp: HostTimestamp {
                unix_nanoseconds: i128::from(evaluator.deadline_clock_nanos().unwrap_or(0)),
            },
            journal: AuditJournal::open(engine.budget),
            started: None,
            queue: VecDeque::new(),
            waiting: None,
            held: Some(Held::Start(handle.state.clone())),
            pair_available: true,
            can_submit: true,
            detached: false,
            open_calls: Vec::new(),
            import_graph_hash: None,
            slice_ran: false,
            committed: false,
            in_poll: false,
            waker: Arc::default(),
            open_wait: None,
            marked: false,
            cancel_decided_before_mark: false,
            engine,
        };
        let started = audit.envelope(AuditEvent::ExecutionStarted {
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            backend: embedding::Backend::TreeWalk,
            rules_revision: embedding::DETERMINISM_RULES_REVISION,
            heap_accounting_revision: crate::budget::HEAP_ACCOUNTING_REVISION,
            fuel_accounting_revision: crate::budget::FUEL_ACCOUNTING_REVISION,
            budget: evaluator.budget_config(),
            capability_policy_hash: *evaluator.capabilities().id().as_bytes(),
            redaction_policy_id: audit.engine.redaction_policy.policy_id.clone(),
            mode: crate::audit::ExecutionMode::Live,
        });
        // 既定の監査の予算では失敗しない。失敗したら handle を作らない（slot は呼び出し側が戻す）。
        audit
            .journal
            .append_normal(&started)
            .map_err(|_| internal_start_error())?;
        audit.log(&started);
        audit.started = Some(started);
        evaluator.begin_handle_audit(
            audit.engine.budget.max_pending_bytes,
            crate::audit::queue_envelope_overhead_bytes(
                embedding::LanguageRevision::CURRENT.as_str(),
            ),
            audit.engine.redaction_policy.clone(),
        );
        Ok(audit)
    }

    /// journal が次に払い出す sequence の envelope を組む。
    fn envelope(&self, event: AuditEvent) -> AuditEnvelope {
        AuditEnvelope {
            schema_version: 2,
            execution_id: self.execution_id,
            source_hash: self.source_hash,
            language_revision: embedding::LanguageRevision::CURRENT.as_str().to_string(),
            sequence: self.journal.next_sequence(),
            timestamp: self.timestamp,
            event,
        }
    }

    fn log(&self, _envelope: &AuditEnvelope) {
        #[cfg(test)]
        self.engine
            .journal_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(_envelope.clone());
    }

    pub(super) fn rejects_reentry(&self) -> bool {
        self.engine.rejects_reentry()
    }

    /// handle の waker を差し替え、ack 待ちの ticket へ登録し直す（ack 済みならすぐに鳴る）。
    pub(super) fn set_waker(&self, waker: Option<ExecutionWaker>) {
        *self.waker.0.lock().unwrap_or_else(|e| e.into_inner()) = waker;
        if let Some(waiting) = &self.waiting {
            waiting.ticket.register_waker(self.audit_waker());
        }
    }

    fn audit_waker(&self) -> AuditWaker {
        AuditWaker::new(Arc::clone(&self.waker) as Arc<dyn Wake>)
    }

    /// Link フェーズの結果を控える。import の無い script（`hash` が `None`）は空の graph の hash を使う。
    pub(super) fn note_link(&mut self, linked: bool, hash: Option<[u8; 32]>) {
        let root = embedding::SourceHash::from_bytes(self.source_hash);
        let revision = embedding::LanguageRevision::CURRENT;
        self.import_graph_hash = linked.then(|| {
            hash.unwrap_or_else(|| embedding::hash::import_graph_hash(revision, root, &[], &[]))
        });
    }

    /// slice の yield を保留して、その区切りの配送を始める。
    fn hold_yield(&mut self, reason: YieldReason) {
        // queue 上限の yield の区切りでは、評価器が積んだ組をその 1 組として扱う。
        self.pair_available = reason != YieldReason::AuditBackpressure;
        self.held = Some(Held::Yield(reason));
    }

    /// 決まった結果を保留して、その区切りの配送を始める。
    fn hold_terminal(&mut self, evaluator: &Evaluator, outcome: &ExecutionOutcome) {
        let (audit, error) = match outcome {
            ExecutionOutcome::Completed => (TerminalOutcome::Completed, None),
            ExecutionOutcome::Cancelled => (TerminalOutcome::Cancelled, None),
            ExecutionOutcome::DeadlineExceeded => (TerminalOutcome::DeadlineExceeded, None),
            ExecutionOutcome::AuditFailure { .. } => (TerminalOutcome::AuditFailure, None),
            ExecutionOutcome::RuntimeError { error } | ExecutionOutcome::LinkError { error } => {
                // exit の code は host が `take_pending_exit` で読むので消費しない。
                let mapped = embedding::terminal_outcome(
                    error.clone(),
                    evaluator.budget_usage(),
                    evaluator.pending_exit(),
                    // scheduler の handle は置き換え済みの error を載せる（`finish_terminal`）。
                    false,
                );
                let resource = evaluator.take_pending_budget_resource();
                let audit = match crate::audit::terminal_outcome_from(&mapped, resource) {
                    TerminalOutcome::RuntimeError if self.import_graph_hash.is_none() => {
                        if error.kind() == Some(ErrorKind::Capability) {
                            TerminalOutcome::Denied
                        } else {
                            TerminalOutcome::LinkError
                        }
                    }
                    other => other,
                };
                (audit, embedding::audit_error_payload_from(&mapped))
            }
        };
        self.committed = matches!(
            audit,
            TerminalOutcome::Completed | TerminalOutcome::Exited(_)
        );
        self.pair_available = true;
        self.held = Some(Held::Terminal {
            outcome: outcome.clone(),
            audit,
            error,
        });
    }

    fn cancel_decided(&self) -> bool {
        self.cancel_decided_before_mark
            || matches!(
                self.held,
                Some(Held::Terminal {
                    outcome: ExecutionOutcome::Cancelled,
                    ..
                })
            )
    }

    /// `pause`・`resume` の中の記録の失敗の印を立てる（Q3=A、issue #844 の Q1=A）。`held` を
    /// `Terminal(AuditFailure)` に置き換えるだけで、sink・ticket・journal・session・run-turn には
    /// 触れない。それまでに cancel で結果が決まっていたことは保つ（PR #845 の Q3=A）。`committed` は
    /// 変えない。
    fn mark_failed(&mut self) {
        self.cancel_decided_before_mark = self.cancel_decided();
        self.marked = true;
        self.held = Some(Held::Terminal {
            outcome: ExecutionOutcome::AuditFailure {
                error: AuditFailure::InvariantViolation,
            },
            audit: TerminalOutcome::AuditFailure,
            error: None,
        });
    }

    /// 印が立っているか（テスト用）。
    #[cfg(test)]
    pub(super) fn is_marked(&self) -> bool {
        self.marked
    }

    /// cancel で決まった Terminal が、Terminal でない event の ack を待っているか（テスト用）。
    #[cfg(test)]
    pub(super) fn waits_with_cancel_decided(&self) -> bool {
        self.waiting.is_some() && self.cancel_decided() && !self.journal.is_terminated()
    }

    /// 次に append する event。列が空なら評価器の buffer と accumulator を facade の
    /// `AuditDelivery::flush_events` と同じ順で移す。
    fn next_event(&mut self, evaluator: &mut Evaluator) -> Option<AuditEvent> {
        if self.queue.is_empty() {
            self.queue.extend(evaluator.drain_audit_events());
            let charges = evaluator.drain_budget_charges();
            for charge in &charges {
                evaluator.audit_queue_admit(charge);
            }
            self.queue.extend(charges);
        }
        self.queue.pop_front()
    }

    /// 区切りの event（Terminal を含む）を、尽きるか、sink が `Pending` を返して `waiting` が埋まるまで
    /// 1 件ずつ配送する。
    fn pump(&mut self, evaluator: &mut Evaluator) -> Result<(), AuditFailure> {
        while self.waiting.is_none() {
            if let Some(started) = self.started.take() {
                self.submit(evaluator, started)?;
                continue;
            }
            if self.journal.is_terminated() {
                break;
            }
            if let Some(event) = self.next_event(evaluator) {
                self.append(evaluator, event)?;
                continue;
            }
            let Some(Held::Terminal { audit, error, .. }) = &self.held else {
                break;
            };
            let event = self.terminal_event(evaluator, audit.clone(), error.clone());
            let mut envelope = self.envelope(event);
            crate::audit::fit_terminal_envelope(&mut envelope)
                .map_err(|_| AuditFailure::InvariantViolation)?;
            self.append_terminal(evaluator, envelope)?;
        }
        Ok(())
    }

    /// 通常 event 1 件を journal に append して submit する。
    fn append(&mut self, evaluator: &mut Evaluator, event: AuditEvent) -> Result<(), AuditFailure> {
        // host-call triple 単位で §11 の容量 reserve を確認する（§8 規則3）。
        if matches!(event, AuditEvent::HostCallStarted { .. })
            && !self.journal.can_reserve_host_call()
        {
            return Err(AuditFailure::BudgetExceeded);
        }
        let envelope = self.envelope(event);
        if let Err(failure) = self.journal.append_normal(&envelope) {
            // 開いた host call を閉じる event かもしれないので、列へ戻す（`close_failed` が選ぶ）。
            self.queue.push_front(envelope.event);
            return Err(failure);
        }
        self.log(&envelope);
        match &envelope.event {
            AuditEvent::HostCallStarted { operation_id, .. } => {
                self.open_calls.push(*operation_id);
            }
            AuditEvent::HostCallFinished { operation_id, .. } => {
                self.open_calls.retain(|open| open != operation_id);
            }
            _ => {}
        }
        self.submit(evaluator, envelope)
    }

    fn append_terminal(
        &mut self,
        evaluator: &mut Evaluator,
        envelope: AuditEnvelope,
    ) -> Result<(), AuditFailure> {
        self.journal.append_terminal(&envelope)?;
        self.log(&envelope);
        self.submit(evaluator, envelope)
    }

    fn terminal_event(
        &self,
        evaluator: &Evaluator,
        outcome: TerminalOutcome,
        error: Option<AuditErrorPayload>,
    ) -> AuditEvent {
        AuditEvent::Terminal {
            outcome,
            error,
            usage: evaluator.budget_usage(),
            import_graph_hash: self.import_graph_hash,
            context_committed: self.committed,
            host_effects_may_remain: evaluator.host_effects_may_remain(),
        }
    }

    /// append 済みの envelope 1 件を submit する。scheduler の lock は持たない。
    fn submit(
        &mut self,
        evaluator: &mut Evaluator,
        envelope: AuditEnvelope,
    ) -> Result<(), AuditFailure> {
        if !self.can_submit {
            return Ok(());
        }
        let batch: Arc<[AuditEnvelope]> = Arc::from(vec![envelope]);
        let submitted = embedding::catch_host_unwind(AssertUnwindSafe(|| {
            crate::audit::submit_guarded(
                self.engine.id,
                &**self.engine.sink,
                Arc::clone(&batch),
                self.audit_waker(),
            )
        }));
        match submitted {
            Ok(AuditSubmit::Ack(ack)) if self.ack_ok(&ack, &batch) => {
                Self::release(evaluator, &batch);
                Ok(())
            }
            Ok(AuditSubmit::Pending(ticket)) if !self.detached => {
                let is_terminal = matches!(batch[0].event, AuditEvent::Terminal { .. });
                let paired = self.pair_available && !is_terminal;
                if paired {
                    self.pair_available = false;
                    if evaluator.record_backpressure_yield().is_err() {
                        // poll_index の枯渇（通常到達不能）。
                        ticket.cancel();
                        self.can_submit = false;
                        return Err(AuditFailure::Sink);
                    }
                }
                self.waiting = Some(Waiting {
                    ticket: ticket.clone(),
                    batch,
                    paired,
                });
                ticket.register_waker(self.audit_waker());
                Ok(())
            }
            // `Failed`・不正な ack・callback の panic と、待たない配送での `Pending`。
            other => {
                if let Ok(AuditSubmit::Pending(ticket)) = other {
                    ticket.cancel();
                }
                self.can_submit = false;
                if self.detached {
                    Ok(())
                } else {
                    Err(AuditFailure::Sink)
                }
            }
        }
    }

    fn ack_ok(&self, ack: &crate::audit::AuditAck, batch: &[AuditEnvelope]) -> bool {
        ack.execution_id == self.execution_id && ack.through_sequence == batch[0].sequence
    }

    /// ack 済みの通常 event を audit drain queue から外す（Started・Terminal は計上していない）。
    fn release(evaluator: &mut Evaluator, batch: &[AuditEnvelope]) {
        if !matches!(
            batch[0].event,
            AuditEvent::ExecutionStarted { .. } | AuditEvent::Terminal { .. }
        ) {
            evaluator.audit_queue_release(&batch[0].event);
        }
    }

    /// 待っている ticket の結果を取り出す。まだ無ければ `None`。
    fn take_ack(&mut self, evaluator: &mut Evaluator) -> Option<Result<(), AuditFailure>> {
        let result = self.waiting.as_ref()?.ticket.try_take()?;
        let waiting = self.waiting.take()?;
        Some(match result {
            Ok(ack) if self.ack_ok(&ack, &waiting.batch) => {
                Self::release(evaluator, &waiting.batch);
                if waiting.paired {
                    evaluator.record_backpressure_resume();
                }
                Ok(())
            }
            _ => {
                self.can_submit = false;
                Err(AuditFailure::Sink)
            }
        })
    }

    /// 監査の失敗の後始末（§10.1。session の rollback は呼び出し側が済ませる）。
    ///
    /// append 済みの `HostCallStarted` を持つ call だけを残りの event で（積まれた順に）閉じ、予約 slot に
    /// `Terminal(AuditFailure)` を置く。sink へは、submit した batch がすべて ack 済みのときだけ
    /// 1 回ずつ submit する。
    fn close_failed(&mut self, evaluator: &mut Evaluator) {
        self.detached = true;
        if let Some(waiting) = self.waiting.take() {
            waiting.ticket.cancel();
            self.can_submit = false;
        }
        if self.journal.is_terminated() {
            return;
        }
        if !self.open_calls.is_empty() {
            let mut rest = std::mem::take(&mut self.queue);
            rest.extend(evaluator.drain_audit_events());
            for event in rest {
                let closes = matches!(&event,
                    AuditEvent::CapabilityDecision { operation_id, .. }
                    | AuditEvent::HostCallFinished { operation_id, .. }
                        if self.open_calls.contains(operation_id));
                if !closes {
                    continue;
                }
                // 閉じる event の分は journal が予約しているので、監査の予算では失敗しない（§11）。
                // 失敗するのは sequence の枯渇（通常到達不能）だけである。
                if self.append(evaluator, event).is_err() {
                    break;
                }
            }
        }
        let event = self.terminal_event(evaluator, TerminalOutcome::AuditFailure, None);
        let envelope = self.envelope(event);
        // sequence の枯渇（通常到達不能）だけが失敗する。結果は変わらず `AuditFailure` である。
        let _ = self.append_terminal(evaluator, envelope);
    }

    /// 非 terminal の handle の drop（session の rollback の後）。残りの event と Terminal を待たずに
    /// 配送し、し切れなければ Engine を監査できない状態にする。
    pub(super) fn finish_dropped(&mut self, evaluator: &mut Evaluator) {
        self.detached = true;
        if crate::audit::in_sink_callback(self.engine.id) {
            self.can_submit = false;
        }
        if self.waiting.is_some() && !matches!(self.take_ack(evaluator), Some(Ok(()))) {
            if let Some(waiting) = self.waiting.take() {
                waiting.ticket.cancel();
            }
            self.can_submit = false;
        }
        let unwound = self.in_poll;
        if unwound || !matches!(self.held, Some(Held::Terminal { .. })) {
            self.held = Some(Held::Terminal {
                outcome: ExecutionOutcome::Cancelled,
                audit: if unwound {
                    TerminalOutcome::InternalFailure
                } else {
                    TerminalOutcome::Cancelled
                },
                error: None,
            });
        }
        if self.pump(evaluator).is_err() {
            self.close_failed(evaluator);
        }
        if !self.can_submit {
            self.engine.unavailable.store(true, Ordering::Release);
        }
    }
}

impl Engine {
    /// admission より前の確認。拒否したら slot も context も変えない。
    pub(super) fn check_audit_start(&self, request: &ExecutionRequest) -> Result<(), StartError> {
        let Some(audit) = &self.audit else {
            return Ok(());
        };
        if audit.rejects_reentry() {
            return Err(internal_start_error());
        }
        if request.execution_id.is_none() {
            return Err(StartError::InvalidRequest {
                field: "execution_id",
                code: "required",
            });
        }
        if audit.unavailable.load(Ordering::Acquire) {
            return Err(StartError::AuditUnavailable);
        }
        Ok(())
    }

    /// 作ったばかりの handle に監査の状態を付け、Started を journal に置く。
    pub(super) fn attach_audit<'e, 's, 'c>(
        &self,
        mut handle: ExecutionHandle<'e, 's, 'c>,
    ) -> Result<ExecutionHandle<'e, 's, 'c>, StartError> {
        if let Some(audit) = &self.audit {
            handle.audit = Some(Box::new(HandleAudit::start(
                Arc::clone(audit),
                &mut handle,
            )?));
        }
        Ok(handle)
    }
}

impl ExecutionHandle<'_, '_, '_> {
    /// sink を持つ Engine の handle の `poll`。
    pub(super) fn poll_audited(&mut self, slice: PollSlice) -> Result<PollResult, HandleError> {
        if let Some(audit) = self.audit.as_mut() {
            // 前の `poll` が unwind で抜けた handle は続けられない。drop で閉じる。
            if audit.in_poll {
                return Err(HandleError::InvalidState {
                    operation: "poll",
                    state: self.state.clone(),
                });
            }
            audit.in_poll = true;
        }
        let result = self.poll_and_deliver(slice);
        if let Some(audit) = self.audit.as_mut() {
            audit.in_poll = false;
        }
        result
    }

    fn poll_and_deliver(&mut self, slice: PollSlice) -> Result<PollResult, HandleError> {
        if let Some(result) = self.resume_delivery() {
            return Ok(result);
        }
        let result = self.poll_step(slice)?;
        let Some(audit) = self.audit.as_mut() else {
            return Ok(result);
        };
        let slice_ran = std::mem::take(&mut audit.slice_ran);
        match &result {
            PollResult::Terminal { outcome, .. } => {
                audit.hold_terminal(&self.context.evaluator, outcome);
            }
            PollResult::Yielded { reason, .. } if slice_ran => audit.hold_yield(reason.clone()),
            // semantic work をしていない（admission 待ち・非 head・host call 待ち）。待ちの最初の
            // `poll` だけ `Yielded` を buffer へ積み、sink は呼ばない（Q1=A・Q4=A）。
            PollResult::Yielded { reason, .. } => {
                let (wait, audit_reason) = match reason {
                    YieldReason::AdmissionQueued { resume_to } => (
                        SchedulerWait::Admission,
                        crate::audit::AuditYieldReason::AdmissionQueued {
                            resume_to: *resume_to,
                        },
                    ),
                    YieldReason::SchedulerPreempted => (
                        SchedulerWait::Preempted,
                        crate::audit::AuditYieldReason::SchedulerPreempted,
                    ),
                    _ => return Ok(result),
                };
                if audit.open_wait == Some(wait) {
                    return Ok(result);
                }
                if self
                    .context
                    .evaluator
                    .record_wait_yield(audit_reason)
                    .is_err()
                {
                    // 深さの上限・poll_index の枯渇（通常到達不能）。待つ ticket は無い
                    // （`resume_delivery` の後）。
                    return Ok(self.fail_audit(AuditFailure::InvariantViolation));
                }
                audit.open_wait = Some(wait);
                return Ok(result);
            }
            _ => return Ok(result),
        }
        Ok(self.deliver().unwrap_or(result))
    }

    /// 前の `poll` から残る配送を進める。`None` なら同じ `poll` で通常の段へ入る。
    fn resume_delivery(&mut self) -> Option<PollResult> {
        let audit = self.audit.as_ref()?;
        audit.held.as_ref()?;
        if audit.marked {
            // 印を見た `poll`: 配送の前に実行を止める（PR #845 の Q1=A。冪等）。script は進めない。
            self.stop_execution();
        }
        let audit = self.audit.as_mut()?;
        let evaluator = &mut self.context.evaluator;
        if audit.waiting.is_some() {
            // ack を先に見る。ack が無いときだけ deadline と cancel を見る（§10）。
            match audit.take_ack(evaluator) {
                Some(Ok(())) => {}
                Some(Err(failure)) => return Some(self.fail_audit(failure)),
                None => {
                    let stop = evaluator.checkpoint_deadline().is_err()
                        || (evaluator.checkpoint_cancel().is_err() && !audit.cancel_decided());
                    return Some(if stop {
                        self.fail_audit(AuditFailure::BackpressureDeadline)
                    } else {
                        self.yielded(YieldReason::AuditBackpressure)
                    });
                }
            }
        }
        self.deliver()
    }

    /// 保留した結果の区切りの event を配送する。`None` は、保留の結果を返す代わりに通常の段
    /// （開始の後の段、または host call の step 4）へ進めることを表す。
    fn deliver(&mut self) -> Option<PollResult> {
        let audit = self.audit.as_mut()?;
        match audit.pump(&mut self.context.evaluator) {
            Err(failure) => Some(self.fail_audit(failure)),
            Ok(()) if audit.waiting.is_some() => {
                self.shared.run_turn_remove(self.slot_id);
                self.run_turn_registered = false;
                self.state = ExecutionState::Yielded(YieldReason::AuditBackpressure);
                // cancel の wake は 1 回だけで、この `poll` が配送に使ったかもしれない（Q18）。
                if self.context.evaluator.checkpoint_cancel().is_err() && !audit.cancel_decided() {
                    audit.waker.wake();
                }
                Some(self.yielded(YieldReason::AuditBackpressure))
            }
            Ok(()) => match audit.held.take()? {
                Held::Start(state) => {
                    self.state = state;
                    None
                }
                Held::Yield(reason) => {
                    self.state = ExecutionState::Yielded(reason.clone());
                    match reason {
                        YieldReason::HostCallPending { .. } => None,
                        // 待つ ack が無いので、waker だけで動く host を自分で起こす（Q17）。
                        YieldReason::AuditBackpressure => {
                            audit.waker.wake();
                            Some(self.yielded(reason))
                        }
                        _ => Some(self.yielded(reason)),
                    }
                }
                Held::Terminal { outcome, .. } => Some(self.settle_audited(outcome)),
            },
        }
    }

    fn yielded(&self, reason: YieldReason) -> PollResult {
        PollResult::Yielded {
            reason,
            usage: self.context.budget_usage(),
        }
    }

    /// 監査の失敗で execution を終える（fail-closed、§10.1）。
    fn fail_audit(&mut self, error: AuditFailure) -> PollResult {
        self.stop_execution();
        if let Some(audit) = self.audit.as_mut() {
            audit.close_failed(&mut self.context.evaluator);
        }
        self.settle_audited(ExecutionOutcome::AuditFailure { error })
    }

    /// 監査の失敗で実行を止める（§10.1 の「新しい script work を停止 → pending host call を閉じる →
    /// rollback」）。`fail_audit` と、印を見た `poll` が共有する（PR #845 の Q1=A）。sink・ticket の
    /// ack・journal には触れない。どれも冪等で、2 回目以降は何も変えない。
    fn stop_execution(&mut self) {
        if let Some(ticket) = self.pending_ticket.take() {
            ticket.cancel();
        }
        self.context.evaluator.abort_session();
        self.shared.run_turn_remove(self.slot_id);
        self.run_turn_registered = false;
    }

    /// scheduler の待ちが終わったとき、開いていれば対の `Resumed` を次の仕事より前に積む（Q1=A）。
    pub(super) fn close_scheduler_wait(&mut self, wait: SchedulerWait) {
        let Some(audit) = self.audit.as_mut() else {
            return;
        };
        if audit.open_wait != Some(wait) {
            return;
        }
        audit.open_wait = None;
        self.context
            .evaluator
            .record_wait_resume(|reason| match wait {
                SchedulerWait::Admission => {
                    matches!(
                        reason,
                        crate::audit::AuditYieldReason::AdmissionQueued { .. }
                    )
                }
                SchedulerWait::Preempted => {
                    matches!(reason, crate::audit::AuditYieldReason::SchedulerPreempted)
                }
            });
    }

    /// 成功した `pause` の `Yielded(HostPaused)` を積む（Q3=A・Q5=A）。sink を呼ばない。記録の失敗は
    /// 印にする。印または Terminal の後は何も積まない（実装範囲 3 の (iv)）。
    pub(super) fn record_audited_pause(&mut self) {
        let Some(audit) = self.audit.as_mut() else {
            return;
        };
        if audit.marked || audit.journal.is_terminated() {
            return;
        }
        if self.context.evaluator.record_host_pause().is_err() {
            audit.mark_failed();
        }
    }

    /// 成功した `resume` の `Resumed(HostPaused)` を積む（Q3=A）。sink を呼ばない。印または Terminal の後は積まない。
    pub(super) fn record_audited_resume(&mut self) {
        if self
            .audit
            .as_ref()
            .is_some_and(|audit| !audit.marked && !audit.journal.is_terminated())
        {
            self.context.evaluator.record_host_resume();
        }
    }

    /// Terminal の配送の後（または監査の失敗の後）に結果を確定する。
    fn settle_audited(&mut self, outcome: ExecutionOutcome) -> PollResult {
        self.settle_terminal(&outcome);
        self.context.evaluator.end_handle_audit();
        self.finish_terminal(outcome)
    }
}
