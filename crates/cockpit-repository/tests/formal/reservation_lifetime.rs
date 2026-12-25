use vstd::prelude::*;

#[path = "../../src/reservation_lifetime_rule.rs"]
mod rule;

use rule::{reservation_claim_route, reservation_release_writes};

verus! {
    fn claim_route(
        record_present: bool,
        exact_live_replay: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == !record_present,
            route.1 == (record_present && exact_live_replay),
    {
        reservation_claim_route!(record_present, exact_live_replay)
    }

    fn release_writes(
        current_exact_binding: bool,
        admitted: bool,
        is_live: bool,
    ) -> (write: bool)
        ensures
            write == (current_exact_binding && admitted && is_live),
    {
        reservation_release_writes!(current_exact_binding, admitted, is_live)
    }

    enum ReservationState {
        Absent,
        Live(u64),
        Released(u64),
    }

    enum ReleaseObservation {
        Committed,
        Unchanged,
        Unknown,
    }

    fn committed_release_cannot_reopen_the_id(
        original: u64,
        later: u64,
        current_exact_binding: bool,
        admitted: bool,
        observation: ReleaseObservation,
        delayed_exact_binding: bool,
        delayed_admitted: bool,
    ) {
        let previous = ReservationState::Live(original);
        let write = release_writes(
            current_exact_binding, admitted, matches!(previous, ReservationState::Live(_)),
        );
        let committed = if write {
            match observation {
                ReleaseObservation::Committed => Some(ReservationState::Released(original)),
                ReleaseObservation::Unchanged => Some(previous),
                ReleaseObservation::Unknown => None,
            }
        } else {
            Some(previous)
        };
        proof {
            assert(write && matches!(observation, ReleaseObservation::Committed)
                ==> committed == Some(ReservationState::Released(original)));
            assert(write && matches!(observation, ReleaseObservation::Unknown)
                ==> committed is None);
            assert(!write || matches!(observation, ReleaseObservation::Unchanged)
                ==> committed == Some(ReservationState::Live(original)));
        }
        if let Some(record) = committed {
            let exact_live_replay = match record {
                ReservationState::Live(identity) => identity == later,
                _ => false,
            };
            let route = claim_route(!matches!(record, ReservationState::Absent), exact_live_replay);
            let delayed_release_writes = release_writes(
                delayed_exact_binding, delayed_admitted, matches!(record, ReservationState::Live(_)),
            );
            proof {
                assert(!route.0);
                assert(matches!(record, ReservationState::Released(_))
                    ==> !route.1 && !delayed_release_writes);
                assert(matches!(record, ReservationState::Released(_))
                    ==> record == ReservationState::Released(original));
            }
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn consumed_id_is_reusable() {
        let route = claim_route(true, false);
        proof {
            assert(route.0);
        }
    }
}

fn main() {}
