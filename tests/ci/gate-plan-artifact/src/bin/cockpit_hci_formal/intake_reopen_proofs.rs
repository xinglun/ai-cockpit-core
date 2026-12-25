use super::*;

pub(super) const LEGACY_REOPEN_BOUND_REMOTE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/legacy_reopen_bound_remote.rs",
    positive: "legacy_reopen_bound_remote::legacy_observation_requires_exact_bound_provider_and_matching_unique_fetch_url",
    negative: "legacy_reopen_bound_remote::an_unrelated_fetch_remote_may_impersonate_the_bound_project",
    assertion: "may_observe_legacy_reopen!(true, true, false)",
};

pub(super) const LEGACY_REOPEN_BOUND_REMOTE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/archived_reopen.rs",
    "crates/cockpit-repository/src/archived_reopen/github_observation.rs",
    "crates/cockpit-repository/src/archived_reopen/github_observation/selected_destination_rule.rs",
    "crates/cockpit-repository/tests/archived_reopen.rs",
    "crates/cockpit-repository/tests/knowledge_projection.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-protocol/src/superseded_review.rs",
];

pub(super) const DELEGATED_SCOPE_PROTECTED_PATHS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/delegated_scope_protected_paths.rs",
    positive: "delegated_scope_protected_paths::delegated_review_requires_a_concrete_granted_nonprotected_path",
    negative: "delegated_scope_protected_paths::a_grant_can_review_a_path_not_proven_disjoint_from_protected_surfaces",
    assertion: "assert(may_delegate_scope_path!(true, true, false, false))",
};

pub(super) const DELEGATED_SCOPE_PROTECTED_PATHS_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/archived_reopen.rs",
    "crates/cockpit-repository/src/archived_reopen/delegated_scope_rule.rs",
    "crates/cockpit-repository/src/execution_context.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
    "crates/cockpit-repository/tests/knowledge_projection.rs",
];

pub(super) const FINISH_REOPENED_REPORT_PREDECESSOR: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/finish_reopened_report_predecessor.rs",
    positive: "finish_reopened_report_predecessor::reopened_reports_are_only_admitted_as_exact_predecessors",
    negative: "finish_reopened_report_predecessor::unbound_reopened_reports_cannot_admit_a_new_finish",
    assertion: "assert(!protect_finish_reports_after_reopen!(false, true, false, false))",
};

pub(super) const FINISH_REOPENED_REPORT_PREDECESSOR_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/finish.rs",
    "crates/cockpit-repository/src/lifecycle/finish_reopen_predecessor.rs",
    "crates/cockpit-repository/src/lifecycle/finish_report_protection_rule.rs",
    "crates/cockpit-repository/src/archived_reopen.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated/tests.rs",
    "crates/cockpit-repository/tests/archived_reopen.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_admission.rs",
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
];

pub(super) const HISTORICAL_ARTIFACT_HANDOFF: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/historical_artifact_handoff.rs",
    positive: "historical_artifact_handoff::exact_historical_custody_requires_all_independent_bindings",
    negative: "historical_artifact_handoff::historical_packet_with_wrong_operation_cannot_be_reused",
    assertion: "assert(allowed)",
};

pub(super) const HISTORICAL_ARTIFACT_HANDOFF_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/historical_compatibility.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle/finish_report_protection_rule.rs",
    "crates/cockpit-repository/src/archived_reopen/artifact_handoff_rule.rs",
    "crates/cockpit-repository/src/archived_reopen.rs",
    "crates/cockpit-repository/src/lifecycle/finish_reopen_predecessor.rs",
    "crates/cockpit-repository/src/lifecycle/finish.rs",
    "crates/cockpit-repository/src/lifecycle/successor.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated.rs",
    "crates/cockpit-repository/tests/archived_reopen.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated/tests.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/lib.rs",
    "crates/cockpit-cli/src/dispatch/tests.rs",
    "crates/cockpit-cli/src/repository_gate_inventory.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_inventory.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/historical_artifact_handoff.rs",
    "crates/cockpit-mcp/src/delegated_reopen.rs",
    "crates/cockpit-mcp/tests/delegated_reopen.rs",
];

pub(super) const HISTORICAL_ARTIFACT_HANDOFF_CONTENT: ProofRegistration = ProofRegistration {
    path: HISTORICAL_ARTIFACT_HANDOFF.path,
    positive: HISTORICAL_ARTIFACT_HANDOFF.positive,
    negative: "historical_artifact_handoff::changed_historical_packet_cannot_be_reused",
    assertion: "assert(allowed)",
};

pub(super) const HISTORICAL_ARTIFACT_HANDOFF_SUBJECT: ProofRegistration = ProofRegistration {
    path: HISTORICAL_ARTIFACT_HANDOFF.path,
    positive: HISTORICAL_ARTIFACT_HANDOFF.positive,
    negative: "historical_artifact_handoff::different_work_item_packet_cannot_be_reused",
    assertion: "assert(allowed)",
};
