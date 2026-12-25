use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use super::{is_full_commit, utc_timestamp, verify};

pub(super) fn recover(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    let repository = env::var("GITHUB_REPOSITORY")?;
    let tag = env::var("TAG")?;
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let dist = root.join("dist");
    let provider = scratch.join("public-release.json");
    let output = Command::new("gh")
        .current_dir(&root)
        .args(["api", &format!("repos/{repository}/releases/tags/{tag}")])
        .output()?;
    fs::write(&provider, &output.stdout)?;
    ensure!(
        output.status.success(),
        "cannot read public Release: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let public =
        download_and_verify_public(&root, &dist, &provider, &repository, &tag, &output.stdout)?;
    fs::write(dist.join("provider-release-state.json"), public.receipt)?;
    Ok(())
}

struct VerifiedPublicDistribution {
    id: u64,
    receipt: Vec<u8>,
}

fn download_and_verify_public(
    root: &Path,
    dist: &Path,
    provider: &Path,
    repository: &str,
    tag: &str,
    observation: &[u8],
) -> Result<VerifiedPublicDistribution> {
    let release: Value = serde_json::from_slice(observation)?;
    ensure!(
        release["tag_name"] == tag && release["draft"] == false && release["prerelease"] == false,
        "provider response does not describe the requested published Release"
    );
    let public_id = release["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .context("public Release has no valid provider identity")?;
    let formula = dist.join("Formula");
    fs::create_dir_all(&formula)?;
    ensure!(
        formula.canonicalize()? == formula,
        "public release distribution must stay under the workspace"
    );
    for asset in release["assets"]
        .as_array()
        .context("public Release asset inventory missing")?
    {
        let name = asset["name"]
            .as_str()
            .context("public Release asset has no name")?;
        let url = asset["browser_download_url"]
            .as_str()
            .context("public Release asset has no download URL")?;
        let destination = asset_destination(dist, repository, tag, name, url)?;
        let file = tempfile::NamedTempFile::new_in(
            destination.parent().context("asset directory missing")?,
        )?;
        let status = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--tlsv1.2",
                url,
            ])
            .stdout(file.reopen()?)
            .status()?;
        ensure!(
            status.success(),
            "cannot download public Release asset {name}: {status}"
        );
        file.persist(destination)?;
    }
    let commit = release_commit(root, tag)?;
    let verified = Command::new(root.join("tools/cockpit-release"))
        .current_dir(root)
        .arg("verify-provider-release")
        .arg("--manifest")
        .arg(dist.join("release-manifest.json"))
        .arg("--dist")
        .arg(dist)
        .arg("--release-json")
        .arg(provider)
        .args(["--tag-commit", &commit])
        .output()?;
    ensure!(
        verified.status.success(),
        "immutable public Release validation failed: {}",
        String::from_utf8_lossy(&verified.stderr)
    );
    let report: Value = serde_json::from_slice(&verified.stdout)?;
    ensure!(
        report["providerReleaseId"] == public_id
            && report["tag"] == tag
            && report["commit"] == commit,
        "public Release verifier receipt does not match its provider and tag"
    );
    Ok(VerifiedPublicDistribution {
        id: public_id,
        receipt: verified.stdout,
    })
}

#[derive(PartialEq, Eq)]
enum ProviderState {
    New,
    Reused,
    NotApplicable,
}

impl ProviderState {
    fn as_str(&self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Reused => "reused",
            Self::NotApplicable => "not_applicable",
        }
    }
}

pub(super) fn identity_policy(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    let manifest: Value =
        serde_json::from_slice(&fs::read(root.join("dist/release-manifest.json"))?)?;
    let version = manifest["version"]
        .as_str()
        .context("candidate manifest has no version")?;
    let tag = format!("v{version}");
    ensure!(
        manifest["tag"] == tag,
        "candidate manifest version and tag disagree"
    );
    ensure!(
        manifest["cargoLockSha256"] == sha256(&root.join("Cargo.lock"))?,
        "candidate Cargo.lock checksum disagrees"
    );
    let commit = manifest["commit"]
        .as_str()
        .context("candidate manifest has no commit")?;
    let mode = env::var("PLAN_MODE")?;
    let independent = env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true");
    let peeled = if independent {
        ensure!(
            mode == "source_only_release"
                && env::var("INPUT_TO_TAG")? == tag
                && env::var("GITHUB_REF")? == format!("refs/heads/release/{tag}")
                && env::var("GITHUB_SHA")? == commit
                && env::var("VERIFIED_RELEASE_SOURCE_REVISION")? == commit
                && is_full_commit(commit),
            "pending tag requires the exact independent release branch and source"
        );
        let observed = observed_release_commit(&root, &tag)?;
        if let Some(observed) = observed {
            ensure!(
                observed == commit,
                "immutable tag differs from staged candidate"
            );
        }
        commit.to_owned()
    } else {
        release_commit(&root, &tag)?
    };
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let receipt = if mode == "historical_tag_recovery" {
        ensure!(
            env::var("INPUT_TO_TAG")? == tag && commit == peeled,
            "historical recovery must use the selected immutable tag and commit"
        );
        let (state, report) = inspect_provider(
            &root,
            &scratch,
            &tag,
            &peeled,
            ProviderState::New,
            "provider-release",
        )?;
        report.unwrap_or_else(|| provider_receipt(state, &tag, commit))
    } else {
        let state = if matches!(mode.as_str(), "normal_release" | "source_only_release") {
            ProviderState::New
        } else {
            ProviderState::NotApplicable
        };
        provider_receipt(state, &tag, commit)
    };
    serde_json::to_writer_pretty(
        fs::File::create(scratch.join("provider-release-state.json"))?,
        &receipt,
    )?;
    let state = receipt["state"]
        .as_str()
        .context("provider identity receipt has no state")?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(output)?,
        "state={state}"
    )?;
    Ok(())
}

fn provider_receipt(state: ProviderState, tag: &str, commit: &str) -> Value {
    json!({"schemaVersion": 1, "state": state.as_str(), "tag": tag, "commit": commit})
}

pub(super) fn recheck_identity(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    if env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true") {
        super::late_release_tag::confirm(&root)?;
    }
    let early: Value = serde_json::from_slice(&fs::read(
        root.join("provider-state/provider-release-state.json"),
    )?)?;
    let prior = match early["state"].as_str() {
        Some("new") => ProviderState::New,
        Some("reused") => ProviderState::Reused,
        _ => anyhow::bail!("provider Release state does not permit publication"),
    };
    let manifest: Value =
        serde_json::from_slice(&fs::read(root.join("dist/release-manifest.json"))?)?;
    let tag = env::var("RELEASE_TAG")?;
    ensure!(
        manifest["tag"] == tag,
        "candidate manifest tag disagrees with the requested tag"
    );
    let peeled = release_commit(&root, &tag)?;
    ensure!(
        manifest["commit"] == peeled,
        "candidate manifest commit differs from the immutable tag"
    );
    ensure!(
        early["schemaVersion"] == 1 && early["tag"] == tag && early["commit"] == peeled,
        "provider Release state differs from the immutable candidate"
    );
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let (state, _) = inspect_provider(
        &root,
        &scratch,
        &tag,
        &peeled,
        prior,
        "provider-release-recheck",
    )?;
    let outputs = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(outputs)?,
        "state={}",
        state.as_str()
    )?;
    Ok(())
}

fn inspect_provider(
    root: &Path,
    scratch: &Path,
    tag: &str,
    commit: &str,
    prior: ProviderState,
    basename: &str,
) -> Result<(ProviderState, Option<Value>)> {
    let repository = env::var("GITHUB_REPOSITORY")?;
    let result = Command::new("gh")
        .current_dir(root)
        .args(["api", &format!("repos/{repository}/releases/tags/{tag}")])
        .output()?;
    let path = scratch.join(format!("{basename}.json"));
    fs::write(&path, &result.stdout)?;
    fs::write(scratch.join(format!("{basename}.error")), &result.stderr)?;
    if !result.status.success() {
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        ensure!(
            prior == ProviderState::New
                && (diagnostic.contains("HTTP 404") || diagnostic.contains("Not Found")),
            "provider Release disappeared or could not be inspected; refusing to publish: {diagnostic}"
        );
        return Ok((ProviderState::New, None));
    }
    let observed = release_commit(root, tag)?;
    ensure!(
        observed == commit,
        "immutable release tag changed during inspection"
    );
    let verified = Command::new(root.join("tools/cockpit-release"))
        .current_dir(root)
        .args([
            "verify-provider-release",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
            "--release-json",
        ])
        .arg(path)
        .args(["--tag-commit", commit])
        .output()?;
    ensure!(
        verified.status.success(),
        "current provider Release does not match the candidate: {}",
        String::from_utf8_lossy(&verified.stderr)
    );
    let mut report: Value = serde_json::from_slice(&verified.stdout)?;
    ensure!(
        report.is_object(),
        "provider identity verifier did not return an object"
    );
    report["schemaVersion"] = 1.into();
    Ok((ProviderState::Reused, Some(report)))
}

fn release_commit(root: &Path, tag: &str) -> Result<String> {
    observed_release_commit(root, tag)?.context("immutable public tag does not resolve")
}

pub(super) fn observed_release_commit(root: &Path, tag: &str) -> Result<Option<String>> {
    let reference = format!("refs/tags/{tag}");
    let peeled_ref = format!("{reference}^{{}}");
    let peeled = Command::new("git")
        .current_dir(root)
        .args(["ls-remote", "origin", &reference, &peeled_ref])
        .output()?;
    ensure!(
        peeled.status.success(),
        "cannot observe immutable public tag"
    );
    annotated_release_commit(&String::from_utf8(peeled.stdout)?, &reference)
}

#[path = "../../../../crates/cockpit-release/src/remote_tag.rs"]
mod remote_tag;

fn annotated_release_commit(text: &str, reference: &str) -> Result<Option<String>> {
    remote_tag::annotated_commit(text, reference).map_err(anyhow::Error::msg)
}

fn asset_destination(
    dist: &Path,
    repository: &str,
    tag: &str,
    name: &str,
    url: &str,
) -> Result<PathBuf> {
    let name = Path::new(name);
    let mut parts = name.components();
    ensure!(
        matches!(parts.next(), Some(Component::Normal(_)))
            && parts.next().is_none()
            && name.file_name() == Some(name.as_os_str()),
        "public Release asset is not a filename"
    );
    ensure!(
        url.starts_with(&format!(
            "https://github.com/{repository}/releases/download/{tag}/"
        )),
        "public Release asset URL is outside the immutable tag: {}",
        name.display()
    );
    Ok(if name == Path::new("ai-cockpit.rb") {
        dist.join("Formula").join(name)
    } else {
        dist.join(name)
    })
}

pub(super) fn write(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    let dist = root.join("dist");
    let manifest = dist.join("release-manifest.json");
    let record: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    let tag = record["tag"]
        .as_str()
        .context("Release manifest has no tag")?;
    ensure!(
        tag == env::var("RELEASE_TAG")?,
        "Release manifest tag disagrees with the requested tag"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let fresh_check = needs_fresh_public_check(&env::var("PLAN_MODE")?)?;
    let (id, observation) = wait_for_release(&root, &repository, tag)?;
    if fresh_check {
        verify_fresh_public_distribution(&root, &dist, &repository, tag, id, &observation)?;
    }
    let commit = record["commit"]
        .as_str()
        .context("Release manifest has no commit")?;
    let manifest_sha = sha256(&manifest)?;
    let formula_sha = sha256(&dist.join("Formula/ai-cockpit.rb"))?;
    let output = dist.join("homebrew-handoff.json");
    let workflow_ref = format!(
        "{repository}/.github/workflows/release.yml@{}",
        env::var("GITHUB_SHA")?
    );
    let status = Command::new(root.join("tools/cockpit-release"))
        .current_dir(&root)
        .args(["handoff", "--output"])
        .arg(&output)
        .args([
            "--workflow-ref",
            &workflow_ref,
            "--run-id",
            &env::var("GITHUB_RUN_ID")?,
            "--tag",
            tag,
            "--commit",
            commit,
            "--provider-release-id",
            &id.to_string(),
            "--manifest-sha256",
            &manifest_sha,
            "--formula-sha256",
            &formula_sha,
            "--issued-at",
            &utc_timestamp(None)?,
            "--expires-at",
            &utc_timestamp(Some("+24 hours"))?,
        ])
        .status()?;
    ensure!(status.success(), "publication handoff failed: {status}");
    let handoff: Value = serde_json::from_slice(&fs::read(output)?)?;
    ensure!(
        handoff["release"]["providerReleaseId"] == id,
        "publication handoff provider Release ID disagrees"
    );
    Ok(())
}

fn needs_fresh_public_check(mode: &str) -> Result<bool> {
    match mode {
        "normal_release" | "source_only_release" => Ok(true),
        "historical_tag_recovery" | "post_release_acceptance" => Ok(false),
        _ => anyhow::bail!("unsupported mode for post-publication handoff"),
    }
}

fn verify_fresh_public_distribution(
    root: &Path,
    candidate: &Path,
    repository: &str,
    tag: &str,
    id: u64,
    observation: &[u8],
) -> Result<()> {
    let runner_temp =
        PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?).canonicalize()?;
    let scratch = tempfile::tempdir_in(runner_temp)?;
    let observed = scratch.path().join("dist");
    let provider = scratch.path().join("public-release.json");
    fs::write(&provider, observation)?;
    let public =
        download_and_verify_public(root, &observed, &provider, repository, tag, observation)?;
    require_public_candidate_match(candidate, &observed, id, public.id)
}

fn require_public_candidate_match(
    candidate: &Path,
    observed: &Path,
    expected_id: u64,
    observed_id: u64,
) -> Result<()> {
    ensure!(
        expected_id == observed_id,
        "public Release ID changed before handoff"
    );
    for asset in [
        "release-manifest.json",
        "SHA256SUMS",
        "Formula/ai-cockpit.rb",
    ] {
        ensure!(
            sha256(&candidate.join(asset))? == sha256(&observed.join(asset))?,
            "public Release asset {asset} differs from the independently staged candidate"
        );
    }
    Ok(())
}

fn wait_for_release(root: &Path, repository: &str, tag: &str) -> Result<(u64, Vec<u8>)> {
    let endpoint = format!("repos/{repository}/releases/tags/{tag}");
    for _ in 0..30 {
        let provider = Command::new("gh")
            .current_dir(root)
            .args(["api", &endpoint])
            .output();
        if let Ok(output) = provider
            && output.status.success()
            && let Ok(record) = serde_json::from_slice::<Value>(&output.stdout)
            && let Some(id) = record["id"].as_u64().filter(|id| *id > 0)
        {
            return Ok((id, output.stdout));
        }
        thread::sleep(Duration::from_secs(2));
    }
    anyhow::bail!("published provider Release ID did not become available")
}

fn sha256(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_missing_annotated_and_malformed_tag_records() {
        let reference = "refs/tags/v2.0.1";
        let object = "a".repeat(40);
        let commit = "b".repeat(40);
        let direct = format!("{object}\t{reference}\n");
        let peeled = format!("{commit}\t{reference}^{{}}\n");
        assert_eq!(annotated_release_commit("", reference).unwrap(), None);
        assert_eq!(
            annotated_release_commit(&format!("{direct}{peeled}"), reference).unwrap(),
            Some(commit)
        );
        for wrong in [
            direct.clone(),
            peeled.clone(),
            format!("{direct}{direct}{peeled}"),
            "bad".to_owned(),
        ] {
            assert!(annotated_release_commit(&wrong, reference).is_err());
        }
    }

    #[test]
    fn fresh_public_handoff_requires_exact_staged_identity_and_metadata() {
        assert!(needs_fresh_public_check("normal_release").unwrap());
        assert!(needs_fresh_public_check("source_only_release").unwrap());
        assert!(!needs_fresh_public_check("historical_tag_recovery").unwrap());
        assert!(!needs_fresh_public_check("post_release_acceptance").unwrap());
        assert!(needs_fresh_public_check("source_only_preview").is_err());

        let root = tempfile::tempdir().unwrap();
        let candidate = root.path().join("candidate");
        let observed = root.path().join("observed");
        let assets = [
            "release-manifest.json",
            "SHA256SUMS",
            "Formula/ai-cockpit.rb",
        ];
        for dir in [&candidate, &observed] {
            fs::create_dir_all(dir.join("Formula")).unwrap();
            for asset in assets {
                fs::write(dir.join(asset), asset).unwrap();
            }
        }
        require_public_candidate_match(&candidate, &observed, 7, 7).unwrap();
        assert!(require_public_candidate_match(&candidate, &observed, 7, 8).is_err());
        for asset in assets {
            fs::write(observed.join(asset), "public drift").unwrap();
            let error = require_public_candidate_match(&candidate, &observed, 7, 7)
                .unwrap_err()
                .to_string();
            assert!(error.contains(asset), "{error}");
            assert_eq!(fs::read(candidate.join(asset)).unwrap(), asset.as_bytes());
            fs::write(observed.join(asset), asset).unwrap();
        }
    }

    #[test]
    fn formula_and_archive_keep_their_authorized_destination() {
        let dist = Path::new("dist");
        let base = "https://github.com/fixture/project/releases/download/v1.0.0/";
        assert_eq!(
            asset_destination(
                dist,
                "fixture/project",
                "v1.0.0",
                "ai-cockpit.rb",
                &format!("{base}ai-cockpit.rb")
            )
            .unwrap(),
            dist.join("Formula/ai-cockpit.rb")
        );
        assert_eq!(
            asset_destination(
                dist,
                "fixture/project",
                "v1.0.0",
                "runtime.tar.gz",
                &format!("{base}runtime.tar.gz")
            )
            .unwrap(),
            dist.join("runtime.tar.gz")
        );
        assert!(
            asset_destination(
                dist,
                "fixture/project",
                "v1.0.1",
                "runtime.tar.gz",
                &format!("{base}runtime.tar.gz")
            )
            .is_err()
        );
    }
}
