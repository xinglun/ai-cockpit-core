use std::{fs, path::PathBuf, process::ExitCode};

use clap::Args;
use cockpit_repository::RepositoryCompatibility;
use serde::Serialize;

const INCOMPATIBLE_DIAGNOSTIC: &str = "same-schema N-1 Runtime was not compatible";

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) compatibility: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationStateReport {
    schema_version: u32,
    state: MigrationState,
    from_schema: u32,
    to_schema: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum MigrationState {
    NotRequired,
}

fn incompatible() -> ExitCode {
    eprintln!("{INCOMPATIBLE_DIAGNOSTIC}");
    ExitCode::FAILURE
}

pub(crate) fn record(inputs: Inputs) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let Ok(bytes) = fs::read(inputs.compatibility) else {
        return Ok(incompatible());
    };
    let Ok(compatibility) = serde_json::from_slice::<RepositoryCompatibility>(&bytes) else {
        return Ok(incompatible());
    };
    if compatibility.repository_schema_version != 2
        || compatibility.required_repository_schema_version != 2
        || compatibility.state != "COMPATIBLE"
    {
        return Ok(incompatible());
    }

    let report = MigrationStateReport {
        schema_version: 1,
        state: MigrationState::NotRequired,
        from_schema: 2,
        to_schema: 2,
    };
    let mut output = serde_json::to_vec_pretty(&report)?;
    output.push(b'\n');
    fs::write(inputs.output, output)?;
    Ok(ExitCode::SUCCESS)
}
