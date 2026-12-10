macro_rules! may_record_bound_impact {
    ($repository_matches:expr, $current_generation:expr, $digest_not_supplied:expr, $digests_match:expr) => {
        $repository_matches && $current_generation && ($digest_not_supplied || $digests_match)
    };
}

pub(super) use may_record_bound_impact;
