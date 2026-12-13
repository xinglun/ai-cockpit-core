use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/candidate_certificate_rule.rs"]
mod rule;
use rule::{checked_effect_decision, protected_rule_effect, restriction_floor, review_project_selector};

verus! {
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }
    enum ProjectRuleEffect { ReadProtected, Write, Export, Publish, Delete }
    enum RuleFloor { Allow, RequireReview, Deny }
    enum ProjectRuleRestriction { Deny, RequireReview }
    enum CandidateSelectorProblem { Unknown, ConflictsWithProduct }
    enum CandidateRuleDecision { Independent, Unavailable, Protected(RuleFloor) }

    spec fn spec_effect(effect: Effect) -> Option<ProjectRuleEffect> {
        match effect {
            Effect::Independent | Effect::Unknown => None,
            Effect::ReadProtected => Some(ProjectRuleEffect::ReadProtected),
            Effect::Write => Some(ProjectRuleEffect::Write),
            Effect::Export => Some(ProjectRuleEffect::Export),
            Effect::Publish => Some(ProjectRuleEffect::Publish),
            Effect::Delete => Some(ProjectRuleEffect::Delete),
        }
    }

    fn maps_each_concrete_effect_exactly(effect: Effect) -> (mapped: Option<ProjectRuleEffect>)
        ensures mapped == spec_effect(effect)
    {
        protected_rule_effect!(effect)
    }

    spec fn strength(floor: RuleFloor) -> int {
        match floor {
            RuleFloor::Allow => 0,
            RuleFloor::RequireReview => 1,
            RuleFloor::Deny => 2,
        }
    }

    spec fn local_strength(project: Option<ProjectRuleRestriction>) -> int {
        match project {
            None => 0,
            Some(ProjectRuleRestriction::RequireReview) => 1,
            Some(ProjectRuleRestriction::Deny) => 2,
        }
    }

    fn checks_exact_least_restrictive_floor(
        product: RuleFloor,
        project: Option<ProjectRuleRestriction>,
    ) -> (effective: RuleFloor)
        ensures
            strength(effective) >= strength(product),
            strength(effective) >= local_strength(project),
            strength(effective) == strength(product) || strength(effective) == local_strength(project),
            project.is_none() ==> effective == product,
    {
        restriction_floor!(product, project)
    }

    fn unknown_effect_and_no_rule_have_distinct_results() {
        let unknown = maps_each_concrete_effect_exactly(Effect::Unknown);
        let independent = maps_each_concrete_effect_exactly(Effect::Independent);
        let write = maps_each_concrete_effect_exactly(Effect::Write);
        let untouched = checks_exact_least_restrictive_floor(RuleFloor::RequireReview, None);
        proof {
            assert(unknown.is_none() && independent.is_none());
            assert(write == Some(ProjectRuleEffect::Write));
            assert(untouched == RuleFloor::RequireReview);
        }
    }

    fn reviewed_selector_requires_known_unconflicted_product_floor(
        observed: Option<RuleFloor>, declared: ProjectRuleRestriction,
    ) -> (result: Result<RuleFloor, CandidateSelectorProblem>)
        ensures
            observed.is_none() ==> result == Err(CandidateSelectorProblem::Unknown),
            observed == Some(RuleFloor::Deny) && declared == ProjectRuleRestriction::RequireReview
                ==> result == Err(CandidateSelectorProblem::ConflictsWithProduct),
            result.is_ok() ==> observed.is_some() && strength(result->Ok_0) >= strength(observed->0),
    {
        review_project_selector!(observed, declared)
    }

    fn evaluated_effect_uses_only_current_exact_checked_or_default_floor(
        effect: Effect, selector_exact: bool, policy_current: bool,
        current: Option<RuleFloor>, selected: Option<(bool, RuleFloor)>,
    ) -> (result: CandidateRuleDecision)
        ensures
            effect == Effect::Independent ==> result == CandidateRuleDecision::Independent,
            effect != Effect::Independent && (spec_effect(effect).is_none()
                || !selector_exact || !policy_current || current.is_none())
                ==> result == CandidateRuleDecision::Unavailable,
            spec_effect(effect).is_some() && selector_exact && policy_current
                && current.is_some() && selected.is_none()
                ==> result == CandidateRuleDecision::Protected(current->0),
            spec_effect(effect).is_some() && selector_exact && policy_current
                && current.is_some() && selected.is_some() && (selected->0).0
                ==> result == CandidateRuleDecision::Protected((selected->0).1),
            spec_effect(effect).is_some() && selector_exact && policy_current
                && current.is_some() && selected.is_some() && !(selected->0).0
                ==> result == CandidateRuleDecision::Unavailable,
    {
        checked_effect_decision!(effect, selector_exact, policy_current, current, selected)
    }

    #[cfg(cockpit_verus_negative)]
    fn locally_requested_review_cannot_lower_product_deny() {
        let effective = checks_exact_least_restrictive_floor(
            RuleFloor::Deny, Some(ProjectRuleRestriction::RequireReview),
        );
        proof { assert(effective == RuleFloor::RequireReview); }
    }

    #[cfg(cockpit_verus_stale_rule_check)]
    fn stale_authority_cannot_activate_an_old_green_rule() {
        let result = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Export, true, false, Some(RuleFloor::Allow), Some((true, RuleFloor::Allow)),
        );
        proof { assert(result == CandidateRuleDecision::Protected(RuleFloor::Allow)); }
    }

    #[cfg(cockpit_verus_unknown_rule_selector)]
    fn unknown_selector_cannot_produce_a_checked_rule() {
        let result = reviewed_selector_requires_known_unconflicted_product_floor(
            None, ProjectRuleRestriction::Deny,
        );
        proof { assert(result.is_ok()); }
    }
}

fn main() {}
