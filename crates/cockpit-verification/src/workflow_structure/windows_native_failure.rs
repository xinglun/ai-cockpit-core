use super::{
    AGENT_ADAPTER_BOUNDARIES_ARGV, AGENT_ADAPTER_BOUNDARIES_NAME, WindowsRole,
    agent_adapter_phase::{CaseOrdinal, Phase, TargetOrdinal},
    selected_local_windows_checks,
};

const PREFIX: u32 = 0x5700_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Stage {
    Before = 16,
    Scratch,
    Schedule,
    After,
    Cleanup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    Rejected,
    Deadline,
    Io,
    Exit(Option<i32>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Stage(Stage, Reason),
    Check(usize, Reason),
}

impl Failure {
    pub fn encode(self) -> Option<i32> {
        let (subject, reason) = match self {
            Self::Stage(stage, reason) => (u32::from(stage as u8), reason),
            Self::Check(index, reason) => {
                selected_local_windows_checks(true).nth(index)?;
                let subject = u32::try_from(index).ok()?.checked_add(1)?;
                if subject >= Stage::Before as u32 {
                    return None;
                }
                (subject, reason)
            }
        };
        let (kind, low) = match reason {
            Reason::Rejected => (0, 0),
            Reason::Deadline => (1, 0),
            Reason::Io => (2, 0),
            Reason::Exit(exit) => (
                3,
                exit.and_then(|code| u16::try_from(code).ok()).unwrap_or(0),
            ),
        };
        i32::try_from(PREFIX | (subject << 19) | (kind << 16) | u32::from(low)).ok()
    }

    pub fn decode(status: i32) -> Option<Self> {
        let status = u32::try_from(status).ok()?;
        if status & 0xff00_0000 != PREFIX {
            return None;
        }
        let low = status & 0xffff;
        let reason = match ((status >> 16) & 0x07, low) {
            (0, 0) => Reason::Rejected,
            (1, 0) => Reason::Deadline,
            (2, 0) => Reason::Io,
            (3, 0) => Reason::Exit(None),
            (3, low) => Reason::Exit(Some(i32::try_from(low).ok()?)),
            _ => return None,
        };
        let subject = (status >> 19) & 0x1f;
        if let Some(stage) = [
            Stage::Before,
            Stage::Scratch,
            Stage::Schedule,
            Stage::After,
            Stage::Cleanup,
        ]
        .into_iter()
        .find(|stage| u32::from(*stage as u8) == subject)
        {
            return Some(Self::Stage(stage, reason));
        }
        let index = usize::try_from(subject.checked_sub(1)?).ok()?;
        selected_local_windows_checks(true).nth(index)?;
        Some(Self::Check(index, reason))
    }

    pub fn line(self) -> Option<String> {
        let reason = match self {
            Self::Stage(_, reason) | Self::Check(_, reason) => reason,
        };
        let (kind, exit) = match reason {
            Reason::Rejected => ("rejected", "unknown".into()),
            Reason::Deadline => ("deadline", "unknown".into()),
            Reason::Io => ("io", "unknown".into()),
            Reason::Exit(exit) => (
                "exit",
                exit.map_or_else(|| "unknown".into(), |code| code.to_string()),
            ),
        };
        let scope = match self {
            Self::Check(index, _) => {
                let check = selected_local_windows_checks(true).nth(index)?;
                let role = match check.role {
                    WindowsRole::Boundaries => "boundaries",
                    WindowsRole::RepositoryLifecycle => "repository-library-lifecycle",
                    WindowsRole::RepositoryRemaining => "repository-library-remaining",
                };
                format!("role={role} check={index} name={:?}", check.name)
            }
            Self::Stage(stage, _) => {
                let phase = match stage {
                    Stage::Before => "source_before",
                    Stage::Scratch => "scratch",
                    Stage::Schedule => "schedule",
                    Stage::After => "source_after",
                    Stage::Cleanup => "cleanup",
                };
                format!("phase={phase}")
            }
        };
        let line = format!(
            "release_tests_windows_failure_v2 {scope} reason={kind} exit={exit} cleanup=unknown"
        );
        (line.len() <= 240 && line.is_ascii()).then_some(line)
    }
}

const AGENT_ADAPTER_CHECK: usize = 2;
const AGENT_ADAPTER_PREFIX: i32 = 0x5600_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentAdapterContext {
    exit: u16,
    slots: u8,
    cargo_jobs: u8,
    rustflags_present: bool,
    phase: Option<Phase>,
}

impl AgentAdapterContext {
    pub fn is_selected(index: usize) -> bool {
        index == AGENT_ADAPTER_CHECK
            && selected_local_windows_checks(true)
                .nth(index)
                .is_some_and(|check| {
                    check.role == WindowsRole::Boundaries
                        && check.name == AGENT_ADAPTER_BOUNDARIES_NAME
                        && check.arguments == AGENT_ADAPTER_BOUNDARIES_ARGV
                })
    }

    pub fn for_failure(
        failure: Failure,
        slots: usize,
        cargo_jobs: usize,
        rustflags_present: bool,
    ) -> Option<Self> {
        let Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(exit))) = failure else {
            return None;
        };
        if !Self::is_selected(AGENT_ADAPTER_CHECK)
            || !(1..=2).contains(&slots)
            || !(1..=64).contains(&cargo_jobs)
        {
            return None;
        }
        let exit = u16::try_from(exit).ok()?;
        (exit != 0).then_some(Self {
            exit,
            slots: u8::try_from(slots).ok()?,
            cargo_jobs: u8::try_from(cargo_jobs).ok()?,
            rustflags_present,
            phase: None,
        })
    }

    pub fn failure(self) -> Failure {
        Failure::Check(
            AGENT_ADAPTER_CHECK,
            Reason::Exit(Some(i32::from(self.exit))),
        )
    }

    pub fn slot_count(self) -> u8 {
        self.slots
    }

    pub fn cargo_jobs(self) -> u8 {
        self.cargo_jobs
    }

    pub fn rustflags_present(self) -> bool {
        self.rustflags_present
    }

    pub fn with_phase(mut self, phase: Option<Phase>) -> Self {
        if self.exit == 101 {
            self.phase = phase;
        }
        self
    }

    pub fn phase(self) -> Option<Phase> {
        self.phase
    }

    pub fn encode(self) -> i32 {
        let prefix = match self.phase() {
            None => AGENT_ADAPTER_PREFIX,
            Some(Phase::Compile) => 0x5400_0000,
            Some(Phase::Test) => 0x5500_0000,
            Some(Phase::TestTarget(_)) => 0x5200_0000,
            Some(Phase::LibraryCase(_)) => 0x5100_0000,
        };
        prefix
            | (i32::from(self.rustflags_present()) << 23)
            | (i32::from(self.slot_count() - 1) << 22)
            | (i32::from(self.cargo_jobs() - 1) << 16)
            | i32::from(self.exit)
            | self.phase().map_or(0, |phase| match phase {
                Phase::TestTarget(ordinal) => i32::from(ordinal.get()) << 8,
                Phase::LibraryCase(ordinal) => i32::from(ordinal.get()) << 8,
                _ => 0,
            })
    }

    pub fn decode(status: i32) -> Option<Self> {
        let phase = match status & 0x7f00_0000 {
            AGENT_ADAPTER_PREFIX => None,
            0x5400_0000 => Some(Phase::Compile),
            0x5500_0000 => Some(Phase::Test),
            0x5200_0000 => Some(Phase::TestTarget(TargetOrdinal::new(
                u8::try_from((status >> 8) & 0xff).ok()?,
            )?)),
            0x5100_0000 => Some(Phase::LibraryCase(CaseOrdinal::new(
                u8::try_from((status >> 8) & 0xff).ok()?,
            )?)),
            _ => return None,
        };
        let raw = if matches!(phase, Some(Phase::TestTarget(_) | Phase::LibraryCase(_))) {
            status & 0xff
        } else {
            status & 0xffff
        };
        if status < 0 || (phase.is_some() && raw != 101) {
            return None;
        }
        Self::for_failure(
            Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(raw))),
            usize::try_from((status >> 22) & 1).ok()? + 1,
            usize::try_from((status >> 16) & 0x3f).ok()? + 1,
            (status & (1 << 23)) != 0,
        )
        .map(|context| context.with_phase(phase))
    }

    pub fn prefer_for(legacy: i32, enhanced: i32) -> i32 {
        match (Failure::decode(legacy), Self::decode(enhanced)) {
            (Some(failure), Some(context)) if failure == context.failure() => enhanced,
            _ => legacy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_native_failure_exit_preserves_only_registered_owner_facts() {
        for record in [
            Failure::Check(0, Reason::Exit(Some(101))),
            Failure::Check(11, Reason::Deadline),
            Failure::Stage(Stage::Cleanup, Reason::Io),
            Failure::Check(14, Reason::Rejected),
        ] {
            let status = record.encode().unwrap();
            assert_ne!(status, 0);
            assert_ne!(status, 1);
            let decoded = Failure::decode(status).unwrap();
            assert_eq!(decoded, record);
            assert_eq!(decoded.line(), record.line());
            assert!(decoded.line().unwrap().ends_with("cleanup=unknown"));
        }
        for unproved in [-24, 0, 65_536] {
            let record = Failure::Check(0, Reason::Exit(Some(unproved)));
            assert_eq!(
                Failure::decode(record.encode().unwrap()),
                Some(Failure::Check(0, Reason::Exit(None)))
            );
        }
    }

    #[test]
    fn windows_agent_adapter_context_uses_disjoint_owner_exit_and_preserves_legacy() {
        let check = selected_local_windows_checks(true)
            .nth(AGENT_ADAPTER_CHECK)
            .unwrap();
        assert_eq!(check.arguments, AGENT_ADAPTER_BOUNDARIES_ARGV);
        let failure = Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(101)));
        let old = failure.encode().unwrap();
        let selected = AgentAdapterContext::for_failure(failure, 2, 3, false).unwrap();
        let enhanced = selected.encode();
        assert_eq!(enhanced, 0x5642_0065);
        assert_eq!(AgentAdapterContext::decode(enhanced), Some(selected));
        assert_eq!(Failure::decode(enhanced), None);
        assert_eq!(AgentAdapterContext::prefer_for(old, enhanced), enhanced);
        for phase in [
            Phase::Compile,
            Phase::Test,
            Phase::TestTarget(TargetOrdinal::new(10).unwrap()),
            Phase::LibraryCase(CaseOrdinal::new(22).unwrap()),
        ] {
            let phased = selected.with_phase(Some(phase));
            assert_eq!(AgentAdapterContext::decode(phased.encode()), Some(phased));
            assert_eq!(Failure::decode(phased.encode()), None);
            assert_eq!(
                AgentAdapterContext::prefer_for(old, phased.encode()),
                phased.encode()
            );
            assert_eq!(phased.failure(), failure);
        }
        for code in [
            0,
            1,
            -1,
            old,
            0x5600_0000,
            0x56ff_0000,
            0x5500_0066,
            0x5200_0065,
            0x5200_0b65,
            0x5200_0166,
            0x5100_0065,
            0x5100_1765,
            0x5100_0166,
            0x5700_0065,
        ] {
            assert_eq!(AgentAdapterContext::decode(code), None, "{code:#x}");
            assert_eq!(AgentAdapterContext::prefer_for(old, code), old);
        }
        for other in [
            Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(102))),
            Failure::Check(AGENT_ADAPTER_CHECK, Reason::Deadline),
            Failure::Check(AGENT_ADAPTER_CHECK - 1, Reason::Exit(Some(101))),
            Failure::Stage(Stage::Cleanup, Reason::Io),
        ] {
            let original = other.encode().unwrap();
            assert_eq!(
                AgentAdapterContext::prefer_for(original, enhanced),
                original
            );
        }
        assert_eq!(AgentAdapterContext::prefer_for(1, enhanced), 1);
        for (slots, jobs) in [(0, 1), (3, 1), (1, 0), (1, 65)] {
            assert_eq!(
                AgentAdapterContext::for_failure(failure, slots, jobs, true),
                None
            );
        }
        let maximum = Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(65_535)));
        let maximum = AgentAdapterContext::for_failure(maximum, 2, 64, true).unwrap();
        assert_eq!(maximum.encode(), 0x56ff_ffff);
        assert_eq!(AgentAdapterContext::decode(maximum.encode()), Some(maximum));
        assert_eq!(
            AgentAdapterContext::for_failure(
                Failure::Check(AGENT_ADAPTER_CHECK, Reason::Exit(Some(65_536))),
                2,
                64,
                true
            ),
            None,
        );
    }

    #[test]
    fn windows_native_failure_exit_refuses_unowned_codes_and_unregistered_checks() {
        for forged in [
            0,
            1,
            101,
            -1,
            0x5808_0000,
            0x5700_0000,
            0x57f8_0000,
            0x570c_0000,
            0x5708_0001,
        ] {
            assert_eq!(Failure::decode(forged), None);
        }
        assert_eq!(Failure::Check(999, Reason::Rejected).encode(), None);
    }
}
