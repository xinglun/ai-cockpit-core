#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StrictSuccessorBinding {
    Accepted,
    SummaryMismatch,
    IncompatibleMode,
    NotStrict,
}

macro_rules! strict_successor_binding {
    ($contract:expr, $summary:expr, $mode_allowed:expr) => {
        if !$contract {
            StrictSuccessorBinding::NotStrict
        } else if !$summary {
            StrictSuccessorBinding::SummaryMismatch
        } else if !$mode_allowed {
            StrictSuccessorBinding::IncompatibleMode
        } else {
            StrictSuccessorBinding::Accepted
        }
    };
}

pub(crate) use strict_successor_binding;

macro_rules! supersede_contract_binding {
    ($direct:expr, $explicit:expr, $checkpoint:expr, $current_amendment:expr) => {
        $direct || (!$explicit && $checkpoint && $current_amendment)
    };
}

pub(crate) use supersede_contract_binding;
