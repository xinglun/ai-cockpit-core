use super::ProofRegistration;

pub(super) const DECLARED_VERIFICATION_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/declared_verification_binding.rs",
    positive: "declared_verification_binding::exact_declared_execution_binding",
    negative: "declared_verification_binding::another_work_item_cannot_borrow_permit",
    assertion: "assert(admitted(b))",
};

const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
    "crates/cockpit-repository/src/verification_use_case/declared_verification_binding_rule.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
    "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-cli/tests/declared_success_fixture.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/local_node.rs",
    "crates/cockpit-repository/src/verification_input_observation.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix.rs",
    "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
    "crates/cockpit-verification/src/execution/receipt.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-cli/tests/verify.rs",
    "crates/cockpit-verification/tests/diagnostic_summary.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "declaredVerificationBinding",
    &DECLARED_VERIFICATION_BINDING,
    INPUTS,
);
