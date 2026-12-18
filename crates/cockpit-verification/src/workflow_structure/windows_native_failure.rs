use super::{WindowsRole, selected_local_windows_checks};

const PREFIX: u32 = 0x5700_0000;

pub const AGENT_TEST_TARGETS: [&str; 10] = [
    "cockpit_agent",
    "cleanup_resume",
    "context",
    "detection",
    "doctor",
    "gitlab_observation",
    "install",
    "isolation",
    "outcome_delivery",
    "outcome_host_command",
];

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
#[repr(u16)]
pub enum CargoPhase {
    Compile = 1,
    Link,
    Libtest,
    Launch,
}

impl CargoPhase {
    fn decode(value: u16) -> Option<Self> {
        [Self::Compile, Self::Link, Self::Libtest, Self::Launch]
            .into_iter()
            .find(|phase| *phase as u16 == value)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Compile => "compile_marker",
            Self::Link => "link_marker",
            Self::Libtest => "libtest_failed_frame",
            Self::Launch => "cargo_launch_error_marker",
        }
    }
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
    AgentBoundariesCargo101(CargoPhase),
    AgentBoundariesFailedSuite { target: Option<u8>, failed: u16 },
}

impl Failure {
    pub fn encode(self) -> Option<i32> {
        if let Self::AgentBoundariesCargo101(phase) = self {
            return i32::try_from(PREFIX | (3 << 19) | (4 << 16) | u32::from(phase as u16)).ok();
        }
        if let Self::AgentBoundariesFailedSuite { target, failed } = self {
            if !(1..=256).contains(&failed)
                || target.is_some_and(|index| usize::from(index) >= AGENT_TEST_TARGETS.len())
            {
                return None;
            }
            let index = target.map_or(0, |x| u32::from(x) + 1);
            return i32::try_from(
                PREFIX | (3 << 19) | (4 << 16) | 0x8000 | (u32::from(failed) << 4) | index,
            )
            .ok();
        }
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
            Self::AgentBoundariesCargo101(_) | Self::AgentBoundariesFailedSuite { .. } => {
                unreachable!()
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
        if ((status >> 16) & 0x07) == 4 {
            if (status >> 19) & 0x1f != 3 {
                return None;
            }
            if low & 0x8000 == 0 {
                return CargoPhase::decode(low as u16).map(Self::AgentBoundariesCargo101);
            }
            let target = ((low & 0x0f) as u8).checked_sub(1);
            let failed = ((low & 0x7ff0) >> 4) as u16;
            let value = Self::AgentBoundariesFailedSuite { target, failed };
            return (value.encode() == i32::try_from(status).ok()).then_some(value);
        }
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
        if let Self::AgentBoundariesCargo101(phase) = self {
            let stock = Self::Check(2, Reason::Exit(Some(101))).line()?;
            return Some(format!("{stock} cargo_phase={}", phase.name()));
        }
        if let Self::AgentBoundariesFailedSuite { target, failed } = self {
            self.encode()?;
            let stock = Self::Check(2, Reason::Exit(Some(101))).line()?;
            let target = target.map_or("unbound", |index| AGENT_TEST_TARGETS[usize::from(index)]);
            let line = format!(
                "{stock} cargo_phase=libtest_failed_frame failed_count={failed} corroborated_target={target}"
            );
            return (line.len() <= 240 && line.is_ascii()).then_some(line);
        }
        let reason = match self {
            Self::Stage(_, reason) | Self::Check(_, reason) => reason,
            Self::AgentBoundariesCargo101(_) | Self::AgentBoundariesFailedSuite { .. } => {
                unreachable!()
            }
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
            Self::AgentBoundariesCargo101(_) | Self::AgentBoundariesFailedSuite { .. } => {
                unreachable!()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bound_check_two_failed_counts_and_catalog_numbers_decode() {
        for target in [None, Some(0), Some(9)] {
            for failed in [1, 256] {
                let value = Failure::AgentBoundariesFailedSuite { target, failed };
                let code = value.encode().unwrap();
                assert_eq!(Failure::decode(code), Some(value));
                let line = value.line().unwrap();
                assert!(line.contains(&format!("exit=101 cleanup=unknown cargo_phase=libtest_failed_frame failed_count={failed}")));
                assert!(
                    line.ends_with(
                        target.map_or("unbound", |i| AGENT_TEST_TARGETS[usize::from(i)])
                    )
                );
                assert_eq!(Failure::decode(code ^ (1 << 19)), None);
            }
        }
        for value in [
            Failure::AgentBoundariesFailedSuite {
                target: None,
                failed: 0,
            },
            Failure::AgentBoundariesFailedSuite {
                target: None,
                failed: 257,
            },
            Failure::AgentBoundariesFailedSuite {
                target: Some(10),
                failed: 1,
            },
        ] {
            assert_eq!(value.encode(), None);
            assert_eq!(value.line(), None);
        }
        assert_eq!(Failure::decode(101), None);
        assert_eq!(Failure::decode(0x571c_8000), None);
        assert_eq!(Failure::decode(0x571c_801f), None);
    }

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
