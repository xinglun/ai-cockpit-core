#[path = "activation_recovery_decision_rule.rs"]
mod decision_rule;

use decision_rule::{activation_recovery_publication_matches, activation_response_source_matches};

use super::{
    ACTIVATION_CONTINUITY_CAPABILITY, ACTIVATION_RECOVERY_ASSURANCE,
    ACTIVATION_RECOVERY_DECISION_ID, ACTIVATION_RECOVERY_REQUIRED_RESPONSE,
    ActivationFieldDifference, ActivationOwnerBinding, ActivationRecoveryDecision,
    ActivationRecoveryHumanResponseSource, ActivationRecoveryRecord, ActivationRecoveryRecordInput,
    ActivationRecoveryRequest, BTreeMap, ContinuityCommit, Contract, ContractAmendmentReceipt,
    Deserialize, Digest, ObserverError, Path, PathBuf, PreparedRecord, RuntimeContext, Serialize,
    Value, activation_differences, activation_directory, amendment_record_path,
    continuity_record_directory, durable_replace_json, fs, json, observed_inputs,
    read_typed_record, read_work_item_contract_amendments, record_digest, state_error,
    validate_transition_chain, write_immutable_record,
};

pub(super) fn recovery_directory(root: &Path, id: &str) -> PathBuf {
    root.join(".ai/evidence")
        .join(format!("{id}.activation-recovery"))
}

const RECOVERY_PLAN_ACTION: &str = "plan_activation_recovery";
const RECOVERY_RECORD_ACTION: &str = "record_activation_recovery";

pub(super) struct LegacyActivationBoundary {
    before: Value,
    after: Value,
    boundary_journal: Digest,
    checkpoint_contract: Digest,
    differences: Vec<ActivationFieldDifference>,
}

fn checkpoint_sources_match(
    identity: &str,
    id: &str,
    history: &[ContractAmendmentReceipt],
    digest: &Digest,
    summary: &Value,
) -> bool {
    let Some(tail) = history.last() else {
        return false;
    };
    let Some(original) = history.iter().find(|receipt| receipt.checkpointed) else {
        return false;
    };
    let Some(records) = summary["checkpointEvidence"].as_array() else {
        return false;
    };
    let Some(before) = records
        .iter()
        .find(|record| record["stage"] == "before_edit")
    else {
        return false;
    };
    let Some(revalidation) = records
        .iter()
        .rfind(|record| record["stage"] == "contract_amendment_revalidation")
    else {
        return false;
    };
    let checks = json!(tail.invalidated_required_checks);
    summary["checkpointCount"] == json!(1)
        && [before, revalidation].iter().all(|record| {
            record["schemaVersion"] == json!(1)
                && record["recorded"] == json!(true)
                && record["repositoryId"] == identity
                && record["workItemId"] == id
                && record["recordedAt"]
                    .as_str()
                    .is_some_and(|time| chrono::DateTime::parse_from_rfc3339(time).is_ok())
        })
        && before["contractHash"] == json!(original.previous_contract_digest)
        && revalidation["originalBeforeEditContractHash"]
            == json!(original.previous_contract_digest)
        && revalidation["contractHash"] == json!(digest)
        && revalidation["previousContractHash"] == json!(tail.previous_contract_digest)
        && revalidation["repositorySnapshotDigest"] == json!(tail.repository_snapshot_digest)
        && revalidation["invalidatedRequiredChecks"] == checks
        && revalidation["verificationStarted"] == json!(tail.verification_started)
        && summary["verificationInvalidatedByContractAmendment"]["contractHash"] == json!(digest)
        && summary["verificationInvalidatedByContractAmendment"]["invalidatedRequiredChecks"]
            == checks
}

pub(super) fn legacy_activation_boundary(
    root: &Path,
    id: &str,
    history: &[ContractAmendmentReceipt],
    contract: &Value,
    summary: &Value,
) -> Result<LegacyActivationBoundary, ObserverError> {
    let invalid = || {
        state_error(
            root,
            "legacy activation recovery requires exact start/checkpoint/history bindings",
        )
    };
    let identity = crate::repository_id(root).to_string();
    let digest = record_digest(contract, root)?;
    if contract["repositoryId"] != identity
        || contract["workItemId"] != id
        || summary["repositoryId"] != identity
        || summary["workItemId"] != id
        || !summary["activationContinuity"].is_null()
        || !summary["activationRecovery"].is_null()
        || history
            .last()
            .is_none_or(|tail| tail.new_contract_digest != digest)
        || !checkpoint_sources_match(&identity, id, history, &digest, summary)
    {
        return Err(invalid());
    }
    let gaps: Vec<_> = history
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0].new_contract_digest != pair[1].previous_contract_digest)
        .collect();
    if gaps.len() != 1 {
        return Err(invalid());
    }
    let (index, pair) = gaps[0];
    if pair[0].checkpointed
        || !pair[1].checkpointed
        || history[..=index].iter().any(|receipt| receipt.checkpointed)
    {
        return Err(state_error(
            root,
            "legacy recovery cannot explain a post-checkpoint Contract gap",
        ));
    }
    let a: PreparedRecord = read_typed_record(&amendment_record_path(
        root,
        id,
        pair[0].sequence,
        "prepared",
    ))?;
    let b: PreparedRecord = read_typed_record(&amendment_record_path(
        root,
        id,
        pair[1].sequence,
        "prepared",
    ))?;
    let before = a.prepared.new_contract;
    let after = b.prepared.previous_contract;
    let typed: Contract = serde_json::from_value(after.clone())
        .map_err(|error| state_error(root, error.to_string()))?;
    typed
        .validate()
        .map_err(|errors| state_error(root, errors.join("; ")))?;
    let differences = activation_differences(&before, &after, true)?;
    let start = &summary["lifecycleFacts"]["start"];
    if start["eventType"] != "work_item_started"
        || start["occurredAt"] != start["recordedAt"]
        || start["actorProvenance"] != "unknown"
        || start["recordedAt"]
            .as_str()
            .is_none_or(|time| chrono::DateTime::parse_from_rfc3339(time).is_err())
        || start["runtimeVersion"]
            .as_str()
            .is_none_or(|version| version.trim().is_empty())
        || start["runtimeDigest"]
            .as_str()
            .is_none_or(|digest| digest.parse::<Digest>().is_err())
    {
        return Err(invalid());
    }
    Ok(LegacyActivationBoundary {
        before,
        after,
        boundary_journal: pair[0].journal_digest.clone(),
        checkpoint_contract: pair[1].previous_contract_digest.clone(),
        differences,
    })
}

fn bound_raw_bytes(path: &Path) -> Result<Vec<u8>, ObserverError> {
    if !crate::is_regular_non_symlink(path)? {
        return Err(state_error(path, "recovery input must be a regular file"));
    }
    let metadata = fs::metadata(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    if metadata.len() > 4 * 1024 * 1024 {
        return Err(state_error(
            path,
            "recovery metadata input exceeds its bound",
        ));
    }
    fs::read(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })
}

fn recovery_store(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<crate::CoordinationStore, ObserverError> {
    if runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION {
        return Err(state_error(
            root,
            "unsupported activation recovery Runtime protocol",
        ));
    }
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|error| state_error(root, error.to_string()))?;
    crate::CoordinationStore::open_read_only(
        &git,
        cockpit_protocol::RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            capability: cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into(),
        },
    )
    .map_err(|error| state_error(root, error.to_string()))
}

fn recovery_raw_inputs(
    root: &Path,
    id: &str,
    sequence: u64,
    store: &crate::CoordinationStore,
) -> Result<BTreeMap<String, Vec<u8>>, ObserverError> {
    let mut inputs = BTreeMap::new();
    for (name, path) in [
        (
            "contract".to_owned(),
            root.join(format!(".ai/work-items/active/{id}.contract.json")),
        ),
        (
            "summary".to_owned(),
            root.join(format!(".ai/work-items/active/{id}.summary.json")),
        ),
        ("registration".to_owned(), store.registration_path(id)),
    ] {
        inputs.insert(name, bound_raw_bytes(&path)?);
    }
    for number in 1..=sequence {
        for phase in ["prepared", "committed"] {
            inputs.insert(
                format!("amendment/{number:08}.{phase}.json"),
                bound_raw_bytes(&amendment_record_path(root, id, number, phase))?,
            );
        }
    }
    let review = root.join(format!(".ai/decisions/{id}.preflight-review.json"));
    let bytes = if review.try_exists().map_err(|source| ObserverError::Read {
        path: review.clone(),
        source,
    })? {
        bound_raw_bytes(&review)?
    } else {
        Vec::new()
    };
    if !bytes.is_empty() {
        let evidence: cockpit_protocol::PreflightDecisionEvidence = serde_json::from_slice(&bytes)
            .map_err(|error| state_error(&review, error.to_string()))?;
        if evidence.schema_version != 1
            || evidence.work_item_id != id
            || evidence.repository_id != crate::repository_id(root).to_string()
            || evidence.decision_id != "contract-preflight-review"
            || evidence.decision != "confirm_review"
        {
            return Err(state_error(
                &review,
                "foreign or contradictory historical review context",
            ));
        }
    }
    inputs.insert("preflight-review".into(), bytes);
    Ok(inputs)
}

fn recovery_environment_digest(root: &Path) -> Result<Digest, ObserverError> {
    Ok(crate::RepositoryExecutionContext::capture(root)?
        .observe_environment_identity()?
        .environment_digest)
}

fn recovery_request_digest(request: &ActivationRecoveryRequest) -> Result<Digest, ObserverError> {
    let mut value = serde_json::to_value(request)
        .map_err(|error| state_error("recovery-request", error.to_string()))?;
    value
        .as_object_mut()
        .expect("typed request object")
        .remove("requestDigest");
    record_digest(&value, Path::new("recovery-request"))
}

fn build_activation_recovery_request(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
) -> Result<ActivationRecoveryRequest, ObserverError> {
    crate::validate_work_item_id(id)?;
    if activation_directory(root, id)
        .try_exists()
        .map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?
        || recovery_directory(root, id)
            .try_exists()
            .map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?
    {
        return Err(state_error(
            root,
            "existing or partial continuity evidence cannot be replaced by legacy recovery",
        ));
    }
    let history = read_work_item_contract_amendments(root, id)?;
    let contract =
        crate::read_json(&root.join(format!(".ai/work-items/active/{id}.contract.json")))?;
    let summary = crate::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))?;
    let boundary = legacy_activation_boundary(root, id, &history, &contract, &summary)?;
    let tail = history
        .last()
        .ok_or_else(|| state_error(root, "recovery journal is empty"))?;
    let store = recovery_store(root, runtime)?;
    let raw = recovery_raw_inputs(root, id, tail.sequence, &store)?;
    if serde_json::from_slice::<Value>(&raw["contract"])
        .ok()
        .as_ref()
        != Some(&contract)
        || serde_json::from_slice::<Value>(&raw["summary"])
            .ok()
            .as_ref()
            != Some(&summary)
    {
        return Err(state_error(
            root,
            "activation recovery inputs changed during observation",
        ));
    }
    let registration: cockpit_protocol::WorktreeRegistration =
        serde_json::from_slice(&raw["registration"])
            .map_err(|error| state_error(root, error.to_string()))?;
    let owner = observed_activation_owner(root)?;
    let head = cockpit_git::GitRepository::discover(root)
        .and_then(|git| git.topology())
        .map_err(|error| state_error(root, error.to_string()))?
        .head
        .ok_or_else(|| state_error(root, "missing recovery HEAD"))?;
    if registration.work_item_id != id
        || registration.repository_id.to_string() != crate::repository_id(root).to_string()
        || registration.contract_digest != record_digest(&contract, root)?
        || registration.worktree_path != owner.worktree_path
        || registration.branch != owner.branch
        || registration.head != head
        || registration.runtime.runtime_digest != runtime.runtime_digest
        || registration.runtime.runtime_version != runtime.runtime_version
        || store
            .environment_drift_pending(&cockpit_protocol::EnvironmentDriftRequest {
                schema_version: 1,
                work_item_id: id.into(),
                expected_generation: registration.generation,
            })
            .map_err(|error| state_error(root, error.to_string()))?
    {
        return Err(state_error(
            root,
            "activation recovery requires a current exact owner/Runtime registration without pending drift",
        ));
    }
    let mut request = ActivationRecoveryRequest {
        schema_version: 1, capability: ACTIVATION_CONTINUITY_CAPABILITY.into(),
        repository_id: crate::repository_id(root).to_string(), work_item_id: id.into(), owner,
        runtime: runtime.clone(), head, registration_generation: registration.generation,
        registration_digest: Digest::sha256_bytes(&raw["registration"]),
        contract_digest: record_digest(&contract, root)?, summary_digest: record_digest(&summary, root)?,
        repository_snapshot_digest: observed_inputs(root)?.0,
        environment_digest: recovery_environment_digest(root)?,
        journal_sequence: tail.sequence, journal_digest: tail.journal_digest.clone(),
        boundary_journal_digest: boundary.boundary_journal,
        before_activation_contract_digest: record_digest(&boundary.before, root)?,
        after_activation_contract_digest: record_digest(&boundary.after, root)?,
        checkpoint_contract_digest: boundary.checkpoint_contract,
        start_fact_digest: record_digest(&summary["lifecycleFacts"]["start"], root)?,
        differences: boundary.differences,
        raw_evidence_digests: raw.iter().map(|(name, bytes)| (name.clone(), Digest::sha256_bytes(bytes))).collect(),
        stage: "before_first_checkpoint".into(),
        retained_unknowns: vec!["historical_activation_argv_missing".into(), "historical_transition_authentication_unknown".into(), "human_identity_self_declared".into()],
        required_response: ACTIVATION_RECOVERY_REQUIRED_RESPONSE.into(),
        question: "Accept only this exact present baseline and enumerated differences with historical activation authentication unknown, for a new Contract preflight request? This does not approve Contract C or business actions.".into(),
        historical_transition_authentication: "unknown".into(), business_authority_granted: false,
        fresh_contract_review_required: true, request_digest: Digest::sha256_bytes(b"unsealed request"),
    };
    request.request_digest = recovery_request_digest(&request)?;
    Ok(request)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedActivationRecovery {
    record: ActivationRecoveryRecord,
    record_digest: Digest,
}

fn recovery_summary(previous: &Value, request: &ActivationRecoveryRequest, at: &str) -> Value {
    let mut summary = previous.clone();
    summary["preflightState"] = json!("not_run");
    summary["activationRecovery"] = json!({
        "schemaVersion":1, "requestDigest":request.request_digest, "recordedAt":at,
        "historicalTransitionAuthentication":"unknown", "businessAuthorityGranted":false,
        "freshContractReviewRequired":true,
    });
    summary
}

fn response_source_path(root: &Path, id: &str, relative: &str) -> Result<PathBuf, ObserverError> {
    let path = Path::new(relative);
    let prefix = PathBuf::from(format!(".ai/evidence/{id}"));
    if !path.starts_with(&prefix)
        || path.extension().is_none_or(|extension| extension != "json")
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(state_error(
            path,
            "recovery response source must be an exact own-WI evidence JSON path",
        ));
    }
    let full = root.join(path);
    let canonical = fs::canonicalize(&full).map_err(|source| ObserverError::Read {
        path: full.clone(),
        source,
    })?;
    if canonical != full || !crate::is_regular_non_symlink(&full)? {
        return Err(state_error(
            full,
            "recovery response source must not traverse symlinks",
        ));
    }
    Ok(full)
}

fn validate_recovery_response(
    root: &Path,
    id: &str,
    request: &ActivationRecoveryRequest,
    decision: &ActivationRecoveryDecision,
    bytes: &[u8],
) -> Result<(), ObserverError> {
    let source: ActivationRecoveryHumanResponseSource =
        serde_json::from_slice(bytes).map_err(|error| {
            state_error(
                root,
                format!("invalid newly supplied human response source: {error}"),
            )
        })?;
    if bytes.len() > 65536
        || decision.schema_version != 1
        || decision.decision_id != ACTIVATION_RECOVERY_DECISION_ID
        || decision.response != ACTIVATION_RECOVERY_REQUIRED_RESPONSE
        || decision.request_digest != request.request_digest
        || decision.assurance != ACTIVATION_RECOVERY_ASSURANCE
        || !decision.human_actor.starts_with("human:")
        || decision.human_actor.len() <= "human:".len()
        || decision.human_actor["human:".len()..].trim().is_empty()
        || decision.human_actor.trim() != decision.human_actor
        || decision.human_actor.chars().any(char::is_control)
        || decision.recorder_actor.trim().is_empty()
        || decision.recorder_actor.trim() != decision.recorder_actor
        || decision.recorder_actor.chars().any(char::is_control)
        || decision.human_actor == decision.recorder_actor
        || decision.reason.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&decision.responded_at).is_err()
        || decision.authority_source_digest != Digest::sha256_bytes(bytes)
        || source.schema_version != 1
        || source.kind != "human_activation_recovery_response_source"
        || !activation_response_source_matches!(
            source.request_digest => request.request_digest,
            source.response => decision.response,
            source.human_actor => decision.human_actor,
            source.responded_at => decision.responded_at
        )
        || source.provenance.trim().is_empty()
    {
        return Err(state_error(
            root,
            format!(
                "{id}: exact newly supplied present-baseline response is required; old review is not recovery authority"
            ),
        ));
    }
    Ok(())
}

pub(super) fn read_activation_recovery(
    root: &Path,
    id: &str,
    history: &[ContractAmendmentReceipt],
) -> Result<Option<ActivationRecoveryRecord>, ObserverError> {
    let directory = recovery_directory(root, id);
    if !continuity_record_directory(&directory)? {
        return Ok(None);
    }
    if !directory
        .join("prepared.json")
        .try_exists()
        .map_err(|source| ObserverError::Read {
            path: directory.clone(),
            source,
        })?
        || !directory
            .join("committed.json")
            .try_exists()
            .map_err(|source| ObserverError::Read {
                path: directory.clone(),
                source,
            })?
    {
        return Err(state_error(
            directory,
            "unresolved activation recovery transaction",
        ));
    }
    let prepared: PreparedActivationRecovery = read_typed_record(&directory.join("prepared.json"))?;
    let commit: ContinuityCommit = read_typed_record(&directory.join("committed.json"))?;
    let record = prepared.record;
    let request = &record.request;
    let invalid = || {
        state_error(
            &directory,
            "activation recovery record binding or retained evidence is invalid",
        )
    };
    let prefix_length = usize::try_from(request.journal_sequence).map_err(|_| invalid())?;
    if prefix_length == 0
        || prefix_length > history.len()
        || prepared.record_digest != record_digest(&record, &directory)?
        || commit.schema_version != 1
        || commit.prepared_digest != prepared.record_digest
        || chrono::DateTime::parse_from_rfc3339(&commit.recorded_at).is_err()
        || record.schema_version != 1
        || record.capability != ACTIVATION_CONTINUITY_CAPABILITY
        || request.schema_version != 1
        || request.capability != ACTIVATION_CONTINUITY_CAPABILITY
        || request.repository_id != crate::repository_id(root).to_string()
        || request.work_item_id != id
        || request.owner != observed_activation_owner(root)?
        || request.runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || request.runtime.runtime_version.trim().is_empty()
        || request.runtime.runtime_version == "0.2.105"
        || !crate::valid_git_object_id(&request.head)
        || request.registration_generation == 0
        || request.stage != "before_first_checkpoint"
        || request.required_response != ACTIVATION_RECOVERY_REQUIRED_RESPONSE
        || request.question.trim().is_empty()
        || request.retained_unknowns
            != [
                "historical_activation_argv_missing",
                "historical_transition_authentication_unknown",
                "human_identity_self_declared",
            ]
        || request.historical_transition_authentication != "unknown"
        || request.business_authority_granted
        || !request.fresh_contract_review_required
        || record.historical_transition_authentication != "unknown"
        || record.business_authority_granted
        || !record.fresh_contract_review_required
        || request.request_digest != recovery_request_digest(request)?
        || record.raw_evidence_snapshots.len() != prefix_length * 2 + 4
        || record.raw_evidence_snapshots.len() != request.raw_evidence_digests.len()
        || record.raw_evidence_snapshots.iter().any(|(name, bytes)| {
            request.raw_evidence_digests.get(name) != Some(&Digest::sha256_bytes(bytes))
        })
    {
        return Err(invalid());
    }
    let decode = |name: &str| -> Result<Value, ObserverError> {
        serde_json::from_slice(
            record
                .raw_evidence_snapshots
                .get(name)
                .ok_or_else(invalid)?,
        )
        .map_err(|_| invalid())
    };
    let contract = decode("contract")?;
    let summary = decode("summary")?;
    let registration: cockpit_protocol::WorktreeRegistration =
        serde_json::from_value(decode("registration")?).map_err(|_| invalid())?;
    let review = record
        .raw_evidence_snapshots
        .get("preflight-review")
        .ok_or_else(invalid)?;
    if !review.is_empty() {
        let evidence: cockpit_protocol::PreflightDecisionEvidence =
            serde_json::from_slice(review).map_err(|_| invalid())?;
        if evidence.schema_version != 1
            || evidence.repository_id != request.repository_id
            || evidence.work_item_id != id
            || evidence.decision_id != "contract-preflight-review"
            || evidence.decision != "confirm_review"
        {
            return Err(invalid());
        }
    }
    let boundary =
        legacy_activation_boundary(root, id, &history[..prefix_length], &contract, &summary)?;
    if record.previous_summary != summary
        || request.contract_digest != record_digest(&contract, &directory)?
        || request.summary_digest != record_digest(&summary, &directory)?
        || request.registration_digest
            != Digest::sha256_bytes(&record.raw_evidence_snapshots["registration"])
        || registration.work_item_id != id
        || registration.repository_id.to_string() != request.repository_id
        || registration.contract_digest != request.contract_digest
        || registration.head != request.head
        || registration.worktree_path != request.owner.worktree_path
        || registration.branch != request.owner.branch
        || registration.generation != request.registration_generation
        || registration.runtime.runtime_version != request.runtime.runtime_version
        || registration.runtime.runtime_digest != request.runtime.runtime_digest
        || registration.runtime.capability != cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY
        || registration.runtime.validate_candidate().is_err()
        || request.journal_digest != history[prefix_length - 1].journal_digest
        || request.boundary_journal_digest != boundary.boundary_journal
        || request.before_activation_contract_digest != record_digest(&boundary.before, &directory)?
        || request.after_activation_contract_digest != record_digest(&boundary.after, &directory)?
        || request.checkpoint_contract_digest != boundary.checkpoint_contract
        || request.start_fact_digest
            != record_digest(&summary["lifecycleFacts"]["start"], &directory)?
        || request.differences != boundary.differences
        || record.projected_summary_digest
            != record_digest(
                &recovery_summary(&summary, request, &record.recorded_at),
                &directory,
            )?
        || chrono::DateTime::parse_from_rfc3339(&record.recorded_at).is_err()
    {
        return Err(invalid());
    }
    for receipt in &history[..prefix_length] {
        for phase in ["prepared", "committed"] {
            let name = format!("amendment/{:08}.{phase}.json", receipt.sequence);
            if record.raw_evidence_snapshots.get(&name)
                != Some(&bound_raw_bytes(&amendment_record_path(
                    root,
                    id,
                    receipt.sequence,
                    phase,
                ))?)
            {
                return Err(invalid());
            }
        }
    }
    let source_path = response_source_path(root, id, &record.decision.authority_source_path)?;
    if bound_raw_bytes(&source_path)? != record.authority_source_bytes {
        return Err(invalid());
    }
    validate_recovery_response(
        root,
        id,
        request,
        &record.decision,
        &record.authority_source_bytes,
    )?;
    let current_summary =
        crate::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))?;
    let mut marker = current_summary["activationRecovery"].clone();
    let review_request = marker
        .as_object_mut()
        .and_then(|value| value.remove("reviewRequest"));
    if marker != recovery_summary(&summary, request, &record.recorded_at)["activationRecovery"]
        || review_request.as_ref().is_some_and(|binding| {
            binding.as_object().is_none_or(|object| object.len() != 3)
                || [
                    "contractDigest",
                    "preflightDecisionDigest",
                    "repositorySnapshotDigest",
                ]
                .iter()
                .any(|field| {
                    binding[*field]
                        .as_str()
                        .is_none_or(|value| value.parse::<Digest>().is_err())
                })
        })
    {
        return Err(state_error(
            directory,
            "activation recovery Summary projection is missing or mismatched",
        ));
    }
    Ok(Some(record))
}

pub fn plan_activation_recovery(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
) -> Result<ActivationRecoveryRequest, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let request = build_activation_recovery_request(&root, id, runtime)?;
    crate::require_current_action_admission(&root, id, RECOVERY_PLAN_ACTION, runtime)?;
    if request != build_activation_recovery_request(&root, id, runtime)? {
        return Err(state_error(
            root,
            "activation recovery request changed while planning",
        ));
    }
    Ok(request)
}

pub fn render_activation_recovery_prompt(
    request: &ActivationRecoveryRequest,
    language: &str,
) -> String {
    let (title, blocker, impact, differences, decision, next) =
        match cockpit_protocol::normalize_work_item_outcome_language(language) {
            "zh" => (
                "激活恢复等待决定",
                "无法核验历史激活，以下不确定事项仍保留",
                "当前 Contract 仍待复审，恢复请求不授予业务操作权限。",
                "本次请求列出的差异",
                "决定是否仅接受此请求绑定的当前基线和所列差异。接受时请提供实际回应及理由",
                "记录回应后，仍须运行新的 Contract 预检并复审。",
            ),
            "ja" => (
                "有効化の復旧に関する判断待ち",
                "過去の有効化を検証できず、次の不明事項が残っています",
                "現在の Contract は再審査待ちです。復旧要求によって業務操作は許可されません。",
                "この要求に記載された差分",
                "この要求に紐づく現在の基準と記載された差分のみを受け入れるか判断してください。承諾する場合は実際の回答と理由を提示してください",
                "回答の記録後、既存の手順で新しい Contract の事前審査を行います。",
            ),
            _ => (
                "Activation recovery requires a decision",
                "Historical activation could not be verified. These uncertainties remain",
                "The current Contract still requires review. This request grants no authority to perform work.",
                "Differences listed in this request",
                "Decide whether to accept only the present baseline and differences bound to this request. To accept, provide your actual response and reason",
                "After your response is recorded, the existing workflow requires a new Contract preflight review.",
            ),
        };
    format!(
        "{title} — {}\n{blocker}: {}\n{impact}\n{differences}: {}\n{decision}: {}\n{next}\n{}",
        request.work_item_id,
        request.retained_unknowns.join(", "),
        request
            .differences
            .iter()
            .map(|difference| difference.path.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        request.required_response,
        request.request_digest
    )
}

pub fn record_activation_recovery(
    root: &Path,
    id: &str,
    decision: &ActivationRecoveryDecision,
    runtime: &RuntimeContext,
) -> Result<ActivationRecoveryRecord, ObserverError> {
    record_activation_recovery_with_decision(root, id, runtime, |_, _| Ok(decision.clone()))
}

pub fn record_activation_recovery_from_input(
    root: &Path,
    id: &str,
    input: ActivationRecoveryRecordInput,
    runtime: &RuntimeContext,
) -> Result<ActivationRecoveryRecord, ObserverError> {
    record_activation_recovery_with_decision(root, id, runtime, |root, request| {
        if let Some(digest) = input.request_digest.clone() {
            return Ok(input.into_decision(digest));
        }
        let path = response_source_path(root, id, &input.authority_source_path)?;
        let bytes = bound_raw_bytes(&path)?;
        if bytes.len() > 65536 || Digest::sha256_bytes(&bytes) != input.authority_source_digest {
            return Err(state_error(
                &path,
                "recovery response source digest or size differs",
            ));
        }
        let source: ActivationRecoveryHumanResponseSource = serde_json::from_slice(&bytes)
            .map_err(|error| state_error(&path, format!("invalid recovery response: {error}")))?;
        if source.request_digest != request.request_digest {
            return Err(state_error(
                root,
                "stale activation recovery request; no write performed",
            ));
        }
        Ok(input.into_decision(source.request_digest))
    })
}

fn record_activation_recovery_with_decision(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
    resolve_decision: impl FnOnce(
        &Path,
        &ActivationRecoveryRequest,
    ) -> Result<ActivationRecoveryDecision, ObserverError>,
) -> Result<ActivationRecoveryRecord, ObserverError> {
    crate::validate_work_item_id(id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    crate::require_current_action_admission(&root, id, RECOVERY_RECORD_ACTION, runtime)?;
    let _lifecycle = crate::acquire_lifecycle_lock(&root, id)?;
    let store = recovery_store(&root, runtime)?;
    store
        .with_lock(|| {
            let operation = || -> Result<ActivationRecoveryRecord, ObserverError> {
                crate::require_current_action_admission(
                    &root,
                    id,
                    RECOVERY_RECORD_ACTION,
                    runtime,
                )?;
                let request = build_activation_recovery_request(&root, id, runtime)?;
                let decision = resolve_decision(&root, &request)?;
                if request.request_digest != decision.request_digest {
                    return Err(state_error(
                        &root,
                        "stale activation recovery request; no write performed",
                    ));
                }
                let source_path = response_source_path(&root, id, &decision.authority_source_path)?;
                let source = bound_raw_bytes(&source_path)?;
                validate_recovery_response(&root, id, &request, &decision, &source)?;
                let raw = recovery_raw_inputs(&root, id, request.journal_sequence, &store)?;
                let previous_summary: Value = serde_json::from_slice(&raw["summary"])
                    .map_err(|error| state_error(&root, error.to_string()))?;
                let at = crate::usage::lifecycle_now();
                let projected = recovery_summary(&previous_summary, &request, &at);
                let record = ActivationRecoveryRecord {
                    schema_version: 1,
                    capability: ACTIVATION_CONTINUITY_CAPABILITY.into(),
                    request: request.clone(),
                    decision,
                    previous_summary,
                    projected_summary_digest: record_digest(&projected, &root)?,
                    raw_evidence_snapshots: raw.clone(),
                    authority_source_bytes: source.clone(),
                    historical_transition_authentication: "unknown".into(),
                    business_authority_granted: false,
                    fresh_contract_review_required: true,
                    recorded_at: at,
                };
                if !activation_recovery_publication_matches!(
                    &request => &build_activation_recovery_request(&root, id, runtime)?,
                    &raw => &recovery_raw_inputs(&root, id, request.journal_sequence, &store)?,
                    &source => &bound_raw_bytes(&source_path)?
                ) {
                    return Err(state_error(
                        &root,
                        "activation recovery CAS changed before publication",
                    ));
                }
                let directory = recovery_directory(&root, id);
                let prepared = PreparedActivationRecovery {
                    record_digest: record_digest(&record, &root)?,
                    record: record.clone(),
                };
                write_immutable_record(&directory.join("prepared.json"), &prepared)?;
                durable_replace_json(
                    &root.join(format!(".ai/work-items/active/{id}.summary.json")),
                    &projected,
                )?;
                let current_raw = recovery_raw_inputs(&root, id, request.journal_sequence, &store)?;
                let current_head = cockpit_git::GitRepository::discover(&root)
                    .and_then(|git| git.topology())
                    .map_err(|error| state_error(&root, error.to_string()))?
                    .head;
                if crate::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))?
                    != projected
                    || raw
                        .iter()
                        .filter(|(name, _)| name.as_str() != "summary")
                        .any(|(name, bytes)| current_raw.get(name) != Some(bytes))
                    || source != bound_raw_bytes(&source_path)?
                    || observed_inputs(&root)?.0 != request.repository_snapshot_digest
                    || recovery_environment_digest(&root)? != request.environment_digest
                    || current_head.as_deref() != Some(request.head.as_str())
                    || observed_activation_owner(&root)? != request.owner
                {
                    return Err(state_error(
                        &root,
                        "activation recovery changed before commit; prepared state retained",
                    ));
                }
                write_immutable_record(
                    &directory.join("committed.json"),
                    &ContinuityCommit {
                        schema_version: 1,
                        prepared_digest: prepared.record_digest,
                        recorded_at: crate::usage::lifecycle_now(),
                    },
                )?;
                Ok(record)
            };
            operation()
                .map_err(|error| crate::CoordinationError::RecoveryRequired(error.to_string()))
        })
        .map_err(|error| state_error(&root, error.to_string()))
}

pub(crate) fn activation_recovery_request_if_needed(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
    history: &[ContractAmendmentReceipt],
    current: &Digest,
) -> Result<Option<ActivationRecoveryRequest>, ObserverError> {
    match validate_transition_chain(root, id, history, Some(current)) {
        Ok(()) => Ok(None),
        Err(error) => {
            if activation_directory(root, id).exists() || recovery_directory(root, id).exists() {
                return Err(error);
            }
            build_activation_recovery_request(root, id, runtime).map(Some)
        }
    }
}

pub(crate) fn activation_recovery_needs_fresh_review(
    root: &Path,
    id: &str,
    digest: &Digest,
    summary: &Value,
) -> Result<Option<(ActivationRecoveryRequest, bool)>, ObserverError> {
    let history = read_work_item_contract_amendments(root, id)?;
    let Some(record) = read_activation_recovery(root, id, &history)? else {
        return Ok(None);
    };
    let evidence = &summary["decisionEvidence"];
    let new_time = evidence["recordedAt"]
        .as_str()
        .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok());
    let record_time = chrono::DateTime::parse_from_rfc3339(&record.recorded_at)
        .map_err(|error| state_error(root, error.to_string()))?;
    let binding = &summary["activationRecovery"]["reviewRequest"];
    let preflight_generated = binding["contractDigest"] == json!(digest)
        && binding["preflightDecisionDigest"].is_string()
        && binding["preflightDecisionDigest"] != record.previous_summary["preflightDecisionDigest"];
    let fresh = preflight_generated
        && crate::governance_controls::preflight_decision_evidence_state(root, id, digest)
            == crate::governance_controls::PreflightDecisionEvidenceState::Valid
        && evidence != &record.previous_summary["decisionEvidence"]
        && evidence["preflightDecisionDigest"] == binding["preflightDecisionDigest"]
        && evidence["repositorySnapshotDigest"] == binding["repositorySnapshotDigest"]
        && new_time.is_some_and(|time| time >= record_time);
    Ok((!fresh).then_some((record.request, preflight_generated)))
}

pub(crate) fn observed_activation_owner(
    root: &Path,
) -> Result<ActivationOwnerBinding, ObserverError> {
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|error| state_error(root, error.to_string()))?;
    let topology = git
        .topology()
        .map_err(|error| state_error(root, error.to_string()))?;
    Ok(ActivationOwnerBinding {
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        common_directory_id: Digest::sha256_bytes(topology.common_dir.to_string_lossy().as_bytes()),
        branch: topology
            .branch
            .ok_or_else(|| state_error(root, "activation owner requires a named branch"))?,
    })
}
