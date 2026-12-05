use std::{num::NonZeroU64, path::Path};

use cockpit_git::{GitRepository, with_read_only_observation};
use cockpit_protocol::{
    FinalizationEvidenceRequest, ResourceFinalizationPullRequestIdentity,
    gitlab_finalization::{
        GitlabFinalizationMerge, GitlabFinalizationObservation, GitlabFinalizationObserver,
        GitlabFinalizationRefState, GitlabFinalizationVisibility,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_GIT_BYTES: usize = 4096;
pub const OBSERVE_TOOL: &str = "gitlab_merge_observe";
pub const OBSERVE_ABOUT: &str =
    "Observe a host-bound GitLab merge request without changing authorization.";
pub const OBSERVE_IID: &str = "mergeRequestIid";
pub const OBSERVE_IID_HELP: &str = "Positive merge request IID from the trusted host binding";

pub struct GitlabObservationHost<'a> {
    pub checkout: &'a Path,
    pub scope: &'a GitlabProjectScope,
    pub binding: GitlabMergeBinding<'a>,
    pub synchronization: Option<GitlabSynchronizationBinding<'a>>,
    pub query: &'a dyn GitlabReadOnlyQuery,
}

#[derive(Clone, Copy, Debug)]
pub struct GitlabSynchronizationBinding<'a> {
    pub merge: GitlabMergeBinding<'a>,
    pub source_branch: &'a str,
    pub sync_branch: &'a str,
    pub source_base_sha: &'a str,
    pub sync_base_sha: &'a str,
}

pub fn observe_host_merge(
    checkout: &Path,
    iid: NonZeroU64,
    host: Option<&GitlabObservationHost<'_>>,
) -> Value {
    let Some(host) = host else {
        return json!({
            "state": "unknown",
            "reasonCode": "host_unconfigured",
            "nextAction": "Keep the merge observation pending until the trusted host supplies the approved MR binding and read-only connection.",
        });
    };
    let bound_checkout = checkout.canonicalize().ok().filter(|path| {
        iid.get() == host.binding.merge_request_iid
            && host
                .checkout
                .canonicalize()
                .as_ref()
                .is_ok_and(|bound| bound == path)
    });
    let result = bound_checkout
        .ok_or(GitlabObservationUnknown::IdentityMismatch)
        .and_then(|path| {
            let principal = host
                .query
                .authenticated_principal()
                .filter(|id| !id.trim().is_empty());
            let observation = host.scope.observe_merge(&path, host.binding, host.query)?;
            let principal =
                principal.filter(|id| host.query.authenticated_principal() == Some(*id));
            let (synchronization, remote_cleanup) =
                observe_synchronization(&path, host, &observation, principal);
            Ok(json!({
                "state": "observed", "observation": observation,
                "synchronization": synchronization,
                "remoteCleanup": remote_cleanup,
            }))
        });
    match result {
        Ok(observation) => observation,
        Err(reason) => json!({
            "state": "unknown", "reasonCode": reason, "nextAction": reason.next_action(),
        }),
    }
}

fn observe_synchronization(
    checkout: &Path,
    host: &GitlabObservationHost<'_>,
    source: &GitlabMergeObservation,
    principal: Option<&str>,
) -> (Value, Value) {
    let unconfirmed = || unknown_remote_ref("synchronization_unverified");
    let Some(binding) = host.synchronization else {
        return (
            json!({
                "state": "unknown", "reasonCode": "synchronization_binding_missing",
                "nextAction": "Keep synchronization pending until the trusted host supplies the separate MR, branch names, and exact landing bases.",
            }),
            unconfirmed(),
        );
    };
    let sync = match verify_synchronization(checkout, host, binding, source) {
        Ok(sync) => sync,
        Err(reason) => {
            return (
                json!({
                    "state": "unknown", "reasonCode": reason, "nextAction": reason.next_action(),
                }),
                unconfirmed(),
            );
        }
    };
    let full_ref = format!("refs/heads/{}", binding.sync_branch);
    let remote_cleanup = observe_remote_ref(
        host.query,
        principal,
        GitlabProjectRefSubject {
            origin: &sync.origin,
            project_id: sync.source_project_id,
            full_ref: &full_ref,
            source,
            synchronization: &sync,
            source_landing_base: binding.source_base_sha,
            sync_landing_base: binding.sync_base_sha,
        },
    );
    (
        json!({
            "state": "observed",
            "observation": sync,
            "sourceLandingBaseSha": binding.source_base_sha,
            "syncLandingBaseSha": binding.sync_base_sha,
            "reviewedForkSha": source.reviewed_source_sha,
        }),
        remote_cleanup,
    )
}

fn observe_remote_ref(
    query: &dyn GitlabReadOnlyQuery,
    principal: Option<&str>,
    subject: GitlabProjectRefSubject<'_>,
) -> Value {
    let Some(principal) = principal else {
        return unknown_remote_ref("trusted_ref_identity_unverified");
    };
    let observation = match verified_project_ref(query, principal, subject) {
        Ok(observation) => observation,
        Err(reason) => return unknown_remote_ref(reason),
    };
    let mut observed = json!({
        "origin": subject.origin,
        "projectId": subject.project_id,
        "ref": subject.full_ref,
        "deletionProven": false,
    });
    match observation {
        GitlabRefObservation::Present(sha)
            if valid_sha(sha) && sha.len() == subject.synchronization.reviewed_source_sha.len() =>
        {
            observed["state"] = json!("present");
            observed["sha"] = json!(sha);
            observed["matchesReviewedHead"] =
                json!(sha == subject.synchronization.reviewed_source_sha);
        }
        GitlabRefObservation::Absent => {
            observed["state"] = json!("observed_absent");
            observed["nextAction"] =
                json!("Keep cleanup pending if the operation requires a receipt proving deletion.");
        }
        _ => return unknown_remote_ref("trusted_ref_result_unverified"),
    }
    observed
}

fn verified_project_ref<'a>(
    query: &'a dyn GitlabReadOnlyQuery,
    principal: &str,
    subject: GitlabProjectRefSubject<'a>,
) -> Result<GitlabRefObservation<'a>, &'static str> {
    let same_connection = || {
        query.authenticated_origin() == subject.origin
            && query.authenticated_principal() == Some(principal)
    };
    if principal.trim().is_empty() || !same_connection() {
        return Err("trusted_ref_identity_unverified");
    }
    let witness = query
        .observe_project_ref(subject)
        .map_err(|_| "trusted_ref_query_unavailable")?;
    if !same_connection() || witness.principal != principal || witness.subject != subject {
        return Err("trusted_ref_binding_mismatch");
    }
    if witness.visibility != GitlabRefVisibility::VerifiedCompleteExactRef {
        return Err("trusted_ref_visibility_unverified");
    }
    match witness.observation {
        GitlabRefObservation::Absent => Ok(witness.observation),
        GitlabRefObservation::Present(sha)
            if valid_sha(sha) && sha.len() == subject.synchronization.reviewed_source_sha.len() =>
        {
            Ok(witness.observation)
        }
        _ => Err("trusted_ref_result_unverified"),
    }
}

fn unknown_remote_ref(reason: &str) -> Value {
    json!({
        "state": "unknown",
        "verification": "unverified",
        "reasonCode": reason,
        "nextAction": "Recheck the same project and exact ref through the trusted host. Keep cleanup pending until its authorized path supplies an independent receipt.",
    })
}

fn verify_synchronization(
    checkout: &Path,
    host: &GitlabObservationHost<'_>,
    binding: GitlabSynchronizationBinding<'_>,
    source: &GitlabMergeObservation,
) -> Result<GitlabMergeObservation, GitlabObservationUnknown> {
    use GitlabObservationUnknown::*;

    if binding.merge.merge_request_iid == source.merge_request_iid
        || binding.merge.reviewed_source_sha == source.reviewed_source_sha
        || !valid_ref_piece(binding.source_branch)
        || !valid_ref_piece(binding.sync_branch)
        || !valid_sha(binding.source_base_sha)
        || !valid_sha(binding.sync_base_sha)
    {
        return Err(InvalidBinding);
    }
    let sync = host
        .scope
        .observe_merge(checkout, binding.merge, host.query)?;
    if source.source_branch.as_deref() != Some(binding.source_branch)
        || sync.source_branch.as_deref() != Some(binding.sync_branch)
    {
        return Err(IdentityMismatch);
    }
    if source.target_tip != sync.target_tip {
        return Err(LocalTargetUnconfirmed);
    }
    if source.squash_sha.is_some() || sync.squash_sha.is_some() {
        return Err(SynchronizationChainUnconfirmed);
    }

    with_read_only_observation(|| {
        let repository = GitRepository::discover(checkout).map_err(|_| LocalTargetUnconfirmed)?;
        if repository.root().canonicalize().as_deref().ok() != Some(checkout) {
            return Err(LocalTargetUnconfirmed);
        }
        let parents = |revision| {
            repository
                .commit_parent_oids_bounded(revision, MAX_GIT_BYTES)
                .map_err(|_| SynchronizationChainUnconfirmed)
        };
        let original_fork = &source.reviewed_source_sha;
        if parents(&source.result_sha)? != [binding.source_base_sha, original_fork]
            || parents(&sync.result_sha)? != [binding.sync_base_sha, &sync.reviewed_source_sha]
            || !repository
                .is_ancestor_bounded(&source.result_sha, binding.sync_base_sha, MAX_GIT_BYTES)
                .map_err(|_| SynchronizationChainUnconfirmed)?
            || !repository
                .has_exact_merge_base_bounded(
                    binding.sync_base_sha,
                    &sync.reviewed_source_sha,
                    original_fork,
                    MAX_GIT_BYTES,
                )
                .map_err(|_| SynchronizationChainUnconfirmed)?
        {
            return Err(SynchronizationChainUnconfirmed);
        }
        let current_target = repository
            .exact_commit_ref_bounded(&host.scope.tracking_ref(), MAX_GIT_BYTES)
            .map_err(|_| LocalTargetUnconfirmed)?;
        if current_target != sync.target_tip {
            return Err(LocalTargetUnconfirmed);
        }
        Ok(sync)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitlabFinalizationTarget<'a> {
    pub origin: &'a str,
    pub target_project_id: NonZeroU64,
    pub source_project_id: NonZeroU64,
    pub merge_request_iid: NonZeroU64,
    pub reviewed_source_sha: &'a str,
    pub target_ref: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitlabFinalizationBinding<'a> {
    pub request: FinalizationEvidenceRequest<'a>,
    pub target: GitlabFinalizationTarget<'a>,
}

pub trait GitlabFinalizationAuthority {
    fn verified_binding(&self) -> Option<GitlabFinalizationBinding<'_>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitlabFinalizationEvidenceError {
    AuthorizationUnavailable,
    AuthorizationMismatch,
    HostUnavailable,
    HostBindingMismatch,
    ObservationUnconfirmed(GitlabObservationUnknown),
}

#[derive(Debug)]
pub struct BoundGitlabFinalizationEvidence<'a> {
    binding: GitlabFinalizationBinding<'a>,
    observation: GitlabMergeObservation,
}

impl<'a> BoundGitlabFinalizationEvidence<'a> {
    pub fn binding(&self) -> GitlabFinalizationBinding<'a> {
        self.binding
    }

    pub fn observation(&self) -> &GitlabMergeObservation {
        &self.observation
    }
}

pub fn bind_gitlab_finalization_evidence<'a>(
    current: GitlabFinalizationBinding<'a>,
    authority: Option<&dyn GitlabFinalizationAuthority>,
    host: Option<&GitlabObservationHost<'_>>,
) -> Result<BoundGitlabFinalizationEvidence<'a>, GitlabFinalizationEvidenceError> {
    use GitlabFinalizationEvidenceError::*;

    let verified = authority
        .and_then(|authority| authority.verified_binding())
        .ok_or(AuthorizationUnavailable)?;
    if verified != current
        || current.request.repository_id.trim().is_empty()
        || current.request.work_item_id.trim().is_empty()
    {
        return Err(AuthorizationMismatch);
    }

    let host = host.ok_or(HostUnavailable)?;
    let checkout = current
        .request
        .checkout
        .canonicalize()
        .map_err(|_| HostBindingMismatch)?;
    let target = current.target;
    if !host
        .checkout
        .canonicalize()
        .is_ok_and(|host_checkout| host_checkout == checkout)
        || target.origin != host.scope.origin
        || target.target_project_id.get() != host.scope.target_project_id
        || target.source_project_id.get() != host.binding.source_project_id
        || target.merge_request_iid.get() != host.binding.merge_request_iid
        || target.reviewed_source_sha != host.binding.reviewed_source_sha
        || target.target_ref != host.scope.tracking_ref()
    {
        return Err(HostBindingMismatch);
    }

    let is_checkout_root = with_read_only_observation(|| {
        GitRepository::discover(checkout.as_path()).is_ok_and(|repository| {
            repository
                .root()
                .canonicalize()
                .is_ok_and(|root| root == checkout)
        })
    });
    if !is_checkout_root {
        return Err(HostBindingMismatch);
    }

    let observation = host
        .scope
        .observe_merge(&checkout, host.binding, host.query)
        .map_err(ObservationUnconfirmed)?;
    Ok(BoundGitlabFinalizationEvidence {
        binding: current,
        observation,
    })
}

pub struct GitlabFinalizationHost<'a> {
    pub observation: &'a GitlabObservationHost<'a>,
    pub authority: &'a dyn GitlabFinalizationAuthority,
}

impl GitlabFinalizationObserver for GitlabFinalizationHost<'_> {
    fn observe_finalization(
        &self,
        request: FinalizationEvidenceRequest<'_>,
        source: &ResourceFinalizationPullRequestIdentity,
        synchronization: &ResourceFinalizationPullRequestIdentity,
    ) -> Option<GitlabFinalizationObservation> {
        let approved = self.authority.verified_binding()?;
        if approved.request != request {
            return None;
        }
        let host = self.observation;
        let principal = host.query.authenticated_principal()?;
        let evidence =
            bind_gitlab_finalization_evidence(approved, Some(self.authority), Some(host)).ok()?;
        let source_observation = evidence.observation();
        let checkout = request.checkout.canonicalize().ok()?;
        let binding = host.synchronization?;
        let same_principal = || host.query.authenticated_principal() == Some(principal);
        if !same_principal() {
            return None;
        }
        let sync = verify_synchronization(&checkout, host, binding, source_observation).ok()?;
        let source_merge = finalization_merge(source_observation, binding.source_base_sha, source)?;
        let sync_merge = finalization_merge(&sync, binding.sync_base_sha, synchronization)?;
        let full_ref = format!("refs/heads/{}", binding.sync_branch);
        let observed_at_millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis()
            .try_into()
            .ok()?;
        let state = verified_project_ref(
            host.query,
            principal,
            GitlabProjectRefSubject {
                origin: &sync.origin,
                project_id: sync.source_project_id,
                full_ref: &full_ref,
                source: source_observation,
                synchronization: &sync,
                source_landing_base: binding.source_base_sha,
                sync_landing_base: binding.sync_base_sha,
            },
        )
        .ok()?;
        if self.authority.verified_binding() != Some(approved) {
            return None;
        }
        let state = match state {
            GitlabRefObservation::Present(sha) => GitlabFinalizationRefState::Present(sha.into()),
            GitlabRefObservation::Absent => GitlabFinalizationRefState::ObservedAbsent,
            GitlabRefObservation::Unverified => return None,
        };
        Some(GitlabFinalizationObservation {
            origin: sync.origin.clone(),
            source: source_merge,
            synchronization: sync_merge,
            remote_project_id: sync.source_project_id,
            full_ref,
            principal: principal.to_owned(),
            visibility: GitlabFinalizationVisibility::CompleteExactRef,
            observed_at_millis,
            state,
        })
    }
}

fn finalization_merge(
    observation: &GitlabMergeObservation,
    exact_base: &str,
    expected: &ResourceFinalizationPullRequestIdentity,
) -> Option<GitlabFinalizationMerge> {
    if observation.web_url.as_deref() != Some(expected.url.as_str())
        || observation.merge_request_iid != expected.number
        || observation.reviewed_source_sha != expected.head_revision
        || observation.target_branch != expected.base_branch
        || exact_base != expected.base_revision
        || expected.merge_commit.as_deref() != Some(observation.result_sha.as_str())
    {
        return None;
    }
    Some(GitlabFinalizationMerge {
        url: expected.url.clone(),
        project_id: observation.target_project_id,
        source_project_id: observation.source_project_id,
        iid: observation.merge_request_iid,
        branch: observation.source_branch.clone()?,
        target_branch: observation.target_branch.clone(),
        reviewed_head: observation.reviewed_source_sha.clone(),
        landing_base: exact_base.into(),
        landed_sha: observation.result_sha.clone(),
        target_tip: observation.target_tip.clone(),
    })
}

pub trait GitlabReadOnlyQuery {
    fn authenticated_origin(&self) -> &str;
    fn get_without_redirects(&self, path: &str) -> Result<Vec<u8>, GitlabQueryFailure>;

    fn authenticated_principal(&self) -> Option<&str> {
        None
    }

    fn observe_project_ref<'a>(
        &'a self,
        _subject: GitlabProjectRefSubject<'a>,
    ) -> Result<GitlabProjectRefWitness<'a>, GitlabQueryFailure> {
        Err(GitlabQueryFailure)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitlabProjectRefSubject<'a> {
    pub origin: &'a str,
    pub project_id: u64,
    pub full_ref: &'a str,
    pub source: &'a GitlabMergeObservation,
    pub synchronization: &'a GitlabMergeObservation,
    pub source_landing_base: &'a str,
    pub sync_landing_base: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitlabRefVisibility {
    VerifiedCompleteExactRef,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitlabRefObservation<'a> {
    Present(&'a str),
    Absent,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitlabProjectRefWitness<'a> {
    pub subject: GitlabProjectRefSubject<'a>,
    pub principal: &'a str,
    pub visibility: GitlabRefVisibility,
    pub observation: GitlabRefObservation<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitlabQueryFailure;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitlabProjectScope {
    origin: String,
    target_project_id: u64,
    tracking_remote: String,
    target_branch: String,
}

#[derive(Clone, Copy, Debug)]
pub struct GitlabMergeBinding<'a> {
    pub source_project_id: u64,
    pub merge_request_iid: u64,
    pub reviewed_source_sha: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitlabMergeObservation {
    pub origin: String,
    pub target_project_id: u64,
    pub source_project_id: u64,
    pub merge_request_iid: u64,
    pub reviewed_source_sha: String,
    pub target_branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    web_url: Option<String>,
    pub target_tip: String,
    pub result_sha: String,
    pub squash_sha: Option<String>,
}

#[derive(Deserialize)]
struct MergeResponse {
    project_id: u64,
    target_project_id: u64,
    source_project_id: u64,
    iid: u64,
    target_branch: String,
    source_branch: Option<String>,
    web_url: Option<String>,
    state: String,
    sha: String,
    diff_refs: DiffRefs,
    merge_commit_sha: Value,
    squash_commit_sha: Value,
}

#[derive(Deserialize)]
struct DiffRefs {
    head_sha: String,
}

#[derive(Deserialize)]
struct BranchResponse {
    name: String,
    commit: BranchCommit,
}

#[derive(Deserialize)]
struct BranchCommit {
    id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitlabObservationUnknown {
    InvalidBinding,
    UntrustedConnection,
    QueryUnavailable,
    IncompleteResponse,
    IdentityMismatch,
    MergeUnconfirmed,
    RewriteUnconfirmed,
    LocalTargetUnconfirmed,
    ResultNotReachable,
    SynchronizationChainUnconfirmed,
}

impl GitlabObservationUnknown {
    pub fn next_action(self) -> &'static str {
        match self {
            Self::InvalidBinding | Self::UntrustedConnection | Self::IdentityMismatch => {
                "Recheck the bound project, merge request, and trusted connection. Keep the result pending."
            }
            Self::LocalTargetUnconfirmed | Self::ResultNotReachable => {
                "Refresh the configured target tracking ref, then recheck. Keep the result pending."
            }
            Self::SynchronizationChainUnconfirmed => {
                "Keep synchronization pending. Recheck both reviewed heads, their exact landing bases, and the common source fork."
            }
            Self::QueryUnavailable
            | Self::IncompleteResponse
            | Self::MergeUnconfirmed
            | Self::RewriteUnconfirmed => {
                "Recheck the same merge request when its evidence is available. Keep the result pending."
            }
        }
    }
}

impl GitlabProjectScope {
    pub fn new(
        origin: &str,
        target_project_id: u64,
        tracking_remote: &str,
        target_branch: &str,
    ) -> Result<Self, GitlabObservationUnknown> {
        if !valid_origin(origin)
            || target_project_id == 0
            || !valid_ref_piece(tracking_remote)
            || !valid_ref_piece(target_branch)
            || tracking_remote.contains('/')
        {
            return Err(GitlabObservationUnknown::InvalidBinding);
        }
        Ok(Self {
            origin: origin.into(),
            target_project_id,
            tracking_remote: tracking_remote.into(),
            target_branch: target_branch.into(),
        })
    }

    fn tracking_ref(&self) -> String {
        format!(
            "refs/remotes/{}/{}",
            self.tracking_remote, self.target_branch
        )
    }

    pub fn observe_merge(
        &self,
        trusted_checkout: &Path,
        binding: GitlabMergeBinding<'_>,
        query: &dyn GitlabReadOnlyQuery,
    ) -> Result<GitlabMergeObservation, GitlabObservationUnknown> {
        use GitlabObservationUnknown::*;

        if binding.source_project_id == 0
            || binding.merge_request_iid == 0
            || !valid_sha(binding.reviewed_source_sha)
        {
            return Err(InvalidBinding);
        }
        if query.authenticated_origin() != self.origin {
            return Err(UntrustedConnection);
        }

        let prefix = format!("/api/v4/projects/{}", self.target_project_id);
        let mr: MergeResponse = read(
            query,
            &format!("{prefix}/merge_requests/{}", binding.merge_request_iid),
        )?;
        if mr.project_id != self.target_project_id
            || mr.target_project_id != self.target_project_id
            || mr.source_project_id != binding.source_project_id
            || mr.iid != binding.merge_request_iid
            || mr.target_branch != self.target_branch
            || mr.sha != binding.reviewed_source_sha
            || mr.diff_refs.head_sha != binding.reviewed_source_sha
        {
            return Err(IdentityMismatch);
        }
        if mr.state != "merged" {
            return Err(MergeUnconfirmed);
        }
        let merge = nullable_sha(&mr.merge_commit_sha)?;
        let squash = nullable_sha(&mr.squash_commit_sha)?;
        let result = merge.or(squash).ok_or(RewriteUnconfirmed)?;

        let encoded_branch = self.target_branch.replace('/', "%2F");
        let branch: BranchResponse = read(
            query,
            &format!("{prefix}/repository/branches/{encoded_branch}"),
        )?;
        if branch.name != self.target_branch {
            return Err(IdentityMismatch);
        }
        let target_tip = branch.commit.id.as_str();
        if !valid_sha(target_tip) {
            return Err(IncompleteResponse);
        }

        with_read_only_observation(|| {
            let repository =
                GitRepository::discover(trusted_checkout).map_err(|_| LocalTargetUnconfirmed)?;
            let reference = self.tracking_ref();
            let exact_target = || {
                repository
                    .exact_commit_ref_bounded(&reference, MAX_GIT_BYTES)
                    .ok()
                    .filter(|head| head == target_tip)
                    .ok_or(LocalTargetUnconfirmed)
            };
            exact_target()?;
            let ancestor =
                |before, after| repository.is_ancestor_bounded(before, after, MAX_GIT_BYTES);
            let observed_source = squash.unwrap_or(binding.reviewed_source_sha);
            for oid in [observed_source, result] {
                repository
                    .require_commit_oid_bounded(oid, MAX_GIT_BYTES)
                    .map_err(|_| RewriteUnconfirmed)?;
            }
            if !ancestor(observed_source, result).map_err(|_| RewriteUnconfirmed)? {
                return Err(RewriteUnconfirmed);
            }
            if !ancestor(result, target_tip).map_err(|_| LocalTargetUnconfirmed)? {
                return Err(ResultNotReachable);
            }
            exact_target()?;
            Ok(GitlabMergeObservation {
                origin: self.origin.clone(),
                target_project_id: self.target_project_id,
                source_project_id: binding.source_project_id,
                merge_request_iid: binding.merge_request_iid,
                reviewed_source_sha: binding.reviewed_source_sha.into(),
                target_branch: self.target_branch.clone(),
                source_branch: mr.source_branch,
                web_url: mr.web_url,
                target_tip: target_tip.to_owned(),
                result_sha: result.into(),
                squash_sha: squash.map(str::to_owned),
            })
        })
    }
}

fn read<T: DeserializeOwned>(
    query: &dyn GitlabReadOnlyQuery,
    path: &str,
) -> Result<T, GitlabObservationUnknown> {
    let bytes = query
        .get_without_redirects(path)
        .map_err(|_| GitlabObservationUnknown::QueryUnavailable)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(GitlabObservationUnknown::IncompleteResponse);
    }
    serde_json::from_slice(&bytes).map_err(|_| GitlabObservationUnknown::IncompleteResponse)
}

fn nullable_sha(value: &Value) -> Result<Option<&str>, GitlabObservationUnknown> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .filter(|value| valid_sha(value))
        .map(Some)
        .ok_or(GitlabObservationUnknown::IncompleteResponse)
}

fn valid_sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

fn valid_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    let host = if let Some((host, port)) = authority.split_once(':') {
        if port.starts_with('0')
            || !port.bytes().all(|byte| byte.is_ascii_digit())
            || port.parse::<u16>().ok().filter(|port| *port > 0).is_none()
        {
            return false;
        }
        host
    } else {
        authority
    };
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        })
}

fn valid_ref_piece(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !value.starts_with('-')
        && !value.contains("..")
        && value.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(".lock")
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
}
