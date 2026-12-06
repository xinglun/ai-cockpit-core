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
    let release: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(
        release["tag_name"] == tag && release["draft"] == false && release["prerelease"] == false,
        "provider response does not describe the requested published Release"
    );
    let dist = root.join("dist");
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
        let destination = asset_destination(&dist, &repository, &tag, name, url)?;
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
    let commit = release_commit(&root, &tag)?;
    let receipt = fs::File::create(dist.join("provider-release-state.json"))?;
    let status = Command::new(root.join("tools/cockpit-release"))
        .current_dir(&root)
        .args([
            "verify-provider-release",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
            "--release-json",
        ])
        .arg(provider)
        .args(["--tag-commit", &commit])
        .stdout(receipt)
        .status()?;
    ensure!(
        status.success(),
        "immutable public Release validation failed: {status}"
    );
    Ok(())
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
    let peeled = release_commit(&root, &tag)?;
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let receipt = if env::var("PLAN_MODE")? == "historical_tag_recovery" {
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
        let state = if matches!(
            env::var("PLAN_MODE")?.as_str(),
            "normal_release" | "source_only_release"
        ) {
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
    let reference = format!("refs/tags/{tag}^{{}}");
    let peeled = Command::new("git")
        .current_dir(root)
        .args(["ls-remote", "origin", &reference])
        .output()?;
    let text = String::from_utf8(peeled.stdout)?;
    let (commit, actual) = text
        .trim_end_matches(['\r', '\n'])
        .split_once('\t')
        .context("immutable public tag does not resolve")?;
    ensure!(
        peeled.status.success() && is_full_commit(commit) && actual == reference,
        "immutable public tag does not resolve uniquely"
    );
    Ok(commit.to_owned())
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
    let id = wait_for_release(&root, &repository, tag)?;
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

fn wait_for_release(root: &Path, repository: &str, tag: &str) -> Result<u64> {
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
            return Ok(id);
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
