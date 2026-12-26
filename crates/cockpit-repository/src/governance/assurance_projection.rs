use cockpit_core::governance::governance_assurance::{Assurance, Effect, HostEvidence};
use serde::Serialize;

use super::managed_git_effect::ProtectedActionNotice;

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum AssuranceLabel {
    Enforced,
    Detection,
    Unsupported,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GovernanceAssuranceProjection {
    assurance: AssuranceLabel,
    project_rules_can_be_enabled: bool,
    protected_action: Option<ProtectedActionNotice>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum OperationLabel {
    ReadProtected,
    Write,
    Export,
    Publish,
    Delete,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceStatus {
    Unverified,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationAssuranceRow {
    operation: OperationLabel,
    assurance: AssuranceLabel,
    evidence_status: EvidenceStatus,
    evidence_basis: Option<String>,
    last_verified_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationAssuranceProjection {
    schema_version: u8,
    operations: [OperationAssuranceRow; 5],
}

/// What one product entry guarantees. It holds for calls through that entry
/// only and never describes the host or the remote around it.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedEntryAssurance {
    pub operation: &'static str,
    pub command: &'static str,
    pub mcp_tool: &'static str,
    pub managed_entry: &'static str,
    pub other_remote_access: &'static str,
    pub approval: &'static str,
    pub independent_approval_verified: bool,
}

const fn git_entry(command: &'static str, mcp_tool: &'static str) -> ManagedEntryAssurance {
    ManagedEntryAssurance {
        operation: "publish",
        command,
        mcp_tool,
        managed_entry: "checked_at_push",
        other_remote_access: "not_controlled",
        approval: "self_declared",
        independent_approval_verified: false,
    }
}

pub const BRANCH_PUBLICATION_ENTRY: ManagedEntryAssurance =
    git_entry("work-item publish-branch", "work_item_publish_branch");
const RULE_SUBMISSION_ENTRY: ManagedEntryAssurance =
    git_entry("submit-project-rule", "project_rule_submit");

pub fn managed_entry_assurance() -> [ManagedEntryAssurance; 2] {
    [BRANCH_PUBLICATION_ENTRY, RULE_SUBMISSION_ENTRY]
}

pub fn observed_operation_assurance() -> OperationAssuranceProjection {
    let evidence = HostEvidence::Unverified;
    let operations = [
        (OperationLabel::ReadProtected, Effect::ReadProtected),
        (OperationLabel::Write, Effect::Write),
        (OperationLabel::Export, Effect::Export),
        (OperationLabel::Publish, Effect::Publish),
        (OperationLabel::Delete, Effect::Delete),
    ]
    .map(|(operation, effect)| OperationAssuranceRow {
        operation,
        assurance: assurance_label(effect.assess(evidence).assurance()),
        evidence_status: EvidenceStatus::Unverified,
        evidence_basis: None,
        last_verified_at: None,
    });
    OperationAssuranceProjection {
        schema_version: 1,
        operations,
    }
}

fn assurance_label(assurance: Assurance) -> AssuranceLabel {
    match assurance {
        Assurance::Enforced => AssuranceLabel::Enforced,
        Assurance::Detection => AssuranceLabel::Detection,
        Assurance::Unsupported => AssuranceLabel::Unsupported,
    }
}

pub fn observed_governance_assurance() -> GovernanceAssuranceProjection {
    project_assurance(HostEvidence::Unverified)
}

fn project_assurance(evidence: HostEvidence) -> GovernanceAssuranceProjection {
    let effect = Effect::Publish;
    GovernanceAssuranceProjection {
        assurance: assurance_label(effect.assess(evidence).assurance()),
        project_rules_can_be_enabled: evidence.can_enable_project_rules(),
        protected_action: ProtectedActionNotice::at_assessment(effect, evidence),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_core::governance::governance_assurance::{ExecutionPath, RuleAuthority};
    use serde_json::{json, to_value};

    #[test]
    fn shared_assurance_projection_disables_project_rules_when_execution_downgrades() {
        let current = |execution| HostEvidence::Current {
            execution,
            rule_authority: RuleAuthority::Enforced,
        };
        assert_eq!(
            to_value(project_assurance(current(ExecutionPath::Enforced))).unwrap(),
            json!({"assurance":"enforced", "projectRulesCanBeEnabled":true, "protectedAction":null})
        );
        for (evidence, assurance, reason) in [
            (
                current(ExecutionPath::Audited),
                "detection",
                "detection_only",
            ),
            (
                current(ExecutionPath::Unmanaged),
                "unsupported",
                "enforcement_unavailable",
            ),
            (
                HostEvidence::Unverified,
                "unsupported",
                "enforcement_unavailable",
            ),
        ] {
            let expected = json!({
                "assurance":assurance, "projectRulesCanBeEnabled":false,
                "protectedAction":{"disposition":"denied", "reason":reason, "nextAction":"use_enforced_path"}
            });
            for _ in 0..2 {
                assert_eq!(to_value(project_assurance(evidence)).unwrap(), expected);
                assert!(
                    ProtectedActionNotice::at_assessment(Effect::Independent, evidence).is_none()
                );
            }
        }
    }
}
