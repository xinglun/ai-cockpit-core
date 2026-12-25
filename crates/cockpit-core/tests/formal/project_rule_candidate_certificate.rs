use vstd::prelude::*;

#[path = "../formal_support/object_selector_model.rs"]
mod selector_model;
use selector_model::{ProjectRuleEffect, ProjectRuleRestriction, ProjectRuleSelector, same_selector,
    exact_project_selector_matches};

#[path = "../../src/governance/project_rule_draft/candidate_certificate_rule.rs"]
mod rule;
use rule::{checked_effect_decision, checked_product_authority_matches, checked_rule_selection, checked_selector_effect_matches, checked_selector_observation, protected_rule_effect, restriction_floor, review_project_selector, reviewed_rule_record};

verus! {
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }
    #[derive(Clone, Copy)]
    enum RuleFloor { Allow, RequireReview, Deny }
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

    struct CheckedRule { product_floor: RuleFloor, effective: RuleFloor }
    struct RuleAuthorityVersion { epoch: u64, snapshot: u64 }
    struct ProductRuleAuthority { product_policy: u64, principal: RuleAuthorityVersion }
    enum CandidateCheckProblem { AuthorityUnavailable, Selector(CandidateSelectorProblem) }

    spec fn exact_lookup<'a, T>(
        selector: Option<&'a ProjectRuleSelector<'a>>,
        observation: Option<(&'a ProjectRuleSelector<'a>, &'a T)>,
    ) -> Result<Option<&'a T>, ()> {
        match (selector, observation) {
            (_, None) => Ok(None),
            (Some(wanted), Some((observed, record))) if same_selector(*wanted, *observed) => Ok(Some(record)),
            _ => Err(()),
        }
    }

    fn reviewed_selector_requires_known_unconflicted_product_floor(
        selector: &ProjectRuleSelector,
        observation: Option<(&ProjectRuleSelector, &RuleFloor)>,
        declared: ProjectRuleRestriction,
    ) -> (result: Result<Option<CheckedRule>, CandidateCheckProblem>)
        ensures
            exact_lookup(Some(selector), observation).is_err()
                ==> result == Err(CandidateCheckProblem::AuthorityUnavailable),
            exact_lookup(Some(selector), observation) == Ok(None)
                ==> result == Err(CandidateCheckProblem::Selector(CandidateSelectorProblem::Unknown)),
            exact_lookup(Some(selector), observation) == Ok(Some(&RuleFloor::Deny)) && declared == ProjectRuleRestriction::RequireReview
                ==> result == Err(CandidateCheckProblem::Selector(CandidateSelectorProblem::ConflictsWithProduct)),
            result.is_ok() <==> (match exact_lookup(Some(selector), observation) {
                Ok(Some(floor)) => !(*floor == RuleFloor::Deny && declared == ProjectRuleRestriction::RequireReview),
                _ => false,
            }),
            result.is_ok() ==> (result->Ok_0).is_some()
                && (result->Ok_0)->0.product_floor == *(exact_lookup(Some(selector), observation)->Ok_0)->0,
            result.is_ok() ==> strength((result->Ok_0)->0.effective) >= strength((result->Ok_0)->0.product_floor),
            result.is_ok() ==> strength((result->Ok_0)->0.effective) >= local_strength(Some(declared)),
            result.is_ok() ==> strength((result->Ok_0)->0.effective) == strength((result->Ok_0)->0.product_floor)
                || strength((result->Ok_0)->0.effective) == local_strength(Some(declared)),
    {
        let lookup = checked_selector_observation!(Some(selector), observation);
        let floor = match lookup {
            Ok(Some(floor)) => Some(*floor),
            Ok(None) => None,
            Err(()) => return Err(CandidateCheckProblem::AuthorityUnavailable),
        };
        match reviewed_rule_record!(floor, declared) {
            Ok(record) => Ok(record),
            Err(problem) => Err(CandidateCheckProblem::Selector(problem)),
        }
    }

    spec fn evaluated_spec(
        effect: Effect, selector: Option<&ProjectRuleSelector>,
        current_authority: Option<&ProductRuleAuthority>, reviewed: &ProductRuleAuthority,
        floor: Option<(&ProjectRuleSelector, &RuleFloor)>,
        selected: Option<(&ProjectRuleSelector, &CheckedRule)>,
    ) -> CandidateRuleDecision {
        if effect == Effect::Independent {
            CandidateRuleDecision::Independent
        } else if !(spec_effect(effect).is_some()
            && (match selector { Some(selector) => Some(selector.effect) == spec_effect(effect), None => false })
            && reviewed.principal.epoch != 0 && current_authority == Some(reviewed)) {
            CandidateRuleDecision::Unavailable
        } else {
            match (exact_lookup(selector, floor), exact_lookup(selector, selected)) {
                (Ok(Some(floor)), Ok(None)) => CandidateRuleDecision::Protected(*floor),
                (Ok(Some(floor)), Ok(Some(record))) if record.product_floor == *floor
                    && strength(record.effective) >= strength(record.product_floor) =>
                    CandidateRuleDecision::Protected(record.effective),
                _ => CandidateRuleDecision::Unavailable,
            }
        }
    }

    fn evaluated_effect_uses_only_current_exact_checked_or_default_floor(
        effect: Effect, selector: Option<&ProjectRuleSelector>,
        current_authority: Option<&ProductRuleAuthority>, reviewed: &ProductRuleAuthority,
        floor_observation: Option<(&ProjectRuleSelector, &RuleFloor)>,
        rule_observation: Option<(&ProjectRuleSelector, &CheckedRule)>,
    ) -> (result: CandidateRuleDecision)
        ensures
            result == evaluated_spec(effect, selector, current_authority, reviewed, floor_observation, rule_observation),
            effect == Effect::Independent ==> result == CandidateRuleDecision::Independent,
            effect != Effect::Independent && (exact_lookup(selector, floor_observation).is_err()
                || exact_lookup(selector, rule_observation).is_err()) ==> result == CandidateRuleDecision::Unavailable,
            result is Protected ==> exact_lookup(selector, floor_observation).is_ok()
                && (exact_lookup(selector, floor_observation)->Ok_0).is_some()
                && strength(result->0) >= strength(*(exact_lookup(selector, floor_observation)->Ok_0)->0),
    {
        let expected = protected_rule_effect!(effect);
        let exact_selector = match selector {
            Some(selector) => checked_selector_effect_matches!(expected, selector.effect()),
            None => false,
        };
        let floor_lookup = checked_selector_observation!(selector, floor_observation);
        let rule_lookup = checked_selector_observation!(selector, rule_observation);
        let valid = floor_lookup.is_ok() && rule_lookup.is_ok();
        let floor = match floor_lookup { Ok(Some(floor)) => Some(*floor), _ => None };
        let selected = match rule_lookup { Ok(value) => value, _ => None };
        let checked = checked_rule_selection!(floor, selected);
        let policy_current = valid && checked_product_authority_matches!(current_authority, reviewed);
        checked_effect_decision!(effect, exact_selector, policy_current, floor, checked)
    }

    fn unknown_effect_and_no_rule_have_distinct_results() {
        let unknown = maps_each_concrete_effect_exactly(Effect::Unknown);
        let independent = maps_each_concrete_effect_exactly(Effect::Independent);
        let write = maps_each_concrete_effect_exactly(Effect::Write);
        let untouched = checks_exact_least_restrictive_floor(RuleFloor::RequireReview, None);
        let authority = ProductRuleAuthority { product_policy: 1, principal: RuleAuthorityVersion { epoch: 1, snapshot: 2 } };
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Write, target: "resource-a", destination: None };
        let unknown_result = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Unknown, Some(&selector), Some(&authority), &authority, Some((&selector, &RuleFloor::RequireReview)), None);
        let independent_result = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Independent, None, None, &authority, None, None);
        let untouched_result = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Write, Some(&selector), Some(&authority), &authority, Some((&selector, &RuleFloor::RequireReview)), None);
        proof {
            assert(unknown_result == CandidateRuleDecision::Unavailable);
            assert(independent_result == CandidateRuleDecision::Independent);
            assert(untouched_result == CandidateRuleDecision::Protected(RuleFloor::RequireReview));
            assert(unknown.is_none() && independent.is_none());
            assert(write == Some(ProjectRuleEffect::Write));
            assert(untouched == RuleFloor::RequireReview);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn locally_requested_review_cannot_lower_product_deny() {
        let effective = checks_exact_least_restrictive_floor(
            RuleFloor::Deny, Some(ProjectRuleRestriction::RequireReview),
        );
        proof {
            assert(effective == RuleFloor::Deny);
            assert(effective == RuleFloor::RequireReview);
        }
    }

    #[cfg(cockpit_verus_stale_rule_check)]
    fn stale_authority_cannot_activate_an_old_green_rule() {
        let reviewed = ProductRuleAuthority { product_policy: 1, principal: RuleAuthorityVersion { epoch: 1, snapshot: 2 } };
        let current = ProductRuleAuthority { product_policy: 1, principal: RuleAuthorityVersion { epoch: 2, snapshot: 2 } };
        let selected = CheckedRule { product_floor: RuleFloor::Allow, effective: RuleFloor::Allow };
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a") };
        let other_target = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-b", destination: Some("receiver-a") };
        let other_destination = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-b") };
        let invalid_floor = CheckedRule { product_floor: RuleFloor::Deny, effective: RuleFloor::Allow };
        let mismatched_target = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Export, Some(&selector), Some(&reviewed), &reviewed, Some((&selector, &RuleFloor::Allow)), Some((&other_target, &selected)),
        );
        let mismatched_destination = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Export, Some(&selector), Some(&reviewed), &reviewed, Some((&other_destination, &RuleFloor::Allow)), Some((&selector, &selected)),
        );
        let lowered_floor = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Export, Some(&selector), Some(&reviewed), &reviewed, Some((&selector, &RuleFloor::Deny)), Some((&selector, &invalid_floor)),
        );
        let result = evaluated_effect_uses_only_current_exact_checked_or_default_floor(
            Effect::Export, Some(&selector), Some(&current), &reviewed, Some((&selector, &RuleFloor::Allow)), Some((&selector, &selected)),
        );
        proof {
            assert(mismatched_target == CandidateRuleDecision::Unavailable);
            assert(mismatched_destination == CandidateRuleDecision::Unavailable);
            assert(lowered_floor == CandidateRuleDecision::Unavailable);
            assert(result == CandidateRuleDecision::Unavailable);
            assert(result == CandidateRuleDecision::Protected(RuleFloor::Allow));
        }
    }

    #[cfg(cockpit_verus_unknown_rule_selector)]
    fn unknown_selector_cannot_produce_a_checked_rule() {
        let selector = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a") };
        let other = ProjectRuleSelector { effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-b") };
        let mismatch = reviewed_selector_requires_known_unconflicted_product_floor(
            &selector, Some((&other, &RuleFloor::Allow)), ProjectRuleRestriction::Deny,
        );
        let result = reviewed_selector_requires_known_unconflicted_product_floor(
            &selector, None, ProjectRuleRestriction::Deny,
        );
        proof {
            assert(mismatch == Err(CandidateCheckProblem::AuthorityUnavailable));
            assert(result == Err(CandidateCheckProblem::Selector(CandidateSelectorProblem::Unknown)));
            assert(result.is_ok());
        }
    }
}

fn main() {}
