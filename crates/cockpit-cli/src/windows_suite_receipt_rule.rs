macro_rules! may_record_windows_suite {
    ($current_revision_bound:expr, $shards_required:expr, $first_passed:expr, $second_passed:expr) => {
        $current_revision_bound && (!$shards_required || ($first_passed && $second_passed))
    };
}

pub(super) use may_record_windows_suite;
