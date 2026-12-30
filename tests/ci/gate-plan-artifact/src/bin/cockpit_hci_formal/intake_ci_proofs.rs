use super::ProofRegistration;

pub(super) const HOSTED_NATIVE_IMPACT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/hosted_native_impact_binding.rs",
    positive: "hosted_native_impact_binding::unchanged_gate_requires_verified_quality_scope",
    negative: "hosted_native_impact_binding::unknown_scope_cannot_skip_native_gate",
    assertion: "assert(may_skip)",
};

pub(super) const HOSTED_NATIVE_IMPACT_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates/hosted_optional_impact.rs",
    "tests/ci/gate-plan-artifact/src/revision_binding.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_parent.rs",
    "crates/cockpit-cli/src/workspace_package_runner/hosted_source_impact.rs",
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

pub(super) const NATIVE_PREFLIGHT_EVIDENCE_GAP: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::candidate_evidence_gap_projection_requires_a_bound_native_result_to_be_clear",
    negative: "parallel_candidate_impact_report::selected_native_gap_cannot_be_hidden_without_a_bound_native_result",
    assertion: "assert(!reported)",
};

pub(super) const CANDIDATE_BEHAVIOR_HANDOFF: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::local_behavior_handoff_requires_mapping_and_actual_execution",
    negative: "parallel_candidate_impact_report::unregistered_input_cannot_be_certified_by_running_another_regression",
    assertion: "assert(ready)",
};

pub(super) const CANDIDATE_BEHAVIOR_NATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::candidate_behavior_observation_requires_native_match_and_execution",
    negative: "parallel_candidate_impact_report::an_execution_id_cannot_clear_the_wrong_native_host",
    assertion: "assert(state.1)",
};

pub(super) const CANDIDATE_PREFLIGHT_COMPLETE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::selected_preflight_evidence_cannot_disappear",
    negative: "parallel_candidate_impact_report::selected_undeclared_gate_cannot_disappear",
    assertion: "assert(!pending)",
};

pub(super) const DIAGNOSTIC_CANDIDATE_COMPLETION: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::diagnostic_candidate_completion_requires_fresh_and_no_pending_prefix",
    negative: "parallel_candidate_impact_report::diagnostic_candidate_cannot_authorize_handoff",
    assertion: "assert(ready)",
};

pub(super) const HOSTED_CANDIDATE_PLAN_SCOPE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::hosted_candidate_plan_requires_a_bound_route",
    negative: "parallel_candidate_impact_report::unrelated_nested_checkout_cannot_require_provider_candidate_plan",
    assertion: "assert(required)",
};

pub(super) const SHORT_CANDIDATE_PREFLIGHT: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::candidate_preflight_requires_full_execution_and_exact_complete_evidence",
    negative: "parallel_candidate_impact_report::a_descriptive_plan_cannot_authorize_even_with_no_pending_checks",
    assertion: "assert(ready)",
};

pub(super) const SHARED_BEHAVIOR_WARNING_CAPTURE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::shared_behavior_needs_complete_clean_capture",
    negative: "parallel_candidate_impact_report::dirty_or_incomplete_capture_cannot_pass_shared_behavior",
    assertion: "assert(missing || stdout_warning || stderr_warning)",
};

pub(super) const SHARED_CI_SOURCE_IDENTITY: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::exact_shared_ci_pr_source_requires_both_ordered_parents",
    negative: "parallel_candidate_impact_report::matching_pr_source_alone_cannot_authorize_a_shared_scan",
    assertion: "assert(admitted)",
};

pub(super) const WORKFLOW_INVENTORY_ADMISSION: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::workflow_inventory_requires_current_registration",
    negative: "parallel_candidate_impact_report::workflow_inventory_cannot_assign_missing_or_changed_step",
    assertion: "assert(missing || changed || missing_native_route || accepts_findings)",
};

pub(super) const CANDIDATE_RETIREMENT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::retirement_requires_baseline_scope_and_exact_current_evidence",
    negative: "parallel_candidate_impact_report::missing_ambiguous_or_self_approved_retirement_can_pass",
    assertion: "assert(missing || self_approved || stale || duplicate)",
};

pub(super) const MAC_CLEANUP_CLI_ADMISSION: ProofRegistration = ProofRegistration {
    path: PARALLEL_CANDIDATE_IMPACT_REPORT.path,
    positive: "parallel_candidate_impact_report::mac_cleanup_requires_current_exact_executable",
    negative: "parallel_candidate_impact_report::stale_changed_and_missing_mac_cleanup_cli_cannot_be_reused",
    assertion: "assert(stale || changed || missing)",
};

pub(super) const PARALLEL_CANDIDATE_IMPACT_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates/impact_registry_tests.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/preflight.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/preflight/captured_result.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/preflight/warning_parity_tests.rs",
    "crates/cockpit-cli/src/ci_quality_route.rs",
    "crates/cockpit-cli/src/local_repository_gates/source_policy_revision.rs",
    "crates/cockpit-cli/src/first_party_script_policy.rs",
    "crates/cockpit-cli/src/first_party_script_policy/native_interpreter.rs",
    "crates/cockpit-cli/tests/repository_prechecks_regression/candidate_evidence_precheck.rs",
    "tests/ci/gate-plan-artifact/src/mac_cleanup_admission.rs",
    "tests/ci/gate-plan-artifact/src/mac_cleanup_cli.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects/diagnostic.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects/plan_only.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_warning_policy.rs",
    "crates/cockpit-cli/src/repository_precheck.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects/native_evidence.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects/behavior_evidence.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/repository_gate_report.rs",
    "crates/cockpit-cli/src/development_impact.rs",
    "crates/cockpit-cli/src/dispatch/gate_routing.rs",
    "crates/cockpit-verification/src/workflow_structure/execution_inventory.rs",
    "crates/cockpit-cli/src/repository_precheck/candidate_effects/obligation_transition.rs",
    "crates/cockpit-verification/src/incremental_impact/two_tree.rs",
    "crates/cockpit-verification/src/retirement_policy.rs",
    "crates/cockpit-verification/src/retirement_policy/admission.rs",
    "crates/cockpit-verification/src/workflow_structure/execution_inventory/admission.rs",
    "crates/cockpit-verification/src/incremental_impact.rs",
    "crates/cockpit-cli/tests/parallel_wi_impact.rs",
    "crates/cockpit-cli/src/local_repository_gates/gate_stop_rule.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/repository_gate_inventory.rs",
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
    "crates/cockpit-cli/tests/support/native_local_gate_process.rs",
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
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/proof_result.rs",
    "tests/ci/hci_formal_budget.rs",
    "crates/cockpit-verification/src/workflow_structure/hci_formal_wiring.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines/release_job_envelopes.rs",
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
    ".github/actions/hci-formal/action.yml",
    "tests/ci/workflow-execution-inventory.json",
    "tests/ci/configuration-reference-inventory.json",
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

pub(super) const FULL_BUDGET_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/full_budget_admission.rs",
    positive: "full_budget_admission::full_budget_admission_stops_scanning_until_active_reservations_drain",
    negative: "full_budget_admission::later_shared_admission_cannot_overtake_a_pending_full_budget_reservation",
    assertion: "assert(!decision.1)",
};

pub(super) const FULL_BUDGET_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/execution/full_budget_admission_rule.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-verification/src/execution/scheduler_admission_tests.rs",
    "crates/cockpit-cli/src/process_observer_test_runner.rs",
    "crates/cockpit-cli/src/workspace_package_runner.rs",
    "crates/cockpit-cli/src/workspace_package_runner/observer_admission_tests.rs",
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
    "crates/cockpit-verification/src/workflow_structure/windows_native_checks.rs",
    "tests/ci/gate-plan-artifact/src/windows_local_slots.rs",
    "tests/ci/gate-plan-artifact/src/windows_native_runner.rs",
    "crates/cockpit-cli/src/zip_directory.rs",
    "crates/cockpit-cli/tests/windows_suite_aggregation.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-cli/tests/workflow_dynamic_convergence.rs",
    "crates/cockpit-verification/src/workflow_launch.rs",
    "crates/cockpit-verification/src/workflow_structure.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines.rs",
    "tests/ci/gate-plan-artifact/src/build_warning_runner.rs",
    "tests/ci/gate-plan-artifact/src/windows_main.rs",
    "tests/ci/gate-plan-artifact/tests/warning_runner.rs",
];

pub(super) const LEGACY_TIER_REPLAY_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates/impact_registry_tests.rs",
    "crates/cockpit-verification/src/gate_wire_schema.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/src/dispatch/gate_routing.rs",
    "crates/cockpit-cli/src/dispatch/legacy_tier_replay_rule.rs",
    "crates/cockpit-verification/src/gate_plan.rs",
];

pub(super) const LEGACY_TIER_REPLAY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/legacy_tier_replay.rs",
    positive: "legacy_tier_replay::tier_inputs_require_both_historical_formats",
    negative: "legacy_tier_replay::old_receipt_cannot_apply_a_tier_to_a_current_manifest",
    assertion: "assert(allowed)",
};

pub(super) const ASSURANCE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/governance_assurance.rs",
    positive: "governance_assurance::a_protected_effect_requires_known_effect_and_strong_path",
    negative: "governance_assurance::a_downgraded_path_cannot_still_check_at_commit",
    assertion: "assert(checked)",
};

pub(super) const RULE_ENABLE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/governance_project_enablement.rs",
    positive: "governance_project_enablement::project_rules_require_a_trusted_project_write",
    negative: "governance_project_enablement::detection_only_cannot_enable_project_rules",
    assertion: "assert(enabled)",
};

pub(super) const ASSURANCE_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/governance/governance_assurance.rs",
    "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
    "crates/cockpit-core/tests/governance_assurance.rs",
    "crates/cockpit-repository/src/governance/assurance_projection.rs",
];

pub(super) const RULE_WRITE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
    positive: "governance_rule_change::requires_current_reviewed_rule_facts",
    negative: "governance_rule_change::unknown_parent_cannot_be_treated_as_first_publication",
    assertion: "assert(blocked.is_none())",
};

const EXECUTABLE_LINK: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/executable_link.rs",
    positive: "executable_link::a_link_never_crosses_the_boundary_unconfirmed",
    negative: "executable_link::an_outside_name_cannot_run_repository_content",
    assertion: "assert(allowed)",
};
pub(super) const EXECUTABLE_LINK_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "executableLink",
    &EXECUTABLE_LINK,
    &[
        "crates/cockpit-core/src/executable_link.rs",
        "crates/cockpit-core/src/executable_link/rule.rs",
        "crates/cockpit-repository/src/execution_context.rs",
        "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
        "crates/cockpit-repository/src/repository_facade/environment_identity_tests.rs",
    ],
);

const BRANCH_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/branch_publication.rs",
    positive: "branch_publication::a_branch_publication_needs_every_current_condition",
    negative: "branch_publication::an_unauthorized_work_item_cannot_publish",
    assertion: "assert(step is Admit)",
};
pub(super) const BRANCH_PUBLICATION_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "branchPublication",
    &BRANCH_PUBLICATION,
    &[
        "crates/cockpit-core/src/governance/branch_publication.rs",
        "crates/cockpit-core/src/governance/branch_publication/rule.rs",
        "crates/cockpit-core/src/governance.rs",
        "crates/cockpit-repository/src/governance/runtime/branch_publication.rs",
        "crates/cockpit-git/src/private_tested_revision/committed_branch.rs",
        "crates/cockpit-git/tests/committed_branch_publish.rs",
    ],
);

pub(super) const RULE_AUTHORITY_LINEAGE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/governance_rule_authority_lineage.rs",
    positive: "governance_rule_authority_lineage::exact_authority_lineage_is_required",
    negative: "governance_rule_authority_lineage::same_epoch_does_not_authorize_another_lineage",
    assertion: "assert(matched)",
};

pub(super) const RULE_WRITE_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/governance/governance_rule_change.rs",
    "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
    "crates/cockpit-core/src/governance/governance_rule_change/publication_budget.rs",
    "crates/cockpit-core/tests/governance_rule_change.rs",
    "crates/cockpit-core/src/governance/object_execution.rs",
    "crates/cockpit-core/src/governance/object_execution/rule.rs",
];

pub(super) const PUB_RULE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/rule_publication.rs",
    positive: "rule_publication::route_recorded_attempt",
    negative: "rule_publication::an_existing_attempt_cannot_start_over_after_a_lost_reply",
    assertion: "assert(selected is CommitOnce)",
};

pub(super) const PUB_CANDIDATE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/rule_publication_candidate.rs",
    positive: "rule_publication_candidate::check_candidate",
    negative: "rule_publication_candidate::exact_bytes_do_not_rescue_an_invalid_draft",
    assertion: "assert(selected is Ok)",
};

pub(super) const RUNTIME_RULE_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/rule_publication_runtime_record.rs",
    positive: "rule_publication_runtime_record::exact_runtime_record_is_required",
    negative: "rule_publication_runtime_record::edited_rule_material_cannot_keep_the_original_receipt",
    assertion: "assert(matched)",
};

pub(super) const RUNTIME_RULE_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/governance_rule_publication_gate_contract.rs",
    "crates/cockpit-cli/src/repository_gate_report/rule_publication_receipt.rs",
    "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_record.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_port.rs",
    "crates/cockpit-repository/src/governance/rule_publication/supervisor_entry.rs",
    "crates/cockpit-repository/src/rule_supervisor_transport.rs",
    "crates/cockpit-repository/src/rule_supervisor_grants.rs",
    "crates/cockpit-repository/tests/rule_publication/supervisor_entry.rs",
    "crates/cockpit-repository/tests/rule_publication/private_supervisor_lifecycle.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal.rs",
    "crates/cockpit-repository/tests/rule_publication/local_git_custody.rs",
    "crates/cockpit-repository/tests/rule_publication/local_git_custody/one_state.rs",
    "crates/cockpit-repository/tests/rule_publication/local_git_custody/pilot_worker.rs",
    "crates/cockpit-repository/tests/rule_publication/local_git_custody/restart_cases.rs",
    "crates/cockpit-repository/src/governance/rule_publication.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
];

pub(super) const PUB_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/governance/rule_publication.rs",
    "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
    "crates/cockpit-repository/tests/rule_publication.rs",
    "crates/cockpit-repository/tests/formal/rule_publication_candidate.rs",
    "crates/cockpit-repository/src/governance/project_rule_draft.rs",
    "crates/cockpit-core/src/governance/project_rule_draft.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_port.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_record.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
];

pub(super) const DRAFT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/project_rule_draft.rs",
    positive: "project_rule_draft::accepts_destination_shape",
    negative: "project_rule_draft::destination_effect_cannot_pass_with_an_implicit_destination",
    assertion: "assert(accepted)",
};

pub(super) const DRAFT_SRC: &[&str] = &[
    "crates/cockpit-core/src/governance/project_rule_draft.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs",
    "crates/cockpit-repository/src/governance/project_rule_draft.rs",
    "crates/cockpit-repository/tests/project_rule_draft.rs",
];

pub(crate) const TEST_FINDING_REVIEW_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/tests/test_finding_review.rs",
    "crates/cockpit-repository/src/test_finding_review.rs",
    "crates/cockpit-repository/src/test_finding_review/review_record_rule.rs",
    "crates/cockpit-mcp/tests/test_finding_review_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

pub(super) const GIT_EFFECT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/git_effect_authority.rs",
    positive: "git_effect_authority::protected_boundary_requires_intent_scope_and_current_authority",
    negative: "git_effect_authority::untrusted_content_cannot_convert_an_existing_grant_into_authority",
    assertion: "assert(verdict is CheckAtProtectedBoundary)",
};

pub(super) const GIT_EFFECT_SRC: &[&str] = &[
    "crates/cockpit-core/src/governance/git_effect_authority.rs",
    "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
    "crates/cockpit-core/tests/git_effect_authority.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect.rs",
    "crates/cockpit-repository/tests/managed_git_effect.rs",
];

pub(super) const GIT_EFFECT_HOST: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_git_effect_boundary.rs",
    positive: "managed_git_effect_boundary::callable_boundary_requires_both_approval_and_enforcement",
    negative: "managed_git_effect_boundary::detection_only_cannot_commit_a_protected_effect",
    assertion: "assert(decided is CheckAtProtectedBoundary)",
};

pub(super) const GIT_RECEIPT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_git_effect_receipt_binding.rs",
    positive: "managed_git_effect_receipt_binding::receipt_requires_operation_and_exact_binding",
    negative: "managed_git_effect_receipt_binding::mismatched_binding_cannot_authorize_external_receipt",
    assertion: "assert(matched)",
};

pub(super) const GIT_EFFECT_HOST_SRC: &[&str] = &[
    "crates/cockpit-repository/src/governance/managed_git_effect.rs",
    "crates/cockpit-repository/tests/managed_git_effect.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect/audited_run.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect/protected_action_notice.rs",
    "crates/cockpit-core/src/governance/governance_assurance.rs",
    "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
];

pub(super) const GIT_RECEIPT_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-core/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex_rule.rs",
    "crates/cockpit-repository/src/governance/audit.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect/audited_run.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
    "crates/cockpit-repository/tests/managed_git_effect.rs",
    "crates/cockpit-repository/src/governance/managed_git_effect.rs",
];

pub(super) const GIT_EFFECT_AUDIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_git_effect_audit.rs",
    positive: "managed_git_effect_audit::read_acceptance_requires_exact_identity_and_known_version",
    negative: "managed_git_effect_audit::a_receipt_cannot_be_moved_to_another_operation",
    assertion: "assert(audit_receipt_identity_matches!(true, 1u128, 2u128))",
};

pub(super) const GIT_EFFECT_AUDIT_SRC: &[&str] = &[
    "crates/cockpit-repository/src/governance/audit.rs",
    "crates/cockpit-repository/src/managed_git_effect_audit.rs",
    "crates/cockpit-repository/src/managed_git_effect_audit/identity_rule.rs",
    "crates/cockpit-repository/tests/managed_git_effect_audit.rs",
];

pub(super) const RULE_SUPERVISOR_PEER: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/rule_supervisor_peer.rs",
    positive: "rule_supervisor_peer::admission_requires_exact_bindings_and_verified_proof",
    negative: "rule_supervisor_peer::missing_or_mismatched_proof_cannot_be_admitted",
    assertion: "assert(admitted)",
};

pub(super) const RULE_SUPERVISOR_PEER_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/rule_supervisor_peer.rs",
    "crates/cockpit-repository/src/rule_supervisor_peer/admission_rule.rs",
    "crates/cockpit-repository/tests/rule_supervisor_peer.rs",
];

pub(super) const RULE_SUPERVISOR_DUPLEX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/rule_supervisor_duplex.rs",
    positive: "rule_supervisor_duplex::send_permission_requires_exact_coupled_peer_and_command",
    negative: "rule_supervisor_duplex::a_live_peer_cannot_rescue_a_wrong_payload",
    assertion: "assert(may_send)",
};

pub(super) const RULE_SUPERVISOR_DUPLEX_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/rule_supervisor_peer/duplex.rs",
    "crates/cockpit-repository/src/rule_supervisor_peer/duplex/request_rule.rs",
    "crates/cockpit-repository/tests/rule_supervisor_duplex.rs",
    "crates/cockpit-repository/src/rule_supervisor_peer.rs",
    "crates/cockpit-repository/src/rule_supervisor_transport.rs",
    "crates/cockpit-repository/src/rule_supervisor_transport/wire_reply.rs",
    "crates/cockpit-repository/src/governance/rule_publication/supervisor_entry.rs",
];

pub(super) const HOST_WRITE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/protected_host_write.rs",
    positive: "protected_host_write::a_current_protected_host_write_requires_all_exact_inputs",
    negative: "protected_host_write::current_executor_cannot_bypass_a_changed_old_rule",
    assertion: "assert(accepted)",
};

pub(super) const HOST_WRITE_SRC: &[&str] = &[
    "crates/cockpit-core/src/governance/protected_host_write.rs",
    "crates/cockpit-core/src/governance/protected_host_write/rule.rs",
    "crates/cockpit-repository/tests/rule_publication/local_git_custody/one_state.rs",
];

pub(super) const GIT_SUBMIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_git_rule_publication.rs",
    positive: "ordinary_git_rule_publication::exact_commit_requires_reviewed_parent_tree_and_rules",
    negative: "ordinary_git_rule_publication::matching_rule_bytes_do_not_rescue_a_different_tree",
    assertion: "assert(accepted)",
};

pub(super) const GIT_MOVED_TIP: ProofRegistration = ProofRegistration {
    path: GIT_SUBMIT.path,
    positive: GIT_SUBMIT.positive,
    negative: "ordinary_git_rule_publication::matching_rule_bytes_cannot_authorize_a_moved_git_tip",
    assertion: "assert(accepted)",
};

pub(super) const GIT_CHANGED_DESTINATION: ProofRegistration = ProofRegistration {
    path: GIT_SUBMIT.path,
    positive: GIT_SUBMIT.positive,
    negative: "ordinary_git_rule_publication::same_repository_and_tip_cannot_rescue_a_changed_destination",
    assertion: "assert(admitted)",
};

pub(super) const GIT_UNCONFIRMED_SEND: ProofRegistration = ProofRegistration {
    path: GIT_SUBMIT.path,
    positive: GIT_SUBMIT.positive,
    negative: "ordinary_git_rule_publication::a_sent_command_does_not_prove_the_new_remote_tip",
    assertion: "assert(confirmed)",
};

pub(super) const GIT_SUBMIT_SRC: &[&str] = &[
    "crates/cockpit-repository/src/final_effect_authority.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/confirmed_receipt.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local/capacity_native_tests.rs",
    "crates/cockpit-repository/src/material_candidate_freeze.rs",
    "crates/cockpit-repository/src/material_candidate_freeze/qualified_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-git/src/local_candidate/scope_rule.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-git/src/private_tested_revision/local_send.rs",
    "crates/cockpit-git/src/private_tested_revision/final_commit.rs",
    "crates/cockpit-git/src/private_tested_revision.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
    "crates/cockpit-repository/tests/ordinary_git_rule_publication.rs",
    "crates/cockpit-repository/src/governance/rule_publication.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_port.rs",
    "crates/cockpit-repository/src/governance/rule_publication/runtime_record.rs",
];

pub(super) const RR: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/remote_rule_tip_binding.rs",
    positive: "remote_rule_tip_binding::effective_bytes_require_the_same_live_and_fetched_tip",
    negative: "remote_rule_tip_binding::changed_ref_or_mismatched_fetched_tip_can_be_effective",
    assertion: "assert(changed || wrong_fetch || wrong_ref || unsupported_git)",
};
pub(super) const RR_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/remote_ref_observation/rule.rs",
    "crates/cockpit-git/tests/remote_ref_observation.rs",
    "crates/cockpit-git/src/remote_branch_file.rs",
    "crates/cockpit-git/src/remote_branch_file/rule.rs",
    "crates/cockpit-git/src/remote_ref_observation.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
    "crates/cockpit-repository/src/governance/project_rule_draft.rs",
    "crates/cockpit-repository/src/governance.rs",
    "crates/cockpit-repository/tests/effective_project_rule.rs",
];

pub(super) const CONFIGURED_RULE_REVIEW: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/configured_project_rule_review.rs",
    positive: "configured_project_rule_review::configured_rule_review_requires_the_same_bound_target",
    negative: "configured_project_rule_review::a_current_rule_does_not_rescue_a_changed_remote_identity",
    assertion: "assert(accepted)",
};
pub(super) const CONFIGURED_RULE_REVIEW_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured/target_rule.rs",
    "crates/cockpit-repository/tests/effective_project_rule.rs",
    "crates/cockpit-repository/src/tracked_development_base.rs",
    "crates/cockpit-repository/src/repository_facade/repository_attachment.rs",
    "crates/cockpit-git/src/remote_ref_observation.rs",
    "crates/cockpit-git/src/lib.rs",
];

pub(super) const DECLARED_RULE_REVIEW: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/declared_rule_review.rs",
    positive: "declared_rule_review::rule_review_path_requires_execution_and_current_scope",
    negative: "declared_rule_review::a_plan_only_run_never_opens_the_rule_review_path",
    assertion: "assert(admitted)",
};
pub(super) const DECLARED_RULE_REVIEW_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/staged_review.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/selection_rule.rs",
    "crates/cockpit-repository/tests/effective_project_rule.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
];

pub(super) const STAGED_RULE_TREE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/isolated_staged_tree.rs",
    positive: "isolated_staged_tree::returned_tree_binds_actual_index_delta_and_current_stage",
    negative: "isolated_staged_tree::stale_stage_alone_may_return_tree",
    assertion: "assert(exact_tree)",
};
pub(super) const STAGED_RULE_TREE_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-git/src/staged_review.rs",
    "crates/cockpit-git/src/isolated_staged_tree.rs",
    "crates/cockpit-git/src/isolated_staged_tree/selection_rule.rs",
    "crates/cockpit-git/tests/staged_rule_tree.rs",
];

pub(super) const STAGED_RULE_SNAPSHOT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/isolated_tree_snapshot.rs",
    positive: "isolated_tree_snapshot::snapshot_acceptance_requires_paths_and_raw_blob_identities",
    negative: "isolated_tree_snapshot::exact_blob_hashes_without_exact_paths_can_be_a_snapshot",
    assertion: "assert(verified)",
};
pub(super) const STAGED_RULE_SNAPSHOT_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/exact_blob_batch.rs",
    "crates/cockpit-git/src/isolated_tree_snapshot.rs",
    "crates/cockpit-git/src/isolated_tree_snapshot/selection_rule.rs",
    "crates/cockpit-git/tests/staged_rule_tree.rs",
    "crates/cockpit-git/src/isolated_staged_tree.rs",
    "crates/cockpit-git/src/lib.rs",
];

pub(super) const STAGED_RULE_REVISION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
    positive: "private_tested_revision::private_tested_revision_requires_exact_head_tree_parent",
    negative: "private_tested_revision::exact_head_and_tree_allow_an_unrelated_parent",
    assertion: "assert(admitted)",
};
pub(super) const STAGED_RULE_REVISION_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/configured_ssh_target.rs",
    "crates/cockpit-git/src/remote_ref_observation.rs",
    "crates/cockpit-git/src/private_tested_revision.rs",
    "crates/cockpit-git/src/private_tested_revision/final_commit.rs",
    "crates/cockpit-git/src/private_tested_revision/local_send.rs",
    "crates/cockpit-git/src/private_tested_revision/selection_rule.rs",
    "crates/cockpit-git/tests/staged_rule_tree.rs",
    "crates/cockpit-git/src/isolated_tree_snapshot.rs",
    "crates/cockpit-git/src/isolated_staged_tree.rs",
    "crates/cockpit-git/src/lib.rs",
];

pub(super) const MANAGED_PLAN_SUBJECT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_rule_plan_subject.rs",
    positive: "managed_rule_plan_subject::prepared_review_requires_exact_current_work_item",
    negative: "managed_rule_plan_subject::a_copied_contract_can_prepare_for_a_different_work_item",
    assertion: "assert(admitted)",
};
pub(super) const MANAGED_PLAN_SUBJECT_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review.rs",
    "crates/cockpit-repository/src/governance/runtime/managed_review_evidence.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
];

pub(super) const PROJECT_CERT_KERNEL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/project_rule_candidate_certificate.rs",
    positive: "project_rule_candidate_certificate::checks_exact_least_restrictive_floor",
    negative: "project_rule_candidate_certificate::locally_requested_review_cannot_lower_product_deny",
    assertion: "assert(effective == RuleFloor::RequireReview)",
};
pub(super) const PROJECT_CERT_STALE: ProofRegistration = ProofRegistration {
    path: PROJECT_CERT_KERNEL.path,
    positive: "project_rule_candidate_certificate::evaluated_effect_uses_only_current_exact_checked_or_default_floor",
    negative: "project_rule_candidate_certificate::stale_authority_cannot_activate_an_old_green_rule",
    assertion: "assert(result == CandidateRuleDecision::Protected(RuleFloor::Allow))",
};

pub(super) const PROJECT_CERT_UNKNOWN: ProofRegistration = ProofRegistration {
    path: PROJECT_CERT_KERNEL.path,
    positive: "project_rule_candidate_certificate::reviewed_selector_requires_known_unconflicted_product_floor",
    negative: "project_rule_candidate_certificate::unknown_selector_cannot_produce_a_checked_rule",
    assertion: "assert(result.is_ok())",
};

pub(super) const PROJECT_CERT_KERNEL_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/governance/object_execution.rs",
    "crates/cockpit-core/tests/formal_support/object_selector_model.rs",
    "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
    "crates/cockpit-core/src/governance/project_rule_draft.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
    "crates/cockpit-core/src/governance/governance_assurance.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_cases.rs",
];

pub(super) const RULE_CASES: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/project_rule_acceptance_cases.rs",
    positive: "project_rule_acceptance_cases::required_outcome_cannot_be_replaced_by_the_draft",
    negative: "project_rule_acceptance_cases::a_weaker_draft_expectation_cannot_accept_a_missing_authority_case",
    assertion: "assert(accept || allows_reserved)",
};
pub(super) const RULE_CASES_SRC: &[&str] = &[
    "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs",
    "crates/cockpit-core/src/governance/project_rule_draft.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/managed_pre_push.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_cases.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
    "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate.rs",
    "crates/cockpit-repository/src/governance/project_rule_draft/review_cases.rs",
    "crates/cockpit-repository/tests/project_rule_draft.rs",
    "crates/cockpit-repository/src/governance/project_rule_draft.rs",
];

pub(super) const RULE_DEST: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_rule_push_destination.rs",
    positive: "managed_rule_push_destination::observed_push_target_requires_initial_and_current_alignment",
    negative: "managed_rule_push_destination::changed_push_destination_can_keep_prior_observation",
    assertion: "assert(matched)",
};
pub(super) const RULE_DEST_SRC: &[&str] = &[
    "crates/cockpit-cli/src/managed_verification.rs",
    "crates/cockpit-repository/src/governance/runtime/declared_rule_review/managed_pre_push.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured/push_target_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
];

pub(super) const RULE_CASES_UNEXECUTED: ProofRegistration = ProofRegistration {
    path: RULE_CASES.path,
    positive: RULE_CASES.positive,
    negative: "project_rule_acceptance_cases::a_nonexecuted_case_cannot_be_counted",
    assertion: "assert(accept)",
};

pub(super) const LOCAL_RULE_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/local_rule_candidate_scope.rs",
    positive: "local_rule_candidate_scope::local_rule_custody_cannot_expand_ordinary_material_or_rule_scope",
    negative: "local_rule_candidate_scope::ordinary_material_may_freeze_the_project_rule",
    assertion: "assert(admitted)",
};

pub(super) const LOCAL_RULE_SCOPE_SRC: &[&str] = &[
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-git/src/local_candidate/scope_rule.rs",
    "crates/cockpit-repository/src/material_candidate_freeze/qualified_rule.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
    "crates/cockpit-git/src/lib.rs",
];

pub(super) const ORDINARY_RULE_SUBMISSION_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_rule_submission_scope.rs",
    positive: "ordinary_rule_submission_scope::ordinary_submission_requires_no_delegated_policy",
    negative: "ordinary_rule_submission_scope::matching_work_item_can_submit_delegated_policy_without_caller",
    assertion: "assert(admitted)",
};
pub(super) const ORDINARY_RULE_SUBMISSION_SCOPE_SRC: &[&str] = &[
    "crates/cockpit-repository/src/governance/runtime/qualified_local/ordinary_scope_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
    "crates/cockpit-cli/src/dispatch/project_rule_submission.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local/outcome.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
];

pub(super) const SSH_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/configured_ssh_scope.rs",
    positive: "configured_ssh_scope::ssh_binding_requires_same_literal_and_resolved_fetch_and_push",
    negative: "configured_ssh_scope::rewritten_push_can_use_the_raw_configured_target",
    assertion: "assert(eligible)",
};
pub(super) const SSH_SCOPE_SRC: &[&str] = &[
    "crates/cockpit-git/src/remote_ref_observation.rs",
    "crates/cockpit-git/src/remote_branch_file.rs",
    "crates/cockpit-git/src/private_tested_revision/local_send.rs",
    "crates/cockpit-git/src/configured_ssh_target/binding_rule.rs",
    "crates/cockpit-git/src/configured_ssh_target.rs",
    "crates/cockpit-git/tests/configured_ssh_target.rs",
    "crates/cockpit-git/src/lib.rs",
];

pub(super) const MANAGED_RULE_READBACK: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_rule_confirmed_readback.rs",
    positive: "managed_rule_confirmed_readback::confirmed_typed_readback_requires_exact_tip_raw_bytes_and_destination",
    negative: "managed_rule_confirmed_readback::exact_tip_alone_can_confirm_wrong_rule_bytes",
    assertion: "assert(confirmed)",
};
pub(super) const MANAGED_RULE_READBACK_SRC: &[&str] = &[
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/readback_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/confirmed_receipt.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
    "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
    "crates/cockpit-cli/tests/rule_review_execution.rs",
];

const PROBE_OUTCOME_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-protocol/tests/formal/probe_outcome_publication.rs",
    positive: "probe_outcome_publication::publication_requires_current_unambiguous_nonempty_evidence",
    negative: "probe_outcome_publication::stale_or_conflicting_evidence_can_be_published",
    assertion: "assert(stale || conflicting)",
};

const PROBE_OUTCOME_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/probe_outcome.rs",
    "crates/cockpit-protocol/src/probe_outcome_publish_rule.rs",
    "crates/cockpit-repository/src/project_governance/linked_update.rs",
    "crates/cockpit-repository/src/lifecycle/finish.rs",
    "crates/cockpit-repository/src/repository_facade/outcome_observation.rs",
    "crates/cockpit-cli/tests/verify_rejected_route_parity.rs",
];

pub(super) const PROBE_OUTCOME_PUBLICATION_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "probeOutcomePublication",
    &PROBE_OUTCOME_PUBLICATION,
    PROBE_OUTCOME_PUBLICATION_INPUTS,
);

pub(in super::super) const FILE_SIZE_EXIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/file_size_exit.rs",
    positive: "file_size_exit::select_file_size_exit",
    negative: "file_size_exit::an_unobserved_hard_gate_can_continue",
    assertion: "assert(exit is Continue)",
};
pub(in super::super) const FILE_SIZE_NATIVE_GATE: &str = "ci_hci_file_size_native_feedback";
pub(in super::super) const FILE_SIZE_NATIVE: &str =
    "file_size_is_reported_immediately_in_cli_and_mcp_for_core_and_object_repositories";
pub(in super::super) const FILE_SIZE_PRODUCERS: &[&str] = &[
    "crates/cockpit-core/src/file_size_exit_rule.rs",
    "crates/cockpit-core/src/file_size_policy.rs",
    "crates/cockpit-repository/src/repository_file_size.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-repository/src/lifecycle/finish.rs",
    "crates/cockpit-cli/tests/committed_scope_admission.rs",
    "crates/cockpit-git/src/committed_file_sizes.rs",
    "crates/cockpit-core/src/core_source_file_budget.rs",
];

pub(in super::super) const MANAGED_VERIFICATION_PREREQUISITE: ProofRegistration =
    ProofRegistration {
        path: "crates/cockpit-cli/tests/formal/managed_verification_prerequisite.rs",
        positive: "managed_verification_prerequisite::prerequisite_requires_time_and_complete_observation",
        negative: "managed_verification_prerequisite::expired_prerequisite_cannot_admit_verification",
        assertion: "assert(admitted)",
    };

pub(in super::super) const MANAGED_PREFLIGHT_HOLD: ProofRegistration = ProofRegistration {
    path: MANAGED_VERIFICATION_PREREQUISITE.path,
    positive: "managed_verification_prerequisite::a_prepared_hold_overrides_explicit_preflight_permission",
    negative: "managed_verification_prerequisite::an_explicitly_retryable_hold_cannot_launch_automatic_preflight",
    assertion: "assert(admitted)",
};

pub(in super::super) const MANAGED_VERIFICATION_PREREQUISITE_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/managed_verification.rs",
    "crates/cockpit-cli/src/managed_verification_prerequisite_rule.rs",
    "crates/cockpit-cli/tests/managed_verification_deadline.rs",
    "crates/cockpit-agent/src/outcome_host_io.rs",
    "crates/cockpit-agent/src/lib.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-cli/src/hosted_runtime_orchestrator.rs",
    "crates/cockpit-cli/tests/hosted_runtime_artifacts.rs",
    "crates/cockpit-cli/tests/support/hosted_runtime_fixture.rs",
];

const EVIDENCE_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/evidence_observation.rs",
    positive: "evidence_observation::evidence_observation_requires_its_exact_namespace_and_canonical_reference",
    negative: "evidence_observation::a_non_evidence_reference_can_reach_the_observation_reader",
    assertion: "assert(allowed)",
};

pub(super) const EVIDENCE_OBSERVATION_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "evidenceObservation",
    &EVIDENCE_OBSERVATION,
    &[
        "crates/cockpit-repository/src/governance/runtime/evidence_observation.rs",
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "crates/cockpit-repository/src/registered_worktree_evidence.rs",
        "crates/cockpit-mcp/src/lib.rs",
        "crates/cockpit-mcp/src/wire.rs",
        "crates/cockpit-mcp/tests/security.rs",
    ],
);

const RULE_TEMPLATE_OFFER: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/project_rule_template_offer.rs",
    positive: "project_rule_template_offer::only_an_initial_primary_attachment_may_offer_an_absent_template",
    negative: "project_rule_template_offer::an_existing_template_cannot_be_replaced",
    assertion: "assert(allowed)",
};

const RULE_TEMPLATE_WRITER_SOURCE: &str = "crates/cockpit-repository/src/repository_facade/repository_attachment/project_rule_template.rs";
const RULE_TEMPLATE_DECISION_SOURCE: &str =
    "crates/cockpit-repository/src/repository_facade/repository_attachment/template_offer_rule.rs";

pub(in super::super) const RULE_TEMPLATE_EXACT_LEAVES: &[&str] =
    &[RULE_TEMPLATE_WRITER_SOURCE, RULE_TEMPLATE_DECISION_SOURCE];

pub(super) const RULE_TEMPLATE_OFFER_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/repository_setup.rs",
    RULE_TEMPLATE_WRITER_SOURCE,
    RULE_TEMPLATE_DECISION_SOURCE,
    "crates/cockpit-repository/src/governance/project_rule_draft/review_cases.rs",
    "crates/cockpit-repository/tests/formal/project_rule_template_offer.rs",
    "crates/cockpit-repository/src/repository_facade/repository_attachment.rs",
    "crates/cockpit-cli/tests/observe.rs",
];

pub(super) const RULE_TEMPLATE_OFFER_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "projectRuleTemplateOffer",
    &RULE_TEMPLATE_OFFER,
    RULE_TEMPLATE_OFFER_INPUTS,
);

const REPEAT_PRIMARY_ATTACHMENT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/repeat_primary_attachment.rs",
    positive: "repeat_primary_attachment::primary_replay_never_publishes_existing_config",
    negative: "repeat_primary_attachment::primary_replay_can_overwrite_existing_config",
    assertion: "assert(published)",
};

pub(super) const REPEAT_PRIMARY_ATTACHMENT_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "repeatPrimaryAttachment",
    &REPEAT_PRIMARY_ATTACHMENT,
    &[
        "crates/cockpit-repository/src/repository_facade/repository_attachment.rs",
        "crates/cockpit-repository/src/repository_facade/repository_attachment/repeat_attachment_rule.rs",
        "crates/cockpit-cli/src/repository_setup.rs",
        "crates/cockpit-cli/tests/observe.rs",
    ],
);

pub(super) const COMMITTED_WORKFLOW_RUSTUP_SELECTOR: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/workflow_rustup_selector.rs",
    positive: "workflow_rustup_selector::explicit_selector_needs_exact_committed_authority",
    negative: "workflow_rustup_selector::checked_setup_cannot_authorize_a_conflicting_effective_selector",
    assertion: "assert(workflow_rustup_selector_allowed!(true, true, false))",
};
pub(super) const COMMITTED_WORKFLOW_RUSTUP_SELECTOR_INPUTS: &[&str] = &[
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
    "crates/cockpit-cli/src/first_party_script_policy.rs",
    "crates/cockpit-cli/tests/first_party_source_policy.rs",
    "crates/cockpit-verification/src/workflow_structure.rs",
    "crates/cockpit-verification/src/workflow_structure/rustup_selector_rule.rs",
    "rust-toolchain.toml",
];

pub(super) const RELEASE_RECEIPT_CUSTODY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/release_receipt_custody.rs",
    positive: "release_receipt_custody::release_route_identity_and_full_inventory",
    negative: "release_receipt_custody::same_revision_full_ordinary_ci_route_cannot_satisfy_release",
    assertion: "assert(failure is None)",
};

pub(super) const RELEASE_RECEIPT_CUSTODY_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/gate_plan.rs",
    "crates/cockpit-verification/src/gate_plan/receipt_digest_rule.rs",
    "crates/cockpit-verification/src/gate_wire_schema.rs",
    "crates/cockpit-cli/src/repository_gate_inventory.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/release_receipt_custody.rs",
    "crates/cockpit-cli/src/release_plan_resolution.rs",
    "crates/cockpit-cli/src/native_governance_integrity.rs",
    "crates/cockpit-cli/tests/formal/release_receipt_custody.rs",
    ".github/workflows/release.yml",
    "tests/ci/repository_gate_manifest.json",
    "crates/cockpit-cli/src/release_plan_resolution/source_provider.rs",
    "crates/cockpit-cli/src/release_plan_resolution/source_provider/release_branch.rs",
    "crates/cockpit-protocol/src/source_release.rs",
    "crates/cockpit-protocol/src/release_plan.rs",
    "crates/cockpit-cli/src/release_native_applicability.rs",
    "crates/cockpit-cli/src/release_native_join.rs",
    "crates/cockpit-cli/src/local_repository_gates/release_session.rs",
    "crates/cockpit-cli/src/local_repository_gates/release_session/admission.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/cargo_test_evidence.rs",
    "crates/cockpit-cli/src/workspace_package_runner.rs",
    "crates/cockpit-cli/src/workspace_package_runner/progress.rs",
    "crates/cockpit-cli/src/repository_gate_report.rs",
    "tests/ci/gate-plan-artifact/src/release_preflight.rs",
    "tests/ci/gate-plan-artifact/tests/release_branch_source.rs",
    "tests/ci/repository-prechecks/src/release_input.rs",
    "tests/ci/repository-prechecks/tests/release_branch_input.rs",
];

pub(super) const RELEASE_VERSION_ROUTE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/release_version_route.rs",
    positive: "release_version_route::requires_ordered_version_steps",
    negative: "release_version_route::missing_or_late_version_step_cannot_pass",
    assertion: "assert(valid)",
};

pub(super) const RELEASE_VERSION_ROUTE_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/bin/cockpit-release/main.rs",
    "crates/cockpit-verification/src/workflow_structure/release_version_route/tests.rs",
    ".github/workflows/release.yml",
    "crates/cockpit-cli/src/repository_precheck.rs",
    "crates/cockpit-cli/src/repository_precheck/revision_diagnostics.rs",
    "crates/cockpit-cli/src/bin/cockpit-release/workflow_version_policy/full_source_policy.rs",
    "crates/cockpit-cli/tests/version_consistency.rs",
    "crates/cockpit-release/src/version_consistency.rs",
    "crates/cockpit-verification/src/workflow_structure.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines.rs",
    "crates/cockpit-verification/src/workflow_structure/release_manifest_wire.rs",
    "crates/cockpit-verification/src/workflow_structure/release_manifest_wire/staged_driver.rs",
    "crates/cockpit-verification/src/workflow_structure/release_manifest_wire/staged_driver/tests.rs",
    "crates/cockpit-verification/src/workflow_structure/release_version_route/parallel_jobs.rs",
    "crates/cockpit-cli/src/bin/cockpit-release/workflow_version_policy/job_sources.rs",
    "crates/cockpit-cli/tests/support/adopter_workflow.rs",
    "tests/ci/gate-plan-artifact/src/staged_driver_identity.rs",
    "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
    "crates/cockpit-release/src/lower_hex.rs",
    "tests/ci/release-platform-profile.json",
    "crates/cockpit-verification/src/workflow_structure/release_version_route.rs",
    "crates/cockpit-verification/tests/formal/release_version_route.rs",
    "tests/ci/gate-plan-artifact/src/stage_release_source.rs",
    "tests/ci/gate-plan-artifact/src/release_close.rs",
    "tests/ci/gate-plan-artifact/src/release_close/public.rs",
    "crates/cockpit-verification/src/workflow_structure/release_version_route/order.rs",
    "crates/cockpit-verification/src/workflow_structure/independent_release_native.rs",
    "crates/cockpit-verification/src/workflow_structure/hci_formal_wiring.rs",
    "crates/cockpit-verification/src/workflow_structure/release_close_writer.rs",
    "crates/cockpit-verification/src/workflow_structure/deadlines/release_job_envelopes.rs",
    "crates/cockpit-verification/src/workflow_structure/execution_inventory.rs",
    "tests/ci/workflow-execution-inventory.json",
    "crates/cockpit-cli/src/bin/cockpit-release/ci_aggregate.rs",
    "tests/ci/gate-plan-artifact/src/release_handoff.rs",
    "tests/ci/gate-plan-artifact/src/late_release_tag.rs",
    "crates/cockpit-cli/src/bin/cockpit-release/workflow_version_policy/prerelease_requirements.rs",
    "crates/cockpit-cli/src/bin/cockpit-release/workflow_version_policy/release_gate_regression.rs",
];

const LINUX_QUALITY_FANOUT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/linux_quality_fanout.rs",
    positive: "linux_quality_fanout::match_each_lane",
    negative: "linux_quality_fanout::mismatched_workspace_leaves_quality_unverified",
    assertion: "assert(matched)",
};

pub(super) const LINUX_QUALITY_FANOUT_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "linuxQualityFanout",
    &LINUX_QUALITY_FANOUT,
    &[
        ".github/workflows/ci.yml",
        "crates/cockpit-cli/src/ci_quality_route.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_owner.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_parent.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted/linux_fanout_rule.rs",
        "crates/cockpit-cli/tests/formal/linux_quality_fanout.rs",
        "crates/cockpit-cli/tests/hosted_quality_summary.rs",
        "crates/cockpit-verification/src/workflow_structure.rs",
        "crates/cockpit-verification/src/workflow_structure/linux_quality_fanout.rs",
    ],
);

const ORDINARY_PREFIX_DIAGNOSTIC: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/ordinary_prefix_failure_diagnostic.rs",
    positive: "ordinary_prefix_failure_diagnostic::prefix_failure_requires_confirmed_and_unambiguous_evidence",
    negative: "ordinary_prefix_failure_diagnostic::absent_execution_evidence_cannot_be_a_gate_failure",
    assertion: "assert(kind == 1)",
};

pub(super) const ORDINARY_MAIN_TERMINAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/ordinary_prefix_failure_diagnostic.rs",
    positive: "ordinary_prefix_failure_diagnostic::main_failure_requires_exact_incomplete_terminal",
    negative: "ordinary_prefix_failure_diagnostic::a_foreign_main_failure_cannot_be_reported",
    assertion: "assert(accepted)",
};

pub(super) const ORDINARY_PREFIX_DIAGNOSTIC_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "ordinaryPrefixFailureDiagnostic",
    &ORDINARY_PREFIX_DIAGNOSTIC,
    &[
        "crates/cockpit-cli/src/local_repository_gates/ordinary_diagnostics.rs",
        "crates/cockpit-cli/src/local_repository_gates/ordinary_prefix_failure_rule.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_parent.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_owner.rs",
        "crates/cockpit-cli/tests/formal/ordinary_prefix_failure_diagnostic.rs",
    ],
);

pub(super) const MANAGED_SUMMARY_WRITE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_summary_write.rs",
    positive: "managed_summary_write::managed_summary_write_requires_current_custody_and_exact_predecessor",
    negative: "managed_summary_write::denied_or_divergent_summary_can_be_replaced",
    assertion: "assert(unauthorized || divergent)",
};
pub(super) const MANAGED_SUMMARY_WRITE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/governance_controls/managed_summary_write_rule.rs",
    "crates/cockpit-repository/src/action_admission.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-cli/tests/managed_controls_write.rs",
];
pub(super) const MANAGED_SUMMARY_WRITE_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "managedSummaryWrite",
    &MANAGED_SUMMARY_WRITE,
    MANAGED_SUMMARY_WRITE_INPUTS,
);

const AUDIT_FILE_EXPORT_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/audit_file_export_admission.rs",
    positive: "audit_file_export_admission::only_explicit_console_inspection_may_emit_the_report",
    negative: "audit_file_export_admission::refused_file_export_cannot_fall_back_to_stdout",
    assertion: "assert(emitted)",
};

const AUDIT_FILE_EXPORT_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/audit_file_export_rule.rs",
    "crates/cockpit-cli/tests/formal/audit_file_export_admission.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/audit_query.rs",
    "crates/cockpit-interface/src/interface_description.rs",
];

pub(super) const AUDIT_FILE_EXPORT_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "auditFileExportAdmission",
    &AUDIT_FILE_EXPORT_ADMISSION,
    AUDIT_FILE_EXPORT_INPUTS,
);

const OBJECT_EXECUTION_DECISION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/object_execution.rs",
    positive: "object_execution::only_managed_current_protected_paths_reach_binding_check",
    negative: "object_execution::reference_or_stale_rule_cannot_authorize_a_protected_execution",
    assertion: "assert(admitted)",
};
pub(in super::super) const OBJECT_RULE_READBACK: ProofRegistration = ProofRegistration {
    path: OBJECT_EXECUTION_DECISION.path,
    positive: "object_execution::effective_rule_readback_requires_exact_current_evidence",
    negative: "object_execution::stale_or_unverified_readback_cannot_clear_project_restriction",
    assertion: "assert(admits)",
};
pub(super) const OBJECT_EXECUTION_DECISION_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "objectExecutionDecision",
    &OBJECT_EXECUTION_DECISION,
    &[
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "crates/cockpit-core/tests/formal_support/object_selector_model.rs",
        "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "crates/cockpit-core/src/governance/project_rule_draft.rs",
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "crates/cockpit-core/src/governance/governance_rule_change.rs",
        "crates/cockpit-core/src/governance/object_execution.rs",
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "crates/cockpit-core/src/governance.rs",
        "crates/cockpit-core/src/governance/governance_assurance.rs",
        "crates/cockpit-core/tests/object_execution.rs",
    ],
);

const MANAGED_OBJECT_EFFECT_LIFECYCLE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/managed_object_effect_lifecycle.rs",
    positive: "managed_object_effect_lifecycle::original_attempt_never_replays_and_exact_terminal_is_preserved",
    negative: "managed_object_effect_lifecycle::reopen_cannot_invoke_or_rewrite_terminal",
    assertion: "assert(matches!(unresolved, ObjectEffectStep::Invoke) ||",
};
pub(super) const MANAGED_OBJECT_EFFECT_LIFECYCLE_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "managedObjectEffectLifecycle",
    &MANAGED_OBJECT_EFFECT_LIFECYCLE,
    &[
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/object_effect_lifecycle_rule.rs",
        "crates/cockpit-repository/src/managed_git_effect_audit.rs",
        "crates/cockpit-repository/src/managed_git_effect_audit/object_terminal.rs",
        "crates/cockpit-repository/tests/managed_project_effect.rs",
        "crates/cockpit-repository/tests/support/object_effect_enrollment_fixture.rs",
        "crates/cockpit-core/src/governance/object_execution.rs",
    ],
);

const HOSTED_AGENT_ATTACHMENT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/hosted_agent_attachment.rs",
    positive: "hosted_agent_attachment::only_a_matching_observed_attachment_enables_agent_mount",
    negative: "hosted_agent_attachment::a_path_or_config_label_alone_cannot_enable_a_hosted_agent_mount",
    assertion: "assert(mount.is_some())",
};
pub(super) const HOSTED_AGENT_ATTACHMENT_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "hostedAgentAttachment",
    &HOSTED_AGENT_ATTACHMENT,
    &[
        "crates/cockpit-repository/src/lib.rs",
        "crates/cockpit-repository/src/repository_facade/repository_attachment.rs",
        "crates/cockpit-repository/src/repository_facade/repository_attachment/hosted_attachment_rule.rs",
        "crates/cockpit-mcp/src/hosted_object_tool.rs",
        "crates/cockpit-mcp/tests/hosted_object_tool.rs",
    ],
);

const SYNCED_OBJECT_POLICY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/synced_object_policy.rs",
    positive: "synced_object_policy::synchronized_rule_never_falls_back_to_local",
    negative: "synced_object_policy::local_rule_or_wrong_endpoint_cannot_mint_a_sync",
    assertion: "assert(local_only.is_some() || wrong_endpoint.is_some())",
};
pub(super) const SYNCED_OBJECT_POLICY_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "syncedObjectPolicy",
    &SYNCED_OBJECT_POLICY,
    &[
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "crates/cockpit-core/src/governance/governance_rule_change.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session.rs",
        "crates/cockpit-repository/tests/contract_scope_policy.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/contract_scope_policy.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "crates/cockpit-repository/tests/managed_project_effect.rs",
        "crates/cockpit-core/src/governance/object_execution.rs",
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
    ],
);

const OBJECT_SCOPE_POLICY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/object_scope_policy.rs",
    positive: "object_scope_policy::scope_cannot_override_builtin_or_project_rules",
    negative: "object_scope_policy::matching_project_deny_cannot_be_planned_or_preflighted",
    assertion: "assert(matches!(planned, ScopeRuleDecision::Compatible)",
};
pub(super) const OBJECT_SCOPE_POLICY_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "objectScopePolicy",
    &OBJECT_SCOPE_POLICY,
    &[
        "crates/cockpit-core/tests/formal_support/object_selector_model.rs",
        "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_cases.rs",
        "crates/cockpit-core/tests/object_execution.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "crates/cockpit-git/src/remote_branch_file.rs",
        "crates/cockpit-git/src/remote_ref_observation.rs",
        "crates/cockpit-core/src/governance/project_rule_draft.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "crates/cockpit-repository/src/repository_facade/repository_attachment.rs",
        "crates/cockpit-repository/src/repository_facade/repository_attachment/hosted_attachment_rule.rs",
        "crates/cockpit-core/src/governance/object_execution.rs",
        "crates/cockpit-core/src/governance/object_execution/scope_rule.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/contract_scope_policy.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session.rs",
        "crates/cockpit-repository/src/contract_amendment.rs",
        "crates/cockpit-repository/src/lifecycle/preflight.rs",
        "crates/cockpit-repository/src/lifecycle/start.rs",
        "crates/cockpit-repository/src/lifecycle/successor.rs",
        "crates/cockpit-repository/tests/contract_scope_policy.rs",
    ],
);

pub(super) const PIPE_DEADLINE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-git/tests/formal/terminal_pipe_deadline.rs",
    positive: "terminal_pipe_deadline::acceptance_requires_every_terminal_fact",
    negative: "terminal_pipe_deadline::late_or_missing_stream_can_succeed_after_disconnect",
    assertion: "assert(late_stdout || late_stderr)",
};
pub(super) const PIPE_DEADLINE_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/bounded_process.rs",
    "crates/cockpit-git/src/bounded_process/terminal_pipe_deadline_rule.rs",
    "crates/cockpit-git/src/bounded_process/terminal_pipe_deadline_tests.rs",
];

pub(super) const LOCAL_CACHE_LEASE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/local_cache_lease.rs",
    positive: "local_cache_lease::cache_lease_transition_requires_confirmed_evidence",
    negative: "local_cache_lease::unconfirmed_or_incomplete_cache_can_be_returned_reused_retired_or_cleaned",
    assertion: "assert(bypass)",
};
pub(super) const LOCAL_CACHE_LEASE_INPUTS: &[&str] = &[
    "tests/ci/local-cache-closeout/darwin.rs",
    "tests/ci/local-cache-closeout/darwin_tests.rs",
    "tests/ci/local-cache-closeout/lease_rule.rs",
    "tests/ci/local-cache-closeout/main.rs",
    "tests/ci/local-cache-closeout/native_child.rs",
    "tests/ci/local-cache-closeout/native_fixture.rs",
    "crates/cockpit-cli/tests/local_cache_closeout.rs",
];

const GATE_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/gate_admission.rs",
    positive: "gate_admission::only_an_accepted_unique_witness_of_a_real_fact_is_admitted",
    negative: "gate_admission::a_constructed_input_cannot_justify_a_gate",
    assertion: "assert(allowed)",
};
pub(super) const GATE_ADMISSION_ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "gateAdmission",
    &GATE_ADMISSION,
    &[
        "crates/cockpit-verification/src/gate_admission.rs",
        "crates/cockpit-verification/src/gate_admission/rule.rs",
    ],
);

pub(super) const TEST_FINDING_PLAN_IDENTITY_REPOSITORY_ID_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::repository_id_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_repository_id()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_WORK_ITEM_ID_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::work_item_id_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_work_item_id()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_CONTRACT_DIGEST_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::contract_digest_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_contract_digest()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_BASE_REVISION_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::base_revision_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_base_revision()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_CANDIDATE_HEAD_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::candidate_head_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_candidate_head()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_SOURCE_DIGEST_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::source_digest_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_source_digest()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_DIFF_DIGEST_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::diff_digest_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_diff_digest()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_SCANNER_DIGEST_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::scanner_digest_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_scanner_digest()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_FINDINGS_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::findings_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_findings()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_INELIGIBLE_PATHS_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::ineligible_paths_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_ineligible_paths()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_FINDING_LENGTH_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::finding_length_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_finding_length()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_FINDING_PATH_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::finding_path_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_finding_path()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_FINDING_CODE_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::finding_code_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_finding_code()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_FINDING_DIGEST_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::finding_digest_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_finding_digest()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_INELIGIBLE_LENGTH_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::ineligible_length_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_ineligible_length()))",
    };

pub(super) const TEST_FINDING_PLAN_IDENTITY_INELIGIBLE_CONTENT_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: super::test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
        positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
        negative: "test_finding_plan_identity::ineligible_content_substitution_cannot_equal",
        assertion: "assert(exact_plan(base(),changed_ineligible_content()))",
    };

pub(super) const FROZEN_NODE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::another_node_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_PROGRAM_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::substituted_program_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_ARGV_ORDER_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::reordered_argv_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_REQUEST_METADATA_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::different_timeout_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_RUNTIME_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::another_runtime_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_CALLER_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::another_caller_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_MISSING_CALLER_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::missing_caller_cannot_borrow_present_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_PLAN_ONLY_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::plan_only_cannot_mint_execution_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_MISSING_NODE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::missing_node_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_CONTRACT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::changed_canonical_contract_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const FROZEN_RAW_CONTRACT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::changed_raw_contract_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

pub(super) const INVENTORY_EMPTY_REQUEST_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::empty_request_set_is_admitted",
    assertion: "assert(inventory_admitted(0, 0, 0, true))",
};

pub(super) const INVENTORY_PARTIAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::partial_declared_inventory_is_admitted",
    assertion: "assert(inventory_admitted(2, 1, 2, true))",
};

pub(super) const INVENTORY_DUPLICATE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::duplicate_declared_nodes_are_admitted",
    assertion: "assert(inventory_admitted(2, 2, 1, true))",
};

pub(super) const INVENTORY_MISMATCH_NEGATIVE: ProofRegistration = ProofRegistration {
    path: super::declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::substituted_declared_command_is_admitted",
    assertion: "assert(inventory_admitted(1, 1, 1, false))",
};
