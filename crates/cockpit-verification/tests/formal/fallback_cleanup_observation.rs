use vstd::prelude::*;

#[path = "../../src/execution/fallback_cleanup_rule.rs"]
mod fallback_cleanup_rule;

#[path = "../../src/timeout_cleanup_reconciliation_rule.rs"]
mod timeout_cleanup_reconciliation_rule;

use timeout_cleanup_reconciliation_rule::{reconcile_timed_out_descendant_fallback, terminal_node_custody_matches, terminal_group_custody_matches};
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

    fn timed_out_node_and_group_custody_are_exact(
        spawned: bool,
        reused: bool,
        timed_out: bool,
        active_node: Option<u64>,
        terminal_node: u64,
        active_group: Option<u32>,
        group_id: u32,
        leader: u32,
        leader_ticks: u64,
        group_session: u32,
        supervisor_session: Option<u32>,
        supervisor_group: Option<u32>,
    ) -> (matches: bool)
        ensures
            matches <==> spawned && !reused && timed_out
                && active_node == Some(terminal_node)
                && active_group == Some(group_id) && leader == group_id && leader_ticks > 0
                && supervisor_session == Some(group_session)
                && match supervisor_group { Some(group) => group != group_id, None => false },
    {
        terminal_node_custody_matches!(spawned, reused, timed_out, active_node, terminal_node)
            && terminal_group_custody_matches!(
                active_group, group_id, leader, leader_ticks, group_session, supervisor_session, supervisor_group
            )
    }

    #[cfg(cockpit_verus_negative_exact_timeout_custody)]
    fn other_group_cannot_match_timed_out_node_custody() {
        let matches = timed_out_node_and_group_custody_are_exact(
            true, false, true, Some(5), 5, Some(7), 8, 8, 1, 4, Some(4), Some(3),
        );
        proof { assert(matches); }
    }

    #[cfg(cockpit_verus_negative_missing_supervisor_group)]
    fn unknown_supervisor_group_cannot_match_timed_out_node_custody() {
        let matches = timed_out_node_and_group_custody_are_exact(
            true, false, true, Some(5), 5, Some(7), 7, 7, 1, 4, Some(4), None,
        );
        proof { assert(matches); }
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
