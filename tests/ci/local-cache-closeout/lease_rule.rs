macro_rules! reuse_lease {
    ($state:expr) => {
        match $state {
            State::Returned => Some(State::Incomplete),
            _ => None,
        }
    };
}

macro_rules! return_lease {
    ($state:expr, $observed_code:expr) => {
        match ($state, $observed_code) {
            (State::Incomplete, Some(code)) => Some((State::Returned, code)),
            _ => None,
        }
    };
}

macro_rules! retire_lease {
    ($state:expr, $confirmation:expr, $at:expr, $equal:expr) => {
        match $state {
            State::Returned if ($equal)($confirmation, "--cleanup-confirmed") => {
                Some(State::Retired($at))
            }
            _ => None,
        }
    };
}

macro_rules! age_candidate {
    ($state:expr, $cutoff:expr) => {
        match $state {
            State::Retired(at) => at <= $cutoff,
            _ => false,
        }
    };
}

pub(crate) use {age_candidate, retire_lease, return_lease, reuse_lease};

macro_rules! observed_wrapper_exit_code {
    ($status:expr) => {
        match $status {
            Some(code @ 0..=255) => Some(code as u8),
            _ => None,
        }
    };
}

macro_rules! exact_owned_target {
    ($recorded_dev:expr, $recorded_ino:expr, $observed_dev:expr, $observed_ino:expr, $root_dev:expr) => {
        $observed_dev == $recorded_dev
            && $observed_ino == $recorded_ino
            && $observed_dev == $root_dev
    };
}

macro_rules! private_owned_metadata {
    ($kind:expr, $owner:expr, $current_owner:expr, $mode:expr) => {
        $kind && $owner == $current_owner && $mode & 0o077 == 0
    };
}

macro_rules! private_owned_lease_metadata {
    ($kind:expr, $owner:expr, $current_owner:expr, $mode:expr, $links:expr) => {
        private_owned_metadata!($kind, $owner, $current_owner, $mode) && $links == 1
    };
}

pub(crate) use {
    exact_owned_target, observed_wrapper_exit_code, private_owned_lease_metadata,
    private_owned_metadata,
};
