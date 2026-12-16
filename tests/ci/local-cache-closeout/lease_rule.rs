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
    ($state:expr, $confirmed:expr, $at:expr) => {
        match ($state, $confirmed) {
            (State::Returned, true) => Some(State::Retired($at)),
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
