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
}
