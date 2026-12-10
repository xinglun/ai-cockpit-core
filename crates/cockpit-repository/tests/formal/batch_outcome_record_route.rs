use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_outcome_record_rule.rs"]
mod rule;
use rule::{BatchOutcomeRecordRoute, batch_outcome_record_route};

verus! {
    #[verifier::external_type_specification]
    struct BatchOutcomeRecordRouteSpec<T>(BatchOutcomeRecordRoute<T>);

    fn batch_outcome_write_route(
        reserved: Result<(), ()>,
        prior_exact_payload: Option<bool>,
    ) -> (route: Result<BatchOutcomeRecordRoute<bool>, ()>)
        ensures
            reserved.is_err() ==> route.is_err(),
            (reserved.is_ok() && prior_exact_payload.is_none()) <==>
                matches!(route, Ok(BatchOutcomeRecordRoute::Append)),
            (reserved.is_ok() && prior_exact_payload == Some(true)) <==>
                matches!(route, Ok(BatchOutcomeRecordRoute::Replay(true))),
            (reserved.is_ok() && prior_exact_payload == Some(false)) <==>
                matches!(route, Ok(BatchOutcomeRecordRoute::Conflict)),
    {
        batch_outcome_record_route!(reserved, prior_exact_payload, prior => prior)
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_result_cannot_append_after_reserved_attempt() {
        let route = batch_outcome_write_route(Ok(()), Some(false));
        proof {
            assert(matches!(route, Ok(BatchOutcomeRecordRoute::Append)));
        }
    }
}
