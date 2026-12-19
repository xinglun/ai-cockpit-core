use serde::{Deserialize, Serialize};

const PREFIX: &str = "COCKPIT_FIXTURE_UNWIND_V1:";
const COLLABORATION_CASE: &str = "external_observer_error_allows_only_a_fresh_safe_formal_retry";
const COLLABORATION_GROUP: &str = "cockpit-repository/test/collaboration_admission";

#[derive(Clone, Copy)]
enum Role {
    Dispatch,
    Collaboration,
}

fn role(group: &str, case: &str) -> Option<Role> {
    use super::libtest::dispatch_assertion;
    match (group, case) {
        (dispatch_assertion::GROUP, dispatch_assertion::CASE) => Some(Role::Dispatch),
        (COLLABORATION_GROUP, COLLABORATION_CASE) => Some(Role::Collaboration),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "fixture", content = "stage", rename_all = "snake_case")]
pub(crate) enum Stage {
    Dispatch(DispatchStage),
    Collaboration(CollaborationStage),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DispatchStage {
    Setup,
    Git,
    Invocation,
    PositiveDispatch,
    PositiveDispatchStatus,
    PositiveDispatchMarker,
    PositiveReceipt,
    ForeignIdentity,
    UnwitnessedBranch,
    WrongGate,
    RegistrationDrift,
    ZeroSelection,
    Oversize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CollaborationStage {
    Setup,
    Peer,
    FirstExecution,
    FirstCleanup,
    FirstProjection,
    SecondExecution,
    FreshIdentity,
    RetainedWorktree,
    SecondCleanup,
}

impl Stage {
    #[cfg(any(target_os = "linux", test))]
    pub(in crate::workspace_package_runner) fn matches_fixture(
        self,
        group: &str,
        case: &str,
    ) -> bool {
        matches!(
            (self, role(group, case)),
            (Self::Dispatch(_), Some(Role::Dispatch))
                | (Self::Collaboration(_), Some(Role::Collaboration))
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MarkerRejection {
    UnregisteredFixture,
    NonSingleton,
    WrongStream,
    Missing,
    Truncated,
    Duplicate,
    Malformed,
    WrongRole,
    UnknownStage,
}

fn unique_marker<'a>(
    stdout: &str,
    stderr: &'a str,
    prefix: &str,
) -> Result<&'a str, MarkerRejection> {
    if stdout.lines().any(|row| row.starts_with(prefix)) {
        return Err(MarkerRejection::WrongStream);
    }
    let mut markers = stderr
        .split_inclusive('\n')
        .filter_map(|row| row.strip_prefix(prefix));
    let first = markers.next().ok_or(MarkerRejection::Missing)?;
    if markers.next().is_some() {
        return Err(MarkerRejection::Duplicate);
    }
    first.strip_suffix('\n').ok_or(MarkerRejection::Truncated)
}

pub(super) fn inspect_completed_capture(
    stdout: &str,
    stderr: &str,
    group: &str,
    case: &str,
) -> Result<Stage, MarkerRejection> {
    let role = role(group, case).ok_or(MarkerRejection::UnregisteredFixture)?;
    if super::libtest::completed_failure_summary(stdout) != Some((case, 1, 1)) {
        return Err(MarkerRejection::NonSingleton);
    }
    inspect_role_marker(stdout, stderr, role)
}

fn inspect_role_marker(stdout: &str, stderr: &str, role: Role) -> Result<Stage, MarkerRejection> {
    let marker = unique_marker(stdout, stderr, PREFIX)?;
    let (marker_role, label) = marker.split_once(':').ok_or(MarkerRejection::Malformed)?;
    let label = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(label);
    match (marker_role, role) {
        ("dispatch", Role::Dispatch) => DispatchStage::deserialize(label).map(Stage::Dispatch),
        ("collaboration", Role::Collaboration) => {
            CollaborationStage::deserialize(label).map(Stage::Collaboration)
        }
        _ => return Err(MarkerRejection::WrongRole),
    }
    .map_err(|_| MarkerRejection::UnknownStage)
}

const DISPATCH_SIBLING: &str = "real_dispatcher_requires_owner_main_exact_sha_and_native_case";
const SIBLING_PREFIX: &str = "COCKPIT_DISPATCH_SIBLING_V1:";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DispatchSiblingFailure {
    scenario: u8,
    stage: DispatchSiblingStage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DispatchSiblingStage {
    ProcessOutput,
    StatusZero,
    StatusNonzero,
    StatusNoCode,
    RefusalMarker,
}

impl DispatchSiblingFailure {
    fn scenario_valid(self) -> bool {
        use DispatchSiblingStage::*;
        match self.stage {
            ProcessOutput => self.scenario < 8,
            StatusNonzero | StatusNoCode => self.scenario == 0,
            StatusZero | RefusalMarker => (1..8).contains(&self.scenario),
        }
    }
}

fn dispatch_sibling_marker(stdout: &str, stderr: &str) -> Option<DispatchSiblingFailure> {
    let (scenario, stage) = unique_marker(stdout, stderr, SIBLING_PREFIX)
        .ok()?
        .split_once(':')?;
    let [ordinal] = scenario.as_bytes() else {
        return None;
    };
    let scenario = ordinal.checked_sub(b'0')?;
    let stage = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(stage);
    let detail = DispatchSiblingFailure {
        scenario,
        stage: DispatchSiblingStage::deserialize(stage).ok()?,
    };
    detail.scenario_valid().then_some(detail)
}

pub(super) fn dispatch_sibling_single(
    stdout: &str,
    stderr: &str,
    case: &str,
) -> Option<FixtureDetail> {
    if case != DISPATCH_SIBLING
        || super::libtest::completed_failure_summary(stdout) != Some((case, 1, 1))
    {
        return None;
    }
    let roster = dispatch_roster()?;
    let names = roster.iter().map(String::as_str).collect::<Vec<_>>();
    let own = dispatch_case_bit(roster, DISPATCH_SIBLING)?;
    let mask = super::libtest::strict_dispatch_failure_mask(stdout, &names).ok()?;
    if own != mask {
        return None;
    }
    dispatch_sibling_marker(stdout, stderr).map(FixtureDetail::DispatchSibling)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum DispatchFailureRoster {
    Confirmed {
        count: u32,
        mask: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage: Option<DispatchStage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sibling: Option<DispatchSiblingFailure>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        positive_admit: Option<DispatchChildStep>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        positive_execute: Option<DispatchChildStep>,
    },
    Withheld(super::libtest::DispatchRosterRejection),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum DispatchChildStep {
    Begin,
    End {
        elapsed_ms: u32,
        exit_code: Option<u8>,
        category: ChildErrorCategory,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ChildErrorCategory {
    None,
    UnsupportedNativeArch,
    OutputIo,
    Unknown,
}

impl DispatchChildStep {
    fn valid(self) -> bool {
        use ChildErrorCategory::*;
        match self {
            Self::Begin => true,
            Self::End {
                exit_code,
                category,
                ..
            } => match category {
                None => exit_code == Some(0),
                UnsupportedNativeArch => exit_code == Some(1),
                OutputIo => exit_code.is_none(),
                Unknown => exit_code != Some(0),
            },
        }
    }
}

fn dispatch_child_trace(stdout: &str, stderr: &str, case: &str) -> Option<DispatchChildStep> {
    let prefix = format!("COCKPIT_DISPATCH_CHILD_V1:{case}:");
    let begin = format!("{prefix}begin");
    if !unique_marker(stdout, stderr, &begin).ok()?.is_empty() {
        return None;
    }
    let end = format!("{prefix}end:");
    let terminal = match unique_marker(stdout, stderr, &end) {
        Ok(value) => value,
        Err(MarkerRejection::Missing) => return Some(DispatchChildStep::Begin),
        Err(_) => return None,
    };
    if stderr.lines().position(|line| line == begin)?
        >= stderr.lines().position(|line| line.starts_with(&end))?
    {
        return None;
    }
    let (ms, rest) = terminal.split_once(':')?;
    let (exit, raw_category) = rest.split_once(':')?;
    let elapsed_ms: u32 = ms.parse().ok()?;
    if elapsed_ms.to_string() != ms {
        return None;
    }
    let exit_code = if exit == "-" {
        None
    } else {
        let code: u8 = exit.parse().ok()?;
        if code.to_string() != exit {
            return None;
        }
        Some(code)
    };
    let category = match raw_category {
        "none" => ChildErrorCategory::None,
        "unsupported_native_arch" => ChildErrorCategory::UnsupportedNativeArch,
        "output_io" => ChildErrorCategory::OutputIo,
        "unknown" => ChildErrorCategory::Unknown,
        _ => return None,
    };
    let step = DispatchChildStep::End {
        elapsed_ms,
        exit_code,
        category,
    };
    step.valid().then_some(step)
}

fn dispatch_roster() -> Option<&'static [String]> {
    use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
    use std::sync::OnceLock;

    static ROSTER: OnceLock<Option<Vec<String>>> = OnceLock::new();
    ROSTER
        .get_or_init(|| {
            let command = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)
                .ok()?
                .gates
                .into_iter()
                .find(|gate| gate.id == "ci_hci_optional_verification_dispatch")?
                .command;
            const PREFIX: [&str; 10] = [
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-cli",
                "--test",
                "verification_dispatch_contract",
                "--",
                "--exact",
            ];
            let (prefix, roster) = command.split_at_checked(PREFIX.len())?;
            if !prefix.iter().map(String::as_str).eq(PREFIX) || roster.len() != 4 {
                return None;
            }
            let unique = roster
                .iter()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>();
            (unique.len() == 4
                && unique.contains(super::libtest::dispatch_assertion::CASE)
                && unique.contains(DISPATCH_SIBLING)
                && unique
                    .iter()
                    .all(|case| super::libtest::valid_case_name(case)))
            .then(|| roster.to_vec())
        })
        .as_deref()
}

fn dispatch_case_bit(roster: &[String], case: &str) -> Option<u8> {
    roster
        .iter()
        .position(|name| name == case)
        .map(|i| 1u8 << i)
}

impl DispatchFailureRoster {
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn matches_case(self, case: &str) -> bool {
        let Some(roster) = dispatch_roster() else {
            return false;
        };
        let Some(first) = dispatch_case_bit(roster, case) else {
            return false;
        };
        match self {
            Self::Confirmed {
                count,
                mask,
                stage,
                sibling,
                positive_admit,
                positive_execute,
            } => {
                (2..=4).contains(&count)
                    && count == mask.count_ones()
                    && mask & !0x0f == 0
                    && mask & first != 0
                    && sibling.is_none_or(|detail| {
                        detail.scenario_valid()
                            && dispatch_case_bit(roster, DISPATCH_SIBLING)
                                .is_some_and(|bit| mask & bit != 0)
                    })
                    && positive_admit.is_none_or(|step| {
                        step.valid()
                            && dispatch_case_bit(roster, DISPATCH_SIBLING)
                                .is_some_and(|bit| mask & bit != 0)
                    })
                    && positive_execute.is_none_or(|step| {
                        step.valid()
                            && dispatch_case_bit(roster, super::libtest::dispatch_assertion::CASE)
                                .is_some_and(|bit| mask & bit != 0)
                    })
                    && (stage.is_none()
                        || dispatch_case_bit(roster, super::libtest::dispatch_assertion::CASE)
                            .is_some_and(|fixed| mask & fixed != 0))
            }
            Self::Withheld(_) => true,
        }
    }
}

pub(super) fn inspect_dispatch_roster(
    stdout: &str,
    stderr: &str,
    case: &str,
) -> Option<DispatchFailureRoster> {
    use super::libtest::{
        DispatchRosterRejection, dispatch_assertion, strict_dispatch_failure_mask,
    };

    let roster = dispatch_roster()?;
    let first = dispatch_case_bit(roster, case)?;
    let (legacy_first, legacy_rollup, legacy_verdicts) =
        super::libtest::completed_failure_summary(stdout)?;
    if case != legacy_first || (legacy_rollup == 1 && legacy_verdicts == 1) {
        return None;
    }
    let names: Vec<&str> = roster.iter().map(String::as_str).collect();
    let mask = match strict_dispatch_failure_mask(stdout, &names) {
        Ok(mask) => mask,
        Err(error) => return Some(DispatchFailureRoster::Withheld(error)),
    };
    let count = mask.count_ones();
    if !(2..=4).contains(&count)
        || mask & first == 0
        || legacy_rollup != count as usize
        || legacy_verdicts != count as usize
    {
        return Some(DispatchFailureRoster::Withheld(
            DispatchRosterRejection::Rollup,
        ));
    }
    let fixed = dispatch_case_bit(roster, dispatch_assertion::CASE)?;
    let stage = if mask & fixed != 0 {
        match inspect_role_marker(stdout, stderr, Role::Dispatch) {
            Ok(Stage::Dispatch(stage)) => Some(stage),
            _ => None,
        }
    } else {
        None
    };
    let sibling = (mask & dispatch_case_bit(roster, DISPATCH_SIBLING)? != 0)
        .then(|| dispatch_sibling_marker(stdout, stderr))
        .flatten();
    Some(DispatchFailureRoster::Confirmed {
        count,
        mask,
        stage,
        sibling,
        positive_admit: (mask & dispatch_case_bit(roster, DISPATCH_SIBLING)? != 0)
            .then(|| dispatch_child_trace(stdout, stderr, "admit"))
            .flatten(),
        positive_execute: (mask & fixed != 0)
            .then(|| dispatch_child_trace(stdout, stderr, "execute"))
            .flatten(),
    })
}

#[cfg(test)]
fn from_completed_capture(stdout: &str, stderr: &str, group: &str, case: &str) -> Option<Stage> {
    inspect_completed_capture(stdout, stderr, group, case).ok()
}

const PEER_PREFIX: &str = "COCKPIT_COLLABORATION_PEER_V1:";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PeerCall {
    Spawn,
    Status,
    ProcMetadata,
    UidMatch,
    FixtureWrite,
    CompilerCall,
    CompilerStatus,
    CurrentExe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PeerEnd {
    Ok,
    Running,
    Exited,
    Matches,
    Mismatch,
    Nonzero,
    Signaled,
    ReadlinkatUnavailable,
    AtFdcwdUnavailable,
    NotFound,
    PermissionDenied,
    Interrupted,
    OtherIo,
}

const PEER_ORDER: [PeerCall; 8] = [
    PeerCall::Spawn,
    PeerCall::Status,
    PeerCall::ProcMetadata,
    PeerCall::UidMatch,
    PeerCall::FixtureWrite,
    PeerCall::CompilerCall,
    PeerCall::CompilerStatus,
    PeerCall::CurrentExe,
];

fn valid_peer_trace(trace: &[(PeerCall, Option<PeerEnd>)]) -> bool {
    use PeerCall as Call;
    use PeerEnd as End;
    if trace.is_empty() || trace.len() > PEER_ORDER.len() {
        return false;
    }
    trace
        .iter()
        .zip(PEER_ORDER)
        .enumerate()
        .all(|(i, ((call, end), expected))| {
            if *call != expected {
                return false;
            }
            let last = i + 1 == trace.len();
            match (call, end) {
                (_, None) => last,
                (Call::Status, Some(End::Running))
                | (Call::UidMatch, Some(End::Matches))
                | (
                    Call::Spawn
                    | Call::ProcMetadata
                    | Call::FixtureWrite
                    | Call::CompilerCall
                    | Call::CompilerStatus
                    | Call::CurrentExe,
                    Some(End::Ok),
                ) => true,
                (Call::Status, Some(End::Exited))
                | (Call::UidMatch, Some(End::Mismatch))
                | (
                    Call::CompilerStatus,
                    Some(
                        End::Nonzero
                        | End::Signaled
                        | End::ReadlinkatUnavailable
                        | End::AtFdcwdUnavailable,
                    ),
                )
                | (
                    Call::Spawn
                    | Call::Status
                    | Call::ProcMetadata
                    | Call::FixtureWrite
                    | Call::CompilerCall
                    | Call::CurrentExe,
                    Some(End::NotFound | End::PermissionDenied | End::Interrupted | End::OtherIo),
                ) => last,
                _ => false,
            }
        })
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub(crate) enum FixtureDetail {
    DispatchMarkerRejection(MarkerRejection),
    DispatchSibling(DispatchSiblingFailure),
    BinCaptureMarkers(super::BinCaptureMarkers),
    #[cfg(any(target_os = "linux", test))]
    CompositionCaptureBoundary(super::composition_capture::CompositionCaptureBoundary),
    CrossWiFixtureStage(cockpit_cli::cross_wi_acceptance::refusal_diagnostic::FixtureFailureStage),
    PeerCalls(Vec<(PeerCall, Option<PeerEnd>)>),
}

impl FixtureDetail {
    #[cfg(any(target_os = "linux", test))]
    pub(in crate::workspace_package_runner) fn matches_fixture(
        &self,
        group: &str,
        case: &str,
        stage: Option<Stage>,
    ) -> bool {
        if let Self::CrossWiFixtureStage(_) = self {
            use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{CASE, GROUP};
            return group == GROUP && case == CASE && stage.is_none();
        }
        if let Self::DispatchSibling(detail) = self {
            return stage.is_none()
                && group == super::libtest::dispatch_assertion::GROUP
                && case == DISPATCH_SIBLING
                && detail.scenario_valid();
        }
        match (self, role(group, case), stage) {
            (Self::DispatchMarkerRejection(why), Some(Role::Dispatch), None) => {
                *why != MarkerRejection::UnregisteredFixture
            }
            (
                Self::PeerCalls(items),
                Some(Role::Collaboration),
                Some(Stage::Collaboration(CollaborationStage::Peer)),
            ) => valid_peer_trace(items),
            _ => false,
        }
    }
}

pub(super) fn peer_calls(stdout: &str, stderr: &str) -> Option<FixtureDetail> {
    let marker = unique_marker(stdout, stderr, PEER_PREFIX).ok()?;
    if marker.len() > 320 || !marker.is_ascii() {
        return None;
    }
    let trace: Vec<(PeerCall, Option<PeerEnd>)> = serde_json::from_str(marker).ok()?;
    valid_peer_trace(&trace).then_some(FixtureDetail::PeerCalls(trace))
}

#[cfg(test)]
pub(in crate::workspace_package_runner) mod tests {
    use super::*;

    fn report(case: &str) -> String {
        format!(
            "running 1 test\ntest {case} ... FAILED\n\nfailures:\n\n---- {case} stdout ----\n\nopaque\n\nfailures:\n    {case}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n"
        )
    }

    #[test]
    pub(in crate::workspace_package_runner) fn completed_marker_accepts_both_roles_and_refuses_wrong_custody()
     {
        use super::super::libtest::dispatch_assertion;
        for (group, case, role, expected, fixture) in [
            (
                dispatch_assertion::GROUP,
                dispatch_assertion::CASE,
                "dispatch:",
                12,
                include_str!("../../../tests/verification_dispatch_contract.rs"),
            ),
            (
                COLLABORATION_GROUP,
                COLLABORATION_CASE,
                "collaboration:",
                9,
                include_str!("../../../../cockpit-repository/tests/collaboration_admission.rs"),
            ),
        ] {
            let mut observed = std::collections::BTreeSet::new();
            let stdout = report(case);
            for row in fixture
                .lines()
                .filter_map(|row| row.trim_start().split_once("b\"").map(|(_, frame)| frame))
            {
                let Some(frame) = row.strip_prefix(PREFIX) else {
                    continue;
                };
                assert!(frame.starts_with(role));
                let label = frame.trim_end_matches(',').strip_suffix("\\n\"").unwrap();
                assert!(observed.insert(label));
                assert!(
                    from_completed_capture(&stdout, &format!("{PREFIX}{label}\n"), group, case)
                        .is_some()
                );
            }
            assert_eq!(observed.len(), expected);
        }
        for (group, case, frame, stage) in [
            (
                dispatch_assertion::GROUP,
                dispatch_assertion::CASE,
                "dispatch:positive_receipt",
                Stage::Dispatch(DispatchStage::PositiveReceipt),
            ),
            (
                COLLABORATION_GROUP,
                COLLABORATION_CASE,
                "collaboration:fresh_identity",
                Stage::Collaboration(CollaborationStage::FreshIdentity),
            ),
        ] {
            let stdout = report(case);
            let line = format!("{PREFIX}{frame}\n");
            assert_eq!(
                from_completed_capture(&stdout, &line, group, case),
                Some(stage)
            );
            assert!(stage.matches_fixture(group, case));
            assert!(!stage.matches_fixture("other/test/target", case));
            assert!(!stage.matches_fixture(group, "unrelated"));
            for invalid in [
                "",
                "unregistered",
                "dispatch:positive_receipt:path",
                "collaboration:fresh_identity:path",
            ] {
                assert_eq!(
                    from_completed_capture(&stdout, &format!("{PREFIX}{invalid}\n"), group, case),
                    None
                );
            }
            assert_eq!(
                from_completed_capture(&stdout, line.trim_end(), group, case),
                None
            );
            let repeated = format!("{line}{line}");
            assert_eq!(
                from_completed_capture(&stdout, &repeated, group, case),
                None
            );
            let fake_stdout = stdout.replace("opaque", line.trim_end());
            assert_eq!(
                from_completed_capture(&fake_stdout, &line, group, case),
                None
            );
            assert_eq!(
                from_completed_capture(&stdout, &line, "other/test/target", case),
                None
            );
            assert_eq!(
                from_completed_capture(&stdout, &line, group, "unrelated"),
                None
            );
            let multiple = stdout
                .replace(
                    "\n\nfailures:",
                    "\ntest second_case ... FAILED\n\nfailures:",
                )
                .replace("\n\ntest result:", "\n    second_case\n\ntest result:");
            assert_eq!(from_completed_capture(&multiple, &line, group, case), None);
            let hidden = stdout.replacen(
                "\n\nfailures:",
                "\ntest hidden_case ... FAILED\n\nfailures:",
                1,
            );
            assert_eq!(from_completed_capture(&hidden, &line, group, case), None);
        }
    }
    pub(in crate::workspace_package_runner) fn completed_marker_rejects_nonterminal_capture() {
        use super::super::super::GroupFailureReason;
        use super::super::{CompletedFailureCapture, failure_observation};
        let stdout = report(COLLABORATION_CASE);
        let stderr = format!(
            "Running collaboration_admission native harness\n{PREFIX}collaboration:fresh_identity\n"
        );
        for (reason, timed_out, exit_code, signal, allow) in [
            (
                GroupFailureReason::CommandFailed,
                false,
                Some(101),
                None,
                true,
            ),
            (
                GroupFailureReason::CommandFailed,
                true,
                Some(101),
                None,
                false,
            ),
            (
                GroupFailureReason::CommandFailed,
                false,
                Some(0),
                None,
                false,
            ),
            (
                GroupFailureReason::CommandFailed,
                false,
                Some(101),
                Some(9),
                false,
            ),
            (GroupFailureReason::Launch, false, Some(101), None, false),
            (
                GroupFailureReason::CleanupUnconfirmed,
                false,
                Some(101),
                None,
                false,
            ),
        ] {
            let mut observation = failure_observation(&stdout, &stderr);
            observation.attach_known_failure_details(CompletedFailureCapture {
                group: COLLABORATION_GROUP,
                reason: Some(reason),
                timed_out,
                exit_code,
                signal,
                stdout: &stdout,
                stderr: &stderr,
            });
            assert_eq!(
                observation.fixture_failure_stage,
                allow.then_some(Stage::Collaboration(CollaborationStage::FreshIdentity)),
            );
        }
    }
    pub(in crate::workspace_package_runner) fn fixture_observation_impact_selects_existing_contract()
     {
        use cockpit_verification::gate_plan::{
            CandidatePreflightKind, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest,
        };
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_hci_ordinary_prefix_failure_diagnostic")
            .unwrap();
        assert_eq!(
            gate.candidate_preflight,
            Some(CandidatePreflightKind::Behavior)
        );
        assert!(gate.command.iter().any(|arg| arg == "workspace_package_runner::owned_failure::tests::refusal_frame_stays_bounded_and_only_attaches_to_completed_cross_wi_group"));
        let native = manifest
            .pre_push_regressions
            .iter()
            .find(|reg| reg.id == "linux_ordinary_main_failure_native_pre_push")
            .unwrap();
        assert_eq!(native.required_native_label(), Some("linux"));
        for path in [
            "crates/cockpit-cli/src/workspace_package_runner/progress/fixture_assertion.rs",
            "crates/cockpit-cli/tests/verification_dispatch_contract.rs",
            "crates/cockpit-repository/tests/collaboration_admission.rs",
        ] {
            assert!(gate.matches_impact_input(path) && native.matches_impact_input(path));
            let mut removed_gate = gate.clone();
            removed_gate
                .impact_inputs
                .as_mut()
                .unwrap()
                .retain(|input| input != path);
            assert!(!removed_gate.matches_impact_input(path));
            let mut removed_native = native.clone();
            removed_native.impact_inputs.retain(|input| input != path);
            assert!(!removed_native.matches_impact_input(path));
        }
    }
    pub(in crate::workspace_package_runner) fn dispatch_multifailure_retains_original_custody() {
        use super::super::super::GroupFailureReason;
        use super::super::libtest::dispatch_assertion::{CASE, GROUP};
        use super::super::{CompletedFailureCapture, failure_observation};
        use std::fmt::Write;
        let roster = dispatch_roster().unwrap();
        let fixed = dispatch_case_bit(roster, CASE).unwrap();
        let sibling = dispatch_case_bit(roster, DISPATCH_SIBLING).unwrap();
        let mask = fixed | sibling;
        let failed = roster
            .iter()
            .filter(|name| dispatch_case_bit(roster, name).unwrap() & mask != 0)
            .collect::<Vec<_>>();
        let mut stdout = String::from("running 4 tests\n");
        for case in roster {
            let verdict = if failed.contains(&case) {
                "FAILED"
            } else {
                "ok"
            };
            writeln!(stdout, "test {case} ... {verdict}").unwrap();
        }
        stdout.push_str("\nfailures:\n\n");
        for case in &failed {
            write!(stdout, "---- {case} stdout ----\nopaque\n\n").unwrap();
        }
        stdout.push_str("failures:\n");
        for case in failed.iter().rev() {
            writeln!(stdout, "    {case}").unwrap();
        }
        stdout.push_str("\ntest result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n");
        let first = *failed.last().unwrap();
        let sibling_bit = dispatch_case_bit(roster, DISPATCH_SIBLING).unwrap();
        let with_sibling = mask & sibling_bit != 0;
        assert!(with_sibling);
        let both = format!(
            "{PREFIX}dispatch:positive_dispatch_marker\n{SIBLING_PREFIX}7:refusal_marker\n"
        );
        let both_value = inspect_dispatch_roster(&stdout, &both, first).unwrap();
        assert_eq!(
            serde_json::to_value(both_value).unwrap()["value"],
            serde_json::json!({
                "count":2,"mask":mask,"stage":"positive_dispatch_marker",
                "sibling":{"scenario":7,"stage":"refusal_marker"}
            })
        );
        for invalid in [
            "7:status_nonzero\n",
            "8:process_output\n",
            "0:refusal_marker\n",
            "4:refusal_marker",
            "5:private_text\n",
            "0:process_output\nCOCKPIT_DISPATCH_SIBLING_V1:0:process_output\n",
        ] {
            assert!(
                dispatch_sibling_marker(&stdout, &format!("{SIBLING_PREFIX}{invalid}")).is_none()
            );
        }
        assert!(
            dispatch_sibling_marker(
                &format!("{SIBLING_PREFIX}2:refusal_marker\n{stdout}"),
                &format!("{SIBLING_PREFIX}2:refusal_marker\n"),
            )
            .is_none()
        );

        let child_steps = concat!(
            "COCKPIT_DISPATCH_CHILD_V1:admit:begin\n",
            "COCKPIT_DISPATCH_CHILD_V1:execute:begin\n",
            "COCKPIT_DISPATCH_CHILD_V1:admit:end:24:1:unsupported_native_arch\n",
        );
        let stepped =
            serde_json::to_value(inspect_dispatch_roster(&stdout, child_steps, first).unwrap())
                .unwrap();
        assert_eq!(
            stepped["value"]["positive_admit"],
            serde_json::json!({"phase":"end","elapsed_ms":24,"exit_code":1,"category":"unsupported_native_arch"})
        );
        assert_eq!(
            stepped["value"]["positive_execute"],
            serde_json::json!({"phase":"begin"})
        );
        let bad_exit =
            child_steps.replace(":1:unsupported_native_arch", ":0:unsupported_native_arch");
        assert!(dispatch_child_trace(&stdout, &bad_exit, "admit").is_none());

        let marker = format!("{PREFIX}dispatch:positive_receipt\n");
        let detail = DispatchFailureRoster::Confirmed {
            count: 2,
            mask,
            stage: Some(DispatchStage::PositiveReceipt),
            sibling: None,
            positive_admit: None,
            positive_execute: None,
        };
        assert_eq!(
            inspect_dispatch_roster(&stdout, &marker, first),
            Some(detail)
        );
        for invalid in [
            String::new(),
            marker.trim_end().to_owned(),
            format!("{marker}{marker}"),
            format!("{PREFIX}collaboration:peer\n"),
        ] {
            assert_eq!(
                inspect_dispatch_roster(&stdout, &invalid, first),
                Some(DispatchFailureRoster::Confirmed {
                    count: 2,
                    mask,
                    stage: None,
                    sibling: None,
                    positive_admit: None,
                    positive_execute: None,
                })
            );
        }
        let wrong_stream = stdout.replace("opaque", marker.trim_end());
        assert_eq!(
            inspect_dispatch_roster(&wrong_stream, &marker, first),
            Some(DispatchFailureRoster::Confirmed {
                count: 2,
                mask,
                stage: None,
                sibling: None,
                positive_admit: None,
                positive_execute: None,
            })
        );
        let nested = stdout.replacen("opaque", "running 1 test\ntest nested ... FAILED", 1);
        assert_eq!(
            inspect_dispatch_roster(&nested, &marker, first),
            Some(DispatchFailureRoster::Withheld(
                super::super::libtest::DispatchRosterRejection::Interleaved
            ))
        );
        assert_eq!(
            inspect_dispatch_roster(&stdout, &marker, "foreign_case"),
            None
        );
        assert!(detail.matches_case(first));
        assert!(!detail.matches_case("foreign_case"));
        let different_mask = 0x0f & !fixed & !(1u8 << ((fixed.trailing_zeros() + 1) % 4));
        assert!(
            !DispatchFailureRoster::Confirmed {
                count: 2,
                mask: different_mask,
                stage: Some(DispatchStage::PositiveReceipt),
                sibling: None,
                positive_admit: None,
                positive_execute: None,
            }
            .matches_case(
                roster
                    .iter()
                    .find(|case| dispatch_case_bit(roster, case).unwrap() & different_mask != 0)
                    .unwrap()
            )
        );
        let mut missing_running = failure_observation(&stdout, &marker);
        missing_running.attach_known_failure_details(CompletedFailureCapture {
            group: GROUP,
            reason: Some(GroupFailureReason::CommandFailed),
            timed_out: false,
            exit_code: Some(101),
            signal: None,
            stdout: &stdout,
            stderr: &marker,
        });
        assert!(missing_running.dispatch_failure_roster.is_none());
        let terminal_stderr = format!("     Running synthetic-dispatch-fixture\n{marker}");
        for (group, reason, timed_out, exit_code, signal, expected) in [
            (
                GROUP,
                GroupFailureReason::CommandFailed,
                false,
                Some(101),
                None,
                Some(detail),
            ),
            (
                GROUP,
                GroupFailureReason::CommandFailed,
                false,
                Some(101),
                Some(9),
                None,
            ),
            (
                GROUP,
                GroupFailureReason::CommandFailed,
                true,
                Some(101),
                None,
                None,
            ),
            (
                GROUP,
                GroupFailureReason::Launch,
                false,
                Some(101),
                None,
                None,
            ),
            (
                GROUP,
                GroupFailureReason::CommandFailed,
                false,
                Some(0),
                None,
                None,
            ),
            (
                "other/test/target",
                GroupFailureReason::CommandFailed,
                false,
                Some(101),
                None,
                None,
            ),
        ] {
            let mut observation = failure_observation(&stdout, &terminal_stderr);
            observation.attach_known_failure_details(CompletedFailureCapture {
                group,
                reason: Some(reason),
                timed_out,
                exit_code,
                signal,
                stdout: &stdout,
                stderr: &terminal_stderr,
            });
            assert_eq!(observation.dispatch_failure_roster, expected);
            assert!(observation.fixture_failure_stage.is_none());
            if expected.is_some() && first == CASE {
                assert_eq!(
                    observation.fixture_detail,
                    Some(FixtureDetail::DispatchMarkerRejection(
                        MarkerRejection::NonSingleton
                    ))
                );
            }
        }
    }

    pub(in crate::workspace_package_runner) fn exact_marker_rejections_and_peer_call_custody() {
        use super::super::libtest::dispatch_assertion::{CASE, GROUP};
        let stdout = report(CASE);
        let accept = format!("{PREFIX}dispatch:positive_receipt\n");
        assert_eq!(
            inspect_completed_capture(&stdout, &accept, GROUP, CASE),
            Ok(Stage::Dispatch(DispatchStage::PositiveReceipt))
        );
        for (text, reason) in [
            (String::new(), MarkerRejection::Missing),
            (accept.trim_end().to_owned(), MarkerRejection::Truncated),
            (format!("{accept}{accept}"), MarkerRejection::Duplicate),
            (
                format!("{PREFIX}collaboration:peer\n"),
                MarkerRejection::WrongRole,
            ),
            (
                format!("{PREFIX}dispatch:secret-path\n"),
                MarkerRejection::UnknownStage,
            ),
            (
                format!("{PREFIX}no_role_separator\n"),
                MarkerRejection::Malformed,
            ),
        ] {
            assert_eq!(
                inspect_completed_capture(&stdout, &text, GROUP, CASE),
                Err(reason)
            );
        }
        let wrong_stream = stdout.replace("opaque", accept.trim_end());
        assert_eq!(
            inspect_completed_capture(&wrong_stream, &accept, GROUP, CASE),
            Err(MarkerRejection::WrongStream)
        );
        let two = stdout.replacen(
            "\n\nfailures:",
            "\ntest other_case ... FAILED\n\nfailures:",
            1,
        );
        assert_eq!(
            inspect_completed_capture(&two, &accept, GROUP, CASE),
            Err(MarkerRejection::NonSingleton)
        );
        let valid =
            r#"[["spawn","ok"],["status","running"],["proc_metadata","permission_denied"]]"#;
        let detail = peer_calls(&stdout, &format!("{PEER_PREFIX}{valid}\n")).unwrap();
        assert!(detail.matches_fixture(
            COLLABORATION_GROUP,
            COLLABORATION_CASE,
            Some(Stage::Collaboration(CollaborationStage::Peer))
        ));
        assert!(!detail.matches_fixture(
            GROUP,
            CASE,
            Some(Stage::Collaboration(CollaborationStage::Peer))
        ));
        assert!(!detail.matches_fixture(COLLABORATION_GROUP, COLLABORATION_CASE, None));
        let compiler = r#"[["spawn","ok"],["status","running"],["proc_metadata","ok"],["uid_match","matches"],["fixture_write","ok"],["compiler_call","ok"],["compiler_status","readlinkat_unavailable"]]"#;
        assert!(peer_calls("", &format!("{PEER_PREFIX}{compiler}\n")).is_some());
        let wrong_call = compiler.replace(
            "proc_metadata\",\"ok",
            "proc_metadata\",\"at_fdcwd_unavailable",
        );
        assert!(peer_calls("", &format!("{PEER_PREFIX}{wrong_call}\n")).is_none());
        let unmatched = r#"[["spawn","ok"],["status",null]]"#;
        assert!(peer_calls("", &format!("{PEER_PREFIX}{unmatched}\n")).is_some());
        for invalid in [
            r#"[]"#,
            r#"[["status","running"]]"#,
            r#"[["spawn","ok"],["spawn","ok"]]"#,
            r#"[["spawn",null],["status","running"]]"#,
            r#"[["spawn","permission_denied"],["status","running"]]"#,
            r#"[["spawn","running"]]"#,
            r#"[["spawn","/private/path"]]"#,
        ] {
            assert!(peer_calls("", &format!("{PEER_PREFIX}{invalid}\n")).is_none());
        }
        assert!(peer_calls("", &format!("{PEER_PREFIX}{valid}")).is_none());
        assert!(peer_calls("", &format!("{PEER_PREFIX}{valid}\n{PEER_PREFIX}{valid}\n")).is_none());
    }
}
