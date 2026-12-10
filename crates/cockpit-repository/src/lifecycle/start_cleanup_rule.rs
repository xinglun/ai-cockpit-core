macro_rules! may_schedule_start_cleanup {
    ($prepare:expr, $checkpointed:expr) => {
        !$prepare || $checkpointed
    };
}

pub(super) use may_schedule_start_cleanup;
