#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryCredential {
    CurrentWorkItem,
    ReadOnlyPlan {
        cli_plan: &'static str,
        mcp_tool: &'static str,
        mcp_action: &'static str,
        result_field: &'static str,
    },
    AuthorizedStatus {
        cli_status: &'static str,
        mcp_status: &'static str,
        binding: &'static str,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryWorkflow {
    pub step: &'static str,
    pub cli_recovery: &'static str,
    pub mcp_recovery: Option<&'static str>,
    pub credential: RecoveryCredential,
    pub gate: &'static str,
    pub proof: &'static str,
    pub visible_evidence: Option<VisibleRecoveryEvidence>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisibleRecoveryEvidence {
    pub gate: &'static str,
    pub selector: &'static str,
    pub proof: &'static str,
}

impl VisibleRecoveryEvidence {
    pub fn matches<'a>(
        self,
        gate: &str,
        command: impl IntoIterator<Item = &'a str>,
        impact_inputs: impl IntoIterator<Item = &'a str>,
    ) -> bool {
        gate == self.gate
            && command
                .into_iter()
                .filter(|argument| *argument == self.selector)
                .count()
                == 1
            && impact_inputs.into_iter().any(|input| input == self.proof)
    }
}

pub const PROTECTED_ARCHIVE_SETTLEMENT: RecoveryWorkflow = RecoveryWorkflow {
    step: "apply protected archive settlement",
    cli_recovery: "work-item settle-archive --apply --settlement-binding-digest",
    mcp_recovery: Some("work_item_settle_archive action=apply"),
    credential: RecoveryCredential::ReadOnlyPlan {
        cli_plan: "work-item settle-archive",
        mcp_tool: "work_item_settle_archive",
        mcp_action: "plan",
        result_field: "settlementBindingDigest",
    },
    gate: "ci_hci_protected_archive_settlement",
    proof: "crates/cockpit-repository/tests/formal/protected_archive_settlement.rs",
    visible_evidence: Some(VisibleRecoveryEvidence {
        gate: "ci_hci_archive_native_output_paired",
        selector: "lifecycle_lock_guard::archive_transaction::tests::protected_settlement::native_protected_archive_settlement_recovers_only_from_its_visible_plan",
        proof: "crates/cockpit-repository/tests/formal/protected_archive_settlement.rs",
    }),
};

pub const RETAINED_VERIFICATION_RECORD: RecoveryWorkflow = RecoveryWorkflow {
    step: "record exact existing verification attempt",
    cli_recovery: "verify --record-existing-attempt",
    mcp_recovery: Some("verify recordExistingAttempt"),
    credential: RecoveryCredential::AuthorizedStatus {
        cli_status: "work-item status",
        mcp_status: "work_item_status",
        binding: "attemptId",
    },
    gate: "ci_hci_verification_record_recovery",
    proof: "crates/cockpit-repository/tests/formal/verification_recording_resume.rs",
    visible_evidence: Some(VisibleRecoveryEvidence {
        gate: "ci_hci_pending_verification_attempt_hint",
        selector: "native_verification_recovers_only_from_its_visible_attempt_binding",
        proof: "crates/cockpit-repository/tests/formal/verification_pending_attempt_hint.rs",
    }),
};

pub const PROCESS_CLEANUP: RecoveryWorkflow = RecoveryWorkflow {
    step: "recheck and settle this Work Item's process cleanup",
    cli_recovery: "work-item process-cleanup",
    mcp_recovery: None,
    credential: RecoveryCredential::CurrentWorkItem,
    gate: "ci_hci_work_item_process_cleanup",
    proof: "crates/cockpit-repository/tests/formal/process_cleanup_projection.rs",
    visible_evidence: None,
};

mod retained_record_rule;
