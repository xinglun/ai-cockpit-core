macro_rules! may_finish_migration {
    ($recorded_pending:expr, $expected_pending:expr, $recorded_receipt:expr, $expected_receipt:expr, $equal:expr) => {
        may_finish_migration!(
            matches!($recorded_pending, Some(recorded) if ($equal)(recorded, $expected_pending)),
            matches!($recorded_receipt, Some(recorded) if ($equal)(recorded, $expected_receipt))
        )
    };
    ($intent_matches:expr, $receipt_matches:expr) => {
        $intent_matches && $receipt_matches
    };
}

macro_rules! is_recorded_migration_member {
    ($current:expr, $beginning:expr, $next_in_prefix:expr, $target:expr, $equal:expr) => {
        is_recorded_migration_member!(
            ($equal)($current, $beginning),
            $next_in_prefix,
            ($equal)($current, $target)
        )
    };
    ($exact_before:expr, $next_in_prefix:expr, $exact_after:expr) => {
        $exact_before || ($next_in_prefix && $exact_after)
    };
}

macro_rules! migration_prefix_step {
    ($next:expr, $index:expr, $current:expr, $beginning:expr, $target:expr, $equal:expr) => {
        migration_prefix_step!(
            $next,
            $index,
            ($equal)($current, $beginning),
            ($equal)($current, $target)
        )
    };
    ($next:expr, $index:expr, $before:expr, $after:expr) => {{
        let next = $next;
        let index = $index;
        let before = $before;
        let after = $after;
        if after && index == next {
            Some(next + 1)
        } else if is_recorded_migration_member!(before, index == next, after) {
            Some(next)
        } else {
            None
        }
    }};
}

macro_rules! may_resume_migration {
    ($original:expr, $pointer:expr, $expected:expr, $equal:expr) => {
        may_resume_migration!(
            matches!($original, Some(recorded) if ($equal)(recorded, $expected)),
            matches!($pointer, Some(recorded) if ($equal)(recorded, $expected))
        )
    };
    ($original_approval_matches:expr, $pending_pointer_matches:expr) => {
        $original_approval_matches && $pending_pointer_matches
    };
}
pub(super) use {
    is_recorded_migration_member, may_finish_migration, may_resume_migration, migration_prefix_step,
};
