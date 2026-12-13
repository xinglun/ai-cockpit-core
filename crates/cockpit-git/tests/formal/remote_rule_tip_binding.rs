use vstd::prelude::*;

#[path = "../../src/remote_branch_file/rule.rs"]
mod rule;
use rule::remote_rule_tip_is_current;

verus! {
    fn effective_bytes_require_the_same_live_and_fetched_tip(
        observed: u64, fetched: u64, latest: u64,
    ) -> (is_current: bool)
        ensures is_current <==> observed == fetched && observed == latest,
    {
        remote_rule_tip_is_current!(observed, fetched, latest)
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_ref_or_mismatched_fetched_tip_can_be_effective() {
        let changed = effective_bytes_require_the_same_live_and_fetched_tip(1, 1, 2);
        let wrong_fetch = effective_bytes_require_the_same_live_and_fetched_tip(1, 2, 1);
        proof { assert(changed || wrong_fetch); }
    }
}
