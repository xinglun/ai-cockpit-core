use vstd::prelude::*;

#[path = "../../src/retained_human_close_rule.rs"]
mod rule;

verus! {
    fn retained_close_requires_merged_exact_resource_facts(
        retained: bool, merged: bool, branch_present: bool, receipt_present: bool,
    ) -> (may_offer: bool)
        ensures may_offer == (retained && merged && branch_present && receipt_present),
    {
        rule::retained_cleanup_may_request_human_close!(retained, merged, branch_present, receipt_present)
    }

    fn retained_close_checks_exact_cited_receipt(
        confirmed: bool,
        expected: Option<(u64, u64)>,
        cited: Option<(u64, u64)>,
    ) -> (allowed: bool)
        ensures allowed <==> confirmed && expected.is_some() && expected == cited,
    {
        rule::retained_cleanup_close_citation_admitted!(
            confirmed, expected, receipt => match cited {
                Some((path, digest)) => path == receipt.0 && digest == receipt.1,
                None => false,
            }
        )
    }

    fn retained_offer_is_not_authorization_without_exact_citation(
        retained: bool, merged: bool, branch_present: bool, confirmed: bool,
        current: Option<(u64, u64)>, cited: Option<(u64, u64)>,
    ) -> (allowed: bool)
        ensures
            allowed <==> (
                retained && merged && branch_present && confirmed
                && current.is_some() && current == cited
            ),
    {
        let offer = retained_close_requires_merged_exact_resource_facts(
            retained, merged, branch_present, current.is_some(),
        );
        offer && retained_close_checks_exact_cited_receipt(confirmed, current, cited)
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
