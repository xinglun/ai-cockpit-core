use super::*;

#[derive(Clone)]
pub struct ArchivedVerificationRunPermit {
    root: PathBuf,
    work_item_id: String,
    authorization_binding: Digest,
    source_snapshot: Digest,
    requests: Vec<RepositoryVerificationRequest>,
    declarations: Vec<(
        RepositoryVerificationRequest,
        super::super::RepositoryVerificationPlan,
    )>,
    coverage: cockpit_verification::VerificationCoverageManifest,
}

impl ArchivedVerificationRunPermit {
    pub fn declared_subplan(
        &self,
        request: &RepositoryVerificationRequest,
    ) -> Result<super::super::RepositoryVerificationPlan, ObserverError> {
        self.declarations
            .iter()
            .find(|(declared, _)| declared == request)
            .map(|(_, plan)| plan.clone())
            .ok_or_else(|| {
                archived_verification_recovery_error(
                    &self.root,
                    "requested declaration does not belong to the archived PR plan",
                )
            })
    }

    pub fn matches_inventory(
        &self,
        requests: &[RepositoryVerificationRequest],
        coverage: Option<&cockpit_verification::VerificationCoverageManifest>,
    ) -> bool {
        self.requests == requests && coverage == Some(&self.coverage)
    }

    fn require_current_derivative(
        &self,
        root: &Path,
        work_item_id: &str,
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
        aggregate: &serde_json::Value,
    ) -> Result<(), ObserverError> {
        self.require_current(root, runtime, caller, snapshot)?;
        let invalid = || {
            archived_verification_recovery_error(
                root,
                "archived_verification_result_not_an_exact_native_derivative; inspect the current observations without rerunning them",
            )
        };
        if self.work_item_id != work_item_id
            || aggregate["passed"] != true
            || aggregate["planReceipt"]["coverageManifest"] != serde_json::json!(self.coverage)
            || aggregate["planReceipt"]["repositorySnapshotDigest"] != self.source_snapshot.as_str()
        {
            return Err(invalid());
        }
        let mut results = Vec::with_capacity(self.requests.len());
        let mut executions = Vec::with_capacity(self.requests.len());
        let mut processes = 0;
        for request in &self.requests {
            let prepared =
                super::super::prepare_repository_verification_command(root, request, snapshot)?;
            let command_digest = prepared.command.command_digest();
            let node = self.node_checkpoint(root, request, snapshot, runtime, command_digest)?;
            let receipt = node.recorded_result()?.ok_or_else(invalid)?;
            if !receipt.passed {
                return Err(invalid());
            }
            processes += receipt.processes_spawned;
            results.extend(receipt.results);
            executions.extend(receipt.execution_records);
        }
        results.sort_by(|left, right| left.node_id.cmp(&right.node_id));
        executions.sort_by(|left, right| left.node_id.cmp(&right.node_id));
        let reported_processes = aggregate["processesSpawned"]
            .as_u64()
            .and_then(|count| usize::try_from(count).ok());
        use archived_derivative_rule::exact_archived_derivative;
        if !exact_archived_derivative!(
            &aggregate["results"] => &serde_json::json!(results),
            &aggregate["executionRecords"] => &serde_json::json!(executions),
            reported_processes => processes
        ) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) fn require_current(
        &self,
        root: &Path,
        runtime: &RuntimeContext,
        caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
        snapshot: &RepositorySnapshot,
    ) -> Result<(), ObserverError> {
        let binding = super::super::task_authorization::current_archived_execution_binding(
            root,
            &self.work_item_id,
            runtime,
            caller,
        )?;
        if self.root != root
            || binding != self.authorization_binding
            || snapshot_digest(snapshot)? != self.source_snapshot
        {
            return Err(archived_verification_recovery_error(
                root,
                "archived_verification_scope_changed; inspect the same archived Work Item before taking another action",
            ));
        }
        Ok(())
    }

    pub(crate) fn node_checkpoint(
        &self,
        root: &Path,
        request: &RepositoryVerificationRequest,
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        command_digest: String,
    ) -> Result<ArchivedVerificationNode, ObserverError> {
        if self.root != root
            || !self.requests.contains(request)
            || snapshot_digest(snapshot)? != self.source_snapshot
            || !valid_sha256_digest(&command_digest)
        {
            return Err(archived_verification_recovery_error(
                root,
                "node is outside the exact archived verification run",
            ));
        }
        let node_key = cockpit_protocol::digest_json(&(
            "ai-cockpit:archived-node:v1",
            &self.authorization_binding,
            &request.node_id,
        ))
        .map_err(|error| archived_verification_recovery_error(root, error.to_string()))?;
        let checkpoint = VerificationExecutionCheckpoint::open(
            root,
            serde_json::json!({
                "schemaVersion":1, "kind":"archived_verification_node_checkpoint",
                "workItemId":self.work_item_id, "repositoryId":repository_id(root),
                "authorizationBinding":self.authorization_binding, "repositorySnapshotDigest":self.source_snapshot,
                "runtimeDigest":runtime.runtime_digest, "nodeId":request.node_id, "commandDigest":command_digest,
            }),
        )?;
        Ok(ArchivedVerificationNode {
            checkpoint,
            node_key,
        })
    }
}

pub fn prepare_protected_archived_verification_run(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    snapshot: &RepositorySnapshot,
) -> Result<Option<ArchivedVerificationRunPermit>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = root.canonicalize().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if !super::super::task_authorization::archived_recovery_governance_required(
        &root,
        work_item_id,
        cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification,
    )? {
        return Ok(None);
    }
    let source_snapshot = snapshot_digest(snapshot)?;
    let authorization_binding = {
        let guard = acquire_lifecycle_lock(&root, work_item_id)?;
        guard.require_subject(&root, work_item_id)?;
        super::super::task_authorization::current_archived_execution_binding(
            &root,
            work_item_id,
            runtime,
            caller,
        )?
    };
    require_archived_verification_recovery_preconditions(&root, work_item_id, snapshot, runtime)?;
    let declared = super::super::resolve_declared_verification_commands(&root, work_item_id, true)?;
    let route = super::super::resolve_archived_verification_route(
        &root,
        work_item_id,
        super::super::VerificationStage::PullRequest,
        "local",
        snapshot,
    )?;
    let digest = runtime.runtime_digest.to_string();
    let schedule = super::super::LocalVerificationRequestSchedule {
        stage: Some(super::super::VerificationStage::PullRequest),
        runtime_digest: &digest,
        base_commit: route.base_revision.as_deref(),
        workers: 1,
        work_item_id: Some(work_item_id),
        timeout_seconds: None,
        policy: &super::super::RepositoryVerificationPolicy::NeverReuse,
    };
    let mut requests = Vec::new();
    let mut declarations = Vec::new();
    let mut coverage = None;
    let mut ids = BTreeSet::new();
    for (index, command) in declared.commands.into_iter().enumerate() {
        let request = super::super::schedule_local_verification_request(command, index, schedule);
        let plan = super::super::plan_repository_verification(&root, &request)?;
        declarations.push((request, plan.clone()));
        if let Some(manifest) = plan.coverage_manifest
            && coverage.replace(manifest).is_some()
        {
            return Err(archived_verification_recovery_error(
                &root,
                "archived_verification_execution_held: multiple workspace coverage manifests need a single canonical archive verification plan",
            ));
        }
        for node in plan.requests {
            if !ids.insert(node.node_id.clone()) || ids.len() > 512 {
                return Err(archived_verification_recovery_error(
                    &root,
                    "archived_verification_execution_held: duplicated or oversized archived verification inventory",
                ));
            }
            requests.push(node);
        }
    }
    let coverage = coverage.ok_or_else(|| archived_verification_recovery_error(&root,
        "archived_verification_execution_held: no canonical coverage manifest; preserve the archive and use the declared verification plan"))?;
    Ok(Some(ArchivedVerificationRunPermit {
        root,
        work_item_id: work_item_id.into(),
        authorization_binding,
        source_snapshot,
        requests,
        declarations,
        coverage,
    }))
}

pub(crate) struct ArchivedVerificationNode {
    checkpoint: VerificationExecutionCheckpoint,
    node_key: Digest,
}

impl ArchivedVerificationNode {
    fn record_name(&self, phase: &str) -> String {
        format!(
            "{}.verification-archived-{}-{}.json",
            self.checkpoint.binding["workItemId"]
                .as_str()
                .expect("typed archive WI"),
            phase,
            self.node_key.as_str().trim_start_matches("sha256:")
        )
    }

    fn record(&self, phase: &str) -> Result<Option<serde_json::Value>, ObserverError> {
        self.checkpoint.require_current_destination()?;
        let name = self.record_name(phase);
        let path = self.checkpoint.root.join(".ai/evidence").join(&name);
        match self.checkpoint.evidence.symlink_metadata(&name) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ObserverError::Read { path, source }),
            Ok(_) => (),
        }
        let bytes = super::super::legacy_closeout_source::read_regular_cap_bounded(
            &self.checkpoint.evidence,
            &name,
            &path,
            MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
        )?;
        super::super::reject_duplicate_json_keys(&bytes)
            .map_err(|error| archived_verification_recovery_error(&path, error))?;
        let mut value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| archived_verification_recovery_error(&path, error.to_string()))?;
        let content_digest = value
            .as_object_mut()
            .and_then(|fields| fields.remove("contentDigest"));
        let expected_digest = cockpit_protocol::digest_json(&value)
            .map_err(|error| archived_verification_recovery_error(&path, error.to_string()))?;
        if content_digest != Some(serde_json::json!(expected_digest))
            || value["binding"] != self.checkpoint.binding
            || value["phase"] != phase
            || (phase == "dispatch" && !value["receipt"].is_null())
        {
            return Err(archived_verification_recovery_error(
                &path,
                "archived_verification_observation_conflicts: resolve the prior exact attempt; do not start another process",
            ));
        }
        self.checkpoint.require_current_destination()?;
        Ok(Some(value["receipt"].clone()))
    }

    fn publish(&self, phase: &str, receipt: serde_json::Value) -> Result<(), ObserverError> {
        self.checkpoint.require_current_destination()?;
        let name = self.record_name(phase);
        let path = self.checkpoint.root.join(".ai/evidence").join(&name);
        let mut body =
            serde_json::json!({"binding":self.checkpoint.binding,"phase":phase,"receipt":receipt});
        let content_digest = cockpit_protocol::digest_json(&body)
            .map_err(|error| archived_verification_recovery_error(&path, error.to_string()))?;
        body["contentDigest"] = serde_json::json!(content_digest);
        let bytes = serde_json::to_vec_pretty(&body)
            .map_err(|error| archived_verification_recovery_error(&path, error.to_string()))?;
        if bytes.len() as u64 > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
            return Err(archived_verification_recovery_error(
                &path,
                "archived verification checkpoint exceeds its byte limit",
            ));
        }
        super::super::evidence_store::write_cap_immutable(
            &self.checkpoint.evidence,
            &name,
            &path,
            &bytes,
        )?;
        self.checkpoint.require_current_destination()
    }

    pub(crate) fn claim_dispatch(&self) -> Result<(), ObserverError> {
        if self.record("dispatch")?.is_some() || self.record("completed")?.is_some() {
            return Err(self.unknown());
        }
        self.publish("dispatch", serde_json::Value::Null)
    }

    fn unknown(&self) -> ObserverError {
        archived_verification_recovery_error(
            &self.checkpoint.root,
            "archived_verification_process_unknown: dispatch is already recorded without a validated completion; observe its existing checkpoint, do not rerun; preserve the archive and continue independent work",
        )
    }

    pub(crate) fn recorded_result(
        &self,
    ) -> Result<Option<cockpit_verification::VerificationReceipt>, ObserverError> {
        let dispatch = self.record("dispatch")?;
        match (dispatch, self.record("completed")?) {
            (None, None) => Ok(None),
            (Some(_), Some(value)) => {
                let receipt: cockpit_verification::VerificationReceipt =
                    serde_json::from_value(value).map_err(|error| {
                        archived_verification_recovery_error(
                            &self.checkpoint.root,
                            error.to_string(),
                        )
                    })?;
                if !self.receipt_matches(&receipt) {
                    return Err(self.unknown());
                }
                Ok(Some(receipt))
            }
            _ => Err(self.unknown()),
        }
    }

    fn receipt_matches(&self, receipt: &cockpit_verification::VerificationReceipt) -> bool {
        receipt.results.len() == 1
            && receipt.execution_records.len() == 1
            && receipt.results[0].node_id
                == self.checkpoint.binding["nodeId"]
                    .as_str()
                    .unwrap_or_default()
            && receipt.execution_records[0].node_id == receipt.results[0].node_id
            && receipt.execution_records[0].command_digest
                == self.checkpoint.binding["commandDigest"]
                    .as_str()
                    .unwrap_or_default()
            && receipt.execution_records[0].cleanup_uncertainty.is_none()
            && receipt.execution_records[0].spawned
            && (receipt.execution_records[0].exit_code.is_some()
                ^ receipt.execution_records[0].termination_signal.is_some())
            && receipt.execution_records[0].passed == receipt.results[0].passed
            && !receipt.results[0].reused
            && receipt.processes_spawned == usize::from(receipt.execution_records[0].spawned)
    }

    pub(crate) fn record_result(
        &self,
        receipt: &cockpit_verification::VerificationReceipt,
        snapshot: &RepositorySnapshot,
    ) -> Result<(), ObserverError> {
        if self.record("dispatch")?.is_none() {
            return Err(archived_verification_recovery_error(
                &self.checkpoint.root,
                "archived_verification_start_was_not_observed; no completed result was admitted",
            ));
        }
        if self.checkpoint.binding["repositorySnapshotDigest"]
            != snapshot_digest(snapshot)?.to_string()
        {
            return Err(archived_verification_recovery_error(
                &self.checkpoint.root,
                "archived_verification_source_changed_after_dispatch; earlier activity is uncertain for the new source, do not rerun this dispatch",
            ));
        }
        if !self.receipt_matches(receipt) {
            let observed = receipt.execution_records.first();
            return Err(archived_verification_recovery_error(
                &self.checkpoint.root,
                format!(
                    "archived_verification_completion_unbound: nodes={}, processRecords={}, observedSpawns={}, cleanupKnown={}, descendantsProved={}, commandMatches={}; retained the dispatch; do not rerun",
                    receipt.results.len(),
                    receipt.execution_records.len(),
                    receipt.processes_spawned,
                    observed.is_some_and(|record| record.cleanup_uncertainty.is_none()),
                    observed.is_some_and(|record| !record.unmanaged_descendants_unproved),
                    observed.is_some_and(|record| Some(record.command_digest.as_str())
                        == self.checkpoint.binding["commandDigest"].as_str()),
                ),
            ));
        }
        let receipt = serde_json::to_value(receipt).map_err(|error| {
            archived_verification_recovery_error(&self.checkpoint.root, error.to_string())
        })?;
        self.publish("completed", receipt)
    }
}

pub fn require_protected_archived_verification_start(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = root.canonicalize().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let guard = acquire_lifecycle_lock(&root, work_item_id)?;
    guard.require_subject(&root, work_item_id)?;
    require_protected_archived_verification_start_under_lock(&root, work_item_id, runtime, caller)
}

pub(crate) fn require_protected_archived_verification_start_under_lock(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let active = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    match active.symlink_metadata() {
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(source) => {
            return Err(ObserverError::Read {
                path: active,
                source,
            });
        }
    }
    if !super::super::task_authorization::archived_recovery_governance_required(
        root,
        work_item_id,
        cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification,
    )? {
        return Ok(());
    }
    super::super::task_authorization::require_exact_archived_recovery(
        root,
        work_item_id,
        &archived_verification_recovery_authorization_request(),
        runtime,
        caller,
    )?;
    Err(archived_verification_recovery_error(
        root,
        "archived_verification_execution_held: the durable process observer currently operates on active Work Item summaries. No process was started. Keep the immutable archive; inspect work-item status and continue independent work.",
    ))
}

pub fn record_archived_verification_recovery_with_caller(
    root: &Path,
    work_item_id: &str,
    request: &ArchivedVerificationRecoveryRequest,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    record_archived_verification_recovery_from_run(
        root,
        work_item_id,
        request,
        runtime,
        snapshot,
        caller,
        None,
    )
}

pub fn record_archived_verification_recovery_from_run(
    root: &Path,
    work_item_id: &str,
    request: &ArchivedVerificationRecoveryRequest,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    permit: Option<&ArchivedVerificationRunPermit>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    for (field, value) in [
        ("reason", request.reason.as_str()),
        ("actor", request.actor.as_str()),
        ("authoritySource", request.authority_source.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(archived_verification_recovery_error(
                root.join(".ai/decisions"),
                format!("{field} must not be empty for archived verification recovery"),
            ));
        }
    }
    if request.evidence_refs.is_empty()
        || request
            .evidence_refs
            .iter()
            .any(|value| value.trim().is_empty())
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires non-empty evidence references",
        ));
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    _lifecycle_lock.require_subject(&root, work_item_id)?;
    if let Some(permit) = permit {
        permit.require_current_derivative(
            &root,
            work_item_id,
            snapshot,
            runtime,
            caller,
            &request.verification_receipt,
        )?;
    } else {
        super::super::task_authorization::require_exact_archived_recovery(
            &root,
            work_item_id,
            &cockpit_protocol::ArchivedRecoveryRequest {
                operation: cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification,
                input: serde_json::json!({"mode":"record_validated_result", "request":request}),
            },
            runtime,
            caller,
        )?;
    }
    let archive = root.join(".ai/work-items/archive");
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if fs::symlink_metadata(&active_contract).is_ok() {
        return Err(archived_verification_recovery_error(
            active_contract,
            "archived verification recovery cannot run when an active Contract has the same identity",
        ));
    }
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path)?;
    let context = load_archived_verification_recovery_context(&root, &contract, &summary)?;
    let bound = bind_typed_verification_receipt(
        &request.verification_receipt,
        work_item_id,
        &repository_id(&root).to_string(),
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )?
    .ok_or_else(|| {
        archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires a strict typed verification receipt",
        )
    })?;
    let typed: cockpit_verification::VerificationReceipt = serde_json::from_value(bound.clone())
        .map_err(|error| {
            archived_verification_recovery_error(
                root.join(".ai/decisions"),
                format!("invalid current verification receipt: {error}"),
            )
        })?;
    let plan = typed.plan_receipt.as_ref().ok_or_else(|| {
        archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires a coverage plan receipt",
        )
    })?;
    if plan.repository_snapshot_digest.as_deref()
        != Some(snapshot_digest(snapshot)?.to_string().as_str())
        || plan.coverage_manifest.is_none()
        || !super::super::validate_execution_boundary_receipt(&typed)
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "current verification receipt is not a complete execution-boundary receipt",
        ));
    }
    let verification_receipt_digest = cockpit_protocol::digest_json(&bound).map_err(|error| {
        archived_verification_recovery_error(root.join(".ai/decisions"), error.to_string())
    })?;
    let validation_context = context.clone();
    let value = serde_json::to_value(ArchivedVerificationRecoveryReceipt {
        schema_version: 1,
        decision_id: "archived-verification-recovery".into(),
        decision: "replace".into(),
        work_item_id: work_item_id.into(),
        repository_id: repository_id(&root).to_string(),
        predecessor_archive_manifest_digest: context.archive_manifest_digest,
        predecessor_contract_digest: context.contract_digest.clone(),
        predecessor_summary_digest: context.summary_digest,
        predecessor_outcome_digest: context.outcome_digest,
        predecessor_verification_evidence_digest: context.verification_evidence_digest,
        predecessor_evidence_classes_digest: context.evidence_classes_digest,
        current_contract_digest: context.contract_digest,
        current_repository_snapshot_digest: snapshot_digest(snapshot)?,
        current_source_revision: snapshot.head.clone().ok_or_else(|| {
            archived_verification_recovery_error(
                root.join(".ai/decisions"),
                "archived verification recovery requires a current source revision",
            )
        })?,
        replaced_judgment: "evidence_class_projection".into(),
        affected_evidence: context.affected_evidence.clone(),
        verification_receipt_digest,
        verification_receipt: bound,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        actor: request.actor.clone(),
        authority_source: request.authority_source.clone(),
        reason: request.reason.clone(),
        evidence_refs: request.evidence_refs.clone(),
        policy_refs: request.policy_refs.clone(),
        decided_at: now(),
    })
    .map_err(|error| {
        archived_verification_recovery_error(root.join(".ai/decisions"), error.to_string())
    })?;
    if validate_archived_verification_recovery_candidate(
        &root,
        &contract,
        &summary,
        snapshot,
        Some(runtime),
        &validation_context,
        &value,
    )? != EvidenceState::Complete
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "new archived verification recovery candidate failed self-validation",
        ));
    }
    let candidate_state =
        archived_verification_recovery_state(&root, &contract, &summary, snapshot, Some(runtime))?;
    if candidate_state == EvidenceState::Complete {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "an archived verification recovery is already valid for this source and Runtime",
        ));
    }
    let decisions = root.join(".ai/decisions");
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;
    let canonical_path = decisions.join(format!("{work_item_id}.verification-recovery.json"));
    let destination = if !canonical_path.exists() {
        canonical_path
    } else {
        let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
            archived_verification_recovery_error(decisions.clone(), error.to_string())
        })?;
        decisions.join(format!(
            "{work_item_id}.verification-recovery.{}.json",
            digest.to_string().trim_start_matches("sha256:")
        ))
    };
    atomic_json(&destination, &value)?;
    Ok(value)
}
