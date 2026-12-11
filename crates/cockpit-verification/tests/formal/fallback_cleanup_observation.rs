use vstd::prelude::*;

#[path = "../../src/execution/fallback_cleanup_rule.rs"]
mod fallback_cleanup_rule;

#[path = "../../src/timeout_cleanup_reconciliation_rule.rs"]
mod timeout_cleanup_reconciliation_rule;

use timeout_cleanup_reconciliation_rule::reconcile_timed_out_descendant_fallback;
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

    fn only_bound_terminal_descendant_fallback_can_reconcile(
        descendant_only: bool,
        same_terminal_node: bool,
        verified_kernel_boundary: bool,
        bound_managed_stop: bool,
    ) -> (allowed: bool)
        ensures allowed <==> (descendant_only && same_terminal_node && verified_kernel_boundary && bound_managed_stop),
    {
        reconcile_timed_out_descendant_fallback!(descendant_only, same_terminal_node, verified_kernel_boundary, bound_managed_stop)
    }

    #[cfg(cockpit_verus_negative_managed_timeout_binding)]
    fn another_nodes_stop_cannot_discharge_cleanup_uncertainty() {
        let allowed = only_bound_terminal_descendant_fallback_can_reconcile(true, false, true, true);
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative_managed_timeout_kernel)]
    fn unverified_kernel_supervisor_cannot_discharge_cleanup_uncertainty() {
        let allowed = only_bound_terminal_descendant_fallback_can_reconcile(true, true, false, true);
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative)]
    fn directly_reaped_without_managed_recheck_cannot_discharge_forced_stop() {
        let unknown = uncertainty_keeps_direct_child_pipe_and_managed_recheck_distinct(true, false, true, false);
        proof { assert(!unknown); }
    }
}

fn main() {}
