use cockpit_repository::CollaborationExecutionError;
use serde::{Deserialize, Serialize};

const CHILD: &str = "COCKPIT_COMPOSITION_REFUSAL_V1:";
const FIXTURE: &str = "COCKPIT_CROSS_WI_REFUSAL_V1:";
const TEST: &str = "COCKPIT_CROSS_WI_FAILED_TEST_V1:";
pub const FIXTURE_STAGE_PREFIX: &str = "COCKPIT_CROSS_WI_FIXTURE_STAGE_V1:";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureFailureStage {
    BindInputs,
    BindRuntime,
    ProbeReturn,
    ChildWithoutCode,
    ChildNonzeroOther,
    RefusalAbsent,
    RefusalUnreadable,
    RefusalUnconfirmed,
    RefusalConfirmed,
    ReceiptUtf8,
    ReceiptValidation,
    Version,
    DigestRecheck,
}

impl FixtureFailureStage {
    pub fn frame(self) -> Option<String> {
        serde_json::to_string(&self)
            .ok()
            .map(|value| format!("{FIXTURE_STAGE_PREFIX}{value}\n"))
    }

    pub fn from_exact_capture(stdout: &str, stderr: &str) -> Option<Self> {
        if stdout
            .lines()
            .any(|line| line.contains(FIXTURE_STAGE_PREFIX))
        {
            return None;
        }
        let mut frames = stderr
            .split_inclusive('\n')
            .filter(|line| line.contains(FIXTURE_STAGE_PREFIX));
        let frame = frames
            .next()?
            .strip_prefix(FIXTURE_STAGE_PREFIX)?
            .strip_suffix('\n')?;
        if frames.next().is_some() || frame.len() > 40 || !frame.is_ascii() {
            return None;
        }
        let stage = serde_json::from_str::<Self>(frame).ok()?;
        (stage
            .frame()?
            .strip_prefix(FIXTURE_STAGE_PREFIX)?
            .strip_suffix('\n')?
            == frame)
            .then_some(stage)
    }
}

pub const GROUP: &str = "cockpit-cli/test/cross_wi_candidate_preflight";
pub const CASE: &str =
    "cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalKind {
    UnknownOnly,
    BlockerOnly,
    BlockerAndUnknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fixture {
    Ordinary,
    Reusable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Initial,
    Recovered,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefusalDiagnostic {
    pub fixture: Fixture,
    pub phase: Phase,
    pub kind: RefusalKind,
}

impl RefusalKind {
    pub fn from_error(error: &CollaborationExecutionError) -> Option<Self> {
        let CollaborationExecutionError::Blocked {
            blockers, unknowns, ..
        } = error
        else {
            return None;
        };
        match (blockers.is_empty(), unknowns.is_empty()) {
            (true, false) => Some(Self::UnknownOnly),
            (false, true) => Some(Self::BlockerOnly),
            (false, false) => Some(Self::BlockerAndUnknown),
            (true, true) => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::UnknownOnly => "unknown_only",
            Self::BlockerOnly => "blocker_only",
            Self::BlockerAndUnknown => "blocker_and_unknown",
        }
    }
    pub fn child_frame(self) -> String {
        format!("{CHILD}{}", self.label())
    }
}

pub fn reserved_line(line: &str) -> bool {
    [CHILD, FIXTURE, TEST]
        .iter()
        .any(|prefix| line.contains(prefix))
}

fn parse_kind(value: &str) -> Option<RefusalKind> {
    match value {
        "unknown_only" => Some(RefusalKind::UnknownOnly),
        "blocker_only" => Some(RefusalKind::BlockerOnly),
        "blocker_and_unknown" => Some(RefusalKind::BlockerAndUnknown),
        _ => None,
    }
}

fn unique_frame<'a>(text: &'a str, expected_prefix: &str) -> Option<&'a str> {
    let mut reserved = text.lines().filter(|line| reserved_line(line));
    let row = reserved.next()?;
    if row.len() > 128 || reserved.next().is_some() {
        return None;
    }
    row.strip_prefix(expected_prefix)
}

impl RefusalDiagnostic {
    pub fn from_child(
        exit_code: Option<i32>,
        stderr: &[u8],
        fixture: Fixture,
        phase: Phase,
    ) -> Option<Self> {
        if exit_code != Some(1) {
            return None;
        }
        let text = std::str::from_utf8(stderr).ok()?;
        let kind = parse_kind(unique_frame(text, CHILD)?)?;
        Some(Self {
            fixture,
            phase,
            kind,
        })
    }

    fn payload(&self) -> String {
        let fixture = match self.fixture {
            Fixture::Ordinary => "ordinary",
            Fixture::Reusable => "reusable",
        };
        let phase = match self.phase {
            Phase::Initial => "initial",
            Phase::Recovered => "recovered",
        };
        format!("{fixture}:{phase}:{}", self.kind.label())
    }

    fn parse(payload: &str) -> Option<Self> {
        let (fixture, rest) = payload.split_once(':')?;
        let (phase, kind) = rest.split_once(':')?;
        Some(Self {
            fixture: match fixture {
                "ordinary" => Fixture::Ordinary,
                "reusable" => Fixture::Reusable,
                _ => return None,
            },
            phase: match phase {
                "initial" => Phase::Initial,
                "recovered" => Phase::Recovered,
                _ => return None,
            },
            kind: parse_kind(kind)?,
        })
    }

    pub fn fixture_frame(&self) -> String {
        format!("{FIXTURE}{}", self.payload())
    }

    pub fn from_fixture(exit_code: Option<i32>, stderr: &str) -> Option<Self> {
        (exit_code == Some(1))
            .then(|| Self::parse(unique_frame(stderr, FIXTURE)?))
            .flatten()
    }

    pub fn test_frame(&self) -> String {
        format!("{TEST}{}", self.payload())
    }

    pub fn from_failed_test_block(block: &str) -> Option<Self> {
        Self::parse(unique_frame(block, TEST)?)
    }
}
