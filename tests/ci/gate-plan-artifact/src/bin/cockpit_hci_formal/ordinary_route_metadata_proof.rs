use super::ProofRegistration;

pub(super) const ORDINARY_ROUTE_METADATA: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_route_metadata_custody.rs",
    positive: "ordinary_route_metadata_custody::exact_local_context",
    negative: "ordinary_route_metadata_custody::foreign_runner_cannot_match",
    assertion: "assert(allowed)",
};
const INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
    "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
    "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
    "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/execution_context.rs",
    "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
    "crates/cockpit-repository/src/repository_facade/verification_route.rs",
    "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
    "crates/cockpit-repository/src/verification_input_observation.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
    "crates/cockpit-protocol/src/verification_environment_prefix.rs",
    "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
    "crates/cockpit-repository/src/lifecycle/local_node.rs",
    "crates/cockpit-verification/src/execution/receipt.rs",
    "crates/cockpit-verification/src/execution/policy_planning.rs",
    "crates/cockpit-evidence/src/lib.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-cli/tests/declared_success_fixture.rs",
];
pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "ordinaryRouteMetadataCustody",
    &ORDINARY_ROUTE_METADATA,
    INPUTS,
);
