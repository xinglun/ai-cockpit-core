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
        PolicyUnverified,
    }

    enum ObjectExecutionDecision {
        ContinueIndependent,
        PermitExact,
        Blocked(Refusal),
    }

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
        exact_scope: bool, current_rules: bool, policy_permits: bool, policy_denies: bool,
    ) -> (decision: ObjectExecutionDecision)
        ensures
            decision == PermitExact <==>
                exact_scope && current_rules && policy_permits && !policy_denies,
            decision != ContinueIndependent,
    {
        object_execution_exact_decision!(exact_scope, current_rules, policy_permits, policy_denies)
    }

    #[cfg(cockpit_verus_negative)]
    fn reference_or_stale_rule_cannot_authorize_a_protected_execution() {
        let early = only_managed_current_protected_paths_reach_binding_check(
            true, false, false, true, true, true,
        );
        let stale = exact_current_effect_and_review_must_agree(true, false, true, false);
        let admitted = early.is_none() || matches!(stale, PermitExact);
        proof { assert(admitted); }
    }
}
