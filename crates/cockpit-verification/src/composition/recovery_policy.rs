use super::*;

#[path = "protective_predecessor_rule.rs"]
mod protective_predecessor_rule;
use crate::composition_outcome_rule::{
    composition_ascii_prefix, composition_execution_outcome, composition_outcome_from_observations,
    composition_terminal_result_missing, composition_unknown_failure_reason,
    exact_terminal_composition_node, unresolved_active_composition_node,
};
use protective_predecessor_rule::{
    composite_key_after, composite_key_replaces, keep_protective_predecessor, no_worktree_refusal,
    refusal_reason_allowed,
};

use crate::composition_outcome_rule::{
    composition_execution_result_unknown_reason_bytes, in_progress_reason_bytes,
    invalid_composition_command_graph_reason_bytes, precondition_failed_reason_bytes,
    required_checks_empty_reason_bytes, unbound_runtime_environment_override_reason_bytes,
    unsafe_deferred_cleanup_retry_reason_bytes, verifier_process_state_unknown_reason_bytes,
};

fn required_checks_empty_reason(reason: &[u8]) -> bool {
    required_checks_empty_reason_bytes!(reason)
}

fn invalid_composition_command_graph_reason(reason: &[u8]) -> bool {
    invalid_composition_command_graph_reason_bytes!(reason)
}

fn unbound_runtime_environment_override_reason(reason: &[u8]) -> bool {
    unbound_runtime_environment_override_reason_bytes!(reason)
}

fn precondition_failed_reason(reason: &[u8]) -> bool {
    precondition_failed_reason_bytes!(reason)
}

fn unsafe_deferred_cleanup_retry_reason(reason: &[u8]) -> bool {
    unsafe_deferred_cleanup_retry_reason_bytes!(reason)
}

fn in_progress_reason(reason: &[u8]) -> bool {
    in_progress_reason_bytes!(reason)
}

fn verifier_process_state_unknown_reason(reason: &[u8]) -> bool {
    verifier_process_state_unknown_reason_bytes!(reason)
}

fn composition_execution_result_unknown_reason(reason: &[u8]) -> bool {
    composition_execution_result_unknown_reason_bytes!(reason)
}

pub(super) fn is_no_worktree_refusal(attempt: &CompositionAttempt) -> bool {
    no_worktree_refusal!(
        attempt.schema_version,
        COMPOSITION_SCHEMA_VERSION,
        attempt.execution_outcome,
        attempt.execution_evidence_complete,
        attempt.passed,
        attempt.isolated_worktree.len(),
        attempt.text_conflicts.len(),
        attempt.execution_records.len(),
        attempt.processes_spawned,
        attempt.active_execution_node.as_ref(),
        attempt.active_process_group_id,
        attempt.active_process_group_identity.as_ref(),
        attempt.owner_termination_signal,
        attempt.owned_tree_termination_unknown,
        attempt.cleanup_disposition,
        attempt.cleanup.as_ref(),
        attempt.failure.as_deref().map(str::as_bytes)
    )
}

pub(super) fn prefer_retained_over_refusal(
    latest_is_refusal: bool,
    newest_non_refusal: Option<&CompositionAttempt>,
) -> bool {
    keep_protective_predecessor!(
        latest_is_refusal,
        newest_non_refusal.is_some_and(is_deferred_cleanup_attempt)
    )
}

pub fn classify_reuse(previous: &CompositionAttempt, current: &CompositionInput) -> ReuseDecision {
    if previous.schema_version != COMPOSITION_SCHEMA_VERSION {
        return ReuseDecision {
            kind: ReuseDecisionKind::Unknown,
            reason: "unsupported predecessor schema".into(),
            predecessor_attempt_id: Some(previous.attempt_id.clone()),
        };
    }
    if previous
        .execution_records
        .iter()
        .any(|record| !record.spawned && !record.reused)
    {
        return ReuseDecision {
            kind: ReuseDecisionKind::Unknown,
            reason: "predecessor execution identity is incomplete".into(),
            predecessor_attempt_id: Some(previous.attempt_id.clone()),
        };
    }
    let _ = current;
    ReuseDecision {
        kind: ReuseDecisionKind::Unknown,
        reason: "reuse classification requires runtime-observed node inputs".into(),
        predecessor_attempt_id: Some(previous.attempt_id.clone()),
    }
}

pub fn composition_commands_digest(commands: &[CompositionCommand]) -> Digest {
    let bytes = serde_json::to_vec(commands).unwrap_or_default();
    Digest::sha256_bytes(&bytes)
}

pub(super) fn validate_binding(binding: &CompositionBinding) -> Result<(), CompositionError> {
    if binding.schema_version != COMPOSITION_BINDING_SCHEMA_VERSION
        || binding.binding_id.trim().is_empty()
        || binding.target_branch.trim().is_empty()
        || binding.target_sha.len() != 40
        || binding.participant_work_items.len() != binding.participant_heads.len()
        || binding.participant_work_items.len() != binding.contract_digests.len()
        || binding.participant_work_items.is_empty()
    {
        return Err(CompositionError::InvalidBinding(
            "composition identity cardinality is invalid".into(),
        ));
    }
    if binding
        .participant_work_items
        .iter()
        .any(|item| item.trim().is_empty())
    {
        return Err(CompositionError::InvalidBinding(
            "participant Work Item identity is empty".into(),
        ));
    }
    Ok(())
}

pub(super) fn valid_command_graph(commands: &[CompositionCommand]) -> bool {
    let mut prior_nodes = BTreeSet::new();
    for command in commands {
        if command.node_id.trim().is_empty() || !prior_nodes.insert(command.node_id.as_str()) {
            return false;
        }
        let mut dependencies = BTreeSet::new();
        if command.depends_on.iter().any(|dependency| {
            dependency.trim().is_empty()
                || !dependencies.insert(dependency.as_str())
                || !prior_nodes.contains(dependency.as_str())
                || dependency == &command.node_id
        }) {
            return false;
        }
    }
    true
}

pub(super) fn fail_without_worktree(
    state_dir: &Path,
    attempt: &mut CompositionAttempt,
    failure: &str,
) -> Result<(), CompositionError> {
    attempt.failure = Some(failure.into());
    attempt.cleanup = Some(CompositionCleanup {
        attempted: false,
        removed: true,
        error: None,
    });
    attempt.execution_outcome = CompositionExecutionOutcome::Failed;
    attempt.execution_evidence_complete = true;
    set_cleanup_disposition(attempt);
    persist_attempt(state_dir, attempt)
}

pub(super) fn terminal_result_missing(
    spawned: bool,
    timed_out: bool,
    exit_code: Option<i32>,
    termination_signal: Option<i32>,
) -> bool {
    crate::composition_outcome_rule::composition_terminal_result_missing!(
        spawned,
        timed_out,
        exit_code,
        termination_signal
    )
}

pub(super) fn clear_node_process_custody(attempt: &mut CompositionAttempt) {
    attempt.active_execution_node = None;
    attempt.active_process_group_id = None;
    attempt.active_process_group_identity = None;
}

pub(super) fn current_supervisor_proved_owned_processes_stopped(
    attempt: &CompositionAttempt,
) -> bool {
    cfg!(target_os = "linux")
        && attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                && receipt.descendants_reaped_to_echild
                && attempt.owner_pid == Some(receipt.supervisor.process_id)
                && receipt.linux_boot_id.is_some()
                && composition_linux_boot_id().ok().flatten() == receipt.linux_boot_id
                && current_composition_process_identity().ok().as_ref() == Some(&receipt.supervisor)
        })
}

pub(super) fn retain_uncertain_cleanup(attempt: &mut CompositionAttempt, reason: String) {
    attempt.passed = false;
    if attempt.failure.is_none() {
        attempt.failure = Some(reason.clone());
    }
    attempt.cleanup = Some(CompositionCleanup {
        attempted: false,
        removed: false,
        error: Some(reason),
    });
    attempt.cleanup_disposition = CompositionCleanupDisposition::Retained;
    attempt.owned_tree_termination_unknown = true;
    use crate::composition_outcome_rule::composition_outcome_after_owned_custody_loss;

    (
        attempt.execution_outcome,
        attempt.execution_evidence_complete,
    ) = crate::composition_outcome_rule::composition_custody_loss_state!(
        attempt.execution_outcome,
        attempt.execution_evidence_complete
    );
}

pub(super) fn set_execution_outcome(attempt: &mut CompositionAttempt) {
    let terminal = attempt.execution_records.last().is_some_and(|record| {
        exact_terminal_composition_node!(
            attempt.active_execution_node.as_deref(),
            record.node_id.as_str(),
            record.reused,
            record.spawned,
            record.timed_out,
            record.exit_code,
            record.termination_signal
        )
    });
    let unresolved_node = unresolved_active_composition_node!(
        attempt.active_execution_node.as_ref(),
        attempt.active_process_group_id,
        attempt.active_process_group_identity.as_ref(),
        terminal
    );
    (
        attempt.execution_outcome,
        attempt.execution_evidence_complete,
    ) = composition_outcome_from_observations!(
        attempt.owner_termination_signal,
        unresolved_node,
        attempt.failure.as_deref().map(str::as_bytes),
        attempt.execution_records.iter().any(|record| {
            terminal_result_missing(
                record.spawned,
                record.timed_out,
                record.exit_code,
                record.termination_signal,
            )
        }),
        attempt.passed
    );
}

pub(super) fn set_cleanup_disposition(attempt: &mut CompositionAttempt) {
    attempt.cleanup_disposition = match attempt.cleanup.as_ref() {
        Some(cleanup) if cleanup.removed && cleanup.error.is_none() => {
            CompositionCleanupDisposition::Cleaned
        }
        Some(cleanup) if cleanup.error.is_some() => CompositionCleanupDisposition::Failed,
        Some(_) => CompositionCleanupDisposition::Deferred,
        None => CompositionCleanupDisposition::Unknown,
    };
}

#[cfg(test)]
pub(super) fn execution_digest_encoding_work(rows: usize, row_bytes: usize) {
    EXECUTION_DIGEST_ENCODING_WORK.with(|work| {
        let (total_rows, total_bytes) = work.get();
        work.set((total_rows + rows, total_bytes + row_bytes));
    });
}

#[derive(Default)]
pub(super) struct LiveExecutionRecordsDigest {
    pub(super) prefix: Option<ExecutionRecordsDigestPrefix>,
}

pub(super) struct ExecutionRecordsDigestPrefix {
    pub(super) open_array: Sha256,
    pub(super) encoded_row: Vec<u8>,
    pub(super) rows: usize,
    pub(super) published_digest: Option<Digest>,
}

impl LiveExecutionRecordsDigest {
    pub(super) fn append(
        &mut self,
        attempt: &mut CompositionAttempt,
        record: CompositionExecutionRecord,
    ) {
        attempt.execution_records.push(record);
        let Some(receipt) = attempt.supervisor_receipt.as_mut() else {
            self.prefix = None;
            return;
        };
        let (appended, previous) = attempt
            .execution_records
            .split_last()
            .expect("appended record");
        if !self.prefix.as_ref().is_some_and(|prefix| {
            prefix.rows == previous.len()
                && prefix.published_digest.as_ref() == Some(&receipt.execution_records_digest)
        }) {
            self.prefix = Some(ExecutionRecordsDigestPrefix::from_records(previous));
        }
        let prefix = self.prefix.as_mut().expect("initialized digest prefix");
        prefix.push(appended);
        let digest = prefix.close_array_digest();
        receipt.execution_records_digest = digest.clone();
        prefix.published_digest = Some(digest);
    }
}

impl ExecutionRecordsDigestPrefix {
    pub(super) fn from_records(records: &[CompositionExecutionRecord]) -> Self {
        let mut prefix = Self {
            open_array: Sha256::new(),
            encoded_row: Vec::new(),
            rows: 0,
            published_digest: None,
        };
        prefix.open_array.update(b"[");
        for record in records {
            prefix.push(record);
        }
        prefix
    }

    pub(super) fn push(&mut self, record: &CompositionExecutionRecord) {
        self.encoded_row.clear();
        serde_json::to_writer(&mut self.encoded_row, record)
            .expect("composition execution records always serialize to JSON");
        #[cfg(test)]
        execution_digest_encoding_work(1, self.encoded_row.len());
        if self.rows != 0 {
            self.open_array.update(b",");
        }
        self.open_array.update(&self.encoded_row);
        self.rows += 1;
    }

    pub(super) fn close_array_digest(&self) -> Digest {
        let mut closed_array = self.open_array.clone();
        closed_array.update(b"]");
        format!("sha256:{:x}", closed_array.finalize())
            .parse()
            .expect("SHA-256 is a valid digest")
    }
}

pub(super) fn refresh_execution_records_digest(attempt: &mut CompositionAttempt) {
    if let Some(receipt) = attempt.supervisor_receipt.as_mut() {
        receipt.execution_records_digest = execution_records_digest(&attempt.execution_records);
    }
}

pub(super) fn predecessor_key_replaces(
    candidate: (u128, &str),
    current: Option<(u128, &str)>,
    last_equal: bool,
) -> bool {
    fn key_id(key: (u128, &str)) -> &str {
        key.1
    }
    composite_key_replaces!(
        candidate,
        current,
        last_equal,
        |key: (u128, &str)| key.0,
        key_id,
        |left: &str, right: &str| left > right,
        |left: &str, right: &str| left == right
    )
}

pub(super) fn load_latest_attempt(
    state_dir: &Path,
    binding: &CompositionBinding,
) -> Result<Option<CompositionAttempt>, CompositionError> {
    let entries = match fs::read_dir(state_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(CompositionError::Io {
                path: state_dir.to_path_buf(),
                source,
            });
        }
    };
    let mut latest_refusal: Option<CompositionAttempt> = None;
    let mut latest_non_refusal: Option<CompositionAttempt> = None;
    for entry in entries {
        let entry = entry.map_err(|source| CompositionError::Io {
            path: state_dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| CompositionError::Io {
            path: path.clone(),
            source,
        })?;
        if !metadata.file_type().is_file() {
            return Err(CompositionError::Serialization(format!(
                "composition state is not a regular file: {}",
                path.display()
            )));
        }
        let bytes = fs::read(&path).map_err(|source| CompositionError::Io {
            path: path.clone(),
            source,
        })?;
        let candidate: CompositionAttempt = serde_json::from_slice(&bytes)
            .map_err(|error| CompositionError::Serialization(error.to_string()))?;
        if !attempt_record_filename_matches(&path, &candidate.attempt_id) {
            return Err(CompositionError::Serialization(format!(
                "composition attempt filename does not match embedded identity: {}",
                path.display()
            )));
        }
        if !same_composition_lineage(&candidate.binding, binding) {
            continue;
        }
        let bucket = if is_no_worktree_refusal(&candidate) {
            &mut latest_refusal
        } else {
            &mut latest_non_refusal
        };
        if predecessor_key_replaces(
            (
                candidate.recorded_at_unix_nanos,
                candidate.attempt_id.as_str(),
            ),
            bucket
                .as_ref()
                .map(|current| (current.recorded_at_unix_nanos, current.attempt_id.as_str())),
            false,
        ) {
            *bucket = Some(candidate);
        }
    }
    let refusal_is_latest = latest_refusal.as_ref().is_some_and(|refused| {
        predecessor_key_replaces(
            (refused.recorded_at_unix_nanos, refused.attempt_id.as_str()),
            latest_non_refusal
                .as_ref()
                .map(|other| (other.recorded_at_unix_nanos, other.attempt_id.as_str())),
            false,
        )
    });
    if refusal_is_latest && !prefer_retained_over_refusal(true, latest_non_refusal.as_ref()) {
        return Ok(latest_refusal);
    }
    Ok(latest_non_refusal)
}

pub(super) fn validate_supervisor_registrations(
    state_dir: &Path,
    active_receipt: Option<&CompositionSupervisorReceipt>,
    parent_catalog: Option<&CompositionParentCatalog>,
) -> Result<(), CompositionError> {
    if let Some(catalog) = parent_catalog {
        let registrations = catalog.registrations.as_ref().ok_or_else(|| {
            CompositionError::Serialization("native registrations were not acquired".into())
        })?;
        for registered in registrations {
            let view = catalog.view_for_attempt(&registered.attempt_id);
            let raw = view.as_ref().and_then(|view| view.child_attempt.as_ref());
            match raw {
                None => {
                    let active = active_receipt
                        .filter(|active| *active == registered)
                        .and_then(|_| current_composition_process_identity().ok());
                    if active.as_ref() == Some(&registered.supervisor) {
                        continue;
                    }
                    if view.as_ref().is_some_and(|view| {
                        safe_unreleased_parent_failure(view)
                            && view
                                .parent_failures
                                .first()
                                .and_then(|event| event.facts.identity.registered_receipt.as_ref())
                                == Some(registered)
                    }) {
                        continue;
                    }
                    return Err(CompositionError::UnknownAttemptOwner {
                        attempt_id: registered.attempt_id.clone(),
                    });
                }
                Some(attempt) => {
                    let actual = attempt.supervisor_receipt.as_ref().ok_or_else(|| {
                        CompositionError::UnknownAttemptOwner {
                            attempt_id: registered.attempt_id.clone(),
                        }
                    })?;
                    if !super::model::completed_supervisor_receipt_matches_registration(
                        &attempt.attempt_id,
                        actual,
                        registered,
                    ) {
                        return Err(CompositionError::UnknownAttemptOwner {
                            attempt_id: attempt.attempt_id.clone(),
                        });
                    }
                }
            }
        }
        return Ok(());
    }
    let directory = state_dir.join("supervisors");
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(CompositionError::Io {
                path: directory,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| CompositionError::Io {
            path: directory.clone(),
            source,
        })?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| CompositionError::Io {
            path: path.clone(),
            source,
        })?;
        if !metadata.file_type().is_file() {
            return Err(CompositionError::Serialization(format!(
                "supervisor registration is not a regular file: {}",
                path.display()
            )));
        }
        let bytes = fs::read(&path).map_err(|source| CompositionError::Io {
            path: path.clone(),
            source,
        })?;
        let registered: CompositionSupervisorReceipt = serde_json::from_slice(&bytes)
            .map_err(|error| CompositionError::Serialization(error.to_string()))?;
        let attempt_path = attempt_record_path(state_dir, &registered.attempt_id);
        let attempt_bytes = match fs::read(&attempt_path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                let active_identity = active_receipt
                    .filter(|active| *active == &registered)
                    .and_then(|_| current_composition_process_identity().ok());
                if active_identity.as_ref() == Some(&registered.supervisor) {
                    continue;
                }
                return Err(CompositionError::UnknownAttemptOwner {
                    attempt_id: registered.attempt_id.clone(),
                });
            }
            Err(source) => {
                return Err(CompositionError::Io {
                    path: attempt_path.clone(),
                    source,
                });
            }
        };
        let attempt: CompositionAttempt = serde_json::from_slice(&attempt_bytes)
            .map_err(|error| CompositionError::Serialization(error.to_string()))?;
        let Some(actual) = attempt.supervisor_receipt.as_ref() else {
            return Err(CompositionError::UnknownAttemptOwner {
                attempt_id: registered.attempt_id,
            });
        };
        let mut registered_identity = registered;
        registered_identity.execution_records_digest = actual.execution_records_digest.clone();
        registered_identity.descendants_reaped_to_echild = actual.descendants_reaped_to_echild;
        if attempt.attempt_id != actual.attempt_id || &registered_identity != actual {
            return Err(CompositionError::UnknownAttemptOwner {
                attempt_id: attempt.attempt_id,
            });
        }
    }
    Ok(())
}

pub(super) fn same_composition_lineage(
    previous: &CompositionBinding,
    current: &CompositionBinding,
) -> bool {
    previous.repository_id == current.repository_id
        && previous.target_branch == current.target_branch
        && previous.participant_work_items == current.participant_work_items
        && previous.verifier == current.verifier
}

pub(super) fn is_deferred_cleanup_attempt(attempt: &CompositionAttempt) -> bool {
    protective_predecessor_rule::deferred_cleanup_attempt!(
        attempt.cleanup_disposition,
        attempt.failure.as_deref(),
        "composition_cleanup_deferred"
    )
}

pub(super) fn current_timed_out_node_custody_matches_supervisor(
    attempt: &CompositionAttempt,
) -> bool {
    attempt.execution_outcome == CompositionExecutionOutcome::Failed
        && attempt.execution_records.last().is_some_and(|node| {
            crate::timeout_cleanup_reconciliation_rule::terminal_node_custody_matches!(
                node.spawned,
                node.reused,
                node.timed_out,
                attempt.active_execution_node.as_deref(),
                node.node_id.as_str()
            )
        })
        && attempt
            .active_process_group_identity
            .as_ref()
            .is_some_and(|group| {
                attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
                    crate::timeout_cleanup_reconciliation_rule::terminal_group_custody_matches!(
                        attempt.active_process_group_id,
                        group.process_group_id,
                        group.leader_pid,
                        group.leader_start_time_ticks,
                        group.session_id,
                        receipt.supervisor.session_id,
                        receipt.supervisor.process_group_id
                    )
                })
            })
}

pub(super) fn completed_owned_execution_is_coherent(
    attempt: &CompositionAttempt,
    input: &CompositionInput,
) -> bool {
    completed_owned_execution_with_current_custody(attempt, input, false)
}

pub(super) fn completed_owned_execution_with_current_custody(
    attempt: &CompositionAttempt,
    input: &CompositionInput,
    terminal_node_custody_proven: bool,
) -> bool {
    let Some(receipt) = attempt.supervisor_receipt.as_ref() else {
        return false;
    };
    attempt.schema_version == COMPOSITION_SCHEMA_VERSION
        && attempt.process_observation_schema_version >= PROCESS_OBSERVATION_SCHEMA_VERSION
        && attempt.cleanup.is_none()
        && attempt.cleanup_disposition == CompositionCleanupDisposition::Unknown
        && attempt.text_conflicts.is_empty()
        && attempt.preconditions == input.preconditions
        && attempt.preconditions.iter().all(|item| item.satisfied)
        && receipt.schema_version == 1
        && receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
        && receipt.attempt_id == attempt.attempt_id
        && !receipt.run_nonce.is_empty()
        && receipt.generation > 0
        && receipt.owner.process_id > 0
        && receipt.owner.start_time_ticks.is_some()
        && receipt.supervisor.process_id > 0
        && receipt.supervisor.start_time_ticks.is_some()
        && receipt.supervisor.process_group_id.is_some()
        && receipt.supervisor.session_id.is_some()
        && current_composition_process_identity().ok().as_ref() == Some(&receipt.supervisor)
        && composition_linux_boot_id().ok().as_ref() == Some(&receipt.linux_boot_id)
        && receipt
            .linux_boot_id
            .as_ref()
            .is_some_and(|id| !id.is_empty())
        && attempt.owner_pid == Some(receipt.supervisor.process_id)
        && receipt.runtime_version == input.binding.verifier.runtime_version
        && receipt.runtime_digest == input.binding.verifier.runtime_digest
        && receipt.repository_id == input.binding.repository_id
        && receipt.target_sha == input.binding.target_sha
        && composition_target_snapshot_digest(input).as_ref() == Some(&receipt.snapshot_digest)
        && receipt.command_plan_digest == composition_commands_digest(&input.commands)
        && receipt.command_plan_digest == attempt.identity.command_digest
        && receipt.input_environment_digest == input.command_environment_digest()
        && receipt.execution_records_digest == execution_records_digest(&attempt.execution_records)
        && receipt.descendants_reaped_to_echild
        && attempt.binding == input.binding
        && attempt.execution_outcome != CompositionExecutionOutcome::Unknown
        && attempt.execution_evidence_complete
        && match attempt.execution_outcome {
            CompositionExecutionOutcome::Passed => {
                attempt.passed
                    && attempt.failure.is_none()
                    && attempt.execution_records.len() == input.commands.len()
                    && attempt.execution_records.iter().all(|record| record.passed)
            }
            CompositionExecutionOutcome::Failed => !attempt.passed && attempt.failure.is_some(),
            CompositionExecutionOutcome::Unknown => false,
        }
        && attempt.owner_termination_signal.is_none()
        && (terminal_node_custody_proven
            || (attempt.active_execution_node.is_none()
                && attempt.active_process_group_id.is_none()
                && attempt.active_process_group_identity.is_none()))
        && !attempt.owned_tree_termination_unknown
        && !attempt.execution_records.is_empty()
        && attempt.execution_records.len() <= input.commands.len()
        && attempt.processes_spawned
            == attempt
                .execution_records
                .iter()
                .filter(|record| record.spawned)
                .count()
        && attempt
            .execution_records
            .iter()
            .zip(&input.commands)
            .all(|(record, command)| {
                record.node_id == command.node_id
                    && record.program == command.program
                    && record.args == command.args
                    && (record.spawned ^ record.reused)
            })
}

pub(super) fn validate_deferred_cleanup_retry(
    previous: &CompositionAttempt,
    input: &CompositionInput,
    current_receipt: Option<&CompositionSupervisorReceipt>,
    observe_worktree_process: &dyn Fn(&Path) -> Result<Option<u32>, String>,
) -> Result<(), String> {
    let current_receipt = current_receipt
        .ok_or_else(|| "current formal supervisor receipt is missing".to_string())?;
    let receipt = previous
        .supervisor_receipt
        .as_ref()
        .ok_or_else(|| "deferred attempt has no supervisor receipt".to_string())?;
    let current_boot_id = composition_linux_boot_id()
        .map_err(|error| format!("cannot verify current Linux boot identity: {error}"))?;
    let target_snapshot_digest = composition_target_snapshot_digest(input)
        .ok_or_else(|| "current target tree snapshot cannot be observed".to_string())?;
    if current_receipt.schema_version != 1
        || current_receipt.backend != CompositionSupervisorBackend::LinuxSubreaper
        || current_receipt.attempt_id.is_empty()
        || current_receipt.run_nonce.is_empty()
        || current_receipt.generation == 0
        || current_receipt.owner.process_id == 0
        || current_receipt.owner.start_time_ticks.is_none()
        || current_receipt.supervisor.process_id == 0
        || current_receipt.supervisor.start_time_ticks.is_none()
        || current_receipt.supervisor.process_group_id.is_none()
        || current_receipt.supervisor.session_id.is_none()
        || current_composition_process_identity().ok().as_ref() != Some(&current_receipt.supervisor)
        || current_receipt.linux_boot_id != current_boot_id
        || current_receipt.runtime_version != input.binding.verifier.runtime_version
        || current_receipt.runtime_digest != input.binding.verifier.runtime_digest
        || current_receipt.repository_id != input.binding.repository_id
        || current_receipt.target_sha != input.binding.target_sha
        || current_receipt.snapshot_digest != target_snapshot_digest
        || current_receipt.command_plan_digest != composition_commands_digest(&input.commands)
        || current_receipt.input_environment_digest != input.command_environment_digest()
        || current_receipt.execution_records_digest != execution_records_digest(&[])
        || current_receipt.descendants_reaped_to_echild
    {
        return Err("current supervisor receipt does not bind a fresh exact attempt".into());
    }
    if receipt.attempt_id == current_receipt.attempt_id
        || receipt.run_nonce == current_receipt.run_nonce
    {
        return Err("current supervisor aliases the deferred predecessor".into());
    }
    let (_, worktree) = validate_stopped_deferred_predecessor(
        previous,
        input,
        current_receipt.generation,
        current_receipt.registered_scope.as_ref(),
        &current_receipt.environment_digest,
    )
    .map_err(|error| error.to_string())?;
    match observe_worktree_process(&worktree) {
        Ok(None) => {}
        Ok(Some(process_id)) => {
            return Err(format!(
                "process {process_id} still uses the deferred worktree"
            ));
        }
        Err(_) => {}
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum DeferredRetryRefusal {
    #[error("command effects are outside the safe retry allowlist")]
    CommandEffectsOutsideAllowlist,
}

impl DeferredRetryRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::CommandEffectsOutsideAllowlist => "command_effects_outside_retry_allowlist",
        }
    }
}

#[derive(Debug, Error)]
pub enum DeferredPredecessorProofError {
    #[error(transparent)]
    Refused(#[from] DeferredRetryRefusal),
    #[error("{0}")]
    Unverified(String),
}

impl From<String> for DeferredPredecessorProofError {
    fn from(error: String) -> Self {
        Self::Unverified(error)
    }
}

impl From<&str> for DeferredPredecessorProofError {
    fn from(error: &str) -> Self {
        Self::Unverified(error.to_owned())
    }
}

pub(super) fn validate_stopped_deferred_predecessor<'a>(
    previous: &'a CompositionAttempt,
    input: &CompositionInput,
    generation: u64,
    registered_scope: Option<&CompositionRegisteredScope>,
    environment: &Digest,
) -> Result<(&'a CompositionSupervisorReceipt, PathBuf), DeferredPredecessorProofError> {
    if !cfg!(target_os = "linux") {
        return Err("reliable deferred-tree retry proof is Linux-only".into());
    }
    if !has_concrete_safe_deferred_retry_effects(input) {
        return Err(DeferredRetryRefusal::CommandEffectsOutsideAllowlist.into());
    }
    if previous.schema_version != COMPOSITION_SCHEMA_VERSION
        || previous.binding != input.binding
        || previous.execution_outcome != CompositionExecutionOutcome::Passed
        || !previous.execution_evidence_complete
        || previous.cleanup_disposition != CompositionCleanupDisposition::Deferred
        || previous.passed
        || previous.failure.as_deref() != Some("composition_cleanup_deferred")
        || previous.owner_termination_signal.is_some()
        || previous.active_execution_node.is_some()
        || previous.active_process_group_id.is_some()
        || previous.active_process_group_identity.is_some()
        || previous.owned_tree_termination_unknown
        || previous.process_observation_schema_version < PROCESS_OBSERVATION_SCHEMA_VERSION
        || !previous.text_conflicts.is_empty()
        || !previous
            .preconditions
            .iter()
            .all(|precondition| precondition.satisfied)
    {
        return Err("deferred attempt state or exact binding is inconsistent".into());
    }
    let cleanup = previous
        .cleanup
        .as_ref()
        .ok_or_else(|| "deferred attempt has no cleanup evidence".to_string())?;
    if cleanup.removed
        || cleanup.error.as_deref().is_none_or(str::is_empty)
        || (!cleanup.attempted
            && !cleanup
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with("verifier_process_state_unknown:")))
    {
        return Err("deferred attempt cleanup evidence is incomplete".into());
    }

    let receipt = previous
        .supervisor_receipt
        .as_ref()
        .ok_or_else(|| "deferred attempt has no supervisor receipt".to_string())?;
    let current_boot_id = composition_linux_boot_id()
        .map_err(|error| format!("cannot verify current Linux boot identity: {error}"))?;
    let target_snapshot_digest = composition_target_snapshot_digest(input)
        .ok_or_else(|| "current target tree snapshot cannot be observed".to_string())?;
    if receipt.schema_version != 1
        || receipt.backend != CompositionSupervisorBackend::LinuxSubreaper
        || receipt.attempt_id != previous.attempt_id
        || receipt.run_nonce.is_empty()
        || receipt.generation != generation
        || receipt.registered_scope.as_ref() != registered_scope
        || receipt.owner.process_id == 0
        || receipt.owner.start_time_ticks.is_none()
        || receipt.supervisor.process_id == 0
        || receipt.supervisor.start_time_ticks.is_none()
        || receipt.supervisor.process_group_id.is_none()
        || receipt.supervisor.session_id.is_none()
        || previous.owner_pid != Some(receipt.supervisor.process_id)
        || receipt.linux_boot_id.is_none()
        || receipt.linux_boot_id != current_boot_id
        || receipt.runtime_version != input.binding.verifier.runtime_version
        || receipt.runtime_digest != input.binding.verifier.runtime_digest
        || receipt.repository_id != input.binding.repository_id
        || receipt.target_sha != input.binding.target_sha
        || receipt.snapshot_digest != target_snapshot_digest
        || receipt.command_plan_digest != composition_commands_digest(&input.commands)
        || receipt.command_plan_digest != previous.identity.command_digest
        || receipt.input_environment_digest != input.command_environment_digest()
        || &receipt.environment_digest != environment
        || receipt.execution_records_digest != execution_records_digest(&previous.execution_records)
        || !receipt.descendants_reaped_to_echild
    {
        return Err(
            "supervisor receipt does not prove a current, fully reaped exact attempt".into(),
        );
    }
    if previous.preconditions != input.preconditions
        || previous.execution_records.len() != input.commands.len()
        || previous.processes_spawned != input.commands.len()
        || previous
            .execution_records
            .iter()
            .zip(&input.commands)
            .any(|(record, command)| {
                record.node_id != command.node_id
                    || record.program != command.program
                    || record.args != command.args
                    || !record.spawned
                    || record.reused
                    || !record.passed
                    || record.exit_code != Some(0)
                    || record.timed_out
                    || record.termination_signal.is_some()
                    || record.predecessor_attempt_id.is_some()
            })
    {
        return Err(
            "deferred attempt execution evidence does not match the current command plan".into(),
        );
    }

    let owner_pid = previous
        .owner_pid
        .ok_or_else(|| "deferred attempt owner PID is missing".to_string())?;
    let (worktree, _) = validated_composition_paths(previous, owner_pid)
        .ok_or_else(|| "deferred worktree is outside its owned temporary namespace".to_string())?;
    let metadata = fs::symlink_metadata(&worktree)
        .map_err(|error| format!("cannot inspect deferred worktree: {error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("deferred worktree is not a real directory".into());
    }
    if !worktree_is_registered(&input.repository_root, &worktree)
        .map_err(|error| format!("cannot verify deferred worktree registration: {error}"))?
    {
        return Err("deferred worktree is not registered to the repository".into());
    }
    linux_prior_supervisor_termination_proven(receipt)?;
    Ok((receipt, worktree))
}

pub(super) fn has_concrete_safe_deferred_retry_effects(input: &CompositionInput) -> bool {
    let [command] = input.commands.as_slice() else {
        return false;
    };
    command.program == "true"
        && command.args.is_empty()
        && command.depends_on.is_empty()
        && command.environment.is_empty()
        && command.input_paths.is_empty()
}

pub(super) fn composition_target_snapshot_digest(input: &CompositionInput) -> Option<Digest> {
    let tree = format!("{}^{{tree}}", input.binding.target_sha);
    let tree = git_text(&input.repository_root, &["rev-parse", "--verify", &tree])?;
    Some(Digest::sha256_bytes(tree.as_bytes()))
}

#[cfg(target_os = "linux")]
pub(super) fn linux_prior_supervisor_termination_proven(
    receipt: &CompositionSupervisorReceipt,
) -> Result<(), String> {
    let stat = fs::read_to_string(format!("/proc/{}/stat", receipt.supervisor.process_id));
    if linux_supervisor_state(&receipt.supervisor, stat)?.is_some() {
        return Err("prior composition supervisor is still active".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn linux_supervisor_state(
    identity: &CompositionProcessIdentity,
    stat: std::io::Result<String>,
) -> Result<Option<char>, String> {
    let stat = match stat {
        Ok(stat) => stat,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot inspect prior supervisor identity: {error}")),
    };
    let current = parse_linux_process_stat(identity.process_id, &stat)
        .map_err(|error| format!("cannot parse prior supervisor identity: {error}"))?;
    Ok((identity.start_time_ticks == Some(current.start_time_ticks)
        && identity.process_group_id == Some(current.process_group_id)
        && identity.session_id == Some(current.session_id))
    .then_some(current.state))
}

#[cfg(not(target_os = "linux"))]
pub(super) fn linux_prior_supervisor_termination_proven(
    _receipt: &CompositionSupervisorReceipt,
) -> Result<(), String> {
    Err("Linux supervisor termination proof is unavailable".into())
}

pub(super) fn is_reusable_terminal_attempt(attempt: &CompositionAttempt) -> bool {
    has_verified_execution_evidence(attempt)
        && attempt.cleanup_disposition == CompositionCleanupDisposition::Cleaned
        && attempt.passed
        && attempt.failure.is_none()
        && attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.attempted && cleanup.removed && cleanup.error.is_none())
}

pub(super) fn has_verified_execution_evidence(attempt: &CompositionAttempt) -> bool {
    attempt.schema_version == COMPOSITION_SCHEMA_VERSION
        && attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.schema_version == 1
                && receipt.attempt_id == attempt.attempt_id
                && !receipt.run_nonce.is_empty()
                && receipt.owner.process_id > 0
                && receipt.supervisor.process_id > 0
                && receipt.runtime_version == attempt.binding.verifier.runtime_version
                && receipt.runtime_digest == attempt.binding.verifier.runtime_digest
                && receipt.repository_id == attempt.binding.repository_id
                && receipt.target_sha == attempt.binding.target_sha
                && receipt.command_plan_digest == attempt.identity.command_digest
                && receipt.execution_records_digest
                    == execution_records_digest(&attempt.execution_records)
                && receipt.supervisor.process_id == attempt.owner_pid.unwrap_or_default()
                && match receipt.backend {
                    CompositionSupervisorBackend::LinuxSubreaper => {
                        receipt.descendants_reaped_to_echild
                            && receipt
                                .linux_boot_id
                                .as_ref()
                                .is_some_and(|value| !value.is_empty())
                            && receipt.owner.start_time_ticks.is_some()
                            && receipt.supervisor.start_time_ticks.is_some()
                    }
                    CompositionSupervisorBackend::UnixProcessGroup
                    | CompositionSupervisorBackend::WindowsProcessGroup => {
                        !receipt.descendants_reaped_to_echild
                    }
                }
        })
        && attempt.execution_outcome == CompositionExecutionOutcome::Passed
        && attempt.execution_evidence_complete
        && attempt.owner_termination_signal.is_none()
        && attempt.preconditions.iter().all(|item| item.satisfied)
        && !attempt.isolated_worktree.is_empty()
        && attempt.text_conflicts.is_empty()
        && attempt.active_execution_node.is_none()
        && attempt.active_process_group_id.is_none()
        && attempt.active_process_group_identity.is_none()
        && !attempt.owned_tree_termination_unknown
        && !attempt.execution_records.is_empty()
        && attempt.processes_spawned
            == attempt
                .execution_records
                .iter()
                .filter(|record| record.spawned)
                .count()
        && attempt.execution_records.iter().all(|record| {
            record.passed
                && !record.timed_out
                && record.exit_code == Some(0)
                && (record.spawned ^ record.reused)
                && if record.reused {
                    record.predecessor_attempt_id.is_some()
                } else {
                    record.predecessor_attempt_id.is_none()
                }
        })
}

pub fn execution_records_digest(records: &[CompositionExecutionRecord]) -> Digest {
    let bytes = serde_json::to_vec(records)
        .expect("composition execution records always serialize to JSON");
    Digest::sha256_bytes(&bytes)
}
