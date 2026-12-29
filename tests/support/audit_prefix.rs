//! audit-handle-close-reserve（HCR-AT-04）: 監査の予算（`max_events`）で切れた stream が、既定の予算の
//! stream のどこで切れるはずかを求める補助。`tests/vm_parity.rs`・`tests/audit_hostcall.rs`・
//! `tests/audit_link_resolver.rs` が共有する。

use tsumugi::{AuditEnvelope, AuditEvent};

/// event の種類の列。
pub fn kinds(envelopes: &[AuditEnvelope]) -> Vec<&'static str> {
    envelopes
        .iter()
        .map(|envelope| match &envelope.event {
            AuditEvent::ExecutionStarted { .. } => "Started",
            AuditEvent::HostCallStarted { .. } => "HostCallStarted",
            AuditEvent::CapabilityDecision { .. } => "CapabilityDecision",
            AuditEvent::HostCallFinished { .. } => "HostCallFinished",
            AuditEvent::BudgetCharged { .. } => "BudgetCharged",
            AuditEvent::Yielded { .. } => "Yielded",
            AuditEvent::Resumed { .. } => "Resumed",
            AuditEvent::Terminal { .. } => "Terminal",
        })
        .collect()
}

/// 開いた call が無いまま 3 event を続けて積む stream `full`（既定の予算。最後は Terminal）を
/// `max_events` で流したときに残る通常 event の列。`None` は最後まで入る（切れない）こと。
///
/// 切れる位置は、Terminal の予約を除いた `max_events - 1` 件か、3 件とも収まらない triple の前である。
pub fn cut_prefix(full: &[&'static str], max_events: u64) -> Option<Vec<&'static str>> {
    let limit = usize::try_from(max_events - 1).expect("小さい値");
    let normal = &full[..full.len() - 1];
    let cut = (0..normal.len()).find(|&index| {
        let needed = if normal[index] == "HostCallStarted" {
            3
        } else {
            1
        };
        // triple の残りの 2 件は Started の判定で確かめ済み。
        index + needed > limit
    })?;
    Some(normal[..cut].to_vec())
}

/// `HostCallStarted` の直後に必ず Decision・Finished が続く。
pub fn assert_triples_contiguous(kinds: &[&'static str]) {
    for (index, kind) in kinds.iter().enumerate() {
        if *kind == "HostCallStarted" {
            assert_eq!(
                kinds.get(index + 1..index + 3),
                Some(&["CapabilityDecision", "HostCallFinished"][..]),
                "{kinds:?}"
            );
        }
    }
}
