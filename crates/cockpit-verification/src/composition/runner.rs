use super::*;

pub fn run_composition(input: CompositionInput) -> Result<CompositionAttempt, CompositionError> {
    run_composition_inner(input, None, None, None, None)
}

pub fn run_composition_with_process_gates(
    input: CompositionInput,
    process_admission_check: ProcessAdmissionCheck,
    process_start_gate: ProcessStartGate,
) -> Result<CompositionAttempt, CompositionError> {
    run_composition_inner(
        input,
        Some(process_admission_check),
        Some(process_start_gate),
        None,
        None,
    )
}

pub fn run_composition_with_supervisor_receipt(
    input: CompositionInput,
    process_admission_check: ProcessAdmissionCheck,
    process_start_gate: ProcessStartGate,
    receipt: CompositionSupervisorReceipt,
) -> Result<CompositionAttempt, CompositionError> {
    let attempt_id = receipt.attempt_id.clone();
    run_composition_inner(
        input,
        Some(process_admission_check),
        Some(process_start_gate),
        Some(receipt),
        Some(attempt_id),
    )
}

#[doc(hidden)]
pub fn run_composition_with_supervisor_receipt_and_parent_catalog(
    input: CompositionInput,
    process_admission_check: ProcessAdmissionCheck,
    process_start_gate: ProcessStartGate,
    receipt: CompositionSupervisorReceipt,
    catalog_loader: &dyn Fn() -> Result<CompositionParentCatalog, String>,
) -> Result<CompositionAttempt, CompositionError> {
    let attempt_id = receipt.attempt_id.clone();
    run_composition_inner_with_observer(
        input,
        Some(process_admission_check),
        Some(process_start_gate),
        Some(receipt),
        Some(attempt_id),
        CompositionObservationHooks {
            parent_catalog_loader: Some(catalog_loader),
            observe_worktree_process: &verifier_process_using_worktree,
            reap_owned_descendants: &reap_composition_supervisor_descendants,
            final_observation: FinalWorktreeObservation::Real,
        },
    )
}

pub(super) fn require_parent_predecessor_current(
    previous: &CompositionAttempt,
    catalog: &CompositionParentCatalog,
) -> Result<(), CompositionError> {
    let view = catalog
        .view_for_attempt(&previous.attempt_id)
        .ok_or_else(|| CompositionError::UnknownAttemptOwner {
            attempt_id: previous.attempt_id.clone(),
        })?;
    let unknown = || CompositionError::UnknownAttemptOwner {
        attempt_id: previous.attempt_id.clone(),
    };
    let expected = digest_serialized(previous).ok_or_else(unknown)?;
    let actual = view
        .child_attempt
        .as_ref()
        .and_then(digest_serialized)
        .ok_or_else(unknown)?;
    if !view.parent_context_valid || actual != expected {
        return Err(unknown());
    }
    Ok(())
}

pub(super) fn safe_unreleased_parent_failure(view: &CompositionParentView) -> bool {
    !view.parent_failures.is_empty()
        && view.parent_failures.iter().all(|event| {
            matches!(
                &event.facts.event,
                CompositionParentEvent::Failure {
                    release_may_have_been_delivered: false,
                    ..
                }
            )
        })
        && view.parent_cleanup.iter().any(|event| {
            matches!(&event.facts.event,
            CompositionParentEvent::Cleanup { facts, .. } if facts.child_reaped == Some(true))
        })
        && view.child_attempt.as_ref().is_none_or(|attempt| {
            attempt.processes_spawned == 0 && attempt.execution_records.is_empty()
        })
}

pub(super) fn child_resources_are_proven_clean(child: &CompositionAttempt) -> bool {
    let Some(owner_pid) = child.owner_pid else {
        return false;
    };
    let Some((worktree, parent)) = validated_composition_paths(child, owner_pid) else {
        return false;
    };
    let known_absent = |path: &Path| matches!(fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound);
    if !known_absent(&worktree) || !known_absent(&parent) {
        return false;
    }
    child.schema_version >= 3
        && child.cleanup_disposition == CompositionCleanupDisposition::Cleaned
        && child
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.attempted && cleanup.removed && cleanup.error.is_none())
        && !child.owned_tree_termination_unknown
        && child.active_execution_node.is_none()
        && child.active_process_group_id.is_none()
        && child.active_process_group_identity.is_none()
        && child.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                && receipt.descendants_reaped_to_echild
                && receipt.execution_records_digest
                    == execution_records_digest(&child.execution_records)
                && child.owner_pid == Some(receipt.supervisor.process_id)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionRecoveryState {
    Completed,
    NeverDispatched,
    Running,
    StoppedUnknown,
    Unconfirmed,
}

pub fn composition_recovery_state(view: &CompositionParentView) -> CompositionRecoveryState {
    if safe_unreleased_parent_failure(view) {
        return CompositionRecoveryState::NeverDispatched;
    }
    let Some(attempt) = &view.child_attempt else {
        return CompositionRecoveryState::Unconfirmed;
    };
    if view.parent_context_valid && attempt.is_coherent_successful_terminal() {
        return CompositionRecoveryState::Completed;
    }
    let Some(receipt) = attempt.supervisor_receipt.as_ref() else {
        return CompositionRecoveryState::Unconfirmed;
    };
    if !cfg!(target_os = "linux")
        || receipt.linux_boot_id.is_none()
        || composition_linux_boot_id().ok().flatten() != receipt.linux_boot_id
        || receipt.supervisor.start_time_ticks.is_none()
    {
        return CompositionRecoveryState::Unconfirmed;
    }
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read_to_string(format!("/proc/{}/stat", receipt.supervisor.process_id));
        recovery_state_from_linux_supervisor(
            linux_supervisor_state(&receipt.supervisor, stat),
            || child_resources_are_proven_clean(attempt),
        )
    }
    #[cfg(not(target_os = "linux"))]
    CompositionRecoveryState::Unconfirmed
}

#[cfg(target_os = "linux")]
pub(super) fn recovery_state_from_linux_supervisor(
    observation: Result<Option<char>, String>,
    resources_are_clean: impl FnOnce() -> bool,
) -> CompositionRecoveryState {
    match observation {
        Ok(Some(state)) if !matches!(state, 'Z' | 'X' | 'x') => CompositionRecoveryState::Running,
        Ok(None) if resources_are_clean() => CompositionRecoveryState::StoppedUnknown,
        _ => CompositionRecoveryState::Unconfirmed,
    }
}

pub fn stopped_deferred_composition_receipt<'a>(
    catalog: &CompositionParentCatalog,
    view: &'a CompositionParentView,
    input: &CompositionInput,
    generation: u64,
    registered_scope: &CompositionRegisteredScope,
    environment: &Digest,
) -> Result<&'a CompositionSupervisorReceipt, DeferredPredecessorProofError> {
    validate_supervisor_registrations(&input.state_dir, None, Some(catalog))
        .map_err(|error| error.to_string())?;
    if !view.parent_context_valid || view.binding != input.binding {
        return Err("deferred predecessor does not bind this candidate".into());
    }
    let attempt = view
        .child_attempt
        .as_ref()
        .filter(|attempt| attempt.attempt_id == view.attempt_id)
        .ok_or("missing exact deferred predecessor")?;
    validate_stopped_deferred_predecessor(
        attempt,
        input,
        generation,
        Some(registered_scope),
        environment,
    )
    .map(|(receipt, _)| receipt)
}

pub fn validate_explicit_composition_retry(
    catalog: &CompositionParentCatalog,
    view: &CompositionParentView,
    input: &CompositionInput,
    generation: u64,
    environment: &Digest,
) -> Result<(), String> {
    let receipt = stopped_unknown_composition_receipt(catalog, view, &input.state_dir)?;
    let attempt = view
        .child_attempt
        .as_ref()
        .ok_or("missing original attempt")?;
    if !view.parent_context_valid
        || attempt.schema_version != COMPOSITION_SCHEMA_VERSION
        || receipt.schema_version != 1
        || !has_concrete_safe_deferred_retry_effects(input)
        || attempt.execution_outcome != CompositionExecutionOutcome::Unknown
        || !composition_has_safe_retry_record(attempt)
        || attempt.binding != input.binding
        || attempt.preconditions != input.preconditions
        || !attempt
            .preconditions
            .iter()
            .all(|precondition| precondition.satisfied)
        || !attempt.text_conflicts.is_empty()
        || receipt.attempt_id != attempt.attempt_id
        || receipt.generation != generation
        || receipt.repository_id != input.binding.repository_id
        || receipt.target_sha != input.binding.target_sha
        || receipt.runtime_version != input.binding.verifier.runtime_version
        || receipt.runtime_digest != input.binding.verifier.runtime_digest
        || Some(receipt.snapshot_digest.clone()) != composition_target_snapshot_digest(input)
        || receipt.command_plan_digest != composition_commands_digest(&input.commands)
        || receipt.input_environment_digest != composition_input_environment_digest(input)
        || &receipt.environment_digest != environment
    {
        return Err(
            "the exact original action and current inputs do not satisfy the safe retry rules"
                .into(),
        );
    }
    Ok(())
}

pub fn stopped_unknown_composition_receipt<'a>(
    catalog: &CompositionParentCatalog,
    view: &'a CompositionParentView,
    state_dir: &Path,
) -> Result<&'a CompositionSupervisorReceipt, String> {
    validate_supervisor_registrations(state_dir, None, Some(catalog))
        .map_err(|error| error.to_string())?;
    if composition_recovery_state(view) != CompositionRecoveryState::StoppedUnknown {
        return Err(
            "cannot prove that the original supervisor and its owned processes stopped".into(),
        );
    }
    let attempt = view
        .child_attempt
        .as_ref()
        .ok_or("missing original attempt")?;
    let receipt = attempt
        .supervisor_receipt
        .as_ref()
        .ok_or("missing original receipt")?;
    if attempt.execution_outcome != CompositionExecutionOutcome::Unknown
        || receipt.attempt_id != view.attempt_id
        || !catalog.registrations.as_ref().is_some_and(|registrations| {
            registrations
                .iter()
                .any(|registration| registration.attempt_id == receipt.attempt_id)
        })
    {
        return Err(
            "the original attempt lacks an exact native registration and unknown result".into(),
        );
    }
    Ok(receipt)
}

pub fn composition_has_safe_retry_record(attempt: &CompositionAttempt) -> bool {
    attempt.processes_spawned == 1
        && matches!(attempt.execution_records.as_slice(), [record]
            if record.spawned && !record.reused
                && record.program == "true" && record.args.is_empty())
}

pub(super) fn require_safe_new_attempt_after_parent_failure(
    view: &CompositionParentView,
    current: Option<&CompositionSupervisorReceipt>,
) -> Result<(), CompositionError> {
    let unknown = || CompositionError::UnknownAttemptOwner {
        attempt_id: view.attempt_id.clone(),
    };
    let current = current.ok_or_else(unknown)?;
    if current.attempt_id == view.attempt_id {
        return Err(unknown());
    }
    if let Some(failure) = view.parent_failures.first() {
        let identity = &failure.facts.identity;
        if current.run_nonce == identity.run_nonce {
            return Err(CompositionError::Serialization(
                "parent failure retry requires a new exact attempt identity and nonce".into(),
            ));
        }
        if safe_unreleased_parent_failure(view) {
            return Ok(());
        }
        let reaped = view.parent_cleanup.iter().any(|event| {
            matches!(&event.facts.event,
            CompositionParentEvent::Cleanup { facts, .. } if facts.child_reaped == Some(true))
        });
        if !reaped
            || !view
                .child_attempt
                .as_ref()
                .is_some_and(child_resources_are_proven_clean)
        {
            return Err(unknown());
        }
        return Ok(());
    }
    let child = view.child_attempt.as_ref().ok_or_else(unknown)?;
    let receipt = child.supervisor_receipt.as_ref().ok_or_else(unknown)?;
    if current.run_nonce == receipt.run_nonce
        || !child_resources_are_proven_clean(child)
        || linux_prior_supervisor_termination_proven(receipt).is_err()
    {
        return Err(unknown());
    }
    Ok(())
}

#[cfg(all(feature = "test-support", target_os = "linux"))]
#[doc(hidden)]
pub enum TestCompletedWorktreeObservation {
    KnownEmpty,
}

#[cfg(all(feature = "test-support", target_os = "linux"))]
#[doc(hidden)]
pub fn run_composition_with_test_completed_worktree_observation(
    input: CompositionInput,
    receipt: CompositionSupervisorReceipt,
    observation: TestCompletedWorktreeObservation,
) -> Result<CompositionAttempt, CompositionError> {
    let attempt_id = receipt.attempt_id.clone();
    let final_observation = match observation {
        TestCompletedWorktreeObservation::KnownEmpty => FinalWorktreeObservation::KnownEmpty,
    };
    let process_admission_check: ProcessAdmissionCheck = Arc::new(|_, accept| accept());
    let process_start_gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    run_composition_inner_with_observer(
        input,
        Some(process_admission_check),
        Some(process_start_gate),
        Some(receipt),
        Some(attempt_id),
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &verifier_process_using_worktree,
            reap_owned_descendants: &reap_composition_supervisor_descendants,
            final_observation,
        },
    )
}

pub fn record_composition_supervisor_failure(
    input: CompositionInput,
    attempt_id: String,
    receipt: Option<CompositionSupervisorReceipt>,
    failure: String,
) -> Result<CompositionAttempt, CompositionError> {
    let record_path = attempt_record_path(&input.state_dir, &attempt_id);
    if record_path.exists() {
        let bytes = fs::read(&record_path).map_err(|source| CompositionError::Io {
            path: record_path.clone(),
            source,
        })?;
        let attempt: CompositionAttempt = serde_json::from_slice(&bytes)
            .map_err(|error| CompositionError::Serialization(error.to_string()))?;
        return Ok(attempt);
    }
    let recorded_at_unix_nanos = now_unix_nanos();
    let mut attempt = CompositionAttempt {
        schema_version: COMPOSITION_SCHEMA_VERSION,
        attempt_id,
        binding: input.binding.clone(),
        identity: CompositionIdentity::default(),
        preconditions: input.preconditions.clone(),
        isolated_worktree: String::new(),
        text_conflicts: Vec::new(),
        execution_records: Vec::new(),
        processes_spawned: 0,
        reuse_decision: ReuseDecision {
            kind: ReuseDecisionKind::Unknown,
            reason: "supervisor handshake did not authorize execution".into(),
            predecessor_attempt_id: None,
        },
        passed: false,
        failure: Some(failure),
        execution_outcome: CompositionExecutionOutcome::Unknown,
        execution_evidence_complete: false,
        supervisor_receipt: receipt,
        cleanup_disposition: CompositionCleanupDisposition::Cleaned,
        owner_termination_signal: None,
        cleanup: Some(CompositionCleanup {
            attempted: false,
            removed: true,
            error: None,
        }),
        recorded_at_unix_nanos,
        owner_pid: Some(std::process::id()),
        process_observation_schema_version: PROCESS_OBSERVATION_SCHEMA_VERSION,
        active_execution_node: None,
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: false,
    };
    refresh_execution_records_digest(&mut attempt);
    persist_attempt(&input.state_dir, &attempt)?;
    Ok(attempt)
}

pub(super) fn run_composition_inner(
    input: CompositionInput,
    process_admission_check: Option<ProcessAdmissionCheck>,
    process_start_gate: Option<ProcessStartGate>,
    supervisor_receipt: Option<CompositionSupervisorReceipt>,
    supervised_attempt_id: Option<String>,
) -> Result<CompositionAttempt, CompositionError> {
    run_composition_inner_with_observer(
        input,
        process_admission_check,
        process_start_gate,
        supervisor_receipt,
        supervised_attempt_id,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &verifier_process_using_worktree,
            reap_owned_descendants: &reap_composition_supervisor_descendants,
            final_observation: FinalWorktreeObservation::Real,
        },
    )
}

#[derive(Clone, Copy)]
pub(super) enum FinalWorktreeObservation {
    Real,
    #[cfg(all(feature = "test-support", target_os = "linux"))]
    KnownEmpty,
}

pub(super) struct CompositionObservationHooks<'a> {
    pub(super) parent_catalog_loader:
        Option<&'a dyn Fn() -> Result<CompositionParentCatalog, String>>,
    pub(super) observe_worktree_process: &'a dyn Fn(&Path) -> Result<Option<u32>, String>,
    pub(super) reap_owned_descendants: &'a dyn Fn() -> Result<(), String>,
    pub(super) final_observation: FinalWorktreeObservation,
}

pub(super) fn run_composition_inner_with_observer(
    input: CompositionInput,
    process_admission_check: Option<ProcessAdmissionCheck>,
    process_start_gate: Option<ProcessStartGate>,
    supervisor_receipt: Option<CompositionSupervisorReceipt>,
    supervised_attempt_id: Option<String>,
    hooks: CompositionObservationHooks<'_>,
) -> Result<CompositionAttempt, CompositionError> {
    let CompositionObservationHooks {
        parent_catalog_loader,
        observe_worktree_process,
        reap_owned_descendants,
        final_observation,
    } = hooks;
    let mut input = input;
    input.binding.verifier.validate_candidate()?;
    validate_binding(&input.binding)?;
    input.identity = CompositionIdentity::default();
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let parent_catalog = parent_catalog_loader
        .map(|load| load().map_err(CompositionError::Serialization))
        .transpose()?;
    validate_supervisor_registrations(
        &input.state_dir,
        supervisor_receipt.as_ref(),
        parent_catalog.as_ref(),
    )?;
    let loaded_predecessor = match parent_catalog.as_ref() {
        Some(catalog) => match catalog.latest_for_binding(&input.binding) {
            Some(view) if !view.parent_context_valid => {
                require_safe_new_attempt_after_parent_failure(&view, supervisor_receipt.as_ref())?;
                None
            }
            Some(view) => view.child_attempt,
            None => None,
        },
        None => {
            match fs::symlink_metadata(input.state_dir.join("parent-observations")) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(CompositionError::Io {
                        path: input.state_dir.join("parent-observations"),
                        source,
                    });
                }
                Ok(_) => {
                    return Err(CompositionError::Serialization(
                        "native parent-observation reader is required; legacy fallback forbidden"
                            .into(),
                    ));
                }
            }
            load_latest_attempt(&input.state_dir, &input.binding)?
        }
    };
    let deferred_predecessor = loaded_predecessor
        .as_ref()
        .is_some_and(is_deferred_cleanup_attempt);
    let deferred_retry_blocked_reason = if deferred_predecessor {
        loaded_predecessor.as_ref().and_then(|previous| {
            validate_deferred_cleanup_retry(
                previous,
                &input,
                supervisor_receipt.as_ref(),
                observe_worktree_process,
            )
            .err()
        })
    } else {
        None
    };
    let predecessor = if deferred_predecessor {
        loaded_predecessor
    } else {
        reconcile_abandoned_attempt_with_observer(
            &input.repository_root,
            &input.state_dir,
            loaded_predecessor,
            observe_worktree_process,
        )?
    };
    let fresh_deferred_retry = deferred_predecessor && deferred_retry_blocked_reason.is_none();
    let recorded_at_unix_nanos = now_unix_nanos();
    let attempt_id =
        supervised_attempt_id.unwrap_or_else(|| new_attempt_id(&input, recorded_at_unix_nanos));
    let reuse_decision = predecessor.as_ref().map_or(
        ReuseDecision {
            kind: ReuseDecisionKind::Execute,
            reason: "fresh composition attempt".into(),
            predecessor_attempt_id: None,
        },
        |previous| classify_reuse(previous, &input),
    );
    let mut attempt = CompositionAttempt {
        schema_version: COMPOSITION_SCHEMA_VERSION,
        attempt_id,
        binding: input.binding.clone(),
        identity: input.identity.clone(),
        preconditions: input.preconditions.clone(),
        isolated_worktree: String::new(),
        text_conflicts: Vec::new(),
        execution_records: Vec::new(),
        processes_spawned: 0,
        reuse_decision,
        passed: false,
        failure: Some("in_progress".into()),
        execution_outcome: CompositionExecutionOutcome::Unknown,
        execution_evidence_complete: false,
        supervisor_receipt,
        cleanup_disposition: CompositionCleanupDisposition::Unknown,
        owner_termination_signal: None,
        cleanup: None,
        recorded_at_unix_nanos,
        owner_pid: Some(std::process::id()),
        process_observation_schema_version: PROCESS_OBSERVATION_SCHEMA_VERSION,
        active_execution_node: None,
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: false,
    };

    persist_attempt(&input.state_dir, &attempt)?;

    if input.commands.is_empty() {
        fail_without_worktree(&input.state_dir, &mut attempt, "required_checks_empty")?;
        return Ok(attempt);
    }
    if let Some(reason) = deferred_retry_blocked_reason {
        fail_without_worktree(
            &input.state_dir,
            &mut attempt,
            &format!("unsafe_deferred_cleanup_retry:{reason}"),
        )?;
        return Ok(attempt);
    }
    if !valid_command_graph(&input.commands) {
        fail_without_worktree(
            &input.state_dir,
            &mut attempt,
            "invalid_composition_command_graph",
        )?;
        return Ok(attempt);
    }
    if let Some(precondition) = input.preconditions.iter().find(|item| !item.satisfied) {
        fail_without_worktree(
            &input.state_dir,
            &mut attempt,
            &format!(
                "precondition_failed:{}:{}",
                precondition.name, precondition.reason
            ),
        )?;
        return Ok(attempt);
    }
    if input
        .commands
        .iter()
        .any(|command| controlled_command_environment(command).is_none())
    {
        fail_without_worktree(
            &input.state_dir,
            &mut attempt,
            "unbound_runtime_environment_override",
        )?;
        return Ok(attempt);
    }

    let unique = unique_composition_parent();
    let worktree = unique.join("composition");
    create_private_composition_parent(&unique).map_err(|source| CompositionError::Io {
        path: unique.clone(),
        source,
    })?;
    let mut worktree_guard = CompositionWorktreeGuard::new(
        input.repository_root.clone(),
        worktree.clone(),
        unique.clone(),
    );
    attempt.isolated_worktree = worktree.to_string_lossy().into_owned();
    persist_attempt(&input.state_dir, &attempt)?;
    let added = git_command(
        &input.repository_root,
        &[
            "worktree",
            "add",
            "--detach",
            worktree.to_str().unwrap_or_default(),
            &input.binding.target_sha,
        ],
    );
    if !added.success {
        attempt.failure = Some(format!("worktree_add_failed:{}", bounded(&added.stderr)));
        attempt.cleanup = Some(worktree_guard.cleanup());
        set_cleanup_disposition(&mut attempt);
        set_execution_outcome(&mut attempt);
        persist_attempt(&input.state_dir, &attempt)?;
        return Ok(attempt);
    }
    worktree_guard.mark_registered();

    for head in &input.binding.participant_heads {
        let result = git_command(
            &worktree,
            &[
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "-c",
                "user.name=AI Cockpit composition",
                "merge",
                "--no-edit",
                "--no-ff",
                head,
            ],
        );
        if !result.success {
            attempt.text_conflicts.push(bounded(&result.stderr));
            attempt.failure = Some("text_conflict_or_merge_failure".into());
            let _ = git_command(&worktree, &["merge", "--abort"]);
            attempt.cleanup = Some(worktree_guard.cleanup());
            set_cleanup_disposition(&mut attempt);
            set_execution_outcome(&mut attempt);
            persist_attempt(&input.state_dir, &attempt)?;
            return Ok(attempt);
        }
    }

    let commands_bound = input.commands.iter().all(|command| {
        controlled_command_environment(command).is_some_and(|environment| {
            resolve_executable(&worktree, &command.program, &environment).is_some()
        })
    });
    if !commands_bound {
        attempt.failure = Some("composition_executable_unbound".into());
        attempt.cleanup = Some(worktree_guard.cleanup());
        set_cleanup_disposition(&mut attempt);
        set_execution_outcome(&mut attempt);
        persist_attempt(&input.state_dir, &attempt)?;
        return Ok(attempt);
    }

    let (identity_observed, runtime_toolchain_digest) =
        if let Some(observed) = observe_composition_identity(&worktree, &input) {
            input.identity = observed.identity;
            attempt.identity = input.identity.clone();
            (true, Some(observed.runtime_toolchain_digest))
        } else {
            (false, None)
        };
    if fresh_deferred_retry {
        let previous = predecessor
            .as_ref()
            .expect("deferred retry has a predecessor");
        let retry_identity_matches = identity_observed
            && previous.identity == input.identity
            && previous
                .execution_records
                .first()
                .zip(input.commands.first())
                .and_then(|(record, command)| {
                    let environment = controlled_command_environment(command)?;
                    let executable = resolve_executable(&worktree, &command.program, &environment)?;
                    let runtime_toolchain_digest = runtime_toolchain_digest.as_ref()?;
                    observed_node_identity(
                        &worktree,
                        &input,
                        command,
                        &[],
                        &executable,
                        &environment,
                        Some(runtime_toolchain_digest),
                    )
                    .map(|identity| identity == record.identity_digest)
                })
                .unwrap_or(false);
        if !retry_identity_matches {
            attempt.failure =
                Some("unsafe_deferred_cleanup_retry:source_or_toolchain_changed".into());
            attempt.cleanup = Some(worktree_guard.cleanup());
            set_cleanup_disposition(&mut attempt);
            set_execution_outcome(&mut attempt);
            persist_attempt(&input.state_dir, &attempt)?;
            return Ok(attempt);
        }
        attempt.reuse_decision = ReuseDecision {
            kind: ReuseDecisionKind::Execute,
            reason: "fresh execution after deferred cleanup; predecessor results are not reused"
                .into(),
            predecessor_attempt_id: Some(previous.attempt_id.clone()),
        };
        persist_attempt(&input.state_dir, &attempt)?;
    }
    let predecessor_id = predecessor
        .as_ref()
        .map(|previous| previous.attempt_id.as_str());
    let mut node_identities_observed = true;
    let managed_boundary_at_start = attempt
        .supervisor_receipt
        .as_ref()
        .is_some_and(|receipt| receipt.backend == CompositionSupervisorBackend::LinuxSubreaper)
        && linux_child_subreaper_is_active();
    let mut execution_cleanup_uncertainty = None;
    let mut all_nodes_reused = predecessor
        .as_ref()
        .is_some_and(is_reusable_terminal_attempt)
        && identity_observed;
    attempt.reuse_decision = ReuseDecision {
        kind: if identity_observed {
            ReuseDecisionKind::Execute
        } else {
            ReuseDecisionKind::Unknown
        },
        reason: "node inputs and upstream receipts are evaluated in execution order".into(),
        predecessor_attempt_id: predecessor_id.map(str::to_owned),
    };
    persist_attempt(&input.state_dir, &attempt)?;

    let mut execution_digests = LiveExecutionRecordsDigest::default();
    for command in &input.commands {
        if let Some(signal) = owner_interruption_signal() {
            persist_owner_interruption(&input.state_dir, &mut attempt, signal)?;
            break;
        }
        let environment = controlled_command_environment(command)
            .expect("command environment was checked before any process started");
        let Some(executable) = resolve_executable(&worktree, &command.program, &environment) else {
            node_identities_observed = false;
            all_nodes_reused = false;
            attempt.failure = Some(format!(
                "composition_executable_became_unbound:{}",
                command.node_id
            ));
            break;
        };
        let current_identity = observed_node_identity(
            &worktree,
            &input,
            command,
            &attempt.execution_records,
            &executable,
            &environment,
            runtime_toolchain_digest.as_ref(),
        );
        if current_identity.is_none() {
            node_identities_observed = false;
        }
        let reusable = if !fresh_deferred_retry
            && identity_observed
            && predecessor
                .as_ref()
                .is_some_and(is_reusable_terminal_attempt)
            && input
                .reusable_node_ids
                .iter()
                .any(|node_id| node_id == &command.node_id)
        {
            predecessor.as_ref().and_then(|previous| {
                let identity = current_identity.as_ref()?;
                previous
                    .execution_records
                    .iter()
                    .find(|record| {
                        record.node_id == command.node_id
                            && record.passed
                            && !record.timed_out
                            && (record.spawned || record.reused)
                            && &record.identity_digest == identity
                    })
                    .map(|record| reused_record(record, command, previous.attempt_id.as_str()))
            })
        } else {
            None
        };
        if let Some(record) = reusable {
            let mut accepted = false;
            let mut persistence_error = None;
            let admission_result = {
                let mut accept_reuse = || {
                    if let (Some(load), Some(previous)) =
                        (parent_catalog_loader, predecessor.as_ref())
                    {
                        let catalog = load()?;
                        require_parent_predecessor_current(previous, &catalog)
                            .map_err(|error| error.to_string())?;
                    }
                    accepted = true;
                    execution_digests.append(&mut attempt, record.clone());
                    match persist_attempt(&input.state_dir, &attempt) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            persistence_error = Some(error);
                            Err("failed to persist accepted composition reuse".into())
                        }
                    }
                };
                if let Some(check) = &process_admission_check {
                    check(&command.node_id, &mut accept_reuse)
                } else {
                    accept_reuse()
                }
            };
            if let Some(error) = persistence_error {
                return Err(error);
            }
            if let Err(error) = admission_result {
                attempt.failure = Some(format!(
                    "composition_reuse_not_admitted:{}:{error}",
                    command.node_id
                ));
                persist_attempt(&input.state_dir, &attempt)?;
                break;
            }
            if !accepted {
                attempt.failure = Some(format!(
                    "composition_reuse_not_admitted:{}:admission gate did not accept the cached result",
                    command.node_id
                ));
                persist_attempt(&input.state_dir, &attempt)?;
                break;
            }
            continue;
        }
        all_nodes_reused = false;
        attempt.active_execution_node = Some(command.node_id.clone());
        attempt.active_process_group_id = None;
        attempt.active_process_group_identity = None;
        persist_attempt(&input.state_dir, &attempt)?;
        let execution = execute_node(
            command,
            NodeExecutionContext {
                worktree: &worktree,
                input: &input,
                executable: &executable,
                environment: &environment,
                identity_digest: current_identity,
                attempt: &attempt,
                process_start_gate: process_start_gate.as_ref(),
            },
        );
        if execution.result_unavailable || execution.cleanup_uncertainty.is_some() {
            worktree_guard.preserve();
        }
        let should_continue = accept_node_execution(
            &mut attempt,
            execution,
            &mut execution_cleanup_uncertainty,
            &mut execution_digests,
        );
        persist_attempt(&input.state_dir, &attempt)?;
        if let Some(signal) = owner_interruption_signal() {
            persist_owner_interruption(&input.state_dir, &mut attempt, signal)?;
            break;
        }
        if !should_continue {
            break;
        }
    }
    drop(execution_digests);

    if let Some(signal) = owner_interruption_signal() {
        persist_owner_interruption(&input.state_dir, &mut attempt, signal)?;
    }
    attempt.passed = (attempt.failure.is_none()
        || attempt.failure.as_deref() == Some("in_progress"))
        && attempt.execution_records.len() == input.commands.len()
        && attempt.execution_records.iter().all(|record| record.passed);
    if attempt.execution_records.iter().any(|record| record.reused)
        && let Some(load) = parent_catalog_loader
    {
        let previous =
            predecessor
                .as_ref()
                .ok_or_else(|| CompositionError::UnknownAttemptOwner {
                    attempt_id: attempt.attempt_id.clone(),
                })?;
        require_parent_predecessor_current(
            previous,
            &load().map_err(CompositionError::Serialization)?,
        )?;
    }
    if attempt.passed {
        attempt.failure = None;
    }
    set_execution_outcome(&mut attempt);
    attempt.reuse_decision = ReuseDecision {
        kind: if !identity_observed || !node_identities_observed {
            ReuseDecisionKind::Unknown
        } else if all_nodes_reused && attempt.passed {
            ReuseDecisionKind::Reuse
        } else {
            ReuseDecisionKind::Execute
        },
        reason: if !identity_observed {
            "runtime could not observe a complete composition identity; reuse disabled".into()
        } else if !node_identities_observed {
            "one or more node inputs or upstream receipts are not fully observable; reuse disabled for those nodes".into()
        } else if all_nodes_reused && attempt.passed {
            "runtime-observed node inputs and upstream receipts match durable predecessor identities".into()
        } else {
            "one or more nodes were executed because their observed inputs or upstream receipts changed".into()
        },
        predecessor_attempt_id: predecessor_id.map(str::to_owned),
    };
    if attempt.supervisor_receipt.is_some() {
        if let Err(error) = reap_owned_descendants() {
            let reason = format!("composition_supervisor_reap_unknown:{error}");
            let reason = execution_cleanup_uncertainty.take().map_or_else(
                || reason.clone(),
                |earlier| format!("{}; {reason}", earlier.reason()),
            );
            retain_uncertain_cleanup(&mut attempt, reason);
            worktree_guard.preserve();
            persist_attempt(&input.state_dir, &attempt)?;
            return Ok(attempt);
        }
        if let Some(receipt) = attempt.supervisor_receipt.as_mut() {
            receipt.descendants_reaped_to_echild = cfg!(target_os = "linux")
                && receipt.backend == CompositionSupervisorBackend::LinuxSubreaper;
        }
        persist_attempt(&input.state_dir, &attempt)?;
    }
    if crate::timeout_cleanup_reconciliation_rule::reconcile_timed_out_descendant_fallback!(
        matches!(
            execution_cleanup_uncertainty,
            Some(NodeCleanupUncertainty::DescendantFallback(_))
        ),
        current_timed_out_node_custody_matches_supervisor(&attempt),
        managed_boundary_at_start && linux_child_subreaper_is_active(),
        completed_owned_execution_with_current_custody(&attempt, &input, true)
    ) {
        execution_cleanup_uncertainty = None;
        clear_node_process_custody(&mut attempt);
    }
    if execution_cleanup_uncertainty.is_none()
        && attempt.active_execution_node.is_some()
        && !current_supervisor_proved_owned_processes_stopped(&attempt)
    {
        execution_cleanup_uncertainty = Some(NodeCleanupUncertainty::Other(
            "composition_owned_process_termination_unconfirmed".into(),
        ));
    }
    if let Some(reason) = execution_cleanup_uncertainty {
        retain_uncertain_cleanup(&mut attempt, reason.reason());
        worktree_guard.preserve();
        persist_attempt(&input.state_dir, &attempt)?;
        return Ok(attempt);
    }
    let completed_worktree_observation = match final_observation {
        FinalWorktreeObservation::Real => observe_worktree_process(&worktree),
        #[cfg(all(feature = "test-support", target_os = "linux"))]
        FinalWorktreeObservation::KnownEmpty => {
            if completed_owned_execution_is_coherent(&attempt, &input) {
                Ok(None)
            } else {
                Err("test KnownEmpty requires coherent, reaped owned execution".into())
            }
        }
    };
    match completed_worktree_observation {
        Ok(Some(process_id)) => {
            attempt.passed = false;
            attempt.failure = Some(format!("verifier_descendant_active:{process_id}"));
            worktree_guard.preserve();
            attempt.cleanup_disposition = CompositionCleanupDisposition::Retained;
            persist_attempt(&input.state_dir, &attempt)?;
            return Ok(attempt);
        }
        Err(error) => {
            let owned_execution_complete = completed_owned_execution_is_coherent(&attempt, &input);
            attempt.passed = false;
            worktree_guard.preserve();
            if owned_execution_complete {
                attempt.cleanup = Some(CompositionCleanup {
                    attempted: false,
                    removed: false,
                    error: Some(format!("verifier_process_state_unknown:{error}")),
                });
                attempt.cleanup_disposition = CompositionCleanupDisposition::Deferred;
                if attempt.execution_outcome == CompositionExecutionOutcome::Passed {
                    attempt.failure = Some("composition_cleanup_deferred".into());
                }
            } else {
                attempt.owned_tree_termination_unknown = true;
                attempt.failure = Some(format!("verifier_process_state_unknown:{error}"));
                attempt.cleanup_disposition = CompositionCleanupDisposition::Retained;
                attempt.execution_outcome = CompositionExecutionOutcome::Unknown;
                attempt.execution_evidence_complete = false;
            }
            persist_attempt(&input.state_dir, &attempt)?;
            return Ok(attempt);
        }
        Ok(None) => {}
    }
    clear_node_process_custody(&mut attempt);
    attempt.cleanup = Some(worktree_guard.cleanup());
    set_cleanup_disposition(&mut attempt);
    if !attempt
        .cleanup
        .as_ref()
        .is_some_and(|cleanup| cleanup.removed)
    {
        attempt.passed = false;
        if attempt.execution_outcome == CompositionExecutionOutcome::Passed
            && attempt
                .supervisor_receipt
                .as_ref()
                .is_some_and(|receipt| receipt.descendants_reaped_to_echild)
        {
            attempt.cleanup_disposition = CompositionCleanupDisposition::Deferred;
            attempt.failure = Some("composition_cleanup_deferred".into());
        } else {
            attempt.cleanup_disposition = CompositionCleanupDisposition::Failed;
            attempt.failure = Some("composition_cleanup_failed".into());
        }
    }
    persist_attempt(&input.state_dir, &attempt)?;
    Ok(attempt)
}
