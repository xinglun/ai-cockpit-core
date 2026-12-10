use super::{
    DelegatedEvidenceReceipt, Digest, EvidenceAssurance, EvidenceValidity, ObserverError, Path,
    PostMergeSyncEvidence, PostMergeSyncRemoteBranchState, ResourceFinalizationDisposition,
    ResourceFinalizationReceipt, canonical_expected_path, canonical_path, fs, git_common_dir,
    git_text, git_worktree_records, gitlab_finalization, local_resources_deleted,
    post_merge_sync_error, worktree_paths_identical,
};

pub(super) fn github_repository_from_pull_request_url(url: &str) -> Option<(String, u64)> {
    let path = url.strip_prefix("https://github.com/")?;
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() != 4 || parts[2] != "pull" || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    let number = parts[3].parse::<u64>().ok()?;
    (number > 0).then(|| (format!("{}/{}", parts[0], parts[1]), number))
}

pub(super) fn delegated_raw_json(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
) -> Result<serde_json::Value, ObserverError> {
    let path = crate::external_evidence_file(root, &evidence.raw_evidence_ref)?;
    let bytes = crate::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if Digest::sha256_bytes(&bytes) != evidence.digest {
        return Err(post_merge_sync_error(
            root,
            "delegated raw provider response digest differs from its imported evidence receipt",
        ));
    }
    crate::reject_duplicate_json_keys(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("delegated provider response is ambiguous JSON: {error}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("delegated provider response is not JSON: {error}"),
        )
    })
}

fn validate_github_pull_request_observation(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
    identity: &cockpit_protocol::ResourceFinalizationPullRequestIdentity,
    repository: &str,
    expected_head_ref: Option<&str>,
) -> Result<(), ObserverError> {
    let (observed_repository, observed_number) =
        github_repository_from_pull_request_url(&identity.url).ok_or_else(|| {
            post_merge_sync_error(root, "bound pull request URL is not an exact GitHub PR URL")
        })?;
    let expected_origin =
        format!("https://api.github.com/repos/{observed_repository}/pulls/{observed_number}");
    if observed_repository != repository
        || observed_number != identity.number
        || evidence.provider != "github"
        || evidence.subject != identity.url
        || evidence.origin != expected_origin
    {
        return Err(post_merge_sync_error(
            root,
            "delegated pull request evidence origin or identity does not match the bound GitHub PR",
        ));
    }
    let value = delegated_raw_json(root, evidence)?;
    let head_ref = value["head"]["ref"].as_str().unwrap_or_default();
    let merged = value["merged"].as_bool() == Some(true);
    if value["number"].as_u64() != Some(identity.number)
        || value["html_url"].as_str() != Some(identity.url.as_str())
        || value["state"].as_str() != Some("closed")
        || !merged
        || value["merge_commit_sha"].as_str() != identity.merge_commit.as_deref()
        || value["head"]["sha"].as_str() != Some(identity.head_revision.as_str())
        || head_ref.is_empty()
        || expected_head_ref.is_some_and(|expected| expected != head_ref)
        || value["head"]["repo"]["full_name"].as_str() != Some(repository)
        || value["base"]["ref"].as_str() != Some(identity.base_branch.as_str())
        || value["base"]["sha"].as_str() != Some(identity.base_revision.as_str())
        || value["base"]["repo"]["full_name"].as_str() != Some(repository)
    {
        return Err(post_merge_sync_error(
            root,
            "delegated GitHub PR response does not prove the exact merged PR, head, base, and merge commit",
        ));
    }
    Ok(())
}

fn validate_github_remote_ref_observation(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
    sync: &PostMergeSyncEvidence,
    repository: &str,
    retained_root_timestamp: Option<&str>,
    evidence_bound_at: &str,
    finalization_timestamp: &str,
) -> Result<(), ObserverError> {
    let branch = sync
        .remote_branch_ref
        .strip_prefix("refs/heads/")
        .filter(|branch| !branch.is_empty())
        .ok_or_else(|| post_merge_sync_error(root, "remote branch ref is not a branch ref"))?;
    let expected_origin =
        format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}");
    if evidence.provider != "github"
        || evidence.subject != sync.remote_branch_ref
        || evidence.origin != expected_origin
    {
        return Err(post_merge_sync_error(
            root,
            "delegated remote ref origin or subject does not match the bound GitHub branch",
        ));
    }
    let value = delegated_raw_json(root, evidence)?;
    match sync.remote_branch_state {
        PostMergeSyncRemoteBranchState::Present => {
            if value["ref"].as_str() != Some(sync.remote_branch_ref.as_str())
                || value["object"]["type"].as_str() != Some("commit")
                || value["object"]["sha"].as_str()
                    != Some(sync.sync_pull_request.head_revision.as_str())
            {
                return Err(post_merge_sync_error(
                    root,
                    "delegated GitHub ref response does not prove the exact present branch commit",
                ));
            }
        }
        PostMergeSyncRemoteBranchState::Deleted => {
            let access_url = format!(
                "https://api.github.com/repos/{repository}/git/matching-refs/heads/{branch}"
            );
            let query_url =
                format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}");
            let Some(observation_id) = value["observationId"]
                .as_str()
                .filter(|value| !value.is_empty())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation has no stable observation id",
                ));
            };
            let Some(principal) = value["principal"]
                .as_str()
                .filter(|value| !value.is_empty())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation has no provider principal",
                ));
            };
            let Some(observed_at) = value["observedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation time is invalid",
                ));
            };
            let refs = value["accessCheck"]["refs"].as_array();
            let access = &value["accessCheck"];
            let query = &value["refQuery"];
            let access_identity_matches = access["observationId"] == observation_id
                && access["principal"] == principal
                && access["repository"] == repository
                && access["ref"] == sync.remote_branch_ref
                && access["method"] == "GET"
                && access["url"] == access_url
                && access["httpStatus"] == 200
                && access["nextPageUrl"].is_null()
                && refs.is_some_and(|refs| {
                    refs.iter().all(|item| {
                        item["ref"].as_str().is_some_and(|name| {
                            name.starts_with(&sync.remote_branch_ref)
                                && name != sync.remote_branch_ref
                        })
                    })
                });
            let query_identity_matches = query["observationId"] == observation_id
                && query["principal"] == principal
                && query["repository"] == repository
                && query["ref"] == sync.remote_branch_ref
                && query["method"] == "GET"
                && query["url"] == query_url
                && query["httpStatus"] == 404
                && query["body"]["message"] == "Not Found"
                && query["body"]["status"] == "404"
                && query["body"].get("ref").is_none()
                && query["body"].get("object").is_none();
            let fresh_after_retained_root = retained_root_timestamp
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .is_some_and(|retained_at| observed_at > retained_at);
            let collected_at = chrono::DateTime::parse_from_rfc3339(&evidence.collected_at).ok();
            let bound_at = chrono::DateTime::parse_from_rfc3339(evidence_bound_at).ok();
            let operation_at = chrono::DateTime::parse_from_rfc3339(finalization_timestamp).ok();
            let timely_for_operation = matches!(
                (collected_at, bound_at, operation_at),
                (Some(collected), Some(bound), Some(operation))
                    if collected == observed_at
                        && observed_at <= bound
                        && bound <= operation
                        && bound - observed_at <= chrono::Duration::minutes(5)
                        && observed_at <= operation
                        && operation - observed_at <= chrono::Duration::minutes(5)
            );
            if value["schemaVersion"] != 1
                || value["repository"] != repository
                || value["ref"] != sync.remote_branch_ref
                || !access_identity_matches
                || !query_identity_matches
                || !fresh_after_retained_root
                || !timely_for_operation
            {
                return Err(post_merge_sync_error(
                    root,
                    "deleted remote branch requires a fresh exact-ref 404 plus a successful accessible ref-list observation after the Retained root",
                ));
            }
        }
        PostMergeSyncRemoteBranchState::Unknown
        | PostMergeSyncRemoteBranchState::ObservedAbsent => {
            return Err(post_merge_sync_error(
                root,
                "unknown remote branch observation cannot finalize resources",
            ));
        }
    }
    Ok(())
}

pub(super) enum SelectedDelegatedEvidence {
    Legacy(DelegatedEvidenceReceipt),
    Observation(cockpit_protocol::DelegatedEvidenceObservation),
}

impl SelectedDelegatedEvidence {
    pub(super) fn evidence(&self) -> &cockpit_protocol::DelegatedEvidence {
        match self {
            Self::Legacy(receipt) => &receipt.evidence,
            Self::Observation(observation) => &observation.receipt.evidence,
        }
    }

    pub(super) fn bound_at(&self) -> &str {
        match self {
            Self::Legacy(receipt) => &receipt.bound_at,
            Self::Observation(observation) => &observation.receipt.bound_at,
        }
    }
}

pub(super) fn validate_post_merge_sync_delegated_evidence(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let (source, synchronization, remote) = if receipt.schema_version
        == cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    {
        let selectors = sync.observation_selectors.as_ref().ok_or_else(|| {
            post_merge_sync_error(
                root,
                "schema-v4 finalization is missing observation selectors",
            )
        })?;
        let observations =
            crate::list_delegated_evidence_observations(root, &receipt.work_item_id)?;
        let select = |role: &str,
                      selector: &cockpit_protocol::DelegatedEvidenceObservationSelector|
         -> Result<SelectedDelegatedEvidence, ObserverError> {
            cockpit_protocol::validate_delegated_evidence_observation_selector(selector).map_err(
                |message| post_merge_sync_error(root, format!("{role} selector: {message}")),
            )?;
            let matches = observations
                .iter()
                .filter(|observation| observation.selector == *selector)
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return Err(post_merge_sync_error(
                    root,
                    format!("{role} observation selector must resolve exactly once"),
                ));
            }
            Ok(SelectedDelegatedEvidence::Observation(
                (*matches[0]).clone(),
            ))
        };
        (
            select("source", &selectors.source)?,
            select("sync", &selectors.sync)?,
            select("remote", &selectors.remote)?,
        )
    } else {
        let receipts = crate::list_delegated_evidence(root, &receipt.work_item_id)?;
        let select = |digest: &Digest| -> Result<SelectedDelegatedEvidence, ObserverError> {
            let matches = receipts
                .iter()
                .filter(|candidate| &candidate.evidence.digest == digest)
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return Err(post_merge_sync_error(
                    root,
                    format!("delegated evidence digest must resolve exactly once: {digest}"),
                ));
            }
            Ok(SelectedDelegatedEvidence::Legacy((*matches[0]).clone()))
        };
        (
            select(&sync.source_evidence_digest)?,
            select(&sync.sync_evidence_digest)?,
            select(&sync.remote_evidence_digest)?,
        )
    };
    let timestamp = chrono::DateTime::parse_from_rfc3339(&receipt.timestamp).map_err(|error| {
        post_merge_sync_error(root, format!("finalization timestamp is invalid: {error}"))
    })?;
    let retained_root_timestamp =
        if receipt.result.disposition == ResourceFinalizationDisposition::Deleted {
            let root_receipt = crate::read_resource_finalization_receipt(
                &crate::resource_finalization_decision_path(root, &receipt.work_item_id),
            )?;
            if root_receipt.work_item_id != receipt.work_item_id
                || root_receipt.repository_id != receipt.repository_id
                || root_receipt.result.disposition != ResourceFinalizationDisposition::Retained
            {
                return Err(post_merge_sync_error(
                    root,
                    "Deleted remote-ref evidence must follow the exact Retained finalization root",
                ));
            }
            if receipt.schema_version
                == cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
            {
                if root_receipt.schema_version != receipt.schema_version {
                    return Err(post_merge_sync_error(
                        root,
                        "schema-v4 Deleted evidence requires a schema-v4 Retained root",
                    ));
                }
                let root_sync = root_receipt.post_merge_sync.as_ref().ok_or_else(|| {
                    post_merge_sync_error(root, "Retained root is missing post-merge evidence")
                })?;
                validate_post_merge_sync_delegated_evidence(root, &root_receipt, root_sync)?;
            }
            Some(root_receipt.timestamp)
        } else {
            None
        };
    let bindings = [
        (
            &source,
            &sync.source_evidence_digest,
            sync.source_pull_request.url.as_str(),
        ),
        (
            &synchronization,
            &sync.sync_evidence_digest,
            sync.sync_pull_request.url.as_str(),
        ),
        (
            &remote,
            &sync.remote_evidence_digest,
            sync.remote_branch_ref.as_str(),
        ),
    ];
    for (selected, digest, subject) in bindings {
        let evidence = selected.evidence();
        if &evidence.digest != digest
            || evidence.provider != receipt.provider
            || evidence.subject != subject
            || evidence.validity != EvidenceValidity::Valid
            || evidence.assurance.rank() < EvidenceAssurance::ProviderVerified.rank()
        {
            return Err(post_merge_sync_error(
                root,
                format!("delegated evidence binding is insufficient for {subject}"),
            ));
        }
        let collected_at =
            chrono::DateTime::parse_from_rfc3339(&evidence.collected_at).map_err(|error| {
                post_merge_sync_error(root, format!("delegated evidence time is invalid: {error}"))
            })?;
        let bound_at =
            chrono::DateTime::parse_from_rfc3339(selected.bound_at()).map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("delegated evidence binding time is invalid: {error}"),
                )
            })?;
        if collected_at > bound_at || bound_at > timestamp {
            return Err(post_merge_sync_error(
                root,
                "delegated evidence collection and binding times must precede the finalization receipt",
            ));
        }
    }
    if receipt.provider == cockpit_protocol::gitlab_finalization::PROVIDER {
        return gitlab_finalization::validate_persisted(
            root,
            receipt,
            sync,
            [&source, &synchronization, &remote],
            retained_root_timestamp.as_deref(),
        );
    }
    let source_repository = github_repository_from_pull_request_url(&sync.source_pull_request.url)
        .map(|(repository, _)| repository)
        .ok_or_else(|| post_merge_sync_error(root, "source PR URL is not a GitHub PR URL"))?;
    validate_github_pull_request_observation(
        root,
        source.evidence(),
        &sync.source_pull_request,
        &source_repository,
        None,
    )?;
    validate_github_pull_request_observation(
        root,
        synchronization.evidence(),
        &sync.sync_pull_request,
        &source_repository,
        Some(&receipt.branch.name),
    )?;
    validate_github_remote_ref_observation(
        root,
        remote.evidence(),
        sync,
        &source_repository,
        retained_root_timestamp.as_deref(),
        remote.bound_at(),
        &receipt.timestamp,
    )?;
    Ok(())
}

pub(super) fn validate_post_merge_sync_local_state(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let expected_remote_state = match receipt.result.disposition {
        ResourceFinalizationDisposition::Retained => PostMergeSyncRemoteBranchState::Present,
        ResourceFinalizationDisposition::Deleted
            if receipt.provider == cockpit_protocol::gitlab_finalization::PROVIDER =>
        {
            PostMergeSyncRemoteBranchState::ObservedAbsent
        }
        ResourceFinalizationDisposition::Deleted => PostMergeSyncRemoteBranchState::Deleted,
        _ => {
            return Err(post_merge_sync_error(
                root,
                "post-merge sync supports only retained roots and deleted transitions",
            ));
        }
    };
    if sync.remote_branch_state != expected_remote_state {
        return Err(post_merge_sync_error(
            root,
            "delegated remote branch state does not match the finalization disposition",
        ));
    }
    if canonical_path(root)? == canonical_expected_path(&receipt.worktree.path)? {
        return Err(post_merge_sync_error(
            root,
            "post-merge sync proof must be inspected from a surviving control checkout",
        ));
    }
    let target = Path::new(&receipt.worktree.path);
    let expected_git_dir_path = Path::new(&sync.worktree_git_dir);
    let expected_git_dir = canonical_expected_path(&sync.worktree_git_dir)?;
    let records = git_worktree_records(root)?;
    let matching = records
        .iter()
        .filter(|record| {
            record
                .path
                .as_deref()
                .is_some_and(|path| worktree_paths_identical(path, target))
        })
        .collect::<Vec<_>>();
    if receipt.result.disposition == ResourceFinalizationDisposition::Retained {
        let git_dir_metadata =
            fs::symlink_metadata(expected_git_dir_path).map_err(|source| ObserverError::Read {
                path: expected_git_dir_path.to_path_buf(),
                source,
            })?;
        if git_dir_metadata.file_type().is_symlink() || !git_dir_metadata.is_dir() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree Git directory is not a real directory",
            ));
        }
        let branch_ref = format!("refs/heads/{}", receipt.branch.name);
        let ref_state = git_text(
            root,
            &[
                "for-each-ref",
                "--format=%(objectname) %(refname)",
                &branch_ref,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot determine retained local branch"))?;
        if ref_state != format!("{} {branch_ref}", receipt.branch.head_revision)
            || matching.len() != 1
            || matching[0].head.as_deref() != Some(receipt.worktree.head_revision.as_str())
            || matching[0].branch_ref.as_deref() != Some(branch_ref.as_str())
        {
            return Err(post_merge_sync_error(
                root,
                "retained branch/worktree does not match the exact local Git registration",
            ));
        }
        let actual_branch = git_text(target, &["branch", "--show-current"])
            .ok_or_else(|| post_merge_sync_error(root, "cannot read retained worktree branch"))?;
        let actual_head = git_text(target, &["rev-parse", "--verify", "HEAD"])
            .ok_or_else(|| post_merge_sync_error(root, "cannot read retained worktree HEAD"))?;
        let actual_status = git_text(target, &["status", "--porcelain", "--untracked-files=all"])
            .ok_or_else(|| {
            post_merge_sync_error(root, "cannot read retained worktree status")
        })?;
        if actual_branch != receipt.branch.name
            || actual_head != receipt.worktree.head_revision
            || !actual_status.is_empty()
        {
            return Err(post_merge_sync_error(
                root,
                "retained worktree branch, HEAD, or clean state differs from the receipt",
            ));
        }
        let target_metadata =
            fs::symlink_metadata(target).map_err(|source| ObserverError::Read {
                path: target.to_path_buf(),
                source,
            })?;
        if target_metadata.file_type().is_symlink() || !target_metadata.is_dir() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree path is not a real directory",
            ));
        }
        let git_file = target.join(".git");
        let git_file_metadata =
            fs::symlink_metadata(&git_file).map_err(|source| ObserverError::Read {
                path: git_file.clone(),
                source,
            })?;
        if git_file_metadata.file_type().is_symlink() || !git_file_metadata.is_file() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree has no regular .git file",
            ));
        }
        let git_file_contents =
            crate::read_governance_text(&git_file).map_err(|source| ObserverError::Read {
                path: git_file.clone(),
                source,
            })?;
        let git_dir_line = git_file_contents
            .trim()
            .strip_prefix("gitdir: ")
            .ok_or_else(|| {
                post_merge_sync_error(root, "retained worktree .git file is malformed")
            })?;
        let reported_git_dir = Path::new(git_dir_line);
        let reported_git_dir = if reported_git_dir.is_absolute() {
            reported_git_dir.to_path_buf()
        } else {
            git_file
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(reported_git_dir)
        };
        if canonical_path(&reported_git_dir)? != expected_git_dir {
            return Err(post_merge_sync_error(
                root,
                "retained worktree .git identity differs",
            ));
        }
    } else if receipt.result.disposition == ResourceFinalizationDisposition::Deleted
        && !local_resources_deleted(root, receipt)?
    {
        return Err(post_merge_sync_error(
            root,
            "deleted finalization still has a local branch or registered/recreated worktree",
        ));
    }
    if git_common_dir(root)? != canonical_expected_path(&sync.git_common_dir)? {
        return Err(post_merge_sync_error(
            root,
            "control checkout Git common directory differs",
        ));
    }
    Ok(())
}
