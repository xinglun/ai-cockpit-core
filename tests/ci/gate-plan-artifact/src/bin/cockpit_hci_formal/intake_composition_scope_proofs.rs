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
];
