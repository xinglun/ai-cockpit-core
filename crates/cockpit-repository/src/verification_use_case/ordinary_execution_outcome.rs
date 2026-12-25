use super::ordinary_route_metadata_rule::ordinary_receipt_route_metadata_exact;
#[path = "ordinary_execution_outcome_rule.rs"]
mod rule;
use rule::ordinary_receipt_core_exact;

use super::{
    DeclaredVerificationHandoffError, DeclaredVerificationHandoffInput,
    FrozenDeclaredVerificationPlan, VerificationCommandExecutionInput,
    execute_verification_command, record_declared_verification_handoff, state,
};
use crate::{
    LocalNodeCandidate, LocalVerificationRunIdentity, ObserverError, RepositoryVerificationRequest,
    RepositoryVerificationRun, VerificationRunCheckpoint,
    reuse_frozen_local_node_in_run_with_task_authorization,
};
use cockpit_git::RepositorySnapshot;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use cockpit_verification::VerificationReceipt;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

pub struct BoundOrdinaryExecutionOutcome<'p> {
    plan: &'p FrozenDeclaredVerificationPlan,
    request: RepositoryVerificationRequest,
    run: RepositoryVerificationRun,
}

impl BoundOrdinaryExecutionOutcome<'_> {
    pub fn receipt(&self) -> &VerificationReceipt {
        &self.run.receipt
    }

    pub fn final_snapshot(&self) -> &RepositorySnapshot {
        &self.run.final_snapshot
    }

    pub fn diagnostic_run(&self) -> RepositoryVerificationRun {
        self.run.clone()
    }
}

pub struct AggregatePermit<'p> {
    plan: &'p FrozenDeclaredVerificationPlan,
    requests: Vec<RepositoryVerificationRequest>,
    run: RepositoryVerificationRun,
}

impl AggregatePermit<'_> {
    pub fn receipt(&self) -> &VerificationReceipt {
        &self.run.receipt
    }

    pub fn final_snapshot(&self) -> &RepositorySnapshot {
        &self.run.final_snapshot
    }
}

pub fn execute_bound_ordinary<'p, F>(
    input: VerificationCommandExecutionInput<'p, F>,
) -> Result<BoundOrdinaryExecutionOutcome<'p>, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    let plan = input.frozen_plan;
    let request = input.request.clone();
    let mut run = execute_verification_command(input).into_result()?;
    run.receipt.plan_receipt =
        Some(plan.project_ordinary_plan_receipt(&run.receipt, &run.final_snapshot)?);
    Ok(BoundOrdinaryExecutionOutcome { plan, request, run })
}

pub fn reuse_bound_ordinary<'p>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
    own_run: Option<&LocalVerificationRunIdentity>,
    plan: &'p FrozenDeclaredVerificationPlan,
) -> Result<Option<BoundOrdinaryExecutionOutcome<'p>>, ObserverError> {
    reuse_frozen_local_node_in_run_with_task_authorization(
        root, request, runtime, caller, candidate, own_run, plan,
    )
    .map(|result| {
        result.map(|run| BoundOrdinaryExecutionOutcome {
            plan,
            request: request.clone(),
            run,
        })
    })
}

pub fn aggregate_bound_ordinary<'p>(
    root: &Path,
    plan: &'p FrozenDeclaredVerificationPlan,
    selected: &[RepositoryVerificationRequest],
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    runs: Vec<BoundOrdinaryExecutionOutcome<'p>>,
) -> Result<AggregatePermit<'p>, (Box<ObserverError>, Vec<BoundOrdinaryExecutionOutcome<'p>>)> {
    let validate = || -> Result<(), ObserverError> {
        if selected.is_empty() || selected.len() != runs.len() {
            return Err(state(root, "ordinary aggregate missing execution results"));
        }
        let mut seen = BTreeSet::new();
        for request in selected {
            plan.require_current_node(root, request, runtime, caller)?;
            if !seen.insert(request.node_id.as_str()) {
                return Err(state(root, "duplicate ordinary selected node"));
            }
        }
        seen.clear();
        for bound in &runs {
            if !std::ptr::eq(plan, bound.plan)
                || !selected.iter().any(|request| request == &bound.request)
                || !seen.insert(bound.request.node_id.as_str())
                || bound.run.receipt.results.len() != 1
                || bound.run.receipt.results[0].node_id != bound.request.node_id
            {
                return Err(state(
                    root,
                    "ordinary execution result does not match selected node",
                ));
            }
        }
        Ok(())
    };
    if let Err(error) = validate() {
        return Err((Box::new(error), runs));
    }
    let raw = runs.into_iter().map(|bound| bound.run).collect();
    let run = merge_raw_verification_runs(raw).expect("validated nonempty ordinary result list");
    Ok(AggregatePermit {
        plan,
        requests: selected.to_vec(),
        run,
    })
}

pub struct BoundOrdinaryHandoffInput<'a, 'p> {
    pub root: &'a Path,
    pub work_item_id: &'a str,
    pub initial_snapshot: &'a RepositorySnapshot,
    pub runtime: &'a RuntimeContext,
    pub caller: Option<&'a TaskAuthorizationCaller>,
    pub checkpoint: Option<&'a VerificationRunCheckpoint>,
    pub aggregate: AggregatePermit<'p>,
    pub finalized: &'a RepositoryVerificationRun,
}

pub fn record_bound_ordinary_handoff(
    input: BoundOrdinaryHandoffInput<'_, '_>,
) -> Result<Option<Value>, DeclaredVerificationHandoffError> {
    let aggregate = input.aggregate;
    let exact = &aggregate.run.receipt;
    let finalized = &input.finalized.receipt;
    if !ordinary_receipt_core_exact!(exact, finalized, PartialEq::eq) {
        return Err(DeclaredVerificationHandoffError::PersistAttempt(state(
            input.root,
            "ordinary finalized receipt does not match bound execution outcomes",
        )));
    }
    aggregate
        .plan
        .require_route_current(input.root, input.initial_snapshot)
        .map_err(DeclaredVerificationHandoffError::PersistAttempt)?;
    let actual = crate::verification_input_snapshot(input.root, Some(input.work_item_id))
        .map_err(DeclaredVerificationHandoffError::PersistAttempt)?;
    if actual.head != input.finalized.final_snapshot.head
        || crate::snapshot_digest(&actual)
            .map_err(DeclaredVerificationHandoffError::PersistAttempt)?
            != crate::snapshot_digest(&input.finalized.final_snapshot)
                .map_err(DeclaredVerificationHandoffError::PersistAttempt)?
    {
        return Err(DeclaredVerificationHandoffError::PersistAttempt(state(
            input.root,
            "ordinary finalized source observation changed",
        )));
    }
    let expected_plan = aggregate
        .plan
        .project_ordinary_plan_receipt(finalized, &actual)
        .map_err(DeclaredVerificationHandoffError::PersistAttempt)?;
    if !ordinary_receipt_route_metadata_exact!(
        &finalized.plan_receipt.as_ref(),
        &finalized.repository_id.as_deref(),
        &finalized.runtime_version.as_deref(),
        &finalized.runtime_digest.as_deref(),
        &finalized.work_item_id.as_deref(),
        &expected_plan,
        crate::repository_id(input.root).to_string().as_str(),
        input.runtime.runtime_version.as_str(),
        input.runtime.runtime_digest.to_string().as_str(),
        input.work_item_id,
        PartialEq::eq
    ) || finalized
        .cost_observation
        .as_ref()
        .is_none_or(|observation| finalized.validate_cost_observation(observation).is_err())
    {
        return Err(DeclaredVerificationHandoffError::PersistAttempt(state(
            input.root,
            "ordinary finalized route metadata does not match frozen provenance",
        )));
    }
    record_declared_verification_handoff(DeclaredVerificationHandoffInput {
        root: input.root,
        work_item_id: input.work_item_id,
        requests: &aggregate.requests,
        initial_snapshot: input.initial_snapshot,
        final_snapshot: &input.finalized.final_snapshot,
        runtime: input.runtime,
        caller: input.caller,
        receipt: finalized,
        checkpoint: input.checkpoint,
        frozen_plan: aggregate.plan,
    })
}

pub fn record_bound_ordinary_mcp(
    root: &Path,
    work_item_id: &str,
    initial_snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    bound: BoundOrdinaryExecutionOutcome<'_>,
) -> Result<Value, ObserverError> {
    if bound.request.work_item_id.as_deref() != Some(work_item_id) {
        return Err(state(root, "ordinary MCP result Work Item changed"));
    }
    bound.plan.require_route_current(root, initial_snapshot)?;
    bound
        .plan
        .require_current_node(root, &bound.request, runtime, caller)?;
    let current = crate::verification_input_snapshot(root, Some(work_item_id))?;
    if current.head != bound.run.final_snapshot.head
        || crate::snapshot_digest(&current)? != crate::snapshot_digest(&bound.run.final_snapshot)?
    {
        return Err(state(
            root,
            "ordinary MCP result source observation changed",
        ));
    }
    let mut receipt =
        serde_json::to_value(&bound.run.receipt).map_err(|error| state(root, error.to_string()))?;
    receipt["runtimeVersion"] = Value::String(runtime.runtime_version.clone());
    receipt["runtimeDigest"] = Value::String(runtime.runtime_digest.to_string());
    receipt["workItemId"] = Value::String(work_item_id.into());
    receipt["repositoryId"] = Value::String(crate::repository_id(root).to_string());
    let snapshot =
        crate::verification_recording_snapshot(initial_snapshot, &bound.run.final_snapshot);
    if bound.run.receipt.passed
        && crate::verification_admission::has_live_scope(root, work_item_id)?
    {
        let attempt = crate::persist_verification_attempt(
            root,
            work_item_id,
            std::slice::from_ref(&bound.request),
            initial_snapshot,
            runtime,
            "execution_completed",
            None,
            Some(&receipt),
        )?;
        crate::record_verification_with_attempt(
            root,
            work_item_id,
            &receipt,
            runtime,
            &snapshot,
            caller,
            &attempt,
        )
    } else {
        crate::record_verification_with_caller(
            root,
            work_item_id,
            &receipt,
            runtime,
            &snapshot,
            caller,
        )
    }
}

pub fn merge_raw_verification_runs(
    mut runs: Vec<RepositoryVerificationRun>,
) -> Option<RepositoryVerificationRun> {
    let mut merged = runs.pop()?;
    for mut run in runs {
        merged.receipt.timeout_seconds = merged
            .receipt
            .timeout_seconds
            .max(run.receipt.timeout_seconds);
        merged.receipt.results.append(&mut run.receipt.results);
        merged
            .receipt
            .execution_records
            .append(&mut run.receipt.execution_records);
        merged
            .receipt
            .receipt_candidates
            .append(&mut run.receipt.receipt_candidates);
        merged.receipt.nodes_planned += run.receipt.nodes_planned;
        merged.receipt.nodes_executed += run.receipt.nodes_executed;
        merged.receipt.nodes_reused += run.receipt.nodes_reused;
        merged.receipt.rerun_stale += run.receipt.rerun_stale;
        merged.receipt.rerun_unknown += run.receipt.rerun_unknown;
        merged.receipt.protected_nodes_executed += run.receipt.protected_nodes_executed;
        merged.receipt.protected_nodes_skipped += run.receipt.protected_nodes_skipped;
        merged.receipt.planning_elapsed_ms = merged
            .receipt
            .planning_elapsed_ms
            .max(run.receipt.planning_elapsed_ms);
        merged.receipt.execution_elapsed_ms = merged
            .receipt
            .execution_elapsed_ms
            .max(run.receipt.execution_elapsed_ms);
        merged.receipt.processes_spawned += run.receipt.processes_spawned;
        merged.receipt.max_concurrent_processes = merged
            .receipt
            .max_concurrent_processes
            .max(run.receipt.max_concurrent_processes);
        merged.receipt.process_spawn_failures += run.receipt.process_spawn_failures;
        merged.receipt.git_calls += run.receipt.git_calls;
        merged.receipt.files_read += run.receipt.files_read;
        merged.receipt.files_hashed += run.receipt.files_hashed;
        merged.receipt.elapsed_ms += run.receipt.elapsed_ms;
        merged.receipt.passed &= run.receipt.passed;
    }
    merged
        .receipt
        .results
        .sort_by(|left, right| left.node_id.cmp(&right.node_id));
    merged
        .receipt
        .execution_records
        .sort_by(|left, right| left.node_id.cmp(&right.node_id));
    Some(merged)
}
