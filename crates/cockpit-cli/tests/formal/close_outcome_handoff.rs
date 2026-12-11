use vstd::prelude::*;

#[path = "../../src/close_outcome_handoff_rule.rs"]
mod rule;
use rule::return_committed_close_without_outcome;

verus! {
    fn receipt_only_is_a_read_only_followup(committed: bool, observed: bool) -> (receipt_only: bool)
        ensures
            receipt_only <==> committed && !observed,
            !committed ==> !receipt_only,
            committed && !observed ==> receipt_only,
    {
        return_committed_close_without_outcome!(committed, observed)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_failed_close_can_be_reported_as_committed() {
        let receipt_only = receipt_only_is_a_read_only_followup(false, false);
        proof { assert(receipt_only); }
    }
}

fn main() {}
