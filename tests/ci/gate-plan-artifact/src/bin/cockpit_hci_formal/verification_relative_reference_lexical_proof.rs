use super::ProofRegistration;

pub(super) const VERIFICATION_RELATIVE_REFERENCE_LEXICAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_relative_reference_lexical.rs",
    positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
    negative: "verification_relative_reference_lexical::ordinary_reference_rejects_empty",
    assertion: "assert(accepted)",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/verification_input_observation.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix.rs",
    "crates/cockpit-repository/src/verification_input_observation_compare.rs",
    "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "verificationRelativeReferenceLexical",
    &VERIFICATION_RELATIVE_REFERENCE_LEXICAL,
    INPUTS,
);
