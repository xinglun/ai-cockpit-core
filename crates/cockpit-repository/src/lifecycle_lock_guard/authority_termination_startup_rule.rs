#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriterPurpose {
    Competing,
    ExactFinish,
    TerminateAuthority,
    OptionalCleanupObservation,
    ParallelCoordination,
}

macro_rules! retain_pending_during_authority_termination {
    ($purpose:expr) => {
        matches!($purpose, WriterPurpose::TerminateAuthority)
    };
}

pub(super) use retain_pending_during_authority_termination;

macro_rules! retain_pending_during_parallel_coordination {
    ($purpose:expr) => {
        matches!($purpose, WriterPurpose::ParallelCoordination)
    };
}

pub(super) use retain_pending_during_parallel_coordination;

macro_rules! writer_pending_publication {
    ($purpose:expr) => {
        if matches!($purpose, WriterPurpose::OptionalCleanupObservation)
            || retain_pending_during_parallel_coordination!($purpose)
            || retain_pending_during_authority_termination!($purpose)
        {
            PendingPublication::Hold
        } else {
            PendingPublication::Recover
        }
    };
}

pub(super) use writer_pending_publication;
