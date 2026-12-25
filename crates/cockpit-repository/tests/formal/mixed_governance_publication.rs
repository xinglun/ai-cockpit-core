use vstd::prelude::*;

#[path = "../../src/mixed_governance_publication_rule.rs"]
mod rule;
use rule::{mixed_governance_publication_route, mixed_terminal_receipt_missing};

verus! {
    fn classify(
        bound_and_admitted: bool,
        before: bool,
        after: bool,
        receipt_absent: bool,
        receipt_exact: bool,
    ) -> (route: (bool, bool, bool))
        ensures
            route.0 == (bound_and_admitted && before && !after && receipt_absent && !receipt_exact),
            route.1 == (bound_and_admitted && before && !after && (receipt_absent != receipt_exact)),
            route.2 == (bound_and_admitted && after && !receipt_absent && receipt_exact),
            route.0 ==> route.1,
            route.2 ==> !route.0 && !route.1,
    {
        mixed_governance_publication_route!(bound_and_admitted, before, after,
            receipt_absent, receipt_exact)
    }

    fn route_is_bound_to_the_observed_summary_and_receipt(
        current_binding: u128, intent_binding: u128, receipt_preexisting: bool,
        current_summary: u128, prior_summary: u128, final_summary: u128,
        target: Option<u128>, expected_receipt: u128,
    ) -> (route: (bool, bool, bool))
        ensures
            route.0 <==> (current_binding == intent_binding && !receipt_preexisting
                && current_summary == prior_summary && current_summary != final_summary
                && target.is_none()),
            route.1 <==> (current_binding == intent_binding
                && current_summary == prior_summary && current_summary != final_summary
                && ((target.is_none() && !receipt_preexisting) || target == Some(expected_receipt))),
            route.2 <==> (current_binding == intent_binding && current_summary == final_summary
                && target == Some(expected_receipt)),
            route.0 ==> route.1,
            route.2 ==> !route.0 && !route.1,
    {
        mixed_governance_publication_route!(
            current_binding, intent_binding, receipt_preexisting,
            current_summary, prior_summary, final_summary, target, expected_receipt
        )
    }

    fn exact_receipt_only_resumes_summary_without_rewriting_receipt() {
        let pending = classify(true, true, false, false, true);
        let wrong = classify(false, true, false, false, true);
        let drifted = classify(true, false, false, false, true);
        let terminal = classify(true, false, true, false, true);
        proof {
            assert(pending == (false, true, false));
            assert(wrong == (false, false, false) && drifted == (false, false, false));
            assert(terminal == (false, false, true));
        }
    }

    fn may_report_terminal_receipt_loss(
        exact_terminal_summary: bool,
        exact_receipt_absent: bool,
        same_intent: bool,
    ) -> (known: bool)
        ensures known == (exact_terminal_summary && exact_receipt_absent && same_intent),
    {
        mixed_terminal_receipt_missing!(exact_terminal_summary, exact_receipt_absent, same_intent)
    }

    fn missing_receipt_does_not_reclassify_an_incomplete_or_unconfirmed_operation() {
        let partial = may_report_terminal_receipt_loss(false, true, true);
        let absent_intent = may_report_terminal_receipt_loss(true, true, false);
        let terminal = may_report_terminal_receipt_loss(true, true, true);
        let no_write = classify(true, false, true, true, false);
        proof {
            assert(!partial && !absent_intent && terminal);
            assert(no_write == (false, false, false));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_revoked_authority_cannot_resume() {
        let denied = classify(false, true, false, false, true);
        proof { assert(denied.1); }
    }

    #[cfg(cockpit_verus_negative_mixed_receipt)]
    fn a_foreign_receipt_cannot_complete_summary() {
        let denied = classify(true, true, false, false, false);
        proof { assert(denied.1); }
    }
}

fn main() {}
