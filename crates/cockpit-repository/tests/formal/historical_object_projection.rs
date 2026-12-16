use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/historical_object_projection_rule.rs"]
mod historical_object_projection_rule;
use historical_object_projection_rule::{
    historical_legacy_linked_source, historical_projection_within_budget,
};

verus! {
    proof fn staging_admission_requires_all_exact_bounds(
        entries: u64,
        bytes: u64,
        max_entries: u64,
        max_bytes: u64,
        live: bool,
    ) {
        let allowed = historical_projection_within_budget!(
            entries, bytes, max_entries, max_bytes, live
        );
        assert(allowed == (entries <= max_entries && bytes <= max_bytes && live));
    }

    proof fn no_legacy_source_route_for_long_or_non_linked_inputs(path_len: usize, plain_git_file: bool) {
        let legacy = historical_legacy_linked_source!(path_len, plain_git_file);
        assert(legacy == (plain_git_file && path_len <= 200));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn over_budget_projection_may_continue() {
        let allowed = historical_projection_within_budget!(2u64, 0u64, 1u64, 1u64, true);
        assert(allowed);
    }
}
