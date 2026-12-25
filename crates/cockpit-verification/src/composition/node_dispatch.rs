use super::*;

#[path = "node_dispatch/launch_rule.rs"]
mod launch_rule;
use launch_rule::{
    inactive_process_group_matches, may_spawn_with_custody, process_attempt_identity_matches,
    process_callback_allowed, process_custody_is_occupied, process_launch_node_matches,
};

pub(super) fn reused_record(
    previous: &CompositionExecutionRecord,
    command: &CompositionCommand,
    predecessor_attempt_id: &str,
) -> CompositionExecutionRecord {
    CompositionExecutionRecord {
        node_id: command.node_id.clone(),
        program: command.program.clone(),
        args: command.args.clone(),
        identity_digest: previous.identity_digest.clone(),
        spawned: false,
        reused: true,
        passed: true,
        exit_code: previous.exit_code,
        termination_signal: previous.termination_signal,
        stdout: previous.stdout.clone(),
        stderr: previous.stderr.clone(),
        output_digest: previous.output_digest.clone(),
        timed_out: false,
        predecessor_attempt_id: Some(predecessor_attempt_id.into()),
    }
}

pub(super) struct NodeExecutionContext<'a> {
    pub(super) worktree: &'a Path,
    pub(super) input: &'a CompositionInput,
    pub(super) executable: &'a ResolvedExecutable,
    pub(super) environment: &'a BTreeMap<String, String>,
    pub(super) identity_digest: Option<Digest>,
    pub(super) attempt: &'a CompositionAttempt,
    pub(super) process_start_gate: Option<&'a ProcessStartGate>,
}

#[derive(Clone)]
pub(super) struct NodeProcessCustody {
    pub(super) group_id: u32,
    pub(super) identity: Option<ProcessGroupLeaderIdentity>,
}

pub(super) enum NodeCleanupUncertainty {
    DescendantFallback(String),
    Other(String),
}

impl NodeCleanupUncertainty {
    pub(super) fn reason(self) -> String {
        match self {
            Self::DescendantFallback(reason) | Self::Other(reason) => reason,
        }
    }
}

pub(super) fn node_cleanup_uncertainty(
    uncertainty: &crate::CleanupUncertainty,
) -> NodeCleanupUncertainty {
    let reason = bounded(&format!("{}: {}", uncertainty.phase, uncertainty.reason));
    if uncertainty.phase == crate::FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED
        && uncertainty.remaining_pids.is_empty()
        && !uncertainty.remaining_pids_truncated
    {
        NodeCleanupUncertainty::DescendantFallback(reason)
    } else {
        NodeCleanupUncertainty::Other(reason)
    }
}

pub(super) struct NodeExecution {
    pub(super) record: CompositionExecutionRecord,
    pub(super) result_unavailable: bool,
    pub(super) cleanup_uncertainty: Option<NodeCleanupUncertainty>,
    pub(super) custody: Option<NodeProcessCustody>,
}

pub(super) fn accept_node_execution(
    attempt: &mut CompositionAttempt,
    execution: NodeExecution,
    cleanup_uncertainty: &mut Option<NodeCleanupUncertainty>,
    execution_digests: &mut LiveExecutionRecordsDigest,
) -> bool {
    let NodeExecution {
        record,
        result_unavailable,
        cleanup_uncertainty: node_cleanup_uncertainty,
        custody,
    } = execution;
    let retain_custody = crate::composition_outcome_rule::composition_retain_process_custody!(
        result_unavailable,
        node_cleanup_uncertainty.is_some()
    );
    if retain_custody {
        if let Some(custody) = custody {
            attempt.active_process_group_id = Some(custody.group_id);
            attempt.active_process_group_identity = custody.identity;
        }
    } else {
        clear_node_process_custody(attempt);
    }
    *cleanup_uncertainty = node_cleanup_uncertainty;
    attempt.processes_spawned += usize::from(record.spawned);
    if result_unavailable {
        attempt.failure = Some(format!(
            "composition_execution_result_unknown:{}",
            record.node_id
        ));
    } else if !record.passed {
        attempt.failure = Some(if let Some(signal) = record.termination_signal {
            format!("command_interrupted:signal={signal}")
        } else {
            format!("command_failed:exit={:?}", record.exit_code)
        });
    }
    let should_continue = record.passed && !retain_custody;
    execution_digests.append(attempt, record);
    should_continue
}

pub(super) fn runtime_result_unavailable(
    record: &VerificationExecutionRecord,
    start_observed: bool,
) -> bool {
    use crate::composition_outcome_rule::composition_node_terminal_unknown;

    crate::composition_outcome_rule::composition_runtime_result_unavailable!(
        record.spawned,
        start_observed,
        record.timed_out,
        record.termination_signal,
        record.exit_code,
        record.command_result,
        record.passed,
        record.cleanup_uncertainty.is_some()
    )
}

pub(super) fn execute_node(
    command: &CompositionCommand,
    context: NodeExecutionContext<'_>,
) -> NodeExecution {
    let NodeExecutionContext {
        worktree,
        input,
        executable,
        environment,
        identity_digest,
        attempt,
        process_start_gate,
    } = context;
    let identity_digest = identity_digest
        .unwrap_or_else(|| Digest::sha256_bytes(b"unknown-composition-node-identity"));
    let verification_command = VerificationCommand::new(
        &command.node_id,
        &executable.launch_path.to_string_lossy(),
        command.args.clone(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(worktree)
    .with_cleared_environment()
    .with_environment(
        environment
            .iter()
            .map(|(key, value)| (OsString::from(key), OsString::from(value)))
            .collect(),
    )
    .with_timeout_seconds(input.timeout_seconds);
    let state_dir = input.state_dir.clone();
    let attempt_id = attempt.attempt_id.clone();
    let owner_pid = attempt.owner_pid.unwrap_or(std::process::id());
    let expected_node_id = command.node_id.clone();
    let gate_state_dir = state_dir.clone();
    let gate_attempt_id = attempt_id.clone();
    let gate_expected_node = expected_node_id.clone();
    let authority_gate = process_start_gate.cloned();
    let checked_start: ProcessStartGate = Arc::new(move |node_id, spawn| {
        let mut spawn_with_custody = || {
            if !process_launch_node_matches!(node_id, gate_expected_node) {
                return Err("composition launch node identity changed".into());
            }
            let pending =
                read_active_process_attempt(&gate_state_dir, &gate_attempt_id, owner_pid, node_id);
            let observed_custody = pending.as_ref().map(|attempt| {
                (
                    attempt.active_process_group_id,
                    attempt.active_process_group_identity.as_ref(),
                )
            });
            if may_spawn_with_custody!(observed_custody, observed_custody) {
                return spawn();
            }
            match pending {
                Ok(_) => Err("composition already records an active process group".into()),
                Err(reason) => Err(format!("composition launch custody unavailable: {reason}")),
            }
        };
        match authority_gate.as_ref() {
            Some(authorize_spawn) => authorize_spawn(node_id, &mut spawn_with_custody),
            None => spawn_with_custody(),
        }
    });
    let start_observed = Arc::new(AtomicBool::new(false));
    let on_start = Arc::clone(&start_observed);
    let custody = Arc::new(OnceLock::new());
    let on_custody = Arc::clone(&custody);
    let observer = move |node_id: &str, process_group_id: u32, active: bool| {
        if !process_launch_node_matches!(node_id, expected_node_id) {
            return Err(format!("unexpected active verification node: {node_id}"));
        }
        if active {
            on_start.store(true, Ordering::Release);
        }
        if let Some(recorded) = update_active_process_record(
            &state_dir,
            &attempt_id,
            owner_pid,
            node_id,
            process_group_id,
            active,
        )? {
            on_custody
                .set(recorded)
                .map_err(|_| "composition already recorded process custody".to_owned())?;
        }
        Ok(())
    };
    let receipt = execute_bounded_with_process_observer_and_start_gate(
        vec![verification_command],
        1,
        observer,
        checked_start,
    );
    let start_observed = start_observed.load(Ordering::Acquire);
    let custody = custody.get().cloned();
    match receipt {
        Ok(receipt) => {
            let execution = receipt
                .execution_records
                .iter()
                .find(|record| record.node_id == command.node_id);
            let result = receipt
                .results
                .iter()
                .find(|result| result.node_id == command.node_id);
            let stdout = execution
                .map(|record| decode_hex_bounded(&record.stdout_hex))
                .unwrap_or_default();
            let stderr = execution
                .map(|record| decode_hex_bounded(&record.stderr_hex))
                .unwrap_or_else(|| "bounded_executor_missing_record".into());
            let output_digest = result
                .and_then(|result| result.output_digest.as_deref())
                .and_then(|digest| digest.parse().ok())
                .unwrap_or_else(|| Digest::sha256_bytes(format!("{stdout}{stderr}").as_bytes()));
            let result_unavailable =
                execution.is_none_or(|record| runtime_result_unavailable(record, start_observed));
            let cleanup_uncertainty = execution.map_or_else(
                || {
                    Some(NodeCleanupUncertainty::Other(
                        "bounded_executor_missing_record".into(),
                    ))
                },
                |record| {
                    record
                        .cleanup_uncertainty
                        .as_ref()
                        .map(node_cleanup_uncertainty)
                },
            );
            NodeExecution {
                record: CompositionExecutionRecord {
                    node_id: command.node_id.clone(),
                    program: command.program.clone(),
                    args: command.args.clone(),
                    identity_digest,
                    spawned: start_observed || execution.is_some_and(|record| record.spawned),
                    reused: false,
                    passed: !result_unavailable && result.is_some_and(|result| result.passed),
                    exit_code: execution.and_then(|record| record.exit_code),
                    termination_signal: execution.and_then(|record| record.termination_signal),
                    stdout,
                    stderr,
                    output_digest,
                    timed_out: execution.is_some_and(|record| record.timed_out),
                    predecessor_attempt_id: None,
                },
                result_unavailable,
                cleanup_uncertainty,
                custody,
            }
        }
        Err(error) => {
            let result_unavailable =
                start_observed || matches!(error, ExecutionError::WorkerPoisoned);
            NodeExecution {
                record: CompositionExecutionRecord {
                    node_id: command.node_id.clone(),
                    program: command.program.clone(),
                    args: command.args.clone(),
                    identity_digest,
                    spawned: start_observed,
                    reused: false,
                    passed: false,
                    exit_code: None,
                    termination_signal: None,
                    stdout: String::new(),
                    stderr: bounded(&error.to_string()),
                    output_digest: Digest::sha256_bytes(error.to_string().as_bytes()),
                    timed_out: false,
                    predecessor_attempt_id: None,
                },
                result_unavailable,
                cleanup_uncertainty: result_unavailable
                    .then(|| NodeCleanupUncertainty::Other(bounded(&error.to_string()))),
                custody,
            }
        }
    }
}

fn read_active_process_attempt(
    state_dir: &Path,
    attempt_id: &str,
    owner_pid: u32,
    node_id: &str,
) -> Result<CompositionAttempt, String> {
    let path = attempt_record_path(state_dir, attempt_id);
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() {
        return Err("composition attempt is not a regular file".into());
    }
    let bytes = fs::read(&path).map_err(|error| error.to_string())?;
    let attempt: CompositionAttempt =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if !process_attempt_identity_matches!(
        attempt.attempt_id.as_str(),
        attempt_id,
        attempt.owner_pid,
        owner_pid,
        attempt.active_execution_node.as_deref(),
        node_id
    ) {
        return Err("composition active-process identity changed".into());
    }
    Ok(attempt)
}

pub(super) fn update_active_process_record(
    state_dir: &Path,
    attempt_id: &str,
    owner_pid: u32,
    node_id: &str,
    process_group_id: u32,
    active: bool,
) -> Result<Option<NodeProcessCustody>, String> {
    let mut attempt = read_active_process_attempt(state_dir, attempt_id, owner_pid, node_id)?;
    if !active {
        if !process_callback_allowed!(
            active,
            attempt.active_process_group_id,
            attempt.active_process_group_identity.as_ref(),
            process_group_id
        ) {
            return Err("composition active process group does not match".into());
        }
        return Ok(None);
    }
    if !process_callback_allowed!(
        active,
        attempt.active_process_group_id,
        attempt.active_process_group_identity.as_ref(),
        process_group_id
    ) {
        return Err("composition already records an active process group".into());
    }
    #[cfg(target_os = "linux")]
    let identity = Some(read_linux_process_group_leader_identity(
        Path::new("/proc"),
        process_group_id,
    )?);
    #[cfg(not(target_os = "linux"))]
    let identity = None;
    attempt.active_process_group_id = Some(process_group_id);
    attempt.active_process_group_identity = identity.clone();
    persist_attempt(state_dir, &attempt).map_err(|error| error.to_string())?;
    Ok(Some(NodeProcessCustody {
        group_id: process_group_id,
        identity,
    }))
}
