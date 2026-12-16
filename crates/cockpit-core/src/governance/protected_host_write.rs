use super::governance_rule_change::RuleAuthorityVersion;
use crate::Digest;

mod rule;
use rule::protected_host_write_matches;

#[derive(Clone, Copy)]
pub struct ProtectedHostWriteFacts<'a> {
    pub endpoint: &'a Digest,
    pub authority: &'a RuleAuthorityVersion,
    pub previous_rule: Option<&'a Digest>,
}

#[derive(Clone, Copy)]
pub struct ProtectedHostActorFacts<'a> {
    pub current_actor: &'a Digest,
    pub provisioned_executor: &'a Digest,
    pub ordinary_actor: &'a Digest,
}

pub fn compare_at_protected_host_update(
    expected: ProtectedHostWriteFacts<'_>,
    locked: ProtectedHostWriteFacts<'_>,
    principals: ProtectedHostActorFacts<'_>,
) -> bool {
    let canonical = |value: &Digest| value.as_str().parse::<Digest>().is_ok();
    protected_host_write_matches!(
        canonical(principals.provisioned_executor)
            && canonical(principals.ordinary_actor)
            && principals.provisioned_executor != principals.ordinary_actor
            && principals.current_actor == principals.provisioned_executor,
        canonical(expected.endpoint) && expected.endpoint == locked.endpoint,
        expected.authority.epoch != 0
            && canonical(&expected.authority.snapshot)
            && expected.authority == locked.authority,
        expected.previous_rule.is_none_or(canonical)
            && expected.previous_rule == locked.previous_rule
    )
}
