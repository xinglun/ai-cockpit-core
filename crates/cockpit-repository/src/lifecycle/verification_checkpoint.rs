use super::*;

pub(super) const VERIFICATION_ATTEMPT_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
type CheckpointPublicationHook = Box<dyn FnOnce(&str)>;
#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_EXECUTION_CHECKPOINT_PUBLISH: std::cell::RefCell<Option<CheckpointPublicationHook>> =
        const { std::cell::RefCell::new(None) };
}

pub struct VerificationRunCheckpoint {
    checkpoint: VerificationExecutionCheckpoint,
    node_ids: BTreeSet<String>,
}

impl VerificationRunCheckpoint {
    pub fn prepare(
        root: &Path,
        requests: &[RepositoryVerificationRequest],
        planned_nodes: &[serde_json::Value],
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
    ) -> Result<Self, ObserverError> {
        let invalid = || ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "verification run checkpoint plan identity mismatch".into(),
        };
        let wi = requests
            .first()
            .and_then(|request| request.work_item_id.as_deref())
            .ok_or_else(invalid)?;
        validate_work_item_id(wi)?;
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root)
            || requests.len() != planned_nodes.len()
        {
            return Err(invalid());
        }
        let source_digest = snapshot_digest(snapshot)?.to_string();
        let repository = repository_id(&root).to_string();
        let runtime_digest = runtime.runtime_digest.to_string();
        let mut node_ids = BTreeSet::new();
        let mut commands = Vec::with_capacity(requests.len());
        for (request, node) in requests.iter().zip(planned_nodes) {
            let binding = &node["identityBinding"];
            let command_digest = binding["commandDigest"]
                .as_str()
                .filter(|value| valid_sha256_digest(value));
            if request.work_item_id.as_deref() != Some(wi)
                || request.runtime_digest != runtime_digest
                || request.node_id.is_empty()
                || !node_ids.insert(request.node_id.clone())
                || node["nodeId"] != request.node_id
                || node["program"] != request.program
                || node["args"] != serde_json::json!(request.args)
                || node["timeoutSeconds"] != effective_verification_timeout_seconds(request)
                || binding["repositoryId"] != repository
                || binding["repositorySnapshotDigest"] != source_digest
                || binding["runtimeDigest"] != runtime_digest
                || command_digest.is_none()
            {
                return Err(invalid());
            }
            commands.push(serde_json::json!({
                "nodeId": request.node_id, "program": request.program, "args": request.args,
                "scope": request.scope, "stage": request.stage, "runner": request.runner,
                "runtimeDigest": request.runtime_digest, "baseCommit": request.base_commit,
                "timeoutSeconds": effective_verification_timeout_seconds(request),
                "commandDigest": command_digest, "plannedNode": node,
            }));
        }
        let contract_path = work_item_artifact_path(&root, wi, "contract.json")?;
        let binding = serde_json::json!({
            "protocolVersion": 1, "schemaVersion": 1, "kind": "verification_run_checkpoint",
            "runId":cockpit_protocol::digest_json(&("ai-cockpit:local-run:v1",wi,std::process::id(),NEXT_ATOMIC_WRITE_ID.fetch_add(1,Ordering::Relaxed),chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos,true))).map_err(|_|invalid())?,
            "workItemId": wi, "repositoryId": repository,
            "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime_digest,
            "contractDigest": contract_digest(&contract_path)?,
            "contractExecutionScopeDigest": contract_execution_scope_digest(&contract_path)?,
            "repositorySnapshotDigest": source_digest,
            "postExecutionIdentityValidated": false, "commands": commands,
        });
        let checkpoint = VerificationExecutionCheckpoint::open(&root, binding)?;
        let mut prepared = checkpoint.binding.clone();
        prepared["state"] = serde_json::json!("run_prepared");
        checkpoint.publish(prepared)?;
        Ok(Self {
            checkpoint,
            node_ids,
        })
    }

    pub fn local_run_identity(&self) -> LocalVerificationRunIdentity {
        LocalVerificationRunIdentity {
            root: self.checkpoint.root.clone(),
            run_id: self.checkpoint.binding["runId"]
                .as_str()
                .expect("native run identity")
                .into(),
        }
    }

    pub fn persist_local_run_attempt(
        &self,
        requests: &[RepositoryVerificationRequest],
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        write: LocalRunAttemptWrite<'_>,
    ) -> Result<serde_json::Value, ObserverError> {
        persist_verification_attempt_internal(
            &self.checkpoint.root,
            self.checkpoint.binding["workItemId"]
                .as_str()
                .expect("typed WI"),
            requests,
            snapshot,
            runtime,
            write.state,
            write.diagnostic,
            write.receipt,
            write.supersedes,
            Some(
                self.checkpoint.binding["runId"]
                    .as_str()
                    .expect("native run identity"),
            ),
        )
    }

    pub fn record_local_run_completion(
        &self,
        parent_summary: &serde_json::Value,
    ) -> Result<serde_json::Value, ObserverError> {
        self.checkpoint.require_current_destination()?;
        let id = parent_summary["attemptId"]
            .as_str()
            .filter(|id| valid_sha256_digest(id))
            .ok_or_else(|| {
                local_node_error(&self.checkpoint.root, "invalid run terminal identity")
            })?;
        let wi = self.checkpoint.binding["workItemId"]
            .as_str()
            .expect("typed WI");
        let name = format!(
            "{wi}.verification-attempt.{}.json",
            id.trim_start_matches("sha256:")
        );
        let bytes = super::super::legacy_closeout_source::read_regular_cap_bounded(
            &self.checkpoint.evidence,
            &name,
            &self.checkpoint.root.join(".ai/evidence").join(&name),
            MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
        )?;
        super::super::reject_duplicate_json_keys(&bytes)
            .map_err(|_| local_node_error(&self.checkpoint.root, "duplicate run terminal keys"))?;
        let parent: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| local_node_error(&self.checkpoint.root, "invalid run terminal bytes"))?;
        if !verification_attempt_content_digest_matches(&parent)
            || parent["attemptId"] != id
            || parent["state"] != "execution_completed"
            || parent["passed"] != true
            || parent["runId"] != self.checkpoint.binding["runId"]
            || !local_run_parent_binding_matches(&self.checkpoint.binding, &parent)
        {
            return Err(local_node_error(
                &self.checkpoint.root,
                "invalid successful run terminal link",
            ));
        }
        let mut value = self.checkpoint.binding.clone();
        value["state"] = serde_json::json!("run_completed");
        value["parentAttemptId"] = parent["attemptId"].clone();
        self.checkpoint.publish(value)
    }

    pub fn record_interrupted(
        &self,
        completed: &[&cockpit_verification::VerificationReceipt],
        unavailable: &[(String, String)],
        unstarted: &[String],
        phase: &str,
        diagnostic: &str,
    ) -> Result<serde_json::Value, ObserverError> {
        let value =
            self.interruption_facts(completed, unavailable, unstarted, phase, diagnostic)?;
        self.checkpoint.publish(value)
    }

    pub fn interruption_facts(
        &self,
        completed: &[&cockpit_verification::VerificationReceipt],
        unavailable: &[(String, String)],
        unstarted: &[String],
        phase: &str,
        diagnostic: &str,
    ) -> Result<serde_json::Value, ObserverError> {
        let invalid = || ObserverError::State {
            path: self.checkpoint.root.join(".ai/evidence"),
            message: "interrupted verification node inventory is incomplete or contradictory"
                .into(),
        };
        let mut observed = BTreeSet::new();
        let mut completed_nodes = Vec::new();
        for receipt in completed {
            if receipt.results.is_empty() {
                return Err(invalid());
            }
            for result in &receipt.results {
                if !observed.insert(result.node_id.clone()) {
                    return Err(invalid());
                }
                completed_nodes.push(result.node_id.clone());
            }
            if receipt.execution_records.iter().any(|record| {
                !receipt
                    .results
                    .iter()
                    .any(|result| result.node_id == record.node_id)
            }) {
                return Err(invalid());
            }
        }
        for node in unavailable.iter().map(|(node, _)| node).chain(unstarted) {
            if !observed.insert(node.clone()) {
                return Err(invalid());
            }
        }
        if observed != self.node_ids || phase.trim().is_empty() || diagnostic.trim().is_empty() {
            return Err(invalid());
        }
        let mut value = self.checkpoint.binding.clone();
        value["state"] = serde_json::json!("interrupted");
        value["completedNodes"] = serde_json::json!(completed_nodes);
        value["completedReceipts"] = serde_json::json!(completed);
        value["unavailableNodes"] = serde_json::json!(unavailable.iter().map(|(node, message)| serde_json::json!({
            "nodeId": node, "executionState": "unknown",
            "diagnostic": truncate_diagnostic_text(message.clone(), MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
        })).collect::<Vec<_>>());
        value["unstartedNodes"] = serde_json::json!(unstarted);
        value["diagnostic"] = serde_json::json!({
            "phase": phase,
            "message": truncate_diagnostic_text(diagnostic.into(), MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
        });
        value["passed"] = serde_json::json!(false);
        Ok(value)
    }
}

pub(crate) struct VerificationExecutionCheckpoint {
    pub(super) root: PathBuf,
    pub(super) pinned_root: super::super::legacy_closeout_source::PinnedRoot,
    pub(super) evidence: cap_std::fs::Dir,
    pub(super) binding: serde_json::Value,
}

impl VerificationExecutionCheckpoint {
    pub(crate) fn prepare(
        root: &Path,
        request: &RepositoryVerificationRequest,
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        command_digest: String,
    ) -> Result<Self, ObserverError> {
        let wi = request
            .work_item_id
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: root.into(),
                message: "execution checkpoint requires a Work Item".into(),
            })?;
        validate_work_item_id(wi)?;
        if !valid_sha256_digest(&command_digest)
            || request.runtime_digest != runtime.runtime_digest.to_string()
            || fs::canonicalize(&snapshot.root).ok().as_deref() != Some(root)
        {
            return Err(ObserverError::State {
                path: root.into(),
                message: "execution checkpoint identity mismatch".into(),
            });
        }
        let contract_path = work_item_artifact_path(root, wi, "contract.json")?;
        let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
        let execution_id = cockpit_protocol::digest_json(&serde_json::json!({
            "repositoryId": repository_id(root),
            "workItemId": wi,
            "nodeId": request.node_id,
            "runtimeDigest": runtime.runtime_digest,
            "processId": std::process::id(),
            "sequence": sequence,
            "startedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
        }))
        .map_err(|error| ObserverError::State {
            path: root.into(),
            message: error.to_string(),
        })?;
        let binding = serde_json::json!({
            "protocolVersion": 1,
            "schemaVersion": 1,
            "kind": "verification_execution_checkpoint",
            "executionId": execution_id,
            "workItemId": wi,
            "repositoryId": repository_id(root),
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest,
            "contractDigest": contract_digest(&contract_path)?,
            "contractExecutionScopeDigest": contract_execution_scope_digest(&contract_path)?,
            "repositorySnapshotDigest": snapshot_digest(snapshot)?,
            "postExecutionIdentityValidated": false,
            "commands": [{
                "nodeId": request.node_id, "program": request.program, "args": request.args,
                "scope": request.scope, "stage": request.stage, "runner": request.runner,
                "runtimeDigest": request.runtime_digest, "baseCommit": request.base_commit,
                "timeoutSeconds": effective_verification_timeout_seconds(request),
                "commandDigest": command_digest,
            }],
        });
        let checkpoint = Self::open(root, binding)?;
        checkpoint.persist("execution_prepared", None, None)?;
        Ok(checkpoint)
    }

    pub(crate) fn claim_dispatch(&self) -> Result<(), ObserverError> {
        self.publish_as(
            self.observation(super::super::VERIFICATION_DISPATCH_ADMITTED, None, None),
            super::super::VERIFICATION_DISPATCH_FILE_KIND,
        )
        .map(|_| ())
    }

    pub(crate) fn local_execution_id(&self) -> Option<&str> {
        self.binding["executionId"].as_str()
    }

    pub(super) fn open(root: &Path, binding: serde_json::Value) -> Result<Self, ObserverError> {
        let pinned_root = super::super::legacy_closeout_source::PinnedRoot::open(root)?;
        let root_dir = pinned_root.directory()?;
        let ai = super::super::evidence_store::open_cap_directory_nofollow_strict(
            &root_dir,
            ".ai",
            &root.join(".ai"),
        )?;
        let evidence = super::super::evidence_store::create_and_open_cap_directory(
            &ai,
            "evidence",
            &root.join(".ai/evidence"),
        )?;
        Ok(Self {
            root: root.into(),
            pinned_root,
            evidence,
            binding,
        })
    }

    pub(crate) fn observe(
        &self,
        result: &Result<
            cockpit_verification::VerificationReceipt,
            cockpit_verification::ExecutionError,
        >,
    ) -> Result<(), ObserverError> {
        let value = match result {
            Ok(receipt) => {
                let receipt =
                    serde_json::to_value(receipt).map_err(|error| ObserverError::State {
                        path: self.root.clone(),
                        message: error.to_string(),
                    })?;
                self.observation("node_execution_completed", Some(receipt), None)
            }
            Err(error) => self.observation(
                "execution_outcome_unavailable",
                None,
                Some(error.to_string()),
            ),
        };
        self.publish(value.clone())
            .map(|_| ())
            .map_err(|source| match source {
                scoped @ ObserverError::VerificationCheckpointPublication { .. } => scoped,
                source => ObserverError::VerificationCheckpointPublication {
                    scope: super::super::VerificationCheckpointFailureScope::RunWide,
                    source: Box::new(source),
                    observation: Box::new(value),
                },
            })
    }

    pub(super) fn require_current_destination(&self) -> Result<(), ObserverError> {
        self.pinned_root.require_current()?;
        let root_dir = self.pinned_root.directory()?;
        let ai = super::super::evidence_store::open_cap_directory_nofollow_strict(
            &root_dir,
            ".ai",
            &self.root.join(".ai"),
        )?;
        let current = super::super::evidence_store::open_cap_directory_nofollow_strict(
            &ai,
            "evidence",
            &self.root.join(".ai/evidence"),
        )?;
        if super::super::legacy_closeout_source::directory_identity(&self.root, &current)?
            != super::super::legacy_closeout_source::directory_identity(&self.root, &self.evidence)?
        {
            return Err(ObserverError::State {
                path: self.root.join(".ai/evidence"),
                message: "execution checkpoint evidence directory changed".into(),
            });
        }
        Ok(())
    }

    pub(super) fn persist(
        &self,
        state: &str,
        receipt: Option<serde_json::Value>,
        diagnostic: Option<String>,
    ) -> Result<(), ObserverError> {
        self.publish(self.observation(state, receipt, diagnostic))
            .map(|_| ())
    }

    fn observation(
        &self,
        state: &str,
        receipt: Option<serde_json::Value>,
        diagnostic: Option<String>,
    ) -> serde_json::Value {
        let mut value = self.binding.clone();
        value["state"] = serde_json::json!(state);
        value["createdAt"] = serde_json::json!(
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        );
        value["passed"] = serde_json::json!(false);
        value["executionRecords"] = receipt
            .as_ref()
            .map(|receipt| receipt["executionRecords"].clone())
            .unwrap_or_else(|| serde_json::json!([]));
        value["processesSpawned"] = receipt
            .as_ref()
            .map(|receipt| receipt["processesSpawned"].clone())
            .unwrap_or_else(|| {
                if state == "execution_prepared" {
                    serde_json::json!(0)
                } else {
                    serde_json::Value::Null
                }
            });
        value["receipt"] = serde_json::json!(receipt);
        if let Some(diagnostic) = diagnostic {
            value["diagnostic"] = serde_json::json!({
                "code": "executor_outcome_unavailable",
                "message": truncate_diagnostic_text(diagnostic, MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
            });
        }
        value
    }

    fn publish(&self, value: serde_json::Value) -> Result<serde_json::Value, ObserverError> {
        self.publish_as(value, "verification-attempt")
    }

    fn publish_as(
        &self,
        mut value: serde_json::Value,
        file_kind: &str,
    ) -> Result<serde_json::Value, ObserverError> {
        self.require_current_destination()?;
        value["createdAt"] = serde_json::json!(
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        );
        value["passed"] = serde_json::json!(false);
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: self.root.clone(),
                message: error.to_string(),
            })?;
        value["checkpointId"] = serde_json::json!(digest);
        let bytes = serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
            path: self.root.clone(),
            message: error.to_string(),
        })?;
        if bytes.len() as u64 > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
            return Err(ObserverError::State {
                path: self.root.join(".ai/evidence"),
                message: "execution checkpoint exceeds its byte limit".into(),
            });
        }
        let name = format!(
            "{}.{file_kind}.{}.json",
            self.binding["workItemId"]
                .as_str()
                .expect("typed Work Item"),
            digest
                .to_string()
                .strip_prefix("sha256:")
                .expect("SHA-256 digest")
        );
        #[cfg(test)]
        BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
            if let Some(hook) = pending.take() {
                hook(&name);
            }
        });
        let slot = self.root.join(".ai/evidence").join(&name);
        if let Err(source) =
            super::super::evidence_store::write_cap_immutable(&self.evidence, &name, &slot, &bytes)
        {
            if matches!(&source, ObserverError::State { path, .. } if path == &slot)
                && self
                    .evidence
                    .symlink_metadata(&name)
                    .is_ok_and(|entry| entry.is_file())
                && self.require_current_destination().is_ok()
                && self.observed_node_activity_is_excluded(&value)
            {
                return Err(ObserverError::VerificationCheckpointPublication {
                    scope: super::super::VerificationCheckpointFailureScope::NodeOnly,
                    source: Box::new(source),
                    observation: Box::new(value),
                });
            }
            return Err(source);
        }
        self.require_current_destination()?;
        Ok(value)
    }

    fn observed_node_activity_is_excluded(&self, observation: &serde_json::Value) -> bool {
        if observation["state"] != "node_execution_completed" {
            return false;
        }
        let receipt = &observation["receipt"];
        let Some(records) = receipt["executionRecords"].as_array() else {
            return false;
        };
        let [record] = records.as_slice() else {
            return false;
        };
        let Ok(record) = serde_json::from_value::<cockpit_verification::VerificationExecutionRecord>(
            record.clone(),
        ) else {
            return false;
        };
        let bound_command = &self.binding["commands"][0];
        if bound_command["nodeId"].as_str() != Some(&record.node_id)
            || bound_command["commandDigest"].as_str() != Some(&record.command_digest)
            || record.cleanup_uncertainty.is_some()
            || record.unmanaged_descendants_unproved
            || record.timed_out
        {
            return false;
        }
        matches!(
            (record.spawned, receipt["processesSpawned"].as_u64()),
            (false, Some(0))
        ) || (record.spawned
            && receipt["processesSpawned"].as_u64() == Some(1)
            && (record.exit_code.is_some() ^ record.termination_signal.is_some()))
    }
}
