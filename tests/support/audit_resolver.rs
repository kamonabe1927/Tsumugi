//! link の監査 stream のテスト（audit-import-resolver-scope、AIR-AT-01〜04）が共有する in-memory resolver と sink。
//!
//! `sources` のキーは正規化済みの specifier（`import "a.tsg"` なら `@default/a.tsg`）。specifier ごとに
//! 失敗の仕方を選べる。

#![allow(dead_code)]

use std::collections::HashMap;
use std::num::{NonZeroU128, NonZeroUsize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tsumugi::{
    AdapterError, AuditAck, AuditEnvelope, AuditSink, AuditSinkError, AuditSubmit, AuditTicket,
    AuditWaker, CapabilityCallContext, CapabilitySet, DataClassification, ModuleChunk, ModuleId,
    ModuleResolver, ModuleSource, ResolveRequest, ResolvedModule,
};

/// 1 つの specifier の挙動。
#[derive(Clone)]
pub enum Behavior {
    /// source を返す。
    Ok(Vec<u8>),
    /// `resolve` が host error を返す。
    ResolveHostError,
    /// `resolve` の中で token を cancel し、source を返す（最初の chunk を読む前に cancel される）。
    CancelInResolve(tsumugi::budget::CancellationToken, Vec<u8>),
    /// `read_chunk` が deadline 超過を返す。
    DeadlineInRead,
    /// `read_chunk` の中で panic する。
    PanicInRead,
    /// `resolve` の中で panic する（payload に目印の文字列を載せる。LPT-AT-04）。
    PanicInResolve,
    /// 1 つ目の chunk を返した後の 2 回目の `read_chunk` で panic する（LPT-AT-01 の (c)）。
    PanicAfterFirstChunk(Vec<u8>),
}

struct Source {
    behavior: Behavior,
    offset: usize,
}

impl ModuleSource for Source {
    fn read_chunk(
        &mut self,
        _context: &mut CapabilityCallContext<'_>,
        max_bytes: NonZeroUsize,
    ) -> Result<ModuleChunk, AdapterError> {
        let bytes = match &self.behavior {
            Behavior::Ok(bytes) | Behavior::CancelInResolve(_, bytes) => bytes,
            Behavior::PanicAfterFirstChunk(bytes) => {
                assert!(
                    self.offset == 0,
                    "injected second read_chunk panic (test only)"
                );
                bytes
            }
            Behavior::DeadlineInRead => {
                let now = tsumugi::FakeClock::new();
                let instant = tsumugi::MonotonicClock::now(&now);
                return Err(AdapterError::Control(
                    tsumugi::budget::ControlStop::DeadlineExceeded {
                        deadline: instant,
                        observed: instant,
                    },
                ));
            }
            Behavior::PanicInRead => panic!("injected module source panic (test only)"),
            Behavior::ResolveHostError | Behavior::PanicInResolve => {
                unreachable!("resolve で失敗する")
            }
        };
        if self.offset >= bytes.len() {
            return Ok(ModuleChunk::Eof);
        }
        let end = (self.offset + max_bytes.get()).min(bytes.len());
        let chunk = bytes[self.offset..end].to_vec();
        self.offset = end;
        Ok(ModuleChunk::Bytes(chunk))
    }
}

pub struct ScriptResolver {
    behaviors: HashMap<String, Behavior>,
    calls: Arc<AtomicUsize>,
    /// `Some` のとき、ここに無い mount は `knows_mount` が偽を返す。
    known_mounts: Option<Vec<String>>,
}

impl ScriptResolver {
    pub fn new(behaviors: Vec<(&str, Behavior)>) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                behaviors: behaviors
                    .into_iter()
                    .map(|(id, behavior)| (id.to_string(), behavior))
                    .collect(),
                calls: Arc::clone(&calls),
                known_mounts: None,
            },
            calls,
        )
    }

    pub fn from_sources(sources: &[(&str, &str)]) -> (Self, Arc<AtomicUsize>) {
        Self::new(
            sources
                .iter()
                .map(|(id, body)| (*id, Behavior::Ok(body.as_bytes().to_vec())))
                .collect(),
        )
    }

    pub fn with_known_mounts(mut self, mounts: &[&str]) -> Self {
        self.known_mounts = Some(mounts.iter().map(|m| m.to_string()).collect());
        self
    }

    pub fn capabilities(self) -> CapabilitySet {
        CapabilitySet::builder()
            .module_resolver(Arc::new(self))
            .expect("module_resolver の grant")
            .build()
    }
}

impl ModuleResolver for ScriptResolver {
    fn policy_id(&self) -> NonZeroU128 {
        NonZeroU128::new(98).expect("非ゼロ")
    }

    fn knows_mount(&self, mount: &str) -> bool {
        self.known_mounts
            .as_ref()
            .is_none_or(|mounts| mounts.iter().any(|m| m == mount))
    }

    fn resolve(
        &self,
        _context: &mut CapabilityCallContext<'_>,
        request: ResolveRequest<'_>,
    ) -> Result<ResolvedModule, AdapterError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let id = ModuleId::new(request.specifier)
            .map_err(|e| AdapterError::Host(format!("bad id: {e:?}")))?;
        let behavior = self
            .behaviors
            .get(request.specifier)
            .cloned()
            .ok_or_else(|| AdapterError::Host("not found".to_string()))?;
        match &behavior {
            Behavior::ResolveHostError => return Err(AdapterError::Host("boom".to_string())),
            Behavior::CancelInResolve(token, _) => {
                token.cancel();
            }
            Behavior::PanicInResolve => {
                panic!("injected resolver panic SECRET-MARKER-7f3a (test only)")
            }
            _ => {}
        }
        Ok(ResolvedModule {
            id,
            source: Box::new(Source {
                behavior,
                offset: 0,
            }),
            classification: DataClassification::Public,
        })
    }
}

/// submit ごとの応答。
#[derive(Clone, Copy, Debug)]
pub enum Reply {
    Ack,
    Fail,
    Pending,
    /// この submit で panic する（lock は外してから。`Mutex` を poison しない）。
    Panic,
}

/// 応答の計画に従い、submit の回数と Ack した envelope を記録する sink（再送しても重複記録しない）。
pub struct PlanSink {
    plan: Mutex<std::collections::VecDeque<Reply>>,
    submits: AtomicUsize,
    envelopes: Mutex<Vec<AuditEnvelope>>,
}

impl PlanSink {
    pub fn new(plan: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Arc::new(Self {
            plan: Mutex::new(plan.into_iter().collect()),
            submits: AtomicUsize::new(0),
            envelopes: Mutex::new(Vec::new()),
        })
    }

    pub fn submits(&self) -> usize {
        self.submits.load(Ordering::SeqCst)
    }

    pub fn snapshot(&self) -> Vec<AuditEnvelope> {
        self.envelopes.lock().expect("sink").clone()
    }
}

impl AuditSink for PlanSink {
    fn submit(&self, batch: Arc<[AuditEnvelope]>, _waker: AuditWaker) -> AuditSubmit {
        self.submits.fetch_add(1, Ordering::SeqCst);
        let Some(last) = batch.last() else {
            return AuditSubmit::Failed(AuditSinkError::Protocol);
        };
        let reply = {
            let mut plan = self.plan.lock().expect("sink");
            plan.pop_front().unwrap_or(Reply::Ack)
        };
        match reply {
            Reply::Ack => {
                self.envelopes
                    .lock()
                    .expect("sink")
                    .extend(batch.iter().cloned());
                AuditSubmit::Ack(AuditAck {
                    execution_id: last.execution_id,
                    through_sequence: last.sequence,
                })
            }
            Reply::Fail => AuditSubmit::Failed(AuditSinkError::Permanent),
            Reply::Pending => AuditSubmit::Pending(AuditTicket::new()),
            Reply::Panic => panic!("injected audit sink panic (test only)"),
        }
    }
}
