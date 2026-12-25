#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PublicationStartup {
    Committed,
    Recover,
    Hold,
    Refuse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingPublication {
    Recover,
    Hold,
    Refuse,
}

macro_rules! publication_startup_route {
    ($purpose:expr => $pending:expr) => {
        match ($purpose, $pending) {
            (_, false) => PublicationStartup::Committed,
            (PendingPublication::Recover, true) => PublicationStartup::Recover,
            (PendingPublication::Hold, true) => PublicationStartup::Hold,
            (PendingPublication::Refuse, true) => PublicationStartup::Refuse,
        }
    };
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

macro_rules! publication_read_startup_purpose {
    ($mode:expr) => {
        if publication_read_can_recover!($mode) {
            PendingPublication::Recover
        } else if matches!($mode, ReadMode::PendingStatusHint) {
            PendingPublication::Hold
        } else {
            PendingPublication::Refuse
        }
    };
}

pub(super) use publication_read_startup_purpose;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_read_mode_selects_the_exact_pending_startup_without_conflating_hold() {
        for (mode, purpose, pending_route) in [
            (
                ReadMode::Ordinary,
                PendingPublication::Recover,
                PublicationStartup::Recover,
            ),
            (
                ReadMode::Provider,
                PendingPublication::Recover,
                PublicationStartup::Recover,
            ),
            (
                ReadMode::Publishing,
                PendingPublication::Recover,
                PublicationStartup::Recover,
            ),
            (
                ReadMode::CommittedOnly,
                PendingPublication::Refuse,
                PublicationStartup::Refuse,
            ),
            (
                ReadMode::PublicStatus,
                PendingPublication::Refuse,
                PublicationStartup::Refuse,
            ),
            (
                ReadMode::PendingStatusHint,
                PendingPublication::Hold,
                PublicationStartup::Hold,
            ),
            (
                ReadMode::PublicOutcome,
                PendingPublication::Refuse,
                PublicationStartup::Refuse,
            ),
        ] {
            let observed = publication_read_startup_purpose!(mode);
            assert!(observed == purpose);
            for pending in [false, true] {
                let expected = if pending {
                    pending_route
                } else {
                    PublicationStartup::Committed
                };
                assert!(publication_startup_route!(observed => pending) == expected);
            }
        }
    }
}
