use vstd::prelude::*;

#[path = "../../src/governance/object_execution/scope_rule.rs"]
mod rule;
use rule::{may_publish_draft_activation, propose_scope_rule};

verus! {
    enum ScopeRuleDecision {
        Compatible,
        BuiltInConflict,
        PolicyUnavailable,
        ProjectDenied,
        ProjectReviewRequired,
    }

    fn scope_cannot_override_builtin_or_project_rules(
        builtin: bool, synced: Option<Option<bool>>, at_preflight: bool,
    ) -> (decision: ScopeRuleDecision)
        ensures
            !builtin ==> matches!(decision, ScopeRuleDecision::BuiltInConflict),
            builtin && synced.is_none() ==> matches!(decision, ScopeRuleDecision::PolicyUnavailable),
            builtin && synced == Some(Some(true)) ==> matches!(decision, ScopeRuleDecision::ProjectDenied),
            builtin && synced == Some(Some(false)) && at_preflight ==>
                matches!(decision, ScopeRuleDecision::ProjectReviewRequired),
            builtin && synced == Some(Some(false)) && !at_preflight ==>
                matches!(decision, ScopeRuleDecision::Compatible),
            builtin && synced == Some(None) ==> matches!(decision, ScopeRuleDecision::Compatible),
    {
        propose_scope_rule!(builtin, synced, at_preflight)
    }

    fn draft_without_exact_recovery_cannot_publish_protected_scope(
        registered_protected: bool,
    ) -> (publish: bool)
        ensures
            registered_protected ==> !publish,
            !registered_protected ==> publish,
    {
        may_publish_draft_activation!(registered_protected)
    }

    #[cfg(cockpit_verus_negative)]
    fn matching_project_deny_cannot_be_planned_or_preflighted() {
        let planned = scope_cannot_override_builtin_or_project_rules(true, Some(Some(true)), false);
        let verified = scope_cannot_override_builtin_or_project_rules(true, Some(Some(true)), true);
        proof { assert(matches!(planned, ScopeRuleDecision::Compatible) ||
            matches!(verified, ScopeRuleDecision::Compatible)); }
    }
}

fn main() {}
