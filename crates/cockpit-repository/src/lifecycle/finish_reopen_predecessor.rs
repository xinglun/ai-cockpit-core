use super::*;

type ArtifactSnapshot = (PathBuf, Option<Vec<u8>>);

pub(super) fn exact_reopened_report_predecessor(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
    artifacts: &[ArtifactSnapshot],
    guard: &crate::LifecycleLockGuard,
    runtime: Option<&RuntimeContext>,
) -> bool {
    verified_predecessor(root, work_item_id, summary, artifacts, guard, runtime).is_some()
}

fn verified_predecessor(
    root: &Path,
    wi: &str,
    summary: &serde_json::Value,
    artifacts: &[ArtifactSnapshot],
    guard: &crate::LifecycleLockGuard,
    runtime: Option<&RuntimeContext>,
) -> Option<()> {
    let digest = |value: &serde_json::Value| cockpit_protocol::digest_json(value).ok();
    let inside =
        |path: &str| crate::task_authorization::native_record_bytes(root, Path::new(path)).ok();
    let parse =
        |path: &str, bytes: &[u8]| crate::parse_governance_json(&root.join(path), bytes).ok();
    let stored = &summary["recoveryRetryCommit"];
    if summary["recoveryRetryPending"] != true {
        return None;
    }
    let (retry_path, retry) =
        crate::historical_compatibility::load_recovery_decision_with_path(root, wi, runtime)
            .ok()??;
    let retry_wire = serde_json::to_value(&retry).ok()?;
    if retry.decision != "retry"
        || summary["recoveryRetryDecisionPath"] != repository_relative_path(root, &retry_path)
        || summary["recoveryRetryDecisionDigest"] != digest(&retry_wire)?.to_string()
        || stored["receipt"] != retry_wire
    {
        return None;
    }
    let retained = guard
        .read_retry_predecessor(&digest(summary)?, stored["predecessorBytes"].as_u64()?)
        .ok()?;
    if digest(&retained)? != retry.predecessor_summary_digest {
        return None;
    }

    let receipt_prefix = format!(".ai/decisions/{wi}.reopen.");
    let mut links = retry.evidence_refs.iter().filter_map(|path| {
        let key = path.strip_prefix(&receipt_prefix)?.strip_suffix(".json")?;
        let digest: Digest = format!("sha256:{key}").parse().ok()?;
        (format!(
            "{receipt_prefix}{}.json",
            digest.to_string().strip_prefix("sha256:")?
        ) == *path)
            .then_some((path, digest))
    });
    let (receipt_path, receipt_digest) = links.next()?;
    if links.next().is_some() {
        return None;
    }
    let receipt = parse(receipt_path, &inside(receipt_path)?)?;
    let sequence = receipt["sequence"].as_u64().filter(|value| *value > 0)?;
    let history = format!(".ai/work-items/archive-history/{wi}/{sequence}");
    let manifest_path = format!("{history}/{wi}.archive.json");
    let manifest = parse(&manifest_path, &inside(&manifest_path)?)?;
    let same_subject = receipt["workItemId"] == wi
        && receipt["repositoryId"] == retry.repository_id
        && manifest["workItemId"] == wi
        && manifest["repositoryId"] == retry.repository_id;
    let same_operation = receipt["decisionId"] == "work-item-reopen"
        && receipt["historyPath"] == history
        && receipt["runtimeDigest"] == retry.runtime_digest.to_string()
        && receipt["runtimeVersion"] == retry.runtime_version
        && receipt["actor"] == retry.actor
        && receipt["authoritySource"] == retry.authority_source
        && receipt["decidedAt"] == retry.decided_at
        && retry.reason
            == format!(
                "Reopen archived Work Item after {}: {}",
                receipt["trigger"].as_str()?,
                receipt["reason"].as_str()?
            )
        && manifest["state"] == "archived";
    let custody_content = digest(&receipt)? == receipt_digest
        && receipt["archiveManifestDigest"] == digest(&manifest)?.to_string();
    use crate::archived_reopen::artifact_handoff_rule::historical_artifact_reusable;
    if !historical_artifact_reusable!(same_subject, same_operation, custody_content) {
        return None;
    }

    let active_prefix = format!(".ai/work-items/active/{wi}");
    let archive_prefix = format!(".ai/work-items/archive/{wi}");
    let custody = receipt["restoredArtifacts"].as_array()?;
    let exact_artifact = |suffix: &str, archive_key: &str, expected: &[u8]| {
        let active = format!("{active_prefix}.{suffix}");
        let archived = format!("{archive_prefix}.{suffix}");
        let original = inside(&format!("{history}/{wi}.{suffix}"))?;
        let original_digest = Digest::sha256_bytes(&original).to_string();
        let restored_digest = Digest::sha256_bytes(expected).to_string();
        let mut matching = custody.iter().filter(|item| item["path"] == active);
        let item = matching.next()?;
        let exact_slot = matching.next().is_none()
            && manifest["files"][format!("{archive_key}Path")] == archived;
        let exact_content = manifest["files"][format!("{archive_key}Digest")] == original_digest
            && item["archivedDigest"] == original_digest
            && item["restoredDigest"] == restored_digest
            && std::str::from_utf8(&original)
                .ok()?
                .replace(&archive_prefix, &active_prefix)
                .as_bytes()
                == expected;
        historical_artifact_reusable!(same_subject, same_operation && exact_slot, exact_content)
            .then_some(())
    };

    let report = artifacts.first()?.1.as_deref()?;
    let markdown = artifacts.get(1)?.1.as_deref()?;
    let outcome_bytes = artifacts.get(2)?.1.as_deref()?;
    let events = artifacts.get(3)?.1.as_deref()?;
    exact_artifact("task-report.json", "taskReport", report)?;
    exact_artifact("task-report.md", "taskReportMarkdown", markdown)?;
    exact_artifact("outcome.json", "outcome", outcome_bytes)?;
    exact_artifact("events.jsonl", "events", events)?;
    let outcome = crate::parse_governance_json(&artifacts[2].0, outcome_bytes).ok()?;
    if retry.predecessor_outcome_digest.as_ref() != Some(&digest(&outcome)?)
        || retry.predecessor_events_digest.as_ref() != Some(&Digest::sha256_bytes(events))
    {
        return None;
    }

    crate::validate_task_outcome_projection_predecessors(
        summary,
        &root.join(format!("{active_prefix}.summary.json")),
    )
    .ok()?;
    let original_binding = &retained["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"];
    if original_binding.is_null() {
        return None;
    }
    summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
        .as_array()?
        .iter()
        .filter(|item| {
            item["finishBinding"] == *original_binding
                && item["taskReportJsonUtf8"].as_str().map(str::as_bytes) == Some(report)
                && item["taskReportMarkdownUtf8"].as_str().map(str::as_bytes) == Some(markdown)
                && item["outcomeJsonUtf8"].as_str().map(str::as_bytes) == Some(outcome_bytes)
        })
        .count()
        .eq(&1)
        .then_some(())
}
