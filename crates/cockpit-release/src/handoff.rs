use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

use crate::{
    acceptance::{AcceptanceScope, PhaseStatus, ReleaseIdentity, ReleasePhase},
    error::ReleaseError,
    formula::github_repository_owner,
    resume::PhaseReceiptStore,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Issuer {
    pub repository: String,
    #[serde(rename = "workflowRef")]
    pub workflow_ref: String,
    pub run_id: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub repository: String,
    #[serde(rename = "baseRef")]
    pub base_ref: String,
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseBinding {
    pub tag: String,
    pub commit: String,
    #[serde(rename = "providerReleaseId")]
    pub provider_release_id: u64,
    #[serde(rename = "manifestSha256")]
    pub manifest_sha256: String,
    #[serde(rename = "formulaSha256")]
    pub formula_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HandoffDocument {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "requestId")]
    pub request_id: String,
    pub issuer: Issuer,
    pub destination: Destination,
    pub release: ReleaseBinding,
    #[serde(rename = "authorizedAction")]
    pub authorized_action: String,
    #[serde(rename = "issuedAt")]
    pub issued_at: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}

#[derive(Serialize)]
struct HandoffWithoutRequestId<'a> {
    #[serde(rename = "schemaVersion")]
    schema_version: u32,
    issuer: &'a Issuer,
    destination: &'a Destination,
    release: &'a ReleaseBinding,
    #[serde(rename = "authorizedAction")]
    authorized_action: &'a str,
    #[serde(rename = "issuedAt")]
    issued_at: &'a str,
    #[serde(rename = "expiresAt")]
    expires_at: &'a str,
}

pub fn formula_tap_for_release(repository: &str) -> Result<String, ReleaseError> {
    let owner = github_repository_owner(repository)
        .ok_or_else(|| ReleaseError::Invalid("invalid handoff release repository".into()))?;
    Ok(format!("{owner}/homebrew-tap"))
}

impl HandoffDocument {
    pub fn new(
        issuer: Issuer,
        destination: Destination,
        release: ReleaseBinding,
        authorized_action: String,
        issued_at: DateTime<Utc>,
        expires_at: DateTime<Utc>,
    ) -> Result<Self, ReleaseError> {
        let issued_at = format_timestamp(issued_at);
        let expires_at = format_timestamp(expires_at);
        let document = Self {
            schema_version: 1,
            request_id: String::new(),
            issuer,
            destination,
            release,
            authorized_action,
            issued_at,
            expires_at,
        };
        document.validate_static()?;
        validate_window(&document.issued_at, &document.expires_at)?;
        let request_id = document.recompute_request_id()?;
        Ok(Self {
            request_id,
            ..document
        })
    }

    pub fn parse_str(input: &str) -> Result<Self, ReleaseError> {
        let document: Self = serde_json::from_str(input)?;
        document.validate_static()?;
        validate_window(&document.issued_at, &document.expires_at)?;
        if document.request_id != document.recompute_request_id()? {
            return Err(ReleaseError::Invalid(
                "handoff request identity mismatch".into(),
            ));
        }
        Ok(document)
    }

    pub fn recompute_request_id(&self) -> Result<String, ReleaseError> {
        let canonical = HandoffWithoutRequestId {
            schema_version: self.schema_version,
            issuer: &self.issuer,
            destination: &self.destination,
            release: &self.release,
            authorized_action: &self.authorized_action,
            issued_at: &self.issued_at,
            expires_at: &self.expires_at,
        };
        let bytes = serde_json::to_vec(&canonical)?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ReleaseError> {
        let mut bytes = serde_json::to_vec(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn validate(&self, repository: &str, now: DateTime<Utc>) -> Result<(), ReleaseError> {
        self.validate_static()?;
        if self.issuer.repository != repository {
            return Err(ReleaseError::Invalid(
                "handoff issuer does not match the selected release repository".into(),
            ));
        }
        if self.request_id != self.recompute_request_id()? {
            return Err(ReleaseError::Invalid(
                "handoff request identity mismatch".into(),
            ));
        }
        let issued = parse_timestamp(&self.issued_at)?;
        let expires = parse_timestamp(&self.expires_at)?;
        validate_window(&self.issued_at, &self.expires_at)?;
        if now < issued - chrono::Duration::minutes(5) {
            return Err(ReleaseError::Invalid(
                "handoff issuance is outside clock skew".into(),
            ));
        }
        if now > expires + chrono::Duration::minutes(5) {
            return Err(ReleaseError::Invalid("handoff is expired".into()));
        }
        Ok(())
    }

    fn validate_static(&self) -> Result<(), ReleaseError> {
        if self.schema_version != 1 {
            return Err(ReleaseError::Invalid("unsupported handoff schema".into()));
        }
        let expected_destination = formula_tap_for_release(&self.issuer.repository)?;
        let workflow_prefix = format!("{}/.github/workflows/release.yml@", self.issuer.repository);
        if !self
            .issuer
            .workflow_ref
            .strip_prefix(&workflow_prefix)
            .is_some_and(is_commit)
        {
            return Err(ReleaseError::Invalid(
                "invalid handoff issuer identity".into(),
            ));
        }
        if self.destination.repository != expected_destination
            || self.destination.base_ref != "main"
            || self.destination.path != "Formula/ai-cockpit.rb"
        {
            return Err(ReleaseError::Invalid("invalid handoff destination".into()));
        }
        if self.authorized_action != "open_pull_request" {
            return Err(ReleaseError::Invalid(
                "unsupported handoff authorized action".into(),
            ));
        }
        let version = self
            .release
            .tag
            .strip_prefix('v')
            .and_then(|value| semver::Version::parse(value).ok())
            .ok_or_else(|| ReleaseError::Invalid("invalid handoff release tag".into()))?;
        if format!("v{version}") != self.release.tag
            || !is_commit(&self.release.commit)
            || self.release.provider_release_id == 0
        {
            return Err(ReleaseError::Invalid(
                "invalid handoff release identity".into(),
            ));
        }
        validate_digest(&self.release.manifest_sha256, "manifest")?;
        validate_digest(&self.release.formula_sha256, "Formula")?;
        parse_timestamp(&self.issued_at)?;
        parse_timestamp(&self.expires_at)?;
        Ok(())
    }
}

fn format_timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn parse_timestamp(value: &str) -> Result<DateTime<Utc>, ReleaseError> {
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|error| ReleaseError::Invalid(format!("invalid RFC3339 timestamp: {error}")))?
        .with_timezone(&Utc);
    if format_timestamp(parsed) != value {
        return Err(ReleaseError::Invalid(
            "handoff timestamps must use UTC RFC3339 seconds".into(),
        ));
    }
    Ok(parsed)
}

fn validate_window(issued_at: &str, expires_at: &str) -> Result<(), ReleaseError> {
    let issued = parse_timestamp(issued_at)?;
    let expires = parse_timestamp(expires_at)?;
    if expires <= issued {
        return Err(ReleaseError::Invalid(
            "handoff expiry must follow issuance".into(),
        ));
    }
    if expires - issued > chrono::Duration::hours(24) {
        return Err(ReleaseError::Invalid(
            "handoff expiry cannot exceed 24 hours".into(),
        ));
    }
    Ok(())
}

fn is_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn validate_digest(value: &str, name: &str) -> Result<(), ReleaseError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(ReleaseError::Invalid(format!("invalid {name} digest")));
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedReleaseHandoff {
    schema_version: u32,
    kind: &'static str,
    provider_release_id: u64,
    tag: String,
    commit: String,
    target: String,
    files: std::collections::BTreeMap<String, crate::manifest::FileRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedReleaseCloseBinding {
    schema_version: u32,
    kind: &'static str,
    handoff_sha256: String,
    provider_release_id: u64,
    tag: String,
    commit: String,
    target: String,
}

impl SelectedReleaseHandoff {
    pub fn from_verified(release: &crate::provider::VerifiedSelectedRelease) -> Self {
        Self {
            schema_version: 1,
            kind: "selected_release_handoff",
            provider_release_id: release.provider_release_id,
            tag: release.tag.clone(),
            commit: release.commit.clone(),
            target: release.target.clone(),
            files: release.files.clone(),
        }
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ReleaseError> {
        let mut bytes = serde_json::to_vec(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn bind_close(
        handoff_bytes: &[u8],
        verified: &crate::provider::VerifiedSelectedRelease,
    ) -> Result<SelectedReleaseCloseBinding, ReleaseError> {
        let expected = Self::from_verified(verified);
        if handoff_bytes != expected.canonical_bytes()? {
            return Err(ReleaseError::Invalid(
                "selected release handoff does not match the verified provider identity and assets"
                    .into(),
            ));
        }
        Ok(SelectedReleaseCloseBinding {
            schema_version: 1,
            kind: "selected_release_close_binding",
            handoff_sha256: hex::encode(Sha256::digest(handoff_bytes)),
            provider_release_id: expected.provider_release_id,
            tag: expected.tag,
            commit: expected.commit,
            target: expected.target,
        })
    }
}

impl SelectedReleaseHandoff {
    pub fn validate_public_close_inputs(
        &self,
        repository: &str,
        source_repository_id: &str,
        verified_dist: &Path,
        install: &Path,
        upgrade: &Path,
        from_tag: &str,
    ) -> Result<(), ReleaseError> {
        let Some(repository_digest) = source_repository_id.strip_prefix("sha256:") else {
            return Err(ReleaseError::Invalid(
                "invalid source repository identity".into(),
            ));
        };
        validate_digest(repository_digest, "source repository")?;
        let runtime_digest = self.verified_runtime_digest(verified_dist)?;
        let manifest_path = verified_dist.join("release-manifest.json");
        let manifest_bytes = read_public_receipt(&manifest_path)?;
        let manifest_digest = hex::encode(Sha256::digest(&manifest_bytes));
        if self
            .files
            .get("release-manifest.json")
            .is_none_or(|file| file.sha256 != manifest_digest)
        {
            return Err(ReleaseError::Invalid(
                "selected manifest digest changed".into(),
            ));
        }
        let manifest = crate::manifest::ReleaseManifest::parse_str(
            std::str::from_utf8(&manifest_bytes).map_err(|error| {
                ReleaseError::Invalid(format!("selected manifest is not UTF-8: {error}"))
            })?,
        )?;
        for (artifact_root, predecessor) in [(install, None), (upgrade, Some(from_tag))] {
            let evidence: PhaseReceiptStore = serde_json::from_slice(&read_public_receipt(
                &artifact_root.join("phase-receipts.json"),
            )?)?;
            let identity = &evidence.identity;
            if identity.source.repository != source_repository_id
                || identity.source.cargo_lock_digest
                    != format!("sha256:{}", manifest.cargo_lock_sha256)
                || identity.runtime.digest != runtime_digest
                || identity
                    .previous
                    .as_ref()
                    .map(|previous| previous.tag.as_str())
                    != predecessor
                || predecessor.is_some_and(|tag| tag.is_empty() || tag == self.tag)
            {
                return Err(ReleaseError::Invalid(
                    "public acceptance evidence does not bind the selected Runtime or predecessor"
                        .into(),
                ));
            }
            self.validate_public_acceptance(repository, identity, artifact_root)?;
        }
        Ok(())
    }

    pub fn verified_runtime_digest(&self, verified_dist: &Path) -> Result<String, ReleaseError> {
        let archive = self.selected_archive()?;
        let archive_path = verified_dist.join(&archive.filename);
        if crate::manifest::sha256_file(&archive_path)? != archive.sha256 {
            return Err(ReleaseError::Invalid(
                "selected archive digest changed".into(),
            ));
        }
        Ok(format!(
            "sha256:{}",
            crate::archive::archive_executable_sha256(
                &archive_path,
                crate::archive::ArchiveTarget::from_rust_target(&self.target)?,
            )?
        ))
    }

    fn selected_archive(&self) -> Result<&crate::manifest::FileRecord, ReleaseError> {
        self.files
            .values()
            .find(|file| file.filename.ends_with(".tar.gz") || file.filename.ends_with(".zip"))
            .ok_or_else(|| ReleaseError::Invalid("selected release handoff has no archive".into()))
    }

    pub fn validate_public_acceptance(
        &self,
        published_repository: &str,
        identity: &ReleaseIdentity,
        artifact_root: &Path,
    ) -> Result<(), ReleaseError> {
        let archive = self.selected_archive()?;
        let manifest = self.files.get("release-manifest.json").ok_or_else(|| {
            ReleaseError::Invalid("selected release handoff has no manifest".into())
        })?;
        let handoff_digest = format!(
            "sha256:{}",
            hex::encode(Sha256::digest(self.canonical_bytes()?))
        );
        let assets = BTreeMap::from([
            (archive.filename.clone(), archive.sha256.clone()),
            ("selected-release-handoff.json".to_owned(), handoff_digest),
        ]);
        if identity.target != self.target
            || identity.source.commit != self.commit
            || identity.candidate.tag != self.tag
            || format!("v{}", identity.candidate.version) != self.tag
            || identity.candidate.manifest_digest != format!("sha256:{}", manifest.sha256)
            || identity.candidate.assets != assets
            || identity.runtime.version != identity.candidate.version
        {
            return Err(ReleaseError::Invalid(
                "public acceptance identity does not bind the exact selected publication".into(),
            ));
        }

        let receipt: serde_json::Value = serde_json::from_slice(&read_public_receipt(
            &artifact_root.join("acceptance.json"),
        )?)?;
        let (manifest_name, runtime_name) = match &identity.previous {
            Some(previous)
                if previous.tag != self.tag
                    && receipt["fromTag"] == previous.tag
                    && receipt["toTag"] == self.tag
                    && receipt["toRuntimeVersion"] == identity.runtime.version
                    && receipt["toRuntimeDigest"] == identity.runtime.digest =>
            {
                ("to-release-manifest.json", "to-runtime.json")
            }
            None if receipt["tag"] == self.tag
                && receipt["runtimeVersion"] == identity.runtime.version
                && receipt["runtimeDigest"] == identity.runtime.digest =>
            {
                ("release-manifest.json", "runtime.json")
            }
            _ => {
                return Err(ReleaseError::Invalid(
                    "public acceptance receipt does not match the selected release and predecessor"
                        .into(),
                ));
            }
        };
        if published_repository.is_empty()
            || receipt["schemaVersion"] != 1
            || receipt["repository"] != published_repository
            || receipt["sourceRepositoryId"] != identity.source.repository
            || receipt["target"] != self.target
            || receipt["releasePublished"] != true
            || receipt["stagedCandidate"] != false
            || receipt["adopterAcceptance"] != "passed"
            || receipt["cleanupState"] != "passed"
            || receipt["closeDecision"]["validated"] != true
        {
            return Err(ReleaseError::Invalid(
                "receipt is not a successful public acceptance for the selected release".into(),
            ));
        }
        let phases_path = artifact_root.join("phase-receipts.json");
        let phases: PhaseReceiptStore =
            serde_json::from_slice(&read_public_receipt(&phases_path)?)?;
        for result in phases.results.iter().chain(&phases.history) {
            if let Some(evidence) = &result.evidence {
                let path = Path::new(&evidence.path);
                if !path.is_absolute()
                    && path.file_name().is_none_or(|name| name != path.as_os_str())
                {
                    return Err(ReleaseError::Invalid(
                        "public acceptance evidence path is not local to its artifact".into(),
                    ));
                }
            }
        }
        phases
            .validate_binding_at(identity, Some(artifact_root))
            .map_err(|error| {
                ReleaseError::Invalid(format!("invalid public phase receipts: {error}"))
            })?;
        for (phase, expected_name) in AcceptanceScope::Public.phases().iter().zip([
            manifest_name,
            "source-verification.json",
            runtime_name,
            "isolation.json",
            "cleanup.json",
        ]) {
            let result = phases.results.iter().find(|result| result.phase == *phase);
            if !result.is_some_and(|result| {
                result.status == PhaseStatus::Succeeded
                    && result.evidence.as_ref().is_some_and(|evidence| {
                        Path::new(&evidence.path)
                            .file_name()
                            .is_some_and(|name| name == expected_name)
                    })
            }) {
                return Err(ReleaseError::Invalid(format!(
                    "selected public acceptance has no successful {} phase with the required evidence",
                    phase.as_str()
                )));
            }
        }
        if phases
            .results
            .iter()
            .any(|result| result.phase == ReleasePhase::CandidateAcceptance)
        {
            return Err(ReleaseError::Invalid(
                "selected public acceptance must not contain a candidate phase".into(),
            ));
        }
        if format!(
            "sha256:{}",
            crate::manifest::sha256_file(&artifact_root.join(manifest_name))?
        ) != identity.candidate.manifest_digest
        {
            return Err(ReleaseError::Invalid(
                "public acceptance manifest does not match the selected release".into(),
            ));
        }
        let runtime: serde_json::Value =
            serde_json::from_slice(&read_public_receipt(&artifact_root.join(runtime_name))?)?;
        if runtime["schemaVersion"] != 1
            || runtime["tag"] != self.tag
            || runtime["target"] != self.target
            || runtime["version"] != identity.runtime.version
            || runtime["binaryDigest"] != identity.runtime.digest
            || runtime["archive"] != archive.filename
            || runtime["archiveDigest"] != format!("sha256:{}", archive.sha256)
            || runtime["releasePublished"] != true
            || runtime["stagedCandidate"] != false
        {
            return Err(ReleaseError::Invalid(
                "public runtime evidence does not match the selected release".into(),
            ));
        }
        Ok(())
    }
}

fn read_public_receipt(path: &Path) -> Result<Vec<u8>, ReleaseError> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(ReleaseError::Invalid(format!(
            "public acceptance artifact is not a regular file: {}",
            path.display()
        )));
    }
    Ok(fs::read(path)?)
}

impl SelectedReleaseCloseBinding {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ReleaseError> {
        let mut bytes = serde_json::to_vec(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

#[cfg(test)]
mod selected_release_tests {
    use super::*;
    use crate::{
        manifest::{ReleaseManifest, sha256_file, write_checksums},
        provider::verify_existing_selected_release,
    };
    use serde_json::{Value, json};
    use std::fs;

    #[test]
    fn selected_handoff_binds_exact_verified_no_formula_assets_and_close_scope() {
        const TARGET: &str = "x86_64-apple-darwin";
        const ARCHIVE: &str = "ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz";
        const SBOM: &str = "ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json";
        let fixture = tempfile::tempdir().unwrap();
        let dist = fixture.path().join("dist");
        fs::create_dir(&dist).unwrap();
        use crate::archive::{ArchiveTarget, PackageInput, package_archive};
        let executable = fixture.path().join("synthetic-executable");
        let license = fixture.path().join("synthetic-license");
        let readme = fixture.path().join("synthetic-readme");
        fs::write(&executable, b"synthetic executable bytes").unwrap();
        fs::write(&license, b"synthetic license").unwrap();
        fs::write(&readme, b"synthetic readme").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        }
        package_archive(
            &PackageInput {
                executable,
                license,
                readme,
                target: ArchiveTarget::from_rust_target(TARGET).unwrap(),
            },
            &dist.join(ARCHIVE),
        )
        .unwrap();
        fs::write(dist.join(SBOM), b"synthetic Intel SBOM").unwrap();
        let commit = "0".repeat(40);
        let manifest = ReleaseManifest::from_staged_dist_for_target(
            "0.1.0",
            "v0.1.0",
            &commit,
            &"1".repeat(64),
            &dist,
            TARGET,
        )
        .unwrap();
        let manifest_path = dist.join("release-manifest.json");
        let names = [SBOM, ARCHIVE, "release-manifest.json", "SHA256SUMS"];
        fs::write(&manifest_path, manifest.canonical_bytes().unwrap()).unwrap();
        write_checksums(&manifest, &dist).unwrap();
        let assets = names.map(|name| {
            let path = dist.join(name);
            json!({
                "name": name,
                "digest": format!("sha256:{}", sha256_file(&path).unwrap()),
                "size": fs::metadata(path).unwrap().len()
            })
        });
        let snapshot = fixture.path().join("synthetic-provider-record.json");
        let mut provider = json!({
            "id": 19, "tag_name": "v0.1.0", "draft": false, "prerelease": false, "assets": assets
        });
        let write_snapshot = |value: &Value| {
            fs::write(&snapshot, serde_json::to_vec(value).unwrap()).unwrap();
        };
        let verify = |target| {
            verify_existing_selected_release(&manifest_path, &dist, &snapshot, &commit, target)
        };
        write_snapshot(&provider);
        let verified = verify(TARGET).unwrap();
        assert!(verify("aarch64-apple-darwin").is_err());

        let handoff = SelectedReleaseHandoff::from_verified(&verified);
        let bytes = handoff.canonical_bytes().unwrap();
        assert!(HandoffDocument::parse_str(std::str::from_utf8(&bytes).unwrap()).is_err());
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wire["kind"], "selected_release_handoff");
        assert_eq!(wire["target"], TARGET);
        assert_eq!(wire["commit"], commit);
        assert_eq!(wire["providerReleaseId"], 19);
        assert!(wire.get("authorizedAction").is_none());
        assert!(wire.get("destination").is_none());
        assert_eq!(wire["files"].as_object().unwrap().len(), 4);
        for name in names {
            let path = dist.join(name);
            assert_eq!(wire["files"][name]["sha256"], sha256_file(&path).unwrap());
            assert_eq!(
                wire["files"][name]["bytes"],
                fs::metadata(path).unwrap().len()
            );
        }
        verify_selected_acceptance_artifacts(fixture.path(), &dist, &handoff, &manifest);
        let closed = SelectedReleaseHandoff::bind_close(&bytes, &verified).unwrap();
        let wire: Value = serde_json::from_slice(&closed.canonical_bytes().unwrap()).unwrap();
        assert_eq!(wire["kind"], "selected_release_close_binding");
        assert_eq!(wire["target"], TARGET);
        assert_eq!(wire["providerReleaseId"], 19);
        assert_eq!(wire["handoffSha256"], hex::encode(Sha256::digest(&bytes)));

        let mut altered = bytes.clone();
        altered.push(b' ');
        assert!(SelectedReleaseHandoff::bind_close(&altered, &verified).is_err());
        provider["id"] = json!(20);
        write_snapshot(&provider);
        assert!(SelectedReleaseHandoff::bind_close(&bytes, &verify(TARGET).unwrap()).is_err());
        provider["assets"][0]["digest"] = json!(format!("sha256:{}", "f".repeat(64)));
        write_snapshot(&provider);
        assert!(verify(TARGET).is_err());
    }
    fn verify_selected_acceptance_artifacts(
        root: &Path,
        dist: &Path,
        handoff: &SelectedReleaseHandoff,
        manifest: &ReleaseManifest,
    ) {
        use crate::acceptance::{
            ArtifactIdentity, IsolationRootPolicy, RuntimeIdentity, SourceIdentity,
        };

        let archive = &manifest.artifacts()[0].archive;
        let runtime_digest = handoff.verified_runtime_digest(dist).unwrap();
        let handoff_digest = format!(
            "sha256:{}",
            hex::encode(Sha256::digest(handoff.canonical_bytes().unwrap()))
        );
        let source_id = format!("sha256:{}", "3".repeat(64));
        for upgrade in [false, true] {
            let artifacts = root.join(if upgrade {
                "synthetic-upgrade"
            } else {
                "synthetic-install"
            });
            fs::create_dir(&artifacts).unwrap();
            let source = SourceIdentity {
                repository: source_id.clone(),
                commit: manifest.commit.clone(),
                cargo_lock_digest: format!("sha256:{}", manifest.cargo_lock_sha256),
            };
            let identity = ReleaseIdentity {
                source,
                candidate: ArtifactIdentity {
                    version: manifest.version.clone(),
                    tag: manifest.tag.clone(),
                    manifest_digest: format!(
                        "sha256:{}",
                        sha256_file(&dist.join("release-manifest.json")).unwrap()
                    ),
                    assets: BTreeMap::from([
                        (archive.filename.clone(), archive.sha256.clone()),
                        (
                            "selected-release-handoff.json".into(),
                            handoff_digest.clone(),
                        ),
                    ]),
                },
                previous: upgrade.then(|| ArtifactIdentity {
                    version: "0.0.9".into(),
                    tag: "v0.0.9".into(),
                    manifest_digest: format!("sha256:{}", "4".repeat(64)),
                    assets: BTreeMap::new(),
                }),
                runtime: RuntimeIdentity {
                    version: manifest.version.clone(),
                    digest: runtime_digest.clone(),
                },
                target: handoff.target.clone(),
                isolation: IsolationRootPolicy {
                    home: "/fixture/home".into(),
                    xdg_config_home: "/fixture/xdg".into(),
                    tmp: "/fixture/tmp".into(),
                    cargo_home: "/fixture/cargo".into(),
                },
            };
            let write = |name: &str, value: &Value| {
                fs::write(artifacts.join(name), serde_json::to_vec(value).unwrap()).unwrap();
            };
            let mut receipt = json!({
                "schemaVersion": 1, "repository": "example.invalid/fixture",
                "sourceRepositoryId": identity.source.repository,
                "target": handoff.target, "releasePublished": true, "stagedCandidate": false,
                "adopterAcceptance": "passed", "cleanupState": "passed",
                "closeDecision": {"validated": true}
            });
            let (manifest_name, runtime_name) = if upgrade {
                receipt["fromTag"] = json!("v0.0.9");
                receipt["toTag"] = json!(manifest.tag);
                receipt["toRuntimeVersion"] = json!(manifest.version);
                receipt["toRuntimeDigest"] = json!(runtime_digest);
                ("to-release-manifest.json", "to-runtime.json")
            } else {
                receipt["tag"] = json!(manifest.tag);
                receipt["runtimeVersion"] = json!(manifest.version);
                receipt["runtimeDigest"] = json!(runtime_digest);
                ("release-manifest.json", "runtime.json")
            };
            write("acceptance.json", &receipt);
            fs::copy(
                dist.join("release-manifest.json"),
                artifacts.join(manifest_name),
            )
            .unwrap();
            write(
                runtime_name,
                &json!({
                    "schemaVersion": 1, "tag": manifest.tag, "version": manifest.version,
                    "target": handoff.target, "archive": archive.filename,
                    "archiveDigest": format!("sha256:{}", archive.sha256), "binaryDigest": runtime_digest,
                    "releasePublished": true, "stagedCandidate": false
                }),
            );
            for name in ["source-verification.json", "isolation.json", "cleanup.json"] {
                write(name, &json!({"isolatedFixture": name}));
            }
            let mut phases = PhaseReceiptStore::empty(identity.clone());
            for (phase, name) in AcceptanceScope::Public.phases().iter().zip([
                manifest_name,
                "source-verification.json",
                runtime_name,
                "isolation.json",
                "cleanup.json",
            ]) {
                phases
                    .record_success(*phase, 1, name, &artifacts.join(name))
                    .unwrap();
            }
            let phase_path = artifacts.join("phase-receipts.json");
            phases.write_atomic(&phase_path).unwrap();

            let validate = |expected: &ReleaseIdentity| {
                handoff.validate_public_acceptance("example.invalid/fixture", expected, &artifacts)
            };
            assert!(validate(&identity).is_ok());
            let mut wrong_identity = identity.clone();
            wrong_identity.target = "aarch64-apple-darwin".into();
            assert!(validate(&wrong_identity).is_err());
            wrong_identity = identity.clone();
            wrong_identity
                .candidate
                .assets
                .remove("selected-release-handoff.json");
            assert!(validate(&wrong_identity).is_err());
            receipt["stagedCandidate"] = json!(true);
            write("acceptance.json", &receipt);
            assert!(validate(&identity).is_err());
            receipt["stagedCandidate"] = json!(false);
            write("acceptance.json", &receipt);
            let close = phases.results.pop().unwrap();
            phases.write_atomic(&phase_path).unwrap();
            assert!(validate(&identity).is_err());
            phases.results.push(close);
            phases.write_atomic(&phase_path).unwrap();
        }
        let install = root.join("synthetic-install");
        let upgrade = root.join("synthetic-upgrade");
        assert!(
            handoff
                .validate_public_close_inputs(
                    "example.invalid/fixture",
                    &source_id,
                    dist,
                    &install,
                    &upgrade,
                    "v0.0.9"
                )
                .is_ok()
        );
        assert!(
            handoff
                .validate_public_close_inputs(
                    "example.invalid/fixture",
                    &source_id,
                    dist,
                    &install,
                    &upgrade,
                    "v0.0.8"
                )
                .is_err()
        );
    }
}
