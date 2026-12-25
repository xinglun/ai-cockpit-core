#[path = "composition_egress_rule.rs"]
mod rule;

use crate::{CoordinationStore, coordination_mutation_response};
use cockpit_verification::{CompositionAttempt, CompositionExecutionOutcome};
use rule::composition_invocation_state;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CompositionInvocationState {
    BlockedBeforeExecution,
    Passed,
    ExecutionPassedCleanupPending,
    ExecutionFailed,
    ExecutionUnknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CompositionBlockReason {
    RequiredChecksEmpty,
    UnsafeDeferredCleanupRetry,
    InvalidCompositionCommandGraph,
    PreconditionFailed,
    UnboundRuntimeEnvironmentOverride,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompositionInvocationStatus<'a> {
    state: CompositionInvocationState,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<CompositionBlockReason>,
    attempt_id: &'a str,
    work_item_id: &'a str,
    automatic_retry: bool,
    next_action: &'static str,
    outcome_cli_command: &'static str,
    outcome_mcp_tool: &'static str,
}

fn pre_execution_refusal(attempt: &CompositionAttempt) -> Option<CompositionBlockReason> {
    if attempt.schema_version != cockpit_verification::composition::COMPOSITION_SCHEMA_VERSION
        || attempt.execution_outcome != CompositionExecutionOutcome::Failed
        || !attempt.execution_evidence_complete
        || attempt.passed
        || attempt.processes_spawned != 0
        || !attempt.execution_records.is_empty()
        || attempt.active_execution_node.is_some()
        || attempt.active_process_group_id.is_some()
        || attempt.active_process_group_identity.is_some()
        || attempt.owner_termination_signal.is_some()
        || attempt.owned_tree_termination_unknown
    {
        return None;
    }
    use CompositionBlockReason::*;
    match attempt.failure.as_deref() {
        Some("required_checks_empty") => Some(RequiredChecksEmpty),
        Some("invalid_composition_command_graph") => Some(InvalidCompositionCommandGraph),
        Some("unbound_runtime_environment_override") => Some(UnboundRuntimeEnvironmentOverride),
        Some(reason) if reason.starts_with("precondition_failed:") => Some(PreconditionFailed),
        Some(reason) if reason.starts_with("unsafe_deferred_cleanup_retry:") => {
            Some(UnsafeDeferredCleanupRetry)
        }
        _ => None,
    }
}

pub fn composition_mutation_response(
    store: &CoordinationStore,
    attempt: &CompositionAttempt,
    work_item_id: &str,
) -> Result<Value, serde_json::Error> {
    let reason = pre_execution_refusal(attempt);
    let full_pass = attempt.is_coherent_successful_terminal();
    let pass_evidence = attempt.has_verified_execution_success();
    let known_failure = attempt.execution_outcome == CompositionExecutionOutcome::Failed
        && attempt.execution_evidence_complete;
    let state =
        composition_invocation_state!(reason.is_some(), full_pass, pass_evidence, known_failure);
    let status = CompositionInvocationStatus {
        state,
        reason,
        attempt_id: &attempt.attempt_id,
        work_item_id,
        automatic_retry: false,
        next_action: "inspect_work_item_outcome",
        outcome_cli_command: "work-item outcome",
        outcome_mcp_tool: "work_item_outcome",
    };
    let mut response = coordination_mutation_response(store, attempt)?;
    response["invocationStatus"] = serde_json::to_value(status)?;
    Ok(response)
}

const INSPECT_OWNING_OUTCOME: &str = "inspect_owning_work_item_outcome";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompositionCustodyHandoff {
    owning_work_item_id: String,
    owning_attempt_id: String,
    disposition: CompositionCustodyDisposition,
    next_action: &'static str,
    human_action_required: bool,
    approval_required: bool,
    automatic_retry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CompositionCustodyDisposition {
    WaitForOwner,
    ReviewOwnerEvidence,
}

impl CompositionCustodyHandoff {
    pub(crate) fn new(owner: &str, attempt: &str, human_action_required: bool) -> Self {
        Self {
            owning_work_item_id: owner.into(),
            owning_attempt_id: attempt.into(),
            disposition: if human_action_required {
                CompositionCustodyDisposition::ReviewOwnerEvidence
            } else {
                CompositionCustodyDisposition::WaitForOwner
            },
            next_action: INSPECT_OWNING_OUTCOME,
            human_action_required,
            approval_required: false,
            automatic_retry: false,
        }
    }
}

pub fn composition_scope_conflict_response(
    error: &crate::CollaborationExecutionError,
    work_item_id: &str,
) -> Option<Value> {
    let crate::CollaborationExecutionError::Coordination(
        crate::CoordinationError::CompositionScopeConflict {
            subject,
            owning_work_item_id,
            owning_attempt_id,
            owning_worktree,
            human_action_required,
            deferred_retry_refusal,
        },
    ) = error
    else {
        return None;
    };
    let (en, ja, zh) = if *human_action_required {
        (
            "The occupying run could not be confirmed stopped. Review its Outcome and follow its authorized recovery options. Do not retry automatically.",
            "占有側の実行停止を確認できません。占有側の Outcome を確認し、許可された復旧手順に従ってください。自動再試行はしないでください。",
            "无法确认占用方已经停止。查看占用方的 Outcome，按其中允许的恢复选项处理。不要自动重试。",
        )
    } else {
        (
            "This request did not start. No handoff is needed now. Check the occupying Work Item Outcome after it finishes. Do not retry automatically.",
            "この要求は開始していません。今は引き継ぎ不要です。占有側の完了後に、その WI の Outcome を確認してください。自動再試行はしないでください。",
            "本次请求未启动，现在不用接手。等占用方结束后，查看它的 Outcome。不要自动重试。",
        )
    };
    let mut response = serde_json::json!({
        "invocationStatus": {
            "state": "blocked_before_execution",
            "signal": "red",
            "reason": "composition_scope_conflict",
            "workItemId": work_item_id,
            "owningWorkItemId": owning_work_item_id,
            "owningAttemptId": owning_attempt_id,
            "subject": subject,
            "humanActionRequired": human_action_required,
            "automaticRetry": false,
            "nextAction": INSPECT_OWNING_OUTCOME,
            "custodyHandoff": CompositionCustodyHandoff::new(
                owning_work_item_id, owning_attempt_id, *human_action_required
            ),
            "outcomeCliArgs": ["work-item", "outcome", "--repo", owning_worktree, "--id", owning_work_item_id, "--json"],
            "outcomeMcpTool": "work_item_outcome",
            "outcomeMcpRepo": owning_worktree,
            "outcomeMcpArguments": {"workItemId": owning_work_item_id},
            "guidance": {"en": en, "ja": ja, "zh": zh}
        }
    });
    if let Some(refusal) = deferred_retry_refusal {
        response["invocationStatus"]["deferredRetryReason"] = serde_json::json!(refusal.code());
    }
    Some(response)
}

pub fn composition_invocation_refused(response: &Value) -> bool {
    response
        .pointer("/invocationStatus/state")
        .cloned()
        .and_then(|value| serde_json::from_value::<CompositionInvocationState>(value).ok())
        == Some(CompositionInvocationState::BlockedBeforeExecution)
}

#[cfg(test)]
#[path = "composition_egress_tests.rs"]
mod tests;
