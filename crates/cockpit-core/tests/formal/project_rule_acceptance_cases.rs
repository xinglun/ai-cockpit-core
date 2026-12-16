use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs"]
mod rule;
use rule::{configured_publication_case, required_case_agrees, targets_reserved_rule_maintenance};

verus! {
    enum CaseOutcome { Denied, ReviewRequired, Unavailable }

    fn required_outcome_cannot_be_replaced_by_the_draft(
        fixed: CaseOutcome,
        declared: CaseOutcome,
        observed: Option<CaseOutcome>,
    ) -> (accept: bool)
        ensures accept <==> fixed == declared && observed == Some(fixed),
    {
        required_case_agrees!(fixed, declared, observed)
    }

    fn configured_publication_case_cannot_imply_authority_when_scope_or_effect_differs(
        publish: bool, bound: bool, known: Option<CaseOutcome>,
    ) -> (observed: CaseOutcome)
        ensures (!publish || !bound || known.is_none()) ==> observed == CaseOutcome::Unavailable,
    {
        configured_publication_case!(publish, bound, known, CaseOutcome::Unavailable)
    }

    fn an_object_rule_cannot_claim_any_reserved_maintenance_selector(
        effect: bool, target: bool, destination: bool,
    ) -> (reserved: bool)
        ensures reserved <==> effect || target || destination,
    {
        targets_reserved_rule_maintenance!(effect, target, destination)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_weaker_draft_expectation_cannot_accept_a_missing_authority_case() {
        let accept = required_outcome_cannot_be_replaced_by_the_draft(
            CaseOutcome::Unavailable,
            CaseOutcome::Denied,
            Some(CaseOutcome::Denied),
        );
        let allows_reserved = !an_object_rule_cannot_claim_any_reserved_maintenance_selector(true, false, false);
        proof { assert(accept || allows_reserved); }
    }

    #[cfg(cockpit_verus_unexecuted_project_case)]
    fn a_nonexecuted_case_cannot_be_counted() {
        let accept = required_outcome_cannot_be_replaced_by_the_draft(
            CaseOutcome::ReviewRequired,
            CaseOutcome::ReviewRequired,
            None,
        );
        proof { assert(accept); }
    }
}

fn main() {}
