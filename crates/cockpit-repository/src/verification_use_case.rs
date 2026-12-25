mod ordinary_execution_outcome;
mod ordinary_route_metadata_rule;
pub use ordinary_execution_outcome::{
    AggregatePermit, BoundOrdinaryExecutionOutcome, BoundOrdinaryHandoffInput,
    aggregate_bound_ordinary, execute_bound_ordinary, merge_raw_verification_runs,
    record_bound_ordinary_handoff, record_bound_ordinary_mcp, reuse_bound_ordinary,
};
mod frozen_declared_verification_plan;
pub(crate) use frozen_declared_verification_plan::FrozenDeclaredExecutionNode;
pub use frozen_declared_verification_plan::{
    ActiveDeclaredPreflight, FrozenDeclaredVerificationPlan,
};

use super::{
    LocalRunAttemptWrite, ObserverError, RepositoryVerificationPolicy,
    RepositoryVerificationRequest, VerificationRoute, VerificationRunCheckpoint,
    persist_verification_attempt, persist_verification_attempt_superseding, plan_local_node_reuse,
    plan_repository_verification_action, read_contract_document, record_verification_with_attempt,
    repository_id, require_policy_for_verification, require_verification_preconditions_with_caller,
    resolve_archived_verification_route, resolve_verification_route, snapshot_digest,
    validate_work_item_id,
};
use cockpit_git::{GitRepository, RepositorySnapshot, with_read_only_observation};
use cockpit_protocol::{
    RuntimeContext, TaskAuthorizationCaller, VerificationDeclaration, VerificationStage,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

struct DeclaredVerificationHandoffInput<'a> {
    pub root: &'a Path,
    pub work_item_id: &'a str,
    pub requests: &'a [RepositoryVerificationRequest],
    pub initial_snapshot: &'a RepositorySnapshot,
    pub final_snapshot: &'a RepositorySnapshot,
    pub runtime: &'a RuntimeContext,
    pub caller: Option<&'a TaskAuthorizationCaller>,
    pub receipt: &'a cockpit_verification::VerificationReceipt,
    pub checkpoint: Option<&'a VerificationRunCheckpoint>,
    pub frozen_plan: &'a FrozenDeclaredVerificationPlan,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredVerificationPurpose {
    PlanOnly,
    Execute,
}

pub struct DeclaredVerificationPreflightInput<'a> {
    pub purpose: DeclaredVerificationPurpose,
    pub root: &'a Path,
    pub work_item_id: &'a str,
    pub runtime: &'a RuntimeContext,
    pub snapshot: &'a RepositorySnapshot,
    pub caller: Option<&'a TaskAuthorizationCaller>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDeclaredVerificationCommand {
    pub node_id: Option<String>,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct LocalVerificationRequestSchedule<'a> {
    pub stage: Option<VerificationStage>,
    pub runtime_digest: &'a str,
    pub base_commit: Option<&'a str>,
    pub workers: usize,
    pub work_item_id: Option<&'a str>,
    pub timeout_seconds: Option<u64>,
    pub policy: &'a RepositoryVerificationPolicy,
}

pub fn schedule_local_verification_request(
    command: ResolvedDeclaredVerificationCommand,
    request_index: usize,
    schedule: LocalVerificationRequestSchedule<'_>,
) -> RepositoryVerificationRequest {
    RepositoryVerificationRequest {
        node_id: declared_command_node_id(&command, request_index),
        program: command.program,
        args: command.args,
        scope: vec!["**".into()],
        stage: schedule
            .stage
            .unwrap_or(VerificationStage::Task)
            .as_str()
            .into(),
        runner: "local".into(),
        runtime_digest: schedule.runtime_digest.into(),
        base_commit: schedule.base_commit.map(str::to_owned),
        workers: schedule.workers,
        work_item_id: schedule.work_item_id.map(str::to_owned),
        timeout_seconds: schedule.timeout_seconds,
        policy: schedule.policy.clone(),
    }
}

pub(crate) fn declared_command_node_id(
    command: &ResolvedDeclaredVerificationCommand,
    index: usize,
) -> String {
    command
        .node_id
        .clone()
        .unwrap_or_else(|| format!("project-command-{index}"))
}

pub fn normalize_explicit_work_item_verification_commands_for_preflight(
    root: &Path,
    work_item_id: &str,
    requested: Vec<ResolvedDeclaredVerificationCommand>,
) -> Result<Vec<ResolvedDeclaredVerificationCommand>, ObserverError> {
    let declared = resolve_declared_verification_commands(root, work_item_id, false)?.commands;
    if !declared.is_empty()
        && requested.len() == declared.len()
        && requested
            .iter()
            .zip(&declared)
            .all(|(requested, declared)| {
                requested.program == declared.program && requested.args == declared.args
            })
    {
        return Ok(declared);
    }
    Ok(requested)
}

fn request_matches_declaration(
    request: &RepositoryVerificationRequest,
    work_item_id: &str,
    command: &ResolvedDeclaredVerificationCommand,
    index: usize,
) -> bool {
    request.work_item_id.as_deref() == Some(work_item_id)
        && request.node_id == declared_command_node_id(command, index)
        && request.program == command.program
        && request.args == command.args
}

fn require_complete_declared_command_inventory(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
) -> Result<DeclaredVerificationCommandSet, ObserverError> {
    let declared = resolve_declared_verification_commands(root, work_item_id, false)?;
    let unique_nodes = declared
        .commands
        .iter()
        .enumerate()
        .map(|(index, command)| declared_command_node_id(command, index))
        .collect::<HashSet<_>>();
    if declared.commands.is_empty() && !requests.is_empty() {
        return Ok(declared);
    }
    if !declared.commands.is_empty()
        && unique_nodes.len() == declared.commands.len()
        && requests.len() == declared.commands.len()
        && requests
            .iter()
            .zip(&declared.commands)
            .enumerate()
            .all(|(index, (request, command))| {
                request_matches_declaration(request, work_item_id, command, index)
            })
    {
        return Ok(declared);
    }
    Err(state(
        &declared.contract_path,
        "verification_command_not_declared: explicit Work Item verification must match the complete declared command inventory in its original order; use --node for a selected check",
    ))
}

pub fn detect_default_verification_commands(
    root: &Path,
) -> Vec<ResolvedDeclaredVerificationCommand> {
    if root.join("Cargo.toml").is_file() {
        let mut args = vec!["test".into()];
        if root.join("Cargo.lock").is_file() {
            args.push("--locked".into());
        }
        args.push("--workspace".into());
        vec![ResolvedDeclaredVerificationCommand {
            node_id: None,
            program: "cargo".into(),
            args,
        }]
    } else if root.join("package.json").is_file() {
        vec![ResolvedDeclaredVerificationCommand {
            node_id: None,
            program: "npm".into(),
            args: vec!["test".into()],
        }]
    } else {
        Vec::new()
    }
}

#[derive(Debug)]
pub struct DeclaredVerificationCommandSet {
    pub commands: Vec<ResolvedDeclaredVerificationCommand>,
    pub contract_digest: cockpit_core::Digest,
    pub contract_file_digest: cockpit_core::Digest,
    contract_path: PathBuf,
}

pub struct VerificationRouteResolutionInput<'a> {
    pub root: &'a Path,
    pub work_item_id: &'a str,
    pub stage: VerificationStage,
    pub runner: &'a str,
    pub snapshot: &'a RepositorySnapshot,
    pub archived_recovery: bool,
}

pub enum VerificationCommandExecutionMode<'a> {
    TaskAuthorized,
    TaskAuthorizedSupervised(cockpit_verification::VerificationSupervisorLaunch),
    LocalNodeGuard {
        supervisor: Option<cockpit_verification::VerificationSupervisorLaunch>,
        context: super::LocalNodeExecutionContext<'a>,
    },
}

pub struct VerificationCommandExecutionInput<'a, F> {
    pub root: &'a Path,
    pub request: &'a RepositoryVerificationRequest,
    pub runtime: &'a RuntimeContext,
    pub caller: Option<&'a TaskAuthorizationCaller>,
    pub mode: VerificationCommandExecutionMode<'a>,
    pub frozen_plan: &'a FrozenDeclaredVerificationPlan,
    pub process_observer: F,
}

pub struct UnboundVerificationPermit<'a> {
    request: &'a RepositoryVerificationRequest,
}

impl<'a> UnboundVerificationPermit<'a> {
    pub fn mint(
        root: &Path,
        request: &'a RepositoryVerificationRequest,
    ) -> Result<Self, ObserverError> {
        if request.work_item_id.is_some() {
            return Err(state(
                root,
                "verification requires a frozen declared execution Permit",
            ));
        }
        Ok(Self { request })
    }
}

pub struct UnboundVerificationExecutionInput<'a, F> {
    pub root: &'a Path,
    pub permit: UnboundVerificationPermit<'a>,
    pub runtime: &'a RuntimeContext,
    pub caller: Option<&'a TaskAuthorizationCaller>,
    pub mode: VerificationCommandExecutionMode<'a>,
    pub process_observer: F,
}

pub enum VerificationAttemptOutcome {
    Rejected(ObserverError),
    ValidationPassed(super::RepositoryVerificationRun),
    ValidationFailed(super::RepositoryVerificationRun),
}

impl VerificationAttemptOutcome {
    pub fn into_result(self) -> Result<super::RepositoryVerificationRun, ObserverError> {
        match self {
            Self::Rejected(error) => Err(error),
            Self::ValidationPassed(run) | Self::ValidationFailed(run) => Ok(run),
        }
    }
}

pub fn execute_verification_command<F>(
    input: VerificationCommandExecutionInput<'_, F>,
) -> VerificationAttemptOutcome
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    let VerificationCommandExecutionInput {
        root,
        request,
        runtime,
        caller,
        mode,
        frozen_plan,
        process_observer,
    } = input;
    let declared_node = match frozen_plan.node_permit(root, request, runtime, caller) {
        Ok(permit) => permit,
        Err(error) => return VerificationAttemptOutcome::Rejected(error),
    };
    execute_in_mode(
        root,
        request,
        mode,
        super::RepositoryVerificationExecutionOptions {
            task: Some((runtime, caller)),
            declared_node: Some(declared_node),
            ..Default::default()
        },
        process_observer,
    )
}

pub fn execute_unbound_verification_command<F>(
    input: UnboundVerificationExecutionInput<'_, F>,
) -> VerificationAttemptOutcome
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    let UnboundVerificationExecutionInput {
        root,
        permit,
        runtime,
        caller,
        mode,
        process_observer,
    } = input;
    execute_in_mode(
        root,
        permit.request,
        mode,
        super::RepositoryVerificationExecutionOptions {
            task: Some((runtime, caller)),
            ..Default::default()
        },
        process_observer,
    )
}

fn execute_in_mode<'a, F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    mode: VerificationCommandExecutionMode<'a>,
    mut options: super::RepositoryVerificationExecutionOptions<'a>,
    process_observer: F,
) -> VerificationAttemptOutcome
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    match mode {
        VerificationCommandExecutionMode::TaskAuthorized => {}
        VerificationCommandExecutionMode::TaskAuthorizedSupervised(supervisor) => {
            options.supervisor = Some(supervisor);
        }
        VerificationCommandExecutionMode::LocalNodeGuard {
            supervisor,
            context,
        } => {
            options.supervisor = supervisor;
            options.local = Some(context);
        }
    }
    match super::run_repository_verification_inner(root, request, process_observer, |_| {}, options)
    {
        Ok(run) if run.receipt.passed => VerificationAttemptOutcome::ValidationPassed(run),
        Ok(run) => VerificationAttemptOutcome::ValidationFailed(run),
        Err(error) => VerificationAttemptOutcome::Rejected(error),
    }
}

pub enum DeclaredVerificationHandoffError {
    SerializeReceipt(serde_json::Error),
    PersistAttempt(ObserverError),
    MissingAttemptIdentity,
    RecordEvidence {
        error: ObserverError,
        rejection_attempt_error: Option<Box<ObserverError>>,
    },
}

pub struct DeclaredVerificationPreconditionRejection {
    pub error: ObserverError,
    pub attempt: Result<Value, ObserverError>,
}

pub fn check_declared_verification_preconditions(
    input: DeclaredVerificationPreflightInput<'_>,
    requests: &[RepositoryVerificationRequest],
) -> Result<ActiveDeclaredPreflight, Box<DeclaredVerificationPreconditionRejection>> {
    let contract_path = input
        .root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", input.work_item_id));
    let decision = validate_work_item_id(input.work_item_id)
        .and_then(|()| read_contract_document(&contract_path))
        .and_then(|document| {
            require_policy_for_verification(input.root, input.work_item_id)?;
            require_verification_preconditions_with_caller(
                input.root,
                input.work_item_id,
                input.runtime,
                input.snapshot,
                input.caller,
            )?;
            let contract = &document.contract;
            let candidate = input.snapshot.head.as_deref().unwrap_or_default();
            super::repository_file_size::assess_and_enforce_repository_file_sizes(
                input.root,
                candidate,
                &contract.base_revision,
            )?;
            crate::governance::declared_rule_review::require_review_producer_for_declared_execution(
                input.root, input.purpose, &contract.scope, &contract.out_of_scope,
            )?;
            let declared = require_complete_declared_command_inventory(
                input.root,
                input.work_item_id,
                requests,
            )?;
            for request in requests {
                if let Some(reference) =
                    crate::verification_input_observation::explicitly_denied_reference(
                        input.root,
                        request,
                        &contract.out_of_scope,
                    )
                {
                    return Err(state(
                        &contract_path,
                        format!("verification_explicit_input_scope_denied: {reference}"),
                    ));
                }
            }
            ActiveDeclaredPreflight::mint(
                &input,
                declared,
                &document.digest,
                &document.file_digest,
                requests,
                &contract.scope,
                &contract.out_of_scope,
            )
        });
    decision.map_err(|error| {
        let attempt = persist_verification_attempt(
            input.root,
            input.work_item_id,
            requests,
            input.snapshot,
            input.runtime,
            "precondition_rejected",
            Some(("verification_preconditions", &error.to_string())),
            None,
        );
        Box::new(DeclaredVerificationPreconditionRejection { error, attempt })
    })
}

pub fn resolve_declared_verification_commands(
    root: &Path,
    work_item_id: &str,
    archived_recovery: bool,
) -> Result<DeclaredVerificationCommandSet, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let state_directory = if archived_recovery {
        "archive"
    } else {
        "active"
    };
    let contract_path = root
        .join(".ai/work-items")
        .join(state_directory)
        .join(format!("{work_item_id}.contract.json"));
    let document = read_contract_document(&contract_path)?;
    let repository = root.to_string_lossy().into_owned();
    let mut commands = Vec::with_capacity(document.contract.verification.len());
    let mut node_ids = HashSet::new();
    let mut command_identities = HashSet::new();
    for declaration in document.contract.verification {
        let (node_id, declaration_text) = match declaration {
            VerificationDeclaration::Legacy(command) => (None, command),
            VerificationDeclaration::Check(check) => (Some(check.check.clone()), check.check),
        };
        if let Some(node_id) = node_id.as_ref()
            && !node_ids.insert(node_id.clone())
        {
            return Err(state(
                &contract_path,
                format!("duplicate declared verification node identity {node_id:?}"),
            ));
        }
        let (program, args) = cockpit_protocol::parse_verification_argv(&declaration_text)
            .map_err(|message| state(&contract_path, message))?;
        let replace_repository = |word: String| {
            if word == "<repo>" {
                repository.clone()
            } else {
                word
            }
        };
        let command = ResolvedDeclaredVerificationCommand {
            node_id,
            program: replace_repository(program),
            args: args.into_iter().map(replace_repository).collect(),
        };
        if !command_identities.insert((command.program.clone(), command.args.clone())) {
            return Err(state(
                &contract_path,
                "duplicate declared verification command",
            ));
        }
        commands.push(command);
    }
    Ok(DeclaredVerificationCommandSet {
        commands,
        contract_digest: document.digest,
        contract_file_digest: document.file_digest,
        contract_path,
    })
}

pub fn resolve_verification_route_for_execution(
    input: VerificationRouteResolutionInput<'_>,
) -> Result<VerificationRoute, ObserverError> {
    if input.archived_recovery {
        resolve_archived_verification_route(
            input.root,
            input.work_item_id,
            input.stage,
            input.runner,
            input.snapshot,
        )
    } else {
        resolve_verification_route(
            input.root,
            input.work_item_id,
            input.stage,
            input.runner,
            input.snapshot,
        )
    }
}

fn record_declared_verification_handoff(
    input: DeclaredVerificationHandoffInput<'_>,
) -> Result<Option<Value>, DeclaredVerificationHandoffError> {
    for request in input.requests {
        input
            .frozen_plan
            .require_current_node(input.root, request, input.runtime, input.caller)
            .map_err(DeclaredVerificationHandoffError::PersistAttempt)?;
    }
    let receipt = serde_json::to_value(input.receipt)
        .map_err(DeclaredVerificationHandoffError::SerializeReceipt)?;
    let attempt = match input.checkpoint {
        Some(checkpoint) => checkpoint.persist_local_run_attempt(
            input.requests,
            input.initial_snapshot,
            input.runtime,
            LocalRunAttemptWrite {
                state: "execution_completed",
                diagnostic: None,
                receipt: Some(&receipt),
                supersedes: None,
            },
        ),
        None => persist_verification_attempt(
            input.root,
            input.work_item_id,
            input.requests,
            input.initial_snapshot,
            input.runtime,
            "execution_completed",
            None,
            Some(&receipt),
        ),
    }
    .map_err(DeclaredVerificationHandoffError::PersistAttempt)?;
    let attempt_id = attempt["attemptId"]
        .as_str()
        .ok_or(DeclaredVerificationHandoffError::MissingAttemptIdentity)?
        .to_owned();
    let recording_snapshot =
        super::verification_recording_snapshot(input.initial_snapshot, input.final_snapshot);
    if let Err(error) = record_verification_with_attempt(
        input.root,
        input.work_item_id,
        &receipt,
        input.runtime,
        &recording_snapshot,
        input.caller,
        &attempt,
    ) {
        let diagnostic = error.to_string();
        let rejection_attempt = match input.checkpoint {
            Some(checkpoint) => checkpoint.persist_local_run_attempt(
                input.requests,
                input.initial_snapshot,
                input.runtime,
                LocalRunAttemptWrite {
                    state: "formal_receipt_rejected",
                    diagnostic: Some(("formal_receipt", &diagnostic)),
                    receipt: Some(&receipt),
                    supersedes: Some(&attempt_id),
                },
            ),
            None => persist_verification_attempt_superseding(
                input.root,
                input.work_item_id,
                input.requests,
                input.initial_snapshot,
                input.runtime,
                "formal_receipt_rejected",
                Some(("formal_receipt", &diagnostic)),
                Some(&receipt),
                &attempt_id,
            ),
        };
        return Err(DeclaredVerificationHandoffError::RecordEvidence {
            error,
            rejection_attempt_error: rejection_attempt.err().map(Box::new),
        });
    }
    Ok(input.checkpoint.map(
        |checkpoint| match checkpoint.record_local_run_completion(&attempt) {
            Ok(value) => json!({"state":"recorded","checkpointId":value["checkpointId"]}),
            Err(_) => json!({"state":"unavailable","reusePermitted":false}),
        },
    ))
}

pub fn try_plan_current_declared_local_node(
    root: &Path,
    work_item_id: &str,
    node_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Result<Option<Value>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let command_set = resolve_declared_verification_commands(&root, work_item_id, false)?;
    let [command] = command_set.commands.as_slice() else {
        return Ok(None);
    };
    let Some(declared_node_id) = command.node_id.as_deref() else {
        return Ok(None);
    };
    if command.program == "cargo"
        && command
            .args
            .iter()
            .any(|argument| argument == "--workspace")
    {
        return Ok(None);
    }
    if declared_node_id != node_id {
        return Err(state(
            &command_set.contract_path,
            format!("unknown verification node {node_id:?}"),
        ));
    }
    let selection = DeclaredLocalSelection {
        root: &root,
        work_item_id,
        node_id,
        runtime,
        caller,
        contract_path: &command_set.contract_path,
        contract_digest: &command_set.contract_digest,
        contract_file_digest: &command_set.contract_file_digest,
    };
    with_read_only_observation(|| {
        plan_declared_local_selection(selection, command.program.clone(), command.args.clone())
            .map(Some)
    })
}

struct DeclaredLocalSelection<'a> {
    root: &'a Path,
    work_item_id: &'a str,
    node_id: &'a str,
    runtime: &'a RuntimeContext,
    caller: Option<&'a TaskAuthorizationCaller>,
    contract_path: &'a Path,
    contract_digest: &'a cockpit_core::Digest,
    contract_file_digest: &'a cockpit_core::Digest,
}

fn plan_declared_local_selection(
    selection: DeclaredLocalSelection<'_>,
    program: String,
    args: Vec<String>,
) -> Result<Value, ObserverError> {
    let DeclaredLocalSelection {
        root,
        work_item_id,
        node_id,
        runtime,
        caller,
        contract_path,
        contract_digest,
        contract_file_digest,
    } = selection;
    let initial = current_snapshot(root)?;
    let digest = snapshot_digest(&initial)?;
    let repository = repository_id(root);
    let route = current_task_route(root, work_item_id, runtime, caller, &initial)?;
    let substitute_root = |word: String| {
        if word == "<repo>" {
            root.to_string_lossy().into_owned()
        } else {
            word
        }
    };
    let request = RepositoryVerificationRequest {
        node_id: node_id.into(),
        program: substitute_root(program),
        args: args.into_iter().map(substitute_root).collect(),
        scope: vec!["**".into()],
        stage: VerificationStage::Task.as_str().into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: route.base_revision.clone(),
        workers: 1,
        work_item_id: Some(work_item_id.into()),
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::ProfileAuthorized,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = current_node_plan(root, &request, &initial, runtime, now)?;
    let refreshed = current_snapshot(root)?;
    if refreshed.head != initial.head
        || refreshed.git_root != initial.git_root
        || snapshot_digest(&refreshed)? != digest
        || current_task_route(root, work_item_id, runtime, caller, &refreshed)? != route
        || repository_id(root) != repository
        || current_node_plan(root, &request, &refreshed, runtime, now)? != plan
        || read_contract_document(contract_path)?.file_digest != *contract_file_digest
    {
        return Err(state(
            contract_path,
            "verification planning inputs changed before return",
        ));
    }

    let reused = plan["action"] == "reuse";
    let timeout = &plan["timeoutSeconds"];
    Ok(json!({
        "state": "planned",
        "grantsLaunchPermission": false,
        "workItemId": work_item_id,
        "repositoryId": repository.to_string(),
        "repositorySnapshotDigest": digest.to_string(),
        "head": refreshed.head,
        "contractDigest": contract_digest.to_string(),
        "contractFileDigest": contract_file_digest.to_string(),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest.to_string(),
        "nodesPlanned": 1,
        "nodesToExecute": usize::from(!reused),
        "nodesReused": usize::from(reused),
        "processesSpawned": 0,
        "timeoutSeconds": timeout,
        "coverageManifest": null,
        "declaredCoverage": {
            "level":"canonical_execution_nodes","declaredInventory":[node_id],
            "inventory":[node_id],"selected":[node_id],"omitted":[],"complete":true,
        },
        "requests": [{
            "nodeId": node_id, "program": request.program, "args": request.args,
            "dependencies": [], "timeoutSeconds": timeout,
        }],
        "plannedNodes": [plan],
    }))
}

fn current_node_plan(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    now: i64,
) -> Result<Value, ObserverError> {
    let mut plan = plan_repository_verification_action(root, request, snapshot, now)?;
    if let Some(decision) =
        plan_local_node_reuse(root, std::slice::from_ref(request), snapshot, runtime)?.first()
    {
        plan["localNodeReuseReason"] = json!(decision.reason);
        if decision.fresh_required {
            plan["action"] = json!("execute");
            plan["state"] = json!("unknown");
            plan["reason"] = json!(decision.reason);
            plan["satisfiedBy"] = json!("execution");
            plan["receiptId"] = Value::Null;
            plan["reuseAuthorization"] = json!("fresh_required_by_native_observation");
        }
        if let Some(candidate) = &decision.candidate {
            plan["action"] = json!("reuse");
            plan["state"] = json!("fresh");
            plan["reason"] = json!("fresh_local_node_exact_binding");
            plan["satisfiedBy"] = json!("reused_receipt");
            plan["reuseAuthorization"] = json!("identity_bound_local_node");
            plan["localNodeEvidence"] = candidate.projection();
            plan["localNodeCostCompleteness"] = json!("partial_source_counters_only");
        }
    }
    if let Some(fields) = plan.as_object_mut() {
        fields.remove("planningElapsedMs");
    }
    Ok(plan)
}

fn current_snapshot(root: &Path) -> Result<RepositorySnapshot, ObserverError> {
    let snapshot = GitRepository::discover(root)
        .and_then(|repository| {
            repository.require_observation_without_project_helpers()?;
            repository.snapshot()
        })
        .map_err(|error| state(root, error.to_string()))?;
    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_owned(),
        source,
    })?;
    if !super::scope_observation::snapshot_matches_canonical_root(&snapshot, &canonical_root)
        || snapshot.head.is_none()
    {
        return Err(state(
            root,
            format!(
                "declared local planning requires an exact Git root and HEAD: requested={canonical_root:?}, observed_root={:?}, observed_git_root={:?}, head_present={}",
                snapshot.root,
                snapshot.git_root,
                snapshot.head.is_some()
            ),
        ));
    }
    Ok(snapshot)
}

fn current_task_route(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    let route = resolve_verification_route_for_execution(VerificationRouteResolutionInput {
        root,
        work_item_id,
        stage: VerificationStage::Task,
        runner: "local",
        snapshot,
        archived_recovery: false,
    })?;
    require_policy_for_verification(root, work_item_id)?;
    require_verification_preconditions_with_caller(root, work_item_id, runtime, snapshot, caller)?;
    Ok(route)
}

fn state(path: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

#[cfg(test)]
mod local_verification_request_schedule_tests {
    use super::*;

    #[test]
    fn declared_snapshot_matches_physical_root_and_rejects_non_root_and_missing_head() {
        const CHILD: &str = "COCKPIT_DECLARED_ROOT_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let exact = format!(
                "{}::declared_snapshot_matches_physical_root_and_rejects_non_root_and_missing_head",
                module_path!().split_once("::").unwrap().1
            );
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &exact, "--nocapture"])
                .env(CHILD, "1")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_COMMON_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_CONFIG")
                .env_remove("GIT_CONFIG_SYSTEM")
                .env_remove("GIT_CONFIG_COUNT")
                .env_remove("GIT_CONFIG_PARAMETERS")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", home.path().join("nonexistent-config"))
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed; 0 failed; 0 ignored;"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            eprintln!("{}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        let fixture = tempfile::tempdir().unwrap();
        let owner = fixture.path().canonicalize().unwrap();
        let root = owner.join("root");
        fs::create_dir(&root).unwrap();
        #[cfg(unix)]
        let alias = {
            let alias = owner.join("alias");
            std::os::unix::fs::symlink(&root, &alias).unwrap();
            alias
        };
        #[cfg(windows)]
        let alias = fixture.path().join("root");
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        git(&["init", "-q"]);
        assert!(current_snapshot(&root).is_err());
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "root",
        ]);
        let direct = current_snapshot(&root).unwrap();
        let through_alias = current_snapshot(&alias).unwrap();
        assert_eq!(direct.head, through_alias.head);
        assert_eq!(direct.root, through_alias.root);
        eprintln!(
            "declared root witness: requested={root:?}, alias={alias:?}, observed_root={:?}, observed_git_root={:?}, head={:?}",
            direct.root, direct.git_root, direct.head
        );
        let sibling = owner.join("sibling");
        fs::create_dir(&sibling).unwrap();
        let canonical_root = root.canonicalize().unwrap();
        let mut mismatched = direct.clone();
        mismatched.root = sibling.clone();
        assert!(
            !super::super::scope_observation::snapshot_matches_canonical_root(
                &mismatched,
                &canonical_root
            )
        );
        mismatched = direct.clone();
        mismatched.git_root = sibling;
        assert!(
            !super::super::scope_observation::snapshot_matches_canonical_root(
                &mismatched,
                &canonical_root
            )
        );
        let nested = root.join("nested");
        fs::create_dir(&nested).unwrap();
        assert!(current_snapshot(&nested).is_err());
        assert!(current_snapshot(&owner.join("missing")).is_err());
    }

    #[test]
    fn maps_declared_and_implicit_command_ids_without_losing_context() {
        let policy = RepositoryVerificationPolicy::NeverReuse;
        let declared = schedule_local_verification_request(
            ResolvedDeclaredVerificationCommand {
                node_id: Some("contract-check".into()),
                program: "cargo".into(),
                args: vec!["test".into(), "-p".into(), "synthetic".into()],
            },
            7,
            LocalVerificationRequestSchedule {
                stage: Some(VerificationStage::PullRequest),
                runtime_digest: "runtime-synthetic",
                base_commit: Some("0123456789abcdef"),
                workers: 3,
                work_item_id: Some("WI-9000-synthetic"),
                timeout_seconds: Some(45),
                policy: &policy,
            },
        );
        assert_eq!(
            declared,
            RepositoryVerificationRequest {
                node_id: "contract-check".into(),
                program: "cargo".into(),
                args: vec!["test".into(), "-p".into(), "synthetic".into()],
                scope: vec!["**".into()],
                stage: "pr".into(),
                runner: "local".into(),
                runtime_digest: "runtime-synthetic".into(),
                base_commit: Some("0123456789abcdef".into()),
                workers: 3,
                work_item_id: Some("WI-9000-synthetic".into()),
                timeout_seconds: Some(45),
                policy,
            }
        );
        let implicit = schedule_local_verification_request(
            ResolvedDeclaredVerificationCommand {
                node_id: None,
                program: "true".into(),
                args: vec!["synthetic".into()],
            },
            2,
            LocalVerificationRequestSchedule {
                stage: Some(VerificationStage::PullRequest),
                runtime_digest: "runtime-synthetic",
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: &RepositoryVerificationPolicy::ProfileAuthorized,
            },
        );
        assert_eq!(implicit.node_id, "project-command-2");
        assert_eq!(implicit.stage, "pr");
        assert_eq!(implicit.workers, 1);
    }

    #[test]
    fn absent_stage_uses_the_shared_task_default() {
        let request = schedule_local_verification_request(
            ResolvedDeclaredVerificationCommand {
                node_id: None,
                program: "true".into(),
                args: Vec::new(),
            },
            0,
            LocalVerificationRequestSchedule {
                stage: None,
                runtime_digest: "runtime-synthetic",
                base_commit: None,
                workers: 2,
                work_item_id: None,
                timeout_seconds: None,
                policy: &RepositoryVerificationPolicy::NeverReuse,
            },
        );
        assert_eq!(request.node_id, "project-command-0");
        assert_eq!(request.stage, "task");
    }
}
