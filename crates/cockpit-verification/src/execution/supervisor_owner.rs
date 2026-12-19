use super::*;

pub(super) fn execute_captured_with_supervisor(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    supervisor: Option<&VerificationSupervisorLaunch>,
) -> ExecutionOutcome {
    let Some(supervisor) = supervisor else {
        return execute_captured(command, observer, process_start_gate);
    };
    execute_supervised_captured(command, observer, process_start_gate, supervisor)
}

pub(super) fn execute_supervised_captured(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    supervisor: &VerificationSupervisorLaunch,
) -> ExecutionOutcome {
    #[cfg(target_os = "linux")]
    use crate::workspace_trace::WorkspaceTrace;
    #[cfg(target_os = "linux")]
    use crate::workspace_trace::{Phase, Status};
    #[cfg(target_os = "linux")]
    let trace = supervisor
        .workspace_trace
        .as_ref()
        .map(|t| (t, command.id.as_str()));
    #[cfg(target_os = "linux")]
    let observe = |phase, status| {
        if let Some(trace) = &supervisor.workspace_trace {
            trace.observe(&command.id, phase, status);
        }
    };
    macro_rules! reap {
        ($operation:expr, $observed:expr) => {{
            #[cfg(target_os = "linux")]
            observe(Phase::Reap, Status::Enter);
            let result = $operation;
            #[cfg(target_os = "linux")]
            observe(
                Phase::Reap,
                if ($observed)(&result) {
                    Status::Reaped
                } else {
                    Status::Unobserved
                },
            );
            result
        }};
    }
    let started = Instant::now();
    let timeout_seconds = command.timeout_seconds;
    let timeout = command.timeout();
    let absolute_deadline = supervisor.owner_deadline;
    let deadline_ms = unix_epoch_millis().saturating_add(timeout.as_nanos().div_ceil(1_000_000));
    let mut target_process_id = None;
    let mut startup_reader = None;
    let mut message_receiver = None;
    let mut initial_message = None;
    #[cfg(windows)]
    let mut windows_tree = None;
    let mut launch_attempted = false;
    let mut spawn = || {
        if absolute_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err("verification supervisor owner deadline expired before spawn".into());
        }
        launch_attempted = true;
        #[cfg(target_os = "linux")]
        observe(Phase::Spawn, Status::Enter);
        #[cfg(windows)]
        let spawn_result = {
            spawn_verification_supervisor(
                command,
                supervisor,
                &mut target_process_id,
                &mut startup_reader,
                &mut message_receiver,
                &mut initial_message,
                &mut windows_tree,
            )
        };
        #[cfg(not(windows))]
        let spawn_result = {
            spawn_verification_supervisor(
                command,
                supervisor,
                &mut target_process_id,
                &mut startup_reader,
                &mut message_receiver,
                &mut initial_message,
            )
        };
        #[cfg(target_os = "linux")]
        observe(
            Phase::Spawn,
            if spawn_result.is_ok() {
                Status::Ok
            } else {
                Status::SpawnFailed
            },
        );
        spawn_result
    };
    #[cfg(target_os = "linux")]
    observe(Phase::Admission, Status::Enter);
    let worker = match process_start_gate {
        Some(gate) => gate(&command.id, &mut spawn),
        None => spawn(),
    };
    #[cfg(target_os = "linux")]
    observe(
        Phase::Admission,
        if worker.is_ok() {
            Status::Ok
        } else if launch_attempted {
            Status::SpawnFailed
        } else if absolute_deadline.is_some_and(|d| Instant::now() >= d) {
            Status::Deadline
        } else {
            Status::Rejected
        },
    );
    let mut worker = match worker {
        Ok(worker) => worker,
        Err(error) => {
            if launch_attempted {
                let mut outcome =
                    failed_execution_outcome(started, timeout_seconds, deadline_ms, error);
                refuse_late_supervisor_result(&mut outcome, absolute_deadline);
                outcome.output_digest = execution_outcome_digest(&outcome);
                return outcome;
            }
            let mut outcome =
                observer_failed_outcome(started, timeout_seconds, deadline_ms, String::new());
            outcome.spawned = false;
            refuse_late_supervisor_result(&mut outcome, absolute_deadline);
            let message = truncate_diagnostic(&error, MAX_CAPTURE_BYTES_PER_STREAM - 8);
            outcome.stderr = format!("\nerror: {message}").into_bytes();
            outcome.output_digest = execution_outcome_digest(&outcome);
            return outcome;
        }
    };
    let worker_id = worker.id();
    let mut parent_group_signal_diagnostic = None;
    let Some(target_id) = target_process_id else {
        if let Some(VerificationSupervisorMessage::Outcome { outcome: wire }) =
            initial_message.take()
        {
            close_supervisor_input(&mut worker);
            let mut forced = false;
            let status = reap!(
                wait_supervisor_cleanup_recording(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PARENT_CLEANUP_GRACE,
                    &mut forced,
                    message_receiver.as_ref(),
                    &mut parent_group_signal_diagnostic,
                ),
                Option::is_some
            );
            join_startup_reader(&mut startup_reader);
            #[cfg(target_os = "linux")]
            let decoded = WorkspaceTrace::owner_step(trace, Phase::OutcomeValidation, || {
                ExecutionOutcome::try_from(*wire)
            });
            #[cfg(not(target_os = "linux"))]
            let decoded = ExecutionOutcome::try_from(*wire);
            let mut outcome = match decoded {
                Ok(outcome) => outcome,
                Err(error) => {
                    return failed_cleanup_uncertain_outcome(
                        started,
                        timeout_seconds,
                        deadline_ms,
                        "decode_initial_outcome",
                        &error,
                        &[worker_id],
                    );
                }
            };
            if forced || status.is_none() {
                merge_cleanup_uncertainty(
                    &mut outcome,
                    parent_cleanup_uncertainty(
                        "parent_forced_supervisor_termination",
                        "supervisor did not finish after its initial outcome",
                        &[worker_id],
                    ),
                );
            }
            if let Some(diagnostic) = parent_group_signal_diagnostic.as_deref() {
                merge_cleanup_uncertainty(
                    &mut outcome,
                    parent_cleanup_uncertainty(
                        "mac_original_group_signal",
                        diagnostic,
                        &[worker_id],
                    ),
                );
            }
            if status.is_some_and(|status| !status.success()) {
                outcome.passed = false;
            }
            outcome.deadline_ms = deadline_ms;
            outcome.elapsed_ms = started.elapsed().as_millis();
            refuse_late_supervisor_result(&mut outcome, absolute_deadline);
            outcome.output_digest = execution_outcome_digest(&outcome);
            return outcome;
        }
        let forced = reap!(
            terminate_supervisor_worker(
                &mut worker,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                message_receiver.as_ref(),
            ),
            |_| false
        );
        join_startup_reader(&mut startup_reader);
        return if forced {
            failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "parent_forced_supervisor_termination",
                "supervisor did not stop after the bounded parent-close grace",
                &[worker_id],
            )
        } else {
            failed_execution_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "verification supervisor omitted the command process identity".into(),
            )
        };
    };

    if let Some(observer) = observer
        && let Err(error) = observer(&command.id, target_id, true)
    {
        close_supervisor_input(&mut worker);
        let forced = reap!(
            terminate_supervisor_worker(
                &mut worker,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                message_receiver.as_ref(),
            ),
            |_| false
        );
        join_startup_reader(&mut startup_reader);
        let _ = observer(&command.id, target_id, false);
        #[cfg(windows)]
        drop(windows_tree);
        return if forced {
            failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "observer_failure_cleanup",
                &error,
                &[worker_id, target_id],
            )
        } else {
            observer_failed_outcome(started, timeout_seconds, deadline_ms, error)
        };
    }

    let normal_cancel_at = Instant::now() + timeout + SUPERVISOR_CLEANUP_GRACE;
    let cancel_at =
        absolute_deadline.map_or(normal_cancel_at, |deadline| deadline.min(normal_cancel_at));
    let mut parent_timed_out = false;
    let mut cleanup_forced_termination = false;
    #[cfg(unix)]
    let mut retained_owner = false;
    #[cfg(not(unix))]
    let retained_owner = false;
    #[cfg(unix)]
    let mut protocol_error: Option<String> = None;
    #[cfg(not(unix))]
    let protocol_error: Option<String> = None;
    #[cfg(unix)]
    let mut terminal_close_deadline = None;
    #[cfg(target_os = "linux")]
    observe(Phase::Wait, Status::Enter);
    let worker_status = loop {
        #[cfg(unix)]
        if let Some(messages) = message_receiver.as_ref() {
            if let Err(error) = messages.pump() {
                protocol_error = Some(error);
                close_supervisor_input(&mut worker);
                cleanup_forced_termination = true;
                break reap!(
                    wait_supervisor_cleanup_recording(
                        &mut worker,
                        worker_id,
                        SUPERVISOR_PROTOCOL_CLOSE_GRACE,
                        &mut cleanup_forced_termination,
                        message_receiver.as_ref(),
                        &mut parent_group_signal_diagnostic,
                    ),
                    Option::is_some
                );
            }
            if messages.owner_retained() {
                retained_owner = true;
                break None;
            }
            if messages.terminal_seen() {
                close_supervisor_input(&mut worker);
                terminal_close_deadline
                    .get_or_insert(Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE);
            }
        }
        #[cfg(unix)]
        let worker_poll = match observe_owned_supervisor_exit(&mut worker) {
            Ok(true)
                if message_receiver
                    .as_ref()
                    .is_some_and(VerificationSupervisorMessages::completed_naturally) =>
            {
                worker.try_wait()
            }
            Ok(true) => {
                terminal_close_deadline
                    .get_or_insert(Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE);
                Ok(None)
            }
            Ok(false) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(error),
        };
        #[cfg(not(unix))]
        let worker_poll = worker.try_wait();
        #[cfg(unix)]
        if terminal_close_deadline.is_some_and(|deadline| Instant::now() >= deadline)
            && matches!(worker_poll, Ok(None))
        {
            protocol_error = Some("verification supervisor did not reach natural control EOF and exit within its close deadline".into());
            close_supervisor_input(&mut worker);
            cleanup_forced_termination = true;
            break reap!(
                wait_supervisor_cleanup_recording(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PROTOCOL_CLOSE_GRACE,
                    &mut cleanup_forced_termination,
                    message_receiver.as_ref(),
                    &mut parent_group_signal_diagnostic,
                ),
                Option::is_some
            );
        }
        match worker_poll {
            Ok(Some(status)) => break Some(status),
            Ok(None) if composition::owner_interruption_signal().is_some() => {
                close_supervisor_input(&mut worker);
                break reap!(
                    wait_supervisor_cleanup_recording(
                        &mut worker,
                        worker_id,
                        SUPERVISOR_PARENT_CLEANUP_GRACE,
                        &mut cleanup_forced_termination,
                        message_receiver.as_ref(),
                        &mut parent_group_signal_diagnostic,
                    ),
                    Option::is_some
                );
            }
            Ok(None) if Instant::now() < cancel_at => {
                let poll = Duration::from_millis(10);
                std::thread::sleep(absolute_deadline.map_or(poll, |_| {
                    poll.min(cancel_at.saturating_duration_since(Instant::now()))
                }));
            }
            Ok(None) if !parent_timed_out => {
                parent_timed_out = true;
                close_supervisor_input(&mut worker);
                match reap!(
                    wait_supervisor_cleanup_recording(
                        &mut worker,
                        worker_id,
                        SUPERVISOR_PARENT_CLEANUP_GRACE,
                        &mut cleanup_forced_termination,
                        message_receiver.as_ref(),
                        &mut parent_group_signal_diagnostic,
                    ),
                    Option::is_some
                ) {
                    Some(status) => break Some(status),
                    None => break None,
                }
            }
            Ok(None) => break None,
            Err(error) => {
                close_supervisor_input(&mut worker);
                let _ = reap!(
                    terminate_supervisor_worker(
                        &mut worker,
                        worker_id,
                        SUPERVISOR_PARENT_CLEANUP_GRACE,
                        message_receiver.as_ref(),
                    ),
                    |_| false
                );
                join_startup_reader(&mut startup_reader);
                #[cfg(target_os = "linux")]
                observe(Phase::Wait, Status::WaitFailed);
                #[cfg(windows)]
                drop(windows_tree);
                return failed_cleanup_uncertain_outcome(
                    started,
                    timeout_seconds,
                    deadline_ms,
                    "parent_wait_error",
                    &format!("wait for verification supervisor: {error}"),
                    &[worker_id, target_id],
                );
            }
        }
    };
    #[cfg(target_os = "linux")]
    observe(
        Phase::Wait,
        if parent_timed_out {
            Status::Deadline
        } else if worker_status.is_some() {
            Status::Reaped
        } else if retained_owner {
            Status::Retained
        } else {
            Status::Unobserved
        },
    );
    close_supervisor_input(&mut worker);
    #[cfg(windows)]
    drop(windows_tree);
    #[cfg(unix)]
    let response_timeout = SUPERVISOR_PROTOCOL_CLOSE_GRACE;
    #[cfg(not(unix))]
    let response_timeout = SUPERVISOR_STARTUP_DEADLINE;
    let response = if let Some(error) = protocol_error {
        Err(error)
    } else if worker_status.is_some() || retained_owner {
        match message_receiver.as_ref() {
            Some(receiver) => {
                let read = || {
                    receiver
                        .recv_timeout(response_timeout)
                        .map_err(|error| format!("read verification supervisor outcome: {error}"))
                        .and_then(|message| message)
                };
                #[cfg(target_os = "linux")]
                #[cfg(target_os = "linux")]
                let result = WorkspaceTrace::owner_step(trace, Phase::OutcomeRead, read);
                #[cfg(not(target_os = "linux"))]
                let result = read();
                result
            }
            None => Err("verification supervisor message channel is unavailable".into()),
        }
    } else {
        Err("verification supervisor did not exit within its cleanup deadline".into())
    };
    join_startup_reader(&mut startup_reader);
    let observer_error =
        observer.and_then(|observer| observer(&command.id, target_id, false).err());
    let mut outcome = match response {
        Ok(VerificationSupervisorMessage::Outcome { outcome }) => {
            #[cfg(target_os = "linux")]
            let decoded = WorkspaceTrace::owner_step(trace, Phase::OutcomeValidation, || {
                ExecutionOutcome::try_from(*outcome)
            });
            #[cfg(not(target_os = "linux"))]
            let decoded = ExecutionOutcome::try_from(*outcome);
            match decoded {
                Ok(outcome) => outcome,
                Err(error) => {
                    return failed_cleanup_uncertain_outcome(
                        started,
                        timeout_seconds,
                        deadline_ms,
                        "decode_outcome",
                        &format!("decode verification supervisor outcome: {error}"),
                        &[target_id],
                    );
                }
            }
        }
        Ok(VerificationSupervisorMessage::Error { message }) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "supervisor_error_message",
                &format!("verification supervisor failed: {message}"),
                &[target_id],
            );
        }
        Ok(_) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "unexpected_supervisor_message",
                "verification supervisor returned an unexpected message",
                &[target_id],
            );
        }
        Err(error) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "supervisor_outcome_channel",
                &error,
                &[target_id],
            );
        }
    };
    if worker_status.is_none() && !retained_owner {
        outcome.passed = false;
        outcome.timed_out |= parent_timed_out;
        outcome.exit_code = None;
        append_observer_error(
            &mut outcome.stderr,
            Some("verification supervisor did not exit within its cleanup deadline"),
        );
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    } else if worker_status.is_some_and(|status| !status.success()) {
        outcome.passed = false;
        outcome.exit_code = None;
        append_observer_error(
            &mut outcome.stderr,
            Some("verification supervisor exited unsuccessfully"),
        );
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    }
    if parent_timed_out {
        outcome.passed = false;
        outcome.timed_out = true;
        outcome.exit_code = None;
    }
    if let Some(error) = observer_error {
        outcome.passed = false;
        append_observer_error(&mut outcome.stderr, Some(&error));
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    }
    if cleanup_forced_termination {
        let uncertainty = parent_cleanup_uncertainty(
            "parent_forced_supervisor_termination",
            "supervisor did not stop within the bounded parent-close grace",
            &[worker_id, target_id],
        );
        merge_cleanup_uncertainty(&mut outcome, uncertainty);
    }
    if let Some(diagnostic) = parent_group_signal_diagnostic.as_deref() {
        merge_cleanup_uncertainty(
            &mut outcome,
            parent_cleanup_uncertainty(
                "mac_original_group_signal",
                diagnostic,
                &[worker_id, target_id],
            ),
        );
    }
    outcome.deadline_ms = deadline_ms;
    outcome.elapsed_ms = started.elapsed().as_millis();
    refuse_late_supervisor_result(&mut outcome, absolute_deadline);
    outcome.output_digest = execution_outcome_digest(&outcome);
    outcome
}

fn refuse_late_supervisor_result(outcome: &mut ExecutionOutcome, deadline: Option<Instant>) {
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        outcome.passed = false;
        outcome.timed_out = true;
        outcome.exit_code = None;
    }
}

pub(super) fn spawn_verification_supervisor(
    command: &VerificationCommand,
    supervisor: &VerificationSupervisorLaunch,
    target_process_id: &mut Option<u32>,
    startup_reader: &mut Option<VerificationSupervisorReader>,
    message_receiver: &mut Option<VerificationSupervisorMessages>,
    initial_message: &mut Option<VerificationSupervisorMessage>,
    #[cfg(windows)] windows_tree: &mut Option<WindowsProcessTree>,
) -> Result<Child, String> {
    let task_output_capture = supervisor.task_output_capture.as_ref().and_then(|capture| {
        capture
            .max_bytes_per_command
            .map(|max_bytes| SupervisorTaskOutputCapture {
                directory: capture.directory.clone(),
                max_bytes,
            })
    });
    let request = VerificationSupervisorRequest::from_command(
        command,
        supervisor.cleanup_context.clone(),
        task_output_capture,
    );
    let mut request_bytes = serde_json::to_vec(&request)
        .map_err(|error| format!("encode verification supervisor request: {error}"))?;
    if request_bytes.len() + 1 > MAX_SUPERVISOR_REQUEST_BYTES {
        return Err("verification supervisor request exceeds its byte limit".into());
    }
    request_bytes.push(b'\n');
    let mut process = Command::new(&supervisor.executable);
    process
        .args(&supervisor.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    process.envs(supervisor.extra_environment.iter().cloned());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }
    if supervisor
        .owner_deadline
        .is_some_and(|deadline| Instant::now() >= deadline)
    {
        return Err("verification supervisor owner deadline expired before spawn".into());
    }
    #[cfg(target_os = "linux")]
    {
        use crate::workspace_trace::fixed_worker::SENTINEL;
        process.env_remove(SENTINEL);
        if let Some(file) = supervisor.workspace_trace.as_ref().and_then(|trace| {
            let (slot, ordinal) = supervisor.workspace_worker_slot?;
            trace.slot_file(slot, ordinal, &command.id)
        }) {
            process.env(SENTINEL, "1").stdout(Stdio::from(file));
        }
    }
    let mut child = process
        .spawn()
        .map_err(|error| format!("spawn verification supervisor: {error}"))?;
    #[cfg(target_os = "macos")]
    mac_register_spawned_child(&child);
    let worker_id = child.id();
    #[cfg(windows)]
    {
        let Some(tree) = WindowsProcessTree::attach(&child) else {
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err("attach verification supervisor to its process job".into());
        };
        if !resume_suspended_process(&child) {
            drop(tree);
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err("resume verification supervisor process".into());
        }
        *windows_tree = Some(tree);
    }
    let Some(stderr) = child.stderr.take() else {
        let error = "verification supervisor stderr pipe is unavailable";
        let forced =
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
        return Err(if forced {
            uncertain_launch_error(
                error,
                &parent_cleanup_uncertainty("message_transport_setup", error, &[worker_id]),
            )
        } else {
            error.into()
        });
    };
    let (receiver, reader) = match supervisor_message_transport(stderr) {
        Ok(transport) => transport,
        Err(error) => {
            let forced =
                terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err(if forced {
                uncertain_launch_error(
                    &error,
                    &parent_cleanup_uncertainty("message_transport_setup", &error, &[worker_id]),
                )
            } else {
                error
            });
        }
    };
    *startup_reader = reader;
    let startup_deadline = Instant::now() + SUPERVISOR_STARTUP_DEADLINE;
    let startup_deadline = supervisor
        .owner_deadline
        .map_or(startup_deadline, |deadline| deadline.min(startup_deadline));
    let start_message = match exchange_verification_supervisor_startup_until(
        child.stdin.as_mut(),
        &request_bytes,
        &receiver,
        startup_deadline,
        #[cfg(target_os = "linux")]
        supervisor
            .workspace_trace
            .as_ref()
            .map(|t| (t, command.id.as_str())),
    ) {
        Ok(message) => message,
        Err(VerificationSupervisorStartupError::Request(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = format!("write verification supervisor request: {error}");
            return Err(uncertain_launch_error(
                &message,
                &parent_cleanup_uncertainty("request_channel", &message, &[worker_id]),
            ));
        }
        Err(VerificationSupervisorStartupError::Message(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            return Err(uncertain_launch_error(
                &error,
                &parent_cleanup_uncertainty("startup_message_channel", &error, &[worker_id]),
            ));
        }
        Err(VerificationSupervisorStartupError::Receive(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = format!("verification supervisor start handshake failed: {error}");
            return Err(uncertain_launch_error(
                &message,
                &parent_cleanup_uncertainty("startup_handshake", &message, &[worker_id]),
            ));
        }
    };
    match start_message {
        VerificationSupervisorMessage::Started {
            process_id: Some(process_id),
            error: None,
        } if process_id != 0 => *target_process_id = Some(process_id),
        message @ VerificationSupervisorMessage::Outcome { .. } => {
            *initial_message = Some(message);
            *message_receiver = Some(receiver);
            return Ok(child);
        }
        VerificationSupervisorMessage::Started {
            error: Some(error), ..
        } => {
            close_supervisor_input(&mut child);
            let forced = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            return Err(if forced {
                uncertain_launch_error(
                    &error,
                    &parent_cleanup_uncertainty("startup_error_cleanup", &error, &[worker_id]),
                )
            } else {
                error
            });
        }
        _ => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = "verification supervisor returned an invalid start identity";
            return Err(uncertain_launch_error(
                message,
                &parent_cleanup_uncertainty(message, message, &[worker_id]),
            ));
        }
    }
    *message_receiver = Some(receiver);
    Ok(child)
}

#[derive(Debug)]
pub(super) enum VerificationSupervisorStartupError {
    Request(std::io::Error),
    Message(String),
    Receive(mpsc::RecvTimeoutError),
}

#[cfg(all(test, unix))]
pub(super) fn exchange_verification_supervisor_startup(
    stdin: Option<&mut std::process::ChildStdin>,
    request_bytes: &[u8],
    receiver: &VerificationSupervisorMessages,
    startup_timeout: Duration,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    exchange_verification_supervisor_startup_until(
        stdin,
        request_bytes,
        receiver,
        Instant::now() + startup_timeout,
        #[cfg(target_os = "linux")]
        None,
    )
}

fn exchange_verification_supervisor_startup_until(
    stdin: Option<&mut std::process::ChildStdin>,
    request_bytes: &[u8],
    receiver: &VerificationSupervisorMessages,
    deadline: Instant,
    #[cfg(target_os = "linux")] diagnostic: Option<(&crate::workspace_trace::WorkspaceTrace, &str)>,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    exchange_verification_supervisor_startup_until_with_writer(
        |_deadline| match stdin {
            #[cfg(unix)]
            Some(stdin) => {
                write_verification_supervisor_request_until(stdin, request_bytes, _deadline)
            }
            #[cfg(not(unix))]
            Some(stdin) => stdin.write_all(request_bytes).and_then(|()| stdin.flush()),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "verification supervisor stdin pipe is unavailable",
            )),
        },
        receiver,
        deadline,
        #[cfg(target_os = "linux")]
        diagnostic,
    )
}

#[cfg(all(test, unix))]
pub(super) fn exchange_verification_supervisor_startup_with_writer(
    write_request: impl FnOnce(Instant) -> std::io::Result<()>,
    receiver: &VerificationSupervisorMessages,
    startup_timeout: Duration,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    exchange_verification_supervisor_startup_until_with_writer(
        write_request,
        receiver,
        Instant::now() + startup_timeout,
        #[cfg(target_os = "linux")]
        None,
    )
}

fn exchange_verification_supervisor_startup_until_with_writer(
    write_request: impl FnOnce(Instant) -> std::io::Result<()>,
    receiver: &VerificationSupervisorMessages,
    deadline: Instant,
    #[cfg(target_os = "linux")] diagnostic: Option<(&crate::workspace_trace::WorkspaceTrace, &str)>,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    if Instant::now() >= deadline {
        return Err(VerificationSupervisorStartupError::Receive(
            mpsc::RecvTimeoutError::Timeout,
        ));
    }
    #[cfg(target_os = "linux")]
    use crate::workspace_trace::{Phase, WorkspaceTrace};
    let write = || write_request(deadline).map_err(VerificationSupervisorStartupError::Request);
    #[cfg(target_os = "linux")]
    WorkspaceTrace::owner_step(diagnostic, Phase::RequestWrite, write)?;
    #[cfg(not(target_os = "linux"))]
    write()?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(VerificationSupervisorStartupError::Receive(
            mpsc::RecvTimeoutError::Timeout,
        ));
    }
    let read = || {
        receiver
            .recv_timeout(remaining)
            .map_err(VerificationSupervisorStartupError::Receive)?
            .map_err(VerificationSupervisorStartupError::Message)
    };
    #[cfg(target_os = "linux")]
    let result = WorkspaceTrace::owner_step(diagnostic, Phase::StartupResponse, read);
    #[cfg(not(target_os = "linux"))]
    let result = read();
    result
}

#[cfg(unix)]
pub(super) fn write_verification_supervisor_request_until(
    stdin: &mut std::process::ChildStdin,
    request_bytes: &[u8],
    deadline: Instant,
) -> std::io::Result<()> {
    supervisor_pipe::write_until(stdin, request_bytes, deadline)
}

#[cfg(any(test, not(unix)))]
pub(super) fn read_supervisor_messages(
    stderr: impl Read,
    sender: mpsc::SyncSender<Result<VerificationSupervisorMessage, String>>,
) {
    let mut reader = BufReader::new(stderr).take((MAX_SUPERVISOR_RESPONSE_BYTES + 1) as u64);
    let mut total_bytes = 0_usize;
    loop {
        let mut line = Vec::new();
        let count = match reader.read_until(b'\n', &mut line) {
            Ok(count) => count,
            Err(error) => {
                let _ = sender.send(Err(format!(
                    "read verification supervisor message: {error}"
                )));
                return;
            }
        };
        if count == 0 {
            let _ = sender.send(Err(
                "verification supervisor closed before its outcome".into()
            ));
            return;
        }
        total_bytes = total_bytes.saturating_add(count);
        if total_bytes > MAX_SUPERVISOR_RESPONSE_BYTES || line.last() != Some(&b'\n') {
            let _ = sender.send(Err(
                "verification supervisor messages exceed the byte limit or are unterminated".into(),
            ));
            return;
        }
        line.pop();
        let message = match serde_json::from_slice::<VerificationSupervisorMessage>(&line) {
            Ok(message) => message,
            Err(error) => {
                let _ = sender.send(Err(format!(
                    "decode verification supervisor message: {error}"
                )));
                return;
            }
        };
        let finished = matches!(
            &message,
            VerificationSupervisorMessage::Outcome { .. }
                | VerificationSupervisorMessage::Error { .. }
        );
        if sender.send(Ok(message)).is_err() || finished {
            return;
        }
    }
}

pub(super) fn join_startup_reader(reader: &mut Option<VerificationSupervisorReader>) {
    #[cfg(unix)]
    {
        let _ = reader.take();
    }
    #[cfg(not(unix))]
    if let Some(reader) = reader.take() {
        let _ = reader.join();
    }
}

pub(super) fn close_supervisor_input(child: &mut Child) {
    drop(child.stdin.take());
}

#[cfg(unix)]
pub(super) fn observe_owned_supervisor_exit(child: &mut Child) -> std::io::Result<bool> {
    let exited = supervisor_pipe::observe_owned_child_exit(child)?;
    #[cfg(target_os = "macos")]
    mac_reject_known_identity_change(child)?;
    Ok(exited)
}

#[cfg(unix)]
pub(super) struct SupervisorCleanupOperations {
    pub(super) observe: fn(&mut Child) -> std::io::Result<bool>,
    pub(super) reap: fn(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
}

#[cfg(unix)]
#[cfg(test)]
pub(super) fn wait_supervisor_cleanup_with_operations(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    observe: fn(&mut Child) -> std::io::Result<bool>,
    reap: fn(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Option<std::process::ExitStatus> {
    wait_supervisor_cleanup_with_operations_recording(
        child,
        child_id,
        grace,
        forced_termination,
        messages,
        &mut None,
        SupervisorCleanupOperations { observe, reap },
    )
}

#[cfg(unix)]
pub(super) fn wait_supervisor_cleanup_with_operations_recording(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    group_signal_diagnostic: &mut Option<String>,
    operations: SupervisorCleanupOperations,
) -> Option<std::process::ExitStatus> {
    let SupervisorCleanupOperations { observe, reap } = operations;
    if child.id() != child_id || !(2..=i32::MAX as u32).contains(&child_id) {
        *forced_termination = true;
        return None;
    }
    let deadline = Instant::now() + grace;
    let terminal_ready_after_exit = || {
        messages.is_some_and(|messages| messages.pump().is_ok() && messages.completed_naturally())
            && Instant::now() < deadline
    };
    let signal_at = deadline - grace.min(SUPERVISOR_PROTOCOL_CLOSE_GRACE);
    let mut signalled = false;
    loop {
        if Instant::now() >= deadline {
            *forced_termination = true;
            return None;
        }
        if let Some(messages) = messages
            && messages.pump().is_err()
        {
            *forced_termination = true;
        }
        if signalled {
            match reap(child) {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        } else {
            match observe(child) {
                Ok(true) if terminal_ready_after_exit() => {
                    return reap(child).ok().flatten();
                }
                Ok(true) => {
                    *forced_termination = true;
                    #[cfg(target_os = "macos")]
                    {
                        let signal = mac_signal_owned_group(child, child_id);
                        *group_signal_diagnostic = Some(signal.diagnostic());
                        if !signal.attempted() {
                            return None;
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = group_signal_diagnostic;
                        terminate_descendants(child_id);
                    }
                    let _ = child.kill();
                    signalled = true;
                }
                Ok(false) => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    *forced_termination = true;
                    return None;
                }
            }
            if !signalled && Instant::now() >= signal_at {
                match observe(child) {
                    Ok(true) if terminal_ready_after_exit() => {
                        return reap(child).ok().flatten();
                    }
                    Ok(_) => {
                        *forced_termination = true;
                        #[cfg(target_os = "macos")]
                        {
                            let signal = mac_signal_owned_group(child, child_id);
                            *group_signal_diagnostic = Some(signal.diagnostic());
                            if !signal.attempted() {
                                return None;
                            }
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            let _ = group_signal_diagnostic;
                            terminate_descendants(child_id);
                        }
                        let _ = child.kill();
                        signalled = true;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        *forced_termination = true;
                        return None;
                    }
                }
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            *forced_termination = true;
            return None;
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

pub(super) fn wait_supervisor_cleanup(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
) -> Option<std::process::ExitStatus> {
    wait_supervisor_cleanup_recording(
        child,
        child_id,
        grace,
        forced_termination,
        messages,
        &mut None,
    )
}

pub(super) fn wait_supervisor_cleanup_recording(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    group_signal_diagnostic: &mut Option<String>,
) -> Option<std::process::ExitStatus> {
    #[cfg(unix)]
    {
        wait_supervisor_cleanup_with_operations_recording(
            child,
            child_id,
            grace,
            forced_termination,
            messages,
            group_signal_diagnostic,
            SupervisorCleanupOperations {
                observe: observe_owned_supervisor_exit,
                reap: Child::try_wait,
            },
        )
    }
    #[cfg(not(unix))]
    {
        let _ = messages;
        let _ = group_signal_diagnostic;
        let deadline = Instant::now() + grace;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Ok(None) | Err(_) => {
                    *forced_termination = true;
                    terminate_descendants(child_id);
                    let _ = child.kill();
                    return child.wait().ok();
                }
            }
        }
    }
}

pub(super) fn terminate_supervisor_worker(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    messages: Option<&VerificationSupervisorMessages>,
) -> bool {
    close_supervisor_input(child);
    let mut forced_termination = false;
    if wait_supervisor_cleanup(child, child_id, grace, &mut forced_termination, messages).is_none()
    {
        forced_termination = true;
        #[cfg(not(unix))]
        {
            terminate_descendants(child_id);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    forced_termination
}

pub(super) fn failed_execution_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    error: String,
) -> ExecutionOutcome {
    let cleanup_uncertainty = parse_uncertain_launch_error(&error);
    let message = if cleanup_uncertainty.is_some() {
        "verification supervisor cleanup could not be confirmed".to_owned()
    } else {
        error
    };
    let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, message);
    if let Some(uncertainty) = cleanup_uncertainty {
        apply_cleanup_uncertainty(&mut outcome, uncertainty);
    }
    outcome.output_digest = execution_outcome_digest(&outcome);
    outcome
}

pub(super) fn uncertain_launch_error(reason: &str, uncertainty: &CleanupUncertainty) -> String {
    let encoded = serde_json::to_string(uncertainty).unwrap_or_else(|_| {
        "{\"phase\":\"encode\",\"reason\":\"cleanup uncertainty encoding failed\",\"remainingPids\":[],\"remainingPidsTruncated\":false}".into()
    });
    format!("{CLEANUP_UNCERTAIN_LAUNCH_PREFIX}{encoded}\n{reason}")
}

pub(super) fn parse_uncertain_launch_error(error: &str) -> Option<CleanupUncertainty> {
    let encoded = error.strip_prefix(CLEANUP_UNCERTAIN_LAUNCH_PREFIX)?;
    let (encoded, _) = encoded.split_once('\n').unwrap_or((encoded, ""));
    serde_json::from_str(encoded).ok()
}

pub(super) fn parent_cleanup_uncertainty(
    phase: &str,
    reason: &str,
    known_pids: &[u32],
) -> CleanupUncertainty {
    let mut pids = known_pids.to_vec();
    pids.sort_unstable();
    pids.dedup();
    let truncated = pids.len() > MAX_CLEANUP_REMAINING_PIDS;
    pids.truncate(MAX_CLEANUP_REMAINING_PIDS);
    CleanupUncertainty {
        phase: phase.to_owned(),
        reason: truncate_diagnostic(reason, MAX_CLEANUP_DIAGNOSTIC_BYTES / 2),
        remaining_pids: pids,
        remaining_pids_truncated: truncated,
    }
}

pub(super) fn failed_cleanup_uncertain_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    phase: &str,
    reason: &str,
    known_pids: &[u32],
) -> ExecutionOutcome {
    let mut outcome = observer_failed_outcome(
        started,
        timeout_seconds,
        deadline_ms,
        "verification supervisor cleanup could not be confirmed".into(),
    );
    apply_cleanup_uncertainty(
        &mut outcome,
        parent_cleanup_uncertainty(phase, reason, known_pids),
    );
    outcome
}

#[cfg(test)]
#[test]
fn supervised_pre_spawn_hold_preserves_reason_without_spawn_or_observation() {
    let command = VerificationCommand::new(
        "held-node",
        "unused",
        Vec::new(),
        VerificationReusePolicy::NeverReuse,
    );
    let gate: ProcessStartGate = std::sync::Arc::new(|_, _| {
        Err("verification_restart_held:held-node: original attempt custody is unconfirmed".into())
    });
    let observer: ProcessObserver =
        std::sync::Arc::new(|_, _, _| panic!("a denied launch must not invoke the observer"));
    let supervisor = VerificationSupervisorLaunch::new("must-not-be-launched", Vec::new());
    let outcome = execute_supervised_captured(&command, Some(&observer), Some(&gate), &supervisor);
    assert!(!outcome.spawned);
    assert!(!outcome.passed);
    assert!(outcome.exit_code.is_none());
    assert!(outcome.cleanup_uncertain.is_none());
    assert_eq!(
        String::from_utf8_lossy(&outcome.stderr),
        "\nerror: verification_restart_held:held-node: original attempt custody is unconfirmed"
    );
}

#[cfg(all(test, unix))]
#[path = "supervisor_cancellation_eof_tests.rs"]
mod supervisor_cancellation_eof_tests;
