use vstd::prelude::*;

#[path = "../../src/resource_claim_rule.rs"]
mod rule;

use rule::resource_claims_conflict;

verus! {
    fn conflict(
        same_resource: bool,
        request_exclusive: bool,
        held_exclusive: bool,
        request_serial: bool,
        held_serial: bool,
    ) -> (blocked: bool)
        ensures
            !same_resource ==> !blocked,
            same_resource && (request_exclusive || held_exclusive || request_serial || held_serial) ==> blocked,
            same_resource && !(request_exclusive || held_exclusive || request_serial || held_serial) ==> !blocked,
    {
        resource_claims_conflict!(same_resource, request_exclusive, held_exclusive, request_serial, held_serial)
    }

    #[cfg(cockpit_verus_negative)]
    fn disjoint_claim_is_blocked() {
        let blocked = conflict(false, true, true, true, true);
        proof {
            assert(blocked);
        }
    }
}

fn main() {}
