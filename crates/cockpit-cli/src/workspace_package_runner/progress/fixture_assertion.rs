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
                | (Call::CompilerStatus, Some(End::Nonzero | End::Signaled))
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
                11,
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
