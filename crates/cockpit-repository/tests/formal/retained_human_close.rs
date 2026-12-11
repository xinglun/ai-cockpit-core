use vstd::prelude::*;

#[path = "../../src/retained_human_close_rule.rs"]
mod rule;

verus! {
    fn retained_close_requires_merged_exact_resource_facts(
        retained: bool, merged: bool, branch_present: bool, exact_receipt: bool,
    ) -> (may_offer: bool)
        ensures may_offer == (retained && merged && branch_present && exact_receipt),
    {
        rule::retained_cleanup_may_request_human_close!(retained, merged, branch_present, exact_receipt)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_merge_or_receipt_cannot_request_retained_close() {
        let unmerged = retained_close_requires_merged_exact_resource_facts(true, false, true, true);
        let missing = retained_close_requires_merged_exact_resource_facts(true, true, true, false);
        proof {
            assert(unmerged || missing);
        }
    }
}
