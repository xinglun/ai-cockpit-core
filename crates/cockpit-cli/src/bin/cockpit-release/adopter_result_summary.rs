use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) output: PathBuf,
    #[arg(long)]
    pub(crate) steps_jsonl: Option<PathBuf>,
    #[arg(long)]
    pub(crate) exit_code: u8,
    #[arg(long)]
    pub(crate) started_at: String,
    #[arg(long)]
    pub(crate) finished_at: String,
    #[arg(long)]
    pub(crate) release_published: bool,
    #[arg(long)]
    pub(crate) staged_candidate: bool,
    #[arg(long)]
    pub(crate) repository: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) rust_toolchain: Option<String>,
    #[arg(long)]
    pub(crate) runtime_version: Option<String>,
    #[arg(long)]
    pub(crate) runtime_digest: Option<String>,
    #[arg(long)]
    pub(crate) repository_id: Option<String>,
    #[arg(long)]
    pub(crate) source_repository_id: Option<String>,
    #[arg(long)]
    pub(crate) close_decision_validated: bool,
    #[arg(long)]
    pub(crate) close_decision_work_item: Option<String>,
    #[arg(long)]
    pub(crate) close_decision_repository_id: Option<String>,
    #[arg(long)]
    pub(crate) close_decision_digest: Option<String>,
    #[arg(long)]
    pub(crate) close_decision_path: Option<String>,
    #[arg(long)]
    pub(crate) failure_reason: Option<String>,
    #[arg(long)]
    pub(crate) write_initial_checksums: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AcceptanceReceipt {
    schema_version: u8,
    started_at: String,
    finished_at: String,
    release_published: bool,
    staged_candidate: bool,
    adopter_acceptance: &'static str,
    repository: String,
    tag: String,
    target: String,
    rust_toolchain: Option<String>,
    runtime_version: Option<String>,
    runtime_digest: Option<String>,
    repository_id: Option<String>,
    source_repository_id: Option<String>,
    close_decision: CloseDecision,
    cleanup_state: &'static str,
    cleanup_error: Option<String>,
    steps: Vec<Value>,
    failure_reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CloseDecision {
    validated: bool,
    work_item_id: Option<String>,
    repository_id: Option<String>,
    artifact_path: Option<String>,
    digest: Option<String>,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    if inputs.write_initial_checksums {
        return finalize_initial_report(inputs);
    }
    let exit_code = inputs.exit_code;
    write_report(&inputs)?;
    println!("written");
    Ok(ExitCode::from(exit_code))
}

fn finalize_initial_report(inputs: Inputs) -> Result<ExitCode> {
    let report_result = write_report(&inputs);
    let sums_result = crate::staged_acceptance_checksums::run(
        &inputs.output,
        crate::staged_acceptance_checksums::ChecksumMode::Write,
    );
    let report_status = if report_result.is_ok() {
        inputs.exit_code
    } else {
        1
    };
    let report_result = match report_result {
        Ok(()) => "written",
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            "failed"
        }
    };
    let sums_status = match sums_result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            1
        }
    };
    println!(
        "{}",
        serde_json::json!({
            "summaryResult": report_result,
            "initialSumsStatus": sums_status
        })
    );
    Ok(ExitCode::from(report_status))
}

pub(crate) fn write_report(inputs: &Inputs) -> Result<()> {
    validate_timestamp(&inputs.started_at, "startedAt")?;
    validate_timestamp(&inputs.finished_at, "finishedAt")?;
    ensure!(
        valid_repository(&inputs.repository),
        "repository must be OWNER/REPOSITORY"
    );
    ensure!(valid_tag(&inputs.tag), "tag must be a canonical vX.Y.Z tag");
    ensure!(
        matches!(
            inputs.target.as_str(),
            "aarch64-apple-darwin"
                | "aarch64-unknown-linux-gnu"
                | "x86_64-apple-darwin"
                | "x86_64-pc-windows-msvc"
                | "x86_64-unknown-linux-gnu"
        ),
        "unsupported target"
    );
    let output_metadata = fs::symlink_metadata(&inputs.output).with_context(|| {
        format!(
            "read acceptance output directory {}",
            inputs.output.display()
        )
    })?;
    ensure!(
        output_metadata.is_dir() && !output_metadata.file_type().is_symlink(),
        "acceptance output must be a regular non-symlink directory"
    );
    let steps = read_steps(inputs.steps_jsonl.as_deref())?;
    let failure_reason = match (inputs.exit_code, nonempty(inputs.failure_reason.clone())) {
        (0, reason) => reason,
        (_, Some(reason)) => Some(reason),
        (status, None) => Some(format!("command exited with status {status}")),
    };
    let receipt = AcceptanceReceipt {
        schema_version: 1,
        started_at: inputs.started_at.clone(),
        finished_at: inputs.finished_at.clone(),
        release_published: inputs.release_published,
        staged_candidate: inputs.staged_candidate,
        adopter_acceptance: if inputs.exit_code == 0 {
            "passed"
        } else {
            "failed"
        },
        repository: inputs.repository.clone(),
        tag: inputs.tag.clone(),
        target: inputs.target.clone(),
        rust_toolchain: nonempty(inputs.rust_toolchain.clone()),
        runtime_version: nonempty(inputs.runtime_version.clone()),
        runtime_digest: nonempty(inputs.runtime_digest.clone()),
        repository_id: nonempty(inputs.repository_id.clone()),
        source_repository_id: nonempty(inputs.source_repository_id.clone()),
        close_decision: CloseDecision {
            validated: inputs.close_decision_validated,
            work_item_id: nonempty(inputs.close_decision_work_item.clone()),
            repository_id: nonempty(inputs.close_decision_repository_id.clone()),
            artifact_path: nonempty(inputs.close_decision_path.clone()),
            digest: nonempty(inputs.close_decision_digest.clone()),
        },
        cleanup_state: "pending",
        cleanup_error: None,
        steps,
        failure_reason,
    };
    write_receipt(&inputs.output, &receipt)?;
    Ok(())
}

fn read_steps(path: Option<&Path>) -> Result<Vec<Value>> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("read adopter step log {}", path.display()))?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "adopter step log must be a regular non-symlink file"
    );
    let mut steps = Vec::new();
    for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(&line)
            .with_context(|| format!("parse adopter step log line {}", index + 1))?;
        let object = value
            .as_object()
            .with_context(|| format!("adopter step log line {} must be an object", index + 1))?;
        ensure!(
            object
                .keys()
                .all(|key| matches!(key.as_str(), "name" | "state" | "reason")),
            "adopter step log line {} has an unknown field",
            index + 1
        );
        ensure!(
            object
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| !name.is_empty()),
            "adopter step log line {} has no name",
            index + 1
        );
        ensure!(
            matches!(
                object.get("state").and_then(Value::as_str),
                Some("passed" | "failed")
            ),
            "adopter step log line {} has an invalid state",
            index + 1
        );
        ensure!(
            object
                .get("reason")
                .is_none_or(|reason| reason.as_str().is_some()),
            "adopter step log line {} has an invalid reason",
            index + 1
        );
        steps.push(value);
    }
    Ok(steps)
}

fn write_receipt(output: &Path, receipt: &AcceptanceReceipt) -> Result<()> {
    let path = output.join("acceptance.json");
    match fs::symlink_metadata(&path) {
        Ok(metadata) => ensure!(
            metadata.is_file() && !metadata.file_type().is_symlink(),
            "acceptance receipt must be a regular non-symlink file"
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("inspect existing acceptance receipt"),
    }
    let mut file = tempfile::NamedTempFile::new_in(output)
        .with_context(|| format!("create acceptance receipt in {}", output.display()))?;
    serde_json::to_writer_pretty(file.as_file_mut(), receipt)
        .context("encode adopter acceptance receipt")?;
    file.as_file_mut().write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(&path)
        .with_context(|| format!("write acceptance receipt {}", path.display()))?;
    Ok(())
}

fn validate_timestamp(value: &str, label: &str) -> Result<()> {
    chrono::DateTime::parse_from_rfc3339(value)
        .with_context(|| format!("{label} must be an RFC 3339 timestamp"))?;
    Ok(())
}

pub(crate) fn valid_repository(value: &str) -> bool {
    let Some((owner, repository)) = value.split_once('/') else {
        return false;
    };
    !owner.is_empty() && !repository.is_empty() && !repository.contains('/')
}

pub(crate) fn valid_tag(value: &str) -> bool {
    let Some(version) = value.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<_> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}
