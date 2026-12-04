use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use clap::Args;
use cockpit_core::Digest;
use cockpit_protocol::{
    ReleasePlanEnvelope, ReleasePublishTarget, ReleaseStage,
    release_plan::{ScopedPublicationAttempt, ScopedPublicationAuthority},
};
use cockpit_release::{
    acceptance::{AcceptanceScope, ArtifactIdentity, PhaseStatus, ReleaseIdentity},
    archive::{ArchiveTarget, archive_executable_sha256},
    manifest::{FileRecord, ReleaseManifest, sha256_file},
    provider::verify_published_release_files,
    resume::PhaseReceiptStore,
};
use serde_json::{Value, json};

const INTEL_TARGET: &str = "x86_64-apple-darwin";
const APPLE_SILICON_TARGET: &str = "aarch64-apple-darwin";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    dist: PathBuf,
    #[arg(long)]
    release_plan: PathBuf,
    #[arg(long)]
    plan_digest: String,
    #[arg(long)]
    source_commit: String,
    #[arg(long)]
    source_repository_id: String,
    #[arg(long)]
    workflow_head: String,
    #[arg(long)]
    run_id: u64,
    #[arg(long)]
    run_attempt: u64,
    #[arg(long)]
    install: PathBuf,
    #[arg(long)]
    upgrade: PathBuf,
    #[arg(long)]
    from_tag: String,
    #[arg(long)]
    previous_release_json: PathBuf,
}

pub(crate) fn validate(inputs: &Inputs) -> Result<()> {
    validate_target(inputs, INTEL_TARGET).map(|_| ())
}

pub(crate) fn validate_apple_silicon_delivery(inputs: &Inputs) -> Result<()> {
    validate_target(inputs, APPLE_SILICON_TARGET).map(|_| ())
}

pub struct AppleSiliconPublicationHost<'a> {
    pub attempt: ScopedPublicationAttempt,
    pub authority: &'a dyn ScopedPublicationAuthority,
    pub artifacts: VerifiedAppleSiliconArtifacts<'a>,
    pub publisher: Option<&'a dyn AppleSiliconPublicationExecution>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VerifiedAppleSiliconArtifacts<'a> {
    pub candidate_manifest: &'a str,
    pub candidate_checksums: &'a str,
    pub install_checksums: &'a str,
    pub upgrade_checksums: &'a str,
    pub predecessor_release: &'a str,
}

pub(crate) fn validate_apple_silicon_publication(
    inputs: &Inputs,
    host: Option<&AppleSiliconPublicationHost<'_>>,
) -> Result<()> {
    validated_apple_silicon_publication(inputs, host).map(|_| ())
}

fn validated_apple_silicon_publication(
    inputs: &Inputs,
    host: Option<&AppleSiliconPublicationHost<'_>>,
) -> Result<ReleasePlanEnvelope> {
    let host = host.ok_or(
        "no independently verified Apple Silicon publication host; keep the release as a staged candidate",
    )?;
    if NonZeroU64::new(inputs.run_id) != Some(host.attempt.run_id)
        || NonZeroU64::new(inputs.run_attempt) != Some(host.attempt.run_attempt)
    {
        return Err(
            "Apple Silicon publication requires the trusted host's exact current attempt".into(),
        );
    }

    let require_bound_artifacts = || -> Result<()> {
        let current = VerifiedAppleSiliconArtifacts {
            candidate_manifest: &digest(&inputs.dist.join("release-manifest.json"))?,
            candidate_checksums: &digest(&inputs.dist.join("SHA256SUMS"))?,
            install_checksums: &digest(&inputs.install.join("SHA256SUMS"))?,
            upgrade_checksums: &digest(&inputs.upgrade.join("SHA256SUMS"))?,
            predecessor_release: &digest(&inputs.previous_release_json)?,
        };
        if current != host.artifacts {
            return Err("Apple Silicon publication artifacts do not match the trusted host".into());
        }
        Ok(())
    };
    require_bound_artifacts()?;
    let plan = validate_target(inputs, APPLE_SILICON_TARGET)?;
    plan.bind_scoped_publication_authorization(host.attempt, Some(host.authority))?;
    require_bound_artifacts()?;
    Ok(plan)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopedReleaseCreate<'a> {
    pub repository: &'a str,
    pub tag: &'a str,
    pub source_commit: &'a str,
    pub target: &'a str,
    pub files: &'a BTreeMap<String, FileRecord>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleSiliconCreateScope<'a> {
    pub release: ScopedReleaseCreate<'a>,
    pub plan_digest: &'a Digest,
    pub repository_id: &'a str,
    pub workflow_head: &'a str,
    pub predecessor_tag: &'a str,
    pub run_id: NonZeroU64,
    pub run_attempt: NonZeroU64,
    pub install_checksums: &'a str,
    pub upgrade_checksums: &'a str,
    pub predecessor_release: &'a str,
}

impl AppleSiliconCreateScope<'_> {
    pub fn digest(&self) -> Result<Digest> {
        Ok(cockpit_protocol::digest_json(&(
            "ai-cockpit/scoped-release-create/v1",
            self,
        ))?)
    }
}

pub struct VerifiedAppleSiliconCreateGrant {
    pub scope_digest: Digest,
    pub approval_id: String,
    pub source_event_id: String,
    pub issued_at_millis: u64,
    pub expires_at_millis: u64,
}

impl VerifiedAppleSiliconCreateGrant {
    fn matches(&self, digest: &Digest) -> bool {
        self.scope_digest == *digest
            && [&self.approval_id, &self.source_event_id]
                .into_iter()
                .all(|id| !id.trim().is_empty() && id.len() <= 1024)
            && current_millis()
                .is_some_and(|now| self.issued_at_millis <= now && now < self.expires_at_millis)
    }
}

fn current_millis() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()
}

pub struct VerifiedNewAppleSiliconRelease {
    pub scope_digest: Digest,
    pub tag_commit: String,
}

pub trait AppleSiliconPublicationExecution {
    fn repository(&self) -> &str;

    fn verified_new_destination(
        &self,
        scope: &AppleSiliconCreateScope<'_>,
    ) -> Option<VerifiedNewAppleSiliconRelease>;

    fn verified_create_grant(
        &self,
        scope: &AppleSiliconCreateScope<'_>,
    ) -> Option<VerifiedAppleSiliconCreateGrant>;

    fn consume_create_grant_once(
        &self,
        scope: &AppleSiliconCreateScope<'_>,
        grant: &VerifiedAppleSiliconCreateGrant,
    ) -> bool;

    fn create_release(&self, args: &[OsString]) -> Result<()>;
}

pub(crate) fn publish_apple_silicon(
    inputs: &Inputs,
    host: Option<&AppleSiliconPublicationHost<'_>>,
) -> Result<Value> {
    let host = host.ok_or("no independently verified Apple Silicon publication host")?;
    let publisher = host
        .publisher
        .ok_or("no independently authorized Apple Silicon publisher")?;
    let plan = validated_apple_silicon_publication(inputs, Some(host))?;
    let request = &plan.plan.request;
    let tag = request
        .tag
        .as_deref()
        .ok_or("missing selected release tag")?;
    let bundle = snapshot_release_bundle(
        &inputs.dist,
        tag,
        &request.source_revision,
        APPLE_SILICON_TARGET,
        host.artifacts.candidate_manifest,
        host.artifacts.candidate_checksums,
    )?;
    let scope = AppleSiliconCreateScope {
        release: bundle.destination(
            publisher.repository(),
            &request.source_revision,
            tag,
            APPLE_SILICON_TARGET,
        )?,
        plan_digest: &plan.plan_digest,
        repository_id: &request.repository_id,
        workflow_head: &request.head_revision,
        predecessor_tag: &inputs.from_tag,
        run_id: host.attempt.run_id,
        run_attempt: host.attempt.run_attempt,
        install_checksums: host.artifacts.install_checksums,
        upgrade_checksums: host.artifacts.upgrade_checksums,
        predecessor_release: host.artifacts.predecessor_release,
    };
    let digest = scope.digest()?;
    let require_new_destination = || {
        publisher.verified_new_destination(&scope)
            .filter(|destination| {
                destination.scope_digest == digest
                    && destination.tag_commit == scope.release.source_commit
            })
            .ok_or("Apple Silicon requires an independently verified new Release at the exact tag commit")
    };
    require_new_destination()?;
    let grant = publisher
        .verified_create_grant(&scope)
        .filter(|grant| grant.matches(&digest))
        .ok_or(
            "Apple Silicon create grant is missing, expired or bound to a different publication",
        )?;
    if !publisher.consume_create_grant_once(&scope, &grant) {
        return Err("Apple Silicon create grant could not be consumed for this attempt".into());
    }
    require_new_destination()?;
    if !grant.matches(&digest) || publisher.repository() != scope.release.repository {
        return Err("Apple Silicon create grant is no longer current".into());
    }
    bundle.create(&scope.release, |args| publisher.create_release(args))?;
    Ok(json!({
        "schemaVersion": 1,
        "kind": "scoped_release_create_handoff",
        "scope": scope,
        "scopeDigest": digest,
        "approvalId": grant.approval_id,
        "sourceEventId": grant.source_event_id,
    }))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IntelCreatePreflight {
    #[serde(rename = "latest")]
    _latest: NonZeroU64,
    repository: String,
    tag: String,
    commit: String,
    manifest_sha256: String,
    checksums_sha256: String,
}

pub(crate) fn create_staged_intel_release(
    dist: &Path,
    preflight: &Path,
    repository: &str,
) -> Result<()> {
    create_intel_from_preflight(dist, preflight, repository, |args| {
        let status = std::process::Command::new("gh").args(args).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("scoped release create failed: {status}").into())
        }
    })
}

fn create_intel_from_preflight(
    dist: &Path,
    preflight: &Path,
    repository: &str,
    create: impl FnOnce(&[OsString]) -> Result<()>,
) -> Result<()> {
    let preflight: IntelCreatePreflight = read_typed(preflight)?;
    if preflight.repository != repository {
        return Err("Intel publication preflight belongs to a different repository".into());
    }
    let bundle = snapshot_release_bundle(
        dist,
        &preflight.tag,
        &preflight.commit,
        INTEL_TARGET,
        &preflight.manifest_sha256,
        &preflight.checksums_sha256,
    )?;
    let destination =
        bundle.destination(repository, &preflight.commit, &preflight.tag, INTEL_TARGET)?;
    bundle.create(&destination, create)
}

struct ScopedReleaseBundle {
    directory: tempfile::TempDir,
    files: BTreeMap<String, FileRecord>,
}

impl ScopedReleaseBundle {
    fn destination<'a>(
        &'a self,
        repository: &'a str,
        source_commit: &'a str,
        tag: &'a str,
        target: &'a str,
    ) -> Result<ScopedReleaseCreate<'a>> {
        let valid_piece = |piece: &str| {
            piece
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                && piece
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        };
        if !repository
            .split_once('/')
            .is_some_and(|(owner, name)| valid_piece(owner) && valid_piece(name))
        {
            return Err("invalid scoped publication repository".into());
        }
        Ok(ScopedReleaseCreate {
            repository,
            source_commit,
            tag,
            target,
            files: &self.files,
        })
    }

    fn create(
        &self,
        destination: &ScopedReleaseCreate<'_>,
        run: impl FnOnce(&[OsString]) -> Result<()>,
    ) -> Result<()> {
        let mut args = [
            "release",
            "create",
            destination.tag,
            "--repo",
            destination.repository,
            "--verify-tag",
            "--latest=false",
            "--generate-notes",
        ]
        .map(OsString::from)
        .to_vec();
        for file in destination.files.values() {
            let path = self.directory.path().join(&file.filename);
            if file_record(&path, &file.filename)? != *file {
                return Err("sealed scoped publication bytes changed before create".into());
            }
            args.push(path.into_os_string());
        }
        run(&args)
    }
}

fn snapshot_release_bundle(
    dist: &Path,
    tag: &str,
    source_commit: &str,
    target: &str,
    manifest_digest: &str,
    checksums_digest: &str,
) -> Result<ScopedReleaseBundle> {
    let directory = tempfile::Builder::new()
        .prefix("scoped-release-")
        .tempdir()?;
    let copy = |name: &str| -> Result<()> {
        let from = dist.join(name);
        if !fs::symlink_metadata(&from)?.is_file() {
            return Err(format!("expected a regular scoped asset: {name}").into());
        }
        fs::copy(from, directory.path().join(name))?;
        Ok(())
    };
    for (name, expected) in [
        ("release-manifest.json", manifest_digest),
        ("SHA256SUMS", checksums_digest),
    ] {
        copy(name)?;
        if digest(&directory.path().join(name))? != expected {
            return Err(
                format!("scoped publication asset {name} differs from accepted bytes").into(),
            );
        }
    }
    let manifest = read_manifest(&directory.path().join("release-manifest.json"))?;
    manifest.validate()?;
    let [artifact] = manifest.artifacts() else {
        return Err("scoped publication requires exactly one selected artifact".into());
    };
    if !manifest.is_selected_target()
        || artifact.target != target
        || manifest.tag != tag
        || manifest.commit != source_commit
    {
        return Err(
            "scoped publication bundle differs from the selected tag, source or target".into(),
        );
    }
    for file in [&artifact.archive, &artifact.sbom] {
        copy(&file.filename)?;
    }
    let mut files = manifest.validate_staged(directory.path())?.files;
    let sums = file_record(&directory.path().join("SHA256SUMS"), "SHA256SUMS")?;
    files.insert(sums.filename.clone(), sums);
    if files.len() != 4 {
        return Err("scoped publication would include assets outside the selected bundle".into());
    }
    Ok(ScopedReleaseBundle { directory, files })
}

fn validate_target(inputs: &Inputs, target: &str) -> Result<ReleasePlanEnvelope> {
    if !valid_digest(&inputs.plan_digest)
        || !valid_digest(&inputs.source_repository_id)
        || !lower_hex(&inputs.source_commit, 40)
        || !lower_hex(&inputs.workflow_head, 40)
        || inputs.run_id == 0
        || inputs.run_attempt == 0
    {
        return Err("invalid trusted scoped macOS staged evidence identity".into());
    }

    let envelope: ReleasePlanEnvelope = read_typed(&inputs.release_plan)?;
    envelope.verify()?;
    let request = &envelope.plan.request;
    if envelope.plan_digest.as_str() != inputs.plan_digest
        || request.repository_id != inputs.source_repository_id
        || request.source_revision != inputs.source_commit
        || request.head_revision != inputs.workflow_head
        || request.from_tag.as_deref() != Some(inputs.from_tag.as_str())
        || request.publish_target.map(ReleasePublishTarget::as_str) != Some(target)
        || request.publish_selected_platform != (target == INTEL_TARGET)
        || !envelope
            .plan
            .allowed_stages()
            .contains(&ReleaseStage::CandidateAcceptance)
    {
        return Err("ReleasePlan does not match the scoped macOS invocation".into());
    }

    let manifest_path = inputs.dist.join("release-manifest.json");
    let manifest = read_manifest(&manifest_path)?;
    manifest.validate_staged(&inputs.dist)?;
    let [artifact] = manifest.artifacts() else {
        return Err("candidate must have exactly one selected macOS asset".into());
    };
    if !manifest.is_selected_target()
        || artifact.target != target
        || manifest.commit != inputs.source_commit
        || request.tag.as_deref() != Some(manifest.tag.as_str())
        || request.version.as_deref() != Some(manifest.version.as_str())
        || inputs.from_tag == manifest.tag
    {
        return Err(
            "candidate manifest does not bind the selected macOS release source and target".into(),
        );
    }

    let candidate = ArtifactIdentity {
        version: manifest.version.clone(),
        tag: manifest.tag.clone(),
        manifest_digest: digest(&manifest_path)?,
        assets: BTreeMap::from([(
            artifact.archive.filename.clone(),
            artifact.archive.sha256.clone(),
        )]),
    };
    let runtime_digest = executable_digest(&inputs.dist.join(&artifact.archive.filename), target)?;
    crate::staged_acceptance_checksums::run(
        &inputs.install,
        crate::staged_acceptance_checksums::ChecksumMode::Verify,
    )?;
    crate::staged_acceptance_checksums::run(
        &inputs.upgrade,
        crate::staged_acceptance_checksums::ChecksumMode::Verify,
    )?;
    let previous = validate_previous(inputs, target)?;

    for (root, previous) in [(&inputs.install, None), (&inputs.upgrade, Some(&previous))] {
        let (stage, manifest_name, runtime_name) = if previous.is_some() {
            (
                "staged_adopter_upgrade_acceptance",
                "to-release-manifest.json",
                "to-runtime.json",
            )
        } else {
            (
                "staged_adopter_acceptance",
                "release-manifest.json",
                "runtime.json",
            )
        };
        let identity_path = root.join("phase-identity.json");
        let binding = read_json(&root.join("phase-binding.json"))?;
        if binding
            != json!({
                "schemaVersion":1,"kind":"staged_release_attempt_artifact","state":"ready",
                "reason":null,"run":{"id":inputs.run_id,"attempt":inputs.run_attempt},
                "stage":stage,"workflowHead":inputs.workflow_head,"planDigest":inputs.plan_digest,
                "releaseSourceRevision":inputs.source_commit,
                "candidate":{
                    "target":target,"tag":candidate.tag,"version":candidate.version,
                    "manifestSha256":candidate.manifest_digest,"archive":artifact.archive.filename,
                    "archiveSha256":format!("sha256:{}",artifact.archive.sha256)
                },
                "previousTag":previous.map(|item| &item.tag),
                "phaseIdentitySha256":digest(&identity_path)?
            })
        {
            return Err(format!(
                "{stage} seal does not match this run, plan, candidate or predecessor"
            )
            .into());
        }

        let identity: ReleaseIdentity = read_typed(&identity_path)?;
        if identity.target != target
            || identity.source.commit != inputs.source_commit
            || identity.source.repository != inputs.source_repository_id
            || identity.source.cargo_lock_digest != format!("sha256:{}", manifest.cargo_lock_sha256)
            || identity.candidate != candidate
            || identity.previous.as_ref() != previous
            || identity.runtime.digest != runtime_digest
            || identity.runtime.version != candidate.version
        {
            return Err(format!(
                "{stage} typed identity is not bound to the actual selected macOS archives"
            )
            .into());
        }
        if digest(&root.join(manifest_name))? != candidate.manifest_digest {
            return Err(format!("{stage} consumed a different candidate manifest").into());
        }
        validate_receipts(root, &identity, manifest_name, inputs.run_attempt)?;
        let runtime = read_json(&root.join(runtime_name))?;
        if runtime["schemaVersion"] != 1
            || runtime["target"] != target
            || runtime["tag"] != candidate.tag
            || runtime["version"] != candidate.version
            || runtime["binaryDigest"] != runtime_digest
            || runtime["archive"] != artifact.archive.filename
            || runtime["archiveDigest"] != format!("sha256:{}", artifact.archive.sha256)
            || runtime["releasePublished"] != false
            || runtime["stagedCandidate"] != true
        {
            return Err(format!(
                "{stage} runtime receipt does not match the staged selected macOS archive"
            )
            .into());
        }
    }
    Ok(envelope)
}

fn validate_previous(inputs: &Inputs, target: &str) -> Result<ArtifactIdentity> {
    let cache = inputs.upgrade.join(".resume-cache");
    let manifest_path = cache.join("from-release-manifest.json");
    let manifest = read_manifest(&manifest_path)?;
    if manifest.tag != inputs.from_tag {
        return Err("sealed predecessor manifest has a different tag".into());
    }
    let previous = manifest
        .artifacts()
        .iter()
        .find(|artifact| artifact.target == target)
        .ok_or("published predecessor has no selected macOS archive")?;
    let archive_path = cache.join(format!("from-{}", previous.archive.filename));
    let sums_path = cache.join("from-SHA256SUMS");
    let files = [
        file_record(&archive_path, &previous.archive.filename)?,
        file_record(&manifest_path, "release-manifest.json")?,
        file_record(&sums_path, "SHA256SUMS")?,
    ];
    if files[0] != previous.archive
        || digest(&inputs.upgrade.join("from-release-manifest.json"))?
            != format!("sha256:{}", files[1].sha256)
    {
        return Err(
            "sealed predecessor archive or manifest differs from the consumed release".into(),
        );
    }
    verify_published_release_files(&inputs.previous_release_json, &inputs.from_tag, &files)?;
    let sums = fs::read_to_string(&sums_path)?;
    let expected = format!("{}  {}", files[0].sha256, previous.archive.filename);
    let mut entries = sums
        .lines()
        .filter(|line| line.split_whitespace().nth(1) == Some(previous.archive.filename.as_str()));
    if entries.next() != Some(expected.as_str()) || entries.next().is_some() {
        return Err(
            "published predecessor checksums do not bind the selected macOS archive".into(),
        );
    }
    let runtime_digest = executable_digest(&archive_path, target)?;
    let runtime = read_json(&inputs.upgrade.join("from-runtime.json"))?;
    let acceptance = read_json(&inputs.upgrade.join("acceptance.json"))?;
    if runtime["schemaVersion"] != 1
        || runtime["tag"] != inputs.from_tag
        || runtime["target"] != target
        || runtime["version"] != manifest.version
        || runtime["binaryDigest"] != runtime_digest
        || runtime["archive"] != previous.archive.filename
        || runtime["archiveDigest"] != format!("sha256:{}", files[0].sha256)
        || runtime["releasePublished"] != true
        || runtime["stagedCandidate"] != false
        || acceptance["fromRuntimeDigest"] != runtime_digest
        || acceptance["fromRuntimeVersion"] != manifest.version
    {
        return Err(
            "predecessor Runtime evidence does not bind the published selected macOS archive"
                .into(),
        );
    }
    Ok(ArtifactIdentity {
        tag: manifest.tag.clone(),
        version: manifest.version.clone(),
        manifest_digest: format!("sha256:{}", files[1].sha256),
        assets: BTreeMap::from([(files[0].filename.clone(), files[0].sha256.clone())]),
    })
}

fn validate_receipts(
    root: &Path,
    identity: &ReleaseIdentity,
    manifest_name: &str,
    run_attempt: u64,
) -> Result<()> {
    let summary = read_json(&root.join("acceptance.json"))?;
    let tags_match = match &identity.previous {
        Some(previous) => {
            summary["fromTag"] == previous.tag
                && summary["toTag"] == identity.candidate.tag
                && summary["toRuntimeDigest"] == identity.runtime.digest
                && summary["toRuntimeVersion"] == identity.runtime.version
        }
        None => {
            summary["tag"] == identity.candidate.tag
                && summary["runtimeDigest"] == identity.runtime.digest
                && summary["runtimeVersion"] == identity.runtime.version
        }
    };
    if !tags_match
        || summary["schemaVersion"] != 1
        || summary["target"] != identity.target
        || summary["sourceRepositoryId"] != identity.source.repository
        || summary["releasePublished"] != false
        || summary["stagedCandidate"] != true
        || summary["adopterAcceptance"] != "passed"
        || summary["cleanupState"] != "passed"
        || summary["closeDecision"]["validated"] != true
    {
        return Err(
            "staged macOS acceptance summary is incomplete or does not match its identity".into(),
        );
    }
    let mut phases: PhaseReceiptStore = read_typed(&root.join("phase-receipts.json"))?;
    for result in phases.results.iter_mut().chain(&mut phases.history) {
        if let Some(evidence) = &mut result.evidence {
            let path = Path::new(&evidence.path);
            let name = path.file_name().ok_or("missing phase evidence filename")?;
            if !path.is_absolute() && name != path.as_os_str() {
                return Err("phase evidence is not local to the sealed artifact".into());
            }
            evidence.path = root
                .join(name)
                .into_os_string()
                .into_string()
                .map_err(|_| "phase evidence path must be UTF-8")?;
        }
    }
    phases.validate_binding(identity)?;
    if !phases.history.is_empty()
        || phases.results.len() != AcceptanceScope::Candidate.phases().len()
        || phases
            .results
            .iter()
            .any(|result| u64::from(result.attempt) != run_attempt)
    {
        return Err(
            "staged macOS acceptance must contain exactly the current attempt's candidate phases"
                .into(),
        );
    }
    for (phase, name) in AcceptanceScope::Candidate.phases().iter().zip([
        manifest_name,
        "source-verification.json",
        "isolation.json",
        "cleanup.json",
    ]) {
        if !phases.results.iter().any(|result| {
            result.phase == *phase
                && result.status == PhaseStatus::Succeeded
                && result.evidence.as_ref().is_some_and(|evidence| {
                    Path::new(&evidence.path)
                        .file_name()
                        .is_some_and(|actual| actual == name)
                })
        }) {
            return Err(format!(
                "staged macOS acceptance is missing a successful {} phase",
                phase.as_str()
            )
            .into());
        }
    }
    Ok(())
}

fn read_manifest(path: &Path) -> Result<ReleaseManifest> {
    let bytes = read_regular(path)?;
    Ok(ReleaseManifest::parse_str(std::str::from_utf8(&bytes)?)?)
}

fn read_json(path: &Path) -> Result<Value> {
    read_typed(path)
}

fn read_typed<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&read_regular(path)?)?)
}

fn read_regular(path: &Path) -> Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(format!("expected a regular staged file: {}", path.display()).into());
    }
    Ok(fs::read(path)?)
}

fn file_record(path: &Path, name: &str) -> Result<FileRecord> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(format!("expected a regular staged file: {}", path.display()).into());
    }
    Ok(FileRecord {
        filename: name.into(),
        bytes: metadata.len(),
        sha256: sha256_file(path)?,
    })
}

fn digest(path: &Path) -> Result<String> {
    Ok(format!("sha256:{}", file_record(path, "")?.sha256))
}

fn executable_digest(path: &Path, target: &str) -> Result<String> {
    let digest = archive_executable_sha256(path, ArchiveTarget::from_rust_target(target)?)?;
    Ok(format!("sha256:{digest}"))
}

fn valid_digest(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|value| lower_hex(value, 64))
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_release::{
        acceptance::{IsolationRootPolicy, RuntimeIdentity, SourceIdentity},
        archive::{PackageInput, package_archive},
        manifest::write_checksums,
    };

    #[test]
    fn sealed_pairs_bind_run_plan_target_candidates_and_official_predecessor() {
        for (target, other_target) in [
            (INTEL_TARGET, APPLE_SILICON_TARGET),
            (APPLE_SILICON_TARGET, INTEL_TARGET),
        ] {
            validate_fixture(target, other_target);
        }
    }

    #[test]
    fn scoped_release_create_commands_are_registered() {
        use clap::CommandFactory;
        let cli = crate::Cli::command();
        assert!(
            cli.find_subcommand("publish-staged-apple-silicon")
                .is_some()
        );
        assert!(cli.find_subcommand("create-staged-intel-release").is_some());
    }

    struct FixtureAuthority<'a>(
        Option<cockpit_protocol::release_plan::ScopedPublicationBinding<'a>>,
    );

    impl ScopedPublicationAuthority for FixtureAuthority<'_> {
        fn verified_publication(
            &self,
        ) -> Option<cockpit_protocol::release_plan::ScopedPublicationBinding<'_>> {
            self.0
        }
    }

    #[derive(Clone, Copy)]
    enum CreateCase {
        Exact,
        ForeignScope,
        Expired,
        Unavailable,
        Existing,
        WrongTagCommit,
        RevokedBeforeConsume,
    }

    struct FixturePublisher<'a> {
        case: std::cell::Cell<CreateCase>,
        consumed: std::cell::Cell<bool>,
        calls: std::cell::Cell<usize>,
        dist: &'a Path,
        expected_tag: &'a str,
    }

    impl AppleSiliconPublicationExecution for FixturePublisher<'_> {
        fn repository(&self) -> &str {
            "fixture/core"
        }

        fn verified_new_destination(
            &self,
            scope: &AppleSiliconCreateScope<'_>,
        ) -> Option<VerifiedNewAppleSiliconRelease> {
            if matches!(self.case.get(), CreateCase::Existing) {
                return None;
            }
            let tag_commit = if matches!(self.case.get(), CreateCase::WrongTagCommit) {
                "0".repeat(40)
            } else {
                scope.release.source_commit.into()
            };
            Some(VerifiedNewAppleSiliconRelease {
                scope_digest: scope.digest().unwrap(),
                tag_commit,
            })
        }

        fn verified_create_grant(
            &self,
            scope: &AppleSiliconCreateScope<'_>,
        ) -> Option<VerifiedAppleSiliconCreateGrant> {
            assert_eq!(scope.release.repository, "fixture/core");
            assert_eq!(scope.release.tag, self.expected_tag);
            assert_eq!(scope.release.target, APPLE_SILICON_TARGET);
            assert_eq!(scope.run_id.get(), 11);
            assert_eq!(scope.run_attempt.get(), 2);
            assert_eq!(scope.release.files.len(), 4);
            if matches!(self.case.get(), CreateCase::Unavailable) {
                return None;
            }
            let now = current_millis().unwrap();
            Some(VerifiedAppleSiliconCreateGrant {
                approval_id: "fixture-grant".into(),
                source_event_id: "fixture-approved-event".into(),
                scope_digest: if matches!(self.case.get(), CreateCase::ForeignScope) {
                    Digest::sha256_bytes(b"another publication")
                } else {
                    scope.digest().unwrap()
                },
                issued_at_millis: now - 10_000,
                expires_at_millis: if matches!(self.case.get(), CreateCase::Expired) {
                    now
                } else {
                    now + 30_000
                },
            })
        }

        fn consume_create_grant_once(
            &self,
            scope: &AppleSiliconCreateScope<'_>,
            grant: &VerifiedAppleSiliconCreateGrant,
        ) -> bool {
            assert_eq!(scope.digest().unwrap(), grant.scope_digest);
            !matches!(self.case.get(), CreateCase::RevokedBeforeConsume)
                && !self.consumed.replace(true)
        }

        fn create_release(&self, args: &[OsString]) -> Result<()> {
            assert_create_args(args, self.dist, self.expected_tag, APPLE_SILICON_TARGET);
            self.calls.set(self.calls.get() + 1);
            Ok(())
        }
    }

    fn assert_create_args(args: &[OsString], dist: &Path, tag: &str, target: &str) {
        assert_eq!(
            &args[..8],
            [
                "release",
                "create",
                tag,
                "--repo",
                "fixture/core",
                "--verify-tag",
                "--latest=false",
                "--generate-notes",
            ]
        );
        let mut names = Vec::new();
        for argument in &args[8..] {
            let path = Path::new(argument);
            let filename = path.file_name().unwrap().to_str().unwrap();
            assert_ne!(path.parent().unwrap(), dist);
            assert_eq!(
                fs::read(path).unwrap(),
                fs::read(dist.join(filename)).unwrap()
            );
            names.push(filename.to_owned());
        }
        names.sort();
        let archive = format!("ai-cockpit-{tag}-{target}");
        assert_eq!(
            names,
            [
                "SHA256SUMS".into(),
                format!("{archive}.spdx.json"),
                format!("{archive}.tar.gz"),
                "release-manifest.json".into(),
            ]
        );
    }

    fn verify_publication_command(inputs: &Inputs, plan: &ReleasePlanEnvelope) {
        use clap::Parser;
        use cockpit_protocol::release_plan::ScopedPublicationBinding;
        use std::ffi::OsString;

        let command_for = |command: &str| {
            let mut args = vec![OsString::from("cockpit-release"), OsString::from(command)];
            for (flag, path) in [
                ("--dist", &inputs.dist),
                ("--release-plan", &inputs.release_plan),
                ("--install", &inputs.install),
                ("--upgrade", &inputs.upgrade),
                ("--previous-release-json", &inputs.previous_release_json),
            ] {
                args.extend([OsString::from(flag), path.as_os_str().into()]);
            }
            let run_id = inputs.run_id.to_string();
            let run_attempt = inputs.run_attempt.to_string();
            for (flag, value) in [
                ("--plan-digest", &inputs.plan_digest),
                ("--source-commit", &inputs.source_commit),
                ("--source-repository-id", &inputs.source_repository_id),
                ("--workflow-head", &inputs.workflow_head),
                ("--from-tag", &inputs.from_tag),
                ("--run-id", &run_id),
                ("--run-attempt", &run_attempt),
            ] {
                args.extend([OsString::from(flag), value.into()]);
            }
            crate::Cli::try_parse_from(args).unwrap().command
        };
        assert!(
            crate::run(
                command_for("validate-staged-apple-silicon-publication"),
                None
            )
            .unwrap_err()
            .to_string()
            .contains("verified Apple Silicon publication host")
        );

        let attempt = ScopedPublicationAttempt {
            run_id: NonZeroU64::new(inputs.run_id).unwrap(),
            run_attempt: NonZeroU64::new(inputs.run_attempt).unwrap(),
        };
        let request = &plan.plan.request;
        let binding = ScopedPublicationBinding {
            repository_id: &request.repository_id,
            workflow_head: &request.head_revision,
            source_revision: &request.source_revision,
            target: ReleasePublishTarget::Aarch64AppleDarwin,
            tag: request.tag.as_deref().unwrap(),
            predecessor: request.from_tag.as_deref().unwrap(),
            plan_digest: &plan.plan_digest,
            attempt,
        };
        let authority = FixtureAuthority(Some(binding));
        let host = AppleSiliconPublicationHost {
            attempt,
            authority: &authority,
            publisher: None,
            artifacts: VerifiedAppleSiliconArtifacts {
                candidate_manifest: &digest(&inputs.dist.join("release-manifest.json")).unwrap(),
                candidate_checksums: &digest(&inputs.dist.join("SHA256SUMS")).unwrap(),
                install_checksums: &digest(&inputs.install.join("SHA256SUMS")).unwrap(),
                upgrade_checksums: &digest(&inputs.upgrade.join("SHA256SUMS")).unwrap(),
                predecessor_release: &digest(&inputs.previous_release_json).unwrap(),
            },
        };
        assert_eq!(
            crate::run(
                command_for("validate-staged-apple-silicon-publication"),
                Some(&host)
            )
            .unwrap(),
            std::process::ExitCode::SUCCESS
        );
        assert!(!plan.plan.allowed_stages().contains(&ReleaseStage::Publish));

        let publisher = FixturePublisher {
            case: std::cell::Cell::new(CreateCase::Exact),
            consumed: std::cell::Cell::new(false),
            calls: std::cell::Cell::new(0),
            dist: &inputs.dist,
            expected_tag: binding.tag,
        };
        assert!(crate::run(command_for("publish-staged-apple-silicon"), None).is_err());
        assert!(crate::run(command_for("publish-staged-apple-silicon"), Some(&host)).is_err());
        let armed = AppleSiliconPublicationHost {
            publisher: Some(&publisher),
            ..host
        };

        let no_authorization = FixtureAuthority(None);
        let rejected = AppleSiliconPublicationHost {
            authority: &no_authorization,
            ..armed
        };
        assert!(
            crate::run(command_for("publish-staged-apple-silicon"), Some(&rejected))
                .unwrap_err()
                .to_string()
                .contains("verified scoped publication authorization")
        );

        let alternate_digest = cockpit_core::Digest::sha256_bytes(b"another valid plan");
        let alternate_attempt = ScopedPublicationAttempt {
            run_attempt: NonZeroU64::new(inputs.run_attempt + 1).unwrap(),
            ..attempt
        };
        for wrong in [
            ScopedPublicationBinding {
                target: ReleasePublishTarget::X86_64AppleDarwin,
                ..binding
            },
            ScopedPublicationBinding {
                repository_id: "another repository",
                ..binding
            },
            ScopedPublicationBinding {
                source_revision: "another revision",
                ..binding
            },
            ScopedPublicationBinding {
                workflow_head: "another workflow head",
                ..binding
            },
            ScopedPublicationBinding {
                plan_digest: &alternate_digest,
                ..binding
            },
            ScopedPublicationBinding {
                attempt: alternate_attempt,
                ..binding
            },
        ] {
            let changed = FixtureAuthority(Some(wrong));
            let rejected = AppleSiliconPublicationHost {
                authority: &changed,
                ..armed
            };
            assert!(
                crate::run(command_for("publish-staged-apple-silicon"), Some(&rejected))
                    .unwrap_err()
                    .to_string()
                    .contains("does not match this plan")
            );
        }
        let rejected = AppleSiliconPublicationHost {
            attempt: alternate_attempt,
            ..armed
        };
        assert!(
            crate::run(command_for("publish-staged-apple-silicon"), Some(&rejected))
                .unwrap_err()
                .to_string()
                .contains("exact current attempt")
        );

        for artifacts in [
            VerifiedAppleSiliconArtifacts {
                candidate_manifest: "different manifest",
                ..armed.artifacts
            },
            VerifiedAppleSiliconArtifacts {
                install_checksums: "different install",
                ..armed.artifacts
            },
            VerifiedAppleSiliconArtifacts {
                upgrade_checksums: "different upgrade",
                ..armed.artifacts
            },
            VerifiedAppleSiliconArtifacts {
                predecessor_release: "different predecessor",
                ..armed.artifacts
            },
        ] {
            let rejected = AppleSiliconPublicationHost { artifacts, ..armed };
            assert!(
                crate::run(command_for("publish-staged-apple-silicon"), Some(&rejected))
                    .unwrap_err()
                    .to_string()
                    .contains("do not match the trusted host")
            );
        }
        for case in [
            CreateCase::ForeignScope,
            CreateCase::Expired,
            CreateCase::Unavailable,
            CreateCase::Existing,
            CreateCase::WrongTagCommit,
            CreateCase::RevokedBeforeConsume,
        ] {
            publisher.case.set(case);
            assert!(crate::run(command_for("publish-staged-apple-silicon"), Some(&armed)).is_err());
            assert!(!publisher.consumed.get());
            assert_eq!(publisher.calls.get(), 0);
        }
        publisher.case.set(CreateCase::Exact);
        let sums = inputs.dist.join("SHA256SUMS");
        let original = fs::read(&sums).unwrap();
        fs::write(&sums, [original.as_slice(), b"\n"].concat()).unwrap();
        assert!(crate::run(command_for("publish-staged-apple-silicon"), Some(&armed)).is_err());
        assert_eq!(publisher.calls.get(), 0);
        fs::write(sums, original).unwrap();
        let archive = inputs.dist.join(format!(
            "ai-cockpit-{}-{APPLE_SILICON_TARGET}.tar.gz",
            binding.tag
        ));
        let original_archive = fs::read(&archive).unwrap();
        fs::write(
            &archive,
            [original_archive.as_slice(), b"different data"].concat(),
        )
        .unwrap();
        assert!(crate::run(command_for("publish-staged-apple-silicon"), Some(&armed)).is_err());
        assert_eq!(publisher.calls.get(), 0);
        fs::write(archive, original_archive).unwrap();

        assert_eq!(
            crate::run(command_for("publish-staged-apple-silicon"), Some(&armed)).unwrap(),
            std::process::ExitCode::SUCCESS
        );
        assert_eq!(publisher.calls.get(), 1);
        assert!(crate::run(command_for("publish-staged-apple-silicon"), Some(&armed)).is_err());
        assert_eq!(publisher.calls.get(), 1);
    }

    fn validate_fixture(target: &str, other_target: &str) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dist = root.join("dist");
        let old = root.join("previous");
        let install = root.join("install");
        let upgrade = root.join("upgrade");
        for path in [&dist, &old, &install, &upgrade] {
            fs::create_dir(path).unwrap();
        }
        let source_commit = "1".repeat(40);
        let lock = "2".repeat(64);
        let source_repository_id = format!("sha256:{}", "3".repeat(64));
        let workflow_head = "5".repeat(40);
        let archive = |version: &str, bundle: &Path| {
            let tag = format!("v{version}");
            let archive = format!("ai-cockpit-{tag}-{target}.tar.gz");
            let sbom = format!("ai-cockpit-{tag}-{target}.spdx.json");
            let executable = root.join("synthetic-exe");
            let license = root.join("synthetic-license");
            let readme = root.join("synthetic-readme");
            fs::write(&executable, format!("synthetic executable {tag}")).unwrap();
            fs::write(&license, b"fixture license").unwrap();
            fs::write(&readme, b"fixture readme").unwrap();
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
                    target: ArchiveTarget::from_rust_target(target).unwrap(),
                },
                &bundle.join(&archive),
            )
            .unwrap();
            fs::write(bundle.join(sbom), b"synthetic SBOM").unwrap();
            let manifest = ReleaseManifest::from_staged_dist_for_target(
                version,
                &tag,
                &source_commit,
                &lock,
                bundle,
                target,
            )
            .unwrap();
            let manifest_path = bundle.join("release-manifest.json");
            fs::write(&manifest_path, manifest.canonical_bytes().unwrap()).unwrap();
            write_checksums(&manifest, bundle).unwrap();
            let archive_sha = sha256_file(&bundle.join(&archive)).unwrap();
            let identity = ArtifactIdentity {
                version: version.into(),
                tag,
                manifest_digest: digest(&manifest_path).unwrap(),
                assets: BTreeMap::from([(archive.clone(), archive_sha)]),
            };
            (identity, archive)
        };
        let (candidate, candidate_archive) = archive("0.1.0", &dist);
        let (previous, previous_archive) = archive("0.0.9", &old);
        let request: cockpit_protocol::ReleaseRequest = serde_json::from_value(json!({
            "schemaVersion": 1, "repositoryId": source_repository_id, "workItemId": "WI-TEST",
            "mode": "normal_release", "publishTarget": target,
            "publishSelectedPlatform": target == INTEL_TARGET, "headRevision": workflow_head,
            "sourceRevision": source_commit, "baseRevision": source_commit,
            "fromTag": previous.tag, "version": candidate.version, "tag": candidate.tag
        }))
        .unwrap();
        let plan = cockpit_protocol::ReleasePlanEnvelope::new(
            cockpit_protocol::ReleasePlan::resolve(request).unwrap(),
        )
        .unwrap();
        let plan_digest = plan.plan_digest.to_string();
        let release_plan = root.join("release-input-preflight.json");
        let plan_bytes = serde_json::to_vec(&plan).unwrap();
        fs::write(&release_plan, &plan_bytes).unwrap();
        let previous_runtime = executable_digest(&old.join(&previous_archive), target).unwrap();
        let runtime = RuntimeIdentity {
            version: candidate.version.clone(),
            digest: executable_digest(&dist.join(&candidate_archive), target).unwrap(),
        };
        let previous_release_json = root.join("synthetic-previous-provider.json");
        let assets = [
            "release-manifest.json",
            "SHA256SUMS",
            previous_archive.as_str(),
        ]
        .map(|name| {
            let file = file_record(&old.join(name), name).unwrap();
            json!({"name": name, "size": file.bytes, "digest": format!("sha256:{}", file.sha256)})
        });
        fs::write(&previous_release_json, serde_json::to_vec(&json!({
            "id": 83, "tag_name": previous.tag, "draft": false, "prerelease": false, "assets": assets,
        })).unwrap()).unwrap();
        for (dir, is_upgrade) in [(&install, false), (&upgrade, true)] {
            let (stage, manifest_name, runtime_name) = if is_upgrade {
                (
                    "staged_adopter_upgrade_acceptance",
                    "to-release-manifest.json",
                    "to-runtime.json",
                )
            } else {
                (
                    "staged_adopter_acceptance",
                    "release-manifest.json",
                    "runtime.json",
                )
            };
            let write = |name: &str, value: &Value| {
                fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap();
            };
            if is_upgrade {
                let cache = dir.join(".resume-cache");
                fs::create_dir(&cache).unwrap();
                for name in [
                    previous_archive.as_str(),
                    "release-manifest.json",
                    "SHA256SUMS",
                ] {
                    fs::copy(old.join(name), cache.join(format!("from-{name}"))).unwrap();
                }
                fs::copy(
                    old.join("release-manifest.json"),
                    dir.join("from-release-manifest.json"),
                )
                .unwrap();
                write(
                    "from-runtime.json",
                    &json!({
                        "schemaVersion":1,"tag":previous.tag,"target":target,"version":previous.version,
                        "binaryDigest":previous_runtime,"archive":previous_archive,
                        "archiveDigest":format!("sha256:{}",previous.assets[&previous_archive]),
                        "releasePublished":true,"stagedCandidate":false
                    }),
                );
            }
            let identity = ReleaseIdentity {
                source: SourceIdentity {
                    repository: source_repository_id.clone(),
                    commit: source_commit.clone(),
                    cargo_lock_digest: format!("sha256:{lock}"),
                },
                candidate: candidate.clone(),
                previous: is_upgrade.then(|| previous.clone()),
                runtime: runtime.clone(),
                target: target.into(),
                isolation: IsolationRootPolicy {
                    home: "/fixture/home".into(),
                    xdg_config_home: "/fixture/xdg".into(),
                    tmp: "/fixture/tmp".into(),
                    cargo_home: "/fixture/cargo".into(),
                },
            };
            write(
                "phase-identity.json",
                &serde_json::to_value(&identity).unwrap(),
            );
            write(
                "phase-binding.json",
                &json!({
                    "schemaVersion":1,"kind":"staged_release_attempt_artifact","state":"ready","reason":null,
                    "run":{"id":11,"attempt":2},"stage":stage,"workflowHead":workflow_head,"planDigest":plan_digest,
                    "releaseSourceRevision":source_commit,
                    "candidate":{"target":target,"tag":candidate.tag,"version":candidate.version,
                        "manifestSha256":candidate.manifest_digest,"archive":candidate_archive,
                        "archiveSha256":format!("sha256:{}",candidate.assets[&candidate_archive])},
                    "previousTag":identity.previous.as_ref().map(|record| &record.tag),
                    "phaseIdentitySha256":digest(&dir.join("phase-identity.json")).unwrap()
                }),
            );
            fs::copy(dist.join("release-manifest.json"), dir.join(manifest_name)).unwrap();
            write(
                runtime_name,
                &json!({
                    "schemaVersion":1,"tag":candidate.tag,"target":target,"version":candidate.version,"binaryDigest":runtime.digest,
                    "archive":candidate_archive,"archiveDigest":format!("sha256:{}",candidate.assets[&candidate_archive]),
                    "releasePublished":false,"stagedCandidate":true
                }),
            );
            let mut summary = json!({
                "schemaVersion":1,"target":target,"sourceRepositoryId":source_repository_id,
                "releasePublished":false,"stagedCandidate":true,"adopterAcceptance":"passed",
                "cleanupState":"passed","closeDecision":{"validated":true}
            });
            if is_upgrade {
                summary["fromTag"] = json!(previous.tag);
                summary["toTag"] = json!(candidate.tag);
                summary["toRuntimeDigest"] = json!(runtime.digest);
                summary["toRuntimeVersion"] = json!(runtime.version);
                summary["fromRuntimeDigest"] = json!(previous_runtime);
                summary["fromRuntimeVersion"] = json!(previous.version);
            } else {
                summary["tag"] = json!(candidate.tag);
                summary["runtimeDigest"] = json!(runtime.digest);
                summary["runtimeVersion"] = json!(runtime.version);
            }
            write("acceptance.json", &summary);
            let mut phases = PhaseReceiptStore::empty(identity);
            for (phase, filename) in AcceptanceScope::Candidate.phases().iter().zip([
                manifest_name,
                "source-verification.json",
                "isolation.json",
                "cleanup.json",
            ]) {
                if filename != manifest_name {
                    write(filename, &json!({"synthetic": filename}));
                }
                phases
                    .record_success(*phase, 2, filename, &dir.join(filename))
                    .unwrap();
            }
            phases
                .write_atomic(&dir.join("phase-receipts.json"))
                .unwrap();
            crate::staged_acceptance_checksums::run(
                dir,
                crate::staged_acceptance_checksums::ChecksumMode::Write,
            )
            .unwrap();
        }

        let mut inputs = Inputs {
            dist,
            release_plan,
            plan_digest,
            source_commit,
            source_repository_id,
            workflow_head,
            run_id: 11,
            run_attempt: 2,
            install,
            upgrade,
            from_tag: previous.tag,
            previous_release_json,
        };
        match target {
            INTEL_TARGET => validate(&inputs),
            APPLE_SILICON_TARGET => validate_apple_silicon_delivery(&inputs),
            _ => unreachable!(),
        }
        .unwrap();
        if target == APPLE_SILICON_TARGET {
            verify_publication_command(&inputs, &plan);
        } else {
            let preflight = root.join("intel-preflight.json");
            fs::write(
                &preflight,
                serde_json::to_vec(&json!({
                    "latest": 41, "repository":"fixture/core", "tag": candidate.tag,
                    "commit": inputs.source_commit,
                    "manifestSha256": digest(&inputs.dist.join("release-manifest.json")).unwrap(),
                    "checksumsSha256": digest(&inputs.dist.join("SHA256SUMS")).unwrap(),
                }))
                .unwrap(),
            )
            .unwrap();
            create_intel_from_preflight(&inputs.dist, &preflight, "fixture/core", |args| {
                assert_create_args(args, &inputs.dist, &candidate.tag, INTEL_TARGET);
                Ok(())
            })
            .unwrap();
            assert!(
                create_intel_from_preflight(&inputs.dist, &preflight, "unrelated/core", |_| {
                    panic!("a wrong repository must not reach the provider");
                })
                .is_err()
            );
        }
        let mut substituted: Value = serde_json::from_slice(&plan_bytes).unwrap();
        substituted["plan"]["request"]["tag"] = json!("v0.1.1");
        fs::write(
            &inputs.release_plan,
            serde_json::to_vec(&substituted).unwrap(),
        )
        .unwrap();
        let error = validate_target(&inputs, target).unwrap_err().to_string();
        assert!(
            error.contains("digest does not match its contents"),
            "{target}: {error}"
        );
        let mut foreign_request = plan.plan.request.clone();
        foreign_request.head_revision = "6".repeat(40);
        let foreign_plan = ReleasePlanEnvelope::new(
            cockpit_protocol::ReleasePlan::resolve(foreign_request).unwrap(),
        )
        .unwrap();
        fs::write(
            &inputs.release_plan,
            serde_json::to_vec(&foreign_plan).unwrap(),
        )
        .unwrap();
        let error = validate_target(&inputs, target).unwrap_err().to_string();
        assert!(
            error.contains("does not match the scoped macOS invocation"),
            "{target}: {error}"
        );
        fs::write(&inputs.release_plan, &plan_bytes).unwrap();
        assert!(validate_target(&inputs, other_target).is_err());
        inputs.run_attempt += 1;
        assert!(
            validate_target(&inputs, target)
                .unwrap_err()
                .to_string()
                .contains("seal")
        );
        inputs.run_attempt -= 1;

        let mut provider = read_json(&inputs.previous_release_json).unwrap();
        provider["assets"][0]["size"] = json!(1);
        fs::write(
            &inputs.previous_release_json,
            serde_json::to_vec(&provider).unwrap(),
        )
        .unwrap();
        assert!(
            validate_target(&inputs, target)
                .unwrap_err()
                .to_string()
                .contains("digest and size")
        );
    }
}
