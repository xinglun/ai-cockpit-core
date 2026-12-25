use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::{
    Inputs, Progress, append_step, file_sha256, git_text, mark, read_json, save_progress,
    write_json,
};
use crate::{
    SelectedReleaseInputs, adopter_candidate, adopter_candidate_handoff, adopter_download,
    adopter_runtime,
};
use anyhow::{Context, Result, ensure};
use cockpit_release::{archive::ArchiveTarget, handoff::ReleaseBinding};
use serde_json::Value;

pub(super) struct Prepared {
    pub(super) binary: PathBuf,
    pub(super) version: String,
    pub(super) digest: String,
    pub(super) commit: String,
}

struct PublicHandoff {
    formula_digest: String,
    digest: String,
    asset: &'static str,
}

impl Default for PublicHandoff {
    fn default() -> Self {
        Self {
            formula_digest: String::new(),
            digest: String::new(),
            asset: "homebrew-handoff.json",
        }
    }
}

pub(super) fn prepare(inputs: &Inputs, state: &mut Progress) -> Result<Prepared> {
    let target = ArchiveTarget::from_rust_target(&inputs.target)?;
    let version = inputs
        .tag
        .strip_prefix('v')
        .context("tag must begin with v")?;
    let archive_name = adopter_download::archive_filename(&inputs.tag, &inputs.target)?;
    let download = inputs.run_root.join("downloads");
    let runtime = inputs.run_root.join("runtime");
    let archive = download.join(&archive_name);
    let manifest = download.join("release-manifest.json");
    let sums = download.join("SHA256SUMS");
    let cache = inputs.output.join(".resume-cache");
    super::checkpoint()?;
    let staged = inputs.candidate_dir.is_some();
    state.staged_candidate = staged;
    save_progress(inputs, state)?;
    let (archive_url, release_url, handoff, candidate, source_commit) = if let Some(directory) =
        &inputs.candidate_dir
    {
        ensure!(
            inputs.publish_handoff.is_none(),
            "publish handoff requires public Release metadata"
        );
        if !inputs.resume
            && let Some(path) =
                env::var_os("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER").filter(|p| !p.is_empty())
        {
            use std::io::Write;
            writeln!(
                fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path)?,
                "candidate-artifact-copy"
            )?;
        }
        super::checkpoint()?;
        let prepared = adopter_candidate::prepare(adopter_candidate::Inputs {
            candidate_dir: directory.clone(),
            resume_cache: inputs.resume.then(|| cache.clone()),
            download_dir: download.clone(),
            runtime_dir: runtime.clone(),
            tag: inputs.tag.clone(),
            target: inputs.target.clone(),
            source_commit: git_text(&inputs.source_repo, &["rev-parse", "HEAD^{commit}"])?,
        })
        .context("unable to prepare isolated candidate Runtime")?;
        mark(inputs, "candidate-fetch")?;
        (
            format!("workflow-artifact:ai-cockpit-candidate/{archive_name}"),
            String::new(),
            PublicHandoff::default(),
            Some(prepared),
            git_text(&inputs.source_repo, &["rev-parse", "HEAD^{commit}"])?,
        )
    } else {
        if inputs.resume {
            for (asset, label) in [
                (&archive, "archive"),
                (&manifest, "manifest"),
                (&sums, "checksums"),
            ] {
                let path = cache.join(asset.file_name().context("asset filename is missing")?);
                ensure!(
                    regular(&path),
                    "resume cache is missing {label}: {}",
                    path.display()
                );
                fs::copy(path, asset)?;
            }
        }
        super::checkpoint()?;
        let metadata = inputs.output.join("release.json");
        if !(inputs.resume && regular(&metadata))
            && let Err(error) = adopter_download::fetch_metadata(adopter_download::MetadataInputs {
                repository: inputs.repository.clone(),
                tag: inputs.tag.clone(),
                output: metadata.clone(),
            })
        {
            eprintln!("{error:#}");
            append_step(
                &inputs.run_root.join("steps.jsonl"),
                "release-fetch",
                "failed",
                Some("public Release API request failed"),
                false,
            )?;
            anyhow::bail!("public Release API request failed");
        }
        let request = adopter_download::PublicInputs {
            release_json: metadata.clone(),
            repository: inputs.repository.clone(),
            tag: inputs.tag.clone(),
            target: inputs.target.clone(),
            formula: inputs.publish_handoff.is_some(),
            selected: inputs.selected_release_handoff.is_some(),
        };
        let plan = match adopter_download::public_plan(request.clone()) {
            Ok(plan) => plan,
            Err(error) => {
                append_step(
                    &inputs.run_root.join("steps.jsonl"),
                    "release-fetch",
                    "failed",
                    Some("public Release metadata does not bind requested assets"),
                    false,
                )?;
                return Err(error.context(
                    "public Release metadata does not bind the requested download assets",
                ));
            }
        };
        state.release_published = true;
        save_progress(inputs, state)?;
        mark(inputs, "release-fetch")?;
        super::checkpoint()?;
        adopter_download::fetch_from_plan(
            &request,
            &plan,
            &download,
            adopter_download::FetchKind::Bundle,
        )?;
        let source_commit = git_text(&inputs.source_repo, &["rev-parse", "HEAD^{commit}"])?;
        verify_source_commit(&manifest, &source_commit)?;
        let handoff = public_handoff(
            inputs,
            &source_commit,
            &manifest,
            &metadata,
            &request,
            &plan,
            &cache,
            &download,
        )?;
        (
            string(&plan, "archiveUrl")?.to_owned(),
            format!(
                "https://github.com/{}/releases/tag/{}",
                inputs.repository, inputs.tag
            ),
            handoff,
            None,
            source_commit,
        )
    };
    super::checkpoint()?;
    if staged {
        verify_source_commit(&manifest, &source_commit)?;
    }
    fs::copy(&manifest, inputs.output.join("release-manifest.json"))?;
    fs::copy(&sums, inputs.output.join("SHA256SUMS.release"))?;
    let archive_digest = match &candidate {
        Some(prepared) => string(prepared, "archiveDigest")?.to_owned(),
        None => adopter_download::verify(adopter_download::Inputs {
            manifest: manifest.clone(),
            sums: sums.clone(),
            archive: archive.clone(),
            tag: inputs.tag.clone(),
            target: inputs.target.clone(),
            source_commit: Some(source_commit.clone()),
            upgrade_label: None,
        })
        .context("downloaded archive is not bound to the requested release")?,
    };
    fs::create_dir_all(&cache)?;
    for asset in [&archive, &manifest, &sums] {
        fs::copy(
            asset,
            cache.join(asset.file_name().context("asset filename is missing")?),
        )?;
    }
    mark(inputs, "release-download")?;
    let prepared_candidate = inputs.run_root.join("candidate-prepared.json");
    let report = adopter_candidate_handoff::Inputs {
        prepared_candidate: prepared_candidate.clone(),
        archive_digest: archive_digest.clone(),
        tag: inputs.tag.clone(),
        version: version.to_owned(),
        target: inputs.target.clone(),
        platform: platform()?,
        archive: archive_name,
        download_source: archive_url,
        release_url,
        manifest_digest: format!("sha256:{}", file_sha256(&manifest)?),
        source_repository_id: inputs.source_repository_id.clone(),
        source_commit: source_commit.clone(),
        cargo_lock_digest: format!(
            "sha256:{}",
            file_sha256(&inputs.source_repo.join("Cargo.lock"))?
        ),
        formula_digest: handoff.formula_digest,
        handoff_digest: handoff.digest,
        handoff_asset: handoff.asset.into(),
        output_dir: inputs.output.clone(),
        runtime_report: inputs.output.join("runtime.json"),
        phase_identity: inputs.output.join("phase-identity.json"),
        steps_jsonl: inputs.run_root.join("steps.jsonl"),
        preserve_matching_report: inputs.resume,
    };
    super::checkpoint()?;
    let (version, digest) = if let Some(candidate) = candidate {
        write_json(&prepared_candidate, &candidate)?;
        adopter_candidate_handoff::run(report)
            .context("unable to complete isolated candidate data handoff")?
    } else {
        let pin = adopter_runtime::pin(adopter_runtime::Inputs {
            archive,
            archive_digest,
            directory: runtime.clone(),
            target: inputs.target.clone(),
            version: version.to_owned(),
            upgrade_label: None,
        })
        .context("unable to pin the isolated Runtime")?;
        adopter_candidate_handoff::write_public_handoff(report, string(&pin, "digest")?.to_owned())?
    };
    Ok(Prepared {
        binary: runtime.join(target.executable_name),
        version,
        digest,
        commit: source_commit,
    })
}

#[allow(clippy::too_many_arguments)]
fn public_handoff(
    inputs: &Inputs,
    commit: &str,
    manifest: &Path,
    metadata: &Path,
    request: &adopter_download::PublicInputs,
    plan: &Value,
    cache: &Path,
    download: &Path,
) -> Result<PublicHandoff> {
    let mut handoff = PublicHandoff::default();
    super::checkpoint()?;
    if let Some(path) = &inputs.publish_handoff {
        let formula_path = inputs.output.join("ai-cockpit.rb");
        let formula_cache = cache.join("ai-cockpit.rb");
        if inputs.resume && regular(&formula_cache) {
            fs::copy(&formula_cache, &formula_path)?;
        } else {
            adopter_download::fetch_from_plan(
                request,
                plan,
                &inputs.output,
                adopter_download::FetchKind::Formula,
            )?;
            fs::create_dir_all(cache)?;
            fs::copy(&formula_path, &formula_cache)?;
        }
        handoff.formula_digest = file_sha256(&formula_path)?;
        handoff.digest = format!("sha256:{}", file_sha256(path)?);
        let provider = read_json(metadata)?["id"]
            .as_u64()
            .context("public Release ID is missing")?;
        crate::read_bound_publish_handoff(
            path,
            &inputs.repository,
            &ReleaseBinding {
                tag: inputs.tag.clone(),
                commit: commit.to_owned(),
                provider_release_id: provider,
                manifest_sha256: file_sha256(manifest)?,
                formula_sha256: handoff.formula_digest.clone(),
            },
        )
        .context("published handoff does not bind the public Release assets")?;
        mark(inputs, "publish-handoff")?;
    }
    super::checkpoint()?;
    if let Some(path) = &inputs.selected_release_handoff {
        adopter_download::fetch_from_plan(
            request,
            plan,
            download,
            adopter_download::FetchKind::Sbom,
        )?;
        let release = SelectedReleaseInputs {
            manifest: manifest.to_path_buf(),
            dist: download.to_path_buf(),
            release_json: metadata.to_path_buf(),
            tag_commit: commit.to_owned(),
            target: inputs.target.clone(),
        };
        handoff.digest = crate::validate_selected_handoff(&release, path).context(
            "selected release handoff does not bind the exact public target Release assets",
        )?;
        handoff.asset = "selected-release-handoff.json";
        fs::copy(path, inputs.output.join(handoff.asset))?;
        mark(inputs, "selected-release-handoff")?;
    }
    Ok(handoff)
}

fn verify_source_commit(manifest: &Path, commit: &str) -> Result<()> {
    ensure!(
        string(&read_json(manifest)?, "commit")? == commit,
        "release manifest commit does not match source checkout HEAD"
    );
    Ok(())
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("missing or malformed release field {key}"))
}

fn platform() -> Result<String> {
    #[cfg(windows)]
    if crate::adopter_platform::native_windows_acceptance() {
        return Ok("Windows-x86_64".into());
    }
    let mut command = Command::new("uname");
    command.args(["-s", "-m"]);
    let output = cockpit_cli::release_observation::ReleaseObservation::new().output(command)?;
    ensure!(
        output.status.success(),
        "could not identify acceptance host platform"
    );
    Ok(String::from_utf8(output.stdout)?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-"))
}

#[cfg(all(test, unix))]
mod deadline_tests {
    use super::*;
    #[test]
    fn adopter_host_observation_deadline_refuses_actual_uname() {
        assert!(platform().is_ok());
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert!(platform().is_err());
        });
    }
}
