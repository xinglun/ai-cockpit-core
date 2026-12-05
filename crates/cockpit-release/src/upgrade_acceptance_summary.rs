use std::{error::Error, fs, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeAcceptanceSummaryInput {
    pub started_at: String,
    pub finished_at: String,
    pub exit_code: i32,
    pub release_published: bool,
    pub staged_candidate: bool,
    pub repository: String,
    pub from_tag: String,
    pub to_tag: String,
    pub target: String,
    pub rust_toolchain: Option<String>,
    pub from_runtime_version: Option<String>,
    pub to_runtime_version: Option<String>,
    pub from_runtime_digest: Option<String>,
    pub to_runtime_digest: Option<String>,
    pub repository_id: Option<String>,
    pub source_repository_id: Option<String>,
    pub close_decision: UpgradeCloseDecision,
    pub steps: Vec<Value>,
    pub failure_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeCloseDecision {
    pub validated: bool,
    pub work_item_id: Option<String>,
    pub repository_id: Option<String>,
    pub artifact_path: Option<String>,
    pub digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcceptanceReportUpdate {
    Cleanup { state: String, reason: String },
    MarkFailed { reason: String },
}

#[derive(Serialize)]
struct UpgradeAcceptanceStep<'a> {
    name: &'a str,
    state: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

pub fn render_step(
    name: &str,
    state: &str,
    reason: Option<&str>,
) -> Result<String, serde_json::Error> {
    serde_json::to_string(&UpgradeAcceptanceStep {
        name,
        state,
        reason: reason.filter(|reason| !reason.is_empty()),
    })
}

pub fn read_steps_jsonl(path: &Path) -> Result<Vec<Value>, Box<dyn Error>> {
    if path.as_os_str().is_empty() {
        return Ok(Vec::new());
    }

    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(_) => return Ok(Vec::new()),
    };
    if metadata.len() == 0 {
        return Ok(Vec::new());
    }

    let file = fs::File::open(path)?;
    let steps = serde_json::Deserializer::from_reader(file)
        .into_iter::<Value>()
        .collect::<Result<Vec<_>, _>>()?;
    Ok(steps)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpgradeAcceptanceSummary {
    schema_version: u8,
    started_at: String,
    finished_at: String,
    release_published: bool,
    staged_candidate: bool,
    adopter_acceptance: AcceptanceOutcome,
    repository: String,
    from_tag: String,
    to_tag: String,
    target: String,
    rust_toolchain: Option<String>,
    from_runtime_version: Option<String>,
    to_runtime_version: Option<String>,
    from_runtime_digest: Option<String>,
    to_runtime_digest: Option<String>,
    repository_id: Option<String>,
    source_repository_id: Option<String>,
    close_decision: CloseDecisionSummary,
    cleanup_state: String,
    cleanup_error: Option<String>,
    steps: Vec<Value>,
    failure_reason: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum AcceptanceOutcome {
    Passed,
    Failed,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CloseDecisionSummary {
    validated: bool,
    work_item_id: Option<String>,
    repository_id: Option<String>,
    artifact_path: Option<String>,
    digest: Option<String>,
}

pub fn render(input: UpgradeAcceptanceSummaryInput) -> Result<String, serde_json::Error> {
    let summary = UpgradeAcceptanceSummary {
        schema_version: 1,
        started_at: input.started_at,
        finished_at: input.finished_at,
        release_published: input.release_published,
        staged_candidate: input.staged_candidate,
        adopter_acceptance: if input.exit_code == 0 {
            AcceptanceOutcome::Passed
        } else {
            AcceptanceOutcome::Failed
        },
        repository: input.repository,
        from_tag: input.from_tag,
        to_tag: input.to_tag,
        target: input.target,
        rust_toolchain: nonempty(input.rust_toolchain),
        from_runtime_version: nonempty(input.from_runtime_version),
        to_runtime_version: nonempty(input.to_runtime_version),
        from_runtime_digest: nonempty(input.from_runtime_digest),
        to_runtime_digest: nonempty(input.to_runtime_digest),
        repository_id: nonempty(input.repository_id),
        source_repository_id: nonempty(input.source_repository_id),
        close_decision: CloseDecisionSummary {
            validated: input.close_decision.validated,
            work_item_id: nonempty(input.close_decision.work_item_id),
            repository_id: nonempty(input.close_decision.repository_id),
            artifact_path: nonempty(input.close_decision.artifact_path),
            digest: nonempty(input.close_decision.digest),
        },
        cleanup_state: "pending".to_owned(),
        cleanup_error: None,
        steps: input.steps,
        failure_reason: nonempty(input.failure_reason),
    };
    let mut rendered = serde_json::to_string_pretty(&summary)?;
    rendered.push('\n');
    Ok(rendered)
}

pub fn update_report(
    input: &[u8],
    update: AcceptanceReportUpdate,
) -> Result<String, serde_json::Error> {
    let mut report: UpgradeAcceptanceSummary = serde_json::from_slice(input)?;
    match update {
        AcceptanceReportUpdate::Cleanup { state, reason } => {
            report.cleanup_state = state.clone();
            report.cleanup_error = if state == "failed" {
                report.adopter_acceptance = AcceptanceOutcome::Failed;
                if report
                    .failure_reason
                    .as_deref()
                    .is_none_or(|value| value.is_empty())
                {
                    report.failure_reason = Some(format!("cleanup failed: {reason}"));
                }
                Some(reason)
            } else {
                None
            };
        }
        AcceptanceReportUpdate::MarkFailed { reason } => {
            report.adopter_acceptance = AcceptanceOutcome::Failed;
            report.failure_reason = Some(reason);
        }
    }
    let mut rendered = serde_json::to_string_pretty(&report)?;
    rendered.push('\n');
    Ok(rendered)
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{UpgradeAcceptanceSummaryInput, UpgradeCloseDecision, render};
    use serde_json::{Value, json};

    fn input(exit_code: i32) -> UpgradeAcceptanceSummaryInput {
        UpgradeAcceptanceSummaryInput {
            started_at: "2026-11-30T10:00:00Z".into(),
            finished_at: "2026-11-30T10:05:00Z".into(),
            exit_code,
            release_published: true,
            staged_candidate: false,
            repository: "example/ai-cockpit".into(),
            from_tag: "v1.2.0".into(),
            to_tag: "v1.3.0".into(),
            target: "x86_64-unknown-linux-gnu".into(),
            rust_toolchain: Some("1.98.1".into()),
            from_runtime_version: Some("1.2.0".into()),
            to_runtime_version: Some("1.3.0".into()),
            from_runtime_digest: Some(format!("sha256:{}", "a".repeat(64))),
            to_runtime_digest: Some(format!("sha256:{}", "b".repeat(64))),
            repository_id: Some(format!("sha256:{}", "c".repeat(64))),
            source_repository_id: Some(format!("sha256:{}", "d".repeat(64))),
            close_decision: UpgradeCloseDecision {
                validated: true,
                work_item_id: Some("upgrade-fixture".into()),
                repository_id: Some(format!("sha256:{}", "e".repeat(64))),
                artifact_path: Some("work-items/upgrade-fixture.close.json".into()),
                digest: Some(format!("sha256:{}", "f".repeat(64))),
            },
            steps: vec![json!({"name":"prepare","state":"passed"})],
            failure_reason: None,
        }
    }

    #[test]
    fn passed_upgrade_summary_preserves_both_release_ends_and_existing_fields() {
        let rendered = render(input(0)).unwrap();
        assert!(rendered.ends_with('\n'));
        let actual: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(
            actual,
            json!({
                "schemaVersion": 1,
                "startedAt": "2026-11-30T10:00:00Z",
                "finishedAt": "2026-11-30T10:05:00Z",
                "releasePublished": true,
                "stagedCandidate": false,
                "adopterAcceptance": "passed",
                "repository": "example/ai-cockpit",
                "fromTag": "v1.2.0",
                "toTag": "v1.3.0",
                "target": "x86_64-unknown-linux-gnu",
                "rustToolchain": "1.98.1",
                "fromRuntimeVersion": "1.2.0",
                "toRuntimeVersion": "1.3.0",
                "fromRuntimeDigest": format!("sha256:{}", "a".repeat(64)),
                "toRuntimeDigest": format!("sha256:{}", "b".repeat(64)),
                "repositoryId": format!("sha256:{}", "c".repeat(64)),
                "sourceRepositoryId": format!("sha256:{}", "d".repeat(64)),
                "closeDecision": {
                    "validated": true,
                    "workItemId": "upgrade-fixture",
                    "repositoryId": format!("sha256:{}", "e".repeat(64)),
                    "artifactPath": "work-items/upgrade-fixture.close.json",
                    "digest": format!("sha256:{}", "f".repeat(64))
                },
                "cleanupState": "pending",
                "cleanupError": null,
                "steps": [{"name":"prepare","state":"passed"}],
                "failureReason": null
            })
        );
    }

    #[test]
    fn failed_upgrade_summary_preserves_exit_result_and_empty_defaults() {
        let mut input = input(143);
        input.release_published = false;
        input.staged_candidate = true;
        input.rust_toolchain = Some(String::new());
        input.from_runtime_version = None;
        input.to_runtime_version = None;
        input.from_runtime_digest = None;
        input.to_runtime_digest = None;
        input.repository_id = None;
        input.source_repository_id = None;
        input.close_decision = UpgradeCloseDecision {
            validated: false,
            work_item_id: Some(String::new()),
            repository_id: None,
            artifact_path: Some(String::new()),
            digest: None,
        };
        input.steps.clear();
        input.failure_reason = Some("command exited with status 143".into());
        let actual: Value = serde_json::from_str(&render(input).unwrap()).unwrap();
        assert_eq!(actual["adopterAcceptance"], "failed");
        assert_eq!(actual["failureReason"], "command exited with status 143");
        assert_eq!(actual["releasePublished"], false);
        assert_eq!(actual["stagedCandidate"], true);
        assert_eq!(actual["rustToolchain"], Value::Null);
        assert_eq!(actual["fromRuntimeVersion"], Value::Null);
        assert_eq!(actual["toRuntimeDigest"], Value::Null);
        assert_eq!(actual["repositoryId"], Value::Null);
        assert_eq!(actual["sourceRepositoryId"], Value::Null);
        assert_eq!(actual["closeDecision"]["validated"], false);
        assert_eq!(actual["closeDecision"]["workItemId"], Value::Null);
        assert_eq!(actual["closeDecision"]["artifactPath"], Value::Null);
        assert_eq!(actual["steps"], json!([]));
        assert_eq!(actual["cleanupState"], "pending");
        assert_eq!(actual["cleanupError"], Value::Null);
    }
}
