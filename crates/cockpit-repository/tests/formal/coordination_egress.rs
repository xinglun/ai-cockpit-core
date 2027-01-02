use vstd::prelude::*;

#[path = "../../src/coordination_egress_rule.rs"]
mod rule;

use rule::preserve_coordination_result;

verus! {
    fn committed_result_survives_projection_failure(
        receipt: u64,
        projection: Result<u64, u64>,
    ) -> (reply: (u64, Option<u64>, Option<u64>))
        ensures
            reply.0 == receipt,
            match projection {
                Ok(value) => reply.1 == Some(value) && reply.2.is_none(),
                Err(reason) => reply.1.is_none() && reply.2 == Some(reason),
            },
    {
        preserve_coordination_result!(receipt, projection)
    }

    #[cfg(cockpit_verus_negative)]
    fn projection_failure_replaces_committed_receipt() {
        let reply = committed_result_survives_projection_failure(42, Err(11));
        proof {
            assert(reply.0 != 42);
        }
    }

    spec fn typed_egress<R, P, E>(receipt: R, projection: Result<P, E>)
        -> (R, Option<P>, Option<E>)
    {
        preserve_coordination_result!(receipt, projection)
    }

    spec fn reconstruct_projection<P, E>(value: Option<P>, diagnostic: Option<E>)
        -> Option<Result<P, E>>
    {
        match (value, diagnostic) {
            (Some(payload), None) => Some(Ok(payload)),
            (None, Some(reason)) => Some(Err(reason)),
            _ => None,
        }
    }

    proof fn typed_egress_is_lossless<R, P, E>(receipt: R, projection: Result<P, E>) {
        let reply = typed_egress(receipt, projection);
        assert(reply.0 == receipt);
        assert(reply.1.is_some() != reply.2.is_some());
        assert(reconstruct_projection(reply.1, reply.2) == Some(projection));
    }

    proof fn successful_empty_payload_and_failure_do_not_collapse() {
        let empty: Result<Option<u64>, u8> = Ok(None);
        let failed: Result<Option<u64>, u8> = Err(9);
        let receipt = seq![1u8, 2u8];
        let success = typed_egress(receipt, empty);
        let error = typed_egress(receipt, failed);
        assert(success.0 == error.0 && success.0 == receipt);
        assert(success.1 == Some(None) && success.2.is_none());
        assert(error.1.is_none() && error.2 == Some(9));
        assert(reconstruct_projection(success.1, success.2) == Some(empty));
        assert(reconstruct_projection(error.1, error.2) == Some(failed));
        assert(success != error);
    }
}
