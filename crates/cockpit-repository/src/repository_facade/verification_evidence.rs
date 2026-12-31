use super::*;

pub(crate) fn verification_evidence_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    verification_evidence_state_with_projected_digest(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        None,
    )
}

pub(crate) fn verification_evidence_state_with_projected_digest(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    projected_snapshot_digest: Option<&Digest>,
) -> Result<EvidenceState, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        verification_evidence_state_in_view(
            root,
            contract,
            snapshot,
            archived,
            current_runtime,
            projected_snapshot_digest,
        )
    })
}

pub(crate) fn verification_evidence_state_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    projected_snapshot_digest: Option<&Digest>,
) -> Result<EvidenceState, ObserverError> {
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let metadata = match fs::symlink_metadata(&evidence_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(EvidenceState::Missing);
        }
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Ok(EvidenceState::Contradictory);
    }
    let evidence = match read_json(&evidence_path) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    verification_evidence_state_from_value_with_predecessor(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
        VerificationEvidenceContext::Current(projected_snapshot_digest),
    )
}

pub(crate) fn verification_evidence_state_from_bytes(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    bytes: &[u8],
) -> Result<EvidenceState, ObserverError> {
    let evidence = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    verification_evidence_state_from_value(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
    )
}

pub(crate) fn verification_evidence_state_from_value(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    evidence: serde_json::Value,
) -> Result<EvidenceState, ObserverError> {
    verification_evidence_state_from_value_with_predecessor(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
        VerificationEvidenceContext::Current(None),
    )
}

pub(crate) fn amendment_invalidated_verification_is_complete_history(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
) -> Result<bool, ObserverError> {
    amendment_invalidated_verification_input_ready(
        root,
        current,
        current_digest,
        snapshot,
        HistoricalInputPurpose::CompleteProof,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoricalInputPurpose {
    CompleteProof,
    FreshExecutionRequired,
}

pub(crate) const LEGACY_DESCRIPTOR_PRODUCER: &str =
    "sha256:3342f01ceb50cc08109737d6b8d481ec354a2495cc4590bd2907a125149a5d4f";

pub(crate) fn amendment_invalidated_verification_requires_fresh_execution(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<bool, ObserverError> {
    if runtime.runtime_digest.as_str() == LEGACY_DESCRIPTOR_PRODUCER
        || runtime.runtime_version == "1.0.1-rc.2"
    {
        return Ok(false);
    }
    amendment_invalidated_verification_input_ready(
        root,
        current,
        current_digest,
        snapshot,
        HistoricalInputPurpose::FreshExecutionRequired,
    )
}

pub(crate) fn amendment_invalidated_verification_input_ready(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
    purpose: HistoricalInputPurpose,
) -> Result<bool, ObserverError> {
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(
        |source| ObserverError::Read {
            path: root.into(),
            source,
        },
    )?;
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))?;
    let evidence_dir =
        open_cap_directory_nofollow_strict(&ai, "evidence", &root.join(".ai/evidence"))?;
    let name = format!("{}.verification.json", current.work_item_id);
    let path = root.join(".ai/evidence").join(&name);
    let bytes = read_cap_file_nofollow_bounded(
        &evidence_dir,
        &name,
        &path,
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )?;
    reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
        path: path.clone(),
        message,
    })?;
    let evidence: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    let envelope: VerificationEvidenceEnvelope =
        serde_json::from_value(evidence.clone()).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if !matches!(
        envelope.capture_mode,
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture
    ) {
        return Ok(false);
    }
    let Some(raw_receipt) = envelope.receipt.as_ref() else {
        return Ok(false);
    };
    let typed: cockpit_verification::VerificationReceipt =
        match serde_json::from_value(raw_receipt.clone()) {
            Ok(receipt) => receipt,
            Err(_) => return Ok(false),
        };
    if !complete_historical_execution(&typed) {
        return Err(ObserverError::State {
            path,
            message: "retained verification lacks a complete bound plan and successful durable execution records".into(),
        });
    }
    let Some(old_digest) = envelope.contract_digest.as_ref() else {
        return Ok(false);
    };
    let Some(predecessor) = contract_amendment::validated_amendment_predecessor(
        root,
        &current.work_item_id,
        old_digest,
        current_digest,
    )?
    else {
        return Ok(false);
    };
    if predecessor.contract().base_revision != current.base_revision
        || typed.plan_receipt.as_ref().is_none_or(|plan| {
            plan.base_revision.as_deref() != Some(predecessor.contract().base_revision.as_str())
                || plan.work_item_id.as_deref() != Some(current.work_item_id.as_str())
                || plan.repository_id.as_deref() != Some(current.repository_id.as_str())
                || plan.repository_snapshot_digest.as_deref()
                    != Some(envelope.repository_snapshot_digest.as_str())
        })
    {
        return Ok(false);
    }
    let state = verification_evidence_state_from_value_with_predecessor(
        root,
        predecessor.contract(),
        snapshot,
        false,
        None,
        evidence,
        VerificationEvidenceContext::Amendment(&predecessor),
    )?;
    if state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path,
            message: format!(
                "retained verification failed complete historical validation: {state:?}"
            ),
        });
    }
    let attempts = AttemptDirectory {
        root,
        #[cfg(unix)]
        root_dir: &root_dir,
        #[cfg(unix)]
        ai: &ai,
        evidence: &evidence_dir,
    };
    if !historical_attempt_binds_complete_receipt(
        &attempts,
        &predecessor,
        &envelope,
        raw_receipt,
        &typed,
    )? {
        if purpose == HistoricalInputPurpose::FreshExecutionRequired
            && envelope.runtime_version == "1.0.1-rc.2"
            && envelope.runtime_digest.as_str() == LEGACY_DESCRIPTOR_PRODUCER
            && typed.nodes_reused == 0
            && historical_attempt_binds_input(
                &attempts,
                &predecessor,
                &envelope,
                (raw_receipt, &typed),
                HistoricalInputPurpose::FreshExecutionRequired,
            )?
        {
            return Ok(true);
        }
        return Err(ObserverError::State {
            path,
            message: "historical command bindings require an intact matching native verification-attempt record".into(),
        });
    }
    Ok(purpose == HistoricalInputPurpose::CompleteProof)
}

pub(crate) fn complete_historical_execution(
    typed: &cockpit_verification::VerificationReceipt,
) -> bool {
    use cockpit_verification::{PlannedAction, PlannedSatisfaction};

    let Some(plan) = typed.plan_receipt.as_ref() else {
        return false;
    };
    let result_ids = typed
        .results
        .iter()
        .map(|result| result.node_id.as_str())
        .collect::<BTreeSet<_>>();
    if !typed.passed
        || typed.results.is_empty()
        || typed.process_spawn_failures != 0
        || typed
            .results
            .iter()
            .any(|result| !result.passed || result.timed_out)
        || result_ids.len() != typed.results.len()
        || typed.nodes_planned != typed.results.len()
        || typed.nodes_executed.checked_add(typed.nodes_reused) != Some(typed.nodes_planned)
    {
        return false;
    }
    let executed = plan
        .executed_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let reused = plan
        .reused_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if executed.len() != plan.executed_nodes.len()
        || reused.len() != plan.reused_nodes.len()
        || !executed.is_disjoint(&reused)
        || executed.union(&reused).copied().collect::<BTreeSet<_>>() != result_ids
        || executed.len() != typed.nodes_executed
        || reused.len() != typed.nodes_reused
        || typed.execution_records.len() != executed.len()
        || typed.processes_spawned != typed.execution_records.len()
        || typed.results.iter().any(|result| {
            if result.reused {
                !reused.contains(result.node_id.as_str())
                    || result.action != PlannedAction::Reuse
                    || result.satisfied_by != PlannedSatisfaction::ReusedReceipt
                    || result.protected
                    || result
                        .receipt_id
                        .as_deref()
                        .is_none_or(|id| id.parse::<Digest>().is_err())
            } else {
                !executed.contains(result.node_id.as_str())
                    || result.action != PlannedAction::Execute
                    || result.satisfied_by != PlannedSatisfaction::Execution
                    || result
                        .output_digest
                        .as_deref()
                        .is_none_or(|digest| digest.parse::<Digest>().is_err())
            }
        })
    {
        return false;
    }
    let mut record_ids = BTreeSet::new();
    typed.execution_records.iter().all(|record| {
        record_ids.insert(record.node_id.as_str())
            && executed.contains(record.node_id.as_str())
            && record.command_digest.parse::<Digest>().is_ok()
            && record.spawned
            && record.passed
            && record.exit_code == Some(0)
            && record.termination_signal.is_none()
            && !record.timed_out
    })
}

struct AttemptDirectory<'a> {
    root: &'a Path,
    #[cfg(unix)]
    root_dir: &'a cap_std::fs::Dir,
    #[cfg(unix)]
    ai: &'a cap_std::fs::Dir,
    evidence: &'a cap_std::fs::Dir,
}

impl AttemptDirectory<'_> {
    #[cfg(unix)]
    fn confirm(&self) -> Result<(), ObserverError> {
        use crate::legacy_closeout_source::directory_identity;
        let ai_path = self.root.join(".ai");
        let evidence_path = ai_path.join("evidence");
        let ai = open_cap_directory_nofollow_strict(self.root_dir, ".ai", &ai_path)?;
        let evidence = open_cap_directory_nofollow_strict(&ai, "evidence", &evidence_path)?;
        for (path, held, current) in [
            (ai_path, self.ai, &ai),
            (evidence_path, self.evidence, &evidence),
        ] {
            if directory_identity(&path, held)? != directory_identity(&path, current)? {
                return Err(ObserverError::State {
                    path,
                    message: "historical evidence directory identity changed".into(),
                });
            }
        }
        Ok(())
    }

    fn scan(
        &self,
        directory: &Path,
        inspect: impl FnOnce(
            &mut dyn Iterator<Item = Result<std::ffi::OsString, ObserverError>>,
        ) -> Result<bool, ObserverError>,
    ) -> Result<bool, ObserverError> {
        #[cfg(unix)]
        self.confirm()?;
        #[cfg(unix)]
        let entries = self.evidence.entries();
        #[cfg(not(unix))]
        let entries = fs::read_dir(directory);
        let result = entries
            .map_err(|source| ObserverError::Read {
                path: directory.into(),
                source,
            })
            .and_then(|entries| {
                let mut names = entries
                    .map(|entry| attempt_name(directory, entry.map(|item| item.file_name())));
                inspect(&mut names)
            });
        #[cfg(unix)]
        let result = finish_attempt_scan(result, self.confirm());
        result
    }
}

fn attempt_name(
    directory: &Path,
    name: std::io::Result<std::ffi::OsString>,
) -> Result<std::ffi::OsString, ObserverError> {
    name.map_err(|source| ObserverError::Read {
        path: directory.into(),
        source,
    })
}

#[cfg(unix)]
fn finish_attempt_scan(
    result: Result<bool, ObserverError>,
    check: Result<(), ObserverError>,
) -> Result<bool, ObserverError> {
    // The caller has already run the postcheck, even when the scan failed.
    match (result, check) {
        (Err(first), Err(_)) | (Err(first), Ok(())) => Err(first),
        (Ok(_), Err(unconfirmed)) => Err(unconfirmed),
        (Ok(matched), Ok(())) => Ok(matched),
    }
}

fn historical_attempt_binds_complete_receipt(
    attempts: &AttemptDirectory<'_>,
    predecessor: &contract_amendment::ValidatedAmendmentPredecessor,
    envelope: &VerificationEvidenceEnvelope,
    raw_receipt: &serde_json::Value,
    typed: &cockpit_verification::VerificationReceipt,
) -> Result<bool, ObserverError> {
    historical_attempt_binds_input(
        attempts,
        predecessor,
        envelope,
        (raw_receipt, typed),
        HistoricalInputPurpose::CompleteProof,
    )
}

fn historical_attempt_binds_input(
    attempts: &AttemptDirectory<'_>,
    predecessor: &contract_amendment::ValidatedAmendmentPredecessor,
    envelope: &VerificationEvidenceEnvelope,
    receipt: (
        &serde_json::Value,
        &cockpit_verification::VerificationReceipt,
    ),
    purpose: HistoricalInputPurpose,
) -> Result<bool, ObserverError> {
    let (raw_receipt, typed) = receipt;
    let directory = attempts.root.join(".ai/evidence");
    let prefix = format!(
        "{}.verification-attempt.",
        predecessor.contract().work_item_id
    );
    let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "scope": &predecessor.contract().scope,
    }))
    .map_err(|error| ObserverError::State {
        path: directory.clone(),
        message: error.to_string(),
    })?;
    let evidence_dir = attempts.evidence;
    attempts.scan(&directory, |entries| {
        for entry in entries {
            let name = entry?;
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(hex) = name
                .strip_prefix(&prefix)
                .and_then(|name| name.strip_suffix(".json"))
            else {
                continue;
            };
            let Ok(id) = format!("sha256:{hex}").parse::<Digest>() else {
                continue;
            };
            let path = directory.join(name);
            let bytes = read_cap_file_nofollow_bounded(evidence_dir, name, &path, 4 * 1024 * 1024)?;
            reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
                path: path.clone(),
                message,
            })?;
            let attempt: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let mut unsigned = attempt.clone();
            let Some(object) = unsigned.as_object_mut() else {
                continue;
            };
            object.remove("attemptId");
            if attempt["attemptId"] != serde_json::json!(id)
                || cockpit_protocol::digest_json(&unsigned).ok().as_ref() != Some(&id)
                || attempt["protocolVersion"] != 1
                || attempt["schemaVersion"] != 1
                || attempt["kind"] != "verification_attempt"
                || attempt["state"] != "execution_completed"
                || attempt["passed"] != true
                || attempt["repositoryId"] != envelope.repository_id
                || attempt["workItemId"] != envelope.work_item_id
                || attempt["runtimeVersion"] != envelope.runtime_version
                || attempt["runtimeDigest"] != serde_json::json!(envelope.runtime_digest)
                || attempt["contractDigest"] != serde_json::json!(predecessor.digest())
                || attempt["contractExecutionScopeDigest"] != serde_json::json!(scope_digest)
                || attempt["repositorySnapshotDigest"]
                    != serde_json::json!(envelope.repository_snapshot_digest)
                || attempt["receipt"] != *raw_receipt
                || attempt["executionRecords"]
                    != raw_receipt
                        .get("executionRecords")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!([]))
                || attempt["processesSpawned"] != serde_json::json!(typed.processes_spawned)
                || attempt["createdAt"]
                    .as_str()
                    .is_none_or(|value| DateTime::parse_from_rfc3339(value).is_err())
            {
                continue;
            }
            let Some(commands) = attempt["commands"].as_array() else {
                continue;
            };
            let mut by_id = BTreeMap::new();
            let valid = commands.iter().all(|command| {
                let Some(node) = command["nodeId"].as_str() else {
                    return false;
                };
                by_id.insert(node, command).is_none()
                    && command["program"]
                        .as_str()
                        .is_some_and(|value| !value.trim().is_empty())
                    && command["args"]
                        .as_array()
                        .is_some_and(|args| args.iter().all(|arg| arg.is_string()))
                    && command["runtimeDigest"] == serde_json::json!(envelope.runtime_digest)
                    && command["baseCommit"] == predecessor.contract().base_revision
                    && command["stage"].as_str()
                        == typed.plan_receipt.as_ref().map(|plan| plan.stage.as_str())
                    && command["runner"] == "local"
                    && command["commandDigest"]
                        .as_str()
                        .is_some_and(|value| value.parse::<Digest>().is_ok())
                    && command["timeoutSeconds"].as_u64().is_some_and(|value| {
                        value > 0 && value <= cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS
                    })
            });
            let covered = valid
                && typed.plan_receipt.as_ref().is_some_and(|plan| {
                    historical_commands_cover_declarations(
                        &predecessor.contract().verification,
                        plan.coverage_manifest.as_ref(),
                        &by_id,
                    )
                })
                && by_id.len() == typed.results.len()
                && typed
                    .results
                    .iter()
                    .all(|result| by_id.contains_key(result.node_id.as_str()));
            if covered
                && typed.execution_records.iter().all(|record| {
                    by_id.get(record.node_id.as_str()).is_some_and(|command| {
                        command["commandDigest"] == record.command_digest
                            && command["timeoutSeconds"] == record.timeout_seconds
                    })
                })
            {
                return Ok(purpose == HistoricalInputPurpose::CompleteProof);
            }
            if purpose == HistoricalInputPurpose::FreshExecutionRequired
                && covered
                && typed.execution_records.iter().all(|record| {
                    by_id.get(record.node_id.as_str()).is_some_and(|command| {
                        command["commandDigest"] != record.command_digest
                            && command["timeoutSeconds"] == record.timeout_seconds
                    })
                })
            {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

pub(crate) fn historical_commands_cover_declarations(
    declarations: &[cockpit_protocol::VerificationDeclaration],
    manifest: Option<&cockpit_verification::VerificationCoverageManifest>,
    commands: &BTreeMap<&str, &serde_json::Value>,
) -> bool {
    let mut covered = BTreeSet::new();
    let mut manifest_source_matched = false;
    for (index, declaration) in declarations.iter().enumerate() {
        let (node, text) = match declaration {
            cockpit_protocol::VerificationDeclaration::Legacy(text) => {
                (format!("project-command-{index}"), text)
            }
            cockpit_protocol::VerificationDeclaration::Check(check) => {
                (check.check.clone(), &check.check)
            }
        };
        let words = text.split_ascii_whitespace().collect::<Vec<_>>();
        let Some((program, args)) = words.split_first() else {
            return false;
        };
        if text.chars().any(|c| {
            matches!(
                c,
                '\'' | '"' | '\\' | '|' | '&' | ';' | '`' | '$' | '(' | ')' | '<' | '>'
            )
        }) {
            return false;
        }
        if *program == "cargo" && args.contains(&"--workspace") {
            let Some(manifest) = manifest else {
                return false;
            };
            if manifest.source_program != *program {
                return false;
            }
            manifest_source_matched |= manifest
                .source_args
                .iter()
                .map(String::as_str)
                .eq(args.iter().copied());
            for member in &manifest.workspace_members {
                let id = format!("{node}-package-{member}");
                let Some(command) = commands.get(id.as_str()) else {
                    return false;
                };
                let expanded = args
                    .iter()
                    .flat_map(|arg| {
                        if *arg == "--workspace" {
                            vec!["--package", member.as_str()]
                        } else {
                            vec![*arg]
                        }
                    })
                    .collect::<Vec<_>>();
                if command["program"] != *program
                    || command["args"] != serde_json::json!(expanded)
                    || !covered.insert(id)
                {
                    return false;
                }
            }
        } else {
            let Some(command) = commands.get(node.as_str()) else {
                return false;
            };
            if command["program"] != *program
                || command["args"] != serde_json::json!(args)
                || !covered.insert(node)
            {
                return false;
            }
        }
    }
    !covered.is_empty()
        && covered.len() == commands.len()
        && (manifest.is_none() || manifest_source_matched)
}

pub(crate) enum VerificationEvidenceContext<'a> {
    Current(Option<&'a Digest>),
    Amendment(&'a contract_amendment::ValidatedAmendmentPredecessor),
    SourcePredecessor,
}

pub(crate) fn verification_evidence_state_from_value_with_predecessor(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    evidence: serde_json::Value,
    context: VerificationEvidenceContext<'_>,
) -> Result<EvidenceState, ObserverError> {
    let envelope = match serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone()) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Contradictory),
    };
    if envelope.protocol_version != 1
        || envelope.evidence_schema_version != 2
        || envelope.work_item_id != contract.work_item_id
        || !envelope.passed
        || DateTime::parse_from_rfc3339(&envelope.created_at).is_err()
        || envelope.retention.as_ref().is_some_and(|policy| {
            DateTime::parse_from_rfc3339(&policy.created_at).is_err()
                || policy
                    .retention
                    .expires_at
                    .as_deref()
                    .is_some_and(|value| !valid_retention_expiry(value))
        })
        || envelope
            .runtime_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
        || envelope
            .repository_snapshot_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
        || envelope
            .receipt_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
    {
        return Ok(EvidenceState::Contradictory);
    }

    let expected_repository_id = repository_id(root).to_string();
    if contract.repository_id != expected_repository_id
        || envelope.repository_id != expected_repository_id
    {
        return Ok(EvidenceState::Contradictory);
    }
    let expected_contract_digest = match context {
        VerificationEvidenceContext::Amendment(proof) => proof.digest().clone(),
        _ => contract_digest_for_evidence(root, contract)?,
    };
    let amendment_invalidates_previous = !archived
        && contract_amendment_invalidates_verification(root, contract, &expected_contract_digest);
    if envelope.contract_digest.as_ref() != Some(&expected_contract_digest) {
        return Ok(
            if amendment_invalidates_previous
                || retry_recovery_pending_is_valid(root, contract, current_runtime)
            {
                EvidenceState::Stale
            } else {
                EvidenceState::Contradictory
            },
        );
    }

    if let Some(embedded_retention) = envelope.retention.as_ref() {
        let retention_path = root
            .join(".ai/evidence")
            .join(format!("{}.retention.json", contract.work_item_id));
        if validate_retention_policy_binding(
            embedded_retention,
            &expected_repository_id,
            &contract.work_item_id,
            &retention_path,
        )
        .is_err()
            || validate_evidence_retention(&embedded_retention.retention).is_err()
        {
            return Ok(EvidenceState::Contradictory);
        }
        match read_evidence_retention_policy(root, &contract.work_item_id) {
            Ok(Some(standalone_retention)) if standalone_retention == *embedded_retention => {}
            _ => return Ok(EvidenceState::Contradictory),
        }
    }

    let runtime_digest_changed =
        current_runtime.is_some_and(|runtime| envelope.runtime_digest != runtime.runtime_digest);
    if let Some(runtime) = current_runtime
        && (envelope.runtime_version != runtime.runtime_version
            || (archived && runtime_digest_changed))
    {
        let retry_pending = !archived
            && root
                .join(".ai/work-items/active")
                .join(format!("{}.summary.json", contract.work_item_id))
                .is_file()
            && read_json(
                &root
                    .join(".ai/work-items/active")
                    .join(format!("{}.summary.json", contract.work_item_id)),
            )
            .ok()
            .and_then(|summary| summary.get("recoveryRetryPending").cloned())
            .is_some_and(|value| value == serde_json::json!(true));
        return Ok(if retry_pending {
            EvidenceState::Stale
        } else {
            EvidenceState::Contradictory
        });
    }
    let (current_snapshot_digest, reuse_snapshot_digest) = match context {
        VerificationEvidenceContext::Current(None) => (snapshot_digest(snapshot)?, false),
        VerificationEvidenceContext::Current(Some(digest)) => (digest.clone(), true),
        _ => (envelope.repository_snapshot_digest.clone(), true),
    };
    if !archived && envelope.repository_snapshot_digest != current_snapshot_digest {
        return Ok(EvidenceState::Stale);
    }

    if envelope.runtime_version.trim().is_empty() {
        return Ok(EvidenceState::Contradictory);
    }
    let mut partial_input_state = None;
    match envelope.capture_mode {
        VerificationCaptureMode::DigestOnly => {
            if envelope.receipt.is_some() {
                return Ok(EvidenceState::Contradictory);
            }
            if !archived {
                partial_input_state =
                    current_explicit_input_observation_state(root, contract, None)?;
            }
        }
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture => {
            let Some(receipt) = envelope.receipt.as_ref() else {
                return Ok(EvidenceState::Contradictory);
            };
            let typed: cockpit_verification::VerificationReceipt =
                match serde_json::from_value(receipt.clone()) {
                    Ok(value) => value,
                    Err(_) => return Ok(EvidenceState::Contradictory),
                };
            let plan_valid = if reuse_snapshot_digest {
                validate_plan_receipt_binding_for_snapshot_digest(
                    root,
                    contract,
                    &current_snapshot_digest,
                    &envelope,
                    typed.plan_receipt.as_ref(),
                    archived,
                )?
            } else {
                validate_plan_receipt_binding(
                    root,
                    contract,
                    snapshot,
                    &envelope,
                    typed.plan_receipt.as_ref(),
                    archived,
                )?
            };
            if !plan_valid {
                return Ok(EvidenceState::Contradictory);
            }
            if !typed.passed
                || typed.work_item_id.as_deref() != Some(contract.work_item_id.as_str())
                || typed.repository_id.as_deref() != Some(expected_repository_id.as_str())
                || typed.runtime_version.as_deref() != Some(envelope.runtime_version.as_str())
                || typed.runtime_digest.as_deref()
                    != Some(envelope.runtime_digest.to_string().as_str())
                || !validate_execution_boundary_receipt(&typed)
            {
                return Ok(EvidenceState::Contradictory);
            }
            let Ok(computed) = cockpit_protocol::digest_json(receipt) else {
                return Ok(EvidenceState::Contradictory);
            };
            if computed != envelope.receipt_digest {
                return Ok(EvidenceState::Contradictory);
            }
            if !archived {
                partial_input_state =
                    current_explicit_input_observation_state(root, contract, Some(&typed))?;
            }
        }
        VerificationCaptureMode::LegacyUntyped => {
            if current_runtime.is_some() {
                return Ok(EvidenceState::Contradictory);
            }
        }
    }

    if archived {
        let archive = root.join(".ai/work-items/archive");
        let outcome_path = archive.join(format!("{}.outcome.json", contract.work_item_id));
        let manifest_path = archive.join(format!("{}.archive.json", contract.work_item_id));
        let outcome = match read_json(&outcome_path) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let manifest = match read_json(&manifest_path) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let Ok(evidence_digest) = cockpit_protocol::digest_json(&evidence) else {
            return Ok(EvidenceState::Contradictory);
        };
        let outcome_bytes = match read_governance_bytes(&outcome_path) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let outcome_file_digest = Digest::sha256_bytes(&outcome_bytes);
        if outcome["evidenceDigest"] != serde_json::json!(evidence_digest.to_string())
            || manifest["files"]["outcomeDigest"]
                != serde_json::json!(outcome_file_digest.to_string())
        {
            return Ok(EvidenceState::Contradictory);
        }
    }
    if runtime_digest_changed {
        return Ok(EvidenceState::Stale);
    }
    if let Some(state) = partial_input_state {
        return Ok(state);
    }
    Ok(EvidenceState::Complete)
}

fn current_explicit_input_observation_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    receipt: Option<&cockpit_verification::VerificationReceipt>,
) -> Result<Option<EvidenceState>, ObserverError> {
    use crate::verification_input_observation::{
        candidate_obligation, classify_partial_observation, observe_declared_argv,
    };
    let declared =
        crate::resolve_declared_verification_commands(root, &contract.work_item_id, false)?;
    let mut partial = false;
    let mut executable_observations = std::collections::BTreeMap::new();
    for (index, command) in declared.commands.iter().enumerate() {
        let node_id = crate::verification_use_case::declared_command_node_id(command, index);
        let current = observe_declared_argv(root, &command.program, &command.args, |path| {
            crate::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
        });
        partial |= candidate_obligation(&current);
        let Some(receipt) = receipt else {
            continue;
        };
        let manifest = receipt
            .plan_receipt
            .as_ref()
            .and_then(|plan| plan.coverage_manifest.as_ref())
            .filter(|manifest| {
                manifest.source_program == command.program && manifest.source_args == command.args
            });
        let mut expected = Vec::new();
        if let Some(manifest) = manifest {
            if manifest.validate().is_err() {
                partial = true;
                continue;
            }
            expected.extend(
                manifest
                    .node_ids
                    .iter()
                    .zip(&manifest.command_digests)
                    .map(|(id, digest)| (id.as_str(), Some(digest.as_str()))),
            );
        } else {
            expected.push((node_id.as_str(), None));
        }
        for (expected_node, expected_digest) in expected {
            let mut candidates = receipt
                .execution_records
                .iter()
                .filter(|record| record.node_id == expected_node);
            let Some(record) = candidates.next() else {
                continue;
            };
            if candidates.next().is_some()
                || expected_digest.is_some_and(|digest| record.command_digest != digest)
            {
                partial = true;
                continue;
            }
            let Some(observation) = record.partial_execution_observation.as_ref() else {
                continue;
            };
            let has_refs = candidate_obligation(&observation.inputs_before)
                || candidate_obligation(&observation.inputs_after);
            partial |= has_refs;
            let current_executable = if observation.executable_digest_before.is_some()
                || observation.executable_digest_after.is_some()
            {
                let digest = executable_observations
                    .entry(command.program.clone())
                    .or_insert_with(|| {
                        crate::execution_context::observed_executable_digest(root, &command.program)
                    });
                if observation.executable_digest_before.is_none()
                    || observation.executable_digest_after.is_none()
                    || digest.is_none()
                {
                    partial = true;
                }
                digest.as_deref()
            } else {
                None
            };
            let current_inputs = if manifest.is_some() {
                &observation.inputs_after
            } else {
                &current
            };
            if classify_partial_observation(
                record,
                current_inputs,
                current_executable,
                &std::collections::BTreeMap::new(),
            ) == EvidenceState::Stale
            {
                return Ok(Some(EvidenceState::Stale));
            }
        }
    }
    Ok(partial.then_some(EvidenceState::Unknown))
}

pub(crate) fn contract_amendment_invalidates_verification(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    current_contract_digest: &Digest,
) -> bool {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    let Ok(summary) = read_json(&summary_path) else {
        return false;
    };
    summary
        .get("verificationInvalidatedByContractAmendment")
        .and_then(|value| value.get("contractHash"))
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .is_some_and(|digest| digest == *current_contract_digest)
}

pub(crate) fn retry_recovery_pending_is_valid(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    current_runtime: Option<&RuntimeContext>,
) -> bool {
    let Some(runtime) = current_runtime else {
        return false;
    };
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    if read_json(&summary_path)
        .ok()
        .and_then(|summary| summary.get("recoveryRetryPending").cloned())
        != Some(serde_json::json!(true))
    {
        return false;
    }
    load_recovery_decision(root, &contract.work_item_id, Some(runtime))
        .ok()
        .flatten()
        .is_some_and(|decision| decision.decision == "retry")
}

pub(crate) fn archived_evidence_is_historical(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<bool, ObserverError> {
    let Some(current_runtime) = current_runtime else {
        return Ok(false);
    };
    if verification_evidence_state(root, contract, snapshot, true, None)? != EvidenceState::Complete
    {
        return Ok(false);
    }
    Ok(
        verification_evidence_state(root, contract, snapshot, true, Some(current_runtime))?
            != EvidenceState::Complete,
    )
}

pub(crate) fn validate_historical_archive_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let evidence_bytes =
        read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
            path: evidence_path.clone(),
            source,
        })?;
    let evidence: VerificationEvidenceEnvelope =
        serde_json::from_slice(&evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "historical archive requires a typed schema-v2 verification receipt: {error}"
            ),
        })?;
    if evidence.evidence_schema_version != 2
        || matches!(
            evidence.capture_mode,
            VerificationCaptureMode::LegacyUntyped
        )
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical archive accepts only typed schema-v2 verification evidence".into(),
        });
    }
    let state = verification_evidence_state(root, contract, snapshot, false, None)?;
    if state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message: format!(
                "historical archive requires complete repository-bound verification evidence; observed {state:?}"
            ),
        });
    }
    if evidence.runtime_version == current_runtime.runtime_version
        && evidence.runtime_digest == current_runtime.runtime_digest
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message:
                "historical archive route requires a different Runtime identity; use normal archive"
                    .into(),
        });
    }
    let contract_digest = contract_digest_for_evidence(root, contract)?;
    if evidence.contract_digest.as_ref() != Some(&contract_digest) {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message: "historical verification evidence Contract digest is not bound to the active Contract".into(),
        });
    }
    let capture_mode =
        serde_json::to_value(&evidence.capture_mode).map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?;
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "path": format!(".ai/evidence/{}.verification.json", contract.work_item_id),
        "fileDigest": Digest::sha256_bytes(&evidence_bytes),
        "evidenceSchemaVersion": evidence.evidence_schema_version,
        "protocolVersion": evidence.protocol_version,
        "workItemId": evidence.work_item_id,
        "repositoryId": evidence.repository_id,
        "contractDigest": contract_digest,
        "repositorySnapshotDigest": evidence.repository_snapshot_digest,
        "runtimeVersion": evidence.runtime_version,
        "runtimeDigest": evidence.runtime_digest,
        "captureMode": capture_mode,
        "receiptDigest": evidence.receipt_digest,
        "compatibility": "historical_low"
    }))
}

pub(crate) fn validate_plan_receipt_binding(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    envelope: &VerificationEvidenceEnvelope,
    plan: Option<&cockpit_verification::VerificationPlanReceipt>,
    archived: bool,
) -> Result<bool, ObserverError> {
    validate_plan_receipt_binding_for_snapshot_digest(
        root,
        contract,
        &snapshot_digest(snapshot)?,
        envelope,
        plan,
        archived,
    )
}

pub(crate) fn validate_plan_receipt_binding_for_snapshot_digest(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    expected_snapshot: &Digest,
    envelope: &VerificationEvidenceEnvelope,
    plan: Option<&cockpit_verification::VerificationPlanReceipt>,
    archived: bool,
) -> Result<bool, ObserverError> {
    let Some(plan) = plan else {
        let has_policy_requirement = effective_policy_for_contract(root, contract)?
            .as_ref()
            .and_then(|policy| {
                policy
                    .rules
                    .iter()
                    .find(|rule| rule.operation == verification_operation_for_contract(contract))
            })
            .and_then(|rule| rule.verification_requirement.as_ref())
            .is_some();
        return Ok(!has_policy_requirement);
    };
    if plan.validate_monotonic().is_err() {
        return Ok(false);
    }
    let expected_repository_id = repository_id(root).to_string();
    let expected = effective_policy_requirement_for_contract(root, contract, plan.stage.as_str())?;
    let Some(requirement) = expected else {
        if plan.required_tier.is_some()
            || plan.required_assurance.is_some()
            || !plan.policy_refs.is_empty()
        {
            return Ok(false);
        }
        if plan.work_item_id.is_none()
            && plan.repository_id.is_none()
            && plan.repository_snapshot_digest.is_none()
        {
            return Ok(true);
        }
        let snapshot_matches_current = archived
            || plan.repository_snapshot_digest.as_deref()
                == Some(expected_snapshot.to_string().as_str());
        return Ok(
            plan.work_item_id.as_deref() == Some(contract.work_item_id.as_str())
                && plan.repository_id.as_deref() == Some(expected_repository_id.as_str())
                && snapshot_matches_current
                && plan.repository_snapshot_digest.as_deref()
                    == Some(envelope.repository_snapshot_digest.to_string().as_str()),
        );
    };
    if plan.work_item_id.as_deref() != Some(contract.work_item_id.as_str())
        || plan.repository_id.as_deref() != Some(expected_repository_id.as_str())
        || plan.repository_snapshot_digest.as_deref()
            != Some(envelope.repository_snapshot_digest.to_string().as_str())
    {
        return Ok(false);
    }
    if !archived
        && plan
            .repository_snapshot_digest
            .as_deref()
            .is_none_or(|digest| digest != expected_snapshot.to_string())
    {
        return Ok(false);
    }
    if plan.required_tier != Some(requirement.required_tier)
        || plan.required_assurance != Some(requirement.required_assurance)
        || plan.policy_refs != requirement.policy_refs
        || plan.dependency_confidence.is_none()
        || plan.base_revision.as_deref() != Some(contract.base_revision.as_str())
        || !requirement.is_satisfied_by(plan.final_tier, plan.assurance)
    {
        return Ok(false);
    }
    Ok(true)
}

pub(crate) fn validate_execution_boundary_receipt(
    receipt: &cockpit_verification::VerificationReceipt,
) -> bool {
    let Some(plan) = receipt.plan_receipt.as_ref() else {
        return true;
    };
    let Some(manifest) = plan.coverage_manifest.as_ref() else {
        return true;
    };
    if manifest.validate().is_err() {
        return false;
    }
    let result_ids = receipt
        .results
        .iter()
        .map(|result| result.node_id.clone())
        .collect::<BTreeSet<_>>();
    if result_ids.len() != receipt.results.len()
        || !manifest
            .node_ids
            .iter()
            .all(|node_id| result_ids.contains(node_id))
    {
        return false;
    }
    let mut record_ids = BTreeSet::new();
    let expected_digests = manifest
        .node_ids
        .iter()
        .zip(&manifest.command_digests)
        .map(|(node, digest)| (node.as_str(), digest.as_str()))
        .collect::<BTreeMap<_, _>>();
    for record in &receipt.execution_records {
        if !record_ids.insert(record.node_id.clone())
            || record.command_digest.parse::<Digest>().is_err()
            || expected_digests
                .get(record.node_id.as_str())
                .is_some_and(|expected| *expected != record.command_digest)
            || !record.spawned
            || !record.passed
            || record.timed_out
        {
            return false;
        }
    }
    let expected_record_ids = receipt
        .results
        .iter()
        .filter(|result| !result.reused)
        .map(|result| result.node_id.clone())
        .collect::<BTreeSet<_>>();
    let planned_ids = plan
        .executed_nodes
        .iter()
        .chain(&plan.reused_nodes)
        .cloned()
        .collect::<BTreeSet<_>>();
    record_ids == expected_record_ids
        && receipt.results.iter().all(|result| result.passed)
        && planned_ids == result_ids
        && receipt.nodes_planned == result_ids.len()
}

pub(crate) fn effective_policy_requirement_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    stage: &str,
) -> Result<Option<cockpit_protocol::VerificationRequirement>, ObserverError> {
    let Some(policy) = effective_policy_for_contract(root, contract)? else {
        return Ok(None);
    };
    let operation = verification_operation_for_contract(contract);
    let Some(rule) = policy.rules.iter().find(|rule| rule.operation == operation) else {
        return Ok(None);
    };
    if rule.verification_requirement.is_none() {
        return Ok(None);
    }
    let plan =
        cockpit_verification::plan_policy_requirement(&cockpit_verification::PolicyPlannerInput {
            operation: operation.into(),
            stage: stage.into(),
            protected_gate: None,
            policies: vec![policy],
        })
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })?;
    Ok(Some(plan.requirement))
}

pub fn evidence_state_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal(root, contract, snapshot, None)
}

pub fn evidence_state_for_contract_with_runtime(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal(root, contract, snapshot, Some(runtime))
}

pub(crate) fn custom_required_evidence_classes(
    contract: &cockpit_protocol::Contract,
) -> Vec<String> {
    contract.custom_required_evidence_classes()
}

pub(crate) fn require_verification_custom_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
) -> Result<(), ObserverError> {
    let state = evidence_class_projection_state_at(
        root,
        contract,
        summary,
        false,
        cockpit_protocol::EvidenceClassStage::Verification,
    )?;
    let code = match state {
        EvidenceState::Complete => return Ok(()),
        EvidenceState::Missing => "missing",
        EvidenceState::Stale => "stale",
        EvidenceState::Contradictory => "contradictory",
        EvidenceState::Unknown => "unknown",
    };
    Err(ObserverError::State {
        path: root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", contract.work_item_id)),
        message: format!("verification preconditions are blocked: evidence_classes_{code}"),
    })
}

pub(crate) fn evidence_class_projection_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    evidence_class_projection_state_at(
        root,
        contract,
        summary,
        archived,
        cockpit_protocol::EvidenceClassStage::Finish,
    )
}

pub(crate) fn evidence_class_projection_state_at(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    archived: bool,
    boundary: cockpit_protocol::EvidenceClassStage,
) -> Result<EvidenceState, ObserverError> {
    let required = contract
        .custom_evidence_classes_required_at(boundary)
        .map_err(|message| ObserverError::State {
            path: root.into(),
            message,
        })?;
    let declared = custom_required_evidence_classes(contract);
    if declared.is_empty() {
        return Ok(EvidenceState::Complete);
    }
    let Some(projection) = summary.get("evidenceClasses") else {
        return Ok(if required.is_empty() {
            EvidenceState::Complete
        } else {
            EvidenceState::Missing
        });
    };
    let Some(projection) = projection.as_object() else {
        return Ok(EvidenceState::Contradictory);
    };
    if projection["schemaVersion"] != serde_json::json!(1) {
        return Ok(EvidenceState::Contradictory);
    }
    let contract_path = root
        .join(".ai/work-items")
        .join(if archived { "archive" } else { "active" })
        .join(format!("{}.contract.json", contract.work_item_id));
    let current_contract_digest = crate::lifecycle::contract_digest(&contract_path)?;
    if projection["contractDigest"] != serde_json::json!(current_contract_digest.to_string()) {
        return Ok(EvidenceState::Stale);
    }
    let Some(items) = projection["items"].as_array() else {
        return Ok(EvidenceState::Missing);
    };
    let required_set = declared.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    for item in items {
        let Some(item_object) = item.as_object() else {
            return Ok(EvidenceState::Contradictory);
        };
        let Some(class) = item_object.get("class").and_then(|value| value.as_str()) else {
            return Ok(EvidenceState::Contradictory);
        };
        if !required_set.contains(class) || !seen.insert(class.to_owned()) {
            return Ok(EvidenceState::Contradictory);
        }
        let Some(evidence) = item_object
            .get("evidence")
            .and_then(|value| value.as_array())
        else {
            return Ok(EvidenceState::Missing);
        };
        if evidence.is_empty() {
            return Ok(EvidenceState::Missing);
        }
        for evidence_item in evidence {
            let Some(evidence_object) = evidence_item.as_object() else {
                return Ok(EvidenceState::Contradictory);
            };
            if ["type", "path", "locator", "verification", "digest"]
                .into_iter()
                .any(|key| {
                    evidence_object
                        .get(key)
                        .and_then(|value| value.as_str())
                        .is_none_or(|value| value.trim().is_empty())
                })
            {
                return Ok(EvidenceState::Contradictory);
            }
            if evidence_object["verification"] != serde_json::json!("passed") {
                return Ok(EvidenceState::Missing);
            }
            let relative = Path::new(evidence_object["path"].as_str().unwrap_or_default());
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| matches!(component, std::path::Component::ParentDir))
            {
                return Ok(EvidenceState::Contradictory);
            }
            let mut components = Vec::new();
            for component in relative.components() {
                match component {
                    std::path::Component::Normal(component) => components.push(component),
                    std::path::Component::CurDir => {}
                    _ => return Ok(EvidenceState::Contradictory),
                }
            }
            if components.is_empty() {
                return Ok(EvidenceState::Contradictory);
            }
            let mut evidence_path = root.to_path_buf();
            for (index, component) in components.iter().enumerate() {
                evidence_path.push(component);
                let metadata = match fs::symlink_metadata(&evidence_path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(EvidenceState::Missing);
                    }
                    Err(_) => return Ok(EvidenceState::Unknown),
                };
                if metadata.file_type().is_symlink() {
                    return Ok(EvidenceState::Contradictory);
                }
                let is_leaf = index + 1 == components.len();
                if (is_leaf && !metadata.file_type().is_file())
                    || (!is_leaf && !metadata.file_type().is_dir())
                {
                    return Ok(EvidenceState::Contradictory);
                }
            }
            let bytes =
                read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
                    path: evidence_path.clone(),
                    source,
                })?;
            let actual_digest = Digest::sha256_bytes(&bytes).to_string();
            if evidence_object["digest"] != serde_json::json!(actual_digest) {
                return Ok(EvidenceState::Stale);
            }
        }
    }
    if seen.iter().filter(|class| required.contains(class)).count() != required.len() {
        return Ok(EvidenceState::Missing);
    }
    Ok(EvidenceState::Complete)
}

pub(crate) fn evidence_state_for_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
    )
}

pub(crate) fn evidence_state_for_contract_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        contract_evidence_in_view(root, contract, snapshot, current_runtime, archived)
    })
}

pub(crate) fn contract_evidence_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    if contract.required_evidence_classes.is_empty() {
        let evidence_path = root
            .join(".ai/evidence")
            .join(format!("{}.verification.json", contract.work_item_id));
        if fs::symlink_metadata(&evidence_path).is_ok() {
            let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?;
            return verification_evidence_state_in_view(
                &root,
                contract,
                snapshot,
                archived,
                current_runtime,
                None,
            );
        }
        return Ok(EvidenceState::Complete);
    }
    if contract.work_item_id.trim().is_empty() {
        return Ok(EvidenceState::Missing);
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let summary_path = root
        .join(".ai/work-items")
        .join(if archived { "archive" } else { "active" })
        .join(format!("{}.summary.json", contract.work_item_id));
    let summary = read_json(&summary_path)?;
    let requires_verification = contract.required_evidence_classes.iter().any(|class| {
        matches!(
            class.to_ascii_lowercase().as_str(),
            "verification" | "verification_receipt" | "verification-receipt"
        )
    });
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    if requires_verification || fs::symlink_metadata(&evidence_path).is_ok() {
        let state = verification_evidence_state_in_view(
            &root,
            contract,
            snapshot,
            archived,
            current_runtime,
            None,
        )?;
        if state != EvidenceState::Complete {
            return Ok(state);
        }
    }
    let mut custom_state = evidence_class_projection_state(&root, contract, &summary, archived)?;
    if archived
        && custom_state == EvidenceState::Stale
        && lifecycle::archived_verification_recovery_state(
            &root,
            contract,
            &summary,
            snapshot,
            current_runtime,
        )? == EvidenceState::Complete
    {
        custom_state = EvidenceState::Complete;
    }
    if custom_state != EvidenceState::Complete {
        return Ok(custom_state);
    }
    for class in &contract.required_evidence_classes {
        let normalized = class.to_ascii_lowercase();
        if matches!(
            normalized.as_str(),
            "verification" | "verification_receipt" | "verification-receipt"
        ) {
            continue;
        }
        if (normalized.starts_with("delegated:")
            || matches!(
                normalized.as_str(),
                "delegated_evidence" | "external_evidence"
            ))
            && !delegated_evidence_satisfies(&root, &contract.work_item_id, &normalized)?
        {
            return Ok(EvidenceState::Missing);
        }
    }
    Ok(EvidenceState::Complete)
}

#[cfg(all(test, unix))]
#[path = "verification_evidence/held_attempt_tests.rs"]
mod held_attempt_tests;
