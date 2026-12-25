macro_rules! can_start_with_resolved_store {
    ($shared_store_present:expr, $no_legacy_occupations:expr) => {
        $shared_store_present && $no_legacy_occupations
    };
}

macro_rules! can_release_current_slot {
    ($exact_unambiguous_lease:expr, $holder_identity_matches:expr) => {
        $exact_unambiguous_lease && $holder_identity_matches
    };
}

macro_rules! slot_index_available {
    ($occupied:expr) => {
        !$occupied
    };
}

macro_rules! slot_publication_topology_matches {
    ($holder:expr, $common_path:expr, $common_identity:expr) => {
        $holder && $common_path && $common_identity
    };
}

pub(super) use {
    can_release_current_slot, can_start_with_resolved_store, slot_index_available,
    slot_publication_topology_matches,
};
