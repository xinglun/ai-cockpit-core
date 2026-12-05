use anyhow::{Context, Result, ensure};
use clap::Parser;
use cockpit_protocol::{ReleasePlanEnvelope, ReleaseRequest, ReleaseStage};
use cockpit_release::{
    handoff::SelectedReleaseHandoff,
    manifest::{ReleaseManifest, write_checksums},
    provider::verify_existing_selected_release,
};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
#[command(name = "ai-cockpit __stage-platform-release")]
struct Options {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    dist: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    target_build_source: Option<PathBuf>,
}

#[derive(Parser)]
#[command(name = "ai-cockpit __preview-selected-release-binding")]
struct BindingOptions {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    dist: PathBuf,
    #[arg(long)]
    release_json: PathBuf,
    #[arg(long)]
    tag_commit: String,
    #[arg(long)]
    prior_handoff: Option<PathBuf>,
}

pub(crate) fn run_binding(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = BindingOptions::parse_from(
        std::iter::once(OsString::from("__preview-selected-release-binding")).chain(arguments),
    );
    match preview_binding(options) {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn preview_binding(options: BindingOptions) -> Result<serde_json::Value> {
    let envelope = read_plan(&options.plan)?;
    let request = &envelope.plan.request;
    let target = request
        .publish_target
        .context("release plan has no selected platform")?
        .as_str();
    let manifest_path = options.dist.join("release-manifest.json");
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(&manifest_path)?)?;
    match_plan(request, &manifest)?;
    let verified = verify_existing_selected_release(
        &manifest_path,
        &options.dist,
        &options.release_json,
        &options.tag_commit,
        target,
    )?;
    let record = if let Some(prior) = options.prior_handoff {
        let value: serde_json::Value = serde_json::from_slice(&fs::read(prior)?)?;
        ensure!(
            value["state"] == "offline_preview"
                && value["planDigest"] == serde_json::json!(envelope.plan_digest),
            "prior handoff belongs to a different release plan"
        );
        let bytes = value["bindingJson"]
            .as_str()
            .context("missing prior handoff bytes")?;
        SelectedReleaseHandoff::bind_close(bytes.as_bytes(), &verified)?.canonical_bytes()?
    } else {
        SelectedReleaseHandoff::from_verified(&verified).canonical_bytes()?
    };
    Ok(serde_json::json!({
        "state": "offline_preview", "publishable": false, "closeAuthorized": false,
        "planDigest": envelope.plan_digest,
        "bindingJson": String::from_utf8(record)?
    }))
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = Options::parse_from(
        std::iter::once(OsString::from("__stage-platform-release")).chain(arguments),
    );
    match stage(options) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn read_plan(path: &Path) -> Result<ReleasePlanEnvelope> {
    let envelope: ReleasePlanEnvelope =
        serde_json::from_slice(&fs::read(path).context("read release plan")?)?;
    envelope.verify().context("verify scoped release plan")?;
    ensure!(
        envelope.plan.allowed_stages.contains(&ReleaseStage::Build)
            && envelope.plan.request.publish_target.is_some(),
        "platform staging requires a selected-platform build plan"
    );
    Ok(envelope)
}

fn match_plan(request: &ReleaseRequest, manifest: &ReleaseManifest) -> Result<()> {
    ensure!(
        request.version.as_deref() == Some(manifest.version.as_str())
            && request.tag.as_deref() == Some(manifest.tag.as_str())
            && request.source_revision == manifest.commit,
        "distribution version, tag or source commit differs from the release plan"
    );
    Ok(())
}

fn platform_build_source(
    request: &ReleaseRequest,
    checkout: &Path,
    dist: &Path,
    target: &str,
) -> Result<ReleaseManifest> {
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let output = Command::new("git")
            .args(args)
            .current_dir(checkout)
            .output()?;
        ensure!(
            output.status.success(),
            "read immutable release source: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(output.stdout)
    };
    ensure!(
        String::from_utf8(git(&["rev-parse", "--show-prefix"])?)?
            .trim_end()
            .is_empty()
            && String::from_utf8(git(&["rev-parse", "HEAD^{commit}"])?)?.trim_end()
                == request.source_revision,
        "target build source checkout does not match the release plan"
    );
    let lock = checkout.join("Cargo.lock");
    ensure!(
        fs::symlink_metadata(&lock)?.is_file(),
        "target build Cargo.lock must be a regular file"
    );
    let immutable_lock = git(&["show", "HEAD:Cargo.lock"])?;
    ensure!(
        fs::read(&lock)? == immutable_lock,
        "target build Cargo.lock differs from the immutable release source"
    );
    ensure!(
        fs::symlink_metadata(dist)?.is_dir(),
        "target build distribution must be a regular directory"
    );
    ReleaseManifest::from_staged_dist_for_target(
        request
            .version
            .as_deref()
            .context("missing release version")?,
        request.tag.as_deref().context("missing release tag")?,
        &request.source_revision,
        &format!("{:x}", Sha256::digest(immutable_lock)),
        dist,
        target,
    )
    .context("bind target build artifacts to the validated plan")
}

fn stage(options: Options) -> Result<()> {
    let envelope = read_plan(&options.plan)?;
    let request = &envelope.plan.request;
    let target = request
        .publish_target
        .context("release plan has no selected platform")?
        .as_str();
    let source = match &options.target_build_source {
        Some(checkout) => platform_build_source(request, checkout, &options.dist, target)?,
        None => {
            let source = ReleaseManifest::parse_str(
                &fs::read_to_string(options.dist.join("release-manifest.json"))
                    .context("read source distribution manifest")?,
            )?;
            ensure!(
                source.schema_version == 2,
                "platform staging requires a complete schema 2 distribution"
            );
            match_plan(request, &source)?;
            source.validate_staged(&options.dist)?;
            source
        }
    };
    let selected = source
        .artifacts()
        .iter()
        .find(|asset| asset.target == target)
        .context("selected platform is absent from distribution")?;
    let parent = options
        .output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure!(
        !parent
            .canonicalize()?
            .starts_with(options.dist.canonicalize()?),
        "platform output must be outside the source distribution"
    );
    let scratch = tempfile::Builder::new()
        .prefix(".platform-stage.")
        .tempdir_in(parent)?;
    for record in [&selected.archive, &selected.sbom] {
        fs::copy(
            options.dist.join(&record.filename),
            scratch.path().join(&record.filename),
        )?;
    }
    let manifest = ReleaseManifest::from_staged_dist_for_target(
        &source.version,
        &source.tag,
        &source.commit,
        &source.cargo_lock_sha256,
        scratch.path(),
        target,
    )?;
    ensure!(
        manifest.artifacts() == [selected.clone()],
        "selected asset changed during staging"
    );
    fs::write(
        scratch.path().join("release-manifest.json"),
        manifest.canonical_bytes()?,
    )?;
    write_checksums(&manifest, scratch.path())?;
    manifest.validate_staged(scratch.path())?;

    fs::create_dir(&options.output).context("create a new platform output directory")?;
    let names = [
        selected.archive.filename.as_str(),
        selected.sbom.filename.as_str(),
        "release-manifest.json",
        "SHA256SUMS",
    ];
    for (index, name) in names.iter().enumerate() {
        if let Err(error) = fs::rename(scratch.path().join(name), options.output.join(name)) {
            for published in &names[..index] {
                let _ = fs::remove_file(options.output.join(published));
            }
            let _ = fs::remove_dir(&options.output);
            return Err(error).context("install staged platform files");
        }
    }
    println!(
        "{}",
        serde_json::json!({
            "state": "staged", "publishable": false, "target": target,
            "planDigest": envelope.plan_digest, "fileCount": names.len()
        })
    );
    Ok(())
}
