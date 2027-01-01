use super::progress::{FailedTestObservation, valid_failed_case, valid_failed_observation_details};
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
        test_observation: Option<Box<FailedTestObservation>>,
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
                test_observation,
                ..
            } => {
                valid_id(id)
                    && signal.is_none_or(|code| (1..=127).contains(&code))
                    && test_observation
                        .as_ref()
                        .and_then(|obs| obs.reported_failed_case.as_deref())
                        .is_none_or(valid_failed_case)
                    && test_observation
                        .as_deref()
                        .is_none_or(valid_failed_observation_details)
            }
            _ => true,
        }
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    if id.len() > 192 {
        return false;
    }
    if super::amendment_partition::is_partition(id) {
        return true;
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
        Some(OwnedWorkspaceFailure::Group {
            id: known.id.clone(),
            timed_out: group["timedOut"].as_bool()?,
            reason: serde_json::from_value(group["failureReason"].clone()).ok()?,
            exit_code: group["processExitCode"]
                .as_i64()
                .and_then(|code| i32::try_from(code).ok()),
            signal: group["terminationSignal"]
                .as_i64()
                .filter(|signal| (1..=127).contains(signal))
                .and_then(|signal| i32::try_from(signal).ok()),
            test_observation: serde_json::from_value::<FailedTestObservation>(
                group["failedObservation"].clone(),
            )
            .ok()
            .filter(valid_failed_observation_details)
            .filter(|observation| {
                observation
                    .reported_failed_case
                    .as_deref()
                    .is_none_or(valid_failed_case)
            })
            .map(Box::new),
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
