use vstd::prelude::*;

#[path = "../../src/governance/object_execution/rule.rs"]
mod rule;
use rule::{object_execution_early_decision, object_execution_exact_decision};

verus! {
    enum Refusal {
        ReferenceDoesNotAuthorize,
        UnknownEffect,
        EnforcementUnavailable,
        AuthenticatedTaskRequired,
        DestinationRequired,
        BindingMismatch,
        RuleVersionChanged,
        PolicyDenied,
        PolicyReviewRequired,
        PolicyUnverified,
    }

    enum ObjectExecutionDecision {
        ContinueIndependent,
        PermitExact,
        Blocked(Refusal),
    }

    enum ProjectRuleRestriction {
        Deny,
        RequireReview,
    }

    use ProjectRuleRestriction::*;
    use Refusal::*;
    use ObjectExecutionDecision::*;

    fn only_managed_current_protected_paths_reach_binding_check(
        untrusted: bool, independent: bool, unknown: bool,
        enforced: bool, authenticated_task: bool, destination: bool,
    ) -> (early: Option<ObjectExecutionDecision>)
        ensures
            untrusted ==> early == Some(Blocked(ReferenceDoesNotAuthorize)),
            !untrusted && independent ==> early == Some(ContinueIndependent),
            !untrusted && !independent && unknown ==> early == Some(Blocked(UnknownEffect)),
            early.is_none() <==> (!untrusted && !independent && !unknown
                && enforced && authenticated_task && destination),
    {
        object_execution_early_decision!(untrusted, independent, unknown, enforced, authenticated_task, destination)
    }

    fn exact_current_effect_and_review_must_agree(
        exact_scope: bool, current_rules: bool,
        restriction: Result<Option<ProjectRuleRestriction>, ()>,
    ) -> (decision: ObjectExecutionDecision)
        ensures
            decision == PermitExact <==>
                exact_scope && current_rules && restriction == Ok(None),
            exact_scope && current_rules && restriction == Err(())
                ==> decision == Blocked(PolicyUnverified),
            exact_scope && current_rules && restriction == Ok(Some(Deny))
                ==> decision == Blocked(PolicyDenied),
            exact_scope && current_rules && restriction == Ok(Some(RequireReview))
                ==> decision == Blocked(PolicyReviewRequired),
            decision != ContinueIndependent,
    {
        object_execution_exact_decision!(exact_scope, current_rules, restriction)
    }

    #[cfg(cockpit_verus_negative)]
    fn reference_or_stale_rule_cannot_authorize_a_protected_execution() {
        let early = only_managed_current_protected_paths_reach_binding_check(
            true, false, false, true, true, true,
        );
        let stale = exact_current_effect_and_review_must_agree(true, false, Ok(None));
        let unknown = exact_current_effect_and_review_must_agree(true, true, Err(()));
        let denied = exact_current_effect_and_review_must_agree(true, true, Ok(Some(Deny)));
        let requires_review = exact_current_effect_and_review_must_agree(true, true, Ok(Some(RequireReview)));
        let admitted = early.is_none() || matches!(stale, PermitExact)
            || matches!(unknown, PermitExact) || matches!(denied, PermitExact)
            || matches!(requires_review, PermitExact);
        proof { assert(admitted); }
    }
}
