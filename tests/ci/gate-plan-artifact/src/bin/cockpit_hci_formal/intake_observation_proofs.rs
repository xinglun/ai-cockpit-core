use super::ProofRegistration;

pub(super) const VERIFICATION_RETAINED_GENERATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_retained_generation.rs",
    positive: "verification_retained_generation::policy_binding_cannot_replace_existing_subject_binding",
    negative: "verification_retained_generation::different_retention_may_restore_original_bytes",
    assertion: "assert(retained_generation_binding!(true, false))",
};

pub(super) const VERIFICATION_RETAINED_GENERATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
    "crates/cockpit-repository/src/lifecycle/verification_retained_generation_rule.rs",
    "crates/cockpit-repository/src/lifecycle/verification_retained_generation_tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation_retention_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/status_projection.rs",
];

pub(super) const STATUS_PUBLICATION_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/status_publication_observation.rs",
    positive: "status_publication_observation::status_reads_committed_and_holds_pending_without_repair",
    negative: "status_publication_observation::public_status_cannot_auto_recover",
    assertion: "assert(matches!(result, PublicationStartup::Recover))",
};

pub(super) const STATUS_PUBLICATION_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/tests/status_publication_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
];

pub(super) const HOSTED_ACTIVE_ADVISORY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/hosted_active_advisory.rs",
    positive: "hosted_active_advisory::exact_active_notice_preserves_availability_boundary",
    negative: "hosted_active_advisory::stale_selection_cannot_report_active_provider_unavailable",
    assertion: "assert(notice == Some(1u8))",
};

pub(super) const HOSTED_ACTIVE_ADVISORY_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex_rule.rs",
    "tests/ci/gate-plan-artifact/platform-verifier/src/lib.rs",
    "tests/ci/gate-plan-artifact/src/select_route.rs",
    "tests/ci/gate-plan-artifact/src/hosted_active_advisory_rule.rs",
    "tests/ci/gate-plan-artifact/Cargo.toml",
    "tests/ci/gate-plan-artifact/Cargo.lock",
    "crates/cockpit-cli/src/hosted_active_availability.rs",
    "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
    ".github/workflows/ci.yml",
];

pub(super) const VERIFICATION_RECORDING_RESUME: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_recording_resume.rs",
    positive: "verification_recording_resume::exact_pending_record_preserves_generation_until_selection",
    negative: "verification_recording_resume::another_attempt_cannot_release_the_selected_generation",
    assertion: "assert(matches!(rejected, RecordingResume::ReleaseSelected))",
};

pub(super) const VERIFICATION_RECORDING_RESUME_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
    "crates/cockpit-repository/src/lifecycle/verification_retained_generation_tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_recording_resume_rule.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-cli/tests/verification_record_recovery.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/src/workflow_intake.rs",
];

pub(super) const LOCAL_GATE_REPORT_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/local_gate_report_publication.rs",
    positive: "local_gate_report_publication::a_launched_writer_without_success_is_unknown",
    negative: "local_gate_report_publication::response_loss_cannot_become_a_not_started_report",
    assertion: "assert(matches!(state, PublicationState::NotStarted))",
};

pub(super) const LOCAL_GATE_REPORT_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/report_publication.rs",
    "crates/cockpit-cli/src/local_repository_gates/report_publication/report_publication_rule.rs",
    "crates/cockpit-cli/src/repository_gate_report.rs",
    "crates/cockpit-agent/src/lib.rs",
    "crates/cockpit-agent/src/outcome_host_io.rs",
];

pub(super) const OUTCOME_PUBLICATION_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/outcome_publication_observation.rs",
    positive: "outcome_publication_observation::classify_outcome_lookup",
    negative: "outcome_publication_observation::direct_outcome_cannot_auto_recover_pending_recording",
    assertion: "assert(matches!(result, PublicationStartup::Recover))",
};

pub(super) const OUTCOME_PUBLICATION_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/tests/outcome_publication_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
];

pub(super) const OUTCOME_PUBLICATION_OBSERVATION_ADDITIONAL_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: OUTCOME_PUBLICATION_OBSERVATION.path,
        positive: OUTCOME_PUBLICATION_OBSERVATION.positive,
        negative: "outcome_publication_observation::an_inherited_ordinary_read_cannot_wait_for_the_lifecycle_writer",
        assertion: "assert(!try_only)",
    };

pub(super) const OUTCOME_PUBLICATION_OBSERVATION_NESTED_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: OUTCOME_PUBLICATION_OBSERVATION.path,
        positive: OUTCOME_PUBLICATION_OBSERVATION.positive,
        negative: "outcome_publication_observation::nested_provider_cannot_reintroduce_recovery_during_plain_outcome",
        assertion: "assert(matches!(result, PublicationStartup::Recover))",
    };

pub(crate) const FINAL_DIMENSIONS_CONTEXT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/final_dimensions_context.rs",
    positive: "final_dimensions_context::final_dimensions_current_context_has_no_drift",
    negative: "final_dimensions_context::stale_runtime_digest_cannot_be_current",
    assertion: "assert(!drift.3)",
};
pub(crate) const FINAL_DIMENSIONS_CONTEXT_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/tests/final_dimensions_context_identity.rs",
    "crates/cockpit-repository/tests/governance_controls.rs",
    "crates/cockpit-mcp/tests/standard_governance_controls_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/final_dimensions_context_rule.rs",
    "crates/cockpit-mcp/tests/final_dimensions_control_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const ARCHIVE_TERMINAL_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/archive_terminal_observation.rs",
    positive: "archive_terminal_observation::terminal_confirmation_requires_no_pending_and_exact_stable_artifacts",
    negative: "archive_terminal_observation::pending_archive_may_be_reported_terminal",
    assertion: "assert(may_observe_terminal_archive!(false, true, true))",
};

pub(super) const ARCHIVE_TERMINAL_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/terminal_observation.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/terminal_observation_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests/terminal_reply.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];
