use vstd::prelude::*;

#[path = "../formal_support/object_selector_model.rs"]
mod selector_model;
use selector_model::{
    ProjectRule, ProjectRuleEffect, ProjectRuleRestriction, ProjectRuleSelector,
    exact_project_restriction, restriction_from,
};

#[path = "../../src/governance/object_execution/scope_rule.rs"]
mod rule;
use rule::{may_publish_draft_activation, propose_scope_rule, registered_scope_typed};
#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/project_rule_draft/candidate_certificate_rule.rs"]
mod effect_rule;
use effect_rule::protected_rule_effect;

verus! {
    enum ScopeRuleDecision { Compatible, BuiltInConflict, PolicyUnavailable, ProjectDenied, ProjectReviewRequired }
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }

    fn scope_cannot_override_builtin_or_project_rules(
        effect: Effect, selector: &ProjectRuleSelector, builtin_target: bool,
        synced: Option<Option<&[ProjectRule]>>, at_preflight: bool,
    ) -> (decision: ScopeRuleDecision)
        ensures decision == if !builtin_target || !matches!((effect, selector.effect),
                (Effect::ReadProtected, ProjectRuleEffect::ReadProtected)
                | (Effect::Write, ProjectRuleEffect::Write)
                | (Effect::Export, ProjectRuleEffect::Export)
                | (Effect::Publish, ProjectRuleEffect::Publish)
                | (Effect::Delete, ProjectRuleEffect::Delete)
            ) {
                ScopeRuleDecision::BuiltInConflict
            } else {
                match synced {
                    None => ScopeRuleDecision::PolicyUnavailable,
                    Some(Some(rules)) => match restriction_from(rules@, *selector, 0) {
                        Some(ProjectRuleRestriction::Deny) => ScopeRuleDecision::ProjectDenied,
                        Some(ProjectRuleRestriction::RequireReview) if at_preflight =>
                            ScopeRuleDecision::ProjectReviewRequired,
                        _ => ScopeRuleDecision::Compatible,
                    },
                    _ => ScopeRuleDecision::Compatible,
                }
            },
    {
        registered_scope_typed!(
            protected_rule_effect!(effect), selector, builtin_target, synced, at_preflight
        )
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
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Publish, target: "resource-a", destination: Some("receiver-a") };
        let rules = [ProjectRule { selector, restriction: ProjectRuleRestriction::Deny }];
        let planned = scope_cannot_override_builtin_or_project_rules(
            Effect::Publish, &selector, true, Some(Some(&rules)), false);
        let verified = scope_cannot_override_builtin_or_project_rules(
            Effect::Publish, &selector, true, Some(Some(&rules)), true);
        proof {
            assert(planned == ScopeRuleDecision::ProjectDenied && verified == ScopeRuleDecision::ProjectDenied);
            assert(matches!(planned, ScopeRuleDecision::Compatible) ||
                matches!(verified, ScopeRuleDecision::Compatible));
        }
    }
}

fn main() {}
