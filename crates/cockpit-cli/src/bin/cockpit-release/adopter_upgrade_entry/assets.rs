use std::{env, fs, io::Write, path::Path};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;

use super::{Entry, State, regular};
use crate::{
    SelectedReleaseInputs, adopter_candidate,
    adopter_download::{self, UpgradeLabel},
    adopter_install_acceptance::{checkpoint, matches_existing_report, write_json},
    adopter_phase_progress::upgrade_publish_handoff,
    adopter_runtime,
    adopter_runtime_command::append_step,
};

#[derive(Default)]
pub(super) struct RuntimePin {
    pub(super) version: String,
    pub(super) digest: String,
}

pub(super) struct Handoffs {
    pub(super) formula: String,
    pub(super) digest: String,
    pub(super) asset: &'static str,
}

impl Default for Handoffs {
    fn default() -> Self {
        Self {
            formula: String::new(),
            digest: String::new(),
            asset: "homebrew-handoff.json",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeReport<'a> {
    schema_version: u32,
    tag: &'a str,
    version: &'a str,
    target: &'a str,
    platform: &'a str,
    archive: &'a str,
    archive_digest: String,
    binary_digest: &'a str,
    download_source: &'a str,
    release_published: bool,
    staged_candidate: bool,
}

pub(super) fn prepare(entry: &Entry, root: &Path, state: &mut State) -> Result<Handoffs> {
    let cache = entry.inputs.output.join(".resume-cache");
    if !entry.inputs.resume {
        fs::create_dir(&cache).context("create upgrade resume cache")?;
    }
    ensure!(
        fs::symlink_metadata(&cache).is_ok_and(|meta| meta.is_dir()),
        "upgrade resume cache must be a regular directory"
    );
    let mut handoffs = Handoffs::default();
    for label in [UpgradeLabel::From, UpgradeLabel::To] {
        checkpoint()?;
        let pin = prepare_runtime(entry, root, &cache, label, state, &mut handoffs)?;
        match label {
            UpgradeLabel::From => state.from = pin,
            UpgradeLabel::To => state.to = pin,
        }
    }
    if let Some(path) = &entry.inputs.publish_handoff {
        checkpoint()?;
        let (formula, digest) =
            upgrade_publish_handoff::prepare(upgrade_publish_handoff::Inputs {
                repository: entry.inputs.repository.clone(),
                tag: entry.inputs.to_tag.clone(),
                handoff: path.clone(),
                source_repository: entry.source.clone(),
                target_manifest: entry.inputs.output.join("to-release-manifest.json"),
                release_json: root.join("downloads/to-assets/release.json"),
                output_dir: entry.inputs.output.clone(),
                steps_jsonl: root.join("steps.jsonl"),
                resume: entry.inputs.resume,
            })?;
        handoffs.formula = formula;
        handoffs.digest = digest;
    }
    Ok(handoffs)
}

fn prepare_runtime(
    entry: &Entry,
    root: &Path,
    cache: &Path,
    label: UpgradeLabel,
    state: &mut State,
    handoffs: &mut Handoffs,
) -> Result<RuntimePin> {
    let inputs = &entry.inputs;
    let (tag, candidate) = match label {
        UpgradeLabel::From => (&inputs.from_tag, None),
        UpgradeLabel::To => (&inputs.to_tag, inputs.to_candidate_dir.as_ref()),
    };
    let label_name = label.as_str();
    let target = &inputs.target;
    let version = tag.strip_prefix('v').context("tag must begin with v")?;
    let directory = root.join("downloads").join(format!("{label_name}-assets"));
    fs::create_dir(&directory)?;
    let archive_name = adopter_download::archive_filename(tag, target)?;
    let archive = directory.join(&archive_name);
    let manifest = directory.join("release-manifest.json");
    let sums = directory.join("SHA256SUMS");
    let metadata = directory.join("release.json");
    let runtime_dir = root.join(label_name);
    let cached_archive = cache.join(format!("{label_name}-{archive_name}"));
    let cached_manifest = cache.join(format!("{label_name}-release-manifest.json"));
    let cached_sums = cache.join(format!("{label_name}-SHA256SUMS"));
    let cached_metadata = cache.join(format!("{label_name}-release.json"));
    let staged = candidate.is_some();
    let selected = matches!(label, UpgradeLabel::To) && inputs.selected_release_handoff.is_some();
    let public = adopter_download::PublicInputs {
        release_json: metadata.clone(),
        repository: inputs.repository.clone(),
        tag: tag.clone(),
        target: target.clone(),
        formula: false,
        selected,
    };
    let mut plan = None;
    let mut staged_pin = None;
    let download_source = if inputs.resume {
        for (kind, source, destination) in [
            ("archive", &cached_archive, &archive),
            ("manifest", &cached_manifest, &manifest),
            ("checksums", &cached_sums, &sums),
        ] {
            ensure!(
                regular(source),
                "resume cache is missing {label_name} {kind}"
            );
            fs::copy(source, destination)?;
        }
        if regular(&cached_metadata) {
            fs::copy(&cached_metadata, &metadata)?;
        }
        if staged {
            format!("workflow-artifact:ai-cockpit-candidate/{archive_name}")
        } else if regular(&metadata) {
            let metadata_plan = adopter_download::public_plan(public.clone())?;
            field(&metadata_plan, "archiveUrl")?.to_owned()
        } else {
            let canonical = public_archive_url(entry, tag, &archive_name);
            let report = inputs.output.join(format!("{label_name}-runtime.json"));
            let saved = crate::adopter_install_entry::read_value(&report).ok();
            if saved
                .as_ref()
                .and_then(|data| data["downloadSource"].as_str())
                == Some(canonical.as_str())
            {
                canonical
            } else {
                format!("resume-cache:{archive_name}")
            }
        }
    } else if let Some(candidate_dir) = candidate {
        let source_commit = super::git_source_head(&entry.source)?;
        if let Some(counter) =
            env::var_os("AI_COCKPIT_ACCEPTANCE_COMMAND_COUNTER").filter(|value| !value.is_empty())
        {
            writeln!(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(counter)?,
                "to-candidate-artifact-copy"
            )?;
        }
        staged_pin = Some(
            adopter_candidate::prepare(adopter_candidate::Inputs {
                candidate_dir: candidate_dir.clone(),
                resume_cache: None,
                download_dir: directory.clone(),
                runtime_dir: runtime_dir.clone(),
                tag: tag.clone(),
                target: target.clone(),
                source_commit,
            })
            .context("unable to prepare isolated staged to-candidate Runtime")?,
        );
        format!("workflow-artifact:ai-cockpit-candidate/{archive_name}")
    } else {
        adopter_download::fetch_metadata(adopter_download::MetadataInputs {
            repository: inputs.repository.clone(),
            tag: tag.clone(),
            output: metadata.clone(),
        })
        .with_context(|| format!("{label_name} Release API request failed"))?;
        let assets = adopter_download::public_plan(public.clone())?;
        let archive_url = field(&assets, "archiveUrl")?.to_owned();
        adopter_download::fetch_from_plan(
            &public,
            &assets,
            &directory,
            adopter_download::FetchKind::Bundle,
        )?;
        plan = Some(assets);
        archive_url
    };

    if matches!(label, UpgradeLabel::To) {
        state.release_published = !staged;
        state.staged_candidate = staged;
    }
    let digest = match &staged_pin {
        Some(prepared) => field(prepared, "archiveDigest")?.to_owned(),
        None => adopter_download::verify(adopter_download::Inputs {
            manifest: manifest.clone(),
            sums: sums.clone(),
            archive: archive.clone(),
            tag: tag.clone(),
            target: target.clone(),
            source_commit: None,
            upgrade_label: Some(label),
        })?,
    };
    preserve_or_copy(
        &manifest,
        &inputs
            .output
            .join(format!("{label_name}-release-manifest.json")),
        inputs.resume,
    )?;
    preserve_or_copy(
        &sums,
        &inputs
            .output
            .join(format!("{label_name}-SHA256SUMS.release")),
        inputs.resume,
    )?;
    if !inputs.resume {
        fs::copy(&archive, &cached_archive)?;
        fs::copy(&manifest, &cached_manifest)?;
        fs::copy(&sums, &cached_sums)?;
        if regular(&metadata) {
            fs::copy(&metadata, &cached_metadata)?;
        }
    }
    if selected {
        let assets = plan.context("selected release handoff requires fresh public metadata")?;
        adopter_download::fetch_from_plan(
            &public,
            &assets,
            &directory,
            adopter_download::FetchKind::Sbom,
        )?;
        let path = inputs
            .selected_release_handoff
            .as_ref()
            .context("selected release handoff is missing")?;
        handoffs.digest = crate::validate_selected_handoff(
            &SelectedReleaseInputs {
                manifest: manifest.clone(),
                dist: directory,
                release_json: metadata,
                tag_commit: super::git_source_head(&entry.source)?,
                target: target.clone(),
            },
            path,
        )
        .context("selected release handoff does not bind the exact public target Release assets")?;
        handoffs.asset = "selected-release-handoff.json";
        fs::copy(path, inputs.output.join(handoffs.asset))?;
        append_step(
            &root.join("steps.jsonl"),
            "selected-release-handoff",
            "passed",
            None,
            false,
        )?;
    }
    checkpoint()?;
    let runtime = match staged_pin {
        Some(prepared) => prepared["runtime"].clone(),
        None => adopter_runtime::pin(adopter_runtime::Inputs {
            archive,
            archive_digest: digest.clone(),
            directory: runtime_dir,
            target: target.clone(),
            version: version.to_owned(),
            upgrade_label: Some(label),
        })?,
    };
    let binary_digest = field(&runtime, "digest")?;
    let report = RuntimeReport {
        schema_version: 1,
        tag,
        version,
        target,
        platform: target,
        archive: &archive_name,
        archive_digest: format!("sha256:{digest}"),
        binary_digest,
        download_source: &download_source,
        release_published: !staged,
        staged_candidate: staged,
    };
    let path = inputs.output.join(format!("{label_name}-runtime.json"));
    if inputs.resume && destination_exists(&path)? {
        ensure!(
            matches_existing_report(&path, &report)?,
            "resume cache does not match the recorded {label_name} Runtime report"
        );
    } else {
        write_json(&path, &report)?;
    }
    append_step(
        &root.join("steps.jsonl"),
        &format!("{label_name}-release-pin"),
        "passed",
        None,
        false,
    )?;
    Ok(RuntimePin {
        version: field(&runtime, "version")?.to_owned(),
        digest: binary_digest.into(),
    })
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value[name]
        .as_str()
        .with_context(|| format!("missing or malformed upgrade asset field {name}"))
}

fn destination_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file(),
                "upgrade report path is not a regular file: {}",
                path.display()
            );
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn preserve_or_copy(from: &Path, to: &Path, resume: bool) -> Result<()> {
    let exists = destination_exists(to)?;
    if resume && exists {
        ensure!(
            fs::read(from)? == fs::read(to)?,
            "resume cache differs from the recorded upgrade asset: {}",
            to.display()
        );
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

fn public_archive_url(entry: &Entry, tag: &str, name: &str) -> String {
    format!(
        "https://github.com/{}/releases/download/{tag}/{name}",
        entry.inputs.repository
    )
}
