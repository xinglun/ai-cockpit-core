use super::progress::{FailedTestObservation, valid_failed_case, valid_fork_join_observation};
use super::{GroupFailureReason, TestGroup, valid_package_name, valid_target_name};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MARKER: &str = "COCKPIT_ORDINARY_WORKSPACE_FAILURE:";
const MAX_DETAIL_BYTES: usize = 768;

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
        match &value {
            Self::Group {
                id,
                test_observation,
                ..
            } if !valid_id(id)
                || test_observation
                    .as_ref()
                    .and_then(|obs| obs.reported_failed_case.as_deref())
                    .is_some_and(|name| !valid_failed_case(name))
                || test_observation
                    .as_ref()
                    .is_some_and(|obs| !valid_fork_join_observation(obs)) =>
            {
                None
            }
            _ => Some(value),
        }
    }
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

pub(super) fn first_failed_group(
    report: &Value,
    expected: &[TestGroup],
) -> Option<OwnedWorkspaceFailure> {
    let groups = report["groups"].as_array()?;
    groups.iter().zip(expected).find_map(|(group, known)| {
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
            test_observation: serde_json::from_value(group["failedObservation"].clone()).ok(),
        })
    })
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
