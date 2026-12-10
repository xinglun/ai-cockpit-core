use vstd::prelude::*;

#[path = "../../src/execution/fallback_cleanup_rule.rs"]
mod fallback_cleanup_rule;

use fallback_cleanup_rule::fallback_cleanup_unconfirmed;

verus! {
    fn uncertainty_keeps_direct_child_pipe_and_managed_recheck_distinct(
        direct_reaped: bool,
        pipe_unconfirmed: bool,
        stopped: bool,
        managed_recheck: bool,
    ) -> (unknown: bool)
        ensures unknown <==> (!direct_reaped || pipe_unconfirmed || (stopped && !managed_recheck))
    {
        fallback_cleanup_unconfirmed!(direct_reaped, pipe_unconfirmed, stopped, managed_recheck)
    }

    #[cfg(cockpit_verus_negative)]
    fn directly_reaped_without_managed_recheck_cannot_discharge_forced_stop() {
        let unknown = uncertainty_keeps_direct_child_pipe_and_managed_recheck_distinct(true, false, true, false);
        proof { assert(!unknown); }
    }
}

fn main() {}
