use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use cockpit_release::handoff::ReleaseBinding;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{append_step, bound_source_commit};
use crate::adopter_download;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) repository: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) handoff: PathBuf,
    #[arg(long)]
    pub(crate) source_repository: PathBuf,
    #[arg(long)]
    pub(crate) target_manifest: PathBuf,
    #[arg(long)]
    pub(crate) release_json: PathBuf,
    #[arg(long)]
    pub(crate) output_dir: PathBuf,
    #[arg(long)]
    pub(crate) steps_jsonl: PathBuf,
    #[arg(long)]
    pub(crate) resume: bool,
}

const FORMULA: &str = "to-ai-cockpit.rb";

pub(super) fn run(inputs: Inputs) -> Result<ExitCode> {
    match prepare(inputs) {
        Ok((formula_digest, handoff_digest)) => {
            println!(
                "{}",
                json!({"formulaDigest": formula_digest, "handoffDigest": handoff_digest})
            );
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            if let Some(download) = error.downcast_ref::<adopter_download::ReleaseAssetFailure>() {
                eprintln!("{download}");
                return Ok(ExitCode::from(download.code()));
            }
            Err(error)
        }
    }
}

pub(crate) fn prepare(inputs: Inputs) -> Result<(String, String)> {
    let manifest = fs::read(&inputs.target_manifest).context("read target release manifest")?;
    let commit = bound_source_commit(
        &inputs.source_repository,
        &inputs.target_manifest,
        &manifest,
    )?;
    ensure!(
        regular(&inputs.release_json),
        "publish handoff requires public target Release metadata"
    );
    ensure!(
        regular(&inputs.handoff),
        "publish handoff must be a regular, non-symlinked file"
    );
    let (url, provider_release_id) = adopter_download::upgrade_formula_binding(
        &inputs.release_json,
        &inputs.repository,
        &inputs.tag,
    )?;
    ensure!(
        fs::symlink_metadata(&inputs.output_dir)?.is_dir(),
        "upgrade output must be a regular directory"
    );
    let cache = inputs.output_dir.join(".resume-cache");
    match fs::symlink_metadata(&cache) {
        Ok(metadata) => ensure!(
            metadata.is_dir(),
            "upgrade resume cache must be a regular directory"
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let formula = inputs.output_dir.join(FORMULA);
    let cached_formula = cache.join(FORMULA);
    if inputs.resume && regular(&cached_formula) {
        copy_formula(&cached_formula, &inputs.output_dir)?;
    } else {
        adopter_download::fetch_release_asset(&url, &inputs.output_dir, FORMULA)?;
        fs::create_dir_all(&cache)?;
        copy_formula(&formula, &cache)?;
    }

    let formula_sha256 = cockpit_release::manifest::sha256_file(&formula)?;
    let handoff = fs::read_to_string(&inputs.handoff)?;
    crate::validate_bound_publish_handoff(
        &handoff,
        &inputs.repository,
        &ReleaseBinding {
            tag: inputs.tag,
            commit,
            provider_release_id,
            manifest_sha256: format!("{:x}", Sha256::digest(&manifest)),
            formula_sha256: formula_sha256.clone(),
        },
    )
    .context("published handoff does not bind the public target Release assets")?;
    append_step(&inputs.steps_jsonl, "publish-handoff", "passed", None)?;
    Ok((
        formula_sha256,
        format!("sha256:{:x}", Sha256::digest(handoff.as_bytes())),
    ))
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn copy_formula(source: &Path, directory: &Path) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    std::io::copy(&mut fs::File::open(source)?, file.as_file_mut())?;
    file.persist(directory.join(FORMULA))?;
    Ok(())
}
