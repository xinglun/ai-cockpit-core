use std::{
    ffi::OsString,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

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
    observe_current_destination: bool,
    #[arg(long)]
    release_tag: Option<String>,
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

fn provider_response(path: &Path) -> anyhow::Result<Vec<u8>> {
    if path != Path::new("-") {
        return Ok(fs::read(path)?);
    }
    const LIMIT: usize = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= LIMIT,
        "provider PR response exceeds verification budget"
    );
    Ok(bytes)
}

fn verify(options: Options) -> anyhow::Result<()> {
    if options.observe_current_destination {
        anyhow::ensure!(
            options.provider_pr_json.is_none() && options.provider_default_head.is_none(),
            "current deployment observations do not accept caller-supplied PR or branch evidence"
        );
        let repository = options
            .provider_repository
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("current release repository is not named"))?;
        let tag = options
            .release_tag
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("exact current release tag is required"))?;
        cockpit_git::with_read_only_observation(|| {
            validate_release_archive_transition(
                &options.repo,
                &options.work_item,
                &options.source,
                &options.merge,
                None,
            )
        })?;
        let observation =
            crate::release_plan_resolution::source_provider::observe_current_archived_destination(
                &options.repo,
                repository,
                tag,
            )?;
        println!("{}", serde_json::to_string(&observation)?);
        return Ok(());
    }
    anyhow::ensure!(
        options.release_tag.is_none(),
        "release tag belongs to the observation operation only"
    );
    let provider = match (
        options.provider_repository.as_deref(),
        options.provider_pr_json.as_ref(),
        options.provider_default_head.as_deref(),
    ) {
        (None, None, None) => None,
        (Some(repository), Some(path), Some(default_head)) => {
            Some((repository, provider_response(path)?, default_head))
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
