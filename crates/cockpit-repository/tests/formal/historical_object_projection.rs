use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/historical_object_projection_rule.rs"]
mod historical_object_projection_rule;
use historical_object_projection_rule::{
    historical_long_source, historical_projection_advance_counter, historical_projection_within_budget, historical_projection_copy_step, historical_projection_copy_completed,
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

    fn projection_counter_advance_saturates_without_wrapping(current: u64, added: u64) -> (updated: u64)
        ensures
            (current as int) + (added as int) <= u64::MAX ==> updated as int == (current as int) + (added as int),
            (current as int) + (added as int) > u64::MAX ==> updated == u64::MAX,
            updated >= current,
    {
        historical_projection_advance_counter!(current, added)
    }

    fn advancing_projection_cannot_admit_overflow_beyond_a_finite_limit(
        prior_entries: u64, added_entries: u64, prior_bytes: u64, added_bytes: u64,
        max_entries: u64, max_bytes: u64, live: bool,
    ) -> (admitted: bool)
        ensures
            max_entries < u64::MAX && max_bytes < u64::MAX ==> (admitted <==> (live
                && (prior_entries as int) + (added_entries as int) <= max_entries
                && (prior_bytes as int) + (added_bytes as int) <= max_bytes)),
            !live ==> !admitted,
    {
        let entries = projection_counter_advance_saturates_without_wrapping(prior_entries, added_entries);
        let bytes = projection_counter_advance_saturates_without_wrapping(prior_bytes, added_bytes);
        historical_projection_within_budget!(entries, bytes, max_entries, max_bytes, live)
    }

    fn copied_byte_count_must_not_overflow_or_exceed_opened_object_size(
        copied: u64, added: u64, expected: u64,
    ) -> (next: Option<u64>)
        ensures next.is_some() <==> ((copied as int) + (added as int) <= expected),
                next.is_some() ==> next.unwrap() as int == (copied as int) + (added as int),
    {
        historical_projection_copy_step!(copied, added, expected)
    }

    fn completed_copy_requires_exact_opened_size_and_current_metadata(
        copied: u64, expected: u64, observed: u64, before_time: u128, after_time: u128,
    ) -> (complete: bool)
        ensures complete <==> copied == expected && observed == copied && before_time == after_time,
    {
        historical_projection_copy_completed!(copied, expected, observed, before_time, after_time)
    }

    #[cfg(cockpit_verus_negative_historical_copy_bound)]
    fn grown_or_wrapped_object_copy_cannot_be_accepted() {
        let grown = copied_byte_count_must_not_overflow_or_exceed_opened_object_size(2,4,5);
        let wrapped = copied_byte_count_must_not_overflow_or_exceed_opened_object_size(u64::MAX,1,u64::MAX);
        proof { assert(grown.is_some() || wrapped.is_some()); }
    }

    #[cfg(cockpit_verus_negative_historical_copy_changed_metadata)]
    fn short_copy_or_changed_metadata_cannot_complete_projection() {
        let short = completed_copy_requires_exact_opened_size_and_current_metadata(4,5,4,10,10);
        let grown = completed_copy_requires_exact_opened_size_and_current_metadata(5,5,6,10,10);
        let changed = completed_copy_requires_exact_opened_size_and_current_metadata(5,5,5,10,11);
        proof { assert(short || grown || changed); }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn over_budget_projection_may_continue() {
        let allowed = historical_projection_within_budget!(2u64, 0u64, 1u64, 1u64, true);
        assert(allowed);
    }
}
