macro_rules! exact_node_restart_allowed {
    ($dispatch:expr, $terminal:expr, $custody:expr) => {
        !($dispatch) || (($terminal) && ($custody))
    };
}

pub(super) use exact_node_restart_allowed;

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
