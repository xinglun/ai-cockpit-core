use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use cockpit_release::{
    archive::{ArchiveKind, ArchiveTarget},
    manifest::sha256_file,
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) manifest: PathBuf,
    #[arg(long)]
    pub(crate) sums: PathBuf,
    #[arg(long)]
    pub(crate) archive: PathBuf,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long, required_unless_present = "upgrade_label")]
    pub(crate) source_commit: Option<String>,
    #[arg(long, value_enum, conflicts_with = "source_commit")]
    pub(crate) upgrade_label: Option<UpgradeLabel>,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum UpgradeLabel {
    From,
    To,
}

impl UpgradeLabel {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::From => "from",
            Self::To => "to",
        }
    }
}

#[derive(Deserialize)]
struct Manifest {
    tag: String,
    version: String,
    commit: String,
    artifacts: Vec<Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    target: String,
    archive: Archive,
}

#[derive(Deserialize)]
struct Archive {
    filename: String,
    sha256: String,
}

pub(crate) fn archive_filename(tag: &str, target: &str) -> Result<String> {
    let target = ArchiveTarget::from_rust_target(target)?;
    let extension = match target.kind {
        ArchiveKind::TarGz => "tar.gz",
        ArchiveKind::Zip => "zip",
    };
    Ok(format!(
        "ai-cockpit-{tag}-{}.{extension}",
        target.rust_target
    ))
}

pub(crate) fn verify(inputs: Inputs) -> Result<String> {
    let version = inputs
        .tag
        .strip_prefix('v')
        .context("tag must begin with v")?;
    let filename = archive_filename(&inputs.tag, &inputs.target)?;
    ensure!(
        inputs.archive.file_name().and_then(|name| name.to_str()) == Some(&filename),
        "archive filename does not match requested tag and target"
    );
    if let Some(label) = inputs.upgrade_label {
        return verify_upgrade(&inputs, &filename, version, label);
    }
    let source_commit = inputs
        .source_commit
        .as_deref()
        .context("source commit is required")?;
    let manifest: Manifest = serde_json::from_slice(&fs::read(&inputs.manifest)?)
        .context("read adopter release manifest")?;
    ensure!(
        manifest.tag == inputs.tag,
        "manifest tag does not match requested tag"
    );
    ensure!(
        manifest.version == version,
        "manifest version does not match tag"
    );
    ensure!(
        manifest.commit == source_commit,
        "release manifest commit does not match source checkout HEAD"
    );
    let mut artifacts = manifest
        .artifacts
        .iter()
        .filter(|artifact| artifact.target == inputs.target);
    let artifact = artifacts
        .next()
        .context("manifest has no archive for requested target")?;
    if artifacts.next().is_some() || artifact.archive.filename != filename {
        bail!("manifest archive is ambiguous or does not match requested filename");
    }

    verify_hashes(
        &inputs,
        &filename,
        Some(artifact.archive.sha256.as_str()),
        None,
    )
}

fn verify_upgrade(
    inputs: &Inputs,
    filename: &str,
    version: &str,
    label: UpgradeLabel,
) -> Result<String> {
    let label = label.as_str();
    let missing = || {
        format!(
            "{label} Release {} manifest has no archive for target {}",
            inputs.tag, inputs.target
        )
    };
    let manifest: Value =
        serde_json::from_slice(&fs::read(&inputs.manifest).with_context(missing)?)
            .with_context(missing)?;
    let candidates: Vec<&Value> = match &manifest["artifacts"] {
        Value::Array(artifacts) => artifacts.iter().collect(),
        Value::Object(artifacts) => artifacts.values().collect(),
        _ => bail!(missing()),
    };
    let digests = candidates
        .into_iter()
        .filter(|artifact| artifact["target"].as_str() == Some(inputs.target.as_str()))
        .map(|artifact| &artifact["archive"]["sha256"])
        .collect::<Vec<_>>();
    let last = digests.last().with_context(missing)?;
    ensure!(
        !last.is_null() && last.as_bool() != Some(false),
        "{}",
        missing()
    );
    let expected = match digests.as_slice() {
        [digest] => digest.as_str(),
        _ => None,
    };
    let digest = verify_hashes(inputs, filename, expected, Some(label))?;
    ensure!(
        manifest["version"].as_str() == Some(version)
            && manifest["tag"].as_str() == Some(inputs.tag.as_str()),
        "{label} manifest identity mismatch"
    );
    Ok(digest)
}

fn verify_hashes(
    inputs: &Inputs,
    filename: &str,
    expected: Option<&str>,
    upgrade_label: Option<&str>,
) -> Result<String> {
    let digest = sha256_file(&inputs.archive)?;
    ensure!(
        expected == Some(digest.as_str()),
        "{}",
        upgrade_label.map_or_else(
            || "archive digest does not match release manifest".to_owned(),
            |label| format!("{label} archive manifest digest mismatch"),
        )
    );
    let sums = fs::read_to_string(&inputs.sums)?;
    let mut entries = sums.split_terminator('\n').filter_map(|line| {
        let mut fields = line
            .split(|ch: char| {
                if upgrade_label.is_some() {
                    matches!(ch, ' ' | '\t')
                } else {
                    ch.is_whitespace()
                }
            })
            .filter(|field| !field.is_empty());
        let checksum = fields.next()?;
        (fields.next() == Some(filename)).then_some(checksum)
    });
    ensure!(
        entries.next() == Some(digest.as_str()) && entries.next().is_none(),
        "{}",
        upgrade_label.map_or_else(
            || "archive digest does not match SHA256SUMS".to_owned(),
            |label| format!("{label} archive SHA256SUMS mismatch"),
        )
    );
    Ok(digest)
}

#[derive(Clone, Debug, Args)]
pub(crate) struct PublicInputs {
    #[arg(long)]
    pub(crate) release_json: PathBuf,
    #[arg(long)]
    pub(crate) repository: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long, conflicts_with = "selected")]
    pub(crate) formula: bool,
    #[arg(long)]
    pub(crate) selected: bool,
}

#[derive(Deserialize)]
struct PublicRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<PublicAsset>,
}

#[derive(Deserialize)]
struct PublicAsset {
    name: String,
    browser_download_url: String,
}

pub(crate) fn public_plan(inputs: PublicInputs) -> Result<serde_json::Value> {
    let release = serde_json::from_slice(&fs::read(&inputs.release_json)?)
        .context("read public Release metadata")?;
    plan_public_assets(
        release,
        &inputs.repository,
        &inputs.tag,
        &inputs.target,
        inputs.formula,
        inputs.selected,
    )
}

fn validate_public_identity(repository: &str, tag: &str) -> Result<()> {
    let valid_component = |value: &str| {
        !value.is_empty()
            && !matches!(value, "." | "..")
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    };
    ensure!(
        repository
            .split_once('/')
            .is_some_and(|(owner, repo)| valid_component(owner) && valid_component(repo)),
        "repository must be OWNER/REPOSITORY"
    );
    let version = tag.strip_prefix('v').context("tag must begin with v")?;
    ensure!(
        semver::Version::parse(version)
            .is_ok_and(|value| value.pre.is_empty() && value.build.is_empty()),
        "tag must be a canonical vX.Y.Z tag"
    );
    Ok(())
}

fn plan_public_assets(
    release: PublicRelease,
    repository: &str,
    tag: &str,
    target: &str,
    formula: bool,
    selected: bool,
) -> Result<serde_json::Value> {
    validate_published_release(&release, repository, tag)?;
    let prefix = format!("https://github.com/{repository}/releases/download/{tag}/");
    let url = |name: &str| public_asset_url(&release, &prefix, name);
    Ok(serde_json::json!({
        "archiveUrl": url(&archive_filename(tag, target)?)?,
        "manifestUrl": url("release-manifest.json")?,
        "sumsUrl": url("SHA256SUMS")?,
        "formulaUrl": if formula { Some(url("ai-cockpit.rb")?) } else { None },
        "sbomUrl": if selected { Some(url(&format!("ai-cockpit-{tag}-{target}.spdx.json"))?) } else { None },
    }))
}

fn validate_published_release(release: &PublicRelease, repository: &str, tag: &str) -> Result<()> {
    validate_public_identity(repository, tag)?;
    ensure!(
        release.tag_name == tag && !release.draft && !release.prerelease,
        "public Release is not a published immutable tag"
    );
    Ok(())
}

fn public_asset_url(release: &PublicRelease, prefix: &str, name: &str) -> Result<String> {
    let mut matches = release.assets.iter().filter(|asset| asset.name == name);
    let asset = matches
        .next()
        .with_context(|| format!("public Release asset is missing: {name}"))?;
    let expected = format!("{prefix}{name}");
    ensure!(
        matches.next().is_none() && asset.browser_download_url == expected,
        "public Release asset is ambiguous or outside its canonical URL: {name}"
    );
    Ok(expected)
}

pub(crate) fn upgrade_formula_binding(
    release_json: &std::path::Path,
    repository: &str,
    tag: &str,
) -> Result<(String, u64)> {
    #[derive(Deserialize)]
    struct FormulaRelease {
        id: u64,
        #[serde(flatten)]
        release: PublicRelease,
    }

    let document: FormulaRelease = serde_json::from_slice(&fs::read(release_json)?)
        .context("read public target Release metadata")?;
    validate_published_release(&document.release, repository, tag)?;
    let prefix = format!("https://github.com/{repository}/releases/download/{tag}/");
    let formula = public_asset_url(&document.release, &prefix, "ai-cockpit.rb")
        .context("Formula URL is outside the requested public target Release")?;
    Ok((formula, document.id))
}

#[derive(Debug, Args)]
pub(crate) struct FetchInputs {
    #[command(flatten)]
    plan: PublicInputs,
    #[arg(long)]
    directory: PathBuf,
    #[arg(long, value_enum)]
    kind: FetchKind,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub(crate) enum FetchKind {
    Bundle,
    Formula,
    Sbom,
}

pub(crate) fn fetch(inputs: FetchInputs) -> Result<()> {
    let plan = public_plan(inputs.plan.clone())?;
    fetch_from_plan(&inputs.plan, &plan, &inputs.directory, inputs.kind)
}

pub(crate) fn fetch_from_plan(
    inputs: &PublicInputs,
    plan: &serde_json::Value,
    directory: &std::path::Path,
    kind: FetchKind,
) -> Result<()> {
    let archive = archive_filename(&inputs.tag, &inputs.target)?;
    let sbom = format!("ai-cockpit-{}-{}.spdx.json", inputs.tag, inputs.target);
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "download destination must be a regular directory"
    );
    let assets: &[(&str, &str)] = match kind {
        FetchKind::Bundle => &[
            ("archiveUrl", &archive),
            ("manifestUrl", "release-manifest.json"),
            ("sumsUrl", "SHA256SUMS"),
        ],
        FetchKind::Formula => &[("formulaUrl", "ai-cockpit.rb")],
        FetchKind::Sbom => &[("sbomUrl", &sbom)],
    };
    for (key, name) in assets {
        let url = plan[*key]
            .as_str()
            .context("asset is outside the download plan")?;
        fetch_release_asset(url, directory, name)?;
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("public Release asset download failed: {name} ({status})")]
pub(crate) struct ReleaseAssetFailure {
    name: String,
    status: ExitStatus,
}

impl ReleaseAssetFailure {
    pub(crate) fn code(&self) -> u8 {
        crate::isolation_fallback::status_code(self.status)
    }
}

pub(crate) fn fetch_release_asset(
    url: &str,
    directory: &std::path::Path,
    name: &str,
) -> Result<()> {
    crate::adopter_install_acceptance::checkpoint()?;
    let output = tempfile::NamedTempFile::new_in(directory)?;
    let status = crate::adopter_platform::status(
        https_curl()
            .args(["--", url])
            .stdin(Stdio::null())
            .stdout(output.reopen()?),
    )
    .with_context(|| format!("fetch public Release asset {name}"))?;
    if !status.success() {
        return Err(ReleaseAssetFailure {
            name: name.into(),
            status,
        }
        .into());
    }
    output.persist(directory.join(name))?;
    Ok(())
}

fn https_curl() -> Command {
    let mut command = Command::new("curl");
    command
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
        ])
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN");
    command
}

#[derive(Debug, Args)]
pub(crate) struct MetadataInputs {
    #[arg(long)]
    pub(crate) repository: String,
    #[arg(long)]
    pub(crate) tag: String,
    #[arg(long)]
    pub(crate) output: PathBuf,
}

pub(crate) fn fetch_metadata(inputs: MetadataInputs) -> Result<()> {
    validate_public_identity(&inputs.repository, &inputs.tag)?;
    let url = format!(
        "https://api.github.com/repos/{}/releases/tags/{}",
        inputs.repository, inputs.tag
    );
    let token = ["GH_TOKEN", "GITHUB_TOKEN"]
        .into_iter()
        .find_map(|name| env::var_os(name).filter(|value| !value.is_empty()))
        .map(|value| {
            value
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid release API credential"))
        })
        .transpose()?;
    let mut headers = String::from("Accept: application/vnd.github+json\n");
    if let Some(token) = token {
        ensure!(
            token.bytes().all(|byte| byte.is_ascii_graphic()),
            "invalid release API credential"
        );
        headers.push_str("Authorization: Bearer ");
        headers.push_str(&token);
        headers.push('\n');
    }

    let parent = inputs
        .output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let output = tempfile::NamedTempFile::new_in(parent)?;
    let mut curl = https_curl();
    curl.args(["--header", "@-", "--", &url])
        .stdin(Stdio::piped())
        .stdout(output.reopen()?);
    let (status, write_result) = request_with_headers(&mut curl, &headers)?;
    ensure!(
        status.success(),
        "public Release API request failed ({status})"
    );
    write_result.context("write release API headers")?;
    output.persist(inputs.output)?;
    Ok(())
}

fn request_with_headers(
    curl: &mut Command,
    headers: &str,
) -> Result<(ExitStatus, std::io::Result<()>)> {
    #[cfg(windows)]
    if crate::adopter_platform::native_windows_acceptance() {
        crate::adopter_install_acceptance::checkpoint()?;
        let (mut child, job) = cockpit_verification::spawn_owned_windows_command(curl)
            .context("launch public Release API request")?;
        let mut stdin = child.stdin.take().context("open release API header pipe")?;
        return std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(headers.as_bytes()));
            let status = cockpit_verification::wait_owned_windows_child(
                child,
                job,
                crate::adopter_platform::console_interrupted,
            )
            .context("wait for public Release API request");
            let write_result = writer
                .join()
                .map_err(|_| anyhow::anyhow!("release API header writer panicked"))?;
            Ok((status?, write_result))
        });
    }
    let mut child = curl.spawn().context("launch public Release API request")?;
    let write_result = child
        .stdin
        .take()
        .context("open release API header pipe")?
        .write_all(headers.as_bytes());
    let status = child
        .wait()
        .context("wait for public Release API request")?;
    Ok((status, write_result))
}
