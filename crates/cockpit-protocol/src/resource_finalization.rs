use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceFinalizationDisposition {
    Deleted,
    Abandoned,
    Retained,
    Blocked,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceFinalizationPullRequestState {
    Merged,
    Unmerged,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceFinalizationBranchState {
    Present,
    Deleted,
    Protected,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceFinalizationWorktreeState {
    Clean,
    Dirty,
    Removed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationPullRequestIdentity {
    pub number: u64,
    pub url: String,
    pub head_revision: String,
    pub base_branch: String,
    pub base_remote: String,
    pub base_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_commit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationBranchIdentity {
    pub name: String,
    pub remote: String,
    pub head_revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationWorktreeIdentity {
    pub worktree_id: String,
    pub path: String,
    pub branch: String,
    pub head_revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationState {
    pub pull_request: ResourceFinalizationPullRequestState,
    pub branch: ResourceFinalizationBranchState,
    pub worktree: ResourceFinalizationWorktreeState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationContext {
    pub branch: String,
    pub worktree: String,
    pub base_branch: String,
    pub base_remote: String,
    pub provider: String,
    pub pull_request: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostMergeSyncEvidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle_layout: Option<PostMergeLifecycleLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation: Option<PostMergeDocumentation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_selectors: Option<PostMergeSyncEvidenceObservationSelectors>,
    pub source_pull_request: ResourceFinalizationPullRequestIdentity,
    pub sync_pull_request: ResourceFinalizationPullRequestIdentity,
    pub source_evidence_digest: Digest,
    pub sync_evidence_digest: Digest,
    pub finish_revision: String,
    pub archive_revision: String,
    pub docs_revision: String,
    pub current_main_revision: String,
    pub remote_branch_ref: String,
    pub remote_branch_state: PostMergeSyncRemoteBranchState,
    pub remote_evidence_digest: Digest,
    pub git_common_dir: String,
    pub worktree_git_dir: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostMergeSyncEvidenceObservationSelectors {
    pub source: DelegatedEvidenceObservationSelector,
    pub sync: DelegatedEvidenceObservationSelector,
    pub remote: DelegatedEvidenceObservationSelector,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostMergeLifecycleLayout {
    Separate,
    Combined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostMergeDocumentation {
    Projected,
    Absent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostMergeSyncRemoteBranchState {
    Present,
    Deleted,
    ObservedAbsent,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinalizationEvidenceRequest<'a> {
    pub checkout: &'a std::path::Path,
    pub repository_id: &'a str,
    pub work_item_id: &'a str,
    pub contract_digest: &'a Digest,
    pub plan_digest: &'a Digest,
    pub authorization_digest: &'a Digest,
}

impl ResourceFinalizationContext {
    pub fn is_provisional(&self) -> bool {
        [
            self.base_branch.as_str(),
            self.base_remote.as_str(),
            self.provider.as_str(),
            self.pull_request.as_str(),
        ]
        .iter()
        .any(|value| *value == "unknown" || *value == "pending" || value.starts_with("pending:"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationResult {
    pub disposition: ResourceFinalizationDisposition,
    #[serde(default)]
    pub failure_codes: Vec<String>,
    #[serde(default)]
    pub unknown_codes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoricalFinalizationKind {
    SharedWorktreeRetained,
    DirectMergeNoPr,
    LegacyRuntime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalFinalization {
    pub kind: HistoricalFinalizationKind,
    pub assurance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_commit: Option<String>,
    #[serde(default)]
    pub merge_parents: Vec<String>,
    pub base_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_base_revision: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalFinalizationRecoveryReceipt {
    pub schema_version: u32,
    pub recovery_id: String,
    pub kind: String,
    pub historical_kind: HistoricalFinalizationKind,
    pub assurance: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub predecessor_path: String,
    pub predecessor_receipt_digest: Digest,
    pub base_revision: String,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    pub decided_at: String,
}

pub const HISTORICAL_FINALIZATION_RECOVERY_SCHEMA_VERSION: u32 = 1;

pub fn validate_historical_finalization_recovery(
    recovery: &HistoricalFinalizationRecoveryReceipt,
) -> Result<(), ResourceFinalizationError> {
    if recovery.schema_version != HISTORICAL_FINALIZATION_RECOVERY_SCHEMA_VERSION {
        return Err(ResourceFinalizationError::UnsupportedSchema);
    }
    for (value, field) in [
        (recovery.recovery_id.as_str(), "recoveryId"),
        (recovery.kind.as_str(), "kind"),
        (recovery.assurance.as_str(), "assurance"),
        (recovery.work_item_id.as_str(), "workItemId"),
        (recovery.repository_id.as_str(), "repositoryId"),
        (recovery.predecessor_path.as_str(), "predecessorPath"),
        (recovery.base_revision.as_str(), "baseRevision"),
        (recovery.runtime_version.as_str(), "runtimeVersion"),
        (recovery.actor.as_str(), "actor"),
        (recovery.authority_source.as_str(), "authoritySource"),
        (recovery.reason.as_str(), "reason"),
        (recovery.decided_at.as_str(), "decidedAt"),
    ] {
        validate_resource_finalization_text(value, field)?;
    }
    if recovery.kind != "historical_finalization_recovery" {
        return Err(ResourceFinalizationError::InvalidState(
            "historical recovery kind must be historical_finalization_recovery",
        ));
    }
    if recovery.assurance != "historical_low" {
        return Err(ResourceFinalizationError::InvalidState(
            "historical recovery assurance must be historical_low",
        ));
    }
    if Digest::from_str(recovery.runtime_digest.as_str()).is_err() {
        return Err(ResourceFinalizationError::InvalidDigest("runtimeDigest"));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationReceipt {
    pub schema_version: u32,
    pub receipt_id: String,
    pub operation_id: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub provider: String,
    pub pull_request: ResourceFinalizationPullRequestIdentity,
    pub branch: ResourceFinalizationBranchIdentity,
    pub worktree: ResourceFinalizationWorktreeIdentity,
    pub before: ResourceFinalizationState,
    pub after: ResourceFinalizationState,
    pub result: ResourceFinalizationResult,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub timestamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_base_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_context: Option<ResourceFinalizationContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historical: Option<HistoricalFinalization>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_merge_sync: Option<PostMergeSyncEvidence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceFinalizationTransitionReceipt {
    pub schema_version: u32,
    pub transition_id: String,
    pub sequence: u64,
    pub predecessor_receipt_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governance_append_revision: Option<String>,
    pub receipt: ResourceFinalizationReceipt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizationObservationState {
    NotRequired,
    NotObserved,
    ReceiptMissing,
    RecordCorrupt,
    IdentityMismatch,
    CleanupPending,
    Verified,
    VerifiedRetained,
    VerifiedDeleted,
    VerifiedAbandoned,
    HistoricalVerified,
    HistoricalUnverifiable,
    Unknown,
}

macro_rules! finalization_error_codes {
    ($($variant:ident => $wire:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum FinalizationErrorCode {
            $(
                #[serde(rename = $wire)]
                $variant,
            )+
        }

        impl FinalizationErrorCode {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }

            pub fn from_wire(wire: &str) -> Option<Self> {
                match wire {
                    $($wire => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

finalization_error_codes! {
    ContractMissing => "contract_missing",
    ContractInvalid => "contract_invalid",
    ReceiptMissing => "receipt_missing",
    ReceiptUnreadable => "receipt_unreadable",
    RecordCorrupt => "record_corrupt",
    UnsupportedSchema => "unsupported_schema",
    EmptyField => "empty_field",
    InvalidDigest => "invalid_digest",
    InvalidCode => "invalid_code",
    IdentityMismatch => "identity_mismatch",
    InvalidState => "invalid_state",
    InvalidDisposition => "invalid_disposition",
    ReplayMismatch => "replay_mismatch",
    TransitionForked => "transition_forked",
    TransitionStale => "transition_stale",
    CleanupPending => "cleanup_pending",
    RuntimeMismatch => "runtime_mismatch",
    BaseMismatch => "base_mismatch",
    HistoricalRecoveryRequired => "historical_recovery_required",
    HistoricalMaterialRecipeUnsupported => "historical_material_recipe_unsupported",
    HistoricalArchiveAuthorityUnavailable => "historical_archive_authority_unavailable",
    ObservationUnavailable => "observation_unavailable",
    Unknown => "unknown",
}

impl FinalizationErrorCode {
    pub fn historical_unverifiable_reason(self) -> Option<&'static str> {
        match self {
            Self::HistoricalMaterialRecipeUnsupported
            | Self::HistoricalArchiveAuthorityUnavailable => Some(self.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalizationError {
    pub code: FinalizationErrorCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizationActionId {
    InspectCurrentObservation,
    RecordFinalizationReceipt,
    VerifyFinalizationReceipt,
    InspectRecoveryConditions,
    RecordHistoricalRecovery,
    CleanupExternalResource,
    RecordCloseDecision,
    PreserveHistoricalEvidence,
    StopAndPreserveEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizationAuthorization {
    None,
    HumanRequired,
    ProviderRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizationSafety {
    ObserveOnly,
    RepositoryRecordOnly,
    ExternalCleanupRequired,
    HumanDecisionOnly,
    StopAndPreserveEvidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalizationActionProjection {
    pub id: FinalizationActionId,
    pub authorization: FinalizationAuthorization,
    pub safety: FinalizationSafety,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argv: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ResourceFinalizationError {
    #[error("resource finalization schema version must be 1")]
    UnsupportedSchema,
    #[error("resource finalization field is empty: {0}")]
    EmptyField(&'static str),
    #[error("resource finalization digest is invalid: {0}")]
    InvalidDigest(&'static str),
    #[error("resource finalization code is invalid: {0}")]
    InvalidCode(String),
    #[error("resource finalization identity mismatch: {0}")]
    IdentityMismatch(&'static str),
    #[error("resource finalization state is invalid: {0}")]
    InvalidState(&'static str),
    #[error("resource finalization disposition is invalid: {0}")]
    InvalidDisposition(&'static str),
    #[error("resource finalization replay mismatch: {0}")]
    ReplayMismatch(&'static str),
}

impl ResourceFinalizationError {
    pub fn finalization_error_code(&self) -> FinalizationErrorCode {
        match self {
            Self::UnsupportedSchema => FinalizationErrorCode::UnsupportedSchema,
            Self::EmptyField(_) => FinalizationErrorCode::EmptyField,
            Self::InvalidDigest(_) => FinalizationErrorCode::InvalidDigest,
            Self::InvalidCode(_) => FinalizationErrorCode::InvalidCode,
            Self::IdentityMismatch(_) => FinalizationErrorCode::IdentityMismatch,
            Self::InvalidState(_) => FinalizationErrorCode::InvalidState,
            Self::InvalidDisposition(_) => FinalizationErrorCode::InvalidDisposition,
            Self::ReplayMismatch(_) => FinalizationErrorCode::ReplayMismatch,
        }
    }
}

impl From<&ResourceFinalizationError> for FinalizationError {
    fn from(error: &ResourceFinalizationError) -> Self {
        Self {
            code: error.finalization_error_code(),
            diagnostic: Some(error.to_string()),
        }
    }
}

impl FinalizationError {
    pub fn from_resource_error(error: &ResourceFinalizationError) -> Self {
        Self::from(error)
    }
}

pub const RESOURCE_FINALIZATION_SCHEMA_VERSION: u32 = 1;
pub const RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION: u32 = 2;
pub const RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION: u32 = 3;
pub const RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION: u32 = 4;

impl ResourceFinalizationReceipt {
    pub fn is_post_merge_sync(&self) -> bool {
        matches!(
            self.schema_version,
            RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION
                | RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION
                | RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
        )
    }

    pub fn requires_configured_post_merge_base(&self) -> bool {
        self.schema_version == RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
            && self
                .post_merge_sync
                .as_ref()
                .is_some_and(|sync| !legacy_post_merge_base(&sync.sync_pull_request))
    }
}

fn legacy_post_merge_base(identity: &ResourceFinalizationPullRequestIdentity) -> bool {
    identity.base_branch == "main" && identity.base_remote == "origin"
}

pub const RESOURCE_FINALIZATION_CODE_DIRTY_WORKTREE: &str = "dirty_worktree";
pub const RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST: &str = "unmerged_pull_request";
pub const RESOURCE_FINALIZATION_CODE_PROTECTED_BRANCH: &str = "protected_branch";
pub const RESOURCE_FINALIZATION_CODE_AMBIGUOUS_STATE: &str = "ambiguous_state";
pub const RESOURCE_FINALIZATION_CODE_PROVIDER_UNAVAILABLE: &str = "provider_unavailable";

fn validate_post_merge_sync_revision(
    value: &str,
    field: &'static str,
) -> Result<(), ResourceFinalizationError> {
    validate_resource_finalization_text(value, field)?;
    if !matches!(value.len(), 40 | 64) || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ResourceFinalizationError::InvalidState(field));
    }
    Ok(())
}

fn validate_post_merge_sync_receipt(
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ResourceFinalizationError> {
    if receipt.historical.is_some() {
        return Err(ResourceFinalizationError::InvalidState(
            "post-merge sync receipts cannot be historical",
        ));
    }
    if receipt.result.disposition != ResourceFinalizationDisposition::Retained
        && receipt.result.disposition != ResourceFinalizationDisposition::Deleted
    {
        return Err(ResourceFinalizationError::InvalidDisposition(
            "post-merge sync receipt must be retained or deleted",
        ));
    }
    if sync.source_pull_request.number == 0
        || sync.sync_pull_request.number == 0
        || sync.source_pull_request.number == sync.sync_pull_request.number
        || sync.source_pull_request.url == sync.sync_pull_request.url
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "post-merge sync requires two distinct pull requests",
        ));
    }
    for (identity, prefix) in [
        (&sync.source_pull_request, "postMergeSync.sourcePullRequest"),
        (&sync.sync_pull_request, "postMergeSync.syncPullRequest"),
    ] {
        for value in [
            identity.url.as_str(),
            identity.base_branch.as_str(),
            identity.base_remote.as_str(),
        ] {
            validate_resource_finalization_text(value, "postMergeSync.pullRequest")?;
        }
        validate_post_merge_sync_revision(
            &identity.head_revision,
            if prefix == "postMergeSync.sourcePullRequest" {
                "postMergeSync.sourcePullRequest.headRevision"
            } else {
                "postMergeSync.syncPullRequest.headRevision"
            },
        )?;
        validate_post_merge_sync_revision(
            &identity.base_revision,
            if prefix == "postMergeSync.sourcePullRequest" {
                "postMergeSync.sourcePullRequest.baseRevision"
            } else {
                "postMergeSync.syncPullRequest.baseRevision"
            },
        )?;
        let merge_commit =
            identity
                .merge_commit
                .as_deref()
                .ok_or(ResourceFinalizationError::InvalidState(
                    "post-merge sync PR requires mergeCommit",
                ))?;
        validate_post_merge_sync_revision(
            merge_commit,
            if prefix == "postMergeSync.sourcePullRequest" {
                "postMergeSync.sourcePullRequest.mergeCommit"
            } else {
                "postMergeSync.syncPullRequest.mergeCommit"
            },
        )?;
    }
    if sync.source_pull_request.base_branch != sync.sync_pull_request.base_branch
        || sync.source_pull_request.base_remote != sync.sync_pull_request.base_remote
        || (!legacy_post_merge_base(&sync.sync_pull_request)
            && !receipt.requires_configured_post_merge_base())
        || (receipt.requires_configured_post_merge_base()
            && receipt
                .resource_context
                .as_ref()
                .is_none_or(ResourceFinalizationContext::is_provisional))
        || (receipt.requires_configured_post_merge_base()
            && receipt.branch.name == sync.sync_pull_request.base_branch)
        || (receipt.schema_version == RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION
            && sync.sync_pull_request.base_revision
                != sync
                    .source_pull_request
                    .merge_commit
                    .as_deref()
                    .unwrap_or_default())
        || sync.sync_pull_request.merge_commit.as_deref()
            != Some(sync.current_main_revision.as_str())
        || receipt.pull_request != sync.source_pull_request
        || receipt.branch.head_revision != sync.sync_pull_request.head_revision
        || receipt.branch.remote != sync.sync_pull_request.base_remote
        || receipt.worktree.head_revision != sync.sync_pull_request.head_revision
        || sync.docs_revision != sync.sync_pull_request.head_revision
        || sync.remote_branch_ref != format!("refs/heads/{}", receipt.branch.name)
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "post-merge sync identities do not form one reviewed merge chain",
        ));
    }
    for (value, field) in [
        (
            sync.finish_revision.as_str(),
            "postMergeSync.finishRevision",
        ),
        (
            sync.archive_revision.as_str(),
            "postMergeSync.archiveRevision",
        ),
        (sync.docs_revision.as_str(), "postMergeSync.docsRevision"),
        (
            sync.current_main_revision.as_str(),
            "postMergeSync.currentMainRevision",
        ),
    ] {
        validate_post_merge_sync_revision(value, field)?;
    }
    let distinct = sync.finish_revision != sync.archive_revision
        && sync.archive_revision != sync.docs_revision
        && sync.finish_revision != sync.docs_revision;
    if receipt.schema_version == RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION {
        if sync.lifecycle_layout.is_some() || sync.documentation.is_some() || !distinct {
            return Err(ResourceFinalizationError::InvalidState(
                "schema-v2 requires distinct finish, archive, and docs stages without layout options",
            ));
        }
    } else {
        let valid_lifecycle = match sync.lifecycle_layout {
            Some(PostMergeLifecycleLayout::Separate) => {
                sync.finish_revision != sync.archive_revision
            }
            Some(PostMergeLifecycleLayout::Combined) => {
                sync.finish_revision == sync.archive_revision
            }
            None => false,
        };
        let valid_docs = match sync.documentation {
            Some(PostMergeDocumentation::Projected) => {
                sync.docs_revision != sync.archive_revision
                    && sync.docs_revision != sync.finish_revision
            }
            Some(PostMergeDocumentation::Absent) => sync.docs_revision == sync.archive_revision,
            None => false,
        };
        if !valid_lifecycle || !valid_docs {
            return Err(ResourceFinalizationError::InvalidState(
                "schema-v3/v4 requires an explicit consistent lifecycle layout and documentation mode",
            ));
        }
    }
    if receipt.schema_version == RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION {
        let selectors =
            sync.observation_selectors
                .as_ref()
                .ok_or(ResourceFinalizationError::InvalidState(
                    "schema-v4 requires exact source, sync, and remote observation selectors",
                ))?;
        for selector in [&selectors.source, &selectors.sync, &selectors.remote] {
            validate_delegated_evidence_observation_selector(selector)
                .map_err(ResourceFinalizationError::InvalidState)?;
        }
        if selectors.source.observation_digest == selectors.sync.observation_digest
            || selectors.source.observation_digest == selectors.remote.observation_digest
            || selectors.sync.observation_digest == selectors.remote.observation_digest
            || selectors.source.receipt_digest == selectors.sync.receipt_digest
            || selectors.source.receipt_digest == selectors.remote.receipt_digest
            || selectors.sync.receipt_digest == selectors.remote.receipt_digest
        {
            return Err(ResourceFinalizationError::IdentityMismatch(
                "schema-v4 observation selectors must identify three distinct receipts",
            ));
        }
    } else if sync.observation_selectors.is_some() {
        return Err(ResourceFinalizationError::InvalidState(
            "observation selectors are supported only by schema-v4 finalization receipts",
        ));
    }
    for digest in [
        &sync.source_evidence_digest,
        &sync.sync_evidence_digest,
        &sync.remote_evidence_digest,
    ] {
        if Digest::from_str(digest.as_str()).is_err() {
            return Err(ResourceFinalizationError::InvalidDigest(
                "postMergeSync.evidenceDigest",
            ));
        }
    }
    if sync.source_evidence_digest == sync.sync_evidence_digest
        || sync.source_evidence_digest == sync.remote_evidence_digest
        || sync.sync_evidence_digest == sync.remote_evidence_digest
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "post-merge sync evidence digests must identify distinct observations",
        ));
    }
    for (value, field) in [
        (sync.git_common_dir.as_str(), "postMergeSync.gitCommonDir"),
        (
            sync.worktree_git_dir.as_str(),
            "postMergeSync.worktreeGitDir",
        ),
    ] {
        validate_resource_finalization_text(value, field)?;
        if !PathBuf::from(value).is_absolute() {
            return Err(ResourceFinalizationError::InvalidState(field));
        }
    }
    match receipt.result.disposition {
        ResourceFinalizationDisposition::Retained => {
            if sync.remote_branch_state != PostMergeSyncRemoteBranchState::Present
                || receipt.after.branch != ResourceFinalizationBranchState::Present
                || receipt.after.worktree != ResourceFinalizationWorktreeState::Clean
            {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "retained post-merge sync must bind present provider and local resources",
                ));
            }
        }
        ResourceFinalizationDisposition::Deleted => {
            let expected = if receipt.provider == gitlab_finalization::PROVIDER {
                PostMergeSyncRemoteBranchState::ObservedAbsent
            } else {
                PostMergeSyncRemoteBranchState::Deleted
            };
            if sync.remote_branch_state != expected
                || receipt.after.branch != ResourceFinalizationBranchState::Deleted
                || receipt.after.worktree != ResourceFinalizationWorktreeState::Removed
            {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "deleted post-merge sync must bind deleted provider and local resources",
                ));
            }
        }
        _ => unreachable!("post-merge sync disposition was checked above"),
    }
    Ok(())
}
pub const RESOURCE_FINALIZATION_CODE_PARTIAL_CLEANUP: &str = "partial_cleanup";

fn validate_resource_finalization_text(
    value: &str,
    field: &'static str,
) -> Result<(), ResourceFinalizationError> {
    if value.trim().is_empty() {
        Err(ResourceFinalizationError::EmptyField(field))
    } else {
        Ok(())
    }
}

fn validate_resource_finalization_revision(
    value: &str,
    field: &'static str,
) -> Result<(), ResourceFinalizationError> {
    validate_resource_finalization_text(value, field)
}

fn validate_resource_finalization_code(code: &str) -> Result<(), ResourceFinalizationError> {
    if code.is_empty()
        || !code.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
    {
        return Err(ResourceFinalizationError::InvalidCode(code.into()));
    }
    Ok(())
}

fn validate_resource_finalization_codes(codes: &[String]) -> Result<(), ResourceFinalizationError> {
    for code in codes {
        validate_resource_finalization_code(code)?;
    }
    Ok(())
}

fn validate_resource_finalization_state(
    state: &ResourceFinalizationState,
) -> Result<(), ResourceFinalizationError> {
    if matches!(
        state.pull_request,
        ResourceFinalizationPullRequestState::Unknown
    ) && !matches!(state.branch, ResourceFinalizationBranchState::Unknown)
        && !matches!(state.worktree, ResourceFinalizationWorktreeState::Unknown)
    {
        return Err(ResourceFinalizationError::InvalidState(
            "unknown pull request state must carry an unknown branch or worktree state",
        ));
    }
    Ok(())
}

fn validate_resource_finalization_identity(
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ResourceFinalizationError> {
    for (value, field) in [
        (receipt.receipt_id.as_str(), "receiptId"),
        (receipt.operation_id.as_str(), "operationId"),
        (receipt.repository_id.as_str(), "repositoryId"),
        (receipt.work_item_id.as_str(), "workItemId"),
        (receipt.runtime_version.as_str(), "runtimeVersion"),
        (receipt.provider.as_str(), "provider"),
        (receipt.actor.as_str(), "actor"),
        (receipt.authority_source.as_str(), "authoritySource"),
        (receipt.reason.as_str(), "reason"),
        (receipt.timestamp.as_str(), "timestamp"),
    ] {
        validate_resource_finalization_text(value, field)?;
    }
    if Digest::from_str(receipt.runtime_digest.as_str()).is_err() {
        return Err(ResourceFinalizationError::InvalidDigest("runtimeDigest"));
    }
    if let Some(contract_digest) = &receipt.contract_digest
        && Digest::from_str(contract_digest.as_str()).is_err()
    {
        return Err(ResourceFinalizationError::InvalidDigest("contractDigest"));
    }
    if let Some(contract_base_revision) = receipt.contract_base_revision.as_deref() {
        if receipt.historical.is_some() {
            return Err(ResourceFinalizationError::InvalidState(
                "historical finalization must bind Contract base in historical.contractBaseRevision",
            ));
        }
        validate_resource_finalization_revision(contract_base_revision, "contractBaseRevision")?;
    }
    if receipt.pull_request.number == 0 {
        let Some(historical) = receipt.historical.as_ref() else {
            return Err(ResourceFinalizationError::InvalidState(
                "pull request number must be positive unless historical compatibility is explicit",
            ));
        };
        if !matches!(historical.kind, HistoricalFinalizationKind::DirectMergeNoPr) {
            return Err(ResourceFinalizationError::InvalidState(
                "zero pull request number is reserved for historical direct merge",
            ));
        }
    }
    for (value, field) in [
        (receipt.pull_request.url.as_str(), "pullRequest.url"),
        (
            receipt.pull_request.head_revision.as_str(),
            "pullRequest.headRevision",
        ),
        (
            receipt.pull_request.base_branch.as_str(),
            "pullRequest.baseBranch",
        ),
        (
            receipt.pull_request.base_remote.as_str(),
            "pullRequest.baseRemote",
        ),
        (
            receipt.pull_request.base_revision.as_str(),
            "pullRequest.baseRevision",
        ),
        (receipt.branch.name.as_str(), "branch.name"),
        (receipt.branch.remote.as_str(), "branch.remote"),
        (receipt.branch.head_revision.as_str(), "branch.headRevision"),
        (receipt.worktree.worktree_id.as_str(), "worktree.worktreeId"),
        (receipt.worktree.path.as_str(), "worktree.path"),
        (receipt.worktree.branch.as_str(), "worktree.branch"),
        (
            receipt.worktree.head_revision.as_str(),
            "worktree.headRevision",
        ),
    ] {
        validate_resource_finalization_revision(value, field)?;
    }
    if let Some(merge_commit) = &receipt.pull_request.merge_commit {
        validate_resource_finalization_revision(merge_commit, "pullRequest.mergeCommit")?;
    }
    if receipt.is_post_merge_sync() {
        let sync =
            receipt
                .post_merge_sync
                .as_ref()
                .ok_or(ResourceFinalizationError::InvalidState(
                    "postMergeSync is required only for schema-v2 finalization receipts",
                ))?;
        if receipt.pull_request != sync.source_pull_request
            || sync.sync_pull_request.head_revision != receipt.branch.head_revision
            || receipt.branch.head_revision != receipt.worktree.head_revision
        {
            return Err(ResourceFinalizationError::IdentityMismatch(
                "schema-v2 source PR identity and sync PR operational head do not match",
            ));
        }
    } else if receipt.pull_request.head_revision != receipt.branch.head_revision
        || receipt.branch.head_revision != receipt.worktree.head_revision
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "pull request, branch, and worktree head revisions differ",
        ));
    }
    if receipt.branch.name != receipt.worktree.branch {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "branch and worktree branch differ",
        ));
    }
    if let Some(context) = &receipt.resource_context {
        validate_resource_finalization_context(context)?;
        let direct_merge_legacy_context = matches!(
            receipt.historical.as_ref().map(|value| &value.kind),
            Some(HistoricalFinalizationKind::DirectMergeNoPr)
        ) && receipt.provider == "historical"
            && context.provider == "local"
            && context.pull_request != receipt.pull_request.url
            && context.branch == receipt.branch.name
            && context.worktree == receipt.worktree.path
            && context.base_branch == receipt.pull_request.base_branch
            && context.base_remote == receipt.pull_request.base_remote;
        if context.branch != receipt.branch.name
            || context.worktree != receipt.worktree.path
            || context.base_branch != receipt.pull_request.base_branch
            || context.base_remote != receipt.pull_request.base_remote
            || ((!direct_merge_legacy_context) && context.provider != receipt.provider)
            || ((!direct_merge_legacy_context) && context.pull_request != receipt.pull_request.url)
        {
            return Err(ResourceFinalizationError::IdentityMismatch(
                resource_context_identity_mismatch_field(context, receipt),
            ));
        }
    }
    if let Some(historical) = &receipt.historical {
        validate_resource_finalization_text(&historical.assurance, "historical.assurance")?;
        if historical.assurance != "historical_low" {
            return Err(ResourceFinalizationError::InvalidState(
                "historical finalization assurance must be historical_low",
            ));
        }
        validate_resource_finalization_revision(
            &historical.base_revision,
            "historical.baseRevision",
        )?;
        if let Some(contract_base_revision) = historical.contract_base_revision.as_deref() {
            validate_resource_finalization_revision(
                contract_base_revision,
                "historical.contractBaseRevision",
            )?;
        }
        for parent in &historical.merge_parents {
            validate_resource_finalization_revision(parent, "historical.mergeParents")?;
        }
        match historical.kind {
            HistoricalFinalizationKind::SharedWorktreeRetained => {
                if receipt.pull_request.number == 0 || historical.merge_commit.is_some() {
                    return Err(ResourceFinalizationError::InvalidState(
                        "shared-worktree history requires a real PR and no direct-merge commit",
                    ));
                }
                if !matches!(
                    receipt.result.disposition,
                    ResourceFinalizationDisposition::Retained
                ) {
                    return Err(ResourceFinalizationError::InvalidDisposition(
                        "shared-worktree history must retain its primary worktree",
                    ));
                }
            }
            HistoricalFinalizationKind::DirectMergeNoPr => {
                if receipt.pull_request.number != 0
                    || !receipt
                        .pull_request
                        .url
                        .starts_with("historical://direct-merge/")
                    || !matches!(
                        receipt.before.pull_request,
                        ResourceFinalizationPullRequestState::Merged
                    )
                    || !matches!(
                        receipt.after.pull_request,
                        ResourceFinalizationPullRequestState::Merged
                    )
                {
                    return Err(ResourceFinalizationError::InvalidState(
                        "direct-merge history requires a merged no-PR identity",
                    ));
                }
                let Some(merge_commit) = historical.merge_commit.as_ref() else {
                    return Err(ResourceFinalizationError::InvalidState(
                        "direct-merge history requires mergeCommit",
                    ));
                };
                if historical.merge_parents.len() < 2
                    || receipt.pull_request.merge_commit.as_deref() != Some(merge_commit)
                {
                    return Err(ResourceFinalizationError::IdentityMismatch(
                        "direct-merge commit and parents are not bound",
                    ));
                }
                if receipt.pull_request.base_revision != historical.base_revision {
                    return Err(ResourceFinalizationError::IdentityMismatch(
                        "direct-merge pullRequest.baseRevision",
                    ));
                }
                if historical.base_revision != historical.merge_parents[0] {
                    return Err(ResourceFinalizationError::IdentityMismatch(
                        "historical.baseRevision",
                    ));
                }
            }
            HistoricalFinalizationKind::LegacyRuntime => {}
        }
    }
    Ok(())
}

pub fn validate_resource_finalization_context(
    context: &ResourceFinalizationContext,
) -> Result<(), ResourceFinalizationError> {
    for (value, field) in [
        (context.branch.as_str(), "resourceContext.branch"),
        (context.worktree.as_str(), "resourceContext.worktree"),
        (context.base_branch.as_str(), "resourceContext.baseBranch"),
        (context.base_remote.as_str(), "resourceContext.baseRemote"),
        (context.provider.as_str(), "resourceContext.provider"),
        (context.pull_request.as_str(), "resourceContext.pullRequest"),
    ] {
        validate_resource_finalization_text(value, field)?;
    }
    Ok(())
}

pub fn validate_resource_finalization_receipt(
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ResourceFinalizationError> {
    if !matches!(
        receipt.schema_version,
        RESOURCE_FINALIZATION_SCHEMA_VERSION
            | RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION
            | RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION
            | RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    ) {
        return Err(ResourceFinalizationError::UnsupportedSchema);
    }
    if (receipt.schema_version == RESOURCE_FINALIZATION_SCHEMA_VERSION
        && receipt.post_merge_sync.is_some())
        || (receipt.is_post_merge_sync() && receipt.post_merge_sync.is_none())
    {
        return Err(ResourceFinalizationError::InvalidState(
            "postMergeSync is required only for schema-v2 finalization receipts",
        ));
    }
    validate_resource_finalization_identity(receipt)?;
    if receipt.provider == gitlab_finalization::PROVIDER
        && receipt.schema_version != RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    {
        return Err(ResourceFinalizationError::UnsupportedSchema);
    }
    validate_resource_finalization_state(&receipt.before)?;
    validate_resource_finalization_state(&receipt.after)?;
    validate_resource_finalization_codes(&receipt.result.failure_codes)?;
    validate_resource_finalization_codes(&receipt.result.unknown_codes)?;

    if matches!(
        receipt.before.pull_request,
        ResourceFinalizationPullRequestState::Merged
    ) && receipt.pull_request.merge_commit.is_none()
    {
        return Err(ResourceFinalizationError::InvalidState(
            "merged pull request requires merge commit",
        ));
    }
    if matches!(
        receipt.before.pull_request,
        ResourceFinalizationPullRequestState::Unmerged
    ) && receipt.pull_request.merge_commit.is_some()
    {
        return Err(ResourceFinalizationError::InvalidState(
            "unmerged pull request cannot carry merge commit",
        ));
    }

    let fully_deleted = |state: &ResourceFinalizationState| {
        matches!(
            state.pull_request,
            ResourceFinalizationPullRequestState::Merged
        ) && matches!(state.branch, ResourceFinalizationBranchState::Deleted)
            && matches!(state.worktree, ResourceFinalizationWorktreeState::Removed)
    };
    match receipt.result.disposition {
        ResourceFinalizationDisposition::Deleted => {
            if !receipt.result.failure_codes.is_empty() || !receipt.result.unknown_codes.is_empty()
            {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "deleted result cannot carry failure or unknown codes",
                ));
            }
            let fresh_cleanup = matches!(
                receipt.before.pull_request,
                ResourceFinalizationPullRequestState::Merged
            ) && matches!(
                receipt.before.branch,
                ResourceFinalizationBranchState::Present
            ) && matches!(
                receipt.before.worktree,
                ResourceFinalizationWorktreeState::Clean
            );
            if !fully_deleted(&receipt.after) || (!fresh_cleanup && !fully_deleted(&receipt.before))
            {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "deleted result requires clean merged resources or an idempotent deleted replay",
                ));
            }
        }
        ResourceFinalizationDisposition::Abandoned => {
            let unmerged_failure = receipt.result.failure_codes.len() == 1
                && receipt.result.failure_codes[0]
                    == RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST;
            let cleaned_unmerged = |state: &ResourceFinalizationState| {
                matches!(
                    state.pull_request,
                    ResourceFinalizationPullRequestState::Unmerged
                ) && matches!(state.branch, ResourceFinalizationBranchState::Deleted)
                    && matches!(state.worktree, ResourceFinalizationWorktreeState::Removed)
            };
            let fresh_unmerged_cleanup = matches!(
                receipt.before.pull_request,
                ResourceFinalizationPullRequestState::Unmerged
            ) && matches!(
                receipt.before.branch,
                ResourceFinalizationBranchState::Present
            ) && matches!(
                receipt.before.worktree,
                ResourceFinalizationWorktreeState::Clean
            );
            if !unmerged_failure
                || !receipt.result.unknown_codes.is_empty()
                || receipt.pull_request.merge_commit.is_some()
                || !matches!(
                    receipt.after.pull_request,
                    ResourceFinalizationPullRequestState::Unmerged
                )
                || !cleaned_unmerged(&receipt.after)
                || (!fresh_unmerged_cleanup && !cleaned_unmerged(&receipt.before))
            {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "abandoned result requires an explicitly unmerged, cleaned failed delivery",
                ));
            }
        }
        ResourceFinalizationDisposition::Retained => {
            if !matches!(
                receipt.before.pull_request,
                ResourceFinalizationPullRequestState::Merged
            ) || !matches!(
                receipt.after.pull_request,
                ResourceFinalizationPullRequestState::Merged
            ) {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "retained result requires a merged pull request",
                ));
            }
            if fully_deleted(&receipt.after) {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "retained result cannot claim complete deletion",
                ));
            }
        }
        ResourceFinalizationDisposition::Blocked => {
            if receipt.result.failure_codes.is_empty() && receipt.result.unknown_codes.is_empty() {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "blocked result requires failure or unknown codes",
                ));
            }
            if fully_deleted(&receipt.after) {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "blocked result cannot claim complete deletion",
                ));
            }
        }
        ResourceFinalizationDisposition::Unknown => {
            if receipt.result.unknown_codes.is_empty() {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "unknown result requires unknown codes",
                ));
            }
            if fully_deleted(&receipt.after) {
                return Err(ResourceFinalizationError::InvalidDisposition(
                    "unknown result cannot claim complete deletion",
                ));
            }
        }
    }
    if receipt.is_post_merge_sync() {
        validate_post_merge_sync_receipt(
            receipt,
            receipt
                .post_merge_sync
                .as_ref()
                .expect("schema-v2 postMergeSync presence was checked above"),
        )?;
    }
    Ok(())
}

pub fn validate_resource_finalization_receipt_for(
    receipt: &ResourceFinalizationReceipt,
    repository_id: &str,
    work_item_id: &str,
    contract_digest: Option<&Digest>,
    resource_context: Option<&ResourceFinalizationContext>,
) -> Result<(), ResourceFinalizationError> {
    validate_resource_finalization_receipt(receipt)?;
    validate_resource_finalization_text(repository_id, "expectedRepositoryId")?;
    validate_resource_finalization_text(work_item_id, "expectedWorkItemId")?;
    if receipt.repository_id != repository_id {
        return Err(ResourceFinalizationError::IdentityMismatch("repositoryId"));
    }
    if receipt.work_item_id != work_item_id {
        return Err(ResourceFinalizationError::IdentityMismatch("workItemId"));
    }
    if let Some(expected_digest) = contract_digest
        && receipt.contract_digest.as_ref() != Some(expected_digest)
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "contractDigest",
        ));
    }
    if receipt.requires_configured_post_merge_base()
        && resource_context.is_none_or(ResourceFinalizationContext::is_provisional)
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "resourceContext",
        ));
    }
    if let Some(expected_context) = resource_context
        && receipt.resource_context.as_ref() != Some(expected_context)
    {
        let historical_direct_merge = matches!(
            receipt.historical.as_ref().map(|value| &value.kind),
            Some(HistoricalFinalizationKind::DirectMergeNoPr)
        ) && receipt.provider == "historical"
            && (expected_context.provider == "local"
                || expected_context.provider == "github"
                || is_provisional_resource_context_value(&expected_context.provider))
            && receipt.resource_context.as_ref().is_some_and(|actual| {
                actual.provider == "historical"
                    && actual.branch == expected_context.branch
                    && (is_provisional_resource_context_value(&expected_context.base_branch)
                        || actual.base_branch == expected_context.base_branch)
                    && (is_provisional_resource_context_value(&expected_context.base_remote)
                        || actual.base_remote == expected_context.base_remote)
                    && actual.worktree == expected_context.worktree
                    && actual
                        .pull_request
                        .starts_with("historical://direct-merge/")
            });
        if !historical_direct_merge {
            return Err(ResourceFinalizationError::IdentityMismatch(
                resource_context_mismatch_field(
                    receipt.resource_context.as_ref(),
                    expected_context,
                ),
            ));
        }
    }
    Ok(())
}

fn is_provisional_resource_context_value(value: &str) -> bool {
    value == "unknown" || value == "pending" || value.starts_with("pending:")
}

fn resource_context_mismatch_field(
    actual: Option<&ResourceFinalizationContext>,
    expected: &ResourceFinalizationContext,
) -> &'static str {
    let Some(actual) = actual else {
        return "resourceContext";
    };
    [
        (actual.branch != expected.branch, "resourceContext.branch"),
        (
            actual.worktree != expected.worktree,
            "resourceContext.worktree",
        ),
        (
            actual.base_branch != expected.base_branch,
            "resourceContext.baseBranch",
        ),
        (
            actual.base_remote != expected.base_remote,
            "resourceContext.baseRemote",
        ),
        (
            actual.provider != expected.provider,
            "resourceContext.provider",
        ),
        (
            actual.pull_request != expected.pull_request,
            "resourceContext.pullRequest",
        ),
    ]
    .into_iter()
    .find_map(|(mismatch, field)| mismatch.then_some(field))
    .unwrap_or("resourceContext")
}

fn resource_context_identity_mismatch_field(
    context: &ResourceFinalizationContext,
    receipt: &ResourceFinalizationReceipt,
) -> &'static str {
    [
        (
            context.branch != receipt.branch.name,
            "resourceContext.branch",
        ),
        (
            context.worktree != receipt.worktree.path,
            "resourceContext.worktree",
        ),
        (
            context.base_branch != receipt.pull_request.base_branch,
            "resourceContext.baseBranch",
        ),
        (
            context.base_remote != receipt.pull_request.base_remote,
            "resourceContext.baseRemote",
        ),
        (
            context.provider != receipt.provider,
            "resourceContext.provider",
        ),
        (
            context.pull_request != receipt.pull_request.url,
            "resourceContext.pullRequest",
        ),
    ]
    .into_iter()
    .find_map(|(mismatch, field)| mismatch.then_some(field))
    .unwrap_or("resourceContext")
}

pub fn validate_resource_finalization_replay(
    original: &ResourceFinalizationReceipt,
    replay: &ResourceFinalizationReceipt,
) -> Result<(), ResourceFinalizationError> {
    validate_resource_finalization_receipt(original)?;
    validate_resource_finalization_receipt(replay)?;
    if original.operation_id != replay.operation_id {
        return Err(ResourceFinalizationError::ReplayMismatch("operationId"));
    }
    if original.repository_id != replay.repository_id {
        return Err(ResourceFinalizationError::ReplayMismatch("repositoryId"));
    }
    if original.work_item_id != replay.work_item_id {
        return Err(ResourceFinalizationError::ReplayMismatch("workItemId"));
    }
    if original.provider != replay.provider
        || original.pull_request != replay.pull_request
        || original.branch != replay.branch
        || original.worktree != replay.worktree
        || original.before != replay.before
        || original.after != replay.after
        || original.result != replay.result
        || original.runtime_version != replay.runtime_version
        || original.runtime_digest != replay.runtime_digest
        || original.contract_digest != replay.contract_digest
        || original.resource_context != replay.resource_context
        || original.post_merge_sync != replay.post_merge_sync
    {
        return Err(ResourceFinalizationError::ReplayMismatch(
            "finalization identity or result",
        ));
    }
    Ok(())
}

pub fn validate_resource_finalization_transition(
    previous: &ResourceFinalizationReceipt,
    transition: &ResourceFinalizationTransitionReceipt,
    expected_sequence: u64,
) -> Result<(), ResourceFinalizationError> {
    let validate_member = |receipt: &ResourceFinalizationReceipt| {
        let merge_observation = matches!(
            receipt.result.disposition,
            ResourceFinalizationDisposition::Retained
        ) && matches!(
            receipt.before.pull_request,
            ResourceFinalizationPullRequestState::Unmerged
        ) && matches!(
            receipt.after.pull_request,
            ResourceFinalizationPullRequestState::Merged
        ) && receipt.before.branch == receipt.after.branch
            && receipt.before.worktree == receipt.after.worktree;
        if merge_observation {
            let mut normalized = receipt.clone();
            normalized.before.pull_request = ResourceFinalizationPullRequestState::Merged;
            validate_resource_finalization_receipt(&normalized)
        } else {
            validate_resource_finalization_receipt(receipt)
        }
    };
    validate_member(previous)?;
    let next = &transition.receipt;
    if previous.after != next.before {
        return Err(ResourceFinalizationError::InvalidState(
            "transition before state must equal predecessor after state",
        ));
    }
    validate_member(next)?;
    if transition.schema_version != 1 {
        return Err(ResourceFinalizationError::UnsupportedSchema);
    }
    validate_resource_finalization_text(&transition.transition_id, "transitionId")?;
    if transition.sequence != expected_sequence {
        return Err(ResourceFinalizationError::ReplayMismatch(
            "transition sequence",
        ));
    }
    let previous_value = serde_json::to_value(previous)
        .map_err(|_| ResourceFinalizationError::ReplayMismatch("predecessor digest"))?;
    let previous_digest = digest_json(&previous_value)
        .map_err(|_| ResourceFinalizationError::ReplayMismatch("predecessor digest"))?;
    if transition.predecessor_receipt_digest != previous_digest {
        return Err(ResourceFinalizationError::ReplayMismatch(
            "predecessor digest",
        ));
    }
    let previous_heads = resource_finalization_operational_heads(previous);
    let next_heads = resource_finalization_operational_heads(next);
    if previous_heads.0 != previous_heads.1
        || previous_heads.1 != previous_heads.2
        || next_heads.0 != next_heads.1
        || next_heads.1 != next_heads.2
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "pull request, branch, and worktree head revisions differ",
        ));
    }
    let head_changed = previous_heads != next_heads;
    if previous.repository_id != next.repository_id
        || previous.work_item_id != next.work_item_id
        || previous.provider != next.provider
        || previous.pull_request.number != next.pull_request.number
        || previous.pull_request.url != next.pull_request.url
        || previous.pull_request.base_branch != next.pull_request.base_branch
        || previous.pull_request.base_remote != next.pull_request.base_remote
        || previous.pull_request.base_revision != next.pull_request.base_revision
        || previous.branch.name != next.branch.name
        || previous.branch.remote != next.branch.remote
        || previous.worktree.worktree_id != next.worktree.worktree_id
        || previous.worktree.path != next.worktree.path
        || previous.worktree.branch != next.worktree.branch
        || previous.contract_digest != next.contract_digest
        || previous.resource_context != next.resource_context
        || previous.historical != next.historical
        || previous.schema_version != next.schema_version
    {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "finalization transition identity",
        ));
    }
    match (&previous.post_merge_sync, &next.post_merge_sync) {
        (None, None) => {}
        (Some(previous_sync), Some(next_sync)) => {
            let mut normalized_next = next_sync.clone();
            normalized_next.remote_branch_state = previous_sync.remote_branch_state;
            normalized_next.remote_evidence_digest = previous_sync.remote_evidence_digest.clone();
            let observation_selectors_advanced = match (
                &previous_sync.observation_selectors,
                &next_sync.observation_selectors,
            ) {
                (Some(previous_selectors), Some(next_selectors)) => {
                    let source_and_sync_preserved = previous_selectors.source
                        == next_selectors.source
                        && previous_selectors.sync == next_selectors.sync;
                    let remote_selector_advanced =
                        previous_selectors.remote != next_selectors.remote;
                    if source_and_sync_preserved && remote_selector_advanced {
                        if let Some(normalized_selectors) =
                            normalized_next.observation_selectors.as_mut()
                        {
                            normalized_selectors.remote = previous_selectors.remote.clone();
                        }
                        true
                    } else {
                        false
                    }
                }
                (None, None) => true,
                _ => false,
            };
            if previous.runtime_version != next.runtime_version
                || previous.runtime_digest != next.runtime_digest
                || previous.result.disposition != ResourceFinalizationDisposition::Retained
                || next.result.disposition != ResourceFinalizationDisposition::Deleted
                || previous_sync.remote_branch_state != PostMergeSyncRemoteBranchState::Present
                || next_sync.remote_branch_state
                    != if next.provider == gitlab_finalization::PROVIDER {
                        PostMergeSyncRemoteBranchState::ObservedAbsent
                    } else {
                        PostMergeSyncRemoteBranchState::Deleted
                    }
                || previous_sync.remote_evidence_digest == next_sync.remote_evidence_digest
                || !observation_selectors_advanced
                || *previous_sync != normalized_next
            {
                return Err(ResourceFinalizationError::IdentityMismatch(
                    "post-merge sync transition must preserve its merge proof and append fresh deleted-branch evidence",
                ));
            }
        }
        _ => {
            return Err(ResourceFinalizationError::IdentityMismatch(
                "post-merge sync schema cannot be added or removed by a transition",
            ));
        }
    }
    if head_changed {
        let bounded_merge_observation = transition.sequence == 1
            && transition.governance_append_revision.as_deref() == Some(next_heads.0)
            && matches!(
                previous.after.pull_request,
                ResourceFinalizationPullRequestState::Unmerged
            )
            && matches!(
                next.after.pull_request,
                ResourceFinalizationPullRequestState::Merged
            )
            && next.pull_request.merge_commit.is_some()
            && matches!(
                next.result.disposition,
                ResourceFinalizationDisposition::Retained
            );
        if !bounded_merge_observation {
            return Err(ResourceFinalizationError::IdentityMismatch(
                "unbound finalization head revision change",
            ));
        }
    } else if transition.governance_append_revision.is_some() {
        return Err(ResourceFinalizationError::IdentityMismatch(
            "governance append revision without head change",
        ));
    }
    if previous.pull_request.merge_commit.is_some()
        && previous.pull_request.merge_commit != next.pull_request.merge_commit
    {
        return Err(ResourceFinalizationError::InvalidState(
            "merge commit cannot change after it is observed",
        ));
    }
    if matches!(
        previous.after.pull_request,
        ResourceFinalizationPullRequestState::Merged
    ) && !matches!(
        next.before.pull_request,
        ResourceFinalizationPullRequestState::Merged
    ) {
        return Err(ResourceFinalizationError::InvalidState(
            "merged pull request cannot regress",
        ));
    }
    if matches!(
        previous.result.disposition,
        ResourceFinalizationDisposition::Deleted
    ) {
        return Err(ResourceFinalizationError::InvalidDisposition(
            "deleted finalization is terminal",
        ));
    }
    Ok(())
}

fn resource_finalization_operational_heads(
    receipt: &ResourceFinalizationReceipt,
) -> (&str, &str, &str) {
    let pull_request_head = receipt
        .post_merge_sync
        .as_ref()
        .map(|sync| sync.sync_pull_request.head_revision.as_str())
        .unwrap_or(receipt.pull_request.head_revision.as_str());
    (
        pull_request_head,
        receipt.branch.head_revision.as_str(),
        receipt.worktree.head_revision.as_str(),
    )
}
