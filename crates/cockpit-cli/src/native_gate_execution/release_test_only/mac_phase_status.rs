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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacRole {
    LibrariesDocs,
    HarnessA,
    HarnessB,
}

impl MacRole {
    pub(crate) const ALL: [Self; 3] = [Self::LibrariesDocs, Self::HarnessA, Self::HarnessB];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::LibrariesDocs => "libraries-docs",
            Self::HarnessA => "harness-a",
            Self::HarnessB => "harness-b",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacRoleStep {
    Prepare,
    Dispatch,
    ChildNonzero,
    Promote,
}

impl MacRoleStep {
    const ALL: [Self; 4] = [
        Self::Prepare,
        Self::Dispatch,
        Self::ChildNonzero,
        Self::Promote,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Prepare => "role_work_prepare",
            Self::Dispatch => "role_dispatch_io",
            Self::ChildNonzero => "role_child_nonzero",
            Self::Promote => "role_result_promote",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacRoleFailure {
    Setup,
    Cleanup,
    Role(MacRole, MacRoleStep),
}

impl MacRoleFailure {
    pub(crate) const fn wire(self) -> (i32, &'static str, &'static str) {
        match self {
            Self::Setup => (172, "none", "roles_scratch_prepare"),
            Self::Cleanup => (173, "none", "roles_scratch_cleanup"),
            Self::Role(role, step) => (
                174 + (role as i32) * 4 + step as i32,
                role.name(),
                step.name(),
            ),
        }
    }

    pub(crate) fn decode(code: Option<i32>) -> Option<Self> {
        let offset = match code? {
            172 => return Some(Self::Setup),
            173 => return Some(Self::Cleanup),
            code @ 174..=185 => usize::try_from(code - 174).ok()?,
            _ => return None,
        };
        Some(Self::Role(
            *MacRole::ALL.get(offset / 4)?,
            *MacRoleStep::ALL.get(offset % 4)?,
        ))
    }
}
