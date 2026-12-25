macro_rules! may_replay_exact_close {
    ($same_decision:expr, $archive_bound:expr, $receipt:expr => $expected_work_item:expr,
     $closed_state:expr, $timestamp_valid:expr) => {{
        let receipt = $receipt;
        let valid_receipt = receipt.work_item_id == $expected_work_item
            && receipt.state == $closed_state
            && $timestamp_valid
            && receipt.start_advisory.is_none()
            && receipt.cleanup_discovery.is_none();
        may_replay_exact_close!($same_decision, $archive_bound, valid_receipt)
    }};
    ($same_decision:expr, $archive_bound:expr, $valid_receipt:expr) => {
        $same_decision && $archive_bound && $valid_receipt
    };
}

pub(super) use may_replay_exact_close;

#[cfg(test)]
mod tests {
    use crate::{ArchiveCleanupDiscovery, LifecycleReceipt, WorkItemStartAdvisory};
    use chrono::DateTime;

    #[test]
    fn close_replay_requires_exact_receipt_and_original_archive_binding() {
        let receipt = LifecycleReceipt {
            work_item_id: "WI-A".into(),
            state: "closed".into(),
            timestamp: "2020-01-01T00:00:00Z".into(),
            start_advisory: None,
            cleanup_discovery: None,
        };
        let allowed = |decision: bool, archive: bool, receipt: &LifecycleReceipt| {
            super::may_replay_exact_close!(
                decision, archive, receipt => "WI-A", "closed",
                DateTime::parse_from_rfc3339(&receipt.timestamp).is_ok()
            )
        };
        assert!(allowed(true, true, &receipt));
        assert!(!allowed(false, true, &receipt));
        assert!(!allowed(true, false, &receipt));
        let changes: [fn(&mut LifecycleReceipt); 5] = [
            |value| value.work_item_id = "WI-B".into(),
            |value| value.state = "archived".into(),
            |value| value.timestamp = "invalid timestamp".into(),
            |value| {
                value.cleanup_discovery =
                    Some(ArchiveCleanupDiscovery::PendingReindexAfterPrimaryCommit)
            },
            |value| {
                value.start_advisory = Some(WorkItemStartAdvisory {
                    continuation: None,
                    schema_version: 1,
                    repository_id: "repository".into(),
                    work_item_id: "WI-A".into(),
                    current_work_item_state: "active".into(),
                    execution_checklist: None,
                    classification: "fixture".into(),
                    current_worktree: None,
                    worktrees: Vec::new(),
                    remote_branches: Vec::new(),
                    active_work_items: Vec::new(),
                    pending_cleanup: Vec::new(),
                    warnings: Vec::new(),
                    conflicts: Vec::new(),
                    unknowns: Vec::new(),
                    next_actions: Vec::new(),
                })
            },
        ];
        for change in changes {
            let mut changed = receipt.clone();
            change(&mut changed);
            assert!(!allowed(true, true, &changed));
        }
    }
}
