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

pub fn observed_governance_assurance() -> GovernanceAssuranceProjection {
    project_assurance(HostEvidence::Unverified)
}

fn project_assurance(evidence: HostEvidence) -> GovernanceAssuranceProjection {
    let effect = Effect::Publish;
    GovernanceAssuranceProjection {
        assurance: match effect.assess(evidence).assurance() {
            Assurance::Enforced => AssuranceLabel::Enforced,
            Assurance::Detection => AssuranceLabel::Detection,
            Assurance::Unsupported => AssuranceLabel::Unsupported,
        },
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
