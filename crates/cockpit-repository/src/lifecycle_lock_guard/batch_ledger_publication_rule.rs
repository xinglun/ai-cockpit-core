#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PublicationStartup {
    Committed,
    Recover,
    Refuse,
}

macro_rules! publication_startup_route {
    ($recover_pending:expr, $pending:expr) => {
        match ($recover_pending, $pending) {
            (_, false) => PublicationStartup::Committed,
            (true, true) => PublicationStartup::Recover,
            (false, true) => PublicationStartup::Refuse,
        }
    };
}

pub(super) use publication_startup_route;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadMode {
    Ordinary,
    Provider,
    Publishing,
    CommittedOnly,
    PublicStatus,
    PendingStatusHint,
    PublicOutcome,
}

macro_rules! public_outcome_read_mode {
    ($observe_outcome:expr, $requested:expr) => {
        if $observe_outcome {
            ReadMode::PublicOutcome
        } else {
            $requested
        }
    };
}

pub(super) use public_outcome_read_mode;

macro_rules! ordinary_finish_observation_mode {
    ($public_status:expr) => {
        if $public_status {
            ReadMode::PublicStatus
        } else {
            ReadMode::Ordinary
        }
    };
}

pub(super) use ordinary_finish_observation_mode;

macro_rules! publication_read_must_try_lock {
    ($nested:expr, $mode:expr) => {
        $nested || !matches!($mode, ReadMode::Ordinary)
    };
}

pub(super) use publication_read_must_try_lock;

macro_rules! publication_read_can_recover {
    ($mode:expr) => {
        matches!(
            $mode,
            ReadMode::Ordinary | ReadMode::Provider | ReadMode::Publishing
        )
    };
}

pub(super) use publication_read_can_recover;
