#[derive(Clone, Copy)]
pub(super) enum WriterAttempt {
    Acquired,
    Occupied,
}

pub(super) enum WriterWaitRoute {
    Proceed,
    Retry,
    Busy,
}

macro_rules! writer_wait_route {
    ($observation:expr, $has_remaining_budget:expr) => {
        match $observation {
            WriterAttempt::Acquired => WriterWaitRoute::Proceed,
            WriterAttempt::Occupied if $has_remaining_budget => WriterWaitRoute::Retry,
            WriterAttempt::Occupied => WriterWaitRoute::Busy,
        }
    };
}

pub(super) use writer_wait_route;
