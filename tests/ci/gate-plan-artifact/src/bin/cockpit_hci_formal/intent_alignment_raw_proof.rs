use super::ProofRegistration;

pub(super) const INTENT_ALIGNMENT_RAW: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/intent_alignment_raw_record.rs",
    positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
    negative: "intent_alignment_raw_record::intent_raw_counterexample_missing_evidence",
    assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/intent_alignment_control_rule.rs",
    "crates/cockpit-repository/src/intent_alignment_raw_rule.rs",
    "crates/cockpit-repository/src/intent_alignment_raw.rs",
    "crates/cockpit-repository/tests/common/intent_alignment_scalar_model.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "intentAlignmentRaw",
    &INTENT_ALIGNMENT_RAW,
    INPUTS,
);
