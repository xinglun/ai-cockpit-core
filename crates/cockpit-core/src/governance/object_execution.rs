use crate::Digest;
use std::num::NonZeroU128;

use super::{
    governance_assurance::{Effect, GovernanceAction, HostEvidence},
    governance_rule_change::RuleAuthorityVersion,
    project_rule_draft::{
        ProjectRuleDraft, ProjectRuleEffect, ProjectRuleRestriction, ProjectRuleSelector,
    },
};

mod rule;
use rule::{
    object_execution_early_decision, object_execution_exact_decision, project_rule_readback,
};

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
    pub attempt: NonZeroU128,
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

pub enum ObjectExecutionProjectRules<'a> {
    VerifiedAbsent,
    Current {
        digest: &'a Digest,
        rules: &'a ProjectRuleDraft,
        selector: &'a ProjectRuleSelector,
    },
    Unavailable,
}

pub enum ObjectExecutionAuthority<'a> {
    Current {
        admitted: &'a ObjectExecutionBinding,
        reviewed_rules: &'a ObjectExecutionRuleBinding,
        live_rules: &'a ObjectExecutionRuleBinding,
        project_rules: ObjectExecutionProjectRules<'a>,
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
    PolicyReviewRequired,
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
    use ProjectRuleRestriction::{Deny, RequireReview};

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

    let (admitted, reviewed, current, project_rules) = match view.authority {
        ObjectExecutionAuthority::Current {
            admitted,
            reviewed_rules,
            live_rules,
            project_rules,
        } => (admitted, reviewed_rules, live_rules, project_rules),
        ObjectExecutionAuthority::Withdrawn => return Blocked(AuthorityWithdrawn),
        ObjectExecutionAuthority::Unverified => return Blocked(AuthorityUnverified),
    };
    object_execution_exact_decision!(
        admitted == view.actual,
        reviewed == current,
        project_restriction(view.host, current, effect, project_rules)
    )
}

fn project_restriction(
    host: HostEvidence,
    current: &ObjectExecutionRuleBinding,
    effect: Effect,
    evidence: ObjectExecutionProjectRules<'_>,
) -> Result<Option<ProjectRuleRestriction>, ObjectExecutionRefusal> {
    match evidence {
        ObjectExecutionProjectRules::VerifiedAbsent => project_rule_readback!(
            absent,
            current.effective_project_rule.is_some(),
            ObjectExecutionRefusal::PolicyUnverified
        ),
        ObjectExecutionProjectRules::Current {
            digest,
            rules,
            selector,
        } => project_rule_readback!(
            current,
            host.can_enable_project_rules(),
            current.effective_project_rule.as_ref() == Some(digest),
            ProjectRuleEffect::try_from(effect).ok() == Some(selector.effect()),
            exact_project_restriction(rules, selector),
            ObjectExecutionRefusal::PolicyUnverified
        ),
        ObjectExecutionProjectRules::Unavailable => Err(ObjectExecutionRefusal::PolicyUnverified),
    }
}

mod scope_rule;

pub fn may_publish_draft_activation(registered_protected_scope: bool) -> bool {
    scope_rule::may_publish_draft_activation!(registered_protected_scope)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScopeRuleDecision {
    Compatible,
    BuiltInConflict,
    PolicyUnavailable,
    ProjectDenied,
    ProjectReviewRequired,
}

pub fn evaluate_registered_scope_rule(
    effect: Effect,
    selector: &ProjectRuleSelector,
    exact_built_in_target: bool,
    synchronized_rules: Option<Option<&ProjectRuleDraft>>,
    at_preflight: bool,
) -> ScopeRuleDecision {
    let supported = ProjectRuleEffect::try_from(effect).ok() == Some(selector.effect());
    let restriction = synchronized_rules.map(|rules| {
        rules
            .and_then(|policy| exact_project_restriction(policy, selector))
            .map(|rule| matches!(rule, ProjectRuleRestriction::Deny))
    });
    scope_rule::propose_scope_rule!(
        supported && exact_built_in_target,
        restriction,
        at_preflight
    )
}

fn exact_project_restriction(
    rules: &ProjectRuleDraft,
    selector: &ProjectRuleSelector,
) -> Option<ProjectRuleRestriction> {
    rules
        .rules()
        .find(|rule| rule.selector() == selector)
        .map(|rule| rule.restriction())
}
