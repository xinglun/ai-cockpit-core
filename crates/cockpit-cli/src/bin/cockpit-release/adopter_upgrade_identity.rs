use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use cockpit_release::{
    acceptance::{
        ArtifactIdentity, IsolationRootPolicy, ReleaseIdentity, RuntimeIdentity, SourceIdentity,
    },
    manifest::sha256_file,
};
use serde_json::Value;
use sha2::Digest;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long)]
    pub(crate) source_commit: String,
    #[arg(long)]
    pub(crate) source_repository: PathBuf,
    #[arg(long)]
    pub(crate) from_tag: String,
    #[arg(long)]
    pub(crate) from_version: String,
    #[arg(long)]
    pub(crate) from_manifest: PathBuf,
    #[arg(long)]
    pub(crate) to_tag: String,
    #[arg(long)]
    pub(crate) to_version: String,
    #[arg(long)]
    pub(crate) to_manifest: PathBuf,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) archive_extension: String,
    #[arg(long)]
    pub(crate) runtime_digest: String,
    #[arg(long)]
    pub(crate) formula_digest: String,
    #[arg(long)]
    pub(crate) handoff_digest: String,
    #[arg(long)]
    pub(crate) handoff_asset: String,
    #[arg(long)]
    pub(crate) output_dir: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
}

pub(crate) fn run(inputs: Inputs) -> Result<()> {
    let identity = render(&inputs)?;
    let mut bytes = serde_json::to_vec_pretty(&identity).context("encode N-1 phase identity")?;
    bytes.push(b'\n');
    fs::write(&inputs.output, bytes)
        .with_context(|| format!("write N-1 phase identity {}", inputs.output.display()))?;
    Ok(())
}

pub(crate) fn render(inputs: &Inputs) -> Result<cockpit_release::acceptance::ReleaseIdentity> {
    let from_bytes = fs::read(&inputs.from_manifest).context("read previous release manifest")?;
    let to_bytes = fs::read(&inputs.to_manifest).context("read candidate release manifest")?;
    let from_manifest: Value =
        serde_json::from_slice(&from_bytes).context("parse previous release manifest")?;
    let to_manifest: Value =
        serde_json::from_slice(&to_bytes).context("parse candidate release manifest")?;
    let from_archive = archive_name(&inputs.from_tag, &inputs.target, &inputs.archive_extension);
    let to_archive = archive_name(&inputs.to_tag, &inputs.target, &inputs.archive_extension);
    let from_archive_digest = archive_digest(&from_manifest, &inputs.target)?;
    let to_archive_digest = archive_digest(&to_manifest, &inputs.target)?;

    let mut previous_assets = BTreeMap::new();
    previous_assets.insert(from_archive, from_archive_digest);
    let mut candidate_assets = BTreeMap::new();
    candidate_assets.insert(to_archive, to_archive_digest);
    if !inputs.formula_digest.is_empty() {
        candidate_assets.insert("ai-cockpit.rb".to_owned(), inputs.formula_digest.clone());
    }
    if !inputs.handoff_digest.is_empty() {
        candidate_assets.insert(inputs.handoff_asset.clone(), inputs.handoff_digest.clone());
    }

    let output_dir = inputs
        .output_dir
        .to_str()
        .context("N-1 output directory must be UTF-8")?;
    let identity = ReleaseIdentity {
        source: SourceIdentity {
            repository: inputs.source_repository_id.clone(),
            commit: inputs.source_commit.clone(),
            cargo_lock_digest: format!(
                "sha256:{}",
                sha256_file(&inputs.source_repository.join("Cargo.lock"))?
            ),
        },
        candidate: ArtifactIdentity {
            version: inputs.to_version.clone(),
            tag: inputs.to_tag.clone(),
            manifest_digest: format!("sha256:{}", hex::encode(sha2::Sha256::digest(&to_bytes))),
            assets: candidate_assets,
        },
        previous: Some(ArtifactIdentity {
            version: inputs.from_version.clone(),
            tag: inputs.from_tag.clone(),
            manifest_digest: format!("sha256:{}", hex::encode(sha2::Sha256::digest(&from_bytes))),
            assets: previous_assets,
        }),
        runtime: RuntimeIdentity {
            version: inputs.to_version.clone(),
            digest: inputs.runtime_digest.clone(),
        },
        target: inputs.target.clone(),
        isolation: IsolationRootPolicy {
            home: format!("{output_dir}/.resume-scope/home"),
            xdg_config_home: format!("{output_dir}/.resume-scope/xdg"),
            tmp: format!("{output_dir}/.resume-scope/tmp"),
            cargo_home: format!("{output_dir}/.resume-scope/cargo"),
        },
    };

    Ok(identity)
}

fn archive_name(tag: &str, target: &str, extension: &str) -> String {
    format!("ai-cockpit-{tag}-{target}.{extension}")
}

fn archive_digest(manifest: &Value, target: &str) -> Result<String> {
    let artifacts = manifest
        .get("artifacts")
        .and_then(Value::as_array)
        .context("release manifest artifacts must be an array")?;
    let digests = artifacts
        .iter()
        .filter(|artifact| artifact.get("target").and_then(Value::as_str) == Some(target))
        .map(|artifact| {
            artifact
                .get("archive")
                .and_then(|archive| archive.get("sha256"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .context("release manifest target archive digest is missing")
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        !digests.is_empty(),
        "release manifest target archive is missing"
    );
    Ok(digests.join("\n"))
}
