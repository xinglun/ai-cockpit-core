use super::ProofRegistration;

const WORK_ITEM_INTAKE_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/work_item_intake_admission.rs",
    positive: "work_item_intake_admission::classify_only_exact_typed_repository_or_proved_capability",
    negative: "work_item_intake_admission::untyped_or_unproved_intake_cannot_be_reported_as_admitted",
    assertion: "assert(untyped == 1 || unknown == 1 || unsupported == 1)",
};

const WORK_ITEM_INTAKE_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/tests/project_governance.rs",
    "crates/cockpit-core/src/governance.rs",
    "crates/cockpit-interface/src/mcp_input/work_item_start.rs",
    "crates/cockpit-protocol/src/work_item_deliverable.rs",
    "crates/cockpit-repository/src/project_governance.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_intake.rs",
    "crates/cockpit-core/src/governance/work_item_intake_rule.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-repository/src/lifecycle/start.rs",
    "crates/cockpit-cli/tests/v5_intake.rs",
];

pub(super) const ENTRY: (&str, &ProofRegistration, &[&str]) = (
    "workItemIntakeAdmission",
    &WORK_ITEM_INTAKE_ADMISSION,
    WORK_ITEM_INTAKE_ADMISSION_INPUTS,
);
