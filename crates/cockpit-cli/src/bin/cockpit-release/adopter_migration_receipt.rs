use std::{fs, path::PathBuf, process::ExitCode};

use clap::Args;
use cockpit_release::acceptance::RuntimeIdentity;
use cockpit_repository::MigrationReceipt;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) receipt: PathBuf,
    #[arg(long)]
    pub(crate) runtime_version: String,
    #[arg(long)]
    pub(crate) runtime_digest: String,
}

pub(crate) fn validate(inputs: Inputs) -> ExitCode {
    let Ok(bytes) = fs::read(inputs.receipt) else {
        return ExitCode::FAILURE;
    };
    let Ok(receipt) = serde_json::from_slice::<MigrationReceipt>(&bytes) else {
        return ExitCode::FAILURE;
    };
    let runtime = RuntimeIdentity {
        version: inputs.runtime_version,
        digest: inputs.runtime_digest,
    };
    if receipt.from_schema == 1
        && receipt.to_schema == 2
        && receipt.result == "completed"
        && receipt.runtime_version == runtime.version
        && receipt.runtime_digest.to_string() == runtime.digest
        && receipt.step.from_schema == 1
        && receipt.step.to_schema == 2
        && receipt.chain_length >= 1
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
