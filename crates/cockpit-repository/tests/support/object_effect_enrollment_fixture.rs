use cockpit_core::{Digest, governance::governance_rule_change::RuleAuthorityVersion};
use cockpit_repository::governance::managed_project_effect::{
    ConfiguredObjectPolicySession, ObjectRuleEnrollment, ObjectRuleEnrollmentState,
};

pub fn fixture_rule_enrollment(
    policy: &ConfiguredObjectPolicySession,
    repository: &Digest,
    authority: RuleAuthorityVersion,
    state: ObjectRuleEnrollmentState,
) -> ObjectRuleEnrollment {
    let target = policy.configured_publication_target().unwrap();
    ObjectRuleEnrollment {
        repository: repository.clone(),
        endpoint: target.repository.parse().unwrap(),
        reference: target.base_branch,
        authority,
        state,
    }
}
