use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use cockpit_release::acceptance::{
    ArtifactIdentity, IsolationRootPolicy, ReleaseIdentity, RuntimeIdentity, SourceIdentity,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) prepared_candidate: PathBuf,
    #[arg(long)]
    pub(crate) archive_digest: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) version: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) platform: String,
    #[arg(long)]
    pub(crate) archive: String,
    #[arg(long)]
    pub(crate) download_source: String,
    #[arg(long)]
    pub(crate) release_url: String,
    #[arg(long)]
    pub(crate) manifest_digest: String,
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long)]
    pub(crate) source_commit: String,
    #[arg(long)]
    pub(crate) cargo_lock_digest: String,
    #[arg(long)]
    pub(crate) formula_digest: String,
    #[arg(long)]
    pub(crate) handoff_digest: String,
    #[arg(long)]
    pub(crate) handoff_asset: String,
    #[arg(long)]
    pub(crate) output_dir: PathBuf,
    #[arg(long)]
    pub(crate) runtime_report: PathBuf,
    #[arg(long)]
    pub(crate) phase_identity: PathBuf,
    #[arg(long)]
    pub(crate) steps_jsonl: PathBuf,
    #[arg(long)]
    pub(crate) preserve_matching_report: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreparedCandidate {
    archive_digest: String,
    runtime: RuntimePin,
}

#[derive(Debug, Deserialize)]
struct RuntimePin {
    version: String,
    digest: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeReport {
    schema_version: u8,
    tag: String,
    version: String,
    target: String,
    platform: String,
    archive: String,
    archive_digest: String,
    binary_digest: String,
    download_source: String,
    release_url: Option<String>,
    manifest_digest: String,
    release_published: bool,
    staged_candidate: bool,
}

pub(crate) fn run(inputs: Inputs) -> Result<(String, String)> {
    let metadata = fs::symlink_metadata(&inputs.prepared_candidate).with_context(|| {
        format!(
            "inspect prepared candidate {}",
            inputs.prepared_candidate.display()
        )
    })?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "prepared candidate must be a regular non-symlink file"
    );
    let prepared: PreparedCandidate = serde_json::from_slice(
        &fs::read(&inputs.prepared_candidate).context("read prepared candidate")?,
    )
    .context("parse prepared candidate")?;
    ensure!(
        valid_digest(&prepared.archive_digest) && prepared.archive_digest == inputs.archive_digest,
        "prepared candidate archive digest does not match the accepted archive"
    );
    ensure!(
        prepared.runtime.version == inputs.version,
        "prepared candidate Runtime version does not match the candidate"
    );
    ensure!(
        prepared
            .runtime
            .digest
            .strip_prefix("sha256:")
            .is_some_and(valid_digest),
        "prepared candidate Runtime digest is invalid"
    );

    write_handoff(
        inputs,
        prepared.archive_digest,
        prepared.runtime.digest,
        false,
    )
}

pub(crate) fn write_public_handoff(
    inputs: Inputs,
    runtime_digest: String,
) -> Result<(String, String)> {
    let archive_digest = inputs.archive_digest.clone();
    write_handoff(inputs, archive_digest, runtime_digest, true)
}

fn write_handoff(
    inputs: Inputs,
    archive_digest: String,
    runtime_digest: String,
    release_published: bool,
) -> Result<(String, String)> {
    let report = RuntimeReport {
        schema_version: 1,
        tag: inputs.tag.clone(),
        version: inputs.version.clone(),
        target: inputs.target.clone(),
        platform: inputs.platform,
        archive: inputs.archive.clone(),
        archive_digest: format!("sha256:{archive_digest}"),
        binary_digest: runtime_digest.clone(),
        download_source: inputs.download_source,
        release_url: nonempty(inputs.release_url),
        manifest_digest: inputs.manifest_digest.clone(),
        release_published,
        staged_candidate: !release_published,
    };
    if !inputs.preserve_matching_report
        || !crate::adopter_install_acceptance::matches_existing_report(
            &inputs.runtime_report,
            &report,
        )?
    {
        let mut report_bytes =
            serde_json::to_vec(&report).context("encode candidate Runtime report")?;
        report_bytes.push(b'\n');
        fs::write(&inputs.runtime_report, report_bytes).with_context(|| {
            format!(
                "write candidate Runtime report {}",
                inputs.runtime_report.display()
            )
        })?;
    }

    let step =
        cockpit_release::upgrade_acceptance_summary::render_step("runtime-pin", "passed", None)?;
    let mut steps = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&inputs.steps_jsonl)
        .with_context(|| format!("open adopter step log {}", inputs.steps_jsonl.display()))?;
    steps.write_all(step.as_bytes())?;
    steps.write_all(b"\n")?;

    let mut assets = BTreeMap::new();
    assets.insert(inputs.archive.clone(), archive_digest);
    if !inputs.formula_digest.is_empty() {
        assets.insert("ai-cockpit.rb".to_owned(), inputs.formula_digest);
    }
    if !inputs.handoff_digest.is_empty() {
        assets.insert(inputs.handoff_asset, inputs.handoff_digest);
    }
    let output = inputs.output_dir.to_string_lossy();
    let identity = ReleaseIdentity {
        source: SourceIdentity {
            repository: inputs.source_repository_id,
            commit: inputs.source_commit,
            cargo_lock_digest: inputs.cargo_lock_digest,
        },
        candidate: ArtifactIdentity {
            version: inputs.version.clone(),
            tag: inputs.tag,
            manifest_digest: inputs.manifest_digest,
            assets,
        },
        previous: None,
        runtime: RuntimeIdentity {
            version: inputs.version.clone(),
            digest: runtime_digest.clone(),
        },
        target: inputs.target,
        isolation: IsolationRootPolicy {
            home: format!("{output}/.resume-scope/home"),
            xdg_config_home: format!("{output}/.resume-scope/xdg"),
            tmp: format!("{output}/.resume-scope/tmp"),
            cargo_home: format!("{output}/.resume-scope/cargo"),
        },
    };
    let mut identity_bytes =
        serde_json::to_vec(&identity).context("encode candidate phase identity")?;
    identity_bytes.push(b'\n');
    fs::write(&inputs.phase_identity, identity_bytes).with_context(|| {
        format!(
            "write candidate phase identity {}",
            inputs.phase_identity.display()
        )
    })?;

    Ok((identity.runtime.version, identity.runtime.digest))
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn nonempty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}
