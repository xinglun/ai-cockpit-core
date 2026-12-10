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
