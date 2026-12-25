use super::*;

fn disable_fixture_autocrlf(root: &Path) {
    assert!(
        Command::new("git")
            .args(["config", "--local", "core.autocrlf", "false"])
            .current_dir(root)
            .status()
            .expect("set temporary repository line-ending policy")
            .success(),
        "could not set temporary repository core.autocrlf=false"
    );
}

pub(super) fn clone_shared_no_checkout(source: &Path, destination: &Path) {
    let output = Command::new("git")
        .args(["clone", "--quiet", "--shared", "--no-checkout", "--", "."])
        .arg(destination)
        .current_dir(source)
        .output()
        .expect("clone fixed history from its Git working directory");
    assert!(
        output.status.success(),
        "fixed history clone failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn preserve_ai_bytes_in_fixture(root: &Path) {
    fs::write(root.join(".git/info/attributes"), b"/.ai/** -text\n")
        .expect("preserve exact historical evidence bytes");
}

fn closed_usage_fixture() -> (tempfile::TempDir, String) {
    let root = tempfile::tempdir().expect("usage race fixture");
    fs::write(root.path().join("README.md"), "fixture\n").expect("README");
    assert!(
        Command::new("git")
            .args(["init", "-q", "--initial-branch=main"])
            .current_dir(root.path())
            .status()
            .expect("git init")
            .success()
    );
    disable_fixture_autocrlf(root.path());
    assert!(
        Command::new("git")
            .args(["add", "."])
            .current_dir(root.path())
            .status()
            .expect("git add")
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
                "-qm",
                "usage race fixture",
            ])
            .current_dir(root.path())
            .status()
            .expect("git commit")
            .success()
    );
    attach(root.path()).expect("attach");
    let source_bytes = b"{\"source\":\"caller-claim\"}\n";
    fs::write(
        root.path().join(".ai/evidence/source-usage.json"),
        source_bytes,
    )
    .expect("usage source evidence");
    let work_item_id = "WI-CLOSE-CAPTURED-REPORT-RACE".to_owned();
    start_work_item_with_options(
        root.path(),
        &work_item_id,
        "close report capture fixture",
        "preserve the validated close projection",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let runtime = RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"close report capture runtime"),
    };
    let request = |event: &str| cockpit_protocol::UsageRecordRequest {
        schema_version: 1,
        repository_id: repository_id(root.path()).to_string(),
        work_item_id: work_item_id.clone(),
        source_event_id: event.into(),
        source_kind: cockpit_protocol::UsageSourceKind::ProviderReported,
        actor: None,
        configured_model: Some("configured-model".into()),
        reported_model: Some("reported-model".into()),
        role: "implementer".into(),
        phase: "implementation".into(),
        unit: cockpit_protocol::UsageUnit::Turn,
        input_tokens: Some(10),
        output_tokens: Some(5),
        cached_input_tokens: Some(3),
        reasoning_tokens: Some(2),
        source_observed_at: None,
        evidence_ref: ".ai/evidence/source-usage.json".into(),
        evidence_digest: Digest::sha256_bytes(source_bytes),
    };
    record_work_item_usage(root.path(), &request("before-finish"), &runtime)
        .expect("initial usage");
    let contract = root.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(root.path(), &contract).expect("preflight");
    checkpoint_work_item(root.path(), &work_item_id).expect("checkpoint");
    record_verification(
        root.path(),
        &work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )
    .expect("verification");
    finish_work_item(root.path(), &work_item_id).expect("finish");
    archive_work_item(root.path(), &work_item_id).expect("archive");
    record_work_item_usage(root.path(), &request("after-archive"), &runtime).expect("late usage");
    close_work_item_with_decision(root.path(), &work_item_id, "approved").expect("close");
    (root, work_item_id)
}

fn current_format_archive_fixture() -> (tempfile::TempDir, String) {
    let root = tempfile::tempdir().expect("current-format archive fixture");
    fs::write(root.path().join("README.md"), "fixture\n").expect("README");
    assert!(
        Command::new("git")
            .args(["init", "-q", "--initial-branch=main"])
            .current_dir(root.path())
            .status()
            .expect("git init")
            .success()
    );
    disable_fixture_autocrlf(root.path());
    assert!(
        Command::new("git")
            .args(["add", "."])
            .current_dir(root.path())
            .status()
            .expect("git add")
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
                "-qm",
                "current-format archive fixture",
            ])
            .current_dir(root.path())
            .status()
            .expect("git commit")
            .success()
    );
    attach(root.path()).expect("attach");
    let work_item_id = "WI-CURRENT-ARCHIVE-READ-SNAPSHOT".to_owned();
    start_work_item_with_options(
        root.path(),
        &work_item_id,
        "verify a current Task Outcome archive",
        "preserve its validated report bytes",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let runtime = RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"current archive snapshot runtime"),
    };
    let contract_path = root.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(root.path(), &contract_path).expect("preflight");
    checkpoint_work_item(root.path(), &work_item_id).expect("checkpoint");
    record_verification(
        root.path(),
        &work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )
    .expect("verification");
    finish_work_item(root.path(), &work_item_id).expect("finish");
    archive_work_item(root.path(), &work_item_id).expect("archive");
    (root, work_item_id)
}

fn synthetic_legacy_archive_fixture_from_current() -> (
    tempfile::TempDir,
    String,
    serde_json::Value,
    TaskOutcomeReport,
) {
    let (fixture, work_item_id) = current_format_archive_fixture();
    let root = fixture.path();
    let archive = root.join(".ai/work-items/archive");
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));

    let mut summary = read_json(&summary_path).expect("current archive Summary");
    let mut outcome = read_json(&outcome_path).expect("current archive Outcome");
    let mut manifest = read_json(&manifest_path).expect("current archive manifest");
    let mut report: TaskOutcomeReport =
        serde_json::from_slice(&fs::read(&report_path).expect("current Task Outcome JSON"))
            .expect("current Task Outcome schema");
    let mut evidence =
        read_json(&root.join(&evidence_path)).expect("current verification evidence");

    let source_digest: Digest =
        serde_json::from_value(summary["preflightRepositorySnapshotDigest"].clone())
            .expect("preflight source digest");
    let contract_digest = summary["preflightContractDigest"].clone();
    report.bindings.repository_snapshot_digest = Some(source_digest.clone());
    report.bindings.evidence_refs = vec![evidence_path.clone()];

    let mut receipt = serde_json::json!({
        "passed": true,
        "results": [],
        "receiptCandidates": []
    });
    for field in [
        "nodesPlanned",
        "nodesExecuted",
        "nodesReused",
        "rerunStale",
        "rerunUnknown",
        "protectedNodesExecuted",
        "protectedNodesSkipped",
        "planningElapsedMs",
        "executionElapsedMs",
        "processesSpawned",
        "processSpawnFailures",
        "gitCalls",
        "filesRead",
        "filesHashed",
        "elapsedMs",
    ] {
        receipt[field] = serde_json::json!(0);
    }
    let legacy_runtime_version = "0.2.91";
    evidence["workItemId"] = serde_json::json!(work_item_id);
    evidence["repositoryId"] = serde_json::json!(repository_id(root).to_string());
    evidence["contractDigest"] = contract_digest;
    evidence["repositorySnapshotDigest"] = serde_json::json!(source_digest);
    evidence["runtimeVersion"] = serde_json::json!(legacy_runtime_version);
    evidence["passed"] = serde_json::json!(true);
    for field in [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        receipt[field] = evidence[field].clone();
    }
    evidence["receiptDigest"] =
        serde_json::json!(cockpit_protocol::digest_json(&receipt).expect("receipt digest"));
    evidence["receipt"] = receipt;
    evidence["evidenceSchemaVersion"] = serde_json::json!(2);
    evidence["captureMode"] = serde_json::json!("full_capture");
    serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone())
        .expect("synthetic legacy evidence envelope");
    serde_json::from_value::<cockpit_verification::VerificationReceipt>(
        evidence["receipt"].clone(),
    )
    .expect("synthetic legacy verification receipt");

    let report_value = serde_json::to_value(&report).expect("legacy report value");
    let report_bytes = serde_json::to_vec_pretty(&report_value).expect("legacy report JSON");
    let markdown_bytes = task_outcome_markdown_legacy_for_runtime(&report, legacy_runtime_version)
        .expect("supported synthetic legacy renderer")
        .into_bytes();
    let evidence_digest = cockpit_protocol::digest_json(&evidence).expect("evidence digest");
    let outcome_object = outcome
        .as_object_mut()
        .expect("current Outcome is an object");
    outcome_object.remove("taskOutcomeReport");
    outcome["workItemId"] = serde_json::json!(work_item_id);
    outcome["repositoryId"] = serde_json::json!(repository_id(root).to_string());
    outcome["evidenceRefs"] = serde_json::json!([evidence_path]);
    outcome["evidenceDigest"] = serde_json::json!(evidence_digest);
    outcome["taskReportDigest"] =
        serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
    outcome["taskReportMarkdownDigest"] =
        serde_json::json!(Digest::sha256_bytes(&markdown_bytes).to_string());

    let summary_object = summary
        .as_object_mut()
        .expect("current Summary is an object");
    summary_object.remove("taskOutcomeProjectionPolicy");
    if let Some(facts) = summary_object
        .get_mut("lifecycleFacts")
        .and_then(serde_json::Value::as_object_mut)
    {
        facts.remove("taskOutcomeProjectionFinishBinding");
        facts.remove("taskOutcomeProjectionPredecessors");
    }

    let events = fs::read_to_string(&events_path).expect("current archive event stream");
    let mut legacy_events = Vec::new();
    for line in events.lines().filter(|line| !line.trim().is_empty()) {
        let mut event: serde_json::Value = serde_json::from_str(line).expect("current event JSON");
        if let Some(object) = event.as_object_mut() {
            object.remove("projectionBinding");
        }
        serde_json::to_writer(&mut legacy_events, &event).expect("legacy event JSON");
        legacy_events.push(b'\n');
    }

    fs::write(&report_path, &report_bytes).expect("write legacy report JSON");
    fs::write(&markdown_path, &markdown_bytes).expect("write legacy Markdown");
    fs::write(
        root.join(&evidence_path),
        serde_json::to_vec_pretty(&evidence).expect("legacy evidence JSON"),
    )
    .expect("write bound legacy evidence");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap())
        .expect("write legacy Summary");
    fs::write(&outcome_path, serde_json::to_vec_pretty(&outcome).unwrap())
        .expect("write legacy Outcome");
    fs::write(&events_path, legacy_events).expect("write legacy events");

    manifest["files"]["summaryDigest"] =
        serde_json::json!(Digest::sha256_bytes(&fs::read(&summary_path).unwrap()).to_string());
    manifest["files"]["outcomeDigest"] =
        serde_json::json!(Digest::sha256_bytes(&fs::read(&outcome_path).unwrap()).to_string());
    manifest["files"]["eventsDigest"] =
        serde_json::json!(Digest::sha256_bytes(&fs::read(&events_path).unwrap()).to_string());
    manifest["files"]["taskReportDigest"] =
        serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
    manifest["files"]["taskReportMarkdownDigest"] =
        serde_json::json!(Digest::sha256_bytes(&markdown_bytes).to_string());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("legacy archive manifest JSON"),
    )
    .expect("write legacy archive manifest");

    preserve_ai_bytes_in_fixture(root);
    assert!(
        Command::new("git")
            .args(["add", "-f", ".ai"])
            .current_dir(root)
            .status()
            .expect("stage synthetic archive introduction")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "synthetic legacy archive introduction",
            ])
            .current_dir(root)
            .status()
            .expect("commit synthetic archive introduction")
            .success()
    );
    let committed_manifest = read_json(&manifest_path).expect("committed legacy manifest");
    (fixture, work_item_id, committed_manifest, report)
}

#[test]
fn current_archive_projection_does_not_consume_a_coherent_path_swap_after_outer_digest_checks() {
    let (root, work_item_id) = current_format_archive_fixture();
    let archive = root.path().join(".ai/work-items/archive");
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let expected: TaskOutcomeReport =
        serde_json::from_slice(&fs::read(&report_path).expect("original report bytes"))
            .expect("original report");
    let control = outcome_v2_internal_with_archive_hook(root.path(), &work_item_id, &mut || {})
        .expect("unchanged archive Outcome projection");
    assert_eq!(control.state, OutcomeState::Verified);
    let expected_delivery = control
        .task_outcome_report
        .expect("unchanged archive report");
    assert_eq!(expected_delivery.status, expected.status);

    let mut replace_finish_artifacts = || {
        let mut replacement = expected.clone();
        replacement.status = OutcomeState::Partial;
        let replacement_report_value =
            serde_json::to_value(&replacement).expect("replacement report value");
        let replacement_report_bytes =
            serde_json::to_vec_pretty(&replacement_report_value).expect("replacement report JSON");
        let replacement_markdown = task_outcome_markdown(&replacement);
        let mut outcome: serde_json::Value =
            serde_json::from_slice(&fs::read(&outcome_path).expect("original Outcome bytes"))
                .expect("original Outcome");
        outcome["taskOutcomeReport"] =
            serde_json::to_value(&replacement).expect("replacement nested report");
        fs::write(&report_path, replacement_report_bytes).expect("replace report JSON");
        fs::write(&markdown_path, replacement_markdown).expect("replace Markdown");
        fs::write(
            &outcome_path,
            serde_json::to_vec_pretty(&outcome).expect("replacement Outcome JSON"),
        )
        .expect("replace Outcome JSON");
    };

    let observed = outcome_v2_internal_with_archive_hook(
        root.path(),
        &work_item_id,
        &mut replace_finish_artifacts,
    )
    .expect("archive Outcome projection");
    assert_eq!(
        observed.task_outcome_report.as_ref(),
        Some(&expected_delivery),
        "projection must use the report bytes that passed the outer digest checks, then resolve delivery references from that captured manifest"
    );
    let replacement: TaskOutcomeReport =
        serde_json::from_slice(&fs::read(&report_path).expect("replacement report bytes"))
            .expect("replacement report parses");
    assert_ne!(observed.task_outcome_report.as_ref(), Some(&replacement));
}

#[test]
fn current_archive_projection_uses_the_captured_snapshot_when_each_file_is_swapped_after_outer_checks()
 {
    for artifact in [
        "archive.json",
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
        "verification.json",
    ] {
        let (root, work_item_id) = current_format_archive_fixture();
        let archive = root.path().join(".ai/work-items/archive");
        let report_path = archive.join(format!("{work_item_id}.task-report.json"));
        let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
        let summary_path = archive.join(format!("{work_item_id}.summary.json"));
        let contract_path = archive.join(format!("{work_item_id}.contract.json"));
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
        let evidence_path = root
            .path()
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        let expected: TaskOutcomeReport =
            serde_json::from_slice(&fs::read(&report_path).expect("original report bytes"))
                .expect("original report");
        let control = outcome_v2_internal_with_archive_hook(root.path(), &work_item_id, &mut || {})
            .expect("unchanged archive Outcome projection");
        assert_eq!(control.state, OutcomeState::Verified);
        let expected_delivery = control
            .task_outcome_report
            .expect("unchanged archive report");
        assert_eq!(expected_delivery.status, expected.status);

        let mut replace_one_artifact = || match artifact {
            "archive.json" => {
                fs::write(&manifest_path, b"{\"replaced\":true}\n")
                    .expect("replace only archive manifest");
            }
            "contract.json" => {
                let mut contract: serde_json::Value = serde_json::from_slice(
                    &fs::read(&contract_path).expect("original Contract bytes"),
                )
                .expect("original Contract");
                contract["goal"] = serde_json::json!("changed after outer checks");
                fs::write(
                    &contract_path,
                    serde_json::to_vec_pretty(&contract).expect("replacement Contract"),
                )
                .expect("replace only Contract");
            }
            "summary.json" => {
                let mut summary: serde_json::Value = serde_json::from_slice(
                    &fs::read(&summary_path).expect("original Summary bytes"),
                )
                .expect("original Summary");
                summary["activationRecovery"] =
                    serde_json::json!({"historicalTransitionAuthentication":"unknown"});
                fs::write(
                    &summary_path,
                    serde_json::to_vec_pretty(&summary).expect("replacement Summary"),
                )
                .expect("replace only Summary");
            }
            "task-report.json" => {
                let mut replacement = expected.clone();
                replacement.status = OutcomeState::Partial;
                fs::write(
                    &report_path,
                    serde_json::to_vec_pretty(&replacement).expect("replacement report"),
                )
                .expect("replace only report JSON");
            }
            "task-report.md" => {
                fs::write(
                    archive.join(format!("{work_item_id}.task-report.md")),
                    b"changed after outer checks\n",
                )
                .expect("replace only report Markdown");
            }
            "events.jsonl" => {
                fs::write(&events_path, b"not-json\n").expect("replace only event stream");
            }
            "verification.json" => {
                fs::write(&evidence_path, b"changed after outer checks\n")
                    .expect("replace only verification receipt");
            }
            "outcome.json" => {
                let mut outcome: serde_json::Value = serde_json::from_slice(
                    &fs::read(&outcome_path).expect("original Outcome bytes"),
                )
                .expect("original Outcome");
                outcome["state"] = serde_json::json!("partial");
                fs::write(
                    &outcome_path,
                    serde_json::to_vec_pretty(&outcome).expect("replacement Outcome"),
                )
                .expect("replace only Outcome JSON");
            }
            _ => unreachable!(),
        };
        let observed = outcome_v2_internal_with_archive_hook(
            root.path(),
            &work_item_id,
            &mut replace_one_artifact,
        )
        .expect("archive Outcome projection");
        assert_eq!(
            observed.task_outcome_report.as_ref(),
            Some(&expected_delivery),
            "swapping {artifact} after outer digest checks must not change consumed projection bytes"
        );
        assert_eq!(observed.state, OutcomeState::Verified, "{artifact}");
        if artifact == "summary.json" {
            assert!(
                !observed
                    .unknowns
                    .iter()
                    .any(|unknown| { unknown == "historical_transition_authentication_unknown" })
            );
        }
    }
}

#[test]
fn current_archive_projection_rejects_each_single_artifact_change_before_digest_checks() {
    for artifact in ["task-report.json", "task-report.md", "outcome.json"] {
        let (root, work_item_id) = current_format_archive_fixture();
        let archive = root.path().join(".ai/work-items/archive");
        match artifact {
            "task-report.json" => {
                let path = archive.join(format!("{work_item_id}.task-report.json"));
                let mut report: serde_json::Value =
                    serde_json::from_slice(&fs::read(&path).expect("report bytes"))
                        .expect("report JSON");
                report["schemaVersion"] = serde_json::json!(7);
                fs::write(path, serde_json::to_vec_pretty(&report).unwrap())
                    .expect("change report schema");
            }
            "task-report.md" => fs::write(
                archive.join(format!("{work_item_id}.task-report.md")),
                b"changed before digest checks\n",
            )
            .expect("change Markdown"),
            "outcome.json" => {
                let path = archive.join(format!("{work_item_id}.outcome.json"));
                let mut outcome: serde_json::Value =
                    serde_json::from_slice(&fs::read(&path).expect("Outcome bytes"))
                        .expect("Outcome JSON");
                outcome["state"] = serde_json::json!("partial");
                fs::write(path, serde_json::to_vec_pretty(&outcome).unwrap())
                    .expect("change Outcome field");
            }
            _ => unreachable!(),
        }
        let observed = outcome_v2_internal(root.path(), &work_item_id, None)
            .expect("invalid archive is projected as stopped outcome");
        assert_eq!(observed.state, OutcomeState::Unknown, "{artifact}");
        assert!(
            observed
                .unknowns
                .iter()
                .any(|value| value == "outcome_report_invalid"),
            "{artifact} tampering must remain explicit"
        );
    }
}

#[test]
fn synthetic_fixed_outcome_digest_selects_only_the_bound_legacy_receipt() {
    let (fixture, work_item_id) = current_format_archive_fixture();
    let root = fixture.path();
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let mut evidence = read_json(&root.join(&evidence_path)).unwrap();
    let mut receipt = serde_json::json!({"passed": true, "results": [], "receiptCandidates": []});
    for field in [
        "nodesPlanned",
        "nodesExecuted",
        "nodesReused",
        "rerunStale",
        "rerunUnknown",
        "protectedNodesExecuted",
        "protectedNodesSkipped",
        "planningElapsedMs",
        "executionElapsedMs",
        "processesSpawned",
        "processSpawnFailures",
        "gitCalls",
        "filesRead",
        "filesHashed",
        "elapsedMs",
    ] {
        receipt[field] = serde_json::json!(0);
    }
    for field in [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        receipt[field] = evidence[field].clone();
    }
    evidence["receiptDigest"] = serde_json::json!(cockpit_protocol::digest_json(&receipt).unwrap());
    evidence["receipt"] = receipt;
    evidence["evidenceSchemaVersion"] = serde_json::json!(2);
    evidence["captureMode"] = serde_json::json!("full_capture");
    serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone())
        .expect("synthetic envelope schema");
    serde_json::from_value::<cockpit_verification::VerificationReceipt>(
        evidence["receipt"].clone(),
    )
    .expect("synthetic receipt schema");
    let trusted_bytes = serde_json::to_vec_pretty(&evidence).unwrap();
    let mut report: TaskOutcomeReport = serde_json::from_value(
        read_json(&root.join(format!(
            ".ai/work-items/archive/{work_item_id}.task-report.json"
        )))
        .unwrap(),
    )
    .unwrap();
    report.bindings.repository_snapshot_digest =
        Some(serde_json::from_value(evidence["repositorySnapshotDigest"].clone()).unwrap());
    report.bindings.evidence_refs = vec![evidence_path.clone()];
    let outcome = serde_json::json!({"workItemId": work_item_id, "repositoryId": evidence["repositoryId"], "evidenceRefs": [evidence_path], "evidenceDigest": cockpit_protocol::digest_json(&evidence).unwrap()});
    let summary = serde_json::json!({"workItemId": work_item_id, "repositoryId": evidence["repositoryId"], "preflightContractDigest": evidence["contractDigest"], "preflightRepositorySnapshotDigest": evidence["repositorySnapshotDigest"]});
    let binding = read_legacy_archive_verification_binding(
        root,
        &work_item_id,
        &evidence_path,
        &report,
        &outcome,
        &summary,
        &repository_id(root).to_string(),
    )
    .unwrap();
    assert!(
        Command::new("git")
            .args(["add", "-f", ".ai"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "synthetic archive introduction"
            ])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    let revision = git_text(root, &["rev-parse", "HEAD"]).unwrap();
    assert_fixed_receipt_selection(
        root,
        revision.trim(),
        &work_item_id,
        report,
        binding,
        trusted_bytes,
    );
}

#[test]
fn synthetic_legacy_markdown_versions_keep_exact_byte_shapes() {
    let (fixture, id) = current_format_archive_fixture();
    let report: TaskOutcomeReport = serde_json::from_value(
        read_json(
            &fixture
                .path()
                .join(format!(".ai/work-items/archive/{id}.task-report.json")),
        )
        .unwrap(),
    )
    .unwrap();
    let base = task_outcome_markdown_legacy_v1(&report);
    for version in [
        "0.2.85", "0.2.87", "0.2.89", "0.2.90", "0.2.91", "0.2.99", "0.2.100",
    ] {
        assert_eq!(
            task_outcome_markdown_legacy_for_runtime(&report, version).unwrap(),
            format!("{base}\n")
        );
    }
    for version in ["1.0.0", "1.0.1"] {
        assert_eq!(
            task_outcome_markdown_legacy_for_runtime(&report, version).unwrap(),
            base
        );
    }
    for version in ["0.2.84", "unknown", "1.1.4"] {
        assert!(task_outcome_markdown_legacy_for_runtime(&report, version).is_err());
    }
}

fn assert_fixed_receipt_selection(
    root: &Path,
    archive_revision: &str,
    work_item_id: &str,
    report: TaskOutcomeReport,
    binding: LegacyArchiveVerificationBinding,
    trusted_bytes: Vec<u8>,
) {
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let expected_repository_id = repository_id(root).to_string();
    let commit_receipt = |root: &Path, bytes: &[u8], message: &str| {
        fs::write(root.join(&evidence_path), bytes).unwrap();
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", &evidence_path])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    message
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
    };
    let baseline = fixed_legacy_verification_receipt(
        root,
        archive_revision,
        work_item_id,
        &evidence_path,
        &report,
        &binding,
        &expected_repository_id,
    )
    .expect_err("archive introduction does not contain the later fixed receipt");
    assert!(
        baseline
            .to_string()
            .contains("0 fixed Git verification receipts")
    );

    let evidence_file = root.join(&evidence_path);
    let mut self_created: serde_json::Value =
        serde_json::from_slice(&fs::read(&evidence_file).expect("archive receipt bytes"))
            .expect("archive receipt JSON");
    self_created["repositorySnapshotDigest"] =
        serde_json::json!(report.bindings.repository_snapshot_digest);
    self_created["contractDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"self-selected Contract context"));
    let self_created_bytes =
        serde_json::to_vec_pretty(&self_created).expect("serialize self-created candidate");
    commit_receipt(
        root,
        &self_created_bytes,
        "append self-created identity-shaped candidate",
    );
    let only_self_created = fixed_legacy_verification_receipt(
        root,
        archive_revision,
        work_item_id,
        &evidence_path,
        &report,
        &binding,
        &expected_repository_id,
    )
    .expect_err("a self-created candidate cannot establish its own fixed digest");
    assert!(
        only_self_created
            .to_string()
            .contains("0 fixed Git verification receipts")
    );

    commit_receipt(root, &trusted_bytes, "append exact fixed receipt bytes");

    let mut same_identity_different_bytes: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    same_identity_different_bytes["createdAt"] = serde_json::json!("2026-10-25T12:34:56Z");
    let same_identity_bytes = serde_json::to_vec_pretty(&same_identity_different_bytes)
        .expect("serialize distinct same-identity receipt");
    let same_identity_digest = cockpit_protocol::digest_json(&same_identity_different_bytes)
        .expect("distinct same-identity receipt digest");
    assert!(legacy_verification_receipt_matches_report(
        &same_identity_bytes,
        work_item_id,
        &repository_id(root).to_string(),
        report
            .bindings
            .repository_snapshot_digest
            .as_ref()
            .expect("fixed report snapshot"),
        &same_identity_digest,
        &binding.contract_digest,
    ));
    commit_receipt(
        root,
        &same_identity_bytes,
        "append distinct same-identity candidate",
    );
    assert_eq!(
        fixed_legacy_verification_receipt(
            root,
            archive_revision,
            work_item_id,
            &evidence_path,
            &report,
            &binding,
            &expected_repository_id,
        )
        .expect("pinned digest disambiguates same-identity candidate"),
        trusted_bytes
    );

    let mut wrong_contract: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    wrong_contract["contractDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"wrong Contract context"));
    let wrong_contract_bytes =
        serde_json::to_vec_pretty(&wrong_contract).expect("serialize wrong Contract receipt");
    let wrong_contract_digest =
        cockpit_protocol::digest_json(&wrong_contract).expect("wrong Contract digest");
    assert!(!legacy_verification_receipt_matches_report(
        &wrong_contract_bytes,
        work_item_id,
        &repository_id(root).to_string(),
        report
            .bindings
            .repository_snapshot_digest
            .as_ref()
            .expect("fixed report snapshot"),
        &wrong_contract_digest,
        &binding.contract_digest,
    ));
    commit_receipt(
        root,
        &wrong_contract_bytes,
        "append wrong Contract candidate",
    );

    let mut wrong_runtime: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    wrong_runtime["runtimeVersion"] = serde_json::json!("0.0.0-counterfeit");
    wrong_runtime["receipt"]["runtimeVersion"] = serde_json::json!("0.0.0-counterfeit");
    wrong_runtime["receiptDigest"] = serde_json::to_value(
        cockpit_protocol::digest_json(&wrong_runtime["receipt"])
            .expect("digest counterfeit nested receipt"),
    )
    .expect("serialize counterfeit receipt digest");
    let wrong_runtime_bytes =
        serde_json::to_vec_pretty(&wrong_runtime).expect("serialize wrong Runtime receipt");
    commit_receipt(root, &wrong_runtime_bytes, "append wrong Runtime candidate");

    let mut wrong_source: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    wrong_source["repositorySnapshotDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"wrong source snapshot"));
    let wrong_source_bytes =
        serde_json::to_vec_pretty(&wrong_source).expect("serialize wrong source candidate");
    let wrong_source_digest =
        cockpit_protocol::digest_json(&wrong_source).expect("wrong source digest");
    assert!(!legacy_verification_receipt_matches_report(
        &wrong_source_bytes,
        work_item_id,
        &repository_id(root).to_string(),
        report
            .bindings
            .repository_snapshot_digest
            .as_ref()
            .expect("fixed report snapshot"),
        &wrong_source_digest,
        &binding.contract_digest,
    ));
    commit_receipt(root, &wrong_source_bytes, "append wrong source candidate");

    let mut foreign_work_item: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    foreign_work_item["workItemId"] = serde_json::json!("WI-754-FOREIGN");
    foreign_work_item["receipt"]["workItemId"] = serde_json::json!("WI-754-FOREIGN");
    foreign_work_item["receiptDigest"] = serde_json::to_value(
        cockpit_protocol::digest_json(&foreign_work_item["receipt"])
            .expect("foreign Work Item receipt digest"),
    )
    .expect("serialize foreign Work Item digest");
    let foreign_work_item_bytes = serde_json::to_vec_pretty(&foreign_work_item)
        .expect("serialize foreign Work Item candidate");
    let foreign_work_item_digest =
        cockpit_protocol::digest_json(&foreign_work_item).expect("foreign Work Item digest");
    assert!(!legacy_verification_receipt_matches_report(
        &foreign_work_item_bytes,
        work_item_id,
        &repository_id(root).to_string(),
        report
            .bindings
            .repository_snapshot_digest
            .as_ref()
            .expect("fixed report snapshot"),
        &foreign_work_item_digest,
        &binding.contract_digest,
    ));
    commit_receipt(
        root,
        &foreign_work_item_bytes,
        "append foreign Work Item candidate",
    );

    let mut foreign_repository: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    let foreign_repository_id = Digest::sha256_bytes(b"foreign repository");
    foreign_repository["repositoryId"] = serde_json::json!(foreign_repository_id);
    foreign_repository["receipt"]["repositoryId"] = serde_json::json!(foreign_repository_id);
    foreign_repository["receiptDigest"] = serde_json::to_value(
        cockpit_protocol::digest_json(&foreign_repository["receipt"])
            .expect("foreign repository receipt digest"),
    )
    .expect("serialize foreign repository digest");
    let foreign_repository_bytes = serde_json::to_vec_pretty(&foreign_repository)
        .expect("serialize foreign repository candidate");
    let foreign_repository_digest =
        cockpit_protocol::digest_json(&foreign_repository).expect("foreign repository digest");
    assert!(!legacy_verification_receipt_matches_report(
        &foreign_repository_bytes,
        work_item_id,
        &repository_id(root).to_string(),
        report
            .bindings
            .repository_snapshot_digest
            .as_ref()
            .expect("fixed report snapshot"),
        &foreign_repository_digest,
        &binding.contract_digest,
    ));
    commit_receipt(
        root,
        &foreign_repository_bytes,
        "append foreign repository candidate",
    );

    commit_receipt(root, &trusted_bytes, "repeat exact fixed receipt bytes");
    let selected = fixed_legacy_verification_receipt(
        root,
        archive_revision,
        work_item_id,
        &evidence_path,
        &report,
        &binding,
        &expected_repository_id,
    )
    .expect("fixed Outcome digest selects the exact historical receipt");
    assert_eq!(selected, trusted_bytes);

    let mut semantically_same_but_differently_encoded = trusted_bytes.clone();
    semantically_same_but_differently_encoded.push(b' ');
    let trusted_value: serde_json::Value =
        serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
    let differently_encoded_value: serde_json::Value =
        serde_json::from_slice(&semantically_same_but_differently_encoded)
            .expect("same receipt with different JSON whitespace");
    assert_ne!(trusted_bytes, semantically_same_but_differently_encoded);
    assert_eq!(trusted_value, differently_encoded_value);
    assert_eq!(
        cockpit_protocol::digest_json(&trusted_value).expect("canonical trusted digest"),
        cockpit_protocol::digest_json(&differently_encoded_value)
            .expect("canonical whitespace-variant digest")
    );
    commit_receipt(
        root,
        &semantically_same_but_differently_encoded,
        "append same canonical receipt with distinct raw bytes",
    );
    let ambiguous = fixed_legacy_verification_receipt(
        root,
        archive_revision,
        work_item_id,
        &evidence_path,
        &report,
        &binding,
        &expected_repository_id,
    )
    .expect_err("same canonical digest with distinct raw bytes is ambiguous");
    assert!(
        ambiguous
            .to_string()
            .contains("2 fixed Git verification receipts"),
        "{ambiguous}"
    );
}

#[test]
fn legacy_archive_outcome_uses_the_same_fixed_report_bytes_after_path_replacement() {
    let (fixture, work_item_id, manifest, expected) =
        synthetic_legacy_archive_fixture_from_current();
    let root = fixture.path();
    let verified =
        verify_archive_manifest_with_report_options(root, &work_item_id, &manifest, None)
            .expect("synthetic legacy archive verifies through the production Git-anchor branch");
    let report_path = root.join(format!(
        ".ai/work-items/archive/{work_item_id}.task-report.json"
    ));
    let mut replacement = expected.clone();
    replacement.status = OutcomeState::Partial;
    let replacement_bytes =
        serde_json::to_vec_pretty(&replacement).expect("replacement report JSON");
    fs::write(&report_path, replacement_bytes).expect("replace path after validation");

    let consumed = verified
        .task_outcome_report
        .expect("validated legacy report is returned to the caller");
    assert_eq!(consumed, expected);
    let path_after_validation: TaskOutcomeReport =
        serde_json::from_slice(&fs::read(&report_path).expect("replacement bytes"))
            .expect("replacement report parses");
    assert_ne!(consumed, path_after_validation);
}

#[test]
fn close_projection_consumes_the_captured_final_report_after_path_replacement() {
    let (root, work_item_id) = closed_usage_fixture();
    // Internal readers require a canonical root; macOS temporary paths are symlinked.
    let canonical = fs::canonicalize(root.path()).expect("canonical fixture root");
    let validation = usage::validate_existing_frozen_usage_and_report(&canonical, &work_item_id)
        .expect("close report and usage validate together");
    let expected = validation
        .final_report
        .clone()
        .expect("validated close final report");
    let usage = expected.usage.as_ref().expect("final usage");
    assert_eq!(usage.receipt_refs.len(), 1);
    assert_eq!(usage.totals.input_tokens, Some(10));
    let all_receipts =
        crate::usage::read_work_item_usage_receipts(root.path(), &work_item_id, None)
            .expect("all receipts remain independently queryable");
    assert_eq!(all_receipts.len(), 2);
    assert!(
        all_receipts
            .iter()
            .any(|receipt| receipt.request.source_event_id == "after-archive")
    );

    let close_path = root
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut replacement: serde_json::Value =
        serde_json::from_slice(&fs::read(&close_path).expect("close bytes")).expect("close JSON");
    let finish_report: serde_json::Value = serde_json::from_slice(
        &fs::read(root.path().join(format!(
            ".ai/work-items/archive/{work_item_id}.task-report.json"
        )))
        .expect("finish report bytes"),
    )
    .expect("finish report JSON");
    replacement["finalReportDigest"] = serde_json::json!(
        cockpit_protocol::digest_json(&finish_report).expect("finish report digest")
    );
    replacement["finalReport"] = finish_report;
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&replacement).expect("replacement close JSON"),
    )
    .expect("replace close path after validation");

    let consumed = validated_close_task_report(&Ok(validation))
        .expect("consumer receives the validated captured report");
    assert_eq!(consumed, expected);
    assert_eq!(
        consumed
            .usage
            .as_ref()
            .expect("captured usage")
            .receipt_refs
            .len(),
        1
    );
    let current_close: serde_json::Value =
        serde_json::from_slice(&fs::read(&close_path).expect("replacement bytes"))
            .expect("replacement close");
    assert_ne!(
        consumed,
        serde_json::from_value::<TaskOutcomeReport>(current_close["finalReport"].clone())
            .expect("replacement report parses")
    );
}

#[test]
fn json_projection_mismatch_reports_digests_and_safe_pointer_only() {
    let expected = br#"{"sections":{"usage":{"total":3,"secret":"private"}}}"#;
    let actual = br#"{"sections":{"usage":{"total":4,"secret":"private"}}}"#;
    let diagnostic = task_outcome_projection_mismatch(
        Path::new("report.json"),
        "JSON",
        "ai-cockpit.task-outcome/schema-v1",
        expected,
        actual,
    )
    .to_string();
    assert!(diagnostic.contains(&Digest::sha256_bytes(expected).to_string()));
    assert!(diagnostic.contains(&Digest::sha256_bytes(actual).to_string()));
    assert!(diagnostic.contains("nesting depth 3"));
    assert!(diagnostic.contains("object keys redacted"));
    assert!(!diagnostic.contains("/sections/usage/total"));
    assert!(!diagnostic.contains("private"));
}

#[test]
fn markdown_projection_mismatch_reports_first_line_and_digest_without_content() {
    let expected = b"# Task Outcome\n\n## Usage\n\n- private details\n";
    let actual = b"# Task Outcome\n\n";
    let diagnostic = task_outcome_projection_mismatch(
        Path::new("report.md"),
        "Markdown",
        "ai-cockpit.task-outcome-markdown/v2",
        expected,
        actual,
    )
    .to_string();
    assert!(diagnostic.contains("first differing Markdown line 3"));
    assert!(diagnostic.contains(&Digest::sha256_bytes(expected).to_string()));
    assert!(diagnostic.contains(&Digest::sha256_bytes(actual).to_string()));
    assert!(!diagnostic.contains("private details"));
}

#[test]
fn projection_policy_rejects_unknown_renderer_and_cross_work_item() {
    let contract = Digest::sha256_bytes(b"contract");
    let source = Digest::sha256_bytes(b"source");
    let runtime = Digest::sha256_bytes(b"runtime");
    let mut policy = new_task_outcome_projection_policy(
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "WI-PROJECTION",
        contract.clone(),
        source.clone(),
        "1.0.1-candidate",
        runtime,
    );
    assert!(
        validate_task_outcome_projection_policy(
            &policy,
            &policy.repository_id,
            "WI-PROJECTION",
            &contract,
            &source,
        )
        .is_ok()
    );
    policy.markdown_renderer_version += 1;
    assert!(
        validate_task_outcome_projection_policy(
            &policy,
            &policy.repository_id,
            "WI-PROJECTION",
            &contract,
            &source,
        )
        .unwrap_err()
        .contains("unsupported Task Outcome Markdown renderer")
    );
    policy.markdown_renderer_version = cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION;
    assert!(
        validate_task_outcome_projection_policy(
            &policy,
            &policy.repository_id,
            "WI-OTHER",
            &contract,
            &source,
        )
        .unwrap_err()
        .contains("identity or source binding")
    );
}

#[test]
fn unknown_renderer_diagnostic_bounds_and_escapes_untrusted_metadata() {
    let contract = Digest::sha256_bytes(b"contract");
    let source = Digest::sha256_bytes(b"source");
    let mut policy = new_task_outcome_projection_policy(
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "WI-PROJECTION",
        contract.clone(),
        source.clone(),
        "1.0.1-candidate",
        Digest::sha256_bytes(b"runtime"),
    );
    policy.markdown_renderer = format!("{}api_key=private\n\u{001b}[31m", "x".repeat(4096));
    let error = validate_task_outcome_projection_policy(
        &policy,
        &policy.repository_id,
        "WI-PROJECTION",
        &contract,
        &source,
    )
    .expect_err("unknown renderer must be refused");
    assert!(
        error.len() <= 512,
        "renderer diagnostic is unbounded: {}",
        error.len()
    );
    assert!(
        !error.chars().any(char::is_control),
        "control character leaked"
    );
    assert!(
        !error.contains("api_key=private"),
        "sensitive metadata leaked"
    );
}

#[test]
fn json_pointer_diagnostic_does_not_echo_untrusted_key_names_or_controls() {
    let expected = br#"{"sections":{"authorization\u001bBearerToken":"old"}}"#;
    let actual = br#"{"sections":{"authorization\u001bBearerToken":"new"}}"#;
    let diagnostic = task_outcome_projection_mismatch(
        Path::new("report.json"),
        "JSON",
        "ai-cockpit.task-outcome/schema-v1",
        expected,
        actual,
    )
    .to_string();
    assert!(
        diagnostic.len() <= 1024,
        "JSON pointer diagnostic is unbounded"
    );
    assert!(
        !diagnostic.chars().any(char::is_control),
        "control character leaked"
    );
    assert!(
        !diagnostic.contains("authorization"),
        "untrusted sensitive key name leaked in JSON pointer"
    );
    assert!(!diagnostic.contains("old") && !diagnostic.contains("new"));
}
