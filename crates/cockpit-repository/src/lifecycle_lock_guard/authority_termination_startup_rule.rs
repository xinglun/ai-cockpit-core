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
