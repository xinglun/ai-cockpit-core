use super::progress::{
    ARM_REPORTER_GROUP, ArmReporterStatus, FailedTestObservation, valid_failed_case,
    valid_fork_join_observation,
};
use super::{GroupFailureReason, TestGroup, valid_package_name, valid_target_name};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MARKER: &str = "COCKPIT_ORDINARY_WORKSPACE_FAILURE:";
const MAX_DETAIL_BYTES: usize = 768;
const MAX_GROUPS: usize = 16;
#[cfg(target_os = "linux")]
const BATCH_MARKER: &str = "COCKPIT_ORDINARY_WORKSPACE_FAILED_GROUPS:";

#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
#[serde(deny_unknown_fields)]
#[error("retained bounded owned Workspace group failures")]
pub(crate) struct OwnedWorkspaceFailures {
    pub(crate) groups: Vec<OwnedWorkspaceFailure>,
    pub(crate) truncated: bool,
}

#[cfg(target_os = "linux")]
impl OwnedWorkspaceFailures {
    pub(crate) const MAX_FRAME_BYTES: usize = (MAX_DETAIL_BYTES + 1) * MAX_GROUPS + 256;

    pub(crate) fn line(&self) -> anyhow::Result<String> {
        Ok(format!("{BATCH_MARKER}{}", serde_json::to_string(self)?))
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let bytes = line.strip_prefix(BATCH_MARKER)?;
        if bytes.len() > Self::MAX_FRAME_BYTES {
            return None;
        }
        let batch = serde_json::from_str::<Self>(bytes).ok()?;
        let distinct = batch
            .groups
            .iter()
            .filter_map(|group| match group {
                OwnedWorkspaceFailure::Group { id, .. } if group.valid() => Some(id),
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>();
        (!batch.groups.is_empty()
            && batch.groups.len() <= MAX_GROUPS
            && distinct.len() == batch.groups.len()
            && (!batch.truncated || batch.groups.len() == MAX_GROUPS))
            .then_some(batch)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case", tag = "phase", deny_unknown_fields)]
pub(crate) enum OwnedWorkspaceFailure {
    #[error("owned Workspace Cargo metadata unavailable")]
    Metadata,
    #[error("owned Workspace inventory unverified")]
    Inventory,
    #[error("owned Workspace runner unavailable")]
    Runner,
    #[error("owned Workspace deadline expired")]
    Deadline,
    #[error("owned Workspace evidence unavailable or not complete")]
    EvidenceUnavailable,
    #[error(
        "owned Workspace group {id} failed (timed_out={timed_out}, reason={reason:?}, exit_code={exit_code:?}, signal={signal:?})"
    )]
    Group {
        id: String,
        timed_out: bool,
        reason: GroupFailureReason,
        exit_code: Option<i32>,
        signal: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test_observation: Option<FailedTestObservation>,
    },
}

impl OwnedWorkspaceFailure {
    #[cfg(target_os = "linux")]
    pub(crate) fn line(&self) -> anyhow::Result<String> {
        Ok(format!("{MARKER}{}", serde_json::to_string(self)?))
    }

    pub(crate) fn parse(line: &str) -> Option<Self> {
        let bytes = line.strip_prefix(MARKER)?;
        if bytes.len() > MAX_DETAIL_BYTES {
            return None;
        }
        let value = serde_json::from_str::<Self>(bytes).ok()?;
        value.valid().then_some(value)
    }

    fn valid(&self) -> bool {
        match self {
            Self::Group {
                id,
                signal,
                timed_out,
                reason,
                exit_code,
                test_observation,
            } => {
                valid_id(id)
                    && signal.is_none_or(|code| (1..=127).contains(&code))
                    && test_observation
                        .as_ref()
                        .and_then(|obs| obs.reported_failed_case.as_deref())
                        .is_none_or(valid_failed_case)
                    && test_observation
                        .as_ref()
                        .is_none_or(valid_fork_join_observation)
                    && valid_arm_reporter(
                        id,
                        *timed_out,
                        *reason,
                        *exit_code,
                        *signal,
                        test_observation.as_ref(),
                    )
                    && valid_cross_wi_refusal(
                        id,
                        *timed_out,
                        *reason,
                        *exit_code,
                        *signal,
                        test_observation.as_ref(),
                    )
            }
            _ => true,
        }
    }
}

fn valid_arm_reporter(
    id: &str,
    timed_out: bool,
    reason: GroupFailureReason,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: Option<&FailedTestObservation>,
) -> bool {
    let Some(observation) = observation else {
        return true;
    };
    if observation.arm_cargo_launch_ambiguity.is_some_and(|bits| {
        observation.arm_reporter_status != Some(ArmReporterStatus::CargoLaunchAmbiguous)
            || !bits.any()
    }) {
        return false;
    }
    let Some(status) = observation.arm_reporter_status else {
        return true;
    };
    id == ARM_REPORTER_GROUP
        && !timed_out
        && reason == GroupFailureReason::CommandFailed
        && exit_code == Some(101)
        && signal.is_none()
        && observation.fork_join_stage.is_none()
        && if status == ArmReporterStatus::Parsed {
            observation.reported_failed_case.is_some()
                && observation
                    .libtest_finished_ms
                    .is_some_and(|ms| ms <= 900_000)
        } else {
            observation.reported_failed_case.is_none() && observation.libtest_finished_ms.is_none()
        }
}

fn valid_cross_wi_refusal(
    id: &str,
    timed_out: bool,
    reason: GroupFailureReason,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: Option<&FailedTestObservation>,
) -> bool {
    use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{CASE, GROUP};
    observation.is_none_or(|observation| {
        observation.cross_wi_refusal.is_none()
            || (id == GROUP
                && !timed_out
                && reason == GroupFailureReason::CommandFailed
                && exit_code == Some(101)
                && signal.is_none()
                && observation.reported_failed_case.as_deref() == Some(CASE)
                && observation.libtest_finished_ms.is_some()
                && observation.fork_join_stage.is_none()
                && !observation.git_identity_missing)
    })
}

pub(super) fn valid_id(id: &str) -> bool {
    if id.len() > 192 {
        return false;
    }
    let mut components = id.split('/');
    match (
        components.next(),
        components.next(),
        components.next(),
        components.next(),
    ) {
        (Some(package), Some(kind), Some(target), None) => {
            valid_package_name(package)
                && matches!(kind, "lib" | "bin" | "test" | "bench" | "example")
                && valid_target_name(target)
        }
        _ => false,
    }
}

#[cfg(test)]
pub(super) fn first_failed_group(
    report: &Value,
    expected: &[TestGroup],
) -> Option<OwnedWorkspaceFailure> {
    failed_groups(report, expected)?.groups.into_iter().next()
}

pub(super) fn failed_groups(
    report: &Value,
    expected: &[TestGroup],
) -> Option<OwnedWorkspaceFailures> {
    let groups = report["groups"].as_array()?;
    let mut failed = groups.iter().zip(expected).filter_map(|(group, known)| {
        if group["id"] != known.id || !valid_id(&known.id) || group["state"] != "failed" {
            return None;
        }
        let timed_out = group["timedOut"].as_bool()?;
        let reason = serde_json::from_value(group["failureReason"].clone()).ok()?;
        let exit_code = group["processExitCode"]
            .as_i64()
            .and_then(|code| i32::try_from(code).ok());
        let signal = group["terminationSignal"]
            .as_i64()
            .filter(|signal| (1..=127).contains(signal))
            .and_then(|signal| i32::try_from(signal).ok());
        let mut test_observation =
            serde_json::from_value::<FailedTestObservation>(group["failedObservation"].clone())
                .ok()
                .filter(valid_fork_join_observation)
                .filter(|observation| {
                    observation
                        .reported_failed_case
                        .as_deref()
                        .is_none_or(valid_failed_case)
                });
        if (!valid_cross_wi_refusal(
            &known.id,
            timed_out,
            reason,
            exit_code,
            signal,
            test_observation.as_ref(),
        ) || !group["terminationSignal"].is_null())
            && let Some(observation) = &mut test_observation
        {
            observation.cross_wi_refusal = None;
        }
        if (!valid_arm_reporter(
            &known.id,
            timed_out,
            reason,
            exit_code,
            signal,
            test_observation.as_ref(),
        ) || !group["terminationSignal"].is_null())
            && let Some(observation) = &mut test_observation
        {
            observation.arm_reporter_status = None;
            observation.arm_cargo_launch_ambiguity = None;
        }
        Some(OwnedWorkspaceFailure::Group {
            id: known.id.clone(),
            timed_out,
            reason,
            exit_code,
            signal,
            test_observation,
        })
    });
    let groups = failed.by_ref().take(MAX_GROUPS).collect::<Vec<_>>();
    let truncated = failed.next().is_some();
    (!groups.is_empty()).then_some(OwnedWorkspaceFailures { groups, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn refusal_frame_stays_bounded_and_only_attaches_to_completed_cross_wi_group() {
        use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{
            CASE, Fixture, GROUP, Phase, RefusalDiagnostic, RefusalKind,
        };
        let row = OwnedWorkspaceFailure::Group {
            id: GROUP.into(),
            timed_out: false,
            reason: GroupFailureReason::CommandFailed,
            exit_code: Some(101),
            signal: None,
            test_observation: Some(FailedTestObservation {
                cargo_finished_ms: Some(u64::MAX),
                libtest_finished_ms: Some(u64::MAX),
                arm_reporter_status: None,
                arm_cargo_launch_ambiguity: None,
                reported_failed_case: Some(CASE.into()),
                fork_join_stage: None,
                git_identity_missing: false,
                cross_wi_refusal: Some(RefusalDiagnostic {
                    fixture: Fixture::Reusable,
                    phase: Phase::Recovered,
                    kind: RefusalKind::BlockerAndUnknown,
                }),
            }),
        };
        let frame = serde_json::to_string(&row).unwrap();
        assert!(frame.len() <= MAX_DETAIL_BYTES);
        assert_eq!(
            OwnedWorkspaceFailure::parse(&format!("{MARKER}{frame}")),
            Some(row.clone())
        );
        let oversized = format!("{MARKER}{frame}{}", " ".repeat(MAX_DETAIL_BYTES));
        assert!(OwnedWorkspaceFailure::parse(&oversized).is_none());
        let value = serde_json::to_value(row).unwrap();
        for (key, foreign) in [
            ("id", json!("cockpit-cli/test/foreign")),
            ("timed_out", json!(true)),
            ("reason", json!("timeout")),
            ("signal", json!(9)),
            ("exit_code", json!(0)),
        ] {
            let mut rejected = value.clone();
            rejected[key] = foreign;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{rejected}")).is_none());
        }
        let mut malformed = value;
        malformed["test_observation"]["crossWiRefusal"]["kind"] = json!("private detail");
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{malformed}")).is_none());

        let arm_row = json!({
            "phase":"group", "id":ARM_REPORTER_GROUP, "timed_out":false,
            "reason":"command_failed", "exit_code":101, "signal":null,
            "test_observation":{"cargoFinishedMs":null,"libtestFinishedMs":null,"armReporterStatus":"unregistered_first"},
        });
        let wire = format!("{MARKER}{arm_row}");
        assert!(wire.len() - MARKER.len() <= MAX_DETAIL_BYTES);
        let accepted = OwnedWorkspaceFailure::parse(&wire).unwrap();
        assert_eq!(serde_json::to_value(accepted).unwrap(), arm_row);
        assert!(!wire.contains("reportedFailedCase"));
        for (key, foreign) in [
            ("id", json!("cockpit-cli/bin/foreign")),
            ("timed_out", json!(true)),
            ("reason", json!("timeout")),
            ("signal", json!(9)),
            ("exit_code", json!(0)),
        ] {
            let mut rejected = arm_row.clone();
            rejected[key] = foreign;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{rejected}")).is_none());
        }
        for state in ["parsed", "arbitrary child detail"] {
            let mut rejected = arm_row.clone();
            rejected["test_observation"]["armReporterStatus"] = json!(state);
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{rejected}")).is_none());
        }
        let mut with_bits = arm_row.clone();
        with_bits["test_observation"]["armCargoLaunchAmbiguity"] = json!({
            "foreignOrMalformedRunning": false, "multipleRunning": true, "compileWithRunning": true,
        });
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{with_bits}")).is_none());
        with_bits["test_observation"]["armReporterStatus"] = json!("cargo_launch_ambiguous");
        let bounded = format!("{MARKER}{with_bits}");
        assert!(bounded.len() - MARKER.len() <= MAX_DETAIL_BYTES);
        let accepted = OwnedWorkspaceFailure::parse(&bounded).unwrap();
        assert_eq!(serde_json::to_value(accepted).unwrap(), with_bits);
        with_bits["test_observation"]["armCargoLaunchAmbiguity"]["raw"] = json!("private path");
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{with_bits}")).is_none());
        with_bits["test_observation"]["armCargoLaunchAmbiguity"] = json!({
            "foreignOrMalformedRunning": false, "multipleRunning": false, "compileWithRunning": false,
        });
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{with_bits}")).is_none());

        let mut rejected = arm_row;
        rejected["test_observation"]["reportedFailedCase"] = json!(
            "workspace_package_runner::progress::arm_failure::tests::arm_owned_reporter_validates_serial_first_enrolled_case"
        );
        rejected["test_observation"]["libtestFinishedMs"] = json!(1200);
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{rejected}")).is_none());
        rejected["test_observation"]["armReporterStatus"] = json!("parsed");
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{rejected}")).is_some());
    }

    #[test]
    fn reports_only_registered_group_identity_and_distinguishes_timeouts_and_missing() {
        let group = TestGroup {
            id: "cockpit-cli/test/fixture".into(),
            package: "cockpit-cli".into(),
            kind: "test".into(),
            name: "fixture".into(),
            args: vec![],
        };
        let registry = [group];
        let failed = |id, timed| {
            json!({"groups": [{"id": id, "state": "failed",
            "timedOut": timed, "exitCode": 1, "processExitCode": 101, "failureReason": "command_failed", "diagnostic": "never export arbitrary child content"}]})
        };
        for timed_out in [true, false] {
            let result =
                first_failed_group(&failed("cockpit-cli/test/fixture", timed_out), &registry)
                    .unwrap();
            assert_eq!(
                result,
                OwnedWorkspaceFailure::Group {
                    id: "cockpit-cli/test/fixture".into(),
                    timed_out,
                    reason: GroupFailureReason::CommandFailed,
                    exit_code: Some(101),
                    signal: None,
                    test_observation: None,
                }
            );
            let line = format!("{MARKER}{}", serde_json::to_string(&result).unwrap());
            assert_eq!(OwnedWorkspaceFailure::parse(&line), Some(result));
        }
        assert_eq!(
            first_failed_group(&failed("secret/test/path", false), &registry),
            None
        );
        assert_eq!(first_failed_group(&json!({}), &registry), None);
        assert_eq!(
            OwnedWorkspaceFailure::parse(
                r#"COCKPIT_ORDINARY_WORKSPACE_FAILURE:{"phase":"group","id":"cockpit-cli/test/fixture","timed_out":false,"stderr":"secret"}"#,
            ),
            None
        );
        assert_eq!(
            OwnedWorkspaceFailure::parse(
                r#"COCKPIT_ORDINARY_WORKSPACE_FAILURE:{"phase":"metadata"}"#,
            ),
            Some(OwnedWorkspaceFailure::Metadata)
        );
    }
}
