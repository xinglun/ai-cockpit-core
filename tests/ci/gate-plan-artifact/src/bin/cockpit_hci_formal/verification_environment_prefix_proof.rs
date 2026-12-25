use super::ProofRegistration;

pub(super) const VERIFICATION_ENVIRONMENT_PREFIX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-protocol/tests/formal/verification_environment_prefix.rs",
    positive: "verification_environment_prefix::environment_prefixed_target_index",
    negative: "verification_environment_prefix::environment_prefix_rejects_zero_assignment",
    assertion: "assert(result.is_some())",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix.rs",
    "crates/cockpit-repository/src/verification_input_observation.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "verificationEnvironmentPrefix",
    &VERIFICATION_ENVIRONMENT_PREFIX,
    INPUTS,
);
