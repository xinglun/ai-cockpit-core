use cockpit_core::Digest;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

pub(super) enum RetirementDisposition<'a> {
    Integrated,
    Replaced(&'a str),
}

pub(super) fn validated_retirement_manifest_digest(
    root: &Path,
    predecessor: &str,
    retirement: RetirementDisposition<'_>,
    predecessor_contract_digest: &Digest,
    manifest: &Value,
) -> Option<Digest> {
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).ok()?;
    let ai_path = root.join(".ai");
    let ai = super::open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path).ok()?;
    let work_items_path = ai_path.join("work-items");
    let work_items =
        super::open_cap_directory_nofollow_strict(&ai, "work-items", &work_items_path).ok()?;
    let archive_path = work_items_path.join("archive");
    let archive =
        super::open_cap_directory_nofollow_strict(&work_items, "archive", &archive_path).ok()?;
    let decisions_path = ai_path.join("decisions");
    let decisions =
        super::open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path).ok()?;
    validated_retirement_manifest_digest_in(
        root,
        predecessor,
        retirement,
        predecessor_contract_digest,
        manifest,
        &archive,
        &decisions,
    )
}

pub(super) fn validated_retirement_manifest_digest_in(
    root: &Path,
    predecessor: &str,
    retirement: RetirementDisposition<'_>,
    predecessor_contract_digest: &Digest,
    manifest: &Value,
    archive: &cap_std::fs::Dir,
    decisions: &cap_std::fs::Dir,
) -> Option<Digest> {
    let archive_path = root.join(".ai/work-items/archive");
    let decisions_path = root.join(".ai/decisions");
    let (archive_state, disposition, successor) = match retirement {
        RetirementDisposition::Integrated => ("retired", "integrated", None),
        RetirementDisposition::Replaced(successor) => ("replaced", "replaced", Some(successor)),
    };
    let manifest_name = format!("{predecessor}.archive.json");
    let manifest_bytes = super::legacy_closeout_source::read_regular_cap_bounded(
        archive,
        &manifest_name,
        &archive_path.join(&manifest_name),
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )
    .ok()?;
    super::reject_duplicate_json_keys(&manifest_bytes).ok()?;
    let captured_manifest: Value = serde_json::from_slice(&manifest_bytes).ok()?;
    let receipt_name = format!("{predecessor}.retirement.json");
    let receipt_bytes = super::legacy_closeout_source::read_regular_cap_bounded(
        decisions,
        &receipt_name,
        &decisions_path.join(&receipt_name),
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )
    .ok()?;
    super::reject_duplicate_json_keys(&receipt_bytes).ok()?;
    let receipt: cockpit_protocol::ActiveWorkItemRetirementReceipt =
        serde_json::from_slice(&receipt_bytes).ok()?;
    if &captured_manifest != manifest
        || manifest["protocolVersion"] != 1
        || manifest["workItemId"] != predecessor
        || manifest["state"] != archive_state
        || manifest["historicalEvidence"] != true
        || manifest["closeRequired"] != false
        || manifest["retirementDisposition"] != disposition
        || manifest["successorWorkItemId"] != serde_json::json!(successor)
        || manifest["retirementReceiptPath"] != format!(".ai/decisions/{receipt_name}")
        || receipt.schema_version != 1
        || receipt.decision_id != "work-item-retirement"
        || receipt.disposition != disposition
        || receipt.work_item_id != predecessor
        || receipt.repository_id != super::repository_id(root).to_string()
        || receipt.successor_work_item_id.as_deref() != successor
        || &receipt.contract_digest != predecessor_contract_digest
        || receipt.verification_claim != "not_verified"
        || !receipt.original_bytes_preserved
        || receipt.archive_manifest_digest != cockpit_protocol::digest_json(manifest).ok()?
        || receipt.runtime_version.trim().is_empty()
        || receipt.actor.trim().is_empty()
        || receipt.authority_source.trim().is_empty()
        || receipt.reason.trim().is_empty()
        || receipt.runtime_digest.as_str().parse::<Digest>().is_err()
        || receipt
            .repository_snapshot_digest
            .as_str()
            .parse::<Digest>()
            .is_err()
        || chrono::DateTime::parse_from_rfc3339(&receipt.recorded_at).is_err()
    {
        return None;
    }
    let files = manifest["files"].as_object()?;
    if receipt.artifacts.len() > 256
        || files.len() != receipt.artifacts.len().checked_mul(2)?
        || ["contract", "summary", "outcome"]
            .iter()
            .any(|key| !receipt.artifacts.contains_key(*key))
    {
        return None;
    }
    let mut core = std::collections::BTreeMap::new();
    let mut paths = BTreeSet::new();
    let mut total = 0usize;
    for (key, artifact) in &receipt.artifacts {
        let suffix = match key.as_str() {
            "contract" => "contract.json",
            "summary" => "summary.json",
            "outcome" => "outcome.json",
            "events" => "events.jsonl",
            "approach" => "approach.json",
            "intelligence" => "intelligence.json",
            "taskReport" => "task-report.json",
            "taskReportMarkdown" => "task-report.md",
            _ if key
                .strip_prefix("historicalArtifact")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
            {
                let name = artifact.path.strip_prefix(".ai/work-items/archive/")?;
                if name.contains('/')
                    || name.contains('\\')
                    || super::active_artifact_variant_name(name)?.0 != predecessor
                {
                    return None;
                }
                name.strip_prefix(&format!("{predecessor}."))?
            }
            _ => return None,
        };
        let name = format!("{predecessor}.{suffix}");
        if !paths.insert(&artifact.path)
            || artifact.path != format!(".ai/work-items/archive/{name}")
            || files.get(&format!("{key}Path"))?.as_str()? != artifact.path
            || files.get(&format!("{key}Digest"))?.as_str()? != artifact.digest.as_str()
        {
            return None;
        }
        let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
            archive,
            &name,
            &archive_path.join(&name),
            16 * 1024 * 1024,
        )
        .ok()?;
        total = total.checked_add(bytes.len())?;
        if total > 32 * 1024 * 1024 || Digest::sha256_bytes(&bytes) != artifact.digest {
            return None;
        }
        if matches!(key.as_str(), "contract" | "summary" | "outcome") {
            super::reject_duplicate_json_keys(&bytes).ok()?;
            let value: Value = serde_json::from_slice(&bytes).ok()?;
            if value["repositoryId"] != receipt.repository_id || value["workItemId"] != predecessor
            {
                return None;
            }
            core.insert(key.as_str(), value);
        }
    }
    if cockpit_protocol::digest_json(core.get("contract")?).ok()? != receipt.contract_digest
        || cockpit_protocol::digest_json(core.get("summary")?).ok()? != receipt.summary_digest
    {
        return None;
    }
    Some(Digest::sha256_bytes(&manifest_bytes))
}
