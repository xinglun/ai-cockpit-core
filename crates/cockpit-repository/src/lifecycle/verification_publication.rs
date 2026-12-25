use super::*;

pub(super) const MAX_VERIFICATION_ATTEMPT_RECORD_BYTES: u64 = 4 * 1024 * 1024;

#[path = "verification_pending_hint_rule.rs"]
mod verification_pending_hint_rule;
#[path = "verification_retained_generation_rule.rs"]
mod verification_retained_generation_rule;

pub fn record_verification_with_snapshot(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime_version: &str,
    runtime_digest: &Digest,
    snapshot: &RepositorySnapshot,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (runtime_version, runtime_digest),
        snapshot,
        None,
        VerificationRecordingContext {
            caller: None,
            attempt: None,
            resumed_generation: None,
        },
    )
}

pub fn record_verification_with_runtime(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller: None,
            attempt: None,
            resumed_generation: None,
        },
    )
}

pub fn record_verification_with_caller(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller,
            attempt: None,
            resumed_generation: None,
        },
    )
}

pub fn record_verification_with_attempt(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    attempt: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller,
            attempt: Some(attempt),
            resumed_generation: None,
        },
    )
}

pub fn record_existing_verification_attempt(
    root: &Path,
    work_item_id: &str,
    attempt_id: &Digest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    use super::super::verification_admission::load_recorded_attempt;
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let unavailable = || recording_unavailable(&root);
    let selected = serde_json::json!({"attemptId":attempt_id});
    load_recorded_attempt(&root, work_item_id, &selected).map_err(|_| unavailable())?;
    let guard =
        super::super::lifecycle_lock_guard::acquire_for_existing_recording(&root, work_item_id)?;
    super::super::task_authorization::require_task_caller(
        &root,
        work_item_id,
        "run_verification",
        runtime,
        caller,
    )?;
    let (recording, receipt, snapshot) =
        check_existing_recording(&root, work_item_id, &selected, runtime)?;
    let read_evidence = || -> Result<serde_json::Value, ObserverError> {
        let relative = format!(".ai/evidence/{work_item_id}.verification.json");
        let path = root.join(&relative);
        let data = super::super::legacy_closeout_source::optional_read(&root, &relative)?
            .ok_or_else(unavailable)?;
        super::super::parse_governance_json(&path, &data)
    };
    if !guard.recording_pending()? {
        if !guard.has_committed_recording(&recording)? {
            return Err(unavailable());
        }
        return Ok(serde_json::json!({
            "state":"already_recorded","attemptId":attempt_id,"processesSpawned":0,
            "evidence":read_evidence()?,
        }));
    }
    if guard.continue_existing_recording(&recording)? {
        return Ok(serde_json::json!({
            "state":"recorded","attemptId":attempt_id,"processesSpawned":0,
            "evidence":read_evidence()?,
        }));
    }
    #[cfg(test)]
    publication_test_point(PublicationPoint::RestoredForRecording);
    let evidence = record_verification_internal(
        &root,
        work_item_id,
        &receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        &snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller,
            attempt: Some(&selected),
            resumed_generation: Some(&guard),
        },
    )?;
    Ok(serde_json::json!({
        "state":"recorded","attemptId":attempt_id,"processesSpawned":0,"evidence":evidence,
    }))
}

fn recording_unavailable(root: &Path) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/evidence"),
        message: "verification_record_recovery_attempt_unavailable: preserve existing evidence; the exact current stored attempt and publication binding are required; do not rerun verification".into(),
    }
}

fn check_existing_recording(
    root: &Path,
    work_item_id: &str,
    selected: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<
    (
        super::super::lifecycle_lock_guard::OriginalVerificationRecording,
        serde_json::Value,
        RepositorySnapshot,
    ),
    ObserverError,
> {
    let unavailable = || recording_unavailable(root);
    let recorded =
        super::super::verification_admission::load_recorded_attempt(root, work_item_id, selected)
            .map_err(|_| unavailable())?;
    let contract = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let current_scope = super::verification_attempt::contract_execution_scope_digest(&contract)?;
    if recorded["contractExecutionScopeDigest"] != serde_json::json!(current_scope) {
        return Err(unavailable());
    }
    let current_contract = contract_digest(&contract)?;
    let snapshot = cockpit_git::with_read_only_observation(|| {
        cockpit_git::GitRepository::discover(root).and_then(|git| git.snapshot())
    })
    .map_err(|error| ObserverError::State {
        path: root.into(),
        message: error.to_string(),
    })?;
    let repository = repository_id(root).to_string();
    let receipt = bind_typed_verification_receipt(
        &recorded["receipt"],
        work_item_id,
        &repository,
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )?
    .ok_or_else(unavailable)?;
    let receipt_digest = cockpit_protocol::digest_json(&receipt).map_err(|_| unavailable())?;
    let expected = serde_json::json!({
        "workItemId":work_item_id,
        "repositoryId":repository,
        "contractDigest":current_contract,
        "repositorySnapshotDigest":snapshot_digest(&snapshot)?,
        "runtimeVersion":runtime.runtime_version,
        "runtimeDigest":runtime.runtime_digest,
        "receiptDigest":receipt_digest,
        "receipt":receipt,
    });
    let recording = original_verification_recording(root, work_item_id, &expected, selected)
        .ok_or_else(unavailable)?;
    Ok((recording, receipt, snapshot))
}

pub fn verification_pending_attempt_hint(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    status_error: &ObserverError,
) -> Option<Digest> {
    use verification_pending_hint_rule::show_exact_pending_attempt;
    if !matches!(status_error, ObserverError::State { message, .. }
        if message.starts_with("verification_publication_pending (verification_publication_incomplete)"))
    {
        return None;
    }
    let caller = caller?;
    validate_work_item_id(work_item_id).ok()?;
    let root = fs::canonicalize(root).ok()?;
    super::super::lifecycle_lock_guard::inspect_pending_verification_recording(
        &root,
        work_item_id,
        || {
            super::super::task_authorization::require_task_caller(
                &root,
                work_item_id,
                "run_verification",
                runtime,
                Some(caller),
            )
        },
        |bound| {
            let selected = serde_json::json!({"attemptId":bound.attempt_id});
            let (current, _, _) =
                check_existing_recording(&root, work_item_id, &selected, runtime)?;
            Ok(show_exact_pending_attempt!(true, current == *bound)
                .then_some(bound.attempt_id.clone()))
        },
    )
    .ok()
    .flatten()
    .flatten()
}

fn original_verification_recording(
    root: &Path,
    work_item_id: &str,
    evidence: &serde_json::Value,
    attempt: &serde_json::Value,
) -> Option<super::super::lifecycle_lock_guard::OriginalVerificationRecording> {
    use super::super::verification_admission::{exact_attempt, load_recorded_attempt};
    let recorded = load_recorded_attempt(root, work_item_id, attempt).ok()?;
    let receipt: cockpit_verification::VerificationReceipt =
        serde_json::from_value(recorded["receipt"].clone()).ok()?;
    if recorded["repositorySnapshotDigest"] != evidence["repositorySnapshotDigest"]
        || usize::try_from(recorded["processesSpawned"].as_u64()?).ok()
            != Some(receipt.processes_spawned)
        || recorded["executionRecords"] != recorded["receipt"]["executionRecords"]
        || receipt.processes_spawned == 0
        || receipt.execution_records.iter().any(|record| {
            !record.passed || record.timed_out || record.cleanup_uncertainty.is_some()
        })
    {
        return None;
    }
    let attempt_id = exact_attempt(root, evidence, &recorded).ok()?;
    let receipt_digest = evidence["receiptDigest"].as_str()?.parse().ok()?;
    Some(
        super::super::lifecycle_lock_guard::OriginalVerificationRecording {
            attempt_id,
            receipt_digest,
        },
    )
}

fn project_verification_json(
    guard: Option<&super::super::LifecycleLockGuard>,
    path: &Path,
    value: &serde_json::Value,
) -> Result<(), ObserverError> {
    match guard {
        None => atomic_json(path, value),
        Some(guard) => {
            let bytes = serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
                path: path.into(),
                message: error.to_string(),
            })?;
            guard.project_verification(path, &bytes)
        }
    }
}

struct VerificationRecordTransaction<'a> {
    publication: &'a super::super::LifecycleLockGuard,
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    needs_rollback: bool,
    recoverable: bool,
    recording: Option<super::super::lifecycle_lock_guard::OriginalVerificationRecording>,
    already_open: bool,
}

impl<'a> VerificationRecordTransaction<'a> {
    fn capture(
        publication: &'a super::super::LifecycleLockGuard,
        recoverable: bool,
        recording: Option<super::super::lifecycle_lock_guard::OriginalVerificationRecording>,
        already_open: bool,
        paths: &[PathBuf],
    ) -> Result<Self, ObserverError> {
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let original = match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(ObserverError::State {
                        path: path.clone(),
                        message: "verification projection path must not be a symlink".into(),
                    });
                }
                Ok(metadata) if !metadata.is_file() => {
                    return Err(ObserverError::State {
                        path: path.clone(),
                        message: "verification projection path must be a regular file".into(),
                    });
                }
                Ok(_) => Some(super::super::read_governance_bytes(path).map_err(|source| {
                    ObserverError::Read {
                        path: path.clone(),
                        source,
                    }
                })?),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: path.clone(),
                        source,
                    });
                }
            };
            files.push((path.clone(), original));
        }
        Ok(Self {
            publication,
            files,
            needs_rollback: already_open,
            recoverable,
            recording,
            already_open,
        })
    }

    fn original(&self, path: &Path) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(original, _)| original == path)?
            .1
            .as_deref()
    }

    fn publish_evidence(
        &mut self,
        path: &Path,
        evidence: &serde_json::Value,
    ) -> Result<(), ObserverError> {
        if !self.already_open {
            if self.recoverable {
                self.publication.begin_generation(self.recording.clone())?;
            } else {
                self.publication.begin_verification()?;
            }
        }
        self.needs_rollback = true;
        project_verification_json(self.recoverable.then_some(self.publication), path, evidence)?;
        #[cfg(test)]
        publication_test_point(PublicationPoint::Evidence);
        Ok(())
    }

    fn commit(&mut self) -> Result<(), ObserverError> {
        if self.recoverable {
            self.publication.commit_generation()?;
        } else {
            self.publication.finish_verification()?;
        }
        self.needs_rollback = false;
        Ok(())
    }

    fn rollback(&mut self) -> Result<(), String> {
        if !self.needs_rollback {
            return Ok(());
        }
        if self.recoverable {
            if let Some(recording) = &self.recording {
                self.publication
                    .continue_existing_recording(recording)
                    .map_err(|error| error.to_string())?;
            } else {
                self.publication
                    .recover_generation()
                    .map_err(|error| error.to_string())?;
            }
            self.needs_rollback = false;
            return Ok(());
        }
        let mut failures = Vec::new();
        for (path, original) in self.files.iter().rev() {
            let result = match original {
                Some(bytes) => atomic_write(path, bytes),
                None => match fs::symlink_metadata(path) {
                    Ok(metadata) if metadata.file_type().is_symlink() => Err(
                        ObserverError::State {
                            path: path.clone(),
                            message: "rollback found a symlink where a new regular projection was written".into(),
                        },
                    ),
                    Ok(metadata) if metadata.is_file() => {
                        fs::remove_file(path).map_err(|source| ObserverError::Read {
                            path: path.clone(),
                            source,
                        })
                    }
                    Ok(_) => Err(ObserverError::State { path: path.clone(), message: "rollback expected an absent or regular projection".into() }),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(source) => Err(ObserverError::Read {
                        path: path.clone(),
                        source,
                    }),
                },
            };
            if let Err(error) = result {
                failures.push(format!("{}: {error}", path.display()));
            }
        }
        self.needs_rollback = false;
        if failures.is_empty() {
            self.publication
                .finish_verification()
                .map_err(|error| error.to_string())
        } else {
            Err(failures.join("; "))
        }
    }
}

impl Drop for VerificationRecordTransaction<'_> {
    fn drop(&mut self) {
        let _ = self.rollback();
    }
}

#[cfg(test)]
#[path = "verification_publication_rollback_tests.rs"]
mod verification_publication_rollback_tests;

#[cfg(test)]
type LateProjectionFault = Box<dyn FnOnce(&Path, &Path) -> Result<(), ObserverError>>;

#[cfg(test)]
std::thread_local! {
    static LATE_PROJECTION_FAULT: std::cell::RefCell<Option<LateProjectionFault>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
type PublicationObserver = fn(&Path, &GovernanceDecision);

#[cfg(test)]
std::thread_local! {
    pub(super) static BEFORE_VERIFICATION_PUBLICATION: std::cell::Cell<Option<PublicationObserver>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum PublicationPoint {
    Prepared,
    FileStaged,
    FileCommitted,
    Evidence,
    Projected,
    RestoredForRecording,
    BeforeFence,
    AfterFence,
    Report,
    Selected,
    Committed,
}

#[cfg(test)]
std::thread_local! {
    pub(super) static LEGACY_PUBLICATION_FIXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static EXIT_AT_PUBLICATION: std::cell::Cell<Option<PublicationPoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn publication_test_point(point: PublicationPoint) {
    if EXIT_AT_PUBLICATION.get() == Some(point) {
        std::process::exit(73);
    }
}

#[cfg(test)]
pub(crate) fn verification_before_fence() {
    publication_test_point(PublicationPoint::BeforeFence);
}

#[cfg(test)]
pub(crate) fn verification_after_fence() {
    publication_test_point(PublicationPoint::AfterFence);
}

#[cfg(test)]
pub(crate) fn verification_report_projected() {
    publication_test_point(PublicationPoint::Report);
}

#[cfg(test)]
pub(crate) fn verification_generation_selected() {
    publication_test_point(PublicationPoint::Selected);
}

#[cfg(test)]
pub(crate) fn verification_file_staged() {
    publication_test_point(PublicationPoint::FileStaged);
}

struct VerificationRecordingContext<'a> {
    caller: Option<&'a cockpit_protocol::TaskAuthorizationCaller>,
    attempt: Option<&'a serde_json::Value>,
    resumed_generation: Option<&'a super::super::LifecycleLockGuard>,
}

fn record_verification_internal(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime_identity: (&str, &Digest),
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    context: VerificationRecordingContext<'_>,
) -> Result<serde_json::Value, ObserverError> {
    let VerificationRecordingContext {
        caller,
        attempt,
        resumed_generation,
    } = context;
    let (runtime_version, runtime_digest) = runtime_identity;
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let fresh_guard;
    let lifecycle = match resumed_generation {
        Some(guard) => guard,
        None => {
            fresh_guard = acquire_lifecycle_lock(&root, work_item_id)?;
            &fresh_guard
        }
    };
    if let Some(runtime) = current_runtime {
        super::super::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "run_verification",
            runtime,
            caller,
        )?;
    } else {
        super::super::task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    }
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !active_contract.is_file() {
        return Err(ObserverError::State {
            path: active_contract,
            message: "verification evidence requires an active work item contract".into(),
        });
    }
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let prior_evidence_present = fs::symlink_metadata(&evidence_path).is_ok();
    let contract = read_contract(&active_contract)?;
    if contract
        .evidence_class_stages()
        .map_err(|message| ObserverError::State {
            path: active_contract.clone(),
            message,
        })?
        .is_some()
    {
        super::super::require_verification_custom_evidence(&root, &contract, &summary)?;
    }
    if !matches!(
        summary["state"]
            .as_str()
            .and_then(ActiveWorkItemSummaryState::from_wire),
        Some(ActiveWorkItemSummaryState::Checkpointed | ActiveWorkItemSummaryState::FinishReady)
    ) || summary["checkpointCount"] != serde_json::json!(1)
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "verification requires exactly one completed checkpoint and an active lifecycle state".into(),
        });
    }
    let recovery_retry_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let contract_amendment_pending = summary
        .get("verificationInvalidatedByContractAmendment")
        .is_some();
    require_current_retry_recovery_binding(&root, work_item_id, &summary, current_runtime)?;
    if !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
        && !recovery_retry_pending
        && !contract_amendment_pending
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "verification requires a recorded non-red preflight result unless an explicit recovery retry is pending".into(),
        });
    }
    if receipt["passed"] != serde_json::Value::Bool(true) {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "failed verification cannot be recorded as completion evidence".into(),
        });
    }
    if receipt
        .get("workItemId")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|receipt_id| receipt_id != work_item_id)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "verification receipt belongs to another work item".into(),
        });
    }
    if let Some(runtime) = current_runtime
        && (runtime.runtime_version != runtime_version || runtime.runtime_digest != *runtime_digest)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message:
                "verification receipt Runtime identity arguments do not match the current Runtime"
                    .into(),
        });
    }
    let expected_repository_id = repository_id(&root).to_string();
    let typed_receipt = bind_typed_verification_receipt(
        receipt,
        work_item_id,
        &expected_repository_id,
        runtime_version,
        runtime_digest,
    )?;
    if current_runtime.is_some() && typed_receipt.is_none() {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "current Runtime requires a strict typed verification receipt".into(),
        });
    }
    let current_contract_digest = contract_digest(&active_contract)?;
    require_finish_bound_usage_origin(&root, &contract, &current_contract_digest)?;
    let same_version_runtime_transition = if prior_evidence_present
        && current_runtime.is_some()
        && summary["state"].as_str() == Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
    {
        (|| -> Option<bool> {
            let previous = read_json(&evidence_path).ok()?;
            let previous_digest: Digest = previous["runtimeDigest"].as_str()?.parse().ok()?;
            if previous["runtimeVersion"].as_str()? != runtime_version
                || previous_digest == *runtime_digest
                || previous["contractDigest"].as_str()? != current_contract_digest.to_string()
                || previous["repositorySnapshotDigest"].as_str()?
                    != snapshot_digest(snapshot).ok()?.to_string()
            {
                return Some(false);
            }
            let mut old_policy = super::super::new_task_outcome_projection_policy(
                &expected_repository_id,
                work_item_id,
                current_contract_digest.clone(),
                snapshot_digest(snapshot).ok()?,
                runtime_version,
                previous_digest,
            );
            old_policy.schema_version = super::super::task_outcome_policy_version(&contract);
            if summary.get("taskOutcomeProjectionPolicy")?
                != &serde_json::to_value(old_policy).ok()?
            {
                return Some(false);
            }
            Some(
                super::super::verification_evidence_state(
                    &root,
                    &contract,
                    snapshot,
                    false,
                    current_runtime,
                )
                .ok()?
                    == EvidenceState::Stale,
            )
        })()
        .unwrap_or(false)
    } else {
        false
    };
    let checkpointed_source_transition = if prior_evidence_present
        && current_runtime.is_some()
        && summary["state"].as_str() == Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
    {
        (|| -> Option<bool> {
            let previous = read_json(&evidence_path).ok()?;
            let envelope: super::super::VerificationEvidenceEnvelope =
                serde_json::from_value(previous.clone()).ok()?;
            if envelope.runtime_version != runtime_version
                || envelope.runtime_digest != *runtime_digest
                || envelope.contract_digest.as_ref() != Some(&current_contract_digest)
                || envelope.repository_snapshot_digest == snapshot_digest(snapshot).ok()?
                || envelope.capture_mode != VerificationCaptureMode::FullCapture
            {
                return Some(false);
            }
            let mut old_policy = super::super::new_task_outcome_projection_policy(
                &expected_repository_id,
                work_item_id,
                current_contract_digest.clone(),
                envelope.repository_snapshot_digest.clone(),
                runtime_version,
                runtime_digest.clone(),
            );
            old_policy.schema_version = super::super::task_outcome_policy_version(&contract);
            if summary.get("taskOutcomeProjectionPolicy")?
                != &serde_json::to_value(old_policy).ok()?
            {
                return Some(false);
            }
            Some(
                super::super::verification_evidence_state_from_value_with_predecessor(
                    &root,
                    &contract,
                    snapshot,
                    false,
                    current_runtime,
                    previous,
                    super::super::VerificationEvidenceContext::SourcePredecessor,
                )
                .ok()?
                    == EvidenceState::Complete,
            )
        })()
        .unwrap_or(false)
    } else {
        false
    };
    let retention_policy = read_evidence_retention_policy(&root, work_item_id)?;
    let (stored_receipt, capture_mode) = match retention_policy
        .as_ref()
        .map(|policy| &policy.retention.persistence)
    {
        Some(EvidencePersistence::NoPersistence) => {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/evidence")
                    .join(format!("{work_item_id}.retention.json")),
                message:
                    "no_persistence cannot produce completion evidence; use an external evidence owner or change the policy".into(),
            });
        }
        Some(EvidencePersistence::DigestOnly) => (None, VerificationCaptureMode::DigestOnly),
        Some(EvidencePersistence::RedactedCapture) => (
            Some(redact_verification_receipt(
                typed_receipt.as_ref().unwrap_or(receipt),
            )),
            VerificationCaptureMode::RedactedCapture,
        ),
        Some(EvidencePersistence::FullCapture) | None => (
            Some(typed_receipt.clone().unwrap_or_else(|| receipt.clone())),
            if typed_receipt.is_some() {
                VerificationCaptureMode::FullCapture
            } else {
                VerificationCaptureMode::LegacyUntyped
            },
        ),
    };
    let receipt_digest = cockpit_protocol::digest_json(stored_receipt.as_ref().unwrap_or(receipt))
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?;
    let mut evidence = serde_json::json!({
        "protocolVersion": 1,
        "evidenceSchemaVersion": 2,
        "workItemId": work_item_id,
        "repositoryId": expected_repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "contractDigest": current_contract_digest,
        "repositorySnapshotDigest": snapshot_digest(snapshot)?,
        "passed": true,
        "receiptDigest": receipt_digest,
        "captureMode": serde_json::to_value(&capture_mode).expect("capture mode serializes"),
        "createdAt": now(),
    });
    if let Some(receipt) = stored_receipt {
        evidence["receipt"] = receipt;
    }
    if let Some(host) = super::super::verification_admission::verification_admission_host()
        && let Some(attempt) = attempt
        && capture_mode == VerificationCaptureMode::FullCapture
        && super::super::effective_resource_context(&root, work_item_id, &contract)?.is_some_and(
            |context| context.provider == cockpit_protocol::gitlab_finalization::PROVIDER,
        )
    {
        let signed_attempt = super::super::verification_admission::load_recorded_attempt(
            &root,
            work_item_id,
            attempt,
        )?;
        let attempt_id =
            super::super::verification_admission::exact_attempt(&root, &evidence, &signed_attempt)?;
        if prior_evidence_present
            && read_json(&evidence_path)?["verificationAdmission"]["binding"]["attemptId"].as_str()
                == Some(attempt_id.as_str())
        {
            return Err(ObserverError::State {
                path: evidence_path,
                message: "verification admission attempt already recorded; existing evidence can be rechecked".into(),
            });
        }
        super::super::verification_admission::attest(
            &root,
            host.as_ref(),
            &mut evidence,
            attempt_id,
            caller,
            &snapshot.changed_paths,
        )?;
    }
    if let Some(policy) = retention_policy {
        evidence["retention"] =
            serde_json::to_value(policy).map_err(|error| ObserverError::State {
                path: root.join(".ai/evidence"),
                message: error.to_string(),
            })?;
    }
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let ordinary_evidence = super::super::custom_required_evidence_classes(&contract).is_empty();
    let recoverable = verification_retained_generation_rule::durable_full_capture!(
        current_runtime.is_some(),
        ordinary_evidence,
        capture_mode == VerificationCaptureMode::FullCapture
    );
    #[cfg(test)]
    let recoverable = recoverable && !LEGACY_PUBLICATION_FIXTURE.get();
    let recording = attempt.filter(|_| recoverable).and_then(|attempt| {
        original_verification_recording(&root, work_item_id, &evidence, attempt)
    });
    let mut transaction = VerificationRecordTransaction::capture(
        lifecycle,
        recoverable,
        recording,
        resumed_generation.is_some(),
        &[
            evidence_path.clone(),
            summary_path.clone(),
            outcome_path.clone(),
            report_path.clone(),
            markdown_path.clone(),
            events_path,
        ],
    )?;
    let mut stable_repeat = false;
    let mut exact_replay = false;
    if let Some(runtime) = current_runtime
        && resumed_generation.is_none()
        && ordinary_evidence
        && capture_mode == VerificationCaptureMode::FullCapture
        && evidence.get("retention").is_none()
        && summary["state"].as_str() == Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
        && !recovery_retry_pending
        && !contract_amendment_pending
        && let Some(bytes) = transaction.original(&evidence_path)
        && super::super::verification_evidence_state_from_bytes(
            &root,
            &contract,
            snapshot,
            false,
            Some(runtime),
            bytes,
        )? == EvidenceState::Complete
        && let Ok(mut previous) = serde_json::from_slice::<serde_json::Value>(bytes)
        && previous["captureMode"] == evidence["captureMode"]
        && previous.get("retention").is_none()
    {
        stable_repeat = true;
        let issued_at = previous["createdAt"].take();
        previous["createdAt"] = evidence["createdAt"].clone();
        if previous == evidence {
            evidence["createdAt"] = issued_at;
            exact_replay = true;
        }
    }
    use super::finish::{
        exact_finish_string, exact_rebind_projection, reconciliation_publishes_projection,
        verification_reconciles_projection,
    };
    let rebind_reconciled_projection = exact_rebind_projection!(
        prior_evidence_present,
        exact_replay,
        recovery_retry_pending,
        contract_amendment_pending,
        summary["state"].as_str(),
        summary["verificationRecoveryReconciled"].as_str()
    );
    if rebind_reconciled_projection {
        let parsed = |path: &Path| {
            super::super::parse_governance_json(path, transaction.original(path)?).ok()
        };
        let replaceable = (|| {
            Some(super::finish::exact_reconciled_projection(
                (&expected_repository_id, work_item_id),
                &summary,
                &parsed(&evidence_path)?,
                &parsed(&outcome_path)?,
                (
                    transaction.original(&report_path)?,
                    transaction.original(&markdown_path)?,
                ),
            ))
        })();
        if replaceable != Some(true) {
            let message = if [&outcome_path, &report_path, &markdown_path]
                .into_iter()
                .all(|path| transaction.original(path).is_none())
            {
                "verification_recovery_projection_preserved: the old recovery binding claims an Outcome projection, but no bound projection was found. Preserve the exact Work Item. Restore only independently verified originals or ask an authorized person to retire the active Work Item. Repeated verification cannot restore the missing binding. Unrelated Work Items can continue."
            } else {
                "verification_recovery_projection_preserved: the prior verification, Outcome and reports must match before renewal; restore the exact matching artifacts or use authorized retirement"
            };
            return Err(ObserverError::State {
                path: outcome_path,
                message: message.into(),
            });
        }
        stable_repeat = false;
    }
    let defer_publication = stable_repeat || (!prior_evidence_present && ordinary_evidence);
    let result = (|| -> Result<serde_json::Value, ObserverError> {
        if !defer_publication {
            transaction.publish_evidence(&evidence_path, &evidence)?;
        }

        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let contract = read_contract(&contract_path)?;
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let refreshed_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        let raw_decision = super::super::governance_decision_with_verification_source(
            &root,
            &contract,
            &refreshed_snapshot,
            current_runtime,
            None,
            super::super::VerificationEvidenceSource::Candidate(&evidence),
        )?;
        let decision =
            apply_preflight_review_evidence(&root, &contract, raw_decision.clone(), false)?;
        let has_projection = [&outcome_path, &report_path, &markdown_path]
            .into_iter()
            .any(|path| transaction.original(path).is_some());
        let request_reconciliation = verification_reconciles_projection!(
            typed,
            recovery_retry_pending,
            contract_amendment_pending,
            rebind_reconciled_projection,
            prior_evidence_present,
            decision.state,
            has_projection
        );
        let outcome_present = transaction.original(&outcome_path).is_some();
        if request_reconciliation && !outcome_present && has_projection {
            return Err(ObserverError::State {
                path: outcome_path.clone(),
                message: "verification_recovery_projection_preserved: reports exist without their bound Outcome; restore the exact matching artifacts or use authorized retirement".into(),
            });
        }
        let reconcile_blocked_outcome = reconciliation_publishes_projection!(
            typed,
            request_reconciliation,
            transaction.original(&outcome_path)
        );
        let mut summary: serde_json::Value = read_json(&summary_path)?;
        project_verification_summary(
            &mut summary,
            VerificationSummaryProjection {
                contract: &contract,
                observed_repository_id: &expected_repository_id,
                validated_work_item_id: work_item_id,
                contract_path: &contract_path,
                summary_path: &summary_path,
                evidence_path: &evidence_path,
                current_contract_digest: &contract_digest(&contract_path)?,
                input_snapshot_digest: &snapshot_digest(snapshot)?,
                refreshed_snapshot_digest: &snapshot_digest(&refreshed_snapshot)?,
                changed_paths: &snapshot.changed_paths,
                verified_source_paths: observe_verified_source_paths(
                    &git,
                    &contract,
                    snapshot,
                    refreshed_snapshot.head.as_deref(),
                ),
                receipt,
                evidence: &evidence,
                raw_decision: &raw_decision,
                decision: &decision,
                runtime_version,
                runtime_digest,
                timestamp: &now,
                recovery_retry_pending,
                contract_amendment_pending,
                reconcile_blocked_outcome,
                prior_evidence_present,
                same_version_runtime_transition,
                checkpointed_source_transition,
            },
        )?;
        #[cfg(test)]
        if let Some(inspect) = BEFORE_VERIFICATION_PUBLICATION.take() {
            inspect(&evidence_path, &decision);
        }
        #[cfg(test)]
        publication_test_point(PublicationPoint::Prepared);
        if stable_repeat {
            use super::super::lifecycle_lock_guard::VerificationFile;
            lifecycle.discard_verification_stages()?;
            let encode = |path: &Path, value: &serde_json::Value| {
                serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
                    path: path.into(),
                    message: error.to_string(),
                })
            };
            let summary_bytes = encode(&summary_path, &summary)?;
            let single = if exact_replay {
                Some((VerificationFile::Summary, summary_bytes))
            } else if transaction.original(&summary_path) == Some(summary_bytes.as_slice()) {
                Some((
                    VerificationFile::Evidence,
                    encode(&evidence_path, &evidence)?,
                ))
            } else {
                None
            };
            if let Some((destination, bytes)) = single {
                lifecycle.publish_single_verification_file(destination, &bytes)?;
                #[cfg(test)]
                publication_test_point(PublicationPoint::FileCommitted);
                return Ok(evidence);
            }
        }
        if defer_publication {
            transaction.publish_evidence(&evidence_path, &evidence)?;
        }
        let generation = recoverable.then_some(lifecycle);
        project_verification_json(generation, &summary_path, &summary)?;
        #[cfg(test)]
        if let Some(fault) = LATE_PROJECTION_FAULT.take() {
            fault(&evidence_path, &summary_path)?;
        }
        if summary["state"].as_str() == Some(ActiveWorkItemSummaryState::FinishReady.as_str()) {
            refresh_active_outcome_verification_binding(
                generation,
                &root,
                work_item_id,
                &evidence,
                &snapshot_digest(&refreshed_snapshot)?,
            )?;
        } else if reconcile_blocked_outcome {
            refresh_active_outcome_after_recovery_verification(
                recoverable,
                lifecycle,
                &root,
                work_item_id,
                current_runtime,
                &refreshed_snapshot,
                &snapshot_digest(&refreshed_snapshot)?,
            )?;
        }
        #[cfg(test)]
        publication_test_point(PublicationPoint::Projected);
        transaction.commit()?;
        #[cfg(test)]
        publication_test_point(PublicationPoint::Committed);
        Ok(evidence)
    })();
    match result {
        Ok(evidence) => Ok(evidence),
        Err(error) => match transaction.rollback() {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(ObserverError::State {
                path: root.join(".ai/evidence"),
                message: format!(
                    "{error}; verification projection rollback failed: {rollback_error}"
                ),
            }),
        },
    }
}

pub(crate) struct SignedHistoricalVerificationObservation<'a> {
    pub(crate) snapshot: &'a RepositorySnapshot,
    pub(crate) observed_changed_paths: &'a [String],
}

pub(crate) fn project_signed_historical_first_verification(
    root: &Path,
    contract_path: &Path,
    contract: &Contract,
    observation: SignedHistoricalVerificationObservation<'_>,
    evidence: &serde_json::Value,
    runtime: &RuntimeContext,
    summary: &mut serde_json::Value,
) -> Result<(), ObserverError> {
    let SignedHistoricalVerificationObservation {
        snapshot,
        observed_changed_paths,
    } = observation;
    let id = &contract.work_item_id;
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let invalid = |message: &str| ObserverError::State {
        path: summary_path.clone(),
        message: message.into(),
    };
    let digest = contract_digest(contract_path)?;
    let snapshot_digest = snapshot_digest(snapshot)?;
    let receipt = &evidence["receipt"];
    if summary["state"].as_str() != Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
        || summary["checkpointCount"] != 1
        || !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
        || summary["recoveryRetryPending"] == true
        || !summary["verificationInvalidatedByContractAmendment"].is_null()
        || !summary["taskOutcomeProjectionPolicy"].is_null()
        || !summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null()
        || summary["checkpointContractDigest"] != digest.to_string()
        || summary["checkpointRepositorySnapshotDigest"] != snapshot_digest.to_string()
        || evidence["captureMode"] != "full_capture"
        || evidence.get("retention").is_some()
        || evidence["repositorySnapshotDigest"] != snapshot_digest.to_string()
        || evidence["contractDigest"] != digest.to_string()
        || receipt["nodesPlanned"] != 1
        || receipt["nodesExecuted"] != 1
        || receipt["nodesReused"] != 0
        || bind_typed_verification_receipt(
            receipt,
            id,
            &contract.repository_id,
            &runtime.runtime_version,
            &runtime.runtime_digest,
        )?
        .as_ref()
            != Some(receipt)
    {
        return Err(invalid(
            "signed historical verification is not the supported first verification of the exact checkpoint",
        ));
    }
    let timestamp = evidence["createdAt"]
        .as_str()
        .filter(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        .ok_or_else(|| invalid("signed historical verification timestamp is unavailable"))?;
    let raw = super::super::governance_decision_with_verification_source(
        root,
        contract,
        snapshot,
        Some(runtime),
        None,
        super::super::VerificationEvidenceSource::Candidate(evidence),
    )?;
    let decision = apply_preflight_review_evidence(root, contract, raw.clone(), false)?;
    if decision.state != DecisionState::Green {
        return Err(invalid(
            "signed historical verification did not admit a green first projection",
        ));
    }
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|_| invalid("signed historical verification source is unavailable"))?;
    let verified_source_paths =
        observe_verified_source_paths(&git, contract, snapshot, snapshot.head.as_deref())
            .ok_or_else(|| invalid("signed historical verification source delta is unavailable"))?;
    project_verification_summary(
        summary,
        VerificationSummaryProjection {
            contract,
            observed_repository_id: &contract.repository_id,
            validated_work_item_id: id,
            contract_path,
            summary_path: &summary_path,
            evidence_path: &root.join(format!(".ai/evidence/{id}.verification.json")),
            current_contract_digest: &digest,
            input_snapshot_digest: &snapshot_digest,
            refreshed_snapshot_digest: &snapshot_digest,
            changed_paths: observed_changed_paths,
            verified_source_paths: Some(verified_source_paths),
            receipt,
            evidence,
            raw_decision: &raw,
            decision: &decision,
            runtime_version: &runtime.runtime_version,
            runtime_digest: &runtime.runtime_digest,
            timestamp: &|| timestamp.to_owned(),
            recovery_retry_pending: false,
            contract_amendment_pending: false,
            reconcile_blocked_outcome: true,
            prior_evidence_present: false,
            same_version_runtime_transition: false,
            checkpointed_source_transition: false,
        },
    )
}

fn observe_verified_source_paths(
    git: &cockpit_git::GitRepository,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
    refreshed_head: Option<&str>,
) -> Option<Vec<String>> {
    snapshot.head.as_deref().and_then(|head| {
        if refreshed_head != Some(head)
            || !git
                .is_ancestor_bounded(&contract.base_revision, head, 1024)
                .ok()?
        {
            return None;
        }
        let comparison = git
            .source_snapshot_against_bounded(&contract.base_revision, 4 * 1024 * 1024)
            .ok()?;
        if comparison.head.as_deref() != Some(head) {
            return None;
        }
        let paths = comparison
            .changed_paths
            .iter()
            .map(String::as_str)
            .filter(|path| {
                !path.is_empty()
                    && *path != ".ai"
                    && !path.starts_with(".ai/")
                    && !path.chars().any(char::is_control)
            })
            .collect::<std::collections::BTreeSet<_>>();
        Some(paths.into_iter().map(str::to_owned).collect::<Vec<_>>())
    })
}

struct VerificationSummaryProjection<'a> {
    pub contract: &'a Contract,
    pub observed_repository_id: &'a str,
    pub validated_work_item_id: &'a str,
    pub contract_path: &'a Path,
    pub summary_path: &'a Path,
    pub evidence_path: &'a Path,
    pub current_contract_digest: &'a Digest,
    pub input_snapshot_digest: &'a Digest,
    pub refreshed_snapshot_digest: &'a Digest,
    pub changed_paths: &'a [String],
    pub verified_source_paths: Option<Vec<String>>,
    pub receipt: &'a serde_json::Value,
    pub evidence: &'a serde_json::Value,
    pub raw_decision: &'a GovernanceDecision,
    pub decision: &'a GovernanceDecision,
    pub runtime_version: &'a str,
    pub runtime_digest: &'a Digest,
    pub timestamp: &'a dyn Fn() -> String,
    pub recovery_retry_pending: bool,
    pub contract_amendment_pending: bool,
    pub reconcile_blocked_outcome: bool,
    pub prior_evidence_present: bool,
    pub same_version_runtime_transition: bool,
    pub checkpointed_source_transition: bool,
}

fn project_verification_summary(
    summary: &mut serde_json::Value,
    input: VerificationSummaryProjection<'_>,
) -> Result<(), ObserverError> {
    let VerificationSummaryProjection {
        contract,
        observed_repository_id,
        validated_work_item_id,
        contract_path,
        summary_path,
        evidence_path,
        current_contract_digest,
        input_snapshot_digest,
        refreshed_snapshot_digest,
        changed_paths,
        verified_source_paths,
        receipt,
        evidence,
        raw_decision,
        decision,
        runtime_version,
        runtime_digest,
        timestamp,
        recovery_retry_pending,
        contract_amendment_pending,
        reconcile_blocked_outcome,
        prior_evidence_present,
        same_version_runtime_transition,
        checkpointed_source_transition,
    } = input;
    let decision_value =
        serde_json::to_value(raw_decision).map_err(|error| ObserverError::State {
            path: contract_path.to_path_buf(),
            message: error.to_string(),
        })?;
    summary["changedPaths"] = serde_json::json!(changed_paths);
    if let Some(observed) = verified_source_paths {
        summary["verifiedSourceChangedPaths"] = serde_json::json!(observed);
    } else {
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("verifiedSourceChangedPaths");
    }
    summary
        .as_object_mut()
        .expect("Work Item Summary is an object")
        .remove("verificationInvalidatedByContractAmendment");
    let verification_entries = summary
        .as_object_mut()
        .expect("Work Item Summary is an object")
        .entry("verification")
        .or_insert_with(|| serde_json::json!([]));
    let verification_entries =
        verification_entries
            .as_array_mut()
            .ok_or_else(|| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: "Summary.verification must be an array".into(),
            })?;
    if let Some(results) = receipt.get("results").and_then(serde_json::Value::as_array) {
        for result in results {
            let Some(node_id) = result.get("nodeId").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let value = serde_json::json!({
                "check": node_id,
                "result": if result.get("passed") == Some(&serde_json::Value::Bool(true)) {
                    "passed"
                } else {
                    "failed"
                },
            });
            verification_entries.retain(|item| {
                item.get("check").and_then(serde_json::Value::as_str) != Some(node_id)
            });
            verification_entries.push(value);
        }
    }
    summary["preflightState"] = decision_state_name(decision.state.clone()).into();
    summary["preflightDecisionDigest"] = cockpit_protocol::digest_json(&decision_value)
        .map_err(|error| ObserverError::State {
            path: contract_path.to_path_buf(),
            message: error.to_string(),
        })?
        .to_string()
        .into();
    summary["preflightRepositorySnapshotDigest"] = refreshed_snapshot_digest.to_string().into();
    summary["preflightContractDigest"] = current_contract_digest.to_string().into();
    if recovery_retry_pending {
        let decision_path = summary["recoveryRetryDecisionPath"]
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: "pending retry is missing its exact decision path".into(),
            })?;
        let decision_digest = summary["recoveryRetryDecisionDigest"]
            .as_str()
            .filter(|value| valid_sha256_digest(value))
            .ok_or_else(|| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: "pending retry is missing its exact decision digest".into(),
            })?;
        let verification_evidence_digest =
            cockpit_protocol::digest_json(evidence).map_err(|error| ObserverError::State {
                path: evidence_path.to_path_buf(),
                message: error.to_string(),
            })?;
        summary["recoveryRetryConsumed"] = serde_json::json!({
            "schemaVersion": 2,
            "decisionPath": decision_path,
            "decisionDigest": decision_digest,
            "contractDigest": current_contract_digest.to_string(),
            "verificationEvidenceDigest": verification_evidence_digest.to_string(),
            "repositorySnapshotDigest": evidence["repositorySnapshotDigest"],
            "runtimeVersion": evidence["runtimeVersion"],
            "runtimeDigest": evidence["runtimeDigest"],
            "consumedAt": timestamp(),
        });
    }
    if recovery_retry_pending || reconcile_blocked_outcome {
        let summary_object = summary
            .as_object_mut()
            .expect("Work Item Summary is an object");
        summary_object.remove("recoveryRetryCommit");
        summary_object.remove("recoveryRetryPending");
        summary_object.remove("recoveryRetryDecisionPath");
        summary_object.remove("recoveryRetryDecisionDigest");
        summary_object.remove("recoveryRetryContractDigest");
    }
    if reconcile_blocked_outcome {
        summary["verificationRecoveryReconciled"] = cockpit_protocol::digest_json(evidence)
            .map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: error.to_string(),
            })?
            .to_string()
            .into();
    }
    summary["checkpointContractDigest"] = current_contract_digest.to_string().into();
    summary["checkpointRepositorySnapshotDigest"] = refreshed_snapshot_digest.to_string().into();
    let mut projection_policy = super::super::new_task_outcome_projection_policy(
        observed_repository_id,
        validated_work_item_id,
        current_contract_digest.clone(),
        input_snapshot_digest.clone(),
        runtime_version,
        runtime_digest.clone(),
    );
    projection_policy.schema_version = super::super::task_outcome_policy_version(contract);
    if let Some(existing) = summary.get("taskOutcomeProjectionPolicy") {
        let existing: cockpit_protocol::TaskOutcomeProjectionPolicy =
            serde_json::from_value(existing.clone()).map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!("existing Task Outcome projection policy is invalid: {error}"),
            })?;
        super::super::require_outcome_usage_policy(&existing, contract, summary_path)?;
        if existing != projection_policy {
            let source_or_contract_changed = existing.source_snapshot_digest
                != projection_policy.source_snapshot_digest
                || existing.contract_digest != projection_policy.contract_digest;
            if source_or_contract_changed
                && summary["state"].as_str()
                    == Some(ActiveWorkItemSummaryState::FinishReady.as_str())
                && prior_evidence_present
                && !recovery_retry_pending
                && !contract_amendment_pending
            {
                return Err(ObserverError::State {
                        path: summary_path.to_path_buf(),
                        message: "source or Contract change after finish requires the native retry, current preflight, replacement verification, and explicit finish lifecycle".into(),
                    });
            }
            if !recovery_retry_pending
                && !contract_amendment_pending
                && !same_version_runtime_transition
                && !checkpointed_source_transition
            {
                return Err(ObserverError::State {
                        path: summary_path.to_path_buf(),
                        message: "Task Outcome projection policy changed outside the native retry or Contract-amendment path".into(),
                    });
            }
        }
    }
    summary["taskOutcomeProjectionPolicy"] =
        serde_json::to_value(&projection_policy).map_err(|error| ObserverError::State {
            path: summary_path.to_path_buf(),
            message: error.to_string(),
        })?;
    if reconcile_blocked_outcome && let Some(facts) = summary["lifecycleFacts"].as_object_mut() {
        facts.remove("taskOutcomeProjectionFinishBinding");
    }
    summary["preflightAt"] = timestamp().into();
    Ok(())
}

fn refresh_active_outcome_verification_binding(
    generation: Option<&super::super::LifecycleLockGuard>,
    root: &Path,
    work_item_id: &str,
    evidence: &serde_json::Value,
    current_snapshot_digest: &Digest,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path)?;
    let policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(summary["taskOutcomeProjectionPolicy"].clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "finish-ready verification refresh requires a valid Task Outcome projection policy: {error}"
                ),
            }
        })?;
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if !is_regular_non_symlink(&outcome_path)? {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "finish-ready verification retry requires a regular Outcome".into(),
        });
    }
    let mut outcome = read_json(&outcome_path)?;
    if outcome["state"] != serde_json::json!("finish_ready")
        || outcome["verification"]["status"] != serde_json::json!("verified")
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "finish-ready verification retry requires a verified Outcome".into(),
        });
    }
    let finish_binding_value = &summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"];
    if finish_binding_value.is_null() {
        return Err(ObserverError::State {
            path: summary_path,
            message: "finish-ready verification refresh cannot synthesize a missing finish binding; use the native retry and explicit finish lifecycle".into(),
        });
    }
    let finish_binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding =
        serde_json::from_value(finish_binding_value.clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "finish-ready verification refresh has an invalid finish binding: {error}"
                ),
            }
        })?;
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    if policy_digest != finish_binding.projection_policy_digest
        || policy.source_snapshot_digest != *current_snapshot_digest
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "a source-changing retry cannot refresh a frozen finish projection; use the native retry/re-finish lifecycle so the predecessor remains preserved".into(),
        });
    }
    outcome["evidenceDigest"] = cockpit_protocol::digest_json(evidence)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?
        .to_string()
        .into();

    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    if is_regular_non_symlink(&report_path)? {
        let report: TaskOutcomeReport =
            serde_json::from_value(read_json(&report_path)?).map_err(|error| {
                ObserverError::State {
                    path: report_path.clone(),
                    message: format!("invalid active Task Outcome report: {error}"),
                }
            })?;
        if report.work_item_id != work_item_id
            || report.bindings.repository_snapshot_digest.as_ref()
                != Some(&policy.source_snapshot_digest)
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "frozen Task Outcome report identity or source snapshot differs from its projection policy".into(),
            });
        }
        let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
        let report_bytes = super::super::read_governance_bytes(&report_path).map_err(|source| {
            ObserverError::Read {
                path: report_path.clone(),
                source,
            }
        })?;
        let markdown_bytes =
            super::super::read_governance_bytes(&markdown_path).map_err(|source| {
                ObserverError::Read {
                    path: markdown_path.clone(),
                    source,
                }
            })?;
        if Digest::sha256_bytes(&report_bytes) != finish_binding.task_report_json_digest
            || Digest::sha256_bytes(&markdown_bytes) != finish_binding.task_report_markdown_digest
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "frozen Task Outcome bytes do not match their finish binding".into(),
            });
        }
    }
    project_verification_json(generation, &outcome_path, &outcome)
}

const MAX_RECOVERY_UNKNOWN_ITEMS: usize = 8;
const MAX_RECOVERY_UNKNOWN_ENTRY_BYTES: usize = 96;
pub(super) const MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES: usize = 1024;
pub(super) const MAX_RECOVERY_PROJECTION_MESSAGE_BYTES: usize = 2048;
pub(super) const MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES: usize = 1024;

pub(super) fn truncate_diagnostic_text(mut value: String, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value;
    }
    let ellipsis = "…";
    let mut end = max_bytes.saturating_sub(ellipsis.len());
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value.truncate(end);
    value.push_str(ellipsis);
    value
}

pub(super) fn bounded_recovery_unknowns(unknowns: &[String]) -> String {
    let rendered = unknowns
        .iter()
        .take(MAX_RECOVERY_UNKNOWN_ITEMS)
        .map(|unknown| {
            truncate_diagnostic_text(format!("{unknown:?}"), MAX_RECOVERY_UNKNOWN_ENTRY_BYTES)
        })
        .collect::<Vec<_>>();
    let omitted = unknowns.len().saturating_sub(rendered.len());
    let suffix = if omitted == 0 {
        String::new()
    } else {
        format!(" (+{omitted} omitted)")
    };
    truncate_diagnostic_text(
        format!("[{}]{suffix}", rendered.join(", ")),
        MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES,
    )
}

pub(super) fn bounded_recovery_projection_message(message: String) -> String {
    truncate_diagnostic_text(message, MAX_RECOVERY_PROJECTION_MESSAGE_BYTES)
}

pub(super) fn recovery_projection_rejection(
    evidence_path: PathBuf,
    outcome: &OutcomeV2,
    evidence: &serde_json::Value,
    snapshot_digest: &Digest,
) -> Option<ObserverError> {
    if outcome.state == OutcomeState::Verified
        && outcome.decision_state == Some(DecisionState::Green)
    {
        return None;
    }

    let bounded_unknowns = bounded_recovery_unknowns(&outcome.unknowns);
    let bounded_evidence_field = |name: &str| {
        evidence[name]
            .as_str()
            .filter(|value| value.len() <= 128)
            .unwrap_or("<missing-or-invalid>")
    };
    Some(ObserverError::State {
        path: evidence_path,
        message: bounded_recovery_projection_message(format!(
            "fresh recovery verification did not produce a green Outcome projection (state={:?}, decision_state={:?}, unknowns={}, current_snapshot={}, evidence_snapshot={}, evidence_contract={}, evidence_runtime={})",
            outcome.state,
            outcome.decision_state,
            bounded_unknowns,
            snapshot_digest,
            bounded_evidence_field("repositorySnapshotDigest"),
            bounded_evidence_field("contractDigest"),
            bounded_evidence_field("runtimeDigest"),
        )),
    })
}

pub(super) fn refresh_active_outcome_after_recovery_verification(
    recoverable: bool,
    guard: &super::super::LifecycleLockGuard,
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot: &RepositorySnapshot,
    snapshot_digest: &Digest,
) -> Result<(), ObserverError> {
    guard.require_subject(root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if !is_regular_non_symlink(&outcome_path)? {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "recovery verification requires a regular active Outcome".into(),
        });
    }
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence = read_json(&evidence_path)?;
    let outcome = super::super::outcome_v2_in_view(
        root,
        work_item_id,
        current_runtime,
        Some((snapshot, snapshot_digest)),
    )?;
    if let Some(error) =
        recovery_projection_rejection(evidence_path.clone(), &outcome, &evidence, snapshot_digest)
    {
        return Err(error);
    }
    let task_report = outcome
        .task_outcome_report
        .as_ref()
        .ok_or_else(|| ObserverError::State {
            path: outcome_path.clone(),
            message: "green recovery Outcome is missing its task report".into(),
        })?;
    let (task_report_digest, task_report_markdown_digest) =
        super::super::write_task_outcome_artifacts_with(
            root,
            work_item_id,
            task_report,
            true,
            recoverable.then_some(guard),
        )?;
    let mut value = serde_json::to_value(outcome).map_err(|error| ObserverError::State {
        path: outcome_path.clone(),
        message: error.to_string(),
    })?;
    value["protocolVersion"] = serde_json::json!(1);
    value["workItemId"] = serde_json::json!(work_item_id);
    value["state"] = serde_json::json!("checkpointed");
    value["verification"] = serde_json::json!({
        "status": "verified",
        "required": true,
        "evidencePath": format!(".ai/evidence/{work_item_id}.verification.json"),
    });
    value["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|error| ObserverError::State {
            path: evidence_path,
            message: error.to_string(),
        })?
        .to_string()
        .into();
    value["taskReportDigest"] = task_report_digest.to_string().into();
    value["taskReportMarkdownDigest"] = task_report_markdown_digest.to_string().into();
    project_verification_json(recoverable.then_some(guard), &outcome_path, &value)
}

pub(super) fn bind_typed_verification_receipt(
    receipt: &serde_json::Value,
    work_item_id: &str,
    repository_id: &str,
    runtime_version: &str,
    runtime_digest: &Digest,
) -> Result<Option<serde_json::Value>, ObserverError> {
    let Some(object) = receipt.as_object() else {
        return Ok(None);
    };
    if object.get("passed") != Some(&serde_json::Value::Bool(true)) {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/evidence"),
            message: "failed verification cannot be recorded as completion evidence".into(),
        });
    }
    let mut bound = receipt.clone();
    let Some(bound_object) = bound.as_object_mut() else {
        return Ok(None);
    };
    bound_object.remove("runtimeVersion");
    bound_object.remove("runtimeDigest");
    for (key, expected) in [
        ("workItemId", serde_json::Value::String(work_item_id.into())),
        (
            "repositoryId",
            serde_json::Value::String(repository_id.into()),
        ),
        (
            "runtimeVersion",
            serde_json::Value::String(runtime_version.into()),
        ),
        (
            "runtimeDigest",
            serde_json::Value::String(runtime_digest.to_string()),
        ),
    ] {
        if let Some(existing) = bound_object.get(key)
            && existing != &expected
        {
            return Err(ObserverError::State {
                path: PathBuf::from(".ai/evidence"),
                message: format!("verification receipt {key} does not match its binding"),
            });
        }
        bound_object.insert(key.into(), expected);
    }
    let typed: cockpit_verification::VerificationReceipt =
        match serde_json::from_value(bound.clone()) {
            Ok(value) => value,
            Err(_) => return Ok(None),
        };
    if !typed.passed
        || typed.work_item_id.as_deref() != Some(work_item_id)
        || typed.repository_id.as_deref() != Some(repository_id)
        || typed.runtime_version.as_deref() != Some(runtime_version)
        || typed.runtime_digest.as_deref() != Some(runtime_digest.to_string().as_str())
    {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/evidence"),
            message: "typed verification receipt has missing or mismatched identity".into(),
        });
    }
    Ok(Some(bound))
}

fn redact_verification_receipt(receipt: &serde_json::Value) -> serde_json::Value {
    match receipt {
        serde_json::Value::Object(map) => {
            let mut redacted = serde_json::Map::new();
            for (key, value) in map {
                let lowered = key.to_ascii_lowercase();
                if matches!(lowered.as_str(), "output" | "stdout" | "stderr" | "command")
                    || lowered.contains("log")
                {
                    redacted.insert(key.clone(), serde_json::Value::String("[redacted]".into()));
                } else {
                    redacted.insert(key.clone(), redact_verification_receipt(value));
                }
            }
            serde_json::Value::Object(redacted)
        }
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.iter().map(redact_verification_receipt).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
#[path = "verification_retained_generation_tests.rs"]
mod verification_retained_generation_tests;
