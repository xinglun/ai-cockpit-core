macro_rules! exact_node_restart_allowed {
    ($dispatch:expr, $terminal:expr, $custody:expr) => {
        !($dispatch) || (($terminal) && ($custody))
    };
}

pub(super) use exact_node_restart_allowed;

macro_rules! owned_timeout_wait_is_bound {
    ($managed:expr, $timed_out:expr, $failed:expr, $no_exit:expr, $signal:expr, $clean:expr) => {
        ($managed) && ($timed_out) && ($failed) && ($no_exit) && ($signal) && ($clean)
    };
}

pub(super) use owned_timeout_wait_is_bound;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RestartTerminal {
    Unconfirmed,
    Bound,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RestartCustody {
    Unconfirmed,
    Released,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ExactNodeRestart {
    NoEstablishedDispatch,
    Established {
        terminal: RestartTerminal,
        custody: RestartCustody,
    },
}

impl ExactNodeRestart {
    pub(super) fn allows(self) -> bool {
        match self {
            Self::NoEstablishedDispatch => self::exact_node_restart_allowed!(false, false, false),
            Self::Established { terminal, custody } => self::exact_node_restart_allowed!(
                true,
                terminal == RestartTerminal::Bound,
                custody == RestartCustody::Released
            ),
        }
    }
}
