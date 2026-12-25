macro_rules! propose_scope_rule {
    ($built_in:expr, $restriction:expr, $preflight:expr) => {{
        match ($built_in, $restriction, $preflight) {
            (false, _, _) => ScopeRuleDecision::BuiltInConflict,
            (_, None, _) => ScopeRuleDecision::PolicyUnavailable,
            (_, Some(Some(true)), _) => ScopeRuleDecision::ProjectDenied,
            (_, Some(Some(false)), true) => ScopeRuleDecision::ProjectReviewRequired,
            _ => ScopeRuleDecision::Compatible,
        }
    }};
}

pub(super) use propose_scope_rule;

macro_rules! may_publish_draft_activation {
    ($registered_protected_scope:expr) => {
        !$registered_protected_scope
    };
}

pub(super) use may_publish_draft_activation;

macro_rules! registered_scope_typed {
    (
        $expected_effect:expr, $selector:expr, $builtin_target:expr,
        $synced:expr, $preflight:expr
    ) => {{
        let selector = $selector;
        let supported = matches!(
            ($expected_effect, selector.effect()),
            (
                Some(ProjectRuleEffect::ReadProtected),
                ProjectRuleEffect::ReadProtected
            ) | (Some(ProjectRuleEffect::Write), ProjectRuleEffect::Write)
                | (Some(ProjectRuleEffect::Export), ProjectRuleEffect::Export)
                | (Some(ProjectRuleEffect::Publish), ProjectRuleEffect::Publish)
                | (Some(ProjectRuleEffect::Delete), ProjectRuleEffect::Delete)
        );
        let restriction = match $synced {
            None => None,
            Some(None) => Some(None),
            Some(Some(rules)) => Some(match exact_project_restriction(rules, selector) {
                Some(ProjectRuleRestriction::Deny) => Some(true),
                Some(ProjectRuleRestriction::RequireReview) => Some(false),
                None => None,
            }),
        };
        propose_scope_rule!(supported && $builtin_target, restriction, $preflight)
    }};
}
pub(super) use registered_scope_typed;
