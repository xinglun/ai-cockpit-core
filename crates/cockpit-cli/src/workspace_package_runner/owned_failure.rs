#[cfg(all(target_os = "linux", test))]
mod deadline_tests;

use super::progress::{
    FailedTestObservation, matches_bin_capture_terminal, matches_completed_fixture_terminal,
    matches_dispatch_failure_roster, matches_dispatch_fixture_terminal, valid_failed_case,
    valid_fork_join_observation,
};
#[cfg(target_os = "linux")]
use super::target_plan::TargetPlan;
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
                    && test_observation.as_ref().is_none_or(|obs| {
                        obs.dispatch_fixture_phase.is_none()
                            || matches_dispatch_fixture_terminal(
                                id,
                                *timed_out,
                                Some(*reason),
                                *exit_code,
                                *signal,
                                obs,
                            )
                    })
                    && valid_fixture_failure_stage(
                        id,
                        *timed_out,
                        *reason,
                        *exit_code,
                        *signal,
                        test_observation.as_ref(),
                    )
                    && valid_fixture_detail(
                        id,
                        *timed_out,
                        *reason,
                        *exit_code,
                        *signal,
                        test_observation.as_ref(),
                    )
                    && test_observation.as_ref().is_none_or(|obs| {
                        matches_dispatch_failure_roster(
                            id, *timed_out, *reason, *exit_code, *signal, obs,
                        )
                    })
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

fn valid_fixture_detail(
    id: &str,
    timed_out: bool,
    reason: GroupFailureReason,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: Option<&FailedTestObservation>,
) -> bool {
    observation.is_none_or(|obs| {
        obs.fixture_detail.as_ref().is_none_or(|detail| {
            if let super::progress::fixture_assertion::FixtureDetail::CompositionCaptureBoundary(
                detail,
            ) = detail
            {
                return super::progress::composition_capture::matches_terminal(
                    id, Some(reason), timed_out, exit_code, signal,
                ) && obs.fixture_failure_stage.is_none()
                    && detail.valid();
            }
            if let super::progress::fixture_assertion::FixtureDetail::BinCaptureMarkers(markers) =
                detail
            {
                return matches_bin_capture_terminal(
                    id,
                    Some(reason),
                    timed_out,
                    exit_code,
                    signal,
                ) && obs.fixture_failure_stage.is_none()
                    && markers.valid();
            }
            if matches!(detail,
                super::progress::fixture_assertion::FixtureDetail::CrossWiFixtureStage(
                    cockpit_cli::cross_wi_acceptance::refusal_diagnostic::FixtureFailureStage::RefusalConfirmed
                )
            ) && obs.cross_wi_refusal.is_none() {
                return false;
            }
            matches_completed_fixture_terminal(timed_out, Some(reason), exit_code, signal, obs)
                && obs
                    .reported_failed_case
                    .as_deref()
                    .is_some_and(|case| detail.matches_fixture(id, case, obs.fixture_failure_stage))
        })
    })
}

fn valid_fixture_failure_stage(
    id: &str,
    timed_out: bool,
    reason: super::GroupFailureReason,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: Option<&FailedTestObservation>,
) -> bool {
    observation.is_none_or(|obs| {
        obs.fixture_failure_stage.is_none_or(|stage| {
            matches_completed_fixture_terminal(timed_out, Some(reason), exit_code, signal, obs)
                && obs
                    .reported_failed_case
                    .as_deref()
                    .is_some_and(|case| stage.matches_fixture(id, case))
        })
    })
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
    select_failed_groups(report, expected, |_| true)
}

fn select_failed_groups(
    report: &Value,
    expected: &[TestGroup],
    include: impl Fn(&Value) -> bool,
) -> Option<OwnedWorkspaceFailures> {
    let groups = report["groups"].as_array()?;
    let mut failed = groups.iter().zip(expected).filter_map(|(group, known)| {
        if group["id"] != known.id
            || !valid_id(&known.id)
            || group["state"] != "failed"
            || !include(group)
        {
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
        if let Some(observation) = &mut test_observation
            && (!matches_dispatch_fixture_terminal(
                &known.id,
                timed_out,
                Some(reason),
                exit_code,
                signal,
                observation,
            ) || !group["terminationSignal"].is_null())
        {
            observation.dispatch_fixture_phase = None;
        }
        if (!valid_fixture_failure_stage(
            &known.id,
            timed_out,
            reason,
            exit_code,
            signal,
            test_observation.as_ref(),
        ) || !group["terminationSignal"].is_null())
            && let Some(observation) = &mut test_observation
        {
            observation.fixture_failure_stage = None;
        }
        if (!valid_fixture_detail(
            &known.id,
            timed_out,
            reason,
            exit_code,
            signal,
            test_observation.as_ref(),
        ) || !group["terminationSignal"].is_null())
            && let Some(observation) = &mut test_observation
        {
            observation.fixture_detail = None;
        }
        if let Some(observation) = &mut test_observation
            && (!matches_dispatch_failure_roster(
                &known.id,
                timed_out,
                reason,
                exit_code,
                signal,
                observation,
            ) || !group["terminationSignal"].is_null())
        {
            observation.dispatch_failure_roster = None;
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

#[cfg(target_os = "linux")]
pub(super) fn finish_workspace_failures(
    report: &Value,
    expected: &TargetPlan,
    deadline_reached: bool,
    emit: impl FnOnce(&OwnedWorkspaceFailures) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if deadline_reached {
        if let Some(failures) = completed_failures_before_cutoff(report, expected) {
            let _ = emit(&failures);
        }
        return Err(OwnedWorkspaceFailure::Deadline.into());
    }
    if let Some(failures) = failed_groups(report, &expected.groups) {
        emit(&failures)?;
        let first = failures.groups[0].clone();
        return Err(anyhow::Error::new(first).context(failures));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn completed_failures_before_cutoff(
    report: &Value,
    expected: &TargetPlan,
) -> Option<OwnedWorkspaceFailures> {
    let groups = report["groups"].as_array()?;
    let timings = report["timing"]["groups"].as_array()?;
    if report["schemaVersion"] != 1
        || report["state"] != "failed"
        || report["complete"] != false
        || report["planned"] != serde_json::json!(expected.packages)
        || report["metadataDigest"] != expected.metadata_digest
        || report["groupMetadataDigest"] != expected.metadata_digest
        || report["targetInventory"] != serde_json::json!(expected.inventory)
        || report["verificationReceiptState"] != "not_provided"
        || report["executedByHostedRuntime"] != serde_json::json!([])
        || groups.len() != expected.groups.len()
        || timings.len() > groups.len()
        || report["processesSpawned"].as_u64()? != timings.len() as u64
    {
        return None;
    }
    let mut bound_ids = std::collections::BTreeSet::new();
    for (row, planned) in groups.iter().zip(&expected.groups) {
        if !valid_id(&planned.id)
            || !bound_ids.insert(planned.id.as_str())
            || row["id"] != planned.id
            || row["package"] != planned.package
            || row["kind"] != planned.kind
            || row["name"] != planned.name
            || row["args"] != serde_json::json!(planned.args)
        {
            return None;
        }
    }
    let mut spawned = std::collections::BTreeSet::new();
    for row in timings {
        let id = row["id"].as_str()?;
        if !bound_ids.contains(id) || !spawned.insert(id) || row["elapsedMs"].as_u64().is_none() {
            return None;
        }
    }
    select_failed_groups(report, &expected.groups, |row| {
        row["timedOut"] == false
            && row["failureReason"] == "command_failed"
            && row.get("terminationSignal").is_some_and(Value::is_null)
            && row["processExitCode"]
                .as_i64()
                .is_some_and(|code| (1..=255).contains(&code))
            && row["id"].as_str().is_some_and(|id| spawned.contains(id))
    })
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
                reported_failed_case: Some(CASE.into()),
                fork_join_stage: None,
                git_identity_missing: false,
                dispatch_fixture_phase: None,
                fixture_failure_stage: None,
                fixture_detail: None,
                dispatch_failure_roster: None,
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
        for (id, case, role, stage) in [
            (
                "cockpit-cli/test/verification_dispatch_contract",
                "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic",
                "dispatch",
                "positive_receipt",
            ),
            (
                "cockpit-repository/test/collaboration_admission",
                "external_observer_error_allows_only_a_fresh_safe_formal_retry",
                "collaboration",
                "second_cleanup",
            ),
        ] {
            let row = json!({
                "phase": "group", "id": id, "timed_out": false, "reason": "command_failed",
                "exit_code": 101, "signal": null,
                "test_observation": {
                    "cargoFinishedMs": 1, "libtestFinishedMs": 1, "reportedFailedCase": case,
                    "fixtureFailureStage": {"fixture": role, "stage": stage},
                }
            });
            let live = OwnedWorkspaceFailure::parse(&format!("{MARKER}{row}")).unwrap();
            assert_eq!(serde_json::to_value(live).unwrap(), row);
            for (key, value) in [
                ("id", json!("other/test/target")),
                ("timed_out", json!(true)),
                ("reason", json!("launch")),
                ("exit_code", json!(0)),
                ("signal", json!(9)),
            ] {
                let mut foreign = row.clone();
                foreign[key] = value;
                assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{foreign}")).is_none());
            }
            for (key, value) in [
                ("reportedFailedCase", json!("other")),
                ("libtestFinishedMs", Value::Null),
                (
                    "fixtureFailureStage",
                    json!({"fixture": "other", "stage": "unknown"}),
                ),
            ] {
                let mut foreign = row.clone();
                foreign["test_observation"][key] = value;
                assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{foreign}")).is_none());
            }
        }
        use super::super::progress::fixture_assertion::tests as fixture_observations;
        fixture_observations::completed_marker_accepts_both_roles_and_refuses_wrong_custody();
        fixture_observations::completed_marker_rejects_nonterminal_capture();
        fixture_observations::fixture_observation_impact_selects_existing_contract();
        fixture_observations::exact_marker_rejections_and_peer_call_custody();
        fixture_observations::dispatch_multifailure_retains_original_custody();
        dispatch_multi_failure_is_bounded_and_requires_original_terminal();
        bin_capture_flags_are_not_completion_evidence();
        bin_observer_frames_bind_only_the_current_capture();
        cross_wi_stage_requires_the_current_named_outer_failure();
        #[cfg(target_os = "linux")]
        {
            deadline_tests::completed_case_and_aggregate_deadline_are_both_retained();
            deadline_tests::no_incomplete_cancelled_or_unbound_row_can_be_a_completed_failure();
        }
    }

    fn cross_wi_stage_requires_the_current_named_outer_failure() {
        use super::super::progress::{CompletedFailureCapture, failure_observation};
        use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{
            CASE, Fixture, FixtureFailureStage, GROUP, Phase, RefusalDiagnostic, RefusalKind,
        };
        let closed = format!(
            "running 1 test\ntest {CASE} ... FAILED\n\nfailures:\n\n---- {CASE} stdout ----\n\nopaque\n\nfailures:\n    {CASE}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n"
        );
        let frame = FixtureFailureStage::ReceiptValidation.frame().unwrap();
        let confirm = FixtureFailureStage::RefusalConfirmed.frame().unwrap();
        let collect_raw = |group: &str, timed_out, signal, stdout: &str, stderr: &str| {
            let mut obs = failure_observation(stdout, stderr);
            obs.attach_known_failure_details(CompletedFailureCapture {
                group,
                reason: Some(GroupFailureReason::CommandFailed),
                timed_out,
                exit_code: Some(101),
                signal,
                stdout,
                stderr,
            });
            serde_json::to_value(obs).unwrap()["fixtureDetail"].clone()
        };
        assert_eq!(
            collect_raw(GROUP, false, None, &closed, &frame),
            Value::Null
        );
        let collect = |group: &str, timed_out, signal, stdout: &str, stderr: &str| {
            let terminal_stderr = format!("     Running synthetic-cross-wi-fixture\n{stderr}");
            collect_raw(group, timed_out, signal, stdout, &terminal_stderr)
        };
        assert_eq!(
            collect(GROUP, false, None, &closed, &frame)["value"],
            "receipt_validation"
        );
        let absent = Value::Null;
        assert_eq!(collect(GROUP, false, Some(9), &closed, &frame), absent);
        assert_eq!(collect(GROUP, true, None, &closed, &frame), absent);
        assert_eq!(
            collect("foreign/test/group", false, None, &closed, &frame),
            absent
        );
        assert_eq!(collect(GROUP, false, None, &closed, &confirm), absent);
        let old = RefusalDiagnostic {
            fixture: Fixture::Ordinary,
            phase: Phase::Initial,
            kind: RefusalKind::UnknownOnly,
        };
        let with_old = closed.replace("opaque", &old.test_frame());
        assert_eq!(
            collect(GROUP, false, None, &with_old, &confirm)["value"],
            "refusal_confirmed"
        );
        let row = json!({
            "phase":"group","id":GROUP,"timed_out":false,"reason":"command_failed","exit_code":101,"signal":null,
            "test_observation":{
                "cargoFinishedMs":u64::MAX,"libtestFinishedMs":u64::MAX,"reportedFailedCase":CASE,
                "crossWiRefusal":old,"fixtureDetail":{"kind":"cross_wi_fixture_stage","value":"refusal_confirmed"}
            }
        });
        let bytes = serde_json::to_string(&row).unwrap();
        assert!(bytes.len() <= MAX_DETAIL_BYTES);
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{bytes}")).is_some());
        for bad in [
            String::new(),
            frame.trim_end().into(),
            format!("{frame}{frame}"),
            frame.replace("receipt_validation", "secret/marker"),
        ] {
            assert_eq!(collect(GROUP, false, None, &closed, &bad), absent);
        }
        for bad in [
            closed.replace("opaque", "running 1 test\ninner payload"),
            closed.replace(CASE, "foreign_case"),
            format!("{closed}{closed}"),
            closed.replace("opaque", frame.trim_end()),
        ] {
            assert_eq!(collect(GROUP, false, None, &bad, &frame), absent);
        }
    }

    fn bin_observer_frames_bind_only_the_current_capture() {
        use super::super::progress::{CompletedFailureCapture, failure_observation};
        let group = "cockpit-cli/bin/ai-cockpit";
        let binding = format!("sha256:{}", "9".repeat(64));
        let other = format!("sha256:{}", "a".repeat(64));
        let entry = format!("COCKPIT_BIN_OBSERVER_V1:{binding}:enter\n");
        let terminal =
            |token: &str, result: &str| format!("COCKPIT_BIN_OBSERVER_V1:{token}:{result}\n");
        let ok = terminal(&binding, "nonzero");
        let io = terminal(&binding, "status_io");
        let mismatched = terminal(&other, "nonzero");
        for (stdout, stderr, expected) in [
            ("", "".into(), "missing"),
            ("", entry.clone(), "return_unobserved"),
            ("", format!("{entry}{ok}"), "returned_nonzero"),
            ("", format!("{entry}{io}"), "status_io_unknown"),
            ("", format!("{entry}{mismatched}"), "withheld"),
            ("", format!("{entry}{ok}{ok}"), "withheld"),
            ("", format!("{ok}{entry}"), "withheld"),
            ("", format!("{entry}{}", ok.trim_end()), "withheld"),
            (ok.as_str(), format!("{entry}{ok}"), "withheld"),
        ] {
            let mut observation = failure_observation(stdout, &stderr);
            observation.attach_known_failure_details(CompletedFailureCapture {
                group,
                reason: Some(GroupFailureReason::CommandFailed),
                timed_out: false,
                exit_code: Some(101),
                signal: None,
                stdout,
                stderr: &stderr,
            });
            observation.attach_owned_bin_observer(stdout, &stderr, &binding);
            let wire = serde_json::to_string(&observation).unwrap();
            let value: Value = serde_json::from_str(&wire).unwrap();
            assert_eq!(value["fixtureDetail"]["value"]["observer"], expected);
            assert!(!wire.contains(&binding));
        }
        let aggregate = "running 1 test\ntest result: ok.\nrunning 1 test\ntest result: FAILED.\n";
        for (raw, boundary, wait, first) in [
            (
                "nonzero:745:101",
                "returned_nonzero",
                json!({"elapsedMs":745,"directExitCode":101}),
                json!("exact_test_case"),
            ),
            (
                "success:42:0",
                "returned_success",
                json!({"elapsedMs":42,"directExitCode":0}),
                json!("after_direct_harness"),
            ),
            (
                "without_code:5:-",
                "returned_without_code",
                json!({"elapsedMs":5,"directExitCode":null}),
                Value::Null,
            ),
            ("nonzero:1:0", "withheld", Value::Null, Value::Null),
            (
                "nonzero:4294967296:101",
                "withheld",
                Value::Null,
                Value::Null,
            ),
            ("nonzero:01:101", "withheld", Value::Null, Value::Null),
            ("nonzero:1:101:opaque", "withheld", Value::Null, Value::Null),
        ] {
            let stderr = format!("{entry}{}", terminal(&binding, raw));
            let mut observation = failure_observation(aggregate, &stderr);
            observation.attach_known_failure_details(CompletedFailureCapture {
                group,
                reason: Some(GroupFailureReason::CommandFailed),
                timed_out: false,
                exit_code: Some(101),
                signal: None,
                stdout: aggregate,
                stderr: &stderr,
            });
            observation.attach_owned_bin_observer(aggregate, &stderr, &binding);
            let value = serde_json::to_value(observation).unwrap();
            assert!(value["reportedFailedCase"].is_null());
            let metrics = &value["fixtureDetail"]["value"];
            assert_eq!(metrics["observer"], boundary);
            assert_eq!(metrics["harnessWait"], wait);
            assert_eq!(metrics["firstUnavailable"], first);
        }
    }

    fn bin_capture_flags_are_not_completion_evidence() {
        use super::super::progress::{CompletedFailureCapture, failure_observation};
        let group = "cockpit-cli/bin/ai-cockpit";
        let stdout = "test result: FAILED. 0 passed; finished in invalid\n";
        let stderr = "Finished `test` profile no time\nRunning uncertain\n";
        let collect = |group, timed_out, exit_code, signal, stdout, stderr| {
            let mut obs = failure_observation(stdout, stderr);
            obs.attach_known_failure_details(CompletedFailureCapture {
                group,
                reason: Some(GroupFailureReason::CommandFailed),
                timed_out,
                exit_code,
                signal,
                stdout,
                stderr,
            });
            serde_json::to_value(obs).unwrap()
        };
        let value = collect(group, false, Some(101), None, stdout, stderr);
        assert_eq!(
            value["fixtureDetail"],
            json!({"kind":"bin_capture_markers", "value":{
                "cargoFinished":"one_invalid", "running":"one_unverified", "libtestFooter":"one_invalid"
            }})
        );
        assert_eq!(
            collect(group, false, Some(101), None, "", "")["fixtureDetail"]["value"],
            json!({
                "cargoFinished":"absent", "running":"absent", "libtestFooter":"absent"
            })
        );
        let duplicate = format!("{stderr}{stderr}");
        assert_eq!(
            collect(group, false, Some(101), None, stdout, &duplicate)["fixtureDetail"]["value"]["running"],
            "multiple"
        );
        for (target, timed_out, rc, signal) in [
            (group, true, Some(101), None),
            (group, false, Some(101), Some(9)),
            (group, false, Some(0), None),
            ("foreign/bin/name", false, Some(101), None),
        ] {
            assert!(
                collect(target, timed_out, rc, signal, stdout, stderr)["fixtureDetail"].is_null()
            );
        }
        let mut row = json!({"phase":"group","id":group,"reason":"command_failed","timed_out":false,
            "exit_code":101,"signal":null,"test_observation":value});
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{row}")).is_some());
        row["test_observation"]["fixtureDetail"]["value"]["running"] = json!("one_valid");
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{row}")).is_none());
    }

    #[test]
    fn composition_capture_binds_a_finite_diagnostic_to_the_exact_failed_group() {
        use super::super::progress::{CompletedFailureCapture, failure_observation};
        let group = "cockpit-verification/test/composition";
        let stdout = "running 53 tests\nprivate test output\n";
        let stderr = "serializing process-observer test target: composition-0123456789abcdef\nRunning private alias\n";
        let mut observation = failure_observation(stdout, stderr);
        observation.attach_known_failure_details(CompletedFailureCapture {
            group,
            reason: Some(GroupFailureReason::CommandFailed),
            timed_out: false,
            exit_code: Some(101),
            signal: None,
            stdout,
            stderr,
        });
        let row = json!({"phase":"group","id":group,"reason":"command_failed","timed_out":false,
            "exit_code":101,"signal":null,"test_observation":observation});
        assert_eq!(
            row["test_observation"]["fixtureDetail"],
            json!({
                "kind":"composition_capture_boundary",
                "value":{"runner":"one_valid", "heading":"one_valid",
                         "cargoRunning":"one_unverified", "libtestFooter":"absent"}
            })
        );
        let wire = format!("{MARKER}{row}");
        assert!(OwnedWorkspaceFailure::parse(&wire).is_some());
        assert!(!wire.contains("private"));
        assert!(!wire.contains("0123456789abcdef"));
        for (field, replacement) in [
            ("id", json!("other/test/composition")),
            ("timed_out", json!(true)),
            ("exit_code", json!(0)),
            ("signal", json!(9)),
        ] {
            let mut foreign = row.clone();
            foreign[field] = replacement;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{foreign}")).is_none());
        }
        let mut malformed = row;
        malformed["test_observation"]["fixtureDetail"]["value"]["runner"] = json!("one_unverified");
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{malformed}")).is_none());
    }

    fn dispatch_multi_failure_is_bounded_and_requires_original_terminal() {
        let mut row = json!({
            "phase": "group",
            "id": "cockpit-cli/test/verification_dispatch_contract",
            "timed_out": false,
            "reason": "command_failed",
            "exit_code": 101,
            "signal": null,
            "test_observation": {
                "cargoFinishedMs": 1420,
                "libtestFinishedMs": 2270,
                "reportedFailedCase": "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic",
                "fixtureDetail": {"kind": "dispatch_marker_rejection", "value": "non_singleton"},
                "dispatchFailureRoster": {"kind": "confirmed", "value": {
                    "count": 4, "mask": 15, "stage": "positive_receipt"
                }},
            }
        });
        let bound = serde_json::to_string(&row).unwrap();
        assert!(bound.len() <= MAX_DETAIL_BYTES);
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{bound}")).is_some());
        for (key, value) in [
            ("id", json!("cockpit-cli/test/foreign")),
            ("timed_out", json!(true)),
            ("reason", json!("timeout")),
            ("exit_code", json!(0)),
            ("signal", json!(9)),
        ] {
            let mut crossed = row.clone();
            crossed[key] = value;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{crossed}")).is_none());
        }
        for (key, value) in [
            ("count", json!(5)),
            ("count", json!(2)),
            ("mask", json!(31)),
            ("stage", json!("foreign_stage")),
            ("secret", json!("not allowed")),
        ] {
            let mut bad = row.clone();
            bad["test_observation"]["dispatchFailureRoster"]["value"][key] = value;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{bad}")).is_none());
        }
        row["test_observation"]["fixtureDetail"] = Value::Null;
        assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{row}")).is_none());
    }

    #[test]
    fn dispatch_assertion_phase_requires_exact_completed_fixture_failure() {
        let row = json!({
            "phase": "group",
            "id": "cockpit-cli/test/verification_dispatch_contract",
            "timed_out": false,
            "reason": "command_failed",
            "exit_code": 101,
            "signal": null,
            "test_observation": {
                "cargoFinishedMs": 1420,
                "libtestFinishedMs": 2270,
                "reportedFailedCase": "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic",
                "dispatchFixturePhase": "positive_receipt",
                "fixtureDetail": {"kind": "dispatch_marker_rejection", "value": "missing"}
            }
        });
        let valid = OwnedWorkspaceFailure::parse(&format!("{MARKER}{row}")).expect("closed frame");
        assert_eq!(serde_json::to_value(valid).unwrap(), row);
        for (key, value) in [
            ("id", json!("cockpit-cli/test/foreign")),
            ("timed_out", json!(true)),
            ("reason", json!("timeout")),
            ("exit_code", json!(0)),
            ("signal", json!(9)),
        ] {
            let mut other = row.clone();
            other[key] = value;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{other}")).is_none());
        }
        for (key, value) in [
            ("reportedFailedCase", json!("foreign_case")),
            ("libtestFinishedMs", serde_json::Value::Null),
            ("dispatchFixturePhase", json!("unchecked detail")),
            (
                "fixtureDetail",
                json!({"kind":"dispatch_marker_rejection","value":"unregistered_fixture"}),
            ),
        ] {
            let mut other = row.clone();
            other["test_observation"][key] = value;
            assert!(OwnedWorkspaceFailure::parse(&format!("{MARKER}{other}")).is_none());
        }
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
