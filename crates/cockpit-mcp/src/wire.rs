use crate::enrolled_mutation;
use std::path::Path;

use serde_json::Value;

use super::{
    CONTROLS_PAYLOAD_KEYS, EVIDENCE_ADDRESS_KEYS, OBSERVE_IID, OBSERVE_TOOL,
    PREFLIGHT_SELECTOR_KEYS, RECOVERY_PAYLOAD_KEYS, ToolName, WI_ID_KEYS, WorkItemStartInput,
    declared_verify_selector, delegated_reopen, ordinary_cleanup_binding_argument,
    outcome_argument, outcome_identity_names, outcome_parameter_spec, task_caller,
    task_caller_tool, validate_outcome_interface_parameter,
};

pub(super) enum EnvironmentDriftMode {
    Check,
    Record(super::enrolled_mutation::EnvironmentDriftRecord),
}

pub(super) enum ToolCall<'a> {
    Status,
    RepositoryObserve,
    ProjectRuleSubmit(&'a str),
    WorkItemPublishBranch(&'a str),
    GitlabMergeObserve(std::num::NonZeroU64),
    CapabilityDocument(&'a str),
    CapabilityShow {
        surface: Option<&'a str>,
        format: &'a str,
        language: &'a str,
    },
    KnowledgeQuery(KnowledgeInput),
    Blockers(Option<&'a str>),
    SafeActions(Option<&'a str>),
    WorkItemList,
    WorkItemGet(&'a str),
    WorkItemHostedHandoffRegister(&'a str),
    WorkItemStart(WorkItemStartInput<'a>),
    WorkItemOutcome(OutcomeInput<'a>),
    WorkItemValidate(&'a str),
    EvidenceGet(&'a str),
    EvidenceBundlePlan(&'a str, Option<&'a str>),
    DelegatedEvidenceList(&'a str),
    Preflight(PreflightSelector<'a>),
    WorkItemControls(&'a str, &'a Value),
    WorkItemUsageImport(cockpit_protocol::UsageImportRequest),
    WorkItemUsageRecord(cockpit_protocol::UsageRecordRequest),
    WorkItemMaterialCandidatePreserve(&'a str),
    WorkItemMaterialReviewPlan(&'a str),
    WorkItemAuthorizationManifestPlan(cockpit_protocol::TaskAuthorizationBatchRequest),
    WorkItemAuthorizationManifestReview(
        cockpit_protocol::TaskAuthorizationBatchManifest,
        cockpit_protocol::TaskAuthorizationBatchReview,
    ),
    WorkItemAuthorizationBatchStart(cockpit_protocol::TaskAuthorizationBatchStartRequest),
    WorkItemAuthorizationBatchCheck(cockpit_protocol::TaskAuthorizationBatchCheckRequest),
    WorkItemAuthorizationBatchOutcome(cockpit_protocol::TaskAuthorizationBatchOutcomeRequest),
    WorkItemAuthorizationBatchInspect(cockpit_protocol::TaskAuthorizationBatchInspectionRequest),
    WorkItemAuthorizationBatchTerminate(cockpit_protocol::TaskAuthorizationBatchTerminationRequest),
    WorkItemAuthorizationBatchLedger(&'a str, cockpit_core::Digest),
    WorkItemMaterialReviewRecord(
        &'a str,
        cockpit_protocol::MaterialInspectionReviewDecisionInput,
    ),
    WorkItemActivationRecoveryPlan(&'a str),
    WorkItemActivationRecoveryRecord(&'a str, cockpit_protocol::ActivationRecoveryRecordInput),
    AuditQuery(cockpit_protocol::AuditQueryFilters),
    WorkItemRecover(&'a str, &'a Value),
    WorkItemLegacyCloseoutSourcePlan(
        &'a str,
        Option<&'a Path>,
        cockpit_protocol::LegacyCloseoutSourceRequest,
    ),
    WorkItemLegacyCloseoutSourceRecord(&'a str, cockpit_protocol::LegacyCloseoutSourcePlan),
    WorkItemReopen(delegated_reopen::Request<'a>),
    WorkItemSettleArchive(&'a str, Option<ProtectedArchiveApply>),
    WorkItemOrdinaryCleanup(&'a str, cockpit_core::Digest),
    WorkItemCloseoutRecoveryPlan(&'a str, &'a str),
    WorkItemCloseoutRecover(&'a str, &'a str),
    WorkItemRecoverSelectedLineage(&'a str, &'a Value),
    Verify(VerifyInput<'a>),
    WorkItemParallel(ParallelInput<'a>),
    WorkItemCoordination(CoordinationInput<'a>),
    WorkItemComposition {
        id: &'a str,
        generation: u64,
        input: Result<cockpit_verification::CompositionInput, String>,
        retry: Option<&'a str>,
    },
    WorkItemAmend(&'a str, cockpit_protocol::ContractAmendmentRequest),
    WorkItemAmendments(&'a str),
    WorkItemEnvironmentDrift {
        mode: EnvironmentDriftMode,
        id: &'a str,
        generation: u64,
    },
    WorkItemStatus(StatusInput<'a>),
    WorkItemMaterialCandidateFreeze(FreezeInput<'a>),
}

impl ToolCall<'_> {
    pub(super) fn tool(&self) -> ToolName {
        match self {
            Self::Status => ToolName::Status,
            Self::RepositoryObserve => ToolName::RepositoryObserve,
            Self::ProjectRuleSubmit(_) => ToolName::ProjectRuleSubmit,
            Self::WorkItemPublishBranch(_) => ToolName::WorkItemPublishBranch,
            Self::GitlabMergeObserve(..) => ToolName::GitlabMergeObserve,
            Self::CapabilityDocument(_) | Self::CapabilityShow { .. } => ToolName::CapabilityShow,
            Self::KnowledgeQuery(..) => ToolName::KnowledgeQuery,
            Self::Blockers(..) => ToolName::Blockers,
            Self::SafeActions(..) => ToolName::SafeActions,
            Self::WorkItemList => ToolName::WorkItemList,
            Self::WorkItemGet(..) => ToolName::WorkItemGet,
            Self::WorkItemHostedHandoffRegister(..) => ToolName::WorkItemHostedHandoffRegister,
            Self::WorkItemStart(..) => ToolName::WorkItemStart,
            Self::WorkItemOutcome(..) => ToolName::WorkItemOutcome,
            Self::WorkItemValidate(..) => ToolName::WorkItemValidate,
            Self::EvidenceGet(..) => ToolName::EvidenceGet,
            Self::EvidenceBundlePlan(..) => ToolName::EvidenceBundlePlan,
            Self::DelegatedEvidenceList(..) => ToolName::DelegatedEvidenceList,
            Self::Preflight(..) => ToolName::Preflight,
            Self::WorkItemControls(..) => ToolName::WorkItemControls,
            Self::WorkItemUsageImport(..) => ToolName::WorkItemUsageImport,
            Self::WorkItemUsageRecord(..) => ToolName::WorkItemUsageRecord,
            Self::WorkItemMaterialCandidatePreserve(..) => {
                ToolName::WorkItemMaterialCandidatePreserve
            }
            Self::WorkItemMaterialReviewPlan(..) => ToolName::WorkItemMaterialReviewPlan,
            Self::WorkItemAuthorizationManifestPlan(..) => {
                ToolName::WorkItemAuthorizationManifestPlan
            }
            Self::WorkItemAuthorizationManifestReview(..) => {
                ToolName::WorkItemAuthorizationManifestReview
            }
            Self::WorkItemAuthorizationBatchStart(..) => ToolName::WorkItemAuthorizationBatchStart,
            Self::WorkItemAuthorizationBatchCheck(..) => ToolName::WorkItemAuthorizationBatchCheck,
            Self::WorkItemAuthorizationBatchOutcome(..) => {
                ToolName::WorkItemAuthorizationBatchOutcome
            }
            Self::WorkItemAuthorizationBatchInspect(..) => {
                ToolName::WorkItemAuthorizationBatchInspect
            }
            Self::WorkItemAuthorizationBatchTerminate(..) => {
                ToolName::WorkItemAuthorizationBatchTerminate
            }
            Self::WorkItemAuthorizationBatchLedger(..) => {
                ToolName::WorkItemAuthorizationBatchLedger
            }
            Self::WorkItemMaterialReviewRecord(..) => ToolName::WorkItemMaterialReviewRecord,
            Self::WorkItemActivationRecoveryPlan(..) => ToolName::WorkItemActivationRecoveryPlan,
            Self::WorkItemActivationRecoveryRecord(..) => {
                ToolName::WorkItemActivationRecoveryRecord
            }
            Self::AuditQuery(..) => ToolName::AuditQuery,
            Self::WorkItemRecover(..) => ToolName::WorkItemRecover,
            Self::WorkItemLegacyCloseoutSourcePlan(..) => {
                ToolName::WorkItemLegacyCloseoutSourcePlan
            }
            Self::WorkItemLegacyCloseoutSourceRecord(..) => {
                ToolName::WorkItemLegacyCloseoutSourceRecord
            }
            Self::WorkItemReopen(..) => ToolName::WorkItemReopen,
            Self::WorkItemSettleArchive(..) => ToolName::WorkItemSettleArchive,
            Self::WorkItemOrdinaryCleanup(..) => ToolName::WorkItemOrdinaryCleanup,
            Self::WorkItemCloseoutRecoveryPlan(..) => ToolName::WorkItemCloseoutRecoveryPlan,
            Self::WorkItemCloseoutRecover(..) => ToolName::WorkItemCloseoutRecover,
            Self::WorkItemRecoverSelectedLineage(..) => ToolName::WorkItemRecoverSelectedLineage,
            Self::Verify(..) => ToolName::Verify,
            Self::WorkItemParallel(..) => ToolName::WorkItemParallel,
            Self::WorkItemCoordination(..) => ToolName::WorkItemCoordination,
            Self::WorkItemComposition { .. } => ToolName::WorkItemComposition,
            Self::WorkItemAmend(..) => ToolName::WorkItemAmend,
            Self::WorkItemAmendments(..) => ToolName::WorkItemAmendments,
            Self::WorkItemEnvironmentDrift { .. } => ToolName::WorkItemEnvironmentDrift,
            Self::WorkItemStatus(..) => ToolName::WorkItemStatus,
            Self::WorkItemMaterialCandidateFreeze(..) => ToolName::WorkItemMaterialCandidateFreeze,
        }
    }
}

pub(super) enum StatusInput<'a> {
    Index,
    Item(&'a str, Option<cockpit_protocol::TaskAuthorizationRequest>),
}

pub(super) enum FreezeInput<'a> {
    Plan(&'a str, &'a str),
    Apply(&'a str, Box<cockpit_protocol::LocalMaterialCandidatePlan>),
}

pub(super) enum KnowledgeInput {
    Experience(cockpit_knowledge::experience::ArchiveExperienceQuery),
    Index(cockpit_knowledge::Query),
}

pub(super) struct OutcomeInput<'a> {
    pub(super) id: &'a str,
    pub(super) language: Option<&'a str>,
    pub(super) delivery: bool,
    pub(super) view: cockpit_repository::OutcomeRenderView,
    pub(super) display_timezone: Option<&'a str>,
    pub(super) progress: Result<Option<cockpit_agent::OutcomeDeliveryProgress>, String>,
}

pub(super) enum CoordinationInput<'a> {
    Inspect,
    Register(cockpit_protocol::WorktreeRegistration),
    Impact(cockpit_protocol::CoordinationEvent),
    Publish(&'a str, u64, &'a str),
    RequestPause(cockpit_protocol::CoordinationRequest),
    UnknownComposition(&'a str, &'a str, bool),
    Acknowledge(&'a str, cockpit_protocol::CoordinationRequestState),
    Resume(&'a str, u64),
    Recover(&'a str, &'a str, u64),
}

pub(super) enum ParallelInput<'a> {
    Inspect(&'a str),
    Acquire(&'a str),
    Release(&'a str, &'a str),
    List,
}

pub(super) enum PreflightSelector<'a> {
    Contract(&'a str),
    Recovery(&'a str),
}

pub(super) struct DecodedTool<'a> {
    pub(super) caller: Option<cockpit_protocol::TaskAuthorizationCaller>,
    pub(super) call: ToolCall<'a>,
}

pub(super) fn decode_tool_arguments(
    tool: ToolName,
    arguments: &Value,
) -> Result<DecodedTool<'_>, String> {
    let name = tool.name();
    let object = arguments
        .as_object()
        .ok_or_else(|| format!("invalid arguments for {name}: expected a JSON object"))?;
    if name == OBSERVE_TOOL {
        if object.len() == 1
            && let Some(iid) = object
                .get(OBSERVE_IID)
                .and_then(Value::as_u64)
                .and_then(std::num::NonZeroU64::new)
        {
            return Ok(DecodedTool {
                caller: None,
                call: ToolCall::GitlabMergeObserve(iid),
            });
        }
        return Err(format!(
            "invalid arguments for {name}: supply only {OBSERVE_IID} as a positive integer"
        ));
    }

    if let Some(key) = tool.input().first_unknown_field(object) {
        return Err(format!("invalid arguments for {name}: unknown field {key}"));
    }

    let caller = if task_caller_tool(name) {
        task_caller(arguments)?
    } else {
        None
    };
    match tool {
        ToolName::ProjectRuleSubmit => {
            if object.get("apply").and_then(Value::as_bool) != Some(true) {
                return Err("project_rule_submit requires explicit apply=true".into());
            }
            Ok(DecodedTool {
                caller: None,
                call: ToolCall::ProjectRuleSubmit(require_string(object, "workItemId", name)?),
            })
        }
        ToolName::WorkItemPublishBranch => {
            if object.get("apply").and_then(Value::as_bool) != Some(true) {
                return Err("work_item_publish_branch requires explicit apply=true".into());
            }
            Ok(DecodedTool {
                caller: None,
                call: ToolCall::WorkItemPublishBranch(require_string(object, "workItemId", name)?),
            })
        }
        ToolName::WorkItemGet | ToolName::WorkItemValidate => {
            let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
            Ok(DecodedTool {
                caller,
                call: (if tool == ToolName::WorkItemGet {
                    ToolCall::WorkItemGet
                } else {
                    ToolCall::WorkItemValidate
                })(id),
            })
        }
        ToolName::WorkItemOutcome => {
            use cockpit_interface::interface_description::{
                WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
                WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS,
                WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE, WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
                WORK_ITEM_OUTCOME_CANONICAL_VIEW, WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
            };
            let names = outcome_identity_names();
            let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
            let id = require_exactly_one_string(object, &refs, name)?;
            let specs =
                cockpit_interface::interface_description::work_item_outcome_interface_specs("mcp")
                    .expect("work-item outcome MCP specs");
            for spec in specs {
                if spec.canonical_name != WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID
                    && let Some(value) = object.get(&spec.name)
                {
                    validate_outcome_interface_parameter(&spec, value, name)?;
                }
            }
            let argument = |field| outcome_argument(arguments, field);
            let delivery = argument(WORK_ITEM_OUTCOME_CANONICAL_DELIVERY)
                .and_then(Value::as_bool)
                .unwrap_or_else(|| {
                    outcome_parameter_spec(WORK_ITEM_OUTCOME_CANONICAL_DELIVERY)
                        .default
                        .as_deref()
                        .is_some_and(|default| default == "true")
                });
            let view = argument(WORK_ITEM_OUTCOME_CANONICAL_VIEW)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| outcome_parameter_spec(WORK_ITEM_OUTCOME_CANONICAL_VIEW).default)
                .filter(|value| {
                    value
                        == cockpit_interface::interface_description::WorkItemOutcomeView::Full
                            .as_str()
                })
                .map_or(cockpit_repository::OutcomeRenderView::Summary, |_| {
                    cockpit_repository::OutcomeRenderView::Full
                });
            let payload = ToolCall::WorkItemOutcome(OutcomeInput {
                id,
                view,
                delivery,
                language: argument(WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE).and_then(Value::as_str),
                display_timezone: argument(WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE)
                    .and_then(Value::as_str),
                progress: if delivery {
                    argument(WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS)
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()
                        .map_err(|error| format!("invalid deliveryProgress: {error}"))
                } else {
                    Ok(None)
                },
            });
            Ok(DecodedTool {
                caller,
                call: payload,
            })
        }
        ToolName::WorkItemHostedHandoffRegister => Ok(DecodedTool {
            caller,
            call: ToolCall::WorkItemHostedHandoffRegister(require_string(
                object,
                "workItemId",
                name,
            )?),
        }),
        ToolName::WorkItemStart => Ok(DecodedTool {
            caller,
            call: ToolCall::WorkItemStart(WorkItemStartInput::decode(object)?),
        }),
        ToolName::WorkItemAmend => {
            let id = require_string(object, "workItemId", name)?;
            let request: cockpit_protocol::ContractAmendmentRequest =
                serde_json::from_value(object.get("request").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("invalid amendment request: {error}"))?;
            if request.schema_version != cockpit_protocol::CONTRACT_AMENDMENT_SCHEMA_VERSION
                || request.change_id.trim().is_empty()
                || request.reason.trim().is_empty()
                || request.changes.is_empty()
            {
                return Err(format!(
                    "invalid arguments for {name}: request requires the supported schema, non-empty changeId/reason, and at least one change"
                ));
            }
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAmend(id, request),
            })
        }
        ToolName::WorkItemAmendments => Ok(DecodedTool {
            caller,
            call: ToolCall::WorkItemAmendments(require_string(object, "workItemId", name)?),
        }),
        ToolName::WorkItemLegacyCloseoutSourcePlan
        | ToolName::WorkItemLegacyCloseoutSourceRecord => {
            let id = require_string(object, "workItemId", name)?;
            if let Some(source) = object.get("sourceRepo")
                && (!source.is_string()
                    || source
                        .as_str()
                        .is_none_or(|path| !Path::new(path).is_absolute()))
            {
                return Err("sourceRepo must be an absolute path".into());
            }
            let field = if name.ends_with("_plan") {
                "request"
            } else {
                "plan"
            };
            let payload = object
                .get(field)
                .cloned()
                .ok_or_else(|| format!("{field} is required"))?;
            if serde_json::to_vec(&payload)
                .map_err(|error| error.to_string())?
                .len()
                > 8 * 1024 * 1024
            {
                return Err("legacy_closeout_source:record_budget_exceeded".into());
            }
            let payload = if field == "request" {
                let request = serde_json::from_value(payload).map_err(|error| error.to_string())?;
                let source = object
                    .get("sourceRepo")
                    .and_then(Value::as_str)
                    .map(Path::new);
                ToolCall::WorkItemLegacyCloseoutSourcePlan(id, source, request)
            } else {
                ToolCall::WorkItemLegacyCloseoutSourceRecord(
                    id,
                    serde_json::from_value(payload).map_err(|error| error.to_string())?,
                )
            };
            Ok(DecodedTool {
                caller,
                call: payload,
            })
        }
        ToolName::WorkItemReopen => {
            let request = delegated_reopen::parse(arguments, caller)?;
            Ok(DecodedTool {
                caller: None,
                call: ToolCall::WorkItemReopen(request),
            })
        }
        ToolName::WorkItemSettleArchive => {
            let id = require_string(object, "workItemId", name)?;
            let binding = match (object.get("action"), object.get("settlementBindingDigest")) {
                (None, None) | (Some(Value::String(_)), None)
                    if object.get("action").is_none_or(|value| value == "plan") => None,
                (Some(Value::String(action)), Some(Value::String(value))) if action == "apply" => {
                    Some(ProtectedArchiveApply {
                        binding: value.parse::<cockpit_core::Digest>()
                            .map_err(|error| format!("invalid settlementBindingDigest: {error}"))?,
                        _enrollment: enrolled_mutation::ProtectedArchiveSettlementAdmission::admit(),
                    })
                }
                _ => return Err("archive settlement requires explicit action=apply and the exact plan digest together".into()),
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemSettleArchive(id, binding),
            })
        }
        ToolName::WorkItemOrdinaryCleanup => {
            let id = require_string(object, "workItemId", name)?;
            let binding = ordinary_cleanup_binding_argument(arguments)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemOrdinaryCleanup(id, binding),
            })
        }
        ToolName::WorkItemCloseoutRecoveryPlan | ToolName::WorkItemCloseoutRecover => {
            let id = require_string(object, "workItemId", name)?;
            let source = require_string(object, "sourceRepo", name)?;
            Ok(DecodedTool {
                caller,
                call: (if tool == ToolName::WorkItemCloseoutRecoveryPlan {
                    ToolCall::WorkItemCloseoutRecoveryPlan
                } else {
                    ToolCall::WorkItemCloseoutRecover
                })(id, source),
            })
        }
        ToolName::WorkItemEnvironmentDrift => {
            let mode = match object.get("action") {
                Some(Value::String(value)) if value == "check" => EnvironmentDriftMode::Check,
                Some(Value::String(value)) if value == "record" => EnvironmentDriftMode::Record(
                    super::enrolled_mutation::EnvironmentDriftRecord::admit(),
                ),
                Some(_) => {
                    return Err(format!(
                        "invalid arguments for {name}: action must be check or record"
                    ));
                }
                None => return Err(format!("invalid arguments for {name}: action is required")),
            };
            let id = require_string(object, "workItemId", name)?;
            let generation = require_positive_u64(object, "generation", name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemEnvironmentDrift {
                    mode,
                    id,
                    generation,
                },
            })
        }
        ToolName::WorkItemStatus => {
            let authorization = object
                .get("authorizationRequest")
                .cloned()
                .map(serde_json::from_value)
                .transpose()
                .map_err(|error| format!("invalid authorizationRequest: {error}"))?;
            let all = object.get("all").and_then(Value::as_bool) == Some(true);
            if authorization.is_some() && all {
                return Err(
                    "authorizationRequest requires one Work Item; all=true is incompatible".into(),
                );
            }
            if object.get("all").is_some_and(|value| !value.is_boolean()) {
                return Err(format!(
                    "invalid arguments for {name}: all must be a boolean"
                ));
            }
            let payload = if all {
                if object.contains_key("workItemId") || object.contains_key("id") {
                    return Err("invalid arguments for work_item_status: all=true cannot include a Work Item id".into());
                }
                ToolCall::WorkItemStatus(StatusInput::Index)
            } else {
                let identity = require_exactly_one_string(object, WI_ID_KEYS, name)?;
                ToolCall::WorkItemStatus(StatusInput::Item(identity, authorization))
            };
            Ok(DecodedTool {
                caller,
                call: payload,
            })
        }
        ToolName::Blockers | ToolName::SafeActions => Ok(DecodedTool {
            caller,
            call: (if tool == ToolName::Blockers {
                ToolCall::Blockers
            } else {
                ToolCall::SafeActions
            })(optional_string(object, "contract", name)?),
        }),
        ToolName::KnowledgeQuery => {
            let input = |key| optional_string(object, key, name);
            let topic = input("topic")?;
            let component = input("component")?;
            let state = input("state")?;
            let work_item_id = input("workItemId")?;
            let view = input("view")?;
            let context_work_item_id = input("contextWorkItemId")?;
            let query = if let Some(view) = view {
                if view != "experience" {
                    return Err("knowledge_query view must be experience".into());
                }
                if ["topic", "state", "component"]
                    .iter()
                    .any(|field| object.contains_key(*field))
                {
                    return Err(
                        "experience view supports only workItemId and contextWorkItemId".into(),
                    );
                }
                KnowledgeInput::Experience(cockpit_knowledge::experience::ArchiveExperienceQuery {
                    work_item_id: work_item_id.map(str::to_owned),
                    context_work_item_id: context_work_item_id.map(str::to_owned),
                    limit: cockpit_knowledge::experience::DEFAULT_EXPERIENCE_LIMIT,
                })
            } else {
                if context_work_item_id.is_some() {
                    return Err("contextWorkItemId requires experience view".into());
                }
                KnowledgeInput::Index(cockpit_knowledge::Query {
                    topic: topic.map(str::to_owned),
                    component: component.map(str::to_owned),
                    state: state.map(str::to_owned),
                    work_item_id: work_item_id.map(str::to_owned),
                })
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::KnowledgeQuery(query),
            })
        }
        ToolName::EvidenceGet => {
            let path = require_exactly_one_string(object, EVIDENCE_ADDRESS_KEYS, name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::EvidenceGet(path),
            })
        }
        ToolName::EvidenceBundlePlan => {
            let path = require_string(object, "input", name)?;
            let wi = optional_string(object, "workItemId", name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::EvidenceBundlePlan(path, wi),
            })
        }
        ToolName::DelegatedEvidenceList => Ok(DecodedTool {
            caller,
            call: ToolCall::DelegatedEvidenceList(require_string(object, "workItemId", name)?),
        }),
        ToolName::Preflight => {
            let selected = require_exactly_one_string(object, PREFLIGHT_SELECTOR_KEYS, name)?;
            let selector = if object.contains_key("workItemId") {
                PreflightSelector::Recovery(selected)
            } else {
                PreflightSelector::Contract(selected)
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::Preflight(selector),
            })
        }
        ToolName::WorkItemControls => {
            let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
            let raw = require_exactly_one_object_alias(object, CONTROLS_PAYLOAD_KEYS, name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemControls(id, raw),
            })
        }
        ToolName::WorkItemUsageImport => {
            let value = object.get("request").ok_or_else(|| {
                "invalid arguments for work_item_usage_import: request is required".to_owned()
            })?;
            let request: cockpit_protocol::UsageImportRequest =
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("invalid arguments for work_item_usage_import: {error}")
                })?;
            request.validate().map_err(|error| {
                format!("invalid arguments for work_item_usage_import: {error}")
            })?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemUsageImport(request),
            })
        }
        ToolName::WorkItemUsageRecord => {
            let value = object.get("request").ok_or_else(|| {
                "invalid arguments for work_item_usage_record: request is required".to_owned()
            })?;
            let request: cockpit_protocol::UsageRecordRequest =
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("invalid arguments for work_item_usage_record: {error}")
                })?;
            request.validate().map_err(|error| {
                format!("invalid arguments for work_item_usage_record: {error}")
            })?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemUsageRecord(request),
            })
        }
        ToolName::WorkItemMaterialCandidateFreeze => {
            let id = require_string(object, "workItemId", name)?;
            let payload =
                match (object.get("message"), object.get("apply")) {
                    (Some(Value::String(message)), None) if !message.trim().is_empty() => {
                        ToolCall::WorkItemMaterialCandidateFreeze(FreezeInput::Plan(id, message))
                    }
                    (None, Some(plan)) => {
                        ToolCall::WorkItemMaterialCandidateFreeze(FreezeInput::Apply(
                            id,
                            Box::new(serde_json::from_value(plan.clone()).map_err(|error| {
                                format!("invalid arguments for {name}: {error}")
                            })?),
                        ))
                    }
                    _ => {
                        return Err(format!(
                            "invalid arguments for {name}: select exactly one of message or apply"
                        ));
                    }
                };
            Ok(DecodedTool {
                caller,
                call: payload,
            })
        }
        ToolName::WorkItemMaterialCandidatePreserve | ToolName::WorkItemMaterialReviewPlan => {
            Ok(DecodedTool {
                caller,
                call: (if tool == ToolName::WorkItemMaterialCandidatePreserve {
                    ToolCall::WorkItemMaterialCandidatePreserve
                } else {
                    ToolCall::WorkItemMaterialReviewPlan
                })(require_string(object, "workItemId", name)?),
            })
        }
        ToolName::WorkItemAuthorizationManifestPlan => {
            let value = object
                .get("request")
                .ok_or_else(|| format!("invalid arguments for {name}: request is required"))?;
            let request: cockpit_protocol::TaskAuthorizationBatchRequest =
                serde_json::from_value(value.clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            request
                .validate()
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationManifestPlan(request),
            })
        }
        ToolName::WorkItemAuthorizationManifestReview => {
            let manifest: cockpit_protocol::TaskAuthorizationBatchManifest =
                serde_json::from_value(object["manifest"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            manifest
                .validate()
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            let review: cockpit_protocol::TaskAuthorizationBatchReview =
                serde_json::from_value(object["review"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            manifest
                .derive_child_grant_candidates(&review)
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationManifestReview(manifest, review),
            })
        }
        ToolName::WorkItemAuthorizationBatchStart => {
            let request: cockpit_protocol::TaskAuthorizationBatchStartRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchStart(request),
            })
        }
        ToolName::WorkItemAuthorizationBatchCheck => {
            let request: cockpit_protocol::TaskAuthorizationBatchCheckRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchCheck(request),
            })
        }
        ToolName::WorkItemAuthorizationBatchOutcome => {
            let request: cockpit_protocol::TaskAuthorizationBatchOutcomeRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchOutcome(request),
            })
        }
        ToolName::WorkItemAuthorizationBatchInspect => {
            let request: cockpit_protocol::TaskAuthorizationBatchInspectionRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchInspect(request),
            })
        }
        ToolName::WorkItemAuthorizationBatchTerminate => {
            let request: cockpit_protocol::TaskAuthorizationBatchTerminationRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchTerminate(request),
            })
        }
        ToolName::WorkItemAuthorizationBatchLedger => {
            require_string(object, "manifestDigest", name)?;
            let digest = serde_json::from_value(object["manifestDigest"].clone())
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            let id = require_string(object, "workItemId", name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemAuthorizationBatchLedger(id, digest),
            })
        }
        ToolName::WorkItemActivationRecoveryPlan => Ok(DecodedTool {
            caller,
            call: ToolCall::WorkItemActivationRecoveryPlan(require_string(
                object,
                "workItemId",
                name,
            )?),
        }),
        ToolName::WorkItemActivationRecoveryRecord => {
            let id = require_string(object, "workItemId", name)?;
            let decision = object
                .get("decision")
                .ok_or_else(|| format!("invalid arguments for {name}: decision is required"))?;
            let decision =
                serde_json::from_value::<cockpit_protocol::ActivationRecoveryRecordInput>(
                    decision.clone(),
                )
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemActivationRecoveryRecord(id, decision),
            })
        }
        ToolName::WorkItemMaterialReviewRecord => {
            let id = require_string(object, "workItemId", name)?;
            let decision = object.get("decision").ok_or_else(|| {
                "invalid arguments for work_item_material_review_record: decision is required"
                    .to_owned()
            })?;
            let decision = serde_json::from_value::<
                cockpit_protocol::MaterialInspectionReviewDecisionInput,
            >(decision.clone())
            .map_err(|error| {
                format!("invalid arguments for work_item_material_review_record: {error}")
            })?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemMaterialReviewRecord(id, decision),
            })
        }
        ToolName::AuditQuery => {
            let filters: cockpit_protocol::AuditQueryFilters =
                serde_json::from_value(Value::Object(object.clone()))
                    .map_err(|error| format!("invalid arguments for audit_query: {error}"))?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::AuditQuery(filters),
            })
        }
        ToolName::WorkItemRecover => {
            let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
            let raw = require_exactly_one_object_alias(object, RECOVERY_PAYLOAD_KEYS, name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemRecover(id, raw),
            })
        }
        ToolName::WorkItemRecoverSelectedLineage => {
            let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
            let raw = require_exactly_one_object_alias(object, RECOVERY_PAYLOAD_KEYS, name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemRecoverSelectedLineage(id, raw),
            })
        }
        ToolName::Verify => Ok(DecodedTool {
            caller,
            call: ToolCall::Verify(decode_verify(object)?),
        }),
        ToolName::WorkItemParallel => {
            let action = match object.get("action") {
                None => "inspect",
                Some(Value::String(value)) => value.as_str(),
                Some(_) => {
                    return Err(
                        "invalid arguments for work_item_parallel: action must be a string".into(),
                    );
                }
            };
            if !matches!(action, "inspect" | "acquire" | "release" | "list") {
                return Err(
                    "invalid arguments for work_item_parallel: action must be inspect, acquire, release, or list"
                        .into(),
                );
            }
            if caller.is_some() && action != "acquire" {
                return Err("invalid arguments for work_item_parallel: taskCaller is only valid for acquire".into());
            }
            let input = match action {
                "inspect" | "acquire" => {
                    let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
                    if object.contains_key("leaseId") {
                        return Err(
                            "invalid arguments for work_item_parallel: leaseId is only valid for release"
                                .into(),
                        );
                    }
                    if action == "inspect" {
                        ParallelInput::Inspect(id)
                    } else {
                        ParallelInput::Acquire(id)
                    }
                }
                "release" => {
                    let id = require_exactly_one_string(object, WI_ID_KEYS, name)?;
                    ParallelInput::Release(id, require_string(object, "leaseId", name)?)
                }
                "list" => {
                    if object.keys().any(|key| key != "action") {
                        return Err(
                            "invalid arguments for work_item_parallel: list accepts only action"
                                .into(),
                        );
                    }
                    ParallelInput::List
                }
                _ => unreachable!(),
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemParallel(input),
            })
        }
        ToolName::WorkItemCoordination => {
            if object.get("action").is_some_and(|value| !value.is_string()) {
                return Err(
                    "invalid arguments for work_item_coordination: action must be a string".into(),
                );
            }
            let action = object
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("inspect");
            if !cockpit_interface::interface_description::work_item_coordination_action_values()
                .contains(&action)
            {
                return Err(format!(
                    "invalid arguments for work_item_coordination: unsupported action {action}"
                ));
            }
            let action_required = object.contains_key("action");
            let matches_variant =
                cockpit_interface::interface_description::work_item_coordination_action_specs()
                    .iter()
                    .filter(|spec| spec.action == action && spec.action_required == action_required)
                    .any(|spec| {
                        object.keys().all(|key| {
                            key == "action" || spec.allowed_parameters.contains(&key.as_str())
                        }) && spec
                            .required_parameters
                            .iter()
                            .all(|parameter| object.contains_key(*parameter))
                    });
            if !matches_variant {
                return Err(format!(
                    "invalid arguments for work_item_coordination action {action}: fields do not match its identity contract"
                ));
            }
            let parsed = match action {
                "inspect" => CoordinationInput::Inspect,
                "register" => {
                    require_object(object, "registration", name)?;
                    CoordinationInput::Register(
                        serde_json::from_value(object["registration"].clone())
                            .map_err(|error| format!("invalid registration: {error}"))?,
                    )
                }
                "report-impact" => {
                    require_object(object, "event", name)?;
                    CoordinationInput::Impact(
                        serde_json::from_value(object["event"].clone())
                            .map_err(|error| format!("invalid impact event: {error}"))?,
                    )
                }
                "publish-outcome" => {
                    let (work_item_id, generation) = if object.contains_key("providerWorkItemId") {
                        ("providerWorkItemId", "providerGeneration")
                    } else {
                        ("workItemId", "generation")
                    };
                    CoordinationInput::Publish(
                        require_string(object, work_item_id, name)?,
                        require_positive_u64(object, generation, name)?,
                        require_string(object, "outcomeId", name)?,
                    )
                }
                "request-pause" => {
                    require_object(object, "request", name)?;
                    CoordinationInput::RequestPause(
                        serde_json::from_value(object["request"].clone())
                            .map_err(|error| format!("invalid coordination request: {error}"))?,
                    )
                }
                "pause-unknown-composition" | "track-unknown-composition" => {
                    CoordinationInput::UnknownComposition(
                        require_string(object, "workItemId", name)?,
                        require_string(object, "attemptId", name)?,
                        action == "pause-unknown-composition",
                    )
                }
                "acknowledge" => {
                    let request = require_string(object, "requestId", name)?;
                    let state = require_string(object, "state", name)?;
                    CoordinationInput::Acknowledge(
                        request,
                        serde_json::from_value(Value::String(state.into())).map_err(|error| {
                            format!("invalid coordination request state: {error}")
                        })?,
                    )
                }
                "resume" => CoordinationInput::Resume(
                    require_string(object, "workItemId", name)?,
                    require_positive_u64(object, "generation", name)?,
                ),
                "recover" => CoordinationInput::Recover(
                    require_string(object, "eventId", name)?,
                    require_string(object, "consumerWorkItemId", name)?,
                    require_positive_u64(object, "consumerGeneration", name)?,
                ),
                _ => unreachable!(),
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemCoordination(parsed),
            })
        }
        ToolName::WorkItemComposition => {
            let id = require_string(object, "workItemId", name)?;
            let generation = require_positive_u64(object, "generation", name)?;
            require_object(object, "input", name)?;
            let retry = optional_string(object, "retryAttempt", name)?;
            Ok(DecodedTool {
                caller,
                call: ToolCall::WorkItemComposition {
                    id,
                    generation,
                    input: serde_json::from_value(object["input"].clone())
                        .map_err(|error| format!("invalid composition input: {error}")),
                    retry,
                },
            })
        }
        ToolName::CapabilityShow => {
            if let Some(document) = object.get("document") {
                if object.len() != 1 {
                    return Err(
                        "invalid arguments for capability_show: pass document alone".to_owned()
                    );
                }
                let spec =
                    cockpit_interface::interface_description::capability_show_parameter_spec(
                        "document",
                    )
                    .expect("capability_show document spec");
                let document = document
                    .as_str()
                    .filter(|value| spec.enum_values.contains(value))
                    .ok_or_else(|| {
                        "invalid arguments for capability_show: unsupported document".to_owned()
                    })?;
                return Ok(DecodedTool {
                    caller,
                    call: ToolCall::CapabilityDocument(document),
                });
            }
            let surface = if let Some(surface) = object.get("surface") {
                let surface = surface.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: surface must be a string".to_owned()
                })?;
                let spec =
                    cockpit_interface::interface_description::capability_show_parameter_spec(
                        "surface",
                    )
                    .expect("capability_show surface spec");
                if !spec.enum_values.contains(&surface) {
                    return Err(format!(
                        "invalid arguments for capability_show: unsupported surface {surface}"
                    ));
                }
                Some(surface)
            } else {
                None
            };
            let format = if let Some(format) = object.get("format") {
                let format = format.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: format must be a string".to_owned()
                })?;
                if !cockpit_interface::interface_description::capability_show_format_is_valid(
                    format,
                ) {
                    return Err(format!(
                        "invalid arguments for capability_show: format must be one of {}",
                        cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_VALUES
                            .join(", ")
                    ));
                }
                format
            } else {
                cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_FORMAT
            };
            let language = if let Some(language) = object.get("language") {
                let language = language.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: language must be a string".to_owned()
                })?;
                if !cockpit_interface::interface_description::capability_show_language_is_valid(
                    language,
                ) {
                    return Err(format!(
                        "invalid arguments for capability_show: language must be one of {}",
                        cockpit_interface::interface_description::CAPABILITY_SHOW_LANGUAGE_VALUES
                            .join(", ")
                    ));
                }
                language
            } else {
                cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_LANGUAGE
            };
            Ok(DecodedTool {
                caller,
                call: ToolCall::CapabilityShow {
                    surface,
                    format,
                    language,
                },
            })
        }
        ToolName::Status | ToolName::WorkItemList | ToolName::RepositoryObserve => {
            Ok(DecodedTool {
                call: match tool {
                    ToolName::Status => ToolCall::Status,
                    ToolName::WorkItemList => ToolCall::WorkItemList,
                    ToolName::RepositoryObserve => ToolCall::RepositoryObserve,
                    _ => unreachable!(),
                },
                caller,
            })
        }
        ToolName::GitlabMergeObserve => unreachable!("decoded in its explicit diagnostic path"),
    }
}

fn require_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<&'a str, String> {
    match object.get(field) {
        Some(Value::String(value)) if !value.is_empty() => Ok(value),
        Some(_) => Err(format!(
            "invalid arguments for {tool}: {field} must be a non-empty string"
        )),
        None => Err(format!("invalid arguments for {tool}: {field} is required")),
    }
}

fn require_object(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<(), String> {
    match object.get(field) {
        Some(Value::Object(_)) => Ok(()),
        Some(_) => Err(format!(
            "invalid arguments for {tool}: {field} must be an object"
        )),
        None => Err(format!("invalid arguments for {tool}: {field} is required")),
    }
}

fn require_positive_u64(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<u64, String> {
    match object.get(field).and_then(Value::as_u64) {
        Some(value) if value > 0 => Ok(value),
        Some(_) | None => Err(format!(
            "invalid arguments for {tool}: {field} must be a positive integer"
        )),
    }
}

fn optional_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<Option<&'a str>, String> {
    if let Some(value) = object.get(field)
        && (!value.is_string() || value.as_str().is_some_and(str::is_empty))
    {
        return Err(format!(
            "invalid arguments for {tool}: {field} must be a non-empty string"
        ));
    }
    Ok(object.get(field).and_then(Value::as_str))
}

fn require_exactly_one_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    fields: &[&str],
    tool: &str,
) -> Result<&'a str, String> {
    let present = fields
        .iter()
        .filter(|field| object.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if present.len() != 1 {
        return Err(format!(
            "invalid arguments for {tool}: exactly one of {} is required",
            fields.join(", ")
        ));
    }
    require_string(object, present[0], tool)
}

fn require_exactly_one_object_alias<'a>(
    object: &'a serde_json::Map<String, Value>,
    fields: &[&str],
    tool: &str,
) -> Result<&'a Value, String> {
    let present = fields
        .iter()
        .filter(|field| object.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if present.len() != 1 {
        return Err(format!(
            "invalid arguments for {tool}: exactly one of {} is required",
            fields.join(", ")
        ));
    }
    if !object[present[0]].is_object() {
        return Err(format!(
            "invalid arguments for {tool}: {} must be a JSON object",
            present[0]
        ));
    }
    Ok(&object[present[0]])
}

pub(super) struct ProtectedArchiveApply {
    pub(super) binding: cockpit_core::Digest,
    _enrollment: enrolled_mutation::ProtectedArchiveSettlementAdmission,
}

pub(super) enum VerifyInput<'a> {
    RecordExisting {
        work_item_id: &'a str,
        attempt_id: cockpit_core::Digest,
        _enrollment: enrolled_mutation::RetainedVerificationRecordAdmission,
    },
    Declared {
        work_item_id: &'a str,
        node_id: &'a str,
    },
    Command {
        work_item_id: Option<&'a str>,
        program: Option<&'a str>,
        args: Vec<String>,
        plan_only: bool,
        timeout_seconds: Option<u64>,
    },
}

fn decode_verify(object: &serde_json::Map<String, Value>) -> Result<VerifyInput<'_>, String> {
    if let Some(attempt) = object.get("recordExistingAttempt") {
        if super::VERIFY_RECORD_EXCLUSIVE
            .iter()
            .any(|field| object.contains_key(*field))
        {
            return Err("invalid arguments for verify: recordExistingAttempt is exclusive with verification execution and planning fields".into());
        }
        let work_item_id = object
            .get("workItemId")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or("invalid arguments for verify: recordExistingAttempt requires workItemId")?;
        let attempt_id = attempt.as_str().and_then(|digest| digest.parse().ok())
            .ok_or("invalid arguments for verify: recordExistingAttempt requires an exact SHA-256 attempt digest")?;
        return Ok(VerifyInput::RecordExisting {
            work_item_id,
            attempt_id,
            _enrollment: enrolled_mutation::RetainedVerificationRecordAdmission::admit(),
        });
    }
    if let Some((work_item_id, node_id)) = declared_verify_selector(object)? {
        return Ok(VerifyInput::Declared {
            work_item_id,
            node_id,
        });
    }
    let text = |name| {
        object
            .get(name)
            .map(|value| {
                value
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        format!("invalid arguments for verify: {name} must be a non-empty string")
                    })
            })
            .transpose()
    };
    let work_item_id = text("workItemId")?;
    let program = text("command")?;
    let args = object
        .get("args")
        .map(|value| {
            value
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
                .ok_or("invalid arguments for verify: args must be an array of strings")
        })
        .transpose()?
        .unwrap_or_default();
    let plan_only = object
        .get("planOnly")
        .map(|value| {
            value
                .as_bool()
                .ok_or("invalid arguments for verify: planOnly must be a boolean")
        })
        .transpose()?
        .unwrap_or(false);
    let timeout_seconds = object.get("timeoutSeconds").map(|value| {
        let seconds = value.as_u64().ok_or("invalid arguments for verify: timeoutSeconds must be a positive integer")?;
        if seconds == 0 || seconds > cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS {
            return Err(format!("invalid arguments for verify: timeoutSeconds must be in the finite range 1..={}s",
                cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS));
        }
        Ok(seconds)
    }).transpose()?;
    Ok(VerifyInput::Command {
        work_item_id,
        program,
        args,
        plan_only,
        timeout_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn successful_inputs_select_the_published_typed_effect_without_running_it() {
        let id = "WI-SYNTHETIC";
        let digest = format!("sha256:{}", "a".repeat(64));
        let caller = json!({"schemaVersion":1,"actor":"fixture","authoritySource":"fixture","assurance":"self_declared"});
        let budget = json!({"startQuota":1});
        let expires = "2099-01-01T00:00:00Z";
        let member = serde_json::from_value(json!({
            "workItemId":id,"contractDigest":digest,"snapshotDigest":digest,"scopeDigest":digest,
            "parentGrantId":digest,"actor":"agent:fixture","authoritySource":"synthetic-wire-only",
            "expiresAt":expires,"actions":["checkpoint"],"budget":budget
        }))
        .unwrap();
        let manifest =
            cockpit_protocol::TaskAuthorizationBatchManifest::new(digest.clone(), vec![member])
                .unwrap();
        let synthetic_review = json!({
            "schemaVersion":1,"repositoryId":digest,"manifestDigest":manifest.manifest_digest,
            "decision":"confirm_review","reviewerActor":"human:synthetic-wire-fixture",
            "authoritySource":"synthetic-wire-only","recordedAt":"2026-12-09T00:00:00Z",
            "reason":"syntax fixture never sent to native effects"
        });
        let cases = [
            (ToolName::Status, json!({})),
            (ToolName::RepositoryObserve, json!({})),
            (
                ToolName::ProjectRuleSubmit,
                json!({"workItemId":"WI-RULE","apply":true}),
            ),
            (
                ToolName::WorkItemPublishBranch,
                json!({"workItemId":id,"apply":true}),
            ),
            (ToolName::WorkItemList, json!({})),
            (ToolName::GitlabMergeObserve, json!({(OBSERVE_IID):7})),
            (
                ToolName::CapabilityShow,
                json!({"surface":cockpit_interface::WORK_ITEM_OUTCOME_SURFACE,"format":"markdown","language":"ja"}),
            ),
            (
                ToolName::WorkItemStart,
                json!({"workItemId":id,"intent":"fixture","goal":"fixture","scope":["README.md"]}),
            ),
            (ToolName::WorkItemGet, json!({"id":id})),
            (ToolName::WorkItemValidate, json!({"workItemId":id})),
            (ToolName::WorkItemStatus, json!({"all":true})),
            (
                ToolName::WorkItemStatus,
                json!({"id":id,"authorizationRequest":{"schemaVersion":1,"caller":caller,"action":"run_verification"}}),
            ),
            (
                ToolName::WorkItemOutcome,
                json!({"workItemId":id,"language":"zh"}),
            ),
            (ToolName::WorkItemControls, json!({"id":id,"input":{}})),
            (
                ToolName::WorkItemRecover,
                json!({"workItemId":id,"receipt":{}}),
            ),
            (
                ToolName::WorkItemRecoverSelectedLineage,
                json!({"id":id,"input":{}}),
            ),
            (ToolName::WorkItemSettleArchive, json!({"workItemId":id})),
            (
                ToolName::WorkItemOrdinaryCleanup,
                json!({"workItemId":id,"applyBinding":digest}),
            ),
            (
                ToolName::WorkItemMaterialCandidateFreeze,
                json!({"workItemId":id,"message":"fixture"}),
            ),
            (
                ToolName::WorkItemMaterialCandidatePreserve,
                json!({"workItemId":id}),
            ),
            (
                ToolName::WorkItemMaterialReviewPlan,
                json!({"workItemId":id}),
            ),
            (
                ToolName::WorkItemActivationRecoveryPlan,
                json!({"workItemId":id}),
            ),
            (
                ToolName::WorkItemAmend,
                json!({"workItemId":id,"request":{"schemaVersion":1,"changeId":"fixture","expectedContractDigest":digest,"reason":"fixture","changes":[{"path":"/goal","operation":"set","value":"fixture"}]}}),
            ),
            (ToolName::WorkItemAmendments, json!({"workItemId":id})),
            (
                ToolName::WorkItemCloseoutRecoveryPlan,
                json!({"workItemId":id,"sourceRepo":"/synthetic"}),
            ),
            (
                ToolName::WorkItemCloseoutRecover,
                json!({"workItemId":id,"sourceRepo":"/synthetic"}),
            ),
            (ToolName::Preflight, json!({"contract":"fixture.json"})),
            (ToolName::Preflight, json!({"workItemId":id})),
            (ToolName::Blockers, json!({"contract":"fixture.json"})),
            (ToolName::SafeActions, json!({})),
            (
                ToolName::EvidenceGet,
                json!({"evidencePath":"fixture.json"}),
            ),
            (
                ToolName::EvidenceBundlePlan,
                json!({"input":"fixture.json"}),
            ),
            (ToolName::DelegatedEvidenceList, json!({"workItemId":id})),
            (
                ToolName::WorkItemAuthorizationBatchStart,
                json!({"request":{"schemaVersion":1,"manifestDigest":digest,"workItemId":id,"operationId":"fixture","action":"checkpoint","caller":caller}}),
            ),
            (
                ToolName::WorkItemAuthorizationBatchLedger,
                json!({"manifestDigest":digest,"workItemId":id}),
            ),
            (
                ToolName::WorkItemHostedHandoffRegister,
                json!({"workItemId":id}),
            ),
            (
                ToolName::WorkItemUsageImport,
                json!({"request":{
                    "schemaVersion":1,"repositoryId":digest,"workItemId":id,
                    "sourceFormat":cockpit_protocol::usage::USAGE_IMPORT_SOURCE_FORMAT,"sourceRef":"fixture.json",
                    "sourceDigest":digest,"role":"fixture","phase":"fixture"
                }}),
            ),
            (
                ToolName::WorkItemUsageRecord,
                json!({"request":{
                    "schemaVersion":1,"repositoryId":digest,"workItemId":id,
                    "sourceEventId":"fixture","sourceKind":"agent-estimate","unit":"turn",
                    "evidenceRef":"fixture.json","evidenceDigest":digest,"role":"fixture","phase":"fixture"
                }}),
            ),
            (
                ToolName::WorkItemLegacyCloseoutSourcePlan,
                json!({"workItemId":id,"request":{
                    "schemaVersion":1,"operation":"register"
                }}),
            ),
            (
                ToolName::WorkItemReopen,
                json!({"action":"prepare","workItemId":id,"taskCaller":caller,"targetIntent":{
                    "schemaVersion":1,"kind":"delegated_reopen_target","workItemId":id,"repositoryId":digest,
                    "archiveHead":"a".repeat(40),"delegatedActor":"fixture",
                    "target":{"provider":"gitlab","repository":"fixture/source","baseBranch":"develop"},
                    "providerOrigin":"https://example.invalid","providerRepositoryId":"fixture",
                    "ciSelector":"fixture","releaseTag":"v0.0.0","delegationDigest":digest
                }}),
            ),
            (
                ToolName::WorkItemAuthorizationManifestPlan,
                json!({"request":{
                    "schemaVersion":1,"repositoryId":digest,"members":[{"workItemId":id,"actions":["checkpoint"],"expiresAt":expires,"budget":budget}]
                }}),
            ),
            (
                ToolName::WorkItemAuthorizationManifestReview,
                json!({"manifest":manifest,"review":synthetic_review}),
            ),
            (
                ToolName::WorkItemAuthorizationBatchCheck,
                json!({"request":{
                    "schemaVersion":1,"manifestDigest":digest,"workItemId":id,"operationId":"fixture","checkId":"fixture-check","caller":caller
                }}),
            ),
            (
                ToolName::WorkItemAuthorizationBatchOutcome,
                json!({"request":{
                    "schemaVersion":1,"manifestDigest":digest,"workItemId":id,"operationId":"fixture","checkId":"fixture-check",
                    "attempt":1,"outcome":"unknown","evidenceRef":"synthetic.json","evidenceDigest":digest,"reason":"syntax only","caller":caller
                }}),
            ),
            (
                ToolName::WorkItemAuthorizationBatchInspect,
                json!({"request":{
                    "schemaVersion":1,"manifestDigest":digest,"workItemId":id,"operationId":"fixture","checkId":"fixture-check",
                    "attempt":1,"inspectedOutcome":"not_started","evidenceRef":"synthetic.json","evidenceDigest":digest,"reason":"syntax only","caller":caller
                }}),
            ),
            (
                ToolName::WorkItemAuthorizationBatchTerminate,
                json!({"request":{
                    "schemaVersion":1,"manifestDigest":digest,"workItemId":id,"decision":"withdrawn","reason":"syntax only","caller":caller
                }}),
            ),
            (
                ToolName::WorkItemMaterialReviewRecord,
                json!({"workItemId":id,"decision":{
                    "schemaVersion":1,"decision":"accept_permitted_unknowns","requestDigest":digest,
                    "reviewerActor":"human:synthetic-wire-fixture","authoritySource":"synthetic-wire-only","assurance":"self_declared",
                    "evidenceRefs":[{"path":"synthetic.json","digest":digest}],"rationale":"syntax only","residualRisk":"unknown"
                }}),
            ),
            (
                ToolName::WorkItemActivationRecoveryRecord,
                json!({"workItemId":id,"decision":{
                    "schemaVersion":1,"decisionId":"fixture","response":"synthetic","requestDigest":digest,
                    "humanActor":"human:synthetic-wire-fixture","recorderActor":"fixture","assurance":"self_declared",
                    "authoritySourcePath":"synthetic.json","authoritySourceDigest":digest,"respondedAt":"2026-12-09T00:00:00Z","reason":"syntax only"
                }}),
            ),
            (
                ToolName::WorkItemLegacyCloseoutSourceRecord,
                json!({"workItemId":id,"plan":{
                    "schemaVersion":1,"kind":"legacy_closeout_source_plan","state":"prepared","operation":"register",
                    "repositoryId":digest,"workItemId":id,"destinationRoot":"/synthetic",
                    "destinationBinding":{"rootIdentity":[1,2],"gitCommonDirectory":"/synthetic/.git","gitCommonDirectoryIdentity":[3,4]},
                    "sourceBinding":null,"registrationBytes":"fixture","requirementBytes":"fixture",
                    "registrationRawDigest":digest,"requirementRawDigest":digest,"observationDigest":digest,"planDigest":digest
                }}),
            ),
            (ToolName::AuditQuery, json!({})),
            (
                ToolName::KnowledgeQuery,
                json!({"view":"experience","workItemId":id}),
            ),
            (ToolName::KnowledgeQuery, json!({"topic":"fixture"})),
            (
                ToolName::Verify,
                json!({"workItemId":id,"nodeId":"fixture","planOnly":true}),
            ),
            (ToolName::Verify, json!({"command":"true","args":[]})),
            (ToolName::WorkItemParallel, json!({"id":id})),
            (
                ToolName::WorkItemParallel,
                json!({"action":"release","workItemId":id,"leaseId":"fixture"}),
            ),
            (ToolName::WorkItemCoordination, json!({})),
            (
                ToolName::WorkItemCoordination,
                json!({"action":"resume","workItemId":id,"generation":7}),
            ),
            (
                ToolName::WorkItemComposition,
                json!({"workItemId":id,"generation":7,"input":{}}),
            ),
            (
                ToolName::WorkItemEnvironmentDrift,
                json!({"action":"check","workItemId":id,"generation":7}),
            ),
        ];
        let mut covered = std::collections::BTreeSet::new();
        for (tool, input) in cases {
            let decoded = decode_tool_arguments(tool, &input)
                .unwrap_or_else(|error| panic!("{}: {error}", tool.name()));
            assert_eq!(decoded.call.tool(), tool);
            covered.insert(tool.name());
        }
        assert_eq!(
            covered,
            ToolName::ALL.iter().map(|tool| tool.name()).collect()
        );
    }

    #[test]
    fn deferred_protocol_errors_keep_their_native_priority() {
        let id = "WI-SYNTHETIC";
        let start = json!({"workItemId":id,"intent":"fixture","goal":"fixture","scope":["README.md"],"taskAuthorization":{}});
        let ToolCall::WorkItemStart(start) = decode_tool_arguments(ToolName::WorkItemStart, &start)
            .unwrap()
            .call
        else {
            panic!("start")
        };
        assert!(start.prepare);
        assert_eq!(start.authority, "missing");
        assert!(
            start
                .task_authorization
                .unwrap_err()
                .starts_with("invalid taskAuthorization:")
        );
        let composition = json!({"workItemId":id,"generation":7,"input":{}});
        let ToolCall::WorkItemComposition { input, .. } =
            decode_tool_arguments(ToolName::WorkItemComposition, &composition)
                .unwrap()
                .call
        else {
            panic!("composition")
        };
        assert!(input.unwrap_err().starts_with("invalid composition input:"));
        let read = json!({"workItemId":id,"deliveryProgress":{}});
        let ToolCall::WorkItemOutcome(outcome) =
            decode_tool_arguments(ToolName::WorkItemOutcome, &read)
                .unwrap()
                .call
        else {
            panic!("outcome")
        };
        assert!(outcome.progress.unwrap().is_none());
        let deliver = json!({"workItemId":id,"delivery":true,"deliveryProgress":{}});
        let ToolCall::WorkItemOutcome(outcome) =
            decode_tool_arguments(ToolName::WorkItemOutcome, &deliver)
                .unwrap()
                .call
        else {
            panic!("outcome")
        };
        assert!(
            outcome
                .progress
                .unwrap_err()
                .starts_with("invalid deliveryProgress:")
        );
    }
}
