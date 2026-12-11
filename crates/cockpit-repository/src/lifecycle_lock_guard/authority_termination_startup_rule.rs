#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriterPurpose {
    Competing,
    ExactFinish,
    TerminateAuthority,
    OptionalCleanupObservation,
}

macro_rules! retain_pending_during_authority_termination {
    ($purpose:expr) => {
        matches!($purpose, WriterPurpose::TerminateAuthority)
    };
}

pub(super) use retain_pending_during_authority_termination;
