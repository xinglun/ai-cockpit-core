use vstd::prelude::*;

#[path = "../../src/lifecycle/retry_summary_rule.rs"]
mod rule;

use rule::work_item_retry_summary_route;

verus! {
    fn retry_summary_route(
        checkpointed: bool,
        finish_ready: bool,
        finish_retry_admitted: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (checkpointed || (finish_ready && finish_retry_admitted)),
            route.1 == (finish_ready && finish_retry_admitted),
            route.1 ==> route.0,
    {
        work_item_retry_summary_route!(checkpointed, finish_ready, finish_retry_admitted)
    }

    fn retry_pending_requires_the_current_admitted_summary_state() {
        let checkpointed = retry_summary_route(true, false, false);
        let eligible_finish = retry_summary_route(false, true, true);
        let ineligible_finish = retry_summary_route(false, true, false);
        let other = retry_summary_route(false, false, true);
        proof {
            assert(checkpointed.0 && !checkpointed.1);
            assert(eligible_finish.0 && eligible_finish.1);
            assert(!ineligible_finish.0 && !ineligible_finish.1);
            assert(!other.0 && !other.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn ineligible_finish_can_admit_retry() {
        let ineligible_finish = retry_summary_route(false, true, false);
        proof {
            assert(ineligible_finish.0);
        }
    }
}

fn main() {}
