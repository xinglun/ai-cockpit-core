use anyhow::{Context, Result, bail};
use cockpit_release::{
    acceptance::{AcceptanceScope, ReleaseIdentity},
    manifest::sha256_file,
    resume::PhaseReceiptStore,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

pub(crate) const INTEL_TARGET: &str = "x86_64-apple-darwin";
const APPLE_SILICON_TARGET: &str = "aarch64-apple-darwin";
pub(crate) const LINUX_TARGET: &str = "x86_64-unknown-linux-gnu";

pub(crate) fn scoped_macos_target(target: &str) -> bool {
    matches!(target, INTEL_TARGET | APPLE_SILICON_TARGET)
}

pub(crate) fn supported_staged_target(target: &str) -> bool {
    target == LINUX_TARGET || scoped_macos_target(target)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stage {
    Acceptance,
    Upgrade,
}

impl Stage {
    pub(crate) fn parse(value: &str) -> Result<Self> {
        match value {
            "staged_adopter_acceptance" => Ok(Self::Acceptance),
            "staged_adopter_upgrade_acceptance" => Ok(Self::Upgrade),
            _ => bail!("unsupported staged acceptance job: {value}"),
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Acceptance => "staged_adopter_acceptance",
            Self::Upgrade => "staged_adopter_upgrade_acceptance",
        }
    }

    pub(crate) fn artifact_prefix(self) -> &'static str {
        match self {
            Self::Acceptance => "staged-adopter-acceptance",
            Self::Upgrade => "staged-adopter-upgrade",
        }
    }
}

pub(crate) struct Candidate {
    directory: PathBuf,
    source: String,
    pub(crate) target: String,
    pub(crate) tag: String,
    pub(crate) version: String,
    pub(crate) archive: String,
    pub(crate) archive_sha: String,
    pub(crate) manifest_sha: String,
}

impl Candidate {
    #[cfg(target_os = "linux")]
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    pub(crate) fn load(
        directory: &Path,
        target: &str,
        source_revision: &str,
        to_tag: Option<&str>,
    ) -> Result<Self> {
        if !supported_staged_target(target) {
            bail!("unsupported staged acceptance target");
        }
        if !fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
            bail!("candidate artifact directory is missing, symlinked, or not a directory");
        }
        let directory = directory.canonicalize()?;
        let manifest_path = directory.join("release-manifest.json");
        let sums_path = directory.join("SHA256SUMS");
        if !regular(&manifest_path) {
            bail!("candidate release manifest is missing or symlinked");
        }
        if !regular(&sums_path) {
            bail!("candidate checksum file is missing or symlinked");
        }
        let manifest_bytes = fs::read(&manifest_path)?;
        let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
        let tag = manifest["tag"]
            .as_str()
            .filter(|tag| valid_tag(tag))
            .context("candidate tag is missing or malformed")?;
        let version = manifest["version"]
            .as_str()
            .filter(|version| valid_version(version))
            .context("candidate version is missing or malformed")?;
        if tag.strip_prefix('v') != Some(version) {
            bail!("candidate tag and version disagree");
        }
        let source = manifest["commit"]
            .as_str()
            .filter(|commit| lowercase_hex(commit, 40))
            .context("candidate source commit is missing or malformed")?;
        if source != source_revision {
            bail!("candidate source commit does not match the typed ReleasePlan source revision");
        }
        if to_tag.is_some_and(|to_tag| !to_tag.is_empty() && to_tag != tag) {
            bail!("candidate tag does not match the resolved release pair");
        }
        if scoped_macos_target(target)
            && (manifest["schemaVersion"] != 3
                || !manifest["artifacts"].as_array().is_some_and(|artifacts| {
                    artifacts.len() == 1 && artifacts[0]["target"] == target
                }))
        {
            bail!(
                "scoped macOS acceptance requires a single-target manifest for its selected platform"
            );
        }
        let artifact = unique_artifact(&manifest, target)
            .context("candidate target archive is missing from its manifest")?;
        let archive = artifact["archive"]["filename"]
            .as_str()
            .filter(|archive| !archive.is_empty())
            .context("candidate target archive is missing from its manifest")?;
        if archive != format!("ai-cockpit-{tag}-{target}.tar.gz") {
            bail!("candidate archive filename does not match its target and tag");
        }
        let archive_sha = artifact["archive"]["sha256"]
            .as_str()
            .filter(|digest| lowercase_hex(digest, 64))
            .context("candidate target archive digest is missing or malformed")?;
        let archive_path = directory.join(archive);
        if !regular(&archive_path) {
            bail!("candidate target archive is missing or symlinked");
        }
        if file_sha256(&archive_path)? != archive_sha {
            bail!("candidate archive does not match the current manifest digest");
        }
        if !matches_checksum(&sums_path, archive, archive_sha)? {
            bail!("candidate archive does not match the current SHA256SUMS entry");
        }
        Ok(Self {
            directory,
            source: source.to_owned(),
            target: target.to_owned(),
            tag: tag.to_owned(),
            version: version.to_owned(),
            archive: archive.to_owned(),
            archive_sha: archive_sha.to_owned(),
            manifest_sha: hex::encode(Sha256::digest(manifest_bytes)),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Check {
    Ready,
    Incomplete,
    Invalid,
}

pub(crate) fn validate_phase(
    stage: Stage,
    root: &Path,
    candidate: &Candidate,
    from_tag: Option<&str>,
) -> Check {
    let identity_path = root.join("phase-identity.json");
    let receipts_path = root.join("phase-receipts.json");
    if !regular(&identity_path) || !regular(&receipts_path) {
        return Check::Incomplete;
    }
    let parsed = (|| -> Result<bool> {
        let identity = read_regular_json(&identity_path)?;
        let receipts = read_regular_json(&receipts_path)?;
        let previous_matches = match stage {
            Stage::Acceptance => identity["previous"].is_null(),
            Stage::Upgrade => {
                identity["previous"]["tag"].as_str() == from_tag && from_tag.is_some()
            }
        };
        if !previous_matches
            || identity["source"]["commit"] != candidate.source
            || identity["candidate"]["tag"] != candidate.tag
            || identity["candidate"]["version"] != candidate.version
            || identity["candidate"]["manifestDigest"]
                != format!("sha256:{}", candidate.manifest_sha)
            || identity["candidate"]["assets"][&candidate.archive] != candidate.archive_sha
            || identity["target"] != candidate.target
            || receipts["schemaVersion"] != 1
            || !receipts["identityDigest"]
                .as_str()
                .is_some_and(prefixed_digest)
            || receipts["identity"] != identity
            || !receipts["results"]
                .as_array()
                .is_some_and(|results| !results.is_empty())
        {
            return Ok(false);
        }
        let identity: ReleaseIdentity = serde_json::from_value(identity)?;
        let store = PhaseReceiptStore::load(&receipts_path, &identity)?;
        store.plan_for_scope(AcceptanceScope::Candidate)?;
        Ok(true)
    })();
    if !matches!(parsed, Ok(true)) {
        return Check::Invalid;
    }
    let acceptance_path = root.join("acceptance.json");
    if !regular(&acceptance_path) {
        return Check::Incomplete;
    }
    let Ok(acceptance) = read_regular_json(&acceptance_path) else {
        return Check::Invalid;
    };
    let valid_status = matches!(
        acceptance["adopterAcceptance"].as_str(),
        Some("passed" | "failed")
    );
    let valid_target_identity = !scoped_macos_target(&candidate.target)
        || (acceptance_identity_matches(&acceptance, candidate)
            && match stage {
                Stage::Acceptance => acceptance["tag"] == candidate.tag,
                Stage::Upgrade => {
                    acceptance["toTag"] == candidate.tag
                        && acceptance["fromTag"].as_str() == from_tag
                        && from_tag.is_some()
                }
            });
    if valid_status && valid_target_identity {
        Check::Ready
    } else {
        Check::Invalid
    }
}

pub(crate) fn validate_candidate_cache(stage: Stage, root: &Path, candidate: &Candidate) -> Check {
    let cache = root.join(".resume-cache");
    let prefix = match stage {
        Stage::Acceptance => "",
        Stage::Upgrade => "to-",
    };
    let archive = cache.join(format!("{prefix}{}", candidate.archive));
    let manifest = cache.join(format!("{prefix}release-manifest.json"));
    let sums = cache.join(format!("{prefix}SHA256SUMS"));
    if !regular_cache(&cache, [&archive, &manifest, &sums]) {
        return Check::Incomplete;
    }
    let checks = (|| -> Result<bool> {
        Ok(file_sha256(&archive)? == candidate.archive_sha
            && file_sha256(&manifest)? == candidate.manifest_sha
            && files_equal(&archive, &candidate.directory.join(&candidate.archive))?
            && files_equal(
                &manifest,
                &candidate.directory.join("release-manifest.json"),
            )?
            && files_equal(&sums, &candidate.directory.join("SHA256SUMS"))?)
    })();
    valid_check(checks)
}

pub(crate) fn validate_previous_cache(
    root: &Path,
    candidate: &Candidate,
    from_tag: Option<&str>,
) -> Check {
    let Some(from_tag) = from_tag.filter(|tag| valid_previous_tag(candidate, Some(tag))) else {
        return Check::Invalid;
    };
    let cache = root.join(".resume-cache");
    let archive_name = format!("ai-cockpit-{from_tag}-{}.tar.gz", candidate.target);
    let archive = cache.join(format!("from-{archive_name}"));
    let manifest = cache.join("from-release-manifest.json");
    let sums = cache.join("from-SHA256SUMS");
    if !regular_cache(&cache, [&archive, &manifest, &sums]) {
        return Check::Incomplete;
    }
    let checks = (|| -> Result<bool> {
        let previous = read_regular_json(&manifest)?;
        if previous["tag"] != from_tag || previous["version"].as_str() != from_tag.strip_prefix('v')
        {
            return Ok(false);
        }
        let artifact = unique_artifact(&previous, &candidate.target)
            .context("previous Release target is missing from the cached manifest")?;
        let digest = artifact["archive"]["sha256"]
            .as_str()
            .filter(|digest| lowercase_hex(digest, 64))
            .context("previous Release archive digest is malformed")?;
        let identity = read_regular_json(&root.join("phase-identity.json"))?;
        let stored_manifest_digest = identity["previous"]["manifestDigest"]
            .as_str()
            .context("previous Release manifest digest is missing")?;
        let manifest_digest = stored_manifest_digest
            .strip_prefix("sha256:")
            .unwrap_or(stored_manifest_digest);
        Ok(file_sha256(&archive)? == digest
            && matches_checksum(&sums, &archive_name, digest)?
            && file_sha256(&manifest)? == manifest_digest
            && identity["previous"]["tag"] == from_tag
            && identity["previous"]["assets"][&archive_name] == digest)
    })();
    valid_check(checks)
}

pub(crate) fn valid_not_applicable(root: &Path, candidate: &Candidate) -> bool {
    read_regular_json(&root.join("acceptance.json")).is_ok_and(|acceptance| {
        acceptance_identity_matches(&acceptance, candidate)
            && acceptance["adopterAcceptance"] == "not_applicable"
            && acceptance["fromTag"].is_null()
            && acceptance["toTag"] == candidate.tag
    })
}

pub(crate) fn valid_previous_tag(candidate: &Candidate, from_tag: Option<&str>) -> bool {
    from_tag.is_some_and(|tag| valid_tag(tag) && tag != candidate.tag)
}

pub(crate) fn valid_tag(tag: &str) -> bool {
    tag.strip_prefix('v').is_some_and(valid_version)
}

fn valid_version(version: &str) -> bool {
    let components = version.split('.');
    components.clone().count() == 3
        && components.into_iter().all(|component| {
            !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn lowercase_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn prefixed_digest(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|value| lowercase_hex(value, 64))
}

fn unique_artifact<'a>(manifest: &'a Value, target: &str) -> Option<&'a Value> {
    let mut matching = manifest["artifacts"]
        .as_array()?
        .iter()
        .filter(|entry| entry["target"] == target);
    let artifact = matching.next()?;
    matching.next().is_none().then_some(artifact)
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn regular_cache(cache: &Path, files: [&Path; 3]) -> bool {
    fs::symlink_metadata(cache).is_ok_and(|metadata| metadata.is_dir())
        && files.into_iter().all(regular)
}

pub(crate) fn read_regular_json(path: &Path) -> Result<Value> {
    if !regular(path) {
        bail!(
            "{} is missing, symlinked, or not a regular file",
            path.display()
        );
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub(crate) fn file_sha256(path: &Path) -> Result<String> {
    if !regular(path) {
        bail!(
            "{} is missing, symlinked, or not a regular file",
            path.display()
        );
    }
    Ok(sha256_file(path)?)
}

fn matches_checksum(path: &Path, name: &str, expected: &str) -> Result<bool> {
    let mut found = false;
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        let mut fields = line.split_ascii_whitespace();
        let digest = fields.next();
        if fields.next() == Some(name) {
            if found || digest != Some(expected) {
                return Ok(false);
            }
            found = true;
        }
    }
    Ok(found)
}

fn files_equal(left: &Path, right: &Path) -> Result<bool> {
    let mut left = BufReader::new(File::open(left)?);
    let mut right = BufReader::new(File::open(right)?);
    loop {
        let a = left.fill_buf()?;
        let b = right.fill_buf()?;
        if a.is_empty() || b.is_empty() {
            return Ok(a.is_empty() && b.is_empty());
        }
        let length = a.len().min(b.len());
        if a[..length] != b[..length] {
            return Ok(false);
        }
        left.consume(length);
        right.consume(length);
    }
}

fn acceptance_identity_matches(acceptance: &Value, candidate: &Candidate) -> bool {
    acceptance["schemaVersion"] == 1
        && acceptance["releasePublished"] == false
        && acceptance["stagedCandidate"] == true
        && acceptance["target"] == candidate.target
}

fn valid_check(result: Result<bool>) -> Check {
    if matches!(result, Ok(true)) {
        Check::Ready
    } else {
        Check::Invalid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn candidate_files(root: &Path, target: &str, schema: u64) -> (String, String) {
        let archive = format!("ai-cockpit-v1.2.3-{target}.tar.gz");
        let source = "a".repeat(40);
        fs::write(root.join(&archive), b"synthetic candidate bytes").unwrap();
        let digest = file_sha256(&root.join(&archive)).unwrap();
        fs::write(root.join("SHA256SUMS"), format!("{digest}  {archive}\n")).unwrap();
        let manifest = json!({
            "schemaVersion": schema,
            "tag": "v1.2.3",
            "version": "1.2.3",
            "commit": source,
            "artifacts": [{"target": target, "archive": {"filename": archive, "sha256": digest}}],
        });
        fs::write(root.join("release-manifest.json"), manifest.to_string()).unwrap();
        (archive, source)
    }

    #[test]
    fn candidate_requires_current_source_archive_sums_and_scoped_macos_schema() {
        for target in [INTEL_TARGET, APPLE_SILICON_TARGET] {
            let root = tempfile::tempdir().unwrap();
            let (archive, source) = candidate_files(root.path(), target, 2);
            assert!(Candidate::load(root.path(), target, &source, Some("v1.2.3")).is_err());
            candidate_files(root.path(), target, 3);
            assert!(Candidate::load(root.path(), target, &"b".repeat(40), None).is_err());
            assert!(Candidate::load(root.path(), target, &source, Some("v1.2.4")).is_err());
            assert!(Candidate::load(root.path(), target, &source, Some("v1.2.3")).is_ok());
            fs::write(root.path().join(&archive), b"changed").unwrap();
            assert!(Candidate::load(root.path(), target, &source, None).is_err());
            candidate_files(root.path(), target, 3);
            fs::write(root.path().join("SHA256SUMS"), "").unwrap();
            assert!(Candidate::load(root.path(), target, &source, None).is_err());
        }
    }

    #[test]
    fn candidate_cache_distinguishes_missing_files_from_mismatched_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let source_root = directory.path().join("candidate");
        let output = directory.path().join("output");
        let cache = output.join(".resume-cache");
        fs::create_dir(&source_root).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let (archive, revision) = candidate_files(&source_root, LINUX_TARGET, 2);
        let candidate = Candidate::load(&source_root, LINUX_TARGET, &revision, None).unwrap();
        assert_eq!(
            validate_candidate_cache(Stage::Upgrade, &output, &candidate),
            Check::Incomplete
        );
        for file in [&archive, "release-manifest.json", "SHA256SUMS"] {
            fs::copy(source_root.join(file), cache.join(format!("to-{file}"))).unwrap();
        }
        assert_eq!(
            validate_candidate_cache(Stage::Upgrade, &output, &candidate),
            Check::Ready
        );
        let original = fs::read(cache.join("to-SHA256SUMS")).unwrap();
        fs::write(
            cache.join("to-SHA256SUMS"),
            [original, b"\n".to_vec()].concat(),
        )
        .unwrap();
        assert_eq!(
            validate_candidate_cache(Stage::Upgrade, &output, &candidate),
            Check::Invalid
        );
        assert_eq!(
            validate_candidate_cache(Stage::Acceptance, &output, &candidate),
            Check::Incomplete
        );
    }
}
