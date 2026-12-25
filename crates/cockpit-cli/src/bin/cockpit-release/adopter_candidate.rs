use std::{fs, path::PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};

use crate::{adopter_download, adopter_runtime};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) candidate_dir: PathBuf,
    #[arg(long)]
    pub(crate) resume_cache: Option<PathBuf>,
    #[arg(long)]
    pub(crate) download_dir: PathBuf,
    #[arg(long)]
    pub(crate) runtime_dir: PathBuf,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) source_commit: String,
}

pub(crate) fn prepare(inputs: Inputs) -> Result<Value> {
    let version = inputs
        .tag
        .strip_prefix('v')
        .context("tag must begin with v")?;
    ensure!(
        semver::Version::parse(version).is_ok_and(|v| v.pre.is_empty() && v.build.is_empty()),
        "tag must be a canonical vX.Y.Z tag"
    );
    let archive_name = adopter_download::archive_filename(&inputs.tag, &inputs.target)?;
    let names = [archive_name.as_str(), "release-manifest.json", "SHA256SUMS"];
    ensure!(
        fs::symlink_metadata(&inputs.download_dir)?.is_dir()
            && fs::read_dir(&inputs.download_dir)?.next().is_none(),
        "candidate download directory must be empty and regular"
    );
    for directory in std::iter::once(&inputs.candidate_dir).chain(inputs.resume_cache.as_ref()) {
        ensure!(
            fs::symlink_metadata(directory)?.is_dir(),
            "candidate asset directory must be regular"
        );
        for name in names {
            ensure!(
                fs::symlink_metadata(directory.join(name)).is_ok_and(|metadata| metadata.is_file()),
                "candidate asset is missing or symlinked: {name}"
            );
        }
    }
    let source = inputs
        .resume_cache
        .as_ref()
        .unwrap_or(&inputs.candidate_dir);
    for name in names {
        let mut input = fs::File::open(source.join(name))?;
        let mut output = fs::File::create_new(inputs.download_dir.join(name))?;
        std::io::copy(&mut input, &mut output)?;
    }
    let archive = inputs.download_dir.join(&archive_name);
    let digest = adopter_download::verify(adopter_download::Inputs {
        manifest: inputs.download_dir.join("release-manifest.json"),
        sums: inputs.download_dir.join("SHA256SUMS"),
        archive: archive.clone(),
        tag: inputs.tag.clone(),
        target: inputs.target.clone(),
        source_commit: Some(inputs.source_commit),
        upgrade_label: None,
    })?;
    let runtime = adopter_runtime::pin(adopter_runtime::Inputs {
        archive,
        archive_digest: digest.clone(),
        directory: inputs.runtime_dir,
        target: inputs.target,
        version: version.to_owned(),
        upgrade_label: None,
    })?;
    Ok(json!({"archiveDigest": digest, "runtime": runtime}))
}
