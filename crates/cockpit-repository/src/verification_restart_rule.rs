macro_rules! exact_node_restart_allowed {
    ($observation:expr) => {
        matches!(
            $observation,
            ExactNodeRestart::NoEstablishedDispatch
                | ExactNodeRestart::Established {
                    terminal: RestartTerminal::Bound,
                    custody: RestartCustody::Released,
                }
        )
    };
}

pub(super) use exact_node_restart_allowed;

macro_rules! owned_timeout_wait_is_bound {
    ($linux:expr, $record:expr, $failed:path) => {
        $linux
            && !$record.unmanaged_descendants_unproved
            && $record.timed_out
            && $record.spawned
            && !$record.passed
            && matches!($record.command_result, None | Some($failed))
            && $record.exit_code.is_none()
            && matches!($record.termination_signal, Some(signal) if signal > 0)
            && $record.cleanup_uncertainty.is_none()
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
        self::exact_node_restart_allowed!(self)
    }
}

#[derive(Eq, PartialEq)]
pub(super) struct PriorRestartBinding<D, S, C> {
    pub(super) repository_id: S,
    pub(super) work_item_id: S,
    pub(super) runtime_version: S,
    pub(super) runtime_digest: D,
    pub(super) contract_digest: D,
    pub(super) contract_execution_scope_digest: D,
    pub(super) repository_snapshot_digest: D,
    pub(super) commands: C,
}

macro_rules! exact_prior_restart_binding {
    ($prepared:expr, $completed:expr, $dispatch:expr, $equal:expr) => {
        ($equal)($prepared, $completed)
            && match $dispatch {
                Some(claim) => ($equal)($prepared, claim),
                None => true,
            }
    };
}

pub(super) use exact_prior_restart_binding;
