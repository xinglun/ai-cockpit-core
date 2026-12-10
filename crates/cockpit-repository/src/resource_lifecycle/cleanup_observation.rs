use super::*;
use cockpit_protocol::superseded_review::HostedReview;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CleanupObservationSubject {
    pub(crate) repository_id: String,
    pub(crate) work_item_id: String,
    pub(crate) contract_digest: Digest,
    pub(crate) retained_digest: Digest,
    pub(crate) configured_remote_digest: Digest,
    pub(crate) full_ref: String,
    pub(crate) expected_revision: String,
}

pub(crate) struct BoundCleanupObservation {
    pub(crate) subject: CleanupObservationSubject,
    pub(crate) remote: String,
    pub(crate) fetch_url: String,
}

pub(crate) fn first_retained_receipt_is_absent(root: &Path, work_item_id: &str) -> bool {
    let path = resource_finalization_decision_path(root, work_item_id);
    matches!(
        fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

pub(crate) fn bind_retained_cleanup_observation(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    git: &cockpit_git::GitRepository,
) -> Result<Option<BoundCleanupObservation>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let missing = |source: &ObserverError| {
        matches!(source, ObserverError::Read { source, .. }
            if source.kind() == std::io::ErrorKind::NotFound)
    };
    let (receipt, path, retained_digest, sequence) =
        match resolve_resource_finalization_head(root, work_item_id) {
            Ok(record) => record,
            Err(error) if missing(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
    if sequence != 0
        || !receipt.is_post_merge_sync()
        || receipt.historical.is_some()
        || receipt.result.disposition != ResourceFinalizationDisposition::Retained
    {
        return Ok(None);
    }
    let (Some(sync), Some(context)) = (&receipt.post_merge_sync, &receipt.resource_context) else {
        return Ok(None);
    };
    let (contract, archived_digest) = archived_contract_digest(root, work_item_id)?;
    let effective = effective_resource_context(root, work_item_id, &contract)?;
    ensure_resource_runtime_identity(&receipt, runtime, &path)?;
    require_resource_task_caller(root, work_item_id, "finalize_verify", runtime, caller, None)?;
    validate_resource_finalization_receipt_for(
        &receipt,
        &contract.repository_id,
        work_item_id,
        Some(&archived_digest),
        effective.as_ref(),
    )
    .map_err(|error| {
        finalization_observation_error(path.clone(), error.finalization_error_code(), error)
    })?;
    ensure_resource_finalization_base_binding(&receipt, &contract, &path)?;
    validate_post_merge_sync_delegated_evidence(root, &receipt, sync)?;
    if effective.as_ref() != Some(context)
        || sync.remote_branch_state != PostMergeSyncRemoteBranchState::Present
        || sync.sync_pull_request.base_remote != context.base_remote
    {
        return Ok(None);
    }
    let Some(source_review) = HostedReview::parse(&receipt.provider, &context.pull_request) else {
        return Ok(None);
    };
    let Some(sync_review) = HostedReview::parse(&receipt.provider, &sync.sync_pull_request.url)
    else {
        return Ok(None);
    };
    let Some(fetch_url) = git
        .unique_fetch_remote_url(&context.base_remote)
        .filter(|url| {
            sync_review.same_project(&source_review)
                && sync_review.matches_configured_fetch_url(url)
        })
    else {
        return Ok(None);
    };
    let subject = CleanupObservationSubject {
        repository_id: contract.repository_id,
        work_item_id: work_item_id.to_owned(),
        contract_digest: archived_digest,
        retained_digest,
        configured_remote_digest: Digest::sha256_bytes(fetch_url.as_bytes()),
        full_ref: sync.remote_branch_ref.clone(),
        expected_revision: sync.sync_pull_request.head_revision.clone(),
    };
    Ok(Some(BoundCleanupObservation {
        subject,
        remote: context.base_remote.clone(),
        fetch_url,
    }))
}

pub(crate) fn cleanup_observation_binding_is_current(
    root: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    git: &cockpit_git::GitRepository,
    bound: &BoundCleanupObservation,
) -> Result<bool, ObserverError> {
    let subject = &bound.subject;
    let (receipt, path, digest, sequence) =
        resolve_resource_finalization_head(root, &subject.work_item_id)?;
    if sequence != 0 || digest != subject.retained_digest {
        return Ok(false);
    }
    let (contract, contract_digest) = archived_contract_digest(root, &subject.work_item_id)?;
    if contract.repository_id != subject.repository_id || contract_digest != subject.contract_digest
    {
        return Ok(false);
    }
    ensure_resource_runtime_identity(&receipt, runtime, &path)?;
    require_resource_task_caller(
        root,
        &subject.work_item_id,
        "finalize_verify",
        runtime,
        caller,
        None,
    )?;
    let effective = effective_resource_context(root, &subject.work_item_id, &contract)?;
    Ok(effective.as_ref() == receipt.resource_context.as_ref()
        && git.unique_fetch_remote_url(&bound.remote).as_deref() == Some(&bound.fetch_url))
}
