use vstd::prelude::*;

#[path = "../../src/outcome_receipt_route_rule.rs"]
mod rule;

use rule::outcome_receipt_route;

verus! {
    enum OutcomeReceiptRoute {
        ReturnOnly,
        ManagedExternal,
    }

    fn select_outcome_receipt_route(
        return_only: bool,
        supplied_progress: Option<u64>,
    ) -> (selection: (OutcomeReceiptRoute, Option<u64>))
        ensures
            matches!(selection.0, OutcomeReceiptRoute::ReturnOnly) <==> return_only,
            matches!(selection.0, OutcomeReceiptRoute::ManagedExternal) <==> !return_only,
            return_only ==> selection.1.is_none(),
            !return_only ==> selection.1 == supplied_progress,
    {
        outcome_receipt_route!(return_only, supplied_progress)
    }

    #[cfg(cockpit_verus_negative)]
    fn return_only_outcome_can_consume_an_untrusted_receipt_prefix() {
        let selection = select_outcome_receipt_route(true, Some(1));
        proof {
            assert(selection.1.is_some());
        }
    }
}

fn main() {}
