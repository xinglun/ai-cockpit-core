use chrono::{DateTime, Duration, SecondsFormat, Utc};
use cockpit_protocol::{
    DelegatedEvidence, DelegatedEvidenceObservation, FinalizationEvidenceRequest,
    PostMergeSyncEvidenceObservationSelectors, ResourceFinalizationPullRequestIdentity,
    gitlab_finalization::{
        GitlabFinalizationEvidence, GitlabFinalizationMerge, GitlabFinalizationObservation,
        GitlabFinalizationObserver, GitlabFinalizationRefState, GitlabFinalizationRole,
        GitlabFinalizationVisibility, PROVIDER, gitlab_merge_request_url,
    },
};
use serde_json::Value;

use super::*;

fn scope_error(root: &Path, detail: &str) -> ObserverError {
    post_merge_sync_error(root, format!("GitLab finalization: {detail}"))
}

fn plan_digest(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
    disposition: &ResourceFinalizationDisposition,
) -> Result<Digest, ObserverError> {
    cockpit_protocol::gitlab_finalization::plan_digest(receipt, sync, disposition)
        .map_err(|_| scope_error(root, "could not establish the finalization plan digest"))
}

fn merge_matches(
    merge: &GitlabFinalizationMerge,
    expected: &ResourceFinalizationPullRequestIdentity,
) -> bool {
    merge.url == expected.url
        && merge.iid == expected.number
        && merge.target_branch == expected.base_branch
        && merge.reviewed_head == expected.head_revision
        && merge.landing_base == expected.base_revision
        && expected.merge_commit.as_deref() == Some(merge.landed_sha.as_str())
}

fn validate_observation(
    root: &Path,
    sync: &PostMergeSyncEvidence,
    observation: &GitlabFinalizationObservation,
    disposition: &ResourceFinalizationDisposition,
) -> Result<DateTime<Utc>, ObserverError> {
    let source = &observation.source;
    let followup = &observation.synchronization;
    let first = gitlab_merge_request_url(&source.url);
    let second = gitlab_merge_request_url(&followup.url);
    let same_project = matches!((first, second),
        (Some((origin, project, source_iid)), Some((sync_origin, sync_project, sync_iid)))
            if origin == observation.origin && origin == sync_origin && project == sync_project
                && source_iid == source.iid && sync_iid == followup.iid
    );
    if !same_project
        || source.iid == followup.iid
        || !merge_matches(source, &sync.source_pull_request)
        || !merge_matches(followup, &sync.sync_pull_request)
        || source.project_id == 0
        || source.source_project_id == 0
        || followup.source_project_id == 0
        || source.project_id != followup.project_id
        || source.target_tip != followup.target_tip
        || observation.remote_project_id != followup.source_project_id
        || observation.full_ref != sync.remote_branch_ref
        || observation.full_ref != format!("refs/heads/{}", followup.branch)
        || source.branch.is_empty()
        || observation.visibility != GitlabFinalizationVisibility::CompleteExactRef
        || observation.principal.trim().is_empty()
        || observation.principal.len() > 1024
    {
        return Err(scope_error(
            root,
            "the two MRs, project, reviewed heads, landing commits or exact ref do not match",
        ));
    }
    let target_ref = format!(
        "refs/remotes/{}/{}",
        sync.sync_pull_request.base_remote, followup.target_branch
    );
    let tip = git_text(root, &["rev-parse", "--verify", &target_ref])
        .ok_or_else(|| scope_error(root, "the bound target tracking ref is unavailable"))?;
    if !valid_git_object_id(&observation.synchronization.target_tip)
        || !is_ancestor(root, &followup.landed_sha, &followup.target_tip)?
        || !is_ancestor(root, &followup.target_tip, &tip)?
    {
        return Err(scope_error(
            root,
            "the observed landing is unavailable from the bound target ref",
        ));
    }
    let state_matches = match (disposition, &observation.state, &sync.remote_branch_state) {
        (
            ResourceFinalizationDisposition::Retained,
            GitlabFinalizationRefState::Present(sha),
            PostMergeSyncRemoteBranchState::Present,
        ) => sha == &followup.reviewed_head,
        (
            ResourceFinalizationDisposition::Deleted,
            GitlabFinalizationRefState::ObservedAbsent,
            PostMergeSyncRemoteBranchState::ObservedAbsent,
        ) => true,
        _ => false,
    };
    if !state_matches {
        return Err(scope_error(
            root,
            "the exact remote ref state does not prove the requested resource disposition",
        ));
    }
    DateTime::from_timestamp(observation.observed_at_millis.div_euclid(1000), 0)
        .ok_or_else(|| scope_error(root, "invalid observation time"))
}

fn observation_metadata(
    root: &Path,
    proof: &GitlabFinalizationEvidence,
    subject: &str,
    observed_at: DateTime<Utc>,
) -> Result<(DelegatedEvidence, Vec<u8>), ObserverError> {
    let raw_bytes = serde_json::to_vec(proof)
        .map_err(|_| scope_error(root, "could not serialize provider evidence"))?;
    let digest = Digest::sha256_bytes(&raw_bytes);
    Ok((
        DelegatedEvidence {
            provider: PROVIDER.into(),
            subject: subject.into(),
            origin: proof.observation.origin.clone(),
            assurance: EvidenceAssurance::ProviderVerified,
            collected_at: observed_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            raw_evidence_ref: format!(
                ".ai/evidence/external/gitlab-{}.json",
                digest.as_str().trim_start_matches("sha256:")
            ),
            digest,
            validity: EvidenceValidity::Valid,
        },
        raw_bytes,
    ))
}

pub(super) fn capture(
    root: &Path,
    work_item_id: &str,
    input: &mut Value,
    runtime: &RuntimeContext,
    observer: &dyn GitlabFinalizationObserver,
) -> Result<(), ObserverError> {
    let terminal = input.get("receipt").is_some();
    let mut transition = if terminal {
        Some(
            serde_json::from_value::<ResourceFinalizationTransitionReceipt>(input.clone())
                .map_err(|_| scope_error(root, "invalid transition input"))?,
        )
    } else {
        None
    };
    let mut receipt: ResourceFinalizationReceipt = if let Some(transition) = &transition {
        transition.receipt.clone()
    } else {
        serde_json::from_value(input.clone())
            .map_err(|_| scope_error(root, "invalid receipt input"))?
    };
    let (contract, contract_digest) = archived_contract_digest(root, work_item_id)?;
    let bound_context = effective_resource_context(root, work_item_id, &contract)?;
    let required_disposition = if terminal {
        ResourceFinalizationDisposition::Deleted
    } else {
        ResourceFinalizationDisposition::Retained
    };
    if receipt.schema_version
        != cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
        || receipt.provider != PROVIDER
        || receipt.work_item_id != work_item_id
        || receipt.repository_id != contract.repository_id
        || receipt.contract_digest.as_ref() != Some(&contract_digest)
        || receipt.resource_context != bound_context
        || bound_context
            .as_ref()
            .is_none_or(|context| context.provider != PROVIDER)
        || receipt.result.disposition != required_disposition
    {
        return Err(scope_error(
            root,
            "receipt must match the archived GitLab Work Item and its selected phase",
        ));
    }

    let sync = receipt.post_merge_sync.as_ref().ok_or_else(|| {
        scope_error(
            root,
            "the Work Item requires two reviewed MRs and the current ref observation schema",
        )
    })?;
    let prior = if let Some(transition) = &transition {
        let (previous, _, _, seq) = resolve_resource_finalization_head(root, work_item_id)?;
        let previous_value = serde_json::to_value(&previous)
            .map_err(|_| scope_error(root, "cannot encode retained predecessor"))?;
        if previous.result.disposition != ResourceFinalizationDisposition::Retained
            || transition.sequence != seq + 1
            || transition.predecessor_receipt_digest
                != cockpit_protocol::digest_json(&previous_value)
                    .map_err(|_| scope_error(root, "cannot hash retained predecessor"))?
        {
            return Err(scope_error(
                root,
                "the cleanup must advance the exact retained predecessor",
            ));
        }
        let previous_sync = previous
            .post_merge_sync
            .as_ref()
            .ok_or_else(|| scope_error(root, "missing retained MR chain"))?;
        if previous.after != receipt.before
            || plan_digest(
                root,
                &previous,
                previous_sync,
                &ResourceFinalizationDisposition::Retained,
            )? != plan_digest(
                root,
                &receipt,
                sync,
                &ResourceFinalizationDisposition::Retained,
            )?
        {
            return Err(scope_error(
                root,
                "the cleanup plan does not match the retained MR chain and resources",
            ));
        }
        Some(previous)
    } else {
        if resource_finalization_decision_path(root, work_item_id).exists() {
            return Err(scope_error(
                root,
                "a retained Work Item record already exists",
            ));
        }
        None
    };
    require_configured_post_merge_target(root, &receipt, sync, bound_context.as_ref())?;
    validate_post_merge_layout_stages_for_schema(root, work_item_id, sync, receipt.schema_version)?;
    validate_post_merge_sync_local_state(root, &receipt, sync)?;
    let authorization_digest = super::super::task_authorization::current_gitlab_finalization_grant(
        root,
        work_item_id,
        &contract,
        runtime,
    )?;
    let plan_digest = plan_digest(root, &receipt, sync, &receipt.result.disposition)?;
    let observation = observer
        .observe_finalization(
            FinalizationEvidenceRequest {
                checkout: root,
                repository_id: &receipt.repository_id,
                work_item_id,
                contract_digest: &contract_digest,
                plan_digest: &plan_digest,
                authorization_digest: &authorization_digest,
            },
            &sync.source_pull_request,
            &sync.sync_pull_request,
        )
        .ok_or_else(|| {
            scope_error(
                root,
                "current authorization or provider observation is unverified",
            )
        })?;
    let (current_contract, current_digest) = archived_contract_digest(root, work_item_id)?;
    if current_digest != contract_digest
        || super::super::task_authorization::current_gitlab_finalization_grant(
            root,
            work_item_id,
            &current_contract,
            runtime,
        )? != authorization_digest
    {
        return Err(scope_error(
            root,
            "the archived Contract or task authorization changed during observation",
        ));
    }
    let current_context = effective_resource_context(root, work_item_id, &current_contract)?;
    if current_context != bound_context {
        return Err(scope_error(
            root,
            "the archived resource context changed during observation",
        ));
    }
    require_configured_post_merge_target(root, &receipt, sync, current_context.as_ref())?;
    let observed_at = validate_observation(root, sync, &observation, &required_disposition)?;
    let current = Utc::now();
    let previous_time = prior
        .as_ref()
        .map(|previous| DateTime::parse_from_rfc3339(&previous.timestamp))
        .transpose()
        .map_err(|_| scope_error(root, "invalid retained predecessor timestamp"))?;
    if observed_at > current
        || current - observed_at > Duration::minutes(5)
        || previous_time.is_some_and(|previous| observed_at <= previous)
    {
        return Err(scope_error(
            root,
            "provider observation has expired or predates the retained record",
        ));
    }

    let create = |role, subject: &str| -> Result<DelegatedEvidenceObservation, ObserverError> {
        let proof = GitlabFinalizationEvidence {
            schema_version: 1,
            role,
            repository_id: receipt.repository_id.clone(),
            work_item_id: work_item_id.into(),
            contract_digest: contract_digest.clone(),
            plan_digest: plan_digest.clone(),
            authorization_digest: authorization_digest.clone(),
            observation: observation.clone(),
        };
        let (metadata, bytes) = observation_metadata(root, &proof, subject, observed_at)?;
        super::super::import_verified_delegated_evidence_observation(
            root,
            work_item_id,
            &metadata,
            &bytes,
            runtime,
        )
    };
    let remote = create(GitlabFinalizationRole::Remote, &sync.remote_branch_ref)?;
    let (source, followup, source_digest, followup_digest) = if let Some(prior) = prior {
        let prior_sync = prior
            .post_merge_sync
            .ok_or_else(|| scope_error(root, "missing retained MR chain"))?;
        let selectors = prior_sync
            .observation_selectors
            .ok_or_else(|| scope_error(root, "missing retained observation selectors"))?;
        (
            selectors.source,
            selectors.sync,
            prior_sync.source_evidence_digest,
            prior_sync.sync_evidence_digest,
        )
    } else {
        let source = create(
            GitlabFinalizationRole::Source,
            &sync.source_pull_request.url,
        )?;
        let followup = create(
            GitlabFinalizationRole::Synchronization,
            &sync.sync_pull_request.url,
        )?;
        (
            source.selector,
            followup.selector,
            source.receipt.evidence.digest,
            followup.receipt.evidence.digest,
        )
    };
    let sync = receipt
        .post_merge_sync
        .as_mut()
        .ok_or_else(|| scope_error(root, "missing MR chain"))?;
    sync.source_evidence_digest = source_digest;
    sync.sync_evidence_digest = followup_digest;
    sync.remote_evidence_digest = remote.receipt.evidence.digest;
    sync.observation_selectors = Some(PostMergeSyncEvidenceObservationSelectors {
        source,
        sync: followup,
        remote: remote.selector,
    });
    receipt.timestamp = Utc::now().to_rfc3339_opts(SecondsFormat::AutoSi, true);
    *input = if let Some(transition) = &mut transition {
        transition.receipt = receipt;
        serde_json::to_value(transition)
    } else {
        serde_json::to_value(&receipt)
    }
    .map_err(|_| scope_error(root, "cannot encode bound Work Item finalization"))?;
    Ok(())
}

pub(super) fn validate_persisted(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
    roles: [&SelectedDelegatedEvidence; 3],
    retained_at: Option<&str>,
) -> Result<(), ObserverError> {
    let load = |selected: &SelectedDelegatedEvidence,
                role,
                disposition|
     -> Result<GitlabFinalizationEvidence, ObserverError> {
        let SelectedDelegatedEvidence::Observation(_) = selected else {
            return Err(scope_error(
                root,
                "GitLab finalization requires immutable observation selectors",
            ));
        };
        let metadata = selected.evidence();
        let proof: GitlabFinalizationEvidence =
            serde_json::from_value(delegated_raw_json(root, metadata)?)
                .map_err(|_| scope_error(root, "invalid typed persisted GitLab observation"))?;
        let observed = validate_observation(root, sync, &proof.observation, &disposition)?;
        let bound_at = DateTime::parse_from_rfc3339(selected.bound_at())
            .map_err(|_| scope_error(root, "invalid observation binding timestamp"))?;
        if proof.schema_version != 1
            || proof.role != role
            || proof.repository_id != receipt.repository_id
            || proof.work_item_id != receipt.work_item_id
            || receipt.contract_digest.as_ref() != Some(&proof.contract_digest)
            || proof.plan_digest != plan_digest(root, receipt, sync, &disposition)?
            || metadata.origin != proof.observation.origin
            || metadata.collected_at != observed.to_rfc3339_opts(SecondsFormat::Secs, true)
            || bound_at.signed_duration_since(observed) > Duration::minutes(5)
        {
            return Err(scope_error(
                root,
                "persisted observation is expired, reused or bound to another Work Item plan",
            ));
        }
        Ok(proof)
    };
    let remote = load(
        roles[2],
        GitlabFinalizationRole::Remote,
        receipt.result.disposition.clone(),
    )?;
    let previous_sync = PostMergeSyncEvidence {
        remote_branch_state: PostMergeSyncRemoteBranchState::Present,
        ..sync.clone()
    };
    let load_retained = |selected: &SelectedDelegatedEvidence,
                         role|
     -> Result<GitlabFinalizationEvidence, ObserverError> {
        let mut on_retained = receipt.clone();
        on_retained.result.disposition = ResourceFinalizationDisposition::Retained;
        load_retained_merge(root, &on_retained, &previous_sync, selected, role)
    };
    for (selected, role) in [
        (roles[0], GitlabFinalizationRole::Source),
        (roles[1], GitlabFinalizationRole::Synchronization),
    ] {
        let proof = load_retained(selected, role)?;
        let same_merge = |first: &GitlabFinalizationMerge, second: &GitlabFinalizationMerge| {
            GitlabFinalizationMerge {
                target_tip: second.target_tip.clone(),
                ..first.clone()
            } == *second
        };
        if proof.authorization_digest != remote.authorization_digest
            || proof.observation.origin != remote.observation.origin
            || proof.observation.principal != remote.observation.principal
            || !same_merge(&proof.observation.source, &remote.observation.source)
            || !same_merge(
                &proof.observation.synchronization,
                &remote.observation.synchronization,
            )
        {
            return Err(scope_error(
                root,
                "persisted MR/ref observations have different authority or describe different merges",
            ));
        }
    }
    let observed =
        DateTime::from_timestamp(remote.observation.observed_at_millis.div_euclid(1000), 0)
            .ok_or_else(|| scope_error(root, "invalid ref time"))?;
    let finalization = DateTime::parse_from_rfc3339(&receipt.timestamp)
        .map_err(|_| scope_error(root, "invalid finalization time"))?;
    let (contract, _) = archived_contract_digest(root, &receipt.work_item_id)?;
    super::super::task_authorization::validate_persisted_gitlab_finalization_grant(
        root,
        &receipt.work_item_id,
        &contract,
        &RuntimeContext {
            runtime_version: receipt.runtime_version.clone(),
            runtime_digest: receipt.runtime_digest.clone(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        },
        finalization,
        &remote.authorization_digest,
    )?;
    if finalization.signed_duration_since(observed) > Duration::minutes(5)
        || retained_at
            .is_some_and(|at| DateTime::parse_from_rfc3339(at).map_or(true, |at| observed <= at))
    {
        return Err(scope_error(
            root,
            "ref observation is not fresh for the selected finalization",
        ));
    }
    Ok(())
}

fn load_retained_merge(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
    selected: &SelectedDelegatedEvidence,
    role: GitlabFinalizationRole,
) -> Result<GitlabFinalizationEvidence, ObserverError> {
    let metadata = selected.evidence();
    let proof: GitlabFinalizationEvidence =
        serde_json::from_value(delegated_raw_json(root, metadata)?)
            .map_err(|_| scope_error(root, "invalid retained GitLab MR observation"))?;
    let state = &ResourceFinalizationDisposition::Retained;
    let observed = validate_observation(root, sync, &proof.observation, state)?;
    let bound = DateTime::parse_from_rfc3339(selected.bound_at())
        .map_err(|_| scope_error(root, "invalid retained MR observation binding time"))?;
    if proof.schema_version != 1
        || proof.role != role
        || proof.repository_id != receipt.repository_id
        || proof.work_item_id != receipt.work_item_id
        || receipt.contract_digest.as_ref() != Some(&proof.contract_digest)
        || proof.plan_digest != plan_digest(root, receipt, sync, state)?
        || metadata.origin != proof.observation.origin
        || metadata.collected_at != observed.to_rfc3339_opts(SecondsFormat::Secs, true)
        || bound.signed_duration_since(observed) > Duration::minutes(5)
    {
        return Err(scope_error(
            root,
            "persisted MR observation does not match the retained plan",
        ));
    }
    Ok(proof)
}
