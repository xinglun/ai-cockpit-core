use vstd::prelude::*;

#[path = "../../src/governance_reachability.rs"]
mod rule;

use rule::{
    PreparedStartExit, PreparedStartRoute, automatic_edge_progresses, prepared_start_exit,
    prepared_start_route, prepared_start_decision_facts, human_review_token_bytes,
    reachable_edge_step, reachable_automatic_edge_nonprogressing,
};

verus! {
    #[verifier::external_type_specification]
    pub struct PreparedStartRouteSpec(PreparedStartRoute);

    #[verifier::external_type_specification]
    pub struct PreparedStartExitSpec(PreparedStartExit);

    enum DecisionState { Green, Yellow, Red }

    fn select_prepared_start_route(
        state: &DecisionState,
        blocker_count: usize,
        review_state: Option<&[u8]>,
        committed: bool,
        status_read: bool,
    ) -> (result: (PreparedStartRoute, PreparedStartExit))
        ensures
            result.0 is Checkpoint <==> (*state == DecisionState::Green || *state == DecisionState::Yellow)
                && blocker_count == 0
                && !(review_state.is_some() && review_state->0@ =~= seq![110u8,101u8,101u8,100u8,115u8,95u8,104u8,117u8,109u8,97u8,110u8,95u8,99u8,111u8,110u8,102u8,105u8,114u8,109u8,97u8,116u8,105u8,111u8,110u8]),
            result.0 is HumanReview <==> review_state.is_some()
                && review_state->0@ =~= seq![110u8,101u8,101u8,100u8,115u8,95u8,104u8,117u8,109u8,97u8,110u8,95u8,99u8,111u8,110u8,102u8,105u8,114u8,109u8,97u8,116u8,105u8,111u8,110u8],
            result.0 is Blocked <==> !(review_state.is_some() && review_state->0@ =~= seq![110u8,101u8,101u8,100u8,115u8,95u8,104u8,117u8,109u8,97u8,110u8,95u8,99u8,111u8,110u8,102u8,105u8,114u8,109u8,97u8,116u8,105u8,111u8,110u8])
                && (*state == DecisionState::Red || blocker_count != 0),
            result.1 is AwaitOwnerReview <==> result.0 is HumanReview,
            result.1 is RecheckPreflight <==> result.0 is Blocked,
            result.1 is RecoverCheckpoint <==> (result.0 is Checkpoint && !committed),
            result.1 is RefreshStatus <==> (result.0 is Checkpoint && committed && !status_read),
            result.1 is ImplementationReady <==> (result.0 is Checkpoint && committed && status_read),
    {
        let (allows, blocked, needs_review) = prepared_start_decision_facts!(state, blocker_count, review_state);
        let expected = human_review_token_bytes!();
        proof {
            assert(expected@ =~= seq![110u8,101u8,101u8,100u8,115u8,95u8,104u8,117u8,109u8,97u8,110u8,95u8,99u8,111u8,110u8,102u8,105u8,114u8,109u8,97u8,116u8,105u8,111u8,110u8]);
            if needs_review {
                assert(review_state.is_some());
                let review = review_state->0;
                assert(review@.len() == expected@.len());
                assert forall|i: int| 0 <= i < 24 implies review@[i] == expected@[i] by {
                    assert(i == 0 || i == 1 || i == 2 || i == 3 || i == 4 || i == 5 || i == 6 || i == 7 || i == 8 || i == 9 || i == 10 || i == 11 || i == 12 || i == 13 || i == 14 || i == 15 || i == 16 || i == 17 || i == 18 || i == 19 || i == 20 || i == 21 || i == 22 || i == 23);
                }
                assert(review@ =~= expected@);
            }
        }
        let route = prepared_start_route!(allows, blocked, needs_review);
        let exit = prepared_start_exit!(route, committed, status_read);
        (route, exit)
    }

    enum GovernanceContinuation { Automatic, ExplicitResume }

    proof fn graph_expansion_adds_only_destination_of_reachable_origin<S>(
        discovered: Set<S>, origin: S, destination: S,
    ) -> (expanded: Set<S>)
        ensures expanded == if discovered.contains(origin) {
            discovered.insert(destination)
        } else { discovered },
    {
        let mut expanded = discovered;
        reachable_edge_step!(origin, destination,
            |from| discovered.contains(from), |to| { expanded = discovered.insert(to); });
        expanded
    }

    spec fn rank_at<S>(ranks: Map<S, usize>, node: S) -> usize { ranks[node] }

    proof fn actual_reachable_automatic_edge_requires_strict_rank<S>(
        continuation: GovernanceContinuation, from: S, to: S,
        reachable: Set<S>, ranks: Map<S, usize>,
    ) -> (nonprogressing: bool)
        ensures nonprogressing <==> continuation is Automatic && reachable.contains(from)
            && ranks[to] >= ranks[from],
    {
        reachable_automatic_edge_nonprogressing!(
            continuation, from, to,
            |origin| reachable.contains(origin), |node| rank_at(ranks, node),
            |from_rank, to_rank| automatic_edge_progresses!(from_rank, to_rank)
        )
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

    proof fn automatic_recovery_with_healthy_alternate_exit_is_admissible(
        preflight_rank: usize,
        checkpoint_rank: usize,
        pending_recovery_rank: usize,
        ready_rank: usize,
    ) -> (admissible: bool)
        ensures !admissible,
    {
        let reachable = Set::empty().insert(0u8);
        let reachable = graph_expansion_adds_only_destination_of_reachable_origin(reachable, 0u8, 1u8);
        let reachable = graph_expansion_adds_only_destination_of_reachable_origin(reachable, 1u8, 2u8);
        let reachable = graph_expansion_adds_only_destination_of_reachable_origin(reachable, 1u8, 3u8);
        let ranks = Map::empty().insert(0u8, preflight_rank).insert(1u8, checkpoint_rank)
            .insert(2u8, pending_recovery_rank).insert(3u8, ready_rank);
        let first = actual_reachable_automatic_edge_requires_strict_rank(GovernanceContinuation::Automatic, 0u8, 1u8, reachable, ranks);
        let second = actual_reachable_automatic_edge_requires_strict_rank(GovernanceContinuation::Automatic, 1u8, 2u8, reachable, ranks);
        let retry = actual_reachable_automatic_edge_requires_strict_rank(GovernanceContinuation::Automatic, 2u8, 0u8, reachable, ranks);
        let success = actual_reachable_automatic_edge_requires_strict_rank(GovernanceContinuation::Automatic, 1u8, 3u8, reachable, ranks);
        !first && !second && !retry && !success
    }

    #[cfg(cockpit_verus_negative_reachable_retry)]
    proof fn a_reachable_automatic_retry_cycle_with_good_alternate_exit_can_pass() {
        let admissible = automatic_recovery_with_healthy_alternate_exit_is_admissible(3, 2, 1, 0);
        assert(admissible);
    }

    #[cfg(cockpit_verus_negative)]
    fn a_blocked_preflight_can_start_implementation() {
        let (route, _) = select_prepared_start_route(&DecisionState::Green, 1, None, false, false);
        proof {
            assert(route is Checkpoint);
        }
    }
}

fn main() {}
