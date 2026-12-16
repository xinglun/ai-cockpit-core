use crate::ProofRegistration;

pub(super) const COMPOSITION_REGISTERED_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_registered_scope.rs",
    positive: "composition_registered_scope::current_composition_has_exact_known_generation_scope",
    negative: "composition_registered_scope::obsolete_participant_generation_is_not_current",
    assertion: "assert(registered_composition_scope_is_current!(true, true, false))",
};

pub(super) const COMPOSITION_REGISTERED_SCOPE_UNBOUND: ProofRegistration = ProofRegistration {
    path: COMPOSITION_REGISTERED_SCOPE.path,
    positive: COMPOSITION_REGISTERED_SCOPE.positive,
    negative: "composition_registered_scope::old_unbound_scope_is_not_current",
    assertion: "assert(registered_composition_scope_is_current!(false, true, true))",
};

pub(super) const COMPOSITION_REGISTERED_SCOPE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/composition_registered_scope.rs",
    "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-verification/src/composition/model.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-cli/examples/coordination_worktree_processes/acceptance.rs",
    "crates/cockpit-verification/tests/composition.rs",
    "crates/cockpit-verification/src/composition/process_observation.rs",
];

pub(crate) const COMPOSITION_SCOPE_CUSTODY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_scope_custody.rs",
    positive: "composition_scope_custody::covered_scope_cannot_skip_live_or_unproven_owner",
    negative: "composition_scope_custody::absent_owner_releases_an_armed_scope_without_exact_stop",
    assertion: "assert(decision.0)",
};
pub(crate) const COMPOSITION_SCOPE_CUSTODY_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
    "crates/cockpit-repository/src/resource_claim_rule.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/composition_scope_store.rs",
    "crates/cockpit-repository/src/composition_scope_store/tests.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
    "crates/cockpit-repository/tests/collaboration_admission.rs",
];


pub(crate) const COMPOSITION_SCOPE_HANDOFF: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_scope_handoff.rs",
    positive: "composition_scope_handoff::waiting_and_human_review_never_replace_stop_evidence",
    negative: "composition_scope_handoff::active_owner_should_not_require_a_human_handoff",
    assertion: "assert(status.0)",
};
pub(crate) const COMPOSITION_SCOPE_HANDOFF_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/dispatch/collaboration.rs",
    "crates/cockpit-cli/tests/collaboration_outcome_parity.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix/parallel_handoff.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/composition_egress.rs",
    "crates/cockpit-repository/src/composition_scope_store.rs",
    "crates/cockpit-repository/src/composition_scope_store/tests.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/resource_claim_rule.rs",
    "crates/cockpit-repository/tests/formal/composition_scope_handoff.rs",
    "crates/cockpit-verification/src/bin/projection_boundary/reviewed_module_sources.rs",
    "crates/cockpit-verification/src/composition.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
];

pub(super) const COMPOSITION_TARGET_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_target_observation.rs",
    positive: "composition_target_observation::only_known_matching_target_can_authorize",
    negative: "composition_target_observation::unknown_target_cannot_authorize_even_with_a_prior_match",
    assertion: "assert(target_allows_start!(false, true))",
};

pub(super) const COMPOSITION_TARGET_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-git/src/bounded_process.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/collaboration/composition_target_observation.rs",
    "crates/cockpit-repository/src/collaboration/composition_target_observation/rule.rs",
    "crates/cockpit-repository/src/collaboration/outcome_publication_tests.rs",
];
