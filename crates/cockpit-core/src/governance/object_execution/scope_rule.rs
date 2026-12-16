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
