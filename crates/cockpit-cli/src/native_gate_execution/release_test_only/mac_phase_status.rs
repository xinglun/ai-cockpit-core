#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacPhase {
    Precompile,
    Plan,
    Scanner,
    Roles,
    Cleanup,
    Aggregate,
}

impl MacPhase {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Precompile => "precompile",
            Self::Plan => "plan",
            Self::Scanner => "scanner",
            Self::Roles => "roles",
            Self::Cleanup => "cleanup",
            Self::Aggregate => "aggregate",
        }
    }
}

pub(crate) const MAC_PHASES: [MacPhase; 6] = [
    MacPhase::Precompile,
    MacPhase::Plan,
    MacPhase::Scanner,
    MacPhase::Roles,
    MacPhase::Cleanup,
    MacPhase::Aggregate,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacPhaseFailure {
    ReturnedNonzero,
    PhaseError,
}

pub(crate) const MAC_PHASE_FAILURE_STATUSES: std::ops::RangeInclusive<i32> = 160..=171;

pub(crate) fn decode_mac_phase_status(status: Option<i32>) -> Option<(MacPhase, MacPhaseFailure)> {
    let status = status?;
    if !MAC_PHASE_FAILURE_STATUSES.contains(&status) {
        return None;
    }
    let index = usize::try_from(status - *MAC_PHASE_FAILURE_STATUSES.start()).ok()?;
    let kind = if index.is_multiple_of(2) {
        MacPhaseFailure::ReturnedNonzero
    } else {
        MacPhaseFailure::PhaseError
    };
    Some((*MAC_PHASES.get(index / 2)?, kind))
}
