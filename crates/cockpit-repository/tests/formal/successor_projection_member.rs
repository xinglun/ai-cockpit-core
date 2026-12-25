use vstd::prelude::*;

#[path = "../../src/lifecycle/successor_projection_member_rule.rs"]
mod rule;

use rule::successor_projection_member_route;

verus! {
    ghost struct MemberObservation {
        bytes: Seq<u8>,
        observed_digest: Seq<u8>,
    }

    spec fn observed_bytes(current: Option<MemberObservation>) -> Option<Seq<u8>> {
        match current {
            Some(value) => Some(value.bytes),
            None => None,
        }
    }

    spec fn observed_digest(current: Option<MemberObservation>) -> Option<Seq<u8>> {
        match current {
            Some(value) => Some(value.observed_digest),
            None => None,
        }
    }

    spec fn exact_projected(current: Option<Seq<u8>>, projected: Seq<u8>) -> bool {
        current == Some(projected)
    }

    spec fn exact_observed_digest(observed: Option<Seq<u8>>, expected: Option<Seq<u8>>) -> bool {
        observed == expected
    }

    proof fn member_route(
        current: Option<MemberObservation>, projected: Seq<u8>, expected_before: Option<Seq<u8>>,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (observed_bytes(current) == Some(projected)),
            route.1 == (
                observed_bytes(current) != Some(projected)
                    && observed_digest(current) == expected_before
            ),
            !(route.0 && route.1),
            observed_bytes(current).is_some() == observed_digest(current).is_some(),
    {
        successor_projection_member_route!(
            observed_bytes(current), projected, observed_digest(current), expected_before,
            current_value, projected_value => exact_projected(current_value, projected_value),
            observed, expected => exact_observed_digest(observed, expected)
        )
    }

    proof fn successor_projection_resumes_without_replacing_a_foreign_member() {
        let applied = member_route(Some(MemberObservation {
            bytes: seq![5u8], observed_digest: seq![10u8],
        }), seq![5u8], Some(seq![9u8]));
        let exact_before = member_route(Some(MemberObservation {
            bytes: seq![4u8], observed_digest: seq![9u8],
        }), seq![5u8], Some(seq![9u8]));
        let foreign = member_route(Some(MemberObservation {
            bytes: seq![8u8], observed_digest: seq![12u8],
        }), seq![5u8], Some(seq![9u8]));
        assert(seq![4u8][0] != seq![5u8][0]);
        assert(seq![8u8][0] != seq![5u8][0]);
        assert(seq![12u8][0] != seq![9u8][0]);
        assert(applied.0 && !applied.1);
        assert(!exact_before.0 && exact_before.1);
        assert(!foreign.0 && !foreign.1);
    }

    #[cfg(cockpit_verus_negative_successor_full_observation)]
    proof fn same_prefix_foreign_member_cannot_publish() {
        let current = MemberObservation {
            bytes: seq![1u8, 8u8], observed_digest: seq![2u8, 12u8],
        };
        let projected = seq![1u8, 5u8];
        let before = seq![2u8, 9u8];
        assert(current.bytes[1] == 8u8 && projected[1] == 5u8);
        assert(current.observed_digest[1] == 12u8 && before[1] == 9u8);
        assert(current.bytes != projected && current.observed_digest != before);
        let route = member_route(Some(current), projected, Some(before));
        assert(route.0 || route.1);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_foreign_successor_member_is_overwritten() {
        let current = MemberObservation {
            bytes: seq![8u8], observed_digest: seq![12u8],
        };
        let projected = seq![5u8];
        let before = seq![9u8];
        assert(current.bytes[0] != projected[0]);
        assert(current.observed_digest[0] != before[0]);
        let foreign = member_route(Some(current), projected, Some(before));
        assert(foreign.1);
    }
}

fn main() {}
