use vstd::prelude::*;

#[path = "../../src/governance_reachability.rs"]
mod rule;

use rule::{
    PreparedStartExit, PreparedStartRoute, automatic_edge_progresses, prepared_start_exit,
    prepared_start_route,
};

verus! {
    #[verifier::external_type_specification]
    pub struct PreparedStartRouteSpec(PreparedStartRoute);

    #[verifier::external_type_specification]
    pub struct PreparedStartExitSpec(PreparedStartExit);

    fn select_prepared_start_route(
        allows_implementation: bool,
        has_blockers: bool,
        needs_human_review: bool,
        committed: bool,
        status_read: bool,
    ) -> (result: (PreparedStartRoute, PreparedStartExit))
        ensures
            result.0 is Checkpoint <==> allows_implementation && !has_blockers && !needs_human_review,
            result.0 is HumanReview <==> needs_human_review,
            result.0 is Blocked <==> !needs_human_review && (!allows_implementation || has_blockers),
            result.1 is AwaitOwnerReview <==> result.0 is HumanReview,
            result.1 is RecheckPreflight <==> result.0 is Blocked,
            result.1 is RecoverCheckpoint <==> (result.0 is Checkpoint && !committed),
            result.1 is RefreshStatus <==> (result.0 is Checkpoint && committed && !status_read),
            result.1 is ImplementationReady <==> (result.0 is Checkpoint && committed && status_read),
    {
        let route = prepared_start_route!(allows_implementation, has_blockers, needs_human_review);
        let exit = prepared_start_exit!(route, committed, status_read);
        (route, exit)
    }

    fn check_automatic_edge_progress(from_rank: usize, to_rank: usize) -> (progress: bool)
        ensures
            progress <==> to_rank < from_rank,
            progress ==> (to_rank as int) + 1 <= (from_rank as int),
            from_rank == to_rank ==> !progress,
    {
        automatic_edge_progresses!(from_rank, to_rank)
    }

    proof fn decreasing_automatic_path_is_bounded(ranks: Seq<nat>, steps: nat)
        requires
            steps < ranks.len(),
            forall|i: int| 0 < i <= steps ==> #[trigger] ranks[i] < ranks[i - 1],
        ensures
            ranks[steps as int] + steps <= ranks[0],
        decreases steps,
    {
        if steps > 0 {
            decreasing_automatic_path_is_bounded(ranks, (steps - 1) as nat);
            assert(ranks[steps as int] < ranks[(steps - 1) as int]);
        }
    }

    #[cfg(cockpit_verus_negative_automatic_progress)]
    fn an_automatic_self_loop_is_admissible() {
        let progress = check_automatic_edge_progress(1, 1);
        proof {
            assert(progress);
        }
    }

    fn automatic_recovery_with_healthy_alternate_exit_is_admissible(
        preflight_rank: usize,
        checkpoint_rank: usize,
        pending_recovery_rank: usize,
        ready_rank: usize,
    ) -> (admissible: bool)
        ensures
            !admissible,
    {
        check_automatic_edge_progress(preflight_rank, checkpoint_rank)
            && check_automatic_edge_progress(checkpoint_rank, pending_recovery_rank)
            && check_automatic_edge_progress(pending_recovery_rank, preflight_rank)
            && check_automatic_edge_progress(checkpoint_rank, ready_rank)
    }

    #[cfg(cockpit_verus_negative_reachable_retry)]
    fn a_reachable_automatic_retry_cycle_with_good_alternate_exit_can_pass() {
        let admissible = automatic_recovery_with_healthy_alternate_exit_is_admissible(3, 2, 1, 0);
        proof {
            assert(admissible);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_blocked_preflight_can_start_implementation() {
        let (route, _) = select_prepared_start_route(true, true, false, false, false);
        proof {
            assert(route is Checkpoint);
        }
    }
}

fn main() {}
