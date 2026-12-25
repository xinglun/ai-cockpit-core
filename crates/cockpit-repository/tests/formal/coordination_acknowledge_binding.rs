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


    struct PendingRequestObservation {
        request_id: u64,
        repository_id: u64,
        target_work_item_id: u64,
        target_generation: u64,
        state: u8,
    }

    struct CurrentRegistrationObservation {
        work_item_id: u64,
        repository_id: u64,
        generation: u64,
    }

    proof fn typed_acknowledgement_requires_exact_request_and_current_owner(
        request: PendingRequestObservation,
        registration: CurrentRegistrationObservation,
        request_id: u64, requested_state: u8,
    )
        ensures
            may_acknowledge_current_request!(
                request, registration => request_id, requested_state
            ) == (request.request_id == request_id
                && registration.work_item_id == request.target_work_item_id
                && registration.repository_id == request.repository_id
                && registration.generation == request.target_generation
                && request.state == requested_state),
    {}

    #[cfg(cockpit_verus_negative)]
    fn stale_request_cannot_be_acknowledged_by_the_new_generation() {
        let admitted = acknowledge_exact_pending_request(true, true, true, false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}
