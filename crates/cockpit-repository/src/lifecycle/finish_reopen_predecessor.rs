use super::*;

type ArtifactSnapshot = (PathBuf, Option<Vec<u8>>);

type HistoricalFinishPayloads<'a> = (&'a [u8], &'a [u8], &'a [u8], &'a [u8]);

#[derive(Clone, Copy)]
enum HistoricalFinishArtifact {
    ReportJson,
    ReportMarkdown,
    Outcome,
    Events,
}

impl HistoricalFinishArtifact {
    const ALL: [Self; 4] = [
        Self::ReportJson,
        Self::ReportMarkdown,
        Self::Outcome,
        Self::Events,
    ];

    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::ReportJson => ("task-report.json", "taskReport"),
            Self::ReportMarkdown => ("task-report.md", "taskReportMarkdown"),
            Self::Outcome => ("outcome.json", "outcome"),
            Self::Events => ("events.jsonl", "events"),
        }
    }
}

fn historical_finish_snapshot_payloads<'a>(
    root: &Path,
    wi: &str,
    artifacts: &'a [ArtifactSnapshot],
) -> Option<HistoricalFinishPayloads<'a>> {
    use crate::archived_reopen::artifact_handoff_rule::historical_finish_snapshot_slots;

    let active = root.join(".ai/work-items/active");
    let expected =
        HistoricalFinishArtifact::ALL.map(|kind| active.join(format!("{wi}.{}", kind.names().0)));
    let slot = |index: usize| {
        artifacts
            .get(index)
            .map(|(path, bytes)| (path.as_path(), bytes.as_deref()))
    };
    historical_finish_snapshot_slots!(
        artifacts.len(),
        slot(0),
        slot(1),
        slot(2),
        slot(3),
        (
            expected[0].as_path(),
            expected[1].as_path(),
            expected[2].as_path(),
            expected[3].as_path()
        ),
        |left: &Path, right: &Path| left == right
    )
}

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

    use crate::archived_reopen::artifact_handoff_rule::{
        historical_artifact_operation_matches, historical_artifact_slot_matches,
        historical_artifact_unique_match, historical_artifact_unique_predecessor_count,
        historical_finish_projection_matches, historical_reopen_operation_matches,
    };
    let receipt_prefix = format!(".ai/decisions/{wi}.reopen.");
    let mut links = retry.evidence_refs.iter().filter_map(|path| {
        let key = path.strip_prefix(&receipt_prefix)?.strip_suffix(".json")?;
        let digest: Digest = format!("sha256:{key}").parse().ok()?;
        historical_artifact_operation_matches!(
            format!(
                "{receipt_prefix}{}.json",
                digest.to_string().strip_prefix("sha256:")?
            ),
            *path
        )
        .then_some((path, digest))
    });
    let (receipt_path, receipt_digest) =
        historical_artifact_unique_match!(links.next(), links.next())?;
    let receipt = parse(receipt_path, &inside(receipt_path)?)?;
    let sequence = receipt["sequence"].as_u64().filter(|value| *value > 0)?;
    let history = format!(".ai/work-items/archive-history/{wi}/{sequence}");
    let manifest_path = format!("{history}/{wi}.archive.json");
    let manifest = parse(&manifest_path, &inside(&manifest_path)?)?;
    use crate::archived_reopen::artifact_handoff_rule::{
        historical_artifact_custody_digests_match, historical_artifact_restored_content_matches,
        historical_artifact_reusable, historical_artifact_subject_matches,
    };
    let same_subject = historical_artifact_subject_matches!(
        receipt["workItemId"],
        wi,
        receipt["repositoryId"],
        retry.repository_id
    ) && historical_artifact_subject_matches!(
        manifest["workItemId"],
        wi,
        manifest["repositoryId"],
        retry.repository_id
    );
    let same_operation = historical_reopen_operation_matches!(
        receipt["decisionId"],
        "work-item-reopen",
        receipt["historyPath"],
        history,
        receipt["runtimeDigest"],
        retry.runtime_digest.to_string(),
        receipt["runtimeVersion"],
        retry.runtime_version,
        receipt["actor"],
        retry.actor,
        receipt["authoritySource"],
        retry.authority_source,
        receipt["decidedAt"],
        retry.decided_at,
        retry.reason,
        format!(
            "Reopen archived Work Item after {}: {}",
            receipt["trigger"].as_str()?,
            receipt["reason"].as_str()?
        ),
        manifest["state"],
        "archived"
    );
    let custody_content = historical_artifact_custody_digests_match!(
        digest(&receipt)?,
        receipt_digest,
        receipt["archiveManifestDigest"],
        digest(&manifest)?.to_string()
    );
    if !historical_artifact_reusable!(same_subject, same_operation, custody_content) {
        return None;
    }

    let active_prefix = format!(".ai/work-items/active/{wi}");
    let archive_prefix = format!(".ai/work-items/archive/{wi}");
    let custody = receipt["restoredArtifacts"].as_array()?;
    let exact_artifact = |kind: HistoricalFinishArtifact, expected: &[u8]| {
        let (suffix, archive_key) = kind.names();
        let active = format!("{active_prefix}.{suffix}");
        let archived = format!("{archive_prefix}.{suffix}");
        let original = inside(&format!("{history}/{wi}.{suffix}"))?;
        let original_digest = Digest::sha256_bytes(&original).to_string();
        let restored_digest = Digest::sha256_bytes(expected).to_string();
        let mut matching = custody.iter().filter(|item| item["path"] == active);
        let item = matching.next()?;
        let exact_slot = historical_artifact_slot_matches!(
            matching.next(),
            manifest["files"][format!("{archive_key}Path")],
            archived
        );
        let exact_content = historical_artifact_restored_content_matches!(
            manifest["files"][format!("{archive_key}Digest")],
            item["archivedDigest"],
            original_digest,
            item["restoredDigest"],
            restored_digest,
            std::str::from_utf8(&original)
                .ok()?
                .replace(&archive_prefix, &active_prefix)
                .as_bytes(),
            expected
        );
        historical_artifact_reusable!(same_subject, same_operation && exact_slot, exact_content)
            .then_some(())
    };

    let (report, markdown, outcome_bytes, events) =
        historical_finish_snapshot_payloads(root, wi, artifacts)?;
    exact_artifact(HistoricalFinishArtifact::ReportJson, report)?;
    exact_artifact(HistoricalFinishArtifact::ReportMarkdown, markdown)?;
    exact_artifact(HistoricalFinishArtifact::Outcome, outcome_bytes)?;
    exact_artifact(HistoricalFinishArtifact::Events, events)?;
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
    historical_artifact_unique_predecessor_count!(
        summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()?
            .iter()
            .filter(|item| {
                historical_finish_projection_matches!(
                    item["finishBinding"],
                    *original_binding,
                    item["taskReportJsonUtf8"].as_str().map(str::as_bytes),
                    report,
                    item["taskReportMarkdownUtf8"].as_str().map(str::as_bytes),
                    markdown,
                    item["outcomeJsonUtf8"].as_str().map(str::as_bytes),
                    outcome_bytes
                )
            })
            .count()
    )
    .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_finish_snapshot_has_exactly_four_named_distinct_slots() {
        let root = Path::new("/synthetic");
        let wi = "WI-EXACT";
        let active = root.join(".ai/work-items/active");
        let exact: Vec<_> = [
            "task-report.json",
            "task-report.md",
            "outcome.json",
            "events.jsonl",
        ]
        .iter()
        .enumerate()
        .map(|(index, suffix)| {
            (
                active.join(format!("{wi}.{suffix}")),
                Some(vec![index as u8]),
            )
        })
        .collect();
        assert_eq!(
            historical_finish_snapshot_payloads(root, wi, &exact),
            Some((&[0u8][..], &[1u8][..], &[2u8][..], &[3u8][..]))
        );
        let mut duplicate = exact.clone();
        duplicate[1].0 = duplicate[0].0.clone();
        assert!(historical_finish_snapshot_payloads(root, wi, &duplicate).is_none());
        let mut swapped = exact.clone();
        swapped.swap(0, 1);
        assert!(historical_finish_snapshot_payloads(root, wi, &swapped).is_none());
        let mut extra = exact.clone();
        extra.push(exact[0].clone());
        assert!(historical_finish_snapshot_payloads(root, wi, &extra).is_none());
        let mut missing = exact.clone();
        missing[2].1 = None;
        assert!(historical_finish_snapshot_payloads(root, wi, &missing).is_none());
        let mut foreign = exact.clone();
        foreign[3].0 = active.join("WI-OTHER.events.jsonl");
        assert!(historical_finish_snapshot_payloads(root, wi, &foreign).is_none());
    }
}
