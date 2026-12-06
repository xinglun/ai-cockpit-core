use cockpit_core::{DecisionState, Digest};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{path::PathBuf, str::FromStr};
use thiserror::Error;

pub use cockpit_interface as interface_description;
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

pub use interface_description::{
    CAPABILITY_SHOW_DEFAULT_FORMAT, CAPABILITY_SHOW_DEFAULT_LANGUAGE,
    CAPABILITY_SHOW_FORMAT_DESCRIPTION, CAPABILITY_SHOW_FORMAT_JSON,
    CAPABILITY_SHOW_FORMAT_MARKDOWN, CAPABILITY_SHOW_FORMAT_VALUES,
    CAPABILITY_SHOW_LANGUAGE_DESCRIPTION, CAPABILITY_SHOW_LANGUAGE_VALUES, CAPABILITY_SHOW_SURFACE,
    CAPABILITY_SHOW_SURFACE_DESCRIPTION, INTERFACE_DESCRIPTION_SCHEMA_VERSION,
    InterfaceDescription, InterfaceParameter, InterfaceParameterSpec, InterfaceSurface,
    OutcomeInterfaceParameterSpec, WORK_ITEM_MATERIAL_REVIEW_PLAN_SURFACE,
    WORK_ITEM_MATERIAL_REVIEW_RECORD_SURFACE, WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
    WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS, WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE,
    WORK_ITEM_OUTCOME_CANONICAL_JSON, WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
    WORK_ITEM_OUTCOME_CANONICAL_VIEW, WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
    WORK_ITEM_OUTCOME_CLI_DELIVERY, WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE,
    WORK_ITEM_OUTCOME_CLI_JSON, WORK_ITEM_OUTCOME_CLI_LANGUAGE, WORK_ITEM_OUTCOME_CLI_VIEW,
    WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID, WORK_ITEM_OUTCOME_DEFAULT_DELIVERY,
    WORK_ITEM_OUTCOME_DEFAULT_JSON, WORK_ITEM_OUTCOME_DEFAULT_VIEW,
    WORK_ITEM_OUTCOME_DELIVERY_DESCRIPTION, WORK_ITEM_OUTCOME_DISPLAY_TIMEZONE_DESCRIPTION,
    WORK_ITEM_OUTCOME_ID_DESCRIPTION, WORK_ITEM_OUTCOME_JSON_DESCRIPTION,
    WORK_ITEM_OUTCOME_LANGUAGE_DESCRIPTION, WORK_ITEM_OUTCOME_LANGUAGE_VALUES,
    WORK_ITEM_OUTCOME_MCP_DELIVERY, WORK_ITEM_OUTCOME_MCP_DELIVERY_PROGRESS,
    WORK_ITEM_OUTCOME_MCP_DISPLAY_TIMEZONE, WORK_ITEM_OUTCOME_MCP_LANGUAGE,
    WORK_ITEM_OUTCOME_MCP_VIEW, WORK_ITEM_OUTCOME_MCP_WORK_ITEM_ID, WORK_ITEM_OUTCOME_SURFACE,
    WORK_ITEM_OUTCOME_VIEW_DESCRIPTION, WORK_ITEM_OUTCOME_VIEW_FULL,
    WORK_ITEM_OUTCOME_VIEW_SUMMARY, WORK_ITEM_OUTCOME_VIEW_VALUES, WorkItemCoordinationActionSpec,
    WorkItemCoordinationParameterSpec, WorkItemOutcomeLanguage, WorkItemOutcomeQueryArgs,
    WorkItemOutcomeView, capability_show_format_is_valid, capability_show_interface_specs,
    capability_show_language_is_valid, capability_show_parameter_spec,
    normalize_work_item_outcome_language, render_interface_description_markdown,
    work_item_coordination_action_specs, work_item_coordination_action_values,
    work_item_coordination_parameter_specs, work_item_material_review_plan_interface_description,
    work_item_material_review_record_interface_description,
    work_item_outcome_interface_description, work_item_outcome_interface_specs,
    work_item_outcome_language_is_valid, work_item_outcome_mcp_request_parameter_specs,
    work_item_outcome_parameter_spec, work_item_outcome_parameter_spec_by_canonical,
    work_item_outcome_query_command, work_item_outcome_view_is_valid,
};

pub use interface_description::interface_description::{
    AUDIT_EXPORT_SURFACE, AUDIT_QUERY_SURFACE, CAPABILITY_SHOW_SURFACE_VALUES,
    WORK_ITEM_USAGE_IMPORT_INPUT_DESCRIPTION, WORK_ITEM_USAGE_IMPORT_REQUEST_DESCRIPTION,
    WORK_ITEM_USAGE_IMPORT_SURFACE, WORK_ITEM_USAGE_RECORD_INPUT_DESCRIPTION,
    WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION, WORK_ITEM_USAGE_RECORD_SURFACE,
    interface_description_for_surface, work_item_usage_import_interface_description,
    work_item_usage_record_interface_description,
};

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
pub const DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY: &str = "delegated-development-review";

pub const MATERIAL_INSPECTION_REVIEW_CAPABILITY: &str = "material-inspection-review";
pub const TASK_AUTHORIZATION_CAPABILITY: &str = "bounded-task-authorization";
pub const EVIDENCE_CLASS_STAGES_CAPABILITY: &str = "evidence-class-stages";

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

pub const TASK_AUTHORIZATION_ACTIONS: &[&str] = &[
    "modify_source",
    "checkpoint",
    "run_preflight",
    "run_verification",
    "review_development_amendment",
    "record_governance_controls",
    "record_material_review_decision",
    "finish",
    "archive_when_reviewed",
    "publish_branch",
    "create_pull_request",
    "ready_pull_request",
    "merge_pull_request",
    "close_superseded_review",
    "verify_main",
    "finalize_resources",
    "record_finalization",
    "finalize_verify",
    "cleanup_resources",
    "process_cleanup",
    "publish_native_closeout",
    "cleanup_auxiliary_resources",
];

pub const TASK_AUTHORIZATION_PUBLIC_ACTIONS: &[&str] = &[
    "publish_branch",
    "create_pull_request",
    "ready_pull_request",
    "merge_pull_request",
    "close_superseded_review",
    "verify_main",
    "publish_native_closeout",
];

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
                !["publish_native_closeout", "cleanup_auxiliary_resources"].contains(&s.as_str())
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
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizationErrorCode {
    ContractMissing,
    ContractInvalid,
    ReceiptMissing,
    ReceiptUnreadable,
    RecordCorrupt,
    UnsupportedSchema,
    EmptyField,
    InvalidDigest,
    InvalidCode,
    IdentityMismatch,
    InvalidState,
    InvalidDisposition,
    ReplayMismatch,
    TransitionForked,
    TransitionStale,
    CleanupPending,
    RuntimeMismatch,
    BaseMismatch,
    HistoricalRecoveryRequired,
    ObservationUnavailable,
    Unknown,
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
        || sync.sync_pull_request.base_branch != "main"
        || sync.sync_pull_request.base_remote != "origin"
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContractIntent {
    Text(String),
    Structured(ContractIntentDetails),
}

impl Default for ContractIntent {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl From<String> for ContractIntent {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for ContractIntent {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

impl ContractIntent {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(value) => value.trim().is_empty(),
            Self::Structured(value) => value.is_empty(),
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            Self::Structured(_) => None,
        }
    }

    pub fn structured(&self) -> Option<&ContractIntentDetails> {
        match self {
            Self::Text(_) => None,
            Self::Structured(value) => Some(value),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractIntentDetails {
    #[serde(default)]
    pub business_goal: Option<String>,
    #[serde(default)]
    pub user_goal: Option<String>,
    #[serde(default)]
    pub problem: Option<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub non_goals: Vec<String>,
    #[serde(default)]
    pub rationale: Option<String>,
}

impl ContractIntentDetails {
    fn is_empty(&self) -> bool {
        self.business_goal
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
            && self
                .user_goal
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            && self
                .problem
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            && self.constraints.is_empty()
            && self.non_goals.is_empty()
            && self
                .rationale
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioCoverageEntry {
    pub scenario: String,
    pub required: bool,
    pub status: String,
    pub evidence: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub expected_result: Option<String>,
    #[serde(default)]
    pub expected_outcome: Option<String>,
    #[serde(default)]
    pub verification_plan: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl ScenarioCoverageEntry {
    pub fn validate_initial_plan(&self, index: usize, errors: &mut Vec<String>) {
        self.validate(index, errors);
        if self.status != "unverified" || !self.evidence.is_empty() {
            errors.push(format!(
                "scenarioCoverage[{index}] initial plan must be unverified with empty evidence"
            ));
        }
    }

    fn validate(&self, index: usize, errors: &mut Vec<String>) {
        let prefix = format!("scenarioCoverage[{index}]");
        if self.scenario.trim().is_empty() {
            errors.push(format!("{prefix}.scenario is required"));
        }
        if !matches!(
            self.status.as_str(),
            "verified" | "unverified" | "not_applicable"
        ) {
            errors.push(format!(
                "{prefix}.status must be verified, unverified, or not_applicable"
            ));
        }
        if self.evidence.iter().any(|item| item.trim().is_empty()) {
            errors.push(format!(
                "{prefix}.evidence must contain only non-empty strings"
            ));
        }
        if self.status == "verified" && self.evidence.is_empty() {
            errors.push(format!(
                "{prefix}.evidence must contain at least one item when status is verified"
            ));
        }
        if self.status == "not_applicable"
            && self
                .reason
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
        {
            errors.push(format!(
                "{prefix}.reason is required when status is not_applicable"
            ));
        }
        for (name, value) in [
            ("reason", self.reason.as_deref()),
            ("expected", self.expected.as_deref()),
            ("expectedResult", self.expected_result.as_deref()),
            ("expectedOutcome", self.expected_outcome.as_deref()),
            ("verificationPlan", self.verification_plan.as_deref()),
            ("description", self.description.as_deref()),
        ] {
            if value.is_some_and(|value| value.trim().is_empty()) {
                errors.push(format!("{prefix}.{name} must be non-empty when provided"));
            }
        }
    }
}

pub fn validate_scenario_coverage_projection(
    value: &serde_json::Value,
) -> Result<Vec<ScenarioCoverageEntry>, Vec<String>> {
    let entries: Vec<ScenarioCoverageEntry> = serde_json::from_value(value.clone())
        .map_err(|error| vec![format!("scenarioCoverage has invalid shape: {error}")])?;
    let mut errors = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        entry.validate(index, &mut errors);
        if !names.insert(entry.scenario.clone()) {
            errors.push(format!(
                "scenarioCoverage contains duplicate scenario {}",
                entry.scenario
            ));
        }
    }
    if errors.is_empty() {
        Ok(entries)
    } else {
        Err(errors)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContractSource {
    Legacy(String),
    Structured(ContractSourceDetails),
}

impl From<String> for ContractSource {
    fn from(value: String) -> Self {
        Self::Legacy(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractSourceDetails {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VerificationDeclaration {
    Legacy(String),
    Check(VerificationCheck),
}

impl From<String> for VerificationDeclaration {
    fn from(value: String) -> Self {
        Self::Legacy(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCheck {
    pub check: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers_scenarios: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers_constraints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractRiskAssessment {
    pub level: String,
    #[serde(default)]
    pub risk_types: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractAgentCapability {
    pub can_implement: bool,
    pub can_verify: bool,
    pub needs_human_decision: bool,
    #[serde(default)]
    pub blocked_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractExecutionDecision {
    pub status: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckpointPolicy {
    #[serde(default = "default_checkpoint_policy_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_checkpoint_policy_profile")]
    pub profile: String,
    #[serde(default)]
    pub required_before_finish: bool,
    #[serde(default)]
    pub required_stages: Vec<String>,
    #[serde(default)]
    pub required_checks: Vec<String>,
}

fn default_checkpoint_policy_schema_version() -> u32 {
    1
}

fn default_checkpoint_policy_profile() -> String {
    "standard".into()
}

impl CheckpointPolicy {
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push("checkpointPolicy.schemaVersion must be 1".into());
        }
        if !matches!(
            self.profile.as_str(),
            "light" | "standard" | "strict" | "release"
        ) {
            errors.push(
                "checkpointPolicy.profile must be light, standard, strict, or release".into(),
            );
        }
        let allowed_stages = ["before_edit", "before_finish"];
        for stage in &self.required_stages {
            if !allowed_stages.contains(&stage.as_str()) {
                errors.push(format!(
                    "checkpointPolicy.requiredStages contains unsupported stage {stage}"
                ));
            }
        }
        if self
            .required_stages
            .windows(2)
            .any(|pair| pair[0] == pair[1])
        {
            errors.push("checkpointPolicy.requiredStages must not contain duplicates".into());
        }
        if self.required_before_finish && self.required_stages.is_empty() {
            errors.push(
                "checkpointPolicy.requiredStages is required when requiredBeforeFinish is true"
                    .into(),
            );
        }
        if self
            .required_checks
            .iter()
            .any(|check| check.trim().is_empty())
        {
            errors.push("checkpointPolicy.requiredChecks must contain non-empty names".into());
        }
        let mut checks = self.required_checks.clone();
        checks.sort();
        checks.dedup();
        if checks.len() != self.required_checks.len() {
            errors.push("checkpointPolicy.requiredChecks must not contain duplicates".into());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckpointEvidence {
    #[serde(default = "default_checkpoint_evidence_schema_version")]
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub stage: String,
    pub recorded: bool,
    pub contract_hash: String,
    pub repository_snapshot_digest: Digest,
    pub acceptance_count: u64,
    pub unknown_count: u64,
    pub required_checks: u64,
    pub required_checks_passed: u64,
    #[serde(default)]
    pub original_before_edit_contract_hash: Option<String>,
    #[serde(default)]
    pub previous_contract_hash: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub verification_started: bool,
    #[serde(default)]
    pub invalidated_required_checks: Vec<String>,
    #[serde(default)]
    pub required_checks_passed_at_amendment: Option<u64>,
    pub recorded_at: String,
}

fn default_checkpoint_evidence_schema_version() -> u32 {
    1
}

impl CheckpointEvidence {
    pub fn validate_shape(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push("checkpointEvidence.schemaVersion must be 1".into());
        }
        if self.repository_id.trim().is_empty() {
            errors.push("checkpointEvidence.repositoryId is required".into());
        }
        if self.work_item_id.trim().is_empty() {
            errors.push("checkpointEvidence.workItemId is required".into());
        }
        if !matches!(
            self.stage.as_str(),
            "before_edit" | "before_finish" | "contract_amendment_revalidation"
        ) {
            errors.push("checkpointEvidence.stage is unsupported".into());
        }
        if !self.recorded {
            errors.push("checkpointEvidence.recorded must be true".into());
        }
        if self.contract_hash.trim().is_empty() {
            errors.push("checkpointEvidence.contractHash is required".into());
        }
        if self.recorded_at.trim().is_empty() {
            errors.push("checkpointEvidence.recordedAt is required".into());
        }
        if self.stage == "before_edit" && self.required_checks_passed != 0 {
            errors.push("before_edit checkpointEvidence must have zero passed checks".into());
        }
        if self.stage == "contract_amendment_revalidation" {
            if self
                .original_before_edit_contract_hash
                .as_deref()
                .is_none_or(str::is_empty)
            {
                errors.push(
                    "contract amendment checkpoint requires originalBeforeEditContractHash".into(),
                );
            }
            if self
                .previous_contract_hash
                .as_deref()
                .is_none_or(str::is_empty)
            {
                errors.push("contract amendment checkpoint requires previousContractHash".into());
            }
            if self.reason.as_deref().is_none_or(str::is_empty) {
                errors.push("contract amendment checkpoint requires reason".into());
            }
            if self.required_checks_passed != 0 {
                errors.push(
                    "contract amendment checkpoint must reset requiredChecksPassed to zero".into(),
                );
            }
            if self.verification_started && self.invalidated_required_checks.is_empty() {
                errors.push("post-verification amendment must invalidate required checks".into());
            }
        }
        if self.required_checks_passed > self.required_checks {
            errors.push(
                "checkpointEvidence.requiredChecksPassed cannot exceed requiredChecks".into(),
            );
        }
        if self.verification_started && self.required_checks_passed_at_amendment.is_none() {
            errors.push(
                "verification-started checkpoint amendment requires requiredChecksPassedAtAmendment"
                    .into(),
            );
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightDecisionEvidence {
    pub schema_version: u32,
    pub decision_id: String,
    pub decision: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub contract_digest: Digest,
    pub preflight_decision_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub recorded_at: String,
    pub recorded_by: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BaselineDirtyPath {
    pub path: String,
    pub status: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumePredecessorClosure {
    pub status_closed: bool,
    pub pr_merged: bool,
    pub closure_succeeded: bool,
    pub local_branch_deleted: bool,
    pub remote_branch_deleted: bool,
    pub base_synchronized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeHistoryEntry {
    pub resume_version: u32,
    pub from_base_commit: String,
    pub to_base_commit: String,
    pub base_remote: String,
    pub base_branch: String,
    pub work_branch: String,
    pub recorded_at: String,
    pub prior_contract_digest: Digest,
    pub predecessor_work_item_id: String,
    pub predecessor_merge_commit: String,
    pub predecessor_manifest_path: String,
    pub predecessor_closure: ResumePredecessorClosure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynchronizationCheckpoint {
    pub authorized: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynchronizationHistoryEntry {
    pub synchronization_version: u32,
    pub from_base_commit: String,
    pub to_base_commit: String,
    pub base_remote: String,
    pub base_branch: String,
    pub work_branch: String,
    pub recorded_at: String,
    pub prior_contract_digest: Digest,
    pub prior_summary_digest: Digest,
    pub rebase_head_before: String,
    pub rebase_head_after: String,
    #[serde(default)]
    pub checkpoint_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalIdentityEvidencePayload {
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub pull_request: Option<u64>,
    #[serde(default)]
    pub review_id: Option<u64>,
    #[serde(default)]
    pub commit_sha: Option<String>,
    #[serde(default)]
    pub direct_user_instruction_ref: Option<String>,
    #[serde(default)]
    pub direct_user_instruction_digest: Option<Digest>,
    #[serde(default)]
    pub authorized_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalIdentityEvidence {
    pub schema_version: u32,
    pub approval_type: String,
    pub identity_level: String,
    pub actor: String,
    #[serde(default)]
    pub provider: Option<String>,
    pub evidence: ApprovalIdentityEvidencePayload,
    pub scope: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalEvidence {
    pub approved: bool,
    pub approved_by: String,
    pub reason: String,
    #[serde(default)]
    pub identity_evidence: Option<ApprovalIdentityEvidence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestrictedWriteApproval {
    pub approved: bool,
    pub approved_by: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DestructiveChangePolicy {
    pub allowed: bool,
    pub requires_human_approval: bool,
    #[serde(default)]
    pub allow_patterns: Vec<String>,
    #[serde(default)]
    pub approval_evidence: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewProfile {
    pub schema_version: u32,
    pub permitted_unknown: String,
    pub permitted_cause: String,
    pub assurance: String,
    pub reviewer_actor: String,
    pub authority_source: String,
    pub accept_residual_risk: bool,
}

impl MaterialInspectionReviewProfile {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("materialInspectionReview schemaVersion must be 1".into());
        }
        if self.permitted_unknown != "repository_material_inspection_unavailable" {
            return Err("materialInspectionReview permittedUnknown is unsupported".into());
        }
        if self.permitted_cause != "readable_committed_rust_syntax_unknown" {
            return Err("materialInspectionReview permittedCause is unsupported".into());
        }
        if self.assurance != "self_declared" {
            return Err("materialInspectionReview assurance must be self_declared".into());
        }
        let actor = self.reviewer_actor.strip_prefix("agent:");
        if !actor.is_some_and(|actor| {
            actor.len() <= 128
                && actor
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && actor.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/')
                })
        }) {
            return Err(
                "materialInspectionReview reviewerActor must be a concrete agent actor".into(),
            );
        }
        if self.authority_source.trim().is_empty()
            || self.authority_source.trim() != self.authority_source
        {
            return Err("materialInspectionReview authoritySource must be concrete".into());
        }
        if !self.accept_residual_risk {
            return Err("materialInspectionReview acceptResidualRisk must be true".into());
        }
        Ok(())
    }
}

pub const MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialInspectionReviewDecision {
    AcceptPermittedUnknowns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialInspectionReviewAssurance {
    SelfDeclared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewEvidenceRef {
    pub path: String,
    pub digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewDecisionInput {
    pub schema_version: u32,
    pub decision: MaterialInspectionReviewDecision,
    pub request_digest: Digest,
    pub reviewer_actor: String,
    pub authority_source: String,
    pub assurance: MaterialInspectionReviewAssurance,
    pub evidence_refs: Vec<MaterialInspectionReviewEvidenceRef>,
    pub rationale: String,
    pub residual_risk: String,
}

pub fn material_inspection_review_decision_input_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "description": "Self-declared decision bound to one canonical material-review request. It records no authenticated identity or release approval.",
        "required": [
            "schemaVersion", "decision", "requestDigest", "reviewerActor",
            "authoritySource", "assurance", "evidenceRefs", "rationale", "residualRisk"
        ],
        "properties": {
            "schemaVersion": {"type": "integer", "const": MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION},
            "decision": {"type": "string", "enum": ["accept_permitted_unknowns"]},
            "requestDigest": {"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"},
            "reviewerActor": {"type": "string", "minLength": 1},
            "authoritySource": {"type": "string", "minLength": 1},
            "assurance": {"type": "string", "enum": ["self_declared"]},
            "evidenceRefs": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["path", "digest"],
                    "properties": {
                        "path": {"type": "string", "minLength": 1},
                        "digest": {"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"}
                    }
                }
            },
            "rationale": {"type": "string", "minLength": 1},
            "residualRisk": {"type": "string", "minLength": 1}
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewDecisionReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub material_manifest_digest: Digest,
    pub profile_digest: Digest,
    pub request_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_source_head: Option<String>,
    pub decision: MaterialInspectionReviewDecision,
    pub reviewer_actor: String,
    pub recorded_by: String,
    pub authority_source: String,
    pub assurance: MaterialInspectionReviewAssurance,
    pub evidence_refs: Vec<MaterialInspectionReviewEvidenceRef>,
    pub rationale: String,
    pub residual_risk: String,
    pub recorded_at: String,
    pub receipt_digest: Digest,
}

impl MaterialInspectionReviewDecisionReceipt {
    pub fn canonical_digest(&self) -> Result<Digest, String> {
        let mut value = serde_json::to_value(self)
            .map_err(|error| format!("cannot encode material review receipt: {error}"))?;
        let fields = value
            .as_object_mut()
            .ok_or_else(|| "material review receipt did not encode as a JSON object".to_owned())?;
        if fields.remove("receiptDigest").is_none() {
            return Err("material review receipt digest field is missing".into());
        }
        digest_json(&("ai-cockpit:material-inspection-review-decision:v1", value))
            .map_err(|error| format!("cannot digest material review receipt: {error}"))
    }

    pub fn validate_integrity(&self) -> Result<(), String> {
        for digest in [
            &self.contract_digest,
            &self.material_manifest_digest,
            &self.profile_digest,
            &self.request_digest,
            &self.receipt_digest,
        ]
        .into_iter()
        .chain(self.evidence_refs.iter().map(|reference| &reference.digest))
        {
            digest
                .as_str()
                .parse::<Digest>()
                .map_err(|_| "material review receipt contains an invalid digest".to_owned())?;
        }
        if self.schema_version != MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION {
            return Err("unsupported material review receipt schema version".into());
        }
        if self.canonical_digest()? != self.receipt_digest {
            return Err("material review receipt digest does not match canonical content".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClassStage {
    Verification,
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceClassStageRequirement {
    pub class: String,
    pub required_from: EvidenceClassStage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceClassStages {
    pub schema_version: u32,
    pub classes: Vec<EvidenceClassStageRequirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FormalVerificationDecision {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemFormalVerification {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<FormalVerificationDecision>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contract {
    pub protocol_version: u32,
    #[serde(default)]
    pub contract_version: Option<u32>,
    pub repository_id: String,
    #[serde(default)]
    pub work_item_id: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    pub intent: ContractIntent,
    pub goal: String,
    pub scope: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub risk: String,
    pub authority: String,
    pub acceptance_criteria: Vec<String>,
    pub required_evidence_classes: Vec<String>,
    #[serde(default)]
    pub sources: Vec<ContractSource>,
    #[serde(default)]
    pub verification: Vec<VerificationDeclaration>,
    pub base_revision: String,
    pub project_profile_digest: Digest,
    pub repository_snapshot_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_context: Option<ResourceFinalizationContext>,
    #[serde(default)]
    pub base_commit: Option<String>,
    #[serde(default)]
    pub baseline_dirty_paths: Vec<BaselineDirtyPath>,
    #[serde(default)]
    pub archive_sequence: Option<u64>,
    #[serde(default)]
    pub resume_history: Vec<ResumeHistoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_decision_path: Option<String>,
    #[serde(default)]
    pub synchronization_checkpoint: Option<SynchronizationCheckpoint>,
    #[serde(default)]
    pub synchronization_history: Vec<SynchronizationHistoryEntry>,
    #[serde(default)]
    pub guidelines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formal_verification: Option<WorkItemFormalVerification>,
    #[serde(default)]
    pub acceptance: Option<Vec<String>>,
    #[serde(default)]
    pub pre_review_warnings: Vec<String>,
    #[serde(default)]
    pub authority_evidence: Option<AuthorityEvidence>,
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default)]
    pub governance_policy: Option<GovernancePolicy>,
    #[serde(default)]
    pub problem_statement: Option<String>,
    #[serde(default)]
    pub risk_assessment: Option<ContractRiskAssessment>,
    #[serde(default)]
    pub agent_capability: Option<ContractAgentCapability>,
    #[serde(default)]
    pub execution_decision: Option<ContractExecutionDecision>,
    #[serde(default)]
    pub destructive_change_policy: Option<DestructiveChangePolicy>,
    #[serde(default)]
    pub rollback_note: Option<String>,
    #[serde(default)]
    pub rollback_plan: Option<serde_json::Value>,
    #[serde(default)]
    pub unknowns: Vec<String>,
    #[serde(default)]
    pub not_codable: Option<bool>,
    #[serde(default)]
    pub scenario_coverage: Option<serde_json::Value>,
    #[serde(default)]
    pub concurrency_boundary: Option<ConcurrencyBoundary>,
    #[serde(default)]
    pub checkpoint_policy: Option<CheckpointPolicy>,
    #[serde(default)]
    pub human_decision_points: Option<serde_json::Value>,
    #[serde(default)]
    pub documentation_impact: Option<serde_json::Value>,
    #[serde(default)]
    pub performance_impact: Option<serde_json::Value>,
    #[serde(default)]
    pub residual_risk_expectation: Option<String>,
    #[serde(default)]
    pub governance_profile: Option<serde_json::Value>,
    #[serde(default)]
    pub requested_operation: Option<String>,
    #[serde(default)]
    pub implementation_surface: Option<serde_json::Value>,
    #[serde(default)]
    pub restricted_write_approval: Option<serde_json::Value>,
    #[serde(default)]
    pub adoption_bootstrap_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_runtime_capabilities: Vec<String>,
}

impl Contract {
    pub fn custom_required_evidence_classes(&self) -> Vec<String> {
        self.required_evidence_classes
            .iter()
            .filter(|class| {
                let normalized = class.to_ascii_lowercase();
                !matches!(
                    normalized.as_str(),
                    "verification"
                        | "verification_receipt"
                        | "verification-receipt"
                        | "delegated_evidence"
                        | "external_evidence"
                ) && !normalized.starts_with("delegated:")
            })
            .cloned()
            .collect()
    }

    pub fn evidence_class_stages(&self) -> Result<Option<EvidenceClassStages>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|profile| profile.get("evidenceClassStages"))
        else {
            return Ok(None);
        };
        let stages: EvidenceClassStages = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid evidenceClassStages: {error}"))?;
        if stages.schema_version != 1 || stages.classes.is_empty() {
            return Err("evidenceClassStages requires schemaVersion1 and non-empty classes".into());
        }
        let custom = self.custom_required_evidence_classes();
        let mut seen = std::collections::BTreeSet::new();
        for entry in &stages.classes {
            if entry.class.trim().is_empty()
                || entry.class.trim() != entry.class
                || entry.class.chars().any(char::is_control)
                || !custom.contains(&entry.class)
                || custom.iter().filter(|class| *class == &entry.class).count() != 1
                || !seen.insert(entry.class.as_str())
            {
                return Err(format!(
                    "evidenceClassStages class {:?} must name one unique declared custom evidence class",
                    entry.class
                ));
            }
        }
        Ok(Some(stages))
    }

    pub fn custom_evidence_classes_required_at(
        &self,
        boundary: EvidenceClassStage,
    ) -> Result<Vec<String>, String> {
        let stages = self.evidence_class_stages()?;
        let guarded = self
            .required_runtime_capabilities
            .iter()
            .any(|capability| capability == EVIDENCE_CLASS_STAGES_CAPABILITY);
        if stages.is_some() != guarded {
            return Err("evidenceClassStages and evidence-class-stages capability must be declared together".into());
        }
        Ok(self
            .custom_required_evidence_classes()
            .into_iter()
            .filter(|class| {
                boundary == EvidenceClassStage::Finish
                    || !stages.as_ref().is_some_and(|stages| {
                        stages.classes.iter().any(|entry| {
                            &entry.class == class
                                && entry.required_from == EvidenceClassStage::Finish
                        })
                    })
            })
            .collect())
    }

    pub fn task_authorization_policy(&self) -> Result<Option<TaskAuthorizationPolicy>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|p| p.get("taskAuthorization"))
        else {
            return Ok(None);
        };
        let policy: TaskAuthorizationPolicy = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid taskAuthorization: {e}"))?;
        policy.validate()?;
        Ok(Some(policy))
    }

    pub fn development_review_policy(&self) -> Result<Option<DevelopmentReviewPolicy>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|p| p.get("developmentReview"))
        else {
            return Ok(None);
        };
        let policy: DevelopmentReviewPolicy = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid developmentReview: {e}"))?;
        policy.validate()?;
        Ok(Some(policy))
    }

    pub fn material_inspection_review_profile(
        &self,
    ) -> Result<Option<MaterialInspectionReviewProfile>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|profile| profile.get("materialInspectionReview"))
        else {
            return Ok(None);
        };
        let profile: MaterialInspectionReviewProfile = serde_json::from_value(value.clone())
            .map_err(|error| format!("materialInspectionReview is invalid: {error}"))?;
        profile.validate()?;
        Ok(Some(profile))
    }

    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let is_v2 = self.contract_version == Some(2);

        if let Some(plan) = &self.formal_verification {
            match &plan.recommendation {
                Some(reason) if reason.trim().is_empty() => {
                    errors.push("formalVerification.recommendation must not be blank".into());
                }
                None if plan.decision.is_none() => {
                    errors.push(
                        "formalVerification needs a recommendation or an explicit decision".into(),
                    );
                }
                _ => {}
            }
        }

        if let Err(error) = self.custom_evidence_classes_required_at(EvidenceClassStage::Finish) {
            errors.push(error);
        }

        let mut previous_capability: Option<&str> = None;
        for capability in &self.required_runtime_capabilities {
            if capability.trim().is_empty()
                || capability.trim() != capability
                || !capability
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            {
                errors.push(
                    "requiredRuntimeCapabilities entries must be lowercase capability identifiers"
                        .into(),
                );
            }
            if !AGENT_INTERFACE_CAPABILITIES.contains(&capability.as_str()) {
                errors.push(format!(
                    "requiredRuntimeCapabilities contains unsupported capability {capability:?}"
                ));
            }
            if previous_capability.is_some_and(|previous| previous >= capability.as_str()) {
                errors.push("requiredRuntimeCapabilities must be unique and sorted".into());
            }
            previous_capability = Some(capability);
        }

        let delegated_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|c| c == DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY);
        match self.development_review_policy() {
            Ok(Some(_)) if !delegated_guard => errors
                .push("developmentReview requires delegated-development-review capability".into()),
            Ok(None) if delegated_guard => errors.push(
                "delegated-development-review capability requires explicit developmentReview"
                    .into(),
            ),
            Err(e) => errors.push(e),
            _ => {}
        }

        let task_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|c| c == TASK_AUTHORIZATION_CAPABILITY);
        match self.task_authorization_policy() {
            Ok(Some(_)) if !task_guard => errors
                .push("taskAuthorization requires bounded-task-authorization capability".into()),
            Ok(None) if task_guard => errors.push(
                "bounded-task-authorization capability requires explicit taskAuthorization".into(),
            ),
            Err(e) => errors.push(e),
            _ => {}
        }

        let has_material_review_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|capability| capability == MATERIAL_INSPECTION_REVIEW_CAPABILITY);
        match self.material_inspection_review_profile() {
            Ok(Some(_)) if !has_material_review_guard => errors.push(format!(
                "materialInspectionReview requires protected requiredRuntimeCapabilities {MATERIAL_INSPECTION_REVIEW_CAPABILITY}"
            )),
            Ok(None) if has_material_review_guard => errors.push(format!(
                "requiredRuntimeCapabilities {MATERIAL_INSPECTION_REVIEW_CAPABILITY} requires materialInspectionReview opt-in"
            )),
            Err(error) => errors.push(error),
            _ => {}
        }

        if let Some(resource_context) = &self.resource_context
            && let Err(error) = validate_resource_finalization_context(resource_context)
        {
            errors.push(error.to_string());
        }

        if let Some(version) = self.contract_version
            && version != 2
        {
            errors.push(format!("unsupported contractVersion {version}"));
        }

        if is_v2 {
            match self.mode.as_deref() {
                Some("investigate" | "author_todo" | "code" | "review" | "cleanup") => {}
                Some(other) => {
                    errors.push(format!("mode {other} is not a supported Contract V2 mode"))
                }
                None => errors.push("mode is required for Contract V2".into()),
            }
            if self
                .title
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            {
                errors.push("title is required for Contract V2".into());
            }
            if self.not_codable.is_none() {
                errors.push("notCodable is required for Contract V2".into());
            }
        }

        if let Some(base_commit) = &self.base_commit
            && base_commit != &self.base_revision
        {
            errors.push("baseCommit must match baseRevision when both are present".into());
        }
        if let Some(base_commit) = &self.base_commit
            && base_commit.trim().is_empty()
        {
            errors.push("baseCommit must be non-empty when present".into());
        }
        if let Some(acceptance) = &self.acceptance
            && acceptance != &self.acceptance_criteria
        {
            errors.push("acceptance must match acceptanceCriteria when both are present".into());
        }

        for (index, criterion) in self.acceptance_criteria.iter().enumerate() {
            if criterion.trim().is_empty() {
                errors.push(format!("acceptanceCriteria[{index}] must be non-empty"));
            }
        }

        if let Some(value) = &self.scenario_coverage
            && let Err(scenario_errors) = validate_scenario_coverage_projection(value)
        {
            errors.extend(scenario_errors);
        }

        if let Some(boundary) = &self.concurrency_boundary
            && let Err(error) = boundary.validate()
        {
            errors.push(error);
        }

        if let Some(policy) = &self.checkpoint_policy
            && let Err(policy_errors) = policy.validate()
        {
            errors.extend(policy_errors);
        }

        if self.mode.as_deref() == Some("code") {
            if !self.unknowns.is_empty() {
                errors.push("code mode requires unknowns to be empty".into());
            }
            if self.not_codable == Some(true) {
                errors.push("code mode requires notCodable to be false".into());
            }
        }

        for (index, item) in self.baseline_dirty_paths.iter().enumerate() {
            if item.path.trim().is_empty() || item.path.starts_with('/') || item.path.contains("..")
            {
                errors.push(format!(
                    "baselineDirtyPaths[{index}].path must be repository-relative"
                ));
            }
            if item.status.trim().is_empty() {
                errors.push(format!("baselineDirtyPaths[{index}].status is required"));
            }
            if item.fingerprint.trim().is_empty() {
                errors.push(format!(
                    "baselineDirtyPaths[{index}].fingerprint is required"
                ));
            }
        }

        if self.archive_sequence == Some(0) {
            errors.push("archiveSequence must be a positive integer".into());
        }

        if self.predecessor_work_item_id.is_some() {
            if self
                .predecessor_work_item_id
                .as_deref()
                .is_none_or(|value| value.is_empty())
                || self.predecessor_contract_digest.is_none()
                || self
                    .recovery_decision_path
                    .as_deref()
                    .is_none_or(|value| value.is_empty())
            {
                errors.push(
                    "successor Contract requires predecessorWorkItemId, predecessorContractDigest, and recoveryDecisionPath".into(),
                );
            }
            if self.predecessor_work_item_id.as_deref() == Some(self.work_item_id.as_str()) {
                errors.push(
                    "successor Contract predecessorWorkItemId must differ from workItemId".into(),
                );
            }
        } else if self.predecessor_contract_digest.is_some()
            || self.recovery_decision_path.is_some()
        {
            errors.push(
                "predecessorContractDigest and recoveryDecisionPath require predecessorWorkItemId"
                    .into(),
            );
        }

        for (index, item) in self.resume_history.iter().enumerate() {
            if item.resume_version != (index as u32 + 1) {
                errors.push(format!(
                    "resumeHistory[{index}].resumeVersion must be contiguous"
                ));
            }
            if item.from_base_commit.trim().is_empty()
                || item.to_base_commit.trim().is_empty()
                || item.base_remote.trim().is_empty()
                || item.base_branch.trim().is_empty()
                || item.work_branch.trim().is_empty()
                || item.recorded_at.trim().is_empty()
                || item.predecessor_work_item_id.trim().is_empty()
                || item.predecessor_merge_commit.trim().is_empty()
                || item.predecessor_manifest_path.trim().is_empty()
            {
                errors.push(format!("resumeHistory[{index}] has an empty lineage field"));
            }
            let closure = &item.predecessor_closure;
            if !(closure.status_closed
                && closure.pr_merged
                && closure.closure_succeeded
                && closure.local_branch_deleted
                && closure.remote_branch_deleted
                && closure.base_synchronized)
            {
                errors.push(format!(
                    "resumeHistory[{index}].predecessorClosure must prove closed predecessor"
                ));
            }
            if let Some(base_commit) = &self.base_commit
                && index + 1 == self.resume_history.len()
                && &item.to_base_commit != base_commit
            {
                errors.push("resumeHistory final toBaseCommit must match baseCommit".into());
            }
        }

        if let Some(checkpoint) = &self.synchronization_checkpoint {
            if !checkpoint.authorized {
                errors
                    .push("synchronizationCheckpoint.authorized must be true when present".into());
            }
            if checkpoint.reason.trim().is_empty() {
                errors.push("synchronizationCheckpoint.reason is required".into());
            }
        }
        if !self.synchronization_history.is_empty() && self.synchronization_checkpoint.is_none() {
            errors.push("synchronizationHistory requires synchronizationCheckpoint".into());
        }
        for (index, item) in self.synchronization_history.iter().enumerate() {
            if item.synchronization_version != (index as u32 + 1) {
                errors.push(format!(
                    "synchronizationHistory[{index}].synchronizationVersion must be contiguous"
                ));
            }
            if item.from_base_commit.trim().is_empty()
                || item.to_base_commit.trim().is_empty()
                || item.base_remote.trim().is_empty()
                || item.base_branch.trim().is_empty()
                || item.work_branch.trim().is_empty()
                || item.recorded_at.trim().is_empty()
                || item.rebase_head_before.trim().is_empty()
                || item.rebase_head_after.trim().is_empty()
            {
                errors.push(format!(
                    "synchronizationHistory[{index}] has an empty lineage field"
                ));
            }
            if item
                .checkpoint_paths
                .iter()
                .any(|path| path.trim().is_empty())
            {
                errors.push(format!(
                    "synchronizationHistory[{index}].checkpointPaths contains an empty path"
                ));
            }
            if is_v2 && item.checkpoint_paths.is_empty() {
                errors.push(format!(
                    "synchronizationHistory[{index}].checkpointPaths must be non-empty for Contract V2"
                ));
            }
        }

        if self.guidelines.iter().any(|value| value.trim().is_empty()) {
            errors.push("guidelines must contain only non-empty strings".into());
        }
        if let Some(acceptance) = &self.acceptance {
            for (index, criterion) in acceptance.iter().enumerate() {
                if criterion.trim().is_empty() {
                    errors.push(format!("acceptance[{index}] must be non-empty"));
                }
                if is_v2 {
                    let Some((prefix, _)) = criterion.split_once(':') else {
                        errors.push(format!(
                            "acceptance[{index}] must use a stable A<n>: prefix"
                        ));
                        continue;
                    };
                    if !prefix.strip_prefix('A').is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
                    }) {
                        errors.push(format!(
                            "acceptance[{index}] has an invalid stable identifier"
                        ));
                    }
                }
            }
        }
        if let Some(policy) = &self.destructive_change_policy
            && policy.allowed
            && policy.requires_human_approval
        {
            match policy.approval_evidence.as_ref() {
                Some(value) if is_v2 => match serde_json::from_value::<ApprovalEvidence>(value.clone()) {
                    Ok(evidence) => validate_approval_evidence(&evidence, &policy.allow_patterns, &mut errors),
                    Err(error) => errors.push(format!("invalid destructiveChangePolicy.approvalEvidence: {error}")),
                },
                Some(_) => {}
                None => errors.push("destructiveChangePolicy.approvalEvidence is required for approved destructive changes".into()),
            }
        }
        if let Some(value) = &self.restricted_write_approval
            && is_v2
        {
            match serde_json::from_value::<RestrictedWriteApproval>(value.clone()) {
                Ok(approval)
                    if approval.approved
                        && (approval.approved_by.trim().is_empty()
                            || approval.reason.trim().is_empty()) =>
                {
                    errors.push(
                        "restrictedWriteApproval approved records require approvedBy and reason"
                            .into(),
                    );
                }
                Ok(_) => {}
                Err(error) => errors.push(format!("invalid restrictedWriteApproval: {error}")),
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn validate_approval_evidence(
    evidence: &ApprovalEvidence,
    allow_patterns: &[String],
    errors: &mut Vec<String>,
) {
    if !evidence.approved
        || evidence.approved_by.trim().is_empty()
        || evidence.reason.trim().is_empty()
    {
        errors.push("approvalEvidence requires approved=true, approvedBy, and reason".into());
    }
    let Some(identity) = evidence.identity_evidence.as_ref() else {
        errors.push("approvalEvidence.identityEvidence is required".into());
        return;
    };
    if identity.schema_version != 1 {
        errors.push("approvalEvidence.identityEvidence.schemaVersion must be 1".into());
    }
    if !matches!(
        identity.identity_level.as_str(),
        "provider_verified" | "enterprise_verified" | "direct_user_authorized"
    ) {
        errors.push(
            "approvalEvidence.identityEvidence.identityLevel is not sufficiently assured".into(),
        );
    }
    if identity.actor.trim().is_empty() || identity.approval_type.trim().is_empty() {
        errors.push("approvalEvidence.identityEvidence requires approvalType and actor".into());
    }
    if identity.scope != allow_patterns {
        errors.push(
            "approvalEvidence.identityEvidence.scope must exactly match allowPatterns".into(),
        );
    }
    if identity.identity_level == "direct_user_authorized" {
        if identity.provider.is_some() {
            errors.push("direct_user_authorized identity must not name a provider".into());
        }
        let payload = &identity.evidence;
        if payload
            .direct_user_instruction_ref
            .as_deref()
            .is_none_or(str::is_empty)
            || payload.direct_user_instruction_digest.is_none()
            || payload.authorized_at.as_deref().is_none_or(str::is_empty)
        {
            errors.push("direct_user_authorized evidence requires direct instruction reference, digest, and time".into());
        }
    } else if identity.provider.as_deref().is_none_or(str::is_empty) {
        errors.push("provider or enterprise identity requires provider".into());
    }
}

pub const CONCURRENCY_BOUNDARY_SCHEMA_VERSION: u32 = 1;
pub const PARALLEL_SLOT_LEASE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConcurrencyBoundary {
    #[serde(default = "default_concurrency_boundary_schema_version")]
    pub schema_version: u32,
    pub implementation_paths: Vec<String>,
    pub generated_evidence_paths: Vec<String>,
    pub verification_output_paths: Vec<String>,
    pub serialized_projection_paths: Vec<String>,
    #[serde(default = "default_parallel_max_workers")]
    pub max_workers: u32,
    pub reason: String,
}

fn default_concurrency_boundary_schema_version() -> u32 {
    CONCURRENCY_BOUNDARY_SCHEMA_VERSION
}

fn default_parallel_max_workers() -> u32 {
    1
}

impl ConcurrencyBoundary {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != CONCURRENCY_BOUNDARY_SCHEMA_VERSION {
            return Err(format!(
                "unsupported concurrency boundary schema {}",
                self.schema_version
            ));
        }
        if self.max_workers == 0 {
            return Err("concurrency boundary maxWorkers must be positive".into());
        }
        if self.reason.trim().is_empty() {
            return Err("concurrency boundary reason must not be empty".into());
        }
        if self.all_paths().is_empty() {
            return Err("concurrency boundary must declare at least one path".into());
        }
        Ok(())
    }

    pub fn all_paths(&self) -> Vec<(&'static str, &str)> {
        self.implementation_paths
            .iter()
            .map(|path| ("implementationPaths", path.as_str()))
            .chain(
                self.generated_evidence_paths
                    .iter()
                    .map(|path| ("generatedEvidencePaths", path.as_str())),
            )
            .chain(
                self.verification_output_paths
                    .iter()
                    .map(|path| ("verificationOutputPaths", path.as_str())),
            )
            .chain(
                self.serialized_projection_paths
                    .iter()
                    .map(|path| ("serializedProjectionPaths", path.as_str())),
            )
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParallelSlotLease {
    #[serde(default = "default_parallel_slot_lease_schema_version")]
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub slot_id: u32,
    pub lease_id: String,
    pub max_workers: u32,
    pub acquired_at: String,
}

fn default_parallel_slot_lease_schema_version() -> u32 {
    PARALLEL_SLOT_LEASE_SCHEMA_VERSION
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
