use vstd::prelude::*;

#[path = "../../src/test_finding_review/review_record_rule.rs"]
mod rule;
use rule::test_finding_plan_is_reviewable;

verus! {
    fn current_test_finding_review_plan(
        reviewed_plan: u64,
        current_plan: u64,
        schema_version: u32,
        findings: usize,
        ineligible: usize,
    ) -> (reviewable: bool)
        ensures
            reviewable <==> (
                reviewed_plan == current_plan && schema_version == 1 && findings > 0 && ineligible == 0
            ),
            reviewed_plan != current_plan || ineligible > 0 ==> !reviewable,
    {
        test_finding_plan_is_reviewable!(reviewed_plan, current_plan, schema_version, findings, ineligible)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_test_plan_does_not_allow_manual_review() {
        let reviewable = current_test_finding_review_plan(4, 5, 1, 1, 0);
        proof {
            assert(reviewable);
        }
    }
}
