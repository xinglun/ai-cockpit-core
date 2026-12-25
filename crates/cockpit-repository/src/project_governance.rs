use cockpit_core::Digest;
use cockpit_git::RepositorySnapshot;
use cockpit_protocol::{
    Contract, ProjectCapabilityDeclaration, ProjectGovernanceProjection, ProjectProfilePolicy,
    ProjectSuccessCriteriaDeclaration,
};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path};

use super::{ObserverError, reject_duplicate_json_keys, repository_id, snapshot_digest};

const DECLARATION_MAX_BYTES: u64 = 1024 * 1024;
const SCHEMA_VERSION: u32 = 1;
pub(super) const PROFILE_POLICY_PATH: &str = ".ai/project/profile-policy.json";

mod linked_update;
pub(crate) use linked_update::completed_linked_update;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkedImplementationFinding {
    pub(crate) reference: String,
    pub(crate) declaration: &'static str,
    pub(crate) project_policy_digest: Option<Digest>,
}

pub(crate) fn observe_linked_implementation_notice(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
) -> Result<Option<LinkedImplementationFinding>, ObserverError> {
    use cockpit_git::GitRepository;
    let base_revision = &contract.base_revision;
    let path = root.join(PROFILE_POLICY_PATH);
    let failure = |message: String| ObserverError::State {
        path: path.clone(),
        message,
    };
    let directory = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|source| ObserverError::Read {
            path: root.to_owned(),
            source,
        })?;
    let candidate = read_linked_profile_policy(root, &directory)?;
    let base_policy;
    let bytes = if let Some(bytes) = candidate.as_ref() {
        bytes
    } else {
        let git = GitRepository::discover(root).map_err(|error| failure(error.to_string()))?;
        base_policy = linked_profile_at_base(&git, base_revision, &path)?;
        let Some(bytes) = base_policy.as_ref() else {
            return Ok(None);
        };
        bytes
    };
    reject_duplicate_json_keys(bytes).map_err(|error| failure(error.to_string()))?;
    let policy: ProjectProfilePolicy = serde_json::from_slice(bytes).map_err(|error| {
        failure(format!(
            "cannot inspect linked project declaration: {error}"
        ))
    })?;
    if validate_profile_policy(&policy).is_some()
        || policy.repository_id != repository_id(root).to_string()
    {
        return Err(failure(
            "cannot inspect an invalid or foreign linked project declaration".into(),
        ));
    }
    let mut references = Vec::new();
    for reference in &policy.approved_boundaries.critical_paths {
        if reference.contains(['*', '?', '[']) || reference.starts_with(".ai/") {
            continue;
        }
        match directory.symlink_metadata(reference) {
            Ok(_) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                references.push(reference);
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: root.join(reference),
                    source,
                });
            }
        }
    }
    if references.is_empty() {
        return Ok(None);
    }
    let git = GitRepository::discover(root).map_err(|error| failure(error.to_string()))?;
    let head = snapshot
        .head
        .as_deref()
        .ok_or_else(|| failure("submission review has no candidate revision".into()))?;
    let paths = git
        .observe_scope_paths(base_revision, head)
        .map_err(|error| failure(error.to_string()))?;
    for reference in references {
        if (paths.committed_paths.contains(reference) || paths.working_paths.contains(reference))
            && git
                .committed_regular_paths_bounded(base_revision, &[reference], 4096)
                .map_err(|error| failure(error.to_string()))?
        {
            return Ok(Some(LinkedImplementationFinding {
                reference: reference.clone(),
                declaration: PROFILE_POLICY_PATH,
                project_policy_digest: candidate.as_ref().map(|bytes| Digest::sha256_bytes(bytes)),
            }));
        }
    }
    Ok(None)
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LinkedSubmissionBinding {
    pub(crate) contract_digest: Digest,
    pub(crate) source_snapshot_digest: Digest,
    pub(crate) project_policy_digest: Option<Digest>,
}

pub(crate) fn linked_submission_binding(
    root: &Path,
    contract_path: &Path,
    source_snapshot_digest: &Digest,
) -> Result<LinkedSubmissionBinding, ObserverError> {
    let dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(
        |source| ObserverError::Read {
            path: root.to_owned(),
            source,
        },
    )?;
    Ok(LinkedSubmissionBinding {
        contract_digest: crate::contract_digest(contract_path)?,
        source_snapshot_digest: source_snapshot_digest.clone(),
        project_policy_digest: read_linked_profile_policy(root, &dir)?
            .map(|bytes| Digest::sha256_bytes(&bytes)),
    })
}

pub(crate) fn require_linked_submission(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
    contract_digest: &Digest,
) -> Result<(), ObserverError> {
    if let Some(finding) = observe_linked_implementation_notice(root, contract, snapshot)? {
        return Err(ObserverError::LinkedDeclarationStale {
            declaration: finding.declaration,
            reference: finding.reference,
            project_policy_digest: finding.project_policy_digest,
            source_snapshot_digest: crate::snapshot_digest(snapshot)?,
            contract_digest: contract_digest.clone(),
        });
    }
    Ok(())
}

fn read_linked_profile_policy(
    root: &Path,
    directory: &cap_std::fs::Dir,
) -> Result<Option<Vec<u8>>, ObserverError> {
    use std::io::Read;
    let path = root.join(PROFILE_POLICY_PATH);
    let Some(ai) = crate::evidence_store::open_optional_cap_directory_nofollow(
        directory,
        ".ai",
        &root.join(".ai"),
    )?
    else {
        return Ok(None);
    };
    let Some(project) = crate::evidence_store::open_optional_cap_directory_nofollow(
        &ai,
        "project",
        &root.join(".ai/project"),
    )?
    else {
        return Ok(None);
    };
    let file = match crate::evidence_store::open_cap_existing_nofollow(
        &project,
        "profile-policy.json",
        &path,
    ) {
        Ok(file) => file,
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(DECLARATION_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
    if bytes.len() as u64 > DECLARATION_MAX_BYTES {
        return Err(ObserverError::State {
            path,
            message: "project profile policy exceeds its input bound".into(),
        });
    }
    Ok(Some(bytes))
}

fn linked_profile_at_base(
    git: &cockpit_git::GitRepository,
    base: &str,
    path: &Path,
) -> Result<Option<Vec<u8>>, ObserverError> {
    let failure = |error: &str| ObserverError::State {
        path: path.to_owned(),
        message: format!("cannot establish the baseline project declaration: {error}"),
    };
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let tree = git
        .committed_path_bounded(base, PROFILE_POLICY_PATH, 4096)
        .map_err(|error| failure(&error.to_string()))?;
    if !tree.success {
        return Err(failure("Git could not read the baseline"));
    }
    if tree.stdout.is_empty() {
        return Ok(None);
    }
    let entry = tree
        .stdout
        .strip_suffix(&[0])
        .and_then(|entry| std::str::from_utf8(entry).ok())
        .ok_or_else(|| failure("invalid tree entry"))?;
    let (header, name) = entry
        .split_once('\t')
        .ok_or_else(|| failure("invalid tree entry"))?;
    let mut fields = header.split_ascii_whitespace();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some("100644" | "100755"), Some("blob"), Some(id), None)
            if name == PROFILE_POLICY_PATH =>
        {
            let blob = git
                .blob_bounded(id, DECLARATION_MAX_BYTES as usize)
                .map_err(|error| failure(&error.to_string()))?;
            if !blob.success {
                return Err(failure("Git could not read the declared file"));
            }
            Ok(Some(blob.stdout))
        }
        _ => Err(failure(
            "the project declaration is not a regular committed file",
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Loaded<T> {
    Missing,
    Invalid(String),
    Valid { value: T, digest: Digest },
}

impl<T> Loaded<T> {
    fn unknown(&self, kind: &str) -> Option<String> {
        match self {
            Self::Missing => Some(format!("project_{kind}_missing")),
            Self::Invalid(reason) => Some(format!("project_{kind}_{reason}")),
            Self::Valid { .. } => None,
        }
    }

    fn value(&self) -> Option<&T> {
        match self {
            Self::Valid { value, .. } => Some(value),
            Self::Missing | Self::Invalid(_) => None,
        }
    }

    fn digest(&self) -> Option<Digest> {
        match self {
            Self::Valid { digest, .. } => Some(digest.clone()),
            Self::Missing | Self::Invalid(_) => None,
        }
    }
}

fn load_declaration<T, V>(
    path: &Path,
    kind: &str,
    expected_repository_id: &str,
    expected_snapshot_digest: &Digest,
    validate: V,
) -> Result<Loaded<T>, ObserverError>
where
    T: DeserializeOwned + Serialize,
    V: FnOnce(&T) -> Option<&'static str>,
{
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Loaded::Missing),
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if metadata.file_type().is_symlink() {
        return Ok(Loaded::Invalid("symlink".into()));
    }
    if !metadata.file_type().is_file() {
        return Ok(Loaded::Invalid("invalid".into()));
    }
    if metadata.len() > DECLARATION_MAX_BYTES {
        return Ok(Loaded::Invalid("invalid".into()));
    }
    let bytes = fs::read(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    decode_bound_declaration(
        path,
        kind,
        &bytes,
        expected_repository_id,
        expected_snapshot_digest,
        validate,
    )
}

fn decode_bound_declaration<T, V>(
    path: &Path,
    kind: &str,
    bytes: &[u8],
    expected_repository_id: &str,
    expected_snapshot_digest: &Digest,
    validate: V,
) -> Result<Loaded<T>, ObserverError>
where
    T: DeserializeOwned + Serialize,
    V: FnOnce(&T) -> Option<&'static str>,
{
    if let Err(_error) = reject_duplicate_json_keys(bytes) {
        return Ok(Loaded::Invalid("invalid".into()));
    }
    let value = match serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|json| serde_json::from_value::<T>(json).ok())
    {
        Some(value) => value,
        None => return Ok(Loaded::Invalid("invalid".into())),
    };
    if let Some(reason) = validate(&value) {
        return Ok(Loaded::Invalid(reason.into()));
    }

    let encoded = serde_json::to_value(&value).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let Some(repository) = encoded.get("repositoryId").and_then(|v| v.as_str()) else {
        return Ok(Loaded::Invalid("invalid".into()));
    };
    if repository != expected_repository_id {
        return Ok(Loaded::Invalid("repository_mismatch".into()));
    }
    let Some(snapshot) = encoded
        .get("repositorySnapshotDigest")
        .and_then(|v| v.as_str())
    else {
        return Ok(Loaded::Invalid("snapshot_digest_missing".into()));
    };
    if !cockpit_core::work_item_intake_admission!(
        declaration_binding,
        Some(repository),
        Some(snapshot),
        expected_repository_id,
        expected_snapshot_digest.to_string().as_str()
    ) {
        return Ok(Loaded::Invalid("stale".into()));
    }
    let digest = cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: format!("failed to digest {kind} declaration: {error}"),
    })?;
    Ok(Loaded::Valid { value, digest })
}

fn valid_nonempty(value: &str) -> bool {
    !value.trim().is_empty()
}

fn requires_project_capability_mapping(operation: &str) -> bool {
    !matches!(
        operation,
        "code" | "implementation" | "review" | "cleanup" | "investigate" | "modify_source"
    )
}

fn unique_nonempty(values: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    values
        .iter()
        .all(|value| valid_nonempty(value) && seen.insert(value))
}

fn valid_path_pattern(value: &str) -> bool {
    if !valid_nonempty(value) || value.starts_with('/') || value.contains('\\') {
        return false;
    }
    !Path::new(value).components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

fn validate_capabilities(value: &ProjectCapabilityDeclaration) -> Option<&'static str> {
    if value.schema_version != SCHEMA_VERSION
        || !unique_nonempty(&value.capabilities)
        || !unique_nonempty(&value.non_capabilities)
        || !unique_nonempty(&value.critical_domains)
        || value
            .capabilities
            .iter()
            .any(|capability| value.non_capabilities.contains(capability))
        || value
            .operation_mappings
            .iter()
            .any(|(operation, required)| !valid_nonempty(operation) || !unique_nonempty(required))
    {
        return Some("invalid");
    }
    None
}

fn validate_success_criteria(value: &ProjectSuccessCriteriaDeclaration) -> Option<&'static str> {
    if value.schema_version != SCHEMA_VERSION
        || !valid_nonempty(&value.work_item_id)
        || value.criteria.is_empty()
        || value.criteria.iter().any(|criterion| {
            !valid_nonempty(&criterion.id)
                || !valid_nonempty(&criterion.statement)
                || !unique_nonempty(&criterion.evidence_hints)
        })
        || {
            let ids = value
                .criteria
                .iter()
                .map(|criterion| criterion.id.clone())
                .collect::<Vec<_>>();
            !unique_nonempty(&ids)
        }
    {
        return Some("invalid");
    }
    None
}

fn validate_profile_policy(value: &ProjectProfilePolicy) -> Option<&'static str> {
    let boundaries = &value.approved_boundaries;
    if value.schema_version != SCHEMA_VERSION
        || !unique_nonempty(&value.critical_domains)
        || !unique_nonempty(&value.review_requirements)
        || !unique_nonempty(&value.unknowns)
        || !boundaries
            .production_roots
            .iter()
            .all(|v| valid_path_pattern(v))
        || !boundaries
            .feature_roots
            .iter()
            .all(|v| valid_path_pattern(v))
        || !boundaries.test_roots.iter().all(|v| valid_path_pattern(v))
        || !boundaries
            .generated_paths
            .iter()
            .all(|v| valid_path_pattern(v))
        || !boundaries
            .critical_paths
            .iter()
            .all(|v| valid_path_pattern(v))
    {
        return Some("invalid");
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Declarations {
    capabilities: Loaded<ProjectCapabilityDeclaration>,
    success_criteria: Loaded<ProjectSuccessCriteriaDeclaration>,
    profile_policy: Loaded<ProjectProfilePolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectGovernanceFacts {
    declarations: Declarations,
    projection: ProjectGovernanceProjection,
}

impl ProjectGovernanceFacts {
    pub(crate) fn projection(&self) -> &ProjectGovernanceProjection {
        &self.projection
    }
}

fn load_declarations(
    root: &Path,
    expected_repository_id: &str,
    expected_snapshot_digest: &Digest,
) -> Result<Declarations, ObserverError> {
    let project = root.join(".ai/project");
    Ok(Declarations {
        capabilities: load_declaration(
            &project.join("capabilities.json"),
            "capabilities",
            expected_repository_id,
            expected_snapshot_digest,
            validate_capabilities,
        )?,
        success_criteria: load_declaration(
            &project.join("success_criteria.json"),
            "success_criteria",
            expected_repository_id,
            expected_snapshot_digest,
            validate_success_criteria,
        )?,
        profile_policy: load_declaration(
            &project.join("profile-policy.json"),
            "profile_policy",
            expected_repository_id,
            expected_snapshot_digest,
            validate_profile_policy,
        )?,
    })
}

fn declaration_unknowns(declarations: &Declarations) -> Vec<String> {
    let mut unknowns = Vec::new();
    if let Some(code) = declarations.capabilities.unknown("capabilities") {
        unknowns.push(code);
    }
    if let Some(code) = declarations.success_criteria.unknown("success_criteria") {
        unknowns.push(code);
    }
    if let Some(code) = declarations.profile_policy.unknown("profile_policy") {
        unknowns.push(code);
    }
    unknowns.sort();
    unknowns.dedup();
    unknowns
}

pub(crate) fn observe_project_governance(
    root: &Path,
    expected_repository_id: &Digest,
    expected_snapshot_digest: &Digest,
) -> Result<ProjectGovernanceFacts, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let declarations = load_declarations(
        &root,
        &expected_repository_id.to_string(),
        expected_snapshot_digest,
    )?;
    let projection = ProjectGovernanceProjection {
        schema_version: SCHEMA_VERSION,
        repository_id: expected_repository_id.to_string(),
        snapshot_digest: expected_snapshot_digest.clone(),
        capabilities_digest: declarations.capabilities.digest(),
        success_criteria_digest: declarations.success_criteria.digest(),
        success_criteria: declarations.success_criteria.value().cloned(),
        profile_policy_digest: declarations.profile_policy.digest(),
        unknowns: declaration_unknowns(&declarations),
    };
    Ok(ProjectGovernanceFacts {
        declarations,
        projection,
    })
}

fn canonical_matching_snapshot_root(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<std::path::PathBuf, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let snapshot_root = fs::canonicalize(&snapshot.root).map_err(|source| ObserverError::Read {
        path: snapshot.root.clone(),
        source,
    })?;
    if !cockpit_core::work_item_intake_admission!(root_binding, root, snapshot_root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    Ok(root)
}

pub(crate) fn intake_capability_facts(
    root: &Path,
    snapshot: &RepositorySnapshot,
    operation: &str,
) -> Result<Option<(bool, bool, bool)>, ObserverError> {
    use crate::evidence_store::{
        open_optional_cap_directory_nofollow, read_optional_cap_file_nofollow_bounded,
    };
    use crate::legacy_closeout_source::PinnedRoot;
    canonical_matching_snapshot_root(root, snapshot)?;
    let pin = PinnedRoot::open(root)?;
    let ai_path = root.join(".ai");
    let Some(ai) = open_optional_cap_directory_nofollow(&pin.directory()?, ".ai", &ai_path)? else {
        return Ok(None);
    };
    let project_path = ai_path.join("project");
    let Some(project) = open_optional_cap_directory_nofollow(&ai, "project", &project_path)? else {
        return Ok(None);
    };
    let path = project_path.join("capabilities.json");
    let Some(bytes) = read_optional_cap_file_nofollow_bounded(
        &project,
        "capabilities.json",
        &path,
        DECLARATION_MAX_BYTES,
    )?
    else {
        return Ok(None);
    };
    pin.require_current()?;
    let document: Loaded<ProjectCapabilityDeclaration> = decode_bound_declaration(
        &path,
        "capabilities",
        &bytes,
        &repository_id(root).to_string(),
        &snapshot_digest(snapshot)?,
        validate_capabilities,
    )?;
    pin.require_current()?;
    let Some(document) = document.value() else {
        return Ok(None);
    };
    let Some((key, required)) = document.operation_mappings.get_key_value(operation) else {
        return Ok(Some(cockpit_core::work_item_intake_admission!(
            capability_unmapped
        )));
    };
    if !cockpit_core::work_item_intake_admission!(mapping_key, operation, key.as_str()) {
        return Ok(None);
    }
    let mut facts = cockpit_core::work_item_intake_admission!(
        capability_initial,
        operation,
        required,
        &document.non_capabilities
    );
    for item in required {
        facts = cockpit_core::work_item_intake_admission!(
            capability_step,
            facts,
            item,
            &document.capabilities,
            &document.non_capabilities
        );
    }
    Ok(Some(facts))
}

pub fn project_governance_projection(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<ProjectGovernanceProjection, ObserverError> {
    let root = canonical_matching_snapshot_root(root, snapshot)?;
    let current_snapshot_digest = snapshot_digest(snapshot)?;
    let expected_repository_id = repository_id(&root);
    Ok(
        observe_project_governance(&root, &expected_repository_id, &current_snapshot_digest)?
            .projection
            .clone(),
    )
}

pub fn project_governance_unknowns(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
) -> Result<Vec<String>, ObserverError> {
    let expected_repository_id = repository_id(root);
    let expected_snapshot_digest = snapshot_digest(snapshot)?;
    project_governance_unknowns_with_identity(
        root,
        contract,
        &expected_repository_id,
        &expected_snapshot_digest,
    )
}

pub(super) fn project_governance_unknowns_with_identity(
    root: &Path,
    contract: &Contract,
    expected_repository_id: &Digest,
    expected_snapshot_digest: &Digest,
) -> Result<Vec<String>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let facts =
        observe_project_governance(&root, expected_repository_id, expected_snapshot_digest)?;
    Ok(project_governance_unknowns_from_facts(contract, &facts))
}

pub(crate) fn project_governance_unknowns_from_facts(
    contract: &Contract,
    facts: &ProjectGovernanceFacts,
) -> Vec<String> {
    let operation = contract
        .requested_operation
        .as_deref()
        .filter(|value| valid_nonempty(value))
        .or_else(|| {
            contract
                .operation
                .as_deref()
                .filter(|value| valid_nonempty(value))
        });
    let Some(operation) = operation else {
        return Vec::new();
    };
    if !requires_project_capability_mapping(operation) {
        return Vec::new();
    }
    let mut unknowns = facts.projection.unknowns.clone();
    let Some(capabilities) = facts.declarations.capabilities.value() else {
        unknowns.push("project_capability_mapping_unknown".into());
        unknowns.sort();
        unknowns.dedup();
        return unknowns;
    };
    let Some(required) = capabilities.operation_mappings.get(operation) else {
        unknowns.push("project_capability_mapping_missing".into());
        unknowns.sort();
        unknowns.dedup();
        return unknowns;
    };
    if required
        .iter()
        .any(|capability| capabilities.non_capabilities.contains(capability))
    {
        unknowns.push("project_capability_mapping_conflict".into());
    }
    if required
        .iter()
        .any(|capability| !capabilities.capabilities.contains(capability))
    {
        unknowns.push("project_capability_mapping_insufficient".into());
    }
    unknowns.sort();
    unknowns.dedup();
    unknowns
}

pub fn project_success_criteria(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<Option<ProjectSuccessCriteriaDeclaration>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let current_snapshot_digest = snapshot_digest(snapshot)?;
    let declarations = load_declarations(
        &root,
        &repository_id(&root).to_string(),
        &current_snapshot_digest,
    )?;
    Ok(declarations.success_criteria.value().cloned())
}
