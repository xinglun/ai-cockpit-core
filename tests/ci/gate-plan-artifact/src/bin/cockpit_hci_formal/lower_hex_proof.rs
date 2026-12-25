use super::ProofRegistration;

pub(super) const LOWER_HEX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/lower_hex_syntax.rs",
    positive: "lower_hex_syntax::has_width_bytes",
    negative: "lower_hex_syntax::reject_wrong_width",
    assertion: "assert(ok)",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-core/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex_rule.rs",
    "crates/cockpit-core/tests/domain_types.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) =
    ("lowerHexSyntax", &LOWER_HEX, INPUTS);
