mod work_item_contract;
pub use work_item_contract::*;
mod resource_finalization;
use cockpit_core::{DecisionState, Digest};
pub use resource_finalization::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{path::PathBuf, str::FromStr};
use thiserror::Error;

pub mod audit_query;
pub mod ci_admission;
mod contract_amendment;
pub mod gitlab_finalization;
pub mod release_plan;
pub mod review_authority;
pub mod source_release;
pub mod superseded_review;
pub mod task_authorization;
pub mod usage;

pub use task_authorization::{
    ARCHIVED_VERIFICATION_RECOVERY_ACTION, ArchivedRecoveryBinding, ArchivedRecoveryDecision,
    ArchivedRecoveryDecisionKind, ArchivedRecoveryOperation, ArchivedRecoveryRequest,
    LOCAL_ARCHIVED_RECOVERY_EVIDENCE, RECORD_SELECTED_LINEAGE_ACTION,
    TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION, TaskAuthorizationBatchAttemptOutcome,
    TaskAuthorizationBatchBudget, TaskAuthorizationBatchCheckRequest,
    TaskAuthorizationBatchDecision, TaskAuthorizationBatchEvent, TaskAuthorizationBatchEventKind,
    TaskAuthorizationBatchInspectionRequest, TaskAuthorizationBatchManifest,
    TaskAuthorizationBatchMember, TaskAuthorizationBatchMemberLedger,
    TaskAuthorizationBatchMemberRequest, TaskAuthorizationBatchOutcomeRequest,
    TaskAuthorizationBatchReceipt, TaskAuthorizationBatchRequest, TaskAuthorizationBatchReview,
    TaskAuthorizationBatchStartRequest, TaskAuthorizationBatchTerminationRequest,
    TaskAuthorizationChildGrant,
};

pub use audit_query::{
    AUDIT_QUERY_SCHEMA_VERSION, AuditEvidenceRef, AuditQueryCoverage, AuditQueryFilters,
    AuditQueryItem, AuditQueryPage,
};

pub use contract_amendment::{
    CONTRACT_AMENDMENT_SCHEMA_VERSION, ContractAmendmentChange, ContractAmendmentError,
    ContractAmendmentFieldClass, ContractAmendmentOperation, ContractAmendmentRequest,
    ContractAmendmentValueChange, apply_contract_amendment, apply_contract_amendment_with_trace,
    contract_amendment_field_class, validate_development_review_changes,
};

pub const ACTIVATION_CONTINUITY_CAPABILITY: &str = "activation_continuity_recovery_v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationOwnerBinding {
    pub worktree_path: String,
    pub common_directory_id: Digest,
    pub branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationFieldDifference {
    pub path: String,
    pub old_value: serde_json::Value,
    pub new_value: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationTransitionRecord {
    pub schema_version: u32,
    pub capability: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub owner: ActivationOwnerBinding,
    pub runtime: RuntimeContext,
    pub observed_head: String,
    pub journal_sequence: u64,
    pub journal_digest: Digest,
    pub previous_contract: serde_json::Value,
    pub new_contract: serde_json::Value,
    pub previous_contract_digest: Digest,
    pub new_contract_digest: Digest,
    pub previous_summary_digest: Digest,
    pub new_summary_digest: Digest,
    pub previous_summary: serde_json::Value,
    pub new_summary: serde_json::Value,
    pub repository_snapshot_digest: Digest,
    pub observed_base_revision: String,
    pub input_digest: Digest,
    pub differences: Vec<ActivationFieldDifference>,
    pub start_fact: serde_json::Value,
    pub recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationRecoveryRequest {
    pub schema_version: u32,
    pub capability: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub owner: ActivationOwnerBinding,
    pub runtime: RuntimeContext,
    pub head: String,
    pub registration_generation: u64,
    pub registration_digest: Digest,
    pub contract_digest: Digest,
    pub summary_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub environment_digest: Digest,
    pub journal_sequence: u64,
    pub journal_digest: Digest,
    pub boundary_journal_digest: Digest,
    pub before_activation_contract_digest: Digest,
    pub after_activation_contract_digest: Digest,
    pub checkpoint_contract_digest: Digest,
    pub start_fact_digest: Digest,
    pub differences: Vec<ActivationFieldDifference>,
    pub raw_evidence_digests: BTreeMap<String, Digest>,
    pub stage: String,
    pub retained_unknowns: Vec<String>,
    pub required_response: String,
    pub question: String,
    pub historical_transition_authentication: String,
    pub business_authority_granted: bool,
    pub fresh_contract_review_required: bool,
    pub request_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationRecoveryDecision {
    pub schema_version: u32,
    pub decision_id: String,
    pub response: String,
    pub request_digest: Digest,
    pub human_actor: String,
    pub recorder_actor: String,
    pub assurance: String,
    pub authority_source_path: String,
    pub authority_source_digest: Digest,
    pub responded_at: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationRecoveryRecordInput {
    pub schema_version: u32,
    pub decision_id: String,
    pub response: String,
    #[serde(default, deserialize_with = "present_activation_request_digest")]
    pub request_digest: Option<Digest>,
    pub human_actor: String,
    pub recorder_actor: String,
    pub assurance: String,
    pub authority_source_path: String,
    pub authority_source_digest: Digest,
    pub responded_at: String,
    pub reason: String,
}

fn present_activation_request_digest<'de, D>(deserializer: D) -> Result<Option<Digest>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Digest::deserialize(deserializer).map(Some)
}

impl ActivationRecoveryRecordInput {
    pub fn into_decision(self, request_digest: Digest) -> ActivationRecoveryDecision {
        ActivationRecoveryDecision {
            schema_version: self.schema_version,
            decision_id: self.decision_id,
            response: self.response,
            request_digest,
            human_actor: self.human_actor,
            recorder_actor: self.recorder_actor,
            assurance: self.assurance,
            authority_source_path: self.authority_source_path,
            authority_source_digest: self.authority_source_digest,
            responded_at: self.responded_at,
            reason: self.reason,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationRecoveryHumanResponseSource {
    pub schema_version: u32,
    pub kind: String,
    pub request_digest: Digest,
    pub response: String,
    pub human_actor: String,
    pub responded_at: String,
    pub provenance: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActivationRecoveryRecord {
    pub schema_version: u32,
    pub capability: String,
    pub request: ActivationRecoveryRequest,
    pub decision: ActivationRecoveryDecision,
    pub previous_summary: serde_json::Value,
    pub projected_summary_digest: Digest,
    pub raw_evidence_snapshots: BTreeMap<String, Vec<u8>>,
    pub authority_source_bytes: Vec<u8>,
    pub historical_transition_authentication: String,
    pub business_authority_granted: bool,
    pub fresh_contract_review_required: bool,
    pub recorded_at: String,
}

pub const ACTIVATION_RECOVERY_DECISION_ID: &str = "activation-present-baseline-review";
pub const ACTIVATION_RECOVERY_REQUIRED_RESPONSE: &str = "accept_present_baseline";
pub const ACTIVATION_RECOVERY_ASSURANCE: &str = "self_declared";

pub fn activation_recovery_decision_schema() -> serde_json::Value {
    let string = serde_json::json!({"type":"string","minLength":1});
    let digest = serde_json::json!({"type":"string","pattern":"^sha256:[0-9a-f]{64}$"});
    serde_json::json!({
        "type":"object", "additionalProperties":false,
        "properties":{
            "schemaVersion":{"type":"integer","const":1},
            "decisionId":{"type":"string","const":ACTIVATION_RECOVERY_DECISION_ID},
            "response":{"type":"string","const":ACTIVATION_RECOVERY_REQUIRED_RESPONSE},
            "requestDigest":digest, "humanActor":{"type":"string","minLength":7,"pattern":"^human:\\S"}, "recorderActor":string,
            "assurance":{"type":"string","const":ACTIVATION_RECOVERY_ASSURANCE},
            "authoritySourcePath":string, "authoritySourceDigest":digest,
            "respondedAt":{"type":"string","format":"date-time"}, "reason":string
        },
        "required":["schemaVersion","decisionId","response","requestDigest","humanActor",
            "recorderActor","assurance","authoritySourcePath","authoritySourceDigest","respondedAt","reason"]
    })
}

pub fn activation_recovery_record_input_schema() -> serde_json::Value {
    let mut schema = activation_recovery_decision_schema();
    if let Some(required) = schema["required"].as_array_mut() {
        required.retain(|field| field != "requestDigest");
    }
    schema["properties"]["requestDigest"]["description"] = serde_json::Value::String(
        "Exact request digest. If omitted, the Runtime uses it only from the supplied SHA-256-bound human response source.".into(),
    );
    schema
}

pub const WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION: &str =
    "Strict UsageRecordRequest object; sourceKind is a caller label, not verified provenance.";

pub fn normalize_work_item_outcome_language(value: &str) -> &'static str {
    let primary = value.trim().split(['-', '_', '.', '@', ':']).next();
    if primary.is_some_and(|tag| tag.eq_ignore_ascii_case("zh")) {
        "zh"
    } else if primary.is_some_and(|tag| tag.eq_ignore_ascii_case("ja")) {
        "ja"
    } else {
        "en"
    }
}

pub use release_plan::{
    RELEASE_PLAN_SCHEMA_VERSION, ReleaseEvidenceBinding, ReleaseMode, ReleasePlan,
    ReleasePlanEnvelope, ReleasePlanError, ReleasePublishTarget, ReleaseRequest,
    ReleaseRequestInput, ReleaseStage, ReleaseStageTransition,
};
pub use usage::{
    USAGE_SCHEMA_VERSION, UsageAssurance, UsageCoverage, UsageImportRequest, UsageReceipt,
    UsageReceiptRef, UsageRecordRequest, UsageSourceKind, UsageSubtotal, UsageSummary,
    UsageTokenCounts, UsageUnit,
};

pub const PROTOCOL_VERSION: u32 = 1;
pub const AGENT_INTERFACE_VERSION: u32 = 1;
pub const REPOSITORY_SCHEMA_VERSION: u32 = 2;
pub const REPOSITORY_MIGRATION_PENDING_FILENAME: &str = ".pending.json";
pub const DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY: &str = "delegated-development-review";

pub const MATERIAL_INSPECTION_REVIEW_CAPABILITY: &str = "material-inspection-review";
pub const TASK_AUTHORIZATION_CAPABILITY: &str = "bounded-task-authorization";
pub const EVIDENCE_CLASS_STAGES_CAPABILITY: &str = "evidence-class-stages";
pub const FINISH_BOUND_USAGE_CAPABILITY: &str = "finish-bound-usage";

pub const AGENT_INTERFACE_CAPABILITIES: &[&str] = &[
    "attach",
    "inspect",
    "observe",
    "status",
    "compatibility",
    "migrate-plan",
    "migrate-apply",
    "profile-confirm",
    "profile-propose",
    "preflight",
    "gate",
    "verify",
    "work-item-scaffold",
    "work-item-lifecycle",
    "work-item-outcome",
    "work-item-recovery",
    "work-item-retirement",
    "work-item-finalization",
    "work-item-coordination",
    "work-item-parallel",
    "work-item-contract-amendment",
    "work-item-environment-drift",
    MATERIAL_INSPECTION_REVIEW_CAPABILITY,
    DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY,
    TASK_AUTHORIZATION_CAPABILITY,
    EVIDENCE_CLASS_STAGES_CAPABILITY,
    FINISH_BOUND_USAGE_CAPABILITY,
    "evidence",
    "audit",
    "capability-show",
    "knowledge",
    "agent-adapter",
    "mcp",
    "doctor",
];

pub const REPOSITORY_SCHEMA_MIGRATIONS: &[(u32, u32)] = &[(1, 2)];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaMigrationStep {
    pub from_schema: u32,
    pub to_schema: u32,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SchemaMigrationError {
    #[error("repository schema {0} is already current")]
    AlreadyCurrent(u32),
    #[error("repository schema {0} is newer than the Runtime target {1}")]
    FutureSchema(u32, u32),
    #[error("no reviewed adjacent migration from repository schema {0}")]
    MissingStep(u32),
}

pub fn repository_schema_migration_chain(
    from_schema: u32,
    target_schema: u32,
) -> Result<Vec<SchemaMigrationStep>, SchemaMigrationError> {
    if from_schema == target_schema {
        return Err(SchemaMigrationError::AlreadyCurrent(from_schema));
    }
    if from_schema > target_schema {
        return Err(SchemaMigrationError::FutureSchema(
            from_schema,
            target_schema,
        ));
    }
    let mut current = from_schema;
    let mut chain = Vec::new();
    while current < target_schema {
        let Some((from, to)) = REPOSITORY_SCHEMA_MIGRATIONS
            .iter()
            .copied()
            .find(|(from, _)| *from == current)
        else {
            return Err(SchemaMigrationError::MissingStep(current));
        };
        if to > target_schema || to <= from {
            return Err(SchemaMigrationError::MissingStep(current));
        }
        chain.push(SchemaMigrationStep {
            from_schema: from,
            to_schema: to,
        });
        current = to;
    }
    Ok(chain)
}

pub fn default_repository_schema_version() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryConfig {
    #[serde(rename = "protocol_version")]
    pub protocol_version: u32,
    #[serde(default = "default_repository_schema_version")]
    pub repository_schema_version: u32,
    pub repository_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub development_base: Option<DevelopmentBaseSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_size: Option<RepositoryFileSizePolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryFileSizePolicy {
    pub source: cockpit_core::file_size_policy::FileSizeLimits,
    pub documentation: cockpit_core::file_size_policy::FileSizeLimits,
    pub red_action: cockpit_core::file_size_policy::FileSizeRedAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debt_baseline: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DevelopmentBaseSelection {
    pub remote: String,
    pub branch: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeContext {
    pub runtime_version: String,
    pub protocol_version: u32,
    pub runtime_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceRequest {
    pub schema_version: u32,
    pub operation: LegacyCloseoutSourceOperation,
    #[serde(default)]
    pub source_revision: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub authority_source: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub source_accepted: bool,
    #[serde(default)]
    pub original_registration_bytes: Option<String>,
    #[serde(default)]
    pub original_requirement_raw_digest: Option<Digest>,
    #[serde(default)]
    pub transition_bytes: Option<String>,
    #[serde(default)]
    pub original_extension_bytes: Option<String>,
    #[serde(default)]
    pub original_extension_raw_digest: Option<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyCloseoutSourceOperation {
    Register,
    Resume,
    Extend,
    ResumeExtension,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceFileBinding {
    pub path: String,
    pub bytes: u64,
    pub raw_digest: Digest,
    pub canonical_digest: Option<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceAttestation {
    pub root: String,
    pub git_common_directory: String,
    pub revision: String,
    pub snapshot_digest: Digest,
    pub inventory_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceRegistration {
    pub schema_version: u32,
    pub kind: String,
    pub serialization_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub requirement_path: String,
    pub legacy_receipt: LegacyCloseoutSourceFileBinding,
    pub inventory: Vec<LegacyCloseoutSourceFileBinding>,
    pub dependency_bindings: Vec<LegacyCloseoutSourceFileBinding>,
    pub history_facts: serde_json::Value,
    pub source: LegacyCloseoutSourceAttestation,
    pub runtime: RuntimeContext,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub assurance: String,
    pub recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceRequirement {
    pub schema_version: u32,
    pub kind: String,
    pub serialization_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub registration_raw_digest: Digest,
    pub registration_bytes: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceDirectoryBinding {
    pub root_identity: [u64; 2],
    pub git_common_directory: String,
    pub git_common_directory_identity: [u64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourcePlan {
    pub schema_version: u32,
    pub kind: String,
    pub state: String,
    pub operation: LegacyCloseoutSourceOperation,
    pub repository_id: String,
    pub work_item_id: String,
    pub destination_root: String,
    pub destination_binding: LegacyCloseoutSourceDirectoryBinding,
    pub source_binding: Option<LegacyCloseoutSourceDirectoryBinding>,
    pub registration_bytes: String,
    pub requirement_bytes: String,
    pub registration_raw_digest: Digest,
    pub requirement_raw_digest: Digest,
    pub observation_digest: Digest,
    pub plan_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_bytes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension_raw_digest: Option<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyCloseoutSourceExtension {
    pub schema_version: u32,
    pub kind: String,
    pub serialization_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub registration_raw_digest: Digest,
    pub legacy_receipt_raw_digest: Digest,
    pub predecessor: LegacyCloseoutSourceFileBinding,
    pub predecessor_sequence: u64,
    pub transition: LegacyCloseoutSourceFileBinding,
    pub transition_bytes: String,
    pub dependency_bindings: Vec<LegacyCloseoutSourceFileBinding>,
    pub runtime: RuntimeContext,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub recorded_at: String,
    pub result: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryContext {
    pub root: PathBuf,
    pub git_root: PathBuf,
    pub config: RepositoryConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentInterfaceManifest {
    pub schema_version: u32,
    pub protocol_version: u32,
    #[serde(default = "default_repository_schema_version")]
    pub repository_schema_version: u32,
    pub interface_version: u32,
    pub repository_id: String,
    pub root_binding: AgentRootBinding,
    pub capabilities: Vec<String>,
    pub interfaces: AgentInterfaces,
    pub adapter: AgentAdapterCompatibility,
    pub adapter_state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentRootBinding {
    #[serde(rename = "type")]
    pub binding_type: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentInterfaces {
    pub cli: AgentInterfaceAvailability,
    pub mcp: AgentInterfaceAvailability,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentInterfaceAvailability {
    pub available: bool,
    #[serde(default)]
    pub transport: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentAdapterCompatibility {
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentProvider {
    GenericAgentsMd,
    Codex,
    Claude,
    Gemini,
    Cursor,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManagedAdapterRecord {
    pub provider: AgentProvider,
    pub adapter_version: u32,
    pub target: String,
    pub mode: String,
    pub repository_id: String,
    pub installed_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentDoctorCheck {
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentDoctorAdapter {
    pub provider: AgentProvider,
    pub state: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentDoctorInterfaces {
    pub cli: String,
    pub mcp: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentDoctorReport {
    pub schema_version: u32,
    pub state: String,
    pub repository_id: Option<String>,
    pub attachment: AgentDoctorCheck,
    pub manifest: AgentDoctorCheck,
    pub adapters: Vec<AgentDoctorAdapter>,
    pub interfaces: AgentDoctorInterfaces,
    pub problems: Vec<String>,
    pub safe_actions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectProfile {
    pub profile_version: u64,
    pub repository_id: String,
    pub tests: Vec<QualityCommand>,
    pub build_systems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QualityCommand {
    pub program: String,
    pub args: Vec<String>,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectCapabilityDeclaration {
    pub schema_version: u32,
    pub repository_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<Digest>,
    pub capabilities: Vec<String>,
    pub non_capabilities: Vec<String>,
    pub critical_domains: Vec<String>,
    pub operation_mappings: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSuccessCriteriaDeclaration {
    pub schema_version: u32,
    pub repository_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<Digest>,
    pub work_item_id: String,
    pub criteria: Vec<ProjectSuccessCriterion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectSuccessCriterion {
    pub id: String,
    pub statement: String,
    #[serde(default)]
    pub evidence_hints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectBoundaries {
    pub production_roots: Vec<String>,
    pub feature_roots: Vec<String>,
    pub test_roots: Vec<String>,
    pub generated_paths: Vec<String>,
    pub critical_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectProfilePolicy {
    pub schema_version: u32,
    pub repository_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<Digest>,
    pub approved_boundaries: ProjectBoundaries,
    pub critical_domains: Vec<String>,
    pub review_requirements: Vec<String>,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectGovernanceProjection {
    pub schema_version: u32,
    pub repository_id: String,
    pub snapshot_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_criteria_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_criteria: Option<ProjectSuccessCriteriaDeclaration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_policy_digest: Option<Digest>,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerificationTier {
    #[serde(rename = "T0")]
    T0,
    #[serde(rename = "T1")]
    T1,
    #[serde(rename = "T2")]
    T2,
    #[serde(rename = "T3")]
    T3,
}

impl VerificationTier {
    pub const fn rank(self) -> u8 {
        match self {
            Self::T0 => 0,
            Self::T1 => 1,
            Self::T2 => 2,
            Self::T3 => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStage {
    Task,
    #[serde(rename = "pre_ci")]
    PreCi,
    #[serde(rename = "pr")]
    PullRequest,
    Merge,
    Release,
}

impl VerificationStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::PreCi => "pre_ci",
            Self::PullRequest => "pr",
            Self::Merge => "merge",
            Self::Release => "release",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "task" => Ok(Self::Task),
            "pre_ci" => Ok(Self::PreCi),
            "pr" => Ok(Self::PullRequest),
            "merge" => Ok(Self::Merge),
            "release" => Ok(Self::Release),
            other => Err(format!("unsupported verification stage: {other}")),
        }
    }

    pub const fn requires_base_revision(self) -> bool {
        !matches!(self, Self::Task)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceAssurance {
    SelfDeclared,
    RepositoryVerified,
    ProviderVerified,
    EnterpriseVerified,
}

pub use EvidenceAssurance as AssuranceLevel;

impl EvidenceAssurance {
    pub const fn rank(self) -> u8 {
        match self {
            Self::SelfDeclared => 0,
            Self::RepositoryVerified => 1,
            Self::ProviderVerified => 2,
            Self::EnterpriseVerified => 3,
        }
    }
}

pub const VERIFICATION_SEMANTICS_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_VERIFICATION_TIMEOUT_SECONDS: u64 = 300;
pub const MAX_VERIFICATION_TIMEOUT_SECONDS: u64 = 900;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationRequirement {
    pub schema_version: u32,
    pub required_tier: VerificationTier,
    pub required_assurance: EvidenceAssurance,
    pub policy_refs: Vec<String>,
    pub stage_refs: Vec<String>,
    pub gate_refs: Vec<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_timeout_seconds: Option<u64>,
}

impl VerificationRequirement {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != VERIFICATION_SEMANTICS_SCHEMA_VERSION {
            return Err(format!(
                "unsupported verification semantics schema {}",
                self.schema_version
            ));
        }
        if self.reason.trim().is_empty() {
            return Err("verification requirement reason must not be empty".into());
        }
        let mut refs = std::collections::BTreeSet::new();
        for reference in self
            .policy_refs
            .iter()
            .chain(self.stage_refs.iter())
            .chain(self.gate_refs.iter())
        {
            if reference.trim().is_empty() {
                return Err("verification requirement references must not be empty".into());
            }
            if !refs.insert(reference) {
                return Err(format!(
                    "duplicate verification requirement reference {reference}"
                ));
            }
        }
        if refs.is_empty() {
            return Err(
                "verification requirement must name a policy stage or gate reference".into(),
            );
        }
        if let Some(timeout_seconds) = self.max_timeout_seconds
            && !(1..=MAX_VERIFICATION_TIMEOUT_SECONDS).contains(&timeout_seconds)
        {
            return Err(format!(
                "verification timeout authorization must be in the finite range 1..={MAX_VERIFICATION_TIMEOUT_SECONDS}s"
            ));
        }
        Ok(())
    }

    pub const fn is_satisfied_by(
        &self,
        actual_tier: VerificationTier,
        actual_assurance: EvidenceAssurance,
    ) -> bool {
        actual_tier.rank() >= self.required_tier.rank()
            && actual_assurance.rank() >= self.required_assurance.rank()
    }

    pub const fn is_at_least_as_strict_as(&self, parent: &Self) -> bool {
        self.required_tier.rank() >= parent.required_tier.rank()
            && self.required_assurance.rank() >= parent.required_assurance.rank()
            && match (parent.max_timeout_seconds, self.max_timeout_seconds) {
                (Some(parent), Some(child)) => child <= parent,
                _ => true,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorityEvidence {
    pub assurance: AssuranceLevel,
    pub actor: String,
    pub authority_source: String,
    pub operations: Vec<String>,
    pub policy_refs: Vec<String>,
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevelopmentReviewPolicy {
    pub schema_version: u32,
    pub reviewer_actor: String,
    pub authority_source: String,
    pub allowed_changes: Vec<DevelopmentReviewChange>,
    pub preapproved_commands: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationPolicy {
    pub schema_version: u32,
    pub agent_actor: String,
    pub authority_source: String,
    pub allowed_actions: Vec<String>,
    pub closeout_actions: Vec<String>,
    pub expires_at: Option<String>,
    pub public_target: Option<TaskAuthorizationTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationTarget {
    pub provider: String,
    pub repository: String,
    pub base_branch: String,
}

pub fn parse_verification_argv(declaration: &str) -> Result<(String, Vec<String>), String> {
    let tokens = declaration.split_ascii_whitespace().collect::<Vec<_>>();
    if declaration.trim().is_empty()
        || declaration.chars().any(|character| {
            matches!(
                character,
                '\'' | '"' | '\\' | '|' | '&' | ';' | '`' | '$' | '(' | ')'
            ) || matches!(character, '<' | '>') && !tokens.contains(&"<repo>")
        })
    {
        return Err(format!(
            "verification declaration is not a supported argv command: {declaration:?}; use an explicit --command invocation"
        ));
    }
    let mut tokens = declaration
        .split_ascii_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let assignment_count = tokens
        .iter()
        .take_while(|token| is_environment_assignment(token))
        .count();
    if tokens.len() == assignment_count {
        return Err(format!(
            "verification declaration has environment assignments but no program: {declaration:?}"
        ));
    }
    if assignment_count == 0 {
        let program = tokens.remove(0);
        return Ok((program, tokens));
    }
    let mut args = tokens.drain(..assignment_count).collect::<Vec<_>>();
    args.extend(tokens);
    Ok(("env".into(), args))
}

fn is_environment_assignment(token: &str) -> bool {
    let Some((name, value)) = token.split_once('=') else {
        return false;
    };
    !value.is_empty()
        && name.chars().enumerate().all(|(index, character)| {
            character == '_'
                || character.is_ascii_alphanumeric()
                    && (index > 0 || character.is_ascii_alphabetic())
        })
}

pub const RESERVE_PARALLEL_SLOT_ACTION: &str = "reserve_parallel_slot";
pub const RECORD_RECOVERY_DECISION_ACTION: &str = "record_recovery_decision";
pub const REOPEN_ARCHIVED_WORK_ITEM_ACTION: &str = "reopen_archived_work_item";
pub const PUBLISH_CONFIGURED_PROJECT_RULES_ACTION: &str = "publish_configured_project_rules";
pub const FREEZE_LOCAL_CANDIDATE_ACTION: &str = "freeze_local_candidate";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalMaterialCandidateBinding {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub checkpoint_digest: Digest,
    pub admission_digest: Digest,
    pub runtime_digest: Digest,
    pub git_worktree: std::path::PathBuf,
    pub git_dir: std::path::PathBuf,
    pub git_common_dir: std::path::PathBuf,
    pub branch_ref: String,
    pub parent: String,
    pub staged_index_digest: Digest,
    pub staged_paths: Vec<String>,
    pub git_author: String,
    pub git_committer: String,
    pub commit_message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalMaterialCandidatePlan {
    pub binding: LocalMaterialCandidateBinding,
    pub plan_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalMaterialCandidateReceipt {
    pub schema_version: u32,
    pub work_item_id: String,
    pub plan_digest: Digest,
    pub commit: String,
    pub replayed: bool,
    pub next_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation_cleanup: Option<LocalMaterialCandidateReservationCleanup>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalMaterialCandidateReservationCleanup {
    ForeignLockPreserved,
    OwnershipUnverified,
    Pending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskAuthorizationActionClass {
    RuntimeAdmission,
    NativeOperation,
    HostBoundary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAuthorizationActionSpec {
    wire: &'static str,
    pub class: TaskAuthorizationActionClass,
    boundaries: u8,
}

const PUBLIC_DESTINATION: u8 = 1;
const DELIVERY_CONTINUATION: u8 = 2;
const CLOSEOUT_CONTINUATION: u8 = 4;

impl TaskAuthorizationActionSpec {
    pub const fn requires_public_destination(self) -> bool {
        self.boundaries & PUBLIC_DESTINATION != 0
    }

    pub const fn permits_delivery_continuation(self) -> bool {
        self.boundaries & DELIVERY_CONTINUATION != 0
    }

    pub const fn permits_closeout_continuation(self) -> bool {
        self.boundaries & CLOSEOUT_CONTINUATION != 0
    }
}

macro_rules! task_action_spec {
    ($wire:expr, $class:ident $(, $boundary:ident)*) => {
        TaskAuthorizationActionSpec {
            wire: $wire,
            class: TaskAuthorizationActionClass::$class,
            boundaries: 0 $(| $boundary)*,
        }
    };
}

const TASK_AUTHORIZATION_ACTION_CATALOG: &[TaskAuthorizationActionSpec] = &[
    task_action_spec!(FREEZE_LOCAL_CANDIDATE_ACTION, RuntimeAdmission),
    task_action_spec!("modify_source", HostBoundary),
    task_action_spec!("checkpoint", NativeOperation),
    task_action_spec!(RESERVE_PARALLEL_SLOT_ACTION, NativeOperation),
    task_action_spec!("run_preflight", RuntimeAdmission),
    task_action_spec!("run_verification", RuntimeAdmission),
    task_action_spec!(
        RECORD_RECOVERY_DECISION_ACTION,
        NativeOperation,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        REOPEN_ARCHIVED_WORK_ITEM_ACTION,
        NativeOperation,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(RECORD_SELECTED_LINEAGE_ACTION, NativeOperation),
    task_action_spec!(ARCHIVED_VERIFICATION_RECOVERY_ACTION, HostBoundary),
    task_action_spec!("review_development_amendment", NativeOperation),
    task_action_spec!("record_governance_controls", RuntimeAdmission),
    task_action_spec!("record_material_review_decision", RuntimeAdmission),
    task_action_spec!("finish", RuntimeAdmission),
    task_action_spec!("archive_when_reviewed", RuntimeAdmission),
    task_action_spec!(
        "publish_branch",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        PUBLISH_CONFIGURED_PROJECT_RULES_ACTION,
        HostBoundary,
        PUBLIC_DESTINATION
    ),
    task_action_spec!(
        "create_pull_request",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        "ready_pull_request",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        "merge_pull_request",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        "close_superseded_review",
        NativeOperation,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!(
        "verify_main",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!("finalize_resources", NativeOperation, DELIVERY_CONTINUATION),
    task_action_spec!(
        "record_finalization",
        NativeOperation,
        DELIVERY_CONTINUATION
    ),
    task_action_spec!("finalize_verify", NativeOperation, DELIVERY_CONTINUATION),
    task_action_spec!("cleanup_resources", HostBoundary, DELIVERY_CONTINUATION),
    task_action_spec!("process_cleanup", NativeOperation),
    task_action_spec!(
        "publish_native_closeout",
        HostBoundary,
        PUBLIC_DESTINATION,
        DELIVERY_CONTINUATION,
        CLOSEOUT_CONTINUATION
    ),
    task_action_spec!(
        "cleanup_auxiliary_resources",
        NativeOperation,
        DELIVERY_CONTINUATION,
        CLOSEOUT_CONTINUATION
    ),
];

const fn task_authorization_public_action_count() -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < TASK_AUTHORIZATION_ACTION_CATALOG.len() {
        if TASK_AUTHORIZATION_ACTION_CATALOG[index].requires_public_destination() {
            count += 1;
        }
        index += 1;
    }
    count
}

const fn task_authorization_wire_names<const N: usize>(public_only: bool) -> [&'static str; N] {
    let mut result = [""; N];
    let mut index = 0;
    let mut output = 0;
    while index < TASK_AUTHORIZATION_ACTION_CATALOG.len() {
        let entry = TASK_AUTHORIZATION_ACTION_CATALOG[index];
        if !public_only || entry.requires_public_destination() {
            result[output] = entry.wire;
            output += 1;
        }
        index += 1;
    }
    result
}

pub const TASK_AUTHORIZATION_ACTIONS: &[&str] =
    &task_authorization_wire_names::<{ TASK_AUTHORIZATION_ACTION_CATALOG.len() }>(false);
pub const TASK_AUTHORIZATION_PUBLIC_ACTIONS: &[&str] =
    &task_authorization_wire_names::<{ task_authorization_public_action_count() }>(true);

pub fn task_authorization_action(value: &str) -> Option<TaskAuthorizationActionSpec> {
    TASK_AUTHORIZATION_ACTION_CATALOG
        .iter()
        .copied()
        .find(|entry| entry.wire == value)
}

impl TaskAuthorizationPolicy {
    pub fn validate(&self) -> Result<(), String> {
        let explicit = |s: &str| !s.is_empty() && s.trim() == s;
        if self.schema_version != 1
            || !self.agent_actor.starts_with("agent:")
            || self.agent_actor.len() <= 6
            || !explicit(&self.agent_actor)
            || !explicit(&self.authority_source)
        {
            return Err("taskAuthorization requires schema1, an explicit agent and source".into());
        }
        let actions: std::collections::BTreeSet<_> = self.allowed_actions.iter().collect();
        let closeout: std::collections::BTreeSet<_> = self.closeout_actions.iter().collect();
        if actions.is_empty()
            || actions.len() != self.allowed_actions.len()
            || closeout.len() != self.closeout_actions.len()
            || self
                .allowed_actions
                .iter()
                .any(|s| !TASK_AUTHORIZATION_ACTIONS.contains(&s.as_str()))
            || self.closeout_actions.iter().any(|s| {
                !task_authorization_action(s)
                    .is_some_and(TaskAuthorizationActionSpec::permits_closeout_continuation)
                    || !actions.contains(s)
            })
            || self.expires_at.as_deref().is_some_and(|s| !explicit(s))
        {
            return Err("taskAuthorization requires unique finite supported actions and bounded closeout intent".into());
        }
        if let Some(target) = &self.public_target
            && (!explicit(&target.provider)
                || !explicit(&target.repository)
                || !explicit(&target.base_branch))
        {
            return Err("taskAuthorization public target must be explicit".into());
        }
        if self.public_target.is_none()
            && self
                .allowed_actions
                .iter()
                .any(|action| TASK_AUTHORIZATION_PUBLIC_ACTIONS.contains(&action.as_str()))
        {
            return Err(
                "taskAuthorization public actions require an explicit owner destination".into(),
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationProjection {
    pub state: String,
    pub assurance: AssuranceLevel,
    pub agent_actor: String,
    pub authority_source: String,
    pub grant_id: Option<Digest>,
    pub scope_digest: Option<Digest>,
    pub expires_at: Option<String>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationCaller {
    pub schema_version: u32,
    pub actor: String,
    pub authority_source: String,
    pub assurance: AssuranceLevel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanupWorkerRequest {
    pub current_work_item: String,
    pub caller: Option<TaskAuthorizationCaller>,
}

pub const CLEANUP_WORKER_REQUEST_LIMIT: u64 = 512;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationRequest {
    pub schema_version: u32,
    pub caller: TaskAuthorizationCaller,
    pub action: String,
    #[serde(default)]
    pub paths: Vec<String>,
    pub public_target: Option<TaskAuthorizationTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationAssessment {
    pub authority: Option<TaskAuthorizationProjection>,
    pub requested_action: String,
    pub authorized: bool,
    pub action_admitted: Option<bool>,
    pub evidence_freshness: WorkItemEvidenceFreshness,
    pub next_action: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskAuthorizationTerminationDecision {
    Withdrawn,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskAuthorizationTerminationRequest {
    pub schema_version: u32,
    pub grant_id: Digest,
    pub decision: TaskAuthorizationTerminationDecision,
    pub caller: TaskAuthorizationCaller,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevelopmentReviewChange {
    AppendScenarios,
    FillVerificationPlan,
    AppendVerification,
}

impl DevelopmentReviewPolicy {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1
            || !self.reviewer_actor.starts_with("agent:")
            || self.reviewer_actor.trim() != self.reviewer_actor
            || self.reviewer_actor.len() <= 6
            || self.authority_source.trim().is_empty()
        {
            return Err(
                "developmentReview requires schema1, an explicit agent and authority source".into(),
            );
        }
        let changes: std::collections::BTreeSet<_> = self.allowed_changes.iter().collect();
        let commands: std::collections::BTreeSet<_> = self.preapproved_commands.iter().collect();
        if changes.is_empty()
            || changes.len() != self.allowed_changes.len()
            || commands.len() != self.preapproved_commands.len()
            || self
                .preapproved_commands
                .iter()
                .any(|s| s.trim().is_empty() || s.trim() != s)
        {
            return Err(
                "developmentReview requires unique finite change and exact command lists".into(),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuthorityEvidenceError {
    #[error("authority actor must be explicit")]
    MissingActor,
    #[error("authority source must be explicit")]
    MissingSource,
    #[error("provider or enterprise assurance requires evidence references")]
    MissingEvidence,
    #[error("enterprise assurance requires policy references")]
    MissingPolicy,
    #[error("authority evidence must name at least one operation")]
    MissingOperation,
}

pub fn validate_authority_evidence(
    evidence: &AuthorityEvidence,
) -> Result<(), AuthorityEvidenceError> {
    if evidence.actor.trim().is_empty() {
        return Err(AuthorityEvidenceError::MissingActor);
    }
    if evidence.authority_source.trim().is_empty() {
        return Err(AuthorityEvidenceError::MissingSource);
    }
    if evidence.operations.is_empty() {
        return Err(AuthorityEvidenceError::MissingOperation);
    }
    if matches!(
        evidence.assurance,
        AssuranceLevel::ProviderVerified | AssuranceLevel::EnterpriseVerified
    ) && evidence.evidence_refs.is_empty()
    {
        return Err(AuthorityEvidenceError::MissingEvidence);
    }
    if matches!(evidence.assurance, AssuranceLevel::EnterpriseVerified)
        && evidence.policy_refs.is_empty()
    {
        return Err(AuthorityEvidenceError::MissingPolicy);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HumanDecision {
    pub decision: String,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub evidence_refs: Vec<String>,
    pub policy_refs: Vec<String>,
    pub decided_at: String,
    pub resume_condition: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyLayer {
    Organization,
    Project,
    WorkItem,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    NoHumanApprovalForLowRisk,
    SingleAuthorizedHuman,
    MultiPartyApproval,
    ExternalProviderApproval,
}

impl ApprovalMode {
    fn strength(&self) -> u8 {
        match self {
            Self::NoHumanApprovalForLowRisk => 0,
            Self::SingleAuthorizedHuman => 1,
            Self::MultiPartyApproval | Self::ExternalProviderApproval => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyRule {
    pub operation: String,
    pub approval_mode: ApprovalMode,
    pub required_evidence: Vec<String>,
    #[serde(default)]
    pub verification_requirement: Option<VerificationRequirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GovernancePolicy {
    pub policy_id: String,
    pub layer: PolicyLayer,
    pub rules: Vec<PolicyRule>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GovernancePolicyDocument {
    pub schema_version: u32,
    #[serde(default)]
    pub organization: Option<GovernancePolicy>,
    #[serde(default)]
    pub project: Option<GovernancePolicy>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("lower policy weakens {operation}: {field}")]
    Weakening { operation: String, field: String },
    #[error("policy layer is out of order: expected {expected}, got {actual}")]
    InvalidLayer { expected: String, actual: String },
}

fn policy_layer_name(layer: &PolicyLayer) -> &'static str {
    match layer {
        PolicyLayer::Organization => "organization",
        PolicyLayer::Project => "project",
        PolicyLayer::WorkItem => "work_item",
    }
}

fn policy_layers_in_order(layers: &[&GovernancePolicy]) -> bool {
    layers.windows(2).all(|pair| {
        let rank = |layer: &PolicyLayer| match layer {
            PolicyLayer::Organization => 0,
            PolicyLayer::Project => 1,
            PolicyLayer::WorkItem => 2,
        };
        rank(&pair[0].layer) <= rank(&pair[1].layer)
    })
}

pub fn validate_policy_overlay(
    parent: &GovernancePolicy,
    child: &GovernancePolicy,
) -> Result<(), PolicyError> {
    for parent_rule in &parent.rules {
        let Some(child_rule) = child
            .rules
            .iter()
            .find(|rule| rule.operation == parent_rule.operation)
        else {
            continue;
        };
        if child_rule.approval_mode.strength() < parent_rule.approval_mode.strength() {
            return Err(PolicyError::Weakening {
                operation: parent_rule.operation.clone(),
                field: "approvalMode".into(),
            });
        }
        let parent_evidence = parent_rule
            .required_evidence
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        let child_evidence = child_rule
            .required_evidence
            .iter()
            .collect::<std::collections::BTreeSet<_>>();
        if !parent_evidence.is_subset(&child_evidence) {
            return Err(PolicyError::Weakening {
                operation: parent_rule.operation.clone(),
                field: "requiredEvidence".into(),
            });
        }
        if let (Some(parent_requirement), Some(child_requirement)) = (
            &parent_rule.verification_requirement,
            &child_rule.verification_requirement,
        ) && !child_requirement.is_at_least_as_strict_as(parent_requirement)
        {
            return Err(PolicyError::Weakening {
                operation: parent_rule.operation.clone(),
                field: "verificationRequirement".into(),
            });
        }
    }
    Ok(())
}

pub fn merge_policy_layers(layers: &[&GovernancePolicy]) -> Result<GovernancePolicy, PolicyError> {
    if !policy_layers_in_order(layers)
        && let Some(policy) = layers.first()
    {
        return Err(PolicyError::InvalidLayer {
            expected: "ascending organization/project/work_item".into(),
            actual: policy_layer_name(&policy.layer).into(),
        });
    }
    let mut effective = GovernancePolicy {
        policy_id: "effective:none".into(),
        layer: PolicyLayer::Organization,
        rules: Vec::new(),
    };
    let mut ids = Vec::new();
    for (index, policy) in layers.iter().enumerate() {
        let expected = match index {
            0 => None,
            _ => Some(match policy.layer {
                PolicyLayer::Organization => "project or work_item",
                PolicyLayer::Project => "work_item",
                PolicyLayer::WorkItem => "no lower layer",
            }),
        };
        if let Some(expected) = expected {
            let previous = layers[index - 1].layer.clone();
            let valid = match previous {
                PolicyLayer::Organization => {
                    matches!(
                        policy.layer,
                        PolicyLayer::Organization | PolicyLayer::Project
                    )
                }
                PolicyLayer::Project => {
                    matches!(policy.layer, PolicyLayer::Project | PolicyLayer::WorkItem)
                }
                PolicyLayer::WorkItem => matches!(policy.layer, PolicyLayer::WorkItem),
            };
            if !valid {
                return Err(PolicyError::InvalidLayer {
                    expected: expected.into(),
                    actual: policy_layer_name(&policy.layer).into(),
                });
            }
        }
        if index > 0 {
            validate_policy_overlay(&effective, policy)?;
        }
        for rule in &policy.rules {
            if let Some(existing) = effective
                .rules
                .iter_mut()
                .find(|existing| existing.operation == rule.operation)
            {
                let mut evidence = existing.required_evidence.clone();
                for item in &rule.required_evidence {
                    if !evidence.contains(item) {
                        evidence.push(item.clone());
                    }
                }
                existing.approval_mode = rule.approval_mode.clone();
                existing.required_evidence = evidence;
                if let Some(child_requirement) = &rule.verification_requirement {
                    existing.verification_requirement = Some(
                        existing
                            .verification_requirement
                            .as_ref()
                            .map(|parent_requirement| {
                                merge_verification_requirements(
                                    parent_requirement,
                                    child_requirement,
                                )
                            })
                            .unwrap_or_else(|| child_requirement.clone()),
                    );
                }
            } else {
                effective.rules.push(rule.clone());
            }
        }
        effective.layer = policy.layer.clone();
        ids.push(policy.policy_id.clone());
    }
    if !ids.is_empty() {
        effective.policy_id = format!("effective:{}", ids.join(":"));
    }
    Ok(effective)
}

fn merge_verification_requirements(
    parent: &VerificationRequirement,
    child: &VerificationRequirement,
) -> VerificationRequirement {
    let mut merged = parent.clone();
    if child.required_tier.rank() > merged.required_tier.rank() {
        merged.required_tier = child.required_tier;
    }
    if child.required_assurance.rank() > merged.required_assurance.rank() {
        merged.required_assurance = child.required_assurance;
    }
    merged.max_timeout_seconds = match (parent.max_timeout_seconds, child.max_timeout_seconds) {
        (Some(parent), Some(child)) => Some(parent.min(child)),
        (Some(parent), None) => Some(parent),
        (None, Some(child)) => Some(child),
        (None, None) => None,
    };
    for reference in &child.policy_refs {
        if !merged.policy_refs.contains(reference) {
            merged.policy_refs.push(reference.clone());
        }
    }
    for reference in &child.stage_refs {
        if !merged.stage_refs.contains(reference) {
            merged.stage_refs.push(reference.clone());
        }
    }
    for reference in &child.gate_refs {
        if !merged.gate_refs.contains(reference) {
            merged.gate_refs.push(reference.clone());
        }
    }
    merged.reason = format!("{}; {}", parent.reason, child.reason);
    merged
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataClassification {
    Public,
    Internal,
    Confidential,
    Restricted,
    SecretProhibited,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidencePersistence {
    FullCapture,
    RedactedCapture,
    DigestOnly,
    NoPersistence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceRetention {
    pub classification: DataClassification,
    pub persistence: EvidencePersistence,
    pub retention_days: Option<u64>,
    pub expires_at: Option<String>,
    pub disposal_action: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceRetentionPolicy {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub retention: EvidenceRetention,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceDisposition {
    Retain,
    Expired,
    PurgePlanned,
    Purged,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceDispositionItem {
    pub path: String,
    pub digest: Digest,
    pub classification: DataClassification,
    pub persistence: EvidencePersistence,
    pub disposition: EvidenceDisposition,
    pub reason: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EvidenceRetentionError {
    #[error("secret_prohibited evidence cannot use full_capture or redacted_capture")]
    SecretCaptureForbidden,
    #[error("disposal_action must be explicit")]
    MissingDisposalAction,
    #[error("retention policy must declare retention_days or expires_at")]
    MissingExpiry,
    #[error("retention_days and expires_at cannot both be set")]
    ConflictingExpiry,
}

pub fn validate_evidence_retention(
    retention: &EvidenceRetention,
) -> Result<(), EvidenceRetentionError> {
    if retention.disposal_action.trim().is_empty() {
        return Err(EvidenceRetentionError::MissingDisposalAction);
    }
    if retention.retention_days.is_none() && retention.expires_at.is_none() {
        return Err(EvidenceRetentionError::MissingExpiry);
    }
    if retention.retention_days.is_some() && retention.expires_at.is_some() {
        return Err(EvidenceRetentionError::ConflictingExpiry);
    }
    if matches!(
        retention.classification,
        DataClassification::SecretProhibited
    ) && matches!(
        retention.persistence,
        EvidencePersistence::FullCapture | EvidencePersistence::RedactedCapture
    ) {
        return Err(EvidenceRetentionError::SecretCaptureForbidden);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceValidity {
    Valid,
    Expired,
    Revoked,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedEvidence {
    pub provider: String,
    pub subject: String,
    pub origin: String,
    pub assurance: AssuranceLevel,
    pub collected_at: String,
    pub digest: Digest,
    pub validity: EvidenceValidity,
    pub raw_evidence_ref: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedEvidenceReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub evidence: DelegatedEvidence,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub bound_at: String,
}

pub const DELEGATED_EVIDENCE_OBSERVATION_SCHEMA_VERSION: u32 = 1;
pub const DELEGATED_EVIDENCE_OBSERVATION_SELECTOR_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedEvidenceObservationSelector {
    pub schema_version: u32,
    pub observation_digest: Digest,
    pub receipt_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedEvidenceObservationReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub observation_digest: Digest,
    pub evidence: DelegatedEvidence,
    pub protocol_version: u32,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub bound_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedEvidenceObservation {
    pub receipt: DelegatedEvidenceObservationReceipt,
    pub selector: DelegatedEvidenceObservationSelector,
}

pub fn delegated_evidence_observation_digest(
    repository_id: &str,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    protocol_version: u32,
    runtime_version: &str,
    runtime_digest: &Digest,
) -> Result<Digest, serde_json::Error> {
    digest_json(&serde_json::json!({
        "schemaVersion": DELEGATED_EVIDENCE_OBSERVATION_SCHEMA_VERSION,
        "repositoryId": repository_id,
        "workItemId": work_item_id,
        "evidence": evidence,
        "protocolVersion": protocol_version,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
    }))
}

pub fn validate_delegated_evidence_observation_receipt(
    receipt: &DelegatedEvidenceObservationReceipt,
) -> Result<(), &'static str> {
    if receipt.schema_version != DELEGATED_EVIDENCE_OBSERVATION_SCHEMA_VERSION {
        return Err("unsupported delegated evidence observation schema");
    }
    if receipt.repository_id.trim().is_empty()
        || receipt.work_item_id.trim().is_empty()
        || receipt.protocol_version == 0
        || receipt.runtime_version.trim().is_empty()
    {
        return Err("delegated evidence observation identity must not be empty");
    }
    let expected = delegated_evidence_observation_digest(
        &receipt.repository_id,
        &receipt.work_item_id,
        &receipt.evidence,
        receipt.protocol_version,
        &receipt.runtime_version,
        &receipt.runtime_digest,
    )
    .map_err(|_| "delegated evidence observation binding cannot be serialized")?;
    if expected != receipt.observation_digest {
        return Err("delegated evidence observation binding digest mismatch");
    }
    Ok(())
}

pub fn validate_delegated_evidence_observation_selector(
    selector: &DelegatedEvidenceObservationSelector,
) -> Result<(), &'static str> {
    if selector.schema_version != DELEGATED_EVIDENCE_OBSERVATION_SELECTOR_SCHEMA_VERSION {
        return Err("unsupported delegated evidence observation selector schema");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditEvent {
    pub event_id: String,
    pub repository_id: String,
    pub work_item_id: Option<String>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub timestamp: String,
    pub event_type: String,
    pub digest: Digest,
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditExportManifest {
    pub schema_version: u32,
    pub repository_id: String,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub export_digest: Digest,
    pub external_retention_required: bool,
    pub events: Vec<AuditEvent>,
}

pub const COLLABORATION_SCHEMA_VERSION: u32 = 1;
pub const COLLABORATION_CAPABILITY: &str = "cross_wi_coordination_v1";
pub const ENVIRONMENT_DRIFT_CAPABILITY: &str = "observed_environment_drift_v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeCapabilityBinding {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub capability: String,
}

fn default_collaboration_schema_version() -> u32 {
    COLLABORATION_SCHEMA_VERSION
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RuntimeCapabilityError {
    #[error("unsupported_runtime_capability: collaboration capability is not advertised")]
    UnsupportedCapability,
    #[error("unsupported_runtime_capability: Runtime {0} owns lifecycle only")]
    FixedLifecycleRuntime(String),
    #[error("collaboration schema version {0} is unsupported")]
    UnsupportedSchema(u32),
    #[error("runtime capability binding identity mismatch")]
    IdentityMismatch,
    #[error("environment drift request identity is invalid")]
    InvalidEnvironmentDriftRequest,
}

impl RuntimeCapabilityBinding {
    pub fn validate_candidate(&self) -> Result<(), RuntimeCapabilityError> {
        if self.schema_version != COLLABORATION_SCHEMA_VERSION {
            return Err(RuntimeCapabilityError::UnsupportedSchema(
                self.schema_version,
            ));
        }
        if self.capability != COLLABORATION_CAPABILITY
            && self.capability != ENVIRONMENT_DRIFT_CAPABILITY
        {
            return Err(RuntimeCapabilityError::UnsupportedCapability);
        }
        if self.runtime_version == "0.2.105" {
            return Err(RuntimeCapabilityError::FixedLifecycleRuntime(
                self.runtime_version.clone(),
            ));
        }
        if self.runtime_version.trim().is_empty() || self.runtime_digest.as_str().is_empty() {
            return Err(RuntimeCapabilityError::IdentityMismatch);
        }
        Ok(())
    }

    pub fn same_identity(&self, other: &Self) -> bool {
        self.schema_version == other.schema_version
            && self.runtime_version == other.runtime_version
            && self.runtime_digest == other.runtime_digest
            && self.capability == other.capability
    }

    pub fn supports_environment_drift(&self) -> bool {
        self.capability == ENVIRONMENT_DRIFT_CAPABILITY
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStage {
    InterfaceStable,
    ComposableHead,
    MergedTarget,
}

impl OutcomeStage {
    pub fn satisfies(self, required: Self) -> bool {
        self >= required
    }

    pub fn can_transition_to(self, next: Self) -> bool {
        next == self || next as u8 == self as u8 + 1
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CollaborationDeclaration {
    #[serde(default)]
    pub provided_outcomes: Vec<ProvidedOutcome>,
    #[serde(default)]
    pub consumed_outcomes: Vec<ConsumedOutcome>,
    #[serde(default)]
    pub resource_claims: Vec<ResourceClaim>,
    pub integration_responsibility: IntegrationResponsibility,
    pub composition_verification: CompositionVerification,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProvidedOutcome {
    pub outcome_id: String,
    pub interface_contract: String,
    pub behavior_contract: String,
    pub published_head: String,
    pub stage: OutcomeStage,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConsumedOutcome {
    pub provider_work_item_id: String,
    pub outcome_id: String,
    pub minimum_stage: OutcomeStage,
    pub verification_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderOutcomeKey {
    pub provider_work_item_id: String,
    pub outcome_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceClaimMode {
    Exclusive,
    Shared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceClaim {
    pub resource_id: String,
    pub mode: ResourceClaimMode,
    pub serial: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IntegrationResponsibility {
    pub responsible_work_item_id: String,
    pub target_branch: String,
    #[serde(default)]
    pub composition_order: Vec<String>,
    pub rationale: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionVerification {
    #[serde(default)]
    pub compatibility_constraints: Vec<String>,
    #[serde(default)]
    pub required_scenarios: Vec<String>,
    #[serde(default)]
    pub reusable_nodes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeRegistration {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub repository_id: Digest,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub worktree_path: String,
    pub branch: String,
    pub head: String,
    pub generation: u64,
    pub declaration: CollaborationDeclaration,
    pub runtime: RuntimeCapabilityBinding,
    #[serde(default)]
    pub environment: Option<EnvironmentObservation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvironmentObservation {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub environment_digest: Digest,
    pub observed_inputs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvironmentDriftRequest {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub work_item_id: String,
    pub expected_generation: u64,
}

impl EnvironmentDriftRequest {
    pub fn validate(&self) -> Result<(), RuntimeCapabilityError> {
        if self.schema_version != COLLABORATION_SCHEMA_VERSION
            || self.expected_generation == 0
            || self.work_item_id.trim().is_empty()
            || self.work_item_id.contains('/')
            || self.work_item_id.contains('\\')
            || self.work_item_id == "."
            || self.work_item_id == ".."
        {
            return Err(RuntimeCapabilityError::InvalidEnvironmentDriftRequest);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvironmentDriftBinding {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub repository_id: Digest,
    pub common_directory_id: Digest,
    pub provider_generation: u64,
    pub sequence: u64,
    pub previous_event_id: Option<String>,
    pub previous_environment_digest: Digest,
    pub current_environment_digest: Digest,
    pub observed_inputs: Vec<String>,
    pub affected_outcome_ids: Vec<String>,
    pub event_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationEventKind {
    OutcomePublished,
    InterfaceChanged,
    ResourceChanged,
    ExecutionChanged,
    VerificationChanged,
    Impact,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoordinationEvent {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub event_id: String,
    pub repository_id: Digest,
    pub work_item_id: String,
    pub generation: u64,
    pub kind: CoordinationEventKind,
    pub source: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub evidence_digests: BTreeMap<String, Digest>,
    #[serde(default)]
    pub outcome_ids: Vec<String>,
    #[serde(default)]
    pub environment_change: Option<EnvironmentDriftBinding>,
}

impl CoordinationEvent {
    pub const REPORTED_IMPACT_KIND: CoordinationEventKind = CoordinationEventKind::Impact;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoordinationRecovery {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub consumption_id: String,
    pub repository_id: Digest,
    pub event_id: String,
    pub provider_work_item_id: String,
    pub provider_generation: u64,
    #[serde(default)]
    pub current_provider_generation: Option<u64>,
    #[serde(default)]
    pub current_provider_head: Option<String>,
    #[serde(default)]
    pub current_provider_contract_digest: Option<Digest>,
    pub consumer_work_item_id: String,
    pub consumer_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceReservation {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub repository_id: Digest,
    pub reservation_id: String,
    pub work_item_id: String,
    pub generation: u64,
    pub resources: Vec<ResourceClaim>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationIntent {
    WaitForDependency,
    RequestSafePause,
    AdjustIntegrationOrder,
    ResumeReEvaluate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationRequestState {
    Requested,
    Acknowledged,
    SafelyPaused,
    Unavailable,
    Expired,
    Resumed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CoordinationRequest {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub request_id: String,
    pub repository_id: Digest,
    pub target_work_item_id: String,
    pub target_generation: u64,
    pub intent: CoordinationIntent,
    pub state: CoordinationRequestState,
    pub reason: String,
}

impl CoordinationRequest {
    pub const INITIAL_STATE: CoordinationRequestState = CoordinationRequestState::Requested;
    pub const SAFE_PAUSE_INTENT: CoordinationIntent = CoordinationIntent::RequestSafePause;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionBinding {
    #[serde(default = "default_collaboration_schema_version")]
    pub schema_version: u32,
    pub repository_id: Digest,
    pub binding_id: String,
    pub target_branch: String,
    pub target_sha: String,
    pub participant_work_items: Vec<String>,
    pub participant_heads: Vec<String>,
    pub contract_digests: Vec<Digest>,
    pub verifier: RuntimeCapabilityBinding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactOrigin {
    Observed,
    Declared,
    Derived,
    External,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TraceableFact {
    pub key: String,
    pub value: serde_json::Value,
    pub origin: FactOrigin,
    pub evidence_refs: Vec<String>,
    pub confidence: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TraceableDerivation {
    pub key: String,
    pub value: serde_json::Value,
    pub rule: String,
    pub input_fact_keys: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub confidence: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImplementationApproach {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub repository_snapshot_digest: Digest,
    pub facts: Vec<TraceableFact>,
    pub derivations: Vec<TraceableDerivation>,
    pub unknowns: Vec<String>,
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TruthState {
    Observed,
    Declared,
    Verified,
    Derived,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KnowledgeV2Record {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub topic: String,
    pub component: String,
    pub state: String,
    pub truth_state: TruthState,
    pub confidence: String,
    pub knowledge_path: String,
    pub evidence_refs: Vec<String>,
    pub unknowns: Vec<String>,
    pub source_snapshot_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeState {
    Verified,
    Partial,
    NotReady,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HumanBenefitReport {
    pub state: OutcomeState,
    pub user_visible_changes: Vec<String>,
    pub affected_users: Vec<String>,
    pub unknowns: Vec<String>,
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeClaim {
    pub text: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub inference: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeReportSections {
    pub outcome_summary: Vec<OutcomeClaim>,
    pub task_overview: Vec<OutcomeClaim>,
    pub delivered_changes: Vec<OutcomeClaim>,
    pub findings: Vec<OutcomeClaim>,
    pub risks: Vec<OutcomeClaim>,
    pub warnings: Vec<OutcomeClaim>,
    pub limitations: Vec<OutcomeClaim>,
    pub non_risk_explanations: Vec<OutcomeClaim>,
    pub forbidden_claims: Vec<String>,
    pub interventions: Vec<OutcomeClaim>,
    pub forced_stops: Vec<OutcomeClaim>,
    pub resolutions: Vec<OutcomeClaim>,
    pub recurrence_prevention: Vec<OutcomeClaim>,
    pub avoided_impact: Vec<OutcomeClaim>,
    pub residual_risks: Vec<OutcomeClaim>,
    pub human_decisions: Vec<OutcomeClaim>,
    pub evidence: Vec<OutcomeClaim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementation_approach: Option<ImplementationApproach>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeReportBindings {
    pub repository_id: String,
    pub work_item_id: String,
    pub evidence_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<Digest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeReleaseProjection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_acceptance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_acceptance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_status: Option<String>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

pub const TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION: u32 = 1;
pub const TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION: u32 = 2;
pub const TASK_OUTCOME_JSON_FORMAT: &str = "ai-cockpit.task-outcome";
pub const TASK_OUTCOME_JSON_SCHEMA_VERSION: u32 = 1;
pub const TASK_OUTCOME_MARKDOWN_RENDERER: &str = "ai-cockpit.task-outcome-markdown";
pub const TASK_OUTCOME_MARKDOWN_RENDERER_VERSION: u32 = 2;
pub const TASK_OUTCOME_LEGACY_MARKDOWN_RENDERER_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutcomeProjectionPolicy {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub source_snapshot_digest: Digest,
    pub producer_runtime_version: String,
    pub producer_runtime_digest: Digest,
    pub json_format: String,
    pub json_schema_version: u32,
    pub markdown_renderer: String,
    pub markdown_renderer_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutcomeProjectionFinishBinding {
    pub schema_version: u32,
    pub projection_policy_digest: Digest,
    pub task_report_json_digest: Digest,
    pub task_report_markdown_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutcomeProjectionPredecessor {
    pub schema_version: u32,
    pub policy: Option<TaskOutcomeProjectionPolicy>,
    pub finish_binding: Option<TaskOutcomeProjectionFinishBinding>,
    pub task_report_json_utf8: String,
    pub task_report_markdown_utf8: String,
    pub outcome_json_utf8: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutcomeReport {
    pub format: String,
    pub schema_version: u32,
    pub work_item_id: String,
    pub status: OutcomeState,
    pub human_status_color: DecisionState,
    pub bindings: OutcomeReportBindings,
    pub sections: OutcomeReportSections,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<OutcomeReleaseProjection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_gate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_size: Option<Box<RepositoryFileSizeReport>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_condition: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeDelivery {
    pub schema_version: u32,
    pub delivery_id: Digest,
    pub work_item_id: String,
    pub archive_identity: Digest,
    pub language: String,
    pub view: String,
    pub body: String,
    pub body_digest: Digest,
    pub body_summary: String,
    pub segments: Vec<OutcomeDeliverySegment>,
    pub delivery_state: String,
    pub host_confirmation: String,
    pub next_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeV2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_outcome: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeDeliverySegment {
    pub schema_version: u32,
    pub delivery_id: Digest,
    pub work_item_id: String,
    pub archive_identity: Digest,
    pub language: String,
    pub part: u32,
    pub total_parts: u32,
    pub body: String,
    pub body_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutcomeEvent {
    pub schema_version: u32,
    pub event_id: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub event_type: String,
    pub timestamp: String,
    pub detail: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub related_event_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection_binding: Option<TaskOutcomeProjectionFinishBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryDecisionReceipt {
    pub schema_version: u32,
    pub decision_id: String,
    pub decision: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub predecessor_work_item_id: String,
    pub predecessor_contract_digest: Digest,
    pub predecessor_summary_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_outcome_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_events_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_archive_manifest_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor_work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor_binding_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_verification_evidence_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_finalization_contract_digest: Option<Digest>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub policy_refs: Vec<String>,
    pub decided_at: String,
    pub resume_condition: String,
}

pub const SELECTED_SUCCESSOR_LINEAGE_RECOVERY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedSuccessorLineageHumanDecision {
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub evidence_refs: Vec<String>,
    pub policy_refs: Vec<String>,
    pub decided_at: String,
    pub resume_condition: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedSuccessorLineageNode {
    pub work_item_id: String,
    pub contract_path: String,
    pub contract_digest: Digest,
    pub summary_path: String,
    pub summary_digest: Digest,
    pub outcome_path: String,
    pub outcome_digest: Digest,
    pub events_path: String,
    pub events_digest: Digest,
    pub verification_path: String,
    pub verification_digest: Digest,
    pub archive_manifest_path: String,
    pub archive_manifest_digest: Digest,
    pub close_path: String,
    pub close_digest: Digest,
    pub finalization_path: String,
    pub finalization_digest: Digest,
    pub finalization_provider: String,
    pub finalization_pull_request: ResourceFinalizationPullRequestIdentity,
    pub finalization_runtime_version: String,
    pub finalization_runtime_digest: Digest,
    pub human_decision: SelectedSuccessorLineageHumanDecision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedSuccessorLineageEdge {
    pub sequence: u64,
    pub predecessor_work_item_id: String,
    pub successor_work_item_id: String,
    pub recovery_path: String,
    pub recovery_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectedSuccessorLineageRecoveryReceipt {
    pub schema_version: u32,
    pub receipt_id: String,
    pub root_work_item_id: String,
    pub repository_id: String,
    pub edges: Vec<SelectedSuccessorLineageEdge>,
    pub nodes: Vec<SelectedSuccessorLineageNode>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectedSuccessorLineageRecoveryError {
    #[error("selected successor lineage recovery schema version must be 1")]
    UnsupportedSchema,
    #[error("selected successor lineage recovery field is empty: {0}")]
    EmptyField(&'static str),
    #[error("selected successor lineage recovery requires a non-empty {0}")]
    EmptyCollection(&'static str),
    #[error("selected successor lineage recovery lineage is invalid: {0}")]
    InvalidLineage(&'static str),
}

fn validate_selected_successor_lineage_text(
    value: &str,
    field: &'static str,
) -> Result<(), SelectedSuccessorLineageRecoveryError> {
    if value.trim().is_empty() {
        return Err(SelectedSuccessorLineageRecoveryError::EmptyField(field));
    }
    Ok(())
}

pub fn validate_selected_successor_lineage_recovery(
    receipt: &SelectedSuccessorLineageRecoveryReceipt,
) -> Result<(), SelectedSuccessorLineageRecoveryError> {
    if receipt.schema_version != SELECTED_SUCCESSOR_LINEAGE_RECOVERY_SCHEMA_VERSION {
        return Err(SelectedSuccessorLineageRecoveryError::UnsupportedSchema);
    }
    if receipt.receipt_id != "selected-successor-lineage-recovery" {
        return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
            "receiptId must be selected-successor-lineage-recovery",
        ));
    }
    for (value, field) in [
        (&receipt.root_work_item_id, "rootWorkItemId"),
        (&receipt.repository_id, "repositoryId"),
        (&receipt.runtime_version, "runtimeVersion"),
    ] {
        validate_selected_successor_lineage_text(value, field)?;
    }
    if receipt.edges.is_empty() {
        return Err(SelectedSuccessorLineageRecoveryError::EmptyCollection(
            "edges",
        ));
    }
    if receipt.nodes.len() != receipt.edges.len() + 1 {
        return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
            "nodes must contain exactly one more entry than edges",
        ));
    }
    let mut node_ids = std::collections::BTreeSet::new();
    for (index, node) in receipt.nodes.iter().enumerate() {
        validate_selected_successor_lineage_text(&node.work_item_id, "workItemId")?;
        if !node_ids.insert(&node.work_item_id) {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "lineage nodes must be unique",
            ));
        }
        for (value, field) in [
            (&node.contract_path, "contractPath"),
            (&node.summary_path, "summaryPath"),
            (&node.outcome_path, "outcomePath"),
            (&node.events_path, "eventsPath"),
            (&node.verification_path, "verificationPath"),
            (&node.archive_manifest_path, "archiveManifestPath"),
            (&node.close_path, "closePath"),
            (&node.finalization_path, "finalizationPath"),
            (&node.finalization_provider, "finalizationProvider"),
            (
                &node.finalization_runtime_version,
                "finalizationRuntimeVersion",
            ),
            (&node.finalization_pull_request.url, "pullRequest.url"),
            (
                &node.finalization_pull_request.head_revision,
                "pullRequest.headRevision",
            ),
            (
                &node.finalization_pull_request.base_branch,
                "pullRequest.baseBranch",
            ),
            (
                &node.finalization_pull_request.base_remote,
                "pullRequest.baseRemote",
            ),
            (
                &node.finalization_pull_request.base_revision,
                "pullRequest.baseRevision",
            ),
        ] {
            validate_selected_successor_lineage_text(value, field)?;
        }
        if node.finalization_pull_request.number == 0 {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "pullRequest.number must be positive",
            ));
        }
        if node
            .finalization_pull_request
            .merge_commit
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
        {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "pullRequest.mergeCommit is required",
            ));
        }
        for (value, field) in [
            (&node.human_decision.actor, "humanDecision.actor"),
            (
                &node.human_decision.authority_source,
                "humanDecision.authoritySource",
            ),
            (&node.human_decision.reason, "humanDecision.reason"),
            (&node.human_decision.decided_at, "humanDecision.decidedAt"),
            (
                &node.human_decision.resume_condition,
                "humanDecision.resumeCondition",
            ),
        ] {
            validate_selected_successor_lineage_text(value, field)?;
        }
        if node.human_decision.evidence_refs.is_empty() {
            return Err(SelectedSuccessorLineageRecoveryError::EmptyCollection(
                "humanDecision.evidenceRefs",
            ));
        }
        if index == 0 && node.work_item_id != receipt.root_work_item_id {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "first node must be rootWorkItemId",
            ));
        }
    }
    for (index, edge) in receipt.edges.iter().enumerate() {
        if edge.sequence != index as u64 {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "edge sequences must be contiguous and zero-based",
            ));
        }
        for (value, field) in [
            (&edge.predecessor_work_item_id, "predecessorWorkItemId"),
            (&edge.successor_work_item_id, "successorWorkItemId"),
            (&edge.recovery_path, "recoveryPath"),
        ] {
            validate_selected_successor_lineage_text(value, field)?;
        }
        if edge.predecessor_work_item_id == edge.successor_work_item_id {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "lineage edges may not self-cycle",
            ));
        }
        if receipt.nodes[index].work_item_id != edge.predecessor_work_item_id
            || receipt.nodes[index + 1].work_item_id != edge.successor_work_item_id
        {
            return Err(SelectedSuccessorLineageRecoveryError::InvalidLineage(
                "edges must connect adjacent nodes",
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActiveWorkItemRetirementRequest {
    pub schema_version: u32,
    pub decision_id: String,
    pub disposition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor_work_item_id: Option<String>,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<Digest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActiveWorkItemRetirementArtifact {
    pub path: String,
    pub digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActiveWorkItemRetirementReceipt {
    pub schema_version: u32,
    pub decision_id: String,
    pub disposition: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub contract_digest: Digest,
    pub summary_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor_work_item_id: Option<String>,
    pub artifacts: BTreeMap<String, ActiveWorkItemRetirementArtifact>,
    pub archive_manifest_digest: Digest,
    pub verification_claim: String,
    pub original_bytes_preserved: bool,
    pub recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeV2 {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub state: OutcomeState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_state: Option<DecisionState>,
    pub summary: String,
    pub acceptance_results: Vec<String>,
    pub unknowns: Vec<String>,
    pub evidence_refs: Vec<String>,
    pub human_benefit_report: HumanBenefitReport,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_outcome_report: Option<TaskOutcomeReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_gate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_decision: Option<RecoveryDecisionReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historical_status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub governance_reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finalization: Option<OutcomeFinalizationProjection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_coverage: Option<Box<source_coverage::SourceCoverageAdvisory>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_summary: Option<Box<probe_outcome::ProbeOutcomeSummary>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worldline_effect: Option<WorldlineEffectProjection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldlineEffectProjection {
    pub state: String,
    pub operation_id: Option<Digest>,
    pub target_ref: String,
    pub old_oid: String,
    pub new_oid: Option<String>,
    pub receipt_digest: Option<Digest>,
    pub human_action_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeFinalizationProjection {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disposition: Option<String>,
    pub action: String,
    pub reliable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_state: Option<FinalizationObservationState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FinalizationError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_action: Option<FinalizationActionProjection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<OutcomeFinalizationCleanupProjection>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeFinalizationResourceDisposition {
    Deleted,
    Retained,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeFinalizationResource {
    pub kind: String,
    pub identity: String,
    pub state: String,
    pub disposition: OutcomeFinalizationResourceDisposition,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OutcomeFinalizationCleanupProjection {
    pub deleted_count: u32,
    pub retained_count: u32,
    pub unknown_count: u32,
    pub resources: Vec<OutcomeFinalizationResource>,
    pub reason: String,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkItemActionIssueKind {
    Missing,
    Unknown,
    Malformed,
    Unsupported,
    Contradictory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkItemAdmissionState {
    Allowed,
    Blocked,
    NeedsHumanDecision,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemActionIssue {
    pub kind: WorkItemActionIssueKind,
    pub code: String,
    pub message: String,
}

pub const PREPARED_START_RETRY_HOLD_BLOCKER: &str = "prepared_start_retry_held";

pub fn prepared_start_retry_is_held(status: &serde_json::Value, work_item: &str) -> bool {
    status.get("workItemId").and_then(serde_json::Value::as_str) == Some(work_item)
        && status
            .get("blockers")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|blockers| {
                blockers
                    .iter()
                    .any(|item| item.as_str() == Some(PREPARED_START_RETRY_HOLD_BLOCKER))
            })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemActionExplanation {
    pub guide_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_action: Option<String>,
    pub recommendation_reason: String,
    pub admission_state: WorkItemAdmissionState,
    pub issues: Vec<WorkItemActionIssue>,
    pub human_decision_required: bool,
    pub missing_inputs: Vec<String>,
    pub admission_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStatusSnapshot {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub base_commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub lifecycle_phase: String,
    pub governance_state: String,
    pub activity_health: String,
    pub blocking: bool,
    pub human_decision_required: bool,
    pub progress_facts: BTreeMap<String, u64>,
    pub blockers: Vec<String>,
    pub missing_evidence: Vec<String>,
    pub dependencies: Vec<String>,
    pub human_decisions: Vec<String>,
    pub risks: Vec<String>,
    pub verification: String,
    pub completion_domains: BTreeMap<String, String>,
    pub governance_permissions: Vec<String>,
    pub source_digests: BTreeMap<String, Digest>,
    pub unknowns: Vec<String>,
    #[serde(default)]
    pub raw_scanner_unknowns: Vec<String>,
    #[serde(default)]
    pub material_manifest_digest: Option<Digest>,
    #[serde(default)]
    pub review_receipt_digest: Option<Digest>,
    #[serde(default)]
    pub review_assurance: Option<MaterialInspectionReviewAssurance>,
    #[serde(default)]
    pub effective_unknowns: Vec<String>,
    pub diagnostics: Vec<String>,
    pub snapshot_digest: Digest,
    pub evidence_freshness: WorkItemEvidenceFreshness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_verification_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub safe_actions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_explanation: Option<WorkItemActionExplanation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_authorization: Option<TaskAuthorizationProjection>,
    pub status_digest: Digest,
    pub historical: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemEvidenceFreshness {
    pub state: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStatusIndexEntry {
    pub work_item_id: String,
    pub governance_state: String,
    pub status_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<WorkItemStatusSnapshot>,
    pub unknowns: Vec<String>,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStatusIndex {
    pub schema_version: u32,
    pub repository_id: String,
    pub snapshot_digest: Digest,
    pub counts: BTreeMap<String, u64>,
    pub items: Vec<WorkItemStatusIndexEntry>,
    pub unknowns: Vec<String>,
    pub diagnostics: Vec<String>,
    pub index_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityConfidence {
    Unknown,
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityTruth {
    pub capability: String,
    pub state: TruthState,
    pub confidence: CapabilityConfidence,
    pub source: FactOrigin,
    pub evidence_refs: Vec<String>,
    pub verification: Option<String>,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityTruthRegistry {
    pub schema_version: u32,
    pub repository_id: String,
    pub snapshot_digest: Digest,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub capabilities: Vec<CapabilityTruth>,
    pub adopter_capabilities: Vec<AdopterCapabilityTruth>,
    pub exclusions: Vec<CapabilityExclusion>,
    pub unknowns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_governance: Option<ProjectGovernanceProjection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdopterCapabilityState {
    RuntimeSupported,
    RepositoryBound,
    Observed,
    ProfileConfirmed,
    AdopterAccepted,
    External,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityOwnership {
    Runtime,
    Repository,
    ExternalProvider,
    AdopterOrReleaseDomain,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdopterCapabilityTruth {
    pub id: String,
    pub state: AdopterCapabilityState,
    pub ownership: CapabilityOwnership,
    pub adopter_facing: bool,
    pub evidence_refs: Vec<String>,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilityExclusion {
    pub id: String,
    pub ownership: CapabilityOwnership,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GovernanceCost {
    pub snapshot_git_calls: usize,
    pub snapshot_files_read: usize,
    pub snapshot_files_hashed: usize,
    pub verification_runs: usize,
    pub verification_nodes_executed: usize,
    pub verification_nodes_reused: usize,
    pub elapsed_ms: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosisState {
    Known,
    Unknown,
}

fn default_measurement_scope() -> String {
    "legacy_record_scope_unknown".into()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceDiagnosis {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: Option<String>,
    pub state: DiagnosisState,
    pub cost: GovernanceCost,
    pub bottlenecks: Vec<String>,
    pub unknowns: Vec<String>,
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub phases: Vec<PerformancePhase>,
    #[serde(default)]
    pub counters: PerformanceCounters,
    #[serde(default = "default_measurement_scope")]
    pub measurement_scope: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformancePhase {
    pub name: String,
    pub elapsed_ns: u128,
    pub measurement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceCounters {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hashed_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_calls: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_processes: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemIntelligence {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub depends_on: Vec<String>,
    pub conflicts_with: Vec<String>,
    pub parallelizable: bool,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemCompatibility {
    pub repository_id: String,
    pub work_item_id: String,
    pub compatible: bool,
    pub dependencies_satisfied: bool,
    pub conflicts: Vec<String>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("unsupported protocol major version {0}")]
    UnsupportedMajor(u32),
    #[error("unsupported agent interface version {0}")]
    UnsupportedAgentInterface(u32),
    #[error("malformed protocol version")]
    Malformed,
}

pub fn validate_protocol_version(version: u32) -> Result<(), ProtocolError> {
    if version == PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(ProtocolError::UnsupportedMajor(version))
    }
}

pub fn validate_agent_interface_version(version: u32) -> Result<(), ProtocolError> {
    if version == AGENT_INTERFACE_VERSION {
        Ok(())
    } else {
        Err(ProtocolError::UnsupportedAgentInterface(version))
    }
}

pub fn canonical_json<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(value)
}

pub fn digest_json<T: Serialize>(value: &T) -> Result<Digest, serde_json::Error> {
    Ok(Digest::sha256_bytes(&canonical_json(value)?))
}

#[cfg(test)]
mod evidence_class_stage_tests {
    use super::*;
    use serde_json::json;

    fn contract() -> Contract {
        serde_json::from_value(json!({
            "protocolVersion":1,"repositoryId":"stage-fixture","workItemId":"WI-STAGES",
            "intent":{"businessGoal":"bounded verification","userGoal":"finish honestly",
                "problem":"final evidence cannot precede its execution","constraints":[],
                "nonGoals":[],"rationale":"separate evidence boundaries"},
            "goal":"keep final acceptance strict","scope":["src/**"],"outOfScope":[],
            "risk":"low","authority":"authorized","acceptanceCriteria":["no missing final evidence"],
            "requiredEvidenceClasses":["verification","build_inputs","adopter_acceptance"],
            "baseRevision":"base","projectProfileDigest":Digest::sha256_bytes(b"profile"),
            "repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot")
        })).unwrap()
    }

    fn stages() -> serde_json::Value {
        json!({"schemaVersion":1,"classes":[
            {"class":"adopter_acceptance","requiredFrom":"finish"}
        ]})
    }

    fn opt_in(contract: &mut Contract, value: serde_json::Value) {
        contract.governance_profile = Some(json!({"evidenceClassStages":value}));
        contract.required_runtime_capabilities = vec![EVIDENCE_CLASS_STAGES_CAPABILITY.into()];
    }

    #[test]
    fn evidence_stages_defer_only_explicit_final_classes() {
        let mut contract = contract();
        let all = vec!["build_inputs".to_owned(), "adopter_acceptance".to_owned()];
        assert_eq!(
            contract
                .custom_evidence_classes_required_at(EvidenceClassStage::Verification)
                .unwrap(),
            all
        );
        opt_in(&mut contract, stages());
        contract.validate().unwrap();
        assert_eq!(
            contract
                .custom_evidence_classes_required_at(EvidenceClassStage::Verification)
                .unwrap(),
            vec!["build_inputs"]
        );
        assert_eq!(
            contract
                .custom_evidence_classes_required_at(EvidenceClassStage::Finish)
                .unwrap(),
            all
        );
        opt_in(
            &mut contract,
            json!({"schemaVersion":1,"classes":[
                {"class":"adopter_acceptance","requiredFrom":"verification"}
            ]}),
        );
        assert_eq!(
            contract
                .custom_evidence_classes_required_at(EvidenceClassStage::Verification)
                .unwrap(),
            all
        );
    }

    #[test]
    fn evidence_stages_reject_ambiguous_and_builtin_declarations() {
        let entry = json!({"class":"adopter_acceptance","requiredFrom":"finish"});
        for value in [
            serde_json::Value::Null,
            json!({"schemaVersion":2,"classes":[entry.clone()]}),
            json!({"schemaVersion":1,"classes":[]}),
            json!({"schemaVersion":1,"classes":[entry.clone(),entry.clone()]}),
            json!({"schemaVersion":1,"classes":[entry],"fallback":"finish"}),
            json!({"schemaVersion":1,"classes":[{"class":"unknown","requiredFrom":"finish"}]}),
            json!({"schemaVersion":1,"classes":[{"class":"verification","requiredFrom":"finish"}]}),
            json!({"schemaVersion":1,"classes":[{"class":"adopter_acceptance ","requiredFrom":"finish"}]}),
            json!({"schemaVersion":1,"classes":[{"class":"adopter_acceptance","requiredFrom":"release"}]}),
            json!({"schemaVersion":1,"classes":[{"class":"adopter_acceptance","requiredFrom":"finish","passed":true}]}),
        ] {
            let mut contract = contract();
            opt_in(&mut contract, value.clone());
            assert!(contract.validate().is_err(), "accepted {value}");
            assert!(
                contract
                    .custom_evidence_classes_required_at(EvidenceClassStage::Verification)
                    .is_err()
            );
        }
        for builtin in [
            "delegated:github",
            "delegated_evidence",
            "external_evidence",
            "verification_receipt",
        ] {
            let mut contract = contract();
            contract.required_evidence_classes.push(builtin.into());
            opt_in(
                &mut contract,
                json!({"schemaVersion":1,"classes":[{"class":builtin,"requiredFrom":"finish"}]}),
            );
            assert!(contract.validate().is_err(), "deferred builtin {builtin}");
        }
        let mut duplicate = contract();
        duplicate
            .required_evidence_classes
            .push("adopter_acceptance".into());
        opt_in(&mut duplicate, stages());
        assert!(duplicate.validate().is_err());
    }

    #[test]
    fn evidence_stages_require_the_protected_capability_both_ways() {
        let mut contract = contract();
        contract.governance_profile = Some(json!({"evidenceClassStages":stages()}));
        assert!(
            contract.validate().is_err(),
            "unguarded semantics must fail closed"
        );
        contract.governance_profile = None;
        contract
            .required_runtime_capabilities
            .push(EVIDENCE_CLASS_STAGES_CAPABILITY.into());
        assert!(
            contract.validate().is_err(),
            "capability without declaration must fail closed"
        );
        opt_in(&mut contract, stages());
        contract
            .required_runtime_capabilities
            .push("future-unsupported-evidence-stage".into());
        let errors = contract.validate().unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| error.contains("unsupported capability")
                    && error.contains("future-unsupported-evidence-stage")),
            "{errors:?}"
        );
    }

    #[test]
    fn evidence_stages_amendment_is_sensitive_and_adds_protected_capability() {
        let contract = contract();
        let request = ContractAmendmentRequest {
            schema_version: 1,
            change_id: "stages".into(),
            expected_contract_digest: Digest::sha256_bytes(b"fixture"),
            reason: "review the explicit final boundary".into(),
            development_review: None,
            changes: vec![ContractAmendmentChange {
                path: "/governanceProfile".into(),
                operation: ContractAmendmentOperation::Set,
                value: Some(json!({"evidenceClassStages":stages()})),
            }],
        };
        assert_eq!(
            contract_amendment_field_class("/governanceProfile/evidenceClassStages").unwrap(),
            ContractAmendmentFieldClass::SensitivePlanEditable
        );
        let amended = apply_contract_amendment(&contract, &request).unwrap();
        assert!(
            amended
                .required_runtime_capabilities
                .contains(&EVIDENCE_CLASS_STAGES_CAPABILITY.into())
        );
        assert_eq!(
            amended.required_evidence_classes,
            contract.required_evidence_classes
        );
        let mut invalid = request.clone();
        invalid.changes[0].path = "/requiredRuntimeCapabilities".into();
        invalid.changes[0].value = Some(json!([]));
        assert!(apply_contract_amendment(&amended, &invalid).is_err());
        invalid.changes[0].path = "/governanceProfile/evidenceClassStages".into();
        invalid.changes[0].operation = ContractAmendmentOperation::Clear;
        invalid.changes[0].value = None;
        assert!(
            apply_contract_amendment(&amended, &invalid).is_err(),
            "removing enforcement must not drop the guard"
        );
    }
}

pub mod probe_outcome;
pub mod source_coverage;

mod repository_file_size_report;
pub use repository_file_size_report::{RepositoryFileSizeFinding, RepositoryFileSizeReport};

mod work_item_deliverable;
pub use work_item_deliverable::{
    WORK_ITEM_DELIVERABLE_MAX_LENGTH, WORK_ITEM_DELIVERABLE_PATTERN, WorkItemDeliverable,
};
