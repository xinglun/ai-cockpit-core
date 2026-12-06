use cockpit_core::Digest;
use cockpit_protocol::{
    OutcomeState, RuntimeContext, UsageAssurance, UsageCoverage, UsageImportRequest, UsageReceipt,
    UsageRecordRequest, UsageSourceKind, UsageUnit,
};
use cockpit_repository::{
    OutcomeRenderView, WorkItemStartOptions, archive_work_item, attach, checkpoint_work_item,
    close_work_item_with_decision, finish_work_item, import_work_item_usage, outcome_render_input,
    outcome_v2, outcome_v2_with_runtime, preflight_work_item, query_work_item_usage,
    read_work_item_usage, read_work_item_usage_receipts, record_verification,
    record_work_item_usage, render_human_outcome_with_view, start_work_item_with_options,
    work_item_status_snapshot_with_runtime,
};
use std::{fs, process::Command, sync::Arc};

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root.path())
            .status()
            .expect("git init")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "fixture baseline",
            ])
            .current_dir(root.path())
            .status()
            .expect("git baseline commit")
            .success()
    );
    attach(root.path()).expect("attach");
    fs::write(
        root.path().join(".ai/evidence/source-usage.json"),
        b"{\"source\":\"caller-claim\"}\n",
    )
    .expect("source evidence");
    root
}

fn start(root: &std::path::Path, id: &str) {
    start_work_item_with_options(
        root,
        id,
        "usage fixture",
        "record explicit usage",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start work item");
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"usage test runtime"),
    }
}

fn request(root: &std::path::Path, id: &str, event: &str) -> UsageRecordRequest {
    let bytes = b"{\"source\":\"caller-claim\"}\n";
    UsageRecordRequest {
        schema_version: 1,
        repository_id: cockpit_repository::repository_id(root).to_string(),
        work_item_id: id.into(),
        source_event_id: event.into(),
        source_kind: UsageSourceKind::ProviderReported,
        actor: None,
        configured_model: Some("configured-model".into()),
        reported_model: Some("reported-model".into()),
        role: "implementer".into(),
        phase: "implementation".into(),
        unit: UsageUnit::Turn,
        input_tokens: Some(10),
        output_tokens: Some(5),
        cached_input_tokens: Some(3),
        reasoning_tokens: Some(2),
        source_observed_at: None,
        evidence_ref: ".ai/evidence/source-usage.json".into(),
        evidence_digest: Digest::sha256_bytes(bytes),
    }
}

fn finish_with_usage(root: &std::path::Path, id: &str) -> String {
    start(root, id);
    record_work_item_usage(root, &request(root, id, "turn-before-finish"), &runtime())
        .expect("record before finish");
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(root, &contract).expect("preflight");
    checkpoint_work_item(root, id).expect("checkpoint");
    record_verification(
        root,
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "1.0.1-test",
        &Digest::sha256_bytes(b"usage test runtime"),
    )
    .expect("verification");
    finish_work_item(root, id).expect("finish");
    read_work_item_usage(root, id, None)
        .expect("finish usage")
        .receipt_refs[0]
        .path
        .clone()
}

fn rewrite_archived_report_digest_chain(root: &std::path::Path, id: &str, report_bytes: &[u8]) {
    let archive = root.join(".ai/work-items/archive");
    let report_digest = Digest::sha256_bytes(report_bytes).to_string();
    let summary_path = archive.join(format!("{id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"]["taskReportJsonDigest"] =
        report_digest.clone().into();
    let summary_bytes = serde_json::to_vec_pretty(&summary).expect("serialize Summary");
    fs::write(&summary_path, &summary_bytes).expect("rewrite Summary digest binding");

    let events_path = archive.join(format!("{id}.events.jsonl"));
    let events = fs::read_to_string(&events_path).expect("events");
    let rebound_events = events
        .lines()
        .map(|line| {
            let mut event: serde_json::Value = serde_json::from_str(line).expect("event JSON");
            if event["eventType"] == "completed" {
                event["projectionBinding"]["taskReportJsonDigest"] = report_digest.clone().into();
            }
            serde_json::to_string(&event).expect("serialize event")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&events_path, &rebound_events).expect("rewrite event digest binding");

    let outcome_path = archive.join(format!("{id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("Outcome")).expect("Outcome JSON");
    outcome["taskReportDigest"] = report_digest.clone().into();
    let outcome_bytes = serde_json::to_vec_pretty(&outcome).expect("serialize Outcome");
    fs::write(&outcome_path, &outcome_bytes).expect("rewrite Outcome digest binding");

    let manifest_path = archive.join(format!("{id}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    manifest["files"]["taskReportDigest"] = report_digest.into();
    manifest["files"]["summaryDigest"] = Digest::sha256_bytes(&summary_bytes).to_string().into();
    manifest["files"]["eventsDigest"] = Digest::sha256_bytes(rebound_events.as_bytes())
        .to_string()
        .into();
    manifest["files"]["outcomeDigest"] = Digest::sha256_bytes(&outcome_bytes).to_string().into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("rewrite manifest digest chain");
}

#[test]
fn archived_report_reference_tamper_is_rejected_after_local_digest_rebinding() {
    let root = repository();
    let id = "WI-USAGE-REPORT-REFERENCE-TAMPER";
    finish_with_usage(root.path(), id);
    archive_work_item(root.path(), id).expect("archive");

    let report_path = root
        .path()
        .join(format!(".ai/work-items/archive/{id}.task-report.json"));
    let mut report: serde_json::Value =
        serde_json::from_slice(&fs::read(&report_path).expect("report bytes"))
            .expect("report JSON");
    report["bindings"]["evidenceRefs"] = serde_json::json!([".ai/evidence/foreign-receipt.json"]);
    let report_bytes = serde_json::to_vec_pretty(&report).expect("serialize report");
    fs::write(&report_path, &report_bytes).expect("write changed evidence reference");
    rewrite_archived_report_digest_chain(root.path(), id, &report_bytes);

    let observed = outcome_v2(root.path(), id).expect("read archived outcome");
    assert_ne!(
        observed.state,
        OutcomeState::Verified,
        "rebound file and manifest digests must not make a report differ from its frozen Outcome copy"
    );
}

#[test]
fn archived_usage_count_tamper_is_rejected_after_local_digest_rebinding() {
    let root = repository();
    let id = "WI-USAGE-REPORT-COUNT-TAMPER";
    finish_with_usage(root.path(), id);
    archive_work_item(root.path(), id).expect("archive");

    let report_path = root
        .path()
        .join(format!(".ai/work-items/archive/{id}.task-report.json"));
    let mut report: serde_json::Value =
        serde_json::from_slice(&fs::read(&report_path).expect("report bytes"))
            .expect("report JSON");
    report["usage"]["totals"]["inputTokens"] = serde_json::json!(11);
    report["usage"]["subtotals"][0]["counts"]["inputTokens"] = serde_json::json!(11);
    let report_bytes = serde_json::to_vec_pretty(&report).expect("serialize report");
    fs::write(&report_path, &report_bytes).expect("write changed usage counts");
    rewrite_archived_report_digest_chain(root.path(), id, &report_bytes);

    let observed = outcome_v2(root.path(), id).expect("read archived outcome");
    assert_ne!(
        observed.state,
        OutcomeState::Verified,
        "recomputed local digest bindings must not turn an altered usage count into a verified frozen snapshot"
    );
}

#[test]
fn frozen_usage_receipt_references_are_visible_in_markdown_and_all_human_views() {
    let root = repository();
    let id = "WI-USAGE-VISIBLE-REFS";
    let reference = finish_with_usage(root.path(), id);
    let report = root
        .path()
        .join(format!(".ai/work-items/active/{id}.task-report.json"));
    let frozen = fs::read(&report).expect("frozen report bytes");
    let digest = read_work_item_usage(root.path(), id, None)
        .expect("frozen usage")
        .receipt_refs[0]
        .digest
        .to_string();
    let markdown = fs::read_to_string(
        root.path()
            .join(format!(".ai/work-items/active/{id}.task-report.md")),
    )
    .expect("Markdown report");
    assert!(
        markdown.contains(&reference) && markdown.contains(&digest),
        "{markdown}"
    );
    for language in ["en", "zh", "ja"] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let outcome = outcome_render_input(root.path(), id).expect("read-only Outcome input");
            let rendered = render_human_outcome_with_view(&outcome, language, view);
            assert!(
                rendered.contains(&reference) && rendered.contains(&digest),
                "{language} {view:?}: {rendered}"
            );
        }
    }
    assert_eq!(fs::read(&report).expect("report unchanged"), frozen);
}

#[test]
fn received_at_tampering_is_rejected_before_cutoff_filtering() {
    let root = repository();
    let id = "WI-USAGE-TIME-TAMPER";
    start(root.path(), id);
    record_work_item_usage(root.path(), &request(root.path(), id, "turn-1"), &runtime())
        .expect("record usage");
    let reference = read_work_item_usage(root.path(), id, None)
        .expect("query original")
        .receipt_refs[0]
        .path
        .clone();
    let path = root.path().join(reference);
    let mut receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("receipt bytes")).expect("receipt JSON");
    receipt["receivedAt"] = "2999-01-01T00:00:00Z".into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&receipt).expect("tampered JSON"),
    )
    .expect("tamper receivedAt");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("receivedAt is bound to the receipt identity before cutoff");
    assert!(
        error.to_string().contains("usage receipt binding"),
        "{error}"
    );
}

#[test]
fn generated_markdown_includes_the_frozen_usage_counts_and_cutoff() {
    let root = repository();
    let id = "WI-USAGE-MARKDOWN";
    finish_with_usage(root.path(), id);
    let report: serde_json::Value = serde_json::from_slice(
        &fs::read(
            root.path()
                .join(format!(".ai/work-items/active/{id}.task-report.json")),
        )
        .expect("report JSON"),
    )
    .expect("decode report");
    let markdown = fs::read_to_string(
        root.path()
            .join(format!(".ai/work-items/active/{id}.task-report.md")),
    )
    .expect("report Markdown");
    assert!(markdown.contains("## Usage"), "{markdown}");
    assert!(markdown.contains("input 10, output 5, cached input 3, reasoning 2"));
    assert!(markdown.contains("caller_reported_usage_only"));
    assert!(markdown.contains(report["usage"]["cutoff"].as_str().expect("cutoff")));
    assert!(markdown.contains("caller claim"));
}

fn import_request(root: &std::path::Path, id: &str, bytes: &[u8]) -> UsageImportRequest {
    fs::write(root.join(".ai/evidence/import-source.json"), bytes).expect("source fixture");
    UsageImportRequest {
        schema_version: 1,
        repository_id: cockpit_repository::repository_id(root).to_string(),
        work_item_id: id.into(),
        source_format: "openai-response-json-v1".into(),
        source_ref: ".ai/evidence/import-source.json".into(),
        source_digest: Digest::sha256_bytes(bytes),
        actor: None,
        configured_model: None,
        role: "implementer".into(),
        phase: "implementation".into(),
    }
}

#[test]
fn imported_response_identity_rejects_rebinding_and_preserves_partial_counts() {
    let root = repository();
    let id = "WI-IMPORT-BOUND";
    start(root.path(), id);
    let bytes = br#"{"object":"response","status":"completed","id":"resp_shared","usage":{"input_tokens":7,"output_tokens":3}}"#;
    let input = import_request(root.path(), id, bytes);
    let first = import_work_item_usage(root.path(), &input, &runtime()).expect("import");
    assert_eq!(first.model_assurance, UsageAssurance::Unknown);
    assert_eq!(first.token_assurance, UsageAssurance::CallerClaim);
    assert_eq!(
        import_work_item_usage(root.path(), &input, &runtime()).expect("replay"),
        first
    );
    let summary = read_work_item_usage(root.path(), id, None).expect("summary");
    assert_eq!(summary.coverage, UsageCoverage::Partial);
    assert_eq!(summary.totals.input_tokens, Some(7));
    assert_eq!(summary.totals.output_tokens, Some(3));
    assert_eq!(summary.totals.cached_input_tokens, None);
    assert_eq!(summary.totals.reasoning_tokens, None);
    assert_eq!(summary.receipt_refs.len(), 1);
    fs::write(root.path().join(".ai/evidence/same-response.json"), bytes).expect("second path");
    let mut relocated = input.clone();
    relocated.source_ref = ".ai/evidence/same-response.json".into();
    assert!(import_work_item_usage(root.path(), &relocated, &runtime()).is_err());
    start(root.path(), "WI-IMPORT-FOREIGN");
    let mut foreign = input.clone();
    foreign.work_item_id = "WI-IMPORT-FOREIGN".into();
    assert!(import_work_item_usage(root.path(), &foreign, &runtime()).is_err());
    foreign = input.clone();
    foreign.repository_id = Digest::sha256_bytes(b"foreign repo").to_string();
    assert!(import_work_item_usage(root.path(), &foreign, &runtime()).is_err());
    assert_eq!(
        read_work_item_usage(root.path(), id, None)
            .expect("unchanged")
            .receipt_refs
            .len(),
        1
    );
}

#[test]
fn usage_import_rejects_changed_source_digest_and_duplicate_or_malformed_json() {
    let root = repository();
    let id = "WI-IMPORT-SOURCE";
    start(root.path(), id);
    let input = import_request(
        root.path(),
        id,
        br#"{"object":"response","id":"resp_source","status":"completed","usage":null}"#,
    );
    fs::write(root.path().join(&input.source_ref), b"changed bytes").expect("changed source");
    assert!(
        import_work_item_usage(root.path(), &input, &runtime())
            .expect_err("changed digest")
            .to_string()
            .contains("digest")
    );
    for bytes in [b"{ broken".as_slice(), br#"{"object":"response","id":"resp_source","status":"completed","usage":{"input_tokens":1,"input_tokens":9}}"#.as_slice()] {
        let input = import_request(root.path(), id, bytes);
        let error = import_work_item_usage(root.path(), &input, &runtime()).expect_err("invalid source").to_string();
        assert!(error.contains("malformed") && error.contains("duplicate"), "{error}");
    }
    assert!(
        read_work_item_usage(root.path(), id, None)
            .expect("read only")
            .receipt_refs
            .is_empty()
    );
}

#[test]
fn removed_finish_receipt_is_invalid_evidence_not_absent_usage() {
    let root = repository();
    let id = "WI-USAGE-REMOVED-FINISH";
    let reference = finish_with_usage(root.path(), id);
    fs::remove_file(root.path().join(&reference)).expect("remove bound receipt");
    let query_error = read_work_item_usage(root.path(), id, None)
        .expect_err("missing frozen receipt is not no_usage_receipts");
    assert!(
        query_error.to_string().contains("frozen usage"),
        "{query_error}"
    );
    let archive_error = archive_work_item(root.path(), id)
        .expect_err("archive cannot preserve a report with missing bound usage");
    assert!(
        archive_error.to_string().contains("frozen usage"),
        "{archive_error}"
    );
}

#[test]
fn rebound_future_receipt_cannot_escape_the_frozen_finish_cutoff() {
    let root = repository();
    let id = "WI-USAGE-FUTURE-REBOUND";
    let reference = finish_with_usage(root.path(), id);
    let path = root.path().join(reference);
    let mut receipt: UsageReceipt =
        serde_json::from_slice(&fs::read(&path).expect("receipt bytes")).expect("receipt");
    receipt.received_at = "2999-01-01T00:00:00Z".into();
    receipt.receipt_id = Digest::sha256_bytes(
        &serde_json::to_vec(&(
            receipt.schema_version,
            &receipt.request,
            &receipt.received_at,
            &receipt.source_observed_at,
            receipt.model_assurance,
            receipt.token_assurance,
        ))
        .expect("receipt binding"),
    );
    fs::write(
        &path,
        serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
    )
    .expect("rebind altered receipt");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("future receipt cannot disappear behind an old cutoff");
    assert!(error.to_string().contains("frozen usage"), "{error}");
    let error = archive_work_item(root.path(), id)
        .expect_err("archive must reject a shifted finish receipt");
    assert!(error.to_string().contains("frozen usage"), "{error}");
}

#[test]
fn removed_archived_receipt_blocks_close_without_rewriting_archive() {
    let root = repository();
    let id = "WI-USAGE-REMOVED-ARCHIVE";
    let reference = finish_with_usage(root.path(), id);
    archive_work_item(root.path(), id).expect("archive intact usage");
    let archive_path = root
        .path()
        .join(format!(".ai/work-items/archive/{id}.task-report.json"));
    let archive_bytes = fs::read(&archive_path).expect("frozen report");
    fs::remove_file(root.path().join(&reference)).expect("remove receipt after archive");
    let error = close_work_item_with_decision(root.path(), id, "approved")
        .expect_err("close cannot turn missing bound usage into empty totals");
    assert!(error.to_string().contains("frozen usage"), "{error}");
    assert_eq!(
        fs::read(&archive_path).expect("archive bytes"),
        archive_bytes
    );
}

fn closed_with_late_usage(root: &std::path::Path, id: &str) -> (String, Vec<u8>) {
    let finish_reference = finish_with_usage(root, id);
    archive_work_item(root, id).expect("archive finish report");
    let archive_report_path = root.join(format!(".ai/work-items/archive/{id}.task-report.json"));
    let archive_report_bytes = fs::read(&archive_report_path).expect("frozen archive report");
    record_work_item_usage(root, &request(root, id, "turn-after-archive"), &runtime())
        .expect("record late usage before close");
    close_work_item_with_decision(root, id, "approved").expect("close with late usage");
    assert_eq!(
        fs::read(&archive_report_path).expect("archive report remains frozen"),
        archive_report_bytes
    );
    let close_path = root.join(format!(".ai/decisions/{id}.close.json"));
    let close_bytes = fs::read(&close_path).expect("frozen close bytes");
    let refs = read_work_item_usage(root, id, None)
        .expect("normal closed usage is readable")
        .receipt_refs;
    assert_eq!(refs.len(), 2);
    let late = refs
        .into_iter()
        .find(|reference| reference.path != finish_reference)
        .expect("late receipt reference");
    (late.path, close_bytes)
}

#[test]
fn closed_outcome_uses_the_validated_final_usage_snapshot() {
    let root = repository();
    let id = "WI-USAGE-CLOSED-OUTCOME";
    let (_, close_bytes) = closed_with_late_usage(root.path(), id);
    let close: serde_json::Value = serde_json::from_slice(&close_bytes).expect("close JSON");
    let input = outcome_render_input(root.path(), id).expect("public Outcome input");
    let usage = input
        .outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.usage.as_ref())
        .expect("public Outcome usage");
    assert_eq!(usage.receipt_refs.len(), 2);
    assert_eq!(usage.totals.input_tokens, Some(20));
    assert_eq!(
        usage.cutoff,
        close["finalReport"]["usage"]["cutoff"]
            .as_str()
            .expect("close cutoff")
    );
    for (language, label, record_label) in [
        ("en", "Usage", "records: 2"),
        ("zh", "用量", "记录数: 2"),
        ("ja", "使用量", "記録数: 2"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let handoff = render_human_outcome_with_view(&input, language, view);
            assert!(handoff.contains(label), "{language} {view:?}: {handoff}");
            assert!(handoff.contains(record_label), "{handoff}");
            assert!(handoff.contains("20"), "{handoff}");
        }
    }
}

#[test]
fn historical_runtime_keeps_validated_close_usage_without_claiming_current_verification() {
    let root = repository();
    let id = "WI-USAGE-CLOSED-HISTORICAL-RUNTIME";
    let (_, close_bytes) = closed_with_late_usage(root.path(), id);
    let close: serde_json::Value = serde_json::from_slice(&close_bytes).expect("close JSON");
    let historical_runtime = RuntimeContext {
        runtime_version: "1.0.1-historical-reader".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"different outcome reader Runtime"),
    };

    let outcome = outcome_v2_with_runtime(root.path(), id, &historical_runtime)
        .expect("historical archive remains inspectable");
    assert_eq!(outcome.state, OutcomeState::NotReady);
    assert_eq!(
        outcome.historical_status.as_deref(),
        Some("runtime_historical")
    );
    let usage = outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.usage.as_ref())
        .expect("validated closed final report remains visible");
    assert_eq!(usage.receipt_refs.len(), 2);
    assert_eq!(usage.totals.input_tokens, Some(20));
    assert_eq!(
        usage.cutoff,
        close["finalReport"]["usage"]["cutoff"]
            .as_str()
            .expect("close cutoff")
    );
}

#[test]
fn removed_late_receipt_is_invalid_against_frozen_close_report() {
    let root = repository();
    let id = "WI-USAGE-REMOVED-CLOSE";
    let (reference, close_bytes) = closed_with_late_usage(root.path(), id);
    fs::remove_file(root.path().join(reference)).expect("remove late receipt");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("close report still binds the missing late receipt");
    assert!(error.to_string().contains("frozen usage"), "{error}");
    assert_eq!(
        fs::read(root.path().join(format!(".ai/decisions/{id}.close.json")))
            .expect("close remains readable"),
        close_bytes
    );
}

#[test]
fn rebound_future_late_receipt_cannot_escape_the_close_cutoff() {
    let root = repository();
    let id = "WI-USAGE-FUTURE-CLOSE";
    let (reference, _) = closed_with_late_usage(root.path(), id);
    let path = root.path().join(reference);
    let mut receipt: UsageReceipt =
        serde_json::from_slice(&fs::read(&path).expect("late receipt bytes")).expect("receipt");
    receipt.received_at = "2999-01-01T00:00:00Z".into();
    receipt.receipt_id = Digest::sha256_bytes(
        &serde_json::to_vec(&(
            receipt.schema_version,
            &receipt.request,
            &receipt.received_at,
            &receipt.source_observed_at,
            receipt.model_assurance,
            receipt.token_assurance,
        ))
        .expect("receipt binding"),
    );
    fs::write(
        &path,
        serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
    )
    .expect("rebind late receipt");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("shifted late receipt cannot disappear before close cutoff");
    assert!(error.to_string().contains("frozen usage"), "{error}");
}

#[test]
fn close_usage_query_rejects_wrong_final_report_digest_and_repository() {
    let root = repository();
    let id = "WI-USAGE-CLOSE-BINDING";
    let (_, original) = closed_with_late_usage(root.path(), id);
    let path = root.path().join(format!(".ai/decisions/{id}.close.json"));
    let mut close: serde_json::Value = serde_json::from_slice(&original).expect("close JSON");
    close["finalReportDigest"] = Digest::sha256_bytes(b"wrong close report")
        .to_string()
        .into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&close).expect("close JSON"),
    )
    .expect("alter close report digest");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("close report digest must match its final report");
    assert!(error.to_string().contains("frozen usage"), "{error}");

    close = serde_json::from_slice(&original).expect("original close JSON");
    close["repositoryId"] = Digest::sha256_bytes(b"other repository").to_string().into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&close).expect("close JSON"),
    )
    .expect("alter close repository");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("close decision must belong to the queried repository");
    assert!(error.to_string().contains("frozen usage"), "{error}");
}

#[test]
fn outcome_does_not_project_closed_when_final_usage_digest_is_invalid() {
    let root = repository();
    let id = "WI-USAGE-OUTCOME-CLOSE-BINDING";
    let (_, original) = closed_with_late_usage(root.path(), id);
    let path = root.path().join(format!(".ai/decisions/{id}.close.json"));
    let mut close: serde_json::Value = serde_json::from_slice(&original).expect("close JSON");
    close["finalReportDigest"] = Digest::sha256_bytes(b"wrong close report")
        .to_string()
        .into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&close).expect("close JSON"),
    )
    .expect("damage final usage binding");
    read_work_item_usage(root.path(), id, None).expect_err("direct query remains strict");
    let input = outcome_render_input(root.path(), id).expect("read-only outcome projection");
    assert_ne!(input.lifecycle_status, "closed");
    assert!(input.archived_unclosed);
    assert_ne!(
        input.outcome.decision_state,
        Some(cockpit_core::DecisionState::Green)
    );
    let usage = input
        .outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.usage.as_ref())
        .expect("usage projection");
    assert!(
        usage
            .unknown_reasons
            .contains(&"frozen_usage_invalid".into())
    );
    let json = serde_json::to_value(&input.outcome).expect("JSON projection");
    assert_eq!(
        json["taskOutcomeReport"]["usage"]["unknownReasons"][0],
        "frozen_usage_invalid"
    );
    for language in ["en", "zh", "ja"] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let rendered = render_human_outcome_with_view(&input, language, view);
            assert!(!rendered.contains("🟢"), "{language} {view:?}: {rendered}");
            assert!(
                rendered.contains("frozen_usage_invalid"),
                "{language} {view:?}: {rendered}"
            );
        }
    }
}

#[test]
fn close_cannot_downgrade_frozen_usage_by_dropping_final_report_fields() {
    let root = repository();
    let id = "WI-USAGE-CLOSE-DOWNGRADE";
    let (late_reference, close_bytes) = closed_with_late_usage(root.path(), id);
    let path = root.path().join(format!(".ai/decisions/{id}.close.json"));
    let mut close: serde_json::Value = serde_json::from_slice(&close_bytes).expect("close JSON");
    close
        .as_object_mut()
        .expect("close object")
        .remove("finalReport");
    close
        .as_object_mut()
        .expect("close object")
        .remove("usageCutoff");
    fs::write(
        &path,
        serde_json::to_vec_pretty(&close).expect("close JSON"),
    )
    .expect("remove close fields");
    fs::remove_file(root.path().join(late_reference)).expect("remove late receipt");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("current close cannot become legacy by deleting final usage fields");
    assert!(error.to_string().contains("frozen usage"), "{error}");
}

#[test]
fn close_with_usage_claim_cannot_become_historical_by_dropping_cutoff() {
    let root = repository();
    let id = "WI-USAGE-CLOSE-CUTOFF-DOWNGRADE";
    let (_, close_bytes) = closed_with_late_usage(root.path(), id);
    let path = root.path().join(format!(".ai/decisions/{id}.close.json"));
    let mut close: serde_json::Value = serde_json::from_slice(&close_bytes).expect("close JSON");
    close["finalReport"]
        .as_object_mut()
        .expect("final report")
        .remove("usage");
    close["finalReportDigest"] = cockpit_protocol::digest_json(&close["finalReport"])
        .expect("report digest")
        .to_string()
        .into();
    close
        .as_object_mut()
        .expect("close object")
        .remove("usageCutoff");
    fs::write(
        &path,
        serde_json::to_vec_pretty(&close).expect("close JSON"),
    )
    .expect("remove close usage fields");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("usage-backed close cannot masquerade as a historical close");
    assert!(error.to_string().contains("frozen usage"), "{error}");
    let status = work_item_status_snapshot_with_runtime(root.path(), id, &runtime())
        .expect("read-only status reports invalid frozen usage");
    assert_ne!(
        status.lifecycle_phase, "closed",
        "unexpected closed status with unknowns={:?} and blockers={:?}",
        status.unknowns, status.blockers
    );
    assert!(status.unknowns.contains(&"frozen_usage_invalid".into()));
}

#[test]
fn current_policy_report_cannot_be_downgraded_to_legacy_by_removing_usage_fields() {
    let root = repository();
    let id = "WI-USAGE-LEGACY-CLOSE";
    start(root.path(), id);
    let contract = root
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(root.path(), &contract).expect("preflight");
    checkpoint_work_item(root.path(), id).expect("checkpoint");
    record_verification(
        root.path(),
        id,
        &serde_json::json!({"passed":true,"nodesPlanned":1}),
        "1.0.1-test",
        &Digest::sha256_bytes(b"usage test runtime"),
    )
    .expect("verification");
    finish_work_item(root.path(), id).expect("finish");
    let report_path = root
        .path()
        .join(format!(".ai/work-items/active/{id}.task-report.json"));
    let mut report: serde_json::Value =
        serde_json::from_slice(&fs::read(&report_path).expect("report")).expect("report JSON");
    report
        .as_object_mut()
        .expect("report object")
        .remove("usage");
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&report).expect("report JSON"),
    )
    .expect("make pre-usage report shape");
    let error = archive_work_item(root.path(), id)
        .expect_err("current policy binding rejects a report rewritten as legacy");
    assert!(
        error.to_string().contains("policy") || error.to_string().contains("binding"),
        "{error}"
    );
}

#[cfg(windows)]
#[test]
fn windows_usage_directory_probe_reads_regular_child_handle() {
    let root = repository();
    let id = "WI-USAGE-WINDOWS-PROBE";
    start(root.path(), id);
    record_work_item_usage(root.path(), &request(root.path(), id, "turn-1"), &runtime())
        .expect("record creates the real usage lock and directory");
    assert_eq!(
        read_work_item_usage(root.path(), id, None)
            .expect("read appended receipt")
            .receipt_refs
            .len(),
        1
    );
}

#[test]
fn usage_directory_without_lock_is_incomplete_and_read_only() {
    let root = repository();
    let id = "WI-USAGE-INCOMPLETE-DIRECTORY";
    fs::create_dir_all(root.path().join(".ai/evidence/usage"))
        .expect("create incomplete usage directory");
    let error = read_work_item_usage(root.path(), id, None)
        .expect_err("a usage directory without its lock is incomplete");
    assert!(error.to_string().contains("evidence_missing"), "{error}");
    assert!(!root.path().join(".ai/locks/usage.lock").exists());
}

#[cfg(unix)]
#[test]
fn usage_directory_probe_rejects_symlink_without_following_target() {
    let root = repository();
    let outside = tempfile::tempdir().expect("outside directory");
    std::os::unix::fs::symlink(outside.path(), root.path().join(".ai/evidence/usage"))
        .expect("usage directory symlink");
    let error = read_work_item_usage(root.path(), "WI-USAGE-LINK", None)
        .expect_err("usage reader must not traverse symlinked directory");
    assert!(error.to_string().contains("usage"), "{error}");
    assert!(outside.path().is_dir());
}

#[test]
fn reported_counts_and_agent_estimates_never_mix() {
    let root = repository();
    let id = "WI-USAGE-ESTIMATE";
    start(root.path(), id);
    let mut estimate = request(root.path(), id, "agent-estimate:wi-finish");
    estimate.source_kind = UsageSourceKind::AgentEstimate;
    estimate.unit = UsageUnit::Invocation;
    estimate.input_tokens = Some(500);
    estimate.cached_input_tokens = None;
    estimate.reasoning_tokens = None;
    let first = record_work_item_usage(root.path(), &estimate, &runtime()).unwrap();
    assert_eq!(
        record_work_item_usage(root.path(), &estimate, &runtime()).unwrap(),
        first
    );
    let only_estimate = read_work_item_usage(root.path(), id, None).unwrap();
    assert_eq!(only_estimate.coverage, UsageCoverage::Unknown);
    assert_eq!(only_estimate.totals.input_tokens, None);
    assert_eq!(only_estimate.agent_estimates[0].input_tokens, Some(500));
    assert_eq!(only_estimate.agent_estimates[0].reasoning_tokens, None);
    let mut host = request(root.path(), id, "example-host:turn-1");
    host.source_kind = UsageSourceKind::HostReported;
    record_work_item_usage(root.path(), &host, &runtime()).unwrap();
    let both = read_work_item_usage(root.path(), id, None).unwrap();
    assert_eq!(both.totals.input_tokens, Some(10));
    assert_eq!(both.agent_estimates, only_estimate.agent_estimates);
    assert_eq!(both.receipt_refs.len(), 2);
    assert_eq!(both.subtotals.len(), 1);
    assert_eq!(
        both.subtotals[0].source_kinds,
        [UsageSourceKind::HostReported]
    );
}

#[test]
fn usage_is_idempotent_bound_and_does_not_double_count_subsets() {
    let root = repository();
    start(root.path(), "WI-USAGE");
    let first_request = request(root.path(), "WI-USAGE", "turn-1");
    let first = record_work_item_usage(root.path(), &first_request, &runtime()).expect("record");
    let replay =
        record_work_item_usage(root.path(), &first_request, &runtime()).expect("idempotent replay");
    assert_eq!(first, replay);
    assert_eq!(first.model_assurance, UsageAssurance::CallerClaim);
    assert_eq!(first.token_assurance, UsageAssurance::CallerClaim);
    assert!(first.source_observed_at.is_none());
    assert!(!first.received_at.is_empty());
    let mut conflicting = first_request.clone();
    conflicting.output_tokens = Some(6);
    assert!(record_work_item_usage(root.path(), &conflicting, &runtime()).is_err());
    let mut overlapping_source = first_request.clone();
    overlapping_source.source_kind = UsageSourceKind::HostReported;
    assert!(record_work_item_usage(root.path(), &overlapping_source, &runtime()).is_err());
    let mut overlapping_unit = first_request.clone();
    overlapping_unit.source_event_id = "invocation-2".into();
    overlapping_unit.unit = UsageUnit::Invocation;
    assert!(record_work_item_usage(root.path(), &overlapping_unit, &runtime()).is_err());
    let mut wrong_work_item = first_request.clone();
    wrong_work_item.work_item_id = "WI-OTHER".into();
    start(root.path(), "WI-OTHER");
    let cross_work_item = record_work_item_usage(root.path(), &wrong_work_item, &runtime())
        .expect_err("one source event cannot be bound to another Work Item");
    assert!(
        cross_work_item
            .to_string()
            .contains("different content, source kind, or Work Item"),
        "{cross_work_item}"
    );
    let summary = read_work_item_usage(root.path(), "WI-USAGE", None).expect("query");
    assert_eq!(summary.coverage, UsageCoverage::Partial);
    assert_eq!(summary.receipt_refs.len(), 1);
    assert_eq!(summary.totals.input_tokens, Some(10));
    assert_eq!(summary.totals.output_tokens, Some(5));
    assert_eq!(summary.totals.cached_input_tokens, Some(3));
    assert_eq!(summary.totals.reasoning_tokens, Some(2));
    assert_eq!(
        summary.subtotals[0].reported_model.as_deref(),
        Some("reported-model")
    );
    assert_eq!(summary.subtotals[0].configured_models, ["configured-model"]);
    assert_eq!(
        summary.subtotals[0].source_kinds,
        [UsageSourceKind::ProviderReported]
    );
    assert_eq!(
        summary.subtotals[0].model_assurance,
        UsageAssurance::CallerClaim
    );
    assert_eq!(
        summary.subtotals[0].token_assurance,
        UsageAssurance::CallerClaim
    );
    let metadata = read_work_item_usage_receipts(root.path(), "WI-USAGE", None)
        .expect("read receipt metadata without source payload");
    assert_eq!(metadata, vec![first]);
    assert_eq!(
        query_work_item_usage(root.path(), "WI-USAGE", None, Some("reported-model"))
            .expect("actual model filter")
            .receipt_refs
            .len(),
        1
    );
    assert!(
        query_work_item_usage(root.path(), "WI-USAGE", None, Some("configured-model"))
            .expect("configured model is not actual model")
            .receipt_refs
            .is_empty()
    );
}

#[test]
fn usage_matrix_keeps_model_role_phase_source_and_unknown_counts_distinct() {
    let root = repository();
    let id = "WI-USAGE-MATRIX";
    start(root.path(), id);
    let mut first = request(root.path(), id, "turn-provider");
    first.reported_model = Some("model-a".into());
    first.configured_model = Some("configured-a".into());
    record_work_item_usage(root.path(), &first, &runtime()).expect("provider claim");

    let mut second = request(root.path(), id, "turn-host");
    second.source_kind = UsageSourceKind::HostReported;
    second.reported_model = Some("model-b".into());
    second.configured_model = Some("configured-b".into());
    second.role = "reviewer".into();
    second.phase = "review".into();
    second.input_tokens = Some(20);
    second.output_tokens = Some(7);
    second.cached_input_tokens = Some(4);
    second.reasoning_tokens = Some(1);
    record_work_item_usage(root.path(), &second, &runtime()).expect("host claim");

    let mut third = request(root.path(), id, "turn-agent");
    third.source_kind = UsageSourceKind::AgentDeclared;
    third.reported_model = Some("model-a".into());
    third.configured_model = Some("configured-c".into());
    third.input_tokens = None;
    third.output_tokens = Some(2);
    third.cached_input_tokens = None;
    third.reasoning_tokens = Some(1);
    record_work_item_usage(root.path(), &third, &runtime()).expect("partial agent claim");

    let summary = read_work_item_usage(root.path(), id, None).expect("matrix summary");
    assert_eq!(summary.coverage, UsageCoverage::Partial);
    assert!(
        summary
            .unknown_reasons
            .contains(&"token_count_unknown".into())
    );
    assert_eq!(summary.receipt_refs.len(), 3);
    assert_eq!(summary.totals.input_tokens, None);
    assert_eq!(summary.totals.output_tokens, Some(14));
    assert_eq!(summary.totals.cached_input_tokens, None);
    assert_eq!(summary.totals.reasoning_tokens, Some(4));
    assert_eq!(summary.subtotals.len(), 2);
    let model_a = summary
        .subtotals
        .iter()
        .find(|row| row.reported_model.as_deref() == Some("model-a"))
        .expect("model a");
    assert_eq!(
        (model_a.role.as_str(), model_a.phase.as_str()),
        ("implementer", "implementation")
    );
    assert_eq!(model_a.record_count, 2);
    assert_eq!(model_a.configured_models, ["configured-a", "configured-c"]);
    assert_eq!(
        model_a.source_kinds,
        [
            UsageSourceKind::ProviderReported,
            UsageSourceKind::AgentDeclared
        ]
    );
    assert_eq!(model_a.counts.input_tokens, None);
    assert_eq!(model_a.counts.output_tokens, Some(7));
    let model_b = summary
        .subtotals
        .iter()
        .find(|row| row.reported_model.as_deref() == Some("model-b"))
        .expect("model b");
    assert_eq!(
        (model_b.role.as_str(), model_b.phase.as_str()),
        ("reviewer", "review")
    );
    assert_eq!(model_b.counts.input_tokens, Some(20));
    assert_eq!(model_b.counts.output_tokens, Some(7));
    assert_eq!(model_b.model_assurance, UsageAssurance::CallerClaim);
    assert_eq!(model_b.token_assurance, UsageAssurance::CallerClaim);

    let filtered = query_work_item_usage(root.path(), id, None, Some("model-a"))
        .expect("reported model filter");
    assert_eq!(filtered.receipt_refs.len(), 2);
    assert_eq!(filtered.totals.output_tokens, Some(7));
    assert_eq!(filtered.totals.input_tokens, None);
    let unknown_unit = serde_json::to_value(&first).expect("request JSON");
    let mut cumulative = unknown_unit;
    cumulative["unit"] = "cumulative".into();
    assert!(serde_json::from_value::<UsageRecordRequest>(cumulative).is_err());
    assert_eq!(
        read_work_item_usage(root.path(), id, None)
            .expect("unchanged receipts")
            .receipt_refs
            .len(),
        3
    );
}

#[test]
fn unknown_counts_remain_null_and_source_time_needs_trusted_provenance() {
    let root = repository();
    start(root.path(), "WI-UNKNOWN");
    let store_path = root.path().join(".ai/evidence/usage");
    assert!(!store_path.exists());
    let empty = read_work_item_usage(root.path(), "WI-UNKNOWN", None).expect("empty query");
    assert!(
        !store_path.exists(),
        "a read-only query must not create receipts"
    );
    assert_eq!(empty.coverage, UsageCoverage::Unknown);
    assert_eq!(empty.unknown_reasons, ["no_usage_receipts"]);
    assert_eq!(empty.totals.input_tokens, None);
    let mut request = request(root.path(), "WI-UNKNOWN", "turn-1");
    request.source_observed_at = Some("2026-10-07T08:00:00+09:00".into());
    assert!(record_work_item_usage(root.path(), &request, &runtime()).is_err());
    request.source_observed_at = None;
    request.input_tokens = None;
    request.cached_input_tokens = None;
    record_work_item_usage(root.path(), &request, &runtime()).expect("record unknown count");
    let summary = read_work_item_usage(root.path(), "WI-UNKNOWN", None).expect("query");
    assert_eq!(summary.totals.input_tokens, None);
    assert_eq!(summary.totals.output_tokens, Some(5));
}

#[test]
fn concurrent_appends_are_atomic_and_overflow_rejects() {
    let root = repository();
    start(root.path(), "WI-PARALLEL-USAGE");
    let path = Arc::new(root.path().to_path_buf());
    let handles = (0..8)
        .map(|index| {
            let path = Arc::clone(&path);
            std::thread::spawn(move || {
                let request = request(&path, "WI-PARALLEL-USAGE", &format!("turn-{index}"));
                record_work_item_usage(&path, &request, &runtime()).expect("concurrent record")
            })
        })
        .collect::<Vec<_>>();
    for handle in handles {
        handle.join().expect("thread");
    }
    let summary = read_work_item_usage(&path, "WI-PARALLEL-USAGE", None).expect("query");
    assert_eq!(summary.receipt_refs.len(), 8);
    assert_eq!(summary.totals.input_tokens, Some(80));
    let mut overflow = request(&path, "WI-PARALLEL-USAGE", "turn-overflow");
    overflow.input_tokens = Some(u64::MAX);
    overflow.cached_input_tokens = Some(0);
    assert!(record_work_item_usage(&path, &overflow, &runtime()).is_err());
    assert_eq!(
        read_work_item_usage(&path, "WI-PARALLEL-USAGE", None)
            .expect("query")
            .receipt_refs
            .len(),
        8
    );
}

#[test]
fn archived_unclosed_usage_updates_only_the_distinct_close_report() {
    let root = repository();
    let id = "WI-USAGE-CLOSE";
    start(root.path(), id);
    record_work_item_usage(
        root.path(),
        &request(root.path(), id, "turn-before-finish"),
        &runtime(),
    )
    .expect("record before finish");
    let contract = root
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(root.path(), &contract).expect("preflight");
    checkpoint_work_item(root.path(), id).expect("checkpoint");
    record_verification(
        root.path(),
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "1.0.1-test",
        &Digest::sha256_bytes(b"usage test runtime"),
    )
    .expect("verification");
    finish_work_item(root.path(), id).expect("finish");
    let active_path = root
        .path()
        .join(format!(".ai/work-items/active/{id}.task-report.json"));
    let finish_bytes = fs::read(&active_path).expect("finish report bytes");
    let finish: serde_json::Value = serde_json::from_slice(&finish_bytes).expect("finish report");
    assert_eq!(
        finish["usage"]["receiptRefs"]
            .as_array()
            .expect("refs")
            .len(),
        1,
        "{}",
        finish["usage"]
    );
    record_work_item_usage(
        root.path(),
        &request(root.path(), id, "turn-after-finish"),
        &runtime(),
    )
    .expect("record after finish before archive");
    archive_work_item(root.path(), id).expect("archive");
    let archive_path = root
        .path()
        .join(format!(".ai/work-items/archive/{id}.task-report.json"));
    assert_eq!(
        fs::read(&archive_path).expect("archive report"),
        finish_bytes
    );
    record_work_item_usage(
        root.path(),
        &request(root.path(), id, "turn-after-archive"),
        &runtime(),
    )
    .expect("record after archive before close");
    assert_eq!(
        fs::read(&archive_path).expect("frozen archive report"),
        finish_bytes
    );
    close_work_item_with_decision(root.path(), id, "approved").expect("close");
    let close: serde_json::Value = serde_json::from_slice(
        &fs::read(root.path().join(format!(".ai/decisions/{id}.close.json"))).expect("close"),
    )
    .expect("close JSON");
    assert_eq!(
        close["finalReport"]["usage"]["receiptRefs"]
            .as_array()
            .expect("final refs")
            .len(),
        3
    );
    assert_ne!(
        close["finalReport"]["usage"]["cutoff"],
        finish["usage"]["cutoff"]
    );
    assert_eq!(
        fs::read(&archive_path).expect("frozen archive report"),
        finish_bytes
    );
    assert!(
        record_work_item_usage(
            root.path(),
            &request(root.path(), id, "turn-after-close"),
            &runtime()
        )
        .is_err()
    );
}
