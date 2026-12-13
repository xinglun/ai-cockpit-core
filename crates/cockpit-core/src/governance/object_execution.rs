use crate::Digest;

use super::{
    governance_assurance::{Effect, GovernanceAction, HostEvidence},
    governance_rule_change::RuleAuthorityVersion,
};

mod rule;
use rule::{object_execution_early_decision, object_execution_exact_decision};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectExecutionOrigin {
    AuthenticatedTask,
    NoTask,
    UntrustedReference,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObjectExecutionDestination {
    Repository(Digest),
    Endpoint(Digest),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectExecutionBinding {
    pub repository: Digest,
    pub work_item: Digest,
    pub actor: Digest,
    pub scope: Digest,
    pub effect: Effect,
    pub operation: Digest,
    pub object: Digest,
    pub destination: Option<ObjectExecutionDestination>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectExecutionRuleBinding {
    pub product_policy: Digest,
    pub effective_project_rule: Option<Digest>,
    pub authority: RuleAuthorityVersion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectRuleDecision {
    Permit,
    Deny,
    Unverified,
}

pub enum ObjectExecutionAuthority<'a> {
    Current {
        admitted: &'a ObjectExecutionBinding,
        reviewed_rules: &'a ObjectExecutionRuleBinding,
        live_rules: &'a ObjectExecutionRuleBinding,
        effect: ObjectRuleDecision,
    },
    Withdrawn,
    Unverified,
}

pub struct ObjectExecutionView<'a> {
    pub origin: ObjectExecutionOrigin,
    pub host: HostEvidence,
    pub actual: &'a ObjectExecutionBinding,
    pub authority: ObjectExecutionAuthority<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectExecutionRefusal {
    ReferenceDoesNotAuthorize,
    UnknownEffect,
    EnforcementUnavailable,
    AuthenticatedTaskRequired,
    DestinationRequired,
    AuthorityWithdrawn,
    AuthorityUnverified,
    BindingMismatch,
    RuleVersionChanged,
    PolicyDenied,
    PolicyUnverified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectExecutionDecision {
    ContinueIndependent,
    PermitExact,
    Blocked(ObjectExecutionRefusal),
}

pub fn authorize_object_execution(view: ObjectExecutionView<'_>) -> ObjectExecutionDecision {
    use ObjectExecutionDecision::{Blocked, ContinueIndependent, PermitExact};
    use ObjectExecutionOrigin::*;
    use ObjectExecutionRefusal::*;

    let effect = view.actual.effect;
    let destination_bound =
        !matches!(effect, Effect::Export | Effect::Publish) || view.actual.destination.is_some();
    if let Some(decision) = object_execution_early_decision!(
        view.origin == UntrustedReference,
        effect == Effect::Independent,
        effect == Effect::Unknown,
        effect.assess(view.host).action() == GovernanceAction::CheckAtCommit,
        view.origin == AuthenticatedTask,
        destination_bound
    ) {
        return decision;
    }

    let (admitted, reviewed, current, policy) = match view.authority {
        ObjectExecutionAuthority::Current {
            admitted,
            reviewed_rules,
            live_rules,
            effect,
        } => (admitted, reviewed_rules, live_rules, effect),
        ObjectExecutionAuthority::Withdrawn => return Blocked(AuthorityWithdrawn),
        ObjectExecutionAuthority::Unverified => return Blocked(AuthorityUnverified),
    };
    object_execution_exact_decision!(
        admitted == view.actual,
        reviewed == current,
        policy == ObjectRuleDecision::Permit,
        policy == ObjectRuleDecision::Deny
    )
}
