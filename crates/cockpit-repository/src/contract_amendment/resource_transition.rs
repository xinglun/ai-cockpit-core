use super::{
    ActivationOwnerBinding, ActivationPathHistoryAnchor, AmendmentFailpoint, AmendmentPreparation,
    Contract, ContractAmendmentChange, ContractAmendmentOperation, ContractAmendmentRequest,
    Deserialize, Digest, ObserverError, Path, PathBuf, ResourceTransitionOwnerReview,
    RuntimeContext, Serialize, SummaryState, Value, ZERO_JOURNAL_DIGEST_SEED,
    activation_path_history_anchor, finish_prepared, json, load_history_with_predecessor,
    maybe_fail, native_owner_receipt_json, observed_activation_owner, observed_inputs,
    prepare_transaction, read_history_with_pending, read_typed_record,
    read_work_item_contract_amendments, record_digest, state_error, validate_transition_chain,
    write_immutable_record, write_prepared,
};

pub(crate) fn resource_transition_resource_preflight_binding(
    root: &Path,
    id: &str,
    current: &Digest,
) -> Result<Option<Value>, ObserverError> {
    let history = read_work_item_contract_amendments(root, id)?;
    let Some(resource) = history
        .iter()
        .rev()
        .find(|r| r.change_id.starts_with("native-resource-binding-"))
    else {
        return Ok(None);
    };
    validate_transition_chain(root, id, &history, Some(current))?;
    Ok(Some(
        json!({"contractDigest":current,"resourceJournalDigest":resource.journal_digest}),
    ))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResourceTransitionPreflightProof {
    repository_id: String,
    work_item_id: String,
    contract_digest: Digest,
    snapshot_digest: Digest,
    decision_digest: Digest,
    decision_value: Value,
    owner: ActivationOwnerBinding,
}
fn resource_transition_preflight_path(
    root: &Path,
    id: &str,
    digest: &Digest,
    snapshot: &Digest,
) -> PathBuf {
    root.join(".ai/evidence")
        .join(format!("{id}.resource-preflight"))
        .join(format!(
            "{}.{}.json",
            digest.to_string().trim_start_matches("sha256:"),
            snapshot.to_string().trim_start_matches("sha256:")
        ))
}
pub(crate) fn resource_transition_record_preflight_proof(
    root: &Path,
    id: &str,
    contract: &Digest,
    snapshot: &Digest,
    value: &Value,
) -> Result<(), ObserverError> {
    let digest = record_digest(value, root)?;
    let proof = ResourceTransitionPreflightProof {
        repository_id: crate::repository_id(root).to_string(),
        work_item_id: id.into(),
        contract_digest: contract.clone(),
        snapshot_digest: snapshot.clone(),
        decision_digest: digest.clone(),
        decision_value: value.clone(),
        owner: observed_activation_owner(root)?,
    };
    let path = resource_transition_preflight_path(root, id, &digest, snapshot);
    if path.exists()
        && resource_transition_verify_preflight_proof(
            root,
            id,
            contract,
            &digest,
            snapshot,
            &value["resourceTransition"],
        )
        .is_ok()
    {
        return Ok(());
    }
    write_immutable_record(&path, &proof)
}
pub(crate) fn resource_transition_verify_preflight_proof(
    root: &Path,
    id: &str,
    contract: &Digest,
    digest: &Digest,
    snapshot: &Digest,
    binding: &Value,
) -> Result<(), ObserverError> {
    let path = resource_transition_preflight_path(root, id, digest, snapshot);
    let proof: ResourceTransitionPreflightProof = read_typed_record(&path)?;
    if proof.repository_id != crate::repository_id(root).to_string()
        || proof.work_item_id != id
        || &proof.contract_digest != contract
        || &proof.snapshot_digest != snapshot
        || &proof.decision_digest != digest
        || record_digest(&proof.decision_value, &path)? != *digest
        || proof.decision_value["resourceTransition"] != *binding
    {
        return Err(state_error(
            path,
            "resource preflight proof identity mismatch",
        ));
    }
    let git =
        cockpit_git::GitRepository::discover(root).map_err(|e| state_error(root, e.to_string()))?;
    let head = git
        .topology()
        .map_err(|e| state_error(root, e.to_string()))?
        .head
        .ok_or_else(|| state_error(root, "resource preflight proof requires a HEAD"))?;
    let bytes = crate::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    let relative = format!(
        ".ai/evidence/{id}.resource-preflight/{}.{}.json",
        digest.to_string().trim_start_matches("sha256:"),
        snapshot.to_string().trim_start_matches("sha256:")
    );
    let anchor = activation_path_history_anchor(&git, &head, &path, &relative, &bytes)?;
    if anchor != ActivationPathHistoryAnchor::Committed {
        return Err(state_error(
            path,
            "resource preflight proof is foreign or unanchored",
        ));
    }
    Ok(())
}

pub(super) fn resource_transition_require_current_native_preflight(
    root: &Path,
    id: &str,
    contract: &Value,
    summary: &Value,
) -> Result<(), ObserverError> {
    let typed: Contract =
        serde_json::from_value(contract.clone()).map_err(|e| state_error(root, e.to_string()))?;
    let git =
        cockpit_git::GitRepository::discover(root).map_err(|e| state_error(root, e.to_string()))?;
    let snapshot = git
        .snapshot()
        .map_err(|e| state_error(root, e.to_string()))?;
    let mut raw =
        crate::governance_decision_for_pre_execution_boundary(root, &typed, &snapshot, None, None)?;
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    crate::material_review::apply_material_review_gate_to_decision(
        root,
        &typed,
        &summary_path,
        &mut raw,
    );
    let effective =
        crate::apply_current_preflight_review_evidence(root, &typed, raw.clone(), false, None)?;
    let mut value = serde_json::to_value(&raw).map_err(|e| state_error(root, e.to_string()))?;
    if let Some(request) = summary["activationRecovery"]["requestDigest"].as_str() {
        value = json!({"governanceDecision":value,"activationRecoveryRequestDigest":request});
    }
    if record_digest(&value, root)?.to_string()
        != summary["preflightDecisionDigest"]
            .as_str()
            .unwrap_or_default()
        || matches!(effective.state, cockpit_core::DecisionState::Red)
        || effective.review_state.as_deref() == Some("needs_human_confirmation")
    {
        return Err(state_error(
            root,
            "unreviewed checkpoint requires current native preflight with no pending human decision",
        ));
    }
    Ok(())
}

pub(super) fn resource_transition_valid_unreviewed_checkpoint(
    root: &Path,
    id: &str,
    contract: &Digest,
    summary: &Value,
    snapshot: &Digest,
) -> bool {
    summary["repositoryId"] == crate::repository_id(root).to_string()
        && summary["workItemId"] == id
        && summary["state"].as_str() == Some(SummaryState::Checkpointed.as_str())
        && summary["checkpointCount"] == 1
        && summary["checkpointContractDigest"] == contract.to_string()
        && summary["preflightContractDigest"] == contract.to_string()
        && summary["preflightRepositorySnapshotDigest"] == snapshot.to_string()
        && summary["preflightDecisionDigest"]
            .as_str()
            .is_some_and(|v| v.starts_with("sha256:"))
        && matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
        && summary["decisionEvidence"].is_null()
}

pub(super) fn resource_transition_validate_owner(
    root: &Path,
    id: &str,
    contract: &Digest,
    review: &ResourceTransitionOwnerReview,
) -> Result<(), ObserverError> {
    let owner = &review.owner;
    let value = serde_json::to_value(owner).map_err(|e| state_error(root, e.to_string()))?;
    let digest = record_digest(&value, root)?;
    let canonical = format!(".ai/decisions/{id}.preflight-review.json");
    let indexed = format!(
        ".ai/decisions/{id}.preflight-review.{}.json",
        digest.to_string().trim_start_matches("sha256:")
    );
    if (review.path != canonical && review.path != indexed)
        || review.digest != digest
        || native_owner_receipt_json(root, &review.path)? != value
        || owner.schema_version != 1
        || owner.decision_id != "contract-preflight-review"
        || owner.decision != "confirm_review"
        || owner.work_item_id != id
        || owner.repository_id != crate::repository_id(root).to_string()
        || owner.contract_digest != *contract
        || owner.recorded_by.trim().is_empty()
        || owner.reason.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&owner.recorded_at).is_err()
    {
        return Err(state_error(
            root,
            "resource transition owner review invalid",
        ));
    }
    let git =
        cockpit_git::GitRepository::discover(root).map_err(|e| state_error(root, e.to_string()))?;
    let head = git
        .topology()
        .map_err(|e| state_error(root, e.to_string()))?
        .head
        .ok_or_else(|| state_error(root, "owner review requires committed history"))?;
    let path = root.join(&review.path);
    let bytes = crate::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    let anchor = activation_path_history_anchor(&git, &head, &path, &review.path, &bytes)?;
    if anchor != ActivationPathHistoryAnchor::Committed {
        return Err(state_error(
            path,
            "resource owner review is not committed or owned by this checkout",
        ));
    }
    Ok(())
}
pub(super) fn resource_transition_capture_owner(
    root: &Path,
    id: &str,
    contract: &Digest,
    summary: &Value,
    snapshot: &Digest,
) -> Result<ResourceTransitionOwnerReview, ObserverError> {
    if summary["preflightContractDigest"] != contract.to_string()
        || summary["preflightRepositorySnapshotDigest"] != snapshot.to_string()
        || !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
    {
        return Err(state_error(
            root,
            "resource transition requires current preflight",
        ));
    }
    let owner: cockpit_protocol::PreflightDecisionEvidence =
        serde_json::from_value(summary["decisionEvidence"].clone())
            .map_err(|e| state_error(root, e.to_string()))?;
    if summary["preflightDecisionDigest"] != owner.preflight_decision_digest.to_string()
        || owner.repository_snapshot_digest != *snapshot
    {
        return Err(state_error(
            root,
            "resource transition owner review binding mismatch",
        ));
    }
    let value = serde_json::to_value(&owner).map_err(|e| state_error(root, e.to_string()))?;
    let digest = record_digest(&value, root)?;
    let canonical = format!(".ai/decisions/{id}.preflight-review.json");
    let path = if crate::is_regular_non_symlink(&root.join(&canonical))?
        && native_owner_receipt_json(root, &canonical)? == value
    {
        canonical
    } else {
        format!(
            ".ai/decisions/{id}.preflight-review.{}.json",
            digest.to_string().trim_start_matches("sha256:")
        )
    };
    let review = ResourceTransitionOwnerReview {
        owner,
        path,
        digest,
        transaction_owner: observed_activation_owner(root)?,
    };
    resource_transition_validate_owner(root, id, contract, &review)?;
    Ok(review)
}

pub(super) fn resource_transition_resource_request(request: &ContractAmendmentRequest) -> bool {
    request.change_id.starts_with("native-resource-binding-")
        && request.development_review.is_none()
        && request.changes.len() == 1
        && request.changes[0].path == "/resourceContext"
        && request.changes[0].operation == ContractAmendmentOperation::Set
}

pub(super) fn resource_transition_apply_resource(
    previous: &Value,
    request: &ContractAmendmentRequest,
) -> Result<Value, ObserverError> {
    if !resource_transition_resource_request(request)
        || record_digest(previous, Path::new("Contract"))? != request.expected_contract_digest
    {
        return Err(state_error("resource-binding", "request identity mismatch"));
    }
    let context: cockpit_protocol::ResourceFinalizationContext = serde_json::from_value(
        request.changes[0]
            .value
            .clone()
            .ok_or_else(|| state_error("resource-binding", "missing context"))?,
    )
    .map_err(|e| state_error("resource-binding", e.to_string()))?;
    cockpit_protocol::validate_resource_finalization_context(&context)
        .map_err(|e| state_error("resource-binding", e.to_string()))?;
    let old: Contract = serde_json::from_value(previous.clone())
        .map_err(|e| state_error("resource-binding", e.to_string()))?;
    if old
        .resource_context
        .as_ref()
        .is_some_and(|v| v != &context && !v.is_provisional())
    {
        return Err(state_error("resource-binding", "existing binding"));
    }
    let mut next = previous.clone();
    next["resourceContext"] = serde_json::to_value(context)
        .map_err(|e| state_error("resource-binding", e.to_string()))?;
    let typed: Contract = serde_json::from_value(next.clone())
        .map_err(|e| state_error("resource-binding", e.to_string()))?;
    typed
        .validate()
        .map_err(|e| state_error("resource-binding", e.join("; ")))?;
    Ok(next)
}

pub(crate) fn resource_transition_pending_retry_transition_matches(
    root: &Path,
    id: &str,
    summary: &Value,
    predecessor: &Digest,
    current: &Digest,
) -> Result<bool, ObserverError> {
    let (history, pending) = read_history_with_pending(root, id)?;
    let Some(pending) = pending else {
        return Ok(false);
    };
    let data = &pending.prepared;
    if !resource_transition_resource_request(&data.request)
        || summary["recoveryRetryPending"] != true
        || &data.new_contract_digest != current
        || record_digest(summary, root)? != data.previous_summary_digest
        || observed_inputs(root)?.0 != data.repository_snapshot_digest
    {
        return Ok(false);
    }
    let old_binding = summary["recoveryRetryContractDigest"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| predecessor.to_string());
    if old_binding != data.previous_contract_digest.to_string() {
        return Ok(false);
    }
    validate_transition_chain(root, id, &history, Some(&data.previous_contract_digest))?;
    if predecessor != &data.previous_contract_digest {
        let (lineage, lineage_pending, candidate) =
            load_history_with_predecessor(root, id, true, Some(predecessor))?;
        if lineage_pending.as_ref().map(|v| &v.prepared_digest) != Some(&pending.prepared_digest)
            || lineage
                .last()
                .is_none_or(|tail| tail.new_contract_digest != data.previous_contract_digest)
        {
            return Ok(false);
        }
        let Some(candidate) = candidate else {
            return Ok(false);
        };
        if record_digest(&candidate.contract, root)? != *predecessor
            || candidate.contract["repositoryId"] != crate::repository_id(root).to_string()
            || candidate.contract["workItemId"] != id
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn resource_transition_bind_resource_locked(
    root: &Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    if runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || runtime.runtime_version.trim().is_empty()
    {
        return Err(state_error(root, "invalid Runtime identity"));
    }
    let (history, pending) = read_history_with_pending(root, id)?;
    if let Some(pending) = pending {
        let data = &pending.prepared;
        if !resource_transition_resource_request(&data.request)
            || data.request.changes[0].value.as_ref()
                != Some(
                    &serde_json::to_value(context).map_err(|e| state_error(root, e.to_string()))?,
                )
            || &data.runtime != runtime
        {
            return Err(state_error(
                root,
                "pending resource binding transaction identity mismatch",
            ));
        }
        validate_transition_chain(root, id, &history, Some(&data.previous_contract_digest))?;
        finish_prepared(root, &pending)?;
        return Ok(());
    }
    let path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary = crate::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))?;
    crate::validate_contract_amendment_revalidation_ready(root, id, &summary)?;
    let previous = crate::read_json(&path)?;
    let digest = record_digest(&previous, &path)?;
    validate_transition_chain(root, id, &history, Some(&digest))?;
    if previous["resourceContext"]
        == serde_json::to_value(context).map_err(|e| state_error(root, e.to_string()))?
    {
        return Ok(());
    }
    if crate::governance_controls::preflight_decision_evidence_state(root, id, &digest)
        != crate::governance_controls::PreflightDecisionEvidenceState::Valid
        && !(history.is_empty()
            && resource_transition_valid_unreviewed_checkpoint(
                root,
                id,
                &digest,
                &summary,
                &observed_inputs(root)?.0,
            ))
    {
        return Err(state_error(
            root,
            "resource binding requires current reviewed Contract or exact initial checkpoint",
        ));
    }
    let request = ContractAmendmentRequest {
        schema_version: 1,
        change_id: format!("native-resource-binding-{}", history.len() + 1),
        expected_contract_digest: digest,
        reason: "bind exact provider resource".into(),
        changes: vec![ContractAmendmentChange {
            path: "/resourceContext".into(),
            operation: ContractAmendmentOperation::Set,
            value: Some(
                serde_json::to_value(context).map_err(|e| state_error(root, e.to_string()))?,
            ),
        }],
        development_review: None,
    };
    let next = resource_transition_apply_resource(&previous, &request)?;
    let previous_journal_digest = history
        .last()
        .map(|r| r.journal_digest.clone())
        .unwrap_or_else(|| Digest::sha256_bytes(ZERO_JOURNAL_DIGEST_SEED));
    let prepared = prepare_transaction(
        root,
        AmendmentPreparation {
            work_item_id: id,
            request: &request,
            runtime,
            previous_contract: previous,
            new_contract: next,
            previous_summary: &summary,
            previous_journal_digest,
            sequence: history.len() as u64 + 1,
            legacy_input_digest: None,
        },
    )?;
    write_prepared(root, &prepared)?;
    maybe_fail(AmendmentFailpoint::Prepared)?;
    finish_prepared(root, &prepared)?;
    Ok(())
}
