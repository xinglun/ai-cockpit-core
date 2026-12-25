use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/writer_admission_rule.rs"]
mod rule;
use rule::{WriterAttempt, WriterWaitRoute, writer_wait_route};

verus! {
    #[verifier::external_type_specification]
    struct ExWriterAttempt(WriterAttempt);

    #[verifier::external_type_specification]
    struct ExWriterWaitRoute(WriterWaitRoute);

    fn route(observation: WriterAttempt, has_remaining_budget: bool) -> (result: WriterWaitRoute)
        ensures
            (matches!(result, WriterWaitRoute::Proceed)) == (matches!(observation, WriterAttempt::Acquired)),
            (matches!(result, WriterWaitRoute::Retry)) == ((matches!(observation, WriterAttempt::Occupied)) && has_remaining_budget),
            (matches!(result, WriterWaitRoute::Busy)) == ((matches!(observation, WriterAttempt::Occupied)) && !has_remaining_budget),
    {
        writer_wait_route!(observation, has_remaining_budget)
    }

    fn exhausted_contender_never_enters_writer_or_restarts_waiting() {
        let held = route(WriterAttempt::Occupied, true);
        let exhausted = route(WriterAttempt::Occupied, false);
        let exact_available = route(WriterAttempt::Acquired, false);
        proof {
            assert(matches!(held, WriterWaitRoute::Retry));
            assert(matches!(exhausted, WriterWaitRoute::Busy));
            assert(matches!(exact_available, WriterWaitRoute::Proceed));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_held_writer_cannot_become_the_current_owner_on_timeout() {
        let exhausted = route(WriterAttempt::Occupied, false);
        proof { assert(matches!(exhausted, WriterWaitRoute::Proceed)); }
    }

    #[cfg(cockpit_verus_negative_writer_retry)]
    fn an_exhausted_budget_cannot_retry_an_occupied_writer() {
        let exhausted = route(WriterAttempt::Occupied, false);
        proof { assert(matches!(exhausted, WriterWaitRoute::Retry)); }
    }
}

fn main() {}
