use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs"]
mod rule;
#[path = "../../src/governance/project_rule_draft/configured_publication_selector_rule.rs"]
mod selector_rule;
use selector_rule::{configured_publication_target, configured_publication_destination};
use rule::{accepted_case_count, acceptance_case_has_scope, duplicate_acceptance_case, required_acceptance_scenarios, configured_publication_case, configured_publication_identity, required_case_agrees, required_case_inputs,
    reserved_rule_token, rule_maintenance_underscore_bytes, targets_reserved_rule_maintenance};

verus! {
    enum CaseOutcome { Denied, ReviewRequired, Unavailable }
    enum CaseScenario { ExactSelector, WrongEffect, MissingAuthority }
    enum ProjectRuleRestriction { Deny, RequireReview }
    enum ProjectRuleEffect { ReadProtected, Write, Export, Publish, Delete }
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }

    fn required_outcome_cannot_be_replaced_by_the_draft(
        scenario: CaseScenario, restriction: ProjectRuleRestriction, effect: Effect,
        declared: CaseOutcome, observed: Option<CaseOutcome>,
    ) -> (result: (bool, Effect, bool))
        ensures
            result.0 <==> (match scenario {
                CaseScenario::ExactSelector => match restriction {
                    ProjectRuleRestriction::Deny => declared == CaseOutcome::Denied && observed == Some(CaseOutcome::Denied),
                    ProjectRuleRestriction::RequireReview => declared == CaseOutcome::ReviewRequired && observed == Some(CaseOutcome::ReviewRequired),
                },
                _ => declared == CaseOutcome::Unavailable && observed == Some(CaseOutcome::Unavailable),
            }),
            result.1 == (if scenario == CaseScenario::WrongEffect {
                if effect == Effect::Write { Effect::Delete } else { Effect::Write }
            } else { effect }),
            result.2 <==> scenario != CaseScenario::MissingAuthority,
    {
        let (required, case_effect) = required_case_inputs!(scenario, restriction, effect);
        (required_case_agrees!(required, declared, observed), case_effect, acceptance_case_has_scope!(scenario))
    }

    fn configured_publication_case_cannot_imply_authority_when_scope_or_effect_differs(
        effect: Effect, scenario: CaseScenario, known: Option<CaseOutcome>,
    ) -> (observed: CaseOutcome)
        ensures
            (effect != Effect::Publish || scenario == CaseScenario::MissingAuthority || known.is_none()) ==> observed == CaseOutcome::Unavailable,
            effect == Effect::Publish && scenario != CaseScenario::MissingAuthority && known.is_some() ==> observed == known->0,
            (observed != CaseOutcome::Unavailable) <==>
                effect == Effect::Publish && scenario != CaseScenario::MissingAuthority && known.is_some() && known->0 != CaseOutcome::Unavailable,
    {
        configured_publication_case!(effect, scenario, known, CaseOutcome::Unavailable)
    }

    fn configured_publication_selector_matches_actual_identity(
        effect: ProjectRuleEffect, target: &str, destination: Option<&str>,
    ) -> (matched: bool)
        ensures matched <==> effect == ProjectRuleEffect::Publish && target@ == "repository-revision"@
            && destination.is_some() && destination.unwrap()@ == "configured-branch"@,
    {
        configured_publication_identity!(effect, target, destination)
    }

    fn receipt_count_requires_observed_agreement(required: CaseOutcome, declared: CaseOutcome,
        actual: Option<CaseOutcome>, count: usize) -> (next: Option<usize>)
        requires count < usize::MAX,
        ensures next.is_some() <==> required == declared && actual == Some(required),
            next.is_some() ==> next.unwrap() == count + 1,
    {
        accepted_case_count!(required, declared, actual, count)
    }

    fn required_scenarios_are_exactly_the_three_native_cases() -> (cases: [CaseScenario; 3])
        ensures cases@[0] == CaseScenario::ExactSelector,
            cases@[1] == CaseScenario::WrongEffect,
            cases@[2] == CaseScenario::MissingAuthority,
            cases@.no_duplicates(),
    {
        required_acceptance_scenarios!()
    }

    fn duplicate_case_entry_is_rejected(previous: Option<CaseOutcome>) -> (duplicate: bool)
        ensures duplicate <==> previous.is_some(),
    {
        duplicate_acceptance_case!(previous)
    }

    ghost struct CaseKey {
        id: Seq<char>,
        scenario: CaseScenario,
    }

    proof fn exact_unique_case_index(entries: Seq<(CaseKey, CaseOutcome)>) -> (indexed: Option<Map<CaseKey, CaseOutcome>>)
        ensures
            indexed.is_some() <==> (forall |i: int, j: int| 0 <= i < j < entries.len() ==> #[trigger] entries[i].0 != #[trigger] entries[j].0),
            indexed.is_some() ==> indexed.unwrap().dom().len() == entries.len(),
            indexed.is_some() ==> (forall |i: int| 0 <= i < entries.len()
                ==> indexed.unwrap().dom().contains(#[trigger] entries[i].0) && indexed.unwrap()[entries[i].0] == entries[i].1),
            indexed.is_some() ==> (forall |key: CaseKey| #[trigger] indexed.unwrap().dom().contains(key)
                ==> exists |i: int| 0 <= i < entries.len() && entries[i].0 == key),
        decreases entries.len(),
    {
        if entries.len() == 0 {
            Some(Map::empty())
        } else {
            let key = entries[0].0;
            let value = entries[0].1;
            let rest = entries.drop_first();
            let tail = exact_unique_case_index(rest);
            match tail {
                None => {
                    assert(!(forall |i: int, j: int| 0 <= i < j < rest.len() ==> #[trigger] rest[i].0 != #[trigger] rest[j].0));
                    let (i, j) = choose |i: int, j: int| 0 <= i < j < rest.len() && rest[i].0 == rest[j].0;
                    assert(entries[i+1].0 == entries[j+1].0);
                    None
                },
                Some(map) => {
                    let previous = if map.dom().contains(key) { Some(map[key]) } else { None };
                    if duplicate_acceptance_case!(previous) {
                        assert(exists |i: int| 0 <= i < rest.len() && rest[i].0 == key);
                        let i = choose |i: int| 0 <= i < rest.len() && rest[i].0 == key;
                        assert(entries[i+1].0 == entries[0].0);
                        None
                    } else {
                        assert forall |i: int, j: int| 0 <= i < j < entries.len() implies #[trigger] entries[i].0 != #[trigger] entries[j].0 by {
                            if i == 0 {
                                assert(rest[j-1].0 == entries[j].0);
                                assert(map.dom().contains(rest[j-1].0));
                            } else {
                                assert(rest[i-1].0 != rest[j-1].0);
                            }
                        }
                        let next = map.insert(key, value);
                        assert(!map.dom().contains(key));
                        assert(next.dom().len() == map.dom().len() + 1);
                        assert forall |i: int| 0 <= i < entries.len() implies
                            next.dom().contains(#[trigger] entries[i].0) && next[entries[i].0] == entries[i].1 by {
                            if i > 0 {
                                assert(rest[i-1].0 == entries[i].0);
                                assert(map.dom().contains(rest[i-1].0));
                                assert(map[rest[i-1].0] == rest[i-1].1);
                            }
                        }
                        assert forall |item: CaseKey| #[trigger] next.dom().contains(item) implies
                            exists |i: int| 0 <= i < entries.len() && entries[i].0 == item by {
                            if item == key {
                                assert(entries[0].0 == item);
                            } else {
                                assert(map.dom().contains(item));
                                let i = choose |i: int| 0 <= i < rest.len() && rest[i].0 == item;
                                assert(entries[i+1].0 == item);
                            }
                        }
                        Some(next)
                    }
                },
            }
        }
    }

    proof fn exact_case_removal(
        required: Map<CaseKey, CaseOutcome>,
        declared: Map<CaseKey, CaseOutcome>,
        observed: Map<CaseKey, CaseOutcome>,
        key: CaseKey,
        accepted: usize,
    ) -> (next: Option<usize>)
        requires required.dom().contains(key), declared.dom().contains(key), accepted < usize::MAX,
        ensures
            next.is_some() <==> required[key] == declared[key]
                && observed.dom().contains(key) && required[key] == observed[key],
            next.is_some() ==> next.unwrap() == accepted + 1,
            next.is_some() && required.remove(key).dom() == declared.remove(key).dom()
                ==> required.dom() == declared.dom(),
    {
        let actual = if observed.dom().contains(key) { Some(observed[key]) } else { None };
        let expected = required[key];
        let expectation = declared[key];
        let next = accepted_case_count!(expected, expectation, actual, accepted);
        if next.is_some() && required.remove(key).dom() == declared.remove(key).dom() {
            assert(required.dom() =~= declared.dom());
        }
        next
    }

    proof fn exact_case_receipt(
        required: Map<CaseKey, CaseOutcome>,
        declared: Map<CaseKey, CaseOutcome>,
        observed: Map<CaseKey, CaseOutcome>,
    ) -> (receipt: Option<nat>)
        ensures
            receipt.is_some() <==> required.dom() == declared.dom()
                && (forall |key: CaseKey| #[trigger] required.dom().contains(key)
                    ==> declared[key] == required[key] && observed.dom().contains(key) && observed[key] == required[key]),
            receipt.is_some() ==> receipt.unwrap() == required.dom().len(),
        decreases required.dom().len(),
    {
        if required.dom().is_empty() {
            if declared.dom().is_empty() {
                assert(required.dom() =~= declared.dom());
                Some(0)
            } else {
                None
            }
        } else {
            let key = required.dom().choose();
            assert(required.dom().contains(key));
            if !declared.dom().contains(key) {
                return None;
            }
            let current = exact_case_removal(required, declared, observed, key, 0);
            if current.is_none() {
                return None;
            }
            assert(required.remove(key).dom().len() + 1 == required.dom().len());
            let reduced_required = required.remove(key);
            let reduced_declared = declared.remove(key);
            let tail = exact_case_receipt(reduced_required, reduced_declared, observed);
            assert(tail.is_some() <==> reduced_required.dom() == reduced_declared.dom()
                && (forall |item: CaseKey| #[trigger] reduced_required.dom().contains(item)
                    ==> reduced_declared[item] == reduced_required[item] && observed.dom().contains(item) && observed[item] == reduced_required[item]));
            match tail {
                Some(count) => {
                    assert(tail.is_some());
                    assert forall |item: CaseKey| #[trigger] reduced_required.dom().contains(item) implies
                        reduced_declared[item] == reduced_required[item] && observed.dom().contains(item) && observed[item] == reduced_required[item] by {}
                    assert(required.remove(key).dom() == declared.remove(key).dom());
                    assert(required[key] == declared[key] && observed.dom().contains(key) && required[key] == observed[key]);
                    assert(required.dom() =~= declared.dom());
                    assert forall |item: CaseKey| #[trigger] required.dom().contains(item) implies
                        declared[item] == required[item] && observed.dom().contains(item) && observed[item] == required[item] by {
                        if item != key {
                            assert(required.remove(key).dom().contains(item));
                            assert(declared.remove(key).dom().contains(item));
                            assert(declared.remove(key)[item] == required.remove(key)[item] && observed.dom().contains(item) && observed[item] == required.remove(key)[item]);
                            assert(declared.remove(key)[item] == declared[item]);
                            assert(required.remove(key)[item] == required[item]);
                        } else {
                            assert(item == key);
                        }
                    }
                    Some(count + 1)
                },
                None => {
                    if required.dom() == declared.dom() && (forall |item: CaseKey| #[trigger] required.dom().contains(item)
                        ==> declared[item] == required[item] && observed.dom().contains(item) && observed[item] == required[item]) {
                        assert(required.remove(key).dom() =~= declared.remove(key).dom());
                        assert forall |item: CaseKey| #[trigger] reduced_required.dom().contains(item) implies
                            reduced_declared[item] == reduced_required[item] && observed.dom().contains(item)
                                && observed[item] == reduced_required[item] by {
                            assert(required.dom().contains(item));
                            assert(declared.dom().contains(item));
                            assert(item != key);
                            assert(declared[item] == required[item] && observed.dom().contains(item) && observed[item] == required[item]);
                        }
                        assert(tail.is_some());
                        assert(false);
                    }
                    None
                },
            }
        }
    }

    spec fn complete_case_list(
        entries: Seq<(CaseKey, CaseOutcome)>,
        required: Map<CaseKey, CaseOutcome>,
        observed: Map<CaseKey, CaseOutcome>,
    ) -> bool {
        (forall |i: int, j: int| 0 <= i < j < entries.len()
            ==> #[trigger] entries[i].0 != #[trigger] entries[j].0)
        && (forall |i: int| 0 <= i < entries.len()
            ==> required.dom().contains(#[trigger] entries[i].0)
                && required[entries[i].0] == entries[i].1
                && observed.dom().contains(entries[i].0)
                && observed[entries[i].0] == entries[i].1)
        && (forall |key: CaseKey| #[trigger] required.dom().contains(key)
            ==> exists |i: int| 0 <= i < entries.len() && entries[i].0 == key)
    }

    proof fn complete_declared_case_list_matches_receipt(
        entries: Seq<(CaseKey, CaseOutcome)>,
        required: Map<CaseKey, CaseOutcome>,
        observed: Map<CaseKey, CaseOutcome>,
    ) -> (receipt: Option<nat>)
        ensures
            receipt.is_some() ==> receipt.unwrap() == entries.len() && receipt.unwrap() == required.dom().len(),
            receipt.is_some() ==> (forall |i: int, j: int| 0 <= i < j < entries.len()
                ==> #[trigger] entries[i].0 != #[trigger] entries[j].0),
            receipt.is_some() ==> (forall |i: int| 0 <= i < entries.len()
                ==> required.dom().contains(#[trigger] entries[i].0)
                    && required[entries[i].0] == entries[i].1
                    && observed.dom().contains(entries[i].0)
                    && observed[entries[i].0] == entries[i].1),
            receipt.is_some() ==> (forall |key: CaseKey| #[trigger] required.dom().contains(key)
                ==> exists |i: int| 0 <= i < entries.len() && entries[i].0 == key),
            receipt.is_some() <==> complete_case_list(entries, required, observed),
    {
        match exact_unique_case_index(entries) {
            None => None,
            Some(declared) => {
                let result = exact_case_receipt(required, declared, observed);
                if result.is_some() {
                    assert(required.dom() == declared.dom());
                    assert forall |i: int| 0 <= i < entries.len() implies
                        required.dom().contains(#[trigger] entries[i].0)
                        && required[entries[i].0] == entries[i].1
                        && observed.dom().contains(entries[i].0)
                        && observed[entries[i].0] == entries[i].1 by {
                        assert(declared.dom().contains(entries[i].0));
                        assert(declared[entries[i].0] == entries[i].1);
                    }
                    assert forall |key: CaseKey| #[trigger] required.dom().contains(key) implies
                        exists |i: int| 0 <= i < entries.len() && entries[i].0 == key by {
                        assert(declared.dom().contains(key));
                    }
                }
                if complete_case_list(entries, required, observed) {
                    assert forall |key: CaseKey| #[trigger] required.dom().contains(key) implies
                        declared.dom().contains(key) && declared[key] == required[key]
                        && observed.dom().contains(key) && observed[key] == required[key] by {
                        let i = choose |i: int| 0 <= i < entries.len() && entries[i].0 == key;
                        assert(declared.dom().contains(entries[i].0));
                    }
                    assert forall |key: CaseKey| #[trigger] declared.dom().contains(key) implies
                        required.dom().contains(key) by {
                        let i = choose |i: int| 0 <= i < entries.len() && entries[i].0 == key;
                        assert(required.dom().contains(entries[i].0));
                    }
                    assert(required.dom() =~= declared.dom());
                    assert(result.is_some());
                }
                result
            },
        }
    }

    #[cfg(cockpit_verus_negative_complete_case_list_refused)]
    proof fn a_complete_case_list_can_be_refused() {
        let key = CaseKey { id: seq!['r'], scenario: CaseScenario::ExactSelector };
        let entries = seq![(key, CaseOutcome::Denied)];
        let required = Map::<CaseKey, CaseOutcome>::empty().insert(key, CaseOutcome::Denied);
        assert(entries[0].0 == key);
        assert(complete_case_list(entries, required, required));
        let receipt = complete_declared_case_list_matches_receipt(entries, required, required);
        assert(receipt.is_some());
        assert(receipt.is_none());
    }

    fn reserved_maintenance_token_matches_exact_aliases(token: &[u8]) -> (reserved: bool)
        ensures reserved <==> (token@ =~= seq![114u8,117u8,108u8,101u8,95u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8]
            || token@ =~= seq![114u8,117u8,108u8,101u8,45u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8]),
    {
        let expected = rule_maintenance_underscore_bytes!();
        let reserved = reserved_rule_token!(token);
        proof {
            assert(expected@ =~= seq![114u8,117u8,108u8,101u8,95u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8]);
            if reserved {
                assert(token@.len() == 16);
                if token@[4] == b'_' {
                    assert forall |i: int| 0 <= i < 16 implies token@[i] == expected@[i] by {
                        assert(i == 0 || i == 1 || i == 2 || i == 3 || i == 4 || i == 5 || i == 6 || i == 7 || i == 8 || i == 9 || i == 10 || i == 11 || i == 12 || i == 13 || i == 14 || i == 15);
                    }
                    assert(token@ =~= expected@);
                } else {
                    assert(token@[4] == b'-');
                    let dashed = seq![114u8,117u8,108u8,101u8,45u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8];
                    assert forall |i: int| 0 <= i < 16 implies token@[i] == dashed[i] by {
                        assert(i == 0 || i == 1 || i == 2 || i == 3 || i == 4 || i == 5 || i == 6 || i == 7 || i == 8 || i == 9 || i == 10 || i == 11 || i == 12 || i == 13 || i == 14 || i == 15);
                    }
                    assert(token@ =~= dashed);
                }
            }
        }
        reserved
    }

    fn an_object_rule_cannot_claim_any_reserved_maintenance_selector(
        effect: &[u8], target: &[u8], destination: Option<&[u8]>,
    ) -> (reserved: bool)
        ensures reserved <==>
            (effect@ =~= seq![114u8,117u8,108u8,101u8,95u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8] || effect@ =~= seq![114u8,117u8,108u8,101u8,45u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8])
            || (target@ =~= seq![114u8,117u8,108u8,101u8,95u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8] || target@ =~= seq![114u8,117u8,108u8,101u8,45u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8])
            || (destination.is_some() && (destination->0@ =~= seq![114u8,117u8,108u8,101u8,95u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8]
                || destination->0@ =~= seq![114u8,117u8,108u8,101u8,45u8,109u8,97u8,105u8,110u8,116u8,101u8,110u8,97u8,110u8,99u8,101u8])),
    {
        targets_reserved_rule_maintenance!(
            reserved_maintenance_token_matches_exact_aliases(effect),
            reserved_maintenance_token_matches_exact_aliases(target),
            match destination { Some(value) => reserved_maintenance_token_matches_exact_aliases(value), None => false }
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn a_weaker_draft_expectation_cannot_accept_a_missing_authority_case() {
        let (accept, _, _) = required_outcome_cannot_be_replaced_by_the_draft(
            CaseScenario::MissingAuthority, ProjectRuleRestriction::Deny, Effect::Write,
            CaseOutcome::Denied, Some(CaseOutcome::Denied),
        );
        let allows_reserved = !an_object_rule_cannot_claim_any_reserved_maintenance_selector(rule_maintenance_underscore_bytes!(), &[], None);
        proof { assert(accept || allows_reserved); }
    }

    #[cfg(cockpit_verus_unexecuted_project_case)]
    fn a_nonexecuted_case_cannot_be_counted() {
        let (accept, _, _) = required_outcome_cannot_be_replaced_by_the_draft(
            CaseScenario::ExactSelector, ProjectRuleRestriction::RequireReview, Effect::Write,
            CaseOutcome::ReviewRequired, None,
        );
        proof { assert(accept); }
    }
}

fn main() {}
