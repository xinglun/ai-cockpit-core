use vstd::prelude::*;

#[path = "../../src/collaboration/composition_target_observation/rule.rs"]
mod rule;
use rule::target_allows_start;
#[path = "../../../cockpit-git/src/topology_path_pair_rule.rs"]
mod topology_pair_rule;
use topology_pair_rule::topology_path_pair_route;

verus! {
    fn only_known_matching_target_can_authorize(known: bool, matches_expected: bool) -> (allowed: bool)
        ensures allowed <==> (known && matches_expected),
    {
        target_allows_start!(known, matches_expected)
    }

    fn topology_pair_uses_only_a_complete_current_capture(
        capture_ok: bool, known_exit: bool, before_deadline: bool, complete_success_pair: bool,
        contradictory_root: bool,
    ) -> (route: u8)
        ensures
            (route == 0) <==> (!capture_ok || !known_exit || !before_deadline),
            (route == 1) <==> (capture_ok && known_exit && before_deadline && !contradictory_root && complete_success_pair),
            (route == 2) <==> (capture_ok && known_exit && before_deadline && !contradictory_root && !complete_success_pair),
            (route == 3) <==> (capture_ok && known_exit && before_deadline && contradictory_root),
    {
        topology_path_pair_route!(capture_ok, known_exit, before_deadline, complete_success_pair, contradictory_root)
    }

    #[cfg(cockpit_verus_negative_topology_pair_completion)]
    proof fn unknown_or_failed_capture_cannot_retry() {
        let route = topology_path_pair_route!(false, false, true, false, false);
        assert(route == 2);
    }

    #[cfg(cockpit_verus_negative_topology_pair_expiry)]
    proof fn expired_complete_pair_cannot_be_adopted() {
        let route = topology_path_pair_route!(true, true, false, true, false);
        assert(route == 1);
    }

    #[cfg(cockpit_verus_negative_topology_pair_root_conflict)]
    proof fn contradictory_root_cannot_retry_legacy() {
        let route = topology_path_pair_route!(true, true, true, false, true);
        assert(route == 2);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_target_cannot_authorize_even_with_a_prior_match() {
        assert(target_allows_start!(false, true));
    }
}
