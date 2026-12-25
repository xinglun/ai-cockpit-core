use super::*;

fn verification_failure_label(
    result: &cockpit_verification::VerificationResult,
    execution_records: &[cockpit_verification::VerificationExecutionRecord],
) -> String {
    let mut candidates = execution_records
        .iter()
        .filter(|record| record.node_id == result.node_id);
    let observation = match (result.reused, candidates.next(), candidates.next()) {
        (false, Some(record), None) if !record.passed && record.timed_out => "timed out".into(),
        (false, Some(record), None) if !record.passed && !record.spawned => {
            "process did not start".into()
        }
        (false, Some(record), None) if !record.passed => {
            match (record.termination_signal, record.exit_code) {
                (Some(signal), None) => format!("terminated by signal {signal}"),
                (None, Some(code)) if code != 0 => format!("exited with code {code}"),
                _ => "process failure cause unconfirmed".into(),
            }
        }
        _ => "process failure cause unconfirmed".into(),
    };
    format!("{} ({observation})", result.node_id)
}

pub(super) fn run_verification_command(
    command: CommandKind,
    runtime_context: RuntimeContext,
    task_caller: Option<cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<()> {
    let recovery = command.workflow_recovery();
    let CommandKind::Verify {
        repo,
        work_item,
        command,
        node,
        args,
        workers,
        stage,
        timeout_seconds,
        fresh,
        plan_only,
        base_revision,
        archived_recovery,
        record_existing_attempt,
    } = command
    else {
        anyhow::bail!("internal error: verification dispatch received another command");
    };

    require_compatible(&repo, &runtime_context)?;
    let record_only = cockpit_interface::retained_record_exact_request!(
        record_existing_attempt,
        recovery == Some(cockpit_interface::recovery_workflow::RETAINED_VERIFICATION_RECORD)
    )
    .map_err(|()| anyhow::anyhow!(
        "retained verification record has no matching workflow intake; verification was not rerun"
    ))?;
    if let Some(attempt_id) = record_only {
        let work_item_id = work_item
            .as_deref()
            .context("record-existing-attempt requires --work-item")?;
        let attempt_id: cockpit_core::Digest = attempt_id
            .parse()
            .context("invalid exact verification attempt digest")?;
        let output = cockpit_repository::record_existing_verification_attempt(
            &repo,
            work_item_id,
            &attempt_id,
            &runtime_context,
            task_caller.as_ref(),
        )?;
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }
    let stage = match stage.as_str() {
        "pull_request" => VerificationStage::PullRequest,
        other => VerificationStage::parse(other).map_err(|error| anyhow::anyhow!(error))?,
    };
    let root = std::fs::canonicalize(&repo).context("canonicalize repository")?;
    let implementer = if plan_only && stage == VerificationStage::Task && !archived_recovery {
        work_item.as_deref().and_then(|id| {
            cockpit_repository::LinkedImplementerRecipient::capture(&root, id, task_caller.as_ref())
        })
    } else {
        None
    };
    if plan_only
        && stage == VerificationStage::Task
        && !archived_recovery
        && !fresh
        && command.is_empty()
        && args.is_empty()
        && workers == 1
        && timeout_seconds.is_none()
        && base_revision.is_none()
        && let (Some(work_item_id), [node_id]) = (work_item.as_deref(), node.as_slice())
        && let Some(mut plan) = cockpit_repository::try_plan_current_declared_local_node(
            &root,
            work_item_id,
            node_id,
            &runtime_context,
            task_caller.as_ref(),
        )?
    {
        if let Some(recipient) = implementer {
            recipient.annotate(&runtime_context, task_caller.as_ref(), &mut plan);
        }
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }
    let initial_snapshot =
        cockpit_repository::verification_input_snapshot(&root, work_item.as_deref())
            .context("capture verification route snapshot")?;
    let route = if let Some(work_item_id) = work_item.as_deref() {
        Some(
            cockpit_repository::resolve_verification_route_for_execution(
                cockpit_repository::VerificationRouteResolutionInput {
                    root: &root,
                    work_item_id,
                    stage,
                    runner: "local",
                    snapshot: &initial_snapshot,
                    archived_recovery,
                },
            )
            .context(if archived_recovery {
                "resolve archived verification recovery route"
            } else {
                "resolve policy-bound verification route"
            })?,
        )
    } else {
        if archived_recovery {
            anyhow::bail!("--archived-recovery requires --work-item")
        }
        if stage.requires_base_revision()
            && base_revision
                .as_deref()
                .is_none_or(|value| !valid_cli_git_object_id(value))
        {
            anyhow::bail!(
                "verification stage {} requires --base-revision when no Work Item Contract is supplied",
                stage.as_str()
            );
        }
        None
    };
    let explicit = !command.is_empty();
    let archived_run = if archived_recovery {
        let work_item_id = work_item.as_deref().expect("archive route requires WI");
        let permit = cockpit_repository::prepare_protected_archived_verification_run(
            &root,
            work_item_id,
            &runtime_context,
            task_caller.as_ref(),
            &initial_snapshot,
        )
        .context("prepare exact protected archive verification")?;
        if permit.is_some()
            && (stage != VerificationStage::PullRequest
                || explicit
                || !node.is_empty()
                || workers != 1
                || timeout_seconds.is_some()
                || base_revision.is_some())
        {
            anyhow::bail!(
                "protected archived verification admits only the complete declared pull-request plan with its standard timeout and worker limit"
            );
        }
        permit
    } else {
        None
    };

    let commands = if explicit {
        let requested = command
            .into_iter()
            .map(
                |program| cockpit_repository::ResolvedDeclaredVerificationCommand {
                    node_id: None,
                    program,
                    args: args.clone(),
                },
            )
            .collect::<Vec<_>>();
        if let Some(work_item_id) = work_item.as_deref()
            && !archived_recovery
        {
            cockpit_repository::normalize_explicit_work_item_verification_commands_for_preflight(
                &root,
                work_item_id,
                requested,
            )?
        } else {
            requested
        }
    } else if let Some(work_item_id) = work_item.as_deref() {
        let declared = cockpit_repository::resolve_declared_verification_commands(
            &root,
            work_item_id,
            archived_recovery,
        )?
        .commands;
        if archived_recovery && declared.is_empty() {
            if !node.is_empty() {
                anyhow::bail!("--node requires an explicit current Contract declaration inventory");
            }
            let detected = cockpit_repository::detect_default_verification_commands(&root);
            if detected.is_empty() {
                anyhow::bail!("no verified project command detected; provide --command");
            }
            detected
        } else {
            declared
        }
    } else {
        let detected = cockpit_repository::detect_default_verification_commands(&root);
        if detected.is_empty() {
            anyhow::bail!("no verified project command detected; provide --command");
        }
        detected
    };
    let policy = if explicit || fresh || archived_run.is_some() {
        RepositoryVerificationPolicy::NeverReuse
    } else {
        RepositoryVerificationPolicy::ProfileAuthorized
    };
    let base_commit = route
        .as_ref()
        .and_then(|route| route.base_revision.clone())
        .or_else(|| base_revision.clone());
    let runtime_digest = runtime_context.runtime_digest.to_string();
    let request_schedule = cockpit_repository::LocalVerificationRequestSchedule {
        stage: Some(stage),
        runtime_digest: &runtime_digest,
        base_commit: base_commit.as_deref(),
        workers,
        work_item_id: work_item.as_deref(),
        timeout_seconds,
        policy: &policy,
    };
    let requests = commands
        .into_iter()
        .enumerate()
        .map(|(index, command)| {
            cockpit_repository::schedule_local_verification_request(
                command,
                index,
                request_schedule,
            )
        })
        .collect::<Vec<_>>();
    let declared_inventory = requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let mut declared_preflight = None;
    if let Some(work_item_id) = work_item.as_deref()
        && !archived_recovery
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
                runtime: &runtime_context,
                snapshot: &initial_snapshot,
                caller: task_caller.as_ref(),
            },
            &requests,
        ) {
            Ok(preflight) => declared_preflight = Some(preflight),
            Err(rejection) => {
                let error = rejection.error;
                let attempt = rejection.attempt;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "state": "blocked",
                        "workItemId": work_item_id,
                        "gate": "verification_preconditions",
                        "processesSpawned": 0,
                        "diagnostic": error.to_string(),
                        "attempt": match attempt {
                            Ok(value) => value,
                            Err(persist_error) => json!({
                                "state": "persistence_failed",
                                "diagnostic": persist_error.to_string(),
                            }),
                        },
                    }))?
                );
                anyhow::bail!("verification preconditions rejected: {error}");
            }
        }
    } else if let Some(work_item_id) = work_item.as_deref()
        && archived_recovery
    {
        cockpit_repository::require_archived_verification_recovery_preconditions(
            &root,
            work_item_id,
            &initial_snapshot,
            &runtime_context,
        )
        .context("check archived verification recovery preconditions")?;
    }
    if let Some(work_item_id) = work_item.as_deref()
        && workers > 1
        && let Err(error) =
            cockpit_repository::require_serial_work_item_verification(&root, work_item_id, workers)
    {
        let attempt = cockpit_repository::persist_verification_attempt(
            &root,
            work_item_id,
            &requests,
            &initial_snapshot,
            &runtime_context,
            "precondition_rejected",
            Some(("verification_parallelism", &error.to_string())),
            None,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "state": "blocked",
                "workItemId": work_item_id,
                "gate": "verification_parallelism",
                "diagnostic": error.to_string(),
                "processesSpawned": 0,
                "attempt": match attempt {
                    Ok(value) => value,
                    Err(persist_error) => json!({
                        "state": "persistence_failed",
                        "diagnostic": persist_error.to_string(),
                    }),
                },
            }))?
        );
        anyhow::bail!("verification parallelism rejected: {error}");
    }
    let frozen_plan = declared_preflight
        .map(|preflight| preflight.freeze())
        .transpose()
        .context("freeze declared verification plan")?;
    let mut planned_requests = Vec::new();
    let mut declaration_nodes = std::collections::BTreeMap::new();
    let mut coverage_manifest = None;
    let mut workspace_test_manifests = Vec::new();
    for (index, request) in requests.into_iter().enumerate() {
        let is_cargo_workspace = (!explicit || (work_item.is_some() && !archived_recovery))
            && request.program == "cargo"
            && request
                .args
                .iter()
                .any(|argument| argument == "--workspace");
        if !is_cargo_workspace && frozen_plan.is_none() {
            declaration_nodes.insert(request.node_id.clone(), vec![request.node_id.clone()]);
            planned_requests.push(request);
            continue;
        }
        let planned = match &archived_run {
            Some(permit) => permit.declared_subplan(&request),
            None => match frozen_plan.as_ref() {
                Some(plan) => Ok(plan.plans()[index].clone()),
                None => cockpit_repository::plan_repository_verification(&root, &request),
            },
        };
        let plan = match planned {
            Ok(plan) => plan,
            Err(error) => {
                if let Some(work_item_id) = work_item.as_deref() {
                    let _ = cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        &planned_requests,
                        &initial_snapshot,
                        &runtime_context,
                        "precondition_rejected",
                        Some(("verification_plan", &error.to_string())),
                        None,
                    );
                }
                return Err(anyhow::anyhow!(
                    "plan repository verification coverage: {error}"
                ));
            }
        };
        if let Some(manifest) = plan.coverage_manifest {
            if manifest.source_program == "cargo"
                && manifest
                    .source_args
                    .first()
                    .is_some_and(|arg| arg == "test")
                && manifest.source_args.iter().any(|arg| arg == "--workspace")
                && manifest.source_args[1..].iter().all(|arg| {
                    matches!(
                        arg.as_str(),
                        "--workspace" | "--locked" | "--all-features" | "--all-targets" | "--quiet"
                    )
                })
            {
                workspace_test_manifests.push(manifest.clone());
            }
            if coverage_manifest.is_none() {
                coverage_manifest = Some(manifest);
            }
        }
        declaration_nodes.insert(
            request.node_id.clone(),
            plan.requests
                .iter()
                .map(|r| r.node_id.clone())
                .collect::<Vec<_>>(),
        );
        planned_requests.extend(plan.requests);
    }
    if workspace_test_manifests.len() == 1 {
        coverage_manifest = workspace_test_manifests.pop();
    }
    let execution_inventory = planned_requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let selected_nodes =
        resolve_execution_node_selection(&execution_inventory, &declaration_nodes, &node)?;
    let requests = select_declared_nodes(planned_requests, &selected_nodes)?;
    if let Some(permit) = &archived_run
        && !permit.matches_inventory(&requests, coverage_manifest.as_ref())
    {
        anyhow::bail!(
            "archive verification inventory no longer matches the complete declared plan; no processes were started"
        );
    }

    let selected_inventory = requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let omitted_inventory = execution_inventory
        .iter()
        .filter(|id| !selected_inventory.contains(id))
        .cloned()
        .collect::<Vec<_>>();
    let partial_declaration_selection = !omitted_inventory.is_empty();
    let declared_coverage = if work_item.is_some() {
        json!({"level":"canonical_execution_nodes","declaredInventory":declared_inventory,
            "inventory":execution_inventory,"selected":selected_inventory,"omitted":omitted_inventory,
            "complete":!partial_declaration_selection})
    } else {
        json!({"level":"diagnostic_execution_nodes","declaredInventory":[],
            "inventory":execution_inventory,"selected":selected_inventory,"omitted":omitted_inventory,
            "complete":false})
    };
    let local_node_plan = if !explicit && !archived_recovery && work_item.is_some() {
        cockpit_repository::plan_local_node_reuse(
            &root,
            &requests,
            &initial_snapshot,
            &runtime_context,
        )?
    } else {
        Vec::new()
    };
    let now_epoch_seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let mut planned_nodes = Vec::with_capacity(requests.len());
    for request in &requests {
        match cockpit_repository::plan_repository_verification_action(
            &root,
            request,
            &initial_snapshot,
            now_epoch_seconds,
        ) {
            Ok(node) => planned_nodes.push(node),
            Err(error) => {
                let attempt = if let Some(work_item_id) = work_item.as_deref() {
                    cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        &requests,
                        &initial_snapshot,
                        &runtime_context,
                        "precondition_rejected",
                        Some(("verification_plan", &error.to_string())),
                        None,
                    )
                } else {
                    Ok(json!({"state": "not_applicable"}))
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "state": "blocked",
                        "workItemId": work_item,
                        "gate": "verification_plan",
                        "diagnostic": error.to_string(),
                        "plannedNodes": planned_nodes,
                        "attempt": match attempt {
                            Ok(value) => value,
                            Err(persist_error) => json!({
                                "state": "persistence_failed",
                                "diagnostic": persist_error.to_string(),
                            }),
                        },
                        "processesSpawned": 0,
                    }))?
                );
                anyhow::bail!("verification planning rejected: {error}");
            }
        }
    }
    for node in &mut planned_nodes {
        if let Some(decision) = local_node_plan.iter().find(|d| node["nodeId"] == d.node_id) {
            node["localNodeReuseReason"] = json!(decision.reason);
            if decision.fresh_required {
                node["action"] = json!("execute");
                node["state"] = json!("unknown");
                node["reason"] = json!(decision.reason);
                node["satisfiedBy"] = json!("execution");
                node["receiptId"] = serde_json::Value::Null;
                node["reuseAuthorization"] = json!("fresh_required_by_native_observation");
            }
            if let Some(candidate) = &decision.candidate {
                node["action"] = json!("reuse");
                node["state"] = json!("fresh");
                node["reason"] = json!("fresh_local_node_exact_binding");
                node["satisfiedBy"] = json!("reused_receipt");
                node["reuseAuthorization"] = json!("identity_bound_local_node");
                node["localNodeEvidence"] = candidate.projection();
                node["localNodeCostCompleteness"] = json!("partial_source_counters_only");
            }
        }
    }
    if plan_only {
        let nodes_reused = planned_nodes
            .iter()
            .filter(|node| node["action"] == "reuse")
            .count();
        let mut plan = ::serde_json::json!({
            "coverageManifest": coverage_manifest,
            "declaredCoverage": declared_coverage,
            "requests": requests.iter().zip(&planned_nodes).map(|(request, node)| ::serde_json::json!({
                "nodeId": request.node_id,
                "program": request.program,
                "args": request.args,
                "dependencies": [],
                "timeoutSeconds": node["timeoutSeconds"],
            })).collect::<Vec<_>>(),
            "state": "planned",
            "workItemId": work_item,
            "repositoryId": cockpit_repository::repository_id(&root).to_string(),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&initial_snapshot)?.to_string(),
            "runtimeVersion": runtime_context.runtime_version,
            "runtimeDigest": runtime_context.runtime_digest.to_string(),
            "nodesPlanned": planned_nodes.len(),
            "nodesToExecute": planned_nodes.len().saturating_sub(nodes_reused),
            "nodesReused": nodes_reused,
            "processesSpawned": 0,
            "timeoutSeconds": planned_nodes
                .iter()
                .filter_map(|node| node["timeoutSeconds"].as_u64())
                .max()
                .unwrap_or(cockpit_verification::DEFAULT_EXECUTION_SECONDS),
            "plannedNodes": planned_nodes,
        });
        if let Some(recipient) = implementer {
            recipient.annotate(&runtime_context, task_caller.as_ref(), &mut plan);
        }
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }
    let interruption_checkpoint = if work_item.is_some() {
        Some(
            cockpit_repository::VerificationRunCheckpoint::prepare(
                &root,
                &requests,
                &planned_nodes,
                &initial_snapshot,
                &runtime_context,
            )
            .context("prepare verification interruption checkpoint")?,
        )
    } else {
        None
    };
    let local_run_identity = interruption_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.local_run_identity());
    let attempt_work_item = work_item.clone();
    let persist_for_run = |snapshot: &cockpit_git::RepositorySnapshot,
                           state: &str,
                           diagnostic: Option<(&str, &str)>,
                           receipt: Option<&serde_json::Value>,
                           supersedes: Option<&str>| {
        let wi = attempt_work_item
            .as_deref()
            .expect("native attempt requires WI");
        if let Some(checkpoint) = interruption_checkpoint.as_ref() {
            checkpoint.persist_local_run_attempt(
                &requests,
                snapshot,
                &runtime_context,
                cockpit_repository::LocalRunAttemptWrite {
                    state,
                    diagnostic,
                    receipt,
                    supersedes,
                },
            )
        } else if let Some(prior) = supersedes {
            cockpit_repository::persist_verification_attempt_superseding(
                &root,
                wi,
                &requests,
                snapshot,
                &runtime_context,
                state,
                diagnostic,
                receipt,
                prior,
            )
        } else {
            cockpit_repository::persist_verification_attempt(
                &root,
                wi,
                &requests,
                snapshot,
                &runtime_context,
                state,
                diagnostic,
                receipt,
            )
        }
    };
    let requires_aggregate_snapshot = requests.len() > 1;
    let service_started = std::time::Instant::now();
    let supervisor_executable =
        std::env::current_exe().context("resolve governing Runtime executable")?;
    let execution_requests = requests.iter().collect::<Vec<_>>();
    let process_concurrency = Arc::new(ProcessConcurrencyObservation::default());
    let mut runs = Vec::with_capacity(requests.len());
    let mut bound_runs = Vec::with_capacity(requests.len());
    let mut planning_elapsed_ms = 0_u128;
    let mut execution_elapsed_ms = 0_u128;
    let mut unavailable = Vec::new();
    let mut unvalidated_observations = Vec::new();
    let containment_digest = cockpit_repository::snapshot_digest(&initial_snapshot)?;
    let total_requests = requests.len();
    let mut completed_requests = 0_usize;
    let stop = run_independent_verification_batches(
        &execution_requests,
        workers,
        |batch| {
            let batch_runs = std::thread::scope(|scope| {
                let (progress_sender, progress_receiver) =
                    std::sync::mpsc::channel::<(String, Option<bool>)>();
                let workers = batch
                            .iter().copied()
                            .map(|request| {
                                let progress_sender = progress_sender.clone();
                                let repository_root = &root;
                                let process_concurrency = Arc::clone(&process_concurrency);
                                let caller = task_caller.as_ref();
                                let runtime = &runtime_context;
                                let supervisor_executable = supervisor_executable.clone();
                                let local_node_plan = &local_node_plan;
                                let archived_run = archived_run.as_ref();
                                let local_run_identity=local_run_identity.as_ref();
                                let frozen_plan=frozen_plan.as_ref();
                                scope.spawn(move || {
                                    let node_id = request.node_id.clone();
                                    let _ = progress_sender.send((node_id.clone(), None));
                                    let decision=local_node_plan.iter().find(|d|d.node_id==request.node_id);
                                    let candidate = decision.and_then(|d|d.candidate.as_ref());
                                    let force_fresh = candidate.is_some()
                                        || decision.is_some_and(|d|d.fresh_required);
                                    let binding = frozen_plan.map_or(Ok(()), |permit| permit.require_current_node(repository_root, request, runtime, caller));
                                    let reused=binding.and_then(|()| match candidate {
                                        Some(candidate)=>match frozen_plan {
                                            Some(permit)=>cockpit_repository::reuse_bound_ordinary(repository_root,request,runtime,caller,candidate,local_run_identity,permit).map(|value| value.map(|bound| (bound.diagnostic_run(), Some(bound)))),
                                            None=>Ok(None),
                                        },
                                        None=>Ok(None),
                                    });
                                    let run = reused.and_then(|reused| match reused {
                                        Some(run)=>Ok(run),
                                        None=>{
                                            let supervisor = cockpit_verification::VerificationSupervisorLaunch::new(
                                                supervisor_executable,
                                                vec!["__verification-supervisor".into()],
                                            );
                                            let process_observer = move |_node_id: &str, _process_id: u32, started: bool| {
                                                process_concurrency.observe(started)
                                            };
                                            if let Some(permit) = archived_run {
                                                cockpit_repository::run_repository_verification_with_archived_recovery(
                                                    repository_root, request, runtime, caller, process_observer, supervisor, permit,
                                                ).map(|raw| (raw, None))
                                            } else {
                                                let mode = cockpit_repository::VerificationCommandExecutionMode::LocalNodeGuard {
                                                    supervisor: Some(supervisor),
                                                    context: cockpit_repository::LocalNodeExecutionContext {
                                                        own_run: local_run_identity,
                                                        force_fresh,
                                                    },
                                                };
                                                match frozen_plan {
                                                    Some(frozen_plan) => cockpit_repository::execute_bound_ordinary(
                                                        cockpit_repository::VerificationCommandExecutionInput {
                                                            root: repository_root,
                                                            request,
                                                            runtime,
                                                            caller,
                                                            frozen_plan,
                                                            mode,
                                                            process_observer,
                                                        },
                                                    ).map(|bound| (bound.diagnostic_run(), Some(bound))),
                                                    None => cockpit_repository::UnboundVerificationPermit::mint(repository_root, request)
                                                        .and_then(|permit| cockpit_repository::execute_unbound_verification_command(
                                                            cockpit_repository::UnboundVerificationExecutionInput {
                                                                root: repository_root,
                                                                permit,
                                                                runtime,
                                                                caller,
                                                                mode,
                                                                process_observer,
                                                            },
                                                        ).into_result())
                                                        .map(|raw| (raw, None)),
                                                }
                                            }
                                        }
                                    });
                                    let passed = run.as_ref().is_ok_and(|(run, _)| run.receipt.passed);
                                    let _ = progress_sender.send((node_id, Some(passed)));
                                    run
                                })
                            })
                            .collect::<Vec<_>>();
                drop(progress_sender);
                for (node_id, passed) in progress_receiver {
                    if let Some(passed) = passed {
                        completed_requests = completed_requests.saturating_add(1);
                        let percent =
                            completed_requests.saturating_mul(100) / total_requests.max(1);
                        let result = if passed { "passed" } else { "failed" };
                        eprintln!(
                            "Verification progress: completed node {node_id:?}: {result} ({completed_requests}/{total_requests} complete, {percent}%)"
                        );
                    } else {
                        let percent =
                            completed_requests.saturating_mul(100) / total_requests.max(1);
                        if archived_run.is_some() {
                            eprintln!(
                                "Verification progress: checking archived node {node_id:?} ({completed_requests}/{total_requests} complete, {percent}%)"
                            );
                        } else {
                            eprintln!(
                                "Verification progress: started node {node_id:?} ({completed_requests}/{total_requests} complete, {percent}%)"
                            );
                        }
                    }
                }
                workers
                    .into_iter()
                    .map(|worker| worker.join())
                    .collect::<Vec<_>>()
            });
            let mut completed_batch = Vec::with_capacity(batch_runs.len());
            let mut disposition = VerificationBatchDisposition::Complete;
            for (request, run) in batch.iter().copied().zip(batch_runs) {
                match run {
                    Ok(Ok((run, bound))) => {
                        completed_batch.push(run);
                        if let Some(bound) = bound {
                            bound_runs.push(bound);
                        }
                    }
                    Ok(Err(error)) => {
                        disposition =
                            disposition.max(verification_worker_fault_disposition(&error));
                        unavailable.push((request.node_id.clone(), error.to_string()));
                        if let cockpit_repository::ObserverError::VerificationCheckpointPublication {
                            observation, ..
                        } = error {
                            unvalidated_observations.push(*observation);
                        }
                    }
                    Err(_) => {
                        disposition = VerificationBatchDisposition::RunWideFault;
                        unavailable.push((
                            request.node_id.clone(),
                            "repository verification worker panicked".into(),
                        ));
                    }
                }
            }
            planning_elapsed_ms = planning_elapsed_ms.saturating_add(concurrent_phase_elapsed(
                completed_batch
                    .iter()
                    .map(|run| run.receipt.planning_elapsed_ms),
            ));
            execution_elapsed_ms = execution_elapsed_ms.saturating_add(concurrent_phase_elapsed(
                completed_batch
                    .iter()
                    .map(|run| run.receipt.execution_elapsed_ms),
            ));
            runs.extend(completed_batch);
            disposition
        },
        || {
            cockpit_repository::verification_input_snapshot(&root, work_item.as_deref()).is_ok_and(
                |snapshot| {
                    initial_snapshot.head == snapshot.head
                        && cockpit_repository::snapshot_digest(&snapshot)
                            .is_ok_and(|digest| digest == containment_digest)
                },
            )
        },
    );
    if !unavailable.is_empty() {
        let (phase, next) = match stop {
            Some(stop) if stop.snapshot_unconfirmed => ("worker_snapshot_unconfirmed", stop.next),
            Some(stop) => ("worker", stop.next),
            None => ("node_checkpoint_partial", execution_requests.len()),
        };
        let unstarted = execution_requests[next..]
            .iter()
            .map(|request| request.node_id.clone())
            .collect::<Vec<_>>();
        let mut message = unavailable
            .iter()
            .map(|(node, error)| format!("{node}: {error}"))
            .collect::<Vec<_>>()
            .join("; ");
        if stop.is_some_and(|stop| stop.snapshot_unconfirmed) {
            message.push_str("; shared verification snapshot changed or could not be confirmed");
        }
        return Err(interrupted_verification_error(
            interruption_checkpoint.as_ref(),
            runs.iter(),
            &unavailable,
            &unstarted,
            &unvalidated_observations,
            phase,
            &message,
        )
        .context("execute repository verification"));
    }
    let aggregate_snapshot = if requires_aggregate_snapshot {
        match cockpit_git::GitRepository::discover(&root).and_then(|git| git.snapshot()) {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                return Err(interrupted_verification_error(
                    interruption_checkpoint.as_ref(),
                    runs.iter(),
                    &[],
                    &[],
                    &[],
                    "aggregate_snapshot",
                    &error.to_string(),
                )
                .context("capture aggregate verification snapshot"));
            }
        }
    } else {
        None
    };
    let mut run = match merge_verification_runs(runs) {
        Some(run) => run,
        None => {
            return Err(interrupted_verification_error(
                interruption_checkpoint.as_ref(),
                std::iter::empty(),
                &[],
                &[],
                &[],
                "aggregate_merge",
                "no verification runs available to merge",
            )
            .context("merge verification runs"));
        }
    };
    if archived_run.is_none() {
        run.receipt.max_concurrent_processes = process_concurrency.peak();
    }
    run.receipt.planning_elapsed_ms = planning_elapsed_ms;
    run.receipt.execution_elapsed_ms = execution_elapsed_ms;
    if let Some(final_snapshot) = aggregate_snapshot {
        run.receipt.git_calls = run
            .receipt
            .git_calls
            .saturating_add(final_snapshot.git_calls);
        run.receipt.files_read = run
            .receipt
            .files_read
            .saturating_add(final_snapshot.files_read);
        run.receipt.files_hashed = run
            .receipt
            .files_hashed
            .saturating_add(final_snapshot.files_hashed);
        run.final_snapshot = final_snapshot;
    }
    run.receipt.elapsed_ms = service_started.elapsed().as_millis();
    run.receipt.repository_id = Some(cockpit_repository::repository_id(&root).to_string());
    run.receipt.runtime_version = Some(runtime_context.runtime_version.clone());
    run.receipt.runtime_digest = Some(runtime_context.runtime_digest.to_string());
    let (initial_tier, final_tier, assurance, selection_reasons, escalations) = route
        .as_ref()
        .map(|route| {
            (
                route.actual_tier,
                route.actual_tier,
                route.actual_assurance,
                route
                    .policy_plan
                    .as_ref()
                    .map(|plan| plan.escalation_reasons.clone())
                    .unwrap_or_else(|| vec!["cli_route_stage_explicit".into()]),
                Vec::new(),
            )
        })
        .unwrap_or((
            VerificationTier::T0,
            VerificationTier::T0,
            EvidenceAssurance::SelfDeclared,
            vec!["cli_route_stage_explicit".into()],
            Vec::new(),
        ));
    let mut plan_receipt = cockpit_verification::VerificationPlanReceipt::new(
        stage,
        initial_tier,
        final_tier,
        assurance,
        selection_reasons,
        escalations,
    )
    .map_err(|error| anyhow::anyhow!(error))?;
    if let Some(route) = &route {
        plan_receipt.work_item_id = Some(route.work_item_id.clone());
        plan_receipt.repository_id = Some(cockpit_repository::repository_id(&root).to_string());
        plan_receipt.repository_snapshot_digest =
            Some(cockpit_repository::snapshot_digest(&run.final_snapshot)?.to_string());
        plan_receipt.base_revision = route.base_revision.clone();
        plan_receipt.affected_paths = route.affected_paths.clone();
        plan_receipt.dependency_confidence = Some(route.dependency_confidence);
        if let Some(plan) = &route.policy_plan {
            plan_receipt.required_tier = Some(plan.requirement.required_tier);
            plan_receipt.required_assurance = Some(plan.requirement.required_assurance);
            plan_receipt.policy_refs = plan.requirement.policy_refs.clone();
        }
    }
    plan_receipt.coverage_manifest = coverage_manifest;
    plan_receipt.executed_nodes = run
        .receipt
        .results
        .iter()
        .filter(|result| !result.reused)
        .map(|result| result.node_id.clone())
        .collect();
    plan_receipt.reused_nodes = run
        .receipt
        .results
        .iter()
        .filter(|result| result.reused)
        .map(|result| result.node_id.clone())
        .collect();
    plan_receipt.execution_elapsed_ms = run.receipt.execution_elapsed_ms;
    plan_receipt.planning_elapsed_ms = run.receipt.planning_elapsed_ms;
    plan_receipt.saved_executions = run.receipt.nodes_reused;
    plan_receipt.timeout_seconds = run.receipt.timeout_seconds;
    run.receipt.plan_receipt = Some(match frozen_plan.as_ref() {
        Some(plan) => plan.project_ordinary_plan_receipt(&run.receipt, &run.final_snapshot)?,
        None => plan_receipt,
    });
    let used_local_nodes = local_node_plan
        .iter()
        .filter_map(|d| d.candidate.as_ref())
        .filter(|candidate| {
            run.receipt.results.iter().any(|r| {
                r.node_id == candidate.node_id()
                    && r.reused
                    && r.receipt_id.as_deref() == candidate.projection()["nodeFactId"].as_str()
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    if !used_local_nodes.is_empty() {
        let mut final_local_phase = "local_node_snapshot";
        let final_local_check = (|| -> Result<()> {
            let current_snapshot = GitRepository::discover(&root)?.snapshot()?;
            if cockpit_repository::snapshot_digest(&current_snapshot)?
                != cockpit_repository::snapshot_digest(&run.final_snapshot)?
            {
                anyhow::bail!("source changed before local reuse finalization");
            }
            final_local_phase = "local_node_preconditions";
            cockpit_repository::require_verification_preconditions_with_caller(
                &root,
                work_item.as_deref().expect("WI local nodes"),
                &runtime_context,
                &current_snapshot,
                task_caller.as_ref(),
            )?;
            final_local_phase = "local_node_candidates";
            cockpit_repository::require_local_node_candidates_current_in_run(
                &root,
                &requests,
                &current_snapshot,
                &runtime_context,
                &used_local_nodes,
                local_run_identity.as_ref(),
            )?;
            Ok(())
        })();
        if let Err(error) = final_local_check {
            return Err(interrupted_verification_error(
                interruption_checkpoint.as_ref(),
                std::slice::from_ref(&run),
                &[],
                &[],
                &[],
                final_local_phase,
                &error.to_string(),
            ));
        }
    }
    reconcile_actual_local_node_projection(&mut planned_nodes, &run.receipt.results)?;
    let cost_observation = run.receipt.cost_observation();
    run.receipt.cost_observation = Some(cost_observation);
    let verification_receipt = serde_json::to_value(&run.receipt)?;
    let mut output = verification_receipt.clone();
    if archived_run.is_some() {
        output["currentInvocationProcessesSpawned"] = json!(process_concurrency.total_started());
    }
    output["runtimeVersion"] = serde_json::Value::String(runtime_context.runtime_version.clone());
    output["runtimeDigest"] = serde_json::Value::String(runtime_context.runtime_digest.to_string());
    output["plannedNodes"] = json!(planned_nodes);
    output["declaredCoverage"] = declared_coverage;
    output["diagnosticSummary"] = json!(cockpit_verification::summarize_diagnostics(
        &run.receipt.execution_records
    ));
    if !run.receipt.passed {
        let cleanup_unknown = run
            .receipt
            .execution_records
            .iter()
            .any(|record| record.cleanup_uncertainty.is_some());
        let failed_nodes = run
            .receipt
            .results
            .iter()
            .filter(|result| !result.passed)
            .map(|result| verification_failure_label(result, &run.receipt.execution_records))
            .collect::<Vec<_>>();
        if work_item.is_some() {
            let failure_coverage_description = serde_json::to_string(&json!({
                "message": if cleanup_unknown { "command results observed; cleanup unknown; formal verification pending" } else { "one or more verification nodes failed" },
                "declaredCoverage": output["declaredCoverage"],
            }))?;
            let attempt = persist_for_run(
                &initial_snapshot,
                if cleanup_unknown {
                    "cleanup_unknown"
                } else {
                    "execution_failed"
                },
                Some(if cleanup_unknown {
                    (
                        "verification_cleanup_unknown",
                        failure_coverage_description.as_str(),
                    )
                } else {
                    (
                        "verification_execution",
                        failure_coverage_description.as_str(),
                    )
                }),
                Some(&verification_receipt),
                None,
            );
            if let Err(error) = &attempt {
                eprintln!("could not persist failed verification attempt: {error}");
            }
        }
        println!("{}", serde_json::to_string_pretty(&output)?);
        if cleanup_unknown {
            anyhow::bail!(
                "command results recorded for {}; descendant cleanup is unknown and formal verification remains pending; structured attempt emitted",
                if failed_nodes.is_empty() {
                    "an unknown node".into()
                } else {
                    failed_nodes.join(", ")
                }
            );
        }
        let next = if work_item.is_some() {
            "Recheck the same Work Item with work-item status --repo <REPO> --id <ID> --json and follow its admitted action before retrying."
        } else {
            "Correct the failed check identified in the receipt, then repeat the same verify invocation."
        };
        anyhow::bail!(
            "verification command failed for {}; structured failure receipt emitted. {next}",
            if failed_nodes.is_empty() {
                "an unknown node".into()
            } else {
                failed_nodes.join(", ")
            }
        );
    }
    if let Some(work_item_id) = work_item.as_deref() {
        if partial_declaration_selection {
            let partial_coverage_description = serde_json::to_string(&output["declaredCoverage"])?;
            let execution_attempt = persist_for_run(
                &initial_snapshot,
                "execution_completed",
                Some((
                    "partial_declaration_coverage",
                    partial_coverage_description.as_str(),
                )),
                Some(&verification_receipt),
                None,
            )
            .context("persist verification attempt")?;
            if let Some(checkpoint) = interruption_checkpoint.as_ref() {
                output["localRunCompletion"] =
                    match checkpoint.record_local_run_completion(&execution_attempt) {
                        Ok(value) => {
                            json!({"state":"recorded","checkpointId":value["checkpointId"]})
                        }
                        Err(_) => json!({"state":"unavailable","reusePermitted":false}),
                    };
            }
            println!("{}", serde_json::to_string_pretty(&output)?);
            return Ok(());
        }
        if archived_recovery {
            let execution_attempt = persist_for_run(
                &initial_snapshot,
                "execution_completed",
                None,
                Some(&verification_receipt),
                None,
            )
            .context("persist verification attempt")?;
            let execution_attempt_id = execution_attempt["attemptId"]
                .as_str()
                .context("persisted verification attempt has no identity")?
                .to_owned();
            let recording_snapshot = cockpit_repository::verification_recording_snapshot(
                &initial_snapshot,
                &run.final_snapshot,
            );
            if let Err(error) = cockpit_repository::record_archived_verification_recovery_from_run(
                &root,
                work_item_id,
                &cockpit_repository::ArchivedVerificationRecoveryRequest {
                    reason: "refresh archived source evidence after reviewed Runtime integration changes".into(),
                    actor: "runtime:ai-cockpit".into(),
                    authority_source: "current Work Item Contract and reviewed recovery invocation".into(),
                    evidence_refs: vec![format!(
                        ".ai/evidence/{work_item_id}.verification.json"
                    )],
                    policy_refs: route
                        .as_ref()
                        .and_then(|route| route.policy_plan.as_ref())
                        .map(|plan| plan.requirement.policy_refs.clone())
                        .unwrap_or_default(),
                    verification_receipt: verification_receipt.clone(),
                },
                &runtime_context,
                &recording_snapshot,
                task_caller.as_ref(),
                archived_run.as_ref(),
            ) {
                let recovery_attempt = persist_for_run(
                    &initial_snapshot,
                    "formal_receipt_rejected",
                    Some(("formal_receipt", &error.to_string())),
                    Some(&verification_receipt),
                    Some(&execution_attempt_id),
                );
                if let Err(persist_error) = recovery_attempt {
                    eprintln!("could not persist receipt rejection attempt: {persist_error}");
                }
                anyhow::bail!("record archived verification recovery: {error}");
            }
            if let Some(checkpoint) = interruption_checkpoint.as_ref() {
                output["localRunCompletion"] =
                    match checkpoint.record_local_run_completion(&execution_attempt) {
                        Ok(value) => {
                            json!({"state":"recorded","checkpointId":value["checkpointId"]})
                        }
                        Err(_) => json!({"state":"unavailable","reusePermitted":false}),
                    };
            }
        } else {
            let aggregate = cockpit_repository::aggregate_bound_ordinary(
                &root,
                frozen_plan
                    .as_ref()
                    .context("ordinary verification missing frozen plan")?,
                &requests,
                &runtime_context,
                task_caller.as_ref(),
                bound_runs,
            )
            .map_err(|(error, _)| anyhow::anyhow!("ordinary execution outcome binding: {error}"))?;
            let local_run_completion = match cockpit_repository::record_bound_ordinary_handoff(
                cockpit_repository::BoundOrdinaryHandoffInput {
                    root: &root,
                    work_item_id,
                    initial_snapshot: &initial_snapshot,
                    runtime: &runtime_context,
                    caller: task_caller.as_ref(),
                    checkpoint: interruption_checkpoint.as_ref(),
                    aggregate,
                    finalized: &run,
                },
            ) {
                Ok(completion) => completion,
                Err(cockpit_repository::DeclaredVerificationHandoffError::SerializeReceipt(
                    error,
                )) => return Err(error.into()),
                Err(cockpit_repository::DeclaredVerificationHandoffError::PersistAttempt(
                    error,
                )) => return Err(anyhow::anyhow!("persist verification attempt: {error}")),
                Err(
                    cockpit_repository::DeclaredVerificationHandoffError::MissingAttemptIdentity,
                ) => {
                    return Err(anyhow::anyhow!(
                        "persisted verification attempt has no identity"
                    ));
                }
                Err(cockpit_repository::DeclaredVerificationHandoffError::RecordEvidence {
                    error,
                    rejection_attempt_error,
                }) => {
                    if let Some(persist_error) = rejection_attempt_error {
                        eprintln!("could not persist receipt rejection attempt: {persist_error}");
                    }
                    return Err(anyhow::anyhow!("record verification evidence: {error}"));
                }
            };
            if let Some(completion) = local_run_completion {
                output["localRunCompletion"] = completion;
            }
            drop(interruption_checkpoint);
            cockpit_repository::observe_core_source_coverage(
                &root,
                work_item_id,
                &run.receipt,
                &run.final_snapshot,
                &runtime_context,
                task_caller.as_ref(),
            );
        }
    }
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

#[derive(Default)]
pub(super) struct ProcessConcurrencyObservation {
    pub(super) active: AtomicUsize,
    pub(super) peak: AtomicUsize,
    pub(super) started: AtomicUsize,
}

impl ProcessConcurrencyObservation {
    pub(super) fn observe(&self, started: bool) -> std::result::Result<(), String> {
        if started {
            let active = self.active.fetch_add(1, Ordering::AcqRel).saturating_add(1);
            self.peak.fetch_max(active, Ordering::AcqRel);
            self.started.fetch_add(1, Ordering::AcqRel);
            return Ok(());
        }

        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                active.checked_sub(1)
            })
            .map(|_| ())
            .map_err(|_| "verification process completed without a matching start event".into())
    }

    pub(super) fn peak(&self) -> usize {
        self.peak.load(Ordering::Acquire)
    }

    pub(super) fn total_started(&self) -> usize {
        self.started.load(Ordering::Acquire)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum VerificationBatchDisposition {
    Complete,
    NodeOnlyFault,
    RunWideFault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VerificationBatchStop {
    pub(super) next: usize,
    pub(super) snapshot_unconfirmed: bool,
}

pub(super) fn verification_worker_fault_disposition(
    error: &cockpit_repository::ObserverError,
) -> VerificationBatchDisposition {
    if error.is_node_only_verification_checkpoint_failure() {
        VerificationBatchDisposition::NodeOnlyFault
    } else {
        VerificationBatchDisposition::RunWideFault
    }
}

pub(super) fn run_independent_verification_batches<T>(
    requests: &[T],
    workers: usize,
    mut execute: impl FnMut(&[T]) -> VerificationBatchDisposition,
    mut snapshot_is_current: impl FnMut() -> bool,
) -> Option<VerificationBatchStop> {
    let mut next = 0;
    for batch in requests.chunks(workers.max(1)) {
        let disposition = execute(batch);
        next += batch.len();
        match disposition {
            VerificationBatchDisposition::Complete => {}
            VerificationBatchDisposition::RunWideFault => {
                return Some(VerificationBatchStop {
                    next,
                    snapshot_unconfirmed: false,
                });
            }
            VerificationBatchDisposition::NodeOnlyFault
                if next == requests.len() || snapshot_is_current() => {}
            VerificationBatchDisposition::NodeOnlyFault => {
                return Some(VerificationBatchStop {
                    next,
                    snapshot_unconfirmed: true,
                });
            }
        }
    }
    None
}

pub(super) fn interrupted_verification_error<'a>(
    checkpoint: Option<&cockpit_repository::VerificationRunCheckpoint>,
    runs: impl IntoIterator<Item = &'a cockpit_repository::RepositoryVerificationRun>,
    unavailable: &[(String, String)],
    unstarted: &[String],
    unvalidated_observations: &[serde_json::Value],
    phase: &str,
    message: &str,
) -> anyhow::Error {
    let receipts = runs.into_iter().map(|run| &run.receipt).collect::<Vec<_>>();
    let interruption = checkpoint
        .map(|checkpoint| {
            checkpoint.interruption_facts(&receipts, unavailable, unstarted, phase, message)
        })
        .transpose();
    let (interruption, facts_error) = match interruption {
        Ok(value) => (serde_json::json!(value), None),
        Err(error) => (serde_json::Value::Null, Some(error.to_string())),
    };
    let persisted = checkpoint
        .map(|checkpoint| {
            checkpoint.record_interrupted(&receipts, unavailable, unstarted, phase, message)
        })
        .transpose();
    let (checkpoint_value, persistence_error) = match persisted {
        Ok(value) => (serde_json::json!(value), None),
        Err(error) => (serde_json::Value::Null, Some(error.to_string())),
    };
    let output = serde_json::json!({
        "state": "partial", "passed": false, "phase": phase,
        "diagnostic": message, "completedReceipts": receipts,
        "postExecutionIdentityValidated": false,
        "unavailableNodes": unavailable.iter().map(|(node, error)| serde_json::json!({
            "nodeId": node, "executionState": "unknown", "diagnostic": error,
        })).collect::<Vec<_>>(),
        "unstartedNodes": unstarted,
        "interruption": interruption, "interruptionFactsError": facts_error,
        "unvalidatedExecutionObservations": unvalidated_observations,
        "checkpoint": checkpoint_value, "checkpointPersistenceError": persistence_error,
    });
    match serde_json::to_string_pretty(&output) {
        Ok(text) => println!("{text}"),
        Err(error) => eprintln!("could not serialize partial verification output: {error}"),
    }
    match persistence_error {
        Some(error) => {
            anyhow::anyhow!("{message}; interruption checkpoint publication failed: {error}")
        }
        None => anyhow::anyhow!("{message}"),
    }
}

pub(super) fn merge_verification_runs(
    runs: Vec<cockpit_repository::RepositoryVerificationRun>,
) -> Option<cockpit_repository::RepositoryVerificationRun> {
    cockpit_repository::merge_raw_verification_runs(runs)
}

pub(super) fn valid_cli_git_object_id(value: &str) -> bool {
    cockpit_core::lower_hex::has_width(value, &[40, 64])
}

pub(super) fn concurrent_phase_elapsed(durations: impl IntoIterator<Item = u128>) -> u128 {
    durations.into_iter().max().unwrap_or_default()
}

pub(super) fn resolve_execution_node_selection(
    inventory: &[String],
    declarations: &std::collections::BTreeMap<String, Vec<String>>,
    selected: &[String],
) -> Result<Vec<String>> {
    let mut wanted = std::collections::BTreeSet::new();
    for id in selected {
        let targets = if let Some(targets) = declarations.get(id) {
            if targets.is_empty() || (inventory.contains(id) && targets != &vec![id.clone()]) {
                anyhow::bail!("empty or ambiguous declaration expansion: {id}");
            }
            targets.clone()
        } else if inventory.contains(id) {
            vec![id.clone()]
        } else {
            anyhow::bail!("unknown declared or execution node ID: {id}");
        };
        for target in targets {
            if !inventory.contains(&target) || !wanted.insert(target) {
                anyhow::bail!("duplicate or overlapping node selection: {id}");
            }
        }
    }
    Ok(inventory
        .iter()
        .filter(|id| selected.is_empty() || wanted.contains(*id))
        .cloned()
        .collect())
}

pub(super) fn select_declared_nodes(
    requests: Vec<RepositoryVerificationRequest>,
    selected: &[String],
) -> Result<Vec<RepositoryVerificationRequest>> {
    let mut inventory = std::collections::BTreeSet::new();
    for request in &requests {
        if !inventory.insert(request.node_id.clone()) {
            anyhow::bail!("duplicate canonical declared node ID");
        }
    }
    let mut wanted = std::collections::BTreeSet::new();
    for id in selected {
        if !inventory.contains(id) || !wanted.insert(id.clone()) {
            anyhow::bail!("unknown or duplicate declared node ID: {id}");
        }
    }
    Ok(requests
        .into_iter()
        .filter(|r| selected.is_empty() || wanted.contains(&r.node_id))
        .collect())
}

pub(super) fn reconcile_actual_local_node_projection(
    planned_nodes: &mut [serde_json::Value],
    results: &[cockpit_verification::VerificationResult],
) -> anyhow::Result<()> {
    for node in planned_nodes {
        if let Some(result) = results.iter().find(|r| node["nodeId"] == r.node_id) {
            let local_used = result.reused
                && node["localNodeEvidence"]["nodeFactId"].as_str() == result.receipt_id.as_deref();
            if !local_used {
                let object = node.as_object_mut().expect("native planned node");
                if object.remove("localNodeEvidence").is_some() {
                    object.insert(
                        "localNodeReuseReason".into(),
                        json!("planned_candidate_not_used"),
                    );
                }
                object.remove("localNodeCostCompleteness");
                object.insert(
                    "reuseAuthorization".into(),
                    json!(if result.reused {
                        "profile_authorized"
                    } else {
                        "executed"
                    }),
                );
            }
            node["action"] = serde_json::to_value(&result.action)?;
            node["state"] = serde_json::to_value(&result.state)?;
            node["reason"] = json!(result.reason);
            node["satisfiedBy"] = serde_json::to_value(&result.satisfied_by)?;
            node["receiptId"] = json!(result.receipt_id);
        }
    }

    Ok(())
}
