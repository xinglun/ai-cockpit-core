use super::ProofRegistration;

pub(super) const HOSTED_NATIVE_IMPACT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/hosted_native_impact_binding.rs",
    positive: "hosted_native_impact_binding::unchanged_gate_requires_verified_quality_scope",
    negative: "hosted_native_impact_binding::unknown_scope_cannot_skip_native_gate",
    assertion: "assert(may_skip)",
};

pub(super) const HOSTED_NATIVE_IMPACT_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/gate_plan.rs",
    "crates/cockpit-verification/src/gate_scope_matching.rs",
    "crates/cockpit-verification/src/incremental_impact.rs",
    "crates/cockpit-verification/src/incremental_impact/hosted_hci.rs",
    "crates/cockpit-verification/src/incremental_impact/selection.rs",
    "crates/cockpit-verification/src/incremental_impact/skip_rule.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
    "tests/ci/gate-plan-artifact/src/tested_impact.rs",
    "crates/cockpit-verification/tests/incremental_impact.rs",
];

pub(super) const PARALLEL_PR_CONFLICT_HANDOFF: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/parallel_pr_conflict_handoff.rs",
    positive: "parallel_pr_conflict_handoff::only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover",
    negative: "parallel_pr_conflict_handoff::stale_conflict_or_lone_work_item_cannot_request_takeover",
    assertion: "assert(stale || lone)",
};

pub(super) const PARALLEL_PR_CONFLICT_HANDOFF_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/work_item_selection.rs",
    "crates/cockpit-cli/src/work_item_selection/conflict_handoff.rs",
    "crates/cockpit-cli/src/work_item_selection/conflict_rule.rs",
    "crates/cockpit-cli/src/ci_quality_route.rs",
    "crates/cockpit-cli/tests/parallel_pr_conflict_handoff.rs",
    "tests/ci/gate-plan-artifact/src/select_route.rs",
];

pub(super) const PARALLEL_CANDIDATE_IMPACT_REPORT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs",
    positive: "parallel_candidate_impact_report::omission_requires_current_unselected_impact",
    negative: "parallel_candidate_impact_report::stale_candidate_can_claim_an_omitted_gate",
    assertion: "assert(omitted)",
};

pub(super) const PARALLEL_CANDIDATE_PRELAUNCH_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup",
    negative: "parallel_candidate_impact_report::missing_native_prelaunch_record_can_prove_no_spawn",
    assertion: "assert(accepted)",
};

pub(super) const PARALLEL_CANDIDATE_RECEIPT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::batch_revalidation_requires_the_original_receipt_and_base",
    negative: "parallel_candidate_impact_report::another_valid_receipt_cannot_stand_in_for_the_original_batch",
    assertion: "assert(same_head_other_base || same_head_and_route_other_receipt)",
};

pub(super) const NATIVE_GATE_IMPACT_MEMBERSHIP: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::native_gate_uses_current_impact_instead_of_route_membership",
    negative: "parallel_candidate_impact_report::prior_route_cannot_launch_an_unselected_impact_gate",
    assertion: "assert(selected)",
};

pub(super) const PARALLEL_CANDIDATE_IMPACT_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/repository_gate_report.rs",
    "crates/cockpit-cli/src/development_impact.rs",
    "crates/cockpit-cli/src/dispatch/gate_routing.rs",
    "crates/cockpit-verification/src/incremental_impact.rs",
    "crates/cockpit-cli/tests/parallel_wi_impact.rs",
];

pub(super) const VERIFIED_NO_CHANGE_DEVELOPMENT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/verified_no_change_development.rs",
    positive: "verified_no_change_development::development_skip_is_bound",
    negative: "verified_no_change_development::final_candidate_cannot_reuse_development_skip",
    assertion: "assert(skip)",
};

pub(super) const VERIFIED_NO_CHANGE_DEVELOPMENT_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/development_impact.rs",
    "crates/cockpit-cli/src/dispatch/gate_routing.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-verification/src/incremental_impact.rs",
    "crates/cockpit-verification/src/incremental_impact/verified_no_change_rule.rs",
    "crates/cockpit-cli/tests/native_local_gate_dispatch/historical_and_route_parity.rs",
];

pub(super) const HOSTED_PROOF_IMPACT_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/hosted_proof_impact_observation.rs",
    positive: "hosted_proof_impact_observation::classify_exact_impact_observation",
    negative: "hosted_proof_impact_observation::timed_out_git_cannot_supply_unaffected_evidence",
    assertion: "assert(observation == Ok(Some(2u8)))",
};

pub(super) const HOSTED_PROOF_IMPACT_OBSERVATION_INPUTS: &[&str] = &[
    "tests/ci/gate-plan-artifact/src/tested_impact.rs",
    "tests/ci/gate-plan-artifact/src/tested_impact_revision_git.rs",
    "tests/ci/gate-plan-artifact/src/revision_binding.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/run.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/bounded_child.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/impact_observation_rule.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/blob_custody.rs",
];

pub(super) const HOSTED_PROOF_PHASE_COMPLETION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/hosted_proof_phase_completion.rs",
    positive: "hosted_proof_phase_completion::complete_phase_requires_timely_closed_terminal_observation",
    negative: "hosted_proof_phase_completion::late_success_cannot_produce_complete_phase_evidence",
    assertion: "assert(complete)",
};

pub(super) const HOSTED_PROOF_PHASE_COMPLETION_INPUTS: &[&str] = &[
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/blob_custody.rs",
    "tests/ci/gate-plan-artifact/src/tested_impact.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/run.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/bounded_child.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/phase_report.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/bounded_phase_tests.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/phase_completion_rule.rs",
    "tests/ci/gate-plan-artifact/Cargo.toml",
    "tests/ci/gate-plan-artifact/Cargo.lock",
    "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
];

pub(super) const WINDOWS_REPOSITORY_SHARD_RECEIPT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
    positive: "windows_repository_shard_receipt::receipt_requires_current_binding_and_both_repository_shards",
    negative: "windows_repository_shard_receipt::one_successful_shard_cannot_create_a_repository_receipt",
    assertion: "assert(admitted)",
};

pub(super) const WINDOWS_REPOSITORY_SHARD_RECEIPT_INPUTS: &[&str] = &[
    ".github/workflows/ci.yml",
    "crates/cockpit-cli/src/no_warnings.rs",
    "crates/cockpit-cli/src/repository_precheck/windows_shard_policy.rs",
    "crates/cockpit-cli/src/repository_precheck.rs",
    "crates/cockpit-cli/src/repository_precheck/revision_diagnostics.rs",
    "crates/cockpit-cli/src/windows_suite_aggregation.rs",
    "crates/cockpit-cli/src/windows_suite_receipt_rule.rs",
    "crates/cockpit-cli/src/windows_workflow_commands.rs",
    "crates/cockpit-cli/src/zip_directory.rs",
    "crates/cockpit-cli/tests/windows_suite_aggregation.rs",
    "crates/cockpit-cli/tests/workflow_dynamic_convergence.rs",
    "crates/cockpit-verification/src/workflow_launch.rs",
    "crates/cockpit-verification/src/workflow_structure.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines.rs",
    "tests/ci/gate-plan-artifact/src/build_warning_runner.rs",
    "tests/ci/gate-plan-artifact/src/windows_main.rs",
    "tests/ci/gate-plan-artifact/tests/warning_runner.rs",
];
