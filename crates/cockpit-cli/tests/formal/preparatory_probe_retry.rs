use vstd::prelude::*;

#[path = "../../src/dependency_audit/scan_retry_rule.rs"]
mod rule;

use rule::may_retry_complete_empty_scan;

verus! {
    fn retry_requires_complete_success_and_remaining_budget(
        initial: bool,
        successful_complete_probe: bool,
        empty: bool,
        same_binding: bool,
        within_deadline: bool,
    ) -> (retry: bool)
        ensures retry <==> initial && successful_complete_probe && empty && same_binding && within_deadline,
    {
        may_retry_complete_empty_scan!(
            initial, successful_complete_probe, empty, same_binding, within_deadline
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_probe_cannot_retry() {
        let retry = retry_requires_complete_success_and_remaining_budget(true, false, true, true, true);
        proof { assert(retry); }
    }
}

fn main() {}
