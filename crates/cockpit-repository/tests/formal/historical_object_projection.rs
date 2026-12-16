use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/historical_object_projection_rule.rs"]
mod historical_object_projection_rule;
use historical_object_projection_rule::{
    historical_long_source, historical_projection_within_budget,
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

    proof fn projections_preserve_existing_short_source_dispatch(path_len: usize) {
        let project = historical_long_source!(path_len);
        assert(project == (path_len > 200));
        assert(!historical_long_source!(200usize));
        assert(historical_long_source!(201usize));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn over_budget_projection_may_continue() {
        let allowed = historical_projection_within_budget!(2u64, 0u64, 1u64, 1u64, true);
        assert(allowed);
    }
}
