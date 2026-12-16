macro_rules! may_finish_migration {
    ($intent_matches:expr, $receipt_matches:expr) => {
        $intent_matches && $receipt_matches
    };
}

macro_rules! is_recorded_migration_member {
    ($exact_before:expr, $next_in_prefix:expr, $exact_after:expr) => {
        $exact_before || ($next_in_prefix && $exact_after)
    };
}

macro_rules! may_resume_migration {
    ($original_approval_matches:expr, $pending_pointer_matches:expr) => {
        $original_approval_matches && $pending_pointer_matches
    };
}
pub(super) use {is_recorded_migration_member, may_finish_migration, may_resume_migration};
