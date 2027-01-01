use cockpit_agent::gitlab_observation::{
    GitlabObservationHost, OBSERVE_ABOUT, OBSERVE_IID, OBSERVE_TOOL, observe_host_merge,
};
use serde_json::{Value, json};
use sha2::{Digest as ShaDigest, Sha256};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

mod ci_admission;
mod detected_verification_policy_rule;

use detected_verification_policy_rule::{detected_request_policy, detected_requests_profile_reuse};

mod delegated_reopen;
mod hosted_object_tool;
pub use hosted_object_tool::{HostedObjectTool, serve_with_hosted_object_tool};
mod tool_schema;
mod wire;

#[cfg(test)]
use tool_schema::{capability_parameter_properties, capability_parameter_required};
use tool_schema::{digest_schema, mcp_tool_schema, object_schema, string_property};

use wire::{
    CoordinationInput, EnvironmentDriftMode, FreezeInput, KnowledgeInput, OutcomeInput,
    ParallelInput, PreflightSelector, StatusInput, ToolCall, VerifyInput, decode_tool_arguments,
};

const WI_ID_KEYS: &[&str] = &["workItemId", "id"];
const EVIDENCE_ADDRESS_KEYS: &[&str] = &["path", "evidencePath", "id"];
const PREFLIGHT_SELECTOR_KEYS: &[&str] = &["contract", "workItemId"];
const CONTROLS_PAYLOAD_KEYS: &[&str] = &["controls", "input"];
const RECOVERY_PAYLOAD_KEYS: &[&str] = &["receipt", "input"];

fn outcome_parameter_spec(
    canonical_name: &str,
) -> cockpit_interface::interface_description::OutcomeInterfaceParameterSpec {
    cockpit_interface::interface_description::work_item_outcome_parameter_spec_by_canonical(
        "mcp",
        canonical_name,
    )
    .unwrap_or_else(|| panic!("missing MCP Outcome parameter spec: {canonical_name}"))
}

fn outcome_argument<'a>(arguments: &'a Value, canonical_name: &str) -> Option<&'a Value> {
    let spec = outcome_parameter_spec(canonical_name);
    arguments
        .get(&spec.name)
        .or_else(|| spec.aliases.iter().find_map(|alias| arguments.get(alias)))
}

fn outcome_identity_names() -> Vec<String> {
    let spec = outcome_parameter_spec(
        cockpit_interface::interface_description::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
    );
    std::iter::once(spec.name).chain(spec.aliases).collect()
}

fn validate_outcome_interface_parameter(
    spec: &cockpit_interface::interface_description::OutcomeInterfaceParameterSpec,
    value: &Value,
    tool: &str,
) -> Result<(), String> {
    let type_matches = match spec.wire_type.as_str() {
        "boolean" => value.is_boolean(),
        "string" | "enum" => value.is_string(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => true,
    };
    if !type_matches {
        let article = if matches!(spec.wire_type.as_str(), "object" | "array") {
            "an"
        } else {
            "a"
        };
        return Err(format!(
            "invalid arguments for {tool}: {} must be {article} {}",
            spec.name, spec.wire_type
        ));
    }
    if !spec.enum_values.is_empty() {
        let value = value.as_str().unwrap_or_default();
        if !spec.enum_values.iter().any(|allowed| allowed == value) {
            return Err(format!(
                "invalid arguments for {tool}: {} must be one of {}",
                spec.name,
                spec.enum_values.join(", ")
            ));
        }
    }
    Ok(())
}

const HOSTED_HANDOFF_REGISTER: &str = "work_item_hosted_handoff_register";

fn task_caller_tool(name: &str) -> bool {
    cockpit_interface::interface_description::mcp_task_caller_tool(name)
}

fn task_caller(
    arguments: &Value,
) -> Result<Option<cockpit_protocol::TaskAuthorizationCaller>, String> {
    arguments
        .get("taskCaller")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| format!("invalid taskCaller: {error}"))
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct WorkflowEnrollment {
    action: &'static str,
    gate: &'static str,
    proof: &'static str,
}

#[cfg(test)]
macro_rules! workflow_enrollment {
    () => {
        None
    };
    ($action:expr, $gate:expr, $proof:expr) => {
        Some(WorkflowEnrollment {
            action: $action,
            gate: $gate,
            proof: $proof,
        })
    };
}

#[cfg(test)]
use cockpit_interface::recovery_workflow::{
    PROTECTED_ARCHIVE_SETTLEMENT, RETAINED_VERIFICATION_RECORD,
};
#[cfg(test)]
mod workflow_intake;
#[cfg(test)]
use workflow_intake::{Boundary, Effect, Listed};

macro_rules! tools {
    ($($tool:ident => ($name:expr, $description:expr, $boundary:expr $(; $record_type:ident => $action:expr, $gate:expr, $proof:expr)?)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum ToolName { $($tool),+ }

        mod enrolled_mutation {
            $($(
                pub(super) struct $record_type(());

                impl $record_type {
                    pub(super) fn admit() -> Self {
                        Self(())
                    }
                }
            )?)+
        }

        impl ToolName {
            const ALL: &'static [Self] = &[$(Self::$tool),+];

            fn name(self) -> &'static str {
                match self { $(Self::$tool => $name),+ }
            }

            fn description(self) -> &'static str {
                match self { $(Self::$tool => $description),+ }
            }

            #[cfg(test)]
            fn workflow_boundary(self) -> Boundary {
                match self { $(Self::$tool => $boundary),+ }
            }

            #[cfg(test)]
            fn workflow_enrollment(self) -> Option<WorkflowEnrollment> {
                match self { $(Self::$tool => workflow_enrollment!($($action, $gate, $proof)?)),+ }
            }

            fn parse(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|tool| tool.name() == name)
            }

            fn input(self) -> &'static cockpit_interface::mcp_input::McpInputDescriptor {
                static CONTRACTS: std::sync::OnceLock<Vec<cockpit_interface::mcp_input::McpInputDescriptor>> =
                    std::sync::OnceLock::new();
                &CONTRACTS.get_or_init(|| Self::ALL.iter().copied().map(|tool|
                    cockpit_interface::mcp_input::McpInputDescriptor::declared(mcp_tool_schema(tool))
                ).collect())[self as usize]
            }
        }
    };
}

tools! {
    Status => ("status", "Read current repository protocol status.", Boundary::OBSERVED),
    WorkItemGet => ("work_item_get", "Read raw records for one Work Item.", Boundary::OBSERVED),
    WorkItemHostedHandoffRegister => (HOSTED_HANDOFF_REGISTER, "Record an exact reviewed head for read-only recovery after a hosted merge.", Boundary::covered(Effect::Governance, "hosted handoff registration", "ci_hci_mcp_hosted_handoff_publication", "crates/cockpit-repository/tests/formal/hosted_handoff_publication.rs")),
    WorkItemStart => ("work_item_start", "Start a Work Item, append supplied sources, persist preflight, and create one before-edit checkpoint only when no blocker or human-confirmation boundary is present.", Boundary::mixed(Listed::Start)),
    WorkItemOutcome => ("work_item_outcome", "Render a localized human handoff and structured OutcomeV2.", Boundary::mixed(Listed::Outcome)),
    WorkItemStatus => ("work_item_status", "Read one Work Item or the stable repository-wide status index.", Boundary::OBSERVED),
    WorkItemValidate => ("work_item_validate", "Validate one Work Item's Contract and governance controls.", Boundary::OBSERVED),
    WorkItemList => ("work_item_list", "List active and archived Work Items.", Boundary::OBSERVED),
    Blockers => ("blockers", "Read blockers derived from an optional Contract.", Boundary::OBSERVED),
    SafeActions => ("safe_actions", "Read safe recovery actions derived from an optional Contract.", Boundary::OBSERVED),
    KnowledgeQuery => ("knowledge_query", "Query repository-local derived knowledge.", Boundary::mixed(Listed::Knowledge)),
    EvidenceGet => ("evidence_get", "Read one repository-bound evidence record and its digest.", Boundary::OBSERVED),
    EvidenceBundlePlan => ("evidence_bundle_plan", "Inspect portable execution evidence without execution, writes, or network; unverified source claims remain visible.", Boundary::OBSERVED),
    DelegatedEvidenceList => ("delegated_evidence_list", "List repository-bound provider evidence receipts.", Boundary::OBSERVED),
    RepositoryObserve => ("repository_observe", "Observe repository facts and profile evolution without governance writes.", Boundary::OBSERVED),
    ProjectRuleSubmit => ("project_rule_submit", "Check and submit the exact staged rule for an ordinary Work Item to its exact configured local or canonical SSH Git destination. This writes Git state; requires apply=true.", Boundary::covered(Effect::Execution, "ordinary exact rule submission", "ci_hci_declared_rule_review_execution", "crates/cockpit-repository/tests/formal/ordinary_rule_submission_scope.rs")),
    WorkItemPublishBranch => ("work_item_publish_branch", "Check the current Work Item, project rules and contract scope, then push the exact committed branch once to its exact configured local or canonical SSH Git destination. A rule requiring review waits for the responsible person, whose decision cannot be recorded through this tool. This writes remote Git state; requires apply=true.", Boundary::covered(Effect::Execution, "exact committed branch publication", "ci_hci_declared_rule_review_execution", "crates/cockpit-core/tests/formal/branch_publication.rs")),
    GitlabMergeObserve => (OBSERVE_TOOL, OBSERVE_ABOUT, Boundary::OBSERVED),
    CapabilityShow => ("capability_show", "Show Runtime- and repository-bound capability truth, or a deterministic read-only interface description.", Boundary::OBSERVED),
    Preflight => ("preflight", "Evaluate and explicitly persist preflight for a repository-relative Contract; repeated identical input is idempotent and the response lists changedPaths.", Boundary::covered(Effect::Governance, "committed preflight checklist", "ci_hci_execution_checklist_preparation", "crates/cockpit-repository/tests/formal/execution_checklist_preparation.rs")),
    WorkItemControls => ("work_item_controls", "Record explicitly supplied Work Item governance controls only when a fresh Runtime status admits record_governance_controls.", Boundary::mixed(Listed::Controls)),
    WorkItemUsageRecord => ("work_item_usage_record", cockpit_protocol::WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION, Boundary::supplemental_evidence("durable usage reference; no authority effect", "ci_hci_mcp_supplemental_usage")),
    WorkItemUsageImport => ("work_item_usage_import", cockpit_interface::interface_description::WORK_ITEM_USAGE_IMPORT_REQUEST_DESCRIPTION, Boundary::supplemental_evidence("durable usage reference; no authority effect", "ci_hci_mcp_supplemental_usage")),
    WorkItemMaterialCandidateFreeze => (cockpit_interface::interface_description::WORK_ITEM_MATERIAL_CANDIDATE_FREEZE_TOOL, cockpit_interface::interface_description::MATERIAL_CANDIDATE_FREEZE_DESCRIPTION, Boundary::mixed(Listed::Freeze)),
    WorkItemMaterialCandidatePreserve => (cockpit_interface::interface_description::WORK_ITEM_MATERIAL_CANDIDATE_PRESERVE_TOOL, cockpit_interface::interface_description::MATERIAL_CANDIDATE_PRESERVE_DESCRIPTION, Boundary::covered(Effect::Governance, "post-capture preserve-only binding", "ci_hci_mcp_material_candidate_binding", "crates/cockpit-repository/tests/formal/material_candidate_preserve.rs")),
    WorkItemMaterialReviewPlan => ("work_item_material_review_plan", "Build the canonical read-only committed-source material-review request for an active Work Item.", Boundary::OBSERVED),
    WorkItemAuthorizationManifestPlan => ("work_item_authorization_manifest_plan", "Prepare a deterministic read-only manifest for explicit same-repository Work Items; it records no owner decision and issues no durable grants.", Boundary::OBSERVED),
    WorkItemAuthorizationManifestReview => ("work_item_authorization_manifest_review", "Persist the supplied decision over one exact, freshly re-planned same-repository manifest and bind independent child grant candidates; reviewer fields are claims, not identity authentication.", Boundary::covered(Effect::Governance, "batch authority review publication", "ci_hci_mcp_batch_manifest_review", "crates/cockpit-repository/tests/formal/batch_manifest_review.rs")),
    WorkItemAuthorizationBatchStart => ("work_item_authorization_batch_start", "Reserve one idempotent start against one selected member's atomic start quota.", Boundary::covered(Effect::Governance, "first member start: current parent admission and no write after withdrawal", "ci_hci_mcp_batch_start_check", "crates/cockpit-repository/tests/formal/authorization_inheritance.rs")),
    WorkItemAuthorizationBatchCheck => ("work_item_authorization_batch_check", "Reserve one attempt for an exact Contract-declared check, enforcing per-check retry budget and unresolved-outcome blocking.", Boundary::covered(Effect::Governance, "first member check: current parent admission and no write after withdrawal", "ci_hci_mcp_batch_start_check", "crates/cockpit-repository/tests/formal/authorization_inheritance.rs")),
    WorkItemAuthorizationBatchOutcome => ("work_item_authorization_batch_outcome", "Append one evidence-bound result for an already reserved member check attempt.", Boundary::covered(Effect::Governance, "batch outcome: exact reserved attempt publication, replay and sibling refusal", "ci_hci_mcp_batch_outcome_exact", "crates/cockpit-repository/tests/formal/batch_outcome_record_route.rs")),
    WorkItemAuthorizationBatchInspect => ("work_item_authorization_batch_inspect", "Append evidence-backed inspection of one uncertain attempt before any retry is admitted.", Boundary::covered(Effect::Governance, "batch authority uncertain-attempt inspection record", "ci_hci_mcp_batch_manifest_review", "crates/cockpit-repository/tests/formal/batch_inspection.rs")),
    WorkItemAuthorizationBatchTerminate => ("work_item_authorization_batch_terminate", "Append withdrawal or completion for only the selected member's child grant.", Boundary::covered(Effect::Governance, "batch authority member termination", "ci_hci_mcp_batch_manifest_review", "crates/cockpit-repository/tests/formal/batch_termination.rs")),
    WorkItemAuthorizationBatchLedger => ("work_item_authorization_batch_ledger", "Read one member's independently bound grant, quota usage, immutable events, blockers, and next action.", Boundary::covered(Effect::Local, "batch ledger observation lock", "ci_hci_mcp_batch_ledger_committed_read", "crates/cockpit-repository/tests/formal/batch_ledger_publication.rs")),
    WorkItemMaterialReviewRecord => ("work_item_material_review_record", "Record a typed self-declared material-review decision only when the exact Contract opt-in and current Runtime action admission allow it.", Boundary::mixed(Listed::MaterialReviewRecord)),
    AuditQuery => ("audit_query", "Read a filtered, source-bound audit page without writing evidence.", Boundary::OBSERVED),
    WorkItemActivationRecoveryPlan => ("work_item_activation_recovery_plan", "Read an exact present-baseline recovery request for an eligible legacy activation gap; preserves historical authentication as unknown and grants no business actions.", Boundary::OBSERVED),
    WorkItemActivationRecoveryRecord => ("work_item_activation_recovery_record", "Record only the actual newly supplied bound human response; enables fresh Contract preflight generation and never approves that Contract.", Boundary::covered(Effect::Governance, "activation recovery decision record", "ci_hci_mcp_activation_recovery_record", "crates/cockpit-repository/tests/formal/activation_recovery_decision_binding.rs")),
    WorkItemRecover => ("work_item_recover", "Record an identity-bound retry, successor, or supersede decision.", Boundary::mixed(Listed::Recover)),
    WorkItemReopen => (delegated_reopen::TOOL, delegated_reopen::DESCRIPTION, Boundary::covered(Effect::Governance, "delegated resume: exact current witness and independently approved decision", "ci_hci_strict_delegated_reopen_mcp", "crates/cockpit-repository/tests/formal/strict_delegated_reopen_witness.rs")),
    WorkItemCloseoutRecoveryPlan => ("work_item_closeout_recovery_plan", "Read-only plan that validates an archived closeout in another checkout of the same logical repository; writes neither checkout.", Boundary::OBSERVED),
    WorkItemSettleArchive => ("work_item_settle_archive", "Plan exact protected archive journal settlement without writes, or explicitly apply its matching binding. Never republishes the archive or dispatches Outcome.", Boundary::mixed(Listed::ArchiveSettlement); ProtectedArchiveSettlementAdmission => PROTECTED_ARCHIVE_SETTLEMENT.step, PROTECTED_ARCHIVE_SETTLEMENT.gate, PROTECTED_ARCHIVE_SETTLEMENT.proof),
    WorkItemOrdinaryCleanup => ("work_item_ordinary_cleanup", "Apply already-authorized ordinary local cleanup from the development base using the original Work Item and exact binding. A held receipt is not success.", Boundary::covered(Effect::Governance, "ordinary cleanup: exact bound apply and held, verified or replay result", "ci_hci_mcp_ordinary_cleanup_binding", "crates/cockpit-repository/tests/formal/ordinary_cleanup_apply_binding.rs")),
    WorkItemCloseoutRecover => ("work_item_closeout_recover", "Explicitly import exact validated closeout evidence from the source checkout into the current destination checkout; this is the write operation.", Boundary::covered(Effect::Governance, "cross-checkout recovery publication", "ci_hci_mcp_cross_checkout_closeout_binding", "crates/cockpit-repository/tests/formal/cross_checkout_closeout_binding.rs")),
    WorkItemLegacyCloseoutSourcePlan => ("work_item_legacy_closeout_source_plan", "Read-only exact plan for explicit present-day legacy-v1 source registration, constrained resume or one Retained-to-Deleted extension; preserves historical producer bytes.", Boundary::OBSERVED),
    WorkItemLegacyCloseoutSourceRecord => ("work_item_legacy_closeout_source_record", "Explicitly publish an independently retained exact legacy source or extension plan under the same Work Item lifecycle lock; never rewrites historical evidence.", Boundary::mixed(Listed::LegacyCloseoutSourceRecord)),
    WorkItemRecoverSelectedLineage => ("work_item_recover_selected_lineage", "Record append-only recovery for an already selected multi-hop successor lineage without creating a competing successor.", Boundary::covered(Effect::Governance, "selected-lineage recovery", "ci_hci_mcp_selected_lineage_record", "crates/cockpit-repository/tests/formal/selected_lineage_record.rs")),
    Verify => ("verify", "Plan or run an allowlisted verification command and optionally bind its receipt.", Boundary::mixed(Listed::Verify); RetainedVerificationRecordAdmission => RETAINED_VERIFICATION_RECORD.step, RETAINED_VERIFICATION_RECORD.gate, RETAINED_VERIFICATION_RECORD.proof),
    WorkItemParallel => ("work_item_parallel", "Inspect or manage repository-local parallel Work Item slots.", Boundary::mixed(Listed::Parallel)),
    WorkItemCoordination => ("work_item_coordination", "Inspect or explicitly mutate candidate cross-Work-Item coordination state; reads do not write or consume records.", Boundary::mixed(Listed::Coordination)),
    WorkItemComposition => ("work_item_composition", "Refresh collaboration admission and verify an exact composition in an isolated temporary worktree.", Boundary::covered(Effect::Execution, "composition worktree and execution", "ci_hci_mcp_composition_backend_admission", "crates/cockpit-repository/tests/formal/composition_backend_admission.rs")),
    WorkItemAmend => ("work_item_amend", "Apply a strict, reasoned ContractAmendmentRequest and append its immutable receipt.", Boundary::covered(Effect::Governance, "typed Contract amendment: exact source and replay binding", "ci_hci_mcp_contract_amendment_source_binding", "crates/cockpit-repository/tests/formal/contract_amendment_source_binding.rs")),
    WorkItemAmendments => ("work_item_amendments", "Read append-only Contract amendment history without changing repository state.", Boundary::OBSERVED),
    WorkItemEnvironmentDrift => ("work_item_environment_drift", "Check Runtime-observed environment drift read-only, or explicitly record a durable invalidation before dependent actions.", Boundary::mixed(Listed::Environment); EnvironmentDriftRecord => "record", "ci_hci_mcp_environment_drift_enrollment", "crates/cockpit-repository/tests/formal/environment_drift_record.rs"),
}

fn is_public_tool(name: &str) -> bool {
    ToolName::parse(name).is_some()
}

fn mcp_tool_definitions() -> Vec<Value> {
    ToolName::ALL
        .iter()
        .copied()
        .map(|route| {
            let mut tool = json!({
                "name": route.name(),
                "description": route.description(),
                "inputSchema": route.input().schema(),
            });
            if route == ToolName::EvidenceBundlePlan {
                tool["annotations"] = json!({
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "openWorldHint": false,
                });
            }
            tool
        })
        .collect()
}

use cockpit_interface::mcp_input::work_item_start::WorkItemStartInput;

#[cfg(test)]
fn validate_tool_arguments(name: &str, arguments: &Value) -> Result<(), String> {
    let tool = ToolName::parse(name).ok_or_else(|| format!("unknown tool: {name}"))?;
    decode_tool_arguments(tool, arguments).map(|_| ())
}

fn collaboration_runtime(
    runtime: &cockpit_protocol::RuntimeContext,
) -> cockpit_protocol::RuntimeCapabilityBinding {
    cockpit_protocol::RuntimeCapabilityBinding::environment_drift(runtime)
}

fn require_candidate_runtime(runtime: &cockpit_protocol::RuntimeContext) -> Result<(), String> {
    if runtime.runtime_version != env!("CARGO_PKG_VERSION") {
        return Err(format!(
            "unsupported_runtime_capability: Runtime {} owns lifecycle only; candidate {} is required for this coordination surface",
            runtime.runtime_version,
            env!("CARGO_PKG_VERSION")
        ));
    }
    Ok(())
}

fn collaboration_store(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    write: bool,
) -> Result<cockpit_repository::CoordinationStore, String> {
    require_candidate_runtime(runtime)?;
    let git = cockpit_git::GitRepository::discover(repo).map_err(|error| error.to_string())?;
    let binding = collaboration_runtime(runtime);
    if write {
        cockpit_repository::CoordinationStore::open(&git, binding)
    } else {
        cockpit_repository::CoordinationStore::open_read_only(&git, binding)
    }
    .map_err(|error| error.to_string())
}

fn work_item_amend(
    repo: &Path,
    work_item_id: &str,
    request: &cockpit_protocol::ContractAmendmentRequest,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let receipt = cockpit_repository::apply_work_item_contract_amendment(
        repo,
        work_item_id,
        request,
        runtime,
    )
    .map_err(|error| error.to_string())?;
    serde_json::to_value(receipt).map_err(|error| error.to_string())
}

fn work_item_amendments(
    repo: &Path,
    work_item_id: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let receipts = cockpit_repository::read_work_item_contract_amendments(repo, work_item_id)
        .map_err(|error| error.to_string())?;
    serde_json::to_value(receipts).map_err(|error| error.to_string())
}

fn work_item_environment_drift(
    repo: &Path,
    mode: EnvironmentDriftMode,
    id: &str,
    generation: u64,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let request = cockpit_protocol::EnvironmentDriftRequest {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        work_item_id: id.to_owned(),
        expected_generation: generation,
    };
    match mode {
        EnvironmentDriftMode::Check => {
            let store = collaboration_store(repo, runtime, false)?;
            let pending = store
                .environment_drift_pending(&request)
                .map_err(|error| error.to_string())?;
            Ok(json!({"pending": pending, "writePerformed": false}))
        }
        EnvironmentDriftMode::Record(enrollment) => {
            record_work_item_environment_drift(repo, runtime, &request, enrollment)
        }
    }
}

fn record_work_item_environment_drift(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    request: &cockpit_protocol::EnvironmentDriftRequest,
    _enrollment: enrolled_mutation::EnvironmentDriftRecord,
) -> Result<Value, String> {
    let store = collaboration_store(repo, runtime, true)?;
    let event = store
        .record_environment_drift(request)
        .map_err(|error| error.to_string())?;
    coordination_result(&store, event)
}

fn coordination_result<T: serde::Serialize>(
    store: &cockpit_repository::CoordinationStore,
    result: T,
) -> Result<Value, String> {
    cockpit_repository::coordination_mutation_response(store, result)
        .map_err(|error| error.to_string())
}

fn work_item_coordination(
    repo: &Path,
    input: CoordinationInput<'_>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    if matches!(&input, CoordinationInput::Inspect) {
        let store = collaboration_store(repo, runtime, false)?;
        let projection = cockpit_repository::collaboration_projection(&store)
            .map_err(|error| error.to_string())?;
        return serde_json::to_value(projection).map_err(|error| error.to_string());
    }
    let open_store = || collaboration_store(repo, runtime, true);
    match input {
        CoordinationInput::Register(registration) => {
            let store = open_store()?;
            coordination_result(
                &store,
                store
                    .register(registration)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Impact(event) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::report_impact(&store, event)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Publish(work_item_id, generation, outcome_id) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::publish_outcome(&store, work_item_id, generation, outcome_id)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::RequestPause(request) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::request_safe_pause(&store, request)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::UnknownComposition(work_item_id, attempt_id, pause) => {
            let store = open_store()?;
            coordination_result(
                &store,
                if pause {
                    cockpit_repository::pause_unknown_composition(&store, work_item_id, attempt_id)
                } else {
                    cockpit_repository::track_unknown_composition(&store, work_item_id, attempt_id)
                }
                .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Acknowledge(request_id, state) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::acknowledge_pause(&store, request_id, state)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Resume(work_item_id, generation) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::resume_and_re_evaluate(&store, work_item_id, generation)
                    .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Recover(event_id, consumer_work_item_id, consumer_generation) => {
            let store = open_store()?;
            coordination_result(
                &store,
                cockpit_repository::recover_impact(
                    &store,
                    event_id,
                    consumer_work_item_id,
                    consumer_generation,
                )
                .map_err(|error| error.to_string())?,
            )
        }
        CoordinationInput::Inspect => unreachable!(),
    }
}

fn work_item_composition(
    repo: &Path,
    work_item_id: &str,
    generation: u64,
    input: Result<cockpit_verification::CompositionInput, String>,
    retry: Option<&str>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let mut input = input?;
    let candidate = collaboration_runtime(runtime);
    if !input.binding.verifier.same_identity(&candidate) {
        return Err(
            "unsupported_runtime_capability: composition verifier identity differs from current candidate"
                .into(),
        );
    }
    input.repository_root = repo.to_path_buf();
    let store = collaboration_store(repo, runtime, true)?;
    let attempt = match cockpit_repository::run_admitted_composition_with_retry(
        &store,
        work_item_id,
        generation,
        input,
        retry,
    ) {
        Ok(attempt) => attempt,
        Err(error) => {
            return cockpit_repository::composition_scope_conflict_response(&error, work_item_id)
                .ok_or_else(|| error.to_string());
        }
    };
    cockpit_repository::composition_mutation_response(&store, &attempt, work_item_id)
        .map_err(|error| error.to_string())
}

pub fn handle_request(request: &Value, runtime: &cockpit_protocol::RuntimeContext) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    match request.get("method").and_then(Value::as_str) {
        Some("initialize") => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {
                    "name": "ai-cockpit",
                    "version": &runtime.runtime_version,
                    "runtimeDigest": &runtime.runtime_digest,
                },
                "instructions": "When composing CLI calls, consult `ai-cockpit help --format json`. For MCP tools, use their declared schemas. Find capability_show in tools/list and pass only {\"document\":\"first-start\"} for the first-start procedure. Use only listed and authorized tools. Other operations require another authorized channel or a person."
            }
        }),
        Some("tools/list") => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"tools": mcp_tool_definitions()}
        }),
        Some("tools/call") => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_public_tool(name) {
                error_response(
                    id,
                    -32001,
                    &format!("tool {name} requires an explicit repository binding"),
                )
            } else {
                error_response(id, -32602, "unknown tool")
            }
        }
        Some("notifications/initialized") => Value::Null,
        Some(_) | None => error_response(id, -32601, "method not found"),
    }
}

pub fn handle_request_for_repo(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Value {
    handle_request_for_repo_with_gitlab(request, repo, runtime, None)
}

pub fn handle_request_for_repo_with_gitlab(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
) -> Value {
    handle_request_for_repo_with_cleanup_discovery(
        request,
        repo,
        runtime,
        gitlab_host,
        None,
        &|_, _, _| {},
    )
}

pub fn handle_request_for_repo_with_reopen_observer(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
) -> Value {
    handle_request_for_repo_with_cleanup_discovery(
        request,
        repo,
        runtime,
        None,
        reopen_observer,
        &|_, _, _| {},
    )
}

fn handle_request_for_repo_with_cleanup_discovery(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
    schedule_discovery: &dyn Fn(&Path, &str, Option<&cockpit_protocol::TaskAuthorizationCaller>),
) -> Value {
    if request.get("method").and_then(Value::as_str) != Some("tools/call") {
        return handle_request(request, runtime);
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let name = request
        .pointer("/params/name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let arguments = request
        .pointer("/params/arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let Some(tool) = ToolName::parse(name) else {
        return error_response(id, -32602, "unknown tool");
    };
    let decoded = match decode_tool_arguments(tool, &arguments) {
        Ok(decoded) => decoded,
        Err(error) => return tool_error_response(id, &error),
    };
    if decoded.call.tool() != tool {
        return tool_error_response(id, "tool input contract does not match its native route");
    }
    let mut activation_recovery_prompt = None;
    let result: Result<Value, String> = match decoded.call {
        ToolCall::Status => pending_migration_projection(repo, runtime, || {
            cockpit_repository::status(repo)
                .map_err(|error| error.to_string())
                .and_then(|value| serde_json::to_value(value).map_err(|error| error.to_string()))
        }),
        ToolCall::RepositoryObserve => pending_migration_projection(repo, runtime, || repository_observe(repo)),
        ToolCall::ProjectRuleSubmit(work_item) => require_compatible(repo, runtime).map(|_| {
            cockpit_repository::governance::rule_publication::qualified_local::submit_configured_ordinary_project_rule_report(
                repo, work_item, runtime, false,
            )
        }),
        ToolCall::WorkItemPublishBranch(work_item) => require_compatible(repo, runtime).map(|_| {
            cockpit_repository::governance::branch_publication::publish_work_item_branch(repo, work_item)
                .report()
        }),
        ToolCall::GitlabMergeObserve(iid) => {
            require_compatible(repo, runtime).map(|_| observe_host_merge(repo, iid, gitlab_host))
        }
        ToolCall::CapabilityDocument(document) => Ok(json!({
            "document": document,
            "body": cockpit_agent::first_start_procedure()
        })),
        ToolCall::CapabilityShow {
            surface,
            format,
            language,
        } => {
            if let Some(surface) = surface {
                let description =
                    cockpit_interface::interface_description::interface_description_for_surface(
                        surface,
                    )
                    .expect("validated capability surface");
                match format {
                    cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_JSON => {
                        serde_json::to_value(description).map_err(|error| error.to_string())
                    }
                    cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_MARKDOWN => {
                        Ok(json!({
                            "surface": surface,
                            "format": cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_MARKDOWN,
                            "language": language,
                            "body": cockpit_interface::interface_description::render_interface_description_markdown(
                                &description,
                                language,
                            ),
                        }))
                    }
                    _ => unreachable!("capability_show format is validated before dispatch"),
                }
            } else {
                require_compatible(repo, runtime).and_then(|_| {
                    cockpit_repository::capability_truth_registry_with_runtime(repo, runtime)
                        .map_err(|error| error.to_string())
                        .and_then(|registry| {
                            serde_json::to_value(registry).map_err(|error| error.to_string())
                        })
                })
            }
        }
        ToolCall::KnowledgeQuery(query) => require_compatible(repo, runtime).and_then(|_| {
            let filter = match query {
                KnowledgeInput::Index(filter) => filter,
                KnowledgeInput::Experience(query) => {
                    return cockpit_repository::query_archive_experience(repo, &query, runtime)
                        .map_err(|error| error.to_string())
                        .and_then(|records| {
                            serde_json::to_value(records).map_err(|error| error.to_string())
                        });
                }
            };
            let projection_path = repo.join(".ai/knowledge/index.json");
            let before = fs::read(&projection_path).ok();
            cockpit_repository::generate_knowledge(repo)
                .map_err(|error| error.to_string())
                .map(|index| {
                    let after = fs::read(&projection_path).ok();
                    let materialization = if before.is_none() {
                        "created"
                    } else if before != after {
                        "rebuilt"
                    } else {
                        "reused"
                    };
                    let results = cockpit_knowledge::query(&index, &filter);
                    json!({
                        "schemaVersion": 1,
                        "projection": {
                            "path": ".ai/knowledge/index.json",
                            "materialization": materialization,
                            "writeBoundary": "repository-local-derived",
                            "authority": "none",
                            "sourceDigest": index.source_digest
                        },
                        "matchCount": results.len(),
                        "results": results
                    })
                })
        }),
        ToolCall::Blockers(path) => require_compatible(repo, runtime)
            .and_then(|_| decision_items(repo, path, "blockers", runtime)),
        ToolCall::SafeActions(path) => require_compatible(repo, runtime)
            .and_then(|_| decision_items(repo, path, "safe_actions", runtime)),
        ToolCall::WorkItemList => work_item_list(repo),
        ToolCall::WorkItemGet(value) => work_item_get(repo, value),
        ToolCall::WorkItemHostedHandoffRegister(work_item_id) => require_compatible(repo, runtime)
            .and_then(|_| {
                let receipt = cockpit_repository::register_hosted_handoff(
                    repo,
                    work_item_id,
                    runtime,
                    decoded.caller.as_ref(),
                    &cockpit_agent::hosted_review_api::observe_registered_hosted_handoff,
                )
                .map_err(|error| error.to_string())?;
                serde_json::to_value(receipt).map_err(|error| error.to_string())
            }),
        ToolCall::WorkItemStart(input) => work_item_start(
            repo, input, decoded.caller.as_ref(), runtime, schedule_discovery,
        ),
        ToolCall::WorkItemOutcome(input) => {
            require_compatible(repo, runtime).and_then(|_| work_item_outcome(repo, input, runtime))
        }
        ToolCall::WorkItemStatus(input) => {
            require_compatible(repo, runtime).and_then(|_| match input {
                StatusInput::Index => {
                    let index =
                        cockpit_repository::work_item_status_index_with_runtime(repo, runtime)
                            .map_err(|error| error.to_string())?;
                    serde_json::to_value(index).map_err(|error| error.to_string())
                }
                StatusInput::Item(id, authorization) => {
                    work_item_status(repo, id, authorization, decoded.caller.as_ref(), runtime)
                }
            })
        }
        ToolCall::WorkItemValidate(value) => {
            require_compatible(repo, runtime).and_then(|_| work_item_validate(repo, value, runtime))
        }
        ToolCall::EvidenceGet(value) => evidence_get(repo, value),
        ToolCall::EvidenceBundlePlan(path, wi) => require_compatible(repo, runtime)
            .and_then(|_| ci_admission::plan(repo, path, wi, decoded.caller.as_ref(), runtime)),
        ToolCall::DelegatedEvidenceList(work_item_id) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::list_delegated_evidence(repo, work_item_id)
                    .map_err(|error| error.to_string())
                    .and_then(|receipts| {
                        serde_json::to_value(receipts).map_err(|error| error.to_string())
                    })
            }),
        ToolCall::Preflight(selector) => require_compatible(repo, runtime)
            .and_then(|_| preflight_for_repo(repo, selector, decoded.caller.as_ref(), runtime)),
        ToolCall::WorkItemControls(id, value) => require_compatible(repo, runtime)
            .and_then(|_| work_item_controls(repo, id, value, decoded.caller.as_ref(), runtime)),
        ToolCall::WorkItemUsageImport(request) => {
            require_compatible(repo, runtime).and_then(|_| {
                cockpit_repository::import_work_item_usage(repo, &request, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|receipt| {
                        serde_json::to_value(receipt).map_err(|error| error.to_string())
                    })
            })
        }
        ToolCall::WorkItemUsageRecord(request) => {
            require_compatible(repo, runtime).and_then(|_| {
                cockpit_repository::record_work_item_usage(repo, &request, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|receipt| {
                        serde_json::to_value(receipt).map_err(|error| error.to_string())
                    })
            })
        }
        ToolCall::WorkItemMaterialCandidateFreeze(input) => require_compatible(repo, runtime)
            .and_then(|_| match input {
                FreezeInput::Apply(id, plan) => {
                    cockpit_repository::freeze_local_material_candidate(
                        repo,
                        id,
                        runtime,
                        decoded.caller.as_ref(),
                        &plan,
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|receipt| {
                        serde_json::to_value(receipt).map_err(|error| error.to_string())
                    })
                }
                FreezeInput::Plan(id, message) => {
                    cockpit_repository::plan_local_material_candidate(
                        repo,
                        id,
                        runtime,
                        decoded.caller.as_ref(),
                        message,
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|plan| serde_json::to_value(plan).map_err(|error| error.to_string()))
                }
            }),
        ToolCall::WorkItemMaterialCandidatePreserve(id) => require_compatible(repo, runtime)
            .and_then(|_| {
                let caller = decoded.caller.clone();
                let receipt = cockpit_repository::preserve_local_material_recovery(
                    repo,
                    id,
                    runtime,
                    caller.as_ref(),
                )
                .map_err(|error| error.to_string())?;
                serde_json::to_value(receipt).map_err(|error| error.to_string())
            }),
        ToolCall::WorkItemMaterialReviewPlan(work_item_id) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::plan_work_item_material_review(repo, work_item_id)
                    .map_err(|error| error.to_string())
                    .and_then(|request| {
                        serde_json::to_value(request).map_err(|error| error.to_string())
                    })
            }),
        ToolCall::WorkItemAuthorizationManifestPlan(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::prepare_task_authorization_batch_manifest(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|manifest| {
                    serde_json::to_value(manifest).map_err(|error| error.to_string())
                })
            }),
        ToolCall::WorkItemAuthorizationManifestReview(manifest, review) => {
            require_compatible(repo, runtime).and_then(|_| {
                cockpit_repository::record_task_authorization_batch_review(
                    repo, &manifest, &review, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
            })
        }
        ToolCall::WorkItemAuthorizationBatchStart(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::reserve_task_authorization_batch_start(repo, &request, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|event| {
                        serde_json::to_value(event).map_err(|error| error.to_string())
                    })
            }),
        ToolCall::WorkItemAuthorizationBatchCheck(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::reserve_task_authorization_batch_check_attempt(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            }),
        ToolCall::WorkItemAuthorizationBatchOutcome(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::record_task_authorization_batch_check_outcome(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            }),
        ToolCall::WorkItemAuthorizationBatchInspect(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::inspect_task_authorization_batch_check_outcome(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            }),
        ToolCall::WorkItemAuthorizationBatchTerminate(request) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::terminate_task_authorization_batch_member(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            }),
        ToolCall::WorkItemAuthorizationBatchLedger(work_item_id, manifest_digest) => {
            require_compatible(repo, runtime).and_then(|_| {
                cockpit_repository::inspect_task_authorization_batch_member(
                    repo,
                    &manifest_digest,
                    work_item_id,
                    runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|ledger| serde_json::to_value(ledger).map_err(|error| error.to_string()))
            })
        }
        ToolCall::WorkItemMaterialReviewRecord(work_item_id, decision) => {
            require_compatible(repo, runtime).and_then(|_| {
                let caller = decoded.caller.clone();
                cockpit_repository::record_work_item_material_review_with_caller(
                    repo,
                    work_item_id,
                    &decision,
                    runtime,
                    caller.as_ref(),
                )
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
            })
        }
        ToolCall::WorkItemActivationRecoveryPlan(id) => {
            require_compatible(repo, runtime).and_then(|_| {
                cockpit_repository::plan_activation_recovery(repo, id, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|request| {
                        activation_recovery_prompt =
                            Some(cockpit_repository::render_activation_recovery_prompt(
                                &request,
                                requested_language(None),
                            ));
                        serde_json::to_value(request).map_err(|error| error.to_string())
                    })
            })
        }
        ToolCall::WorkItemActivationRecoveryRecord(id, input) => require_compatible(repo, runtime)
            .and_then(|_| {
                cockpit_repository::record_activation_recovery_from_input(repo, id, input, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|record| {
                        serde_json::to_value(record).map_err(|error| error.to_string())
                    })
            }),
        ToolCall::AuditQuery(filters) => require_compatible(repo, runtime).and_then(|_| {
            cockpit_repository::query_audit_events(repo, runtime, &filters)
                .map_err(|error| error.to_string())
                .and_then(|page| serde_json::to_value(page).map_err(|error| error.to_string()))
        }),
        ToolCall::WorkItemRecover(id, value) => require_compatible(repo, runtime)
            .and_then(|_| work_item_recover(repo, id, value, decoded.caller.as_ref(), runtime)),
        ToolCall::WorkItemLegacyCloseoutSourcePlan(id, source, request) => {
            require_compatible(repo, runtime).and_then(|_| {
                validate_id(id)?;
                cockpit_repository::plan_legacy_closeout_source(repo, source, id, &request, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|plan| serde_json::to_value(plan).map_err(|error| error.to_string()))
            })
        }
        ToolCall::WorkItemLegacyCloseoutSourceRecord(id, plan) => require_compatible(repo, runtime)
            .and_then(|_| {
                validate_id(id)?;
                cockpit_repository::record_legacy_closeout_source(repo, id, &plan, runtime)
                    .map_err(|error| error.to_string())
            }),
        ToolCall::WorkItemReopen(request) => require_compatible(repo, runtime)
            .and_then(|_| delegated_reopen::dispatch(repo, runtime, request, reopen_observer)),
        ToolCall::WorkItemSettleArchive(work_item_id, apply) => require_compatible(repo, runtime)
            .and_then(|_| {
                validate_id(work_item_id)?;
                cockpit_repository::settle_protected_archive_journal(
                    repo,
                    work_item_id,
                    apply.as_ref().map(|apply| &apply.binding),
                    runtime,
                    decoded.caller.as_ref(),
                )
                .map_err(|error| error.to_string())
            }),
        ToolCall::WorkItemOrdinaryCleanup(work_item_id, binding) => {
            require_compatible(repo, runtime).and_then(|_| {
                validate_id(work_item_id)?;
                let caller = decoded.caller.as_ref();
                cockpit_repository::resume_ordinary_cleanup_with_caller(
                    repo,
                    work_item_id,
                    &binding,
                    runtime,
                    caller,
                )
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
            })
        }
        ToolCall::WorkItemCloseoutRecoveryPlan(id, source) => require_compatible(repo, runtime)
            .and_then(|_| work_item_closeout_recovery_plan(repo, id, source, runtime)),
        ToolCall::WorkItemCloseoutRecover(id, source) => require_compatible(repo, runtime)
            .and_then(|_| work_item_closeout_recover(repo, id, source, runtime)),
        ToolCall::WorkItemRecoverSelectedLineage(id, value) => require_compatible(repo, runtime)
            .and_then(|_| {
                work_item_recover_selected_lineage(
                    repo,
                    id,
                    value,
                    decoded.caller.as_ref(),
                    runtime,
                )
            }),
        ToolCall::Verify(input) => verify_for_repo(repo, input, decoded.caller.as_ref(), runtime),
        ToolCall::WorkItemParallel(input) => require_compatible(repo, runtime)
            .and_then(|_| work_item_parallel(repo, input, runtime, decoded.caller.as_ref())),
        ToolCall::WorkItemCoordination(input) => work_item_coordination(repo, input, runtime),
        ToolCall::WorkItemComposition {
            id,
            generation,
            input,
            retry,
        } => work_item_composition(repo, id, generation, input, retry, runtime),
        ToolCall::WorkItemAmend(id, request) => require_compatible(repo, runtime)
            .and_then(|_| work_item_amend(repo, id, &request, runtime)),
        ToolCall::WorkItemAmendments(value) => require_compatible(repo, runtime)
            .and_then(|_| work_item_amendments(repo, value, runtime)),
        ToolCall::WorkItemEnvironmentDrift {
            mode,
            id,
            generation,
        } => work_item_environment_drift(repo, mode, id, generation, runtime),
    };
    match result {
        Ok(value) => {
            let text = if name == "work_item_outcome" {
                value
                    .get("humanHandoff")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            } else if name == "work_item_composition"
                && let Some(guidance) =
                    value["invocationStatus"]["guidance"][requested_language(None)].as_str()
            {
                guidance.to_owned()
            } else if name == "verify" && value.get("implementerNotices").is_some() {
                let mut display = value.clone();
                display
                    .as_object_mut()
                    .unwrap()
                    .remove("implementerNotices");
                serde_json::to_string(&display).unwrap_or_default()
            } else {
                serde_json::to_string(&value).unwrap_or_default()
            };
            let mut content = vec![json!({"type":"text","text":text})];
            if let Some(prompt) = activation_recovery_prompt {
                content.push(json!({"type":"text","text":prompt}));
            }
            let is_error = (matches!(name, "project_rule_submit" | "work_item_publish_branch")
                && value["state"] != "published")
                || (name == "work_item_ordinary_cleanup" && value["result"]["state"] != "verified")
                || (name == "work_item_composition"
                    && cockpit_repository::composition_invocation_refused(&value));
            json!({"jsonrpc":"2.0","id":id,"result":{"content":content,"structuredContent":value,"isError":is_error}})
        }
        Err(error) => {
            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":error.to_string()}],"isError":true}})
        }
    }
}

fn ordinary_cleanup_binding_argument(arguments: &Value) -> Result<cockpit_core::Digest, String> {
    let value = arguments["applyBinding"]
        .as_str()
        .ok_or("applyBinding is required")?;
    value
        .parse()
        .map_err(|error| format!("invalid applyBinding: {error}"))
}

fn work_item_parallel(
    repo: &Path,
    input: ParallelInput<'_>,
    runtime: &cockpit_protocol::RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Value, String> {
    match input {
        ParallelInput::Inspect(id) => {
            validate_id(id)?;
            let compatibility = cockpit_repository::work_item_compatibility(repo, id)
                .map_err(|error| error.to_string())?;
            let slots = cockpit_repository::observe_parallel_slots(repo)
                .map_err(|error| error.to_string())?;
            Ok(json!({
                "workItemId": id,
                "compatibility": compatibility,
                "leases": slots.observed_leases,
                "parallelSlotInventory": slots.status,
            }))
        }
        ParallelInput::Acquire(id) => {
            validate_id(id)?;
            let lease =
                cockpit_repository::acquire_parallel_slot_with_caller(repo, id, runtime, caller)
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(lease).map_err(|error| error.to_string())
        }
        ParallelInput::Release(id, lease_id) => {
            validate_id(id)?;
            let lease = cockpit_repository::release_parallel_slot(repo, id, lease_id)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(lease).map_err(|error| error.to_string())
        }
        ParallelInput::List => {
            let leases =
                cockpit_repository::list_parallel_slots(repo).map_err(|error| error.to_string())?;
            Ok(json!({"leases": leases}))
        }
    }
}

fn preflight_for_repo(
    repo: &Path,
    selector: PreflightSelector<'_>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let result = match selector {
        PreflightSelector::Recovery(id) => {
            cockpit_repository::preflight_activation_recovery_with_caller(repo, id, runtime, caller)
        }
        PreflightSelector::Contract(contract) => {
            let contract_path = repository_path(repo, contract)?;
            cockpit_repository::preflight_work_item_with_caller(
                repo,
                &contract_path,
                runtime,
                caller,
            )
        }
    }
    .map_err(|error| error.to_string())?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

fn work_item_controls(
    repo: &Path,
    work_item_id: &str,
    controls: &Value,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(work_item_id)?;
    cockpit_repository::record_work_item_governance_controls_with_caller(
        repo,
        work_item_id,
        controls,
        runtime,
        caller,
    )
    .map_err(|error| error.to_string())
}

fn work_item_start(
    repo: &Path,
    input: WorkItemStartInput<'_>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
    schedule_discovery: &dyn Fn(&Path, &str, Option<&cockpit_protocol::TaskAuthorizationCaller>),
) -> Result<Value, String> {
    validate_id(input.work_item_id)?;
    let options = cockpit_repository::WorkItemStartOptions {
        deliverable: input.deliverable,
        task_authorization: input.task_authorization?,
        out_of_scope: input.out_of_scope,
        risk: input.risk.to_owned(),
        authority: input.authority.to_owned(),
        acceptance_criteria: input.acceptance_criteria,
        required_evidence_classes: input.required_evidence_classes,
        verification_commands: input.verification,
        development_review: input.development_review?,
        scenario_coverage: input.scenario_coverage?,
    };
    cockpit_repository::start_work_item_with_preparation_and_hosted_handoff(
        repo,
        &cockpit_repository::WorkItemStartDeclaration {
            work_item_id: input.work_item_id,
            intent: input.intent,
            goal: input.goal,
            scope: &input.scope,
            options: &options,
            sources: &input.sources,
            prepare: input.prepare,
        },
        runtime,
        caller,
        &|scheduled_repo| schedule_discovery(scheduled_repo, input.work_item_id, caller),
        None,
    )
    .map_err(|error| error.to_string())
}

fn work_item_recover(
    repo: &Path,
    work_item_id: &str,
    receipt: &Value,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(work_item_id)?;
    cockpit_repository::record_recovery_decision_with_caller(
        repo,
        work_item_id,
        receipt,
        runtime,
        caller,
    )
    .map_err(|error| error.to_string())
}

fn closeout_source_repo(
    source: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<PathBuf, String> {
    let source = PathBuf::from(source);
    if !source.is_absolute() {
        return Err("sourceRepo must be an absolute path".into());
    }
    require_compatible(&source, runtime)?;
    Ok(source)
}

fn work_item_closeout_recovery_plan(
    repo: &Path,
    work_item_id: &str,
    source: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(work_item_id)?;
    let source = closeout_source_repo(source, runtime)?;
    cockpit_repository::plan_cross_checkout_closeout_recovery(repo, &source, work_item_id, runtime)
        .map_err(|error| error.to_string())
}

fn work_item_closeout_recover(
    repo: &Path,
    work_item_id: &str,
    source: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(work_item_id)?;
    let source = closeout_source_repo(source, runtime)?;
    cockpit_repository::recover_cross_checkout_closeout(repo, &source, work_item_id, runtime)
        .map_err(|error| error.to_string())
}

fn work_item_recover_selected_lineage(
    repo: &Path,
    work_item_id: &str,
    receipt: &Value,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(work_item_id)?;
    cockpit_repository::record_selected_successor_lineage_recovery_with_caller(
        repo,
        work_item_id,
        receipt,
        runtime,
        caller,
    )
    .map_err(|error| error.to_string())
}

const VERIFY_NODE_SELECTOR: &str = "nodeId";
const VERIFY_NODE_REQUIRED: [&str; 2] = ["workItemId", "planOnly"];
const VERIFY_NODE_EXCLUSIVE: [&str; 3] = ["command", "args", "timeoutSeconds"];
const VERIFY_NODE_NON_WHITESPACE_PATTERN: &str = cockpit_interface::mcp_input::NON_BLANK_PATTERN;

const VERIFY_RECORD_EXCLUSIVE: [&str; 5] =
    ["nodeId", "command", "args", "timeoutSeconds", "planOnly"];

fn declared_verify_selector(
    arguments: &serde_json::Map<String, Value>,
) -> Result<Option<(&str, &str)>, String> {
    let Some(value) = arguments.get(VERIFY_NODE_SELECTOR) else {
        return Ok(None);
    };
    let node_id = value
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or("nodeId argument must be a non-empty string")?;
    let [work_item_id, plan_only] = VERIFY_NODE_REQUIRED;
    let work_item_id = arguments
        .get(work_item_id)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or("nodeId requires workItemId")?;
    if arguments.get(plan_only).and_then(Value::as_bool) != Some(true) {
        return Err("nodeId requires planOnly=true".into());
    }
    if VERIFY_NODE_EXCLUSIVE
        .iter()
        .any(|field| arguments.get(*field).is_some())
    {
        return Err("nodeId cannot be combined with command, args, or timeoutSeconds".into());
    }
    Ok(Some((work_item_id, node_id)))
}

fn verify_for_repo(
    repo: &Path,
    input: VerifyInput<'_>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_compatible(repo, runtime)?;
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    let (work_item_id, explicit_program, supplied_args, plan_only, timeout_seconds) = match input {
        VerifyInput::RecordExisting {
            work_item_id,
            attempt_id,
            ..
        } => {
            return cockpit_repository::record_existing_verification_attempt(
                &root,
                work_item_id,
                &attempt_id,
                runtime,
                caller,
            )
            .map_err(|error| error.to_string());
        }
        VerifyInput::Declared {
            work_item_id,
            node_id,
        } => {
            validate_id(work_item_id)?;
            let recipient = cockpit_repository::LinkedImplementerRecipient::capture(
                &root,
                work_item_id,
                caller,
            );
            let mut plan = cockpit_repository::try_plan_current_declared_local_node(
                &root, work_item_id, node_id, runtime, caller,
            )
            .map_err(|error| error.to_string())?
            .ok_or("nodeId requires exactly one typed local Contract verification check without workspace expansion")?;
            if let Some(recipient) = recipient {
                recipient.annotate(runtime, caller, &mut plan);
            }
            return Ok(plan);
        }
        VerifyInput::Command {
            work_item_id,
            program,
            args,
            plan_only,
            timeout_seconds,
        } => (work_item_id, program, args, plan_only, timeout_seconds),
    };
    if let Some(work_item_id) = work_item_id {
        validate_id(work_item_id)?;
    }
    let implementer = if plan_only {
        work_item_id.and_then(|id| {
            cockpit_repository::LinkedImplementerRecipient::capture(&root, id, caller)
        })
    } else {
        None
    };
    let initial_snapshot = if work_item_id.is_some() || plan_only {
        Some(
            cockpit_repository::verification_input_snapshot(&root, work_item_id)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let allowed = [
        "cargo", "npm", "go", "pytest", "python", "python3", "node", "true",
    ];
    if explicit_program.is_some_and(|program| !allowed.contains(&program)) {
        return Err(format!(
            "verification command is not allowlisted: {}",
            explicit_program.expect("explicit program exists")
        ));
    }
    let command = if let Some(work_item_id) = work_item_id {
        if let Some(program) = explicit_program {
            cockpit_repository::normalize_explicit_work_item_verification_commands_for_preflight(
                &root,
                work_item_id,
                vec![cockpit_repository::ResolvedDeclaredVerificationCommand {
                    node_id: None,
                    program: program.to_owned(),
                    args: supplied_args,
                }],
            )
            .map_err(|error| error.to_string())?
            .into_iter()
            .next()
            .ok_or("verification_command_not_declared: no current declared command")?
        } else {
            let commands = cockpit_repository::resolve_declared_verification_commands(
                &root,
                work_item_id,
                false,
            )
            .map_err(|error| error.to_string())?
            .commands;
            let [command] = commands.as_slice() else {
                return Err("verification_command_not_declared: use the complete CLI declared plan or the existing single-node selection".into());
            };
            if !allowed.contains(&command.program.as_str()) {
                return Err("declared verification command requires the CLI declared plan".into());
            }
            command.clone()
        }
    } else if let Some(program) = explicit_program {
        cockpit_repository::ResolvedDeclaredVerificationCommand {
            node_id: None,
            program: program.to_owned(),
            args: supplied_args,
        }
    } else {
        cockpit_repository::detect_default_verification_commands(&root)
            .into_iter()
            .next()
            .ok_or_else(|| "no verified project command detected; provide command".to_owned())?
    };
    let policy = detected_request_policy!(
        explicit_program,
        cockpit_repository::RepositoryVerificationPolicy::ProfileAuthorized,
        cockpit_repository::RepositoryVerificationPolicy::NeverReuse
    );
    let runtime_digest = runtime.runtime_digest.to_string();
    let route = match (work_item_id, initial_snapshot.as_ref()) {
        (Some(work_item_id), Some(snapshot)) => Some(
            cockpit_repository::resolve_verification_route_for_execution(
                cockpit_repository::VerificationRouteResolutionInput {
                    root: &root,
                    work_item_id,
                    stage: cockpit_protocol::VerificationStage::Task,
                    runner: "local",
                    snapshot,
                    archived_recovery: false,
                },
            )
            .map_err(|error| error.to_string())?,
        ),
        _ => None,
    };
    let request = cockpit_repository::schedule_local_verification_request(
        command,
        0,
        cockpit_repository::LocalVerificationRequestSchedule {
            stage: None,
            runtime_digest: &runtime_digest,
            base_commit: route
                .as_ref()
                .and_then(|route| route.base_revision.as_deref()),
            workers: 2,
            work_item_id,
            timeout_seconds,
            policy: &policy,
        },
    );
    let frozen_plan = if let (Some(work_item_id), Some(snapshot)) =
        (work_item_id, initial_snapshot.as_ref())
    {
        match cockpit_repository::check_declared_verification_preconditions(
            cockpit_repository::DeclaredVerificationPreflightInput {
                purpose: if plan_only {
                    cockpit_repository::DeclaredVerificationPurpose::PlanOnly
                } else {
                    cockpit_repository::DeclaredVerificationPurpose::Execute
                },
                root: &root,
                work_item_id,
                runtime,
                snapshot,
                caller,
            },
            std::slice::from_ref(&request),
        ) {
            Ok(preflight) => Some(preflight.freeze().map_err(|error| error.to_string())?),
            Err(rejection) => {
                let diagnostic = rejection.error.to_string();
                let persistence = rejection.attempt;
                let persistence_note = match persistence {
                    Ok(attempt) => format!(
                        "; verification attempt persisted at {}",
                        attempt["path"].as_str().unwrap_or("unknown path")
                    ),
                    Err(persistence_error) => {
                        format!("; verification attempt persistence failed: {persistence_error}")
                    }
                };
                return Err(format!(
                    "verification preconditions rejected: {diagnostic}{persistence_note}"
                ));
            }
        }
    } else {
        None
    };
    if let Some(plan) = &frozen_plan
        && (plan.plans().len() != 1
            || plan.plans()[0].requests.as_slice() != std::slice::from_ref(&request))
    {
        return Err("workspace verification requires CLI canonical expanded nodes".into());
    }
    if plan_only {
        let snapshot = initial_snapshot
            .as_ref()
            .expect("plan-only verification captures a repository snapshot");
        let now_epoch_seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        let planned = match cockpit_repository::plan_repository_verification_action(
            &root,
            &request,
            snapshot,
            now_epoch_seconds,
        ) {
            Ok(planned) => planned,
            Err(error) => {
                let diagnostic = error.to_string();
                let attempt = if let Some(work_item_id) = work_item_id {
                    cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        std::slice::from_ref(&request),
                        snapshot,
                        runtime,
                        "precondition_rejected",
                        Some(("verification_plan", &diagnostic)),
                        None,
                    )
                } else {
                    Ok(json!({"state":"not_applicable"}))
                };
                let persistence = match attempt {
                    Ok(attempt) => attempt,
                    Err(error) => {
                        json!({"state":"persistence_failed", "diagnostic":error.to_string()})
                    }
                };
                return Err(format!(
                    "verification planning rejected: {diagnostic}; attempt: {}",
                    serde_json::to_string(&persistence).unwrap_or_default()
                ));
            }
        };
        let reused = planned["action"] == "reuse";
        let timeout_seconds = planned["timeoutSeconds"].clone();
        let mut plan = ::serde_json::json!({
            "state": "planned",
            "workItemId": work_item_id,
            "repositoryId": cockpit_repository::repository_id(&root).to_string(),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(snapshot)
                .map_err(|error| error.to_string())?.to_string(),
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest.to_string(),
            "nodesPlanned": 1,
            "nodesToExecute": usize::from(!reused),
            "nodesReused": usize::from(reused),
            "processesSpawned": 0,
            "timeoutSeconds": timeout_seconds,
            "requests": [{
                "nodeId": request.node_id,
                "program": request.program,
                "args": request.args,
                "dependencies": [],
                "timeoutSeconds": timeout_seconds,
            }],
            "plannedNodes": [planned],
        });
        if let Some(recipient) = implementer {
            recipient.annotate(runtime, caller, &mut plan);
        }
        return Ok(plan);
    }
    #[cfg(target_os = "macos")]
    let execution_mode = {
        let executable = std::env::current_exe()
            .map_err(|error| format!("resolve governing Runtime executable: {error}"))?;
        let digest = cockpit_core::Digest::sha256_bytes(
            &fs::read(&executable)
                .map_err(|error| format!("read governing Runtime executable: {error}"))?,
        );
        if runtime.runtime_version != env!("CARGO_PKG_VERSION") || runtime.runtime_digest != digest
        {
            return Err("unsupported_runtime_capability: MCP verification requires the exact governing Runtime executable on macOS".into());
        }
        cockpit_repository::VerificationCommandExecutionMode::TaskAuthorizedSupervised(
            cockpit_verification::VerificationSupervisorLaunch::new(
                executable,
                vec!["__verification-supervisor".into()],
            ),
        )
    };
    #[cfg(not(target_os = "macos"))]
    let execution_mode = cockpit_repository::VerificationCommandExecutionMode::TaskAuthorized;
    let process_observer = |_node_id: &str, _pid: u32, _started: bool| Ok(());
    let (run, bound) = if let Some(frozen_plan) = frozen_plan.as_ref() {
        let bound = cockpit_repository::execute_bound_ordinary(
            cockpit_repository::VerificationCommandExecutionInput {
                root: &root,
                request: &request,
                runtime,
                caller,
                frozen_plan,
                mode: execution_mode,
                process_observer,
            },
        )
        .map_err(|error| error.to_string())?;
        (bound.diagnostic_run(), Some(bound))
    } else {
        let permit = cockpit_repository::UnboundVerificationPermit::mint(&root, &request)
            .map_err(|error| error.to_string())?;
        let run = cockpit_repository::execute_unbound_verification_command(
            cockpit_repository::UnboundVerificationExecutionInput {
                root: &root,
                permit,
                runtime,
                caller,
                mode: execution_mode,
                process_observer,
            },
        )
        .into_result()
        .map_err(|error| error.to_string())?;
        (run, None)
    };
    let mut output = serde_json::to_value(&run.receipt).map_err(|error| error.to_string())?;
    output["runtimeVersion"] = Value::String(runtime.runtime_version.clone());
    output["runtimeDigest"] = Value::String(runtime.runtime_digest.to_string());
    if let Some(work_item_id) = work_item_id {
        output["workItemId"] = Value::String(work_item_id.into());
        output["repositoryId"] =
            Value::String(cockpit_repository::repository_id(&root).to_string());
    }
    output["diagnosticSummary"] = json!(cockpit_verification::summarize_diagnostics(
        &run.receipt.execution_records
    ));
    let verification_receipt = {
        let mut receipt = output.clone();
        if let Some(object) = receipt.as_object_mut() {
            object.remove("diagnosticSummary");
        }
        receipt
    };
    let record_completion = |work_item_id: &str| {
        let bound = bound.ok_or_else(|| cockpit_repository::ObserverError::State {
            path: root.clone(),
            message: "ordinary MCP verification missing actual bound outcome".into(),
        })?;
        cockpit_repository::record_bound_ordinary_mcp(
            &root,
            work_item_id,
            initial_snapshot
                .as_ref()
                .expect("repository-bound verification snapshot"),
            runtime,
            caller,
            bound,
        )
    };
    if let Some(work_item_id) = work_item_id
        && let Err(error) = record_completion(work_item_id)
    {
        let execution_succeeded = output["passed"] == Value::Bool(true);
        let diagnostic = error.to_string();
        let persistence = cockpit_repository::persist_verification_attempt(
            &root,
            work_item_id,
            std::slice::from_ref(&request),
            initial_snapshot
                .as_ref()
                .expect("repository-bound verification snapshot"),
            runtime,
            if execution_succeeded {
                "formal_receipt_rejected"
            } else {
                "execution_failed"
            },
            Some((
                if execution_succeeded {
                    "formal_receipt"
                } else {
                    "verification_execution"
                },
                &diagnostic,
            )),
            Some(&verification_receipt),
        );
        let persistence_note = match persistence {
            Ok(attempt) => format!(
                "; verification attempt persisted at {}",
                attempt["path"].as_str().unwrap_or("unknown path")
            ),
            Err(persistence_error) => {
                format!("; verification attempt persistence failed: {persistence_error}")
            }
        };
        let summary = serde_json::to_string(&output["diagnosticSummary"])
            .map_err(|serialization_error| serialization_error.to_string())?;
        return Err(format!(
            "record verification evidence: {diagnostic}{persistence_note}; diagnostic summary: {summary}"
        ));
    }
    Ok(output)
}

fn pending_migration_projection(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    ready: impl FnOnce() -> Result<Value, String>,
) -> Result<Value, String> {
    match cockpit_repository::pending_repository_migration(repo, runtime)
        .map_err(|error| error.to_string())?
    {
        Some(compatibility) => Ok(json!({"compatibility": compatibility})),
        None => ready(),
    }
}

fn require_compatible(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<(), String> {
    let Some(report) = cockpit_repository::compatibility_report_for_managed_entry(repo, runtime)
        .map_err(|error| error.to_string())?
    else {
        return Ok(());
    };
    if let Some(message) = report.managed_entry_rejection() {
        return Err(message);
    }
    Ok(())
}

fn repository_observe(repo: &Path) -> Result<Value, String> {
    let (root, observation, changed_paths) =
        cockpit_repository::observe_project_profile(repo).map_err(|error| error.to_string())?;
    let profile =
        cockpit_repository::observe_attached_profile(&root).map_err(|error| error.to_string())?;
    let (evolution, profile_update_proposal) = if let Some(profile) = profile {
        let profile = cockpit_protocol::ProjectProfile {
            profile_version: profile.profile_version,
            repository_id: profile.repository_id,
            tests: profile.tests,
            build_systems: profile.build_systems,
        };
        let evolution =
            cockpit_repository::classify_profile_evolution(&profile, &observation, &changed_paths);
        let proposal = cockpit_repository::profile_update_proposal(&profile, &evolution);
        (evolution, proposal)
    } else {
        (Vec::new(), None)
    };
    Ok(json!({
        "snapshot": {
            "kind": "profile_inventory",
            "root": root,
            "profileInventoryDigest": observation.snapshot_digest,
            "changedPaths": changed_paths,
        },
        "observation": observation,
        "evolution": evolution,
        "profileUpdateProposal": profile_update_proposal,
        "governanceAssurance": cockpit_repository::governance::assurance_projection::observed_governance_assurance(),
        "operationAssurance": cockpit_repository::governance::assurance_projection::observed_operation_assurance(),
        "managedEntries": cockpit_repository::governance::assurance_projection::managed_entry_assurance(),
    }))
}

fn decision_items(
    repo: &Path,
    contract: Option<&str>,
    field: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let Some(contract) = contract else {
        return Ok(json!({"items": []}));
    };
    let decision = preflight_for_repo(repo, PreflightSelector::Contract(contract), None, runtime)?;
    Ok(json!({"items": decision.get(field).cloned().unwrap_or_else(|| json!([]))}))
}

fn work_item_list(repo: &Path) -> Result<Value, String> {
    let items = cockpit_repository::list_raw_work_items(repo).map_err(|error| error.to_string())?;
    Ok(json!({"items": items}))
}

fn work_item_get(repo: &Path, id: &str) -> Result<Value, String> {
    let record =
        cockpit_repository::get_raw_work_item(repo, id).map_err(|error| error.to_string())?;
    serde_json::to_value(record).map_err(|error| error.to_string())
}

fn work_item_outcome(
    repo: &Path,
    input: OutcomeInput<'_>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let OutcomeInput {
        id,
        language,
        delivery: delivery_requested,
        view,
        display_timezone,
        progress,
    } = input;
    validate_id(id)?;
    let language = requested_language(language);
    if delivery_requested && display_timezone.is_some() {
        return Err("displayTimezone is unavailable for immutable archive delivery".into());
    }
    if delivery_requested {
        let delivery =
            cockpit_repository::prepare_archive_outcome_transport(repo, id, runtime, language)
                .map_err(|error| error.to_string())?;
        let supplied_progress = progress?;
        let origin = cockpit_agent::OutcomeDispatchOrigin::verified_archive_origin(
            delivery.allows_initial_host_dispatch(),
        );
        let result = cockpit_agent::deliver_prepared_outcome_with_origin(
            cockpit_agent::OutcomeDeliveryApplicationRequest {
                repository: repo,
                work_item_id: id,
                delivery: delivery.delivery,
                supplied_progress,
            },
            origin,
        )
        .map_err(|error| error.to_string())?;
        let mut outcome = serde_json::to_value(
            result
                .delivery
                .outcome
                .clone()
                .ok_or("archive Outcome delivery did not contain assembled Outcome facts")?,
        )
        .map_err(|error| error.to_string())?;
        let collaboration = cockpit_repository::collaboration_outcome_projection(repo, id, runtime);
        outcome["collaboration"] =
            serde_json::to_value(&collaboration).map_err(|error| error.to_string())?;
        return Ok(json!({
            "workItemId": id,
            "outcome": outcome,
            "collaboration": collaboration,
            "humanHandoff": result.handoff,
            "assistantMessageEvents": cockpit_agent::assistant_message_events(&result.delivery),
            "outcomeDelivery": result.delivery,
            "deliveryReport": result.delivery_report_json().map_err(|error| error.to_string())?,
            "hostDeliveryMode": result.host_delivery_mode,
            "language": language,
            "contractLanguageBoundary": "Acceptance criteria remain in their original Contract language and are not machine-translated.",
            "hostDisplayConfirmation": result.host_display_confirmation,
            "returnedSegmentEvents": result.returned_segment_events
        }));
    }
    let cockpit_repository::WorkItemOutcomeSnapshot {
        input,
        collaboration,
        human_handoff: human,
    } = cockpit_repository::observe_work_item_outcome(
        repo,
        id,
        runtime,
        language,
        view,
        display_timezone,
    )
    .map_err(|error| error.to_string())?;
    let handoff = format!(
        "{}\n{}",
        human,
        cockpit_repository::render_collaboration_outcome(&collaboration, language)
    );
    let mut outcome = serde_json::to_value(&input.outcome).map_err(|error| error.to_string())?;
    outcome["collaboration"] =
        serde_json::to_value(&collaboration).map_err(|error| error.to_string())?;
    Ok(json!({
        "workItemId": id,
        "outcome": outcome,
        "collaboration": collaboration,
        "humanHandoff": handoff,
        "language": language,
        "contractLanguageBoundary": "Acceptance criteria remain in their original Contract language and are not machine-translated."
    }))
}

fn work_item_status(
    repo: &Path,
    id: &str,
    authorization: Option<cockpit_protocol::TaskAuthorizationRequest>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(id)?;
    let snapshot = cockpit_repository::work_item_status_snapshot_with_runtime(repo, id, runtime)
        .map_err(|error| {
            let hint = cockpit_repository::verification_pending_attempt_hint(
                repo, id, runtime, caller, &error,
            );
            match hint {
                Some(attempt) => format!(
                    "{error}; retained original verification attempt: {attempt}. To check and record it without rerunning verification, call verify with workItemId={id}, recordExistingAttempt={attempt}, and the current taskCaller"
                ),
                None => error.to_string(),
            }
        })?;
    let mut status = serde_json::to_value(&snapshot).map_err(|error| error.to_string())?;
    if let Some(continuation) = cockpit_repository::ordinary_cleanup_continuation_with_caller(
        repo, &snapshot, runtime, caller,
    ) {
        status["ordinaryCleanupContinuation"] =
            serde_json::to_value(continuation).map_err(|error| error.to_string())?;
    }
    if let Some(plan) =
        cockpit_repository::superseded_review::visible_superseded_review_plan(repo, id)
            .map_err(|error| error.to_string())?
    {
        status["supersededReviewCloseout"] =
            serde_json::to_value(plan).map_err(|error| error.to_string())?;
    }
    if let Some(handoff) = cockpit_repository::hosted_handoff_status(repo, id, runtime, caller) {
        status["hostedHandoff"] =
            serde_json::to_value(handoff).map_err(|error| error.to_string())?;
    }
    if let Some(request) = authorization {
        let assessment = cockpit_repository::assess_task_authorization(repo, id, &request, runtime)
            .map_err(|error| error.to_string())?;
        return Ok(json!({"status":status, "authorizationAssessment":assessment}));
    }
    Ok(status)
}

fn work_item_validate(
    repo: &Path,
    id: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    validate_id(id)?;
    let report =
        cockpit_repository::validate_work_item_governance_controls_with_runtime(repo, id, runtime)
            .map_err(|error| error.to_string())?;
    serde_json::to_value(report).map_err(|error| error.to_string())
}

fn requested_language(request: Option<&str>) -> &'static str {
    let requested = request
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            std::env::var("AI_COCKPIT_LANGUAGE")
                .ok()
                .map(|value| value.to_ascii_lowercase())
        })
        .or_else(|| {
            std::env::var("LC_ALL")
                .ok()
                .map(|value| value.to_ascii_lowercase())
        })
        .or_else(|| {
            std::env::var("LANGUAGE")
                .ok()
                .map(|value| value.to_ascii_lowercase())
        })
        .or_else(|| {
            std::env::var("LANG")
                .ok()
                .map(|value| value.to_ascii_lowercase())
        })
        .unwrap_or_default();
    cockpit_protocol::normalize_work_item_outcome_language(&requested)
}

fn evidence_get(repo: &Path, requested: &str) -> Result<Value, String> {
    let (path, bytes) =
        cockpit_repository::governance::evidence_observation::read_repository_evidence_record(
            repo, requested,
        )
        .map_err(str::to_owned)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = format!("sha256:{}", hex::encode(hasher.finalize()));
    let content = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    Ok(json!({"path": path, "digest": digest, "content": content}))
}

fn repository_path(repo: &Path, requested: &str) -> Result<PathBuf, String> {
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    let candidate = if Path::new(requested).is_absolute() {
        PathBuf::from(requested)
    } else {
        root.join(requested)
    };
    let canonical = fs::canonicalize(&candidate).map_err(|error| error.to_string())?;
    if !canonical.starts_with(&root) {
        return Err("path escapes repository root".into());
    }
    Ok(canonical)
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("invalid work item id".into());
    }
    Ok(())
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tool_error_response(id: Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{"type": "text", "text": message}],
            "isError": true
        }
    })
}

fn read_rpc_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    const MAX_RPC_LINE_BYTES: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    let count =
        std::io::Read::take(reader, MAX_RPC_LINE_BYTES + 1).read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.len() as u64 > MAX_RPC_LINE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mcp_transport:rpc_line_budget_exceeded",
        ));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
fn legacy_wire_error(request: &Value, line: &str) -> Option<Value> {
    if request["method"] == "tools/call"
        && matches!(
            request["params"]["name"].as_str(),
            Some(
                "work_item_legacy_closeout_source_plan" | "work_item_legacy_closeout_source_record"
            )
        )
    {
        cockpit_repository::validate_legacy_closeout_source_wire(line.as_bytes())
            .err()
            .map(|message| tool_error_response(request["id"].clone(), &message))
    } else {
        None
    }
}

pub fn serve<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    runtime: &cockpit_protocol::RuntimeContext,
) -> io::Result<()> {
    while let Some(line) = read_rpc_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let response =
            legacy_wire_error(&request, &line).unwrap_or_else(|| handle_request(&request, runtime));
        if !response.is_null() {
            writeln!(writer, "{}", response)?;
            writer.flush()?;
        }
    }
    Ok(())
}

pub fn serve_with_repo<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> io::Result<()> {
    serve_with_repo_and_gitlab(reader, writer, repo, runtime, None)
}

pub fn serve_with_repo_and_gitlab<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
) -> io::Result<()> {
    serve_with_repo_gitlab_and_cleanup_discovery(reader, writer, repo, runtime, gitlab_host, |_| {})
}

pub fn serve_with_repo_gitlab_and_cleanup_discovery<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
    schedule_discovery: impl Fn(&Path),
) -> io::Result<()> {
    serve_with_repo_and_observers(
        reader,
        writer,
        repo,
        runtime,
        gitlab_host,
        None,
        schedule_discovery,
    )
}

pub fn serve_with_repo_and_observers<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
    schedule_discovery: impl Fn(&Path),
) -> io::Result<()> {
    serve_with_repo_and_cleanup_worker(
        reader,
        writer,
        repo,
        runtime,
        gitlab_host,
        reopen_observer,
        |root, _, _| schedule_discovery(root),
    )
}

pub fn serve_with_repo_and_cleanup_worker<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
    schedule_discovery: impl Fn(&Path, &str, Option<&cockpit_protocol::TaskAuthorizationCaller>),
) -> io::Result<()> {
    serve_repo_requests(reader, writer, |request, raw| {
        handle_repo_stdio_request(
            request,
            raw,
            repo,
            runtime,
            gitlab_host,
            reopen_observer,
            &schedule_discovery,
        )
    })
}

fn handle_repo_stdio_request(
    request: &Value,
    raw: &str,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
    reopen_observer: Option<&dyn cockpit_repository::DelegatedReopenObservationPort>,
    schedule_discovery: &dyn Fn(&Path, &str, Option<&cockpit_protocol::TaskAuthorizationCaller>),
) -> Value {
    legacy_wire_error(request, raw).unwrap_or_else(|| {
        handle_request_for_repo_with_cleanup_discovery(
            request,
            repo,
            runtime,
            gitlab_host,
            reopen_observer,
            schedule_discovery,
        )
    })
}

fn serve_repo_requests<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    mut handle: impl FnMut(&Value, &str) -> Value,
) -> io::Result<()> {
    while let Some(line) = read_rpc_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let response = handle(&request, &line);
        if !response.is_null() {
            writeln!(writer, "{}", response)?;
            writer.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        capability_parameter_properties, capability_parameter_required, outcome_argument,
        outcome_identity_names, outcome_parameter_spec,
    };
    use cockpit_interface::interface_description::InterfaceParameterSpec;

    #[test]
    fn declared_verify_selector_contract_matches_schema_and_parser() {
        let schema = super::mcp_tool_schema(super::ToolName::Verify);
        assert_eq!(schema["if"]["required"], serde_json::json!(["nodeId"]));
        assert_eq!(
            schema["then"]["required"],
            serde_json::json!(["workItemId", "planOnly"])
        );
        assert_eq!(schema["then"]["properties"]["planOnly"]["const"], true);
        assert_eq!(
            schema["then"]["not"]["anyOf"],
            serde_json::json!([
                {"required":["command"]}, {"required":["args"]}, {"required":["timeoutSeconds"]}
            ])
        );
        assert!(schema["properties"]["nodeId"]["pattern"].is_string());
        for (input, accepted) in [
            (serde_json::json!({}), true),
            (serde_json::json!({"command":"cargo","args":[]}), true),
            (
                serde_json::json!({"nodeId":"確認","workItemId":"WI-X","planOnly":true}),
                true,
            ),
            (serde_json::json!({"nodeId":"x","planOnly":true}), false),
            (serde_json::json!({"nodeId":"x","workItemId":"WI-X"}), false),
            (
                serde_json::json!({"nodeId":"x","workItemId":"WI-X","planOnly":false}),
                false,
            ),
            (
                serde_json::json!({"nodeId":"x","workItemId":"WI-X","planOnly":true,"args":[]}),
                false,
            ),
            (
                serde_json::json!({"nodeId":"x","workItemId":"WI-X","planOnly":true,"command":"cargo"}),
                false,
            ),
            (
                serde_json::json!({"nodeId":"x","workItemId":"WI-X","planOnly":true,"timeoutSeconds":1}),
                false,
            ),
            (
                serde_json::json!({"nodeId":"　","workItemId":"WI-X","planOnly":true}),
                false,
            ),
            (
                serde_json::json!({"nodeId":null,"workItemId":"WI-X","planOnly":true}),
                false,
            ),
        ] {
            assert_eq!(
                super::validate_tool_arguments("verify", &input).is_ok(),
                accepted,
                "{input}"
            );
        }
    }

    #[test]
    fn capability_projection_helpers_include_every_protocol_parameter() {
        let extra = InterfaceParameterSpec {
            canonical_name: "future",
            name: "future",
            wire_type: "enum",
            required: true,
            default: Some("next"),
            enum_values: &["next"],
            aliases: &[],
            description: "Future protocol-owned capability parameter.",
        };
        let mut specs =
            cockpit_interface::interface_description::capability_show_interface_specs().to_vec();
        specs.push(extra);

        let properties = capability_parameter_properties(&specs);
        assert!(properties.get("future").is_some());
        let descriptor = cockpit_interface::mcp_input::McpInputDescriptor::declared(
            super::object_schema(properties, &capability_parameter_required(&specs)),
        );
        let request = serde_json::json!({"future": "synthetic"});
        assert_eq!(
            descriptor.first_unknown_field(request.as_object().unwrap()),
            None
        );
        assert!(capability_parameter_required(&specs).contains(&"future"));
    }

    #[test]
    fn cleanup_discovery_requires_committed_checkpoint() {
        for (prepare, scope, expected_state, expected_calls) in [
            (true, vec!["README.md"], Some("checkpointed"), 1),
            (false, vec!["README.md"], Some("implementation_active"), 0),
            (true, Vec::new(), None, 0),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            std::fs::write(root.join("README.md"), "baseline\n").unwrap();
            for arguments in [
                &["init", "-q"][..],
                &["add", "README.md"][..],
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    "baseline",
                ][..],
            ] {
                assert!(
                    std::process::Command::new("git")
                        .args(arguments)
                        .current_dir(root)
                        .status()
                        .unwrap()
                        .success()
                );
            }
            cockpit_repository::attach(root).unwrap();
            let runtime = cockpit_protocol::RuntimeContext {
                runtime_version: "2.0.0".into(),
                protocol_version: cockpit_protocol::PROTOCOL_VERSION,
                runtime_digest: cockpit_core::Digest::sha256_bytes(b"cleanup-discovery-test"),
            };
            let request = ::serde_json::json!({
                "jsonrpc":"2.0", "id":1, "method":"tools/call",
                "params":{"name":"work_item_start","arguments":{
                    "workItemId":"WI-DISCOVERY-HOST", "deliverable":"repository_work", "intent":"check the cleanup host port",
                    "goal":"schedule only after the durable start boundary", "scope":scope,
                    "authority":"authorized", "prepare":prepare
                }}
            });
            let input = format!("{request}\n");
            let mut output = Vec::new();
            let calls = std::cell::Cell::new(0_u8);
            super::serve_with_repo_and_cleanup_worker(
                std::io::Cursor::new(input),
                &mut output,
                root,
                &runtime,
                None,
                None,
                |scheduled_root, scheduled_work_item, _| {
                    assert_eq!(scheduled_work_item, "WI-DISCOVERY-HOST");
                    assert_eq!(scheduled_root, root);
                    let written_summary: ::serde_json::Value = ::serde_json::from_slice(
                        &std::fs::read(
                            root.join(".ai/work-items/active/WI-DISCOVERY-HOST.summary.json"),
                        )
                        .unwrap(),
                    )
                    .unwrap();
                    assert_eq!(written_summary["state"].as_str(), expected_state);
                    calls.set(calls.get().checked_add(1_u8).unwrap());
                },
            )
            .unwrap();
            let result: ::serde_json::Value = ::serde_json::from_slice(&output).unwrap();
            assert_eq!(
                result["result"]["structuredContent"]["state"].as_str(),
                expected_state,
                "{result}"
            );
            assert_eq!(
                result["result"]["isError"],
                expected_state.is_none(),
                "{result}"
            );
            assert_eq!(
                calls.get(),
                expected_calls,
                "prepare={prepare}; response={result}"
            );
        }
    }

    #[test]
    fn outcome_runtime_bindings_follow_protocol_canonical_specs() {
        let identity = outcome_parameter_spec(
            cockpit_interface::interface_description::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
        );
        assert_eq!(identity.name, "workItemId");
        assert_eq!(outcome_identity_names(), vec!["workItemId", "id"]);

        let arguments = serde_json::json!({"id": "WI-BOUND", "language": "zh"});
        assert_eq!(
            outcome_argument(
                &arguments,
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
            )
            .and_then(serde_json::Value::as_str),
            Some("WI-BOUND")
        );
    }
}

#[cfg(test)]
mod canonical_tool_contract_tests;

#[cfg(test)]
mod exact_public_shape_tests {
    use super::*;

    #[test]
    fn parallel_lease_is_published_only_for_release_without_changing_wire_diagnostics() {
        let schema = ToolName::WorkItemParallel.input().schema();
        let variants = schema["oneOf"].as_array().unwrap();
        assert_eq!(
            variants[0]["not"]["anyOf"][1]["required"],
            json!(["leaseId"])
        );
        for variant in &variants[1..3] {
            assert_eq!(variant["not"]["required"], json!(["leaseId"]));
        }
        assert_eq!(
            variants[3]["allOf"][1]["required"],
            json!(["action", "leaseId"])
        );
        for input in [
            json!({"workItemId":"WI-SYNTHETIC","leaseId":"synthetic"}),
            json!({"action":"inspect","workItemId":"WI-SYNTHETIC","leaseId":"synthetic"}),
            json!({"action":"acquire","workItemId":"WI-SYNTHETIC","leaseId":"synthetic"}),
        ] {
            assert_eq!(
                validate_tool_arguments("work_item_parallel", &input),
                Err(
                    "invalid arguments for work_item_parallel: leaseId is only valid for release"
                        .into()
                )
            );
        }
        assert!(
            validate_tool_arguments("work_item_parallel", &json!({"workItemId":"WI-SYNTHETIC"}))
                .is_ok()
        );
        assert!(
            validate_tool_arguments(
                "work_item_parallel",
                &json!({"action":"release","id":"WI-SYNTHETIC","leaseId":"synthetic"})
            )
            .is_ok()
        );
    }

    #[test]
    fn start_array_schema_matches_existing_nonblank_string_items() {
        let schema = ToolName::WorkItemStart.input().schema();
        for field in [
            "scope",
            "outOfScope",
            "acceptanceCriteria",
            "requiredEvidenceClasses",
            "verification",
            "sources",
        ] {
            assert_eq!(
                schema["properties"][field]["items"]["pattern"],
                cockpit_interface::mcp_input::NON_BLANK_PATTERN
            );
        }
        let mut input = json!({"workItemId":"WI-SYNTHETIC","deliverable":"repository_work","intent":"fixture","goal":"fixture","scope":["\u{00a0}\u{2000}"]});
        assert_eq!(validate_tool_arguments("work_item_start", &input),
            Err("invalid arguments for work_item_start: scope must contain at least 1 non-empty strings".into()));
        input["scope"] = json!(["\u{00a0}README.md"]);
        assert!(validate_tool_arguments("work_item_start", &input).is_ok());
    }
}
