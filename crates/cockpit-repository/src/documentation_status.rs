use super::historical_compatibility::read_and_validate_recovery_decision;
use super::registered_worktree_evidence::projection_read::ProjectionRoot;
use super::retirement_archive::{RetirementDisposition, validated_retirement_manifest_digest};
use super::{
    DocumentationProjectionPolicy, close_decision_is_valid_for_status, contract_digest,
    load_recovery_decision_with_path, outcome_v2, reject_duplicate_json_keys,
    validate_documentation_projection_policy, verify_archive_manifest, work_item_artifact_path,
};
use chrono::DateTime;
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use cockpit_protocol::{Contract, RecoveryDecisionReceipt};
use serde_json::Value;
use sha2::Digest as _;
use std::{cell::OnceCell, fs, io, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RetirementProjectionFormat {
    ProtocolV1,
    LegacyCoreArtifactsV1,
}

enum DocumentationContractProjection {
    ProtocolV1(Box<Contract>),
    LegacyTerminal(LegacyTerminalContractProjection),
}

struct LegacyTerminalContractProjection {
    work_item_id: String,
    repository_id: String,
    created_at: Option<String>,
}

impl DocumentationContractProjection {
    fn work_item_id(&self) -> &str {
        match self {
            Self::ProtocolV1(contract) => &contract.work_item_id,
            Self::LegacyTerminal(contract) => &contract.work_item_id,
        }
    }

    fn repository_id(&self) -> &str {
        match self {
            Self::ProtocolV1(contract) => &contract.repository_id,
            Self::LegacyTerminal(contract) => &contract.repository_id,
        }
    }

    fn created_at(&self) -> Option<&str> {
        match self {
            Self::ProtocolV1(contract) => contract.created_at.as_deref(),
            Self::LegacyTerminal(contract) => contract.created_at.as_deref(),
        }
    }
}

fn regular_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > 1_048_576 {
        return Err(format!(
            "{}: must be a regular file no larger than 1 MiB",
            path.display()
        ));
    }
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

pub(super) fn regular_json(path: &Path) -> Result<Value, String> {
    let bytes = regular_bytes(path)?;
    reject_duplicate_json_keys(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("{}: malformed JSON: {error}", path.display()))
}

pub(super) fn file_is_present(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn retirement_projection_format(
    manifest: &Value,
    receipt: &Value,
) -> Option<RetirementProjectionFormat> {
    if let Some(protocol_version) = manifest.get("protocolVersion") {
        return (protocol_version.as_u64() == Some(1))
            .then_some(RetirementProjectionFormat::ProtocolV1);
    }
    if receipt.get("repositorySnapshotDigest").is_some() {
        return None;
    }
    let artifacts = receipt.get("artifacts")?.as_object()?;
    (receipt["schemaVersion"].as_u64() == Some(1)
        && receipt["decisionId"] == "work-item-retirement"
        && ["contract", "outcome", "summary"]
            .into_iter()
            .all(|key| artifacts.contains_key(key)))
    .then_some(RetirementProjectionFormat::LegacyCoreArtifactsV1)
}

fn legacy_retirement_receipt_is_valid(
    root: &Path,
    work_item_id: &str,
    receipt_relative: &str,
    repository_id: &str,
    manifest: &Value,
    receipt: &Value,
) -> bool {
    let Some(disposition) = receipt.get("disposition").and_then(Value::as_str) else {
        return false;
    };
    let successor = receipt.get("successorWorkItemId");
    if !matches!(disposition, "integrated" | "replaced")
        || (disposition == "replaced"
            && !successor
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty()))
        || (disposition == "integrated" && successor.is_some_and(|value| !value.is_null()))
    {
        return false;
    }
    let valid_digest = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_some_and(super::valid_sha256_digest)
    };
    let nonempty = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    };
    let expected_receipt_path = format!(".ai/decisions/{work_item_id}.retirement.json");
    if receipt["schemaVersion"].as_u64() != Some(1)
        || receipt["decisionId"] != "work-item-retirement"
        || receipt["workItemId"] != work_item_id
        || receipt["repositoryId"] != repository_id
        || receipt["originalBytesPreserved"] != true
        || receipt["verificationClaim"] != "not_verified"
        || ![
            "actor",
            "authoritySource",
            "reason",
            "recordedAt",
            "runtimeVersion",
        ]
        .into_iter()
        .all(|key| nonempty(receipt.get(key)))
        || !valid_digest(receipt.get("runtimeDigest"))
        || !valid_digest(receipt.get("archiveManifestDigest"))
        || cockpit_protocol::digest_json(manifest)
            .ok()
            .is_none_or(|digest| receipt["archiveManifestDigest"] != digest.to_string())
        || manifest["workItemId"] != work_item_id
        || !matches!(manifest["state"].as_str(), Some("retired" | "replaced"))
        || manifest["retirementDisposition"] != disposition
        || manifest["retirementReceiptPath"] != expected_receipt_path
        || receipt_relative != expected_receipt_path
        || manifest["closeRequired"] != false
        || manifest["historicalEvidence"] != true
    {
        return false;
    }
    let Some(artifacts) = receipt.get("artifacts").and_then(Value::as_object) else {
        return false;
    };
    for suffix in ["contract", "summary", "outcome"] {
        let relative = format!(".ai/work-items/archive/{work_item_id}.{suffix}.json");
        let Some(artifact) = artifacts.get(suffix).and_then(Value::as_object) else {
            return false;
        };
        let Some(digest) = artifact.get("digest").and_then(Value::as_str) else {
            return false;
        };
        if artifact.get("path").and_then(Value::as_str) != Some(relative.as_str())
            || !super::valid_sha256_digest(digest)
        {
            return false;
        }
        let path = root.join(&relative);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return false;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return false;
        }
        let Ok(bytes) = fs::read(&path) else {
            return false;
        };
        if format!("sha256:{}", hex::encode(sha2::Sha256::digest(&bytes))) != digest {
            return false;
        }
    }
    true
}

fn retirement_receipt_projection_is_valid(
    root: &Path,
    work_item_id: &str,
    receipt_relative: &str,
    repository_id: &str,
    manifest: &Value,
    receipt: &Value,
) -> bool {
    match retirement_projection_format(manifest, receipt) {
        Some(RetirementProjectionFormat::ProtocolV1) => {
            let disposition = match manifest["state"].as_str() {
                Some("retired") => RetirementDisposition::Integrated,
                Some("replaced") => {
                    let Some(successor) = manifest["successorWorkItemId"].as_str() else {
                        return false;
                    };
                    RetirementDisposition::Replaced(successor)
                }
                _ => return false,
            };
            let contract_path = root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.contract.json"));
            let Ok(contract) = contract_digest(&contract_path) else {
                return false;
            };
            let _ = (receipt_relative, repository_id);
            validated_retirement_manifest_digest(
                root,
                work_item_id,
                disposition,
                &contract,
                manifest,
            )
            .is_some()
        }
        Some(RetirementProjectionFormat::LegacyCoreArtifactsV1) => {
            legacy_retirement_receipt_is_valid(
                root,
                work_item_id,
                receipt_relative,
                repository_id,
                manifest,
                receipt,
            )
        }
        None => false,
    }
}

fn configured_policy(
    root: &Path,
    repository_id: &str,
) -> Result<Option<DocumentationProjectionPolicy>, String> {
    let policy_path = root.join(".ai/project/documentation-policy.json");
    if !file_is_present(&policy_path)? {
        return Ok(None);
    }
    let value = regular_json(&policy_path)?;
    if value["schemaVersion"].as_u64() == Some(1)
        && value.get("effectiveFromContractCreatedAt").is_some()
    {
        return Err(format!(
            "{}: policy schema does not allow an effective date",
            policy_path.display()
        ));
    }
    let policy = serde_json::from_value::<DocumentationProjectionPolicy>(value)
        .map_err(|error| format!("{}: invalid policy: {error}", policy_path.display()))?;
    let policy = validate_documentation_projection_policy(policy, policy_path, repository_id)
        .map_err(|error| error.to_string())?;
    let capabilities_path = root.join(".ai/project/capabilities.json");
    let capabilities = regular_json(&capabilities_path)?;
    if capabilities["repositoryId"].as_str() != Some(repository_id) {
        return Err(format!(
            "{}: repository identity mismatch",
            capabilities_path.display()
        ));
    }
    let mappings = capabilities["operationMappings"]
        .as_object()
        .ok_or_else(|| {
            format!(
                "{}: operationMappings is missing",
                capabilities_path.display()
            )
        })?;
    for operation in &policy.required_operations {
        let mapped = mappings
            .get(operation)
            .and_then(Value::as_array)
            .is_some_and(|items| {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| item.as_str().is_some_and(|name| !name.is_empty()))
            });
        if !mapped {
            return Err(format!(
                "{}: required operation {operation:?} is unmapped",
                capabilities_path.display()
            ));
        }
    }
    Ok(Some(policy))
}

fn contract_predates_policy(
    contract: &DocumentationContractProjection,
    policy: Option<&DocumentationProjectionPolicy>,
) -> Result<bool, String> {
    let Some(effective_from) =
        policy.and_then(|policy| policy.effective_from_contract_created_at.as_deref())
    else {
        return Ok(false);
    };
    let parse = |value| DateTime::parse_from_rfc3339(value).map_err(|error| error.to_string());
    let created_at = contract.created_at().ok_or_else(|| {
        format!(
            "{}: Contract createdAt is required by the effective projection policy",
            contract.work_item_id()
        )
    })?;
    let created_at = parse(created_at).map_err(|error| {
        format!(
            "{}: invalid Contract createdAt: {error}",
            contract.work_item_id()
        )
    })?;
    Ok(created_at < parse(effective_from)?)
}

fn frontmatter(
    path: &Path,
) -> Result<Option<cockpit_verification::parity_inputs::StrictStatusFrontmatter>, String> {
    let bytes = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(format!(
                "{}: must be a regular non-symlink document",
                path.display()
            ));
        }
        Ok(metadata) if metadata.len() > 1_048_576 => {
            return Err(format!(
                "{}: exceeds the 1 MiB document bound",
                path.display()
            ));
        }
        Ok(_) => fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let text = String::from_utf8(bytes)
        .map_err(|error| format!("{}: invalid UTF-8: {error}", path.display()))?;
    Ok(cockpit_verification::parity_inputs::strict_status_frontmatter(&text))
}

fn short_work_item_id(work_item_id: &str) -> String {
    let mut parts = work_item_id.splitn(3, '-');
    match (parts.next(), parts.next()) {
        (Some(prefix), Some(number)) => format!("{prefix}-{number}"),
        _ => work_item_id.to_owned(),
    }
}

fn valid_documented_terminal_status(status: &str) -> bool {
    matches!(status, "implemented" | "recovered" | "historical")
}

fn docs_only_successor_scope(contract: &Value, predecessor: &str, successor: &str) -> bool {
    let Some(scope) = contract.get("scope").and_then(Value::as_array) else {
        return false;
    };
    let required = [
        format!("docs/work-items/{successor}.md"),
        format!("docs/work-items/{successor}.zh-CN.md"),
        format!("docs/work-items/{successor}.ja.md"),
        format!("docs/work-items/{predecessor}.md"),
        format!("docs/work-items/{predecessor}.zh-CN.md"),
        format!("docs/work-items/{predecessor}.ja.md"),
        "docs/reference/reference-parity.md".to_owned(),
        "docs/reference/reference-parity.zh-CN.md".to_owned(),
        "docs/reference/reference-parity.ja.md".to_owned(),
    ];
    let paths = scope
        .iter()
        .filter_map(Value::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    scope.iter().all(Value::is_string)
        && required.iter().all(|path| paths.contains(path.as_str()))
        && scope.iter().filter_map(Value::as_str).all(|path| {
            !["*", "?", "[", "]", "..", "\\"]
                .iter()
                .any(|marker| path.contains(marker))
                && (path == "docs/reference/reference-parity.md"
                    || path == "docs/reference/reference-parity.zh-CN.md"
                    || path == "docs/reference/reference-parity.ja.md"
                    || (path.starts_with("docs/work-items/") && path.ends_with(".md")))
        })
}

fn ordinary_docs_successor(
    root: &Path,
    predecessor: &str,
    repository_id: &str,
    selected_recovery: Option<&(std::path::PathBuf, RecoveryDecisionReceipt)>,
) -> Option<String> {
    let (recovery_path, decision) = selected_recovery?;
    if decision.decision != "successor" {
        return None;
    }
    let selected_relative = recovery_path.strip_prefix(root).ok()?;
    let expected_recovery = regular_json(recovery_path).ok()?;
    let (state, successor) =
        super::ordinary_successor_state::read_unbound_resource_lineage_with_successor(
            root,
            predecessor,
            repository_id,
            selected_relative,
            &expected_recovery,
        )
        .ok()??;
    if state == super::ordinary_successor_state::OrdinarySuccessorState::Retired {
        return None;
    }
    let active_contract = root.join(format!(".ai/work-items/active/{successor}.contract.json"));
    let archive_contract = root.join(format!(".ai/work-items/archive/{successor}.contract.json"));
    let contract_path = if state == super::ordinary_successor_state::OrdinarySuccessorState::Closed
        || !file_is_present(&active_contract).ok()?
    {
        archive_contract
    } else {
        active_contract
    };
    let contract = regular_json(&contract_path).ok()?;
    docs_only_successor_scope(&contract, predecessor, &successor).then_some(successor)
}

fn repository_contract(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<Option<DocumentationContractProjection>, String> {
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let value = match regular_json(&path) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    let contract = if value.get("protocolVersion").is_none()
        && [
            "contractVersion",
            "intent",
            "goal",
            "outOfScope",
            "risk",
            "authority",
            "acceptanceCriteria",
            "requiredEvidenceClasses",
            "baseRevision",
            "projectProfileDigest",
            "repositorySnapshotDigest",
        ]
        .iter()
        .all(|field| value.get(field).is_none())
        && value
            .get("scope")
            .and_then(Value::as_array)
            .is_some_and(|scope| scope.iter().all(Value::is_string))
    {
        let legacy = LegacyTerminalContractProjection {
            work_item_id: value
                .get("workItemId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            repository_id: value
                .get("repositoryId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            created_at: value
                .get("createdAt")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        if legacy.work_item_id.is_empty() || legacy.repository_id.is_empty() {
            return Ok(None);
        }
        DocumentationContractProjection::LegacyTerminal(legacy)
    } else {
        DocumentationContractProjection::ProtocolV1(Box::new(
            serde_json::from_value::<Contract>(value)
                .map_err(|error| format!("{}: invalid Contract: {error}", path.display()))?,
        ))
    };
    if contract.work_item_id() != work_item_id || contract.repository_id() != repository_id {
        return Ok(None);
    }
    Ok(Some(contract))
}

pub(super) fn verify_archived_bundle(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<(), String> {
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = regular_json(&manifest_path)?;
    if manifest["state"] == "superseded" {
        return Err(format!(
            "{}: superseded archive does not establish a verified predecessor bundle",
            manifest_path.display()
        ));
    }
    if manifest.get("state").and_then(Value::as_str) != Some("archived")
        || manifest.get("workItemId").and_then(Value::as_str) != Some(work_item_id)
        || manifest
            .get("repositoryId")
            .and_then(Value::as_str)
            .is_some_and(|value| value != repository_id)
    {
        return Err(format!(
            "{}: archive identity or state mismatch",
            manifest_path.display()
        ));
    }
    verify_archive_manifest(root, work_item_id, &manifest).map_err(|error| error.to_string())
}

fn archived_close_is_valid(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<(), String> {
    verify_archived_bundle(root, work_item_id, repository_id)?;
    if !close_decision_is_valid_for_status(root, work_item_id, repository_id) {
        return Err(format!(
            ".ai/decisions/{work_item_id}.close.json: missing, corrupt, or foreign close receipt"
        ));
    }
    let outcome = outcome_v2(root, work_item_id).map_err(|error| error.to_string())?;
    if outcome.work_item_id != work_item_id || outcome.repository_id != repository_id {
        return Err(format!(
            ".ai/work-items/archive/{work_item_id}.outcome.json: outcome binding mismatch"
        ));
    }
    if matches!(outcome.state, cockpit_protocol::OutcomeState::Unknown) {
        return Err(format!(
            ".ai/work-items/archive/{work_item_id}.outcome.json: archive outcome is unknown"
        ));
    }
    Ok(())
}

pub(super) fn bound_pending_recovery_successor(
    root: &Path,
    predecessor: &str,
    repository_id: &str,
    decision: &RecoveryDecisionReceipt,
) -> Result<Option<String>, String> {
    if decision.decision != "successor" {
        return Ok(None);
    }
    let successor = decision
        .successor_work_item_id
        .as_deref()
        .ok_or_else(|| format!("{predecessor}: pending recovery requires a successor"))?;
    verify_pending_predecessor_archive(root, predecessor, successor, repository_id)?;
    let contract_path = work_item_artifact_path(root, successor, "contract.json")
        .map_err(|error| error.to_string())?;
    let summary_path = work_item_artifact_path(root, successor, "summary.json")
        .map_err(|error| error.to_string())?;
    let contract = regular_json(&contract_path)?;
    let summary = regular_json(&summary_path)?;
    let digest = decision.predecessor_contract_digest.to_string();
    let decision_path = contract["recoveryDecisionPath"]
        .as_str()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| {
            format!(
                "{}: pending recovery decision path is missing",
                contract_path.display()
            )
        })?;
    let binds_predecessor = |record: &Value| {
        record["workItemId"] == successor
            && record["repositoryId"] == repository_id
            && record["predecessorWorkItemId"] == predecessor
            && record["predecessorContractDigest"] == digest
            && record["recoveryDecisionPath"] == decision_path
    };
    if contract_path.parent() != summary_path.parent()
        || !binds_predecessor(&contract)
        || !binds_predecessor(&summary)
    {
        return Err(format!(
            "{}: pending recovery requires the reciprocal successor Contract and summary",
            summary_path.display()
        ));
    }
    Ok(Some(successor.to_owned()))
}

fn verify_pending_predecessor_archive(
    root: &Path,
    predecessor: &str,
    successor: &str,
    repository_id: &str,
) -> Result<(), String> {
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{predecessor}.archive.json"));
    let manifest = regular_json(&manifest_path)?;
    if manifest["state"] != "superseded" {
        return verify_archived_bundle(root, predecessor, repository_id);
    }
    if manifest["workItemId"] != predecessor
        || manifest["historicalEvidence"] != true
        || manifest["supersededBy"] != successor
        || manifest
            .get("repositoryId")
            .is_some_and(|value| value != repository_id)
    {
        return Err(format!(
            "{}: superseded archive identity does not match the pending successor",
            manifest_path.display()
        ));
    }
    verify_archive_manifest(root, predecessor, &manifest).map_err(|error| error.to_string())
}

pub(super) fn pending_successor_from_supersession(
    root: &Path,
    predecessor: &str,
    repository_id: &str,
    supersession: &RecoveryDecisionReceipt,
) -> Result<Option<String>, String> {
    let Some(successor) = supersession.successor_work_item_id.as_deref() else {
        return Ok(None);
    };
    let path = work_item_artifact_path(root, successor, "contract.json")
        .map_err(|error| error.to_string())?;
    let contract = regular_json(&path)?;
    let Some(edge) = contract["recoveryDecisionPath"].as_str() else {
        return Ok(None);
    };
    let edge_path = Path::new(edge);
    let Some(name) = edge_path.file_name().and_then(|value| value.to_str()) else {
        return Ok(None);
    };
    if edge_path.parent() != Some(Path::new(".ai/decisions"))
        || (name != format!("{predecessor}.recovery.json")
            && !(name.starts_with(&format!("{predecessor}.recovery.")) && name.ends_with(".json")))
    {
        return Ok(None);
    }
    let predecessor_contract = work_item_artifact_path(root, predecessor, "contract.json")
        .map_err(|error| error.to_string())?;
    let predecessor_summary = work_item_artifact_path(root, predecessor, "summary.json")
        .map_err(|error| error.to_string())?;
    let decision = read_and_validate_recovery_decision(
        root,
        predecessor,
        &root.join(edge_path),
        None,
        &predecessor_contract,
        &predecessor_summary,
    )
    .map_err(|error| error.to_string())?;
    if decision.successor_work_item_id.as_deref() != Some(successor) {
        return Ok(None);
    }
    bound_pending_recovery_successor(root, predecessor, repository_id, &decision)
}

fn has_evidence_reference(record: &Value, reference: &str) -> bool {
    record["evidenceRefs"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(reference)))
}

fn canonical_record_digest(record: &Value) -> Result<String, String> {
    cockpit_protocol::digest_json(record)
        .map(|digest| digest.to_string())
        .map_err(|error| error.to_string())
}

pub(super) fn verify_archived_documentation_verification(
    root: &Path,
    successor: &str,
    repository_id: &str,
) -> Result<Value, String> {
    let summary =
        regular_json(&root.join(format!(".ai/work-items/archive/{successor}.summary.json")))?;
    verify_documentation_verification(root, successor, repository_id, &summary, None)
}

pub(super) fn verify_active_documentation_verification(
    root: &Path,
    successor: &str,
    repository_id: &str,
    summary: &Value,
) -> Result<Value, String> {
    if summary["state"].as_str() != Some(SummaryState::FinishReady.as_str()) {
        return Err(format!(
            "successor {successor}: active verification has no finished summary"
        ));
    }
    let contract =
        regular_json(&root.join(format!(".ai/work-items/active/{successor}.contract.json")))?;
    let exact_contract =
        super::canonical_contract_digest(&contract).map_err(|error| error.to_string())?;
    verify_documentation_verification(
        root,
        successor,
        repository_id,
        summary,
        Some(exact_contract.as_str()),
    )
}

fn verify_documentation_verification(
    root: &Path,
    successor: &str,
    repository_id: &str,
    summary: &Value,
    exact_contract: Option<&str>,
) -> Result<Value, String> {
    let verification_relative = format!(".ai/evidence/{successor}.verification.json");
    let verification = regular_json(&root.join(&verification_relative))?;
    let receipt = &verification["receipt"];
    let plan = &receipt["planReceipt"];
    let snapshot = &verification["repositorySnapshotDigest"];
    let contract = &verification["contractDigest"];
    if verification["passed"] != true
        || receipt["passed"] != true
        || !snapshot.as_str().is_some_and(super::valid_sha256_digest)
        || !contract.as_str().is_some_and(super::valid_sha256_digest)
        || exact_contract.is_some_and(|expected| contract.as_str() != Some(expected))
        || !["checkpointContractDigest", "preflightContractDigest"]
            .iter()
            .any(|key| &summary[*key] == contract)
        || ![
            "checkpointRepositorySnapshotDigest",
            "preflightRepositorySnapshotDigest",
        ]
        .iter()
        .any(|key| &summary[*key] == snapshot)
        || [summary, &verification, receipt, plan]
            .iter()
            .any(|record| {
                record["workItemId"] != successor || record["repositoryId"] != repository_id
            })
        || verification["receiptDigest"] != canonical_record_digest(receipt)?
        || &plan["repositorySnapshotDigest"] != snapshot
    {
        return Err(format!(
            "successor {successor}: verification receipt is not bound to the Work Item evidence"
        ));
    }

    Ok(snapshot.clone())
}

pub(super) fn verify_closed_documentation_successor(
    root: &Path,
    successor: &str,
    repository_id: &str,
) -> Result<Value, String> {
    archived_close_is_valid(root, successor, repository_id)
        .map_err(|error| format!("successor {successor}: {error}"))?;
    let snapshot = verify_archived_documentation_verification(root, successor, repository_id)?;
    let verification_relative = format!(".ai/evidence/{successor}.verification.json");
    let close = regular_json(&root.join(format!(".ai/decisions/{successor}.close.json")))?;
    let report = &close["finalReport"];
    let bindings = &report["bindings"];
    let human = &close["structuredDecision"];
    if close["finalReportDigest"] != canonical_record_digest(report)?
        || report["status"] != "verified"
        || report["humanStatusColor"] != "green"
        || bindings["workItemId"] != successor
        || bindings["repositoryId"] != repository_id
        || bindings["repositorySnapshotDigest"] != snapshot
        || human["decision"] != "approved"
        || !has_evidence_reference(bindings, &verification_relative)
        || !has_evidence_reference(human, &verification_relative)
    {
        return Err(format!(
            "successor {successor}: close report does not prove independently verified completion"
        ));
    }
    regular_json(&root.join(format!(".ai/work-items/archive/{successor}.contract.json")))
}

fn legacy_projection_bytes(root: &ProjectionRoot, relative: &str) -> Option<Vec<u8>> {
    let path = Path::new(relative);
    if path.is_absolute()
        || !path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
    {
        return None;
    }
    root.read_regular(path, Some(1_048_576)).ok()
}

fn legacy_projection_json(root: &ProjectionRoot, relative: &str) -> Option<Value> {
    let bytes = legacy_projection_bytes(root, relative)?;
    reject_duplicate_json_keys(&bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn legacy_projection_file_digest(root: &ProjectionRoot, relative: &str) -> Option<String> {
    let bytes = legacy_projection_bytes(root, relative)?;
    Some(format!(
        "sha256:{}",
        hex::encode(sha2::Sha256::digest(&bytes))
    ))
}

fn legacy_projection_recovery_is_valid(
    value: &Value,
    predecessor: &str,
    repository_id: &str,
) -> bool {
    value["schemaVersion"].as_u64() == Some(1)
        && value["workItemId"] == predecessor
        && value["predecessorWorkItemId"] == predecessor
        && value["repositoryId"] == repository_id
        && matches!(value["decision"].as_str(), Some("successor" | "supersede"))
        && value["successorWorkItemId"]
            .as_str()
            .is_some_and(|successor| !successor.trim().is_empty())
}

fn legacy_projection_recovery_is_digest_named(path: &Path, value: &Value) -> bool {
    let Some(work_item_id) = value["workItemId"].as_str() else {
        return false;
    };
    let Some(digest) = canonical_record_digest(value)
        .ok()
        .and_then(|value| value.strip_prefix("sha256:").map(str::to_owned))
    else {
        return false;
    };
    path.file_name().and_then(|name| name.to_str())
        == Some(format!("{work_item_id}.recovery.{digest}.json").as_str())
}

fn legacy_terminal_supersession_candidate_is_valid(
    root: &ProjectionRoot,
    predecessor: &str,
    repository_id: &str,
    selected_recovery_path: &Path,
    recovery: &Value,
) -> bool {
    let predecessor_archive_relative = format!(".ai/work-items/archive/{predecessor}.archive.json");
    let Some(predecessor_archive) = legacy_projection_json(root, &predecessor_archive_relative)
    else {
        return false;
    };
    let Some(predecessor_archive_digest) =
        legacy_projection_file_digest(root, &predecessor_archive_relative)
    else {
        return false;
    };
    let Some(predecessor_files) = predecessor_archive["files"].as_object() else {
        return false;
    };
    if predecessor_archive["workItemId"] != predecessor
        || predecessor_archive["state"] != "archived"
        || recovery["predecessorArchiveManifestDigest"] != predecessor_archive_digest
    {
        return false;
    }

    let predecessor_artifacts = [
        ("contract", "contract.json", "predecessorContractDigest"),
        ("summary", "summary.json", "predecessorSummaryDigest"),
        ("events", "events.jsonl", "predecessorEventsDigest"),
        ("outcome", "outcome.json", "predecessorOutcomeDigest"),
    ];
    let mut predecessor_contract = None;
    for (key, suffix, recovery_digest_field) in predecessor_artifacts {
        let relative = format!(".ai/work-items/archive/{predecessor}.{suffix}");
        let Some(raw_digest) = legacy_projection_file_digest(root, &relative) else {
            return false;
        };
        let record = if key == "events" {
            None
        } else {
            let Some(record) = legacy_projection_json(root, &relative) else {
                return false;
            };
            Some(record)
        };
        let expected_recovery_digest = match record.as_ref() {
            Some(record) => match canonical_record_digest(record) {
                Ok(digest) => digest,
                Err(_) => return false,
            },
            None => raw_digest.clone(),
        };
        if predecessor_files
            .get(&format!("{key}Path"))
            .and_then(Value::as_str)
            != Some(relative.as_str())
            || predecessor_files
                .get(&format!("{key}Digest"))
                .and_then(Value::as_str)
                != Some(raw_digest.as_str())
            || recovery[recovery_digest_field] != expected_recovery_digest
        {
            return false;
        }
        if key == "contract" {
            let Some(record) = record else {
                return false;
            };
            if record["workItemId"] != predecessor || record["repositoryId"] != repository_id {
                return false;
            }
            predecessor_contract = Some(record);
        }
    }
    let Some(predecessor_contract) = predecessor_contract else {
        return false;
    };

    let Some(successor) = recovery["successorWorkItemId"].as_str() else {
        return false;
    };
    let successor_contract_relative = format!(".ai/work-items/archive/{successor}.contract.json");
    let successor_summary_relative = format!(".ai/work-items/archive/{successor}.summary.json");
    let successor_archive_relative = format!(".ai/work-items/archive/{successor}.archive.json");
    let verification_relative = format!(".ai/evidence/{successor}.verification.json");
    let close_relative = format!(".ai/decisions/{successor}.close.json");
    let required_references = [
        predecessor_archive_relative.as_str(),
        close_relative.as_str(),
        verification_relative.as_str(),
    ];
    if !recovery["evidenceRefs"]
        .as_array()
        .is_some_and(|references| {
            references.iter().all(Value::is_string)
                && required_references.iter().all(|required| {
                    references
                        .iter()
                        .any(|reference| reference.as_str() == Some(required))
                })
        })
    {
        return false;
    }

    let Some(successor_contract) = legacy_projection_json(root, &successor_contract_relative)
    else {
        return false;
    };
    let Some(successor_summary) = legacy_projection_json(root, &successor_summary_relative) else {
        return false;
    };
    let Some(successor_archive) = legacy_projection_json(root, &successor_archive_relative) else {
        return false;
    };
    let Some(successor_files) = successor_archive["files"].as_object() else {
        return false;
    };
    let Some(successor_recovery_relative) = successor_contract["recoveryDecisionPath"].as_str()
    else {
        return false;
    };
    let selected_recovery_relative =
        match selected_recovery_path.strip_prefix(root.canonical_path()) {
            Ok(path) => path.to_string_lossy().replace('\\', "/"),
            Err(_) => return false,
        };
    let Some(successor_recovery) = legacy_projection_json(root, successor_recovery_relative) else {
        return false;
    };
    if successor_recovery_relative != selected_recovery_relative
        || Path::new(successor_recovery_relative).parent() != Some(Path::new(".ai/decisions"))
        || !legacy_projection_recovery_is_valid(&successor_recovery, predecessor, repository_id)
        || !legacy_projection_recovery_is_digest_named(
            Path::new(successor_recovery_relative),
            &successor_recovery,
        )
        || !matches!(
            successor_recovery["decision"].as_str(),
            Some("successor" | "supersede")
        )
        || successor_recovery["successorWorkItemId"] != successor
        || [
            "predecessorContractDigest",
            "predecessorSummaryDigest",
            "predecessorEventsDigest",
            "predecessorOutcomeDigest",
        ]
        .iter()
        .any(|key| successor_recovery[*key] != recovery[*key])
        || (!successor_recovery["predecessorArchiveManifestDigest"].is_null()
            && successor_recovery["predecessorArchiveManifestDigest"]
                != recovery["predecessorArchiveManifestDigest"])
        || successor_contract["workItemId"] != successor
        || successor_contract["repositoryId"] != repository_id
        || successor_contract["predecessorWorkItemId"] != predecessor
        || successor_contract["recoveryDecisionPath"] != selected_recovery_relative
        || successor_archive["workItemId"] != successor
        || successor_archive["state"] != "archived"
        || successor_summary["workItemId"] != successor
        || successor_summary["repositoryId"] != repository_id
    {
        return false;
    }

    for (key, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
    ] {
        let relative = format!(".ai/work-items/archive/{successor}.{suffix}");
        let Some(raw_digest) = legacy_projection_file_digest(root, &relative) else {
            return false;
        };
        if successor_files
            .get(&format!("{key}Path"))
            .and_then(Value::as_str)
            != Some(relative.as_str())
            || successor_files
                .get(&format!("{key}Digest"))
                .and_then(Value::as_str)
                != Some(raw_digest.as_str())
        {
            return false;
        }
    }

    let Some(verification) = legacy_projection_json(root, &verification_relative) else {
        return false;
    };
    let contract_digest = verification["contractDigest"].as_str();
    let snapshot_digest = verification["repositorySnapshotDigest"].as_str();
    let receipt = &verification["receipt"];
    let plan_receipt = &receipt["planReceipt"];
    if verification["passed"] != true
        || verification["workItemId"] != successor
        || verification["repositoryId"] != repository_id
        || !contract_digest.is_some_and(|digest| {
            digest == successor_summary["checkpointContractDigest"]
                || digest == successor_summary["preflightContractDigest"]
        })
        || !snapshot_digest.is_some_and(|digest| {
            digest == successor_summary["checkpointRepositorySnapshotDigest"]
                || digest == successor_summary["preflightRepositorySnapshotDigest"]
        })
        || receipt["passed"] != true
        || receipt["workItemId"] != successor
        || receipt["repositoryId"] != repository_id
        || verification["receiptDigest"].as_str()
            != canonical_record_digest(receipt).ok().as_deref()
        || plan_receipt["workItemId"] != successor
        || plan_receipt["repositoryId"] != repository_id
        || plan_receipt["repositorySnapshotDigest"] != snapshot_digest.unwrap_or_default()
    {
        return false;
    }

    let Some(close) = legacy_projection_json(root, &close_relative) else {
        return false;
    };
    let Some(final_report) = close.get("finalReport").and_then(Value::as_object) else {
        return false;
    };
    let Some(bindings) = final_report.get("bindings") else {
        return false;
    };
    let Some(structured_decision) = close.get("structuredDecision") else {
        return false;
    };
    close["workItemId"] == successor
        && close["repositoryId"] == repository_id
        && close["state"] == "closed"
        && close["decisionState"] == "confirmed"
        && matches!(
            close["humanDecision"].as_str(),
            Some("approved" | "confirmed" | "superseded")
        )
        && close["finalReportDigest"].as_str()
            == canonical_record_digest(&Value::Object(final_report.clone()))
                .ok()
                .as_deref()
        && final_report.get("status").and_then(Value::as_str) == Some("verified")
        && final_report.get("humanStatusColor").and_then(Value::as_str) == Some("green")
        && final_report["bindings"]["workItemId"] == successor
        && final_report["bindings"]["repositoryId"] == repository_id
        && has_evidence_reference(bindings, &verification_relative)
        && structured_decision["decision"] == "approved"
        && has_evidence_reference(structured_decision, &verification_relative)
        && predecessor_contract["workItemId"] == predecessor
}

fn legacy_terminal_is_superseded(
    projection: &OnceCell<io::Result<ProjectionRoot>>,
    root: &Path,
    predecessor: &str,
    repository_id: &str,
) -> Result<bool, String> {
    match projection.get_or_init(|| ProjectionRoot::open(root)) {
        Ok(projection) => Ok(legacy_terminal_supersession_projection(
            root,
            projection,
            predecessor,
            repository_id,
        )),
        Err(error) => Err(format!("{}: {error}", root.display())),
    }
}

fn legacy_terminal_supersession_projection(
    root: &Path,
    projection: &ProjectionRoot,
    predecessor: &str,
    repository_id: &str,
) -> bool {
    let decisions = root.join(".ai/decisions");
    let Ok(entries) = projection.entry_names(Path::new(".ai/decisions")) else {
        return false;
    };
    let prefix = format!("{predecessor}.recovery.");
    let suffix = ".json";
    let mut candidates = entries
        .into_iter()
        .filter_map(Result::ok)
        .map(|name| decisions.join(name))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(suffix))
        })
        .collect::<Vec<_>>();
    candidates.sort();
    candidates.into_iter().any(|path| {
        let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
            return false;
        };
        let Some(recovery) = legacy_projection_json(projection, relative) else {
            return false;
        };
        legacy_projection_recovery_is_valid(&recovery, predecessor, repository_id)
            && recovery["decision"] == "supersede"
            && legacy_projection_recovery_is_digest_named(&path, &recovery)
            && legacy_terminal_supersession_candidate_is_valid(
                projection,
                predecessor,
                repository_id,
                &path,
                &recovery,
            )
    })
}

fn verify_documentation_supersession(
    root: &Path,
    predecessor: &str,
    repository_id: &str,
    decision: &RecoveryDecisionReceipt,
) -> Result<(), String> {
    let successor = decision
        .successor_work_item_id
        .as_deref()
        .ok_or_else(|| format!("{predecessor}: supersession requires a successor"))?;
    verify_archived_bundle(root, predecessor, repository_id)?;
    let archive = format!(".ai/work-items/archive/{predecessor}.archive.json");
    if decision.predecessor_archive_manifest_digest.is_none()
        || decision.predecessor_events_digest.is_none()
        || decision.predecessor_outcome_digest.is_none()
        || [
            archive,
            format!(".ai/evidence/{successor}.verification.json"),
            format!(".ai/decisions/{successor}.close.json"),
        ]
        .iter()
        .any(|reference| !decision.evidence_refs.contains(reference))
    {
        return Err(format!(
            "{predecessor}: supersession requires the predecessor archive and exact successor evidence"
        ));
    }
    let body = serde_json::to_value(decision).map_err(|error| error.to_string())?;
    let digest = canonical_record_digest(&body)?;
    let named_decision = format!(
        ".ai/decisions/{predecessor}.recovery.{}.json",
        digest.trim_start_matches("sha256:")
    );
    if regular_json(&root.join(named_decision))? != body {
        return Err(format!(
            "{predecessor}: supersession decision digest mismatch"
        ));
    }

    let contract = verify_closed_documentation_successor(root, successor, repository_id)?;
    let edge = contract["recoveryDecisionPath"]
        .as_str()
        .ok_or_else(|| format!("successor {successor}: archived Contract lacks a recovery edge"))?;
    let edge_path = Path::new(edge);
    if contract["predecessorWorkItemId"] != predecessor
        || edge_path.parent() != Some(Path::new(".ai/decisions"))
    {
        return Err(format!(
            "successor {successor}: archived Contract references a foreign recovery edge"
        ));
    }
    let edge_record = regular_json(&root.join(edge_path))?;
    let edge_digest = canonical_record_digest(&edge_record)?;
    let expected_edge = format!(
        ".ai/decisions/{predecessor}.recovery.{}.json",
        edge_digest.trim_start_matches("sha256:")
    );
    if edge != expected_edge {
        return Err(format!(
            "successor {successor}: terminal documentation requires a digest-named successor edge"
        ));
    }
    if edge_record["workItemId"] != predecessor
        || edge_record["predecessorWorkItemId"] != predecessor
        || edge_record["repositoryId"] != repository_id
        || edge_record["successorWorkItemId"] != successor
        || !matches!(
            edge_record["decision"].as_str(),
            Some("successor" | "supersede")
        )
        || [
            "predecessorContractDigest",
            "predecessorSummaryDigest",
            "predecessorEventsDigest",
            "predecessorOutcomeDigest",
        ]
        .iter()
        .any(|key| edge_record[*key] != body[*key])
        || (!edge_record["predecessorArchiveManifestDigest"].is_null()
            && edge_record["predecessorArchiveManifestDigest"]
                != body["predecessorArchiveManifestDigest"])
    {
        return Err(format!(
            "successor {successor}: recovery edge differs from the selected supersession"
        ));
    }
    Ok(())
}

pub(super) fn validate_retirement_projection(
    root: &Path,
    work_item_id: &str,
    status: &str,
    has_close_record: bool,
) -> Result<bool, String> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if !file_is_present(&manifest_path)? {
        return Ok(false);
    }
    let manifest = regular_json(&manifest_path)?;
    let disposition = match manifest["state"].as_str() {
        Some("retired") => RetirementDisposition::Integrated,
        Some("replaced") => {
            let successor = manifest["successorWorkItemId"]
                .as_str()
                .filter(|id| *id != work_item_id && super::validate_work_item_id(id).is_ok())
                .ok_or_else(|| {
                    format!(
                        "{work_item_id}: replacement retirement lacks a distinct successor identity"
                    )
                })?;
            RetirementDisposition::Replaced(successor)
        }
        _ => return Ok(false),
    };
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let contract = contract_digest(&contract_path).map_err(|error| error.to_string())?;
    if validated_retirement_manifest_digest(root, work_item_id, disposition, &contract, &manifest)
        .is_none()
    {
        return Err(format!(
            "{work_item_id}: missing, corrupt, or unbound retirement receipt"
        ));
    }
    if has_close_record || matches!(status, "implemented" | "recovered") {
        return Err(format!(
            "{work_item_id}: retirement provides no verification or ordinary close evidence"
        ));
    }
    Ok(true)
}

pub fn retirement_receipt_projection(
    root: &Path,
    work_item_id: &str,
    selected_receipt: &Path,
    expected_receipt_digest: &str,
) -> Result<bool, String> {
    super::validate_work_item_id(work_item_id).map_err(|error| error.to_string())?;
    let root = root
        .canonicalize()
        .map_err(|error| format!("{}: {error}", root.display()))?;
    let expected_relative = format!(".ai/decisions/{work_item_id}.retirement.json");
    if selected_receipt.is_absolute()
        || selected_receipt.to_str() != Some(expected_relative.as_str())
        || !selected_receipt
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Ok(false);
    }
    let project = match regular_json(&root.join(".ai/project.json")) {
        Ok(value) => value,
        Err(_) => return Ok(false),
    };
    let Some(repository_id) = project.get("repositoryId").and_then(Value::as_str) else {
        return Ok(false);
    };
    let manifest = match regular_json(
        &root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json")),
    ) {
        Ok(value) => value,
        Err(_) => return Ok(false),
    };
    let receipt = match regular_json(&root.join(selected_receipt)) {
        Ok(value) => value,
        Err(_) => return Ok(false),
    };
    let actual_digest = cockpit_protocol::digest_json(&receipt)
        .map_err(|error| error.to_string())?
        .to_string();
    if actual_digest != expected_receipt_digest {
        return Ok(false);
    }
    Ok(retirement_receipt_projection_is_valid(
        &root,
        work_item_id,
        &expected_relative,
        repository_id,
        &manifest,
        &receipt,
    ))
}

fn authoritative_verifier(
    root: &Path,
    verifier: &str,
    work_item_id: &str,
    repository_id: &str,
) -> Result<bool, String> {
    if !verifier.starts_with("WI-") {
        return Ok(true);
    }
    let short_id = short_work_item_id(work_item_id);
    let candidates = if verifier == work_item_id || verifier.starts_with(&format!("{short_id}-")) {
        vec![
            root.join(".ai/work-items/archive")
                .join(format!("{work_item_id}.contract.json")),
        ]
    } else {
        vec![
            root.join(".ai/work-items/active")
                .join(format!("{verifier}.contract.json")),
            root.join(".ai/work-items/archive")
                .join(format!("{verifier}.contract.json")),
        ]
    };
    for path in candidates {
        let Ok(value) = regular_json(&path) else {
            continue;
        };
        if value.get("workItemId").and_then(Value::as_str)
            == Some(
                if verifier == work_item_id || verifier.starts_with(&format!("{short_id}-")) {
                    work_item_id
                } else {
                    verifier
                },
            )
            && value.get("repositoryId").and_then(Value::as_str) == Some(repository_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn check_documentation_status_consistency(root: &Path) -> Result<(), String> {
    let root = fs::canonicalize(root).map_err(|error| format!("{}: {error}", root.display()))?;
    let project_path = root.join(".ai/project.json");
    let project = regular_json(&project_path)?;
    let repository_id = project
        .get("repositoryId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ".ai/project.json: repositoryId is missing or invalid".to_owned())?;
    let policy = configured_policy(&root, repository_id)?;
    let (rows, mut errors) = cockpit_verification::parity_inputs::status_rows(&root)?;
    let directory = root.join("docs/work-items");
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("\n"))
            };
        }
        Err(error) => return Err(format!("{}: {error}", directory.display())),
    };
    let legacy_root = OnceCell::new();
    let mut documents = entries
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| format!("{}: {error}", directory.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    documents.sort();
    for english in documents {
        let Some(name) = english.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("WI-")
            || !name.ends_with(".md")
            || name.ends_with(".zh-CN.md")
            || name.ends_with(".ja.md")
        {
            continue;
        }
        let Some(english_fields) = frontmatter(&english)? else {
            continue;
        };
        let Some(work_item_id) = english_fields.work_item_id.as_ref() else {
            continue;
        };
        if super::validate_work_item_id(work_item_id).is_err() {
            errors.push(format!(
                "docs/work-items/{name}: invalid workItemId {work_item_id}"
            ));
            continue;
        }
        if cockpit_verification::parity_inputs::status_short_work_item_id(work_item_id).is_none() {
            errors.push(format!(
                "docs/work-items/{name}: invalid workItemId {work_item_id}"
            ));
            continue;
        }
        let paths = [
            english.clone(),
            english.with_file_name(format!(
                "{}.zh-CN.md",
                english
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or_default()
            )),
            english.with_file_name(format!(
                "{}.ja.md",
                english
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or_default()
            )),
        ];
        let mut fields = Vec::new();
        let mut missing = false;
        for path in &paths {
            match frontmatter(path)? {
                Some(value) => fields.push(value),
                None => {
                    errors.push(format!(
                        "{}: missing or malformed frontmatter",
                        path.strip_prefix(&root).unwrap_or(path).display()
                    ));
                    missing = true;
                }
            }
        }
        if missing {
            continue;
        }
        let ids = fields
            .iter()
            .map(|value| value.work_item_id.as_ref())
            .collect::<Vec<_>>();
        if ids
            .iter()
            .any(|value| value.map(String::as_str) != Some(work_item_id.as_str()))
        {
            errors.push(format!(
                "docs/work-items/{name}: three-language workItemId mismatch"
            ));
            continue;
        }
        let statuses = fields
            .iter()
            .map(|value| value.status.as_deref())
            .collect::<Vec<_>>();
        if statuses.windows(2).any(|pair| pair[0] != pair[1]) {
            errors.push(format!(
                "docs/work-items/{name}: three-language status mismatch"
            ));
            continue;
        }
        let verifiers = fields
            .iter()
            .map(|value| value.last_verified_by.as_deref())
            .collect::<Vec<_>>();
        if verifiers.windows(2).any(|pair| pair[0] != pair[1]) {
            errors.push(format!(
                "docs/work-items/{name}: three-language lastVerifiedBy mismatch"
            ));
            continue;
        }
        let status = statuses.first().copied().flatten().unwrap_or_default();
        let close_path = root
            .join(".ai/decisions")
            .join(format!("{work_item_id}.close.json"));
        let has_close_record = file_is_present(&close_path)?;
        let expects_terminal = valid_documented_terminal_status(status) || has_close_record;
        let Some(contract) = repository_contract(&root, work_item_id, repository_id)? else {
            if expects_terminal {
                errors.push(format!("docs/work-items/{name}: terminal documentation has no repository-bound archived Contract"));
            }
            continue;
        };
        match validate_retirement_projection(&root, work_item_id, status, has_close_record) {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => {
                errors.push(format!("docs/work-items/{name}: {error}"));
                continue;
            }
        }
        let parity = rows
            .get(work_item_id)
            .or_else(|| rows.get(&short_work_item_id(work_item_id)))
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut selected_recovery = None;
        if parity.iter().any(|status| status == "conditional") {
            let superseded = matches!(
                &contract,
                DocumentationContractProjection::LegacyTerminal(_)
            ) && legacy_terminal_is_superseded(
                &legacy_root,
                &root,
                work_item_id,
                repository_id,
            )
            .unwrap_or_else(|error| {
                errors.push(format!("docs/work-items/{name}: {error}"));
                false
            });
            if superseded {
                if contract_predates_policy(&contract, policy.as_ref())? {
                    continue;
                }
                let verifier = verifiers.first().copied().flatten();
                let is_bound = match verifier {
                    Some(verifier) => {
                        authoritative_verifier(&root, verifier, work_item_id, repository_id)?
                    }
                    None => false,
                };
                if !is_bound {
                    errors.push(format!(
                        "docs/work-items/{name}: supersession projection requires a bound lastVerifiedBy"
                    ));
                }
                continue;
            }
            let decision = match load_recovery_decision_with_path(&root, work_item_id, None) {
                Ok(decision) => {
                    selected_recovery = decision.clone();
                    decision.map(|(_, receipt)| receipt)
                }
                Err(error) => {
                    errors.push(format!("docs/work-items/{name}: {error}"));
                    continue;
                }
            };
            if let Some(decision) = decision.as_ref() {
                if decision.decision == "supersede" {
                    if let Err(error) = verify_documentation_supersession(
                        &root,
                        work_item_id,
                        repository_id,
                        decision,
                    ) {
                        if !has_close_record {
                            match pending_successor_from_supersession(
                                &root,
                                work_item_id,
                                repository_id,
                                decision,
                            ) {
                                Ok(Some(successor)) => {
                                    if !contract_predates_policy(&contract, policy.as_ref())?
                                        && matches!(status, "implemented" | "recovered")
                                    {
                                        errors.push(format!(
                                            "docs/work-items/{name}: pending recovery through {successor} does not establish a terminal status"
                                        ));
                                    }
                                    continue;
                                }
                                Ok(None) => {}
                                Err(binding_error) => {
                                    errors.push(format!(
                                        "docs/work-items/{name}: {error}; pending recovery binding failed: {binding_error}"
                                    ));
                                    continue;
                                }
                            }
                        }
                        errors.push(format!("docs/work-items/{name}: {error}"));
                    } else if !contract_predates_policy(&contract, policy.as_ref())? {
                        let verifier = verifiers.first().copied().flatten();
                        let is_bound = match verifier {
                            Some(verifier) => authoritative_verifier(
                                &root,
                                verifier,
                                work_item_id,
                                repository_id,
                            )?,
                            None => false,
                        };
                        if !is_bound {
                            errors.push(format!(
                                "docs/work-items/{name}: supersession projection requires a bound lastVerifiedBy"
                            ));
                        }
                    }
                    continue;
                }
                if !has_close_record {
                    match bound_pending_recovery_successor(
                        &root,
                        work_item_id,
                        repository_id,
                        decision,
                    ) {
                        Ok(Some(successor)) => {
                            if !contract_predates_policy(&contract, policy.as_ref())?
                                && matches!(status, "implemented" | "recovered")
                            {
                                errors.push(format!(
                                    "docs/work-items/{name}: pending recovery through {successor} does not establish a terminal status"
                                ));
                            }
                            continue;
                        }
                        Ok(None) => {}
                        Err(error) => {
                            errors.push(format!("docs/work-items/{name}: {error}"));
                            continue;
                        }
                    }
                }
            }
        }
        if !expects_terminal {
            continue;
        }
        if let Err(error) = archived_close_is_valid(&root, work_item_id, repository_id) {
            errors.push(format!("docs/work-items/{name}: {error}"));
            continue;
        }
        if contract_predates_policy(&contract, policy.as_ref())? {
            continue;
        }
        if parity.iter().any(|status| status == "conditional") {
            if let Some(successor) = ordinary_docs_successor(
                &root,
                work_item_id,
                repository_id,
                selected_recovery.as_ref(),
            ) {
                if parity.len() != 3 || parity.windows(2).any(|pair| pair[0] != pair[1]) {
                    errors.push(format!(
                        "docs/work-items/{name}: missing or mixed three-language parity status"
                    ));
                    continue;
                }
                let verifier = verifiers.first().copied().flatten();
                if verifier != Some(work_item_id) && verifier != Some(successor.as_str()) {
                    errors.push(format!(
                        "docs/work-items/{name}: lastVerifiedBy {verifier:?} is not the predecessor or its exact docs successor"
                    ));
                }
                continue;
            }
            errors.push(format!(
                "docs/work-items/{name}: terminal Work Item retains conditional parity without a validated continuation"
            ));
            continue;
        }
        if parity.len() != 3 || parity.windows(2).any(|pair| pair[0] != pair[1]) {
            errors.push(format!(
                "docs/work-items/{name}: missing or mixed three-language parity status"
            ));
            continue;
        }
        let expected = parity[0].as_str();
        let allowed = match expected {
            "mixed" => ["historical", "recovered", "implemented"].as_slice(),
            "recovered" => ["historical", "recovered"].as_slice(),
            "implemented" => ["implemented"].as_slice(),
            _ => continue,
        };
        if !allowed.contains(&status) {
            errors.push(format!(
                "docs/work-items/{name}: status {status:?} does not match terminal parity"
            ));
        }
        match verifiers.first().copied().flatten() {
            Some(verifier)
                if !authoritative_verifier(&root, verifier, work_item_id, repository_id)? =>
            {
                errors.push(format!("docs/work-items/{name}: lastVerifiedBy {verifier:?} does not bind an active or archived Contract"));
            }
            None => errors.push(format!("docs/work-items/{name}: lastVerifiedBy is missing")),
            Some(_) => {}
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

pub(crate) fn governance_work_item_document_issues(root: &Path, work_item_id: &str) -> Vec<Value> {
    let mut issues = Vec::new();
    for suffix in ["", ".zh-CN", ".ja"] {
        let relative = format!("docs/work-items/{work_item_id}{suffix}.md");
        let path = root.join(&relative);
        let code = match fs::symlink_metadata(&path) {
            Err(_) => Some("missing_work_item_document"),
            Ok(metadata) if metadata.file_type().is_symlink() => Some("missing_work_item_document"),
            Ok(metadata) if !metadata.is_file() => Some("invalid_work_item_document"),
            Ok(_) => match fs::read_to_string(&path) {
                Err(_) => Some("invalid_work_item_document"),
                Ok(text) => {
                    let normalized =
                        cockpit_verification::text_normalization::normalize_text_line_endings(
                            &text,
                        );
                    let valid = normalized.starts_with("---\n")
                        && normalized.contains("\n---\n")
                        && normalized.lines().any(|line| {
                            line.strip_prefix("workItemId:")
                                .is_some_and(|value| value.trim() == work_item_id)
                        });
                    (!valid).then_some("invalid_work_item_document")
                }
            },
        };
        if let Some(code) = code {
            issues.push(serde_json::json!({"code": code, "path": relative}));
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::{
        OnceCell, ProjectionRoot, check_documentation_status_consistency,
        legacy_projection_file_digest, legacy_projection_json, legacy_terminal_is_superseded,
    };
    use crate::{
        archive_work_item, attach, checkpoint_work_item, close_work_item_with_decision,
        finish_work_item, preflight_work_item, record_verification, start_work_item,
    };
    use cockpit_core::Digest;
    use std::{fs, path::Path, process::Command};

    fn run_git(root: &Path, arguments: &[&str]) {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .output()
            .expect("run synthetic git command");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn closed_repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("temporary repository");
        run_git(root.path(), &["init", "-q"]);
        run_git(
            root.path(),
            &[
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "synthetic baseline",
            ],
        );
        attach(root.path()).expect("attach synthetic repository");
        let id = "WI-900001-DOCS-SYNTHETIC";
        start_work_item(
            root.path(),
            id,
            "synthetic documentation projection",
            "exercise repository-owned archive and close receipts",
            &[".ai/**".into()],
        )
        .expect("start through lifecycle API");
        let contract = root
            .path()
            .join(".ai/work-items/active")
            .join(format!("{id}.contract.json"));
        preflight_work_item(root.path(), &contract).expect("preflight through lifecycle API");
        checkpoint_work_item(root.path(), id).expect("checkpoint through lifecycle API");
        record_verification(
            root.path(),
            id,
            &serde_json::json!({"passed": true, "nodesPlanned": 1}),
            "0.2.23",
            &Digest::sha256_bytes(b"synthetic runtime"),
        )
        .expect("record verification through lifecycle API");
        finish_work_item(root.path(), id).expect("finish through lifecycle API");
        archive_work_item(root.path(), id).expect("archive through lifecycle API");
        close_work_item_with_decision(root.path(), id, "approved")
            .expect("record synthetic close through lifecycle API");
        let documents = root.path().join("docs/work-items");
        fs::create_dir_all(&documents).expect("create synthetic document directory");
        for suffix in ["", ".zh-CN", ".ja"] {
            fs::write(
                documents.join(format!("{id}{suffix}.md")),
                format!(
                    "---\nworkItemId: {id}\nstatus: implemented\nlastVerifiedBy: {id}\n---\nSynthetic fixture.\n"
                ),
            )
            .expect("write synthetic locale projection");
        }
        let parity = root.path().join("docs/reference");
        fs::create_dir_all(&parity).expect("create synthetic parity directory");
        for (suffix, state) in [
            ("", "Implemented"),
            (".zh-CN", "已实现"),
            (".ja", "実装済み"),
        ] {
            fs::write(
                parity.join(format!("reference-parity{suffix}.md")),
                format!("| Work Item | Status |\n| --- | --- |\n| {id} | {state} |\n"),
            )
            .expect("write synthetic parity projection");
        }
        root
    }

    #[test]
    fn normal_lifecycle_receipts_bind_documentation_and_reject_missing_corrupt_or_foreign_records()
    {
        let root = closed_repository();
        let id = "WI-900001-DOCS-SYNTHETIC";
        let (result, opens) = ProjectionRoot::observe_query_opens(|| {
            check_documentation_status_consistency(root.path())
        });
        result.expect("normal lifecycle records pass");
        assert!(opens.is_empty(), "{opens:?}");

        let document_paths = [
            root.path().join(format!("docs/work-items/{id}.md")),
            root.path().join(format!("docs/work-items/{id}.zh-CN.md")),
            root.path().join(format!("docs/work-items/{id}.ja.md")),
        ];
        let document_bytes = document_paths
            .iter()
            .map(|path| fs::read(path).expect("generated documentation projection"))
            .collect::<Vec<_>>();
        for (path, bytes) in document_paths.iter().zip(&document_bytes) {
            let text = String::from_utf8(bytes.clone()).expect("synthetic document UTF-8");
            fs::write(path, text.replace('\n', "\r\n"))
                .expect("write CRLF synthetic documentation");
        }
        check_documentation_status_consistency(root.path())
            .expect("universal newline documentation passes");
        for (path, bytes) in document_paths.iter().zip(&document_bytes) {
            fs::write(path, bytes).expect("restore generated documentation");
        }

        for path in &document_paths {
            let text = fs::read_to_string(path).expect("generated documentation");
            fs::write(
                path,
                text.replace("lastVerifiedBy: WI-900001-DOCS-SYNTHETIC\n", ""),
            )
            .expect("remove verifier from synthetic projection");
        }
        assert!(check_documentation_status_consistency(root.path()).is_err());
        for (path, bytes) in document_paths.iter().zip(&document_bytes) {
            fs::write(path, bytes).expect("restore verifier field");
        }

        let close_path = root.path().join(format!(".ai/decisions/{id}.close.json"));
        let close_bytes = fs::read(&close_path).expect("generated close receipt");
        fs::remove_file(&close_path).expect("remove close receipt in negative fixture");
        assert!(check_documentation_status_consistency(root.path()).is_err());
        fs::write(&close_path, &close_bytes).expect("restore generated close receipt");

        let manifest_path = root
            .path()
            .join(format!(".ai/work-items/archive/{id}.archive.json"));
        let manifest_bytes = fs::read(&manifest_path).expect("generated archive manifest");
        fs::write(&manifest_path, b"{\"state\":\"archived\"}")
            .expect("corrupt archive manifest in negative fixture");
        assert!(check_documentation_status_consistency(root.path()).is_err());
        fs::write(&manifest_path, &manifest_bytes).expect("restore generated archive manifest");

        let summary_path = root
            .path()
            .join(format!(".ai/work-items/archive/{id}.summary.json"));
        let summary_bytes = fs::read(&summary_path).expect("archived summary");
        fs::write(&summary_path, b"{}").expect("corrupt archived summary in negative fixture");
        assert!(check_documentation_status_consistency(root.path()).is_err());
        fs::write(&summary_path, &summary_bytes).expect("restore archived summary");

        let mut manifest_value: serde_json::Value =
            serde_json::from_slice(&manifest_bytes).expect("archive manifest JSON");
        manifest_value["repositoryId"] = serde_json::Value::String("sha256:foreign".into());
        fs::write(
            &manifest_path,
            serde_json::to_vec(&manifest_value).expect("encode mismatched manifest"),
        )
        .expect("write mismatched archive identity");
        assert!(check_documentation_status_consistency(root.path()).is_err());
        fs::write(&manifest_path, &manifest_bytes).expect("restore archive identity");

        let mut close: serde_json::Value =
            serde_json::from_slice(&close_bytes).expect("close JSON");
        close["repositoryId"] = serde_json::Value::String("sha256:foreign".into());
        fs::write(
            &close_path,
            serde_json::to_vec(&close).expect("encode mismatched close"),
        )
        .expect("write mismatched close receipt in negative fixture");
        assert!(check_documentation_status_consistency(root.path()).is_err());
    }

    #[test]
    fn closed_item_rejects_conditional_parity_without_a_validated_continuation() {
        let root = closed_repository();
        let path = root.path().join("docs/reference/reference-parity.md");
        let text = fs::read_to_string(&path).expect("generated parity projection");
        fs::write(
            path,
            text.replace(
                "Implemented",
                "In progress → Implemented after verified close",
            ),
        )
        .expect("write conditional parity projection");
        let error = check_documentation_status_consistency(root.path())
            .expect_err("closed item cannot retain unresolved conditional parity");
        assert!(error.contains("conditional parity"), "{error}");

        let legacy = tempfile::tempdir().expect("temporary repository");
        let repository_id = "sha256:synthetic";
        let ids = ["WI-900010-LEGACY-A", "WI-900011-LEGACY-B"];
        let archive = legacy.path().join(".ai/work-items/archive");
        let documents = legacy.path().join("docs/work-items");
        let parity = legacy.path().join("docs/reference");
        for directory in [&archive, &documents, &parity] {
            fs::create_dir_all(directory).expect("create synthetic directory");
        }
        fs::write(
            legacy.path().join(".ai/project.json"),
            serde_json::json!({"repositoryId": repository_id}).to_string(),
        )
        .expect("write synthetic repository identity");
        for id in ids {
            fs::write(
                archive.join(format!("{id}.contract.json")),
                serde_json::json!({
                    "workItemId": id,
                    "repositoryId": repository_id,
                    "scope": []
                })
                .to_string(),
            )
            .expect("write synthetic legacy Contract");
            for suffix in ["", ".zh-CN", ".ja"] {
                fs::write(
                    documents.join(format!("{id}{suffix}.md")),
                    format!(
                        "---\nworkItemId: {id}\nstatus: in_progress\n---\nSynthetic fixture.\n"
                    ),
                )
                .expect("write synthetic locale projection");
            }
        }
        let table = "| Work Item | Status |\n| --- | --- |\n";
        let rows = ids
            .map(|id| format!("| {id} | In progress → Implemented after verified close |\n"))
            .concat();
        for (suffix, body) in [("", rows.as_str()), (".zh-CN", ""), (".ja", "")] {
            fs::write(
                parity.join(format!("reference-parity{suffix}.md")),
                format!("{table}{body}"),
            )
            .expect("write synthetic parity projection");
        }

        let canonical = fs::canonicalize(legacy.path()).expect("canonical fixture");
        let (statuses, _) = cockpit_verification::parity_inputs::status_rows(&canonical)
            .expect("read synthetic parity");
        for id in ids {
            assert!(matches!(
                super::repository_contract(&canonical, id, repository_id),
                Ok(Some(
                    super::DocumentationContractProjection::LegacyTerminal(_)
                ))
            ));
            assert_eq!(statuses.get(id), Some(&vec!["conditional".to_owned()]));
        }
        let (result, opens) = ProjectionRoot::observe_query_opens(|| {
            check_documentation_status_consistency(legacy.path())
        });
        let expected = ids
            .map(|id| {
                format!(
                    "docs/work-items/{id}.md: repository protocol state error at {}: Work Item artifact not found: {id}.summary.json",
                    canonical.join(".ai/work-items").display()
                )
            })
            .join("\n");
        assert_eq!(result, Err(expected));
        assert_eq!(opens, [canonical]);
    }

    #[test]
    fn docs_only_successor_scope_covers_the_three_language_projection() {
        let predecessor = "WI-900001-DOCS-SYNTHETIC";
        let successor = "WI-900002-DOCS-SYNTHETIC";
        let required = [
            format!("docs/work-items/{successor}.md"),
            format!("docs/work-items/{successor}.zh-CN.md"),
            format!("docs/work-items/{successor}.ja.md"),
            format!("docs/work-items/{predecessor}.md"),
            format!("docs/work-items/{predecessor}.zh-CN.md"),
            format!("docs/work-items/{predecessor}.ja.md"),
            "docs/reference/reference-parity.md".to_owned(),
            "docs/reference/reference-parity.zh-CN.md".to_owned(),
            "docs/reference/reference-parity.ja.md".to_owned(),
        ];
        let contract = serde_json::json!({"scope": required});
        assert!(super::docs_only_successor_scope(
            &contract,
            predecessor,
            successor
        ));
    }

    #[test]
    fn policy_effective_date_applies_at_the_exact_contract_timestamp() {
        let root = closed_repository();
        let id = "WI-900001-DOCS-SYNTHETIC";
        let archive = root
            .path()
            .join(format!(".ai/work-items/archive/{id}.contract.json"));
        let contract = super::regular_json(&archive).expect("generated archived Contract");
        let repository_id = contract["repositoryId"]
            .as_str()
            .expect("repository identity");
        let created_at = contract["createdAt"]
            .as_str()
            .expect("Contract creation time");
        let project = root.path().join(".ai/project");
        fs::create_dir_all(&project).expect("create synthetic project configuration directory");
        let capabilities = project.join("capabilities.json");
        fs::write(
            &capabilities,
            serde_json::to_vec(&serde_json::json!({
                "repositoryId": repository_id,
                "operationMappings": {"documentation.modify": ["docs/**"]}
            }))
            .expect("encode capabilities"),
        )
        .expect("write synthetic capabilities");
        let mut policy = serde_json::json!({
            "schemaVersion": 2,
            "repositoryId": repository_id,
            "defaultProjection": "derived",
            "requiredModes": [],
            "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true,
            "effectiveFromContractCreatedAt": "9999-01-01T00:00:00Z"
        });
        let policy_path = project.join("documentation-policy.json");
        let write_policy = |policy: &serde_json::Value| {
            fs::write(
                &policy_path,
                serde_json::to_vec(policy).expect("encode policy"),
            )
            .expect("write synthetic project policy");
        };
        write_policy(&policy);
        let parity = root.path().join("docs/reference/reference-parity.md");
        let text = fs::read_to_string(&parity).expect("generated parity projection");
        fs::write(
            &parity,
            text.replace(
                "Implemented",
                "In progress → Implemented after verified close",
            ),
        )
        .expect("write conditional parity projection");
        check_documentation_status_consistency(root.path())
            .expect("older Contract remains outside the projection policy");

        policy["effectiveFromContractCreatedAt"] = serde_json::json!(created_at);
        write_policy(&policy);
        let error = check_documentation_status_consistency(root.path())
            .expect_err("the exact effective timestamp applies the projection policy");
        assert!(error.contains("conditional parity"), "{error}");

        fs::remove_file(&capabilities).expect("remove capabilities in negative fixture");
        let error = check_documentation_status_consistency(root.path())
            .expect_err("configured policy requires bound capabilities");
        assert!(error.contains("capabilities.json"), "{error}");
    }

    #[test]
    fn closed_item_rejects_stale_documentation_even_if_parity_is_missing() {
        let root = closed_repository();
        let id = "WI-900001-DOCS-SYNTHETIC";
        for suffix in ["", ".zh-CN", ".ja"] {
            let path = root.path().join(format!("docs/work-items/{id}{suffix}.md"));
            let text = fs::read_to_string(&path).expect("generated documentation projection");
            fs::write(
                path,
                text.replace("status: implemented", "status: in_progress"),
            )
            .expect("write stale status projection");
            let path = root
                .path()
                .join(format!("docs/reference/reference-parity{suffix}.md"));
            fs::write(path, "| Work Item | Status |\n| --- | --- |\n")
                .expect("write parity page without the closed item");
        }
        let error = check_documentation_status_consistency(root.path())
            .expect_err("closed item needs a complete status projection");
        assert!(
            error.contains("missing or mixed three-language parity status"),
            "{error}"
        );
    }

    #[test]
    fn missing_work_item_directory_does_not_hide_missing_parity_pages() {
        let root = tempfile::tempdir().expect("temporary repository");
        fs::create_dir_all(root.path().join(".ai")).expect("create synthetic project state");
        fs::create_dir_all(root.path().join("docs/reference"))
            .expect("create synthetic reference directory");
        fs::write(
            root.path().join(".ai/project.json"),
            r#"{"repositoryId":"sha256:synthetic"}"#,
        )
        .expect("write synthetic repository identity");

        let error = check_documentation_status_consistency(root.path())
            .expect_err("missing parity pages remain a rejection");
        assert!(error.contains("docs/reference/reference-parity.md"));
        assert!(error.contains("docs/reference/reference-parity.zh-CN.md"));
        assert!(error.contains("docs/reference/reference-parity.ja.md"));
    }

    fn fixture_snapshot(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        fs::read_dir(root)
            .expect("list fixture")
            .map(|entry| {
                let entry = entry.expect("fixture entry");
                let bytes = if entry.file_type().expect("entry type").is_file() {
                    fs::read(entry.path()).expect("fixture bytes")
                } else {
                    Vec::new()
                };
                (entry.file_name().to_string_lossy().into_owned(), bytes)
            })
            .collect()
    }

    #[test]
    fn legacy_projection_readers_keep_raw_bytes_bound_and_unconfirmed_outcomes() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = fs::canonicalize(directory.path()).expect("canonical fixture");
        let chinese = "{\r\n  \"summary\": \"中文记录\"\r\n}\r\n";
        let mut exact = b"{}".to_vec();
        exact.resize(1_048_576, b' ');
        let mut excess = exact.clone();
        excess.push(b' ');
        for (name, bytes) in [
            ("chinese.json", chinese.as_bytes()),
            ("exact.json", exact.as_slice()),
            ("excess.json", excess.as_slice()),
            ("empty.json", b"".as_slice()),
            ("duplicate.json", br#"{"a":1,"a":2}"#.as_slice()),
            ("malformed.json", b"{".as_slice()),
        ] {
            fs::write(path.join(name), bytes).expect("write synthetic record");
        }
        fs::create_dir(path.join("directory.json")).expect("synthetic directory");
        let outside = tempfile::tempdir().expect("outside directory");
        fs::write(outside.path().join("record.json"), b"{}").expect("write outside record");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), path.join("linked"))
            .expect("synthetic parent link");
        let before = fixture_snapshot(&path);
        let root = ProjectionRoot::open(&path).expect("canonical root");
        let digest = |bytes: &[u8]| Digest::sha256_bytes(bytes).to_string();

        assert_eq!(
            legacy_projection_json(&root, "chinese.json"),
            Some(serde_json::json!({"summary": "中文记录"}))
        );
        assert_eq!(
            legacy_projection_file_digest(&root, "chinese.json"),
            Some(digest(chinese.as_bytes()))
        );
        assert_eq!(
            legacy_projection_json(&root, "exact.json"),
            Some(serde_json::json!({}))
        );
        assert_eq!(
            legacy_projection_file_digest(&root, "exact.json"),
            Some(digest(&exact))
        );
        for name in ["empty.json", "duplicate.json", "malformed.json"] {
            assert_eq!(legacy_projection_json(&root, name), None, "{name}");
            assert!(
                legacy_projection_file_digest(&root, name).is_some(),
                "{name}"
            );
        }
        #[cfg(unix)]
        {
            assert_eq!(legacy_projection_json(&root, "linked/record.json"), None);
            assert_eq!(
                legacy_projection_file_digest(&root, "linked/record.json"),
                None
            );
        }
        let native = fs::read_dir(&path)
            .expect("list fixture")
            .map(|entry| entry.expect("fixture entry").path())
            .find(|entry| entry.file_name().is_some_and(|name| name == "chinese.json"))
            .expect("native entry");
        let relative = native
            .strip_prefix(root.canonical_path())
            .ok()
            .and_then(Path::to_str)
            .expect("relative entry");
        assert_eq!(
            legacy_projection_file_digest(&root, relative),
            Some(digest(chinese.as_bytes()))
        );
        let absolute = path.join("chinese.json");
        for name in [
            "excess.json",
            "missing.json",
            "directory.json",
            "",
            "./chinese.json",
            "../chinese.json",
            absolute.to_str().expect("UTF-8 fixture path"),
        ] {
            assert_eq!(legacy_projection_json(&root, name), None, "{name}");
            assert_eq!(legacy_projection_file_digest(&root, name), None, "{name}");
        }
        assert_eq!(fixture_snapshot(&path), before);
    }

    #[test]
    fn legacy_projection_root_failure_is_cached_and_never_confirms_supersession() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = fs::canonicalize(directory.path())
            .expect("canonical fixture")
            .join("absent");
        let projection = OnceCell::new();
        let first =
            legacy_terminal_is_superseded(&projection, &path, "WI-900002-ABSENT", "sha256:x")
                .expect_err("an unavailable root is not an absent record");
        assert!(first.contains(&path.display().to_string()), "{first}");
        fs::create_dir(&path).expect("root appears later");
        let second =
            legacy_terminal_is_superseded(&projection, &path, "WI-900002-ABSENT", "sha256:x")
                .expect_err("the first observation is not retried");
        assert_eq!(first, second);
        let fresh: OnceCell<std::io::Result<ProjectionRoot>> = OnceCell::new();
        assert!(fresh.get().is_none());
        assert_eq!(
            legacy_terminal_is_superseded(&fresh, &path, "WI-900002-ABSENT", "sha256:x"),
            Ok(false)
        );
        assert!(matches!(fresh.get(), Some(Ok(_))));
        assert!(fixture_snapshot(&path).is_empty());
    }
}
