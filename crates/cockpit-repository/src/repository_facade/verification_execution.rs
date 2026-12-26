use super::*;

#[derive(Default)]
pub(crate) struct OptionalCachePublication {
    pub(crate) files_read: usize,
    pub(crate) unavailable: bool,
}

pub(crate) fn apply_optional_receipt_cache(
    receipt: &mut cockpit_verification::VerificationReceipt,
    binding_current: bool,
    mut persist: impl FnMut(
        &cockpit_evidence::ReusableReceipt,
    ) -> Result<ReceiptStoreWrite, ObserverError>,
) -> OptionalCachePublication {
    use verification_cache_rule::visible_cache_receipt_id;

    let mut publication = OptionalCachePublication::default();
    let had_candidates = !receipt.receipt_candidates.is_empty();
    let mut persisted_by_node = BTreeMap::<String, BTreeSet<String>>::new();
    receipt.receipt_candidates.retain(|candidate| {
        if !binding_current {
            return false;
        }
        match persist(candidate) {
            Ok(write) => {
                publication.files_read += write.files_read;
                persisted_by_node
                    .entry(candidate.node_id.clone())
                    .or_default()
                    .insert(candidate.receipt_id.clone());
                true
            }
            Err(_) => {
                publication.unavailable = true;
                false
            }
        }
    });
    for result in &mut receipt.results {
        if !visible_cache_receipt_id!(
            result.reused,
            binding_current,
            result.receipt_id.as_deref(),
            result.node_id.as_str(),
            &persisted_by_node
        ) {
            result.receipt_id = None;
            if !binding_current && had_candidates {
                result.reason = "post_execution_binding_drift".into();
            }
        }
    }
    publication
}

pub(crate) struct PreparedRepositoryVerificationCommand {
    pub(crate) command: cockpit_verification::VerificationCommand,
    pub(crate) execution_identity: Option<execution_context::ResolvedExecutableIdentity>,
    frozen_execution_identity: Option<Arc<execution_context::ResolvedExecutableIdentity>>,
    pub(crate) context_input: VerificationContextInput,
    pub(crate) authorized_binding: Option<(ReceiptStoreBinding, VerificationReuseAuthorization)>,
    pub(crate) store_files_read: usize,
    pub(crate) store_unavailable_reason: Option<String>,
    pub(crate) executable_files_read: usize,
    pub(crate) executable_files_hashed: usize,
    pub(crate) reuse_authorization: String,
    #[cfg(all(test, unix, not(target_os = "macos")))]
    pub(crate) candidate_loaded: bool,
}

pub(crate) fn prepare_repository_verification_command(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
) -> Result<PreparedRepositoryVerificationCommand, ObserverError> {
    prepare_repository_verification_command_with_frozen(root, request, snapshot, None)
}

pub(crate) fn prepare_repository_verification_command_with_frozen(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    frozen_execution_identity: Option<Arc<execution_context::ResolvedExecutableIdentity>>,
) -> Result<PreparedRepositoryVerificationCommand, ObserverError> {
    if let Some(identity) = frozen_execution_identity.as_deref()
        && identity.execution(&request.args).is_none()
    {
        return Err(ObserverError::State {
            path: root.into(),
            message: "verification_executable_execution_tuple_unavailable".into(),
        });
    }
    let mut store_files_read = 0;
    let mut store_unavailable_reason = None;
    let execution_identity = if frozen_execution_identity.is_none() {
        resolved_executable_identity(root, &request.program)
    } else {
        None
    };
    let effective_execution_identity = frozen_execution_identity
        .as_deref()
        .or(execution_identity.as_ref());
    if effective_execution_identity.is_none()
        && execution_context::executable_link_unconfirmed(root, &request.program)
    {
        return Err(ObserverError::State {
            path: root.into(),
            message: "verification_executable_link_unconfirmed".into(),
        });
    }
    let mut executable_files_read = execution_identity
        .as_ref()
        .map_or(0, |identity| identity.components.len());
    let mut executable_files_hashed = executable_files_read;
    let base_command = execution_context::with_identity_environment(
        build_repository_verification_command(
            root,
            request,
            frozen_execution_identity.as_deref(),
            match &request.policy {
                RepositoryVerificationPolicy::ProfileAuthorized => {
                    cockpit_verification::VerificationReusePolicy::Reusable
                }
                RepositoryVerificationPolicy::NeverReuse => {
                    cockpit_verification::VerificationReusePolicy::NeverReuse
                }
                RepositoryVerificationPolicy::Protected(class) => {
                    cockpit_verification::VerificationReusePolicy::Protected(class.clone())
                }
            },
        ),
        root,
        request,
        effective_execution_identity,
    );
    let context_input = VerificationContextInput {
        program: request.program.clone(),
        args: request.args.clone(),
        command_digest: base_command.command_digest(),
        scope: request.scope.clone(),
        stage: request.stage.clone(),
        runner: request.runner.clone(),
        runtime_digest: request.runtime_digest.clone(),
        base_commit: request.base_commit.clone(),
    };
    let mut authorized_binding = None;
    #[cfg(all(test, unix, not(target_os = "macos")))]
    let mut candidate_loaded = false;
    let mut reuse_authorization = match request.policy {
        RepositoryVerificationPolicy::ProfileAuthorized => "denied:unknown".into(),
        RepositoryVerificationPolicy::NeverReuse => "not_requested".into(),
        RepositoryVerificationPolicy::Protected(_) => "protected".into(),
    };
    let command = if request.policy == RepositoryVerificationPolicy::ProfileAuthorized
        && request.work_item_id.is_some()
        && crate::verification_input_observation::has_explicit_input_obligation(root, request)
    {
        reuse_authorization = "denied:explicit_input_closure_unknown".into();
        build_repository_verification_command(
            root,
            request,
            effective_execution_identity,
            cockpit_verification::VerificationReusePolicy::NeverReuse,
        )
    } else if request.policy == RepositoryVerificationPolicy::ProfileAuthorized {
        let mut assessment_cost = VerificationIdentityCost::default();
        let assessment = assess_verification_reuse_measured(
            root,
            snapshot,
            &context_input,
            effective_execution_identity,
            &mut assessment_cost,
        );
        executable_files_read = executable_files_read.saturating_add(assessment_cost.files_read);
        executable_files_hashed =
            executable_files_hashed.saturating_add(assessment_cost.files_hashed);
        match assessment {
            Ok(VerificationReuseAssessment::Authorized(authorization)) => {
                let authorization = *authorization;
                let context = authorization.context.clone();
                let binding = ReceiptStoreBinding {
                    repository_id: repository_id(root).to_string(),
                    profile_digest: context.profile_digest.clone(),
                    node_id: request.node_id.clone(),
                };
                let candidate = match load_reusable_receipt(root, &binding) {
                    Ok(ReceiptStoreLoad::Candidate {
                        receipt,
                        files_read,
                    }) => {
                        store_files_read += files_read;
                        Some(*receipt)
                    }
                    Ok(ReceiptStoreLoad::Unavailable { reason, files_read }) => {
                        store_files_read += files_read;
                        store_unavailable_reason = Some(reason);
                        None
                    }
                    Err(_) => {
                        store_unavailable_reason = Some("optional_cache_read_unavailable".into());
                        None
                    }
                };
                #[cfg(all(test, unix, not(target_os = "macos")))]
                let candidate_loaded_here = candidate.is_some();
                reuse_authorization = "authorized".into();
                authorized_binding = Some((binding, authorization));
                #[cfg(all(test, unix, not(target_os = "macos")))]
                {
                    candidate_loaded = candidate_loaded_here;
                }
                build_repository_verification_command(
                    root,
                    request,
                    effective_execution_identity,
                    cockpit_verification::VerificationReusePolicy::Reusable,
                )
                .with_reuse_candidate(candidate, context)
            }
            Ok(VerificationReuseAssessment::Denied { reason }) => {
                reuse_authorization = format!("denied:{reason}");
                execution_context::with_identity_environment(
                    build_repository_verification_command(
                        root,
                        request,
                        frozen_execution_identity.as_deref(),
                        cockpit_verification::VerificationReusePolicy::NeverReuse,
                    ),
                    root,
                    request,
                    effective_execution_identity,
                )
            }
            Err(error) => {
                reuse_authorization = format!("denied:identity_error:{error}");
                execution_context::with_identity_environment(
                    build_repository_verification_command(
                        root,
                        request,
                        frozen_execution_identity.as_deref(),
                        cockpit_verification::VerificationReusePolicy::NeverReuse,
                    ),
                    root,
                    request,
                    effective_execution_identity,
                )
            }
        }
    } else {
        base_command
    };
    Ok(PreparedRepositoryVerificationCommand {
        command,
        execution_identity,
        frozen_execution_identity,
        context_input,
        authorized_binding,
        store_files_read,
        store_unavailable_reason,
        executable_files_read,
        executable_files_hashed,
        reuse_authorization,
        #[cfg(all(test, unix, not(target_os = "macos")))]
        candidate_loaded,
    })
}

pub fn plan_repository_verification_action(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    now_epoch_seconds: i64,
) -> Result<serde_json::Value, ObserverError> {
    validate_verification_request(root, request)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let snapshot_root = fs::canonicalize(&snapshot.root).map_err(|source| ObserverError::Read {
        path: snapshot.root.clone(),
        source,
    })?;
    if root != snapshot_root {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let prepared = prepare_repository_verification_command(&root, request, snapshot)?;
    let plan =
        cockpit_verification::plan_verification_commands(vec![prepared.command], now_epoch_seconds)
            .map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
    let planned = plan
        .commands()
        .first()
        .ok_or_else(|| ObserverError::State {
            path: root.clone(),
            message: "verification plan unexpectedly contained no node".into(),
        })?;
    let profile_digest = prepared
        .authorized_binding
        .as_ref()
        .map(|(binding, _)| binding.profile_digest.clone());
    let snapshot_digest = snapshot_digest(snapshot).map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    Ok(serde_json::json!({
        "nodeId": planned.command.id,
        "program": request.program,
        "args": request.args,
        "dependencies": planned.command.dependencies,
        "action": planned.action,
        "state": planned.state,
        "reason": planned.reason.code(),
        "bindingMismatches": planned.binding_mismatches,
        "receiptId": planned.receipt_id,
        "satisfiedBy": planned.satisfied_by,
        "reuseAuthorization": prepared.reuse_authorization,
        "timeoutSeconds": planned.command.timeout_seconds(),
        "identityBinding": {
            "repositoryId": repository_id(&root).to_string(),
            "repositorySnapshotDigest": snapshot_digest.to_string(),
            "runtimeDigest": request.runtime_digest,
            "commandDigest": planned.command.command_digest(),
            "profileDigest": profile_digest,
        },
        "planningElapsedMs": plan.planning_elapsed_ms(),
    }))
}

#[cfg(all(test, unix, not(target_os = "macos")))]
pub(crate) fn run_repository_verification_with_post_prepare<H>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    post_prepare: H,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    H: FnOnce(&PreparedRepositoryVerificationCommand),
{
    run_repository_verification_inner(
        root,
        request,
        |_node_id, _process_id, _started| Ok(()),
        post_prepare,
        RepositoryVerificationExecutionOptions::default(),
    )
}

pub fn run_repository_verification_with_archived_recovery<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    process_observer: F,
    supervisor: cockpit_verification::VerificationSupervisorLaunch,
    permit: &ArchivedVerificationRunPermit,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    run_repository_verification_inner(
        root,
        request,
        process_observer,
        |_| {},
        RepositoryVerificationExecutionOptions {
            task: Some((runtime, caller)),
            supervisor: Some(supervisor),
            archived: Some(permit),
            ..Default::default()
        },
    )
}

pub(crate) const VERIFICATION_DISPATCH_FILE_KIND: &str = "verification-dispatch";

pub(crate) const VERIFICATION_DISPATCH_ADMITTED: &str = "dispatch_admitted";

fn attach_ordinary_input_observation(
    root: &Path,
    request: &RepositoryVerificationRequest,
    permit: &crate::verification_use_case::FrozenDeclaredExecutionNode,
    command_digest: &str,
    before: cockpit_verification::InputObservations,
    executable_digest_before: Option<String>,
    receipt: &mut cockpit_verification::VerificationReceipt,
) -> Result<(), ObserverError> {
    if receipt.processes_spawned == 0 {
        return Ok(());
    }
    let after =
        crate::verification_input_observation::observe_declared_request(root, request, |path| {
            permit.allows_observed_path(path)
        });
    let observation = cockpit_verification::PartialExecutionObservation {
        schema_version: 1,
        inputs_before: before,
        inputs_after: after,
        executable_digest_before,
        executable_digest_after: execution_context::observed_executable_digest(
            root,
            &request.program,
        ),
        effects: Vec::new(),
    };
    crate::verification_input_observation::attach_single_node_partial_observation(
        receipt,
        &request.node_id,
        command_digest,
        observation,
    )
    .map_err(|message| ObserverError::State {
        path: root.into(),
        message: message.into(),
    })
}

pub(crate) fn repository_task_start_gate(
    root: &Path,
    request: &RepositoryVerificationRequest,
    task_context: Option<(
        &RuntimeContext,
        Option<&cockpit_protocol::TaskAuthorizationCaller>,
    )>,
    planned_timeout: u64,
    checkpoint: Option<Arc<lifecycle::VerificationExecutionCheckpoint>>,
    archived: Option<(
        ArchivedVerificationRunPermit,
        Arc<lifecycle::ArchivedVerificationNode>,
    )>,
    declared_node: Option<crate::verification_use_case::FrozenDeclaredExecutionNode>,
) -> cockpit_verification::ProcessStartGate {
    let root = root.to_path_buf();
    let request = request.clone();
    let task_context = task_context.map(|(runtime, caller)| (runtime.clone(), caller.cloned()));
    Arc::new(move |node_id, spawn| {
        if node_id != request.node_id {
            return Err("unexpected task verification node".into());
        }
        let Some(wi) = request.work_item_id.as_deref() else {
            return spawn();
        };
        let guard = acquire_lifecycle_lock(&root, wi).map_err(|e| e.to_string())?;
        if let Some((permit, node)) = &archived {
            let (runtime, caller) = task_context
                .as_ref()
                .ok_or("archived verification lacks current authorization context")?;
            let snapshot = cockpit_git::GitRepository::discover(&root)
                .and_then(|git| git.snapshot())
                .map_err(|e| e.to_string())?;
            permit
                .require_current(&root, runtime, caller.as_ref(), &snapshot)
                .map_err(|e| e.to_string())?;
            guard
                .require_subject(&root, wi)
                .map_err(|e| e.to_string())?;
            node.claim_dispatch().map_err(|e| e.to_string())?;
            return spawn();
        }
        let (runtime, caller) = task_context
            .as_ref()
            .ok_or("declared verification lacks current authorization context")?;
        lifecycle::require_protected_archived_verification_start_under_lock(
            &root,
            wi,
            runtime,
            caller.as_ref(),
        )
        .map_err(|e| e.to_string())?;
        declared_node
            .as_ref()
            .ok_or("verification requires a frozen declared execution Permit")?
            .require_current(&root, &request)
            .map_err(|error| error.to_string())?;
        task_authorization::require_declared_task_command(
            &root,
            &request,
            runtime,
            caller.as_ref(),
        )
        .map_err(|e| e.to_string())?;
        if task_authorization::task_policy_configured(&root, wi).map_err(|e| e.to_string())? {
            require_current_action_admission_with_caller(
                &root,
                wi,
                "run_verification",
                runtime,
                caller.as_ref(),
            )
            .map_err(|e| e.to_string())?;
            let available = task_authorization::task_authorization_timeout(
                &root,
                wi,
                runtime,
                caller.as_ref(),
                planned_timeout,
            )
            .map_err(|e| e.to_string())?;
            if available < planned_timeout {
                return Err(format!(
                    "task_authorization_remaining_time_requires_fresh_bounded_plan: planned={planned_timeout}s, remaining={available}s"
                ));
            }
        }
        guard
            .require_subject(&root, wi)
            .map_err(|e| e.to_string())?;
        require_prior_verification_terminal_for_restart(&root, wi, node_id)
            .map_err(|e| e.to_string())?;
        guard
            .require_subject(&root, wi)
            .map_err(|e| e.to_string())?;
        if let Some(checkpoint) = &checkpoint {
            checkpoint.claim_dispatch().map_err(|e| e.to_string())?;
        }
        spawn()
    })
}

pub(crate) fn require_prior_verification_terminal_for_restart(
    root: &Path,
    work_item_id: &str,
    node_id: &str,
) -> Result<(), ObserverError> {
    use verification_restart_rule::{ExactNodeRestart, RestartCustody, RestartTerminal};

    let held = |reason: &str| ObserverError::State {
        path: root.join(".ai/evidence"),
        message: format!(
            "verification_restart_held:{node_id}: {reason}; recheck the original attempt with work-item outcome --repo <repo> --id {work_item_id} --json (MCP work_item_outcome); do not repeat the node; independent Work Items can continue"
        ),
    };
    let admit = |facts: ExactNodeRestart, reason: &str| {
        if facts.allows() {
            Ok(())
        } else {
            Err(held(reason))
        }
    };
    let unconfirmed = ExactNodeRestart::Established {
        terminal: RestartTerminal::Unconfirmed,
        custody: RestartCustody::Unconfirmed,
    };
    let mut observed = ExactNodeRestart::NoEstablishedDispatch;
    let report = lifecycle::work_item_process_cleanup_report(root, work_item_id)?;
    if report["evidenceScope"] != lifecycle::ACTIVE_PROCESS_CLEANUP_SCOPE {
        return Err(held(
            "archived cleanup observations cannot authorize another execution",
        ));
    }
    let entries = report["entries"]
        .as_array()
        .ok_or_else(|| held("invalid process observations"))?;
    if (entries.is_empty() && report["state"] == "unknown")
        || entries
            .iter()
            .any(|entry| entry["nodeId"].as_str().is_none_or(str::is_empty))
    {
        return Err(held("invalid process observations"));
    }
    let starts = entries
        .iter()
        .filter(|entry| entry["nodeId"] == node_id)
        .collect::<Vec<_>>();
    if let Some(start) = starts.iter().find(|entry| {
        entry["state"] != "direct_child_reaped"
            || entry["directChildReaped"] != true
            || !entry["cleanupUncertainty"].is_null()
    }) {
        let id = start["executionId"]
            .as_str()
            .filter(|value| value.parse::<Digest>().is_ok())
            .unwrap_or("unknown");
        admit(
            unconfirmed,
            &format!("prior execution {id} has unconfirmed owned custody"),
        )?;
    }
    let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
    let open_evidence = || {
        let ai = evidence_store::open_cap_directory_nofollow_strict(
            &pinned.directory()?,
            ".ai",
            &root.join(".ai"),
        )?;
        evidence_store::open_optional_cap_directory_nofollow(
            &ai,
            "evidence",
            &root.join(".ai/evidence"),
        )
    };
    let Some(evidence) = open_evidence()? else {
        pinned.require_current()?;
        return admit(
            if starts.is_empty() {
                observed
            } else {
                unconfirmed
            },
            "prior owned process evidence directory unavailable",
        );
    };
    let dispatches = lifecycle::read_local_json_directory(
        root,
        &evidence,
        &format!("{work_item_id}.{VERIFICATION_DISPATCH_FILE_KIND}."),
    )
    .map_err(|error| held(&error.to_string()))?;
    let repo = repository_id(root).to_string();
    let mut claimed = BTreeMap::new();
    for dispatch in &dispatches {
        let Some([command]) = dispatch["commands"].as_array().map(Vec::as_slice) else {
            return Err(held("invalid prior dispatch command binding"));
        };
        let Some(claimed_node) = command["nodeId"].as_str().filter(|id| !id.is_empty()) else {
            return Err(held("invalid prior dispatch node identity"));
        };
        let Some(execution_id) = dispatch["executionId"]
            .as_str()
            .filter(|id| id.parse::<Digest>().is_ok())
        else {
            return Err(held("invalid prior dispatch attempt identity"));
        };
        if dispatch["kind"] != "verification_execution_checkpoint"
            || dispatch["state"] != VERIFICATION_DISPATCH_ADMITTED
            || dispatch["repositoryId"] != repo
            || dispatch["workItemId"] != work_item_id
            || !dispatch["processesSpawned"].is_null()
            || !dispatch["receipt"].is_null()
            || dispatch["executionRecords"]
                .as_array()
                .is_none_or(|records| !records.is_empty())
        {
            return Err(held("invalid prior dispatch observation"));
        }
        if claimed_node != node_id {
            continue;
        }
        if claimed.insert(execution_id, dispatch).is_some() {
            return Err(held("conflicting prior dispatch observations"));
        }
        if !starts
            .iter()
            .any(|start| start["executionId"] == execution_id)
        {
            let checkpoint = dispatch["checkpointId"]
                .as_str()
                .and_then(|id| id.strip_prefix("sha256:"))
                .ok_or_else(|| held("invalid prior dispatch checkpoint"))?;
            admit(
                unconfirmed,
                &format!(
                    "dispatch {execution_id} was admitted but has no owner observation or confirmed terminal result; execution and cleanup are unknown; preserve .ai/evidence/{work_item_id}.{VERIFICATION_DISPATCH_FILE_KIND}.{checkpoint}.json for inspection"
                ),
            )?;
        }
    }
    let observations = lifecycle::read_local_json_directory(
        root,
        &evidence,
        &format!("{work_item_id}.verification-attempt."),
    )
    .map_err(|error| held(&error.to_string()))?;
    let mut by_execution = BTreeMap::<&str, Vec<&serde_json::Value>>::new();
    for observation in &observations {
        if observation["kind"] == "verification_execution_checkpoint"
            && let Some(id) = observation["executionId"]
                .as_str()
                .filter(|id| id.parse::<Digest>().is_ok())
        {
            by_execution.entry(id).or_default().push(observation);
        }
    }
    let mut seen = BTreeSet::new();
    for entry in starts {
        let Some(execution_id) = entry["executionId"]
            .as_str()
            .filter(|value| value.parse::<Digest>().is_ok())
        else {
            return Err(held("prior execution identity is unavailable"));
        };
        if !seen.insert(execution_id) {
            return Err(held("conflicting prior owned process observations"));
        }
        let owned_custody = by_execution.get(execution_id).and_then(|observations| {
            bound_prior_verification_terminal(
                observations,
                &repo,
                work_item_id,
                node_id,
                entry,
                claimed.get(execution_id).copied(),
            )
        });
        observed = match owned_custody {
            Some(custody) => ExactNodeRestart::Established {
                terminal: RestartTerminal::Bound,
                custody,
            },
            None => unconfirmed,
        };
        admit(
            observed,
            &format!(
                "prior execution {execution_id} has no exact observed terminal result with owned cleanup"
            ),
        )?;
    }
    for (id, observations) in by_execution {
        if seen.contains(id) || claimed.contains_key(id) {
            continue;
        }
        for prepared in observations
            .iter()
            .filter(|item| item["state"] == "execution_prepared")
        {
            let observed = observations
                .iter()
                .filter(|item| item["state"] == "node_execution_completed")
                .any(|completion| {
                    bound_prior_verification_started_record(
                        prepared,
                        completion,
                        &repo,
                        work_item_id,
                        node_id,
                        None,
                    )
                    .is_some()
                });
            if observed {
                admit(
                    unconfirmed,
                    &format!(
                        "legacy observed dispatch {id} has no corroborating owned cleanup observation"
                    ),
                )?;
            }
        }
    }
    pinned.require_current()?;
    if open_evidence()?
        .map(|current| legacy_closeout_source::directory_identity(root, &current))
        .transpose()?
        != Some(legacy_closeout_source::directory_identity(root, &evidence)?)
    {
        return Err(held(
            "verification evidence directory changed during observation",
        ));
    }
    admit(observed, "prior dispatch cannot be released")
}

pub(crate) fn bound_prior_verification_terminal(
    observations: &[&serde_json::Value],
    repository: &str,
    work_item_id: &str,
    node_id: &str,
    start: &serde_json::Value,
    dispatch: Option<&serde_json::Value>,
) -> Option<verification_restart_rule::RestartCustody> {
    use cockpit_verification::ObservedCommandResult;
    use verification_restart_rule::RestartCustody;
    let mut prepared = None;
    let mut completed = None;
    for &evidence in observations {
        let slot = match evidence["state"].as_str() {
            Some("execution_prepared") => &mut prepared,
            Some("node_execution_completed") => &mut completed,
            _ => return None,
        };
        if slot.replace(evidence).is_some() {
            return None;
        }
    }
    let (Some(prepared), Some(completed)) = (prepared, completed) else {
        return None;
    };
    if prepared["runtimeDigest"] != start["runtimeDigest"] {
        return None;
    }
    let record = bound_prior_verification_started_record(
        prepared,
        completed,
        repository,
        work_item_id,
        node_id,
        dispatch,
    )?;
    let terminal = match (record.exit_code, record.termination_signal) {
        (Some(0), None) => ObservedCommandResult::Succeeded,
        (Some(_), None) => ObservedCommandResult::Failed,
        (None, Some(signal)) if signal > 0 => ObservedCommandResult::Failed,
        _ => return None,
    };
    if (record.timed_out && !crate::bound_linux_timeout_wait(&record))
        || record
            .command_result
            .is_some_and(|result| result != terminal)
    {
        return None;
    }
    Some(if record.cleanup_uncertainty.is_none() {
        RestartCustody::Released
    } else {
        RestartCustody::Unconfirmed
    })
}

fn prior_restart_binding(
    value: &serde_json::Value,
) -> Option<verification_restart_rule::PriorRestartBinding<Digest, &str, &[serde_json::Value]>> {
    Some(verification_restart_rule::PriorRestartBinding {
        repository_id: value["repositoryId"].as_str()?,
        work_item_id: value["workItemId"].as_str()?,
        runtime_version: value["runtimeVersion"].as_str()?,
        runtime_digest: value["runtimeDigest"].as_str()?.parse().ok()?,
        contract_digest: value["contractDigest"].as_str()?.parse().ok()?,
        contract_execution_scope_digest: value["contractExecutionScopeDigest"]
            .as_str()?
            .parse()
            .ok()?,
        repository_snapshot_digest: value["repositorySnapshotDigest"].as_str()?.parse().ok()?,
        commands: value["commands"].as_array()?,
    })
}

pub(crate) fn bound_prior_verification_started_record(
    prepared: &serde_json::Value,
    completed: &serde_json::Value,
    repository: &str,
    work_item_id: &str,
    node_id: &str,
    dispatch: Option<&serde_json::Value>,
) -> Option<cockpit_verification::VerificationExecutionRecord> {
    use verification_restart_rule::exact_prior_restart_binding;
    let prior = prior_restart_binding(prepared)?;
    let completion = prior_restart_binding(completed)?;
    let claim = match dispatch {
        Some(claim) => Some(prior_restart_binding(claim)?),
        None => None,
    };
    if prior.repository_id != repository
        || prior.work_item_id != work_item_id
        || prior.runtime_version.is_empty()
        || prepared["processesSpawned"] != 0
        || prepared["executionRecords"]
            .as_array()
            .is_none_or(|records| !records.is_empty())
        || !prepared["receipt"].is_null()
        || !exact_prior_restart_binding!(&prior, &completion, claim.as_ref(), PartialEq::eq)
        || completed["processesSpawned"] != 1
        || completed["receipt"]["executionRecords"] != completed["executionRecords"]
    {
        return None;
    }
    let [command] = prepared["commands"].as_array()?.as_slice() else {
        return None;
    };
    let receipt = serde_json::from_value::<cockpit_verification::VerificationReceipt>(
        completed["receipt"].clone(),
    )
    .ok()?;
    let ([record], [result]) = (
        receipt.execution_records.as_slice(),
        receipt.results.as_slice(),
    ) else {
        return None;
    };
    (command["nodeId"] == node_id
        && command["runtimeDigest"] == prepared["runtimeDigest"]
        && command["commandDigest"].as_str().is_some_and(|digest| {
            digest.parse::<Digest>().is_ok() && digest == record.command_digest
        })
        && command["nodeId"] == record.node_id
        && command["timeoutSeconds"].as_u64() == Some(record.timeout_seconds)
        && result.node_id == record.node_id
        && !result.reused
        && result.passed == record.passed
        && receipt.passed == record.passed
        && receipt.processes_spawned == 1
        && receipt
            .work_item_id
            .as_deref()
            .is_none_or(|id| id == work_item_id)
        && receipt
            .repository_id
            .as_deref()
            .is_none_or(|id| id == repository)
        && receipt
            .runtime_version
            .as_deref()
            .is_none_or(|version| prepared["runtimeVersion"] == version)
        && receipt
            .runtime_digest
            .as_deref()
            .is_none_or(|digest| prepared["runtimeDigest"] == digest)
        && record.spawned)
        .then(|| record.clone())
}

pub(crate) type RepositoryVerificationTaskContext<'a> = (
    &'a RuntimeContext,
    Option<&'a cockpit_protocol::TaskAuthorizationCaller>,
);

#[derive(Default)]
pub(crate) struct RepositoryVerificationExecutionOptions<'a> {
    pub(crate) task: Option<RepositoryVerificationTaskContext<'a>>,
    pub(crate) supervisor: Option<cockpit_verification::VerificationSupervisorLaunch>,
    pub(crate) local: Option<LocalNodeExecutionContext<'a>>,
    pub(crate) archived: Option<&'a ArchivedVerificationRunPermit>,
    pub(crate) declared_node: Option<crate::verification_use_case::FrozenDeclaredExecutionNode>,
}

pub(crate) fn run_repository_verification_inner<F, H>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    process_observer: F,
    post_prepare: H,
    options: RepositoryVerificationExecutionOptions<'_>,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
    H: FnOnce(&PreparedRepositoryVerificationCommand),
{
    let RepositoryVerificationExecutionOptions {
        task: task_context,
        supervisor: process_supervisor,
        local: local_context,
        archived,
        declared_node,
    } = options;
    let service_started = Instant::now();
    let process_observer = Arc::new(process_observer);
    let stage = validate_verification_request(root, request)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if archived.is_none()
        && let Some(wi) = request.work_item_id.as_deref()
    {
        if let Some(permit) = &declared_node {
            permit.require_current(&root, request)?;
        }
        match task_context {
            Some((runtime, caller)) => {
                if !root
                    .join(format!(".ai/work-items/active/{wi}.contract.json"))
                    .exists()
                {
                    lifecycle::require_protected_archived_verification_start(
                        &root, wi, runtime, caller,
                    )?;
                }
                task_authorization::require_declared_task_command(&root, request, runtime, caller)?
            }
            None => task_authorization::reject_legacy_task_write(&root, wi)?,
        }
        if declared_node.is_none() {
            return Err(ObserverError::State {
                path: root,
                message: "verification requires a frozen declared execution Permit".into(),
            });
        }
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let frozen_identity = declared_node
        .as_ref()
        .map(|permit| Arc::clone(permit.executable_identity()));
    let mut prepared = prepare_repository_verification_command_with_frozen(
        &root,
        request,
        &snapshot,
        frozen_identity,
    )?;
    post_prepare(&prepared);
    let archived_node = if let Some(permit) = archived {
        let wi = request
            .work_item_id
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: root.clone(),
                message: "archived verification requires an exact Work Item".into(),
            })?;
        let (runtime, caller) = task_context.ok_or_else(|| ObserverError::State {
            path: root.clone(),
            message: "archived verification requires a current caller".into(),
        })?;
        let guard = acquire_lifecycle_lock(&root, wi)?;
        guard.require_subject(&root, wi)?;
        permit.require_current(&root, runtime, caller, &snapshot)?;
        let node = Arc::new(permit.node_checkpoint(
            &root,
            request,
            &snapshot,
            runtime,
            prepared.command.command_digest(),
        )?);
        if let Some(receipt) = node.recorded_result()? {
            return Ok(RepositoryVerificationRun {
                receipt,
                final_snapshot: snapshot,
            });
        }
        Some(node)
    } else {
        None
    };
    let local_node_input = match (request.work_item_id.as_deref(), task_context) {
        (Some(_), Some((runtime, _))) if archived.is_none() => {
            Some(lifecycle::capture_local_node_input(
                &root,
                request,
                &snapshot,
                runtime,
                &prepared.command,
                prepared
                    .frozen_execution_identity
                    .as_deref()
                    .or(prepared.execution_identity.as_ref()),
                prepared.authorized_binding.as_ref(),
            )?)
        }
        _ => None,
    };
    if let Some((_, authorization)) = prepared.authorized_binding.as_ref() {
        let causal_fresh = match local_node_input.as_ref() {
            Some(input) => lifecycle::local_profile_cache_requires_fresh(
                &root,
                input,
                local_context.and_then(|context| context.own_run),
            ),
            None => request.work_item_id.is_some(),
        };
        if local_context.is_some_and(|context| context.force_fresh) || causal_fresh {
            prepared.command = prepared
                .command
                .clone()
                .with_reuse_candidate(None, authorization.context.clone());
            prepared.reuse_authorization = "authorized_forced_fresh".into();
        }
    }
    let mut store_files_read = prepared.store_files_read;
    let store_unavailable_reason = prepared.store_unavailable_reason;
    let mut executable_files_read = prepared.executable_files_read;
    let mut executable_files_hashed = prepared.executable_files_hashed;
    let mut authorized_binding = prepared.authorized_binding;

    let _held_legacy_execution_identity = prepared.execution_identity;
    let frozen_execution_identity = prepared.frozen_execution_identity;
    let context_input = prepared.context_input;
    let command = prepared.command;
    let execution_checkpoint = match (request.work_item_id.as_ref(), task_context) {
        (Some(_), Some((runtime, _))) if archived.is_none() => Some(Arc::new(
            lifecycle::VerificationExecutionCheckpoint::prepare(
                &root,
                request,
                &snapshot,
                runtime,
                command.command_digest(),
            )?,
        )),
        _ => None,
    };
    let start_gate = repository_task_start_gate(
        &root,
        request,
        task_context,
        command.timeout_seconds(),
        execution_checkpoint.clone(),
        archived.cloned().zip(archived_node.clone()),
        declared_node.clone(),
    );
    let observer = Arc::clone(&process_observer);
    let recording = execution_checkpoint.as_ref().and_then(|checkpoint| {
        Some((
            root.clone(),
            request.work_item_id.clone()?,
            checkpoint.local_execution_id()?.to_string(),
            request.runtime_digest.clone(),
        ))
    });
    let process_supervisor = process_supervisor.map(|supervisor| match &recording {
        Some((root, wi, execution_id, _)) => {
            supervisor.with_process_cleanup_context(root.clone(), wi.clone(), execution_id.clone())
        }
        None => supervisor,
    });
    let observer_callback = move |node_id: &str, process_id: u32, started: bool| {
        if started && let Some((root, wi, execution_id, runtime_digest)) = &recording {
            lifecycle::record_process_start(
                root,
                wi,
                execution_id,
                node_id,
                runtime_digest,
                process_id,
            )
            .map_err(|error| error.to_string())?;
        }
        observer(node_id, process_id, started)
    };
    let input_before = declared_node.as_ref().map(|permit| {
        crate::verification_input_observation::observe_declared_request(&root, request, |path| {
            permit.allows_observed_path(path)
        })
    });
    let expected_command_digest = command.command_digest();
    let mut execution_result = match process_supervisor.clone() {
        Some(supervisor) => {
            cockpit_verification::execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&start_gate),
                supervisor,
            )
        }
        None => cockpit_verification::execute_bounded_with_process_observer_and_start_gate(
            vec![command],
            request.workers,
            observer_callback,
            Arc::clone(&start_gate),
        ),
    };
    if let (Some(before), Some(permit), Ok(receipt)) =
        (input_before, declared_node.as_ref(), &mut execution_result)
    {
        attach_ordinary_input_observation(
            &root,
            request,
            permit,
            &expected_command_digest,
            before,
            frozen_execution_identity
                .as_deref()
                .map(|identity| identity.digest.clone()),
            receipt,
        )?;
    }
    if let Some(checkpoint) = &execution_checkpoint {
        let publication = checkpoint.observe(&execution_result);
        if (publication.is_ok()
            || publication
                .as_ref()
                .is_err_and(|error| error.is_node_only_verification_checkpoint_failure()))
            && let Ok(receipt) = &execution_result
        {
            lifecycle::record_process_results(
                &root,
                request
                    .work_item_id
                    .as_deref()
                    .expect("WI checkpoint requires WI"),
                checkpoint
                    .local_execution_id()
                    .expect("prepared checkpoint has ID"),
                &receipt.execution_records,
            )?;
        }
        publication?;
    }
    let mut receipt = execution_result.map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let mut final_snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let mut snapshot_git_calls = snapshot.git_calls.saturating_add(final_snapshot.git_calls);
    let mut snapshot_files_read = snapshot
        .files_read
        .saturating_add(final_snapshot.files_read);
    let mut snapshot_files_hashed = snapshot
        .files_hashed
        .saturating_add(final_snapshot.files_hashed);

    let mut post_execution_identity = None;
    let mut post_context = if let Some((_, authorization)) = &authorized_binding {
        post_execution_identity = resolved_executable_identity(&root, &request.program);
        if let Some(identity) = &post_execution_identity {
            executable_files_read = executable_files_read.saturating_add(identity.components.len());
            executable_files_hashed =
                executable_files_hashed.saturating_add(identity.components.len());
        }
        let mut refresh_cost = VerificationIdentityCost::default();
        let refreshed = refresh_verification_context(
            &root,
            &final_snapshot,
            &context_input,
            post_execution_identity.as_ref(),
            authorization,
            &mut refresh_cost,
        )?;
        executable_files_read = executable_files_read.saturating_add(refresh_cost.files_read);
        executable_files_hashed = executable_files_hashed.saturating_add(refresh_cost.files_hashed);
        refreshed
    } else {
        None
    };
    let post_stable = authorized_binding
        .as_ref()
        .zip(post_context.as_ref())
        .is_some_and(|((_, before), after)| before.context == *after);
    if receipt.nodes_reused > 0 && !post_stable {
        if let Some(frozen) = frozen_execution_identity.as_deref()
            && post_execution_identity
                .as_ref()
                .map(|identity| identity.digest.as_str())
                != Some(frozen.digest.as_str())
        {
            return Err(ObserverError::State {
                path: root.clone(),
                message: "verification_executable_identity_changed_refreeze_required".into(),
            });
        }
        let command = if let Some(context) = post_context.clone() {
            let mut authorization = authorized_binding
                .as_ref()
                .expect("post context requires authorization")
                .1
                .clone();
            authorization.context = context.clone();
            authorized_binding = Some((
                ReceiptStoreBinding {
                    repository_id: repository_id(&root).to_string(),
                    profile_digest: context.profile_digest.clone(),
                    node_id: request.node_id.clone(),
                },
                authorization,
            ));
            build_repository_verification_command(
                &root,
                request,
                frozen_execution_identity
                    .as_deref()
                    .or(post_execution_identity.as_ref()),
                cockpit_verification::VerificationReusePolicy::Reusable,
            )
            .with_reuse_candidate(None, context)
        } else {
            authorized_binding = None;
            execution_context::with_identity_environment(
                build_repository_verification_command(
                    &root,
                    request,
                    frozen_execution_identity.as_deref(),
                    cockpit_verification::VerificationReusePolicy::NeverReuse,
                ),
                &root,
                request,
                frozen_execution_identity
                    .as_deref()
                    .or(post_execution_identity.as_ref()),
            )
        };
        let retry_checkpoint = match (request.work_item_id.as_ref(), task_context) {
            (Some(_), Some((runtime, _))) => Some(Arc::new(
                lifecycle::VerificationExecutionCheckpoint::prepare(
                    &root,
                    request,
                    &final_snapshot,
                    runtime,
                    command.command_digest(),
                )?,
            )),
            _ => None,
        };
        let retry_start_gate = repository_task_start_gate(
            &root,
            request,
            task_context,
            command.timeout_seconds(),
            retry_checkpoint.clone(),
            archived.cloned().zip(archived_node.clone()),
            declared_node.clone(),
        );
        let observer = Arc::clone(&process_observer);
        let recording = retry_checkpoint.as_ref().and_then(|checkpoint| {
            Some((
                root.clone(),
                request.work_item_id.clone()?,
                checkpoint.local_execution_id()?.to_string(),
                request.runtime_digest.clone(),
            ))
        });
        let process_supervisor = process_supervisor.map(|supervisor| match &recording {
            Some((root, wi, execution_id, _)) => supervisor.with_process_cleanup_context(
                root.clone(),
                wi.clone(),
                execution_id.clone(),
            ),
            None => supervisor,
        });
        let observer_callback = move |node_id: &str, process_id: u32, started: bool| {
            if started && let Some((root, wi, execution_id, runtime_digest)) = &recording {
                lifecycle::record_process_start(
                    root,
                    wi,
                    execution_id,
                    node_id,
                    runtime_digest,
                    process_id,
                )
                .map_err(|error| error.to_string())?;
            }
            observer(node_id, process_id, started)
        };
        let input_before = declared_node.as_ref().map(|permit| {
            crate::verification_input_observation::observe_declared_request(
                &root,
                request,
                |path| permit.allows_observed_path(path),
            )
        });
        let expected_command_digest = command.command_digest();
        let mut execution_result = match process_supervisor {
            Some(supervisor) => cockpit_verification::execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&retry_start_gate),
                supervisor,
            ),
            None => cockpit_verification::execute_bounded_with_process_observer_and_start_gate(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&retry_start_gate),
            ),
        };
        if let (Some(before), Some(permit), Ok(receipt)) =
            (input_before, declared_node.as_ref(), &mut execution_result)
        {
            attach_ordinary_input_observation(
                &root,
                request,
                permit,
                &expected_command_digest,
                before,
                frozen_execution_identity
                    .as_deref()
                    .map(|identity| identity.digest.clone()),
                receipt,
            )?;
        }
        if let Some(checkpoint) = &retry_checkpoint {
            let publication = checkpoint.observe(&execution_result);
            if (publication.is_ok()
                || publication
                    .as_ref()
                    .is_err_and(|error| error.is_node_only_verification_checkpoint_failure()))
                && let Ok(receipt) = &execution_result
            {
                lifecycle::record_process_results(
                    &root,
                    request
                        .work_item_id
                        .as_deref()
                        .expect("WI checkpoint requires WI"),
                    checkpoint
                        .local_execution_id()
                        .expect("prepared checkpoint has ID"),
                    &receipt.execution_records,
                )?;
            }
            publication?;
        }
        receipt = execution_result.map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        if let Some(result) = receipt.results.first_mut() {
            result.reason = "post_planning_binding_drift".into();
        }
        final_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        snapshot_git_calls = snapshot_git_calls.saturating_add(final_snapshot.git_calls);
        snapshot_files_read = snapshot_files_read.saturating_add(final_snapshot.files_read);
        snapshot_files_hashed = snapshot_files_hashed.saturating_add(final_snapshot.files_hashed);
        let final_execution_identity = if authorized_binding.is_some() {
            resolved_executable_identity(&root, &request.program)
        } else {
            None
        };
        if let Some(identity) = &final_execution_identity {
            executable_files_read = executable_files_read.saturating_add(identity.components.len());
            executable_files_hashed =
                executable_files_hashed.saturating_add(identity.components.len());
        }
        post_context = if let Some((_, authorization)) = &authorized_binding {
            let mut refresh_cost = VerificationIdentityCost::default();
            let refreshed = refresh_verification_context(
                &root,
                &final_snapshot,
                &context_input,
                final_execution_identity.as_ref(),
                authorization,
                &mut refresh_cost,
            )?;
            executable_files_read = executable_files_read.saturating_add(refresh_cost.files_read);
            executable_files_hashed =
                executable_files_hashed.saturating_add(refresh_cost.files_hashed);
            refreshed
        } else {
            None
        };
    }

    let stable = authorized_binding
        .as_ref()
        .zip(post_context.as_ref())
        .is_some_and(|((_, before), after)| before.context == *after);
    let cache_publication = apply_optional_receipt_cache(&mut receipt, stable, |candidate| {
        let (binding, _) = authorized_binding.as_ref().expect("stable binding exists");
        persist_reusable_receipt(&root, binding, candidate)
    });
    store_files_read += cache_publication.files_read;
    receipt.git_calls = snapshot_git_calls;
    receipt.files_read = receipt
        .files_read
        .saturating_add(snapshot_files_read)
        .saturating_add(store_files_read)
        .saturating_add(executable_files_read);
    receipt.files_hashed = receipt
        .files_hashed
        .saturating_add(snapshot_files_hashed)
        .saturating_add(executable_files_hashed);
    receipt.elapsed_ms = service_started.elapsed().as_millis();
    receipt.repository_id = Some(repository_id(&root).to_string());
    {
        let mut selection_reasons = vec!["repository_route_stage_explicit".into()];
        if let Some(reason) = store_unavailable_reason.filter(|reason| reason != "evidence_missing")
        {
            selection_reasons.push(format!("optional_reuse_cache_read:{reason}"));
        }
        if cache_publication.unavailable {
            selection_reasons.push("optional_reuse_cache_write_unavailable".into());
        }
        let mut plan_receipt = cockpit_verification::VerificationPlanReceipt::new(
            stage,
            cockpit_protocol::VerificationTier::T0,
            cockpit_protocol::VerificationTier::T0,
            cockpit_protocol::EvidenceAssurance::SelfDeclared,
            selection_reasons,
            Vec::new(),
        )
        .map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error,
        })?;
        plan_receipt.executed_nodes = receipt
            .results
            .iter()
            .filter(|result| !result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        plan_receipt.reused_nodes = receipt
            .results
            .iter()
            .filter(|result| result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        plan_receipt.planning_elapsed_ms = receipt.planning_elapsed_ms;
        plan_receipt.execution_elapsed_ms = receipt.execution_elapsed_ms;
        plan_receipt.saved_executions = receipt.nodes_reused;
        plan_receipt.timeout_seconds = receipt.timeout_seconds;
        receipt.plan_receipt = Some(plan_receipt);
    }
    if let (Some(before), Some((runtime, _)), Some(checkpoint)) = (
        local_node_input.as_ref(),
        task_context,
        execution_checkpoint.as_deref(),
    ) && let Some(execution_id) = checkpoint.local_execution_id()
    {
        lifecycle::publish_validated_local_node(
            &root,
            request,
            &final_snapshot,
            runtime,
            before,
            &receipt,
            execution_id,
        )?;
    }
    if let Some(node) = archived_node {
        let guard = acquire_lifecycle_lock(
            &root,
            request.work_item_id.as_deref().expect("archive Work Item"),
        )?;
        guard.require_subject(
            &root,
            request.work_item_id.as_deref().expect("archive Work Item"),
        )?;
        node.record_result(&receipt, &final_snapshot)?;
    }
    Ok(RepositoryVerificationRun {
        receipt,
        final_snapshot,
    })
}
