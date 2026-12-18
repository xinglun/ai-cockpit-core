#[path = "mac_observer_checkpoint.rs"]
mod observer;
pub(crate) use observer::MacObserverCheckpoint;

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
pub(crate) enum MacLibraryLane {
    Libraries,
    Rustdoc,
}

impl MacLibraryLane {
    pub(crate) const ALL: [Self; 2] = [Self::Libraries, Self::Rustdoc];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Libraries => "libraries",
            Self::Rustdoc => "rustdoc",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacLibraryLaneStep {
    ObserverDispatch,
    ObserverNonzero,
    PlanCopy,
}

impl MacLibraryLaneStep {
    pub(crate) const ALL: [Self; 3] = [
        Self::ObserverDispatch,
        Self::ObserverNonzero,
        Self::PlanCopy,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::ObserverDispatch => "observer_dispatch_io",
            Self::ObserverNonzero => "observer_nonzero",
            Self::PlanCopy => "lane_plan_copy_io",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MacLibraryFailure(pub(crate) MacLibraryLane, pub(crate) MacLibraryLaneStep);

impl MacLibraryFailure {
    pub(crate) const fn direct_role_status(self) -> i32 {
        186 + (self.0 as i32) * 3 + self.1 as i32
    }

    pub(crate) fn decode_direct_role_status(code: Option<i32>) -> Option<Self> {
        let code @ 186..=191 = code? else {
            return None;
        };
        let offset = usize::try_from(code - 186).ok()?;
        Some(Self(
            *MacLibraryLane::ALL.get(offset / 3)?,
            *MacLibraryLaneStep::ALL.get(offset % 3)?,
        ))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MacRoleFailure {
    Setup,
    Cleanup,
    Role(MacRole, MacRoleStep),
    LibraryLane(MacLibraryFailure),
    LibraryObserver(MacObserverCheckpoint),
}

impl MacRoleFailure {
    pub(crate) const fn wire(self) -> (i32, &'static str, &'static str) {
        match self {
            Self::Setup => (172, "none", "roles_scratch_prepare"),
            Self::Cleanup => (173, "none", "roles_scratch_cleanup"),
            Self::LibraryObserver(checkpoint) => (
                checkpoint.direct_code() + 15,
                "libraries-docs",
                "role_child_nonzero",
            ),
            Self::LibraryLane(failure) => (
                6 + failure.direct_role_status(),
                "libraries-docs",
                "role_child_nonzero",
            ),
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
            code @ 225..=234 => {
                return MacObserverCheckpoint::direct(Some(code - 15)).map(Self::LibraryObserver);
            }
            code @ 192..=197 => {
                return MacLibraryFailure::decode_direct_role_status(Some(code - 6))
                    .map(Self::LibraryLane);
            }
            _ => return None,
        };
        Some(Self::Role(
            *MacRole::ALL.get(offset / 4)?,
            *MacRoleStep::ALL.get(offset % 4)?,
        ))
    }
}

pub(crate) const C8_DIARY_HEAD: &str = "92da48552dff5623130290ae73cbbfec94663e75";
pub(crate) const C8_DIARY_TREE: &str = "1750203b840bf028018753fe4241edd73fd972f3";
pub(crate) const C8_DIARY_TARGET: &str = "x86_64-apple-darwin";

pub(crate) fn c8_diary_subject(head: &str, tree: &str, target: &str) -> bool {
    (head, tree, target) == (C8_DIARY_HEAD, C8_DIARY_TREE, C8_DIARY_TARGET)
}

pub(crate) fn c8_diary_line(body: &str) -> Option<(&str, &str, &str)> {
    let mut fields = body.strip_suffix('\n')?.split(' ');
    let terminal = fields.next()?;
    let ordinal = fields.next()?;
    let digest = fields.next()?;
    if fields.next().is_some()
        || digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    match terminal {
        "malformed" if ordinal == "unbound" => Some((terminal, ordinal, digest)),
        "exit_nonzero" | "signal"
            if ordinal
                .parse::<usize>()
                .is_ok_and(|n| (1..=4096).contains(&n) && n.to_string() == ordinal) =>
        {
            Some((terminal, ordinal, digest))
        }
        _ => None,
    }
}
