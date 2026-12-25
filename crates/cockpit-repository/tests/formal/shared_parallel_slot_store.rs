use vstd::prelude::*;

#[path = "../../src/repository_facade/parallel_slot_leases/shared_admission_rule.rs"]
mod rule;

use rule::{can_release_current_slot, can_start_with_resolved_store, slot_index_available, slot_publication_topology_matches};

verus! {
    fn shared_slot_requires_resolved_legacy_and_a_vacant_index(
        common_store_established: bool,
        legacy_settled: bool,
        occupied_under_lock: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (common_store_established && legacy_settled && !occupied_under_lock),
    {
        can_start_with_resolved_store!(common_store_established, legacy_settled)
            && slot_index_available!(occupied_under_lock)
    }

    fn shared_release_requires_exact_original_holder(
        unambiguous_lease: bool,
        holder_identity_matches: bool,
    ) -> (released: bool)
        ensures released <==> (unambiguous_lease && holder_identity_matches),
    {
        can_release_current_slot!(unambiguous_lease, holder_identity_matches)
    }

    fn shared_slot_publication_requires_exact_topology(
        holder: bool, common_path: bool, common_identity: bool,
    ) -> (matches: bool)
        ensures matches <==> (holder && common_path && common_identity),
    {
        slot_publication_topology_matches!(holder, common_path, common_identity)
    }

    #[cfg(cockpit_verus_negative_shared_slot_publication)]
    fn changed_shared_slot_topology_cannot_validate_publication() {
        let published = slot_publication_topology_matches!(true, true, false);
        proof {
            assert(published);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn occupied_shared_index_cannot_be_admitted_by_a_second_worktree() {
        let admitted = shared_slot_requires_resolved_legacy_and_a_vacant_index(true, true, true);
        proof {
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_shared_slot_holder)]
    fn replacement_worktree_cannot_release_original_lease() {
        let released = shared_release_requires_exact_original_holder(true, false);
        proof {
            assert(released);
        }
    }
}
