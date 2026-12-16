#[path = "../../src/isolated_tree_snapshot/selection_rule.rs"]
mod selection_rule;
use selection_rule::exact_snapshot_observed;
use vstd::prelude::*;

verus! {
proof fn snapshot_acceptance_requires_paths_and_raw_blob_identities(paths: bool, hashes: bool)
    ensures exact_snapshot_observed!(paths, hashes) == (paths && hashes),
        !exact_snapshot_observed!(false, hashes),
        !exact_snapshot_observed!(paths, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn exact_blob_hashes_without_exact_paths_can_be_a_snapshot() {
    let verified = exact_snapshot_observed!(false, true);
    assert(verified);
}
}
