use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    process::ExitCode,
};

use anyhow::Result;
use clap::{Args, Subcommand};
use cockpit_release::upgrade_acceptance_summary::{
    AcceptanceReportUpdate, UpgradeAcceptanceSummaryInput, UpgradeCloseDecision, render,
    update_report,
};
use serde_json::json;

use crate::adopter_cleanup_evidence::{self, CleanupState, EvidenceInputs};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, Subcommand)]
enum Operation {
    Initial(Box<InitialInputs>),
    Finalize(FinalizeInputs),
    Seal(Box<SealInputs>),
}

#[derive(Debug, Args)]
pub(crate) struct InitialInputs {
    #[arg(long)]
    pub(crate) output_dir: PathBuf,
    #[command(flatten)]
    pub(crate) summary: super::UpgradeAcceptanceSummaryInputs,
}

#[derive(Debug, Args)]
struct FinalizeInputs {
    #[arg(long)]
    output_dir: PathBuf,
    #[arg(long)]
    exit_code: u8,
    #[arg(long)]
    cleanup_state: String,
    #[arg(long)]
    cleanup_reason: String,
    #[arg(long)]
    acceptance_update_result: u8,
    #[arg(long)]
    cleanup_result: u8,
    #[arg(long)]
    cleanup_receipt_result: u8,
    #[arg(long)]
    close_result: u8,
    #[arg(long)]
    failure_reason: String,
}

#[derive(Debug, Args)]
pub(crate) struct SealInputs {
    #[command(flatten)]
    pub(crate) cleanup: EvidenceInputs,
    #[arg(long)]
    pub(crate) exit_code: u8,
    #[arg(long)]
    pub(crate) cleanup_result: u8,
    #[arg(long)]
    pub(crate) failure_reason: String,
    #[arg(long)]
    pub(crate) close_ready: bool,
    #[arg(long)]
    pub(crate) scope: String,
    #[arg(long)]
    pub(crate) identity: PathBuf,
    #[arg(long)]
    pub(crate) receipts: PathBuf,
    #[arg(long, default_value = "1")]
    pub(crate) attempt: String,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    match inputs.operation {
        Operation::Initial(inputs) => initial(*inputs),
        Operation::Finalize(inputs) => Ok(finalize(inputs)),
        Operation::Seal(inputs) => Ok(seal(*inputs)),
    }
}

pub(crate) fn seal(mut inputs: SealInputs) -> ExitCode {
    let (cleanup_written, evidence_result) = adopter_cleanup_evidence::persist(&inputs.cleanup);
    let cleanup_receipt_result = match evidence_result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            1
        }
    };
    let close_result = match record_close_after_cleanup(&inputs, cleanup_written) {
        Ok(()) => 0,
        Err(error) => {
            inputs.exit_code = error.status;
            inputs.failure_reason = error.reason;
            error.status
        }
    };
    finalize(FinalizeInputs {
        output_dir: inputs.cleanup.output,
        exit_code: inputs.exit_code,
        cleanup_state: inputs.cleanup.state.as_str().to_owned(),
        cleanup_reason: inputs.cleanup.reason,
        acceptance_update_result: cleanup_receipt_result,
        cleanup_result: inputs.cleanup_result,
        cleanup_receipt_result,
        close_result,
        failure_reason: inputs.failure_reason,
    })
}

struct CloseFailure {
    status: u8,
    reason: String,
}

fn record_close_after_cleanup(
    inputs: &SealInputs,
    cleanup_written: bool,
) -> Result<(), CloseFailure> {
    if !inputs.close_ready || inputs.cleanup.state != CleanupState::Passed {
        return Ok(());
    }
    let evidence = inputs.cleanup.output.join("cleanup.json");
    if !cleanup_written || !evidence.is_file() {
        return Err(CloseFailure {
            status: 1,
            reason: "close receipt prerequisites are missing".into(),
        });
    }
    let fallback_reason = "could not persist identity-bound close phase receipt";
    let scope = super::parse_acceptance_scope(&inputs.scope).map_err(|error| {
        eprintln!("cockpit-release: {error}");
        CloseFailure {
            status: 1,
            reason: fallback_reason.into(),
        }
    })?;
    let attempt = inputs.attempt.parse().map_err(|error| {
        eprintln!("cockpit-release: invalid close attempt: {error}");
        CloseFailure {
            status: 2,
            reason: fallback_reason.into(),
        }
    })?;
    let action = crate::adopter_close::record(
        scope,
        &inputs.identity,
        &inputs.receipts,
        &inputs.cleanup.output.join("close-phase-plan.json"),
        &evidence,
        attempt,
    )
    .map_err(|error| {
        if let Some(source) = error.source_error() {
            eprintln!("cockpit-release: {source}");
        }
        CloseFailure {
            status: 1,
            reason: error.failure_reason().into(),
        }
    })?;
    if crate::adopter_close::failure_injected_after_record(action) {
        return Err(CloseFailure {
            status: 97,
            reason: "injected failure after close receipt".into(),
        });
    }
    Ok(())
}

fn initial(inputs: InitialInputs) -> Result<ExitCode> {
    let (status, initial_sums_status) = initialize(inputs);
    println!(
        "{}",
        json!({"summaryStatus": status, "initialSumsStatus": initial_sums_status})
    );
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn initialize(inputs: InitialInputs) -> (u8, u8) {
    let report_path = inputs.output_dir.join("acceptance.json");
    let mut summary_status = match File::create(&report_path) {
        Ok(file) => Some(file),
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            None
        }
    };
    let mut status = if summary_status.is_some() { 0 } else { 1 };

    if let Some(file) = summary_status.as_mut() {
        let steps = match cockpit_release::upgrade_acceptance_summary::read_steps_jsonl(
            std::path::Path::new(&inputs.summary.steps_jsonl),
        ) {
            Ok(steps) => Some(steps),
            Err(error) => {
                eprintln!("cockpit-release: invalid upgrade acceptance steps: {error}");
                status = 2;
                None
            }
        };
        if let Some(steps) = steps {
            let summary = inputs.summary;
            let rendered = render(UpgradeAcceptanceSummaryInput {
                started_at: summary.started_at,
                finished_at: summary.finished_at,
                exit_code: match summary.adopter_acceptance {
                    super::UpgradeAcceptanceOutcome::Passed => 0,
                    super::UpgradeAcceptanceOutcome::Failed => 1,
                },
                release_published: summary.release_published,
                staged_candidate: summary.staged_candidate,
                repository: summary.repository,
                from_tag: summary.from_tag,
                to_tag: summary.to_tag,
                target: summary.target,
                rust_toolchain: Some(summary.rust_toolchain),
                from_runtime_version: Some(summary.from_runtime_version),
                to_runtime_version: Some(summary.to_runtime_version),
                from_runtime_digest: Some(summary.from_runtime_digest),
                to_runtime_digest: Some(summary.to_runtime_digest),
                repository_id: Some(summary.repository_id),
                source_repository_id: Some(summary.source_repository_id),
                close_decision: UpgradeCloseDecision {
                    validated: summary.close_decision_validated,
                    work_item_id: Some(summary.close_decision_work_item),
                    repository_id: Some(summary.close_decision_repository_id),
                    artifact_path: Some(summary.close_decision_path),
                    digest: Some(summary.close_decision_digest),
                },
                steps,
                failure_reason: Some(summary.failure_reason),
            });
            match rendered {
                Ok(rendered) => {
                    if let Err(error) = file.write_all(rendered.as_bytes()) {
                        eprintln!("cockpit-release: {error}");
                        status = 1;
                    }
                }
                Err(error) => {
                    eprintln!("cockpit-release: {error}");
                    status = 1;
                }
            }
        }
    }
    drop(summary_status);

    let initial_sums_status = match crate::staged_acceptance_checksums::run(
        &inputs.output_dir,
        crate::staged_acceptance_checksums::ChecksumMode::WriteExcludingNestedSums,
    ) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            1
        }
    };
    (status, initial_sums_status)
}

fn finalize(inputs: FinalizeInputs) -> ExitCode {
    let mut exit_code = inputs.exit_code;
    if inputs.close_result != 0 {
        let reason = if inputs.failure_reason.is_empty() {
            "close phase receipt could not be persisted"
        } else {
            &inputs.failure_reason
        };
        if let Err(error) = mark_acceptance_failed(&inputs.output_dir, reason) {
            if error != "acceptance receipt is missing" {
                eprintln!("cockpit-release: {error}");
            }
            eprintln!("adopter upgrade acceptance failure metadata could not be updated");
        }
    }

    let final_sums_result = match crate::staged_acceptance_checksums::run(
        &inputs.output_dir,
        crate::staged_acceptance_checksums::ChecksumMode::WriteExcludingNestedSums,
    ) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            1
        }
    };

    if inputs.cleanup_state == "failed" {
        eprintln!(
            "adopter upgrade acceptance cleanup failed: {}",
            inputs.cleanup_reason
        );
        if exit_code == 0 {
            exit_code = 1;
        }
    }
    if inputs.acceptance_update_result != 0
        || inputs.cleanup_result != 0
        || inputs.cleanup_receipt_result != 0
        || inputs.close_result != 0
        || final_sums_result != 0
    {
        exit_code = 1;
    }
    ExitCode::from(exit_code)
}

pub(crate) fn mark_acceptance_failed(
    output_dir: &std::path::Path,
    reason: &str,
) -> Result<(), String> {
    let report_path = output_dir.join("acceptance.json");
    if !report_path.is_file() {
        return Err("acceptance receipt is missing".to_owned());
    }
    let input = fs::read(&report_path).map_err(|error| error.to_string())?;
    let rendered = update_report(
        &input,
        AcceptanceReportUpdate::MarkFailed {
            reason: reason.to_owned(),
        },
    )
    .map_err(|error| error.to_string())?;
    let temporary = output_dir.join(".acceptance.json.failure.tmp");
    fs::write(&temporary, rendered).map_err(|error| error.to_string())?;
    fs::rename(&temporary, &report_path).map_err(|error| error.to_string())?;
    Ok(())
}
