use super::ProofRegistration;

pub(super) const TEST_FINDING_PLAN_IDENTITY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/test_finding_plan_identity.rs",
    positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
    negative: "test_finding_plan_identity::schema_version_substitution_cannot_equal",
    assertion: "assert(exact_plan(base(),changed_schema_version()))",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/test_finding_review.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-repository/tests/support/test_finding_plan_identity_fields.rs",
    "crates/cockpit-repository/tests/test_finding_plan_identity.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "testFindingPlanIdentity",
    &TEST_FINDING_PLAN_IDENTITY,
    INPUTS,
);
