use vstd::prelude::*;

#[path = "../../src/work_item_selection/conflict_rule.rs"]
mod rule;
use rule::explain_parallel_pr_conflict;

verus! {
    fn only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(current: bool, distinct: usize) -> (takeover: bool)
        ensures
            takeover <==> current && distinct >= 2,
            !current || distinct < 2 ==> !takeover,
    {
        explain_parallel_pr_conflict!(current, distinct)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_conflict_or_lone_work_item_cannot_request_takeover() {
        let stale = only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(false, 2);
        let lone = only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(true, 1);
        proof { assert(stale || lone); }
    }
}
