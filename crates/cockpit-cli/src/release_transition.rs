use std::{ffi::OsString, fs, path::PathBuf};

use clap::Parser;
use cockpit_repository::{ReleaseArchiveProviderEvidence, validate_release_archive_transition};

pub(crate) const COMMAND: &str = "__verify-release-transition";

#[derive(Parser)]
#[command(name = COMMAND)]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    source: String,
    #[arg(long)]
    merge: String,
    #[arg(long)]
    work_item: String,
    #[arg(long)]
    provider_repository: Option<String>,
    #[arg(long)]
    provider_pr_json: Option<PathBuf>,
    #[arg(long)]
    provider_default_head: Option<String>,
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options =
        match Options::try_parse_from(std::iter::once(OsString::from(COMMAND)).chain(arguments)) {
            Ok(options) => options,
            Err(error) => {
                let code = error.exit_code();
                let _ = error.print();
                return code;
            }
        };
    match verify(options) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("release transition rejected: {error}");
            1
        }
    }
}

fn verify(options: Options) -> anyhow::Result<()> {
    let provider = match (
        options.provider_repository.as_deref(),
        options.provider_pr_json.as_ref(),
        options.provider_default_head.as_deref(),
    ) {
        (None, None, None) => None,
        (Some(repository), Some(path), Some(default_head)) => {
            Some((repository, fs::read(path)?, default_head))
        }
        _ => anyhow::bail!(
            "provider repository, PR response and default branch head must be supplied together"
        ),
    };
    let provider = provider
        .as_ref()
        .map(
            |(repository, pull_request_json, default_head)| ReleaseArchiveProviderEvidence {
                repository,
                pull_request_json,
                default_head,
            },
        );
    validate_release_archive_transition(
        &options.repo,
        &options.work_item,
        &options.source,
        &options.merge,
        provider,
    )?;
    Ok(())
}
