use anyhow::{Context, Result, ensure};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::{env, fs, io::Write, path::Path, process::Command};

#[cfg(test)]
use super::public::published_predecessor::{
    PairPurpose, PublishedRelease, select_published_predecessor,
};
use super::scoped_public::{Attempt, VerifiedAttempt, documentation_view};
use super::{gh_json, peeled_commit, public::is_release_tag, read_json};

const INTEL_TARGET: &str = "x86_64-apple-darwin";
const APPLE_SILICON_TARGET: &str = "aarch64-apple-darwin";

fn candidate_architecture(target: &str) -> Result<&'static str> {
    match target {
        INTEL_TARGET => Ok("x86_64"),
        APPLE_SILICON_TARGET => Ok("arm64"),
        _ => anyhow::bail!("invalid scoped macOS build target"),
    }
}

enum IntelStage {
    Close,
    Public,
    Publish,
}

fn bound_intel_request(root: &Path, stage: IntelStage) -> Result<(String, Value)> {
    let source = env::var("RELEASE_SOURCE_REVISION")?;
    let digest = env::var("RELEASE_PLAN_DIGEST")?;
    let plan = read_json(&root.join("scoped-plan/release-input-preflight.json"))
        .context("missing scoped ReleasePlan")?;
    let request = &plan["plan"]["request"];
    let stages = &plan["plan"]["allowedStages"];
    ensure!(
        plan["planDigest"] == digest
            && request["sourceRevision"] == source
            && request["publishTarget"] == INTEL_TARGET
            && request["publishSelectedPlatform"] == true,
        "Historical Intel ReleasePlan is not bound to this target, source and publication"
    );
    let permits = |stage: &str| {
        stages
            .as_array()
            .is_some_and(|values| values.iter().any(|value| value == stage))
    };
    match stage {
        IntelStage::Close => ensure!(permits("close"), "Intel ReleasePlan does not permit close"),
        IntelStage::Publish => {
            ensure!(
                permits("publish") && request["headRevision"] == env::var("GITHUB_SHA")?,
                "Intel ReleasePlan does not permit publication for this workflow head"
            );
        }
        IntelStage::Public => ensure!(
            permits("public_acceptance"),
            "Intel ReleasePlan does not permit public acceptance"
        ),
    }
    Ok((source, request.clone()))
}

fn require_intel_checkout(root: &Path, source: &str) -> Result<()> {
    require_macos_checkout(root, source, INTEL_TARGET)
}

fn require_macos_checkout(root: &Path, source: &str, target: &str) -> Result<()> {
    let architecture = candidate_architecture(target)?;
    for (flag, expected) in [("-s", "Darwin"), ("-m", architecture)] {
        let platform = Command::new("uname").arg(flag).output()?;
        ensure!(
            platform.status.success() && String::from_utf8(platform.stdout)?.trim() == expected,
            "scoped macOS acceptance requires native Darwin {architecture}"
        );
    }
    let head = Command::new("git")
        .current_dir(root.join("release-source"))
        .args(["rev-parse", "HEAD"])
        .output()?;
    ensure!(
        head.status.success() && String::from_utf8(head.stdout)?.trim() == source,
        "scoped macOS acceptance checkout differs from the ReleasePlan source"
    );
    Ok(())
}

#[cfg(test)]
fn require_scoped_predecessor(published: Value, candidate: &str, selected: &str) -> Result<()> {
    let pages: Vec<Vec<PublishedRelease>> = serde_json::from_value(published)?;
    select_published_predecessor(
        &pages,
        candidate,
        Some(selected),
        PairPurpose::BeforePublication,
    )
    .map_err(anyhow::Error::msg)?;
    Ok(())
}

fn public_attempt<'a>(
    request: &'a Value,
    workflow_head: &'a str,
    plan_digest: &'a str,
) -> Result<Attempt<'a>> {
    ensure!(
        request["headRevision"] == workflow_head,
        "scoped public acceptance belongs to a different workflow head"
    );
    Ok(Attempt {
        target: request["publishTarget"]
            .as_str()
            .context("missing scoped target")?,
        from_tag: request["fromTag"]
            .as_str()
            .filter(|tag| is_release_tag(tag))
            .context("invalid scoped predecessor tag")?,
        tag: request["tag"]
            .as_str()
            .filter(|tag| is_release_tag(tag))
            .context("invalid scoped release tag")?,
        workflow_head,
        source_revision: request["sourceRevision"]
            .as_str()
            .context("missing scoped source revision")?,
        plan_digest,
        run: env::var("GITHUB_RUN_ID")?.parse()?,
        attempt: env::var("GITHUB_RUN_ATTEMPT")?.parse()?,
    })
}

pub(super) fn run_public_intel(scratch: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let (source, request) = bound_intel_request(&root, IntelStage::Public)?;
    require_intel_checkout(&root, &source)?;
    let workflow_head = env::var("GITHUB_SHA")?;
    let plan_digest = env::var("RELEASE_PLAN_DIGEST")?;
    let attempt = public_attempt(&request, &workflow_head, &plan_digest)?;
    let to = attempt.tag;
    let from = attempt.from_tag;
    let helper = root.join("target/release/cockpit-release");
    let handoff = root.join("publication/selected-release-handoff.json");
    let checkout = root.join("release-source");
    let evidence = scratch.join("public-intel");
    let repository = env::var("GITHUB_REPOSITORY")?;
    for (label, arguments) in [
        ("install", vec!["adopter-acceptance", "--tag", to]),
        (
            "upgrade",
            vec![
                "adopter-upgrade-acceptance",
                "--from-tag",
                from,
                "--to-tag",
                to,
            ],
        ),
    ] {
        let status = Command::new(&helper)
            .current_dir(&root)
            .args(arguments)
            .args([
                "--repository",
                &repository,
                "--target",
                attempt.target,
                "--selected-release-handoff",
            ])
            .arg(&handoff)
            .arg("--source-repo")
            .arg(&checkout)
            .arg("--output")
            .arg(evidence.join(label))
            .status()?;
        ensure!(status.success(), "public Intel {label} failed: {status}");
    }
    attempt.seal(&handoff, &evidence)
}

pub(super) fn seal_intel_publication(scratch: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let (source, request) = bound_intel_request(&root, IntelStage::Publish)?;
    let tag = request["tag"]
        .as_str()
        .filter(|tag| is_release_tag(tag))
        .context("invalid Intel ReleasePlan tag")?;
    let expected = read_json(&scratch.join("intel-publication-preflight.json"))
        .context("Intel publication lacked verified preflight evidence")?;
    ensure!(
        expected["tag"] == tag
            && expected["commit"] == source
            && expected["latest"].as_u64().is_some_and(|id| id > 0),
        "Intel publication preflight does not match the released tag"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let latest = gh_json(
        &root,
        &["api", &format!("repos/{repository}/releases/latest")],
    )?;
    ensure!(
        latest["id"] == expected["latest"],
        "scoped Intel publication changed the latest Release"
    );
    let provider = gh_json(
        &root,
        &["api", &format!("repos/{repository}/releases/tags/{tag}")],
    )?;
    fs::create_dir_all(root.join("publication"))?;
    serde_json::to_writer(
        fs::File::create(root.join("publication/provider.json"))?,
        &provider,
    )?;
    ensure!(
        peeled_commit(&root, tag)? == source,
        "selected Intel tag changed during publication"
    );
    let result = Command::new(root.join("target/release/cockpit-release"))
        .args([
            "selected-release-handoff",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
            "--release-json",
            "publication/provider.json",
            "--tag-commit",
            &source,
            "--target",
            INTEL_TARGET,
            "--output",
            "publication/selected-release-handoff.json",
        ])
        .status()?;
    ensure!(
        result.success(),
        "could not seal the selected Intel Release handoff: {result}"
    );
    Ok(())
}

pub(super) fn close_intel(scratch: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let mut validated = None;
    let status = super::current_release_documentation::check(&root, || {
        let temporary = tempfile::tempdir_in(scratch).map_err(|error| error.to_string())?;
        let view = verified_documentation_view_in(temporary.path())
            .map_err(|error| format!("{error:#}"))?;
        validated = Some(temporary);
        Ok(view)
    })
    .map_err(anyhow::Error::msg)?;
    match status {
        super::current_release_documentation::Status::NotReleased => {
            validate_intel_close(scratch).map(|_| ())
        }
        super::current_release_documentation::Status::Verified => {
            let validated = validated.context("validated release has no close artifacts")?;
            for name in ["current-release.json", "selected-intel-close.json"] {
                fs::copy(validated.path().join(name), scratch.join(name))?;
            }
            Ok(())
        }
    }
}

pub(super) fn intel_documentation_evidence(scratch: &Path) -> Result<()> {
    let view = verified_documentation_view(scratch)?;
    writeln!(
        std::io::stdout().lock(),
        "{}",
        serde_json::to_string_pretty(&view)?
    )?;
    Ok(())
}

pub(super) fn intel_documentation_check(scratch: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let status = super::current_release_documentation::check(&root, || {
        verified_documentation_view(scratch).map_err(|error| format!("{error:#}"))
    })
    .map_err(anyhow::Error::msg)?;
    writeln!(std::io::stdout().lock(), "{}", status.message())?;
    Ok(())
}

fn verified_documentation_view(scratch: &Path) -> Result<Value> {
    let temporary = tempfile::tempdir_in(scratch)?;
    verified_documentation_view_in(temporary.path())
}

fn verified_documentation_view_in(scratch: &Path) -> Result<Value> {
    let close = validate_intel_close(scratch)?;
    documentation_view(
        &close.attempt,
        &close.handoff,
        &close.binding,
        &close.repository,
        &close.source_repository_id,
    )
}

struct VerifiedIntelClose {
    attempt: VerifiedAttempt,
    handoff: std::path::PathBuf,
    binding: std::path::PathBuf,
    repository: String,
    source_repository_id: String,
}

fn validate_intel_close(scratch: &Path) -> Result<VerifiedIntelClose> {
    let root = env::current_dir()?;
    let (source, request) = bound_intel_request(&root, IntelStage::Close)?;
    let workflow_head = env::var("GITHUB_SHA")?;
    let plan_digest = env::var("RELEASE_PLAN_DIGEST")?;
    let attempt = public_attempt(&request, &workflow_head, &plan_digest)?;
    let handoff = root.join("publication/selected-release-handoff.json");
    let verified_attempt = attempt.verify(&handoff, &root.join("acceptance"))?;
    let tag = request["tag"]
        .as_str()
        .filter(|tag| is_release_tag(tag))
        .context("invalid Intel ReleasePlan tag")?;
    let from = request["fromTag"]
        .as_str()
        .context("Intel close requires the predecessor tag")?;
    let source_id = request["repositoryId"]
        .as_str()
        .context("Intel close requires a source repository ID")?;
    let commit = peeled_commit(&root, tag)?;
    ensure!(
        commit == source,
        "published Intel tag disagrees with the ReleasePlan revision"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let provider = Command::new("gh")
        .args(["api", &format!("repos/{repository}/releases/tags/{tag}")])
        .output()?;
    let provider_path = scratch.join("current-release.json");
    fs::write(&provider_path, &provider.stdout)?;
    ensure!(
        provider.status.success(),
        "cannot query the published Intel Release: {}",
        String::from_utf8_lossy(&provider.stderr)
    );
    let binding = scratch.join("selected-intel-close.json");
    let output = fs::File::create(&binding)?;
    let status = Command::new(root.join("target/release/cockpit-release"))
        .args([
            "validate-selected-release-close-inputs",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
            "--release-json",
        ])
        .arg(provider_path)
        .args([
            "--tag-commit",
            &commit,
            "--target",
            INTEL_TARGET,
            "--handoff",
            "publication/selected-release-handoff.json",
            "--repository",
            &repository,
            "--source-repository-id",
            source_id,
            "--from-tag",
            from,
            "--install",
            "acceptance/install",
            "--upgrade",
            "acceptance/upgrade",
        ])
        .stdout(output)
        .status()?;
    ensure!(
        status.success(),
        "Intel close evidence validation failed: {status}"
    );
    Ok(VerifiedIntelClose {
        attempt: verified_attempt,
        handoff,
        binding,
        repository,
        source_repository_id: source_id.to_owned(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intel_predecessor_is_the_highest_earlier_stable_release() {
        let pages = json!([[{"tag_name": "v1.2.0", "draft": false, "prerelease": false},
            {"tag_name": "v1.10.0", "draft": false, "prerelease": false}],
            [{"tag_name": "v1.11.0", "draft": false, "prerelease": true},
            {"tag_name": "v2.0.0", "draft": false, "prerelease": false}]]);
        assert!(require_scoped_predecessor(pages.clone(), "v1.12.0", "v1.10.0").is_ok());
        let stale = require_scoped_predecessor(pages.clone(), "v1.12.0", "v1.2.0").unwrap_err();
        assert!(stale.to_string().contains("from_tag=v1.10.0"));
        assert!(require_scoped_predecessor(pages, "v1.2.0", "v1.0.0").is_err());
        assert!(require_scoped_predecessor(json!([]), "v1.12.0", "v1.10.0").is_err());
    }
}
