use super::{Entry, HostedPendingReview};
use cockpit_core::Digest;
use cockpit_protocol::{
    ResourceFinalizationBranchIdentity, ResourceFinalizationBranchState,
    ResourceFinalizationContext, ResourceFinalizationDisposition,
    ResourceFinalizationPullRequestIdentity, ResourceFinalizationPullRequestState,
    ResourceFinalizationReceipt, ResourceFinalizationResult, ResourceFinalizationState,
    ResourceFinalizationWorktreeIdentity, ResourceFinalizationWorktreeState,
    validate_resource_finalization_receipt_for,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectIdentity {
    repository_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArchivedContractBinding {
    repository_id: String,
    work_item_id: String,
    base_revision: String,
    resource_context: Option<ResourceFinalizationContext>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerificationBinding {
    repository_id: String,
    work_item_id: String,
    runtime_version: String,
    runtime_digest: Digest,
    passed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FinalizationBinding {
    #[serde(flatten)]
    verification: VerificationIdentity,
    provider: String,
    contract_digest: Digest,
    resource_context: ResourceFinalizationContext,
    pull_request: ResourceFinalizationPullRequestIdentity,
    branch: ResourceFinalizationBranchIdentity,
    worktree: ResourceFinalizationWorktreeIdentity,
    after: ResourceFinalizationState,
    result: ResourceFinalizationResult,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerificationIdentity {
    repository_id: String,
    work_item_id: String,
    runtime_version: String,
    runtime_digest: Digest,
}

pub struct Bindings {
    project: ProjectIdentity,
    contract: ArchivedContractBinding,
    contract_digest: Digest,
    finalize: FinalizationBinding,
    evidence: VerificationBinding,
    explicit_empty_unknown_codes: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum BindingError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Decode(String),
}

fn require(valid: bool, reason: &str) -> Result<(), String> {
    if valid { Ok(()) } else { Err(reason.into()) }
}

#[derive(Clone, Copy)]
enum ReceiptRead {
    Strict,
    Observation,
}

fn project_review_identities(receipt: &mut Value) {
    for (field, known) in [
        (
            "pullRequest",
            &[
                "number",
                "url",
                "headRevision",
                "baseBranch",
                "baseRemote",
                "baseRevision",
                "mergeCommit",
            ][..],
        ),
        ("branch", &["name", "remote", "headRevision"][..]),
        (
            "worktree",
            &["worktreeId", "path", "branch", "headRevision"][..],
        ),
    ] {
        if let Some(identity) = receipt.get_mut(field).and_then(Value::as_object_mut) {
            identity.retain(|key, _| known.contains(&key.as_str()));
        }
    }
}

impl Bindings {
    pub fn read(
        repo: &Path,
        entry: &Entry,
        require_current: impl FnOnce() -> Result<(), String>,
    ) -> Result<Self, BindingError> {
        Self::read_entry(repo, entry, ReceiptRead::Strict, require_current)
    }

    fn read_entry(
        repo: &Path,
        entry: &Entry,
        mode: ReceiptRead,
        require_current: impl FnOnce() -> Result<(), String>,
    ) -> Result<Self, BindingError> {
        let id = &entry.work_item_id;
        require(
            super::valid_work_item(id),
            "invalid pending parity identity",
        )
        .map_err(BindingError::Invalid)?;
        require(
            entry.expected_records
                == json!({
                    "contract": format!(".ai/work-items/archive/{id}.contract.json"),
                    "finalize": format!(".ai/decisions/{id}.finalize.json"),
                    "verification": format!(".ai/evidence/{id}.verification.json"),
                }),
            "record paths must match the registered work item",
        )
        .map_err(BindingError::Invalid)?;
        require(
            !repo
                .join(format!(".ai/work-items/active/{id}.contract.json"))
                .exists(),
            "registered work item is active",
        )
        .map_err(BindingError::Invalid)?;
        Self::read_records(repo, id, mode, require_current).map(|(records, _)| records)
    }

    fn read_records(
        repo: &Path,
        id: &str,
        mode: ReceiptRead,
        require_current: impl FnOnce() -> Result<(), String>,
    ) -> Result<(Self, Value), BindingError> {
        let contract_path = format!(".ai/work-items/archive/{id}.contract.json");
        let finalize_path = format!(".ai/decisions/{id}.finalize.json");
        let evidence_path = format!(".ai/evidence/{id}.verification.json");
        let (project, _) = read(repo, ".ai/project.json")?;
        let (mut contract, contract_digest): (ArchivedContractBinding, _) =
            read(repo, &contract_path)?;
        let resource_path =
            crate::resource_lifecycle::archived_resource_context_binding_path(repo, id);
        match fs::symlink_metadata(&resource_path) {
            Ok(metadata)
                if metadata.is_file()
                    && resource_path
                        .canonicalize()
                        .is_ok_and(|path| path.starts_with(repo)) =>
            {
                let (typed_contract, _) =
                    crate::resource_lifecycle::archived_contract_digest(repo, id)
                        .map_err(|error| BindingError::Decode(error.to_string()))?;
                contract.resource_context = crate::resource_lifecycle::effective_resource_context(
                    repo,
                    id,
                    &typed_contract,
                )
                .map_err(|error| BindingError::Invalid(error.to_string()))?;
            }
            Ok(_) => {
                return Err(BindingError::Invalid(
                    "invalid archived resource context path".into(),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(BindingError::Invalid(error.to_string())),
        }
        if contract.resource_context.is_none() {
            return Err(BindingError::Decode(
                "archived resource context is missing".into(),
            ));
        }
        require_current().map_err(BindingError::Invalid)?;
        let (mut raw_finalize, _): (Value, _) = read(repo, &finalize_path)?;
        if matches!(mode, ReceiptRead::Observation) {
            project_review_identities(&mut raw_finalize);
        }
        let explicit_empty_unknown_codes = raw_finalize["result"]["unknownCodes"] == json!([]);
        let finalize = FinalizationBinding::deserialize(&raw_finalize)
            .map_err(|error| BindingError::Decode(format!("decode {finalize_path}: {error}")))?;
        let (evidence, _) = read(repo, &evidence_path)?;
        Ok((
            Self {
                project,
                contract,
                contract_digest,
                finalize,
                evidence,
                explicit_empty_unknown_codes,
            },
            raw_finalize,
        ))
    }

    pub fn repository_id(&self) -> &str {
        &self.project.repository_id
    }

    pub fn pull_request(&self) -> &ResourceFinalizationPullRequestIdentity {
        &self.finalize.pull_request
    }

    pub fn validate_records(&self, entry: &Entry) -> Result<(), String> {
        require(
            entry.repository_id.as_str() == Some(self.project.repository_id.as_str()),
            "repository identity differs across project and records",
        )?;
        self.validate_work_item_records(&entry.work_item_id)
    }

    fn validate_work_item_records(&self, id: &str) -> Result<(), String> {
        let Self {
            project,
            contract,
            contract_digest: digest,
            finalize,
            evidence,
            ..
        } = self;
        require(
            contract.repository_id == project.repository_id
                && evidence.repository_id == project.repository_id
                && finalize.verification.repository_id == project.repository_id,
            "repository identity differs across project and records",
        )?;
        require(
            contract.work_item_id == id
                && finalize.verification.work_item_id == id
                && evidence.work_item_id == id,
            "work item identity differs across records",
        )?;
        require(
            &finalize.contract_digest == digest
                && Some(&finalize.resource_context) == contract.resource_context.as_ref(),
            "finalization differs from the archived contract bytes or resource context",
        )?;
        require(
            evidence.passed
                && finalize.verification.runtime_digest == evidence.runtime_digest
                && finalize.verification.runtime_version == evidence.runtime_version,
            "verification did not pass or runtime identity differs",
        )?;
        Ok(())
    }

    pub fn validate_review(&self, entry: &Entry) -> Result<(), String> {
        let Self {
            contract, finalize, ..
        } = self;
        let pr = &finalize.pull_request;
        let context = &finalize.resource_context;
        require(
            entry.base_revision.as_str() == Some(pr.base_revision.as_str())
                && pr.base_revision == contract.base_revision
                && entry.head_revision.as_str() == Some(pr.head_revision.as_str())
                && pr.head_revision == finalize.branch.head_revision
                && pr.head_revision == finalize.worktree.head_revision,
            "base or head revision differs across the registration and review records",
        )?;
        require(
            entry.pull_request.number == pr.number
                && entry.pull_request.url == pr.url
                && pr.url == context.pull_request
                && entry.provider == finalize.provider
                && finalize.provider == context.provider,
            "provider or pull request identity differs",
        )?;
        Ok(())
    }

    pub fn validate_local_finalization(&self, entry: &Entry) -> Result<(), String> {
        require(
            entry.state.as_str() == Some("in_progress"),
            "records do not describe a blocked, unmerged finalization",
        )?;
        self.validate_unmerged_finalization(&entry.work_item_id)
    }

    fn validate_unmerged_finalization(&self, id: &str) -> Result<(), String> {
        let finalize = &self.finalize;
        let pr = &finalize.pull_request;
        let context = &finalize.resource_context;
        require(
            !pr.base_branch.is_empty()
                && !pr.base_remote.is_empty()
                && context.base_branch == pr.base_branch
                && context.base_remote == pr.base_remote
                && finalize.branch.remote == pr.base_remote
                && finalize.branch.name == context.branch
                && finalize.worktree.branch == context.branch
                && finalize.worktree.path == context.worktree
                && finalize.worktree.worktree_id == id,
            "branch or worktree identity differs",
        )?;
        require(
            finalize.after.branch == ResourceFinalizationBranchState::Present
                && finalize.after.worktree == ResourceFinalizationWorktreeState::Clean
                && finalize.after.pull_request == ResourceFinalizationPullRequestState::Unmerged
                && finalize.pull_request.merge_commit.is_none()
                && finalize.result.disposition == ResourceFinalizationDisposition::Blocked
                && finalize.result.failure_codes == ["unmerged_pull_request"]
                && finalize.result.unknown_codes.is_empty()
                && !finalize.reason.trim().is_empty(),
            "records do not describe a blocked, unmerged finalization",
        )?;
        Ok(())
    }
    fn normalize_observed_heads(&mut self, repo: &Path) -> Option<()> {
        let heads = [
            &self.finalize.pull_request.head_revision,
            &self.finalize.branch.head_revision,
            &self.finalize.worktree.head_revision,
        ];
        if heads.iter().all(|head| full_revision(head)) {
            return heads
                .windows(2)
                .all(|pair| pair[0] == pair[1])
                .then_some(());
        }
        let resolved = super::local_history::resolve_observed_commit(repo, heads[0])?;
        for head in &heads[1..] {
            if super::local_history::resolve_observed_commit(repo, head).as_deref()
                != Some(&resolved)
            {
                return None;
            }
        }
        self.finalize.pull_request.head_revision = resolved.clone();
        self.finalize.branch.head_revision = resolved.clone();
        self.finalize.worktree.head_revision = resolved;
        Some(())
    }

    fn ordinary_report_remote(&self, entry: &Entry) -> Option<String> {
        if entry.state.as_str() != Some("in_progress") {
            return None;
        }
        self.unmerged_finalization_remote(&entry.work_item_id)
    }

    fn unmerged_finalization_remote(&self, id: &str) -> Option<String> {
        let version = &self.finalize.verification.runtime_version;
        let pieces = version.split('.').collect::<Vec<_>>();
        let reason = self.finalize.reason.trim_matches(|character: char| {
            character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
        });
        (self.explicit_empty_unknown_codes
            && pieces.len() == 3
            && pieces.iter().all(|piece| {
                !piece.is_empty() && piece.bytes().all(|character| character.is_ascii_digit())
            })
            && self
                .finalize
                .verification
                .runtime_digest
                .as_str()
                .parse::<Digest>()
                .is_ok()
            && !reason.is_empty()
            && self.validate_unmerged_finalization(id).is_ok())
        .then(|| self.finalize.pull_request.base_remote.clone())
    }
}

pub(super) fn proves_hosted_unmerged_finalization(
    repo: &Path,
    review: &HostedPendingReview,
) -> bool {
    let id = &review.work_item_id;
    let Some(records) = verified_unmerged_records(repo, id) else {
        return false;
    };
    let pr = records.pull_request();
    let finalize = &records.finalize;
    finalize.provider == "github"
        && finalize.resource_context.provider == finalize.provider
        && finalize.resource_context.branch == review.head_branch
        && finalize.resource_context.pull_request == review.pull_request.url
        && pr.base_branch == review.base_branch
        && pr.number == review.pull_request.number
        && pr.url == review.pull_request.url
        && super::local_history::proves_hosted_finalization_head(
            repo,
            review,
            &pr.base_remote,
            &pr.head_revision,
        )
}

fn verified_unmerged_records(repo: &Path, id: &str) -> Option<Bindings> {
    let (mut records, mut raw_finalization) =
        Bindings::read_records(repo, id, ReceiptRead::Observation, || Ok(())).ok()?;
    records.normalize_observed_heads(repo)?;
    for field in ["pullRequest", "branch", "worktree"] {
        raw_finalization.get_mut(field)?.as_object_mut()?.insert(
            "headRevision".into(),
            json!(records.pull_request().head_revision),
        );
    }
    let receipt: ResourceFinalizationReceipt = serde_json::from_value(raw_finalization).ok()?;
    records.unmerged_finalization_remote(id)?;
    records.validate_work_item_records(id).ok()?;
    validate_resource_finalization_receipt_for(
        &receipt,
        &records.project.repository_id,
        id,
        Some(&records.contract_digest),
        records.contract.resource_context.as_ref(),
    )
    .ok()?;
    let pr = records.pull_request();
    (receipt.historical.is_none()
        && pr.base_revision == records.contract.base_revision
        && full_revision(&pr.base_revision)
        && full_revision(&pr.head_revision)
        && pr.head_revision == records.finalize.branch.head_revision
        && pr.head_revision == records.finalize.worktree.head_revision)
        .then_some(records)
}

pub(super) fn proves_local_unmerged_finalization(repo: &Path, id: &str) -> bool {
    let Some(records) = verified_unmerged_records(repo, id) else {
        return false;
    };
    let pr = records.pull_request();
    records.finalize.provider == "github"
        && super::local_history::proves_local_finalization_checkout(
            repo,
            id,
            &records.finalize.resource_context,
            &pr.head_revision,
            &pr.base_revision,
        )
}

pub(super) fn verified_unmerged_head(repo: &Path, id: &str, base_branch: &str) -> Option<String> {
    let records = verified_unmerged_records(repo, id)?;
    let pr = records.pull_request();
    (pr.base_branch == base_branch && records.finalize.provider == "github")
        .then(|| pr.head_revision.clone())
}

fn read<T: DeserializeOwned>(repo: &Path, relative: &str) -> Result<(T, Digest), BindingError> {
    let path = repo.join(relative);
    let invalid = BindingError::Invalid;
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| invalid(format!("inspect {relative}: {error}")))?;
    if !metadata.is_file() || !path.canonicalize().is_ok_and(|path| path.starts_with(repo)) {
        return Err(invalid(format!(
            "{relative} must be a regular repository file"
        )));
    }
    let bytes = fs::read(path).map_err(|error| invalid(format!("read {relative}: {error}")))?;
    crate::reject_duplicate_json_keys(&bytes)
        .map_err(|error| BindingError::Decode(format!("parse {relative}: {error}")))?;
    let record = serde_json::from_slice(&bytes)
        .map_err(|error| BindingError::Decode(format!("decode {relative}: {error}")))?;
    Ok((record, Digest::sha256_bytes(&bytes)))
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum GovernanceBinding {
    Bound {
        #[serde(rename = "baseBranch")]
        base_branch: String,
        #[serde(skip)]
        ordinary_report_remote: Option<String>,
    },
    Invalid,
    Compatibility,
}

pub(super) fn governance(repo: &Path, entry: &Entry) -> GovernanceBinding {
    let mut bindings = match Bindings::read_entry(repo, entry, ReceiptRead::Observation, || Ok(()))
    {
        Ok(bindings) => bindings,
        Err(BindingError::Invalid(_)) => return GovernanceBinding::Invalid,
        Err(BindingError::Decode(_)) => return GovernanceBinding::Compatibility,
    };
    if bindings.normalize_observed_heads(repo).is_none() {
        return GovernanceBinding::Invalid;
    }
    let pr = bindings.pull_request();
    if bindings.validate_records(entry).is_err()
        || bindings.validate_review(entry).is_err()
        || entry.state.as_str() != Some("in_progress")
        || !full_revision(&pr.base_revision)
    {
        return GovernanceBinding::Invalid;
    }
    GovernanceBinding::Bound {
        base_branch: pr.base_branch.clone(),
        ordinary_report_remote: bindings.ordinary_report_remote(entry),
    }
}

pub(super) fn full_revision(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}
