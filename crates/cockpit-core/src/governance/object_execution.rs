use crate::Digest;
use std::num::NonZeroU128;

use super::{
    governance_assurance::{Effect, GovernanceAction, HostEvidence},
    governance_rule_change::{
        RuleAuthorityVersion, exact_rule_authority_lineage, same_rule_authority,
    },
    project_rule_draft::{
        ProjectRuleDraft, ProjectRuleEffect, ProjectRuleRestriction, ProjectRuleSelector,
    },
};

mod rule;
pub(crate) mod selector_lookup_rule;
use rule::{
    exact_object_execution_binding, exact_object_execution_rule_binding,
    object_execution_authority_decision, object_execution_early_decision,
    object_execution_early_typed, object_execution_exact_decision, project_rule_readback,
    typed_project_rule_readback,
};
use selector_lookup_rule::{exact_project_rule_match, exact_project_selector_matches};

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
    use ObjectExecutionRefusal::*;
    use ProjectRuleRestriction::{Deny, RequireReview};

    let effect = view.actual.effect;
    if let Some(decision) = object_execution_early_typed!(
        view.origin,
        effect,
        effect.assess(view.host).action(),
        view.actual.destination.as_ref()
    ) {
        return decision;
    }
    object_execution_authority_decision!(view.authority, view.actual, view.host, effect)
}

fn project_restriction(
    host: HostEvidence,
    current: &ObjectExecutionRuleBinding,
    effect: Effect,
    evidence: ObjectExecutionProjectRules<'_>,
) -> Result<Option<ProjectRuleRestriction>, ObjectExecutionRefusal> {
    typed_project_rule_readback!(
        evidence,
        current.effective_project_rule.as_ref(),
        host,
        ProjectRuleEffect::try_from(effect).ok(),
        ObjectExecutionRefusal::PolicyUnverified
    )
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
    use scope_rule::{propose_scope_rule, registered_scope_typed};
    registered_scope_typed!(
        ProjectRuleEffect::try_from(effect).ok(),
        selector,
        exact_built_in_target,
        synchronized_rules,
        at_preflight
    )
}

fn exact_project_restriction(
    rules: &ProjectRuleDraft,
    selector: &ProjectRuleSelector,
) -> Option<ProjectRuleRestriction> {
    rules
        .as_slice()
        .iter()
        .find_map(|rule| exact_project_rule_match!(rule, selector))
}
