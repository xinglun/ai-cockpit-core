use std::{collections::BTreeMap, ffi::OsStr, io::Write};

const PREFIX: &str = "cockpit_mac_case_v1";
const LIMIT: usize = 48;
const OPT_IN: &str = "COCKPIT_MAC_FIXTURE_TRACE";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Case {
    Ordinary,
    Capacity,
    CompositionIdentity,
    CompositionDrift,
    #[cfg(unix)]
    Cache,
}

#[derive(Clone, Copy)]
pub(crate) enum Role {
    Parent,
    Iteration(u8),
    Leaf,
    Native,
    ConfigRefusal,
    IdentityRefusal,
}

impl std::fmt::Debug for Role {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parent => formatter.write_str("Parent"),
            Self::Iteration(ordinal) => formatter.debug_tuple("Iteration").field(ordinal).finish(),
            Self::Leaf => formatter.write_str("Leaf"),
            Self::Native => formatter.write_str("Native"),
            Self::ConfigRefusal => formatter.write_str("ConfigRefusal"),
            Self::IdentityRefusal => formatter.write_str("IdentityRefusal"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Ok,
    Err,
    Published,
    Refused,
    RefusedMissingSubmissionScope,
    RefusedCandidateGateUnavailable,
    RefusedReservedMaintenance,
    RefusedBudgetOriginUnverified,
    RefusedBudgetEffectUnavailable,
    RefusedBudgetExhausted,
    RefusedCurrentConfiguredTargetUnavailable,
    RefusedLocalCommitUnavailable,
    RefusedNativeRuleCommitDeclined,
    RefusedFinalCommitUnverified,
    RefusedAttemptJournalUnavailable,
    RefusedDestinationChanged,
    RefusedCurrentAuthorityUnavailable,
    RefusedCurrentAuthorityChanged,
    Awaiting,
    Authorized,
    Denied,
    ReceiptPassed,
    ReceiptFailed,
    Unavailable,
    ChildNonSuccess,
    ObserverFailed,
    Deadline,
    DrainDeadline,
    OutputLimit,
    #[cfg(unix)]
    Mismatch,
    #[cfg(unix)]
    StoreBusy,
    #[cfg(unix)]
    StoreMissing,
    #[cfg(unix)]
    StoreInvalid,
    #[cfg(unix)]
    StoreUnreadable,
    #[cfg(unix)]
    StorePending,
    #[cfg(unix)]
    StoreUnavailable,
}

impl Outcome {
    const REFUSAL_DETAILS: [Self; 14] = [
        Self::RefusedMissingSubmissionScope,
        Self::RefusedCandidateGateUnavailable,
        Self::RefusedReservedMaintenance,
        Self::RefusedBudgetOriginUnverified,
        Self::RefusedBudgetEffectUnavailable,
        Self::RefusedBudgetExhausted,
        Self::RefusedCurrentConfiguredTargetUnavailable,
        Self::RefusedLocalCommitUnavailable,
        Self::RefusedNativeRuleCommitDeclined,
        Self::RefusedFinalCommitUnverified,
        Self::RefusedAttemptJournalUnavailable,
        Self::RefusedDestinationChanged,
        Self::RefusedCurrentAuthorityUnavailable,
        Self::RefusedCurrentAuthorityChanged,
    ];
    const VALUES: [Self; 15] = [
        Self::Ok,
        Self::Err,
        Self::Published,
        Self::Refused,
        Self::Awaiting,
        Self::Authorized,
        Self::Denied,
        Self::ReceiptPassed,
        Self::ReceiptFailed,
        Self::Unavailable,
        Self::ChildNonSuccess,
        Self::ObserverFailed,
        Self::Deadline,
        Self::DrainDeadline,
        Self::OutputLimit,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    ObserveChild,
    Receiver,
    Candidate,
    Submission,
    TransportCheck,
    Readback,
    Bootstrap,
    Review,
    Rendezvous,
    WorkerA,
    WorkerB,
    FirstReadback,
    SecondReadback,
    FixtureLock,
    FixtureSetup,
    Admitted,
    Postcheck,
    #[cfg(unix)]
    Fixture,
    #[cfg(unix)]
    Compile,
    #[cfg(unix)]
    Profile,
    #[cfg(unix)]
    Execute,
    #[cfg(unix)]
    AssessReuse,
    #[cfg(unix)]
    RefusedWrite,
    #[cfg(unix)]
    PublishedWrite,
    #[cfg(unix)]
    StoreReadback,
    #[cfg(unix)]
    CounterRead,
    #[cfg(unix)]
    Cleanup,
}

#[derive(Clone, Copy)]
pub(crate) struct Trace {
    case: Case,
    role: Role,
    enabled: bool,
}

fn write_line(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr().lock(), "{args}");
}

impl Trace {
    pub(crate) fn new(case: Case, role: Role) -> Self {
        Self {
            case,
            role,
            enabled: std::env::var_os(OPT_IN).as_deref() == Some(OsStr::new("v1")),
        }
    }

    pub(crate) fn iteration(self, ordinal: u8) -> Self {
        let valid = match self.case {
            Case::CompositionIdentity => (1..=10).contains(&ordinal),
            Case::CompositionDrift => (1..=5).contains(&ordinal),
            _ => false,
        };
        Self {
            role: Role::Iteration(ordinal),
            enabled: self.enabled && valid,
            ..self
        }
    }

    pub(crate) fn enter(self, stage: Stage) {
        if self.enabled {
            write_line(format_args!(
                "{PREFIX} {:?} {:?} {stage:?} entered -",
                self.case, self.role
            ));
        }
    }

    pub(crate) fn returned(self, stage: Stage, outcome: Outcome) {
        if self.enabled {
            write_line(format_args!(
                "{PREFIX} {:?} {:?} {stage:?} returned {outcome:?}",
                self.case, self.role
            ));
        }
    }

    pub(crate) fn call<T>(self, stage: Stage, operation: impl FnOnce() -> T) -> T {
        self.classified(stage, operation, |_| Outcome::Ok)
    }

    pub(crate) fn classified<T>(
        self,
        stage: Stage,
        operation: impl FnOnce() -> T,
        outcome: impl FnOnce(&T) -> Outcome,
    ) -> T {
        self.enter(stage);
        let value = operation();
        if self.enabled {
            self.returned(stage, outcome(&value));
        }
        value
    }

    pub(crate) fn relay_child(self, raw: &[u8]) {
        if !self.enabled {
            return;
        }
        match child_frames(self.case, self.role, raw) {
            Some(frames) if !frames.is_empty() => {
                for (stage, outcome) in frames {
                    match outcome {
                        Some(value) => self.returned(stage, value),
                        None => self.enter(stage),
                    }
                }
            }
            state => {
                let value = if state.is_some() {
                    "absent"
                } else {
                    "rejected"
                };
                write_line(format_args!(
                    "{PREFIX} {:?} {:?} child_frames {value} -",
                    self.case, self.role
                ));
            }
        }
    }
}

fn child_frames(case: Case, role: Role, raw: &[u8]) -> Option<Vec<(Stage, Option<Outcome>)>> {
    use Stage::*;
    let stages: &[Stage] = match (case, role) {
        (Case::Ordinary, Role::Native) => {
            &[Receiver, Candidate, Submission, TransportCheck, Readback]
        }
        (Case::Ordinary, Role::ConfigRefusal | Role::IdentityRefusal) => {
            &[Receiver, Candidate, Submission, Readback]
        }
        (Case::Capacity, Role::Native) => &[
            Receiver,
            Bootstrap,
            Review,
            Rendezvous,
            WorkerA,
            WorkerB,
            FirstReadback,
            SecondReadback,
        ],
        _ => return None,
    };
    let expected_case = format!("{case:?}");
    let mut activity = BTreeMap::new();
    let mut frames = Vec::new();
    for line in raw.split_inclusive(|byte| *byte == b'\n') {
        if !line.starts_with(PREFIX.as_bytes()) {
            continue;
        }
        if line.len() > 144 || !line.ends_with(b"\n") || frames.len() >= LIMIT {
            return None;
        }
        let mut fields = std::str::from_utf8(&line[..line.len() - 1])
            .ok()?
            .split(' ');
        if fields.next()? != PREFIX || fields.next()? != expected_case || fields.next()? != "Leaf" {
            return None;
        }
        let stage = fields.next()?;
        let stage = *stages
            .iter()
            .find(|candidate| format!("{candidate:?}") == stage)?;
        let event = fields.next()?;
        let value = fields.next()?;
        if fields.next().is_some() {
            return None;
        }
        let outcome = match event {
            "entered" if value == "-" && !activity.contains_key(&stage) => {
                activity.insert(stage, false);
                None
            }
            "returned" if activity.get(&stage) == Some(&false) => {
                let details: &[Outcome] = match (case, role, stage) {
                    (Case::Ordinary, Role::Native, Submission)
                    | (Case::Capacity, Role::Native, Bootstrap) => &Outcome::REFUSAL_DETAILS,
                    _ => &[],
                };
                let outcome = *Outcome::VALUES
                    .iter()
                    .chain(details)
                    .find(|candidate| format!("{candidate:?}") == value)?;
                activity.insert(stage, true);
                Some(outcome)
            }
            _ => return None,
        };
        frames.push((stage, outcome));
    }
    Some(frames)
}
