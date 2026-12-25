use vstd::prelude::*;

#[path = "../../src/outcome_receipt_route_rule.rs"]
mod rule;

use rule::{outcome_receipt_role, outcome_receipt_route};

verus! {
    enum OutcomeReceiptRoute {
        ReturnOnly,
        ManagedExternal,
    }

    fn classify_declared_host_role(return_only: bool) -> (role: OutcomeReceiptRoute)
        ensures matches!(role, OutcomeReceiptRoute::ReturnOnly) <==> return_only,
            matches!(role, OutcomeReceiptRoute::ManagedExternal) <==> !return_only,
    {
        outcome_receipt_role!(return_only)
    }

    fn select_outcome_receipt_route<T>(
        role: OutcomeReceiptRoute,
        supplied_progress: Option<T>,
    ) -> (selection: (OutcomeReceiptRoute, Option<T>))
        ensures
            matches!(selection.0, OutcomeReceiptRoute::ReturnOnly) <==> matches!(role, OutcomeReceiptRoute::ReturnOnly),
            matches!(selection.0, OutcomeReceiptRoute::ManagedExternal) <==> matches!(role, OutcomeReceiptRoute::ManagedExternal),
            matches!(role, OutcomeReceiptRoute::ReturnOnly) ==> selection.1.is_none(),
            matches!(role, OutcomeReceiptRoute::ManagedExternal) ==> selection.1 == supplied_progress,
    {
        outcome_receipt_route!(role, supplied_progress)
    }

    #[cfg(cockpit_verus_negative)]
    fn return_only_outcome_can_consume_an_untrusted_receipt_prefix() {
        let selection = select_outcome_receipt_route(classify_declared_host_role(true), Some(1u64));
        proof {
            assert(selection.1.is_some());
        }
    }

    #[cfg(cockpit_verus_negative_managed_receipt)]
    fn managed_route_can_replace_supplied_progress() {
        let selection = select_outcome_receipt_route(classify_declared_host_role(false), Some(1u64));
        proof { assert(selection.1 == Some(2u64)); }
    }
}

fn main() {}
