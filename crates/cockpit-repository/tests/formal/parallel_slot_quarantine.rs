use vstd::prelude::*;

#[path = "../../src/repository_facade/parallel_slot_leases/quarantine_rule.rs"]
mod rule;
use rule::{allow_archive_slot_inventory, exact_healthy_slot_release, slot_inventory_is_complete};

verus! {
    fn decisions(exact_healthy: bool, duplicate: bool, owner_unknown: bool, has_own: bool)
        -> (result: (bool, bool))
        ensures
            result.0 == (exact_healthy && !duplicate),
            result.1 == (!owner_unknown && !has_own),
    {
        (
            exact_healthy_slot_release!(exact_healthy, duplicate),
            allow_archive_slot_inventory!(owner_unknown, has_own),
        )
    }

    fn quarantined_owner_does_not_erase_exact_release_or_prove_archive() {
        let known = decisions(true, false, true, false);
        let unknown = decisions(false, false, true, false);
        let ambiguous = decisions(true, true, true, false);
        let clean = decisions(false, false, false, false);
        proof {
            assert(known.0 && !known.1);
            assert(!unknown.0 && !unknown.1);
            assert(!ambiguous.0 && !ambiguous.1);
            assert(!clean.0 && clean.1);
        }
    }

    fn observe_inventory(
        healthy: usize, quarantined: usize, legacy: usize, has_own: bool,
    ) -> (result: (usize, bool, bool))
        ensures
            result.0 == healthy,
            result.1 == (quarantined == 0 && legacy == 0),
            result.2 == (quarantined == 0 && !has_own),
            quarantined > 0 ==> !result.1 && !result.2,
            legacy > 0 ==> !result.1,
    {
        let complete = slot_inventory_is_complete!(quarantined, legacy);
        (healthy, complete, allow_archive_slot_inventory!(quarantined != 0, has_own))
    }

    fn known_legacy_occupancy_is_not_unknown_ownership() {
        let known_other = observe_inventory(1, 0, 1, false);
        let known_own = observe_inventory(1, 0, 1, true);
        let unknown = observe_inventory(1, 1, 0, false);
        proof {
            assert(!known_other.1 && known_other.2);
            assert(!known_own.1 && !known_own.2);
            assert(!unknown.1 && !unknown.2);
        }
    }

    #[cfg(cockpit_verus_negative_slot_observation)]
    fn a_visible_healthy_slot_does_not_prove_the_inventory_complete() {
        let observed = observe_inventory(1, 1, 0, false);
        proof { assert(observed.1); }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_unreadable_record_cannot_authorize_release() {
        let unknown = decisions(false, false, true, false);
        proof { assert(unknown.0); }
    }

    #[cfg(cockpit_verus_negative_slot_archive)]
    fn an_unknown_owner_cannot_be_assumed_disjoint_for_archiving() {
        let unknown = decisions(false, false, true, false);
        proof { assert(unknown.1); }
    }

    #[cfg(cockpit_verus_negative_slot_duplicate)]
    fn duplicate_healthy_matches_are_not_an_exact_release() {
        let ambiguous = decisions(true, true, true, false);
        proof { assert(ambiguous.0); }
    }
}

fn main() {}
