use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrdinarySuccessorState {
    Pending,
    Retired,
    Closed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredecessorBinding {
    IndependentlyClosed,
    RequiresSelectedSuccessorClose,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verification {
    Absent,
    BoundFailed,
    BoundPassed,
    Invalid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseRecord {
    Absent,
    BoundVerified,
    Invalid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuccessorEvidence {
    Active {
        terminal_markers: bool,
        verification: Verification,
        close: CloseRecord,
    },
    Archived {
        archive_bound: bool,
        verification: Verification,
        close: CloseRecord,
    },
    Retired {
        retirement_and_archive_bound: bool,
        close: CloseRecord,
    },
}

pub fn classify(
    predecessor: Option<PredecessorBinding>,
    successor: SuccessorEvidence,
) -> Option<OrdinarySuccessorState> {
    let predecessor = predecessor?;
    let independently_closed = predecessor == PredecessorBinding::IndependentlyClosed;
    match successor {
        SuccessorEvidence::Active {
            terminal_markers: false,
            verification:
                Verification::Absent | Verification::BoundFailed | Verification::BoundPassed,
            close: CloseRecord::Absent,
        }
        | SuccessorEvidence::Archived {
            archive_bound: true,
            verification: Verification::BoundPassed,
            close: CloseRecord::Absent,
        } if independently_closed => Some(OrdinarySuccessorState::Pending),
        SuccessorEvidence::Retired {
            retirement_and_archive_bound: true,
            close: CloseRecord::Absent,
        } if independently_closed => Some(OrdinarySuccessorState::Retired),
        SuccessorEvidence::Archived {
            archive_bound: true,
            verification: Verification::BoundPassed,
            close: CloseRecord::BoundVerified,
        } => Some(OrdinarySuccessorState::Closed),
        _ => None,
    }
}

fn idempotent_resource_close_is_valid(
    root: &std::path::Path,
    work_item_id: &str,
    repository_id: &str,
    close: &serde_json::Value,
) -> bool {
    use serde_json::{Value, json};

    let status = |path: &std::path::Path| -> Result<Value, String> {
        super::documentation_status::regular_json(path).map_err(|error| error.to_string())
    };
    let archive = root.join(".ai/work-items/archive");
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let contract = match status(&contract_path) {
        Ok(value) => value,
        Err(_) => {
            return false;
        }
    };
    let context = &contract["resourceContext"];
    let Some(context_fields) = context.as_object() else {
        return false;
    };
    let required_context = [
        "baseBranch",
        "baseRemote",
        "branch",
        "provider",
        "pullRequest",
        "worktree",
    ];
    if context_fields.len() != required_context.len()
        || required_context.iter().any(|field| {
            context
                .get(*field)
                .and_then(Value::as_str)
                .is_none_or(|value| {
                    let value = value.trim();
                    value.is_empty()
                        || value == "unknown"
                        || value == "pending"
                        || value.starts_with("pending:")
                })
        })
    {
        return false;
    }
    let finalization_relative = format!(".ai/decisions/{work_item_id}.finalize.json");
    let finalization = match status(&root.join(&finalization_relative)) {
        Ok(value) => value,
        Err(_) => {
            return false;
        }
    };
    let fully_deleted =
        json!({"branch": "deleted", "pullRequest": "merged", "worktree": "removed"});
    let pull_request = &finalization["pullRequest"];
    let branch = &finalization["branch"];
    let worktree = &finalization["worktree"];
    let nonempty = |value: &Value| value.as_str().is_some_and(|text| !text.trim().is_empty());
    let has_reference = |record: &Value, reference: &str| {
        record["evidenceRefs"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(reference)))
    };
    let valid_revision = |value: &Value| {
        value.as_str().is_some_and(|revision| {
            matches!(revision.len(), 40 | 64)
                && revision
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
    };
    let valid_finalization_observation = finalization["schemaVersion"].as_u64() == Some(1)
        && finalization["postMergeSync"].is_null()
        && finalization["before"] == fully_deleted
        && finalization["after"] == fully_deleted
        && finalization["result"]
            == json!({"disposition": "deleted", "failureCodes": [], "unknownCodes": []})
        && pull_request["number"]
            .as_u64()
            .is_some_and(|number| number > 0)
        && ![
            "actor",
            "authoritySource",
            "reason",
            "timestamp",
            "operationId",
            "receiptId",
            "runtimeVersion",
        ]
        .iter()
        .any(|field| !nonempty(&finalization[*field]))
        && super::valid_sha256_digest(finalization["runtimeDigest"].as_str().unwrap_or_default());
    let valid_close_head = (close["resourceFinalizationSequence"].as_i64() == Some(0)
        || close["resourceFinalizationSequence"].as_u64() == Some(0))
        && close["resourceFinalizationHeadPath"] == finalization_relative
        && cockpit_protocol::digest_json(&finalization)
            .map(|digest| digest.to_string())
            .ok()
            .as_deref()
            == close["resourceFinalizationHeadDigest"].as_str()
        && has_reference(
            close.get("structuredDecision").unwrap_or(&Value::Null),
            &finalization_relative,
        );
    let valid_resource_identity = ["baseRevision", "headRevision", "mergeCommit"]
        .iter()
        .all(|field| valid_revision(&pull_request[*field]))
        && pull_request["url"] == context["pullRequest"]
        && pull_request["baseBranch"] == context["baseBranch"]
        && pull_request["baseRemote"] == context["baseRemote"]
        && finalization["provider"] == context["provider"]
        && finalization["resourceContext"] == *context
        && branch.is_object()
        && branch["name"] == context["branch"]
        && branch["remote"] == context["baseRemote"]
        && branch["headRevision"] == pull_request["headRevision"]
        && worktree.is_object()
        && worktree["branch"] == context["branch"]
        && worktree["path"] == context["worktree"]
        && nonempty(&worktree["worktreeId"])
        && worktree["headRevision"] == pull_request["headRevision"];
    if !valid_finalization_observation {
        return false;
    }
    if !valid_close_head {
        return false;
    }
    if !valid_resource_identity {
        return false;
    }
    let Some(contract_base) = contract["baseRevision"].as_str() else {
        return false;
    };
    if !valid_revision(&contract["baseRevision"])
        || if finalization["contractBaseRevision"].is_null() {
            pull_request["baseRevision"] != contract_base
        } else {
            finalization["contractBaseRevision"] != contract_base
                || !nonempty(&pull_request["baseRevision"])
        }
    {
        return false;
    }
    let Ok(contract_bytes) = super::read_governance_bytes(&contract_path) else {
        return false;
    };
    let contract_digest = cockpit_core::Digest::sha256_bytes(&contract_bytes);
    if finalization["workItemId"] != work_item_id
        || finalization["repositoryId"] != repository_id
        || finalization["contractDigest"] != contract_digest.to_string()
    {
        return false;
    }
    let protocol_fields = [
        "schemaVersion",
        "receiptId",
        "operationId",
        "repositoryId",
        "workItemId",
        "runtimeVersion",
        "runtimeDigest",
        "provider",
        "pullRequest",
        "branch",
        "worktree",
        "before",
        "after",
        "result",
        "actor",
        "authoritySource",
        "reason",
        "timestamp",
        "contractDigest",
        "contractBaseRevision",
        "resourceContext",
        "postMergeSync",
    ];
    let mut protocol_value = finalization.clone();
    let Some(protocol_object) = protocol_value.as_object_mut() else {
        return false;
    };
    protocol_object.retain(|key, _| protocol_fields.contains(&key.as_str()));
    let Ok(receipt) =
        serde_json::from_value::<cockpit_protocol::ResourceFinalizationReceipt>(protocol_value)
    else {
        return false;
    };
    let Ok(context) =
        serde_json::from_value::<cockpit_protocol::ResourceFinalizationContext>(context.clone())
    else {
        return false;
    };
    if cockpit_protocol::validate_resource_finalization_receipt_for(
        &receipt,
        repository_id,
        work_item_id,
        Some(&contract_digest),
        Some(&context),
    )
    .is_err()
    {
        return false;
    }
    let decisions = root.join(".ai/decisions");
    let Ok(entries) = std::fs::read_dir(decisions) else {
        return false;
    };
    if entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name != format!("{work_item_id}.finalize.json")
            && name.starts_with(&format!("{work_item_id}.finalize."))
            && name.ends_with(".json")
    }) {
        return false;
    }
    let summary = match status(&archive.join(format!("{work_item_id}.summary.json"))) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let verification_relative = format!(".ai/evidence/{work_item_id}.verification.json");
    let verification = match status(&root.join(&verification_relative)) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let receipt = &verification["receipt"];
    let plan = &receipt["planReceipt"];
    let snapshot = &verification["repositorySnapshotDigest"];
    let contract_digest = &verification["contractDigest"];
    if verification["passed"] != true
        || verification["workItemId"] != work_item_id
        || verification["repositoryId"] != repository_id
        || !contract_digest.is_string()
        || !["checkpointContractDigest", "preflightContractDigest"]
            .iter()
            .any(|field| &summary[*field] == contract_digest)
        || !snapshot.is_string()
        || ![
            "checkpointRepositorySnapshotDigest",
            "preflightRepositorySnapshotDigest",
        ]
        .iter()
        .any(|field| &summary[*field] == snapshot)
        || receipt["passed"] != true
        || receipt["workItemId"] != work_item_id
        || receipt["repositoryId"] != repository_id
        || cockpit_protocol::digest_json(receipt)
            .map(|digest| digest.to_string())
            .ok()
            .as_deref()
            != verification["receiptDigest"].as_str()
        || plan["workItemId"] != work_item_id
        || plan["repositoryId"] != repository_id
        || plan["repositorySnapshotDigest"] != *snapshot
    {
        return false;
    }
    let Some(report) = close.get("finalReport") else {
        return false;
    };
    let structured = &close["structuredDecision"];
    !(close["workItemId"] != work_item_id
        || close["repositoryId"] != repository_id
        || close["state"] != "closed"
        || close["decisionState"] != "confirmed"
        || !matches!(
            close["humanDecision"].as_str(),
            Some("approved" | "confirmed")
        )
        || structured["decision"] != close["humanDecision"]
        || ["actor", "authoritySource", "reason", "decidedAt"]
            .iter()
            .any(|field| !nonempty(&structured[*field]))
        || cockpit_protocol::digest_json(report)
            .map(|digest| digest.to_string())
            .ok()
            .as_deref()
            != close["finalReportDigest"].as_str()
        || report["status"] != "verified"
        || report["humanStatusColor"] != "green"
        || report["bindings"]["workItemId"] != work_item_id
        || report["bindings"]["repositoryId"] != repository_id
        || report["bindings"]["repositorySnapshotDigest"] != *snapshot
        || !has_reference(&report["bindings"], &verification_relative)
        || !has_reference(structured, &verification_relative))
}

fn resource_terminal_is_valid(
    root: &std::path::Path,
    work_item_id: &str,
    repository_id: &str,
    close: &serde_json::Value,
) -> bool {
    match super::validate_promotion_terminal(root, work_item_id) {
        Ok(terminal) => serde_json::to_value(terminal)
            .ok()
            .is_some_and(|value| value["finalizationPath"].as_str().is_some()),
        Err(_) => idempotent_resource_close_is_valid(root, work_item_id, repository_id, close),
    }
}

fn verified_resource_close_record_is_valid(
    root: &std::path::Path,
    work_item_id: &str,
    repository_id: &str,
    close: &serde_json::Value,
) -> Result<bool, String> {
    use serde_json::Value;

    let archive = root.join(".ai/work-items/archive");
    let summary = super::documentation_status::regular_json(
        &archive.join(format!("{work_item_id}.summary.json")),
    )?;
    if summary["checkpointCount"].as_u64() != Some(1)
        || summary["state"].as_str() != Some(SummaryState::FinishReady.as_str())
        || summary["preflightState"] != "green"
    {
        return Ok(false);
    }
    let contract = super::documentation_status::regular_json(
        &archive.join(format!("{work_item_id}.contract.json")),
    )?;
    let verification = super::documentation_status::regular_json(
        &root.join(format!(".ai/evidence/{work_item_id}.verification.json")),
    )?;
    let snapshot = super::documentation_status::verify_archived_documentation_verification(
        root,
        work_item_id,
        repository_id,
    )?;
    let contract_digest =
        cockpit_protocol::digest_json(&contract).map_err(|error| error.to_string())?;
    let verification_relative = format!(".ai/evidence/{work_item_id}.verification.json");
    let report = &close["finalReport"];
    let bindings = &report["bindings"];
    let structured = &close["structuredDecision"];
    let human_decision = close["humanDecision"].as_str();
    let nonempty = |value: &Value| value.as_str().is_some_and(|text| !text.trim().is_empty());
    let has_reference = |record: &Value, reference: &str| {
        record["evidenceRefs"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(reference)))
    };
    Ok(verification["workItemId"] == work_item_id
        && verification["repositoryId"] == repository_id
        && verification["contractDigest"] == contract_digest.to_string()
        && verification["runtimeDigest"]
            .as_str()
            .is_some_and(super::valid_sha256_digest)
        && verification["receipt"]["runtimeDigest"] == verification["runtimeDigest"]
        && close["workItemId"] == work_item_id
        && close["repositoryId"] == repository_id
        && close["state"] == "closed"
        && close["decisionState"] == "confirmed"
        && matches!(human_decision, Some("approved" | "confirmed"))
        && structured["decision"].as_str() == human_decision
        && ["actor", "authoritySource", "reason", "decidedAt"]
            .iter()
            .all(|field| nonempty(&structured[*field]))
        && report.is_object()
        && cockpit_protocol::digest_json(report)
            .map(|digest| digest.to_string())
            .ok()
            .as_deref()
            == close["finalReportDigest"].as_str()
        && report["status"] == "verified"
        && report["humanStatusColor"] == "green"
        && bindings["workItemId"] == work_item_id
        && bindings["repositoryId"] == repository_id
        && bindings["repositorySnapshotDigest"] == snapshot
        && has_reference(bindings, &verification_relative))
}

pub fn selected_attempt_matches(
    root: &std::path::Path,
    predecessor: &str,
    repository_id: &str,
    evidence_refs: &[String],
) -> Result<bool, String> {
    use serde_json::Value;

    super::validate_work_item_id(predecessor).map_err(|error| error.to_string())?;
    let prefix = format!(".ai/evidence/{predecessor}.verification-attempt.");
    let outcome = format!(".ai/work-items/archive/{predecessor}.outcome.json");
    let mut candidates = evidence_refs.iter().filter_map(|reference| {
        let suffix = reference.strip_prefix(&prefix)?.strip_suffix(".json")?;
        let digest = format!("sha256:{suffix}");
        super::valid_sha256_digest(&digest).then_some((reference, digest))
    });
    let Some((selected, digest)) = candidates.next() else {
        return Ok(false);
    };
    if candidates.next().is_some() || !evidence_refs.contains(&outcome) {
        return Ok(false);
    }
    let read = |relative: &str| -> Result<Option<Value>, String> {
        let Some(bytes) = super::legacy_closeout_source::optional_read(root, relative)
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        if bytes.len() > 1_048_576 {
            return Err(format!("{relative}: evidence exceeds 1 MiB"));
        }
        super::reject_duplicate_json_keys(&bytes)
            .map_err(|error| format!("{relative}: {error}"))?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| format!("{relative}: {error}"))
    };
    let Some(attempt) = read(selected)? else {
        return Ok(false);
    };
    let Some(formal) = read(&format!(".ai/evidence/{predecessor}.verification.json"))? else {
        return Ok(false);
    };
    let Some(contract) = read(&format!(
        ".ai/work-items/archive/{predecessor}.contract.json"
    ))?
    else {
        return Ok(false);
    };
    let canonical_digest = |value| {
        cockpit_protocol::digest_json(value)
            .map(|digest| digest.to_string())
            .map_err(|error| error.to_string())
    };
    Ok(formal["workItemId"] == predecessor
        && formal["repositoryId"] == repository_id
        && formal["passed"] == true
        && contract["workItemId"] == predecessor
        && contract["repositoryId"] == repository_id
        && ["repositorySnapshotDigest", "runtimeDigest"]
            .into_iter()
            .all(|key| formal[key].as_str().is_some_and(super::valid_sha256_digest))
        && attempt["schemaVersion"].as_u64() == Some(1)
        && attempt["protocolVersion"].as_u64() == Some(1)
        && attempt["kind"] == "verification_attempt"
        && attempt["attemptId"] == digest
        && attempt["state"] == "execution_completed"
        && attempt["passed"] == true
        && attempt["workItemId"] == predecessor
        && attempt["repositoryId"] == repository_id
        && attempt["contractDigest"] == canonical_digest(&contract)?
        && attempt["repositorySnapshotDigest"] == formal["repositorySnapshotDigest"]
        && attempt["runtimeDigest"] == formal["runtimeDigest"]
        && attempt["receipt"].is_object()
        && formal["receiptDigest"] == canonical_digest(&attempt["receipt"])?)
}

pub fn read_direct_lineage(
    root: &std::path::Path,
    predecessor: &str,
    repository_id: &str,
    selected_recovery: &std::path::Path,
) -> Result<Option<OrdinarySuccessorState>, String> {
    Ok(
        read_direct_lineage_with_successor(root, predecessor, repository_id, selected_recovery)?
            .map(|(state, _)| state),
    )
}

pub fn read_direct_lineage_with_successor(
    root: &std::path::Path,
    predecessor: &str,
    repository_id: &str,
    selected_recovery: &std::path::Path,
) -> Result<Option<(OrdinarySuccessorState, String)>, String> {
    use super::documentation_status as status;
    use super::historical_compatibility::{
        read_and_validate_recovery_decision, recovery_decision_candidate_paths,
    };

    super::validate_work_item_id(predecessor).map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    status::verify_archived_bundle(&root, predecessor, repository_id)?;
    let parent_archive = format!(".ai/work-items/archive/{predecessor}");
    let parent_close = format!(".ai/decisions/{predecessor}.close.json");
    let close = status::regular_json(&root.join(&parent_close))?;
    let verification = format!(".ai/evidence/{predecessor}.verification.json");
    let Some(references) = close["structuredDecision"]["evidenceRefs"].as_array() else {
        return Ok(None);
    };
    if close["ordinaryCleanupBinding"].is_null()
        || !references
            .iter()
            .any(|reference| reference == &verification)
    {
        return Ok(None);
    }
    let (candidates, _) = recovery_decision_candidate_paths(&root, predecessor, true)
        .map_err(|error| error.to_string())?;
    let selected = root.join(selected_recovery);
    let read_candidate = |path: &std::path::Path| {
        read_and_validate_recovery_decision(
            &root,
            predecessor,
            path,
            None,
            &root.join(format!("{parent_archive}.contract.json")),
            &root.join(format!("{parent_archive}.summary.json")),
        )
        .map_err(|error| error.to_string())
    };
    let selected_decision = if candidates.contains(&selected) {
        Some(read_candidate(&selected)?)
    } else {
        None
    };
    status::verify_closed_documentation_successor(&root, predecessor, repository_id)?;
    let Some(decision) = selected_decision else {
        return Ok(None);
    };
    for path in candidates.iter().filter(|path| *path != &selected) {
        if read_candidate(path)?.decision != "retry" {
            return Ok(None);
        }
    }
    if decision.repository_id != repository_id
        || decision.decision != "successor"
        || !decision.evidence_refs.contains(&parent_close)
        || !decision
            .evidence_refs
            .contains(&format!("{parent_archive}.archive.json"))
    {
        return Ok(None);
    }
    let Some(successor) = decision.successor_work_item_id.as_deref() else {
        return Ok(None);
    };
    super::validate_work_item_id(successor).map_err(|error| error.to_string())?;
    if successor == predecessor {
        return Ok(None);
    }
    let mut phases = Vec::new();
    for phase in ["active", "archive"] {
        let prefix = format!(".ai/work-items/{phase}/{successor}");
        let contract_path = root.join(format!("{prefix}.contract.json"));
        let summary_path = root.join(format!("{prefix}.summary.json"));
        let contract = status::file_is_present(&contract_path)?;
        let summary = status::file_is_present(&summary_path)?;
        if contract != summary {
            return Ok(None);
        }
        if contract {
            phases.push((phase, contract_path, summary_path));
        }
    }
    let [(phase, contract_path, summary_path)] = phases.as_slice() else {
        return Ok(None);
    };
    if status::bound_pending_recovery_successor(&root, predecessor, repository_id, &decision)?
        .as_deref()
        != Some(successor)
    {
        return Ok(None);
    }
    let contract = status::regular_json(contract_path)?;
    let summary = status::regular_json(summary_path)?;
    let Some(edge) = selected_recovery.to_str() else {
        return Ok(None);
    };
    if contract["recoveryDecisionPath"] != edge || summary["recoveryDecisionPath"] != edge {
        return Ok(None);
    }

    let close_present =
        status::file_is_present(&root.join(format!(".ai/decisions/{successor}.close.json")))?;
    let retirement_present =
        status::file_is_present(&root.join(format!(".ai/decisions/{successor}.retirement.json")))?;
    let observation = match *phase {
        "active" if !close_present && !retirement_present => {
            if status::file_is_present(
                &root.join(format!(".ai/evidence/{successor}.verification.json")),
            )? {
                return Ok(None);
            }
            let terminal_markers = [&contract, &summary].iter().any(|record| {
                [
                    "state",
                    "lifecycleState",
                    "lifecyclePhase",
                    "archiveState",
                    "closeState",
                ]
                .into_iter()
                .filter_map(|key| record[key].as_str())
                .any(|value| {
                    matches!(
                        value.to_ascii_lowercase().as_str(),
                        "archived"
                            | "closed"
                            | "complete"
                            | "completed"
                            | "implemented"
                            | "recovered"
                            | "terminal"
                    )
                })
            });
            SuccessorEvidence::Active {
                terminal_markers,
                verification: Verification::Absent,
                close: CloseRecord::Absent,
            }
        }
        "archive" if !close_present && retirement_present => {
            let manifest = status::regular_json(
                &root.join(format!(".ai/work-items/archive/{successor}.archive.json")),
            )?;
            if manifest["state"] != "replaced"
                || !status::validate_retirement_projection(&root, successor, "", false)?
            {
                return Ok(None);
            }
            SuccessorEvidence::Retired {
                retirement_and_archive_bound: true,
                close: CloseRecord::Absent,
            }
        }
        "archive" if !retirement_present => {
            let close = if close_present {
                let decision = status::regular_json(
                    &root.join(format!(".ai/decisions/{successor}.close.json")),
                )?;
                if super::ordinary_cleanup_binding_from_decision(
                    &root,
                    successor,
                    repository_id,
                    &decision,
                )
                .map_err(|error| error.to_string())?
                .is_none()
                {
                    return Ok(None);
                }
                status::verify_closed_documentation_successor(&root, successor, repository_id)?;
                CloseRecord::BoundVerified
            } else {
                status::verify_archived_bundle(&root, successor, repository_id)?;
                status::verify_archived_documentation_verification(
                    &root,
                    successor,
                    repository_id,
                )?;
                CloseRecord::Absent
            };
            SuccessorEvidence::Archived {
                archive_bound: true,
                verification: Verification::BoundPassed,
                close,
            }
        }
        _ => return Ok(None),
    };
    Ok(
        classify(Some(PredecessorBinding::IndependentlyClosed), observation)
            .map(|state| (state, successor.to_owned())),
    )
}

pub fn read_unbound_resource_lineage_with_successor(
    root: &std::path::Path,
    predecessor: &str,
    repository_id: &str,
    selected_recovery: &std::path::Path,
    expected_recovery: &serde_json::Value,
) -> Result<Option<(OrdinarySuccessorState, String)>, String> {
    use chrono::{DateTime, FixedOffset};
    use serde_json::Value;

    super::validate_work_item_id(predecessor).map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let status = super::documentation_status::regular_json;
    let parent_archive = format!(".ai/work-items/archive/{predecessor}");
    super::documentation_status::verify_archived_bundle(&root, predecessor, repository_id)?;

    let selected_relative = selected_recovery
        .to_str()
        .filter(|value| {
            let path = std::path::Path::new(value);
            !path.is_absolute()
                && path.parent() == Some(std::path::Path::new(".ai/decisions"))
                && path
                    .components()
                    .all(|component| matches!(component, std::path::Component::Normal(_)))
        })
        .ok_or_else(|| "selected recovery path is not repository-relative".to_owned())?;
    let expected_name = format!("{predecessor}.recovery.json");
    let expected_prefix = format!("{predecessor}.recovery.");
    let selected_name = std::path::Path::new(selected_relative)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if selected_name != expected_name
        && !(selected_name.starts_with(&expected_prefix) && selected_name.ends_with(".json"))
    {
        return Ok(None);
    }

    let selected_path = root.join(selected_relative);
    let selected_value = status(&selected_path)?;
    if &selected_value != expected_recovery {
        return Ok(None);
    }
    let (recovery_paths, _) = super::historical_compatibility::recovery_decision_candidate_paths(
        &root,
        predecessor,
        true,
    )
    .map_err(|error| error.to_string())?;
    if !recovery_paths.contains(&selected_path) {
        return Ok(None);
    }
    let read_recovery = |path: &std::path::Path| {
        super::historical_compatibility::read_and_validate_recovery_decision(
            &root,
            predecessor,
            path,
            None,
            &root.join(format!("{parent_archive}.contract.json")),
            &root.join(format!("{parent_archive}.summary.json")),
        )
        .map_err(|error| error.to_string())
    };
    let decision = read_recovery(&selected_path)?;
    if decision.repository_id != repository_id
        || decision.decision != "successor"
        || decision.successor_work_item_id.is_none()
        || decision.predecessor_finalization_contract_digest.is_some()
        || decision.successor_binding_mode.is_some()
        || decision.current_contract_digest.is_some()
        || decision.predecessor_verification_evidence_digest.is_some()
    {
        return Ok(None);
    }
    let parent_archive_path = format!("{parent_archive}.archive.json");
    let parent_outcome_path = format!("{parent_archive}.outcome.json");
    if !decision.evidence_refs.contains(&parent_archive_path)
        || !decision.evidence_refs.contains(&parent_outcome_path)
    {
        return Ok(None);
    }
    let parent_close_path = root.join(format!(".ai/decisions/{predecessor}.close.json"));
    let parent_close = status(&parent_close_path)?;
    if parent_close.get("ordinaryCleanupBinding").is_some()
        || parent_close.get("ordinaryCleanupBindingDigest").is_some()
        || !verified_resource_close_record_is_valid(
            &root,
            predecessor,
            repository_id,
            &parent_close,
        )?
        || !resource_terminal_is_valid(&root, predecessor, repository_id, &parent_close)
    {
        return Ok(None);
    }
    let recovery_references_parent_close = decision
        .evidence_refs
        .contains(&format!(".ai/decisions/{predecessor}.close.json"));
    let recovery_references_parent_archive = decision.evidence_refs.contains(&parent_archive_path);
    if !(recovery_references_parent_close && recovery_references_parent_archive) {
        let recovery_at = DateTime::<FixedOffset>::parse_from_rfc3339(&decision.decided_at)
            .map_err(|error| error.to_string())?;
        let close_at = parent_close["structuredDecision"]["decidedAt"]
            .as_str()
            .ok_or_else(|| "parent close decision time is missing".to_owned())?;
        let recorded_at = parent_close["recordedAt"]
            .as_str()
            .ok_or_else(|| "parent close recorded time is missing".to_owned())?;
        let close_at = DateTime::<FixedOffset>::parse_from_rfc3339(close_at)
            .map_err(|error| error.to_string())?;
        let recorded_at = DateTime::<FixedOffset>::parse_from_rfc3339(recorded_at)
            .map_err(|error| error.to_string())?;
        if recovery_references_parent_close {
            if !(close_at <= recorded_at && recorded_at <= recovery_at) {
                return Ok(None);
            }
        } else if !(recovery_at < close_at && close_at <= recorded_at) {
            return Ok(None);
        }
    }
    for path in recovery_paths.iter().filter(|path| *path != &selected_path) {
        if read_recovery(path)?.decision != "retry" {
            return Ok(None);
        }
    }

    let Some(successor) = decision.successor_work_item_id.as_deref() else {
        return Ok(None);
    };
    super::validate_work_item_id(successor).map_err(|error| error.to_string())?;
    if successor == predecessor
        || super::documentation_status::bound_pending_recovery_successor(
            &root,
            predecessor,
            repository_id,
            &decision,
        )?
        .as_deref()
            != Some(successor)
    {
        return Ok(None);
    }

    let mut phases = Vec::new();
    for phase in ["active", "archive"] {
        let prefix = format!(".ai/work-items/{phase}/{successor}");
        let contract_path = root.join(format!("{prefix}.contract.json"));
        let summary_path = root.join(format!("{prefix}.summary.json"));
        let contract_present = super::documentation_status::file_is_present(&contract_path)?;
        let summary_present = super::documentation_status::file_is_present(&summary_path)?;
        if contract_present != summary_present {
            return Ok(None);
        }
        if contract_present {
            phases.push((phase, contract_path, summary_path));
        }
    }
    let [(phase, contract_path, summary_path)] = phases.as_slice() else {
        return Ok(None);
    };
    let contract = status(contract_path)?;
    let summary = status(summary_path)?;
    if contract["recoveryDecisionPath"] != selected_relative
        || summary["recoveryDecisionPath"] != selected_relative
        || [(&contract, "contract"), (&summary, "summary")]
            .iter()
            .any(|(record, _)| {
                record["workItemId"] != successor
                    || record["repositoryId"] != repository_id
                    || record["predecessorWorkItemId"] != predecessor
                    || record["predecessorContractDigest"]
                        != decision.predecessor_contract_digest.to_string()
            })
    {
        return Ok(None);
    }

    let close_path = root.join(format!(".ai/decisions/{successor}.close.json"));
    let retirement_path = root.join(format!(".ai/decisions/{successor}.retirement.json"));
    let close_present = super::documentation_status::file_is_present(&close_path)?;
    let retirement_present = super::documentation_status::file_is_present(&retirement_path)?;
    let observation = match *phase {
        "active" if !close_present => {
            let markers = [&contract, &summary].iter().any(|record| {
                [
                    "state",
                    "lifecycleState",
                    "lifecyclePhase",
                    "archiveState",
                    "closeState",
                ]
                .into_iter()
                .filter_map(|key| record[key].as_str())
                .any(|value| {
                    matches!(
                        value.to_ascii_lowercase().as_str(),
                        "archived"
                            | "closed"
                            | "complete"
                            | "completed"
                            | "implemented"
                            | "recovered"
                            | "terminal"
                    )
                })
            });
            let verification_path =
                root.join(format!(".ai/evidence/{successor}.verification.json"));
            let verification_present =
                super::documentation_status::file_is_present(&verification_path)?;
            let verification = if verification_present {
                let value = status(&verification_path)?;
                let receipt = &value["receipt"];
                let plan = &receipt["planReceipt"];
                let passed = value["passed"].as_bool();
                let snapshot = value["repositorySnapshotDigest"].as_str();
                let contract_digest = cockpit_protocol::digest_json(&contract)
                    .map_err(|error| error.to_string())?
                    .to_string();
                let canonical_receipt = cockpit_protocol::digest_json(receipt)
                    .map_err(|error| error.to_string())?
                    .to_string();
                if passed.is_none()
                    || value["workItemId"] != successor
                    || value["repositoryId"] != repository_id
                    || value["contractDigest"] != contract_digest
                    || ![
                        "checkpointRepositorySnapshotDigest",
                        "preflightRepositorySnapshotDigest",
                    ]
                    .iter()
                    .any(|key| summary[*key].as_str() == snapshot)
                    || receipt["workItemId"] != successor
                    || receipt["repositoryId"] != repository_id
                    || receipt["passed"] != value["passed"]
                    || receipt["runtimeDigest"] != value["runtimeDigest"]
                    || value["receiptDigest"] != canonical_receipt
                    || plan["workItemId"] != successor
                    || plan["repositoryId"] != repository_id
                    || plan["repositorySnapshotDigest"] != snapshot.unwrap_or_default()
                {
                    Verification::Invalid
                } else if passed == Some(true) {
                    Verification::BoundPassed
                } else {
                    Verification::BoundFailed
                }
            } else {
                Verification::Absent
            };
            if markers || (retirement_present && *phase != "active") {
                return Ok(None);
            }
            SuccessorEvidence::Active {
                terminal_markers: markers,
                verification,
                close: CloseRecord::Absent,
            }
        }
        "archive"
            if retirement_present
                || status(
                    &root.join(format!(".ai/work-items/archive/{successor}.archive.json")),
                )?
                .get("state")
                .and_then(Value::as_str)
                .is_some_and(|state| matches!(state, "retired" | "replaced")) =>
        {
            let manifest =
                status(&root.join(format!(".ai/work-items/archive/{successor}.archive.json")))?;
            let retirement = status(&retirement_path)?;
            if close_present
                || manifest["state"] != "replaced"
                || retirement["disposition"] != "replaced"
                || !super::documentation_status::validate_retirement_projection(
                    &root, successor, "", false,
                )?
                || manifest["successorWorkItemId"] != retirement["successorWorkItemId"]
            {
                return Ok(None);
            }
            let files = &manifest["files"];
            for key in ["contract", "summary", "outcome"] {
                let relative = format!(".ai/work-items/archive/{successor}.{key}.json");
                let artifact_path = root.join(&relative);
                if files[format!("{key}Path")] != relative
                    || files[format!("{key}Digest")]
                        != cockpit_core::Digest::sha256_bytes(
                            &super::read_governance_bytes(&artifact_path)
                                .map_err(|error| error.to_string())?,
                        )
                        .to_string()
                {
                    return Ok(None);
                }
            }
            SuccessorEvidence::Retired {
                retirement_and_archive_bound: true,
                close: CloseRecord::Absent,
            }
        }
        "archive" => {
            super::documentation_status::verify_archived_bundle(&root, successor, repository_id)?;
            super::documentation_status::verify_archived_documentation_verification(
                &root,
                successor,
                repository_id,
            )?;
            let close = if close_present {
                let value = status(&close_path)?;
                if value.get("ordinaryCleanupBinding").is_some()
                    || value.get("ordinaryCleanupBindingDigest").is_some()
                {
                    if super::ordinary_cleanup_binding_from_decision(
                        &root,
                        successor,
                        repository_id,
                        &value,
                    )
                    .map_err(|error| error.to_string())?
                    .is_none()
                    {
                        return Ok(None);
                    }
                    super::documentation_status::verify_closed_documentation_successor(
                        &root,
                        successor,
                        repository_id,
                    )?;
                } else {
                    if !verified_resource_close_record_is_valid(
                        &root,
                        successor,
                        repository_id,
                        &value,
                    )? || !resource_terminal_is_valid(&root, successor, repository_id, &value)
                    {
                        return Ok(None);
                    }
                }
                CloseRecord::BoundVerified
            } else {
                CloseRecord::Absent
            };
            SuccessorEvidence::Archived {
                archive_bound: true,
                verification: Verification::BoundPassed,
                close,
            }
        }
        _ => return Ok(None),
    };

    let result = classify(Some(PredecessorBinding::IndependentlyClosed), observation)
        .map(|state| (state, successor.to_owned()));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_mismatched_evidence_is_unclassified() {
        let parent = Some(PredecessorBinding::IndependentlyClosed);
        let archived = |archive_bound, verification, close| SuccessorEvidence::Archived {
            archive_bound,
            verification,
            close,
        };
        for evidence in [
            archived(false, Verification::BoundPassed, CloseRecord::BoundVerified),
            archived(true, Verification::Absent, CloseRecord::Absent),
            archived(true, Verification::BoundFailed, CloseRecord::Absent),
            archived(true, Verification::BoundPassed, CloseRecord::Invalid),
            SuccessorEvidence::Active {
                terminal_markers: false,
                verification: Verification::Invalid,
                close: CloseRecord::Absent,
            },
            SuccessorEvidence::Active {
                terminal_markers: true,
                verification: Verification::Absent,
                close: CloseRecord::Absent,
            },
            SuccessorEvidence::Retired {
                retirement_and_archive_bound: false,
                close: CloseRecord::Absent,
            },
        ] {
            assert_eq!(classify(parent, evidence), None, "{evidence:?}");
        }
        let child_close_required = Some(PredecessorBinding::RequiresSelectedSuccessorClose);
        let pending = archived(true, Verification::BoundPassed, CloseRecord::Absent);
        let closed = archived(true, Verification::BoundPassed, CloseRecord::BoundVerified);
        let retired = SuccessorEvidence::Retired {
            retirement_and_archive_bound: true,
            close: CloseRecord::Absent,
        };
        assert_eq!(classify(child_close_required, pending), None);
        assert_eq!(classify(child_close_required, retired), None);
        assert_eq!(classify(None, closed), None);
        assert_eq!(
            classify(child_close_required, closed),
            Some(OrdinarySuccessorState::Closed)
        );
    }
}
