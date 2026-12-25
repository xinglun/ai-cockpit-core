use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;

const STATUS_REJECTED: &str =
    "old Runtime status does not admit finish for the verified N-1 Work Item";

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    status_file: PathBuf,
    work_item: String,
    repository_id: String,
}

pub(crate) fn run(inputs: Inputs) -> ExitCode {
    match validate(
        &inputs.status_file,
        &inputs.work_item,
        &inputs.repository_id,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

pub(super) fn validate(status_file: &Path, work_item: &str, repository_id: &str) -> Result<()> {
    ensure!(
        fs::symlink_metadata(status_file).is_ok_and(|metadata| metadata.is_file()),
        "old Runtime finish status is missing or symlinked: {}",
        status_file.display()
    );
    ensure!(
        !work_item.is_empty() && crate::staged_attempt_validation::prefixed_digest(repository_id),
        "old Runtime finish status validation requires a Work Item and canonical repository identity"
    );
    let bytes = fs::read(status_file).context(STATUS_REJECTED)?;
    let status: Value = serde_json::from_slice(&bytes).context(STATUS_REJECTED)?;
    let explanation = &status["actionExplanation"];
    ensure!(
        status.is_object()
            && status["workItemId"].as_str() == Some(work_item)
            && status["repositoryId"].as_str() == Some(repository_id)
            && status["verification"].as_str() == Some("verified")
            && status["evidenceFreshness"]["state"].as_str() == Some("fresh")
            && status["blockers"].as_array().is_some_and(Vec::is_empty)
            && status["safeActions"].as_array().is_some_and(|actions| {
                actions
                    .iter()
                    .any(|action| action.as_str() == Some("finish"))
            })
            && status["humanDecisionRequired"].as_bool() == Some(false)
            && explanation["admissionState"].as_str() == Some("allowed")
            && explanation["recommendedAction"].as_str() == Some("finish")
            && explanation["humanDecisionRequired"].as_bool() == Some(false),
        STATUS_REJECTED
    );
    Ok(())
}
