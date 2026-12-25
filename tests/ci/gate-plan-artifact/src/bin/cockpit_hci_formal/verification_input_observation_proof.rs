use super::ProofRegistration;

pub(super) const VERIFICATION_INPUT_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_input_observation.rs",
    positive: "verification_input_observation::a_b_restore_receipts",
    negative: "verification_input_observation::false_same_bytes",
    assertion: "assert(!changed)",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/verification_input_observation.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix.rs",
    "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
    "crates/cockpit-repository/src/verification_input_observation_compare.rs",
    "crates/cockpit-repository/src/verification_input_observation_rule.rs",
    "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
    "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
    "crates/cockpit-repository/src/lifecycle/local_node.rs",
    "crates/cockpit-verification/src/execution/receipt.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-cli/tests/declared_success_fixture.rs",
    "crates/cockpit-cli/tests/verify.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "verificationInputObservation",
    &VERIFICATION_INPUT_OBSERVATION,
    INPUTS,
);
