use super::*;
use crate::composition_scope_store::{
    CompositionScopeClaim, CompositionScopeLease, observe_deferred_scope_conflict,
};

#[cfg(test)]
type CompositionOperationObserver = fn(&str, Instant) -> Instant;

#[cfg(test)]
std::thread_local! {
    pub(super) static COMPOSITION_OPERATION_OBSERVER: std::cell::Cell<Option<CompositionOperationObserver>> =
        const { std::cell::Cell::new(None) };
}

pub(super) fn composition_operation_stage(stage: &str, instant: Instant) -> Instant {
    #[cfg(test)]
    if let Some(observe) = COMPOSITION_OPERATION_OBSERVER.get() {
        return observe(stage, instant);
    }
    let _ = stage;
    instant
}

pub(super) fn with_admitted_composition_operation<T, V, F>(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
    validate_identity: V,
    perform: F,
) -> Result<T, String>
where
    V: FnOnce() -> Result<(), String>,
    F: FnOnce() -> Result<T, String>,
{
    store
        .with_locked_coordination(|locked| {
            let deadline = Instant::now() + COMPOSITION_GIT_BUDGET;
            cockpit_git::with_observation_deadline(deadline, || {
                #[cfg(test)]
                composition_operation_stage("refresh", deadline);
                let admission = refresh_and_admit_collaboration_action_under_lock(
                    locked,
                    work_item_id,
                    generation,
                    action,
                )
                .map_err(|error| {
                    CoordinationError::RecoveryRequired(format!(
                        "composition process-start admission failed: {error}"
                    ))
                })?;
                if !admission.allowed {
                    let details = admission
                        .blockers
                        .iter()
                        .chain(admission.unknowns.iter())
                        .cloned()
                        .collect::<Vec<_>>();
                    return Err(CoordinationError::RecoveryRequired(format!(
                        "composition process start is not admitted: {}",
                        details.join(", ")
                    )));
                }
                #[cfg(test)]
                composition_operation_stage("identity", deadline);
                validate_identity().map_err(CoordinationError::RecoveryRequired)?;
                if composition_operation_stage("final_clock", Instant::now()) >= deadline {
                    return Err(CoordinationError::RecoveryRequired(
                        "composition process-start observation budget exhausted; recheck Outcome before retrying".into(),
                    ));
                }
                Ok(())
            })?;
            perform().map_err(CoordinationError::RecoveryRequired)
        })
        .map_err(|error| error.to_string())
}

pub fn run_admitted_composition(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    run_admitted_composition_with_retry(store, work_item_id, generation, input, None)
}

pub fn run_admitted_composition_with_retry(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    retry_attempt: Option<&str>,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    let executable = std::env::current_exe().map_err(|error| {
        CollaborationExecutionError::Coordination(CoordinationError::RecoveryRequired(format!(
            "resolve exact Runtime composition helper: {error}"
        )))
    })?;
    let input = prepare_admitted_composition(store, work_item_id, generation, input)?;
    launch_composition_supervisor(
        store,
        work_item_id,
        generation,
        input,
        &executable,
        &["__composition-supervisor".into()],
        CompositionLaunchOptions {
            environment: &[],
            retry_attempt,
        },
    )
}

#[doc(hidden)]
pub fn run_admitted_composition_with_supervisor_executable(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    executable: &Path,
    arguments: &[String],
    options: CompositionLaunchOptions<'_>,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    let input = prepare_admitted_composition(store, work_item_id, generation, input)?;
    launch_composition_supervisor(
        store,
        work_item_id,
        generation,
        input,
        executable,
        arguments,
        options,
    )
}

#[doc(hidden)]
pub struct CompositionLaunchOptions<'a> {
    pub environment: &'a [(String, String)],
    pub retry_attempt: Option<&'a str>,
}

pub fn run_composition_supervisor_stdio() -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::fd::BorrowedFd;
        let input = unsafe { BorrowedFd::borrow_raw(libc::STDIN_FILENO) };
        let output = unsafe { BorrowedFd::borrow_raw(libc::STDOUT_FILENO) };
        let mut reader = cockpit_verification::supervisor_pipe::FrameReader::new(
            duplicate_composition_pipe(input)?,
            MAX_COMPOSITION_LAUNCH_BYTES + MAX_COMPOSITION_CONTROL_BYTES,
            MAX_COMPOSITION_LAUNCH_BYTES,
        )
        .map_err(|error| format!("initialize composition input: {error}"))?;
        let mut writer = duplicate_composition_pipe(output)?;
        run_composition_supervisor_protocol(
            |deadline, limit| {
                reader
                    .set_frame_limit(limit)
                    .map_err(|error| error.to_string())?;
                reader
                    .receive_until(deadline)
                    .map_err(|error| error.to_string())
            },
            |bytes, deadline| {
                cockpit_verification::supervisor_pipe::write_until(&mut writer, bytes, deadline)
                    .map_err(|error| format!("write composition protocol: {error}"))
            },
        )
    }
    #[cfg(not(unix))]
    {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut reader = stdin.lock();
        let mut writer = stdout.lock();
        run_composition_supervisor_protocol(
            |_deadline, limit| read_legacy_composition_frame(&mut reader, limit),
            |bytes, _deadline| {
                writer
                    .write_all(bytes)
                    .and_then(|()| writer.flush())
                    .map_err(|error| format!("write composition protocol: {error}"))
            },
        )
    }
}

#[cfg(unix)]
fn duplicate_composition_pipe(fd: std::os::fd::BorrowedFd<'_>) -> Result<fs::File, String> {
    use std::os::fd::AsRawFd;
    let mut metadata: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut metadata) } != 0 {
        return Err(format!(
            "inspect composition pipe: {}",
            io::Error::last_os_error()
        ));
    }
    let kind = metadata.st_mode & libc::S_IFMT;
    if kind != libc::S_IFIFO && kind != libc::S_IFSOCK {
        return Err("composition supervisor requires pipe standard handles".into());
    }
    fd.try_clone_to_owned()
        .map(fs::File::from)
        .map_err(|error| format!("duplicate composition pipe: {error}"))
}

pub fn run_admitted_composition_supervisor(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    receipt: CompositionSupervisorReceipt,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    composition_full_tree_backend_available().map_err(recovery_error)?;
    run_admitted_composition_in_process(store, work_item_id, generation, input, receipt)
}

fn prepare_admitted_composition(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    mut input: CompositionInput,
) -> Result<CompositionInput, CollaborationExecutionError> {
    with_composition_git_budget(|| {
        let admission = store.with_locked_coordination(|locked| {
            refresh_and_admit_composition_action_under_lock(locked, work_item_id, generation)
        })?;
        if !admission.allowed {
            return Err(CollaborationExecutionError::Blocked {
                work_item_id: work_item_id.into(),
                blockers: admission.blockers,
                unknowns: admission.unknowns,
            });
        }
        let identity_blockers =
            verify_composition_identity(store, work_item_id, generation, &mut input, None)?;
        if !identity_blockers.is_empty() {
            return Err(CollaborationExecutionError::Blocked {
                work_item_id: work_item_id.into(),
                blockers: identity_blockers,
                unknowns: Vec::new(),
            });
        }
        input.state_dir = store.root().join("compositions");
        Ok(input)
    })
}

fn composition_action(
    store: &CoordinationStore,
    work_item_id: &str,
) -> Result<CollaborationAction, CoordinationError> {
    let outcomes = store
        .inspect()?
        .registrations
        .into_iter()
        .find(|registration| registration.work_item_id == work_item_id)
        .map(|registration| {
            registration
                .declaration
                .consumed_outcomes
                .into_iter()
                .map(|dependency| ProviderOutcomeKey {
                    provider_work_item_id: dependency.provider_work_item_id,
                    outcome_id: dependency.outcome_id,
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: work_item_id.into(),
        outcomes,
    })
}

fn run_admitted_composition_in_process(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    supervisor_receipt: CompositionSupervisorReceipt,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    let input = prepare_admitted_composition(store, work_item_id, generation, input)?;
    let registered_scope = supervisor_receipt
        .registered_scope
        .as_ref()
        .filter(|scope| {
            scope.owner_work_item_id == work_item_id
                && scope.matches_binding(&input.binding, generation)
        })
        .ok_or_else(|| {
            recovery_error("supervisor receipt has no exact registered generation scope".into())
        })?;
    validate_composition_identity_for_process_start(
        store,
        work_item_id,
        generation,
        &input,
        registered_scope,
    )
    .map_err(recovery_error)?;
    let recheck_scope = registered_scope.clone();
    let start_scope = registered_scope.clone();
    let action = with_composition_git_budget(|| composition_action(store, work_item_id))?;
    let check_store = store.clone();
    let check_work_item_id = work_item_id.to_owned();
    let check_action = action.clone();
    let check_input = input.clone();
    let process_admission_check: ProcessAdmissionCheck = Arc::new(move |_node_id: &str, accept| {
        with_admitted_composition_operation(
            &check_store,
            &check_work_item_id,
            generation,
            check_action.clone(),
            || {
                validate_composition_identity_for_process_start(
                    &check_store,
                    &check_work_item_id,
                    generation,
                    &check_input,
                    &recheck_scope,
                )
            },
            accept,
        )
    });
    let start_store = store.clone();
    let start_work_item_id = work_item_id.to_owned();
    let start_action = action;
    let start_input = input.clone();
    let process_start_gate: ProcessStartGate = Arc::new(
        move |_node_id: &str, spawn: &mut dyn FnMut() -> Result<Child, String>| {
            with_admitted_composition_operation(
                &start_store,
                &start_work_item_id,
                generation,
                start_action.clone(),
                || {
                    validate_composition_identity_for_process_start(
                        &start_store,
                        &start_work_item_id,
                        generation,
                        &start_input,
                        &start_scope,
                    )
                },
                spawn,
            )
        },
    );
    let _owner_interruption_guard = cockpit_verification::OwnerInterruptionGuard::install()?;
    let catalog_loader = || load_native_composition_parent_catalog(store.root());
    Ok(
        cockpit_verification::run_composition_with_supervisor_receipt_and_parent_catalog(
            input,
            process_admission_check,
            process_start_gate,
            supervisor_receipt,
            &catalog_loader,
        )?,
    )
}

fn launch_composition_supervisor(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    executable: &Path,
    arguments: &[String],
    options: CompositionLaunchOptions<'_>,
) -> Result<CompositionAttempt, CollaborationExecutionError> {
    let extra_environment = options.environment;
    let actual_runtime_digest = executable_digest(executable).map_err(recovery_error)?;
    let expected_runtime_digest = &input.binding.verifier.runtime_digest;
    if actual_runtime_digest != *expected_runtime_digest
        || input.binding.verifier.runtime_version != env!("CARGO_PKG_VERSION")
    {
        return Err(recovery_error(
            "composition supervisor executable does not match the exact Runtime identity".into(),
        ));
    }
    let owner = current_composition_process_identity().map_err(recovery_error)?;
    let run_nonce = new_composition_run_nonce();
    let attempt_id = new_supervised_composition_attempt_id(&input, &run_nonce);
    let inspection = with_composition_git_budget(|| store.inspect_collaboration())?;
    if !inspection.unknowns.is_empty() {
        return Err(recovery_error("cannot bind registered composition generations while coordination observation is unknown".into()));
    }
    let registered_scope = composition_registered_scope::observe_scope(
        &input.binding,
        work_item_id,
        inspection.registrations.iter(),
    )
    .filter(|scope| scope.matches_binding(&input.binding, generation))
    .ok_or_else(|| recovery_error("cannot bind every current participant generation".into()))?;
    let launch = CompositionSupervisorLaunch {
        repository_root: input.repository_root.clone(),
        work_item_id: work_item_id.into(),
        generation,
        registered_scope: Some(registered_scope.clone()),
        input: input.clone(),
        attempt_id: attempt_id.clone(),
        run_nonce,
        owner: owner.clone(),
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: actual_runtime_digest.clone(),
    };
    let bounds = composition_protocol_bounds(&input).map_err(recovery_error)?;
    let launch_bytes =
        encode_composition_frame(&launch, MAX_COMPOSITION_LAUNCH_BYTES).map_err(recovery_error)?;
    if let Err(error) = composition_full_tree_backend_available() {
        persist_supervisor_failure(&input, &attempt_id, None, &error)?;
        return Err(recovery_error(error));
    }
    let startup_deadline =
        composition_deadline(COMPOSITION_HANDSHAKE_BUDGET).map_err(recovery_error)?;
    let action = with_composition_git_budget(|| composition_action(store, work_item_id))?;
    let catalog = read_stable_composition_parent_catalog(store.root())
        .map_err(|error| recovery_error(error.to_string()))?;
    let previous = catalog.latest_for_binding(&input.binding);
    let recovery_guidance = |view: &cockpit_verification::CompositionParentView,
                             error: Option<&str>| {
        let current = catalog.latest_for_work_item(work_item_id);
        let registration = (current
            .as_ref()
            .is_some_and(|current| current.attempt_id == view.attempt_id))
        .then(|| with_composition_git_budget(|| store.inspect().ok()))
        .flatten()
        .and_then(|inspection| {
            inspection
                .registrations
                .into_iter()
                .find(|registration| registration.work_item_id == work_item_id)
        });
        composition_recovery_guidance(view, error, registration.as_ref(), false).0
    };
    if let Some(expected) = options.retry_attempt {
        let view = previous.as_ref().filter(|view| view.attempt_id == expected)
            .ok_or_else(|| recovery_error("the selected attempt is no longer current; recheck Outcome for this repository and Work Item".into()))?;
        let prior_scope = view
            .child_attempt
            .as_ref()
            .and_then(|attempt| attempt.supervisor_receipt.as_ref())
            .and_then(|receipt| receipt.registered_scope.as_ref());
        if !composition_registered_scope::scope_evidence_matches(
            prior_scope,
            Some(&registered_scope),
        ) {
            return Err(recovery_error("selected attempt is outside the safe retry rules: it does not bind current participant generations; preserve its evidence and recheck Outcome".into()));
        }
        cockpit_verification::composition::validate_explicit_composition_retry(
            &catalog,
            view,
            &input,
            generation,
            &process_environment_digest(extra_environment),
        )
        .map_err(|error| recovery_error(recovery_guidance(view, Some(&error))))?;
    } else if let Some(view) = &previous
        && view.child_attempt.as_ref().is_some_and(|attempt| {
            attempt.execution_outcome == CompositionExecutionOutcome::Unknown
                && (attempt.processes_spawned != 0 || attempt.active_execution_node.is_some())
        })
    {
        return Err(recovery_error(recovery_guidance(view, None)));
    }
    let deferred_stop = previous
        .as_ref()
        .filter(|view| {
            options.retry_attempt.is_none()
                && view.child_attempt.as_ref().is_some_and(|attempt| {
                    attempt.cleanup_disposition
                        == cockpit_verification::CompositionCleanupDisposition::Deferred
                })
        })
        .map(|view| {
            cockpit_verification::composition::stopped_deferred_composition_receipt(
                &catalog,
                view,
                &input,
                generation,
                &registered_scope,
                &process_environment_digest(extra_environment),
            )
            .map_err(|error| {
                if let cockpit_verification::composition::DeferredPredecessorProofError::Refused(
                    refusal,
                ) = &error
                    && view.parent_context_valid
                    && view.binding == input.binding
                    && let Some(receipt) = view
                        .child_attempt
                        .as_ref()
                        .and_then(|attempt| attempt.supervisor_receipt.as_ref())
                    && receipt.attempt_id == view.attempt_id
                    && receipt.registered_scope.as_ref() == Some(&registered_scope)
                    && let Ok(Some(conflict)) = observe_deferred_scope_conflict(
                        store,
                        work_item_id,
                        generation,
                        &input.binding,
                        *refusal,
                        receipt,
                    )
                {
                    return CollaborationExecutionError::Coordination(conflict);
                }
                recovery_error(recovery_guidance(view, Some(&error.to_string())))
            })
        })
        .transpose()?;
    let lease = CompositionScopeLease::begin_with_deferred_predecessor(
        store,
        work_item_id,
        generation,
        attempt_id.clone(),
        launch.run_nonce.clone(),
        input.binding.clone(),
        (
            |occupied| {
                scope_stop_verified(&catalog, occupied, options.retry_attempt, &input.state_dir)
            },
            deferred_stop,
        ),
    )?;
    let spawn_store = store.clone();
    let spawn_work_item_id = work_item_id.to_owned();
    let spawn_input = input.clone();
    let spawn_executable = executable.to_path_buf();
    let spawn_arguments = arguments.to_vec();
    let spawn_environment = extra_environment.to_vec();
    let spawn_helper = || {
        Command::new(&spawn_executable)
            .args(&spawn_arguments)
            .envs(spawn_environment.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("spawn exact Runtime composition supervisor: {error}"))
    };
    let attempt_started_at_unix_nanos = parent_observation_now();
    let child = with_composition_parent_capacity(&launch, || {
        with_admitted_composition_operation(
            store,
            work_item_id,
            generation,
            action,
            || {
                validate_composition_identity_for_process_start(
                    &spawn_store,
                    &spawn_work_item_id,
                    generation,
                    &spawn_input,
                    &registered_scope,
                )
            },
            spawn_helper,
        )
    });
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            finish_prepared_scope(lease, false);
            return Err(recovery_error(error));
        }
    };
    let mut parent_identity =
        composition_parent_identity(&launch, child.id(), attempt_started_at_unix_nanos);
    let mut parent_phase = "take_pipe";
    let mut release_may_have_been_delivered = false;
    let mut completed_status = None;
    let result = (|| -> Result<CompositionAttempt, CollaborationExecutionError> {
        let stdout = match child.stdout.take() {
            Some(stdout) => stdout,
            None => {
                return Err(recovery_error(
                    "composition supervisor stdout is unavailable".into(),
                ));
            }
        };
        let mut stdin = match child.stdin.take() {
            Some(stdin) => stdin,
            None => {
                return Err(recovery_error(
                    "composition supervisor stdin is unavailable".into(),
                ));
            }
        };
        let messages = match supervisor_output_channel(stdout, bounds.reply_bytes) {
            Ok(messages) => messages,
            Err(error) => {
                return Err(recovery_error(error));
            }
        };
        parent_phase = "launch_write";
        if let Err(error) =
            write_composition_bytes_until(&mut stdin, &launch_bytes, startup_deadline)
        {
            return Err(recovery_error(error));
        }
        parent_phase = "ready_read";
        let ready: CompositionSupervisorReady = match read_composition_message_until(
            &messages,
            startup_deadline,
            MAX_COMPOSITION_READY_BYTES,
        ) {
            Ok(ready) => ready,
            Err(error) => {
                return Err(recovery_error(error));
            }
        };
        parent_phase = "ready_identity";
        let observed_supervisor =
            match cockpit_verification::observe_composition_process_identity(child.id()) {
                Ok(identity) => identity,
                Err(error) => {
                    return Err(recovery_error(error));
                }
            };
        parent_identity.observed_supervisor = Some(observed_supervisor.clone());
        if ready.schema_version != 1
            || ready.supervisor.process_id != child.id()
            || ready.supervisor != observed_supervisor
            || ready.runtime_version != launch.runtime_version
            || ready.runtime_digest != launch.runtime_digest
        {
            return Err(recovery_error(
                "composition supervisor ready identity does not match the spawned Runtime".into(),
            ));
        }
        parent_phase = "receipt_binding";
        let receipt = match build_supervisor_receipt(
            &input,
            &launch,
            &ready,
            extra_environment,
            startup_deadline,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                return Err(recovery_error(error));
            }
        };
        parent_identity.registered_receipt = Some(receipt.clone());
        parent_phase = "registration_publication";
        if let Err(error) = persist_supervisor_registration(&input.state_dir, &receipt) {
            return Err(recovery_error(error));
        }
        parent_phase = "admission_revalidation";
        let prepared_again =
            prepare_admitted_composition(store, work_item_id, generation, input.clone()).and_then(
                |prepared| {
                    validate_composition_identity_for_process_start(
                        store,
                        work_item_id,
                        generation,
                        &prepared,
                        &registered_scope,
                    )
                    .map_err(recovery_error)
                },
            );
        if let Err(error) = prepared_again {
            let detail = error.to_string();
            let abort_deadline =
                composition_deadline(COMPOSITION_HANDSHAKE_BUDGET).map_err(recovery_error)?;
            let exchange = (|| {
                parent_phase = "abort_write";
                send_composition_control(
                    &mut stdin,
                    &CompositionSupervisorControl::Abort {
                        reason: detail.clone(),
                        receipt: receipt.clone(),
                    },
                    abort_deadline,
                )?;
                parent_phase = "abort_reply";
                let reply = read_terminal_composition_message::<CompositionSupervisorReply>(
                    &messages,
                    abort_deadline,
                    bounds.reply_bytes,
                )?;
                parent_phase = "abort_exit";
                let status = finish_composition_child_until(&mut child, abort_deadline)?;
                completed_status = Some(status);
                Ok::<_, String>((reply, status))
            })();
            let (reply, status) = match exchange {
                Ok(result) => result,
                Err(exchange_error) => {
                    return Err(recovery_error(format!(
                        "{detail}; abort acknowledgement: {exchange_error}"
                    )));
                }
            };
            parent_phase = "abort_validation";
            if !status.success() || reply.error.as_deref() != Some(detail.as_str()) {
                return Err(recovery_error(format!(
                    "composition supervisor abort reply was inconsistent (status={status})"
                )));
            }
            let Some(attempt) = reply.attempt else {
                return Err(recovery_error(
                    "composition supervisor abort reply omitted its durable attempt".into(),
                ));
            };
            if attempt.attempt_id != attempt_id
                || attempt.supervisor_receipt.as_ref() != Some(&receipt)
                || attempt.execution_outcome != CompositionExecutionOutcome::Unknown
                || attempt.passed
                || attempt.processes_spawned != 0
                || !attempt.execution_records.is_empty()
            {
                return Err(recovery_error("composition supervisor abort attempt did not close the registered receipt without spawning a verifier".into()));
            }
            parent_phase = "aborted_before_release";
            return Err(error);
        }
        let execution_deadline =
            composition_deadline(bounds.execution_budget).map_err(recovery_error)?;
        let control_deadline = composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)
            .map_err(recovery_error)?
            .min(execution_deadline);
        parent_phase = "scope_publication";
        lease.arm(&receipt)?;
        parent_phase = "release_write";
        release_may_have_been_delivered = true;
        if let Err(error) = send_composition_control(
            &mut stdin,
            &CompositionSupervisorControl::Release {
                receipt: receipt.clone(),
            },
            control_deadline,
        ) {
            return Err(recovery_error(error));
        }
        drop(stdin);
        parent_phase = "reply_read";
        let reply: CompositionSupervisorReply = match read_terminal_composition_message(
            &messages,
            execution_deadline,
            bounds.reply_bytes,
        ) {
            Ok(reply) => reply,
            Err(error) => {
                return Err(recovery_error(error));
            }
        };
        parent_phase = "worker_exit";
        let status = match finish_composition_child_until(&mut child, execution_deadline) {
            Ok(status) => status,
            Err(error) => {
                return Err(recovery_error(error));
            }
        };
        completed_status = Some(status);
        parent_phase = "reply_validation";
        let Some(attempt) = reply.attempt else {
            let error = reply
                .error
                .unwrap_or_else(|| "composition supervisor returned no attempt".into());
            return Err(recovery_error(error));
        };
        let returned_receipt_matches =
            attempt.supervisor_receipt.as_ref().is_some_and(|returned| {
                let mut expected = receipt.clone();
                expected.execution_records_digest =
                    execution_records_digest(&attempt.execution_records);
                expected.descendants_reaped_to_echild = returned.descendants_reaped_to_echild;
                &expected == returned
            });
        if attempt.attempt_id != attempt_id
            || attempt.binding != input.binding
            || attempt.owner_pid != Some(receipt.supervisor.process_id)
            || !returned_receipt_matches
        {
            return Err(recovery_error(
                "composition supervisor returned an attempt with mismatched ownership evidence"
                    .into(),
            ));
        }
        if !status.success() || reply.error.is_some() {
            return Err(recovery_error(reply.error.unwrap_or_else(|| {
                format!("composition supervisor exited with {status}")
            })));
        }
        Ok(attempt)
    })();
    match result {
        Ok(attempt) => {
            if scope_terminal_is_safe(&attempt) {
                finish_prepared_scope(lease, attempt.is_coherent_successful_terminal());
            }
            if attempt.passed {
                validate_composition_identity_for_process_start(
                    store,
                    work_item_id,
                    generation,
                    &input,
                    &registered_scope,
                )
                .map_err(recovery_error)?;
            }
            Ok(attempt)
        }
        Err(error) => {
            if !release_may_have_been_delivered {
                finish_prepared_scope(lease, false);
            }
            Err(record_failed_parent_operation(
                store.root(),
                &mut child,
                parent_identity,
                parent_phase,
                release_may_have_been_delivered,
                completed_status,
                error,
            ))
        }
    }
}
fn finish_prepared_scope(lease: CompositionScopeLease<'_>, retire_predecessor: bool) {
    if let Err(error) = lease.finish_successor(retire_predecessor) {
        eprintln!("composition scope cleanup retained; keep the recorded Outcome: {error}");
    }
}

fn scope_terminal_is_safe(attempt: &CompositionAttempt) -> bool {
    if attempt.is_coherent_successful_terminal() {
        return true;
    }
    !attempt.owned_tree_termination_unknown
        && attempt.active_execution_node.is_none()
        && attempt.active_process_group_id.is_none()
        && attempt.active_process_group_identity.is_none()
        && attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.removed)
        && attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                && receipt.descendants_reaped_to_echild
        })
}

pub(super) fn scope_stop_verified(
    catalog: &cockpit_verification::CompositionParentCatalog,
    occupied: &CompositionScopeClaim,
    approved_retry_or_pause: Option<&str>,
    state_dir: &Path,
) -> bool {
    let Some(view) = catalog.view_for_attempt(&occupied.attempt_id) else {
        return false;
    };
    if approved_retry_or_pause == Some(occupied.attempt_id.as_str()) {
        if view.binding != occupied.binding || !view.parent_context_valid {
            return false;
        }
        return cockpit_verification::composition::stopped_unknown_composition_receipt(
            catalog, &view, state_dir,
        )
        .is_ok_and(|receipt| occupied.matches_receipt(receipt));
    }
    scope_observed_stop_verified(&view, occupied)
}

pub(super) fn scope_observed_stop_verified(
    view: &cockpit_verification::CompositionParentView,
    occupied: &CompositionScopeClaim,
) -> bool {
    if view.binding != occupied.binding || !view.parent_context_valid {
        return false;
    }
    view.child_attempt.as_ref().is_some_and(|attempt| {
        scope_terminal_is_safe(attempt)
            && attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
                occupied.matches_receipt(receipt)
                    && receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                    && receipt.descendants_reaped_to_echild
            })
    })
}

fn run_composition_supervisor_protocol<R, W>(
    mut read_frame: R,
    mut write_frame: W,
) -> Result<(), String>
where
    R: FnMut(Instant, usize) -> Result<Option<Vec<u8>>, String>,
    W: FnMut(&[u8], Instant) -> Result<(), String>,
{
    composition_full_tree_backend_available()?;
    let backend = cockpit_verification::initialize_composition_supervisor_backend()?;
    let supervisor = current_composition_process_identity()?;
    let executable = std::env::current_exe()
        .map_err(|error| format!("resolve running Runtime executable: {error}"))?;
    let actual_runtime_digest = executable_digest(&executable)?;
    let startup_deadline = composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)?;
    let line = read_frame(startup_deadline, MAX_COMPOSITION_LAUNCH_BYTES)?
        .ok_or("composition supervisor launch channel closed before request")?;
    let launch: CompositionSupervisorLaunch = serde_json::from_slice(&line)
        .map_err(|error| format!("decode composition supervisor launch: {error}"))?;
    let bounds = composition_protocol_bounds(&launch.input)?;
    let runtime_version = env!("CARGO_PKG_VERSION");
    if launch.runtime_version != runtime_version
        || launch.runtime_digest != actual_runtime_digest
        || launch.input.binding.verifier.runtime_version != runtime_version
        || launch.input.binding.verifier.runtime_digest != actual_runtime_digest
        || launch.repository_root != launch.input.repository_root
        || !launch.registered_scope.as_ref().is_some_and(|scope| {
            scope.owner_work_item_id == launch.work_item_id
                && scope.matches_binding(&launch.input.binding, launch.generation)
        })
        || launch.attempt_id.trim().is_empty()
        || launch.run_nonce.trim().is_empty()
    {
        return Err("composition supervisor launch is not bound to this exact Runtime".into());
    }
    let ready = CompositionSupervisorReady {
        schema_version: 1,
        supervisor: supervisor.clone(),
        runtime_version: runtime_version.into(),
        runtime_digest: actual_runtime_digest.clone(),
    };
    send_composition_frame(
        &mut write_frame,
        &ready,
        MAX_COMPOSITION_READY_BYTES,
        startup_deadline,
    )?;
    let control_deadline = composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)?;

    let control_frame = read_frame(control_deadline, MAX_COMPOSITION_CONTROL_BYTES);
    if !matches!(control_frame, Ok(Some(_))) {
        let failure = match &control_frame {
            Ok(None) => "composition supervisor control channel closed before release".to_owned(),
            Err(error) => format!("composition supervisor control failed before release: {error}"),
            Ok(Some(_)) => unreachable!("checked complete control above"),
        };
        let receipt = read_supervisor_registration(&launch.input.state_dir, &launch.attempt_id)?;
        let attempt = cockpit_verification::record_composition_supervisor_failure(
            launch.input.clone(),
            launch.attempt_id.clone(),
            receipt,
            failure.clone(),
        )
        .map_err(|error| format!("persist closed-channel composition attempt: {error}"))?;
        send_composition_frame(
            &mut write_frame,
            &CompositionSupervisorReply {
                attempt: Some(attempt),
                error: Some(failure.clone()),
            },
            bounds.reply_bytes,
            composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)?,
        )?;
        return Err(failure);
    }
    let line = control_frame
        .expect("complete control checked above")
        .expect("present frame checked above");
    let control: CompositionSupervisorControl = serde_json::from_slice(&line)
        .map_err(|error| format!("decode composition supervisor control: {error}"))?;
    let terminal_deadline = composition_deadline(bounds.execution_budget)?;
    let receipt = match control {
        CompositionSupervisorControl::Abort { reason, receipt } => {
            validate_supervisor_registration(&launch.input.state_dir, &receipt)?;
            let attempt = cockpit_verification::record_composition_supervisor_failure(
                launch.input.clone(),
                launch.attempt_id.clone(),
                Some(receipt),
                format!("supervisor_aborted_before_release:{reason}"),
            )
            .map_err(|error| format!("persist aborted composition attempt: {error}"))?;
            send_composition_frame(
                &mut write_frame,
                &CompositionSupervisorReply {
                    attempt: Some(attempt),
                    error: Some(reason),
                },
                bounds.reply_bytes,
                composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)?,
            )?;
            return Ok(());
        }
        CompositionSupervisorControl::Release { receipt } => receipt,
    };
    if let Err(error) =
        validate_supervisor_release(&launch, &receipt, &supervisor, backend, control_deadline)
    {
        let attempt = cockpit_verification::record_composition_supervisor_failure(
            launch.input.clone(),
            launch.attempt_id.clone(),
            Some(receipt),
            format!("supervisor_release_invalid:{error}"),
        )
        .ok();
        send_composition_frame(
            &mut write_frame,
            &CompositionSupervisorReply {
                attempt,
                error: Some(error),
            },
            bounds.reply_bytes,
            composition_deadline(COMPOSITION_HANDSHAKE_BUDGET)?,
        )?;
        return Ok(());
    }

    let repository = GitRepository::discover(&launch.repository_root)
        .map_err(|error| format!("discover supervisor repository: {error}"))?;
    let store = CoordinationStore::open(&repository, launch.input.binding.verifier.clone())
        .map_err(|error| format!("open supervisor coordination store: {error}"))?;
    let result = run_admitted_composition_supervisor(
        &store,
        &launch.work_item_id,
        launch.generation,
        launch.input.clone(),
        receipt.clone(),
    );
    match result {
        Ok(attempt) => send_composition_frame(
            &mut write_frame,
            &CompositionSupervisorReply {
                attempt: Some(attempt),
                error: None,
            },
            bounds.reply_bytes,
            terminal_deadline,
        ),
        Err(error) => {
            let detail = error.to_string();
            let attempt = cockpit_verification::record_composition_supervisor_failure(
                launch.input,
                launch.attempt_id,
                Some(receipt),
                detail.clone(),
            )
            .ok();
            send_composition_frame(
                &mut write_frame,
                &CompositionSupervisorReply {
                    attempt,
                    error: Some(detail),
                },
                bounds.reply_bytes,
                terminal_deadline,
            )
        }
    }
}

fn validate_supervisor_release(
    launch: &CompositionSupervisorLaunch,
    receipt: &CompositionSupervisorReceipt,
    supervisor: &cockpit_verification::CompositionProcessIdentity,
    backend: CompositionSupervisorBackend,
    snapshot_deadline: Instant,
) -> Result<(), String> {
    if receipt.schema_version != 1
        || receipt.backend != backend
        || receipt.attempt_id != launch.attempt_id
        || receipt.run_nonce != launch.run_nonce
        || receipt.generation != launch.generation
        || receipt.registered_scope != launch.registered_scope
        || receipt.owner != launch.owner
        || receipt.supervisor != *supervisor
        || receipt.runtime_version != launch.runtime_version
        || receipt.runtime_digest != launch.runtime_digest
        || receipt.repository_id != launch.input.binding.repository_id
        || receipt.target_sha != launch.input.binding.target_sha
        || receipt.command_plan_digest
            != cockpit_verification::composition_commands_digest(&launch.input.commands)
        || receipt.input_environment_digest != input_environment_digest(&launch.input)
        || receipt.environment_digest != process_environment_digest(&[])
        || receipt.snapshot_digest != target_snapshot_digest(&launch.input, snapshot_deadline)?
        || receipt.linux_boot_id != composition_linux_boot_id()?
        || receipt.execution_records_digest != execution_records_digest(&[])
        || receipt.descendants_reaped_to_echild
    {
        return Err(
            "supervisor receipt does not bind the ready Runtime and exact composition input".into(),
        );
    }
    validate_supervisor_registration(&launch.input.state_dir, receipt)
}

fn build_supervisor_receipt(
    input: &CompositionInput,
    launch: &CompositionSupervisorLaunch,
    ready: &CompositionSupervisorReady,
    extra_environment: &[(String, String)],
    snapshot_deadline: Instant,
) -> Result<CompositionSupervisorReceipt, String> {
    let backend = if cfg!(target_os = "linux") {
        CompositionSupervisorBackend::LinuxSubreaper
    } else if cfg!(windows) {
        CompositionSupervisorBackend::WindowsProcessGroup
    } else {
        CompositionSupervisorBackend::UnixProcessGroup
    };
    if backend == CompositionSupervisorBackend::LinuxSubreaper
        && (launch.owner.start_time_ticks.is_none() || ready.supervisor.start_time_ticks.is_none())
    {
        return Err("Linux supervisor receipt lacks PID start-time identities".into());
    }
    Ok(CompositionSupervisorReceipt {
        schema_version: 1,
        backend,
        attempt_id: launch.attempt_id.clone(),
        run_nonce: launch.run_nonce.clone(),
        generation: launch.generation,
        registered_scope: launch.registered_scope.clone(),
        owner: launch.owner.clone(),
        supervisor: ready.supervisor.clone(),
        linux_boot_id: composition_linux_boot_id()?,
        environment_digest: process_environment_digest(extra_environment),
        runtime_version: launch.runtime_version.clone(),
        runtime_digest: launch.runtime_digest.clone(),
        repository_id: input.binding.repository_id.clone(),
        target_sha: input.binding.target_sha.clone(),
        snapshot_digest: target_snapshot_digest(input, snapshot_deadline)?,
        command_plan_digest: cockpit_verification::composition_commands_digest(&input.commands),
        input_environment_digest: input_environment_digest(input),
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    })
}

fn target_snapshot_digest(input: &CompositionInput, deadline: Instant) -> Result<Digest, String> {
    GitRepository::commit_tree_oid_until(
        &input.repository_root,
        &input.binding.target_sha,
        deadline,
    )
    .map(|tree| Digest::sha256_bytes(tree.as_bytes()))
    .map_err(|error| format!("resolve composition target tree: {error}"))
}

fn input_environment_digest(input: &CompositionInput) -> Digest {
    let values = input
        .commands
        .iter()
        .map(|command| (&command.node_id, &command.environment))
        .collect::<Vec<_>>();
    Digest::sha256_bytes(&serde_json::to_vec(&values).expect("command environments serialize"))
}

fn process_environment_digest(extra: &[(String, String)]) -> Digest {
    let mut environment = std::env::vars_os()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    environment.extend(extra.iter().cloned());
    Digest::sha256_bytes(&serde_json::to_vec(&environment).expect("process environment serializes"))
}

fn executable_digest(executable: &Path) -> Result<Digest, String> {
    let bytes = fs::read(executable).map_err(|error| {
        format!(
            "read exact Runtime executable {}: {error}",
            executable.display()
        )
    })?;
    Ok(Digest::sha256_bytes(&bytes))
}

fn persist_supervisor_registration(
    state_dir: &Path,
    receipt: &CompositionSupervisorReceipt,
) -> Result<(), String> {
    let directory = state_dir.join("supervisors");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("create supervisor registration directory: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("restrict supervisor registration directory: {error}"))?;
    }
    let path = supervisor_registration_path(&directory, &receipt.attempt_id);
    let temporary = supervisor_registration_staging_path(&path, &new_composition_run_nonce());
    let bytes = serde_json::to_vec_pretty(receipt)
        .map_err(|error| format!("encode supervisor registration: {error}"))?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| format!("create supervisor registration: {error}"))?;
    file.write_all(&bytes)
        .map_err(|error| format!("write supervisor registration: {error}"))?;
    file.sync_all()
        .map_err(|error| format!("sync supervisor registration: {error}"))?;
    fs::rename(&temporary, &path)
        .map_err(|error| format!("publish supervisor registration: {error}"))?;
    #[cfg(unix)]
    fs::File::open(&directory)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("sync supervisor registration directory: {error}"))?;
    Ok(())
}

fn validate_supervisor_registration(
    state_dir: &Path,
    expected: &CompositionSupervisorReceipt,
) -> Result<(), String> {
    let registered = read_supervisor_registration(state_dir, &expected.attempt_id)?
        .ok_or_else(|| "durable supervisor registration is missing".to_owned())?;
    if registered != *expected {
        return Err("durable supervisor registration differs from release receipt".into());
    }
    Ok(())
}

fn read_supervisor_registration(
    state_dir: &Path,
    attempt_id: &str,
) -> Result<Option<CompositionSupervisorReceipt>, String> {
    let path = supervisor_registration_path(&state_dir.join("supervisors"), attempt_id);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "read durable supervisor registration {}: {error}",
                path.display()
            ));
        }
    };
    let registered: CompositionSupervisorReceipt = serde_json::from_slice(&bytes)
        .map_err(|error| format!("decode durable supervisor registration: {error}"))?;
    if registered.attempt_id != attempt_id {
        return Err("durable supervisor registration attempt identity mismatch".into());
    }
    Ok(Some(registered))
}

fn supervisor_registration_staging_path(path: &Path, nonce: &str) -> std::path::PathBuf {
    let nonce = portable_supervisor_digest_component(nonce);
    path.with_extension(format!("{nonce}.tmp"))
}

fn supervisor_registration_path(directory: &Path, attempt_id: &str) -> std::path::PathBuf {
    let digest = Digest::sha256_bytes(attempt_id.as_bytes());
    let stem = portable_supervisor_digest_component(digest.as_str());
    directory.join(format!("{stem}.json"))
}

mod supervisor_registration_name_rule;

fn portable_supervisor_digest_component(digest: &str) -> String {
    digest
        .bytes()
        .map(|byte| supervisor_registration_name_rule::portable_supervisor_digest_byte!(byte))
        .map(char::from)
        .collect()
}

mod backend_rule;

fn composition_full_tree_backend_available() -> Result<(), String> {
    if backend_rule::supports_full_composition_supervision!(cfg!(unix), cfg!(target_os = "linux")) {
        Ok(())
    } else {
        Err(
            "composition full-owned-descendant supervision is unsupported on this Unix platform"
                .into(),
        )
    }
}

#[cfg(test)]
type ParentPublicationHook = Box<dyn FnOnce(&Dir, &str)>;
#[cfg(test)]
type ChildCatalogReadHook = Box<dyn FnMut(&Dir)>;
#[cfg(test)]
thread_local! {
    static BEFORE_PARENT_OBSERVATION_PUBLISH: std::cell::RefCell<Option<ParentPublicationHook>> = const { std::cell::RefCell::new(None) };
    static AFTER_CHILD_CATALOG_READ: std::cell::RefCell<Option<ChildCatalogReadHook>> = const { std::cell::RefCell::new(None) };
}

const MAX_COMPOSITION_PARENT_RECORD_BYTES: u64 = 128 * 1024;
const MAX_COMPOSITION_PARENT_EVENT_BYTES: usize = 64 * 1024;
const MAX_COMPOSITION_CHILD_RECORD_BYTES: u64 = 128 * 1024 * 1024;

fn composition_parent_identity(
    launch: &CompositionSupervisorLaunch,
    child_pid: u32,
    attempt_started_at_unix_nanos: u128,
) -> cockpit_verification::CompositionParentIdentity {
    cockpit_verification::CompositionParentIdentity {
        attempt_id: launch.attempt_id.clone(),
        run_nonce: launch.run_nonce.clone(),
        binding: launch.input.binding.clone(),
        launch_input_identity: launch.input.identity.clone(),
        generation: launch.generation,
        owner: launch.owner.clone(),
        child_pid,
        observed_supervisor: None,
        registered_receipt: None,
        command_plan_digest: cockpit_verification::composition_commands_digest(
            &launch.input.commands,
        ),
        input_environment_digest: input_environment_digest(&launch.input),
        attempt_started_at_unix_nanos,
    }
}

fn with_composition_parent_capacity<T>(
    launch: &CompositionSupervisorLaunch,
    spawn: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    use cockpit_verification::{
        CompositionParentCleanup, CompositionParentEvent, CompositionParentObservation,
        CompositionParentObservationFacts, CompositionProcessIdentity,
    };
    let supervisor = CompositionProcessIdentity {
        process_id: i32::MAX as u32,
        start_time_ticks: Some(u64::MAX),
        process_group_id: Some(u32::MAX),
        session_id: Some(u32::MAX),
    };
    let digest = Digest::sha256_bytes(b"parent-record-capacity-only");
    let mut identity = composition_parent_identity(launch, supervisor.process_id, u128::MAX);
    identity.observed_supervisor = Some(supervisor.clone());
    identity.registered_receipt = Some(CompositionSupervisorReceipt {
        schema_version: u32::MAX,
        backend: CompositionSupervisorBackend::WindowsProcessGroup,
        attempt_id: launch.attempt_id.clone(),
        run_nonce: launch.run_nonce.clone(),
        generation: launch.generation,
        registered_scope: launch.registered_scope.clone(),
        owner: launch.owner.clone(),
        supervisor,
        linux_boot_id: Some("\0".repeat(64)),
        environment_digest: digest.clone(),
        runtime_version: launch.runtime_version.clone(),
        runtime_digest: launch.runtime_digest.clone(),
        repository_id: launch.input.binding.repository_id.clone(),
        target_sha: launch.input.binding.target_sha.clone(),
        snapshot_digest: digest.clone(),
        command_plan_digest: identity.command_plan_digest.clone(),
        input_environment_digest: identity.input_environment_digest.clone(),
        execution_records_digest: digest.clone(),
        descendants_reaped_to_echild: false,
    });
    for event in [
        CompositionParentEvent::Failure {
            phase: String::new(),
            diagnostic: String::new(),
            release_may_have_been_delivered: false,
        },
        CompositionParentEvent::Cleanup {
            failure_observation_id: digest.clone(),
            facts: CompositionParentCleanup {
                child_reaped: Some(false),
                exit_code: Some(i32::MIN),
                termination_signal: Some(i32::MIN),
                actions: Vec::new(),
                diagnostic: Some(String::new()),
            },
        },
    ] {
        let observation = CompositionParentObservation {
            observation_id: digest.clone(),
            facts: CompositionParentObservationFacts {
                schema_version: 1,
                kind: "composition_parent_observation".into(),
                identity: identity.clone(),
                event,
                observed_at_unix_nanos: u128::MAX,
                passed: false,
                post_execution_identity_validated: false,
            },
        };
        let mut writer = LimitedCompositionBuffer {
            bytes: Vec::new(),
            limit: MAX_COMPOSITION_PARENT_RECORD_BYTES as usize
                - MAX_COMPOSITION_PARENT_EVENT_BYTES,
        };
        serde_json::to_writer_pretty(&mut writer, &observation).map_err(|_| {
            "composition parent observation identity cannot reserve the full failure/cleanup event budget before spawn; not truncated".to_owned()
        })?;
    }
    spawn()
}

fn validate_composition_parent_event_capacity(
    event: &cockpit_verification::CompositionParentEvent,
) -> Result<(), String> {
    #[derive(Serialize)]
    struct Facts<'a> {
        event: &'a cockpit_verification::CompositionParentEvent,
    }
    #[derive(Serialize)]
    struct Envelope<'a> {
        facts: Facts<'a>,
    }
    let mut writer = LimitedCompositionBuffer {
        bytes: Vec::new(),
        limit: MAX_COMPOSITION_PARENT_EVENT_BYTES,
    };
    serde_json::to_writer_pretty(&mut writer, &Envelope { facts: Facts { event } })
        .map_err(|_| "composition parent event exceeds its encoded byte limit; original observation retained in memory, not truncated or durably published".to_owned())
}
const MAX_COMPOSITION_CATALOG_ENTRIES: usize = 4096;
const MAX_COMPOSITION_CATALOG_BYTES: usize = 256 * 1024 * 1024;

pub(super) const COMPOSITION_CATALOG_RECHECK: &str = "Composition records are changing. The result is unknown and protection stays in place. Cockpit will recheck on the next normal Outcome read. To recheck now, use work-item outcome --json with the same --repo and --id, or MCP work_item_outcome.";

#[derive(Debug, Error)]
pub(super) enum CompositionCatalogReadError {
    #[error("{0}")]
    Changed(&'static str),
    #[error("{0}")]
    Invalid(String),
}

impl From<String> for CompositionCatalogReadError {
    fn from(error: String) -> Self {
        Self::Invalid(error)
    }
}

impl From<&str> for CompositionCatalogReadError {
    fn from(error: &str) -> Self {
        error.to_owned().into()
    }
}

fn child_catalog_entry_names(
    directory: &Dir,
) -> Result<BTreeSet<std::ffi::OsString>, CompositionCatalogReadError> {
    let mut names = BTreeSet::new();
    for (index, entry) in directory
        .entries()
        .map_err(|error| error.to_string())?
        .enumerate()
    {
        if index >= MAX_COMPOSITION_CATALOG_ENTRIES {
            return Err("composition catalog entry limit".into());
        }
        names.insert(entry.map_err(|error| error.to_string())?.file_name());
    }
    Ok(names)
}

struct NativeCompositionParentStore {
    path: std::path::PathBuf,
    pinned_root: crate::legacy_closeout_source::PinnedRoot,
    compositions: Dir,
    compositions_identity: [u64; 2],
    observations: Option<Dir>,
    observations_identity: Option<[u64; 2]>,
}

impl NativeCompositionParentStore {
    fn open(coordination_root: &Path, create: bool) -> Result<Option<Self>, String> {
        let pinned_root = crate::legacy_closeout_source::PinnedRoot::open(coordination_root)
            .map_err(|error| error.to_string())?;
        let root = pinned_root.directory().map_err(|error| error.to_string())?;
        let path = coordination_root.join("compositions");
        let compositions = if create {
            crate::evidence_store::create_and_open_cap_directory(&root, "compositions", &path)
                .map_err(|error| error.to_string())?
        } else {
            match root.symlink_metadata("compositions") {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.to_string()),
                Ok(_) => crate::evidence_store::open_cap_directory_nofollow_strict(
                    &root,
                    "compositions",
                    &path,
                )
                .map_err(|error| error.to_string())?,
            }
        };
        let compositions_identity =
            crate::legacy_closeout_source::directory_identity(&path, &compositions)
                .map_err(|error| error.to_string())?;
        let observations_path = path.join("parent-observations");
        let observations = if create {
            Some(
                crate::evidence_store::create_and_open_cap_directory(
                    &compositions,
                    "parent-observations",
                    &observations_path,
                )
                .map_err(|error| error.to_string())?,
            )
        } else {
            match compositions.symlink_metadata("parent-observations") {
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.to_string()),
                Ok(_) => Some(
                    crate::evidence_store::open_cap_directory_nofollow_strict(
                        &compositions,
                        "parent-observations",
                        &observations_path,
                    )
                    .map_err(|error| error.to_string())?,
                ),
            }
        };
        let observations_identity = observations
            .as_ref()
            .map(|directory| {
                crate::legacy_closeout_source::directory_identity(&observations_path, directory)
                    .map_err(|error| error.to_string())
            })
            .transpose()?;
        let store = Self {
            path,
            pinned_root,
            compositions,
            compositions_identity,
            observations,
            observations_identity,
        };
        store.require_current()?;
        Ok(Some(store))
    }

    fn require_current(&self) -> Result<(), String> {
        self.pinned_root
            .require_current()
            .map_err(|error| error.to_string())?;
        let root = self
            .pinned_root
            .directory()
            .map_err(|error| error.to_string())?;
        let compositions = crate::evidence_store::open_cap_directory_nofollow_strict(
            &root,
            "compositions",
            &self.path,
        )
        .map_err(|error| error.to_string())?;
        if crate::legacy_closeout_source::directory_identity(&self.path, &compositions)
            .map_err(|error| error.to_string())?
            != self.compositions_identity
        {
            return Err("composition parent store directory changed".into());
        }
        let observations_path = self.path.join("parent-observations");
        match self.observations_identity {
            Some(identity) => {
                let current = crate::evidence_store::open_cap_directory_nofollow_strict(
                    &compositions,
                    "parent-observations",
                    &observations_path,
                )
                .map_err(|error| error.to_string())?;
                if crate::legacy_closeout_source::directory_identity(&observations_path, &current)
                    .map_err(|error| error.to_string())?
                    != identity
                {
                    return Err("composition parent observations directory changed".into());
                }
            }
            None => match compositions.symlink_metadata("parent-observations") {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
                Ok(_) => return Err("composition parent observations appeared during read".into()),
            },
        }
        Ok(())
    }

    fn publish(
        &self,
        observation: &cockpit_verification::CompositionParentObservation,
    ) -> Result<(), String> {
        observation.validate().map_err(|error| error.to_string())?;
        validate_composition_parent_event_capacity(&observation.facts.event)?;
        self.require_current()?;
        let directory = self
            .observations
            .as_ref()
            .ok_or("parent observation store is read-only")?;
        let bytes = serde_json::to_vec_pretty(observation).map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_COMPOSITION_PARENT_RECORD_BYTES {
            return Err(
                "composition parent observation exceeds its byte limit; not truncated".into(),
            );
        }
        let name = format!(
            "{}.json",
            observation
                .observation_id
                .to_string()
                .strip_prefix("sha256:")
                .ok_or("invalid observation digest")?
        );
        #[cfg(test)]
        BEFORE_PARENT_OBSERVATION_PUBLISH.with_borrow_mut(|pending| {
            if let Some(hook) = pending.take() {
                hook(directory, &name);
            }
        });
        crate::evidence_store::write_cap_immutable(
            directory,
            &name,
            &self.path.join("parent-observations").join(&name),
            &bytes,
        )
        .map_err(|error| error.to_string())?;
        self.require_current()?;
        Ok(())
    }

    fn catalog(
        &self,
    ) -> Result<cockpit_verification::CompositionParentCatalog, CompositionCatalogReadError> {
        let handle = self
            .compositions
            .try_clone()
            .map_err(|error| error.to_string())?
            .into_std_file();
        let before = directory_change_token(&handle).map_err(|error| error.to_string())?;
        let child_names = child_catalog_entry_names(&self.compositions)?;
        let mut attempts = Vec::new();
        let mut catalog_bytes = 0_usize;
        for name in &child_names {
            if Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str())
                != Some("json")
            {
                continue;
            }
            let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
                &self.compositions,
                name.to_str().ok_or("non-UTF8 child record name")?,
                &self.path.join(name),
                MAX_COMPOSITION_CHILD_RECORD_BYTES,
            )
            .map_err(|error| error.to_string())?;
            catalog_bytes = catalog_bytes
                .checked_add(bytes.len())
                .ok_or("composition catalog byte overflow")?;
            if catalog_bytes > MAX_COMPOSITION_CATALOG_BYTES {
                return Err("composition catalog aggregate byte limit".into());
            }
            let attempt: CompositionAttempt =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            if !cockpit_verification::composition_attempt_record_name_matches(
                Path::new(name),
                &attempt.attempt_id,
            ) {
                return Err("child attempt filename/identity mismatch".into());
            }
            attempts.push(attempt);
        }
        #[cfg(test)]
        AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| {
            if let Some(hook) = pending.as_mut() {
                hook(&self.compositions);
            }
        });
        let mut observations = Vec::new();
        let mut parent_read_token = None;
        if let Some(directory) = &self.observations {
            let observation_handle = directory
                .try_clone()
                .map_err(|error| error.to_string())?
                .into_std_file();
            let observation_before =
                directory_change_token(&observation_handle).map_err(|error| error.to_string())?;
            for (index, entry) in directory
                .entries()
                .map_err(|error| error.to_string())?
                .enumerate()
            {
                if index >= MAX_COMPOSITION_CATALOG_ENTRIES {
                    return Err("parent observation catalog entry limit".into());
                }
                let name = entry.map_err(|error| error.to_string())?.file_name();
                if Path::new(&name)
                    .extension()
                    .and_then(|extension| extension.to_str())
                    != Some("json")
                {
                    continue;
                }
                let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
                    directory,
                    name.to_str().ok_or("non-UTF8 observation name")?,
                    &self.path.join("parent-observations").join(&name),
                    MAX_COMPOSITION_PARENT_RECORD_BYTES,
                )
                .map_err(|error| error.to_string())?;
                catalog_bytes = catalog_bytes
                    .checked_add(bytes.len())
                    .ok_or("composition catalog byte overflow")?;
                if catalog_bytes > MAX_COMPOSITION_CATALOG_BYTES {
                    return Err("composition catalog aggregate byte limit".into());
                }
                let observation: cockpit_verification::CompositionParentObservation =
                    serde_json::from_slice(&bytes)
                        .map_err(|error| format!("malformed parent observation: {error}"))?;
                observation.validate().map_err(|error| error.to_string())?;
                validate_composition_parent_event_capacity(&observation.facts.event)?;
                let expected = format!(
                    "{}.json",
                    observation
                        .observation_id
                        .to_string()
                        .strip_prefix("sha256:")
                        .ok_or("invalid digest")?
                );
                if name.to_str() != Some(expected.as_str()) {
                    return Err("parent observation filename/digest mismatch".into());
                }
                observations.push(observation);
            }
            if directory_change_token(&observation_handle).map_err(|error| error.to_string())?
                != observation_before
            {
                return Err(CompositionCatalogReadError::Changed(
                    "parent observations changed during read",
                ));
            }
            parent_read_token = Some((observation_handle, observation_before));
        }
        if directory_change_token(&handle).map_err(|error| error.to_string())? != before {
            return Err(CompositionCatalogReadError::Changed(
                "child attempt catalog changed during read",
            ));
        }
        let mut registrations = Vec::new();
        match self.compositions.symlink_metadata("supervisors") {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string().into()),
            Ok(_) => {
                let path = self.path.join("supervisors");
                let directory = crate::evidence_store::open_cap_directory_nofollow_strict(
                    &self.compositions,
                    "supervisors",
                    &path,
                )
                .map_err(|error| error.to_string())?;
                let handle = directory
                    .try_clone()
                    .map_err(|error| error.to_string())?
                    .into_std_file();
                let token = directory_change_token(&handle).map_err(|error| error.to_string())?;
                for (index, entry) in directory
                    .entries()
                    .map_err(|error| error.to_string())?
                    .enumerate()
                {
                    if index >= MAX_COMPOSITION_CATALOG_ENTRIES {
                        return Err("supervisor registration catalog entry limit".into());
                    }
                    let name = entry.map_err(|error| error.to_string())?.file_name();
                    if Path::new(&name)
                        .extension()
                        .and_then(|extension| extension.to_str())
                        != Some("json")
                    {
                        continue;
                    }
                    let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
                        &directory,
                        name.to_str().ok_or("non-UTF8 registration name")?,
                        &path.join(&name),
                        MAX_COMPOSITION_READY_BYTES as u64,
                    )
                    .map_err(|error| error.to_string())?;
                    catalog_bytes = catalog_bytes
                        .checked_add(bytes.len())
                        .ok_or("composition catalog byte overflow")?;
                    if catalog_bytes > MAX_COMPOSITION_CATALOG_BYTES {
                        return Err("composition catalog aggregate byte limit".into());
                    }
                    let registration: CompositionSupervisorReceipt =
                        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
                    if supervisor_registration_path(&path, &registration.attempt_id).file_name()
                        != Some(name.as_os_str())
                    {
                        return Err("registration filename/identity mismatch".into());
                    }
                    registrations.push(registration);
                }
                if directory_change_token(&handle).map_err(|error| error.to_string())? != token {
                    return Err(CompositionCatalogReadError::Changed(
                        "supervisor registrations changed during read",
                    ));
                }
            }
        }
        if child_catalog_entry_names(&self.compositions)? != child_names
            || directory_change_token(&handle).map_err(|error| error.to_string())? != before
        {
            return Err(CompositionCatalogReadError::Changed(
                "child catalog changed during registration read",
            ));
        }
        if let Some((parent_handle, token)) = parent_read_token
            && directory_change_token(&parent_handle).map_err(|error| error.to_string())? != token
        {
            return Err(CompositionCatalogReadError::Changed(
                "parent observations changed during registration read",
            ));
        }
        self.require_current()?;
        cockpit_verification::CompositionParentCatalog::from_native_observations(
            attempts,
            observations,
        )
        .and_then(|catalog| catalog.with_native_registrations(registrations))
        .map_err(|error| error.to_string().into())
    }
}

pub(super) fn load_native_composition_parent_catalog(
    coordination_root: &Path,
) -> Result<cockpit_verification::CompositionParentCatalog, String> {
    read_native_composition_parent_catalog(coordination_root).map_err(|error| error.to_string())
}

fn read_native_composition_parent_catalog(
    coordination_root: &Path,
) -> Result<cockpit_verification::CompositionParentCatalog, CompositionCatalogReadError> {
    match NativeCompositionParentStore::open(coordination_root, false)? {
        Some(store) => store.catalog(),
        None => cockpit_verification::CompositionParentCatalog::from_native_observations(
            Vec::new(),
            Vec::new(),
        )
        .map_err(|error| error.to_string().into()),
    }
}

pub(super) fn read_stable_composition_parent_catalog(
    coordination_root: &Path,
) -> Result<cockpit_verification::CompositionParentCatalog, CompositionCatalogReadError> {
    for delay_ms in [5, 10] {
        match read_native_composition_parent_catalog(coordination_root) {
            Err(CompositionCatalogReadError::Changed(_)) => {
                std::thread::sleep(Duration::from_millis(delay_ms));
            }
            result => return result,
        }
    }
    read_native_composition_parent_catalog(coordination_root)
}

fn publish_native_composition_parent_observation(
    coordination_root: &Path,
    observation: &cockpit_verification::CompositionParentObservation,
) -> Result<(), String> {
    NativeCompositionParentStore::open(coordination_root, true)?
        .ok_or("parent observation store missing")?
        .publish(observation)
}

const MAX_COMPOSITION_LAUNCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_COMPOSITION_CONTROL_BYTES: usize = 64 * 1024;
const MAX_COMPOSITION_READY_BYTES: usize = 64 * 1024;
const MAX_COMPOSITION_REPLY_BYTES: usize = 128 * 1024 * 1024;
const MAX_COMPOSITION_DIAGNOSTIC_BYTES: usize = 8192;
const MAX_COMPOSITION_DIAGNOSTIC_LINES: usize = 64;
const COMPOSITION_HANDSHAKE_BUDGET: Duration = Duration::from_secs(30);
const COMPOSITION_CLEANUP_BUDGET: Duration = Duration::from_secs(12);

struct CompositionProtocolBounds {
    reply_bytes: usize,
    execution_budget: Duration,
}

fn composition_deadline(duration: Duration) -> Result<Instant, String> {
    Instant::now()
        .checked_add(duration)
        .ok_or_else(|| "composition protocol deadline overflow".into())
}

fn composition_protocol_bounds(
    input: &CompositionInput,
) -> Result<CompositionProtocolBounds, String> {
    cockpit_verification::validate_timeout_seconds(input.timeout_seconds, "composition")
        .map_err(|error| error.to_string())?;
    let metadata = encode_composition_frame(input, MAX_COMPOSITION_LAUNCH_BYTES)?.len();
    let per_record = cockpit_verification::MAX_CAPTURE_BYTES_PER_STREAM
        .checked_mul(12)
        .and_then(|size| size.checked_add(64 * 1024))
        .ok_or("composition reply byte limit overflow")?;
    let reply_bytes = input
        .commands
        .len()
        .checked_mul(per_record)
        .and_then(|size| {
            metadata
                .checked_mul(2)
                .and_then(|meta| size.checked_add(meta))
        })
        .and_then(|size| size.checked_add(8 * 1024 * 1024))
        .ok_or("composition reply byte limit overflow")?;
    if reply_bytes > MAX_COMPOSITION_REPLY_BYTES {
        return Err("composition plan exceeds the bounded reply byte limit".into());
    }
    let nodes = u64::try_from(input.commands.len())
        .map_err(|_| "composition node count overflow")?
        .max(1);
    let seconds = input
        .timeout_seconds
        .checked_add(30)
        .and_then(|per_node| per_node.checked_mul(nodes))
        .and_then(|seconds| seconds.checked_add(30 + 30 + 3 + 5 + 2))
        .ok_or("composition whole-plan deadline overflow")?;
    Ok(CompositionProtocolBounds {
        reply_bytes,
        execution_budget: Duration::from_secs(seconds),
    })
}

struct LimitedCompositionBuffer {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for LimitedCompositionBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "composition protocol byte limit",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode_composition_frame<T: Serialize>(message: &T, limit: usize) -> Result<Vec<u8>, String> {
    let mut writer = LimitedCompositionBuffer {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut writer, message)
        .map_err(|error| format!("encode composition protocol: {error}"))?;
    writer.write_all(b"\n").map_err(|error| error.to_string())?;
    Ok(writer.bytes)
}

fn send_composition_frame<T: Serialize, W>(
    write_frame: &mut W,
    message: &T,
    limit: usize,
    deadline: Instant,
) -> Result<(), String>
where
    W: FnMut(&[u8], Instant) -> Result<(), String>,
{
    let bytes = encode_composition_frame(message, limit)?;
    if Instant::now() >= deadline {
        return Err("composition protocol encoding exceeded its deadline".into());
    }
    write_frame(&bytes, deadline)
}

fn write_composition_bytes_until(
    writer: &mut std::process::ChildStdin,
    bytes: &[u8],
    deadline: Instant,
) -> Result<(), String> {
    #[cfg(unix)]
    {
        cockpit_verification::supervisor_pipe::write_until(writer, bytes, deadline)
            .map_err(|error| format!("write composition protocol: {error}"))
    }
    #[cfg(not(unix))]
    {
        if Instant::now() >= deadline {
            return Err("composition protocol write deadline".into());
        }
        writer
            .write_all(bytes)
            .and_then(|()| writer.flush())
            .map_err(|error| format!("write composition protocol: {error}"))?;
        if Instant::now() >= deadline {
            return Err("composition protocol write exceeded deadline".into());
        }
        Ok(())
    }
}

fn send_composition_control<T: Serialize>(
    writer: &mut std::process::ChildStdin,
    message: &T,
    deadline: Instant,
) -> Result<(), String> {
    let bytes = encode_composition_frame(message, MAX_COMPOSITION_CONTROL_BYTES)?;
    write_composition_bytes_until(writer, &bytes, deadline)
}

trait CompositionMessageSource {
    fn receive_frame_until(
        &self,
        deadline: Instant,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, String>;
}

impl CompositionMessageSource for mpsc::Receiver<Result<String, String>> {
    fn receive_frame_until(
        &self,
        deadline: Instant,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("composition protocol deadline".into());
        }
        match self.recv_timeout(remaining) {
            Ok(Ok(line)) => {
                let mut bytes = line.into_bytes();
                if bytes.len() > limit {
                    return Err("composition protocol byte limit".into());
                }
                if bytes.pop() != Some(b'\n') {
                    return Err("unterminated composition protocol frame".into());
                }
                Ok(Some(bytes))
            }
            Ok(Err(error)) => Err(format!("read composition output: {error}")),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("composition protocol deadline".into()),
        }
    }
}

#[cfg(unix)]
struct CompositionOutputPipe<R = ChildStdout>(
    std::cell::RefCell<cockpit_verification::supervisor_pipe::FrameReader<R>>,
);

#[cfg(unix)]
impl<R: Read + std::os::fd::AsRawFd> CompositionMessageSource for CompositionOutputPipe<R> {
    fn receive_frame_until(
        &self,
        deadline: Instant,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        let mut pipe = self.0.borrow_mut();
        pipe.set_frame_limit(limit)
            .map_err(|error| format!("composition output byte limit: {error}"))?;
        pipe.receive_until(deadline)
            .map_err(|error| format!("read composition output: {error}"))
    }
}

#[cfg(unix)]
fn supervisor_output_channel(
    stdout: ChildStdout,
    reply_limit: usize,
) -> Result<CompositionOutputPipe, String> {
    let total = reply_limit
        .checked_add(MAX_COMPOSITION_READY_BYTES)
        .and_then(|limit| {
            limit.checked_add(
                MAX_COMPOSITION_DIAGNOSTIC_BYTES * MAX_COMPOSITION_DIAGNOSTIC_LINES * 3,
            )
        })
        .ok_or("composition output aggregate byte limit overflow")?;
    cockpit_verification::supervisor_pipe::FrameReader::new(
        stdout,
        total,
        MAX_COMPOSITION_READY_BYTES,
    )
    .map(|pipe| CompositionOutputPipe(std::cell::RefCell::new(pipe)))
    .map_err(|error| format!("initialize composition output pipe: {error}"))
}

#[cfg(not(unix))]
fn supervisor_output_channel(
    stdout: ChildStdout,
    reply_limit: usize,
) -> Result<mpsc::Receiver<Result<String, String>>, String> {
    let (sender, receiver) = mpsc::sync_channel(4);
    let total = reply_limit
        .checked_add(MAX_COMPOSITION_READY_BYTES)
        .and_then(|limit| {
            limit.checked_add(
                MAX_COMPOSITION_DIAGNOSTIC_BYTES * MAX_COMPOSITION_DIAGNOSTIC_LINES * 3,
            )
        })
        .ok_or("composition output aggregate byte limit overflow")?;
    std::thread::Builder::new()
        .name("composition-supervisor-output".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout).take(total.saturating_add(1) as u64);
            loop {
                match read_legacy_composition_frame(&mut reader, total) {
                    Ok(Some(bytes)) => {
                        let mut line = match String::from_utf8(bytes) {
                            Ok(line) => line,
                            Err(_) => {
                                let _ = sender.send(Err("composition output is not UTF-8".into()));
                                break;
                            }
                        };
                        line.push('\n');
                        if sender.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = sender.send(Err(error));
                        break;
                    }
                }
            }
        })
        .map_err(|error| format!("start composition output reader: {error}"))?;
    Ok(receiver)
}

#[cfg(not(unix))]
fn read_legacy_composition_frame<R: BufRead>(
    reader: &mut R,
    limit: usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut bytes = Vec::new();
    let count = Read::by_ref(reader)
        .take(limit.saturating_add(1) as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|error| format!("read composition protocol: {error}"))?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.len() > limit {
        return Err("composition protocol byte limit".into());
    }
    if bytes.pop() != Some(b'\n') {
        return Err("unterminated composition protocol frame".into());
    }
    Ok(Some(bytes))
}

fn composition_diagnostic_frame(bytes: &[u8]) -> Result<(), String> {
    let line = std::str::from_utf8(bytes).map_err(|_| "composition output is not UTF-8")?;
    if line.trim_start().starts_with('{') || line.trim_start().starts_with('[') {
        return Err("composition emitted malformed or unexpected protocol JSON".into());
    }
    if bytes.len() > MAX_COMPOSITION_DIAGNOSTIC_BYTES {
        return Err("composition diagnostic byte limit".into());
    }
    Ok(())
}

fn read_composition_message_until<T: DeserializeOwned>(
    receiver: &impl CompositionMessageSource,
    deadline: Instant,
    limit: usize,
) -> Result<T, String> {
    let mut bytes = 0_usize;
    for _ in 0..MAX_COMPOSITION_DIAGNOSTIC_LINES {
        if Instant::now() >= deadline {
            return Err("composition protocol deadline".into());
        }
        let frame = receiver
            .receive_frame_until(deadline, limit)?
            .ok_or("composition protocol closed before a complete message")?;
        bytes = bytes.saturating_add(frame.len().saturating_add(1));
        if bytes > limit {
            return Err("composition protocol byte limit".into());
        }
        match serde_json::from_slice::<T>(&frame) {
            Ok(message) => return Ok(message),
            Err(_) => composition_diagnostic_frame(&frame)?,
        }
    }
    Err("composition supervisor emitted too many non-protocol lines".into())
}

fn read_terminal_composition_message<T: DeserializeOwned>(
    receiver: &impl CompositionMessageSource,
    deadline: Instant,
    limit: usize,
) -> Result<T, String> {
    let message = read_composition_message_until(receiver, deadline, limit)?;
    for _ in 0..MAX_COMPOSITION_DIAGNOSTIC_LINES {
        match receiver.receive_frame_until(deadline, MAX_COMPOSITION_DIAGNOSTIC_BYTES)? {
            None => return Ok(message),
            Some(frame) => composition_diagnostic_frame(&frame)?,
        }
    }
    Err("composition supervisor emitted too many trailing diagnostic lines".into())
}

#[cfg(test)]
fn read_supervisor_message<T: DeserializeOwned>(
    receiver: &impl CompositionMessageSource,
    timeout: Option<Duration>,
) -> Result<T, String> {
    let deadline = composition_deadline(timeout.unwrap_or(COMPOSITION_HANDSHAKE_BUDGET))?;
    read_composition_message_until(receiver, deadline, MAX_COMPOSITION_READY_BYTES)
}

#[cfg(test)]
fn read_composition_terminal_until<T: DeserializeOwned>(
    receiver: &impl CompositionMessageSource,
    deadline: Instant,
) -> Result<T, String> {
    read_terminal_composition_message(receiver, deadline, MAX_COMPOSITION_READY_BYTES)
}

fn finish_composition_child_until(
    child: &mut Child,
    deadline: Instant,
) -> Result<std::process::ExitStatus, String> {
    loop {
        if Instant::now() >= deadline {
            return Err(format!(
                "composition supervisor pid={} exit deadline; reaped=false",
                child.id()
            ));
        }
        #[cfg(unix)]
        let exited = cockpit_verification::supervisor_pipe::observe_owned_child_exit(child);
        #[cfg(not(unix))]
        let exited = child.try_wait().map(|status| status.is_some());
        match exited {
            Ok(true) => match child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {
                    return Err(format!(
                        "composition supervisor pid={} exit changed; reaped=false",
                        child.id()
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(format!(
                        "reap owned composition supervisor pid={}: {error}; reaped=unknown",
                        child.id()
                    ));
                }
            },
            Ok(false) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(format!(
                    "composition supervisor pid={} wait ownership unknown: {error}; no signal authorized",
                    child.id()
                ));
            }
        }
        std::thread::sleep(
            Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

fn parent_observation_now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn cleanup_facts_from_exit(
    status: std::process::ExitStatus,
    actions: Vec<String>,
) -> cockpit_verification::CompositionParentCleanup {
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal = None;
    cockpit_verification::CompositionParentCleanup {
        child_reaped: Some(true),
        exit_code: status.code(),
        termination_signal: signal,
        actions,
        diagnostic: None,
    }
}

fn cleanup_owned_composition_child(
    child: &mut Child,
    deadline: Instant,
) -> cockpit_verification::CompositionParentCleanup {
    let pid = child.id();
    let mut actions = Vec::new();
    let mut signalled = false;
    let mut killed = false;
    let kill_at = deadline
        .checked_sub(Duration::from_secs(2))
        .unwrap_or(deadline);
    let failed = |actions, reaped, diagnostic| cockpit_verification::CompositionParentCleanup {
        child_reaped: reaped,
        exit_code: None,
        termination_signal: None,
        actions,
        diagnostic: Some(diagnostic),
    };
    loop {
        if Instant::now() >= deadline {
            return failed(
                actions,
                Some(false),
                format!("cleanup pid={pid} reaped=false: cleanup deadline"),
            );
        }
        #[cfg(unix)]
        let exited = cockpit_verification::supervisor_pipe::observe_owned_child_exit(child);
        #[cfg(not(unix))]
        let exited = child.try_wait().map(|status| status.is_some());
        match exited {
            Ok(true) => match child.try_wait() {
                Ok(Some(status)) => return cleanup_facts_from_exit(status, actions),
                Ok(None) => {
                    return failed(
                        actions,
                        None,
                        format!("cleanup pid={pid}: exit observation changed"),
                    );
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return failed(
                        actions,
                        None,
                        format!("cleanup pid={pid}: reap ownership unknown: {error}"),
                    );
                }
            },
            Ok(false) => {
                if !signalled {
                    #[cfg(unix)]
                    {
                        actions.push(format!("SIGINT(pid={pid})"));
                        if unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT) } != 0 {
                            return failed(
                                actions,
                                Some(false),
                                format!(
                                    "cleanup pid={pid}: INT failed: {}",
                                    io::Error::last_os_error()
                                ),
                            );
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        actions.push(format!("kill(pid={pid})"));
                        if let Err(error) = child.kill() {
                            return failed(
                                actions,
                                Some(false),
                                format!("cleanup pid={pid}: kill failed: {error}"),
                            );
                        }
                    }
                    signalled = true;
                } else if !killed && Instant::now() >= kill_at {
                    actions.push(format!("KILL(pid={pid})"));
                    if let Err(error) = child.kill() {
                        return failed(
                            actions,
                            Some(false),
                            format!("cleanup pid={pid}: KILL failed: {error}"),
                        );
                    }
                    killed = true;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return failed(
                    actions,
                    None,
                    format!("cleanup pid={pid}: wait ownership lost: {error}; no further signal"),
                );
            }
        }
        std::thread::sleep(
            Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}

fn render_parent_cleanup(
    pid: u32,
    facts: &cockpit_verification::CompositionParentCleanup,
) -> String {
    format!(
        "cleanup pid={pid} reaped={:?} exit={:?} signal={:?} actions={:?} diagnostic={:?}",
        facts.child_reaped,
        facts.exit_code,
        facts.termination_signal,
        facts.actions,
        facts.diagnostic
    )
}

#[cfg(all(test, unix))]
fn terminate_composition_child_until(
    child: &mut Child,
    deadline: Instant,
) -> Result<String, String> {
    let facts = cleanup_owned_composition_child(child, deadline);
    let report = render_parent_cleanup(child.id(), &facts);
    if facts.child_reaped == Some(true) && facts.diagnostic.is_none() {
        Ok(report)
    } else {
        Err(report)
    }
}

fn record_failed_parent_operation(
    coordination_root: &Path,
    child: &mut Child,
    identity: cockpit_verification::CompositionParentIdentity,
    phase: &str,
    release_may_have_been_delivered: bool,
    completed_status: Option<std::process::ExitStatus>,
    primary: CollaborationExecutionError,
) -> CollaborationExecutionError {
    let attempt_id = identity.attempt_id.clone();
    let diagnostic = primary.to_string();
    let failure = cockpit_verification::CompositionParentObservation::new(
        identity.clone(),
        cockpit_verification::CompositionParentEvent::Failure {
            phase: phase.into(),
            diagnostic: diagnostic.clone(),
            release_may_have_been_delivered,
        },
        parent_observation_now(),
    );
    let mut publications = Vec::new();
    let mut publication_errors = Vec::new();
    let failure_id = match failure {
        Ok(failure) => {
            let id = failure.observation_id.clone();
            if let Err(error) =
                publish_native_composition_parent_observation(coordination_root, &failure)
            {
                publication_errors.push(format!("failure observation publication failed: {error}"));
            }
            publications.push(failure);
            Some(id)
        }
        Err(error) => {
            publication_errors.push(format!("failure observation identity rejected: {error}"));
            None
        }
    };
    let cleanup = match completed_status {
        Some(status) => cleanup_facts_from_exit(status, Vec::new()),
        None => match composition_deadline(COMPOSITION_CLEANUP_BUDGET) {
            Ok(deadline) => cleanup_owned_composition_child(child, deadline),
            Err(error) => cockpit_verification::CompositionParentCleanup {
                child_reaped: None,
                exit_code: None,
                termination_signal: None,
                actions: Vec::new(),
                diagnostic: Some(error),
            },
        },
    };
    let cleanup_report = render_parent_cleanup(child.id(), &cleanup);
    if let Some(failure_observation_id) = failure_id {
        match cockpit_verification::CompositionParentObservation::new(
            identity,
            cockpit_verification::CompositionParentEvent::Cleanup {
                failure_observation_id,
                facts: cleanup,
            },
            parent_observation_now(),
        ) {
            Ok(observation) => {
                if let Err(error) =
                    publish_native_composition_parent_observation(coordination_root, &observation)
                {
                    publication_errors
                        .push(format!("cleanup observation publication failed: {error}"));
                }
                publications.push(observation);
            }
            Err(error) => {
                publication_errors.push(format!("cleanup observation identity rejected: {error}"))
            }
        }
    }
    let message = format!("{diagnostic}; {cleanup_report}");
    if publication_errors.is_empty() {
        let next = read_stable_composition_parent_catalog(coordination_root)
            .ok()
            .and_then(|catalog| catalog.view_for_attempt(&attempt_id))
            .map(|view| composition_recovery_guidance(&view, None, None, false).0)
            .unwrap_or_else(|| {
                format!("Cockpit retained attempt {attempt_id}. It will not repeat it until the original state can be confirmed; independent work can continue.")
            });
        recovery_error(format!("{message}; {next}"))
    } else {
        CollaborationExecutionError::ParentObservationPublication {
            message: format!("{message}; {}", publication_errors.join("; ")),
            observations: publications,
        }
    }
}

fn persist_supervisor_failure(
    input: &CompositionInput,
    attempt_id: &str,
    receipt: Option<CompositionSupervisorReceipt>,
    failure: &str,
) -> Result<(), CollaborationExecutionError> {
    cockpit_verification::record_composition_supervisor_failure(
        input.clone(),
        attempt_id.into(),
        receipt,
        failure.into(),
    )?;
    Ok(())
}
#[cfg(test)]
mod composition_channel_deadline_tests;

#[cfg(all(test, unix))]
mod composition_unix_channel_tests;

#[cfg(test)]
mod composition_parent_observation_tests;

#[cfg(test)]
#[path = "composition_admission_tests.rs"]
mod composition_admission_tests;
