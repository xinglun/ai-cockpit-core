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
    "crates/cockpit-verification/src/bin/projection_boundary/reviewed_module_sources.rs",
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
    "crates/cockpit-git/src/topology_path_pair.rs",
    "crates/cockpit-git/src/topology_path_pair_rule.rs",
    "crates/cockpit-git/src/topology_path_pair/tests.rs",
    "crates/cockpit-git/src/bounded_process.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/collaboration/composition_target_observation.rs",
    "crates/cockpit-repository/src/collaboration/composition_target_observation/rule.rs",
    "crates/cockpit-repository/src/collaboration/outcome_publication_tests.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted/release_tests_source/paired_coordination.rs",
    "crates/cockpit-cli/src/repository_gate_report/diagnostic.rs",
    "crates/cockpit-cli/src/cross_wi_acceptance.rs",
];

pub(super) const TOPOLOGY_PAIR_COMPLETION: ProofRegistration = ProofRegistration {
    path: COMPOSITION_TARGET_OBSERVATION.path,
    positive: "composition_target_observation::topology_pair_uses_only_a_complete_current_capture",
    negative: "composition_target_observation::unknown_or_failed_capture_cannot_retry",
    assertion: "assert(route == 2)",
};

pub(super) const TOPOLOGY_PAIR_EXPIRY: ProofRegistration = ProofRegistration {
    path: COMPOSITION_TARGET_OBSERVATION.path,
    positive: "composition_target_observation::topology_pair_uses_only_a_complete_current_capture",
    negative: "composition_target_observation::expired_complete_pair_cannot_be_adopted",
    assertion: "assert(route == 1)",
};

pub(super) const TOPOLOGY_PAIR_ROOT_CONFLICT: ProofRegistration = ProofRegistration {
    path: COMPOSITION_TARGET_OBSERVATION.path,
    positive: "composition_target_observation::topology_pair_uses_only_a_complete_current_capture",
    negative: "composition_target_observation::contradictory_root_cannot_retry_legacy",
    assertion: "assert(route == 2)",
};

pub(super) const COMPOSITION_ADMISSION_SNAPSHOT: ProofRegistration = ProofRegistration {
    path: COMPOSITION_REGISTERED_SCOPE.path,
    positive: "composition_registered_scope::current_composition_admission_uses_one_exact_current_registration",
    negative: "composition_registered_scope::changed_consumed_declaration_is_not_current",
    assertion: "assert(admitted)",
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ADDITIONAL_NEGATIVES, Route, selected_proofs};

    #[test]
    fn topology_pair_source_selects_existing_shared_proof_with_both_new_negatives() {
        for path in [
            "crates/cockpit-git/src/topology_path_pair.rs",
            "crates/cockpit-git/src/topology_path_pair_rule.rs",
            "crates/cockpit-git/src/topology_path_pair/tests.rs",
        ] {
            assert!(COMPOSITION_TARGET_OBSERVATION_INPUTS.contains(&path));
            assert!(crate::BOUND_FILES.contains(&path));
        }
        let paths = ["crates/cockpit-git/src/topology_path_pair_rule.rs".into()];
        let selected = selected_proofs(Route::Quality, Some(&paths));
        let original = selected
            .iter()
            .find_map(|(name, proof)| (*name == "compositionTargetObservation").then_some(*proof))
            .expect("pair-only source must select the existing shared proof root");
        assert_eq!(original.negative, COMPOSITION_TARGET_OBSERVATION.negative);
        for required in [
            &TOPOLOGY_PAIR_COMPLETION,
            &TOPOLOGY_PAIR_EXPIRY,
            &TOPOLOGY_PAIR_ROOT_CONFLICT,
        ] {
            assert!(ADDITIONAL_NEGATIVES.iter().any(|(_, _, proof)| {
                proof.path == original.path
                    && proof.negative == required.negative
                    && proof.positive == required.positive
                    && proof.assertion == required.assertion
            }));
        }
        assert!(
            selected_proofs(Route::Release, Some(&[]))
                .iter()
                .any(|(name, _)| *name == "compositionTargetObservation")
        );
    }

    #[test]
    fn composition_admission_snapshot_is_selected_with_its_exact_negative() {
        let paths = [COMPOSITION_ADMISSION_SNAPSHOT.path.into()];
        let selected = selected_proofs(Route::Quality, Some(&paths));
        let proof = selected
            .iter()
            .find_map(|(name, proof)| (*name == "compositionRegisteredScope").then_some(*proof))
            .expect("changed proof source selects the new composition snapshot obligation");
        assert_eq!(proof.positive, COMPOSITION_REGISTERED_SCOPE.positive);
        assert!(
            selected_proofs(Route::Release, Some(&[]))
                .iter()
                .any(|(name, _)| *name == "compositionRegisteredScope")
        );
        let entry = ADDITIONAL_NEGATIVES
            .iter()
            .find(|(cfg, _, _)| *cfg == "cockpit_verus_negative_composition_admission_snapshot")
            .expect("the negative is invoked under its own cfg");
        assert_eq!(entry.2.path, proof.path);
        assert_eq!(entry.2.positive, COMPOSITION_ADMISSION_SNAPSHOT.positive);
        assert_eq!(entry.2.negative, COMPOSITION_ADMISSION_SNAPSHOT.negative);
        assert_eq!(entry.2.assertion, "assert(admitted)");
    }
}
