use vstd::prelude::*;

#[path = "../../src/test_finding_review/review_record_rule.rs"]
mod rule;
use rule::test_finding_plan_is_reviewable;

verus! {
    fn current_test_finding_review_plan(
        exact_plan: bool,
        supported: bool,
        has_finding: bool,
        all_eligible: bool,
    ) -> (reviewable: bool)
        ensures
            reviewable <==> (exact_plan && supported && has_finding && all_eligible),
            !exact_plan || !all_eligible ==> !reviewable,
    {
        test_finding_plan_is_reviewable!(exact_plan, supported, has_finding, all_eligible)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_test_plan_does_not_allow_manual_review() {
        let reviewable = current_test_finding_review_plan(false, true, true, true);
        proof {
            assert(reviewable);
        }
    }
}
