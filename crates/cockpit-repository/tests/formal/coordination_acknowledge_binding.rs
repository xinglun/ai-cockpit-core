use vstd::prelude::*;

#[path = "../../src/coordination_acknowledge_rule.rs"]
mod rule;

use rule::may_acknowledge_current_request;

verus! {
    fn acknowledge_exact_pending_request(
        request_matches: bool,
        target_matches: bool,
        repository_matches: bool,
        current_generation: bool,
        still_requested: bool,
    ) -> (admitted: bool)
        ensures
            admitted <==> (
                request_matches && target_matches && repository_matches
                    && current_generation && still_requested
            ),
            admitted ==> current_generation && still_requested,
    {
        may_acknowledge_current_request!(
            request_matches,
            target_matches,
            repository_matches,
            current_generation,
            still_requested
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_request_cannot_be_acknowledged_by_the_new_generation() {
        let admitted = acknowledge_exact_pending_request(true, true, true, false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}
