macro_rules! may_schedule_start_cleanup {
    ($prepare:expr, $checkpointed:expr) => {
        $prepare && $checkpointed
    };
}

macro_rules! finish_start_and_schedule_cleanup {
    ($reply:expr, $prepare:expr, $checkpointed:expr) => {
        ($reply, may_schedule_start_cleanup!($prepare, $checkpointed))
    };
}

pub(super) use {finish_start_and_schedule_cleanup, may_schedule_start_cleanup};
