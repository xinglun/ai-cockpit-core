use super::{
    ObserverError, contract_digest, is_regular_non_symlink, load_recovery_decision, read_contract,
    read_json, repository_id, validate_work_item_id, verify_archive_manifest_with_options,
    work_item_artifact_path,
};
use crate::resource_lifecycle::effective_resource_context;
use crate::retirement_archive::{RetirementDisposition, validated_retirement_manifest_digest};
use cockpit_core::Digest;
use cockpit_protocol::superseded_review::{HostedReview, SupersessionEvidence};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPlanReason {
    ReplacementNotRecorded,
    ReplacementRecordInvalid,
    ReplacementObservationUnavailable,
    ProviderContextMissing,
    HostNotSupported,
    DifferentOrIdenticalTarget,
    RemoteBindingUnavailable,
    CheckProviderStatus,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupersededReviewPlan {
    pub(super) work_item_id: String,
    pub(super) repository_id: String,
    pub(super) successor_work_item_id: Option<String>,
    pub(super) predecessor: Option<HostedReview>,
    pub(super) successor: Option<HostedReview>,
    pub(super) predecessor_contract_digest: Option<Digest>,
    pub(super) successor_contract_digest: Option<Digest>,
    pub(super) evidence: SupersessionEvidence,
    pub(super) reason: ReviewPlanReason,
}

impl SupersededReviewPlan {
    pub fn targets(&self) -> Option<(&HostedReview, &HostedReview)> {
        match (&self.predecessor, &self.successor, self.reason) {
            (Some(old), Some(new), ReviewPlanReason::CheckProviderStatus) => Some((old, new)),
            _ => None,
        }
    }

    pub(crate) fn successor_work_item_id(&self) -> Option<&str> {
        self.successor_work_item_id.as_deref()
    }

    pub fn reason(&self) -> ReviewPlanReason {
        self.reason
    }
}

pub fn superseded_review_plan(
    root: &Path,
    work_item_id: &str,
) -> Result<SupersededReviewPlan, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = root.canonicalize().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let archive = root.join(".ai/work-items/archive");
    let old_path = archive.join(format!("{work_item_id}.contract.json"));
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let mut plan = SupersededReviewPlan {
        work_item_id: work_item_id.into(),
        repository_id: repository_id(&root).to_string(),
        successor_work_item_id: None,
        predecessor: None,
        successor: None,
        predecessor_contract_digest: None,
        successor_contract_digest: None,
        evidence: SupersessionEvidence::Missing,
        reason: ReviewPlanReason::ReplacementNotRecorded,
    };
    if !is_existing_regular(&old_path)? || !is_existing_regular(&manifest_path)? {
        return Ok(plan);
    }
    let manifest = read_json(&manifest_path)?;
    let recovery = match load_recovery_decision(&root, work_item_id, None) {
        Ok(recovery) => recovery,
        Err(_) => {
            plan.evidence = SupersessionEvidence::Conflicting;
            plan.reason = ReviewPlanReason::ReplacementRecordInvalid;
            return Ok(plan);
        }
    };
    let recorded = recovery
        .as_ref()
        .filter(|receipt| matches!(receipt.decision.as_str(), "successor" | "supersede"));
    let replacement = recorded
        .and_then(|receipt| receipt.successor_work_item_id.as_deref())
        .or_else(|| {
            (manifest["retirementDisposition"] == "replaced")
                .then(|| manifest["successorWorkItemId"].as_str())
                .flatten()
        });
    let Some(replacement) = replacement else {
        return Ok(plan);
    };
    validate_work_item_id(replacement)?;
    plan.successor_work_item_id = Some(replacement.into());
    let predecessor_digest = contract_digest(&old_path)?;
    let verified_archive = if manifest["retirementDisposition"] == "replaced" {
        recorded.is_none_or(|receipt| {
            receipt.decision == "successor"
                && manifest["successorWorkItemId"].as_str() == Some(replacement)
        }) && validated_retirement_manifest_digest(
            &root,
            work_item_id,
            RetirementDisposition::Replaced(replacement),
            &predecessor_digest,
            &manifest,
        )
        .is_some()
    } else {
        verify_archive_manifest_with_options(&root, work_item_id, &manifest, recorded).is_ok()
    };
    if !verified_archive || replacement == work_item_id {
        plan.evidence = SupersessionEvidence::Conflicting;
        plan.reason = ReviewPlanReason::ReplacementRecordInvalid;
        return Ok(plan);
    }
    let new_path = work_item_artifact_path(&root, replacement, "contract.json")?;
    let predecessor = read_contract(&old_path)?;
    let successor = read_contract(&new_path)?;
    if predecessor.repository_id != plan.repository_id
        || successor.repository_id != plan.repository_id
        || predecessor.work_item_id != work_item_id
        || successor.work_item_id != replacement
        || successor.predecessor_work_item_id.as_deref() != Some(work_item_id)
    {
        plan.evidence = SupersessionEvidence::Conflicting;
        plan.reason = ReviewPlanReason::ReplacementRecordInvalid;
        return Ok(plan);
    }
    plan.evidence = SupersessionEvidence::Verified;
    plan.predecessor_contract_digest = Some(predecessor_digest);
    plan.successor_contract_digest = Some(contract_digest(&new_path)?);
    let old_context = effective_resource_context(&root, work_item_id, &predecessor)?;
    let new_context = effective_resource_context(&root, replacement, &successor)?;
    let (Some(old_context), Some(new_context)) = (old_context, new_context) else {
        plan.reason = ReviewPlanReason::ProviderContextMissing;
        return Ok(plan);
    };
    if old_context.base_remote != new_context.base_remote
        || old_context.base_branch != new_context.base_branch
    {
        plan.reason = ReviewPlanReason::DifferentOrIdenticalTarget;
        return Ok(plan);
    }
    plan.predecessor = HostedReview::parse(&old_context.provider, &old_context.pull_request);
    plan.successor = HostedReview::parse(&new_context.provider, &new_context.pull_request);
    plan.reason = match (&plan.predecessor, &plan.successor) {
        (Some(old), Some(new)) if old.same_project(new) && old.number() != new.number() => {
            let configured = cockpit_git::GitRepository::discover(&root)
                .ok()
                .and_then(|git| git.unique_fetch_remote_url(&old_context.base_remote));
            if configured
                .as_deref()
                .is_some_and(|url| old.matches_configured_fetch_url(url))
            {
                ReviewPlanReason::CheckProviderStatus
            } else {
                ReviewPlanReason::RemoteBindingUnavailable
            }
        }
        (Some(_), Some(_)) => ReviewPlanReason::DifferentOrIdenticalTarget,
        _ => ReviewPlanReason::HostNotSupported,
    };
    Ok(plan)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupersededReviewClaim {
    Acquired,
    ExistingOrUncertain,
}

pub struct SupersededReviewGrant {
    verified_plan: SupersededReviewPlan,
}

pub fn claim_superseded_review_attempt(
    root: &Path,
    grant: &SupersededReviewGrant,
    observed_head: &str,
) -> Result<SupersededReviewClaim, ObserverError> {
    let expected = &grant.verified_plan;
    let planned = superseded_review_plan(root, &expected.work_item_id)?;
    let Some((old, successor)) = planned.targets() else {
        return Ok(SupersededReviewClaim::ExistingOrUncertain);
    };
    if cockpit_protocol::digest_json(&planned).ok() != cockpit_protocol::digest_json(expected).ok()
        || !valid_observed_head(observed_head)
    {
        return Ok(SupersededReviewClaim::ExistingOrUncertain);
    }
    let data = serde_json::json!({
        "state": "pending_observation",
        "workItemId": planned.work_item_id,
        "successorWorkItemId": planned.successor_work_item_id,
        "repositoryId": planned.repository_id,
        "predecessor": old,
        "successor": successor,
        "observedHead": observed_head,
    });
    claim_review_attempt(root, old, &data)
}

fn claim_review_attempt(
    root: &Path,
    old: &HostedReview,
    data: &serde_json::Value,
) -> Result<SupersededReviewClaim, ObserverError> {
    use std::io::Write;
    let directory = review_attempt_directory(root)?;
    match std::fs::create_dir(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory,
                source,
            });
        }
    }
    let metadata = std::fs::symlink_metadata(&directory).map_err(|source| ObserverError::Read {
        path: directory.clone(),
        source,
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Ok(SupersededReviewClaim::ExistingOrUncertain);
    }
    let path = review_attempt_path(&directory, old)?;
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(SupersededReviewClaim::ExistingOrUncertain);
        }
        Err(source) => return Err(ObserverError::Read { path, source }),
    };
    file.write_all(data.to_string().as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| ObserverError::Read { path, source })?;
    Ok(SupersededReviewClaim::Acquired)
}

fn valid_observed_head(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn authorize_superseded_review_close(
    root: &Path,
    plan: &SupersededReviewPlan,
    runtime: &cockpit_protocol::RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<Option<SupersededReviewGrant>, ObserverError> {
    let error = |message: &str| ObserverError::State {
        path: root.into(),
        message: message.into(),
    };
    let current = superseded_review_plan(root, &plan.work_item_id)?;
    let Some((expected_old, expected_new)) = plan.targets() else {
        return Err(error("No exact replacement review is ready for closure."));
    };
    let Some((old, new)) = current.targets() else {
        return Err(error(
            "The replacement binding is no longer ready. Refresh the closeout plan.",
        ));
    };
    if old != expected_old
        || new != expected_new
        || current.predecessor_contract_digest != plan.predecessor_contract_digest
        || current.successor_contract_digest != plan.successor_contract_digest
        || current.repository_id != plan.repository_id
        || current.successor_work_item_id != plan.successor_work_item_id
    {
        return Err(error(
            "The closeout plan changed. Review the new exact targets before closing.",
        ));
    }
    let next_id = current
        .successor_work_item_id
        .as_deref()
        .ok_or_else(|| error("Replacement Work Item is missing."))?;
    let contract_path = work_item_artifact_path(root, next_id, "contract.json")?;
    let contract = read_contract(&contract_path)?;
    let context = effective_resource_context(root, next_id, &contract)?
        .ok_or_else(|| error("Replacement host and base are not bound."))?;
    let (provider, repository) = old.authorization_destination();
    let request = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller.clone(),
        action: "close_superseded_review".into(),
        paths: vec![],
        public_target: Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: provider.into(),
            repository,
            base_branch: context.base_branch,
        }),
    };
    let assessment = super::assess_task_authorization(root, next_id, &request, runtime)?;
    Ok(assessment.authorized.then_some(SupersededReviewGrant {
        verified_plan: current,
    }))
}

fn is_existing_regular(path: &Path) -> Result<bool, ObserverError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => is_regular_non_symlink(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    }
}

pub fn visible_superseded_review_plan(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<SupersededReviewPlan>, ObserverError> {
    let plan = superseded_review_plan(root, work_item_id)?;
    Ok((plan.reason() != ReviewPlanReason::ReplacementNotRecorded).then_some(plan))
}

fn review_attempt_directory(root: &Path) -> Result<std::path::PathBuf, ObserverError> {
    let common = super::git_text(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map(std::path::PathBuf::from)
    .filter(|path| path.is_absolute())
    .ok_or_else(|| ObserverError::State {
        path: root.into(),
        message: "could not locate a shared Git directory to retain the close attempt".into(),
    })?;
    Ok(common.join("cockpit-review-close-attempts"))
}

fn review_attempt_path(
    directory: &Path,
    old: &HostedReview,
) -> Result<std::path::PathBuf, ObserverError> {
    use cockpit_protocol::superseded_review::ReviewProvider;
    let project = match old.provider() {
        ReviewProvider::Github => old.project().to_ascii_lowercase(),
        ReviewProvider::Gitlab => old.project().into(),
    };
    let key = cockpit_protocol::digest_json(&serde_json::json!([
        old.provider(),
        old.origin().to_ascii_lowercase(),
        project,
        old.number()
    ]))
    .map_err(|error| ObserverError::State {
        path: directory.into(),
        message: error.to_string(),
    })?;
    Ok(directory.join(format!(
        "{}.json",
        key.to_string().trim_start_matches("sha256:")
    )))
}

pub fn record_superseded_review_observation(
    root: &Path,
    plan: &SupersededReviewPlan,
    subject: &HostedReview,
    state: cockpit_protocol::superseded_review::ReviewState,
    head: &str,
) -> Result<bool, ObserverError> {
    use cockpit_protocol::superseded_review::ReviewState;
    if !matches!(state, ReviewState::Closed | ReviewState::Merged) || !valid_observed_head(head) {
        return Ok(false);
    }
    let current = superseded_review_plan(root, &plan.work_item_id)?;
    let Some((old, successor)) = current.targets() else {
        return Ok(false);
    };
    if plan.targets() != Some((old, successor))
        || old != subject
        || plan.repository_id != current.repository_id
    {
        return Ok(false);
    }
    record_review_attempt(root, subject, state, head, |pending| {
        pending["state"] == "pending_observation"
            && pending["workItemId"] == current.work_item_id
            && pending["repositoryId"] == current.repository_id
            && pending["predecessor"] == serde_json::json!(old)
            && pending["successor"] == serde_json::json!(successor)
            && pending["observedHead"] == head
    })
}

fn record_review_attempt(
    root: &Path,
    subject: &HostedReview,
    state: cockpit_protocol::superseded_review::ReviewState,
    head: &str,
    matches_attempt: impl FnOnce(&serde_json::Value) -> bool,
) -> Result<bool, ObserverError> {
    use std::io::Write;
    let old = subject;
    let directory = review_attempt_directory(root)?;
    let metadata = match std::fs::symlink_metadata(&directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory,
                source,
            });
        }
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Ok(false);
    }
    let pending_path = review_attempt_path(&directory, old)?;
    if !is_existing_regular(&pending_path)? {
        return Ok(false);
    }
    let pending = read_json(&pending_path)?;
    if !matches_attempt(&pending) {
        return Ok(false);
    }
    let path = pending_path.with_extension("observed.json");
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if !is_existing_regular(&path)? {
                return Ok(false);
            }
            let observation = read_json(&path)?;
            return Ok(observation["state"] == serde_json::json!(state)
                && observation["review"] == serde_json::json!(subject)
                && observation["observedHead"] == head
                && observation["source"] == "hosted_provider_observation");
        }
        Err(source) => return Err(ObserverError::Read { path, source }),
    };
    let value = serde_json::json!({
        "state": state,
        "review": subject,
        "observedHead": head,
        "source": "hosted_provider_observation",
        "observedAt": super::now(),
    });
    file.write_all(value.to_string().as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| ObserverError::Read { path, source })?;
    Ok(true)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedReviewWithdrawalPlan {
    pub(crate) work_item_id: String,
    pub(crate) repository_id: String,
    pub(crate) contract_digest: Digest,
    pub(crate) archive_manifest_digest: Digest,
    pub(crate) target: HostedReview,
    pub(crate) base_branch: String,
}

impl ArchivedReviewWithdrawalPlan {
    pub fn target(&self) -> &HostedReview {
        &self.target
    }

    pub fn base_branch(&self) -> &str {
        &self.base_branch
    }
}

pub fn plan_archived_review_withdrawal(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<ArchivedReviewWithdrawalPlan>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = root.canonicalize().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let replacement = superseded_review_plan(&root, work_item_id)?;
    if replacement.reason() != ReviewPlanReason::ReplacementNotRecorded {
        return Ok(None);
    }
    let archive = root.join(".ai/work-items/archive");
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    if !is_existing_regular(&contract_path)?
        || !is_existing_regular(&manifest_path)?
        || is_existing_regular(&close_path)?
    {
        return Ok(None);
    }
    let manifest = read_json(&manifest_path)?;
    if manifest["state"] != "archived"
        || manifest["closeRequired"] != true
        || verify_archive_manifest_with_options(&root, work_item_id, &manifest, None).is_err()
    {
        return Ok(None);
    }
    let contract = read_contract(&contract_path)?;
    let repository_id = repository_id(&root).to_string();
    if contract.repository_id != repository_id || contract.work_item_id != work_item_id {
        return Ok(None);
    }
    let Some(context) = effective_resource_context(&root, work_item_id, &contract)? else {
        return Ok(None);
    };
    let Some(target) = HostedReview::parse(&context.provider, &context.pull_request) else {
        return Ok(None);
    };
    let configured = cockpit_git::GitRepository::discover(&root)
        .ok()
        .and_then(|git| git.unique_fetch_remote_url(&context.base_remote));
    if !configured
        .as_deref()
        .is_some_and(|url| target.matches_configured_fetch_url(url))
    {
        return Ok(None);
    }
    Ok(Some(ArchivedReviewWithdrawalPlan {
        work_item_id: work_item_id.into(),
        repository_id,
        contract_digest: contract_digest(&contract_path)?,
        archive_manifest_digest: cockpit_protocol::digest_json(&manifest).map_err(|error| {
            ObserverError::State {
                path: manifest_path,
                message: error.to_string(),
            }
        })?,
        target,
        base_branch: context.base_branch,
    }))
}

pub fn claim_archived_review_withdrawal(
    root: &Path,
    plan: &ArchivedReviewWithdrawalPlan,
    expected_head: &str,
    provider_actor: u64,
    reason: &str,
) -> Result<SupersededReviewClaim, ObserverError> {
    if !valid_observed_head(expected_head)
        || provider_actor == 0
        || reason.trim().is_empty()
        || reason.len() > 512
        || plan_archived_review_withdrawal(root, &plan.work_item_id)?.as_ref() != Some(plan)
    {
        return Ok(SupersededReviewClaim::ExistingOrUncertain);
    }
    claim_review_attempt(
        root,
        &plan.target,
        &serde_json::json!({
            "state": "pending_observation",
            "basis": "explicit_withdrawal",
            "workItemId": plan.work_item_id,
            "repositoryId": plan.repository_id,
            "predecessor": plan.target,
            "archiveManifestDigest": plan.archive_manifest_digest,
            "contractDigest": plan.contract_digest,
            "observedHead": expected_head,
            "providerActorId": provider_actor,
            "reason": reason.trim(),
        }),
    )
}

pub fn archived_review_withdrawal_has_attempt(
    root: &Path,
    plan: &ArchivedReviewWithdrawalPlan,
) -> Result<bool, ObserverError> {
    let directory = review_attempt_directory(root)?;
    let path = review_attempt_path(&directory, &plan.target)?;
    match std::fs::symlink_metadata(&path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read { path, source }),
    }
}

pub fn record_archived_review_withdrawal_observation(
    root: &Path,
    plan: &ArchivedReviewWithdrawalPlan,
    subject: &HostedReview,
    state: cockpit_protocol::superseded_review::ReviewState,
    head: &str,
) -> Result<bool, ObserverError> {
    use cockpit_protocol::superseded_review::ReviewState;
    if subject != &plan.target
        || !matches!(state, ReviewState::Closed | ReviewState::Merged)
        || !valid_observed_head(head)
    {
        return Ok(false);
    }
    if plan_archived_review_withdrawal(root, &plan.work_item_id)?.as_ref() != Some(plan) {
        return Ok(false);
    }
    record_review_attempt(root, subject, state, head, |pending| {
        pending["state"] == "pending_observation"
            && pending["basis"] == "explicit_withdrawal"
            && pending["workItemId"] == plan.work_item_id
            && pending["repositoryId"] == plan.repository_id
            && pending["predecessor"] == serde_json::json!(subject)
            && pending["archiveManifestDigest"] == plan.archive_manifest_digest.to_string()
            && pending["contractDigest"] == plan.contract_digest.to_string()
            && pending["observedHead"] == head
            && pending["providerActorId"]
                .as_u64()
                .is_some_and(|actor| actor > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_observation_is_distinct_and_the_same_observation_preserves_the_receipt() {
        use cockpit_protocol::superseded_review::ReviewState;
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let target =
            HostedReview::parse("github", "https://github.com/example/project/pull/1").unwrap();
        let head = "0123456789abcdef0123456789abcdef01234567";
        let unrelated_head = "123456789abcdef0123456789abcdef012345678";
        let pending = serde_json::json!({"state":"pending_observation","observedHead":head});
        assert_eq!(
            claim_review_attempt(root, &target, &pending).unwrap(),
            SupersededReviewClaim::Acquired
        );
        let record = |state, observed_head| {
            record_review_attempt(root, &target, state, observed_head, |value| {
                value == &pending && observed_head == head
            })
            .unwrap()
        };
        assert!(!record(ReviewState::Merged, unrelated_head));
        assert!(record(ReviewState::Merged, head));
        let path = review_attempt_path(&review_attempt_directory(root).unwrap(), &target)
            .unwrap()
            .with_extension("observed.json");
        let original = std::fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&original).unwrap()["state"],
            "merged"
        );
        assert!(record(ReviewState::Merged, head));
        assert!(!record(ReviewState::Closed, head));
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn a_missing_archive_is_a_safe_no_action_plan() {
        let checkout = tempfile::tempdir().unwrap();
        let plan = superseded_review_plan(checkout.path(), "WI-001-example").unwrap();
        assert_eq!(plan.reason(), ReviewPlanReason::ReplacementNotRecorded);
        assert!(
            plan_archived_review_withdrawal(checkout.path(), "WI-001-example")
                .unwrap()
                .is_none()
        );
        assert!(plan.targets().is_none());
        assert!(
            visible_superseded_review_plan(checkout.path(), "WI-001-example")
                .unwrap()
                .is_none()
        );
        assert!(superseded_review_plan(checkout.path(), "../external").is_err());
    }
}
