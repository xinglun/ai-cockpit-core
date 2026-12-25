use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use cockpit_release::acceptance::AcceptanceScope;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[command(flatten)]
    pub(crate) evidence: EvidenceInputs,
    #[arg(long, value_enum, default_value = "candidate")]
    pub(crate) scope: CleanupScope,
    #[arg(long)]
    pub(crate) finalize: bool,
    #[arg(long, requires = "finalize")]
    pub(crate) close_ready: bool,
    #[arg(long, default_value_t = 1)]
    pub(crate) attempt: u32,
}

#[derive(Debug, Args)]
pub(crate) struct EvidenceInputs {
    #[arg(long)]
    pub(crate) output: PathBuf,
    #[arg(long, value_enum)]
    pub(crate) state: CleanupState,
    #[arg(long)]
    pub(crate) reason: String,
    #[arg(long)]
    pub(crate) removed: bool,
    #[arg(long)]
    pub(crate) validated: bool,
    #[arg(long)]
    pub(crate) target_path: String,
    #[arg(long)]
    pub(crate) target_parent: String,
    #[arg(long)]
    pub(crate) target_basename: String,
    #[arg(long)]
    pub(crate) target_identity: String,
    #[arg(long)]
    pub(crate) prior_state: String,
    #[arg(long)]
    pub(crate) prior_reason: String,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum CleanupScope {
    Candidate,
    Public,
}

impl CleanupScope {
    const fn acceptance_scope(self) -> AcceptanceScope {
        match self {
            Self::Candidate => AcceptanceScope::Candidate,
            Self::Public => AcceptanceScope::Public,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CleanupState {
    Passed,
    Failed,
}

impl CleanupState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupReceipt<'a> {
    schema_version: u32,
    kind: &'static str,
    state: CleanupState,
    removed: bool,
    validated: bool,
    reason: Option<&'a str>,
    target: Option<CleanupTarget<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_windows_output: Option<&'a Path>,
    prior_target_recovery: PriorRecovery<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupTarget<'a> {
    path: &'a str,
    parent: &'a str,
    basename: &'a str,
    device_inode: &'a str,
}

#[derive(Serialize)]
struct PriorRecovery<'a> {
    state: &'a str,
    reason: Option<&'a str>,
}

pub(crate) fn record(inputs: Inputs) -> Result<()> {
    let (cleanup_written, evidence_result) = persist(&inputs.evidence);
    if !inputs.finalize {
        return evidence_result;
    }
    let close_result = if cleanup_written {
        close_after_cleanup(&inputs)
    } else {
        Ok(())
    };
    if let Err(error) = &close_result {
        eprintln!("{error:#}");
        let reason = match error.to_string().as_str() {
            "injected failure after close receipt" => "injected failure after close receipt",
            "close receipt prerequisites are missing" => "close receipt prerequisites are missing",
            _ => "identity-bound close phase could not be recorded",
        };
        let acceptance = inputs.evidence.output.join("acceptance.json");
        if let Err(mark_error) = mark_failed(&acceptance, reason) {
            eprintln!("adopter acceptance failure metadata could not be updated: {mark_error:#}");
        }
    }
    let sums_result = crate::staged_acceptance_checksums::run(
        &inputs.evidence.output,
        crate::staged_acceptance_checksums::ChecksumMode::Write,
    );
    if let Err(error) = sums_result {
        eprintln!("write final adopter checksums: {error}");
        return Err(anyhow::anyhow!("final checksum receipt write failed"));
    }
    evidence_result.and(close_result)
}

pub(crate) fn persist(inputs: &EvidenceInputs) -> (bool, Result<()>) {
    let acceptance = inputs.output.join("acceptance.json");
    let update = update_acceptance(&acceptance, inputs);
    let target = (!inputs.target_path.is_empty()).then_some(CleanupTarget {
        path: &inputs.target_path,
        parent: &inputs.target_parent,
        basename: &inputs.target_basename,
        device_inode: &inputs.target_identity,
    });
    let receipt = CleanupReceipt {
        schema_version: 1,
        kind: "run_root_cleanup",
        state: inputs.state,
        removed: inputs.removed,
        validated: inputs.validated,
        reason: nonempty(&inputs.reason),
        target,
        native_windows_output: native_windows_output(inputs),
        prior_target_recovery: PriorRecovery {
            state: &inputs.prior_state,
            reason: nonempty(&inputs.prior_reason),
        },
    };
    let write = write_json(&inputs.output.join("cleanup.json"), &receipt);
    let cleanup_written = write.is_ok();
    let evidence_result = match (update, write) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => Err(error.context("update acceptance cleanup metadata")),
        (Ok(()), Err(error)) => Err(error.context("write cleanup receipt")),
        (Err(update), Err(write)) => Err(anyhow::anyhow!(
            "update acceptance cleanup metadata: {update:#}; write cleanup receipt: {write:#}"
        )),
    };
    (cleanup_written, evidence_result)
}

fn native_windows_output(_inputs: &EvidenceInputs) -> Option<&Path> {
    #[cfg(windows)]
    if crate::adopter_platform::native_windows_acceptance()
        && crate::adopter_cleanup::is_windows_identity(&_inputs.target_identity)
    {
        return Some(&_inputs.output);
    }
    None
}

fn close_after_cleanup(inputs: &Inputs) -> Result<()> {
    if !inputs.close_ready || inputs.evidence.state != CleanupState::Passed {
        return Ok(());
    }
    let output = &inputs.evidence.output;
    let evidence = output.join("cleanup.json");
    anyhow::ensure!(
        evidence.is_file(),
        "close receipt prerequisites are missing"
    );
    let action = crate::adopter_close::record(
        inputs.scope.acceptance_scope(),
        &output.join("phase-identity.json"),
        &output.join("phase-receipts.json"),
        &output.join("close-phase-plan.json"),
        &evidence,
        inputs.attempt,
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    if crate::adopter_close::failure_injected_after_record(action) {
        anyhow::bail!("injected failure after close receipt");
    }
    Ok(())
}

pub(crate) fn mark_failed(path: &Path, reason: &str) -> Result<()> {
    let mut value: Value = serde_json::from_slice(&fs::read(path)?)?;
    let report = value
        .as_object_mut()
        .context("acceptance report must be an object")?;
    report.insert("adopterAcceptance".into(), json!("failed"));
    report.insert("failureReason".into(), json!(reason));
    write_json(path, &value)
}

fn nonempty(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

fn update_acceptance(path: &Path, inputs: &EvidenceInputs) -> Result<()> {
    anyhow::ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "acceptance report must be a regular file"
    );
    let mut value: Value = serde_json::from_slice(&fs::read(path)?)?;
    let report = value
        .as_object_mut()
        .context("acceptance report must be an object")?;
    let failed = inputs.state == CleanupState::Failed;
    report.insert("cleanupState".into(), json!(inputs.state));
    report.insert(
        "cleanupError".into(),
        json!(failed.then_some(&inputs.reason)),
    );
    if failed {
        report.insert("adopterAcceptance".into(), json!("failed"));
        if report
            .get("failureReason")
            .is_none_or(|value| value.is_null() || value.as_str() == Some(""))
        {
            report.insert(
                "failureReason".into(),
                json!(format!("cleanup failed: {}", inputs.reason)),
            );
        }
    }
    write_json(path, &value)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("evidence path has no parent")?;
    let output = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(output.as_file(), value)?;
    output.as_file().write_all(b"\n")?;
    output.persist(path)?;
    Ok(())
}
