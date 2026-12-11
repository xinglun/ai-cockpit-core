use cockpit_core::{DecisionState, Digest};
use cockpit_protocol::{
    HumanBenefitReport, OutcomeClaim, OutcomeReleaseProjection, OutcomeReportBindings,
    OutcomeReportSections, OutcomeState, OutcomeV2, ResourceFinalizationContext, RuntimeContext,
    TaskOutcomeReport, UsageAssurance, UsageCoverage, UsageSourceKind, UsageSubtotal, UsageSummary,
    UsageTokenCounts,
};
use cockpit_repository::{
    OutcomeRenderView, WorkItemStartOptions, archive_work_item, checkpoint_work_item,
    finish_work_item, outcome_render_input_from_outcome, outcome_v2, plan_resource_finalization,
    preflight_work_item, record_recovery_decision, record_verification,
    render_human_outcome_with_view, start_work_item_with_options,
};
use std::{fs, path::Path, process::Command};

fn fixture_git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn synthetic_ai_checkout_preserves_exact_bytes_with_both_attribute_sources() {
    for local_override in [false, true] {
        let source = tempfile::tempdir().unwrap();
        let root = source.path();
        fixture_git(root, &["init", "-q"]);
        fixture_git(root, &["config", "user.name", "Fixture"]);
        fixture_git(root, &["config", "user.email", "fixture@example.invalid"]);
        fixture_git(root, &["config", "core.autocrlf", "false"]);
        let relative = ".ai/work-items/archive/WI-SYNTHETIC.task-report.md";
        fs::create_dir_all(root.join(".ai/work-items/archive")).unwrap();
        let bytes = b"# Synthetic archived report\n\nExact bytes, not historical evidence.\n";
        fs::write(root.join(relative), bytes).unwrap();
        if !local_override {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.gitattributes"),
                root.join(".gitattributes"),
            )
            .unwrap();
        }
        fixture_git(root, &["add", "-f", "."]);
        fixture_git(root, &["commit", "-qm", "synthetic byte fixture"]);
        let revision = fixture_git(root, &["rev-parse", "HEAD"]);
        let destination = tempfile::tempdir().unwrap();
        let checkout = destination.path().join("checkout with spaces");
        fixture_git(
            root,
            &[
                "clone",
                "--quiet",
                "--no-checkout",
                ".",
                checkout.to_str().unwrap(),
            ],
        );
        fixture_git(&checkout, &["config", "core.autocrlf", "true"]);
        if local_override {
            fs::write(checkout.join(".git/info/attributes"), b"/.ai/** -text\n").unwrap();
        }
        fixture_git(&checkout, &["checkout", "--quiet", "--detach", &revision]);
        assert_eq!(
            fixture_git(&checkout, &["check-attr", "text", "--", relative]),
            format!("{relative}: text: unset")
        );
        let blob = Command::new("git")
            .args(["show", &format!("{revision}:{relative}")])
            .current_dir(&checkout)
            .output()
            .unwrap();
        assert!(blob.status.success());
        assert_eq!(blob.stdout, bytes);
        assert_eq!(fs::read(checkout.join(relative)).unwrap(), blob.stdout);
    }
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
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
            .current_dir(directory.path())
            .status()
            .expect("git baseline commit")
            .success()
    );
    cockpit_repository::attach(directory.path()).expect("attach");
    directory
}

fn synthetic_material_reference(changed: bool) -> (serde_json::Value, String) {
    use cockpit_protocol::MaterialInspectionReviewDecisionReceipt;
    const PREDECESSOR: &str = "WI-REFERENCE-PREDECESSOR";
    const SUCCESSOR: &str = "WI-REFERENCE-SUCCESSOR";
    let directory = repository();
    let root = directory.path().canonicalize().unwrap();
    let root = root.as_path();
    fs::write(root.join("source.rs"), "pub fn current() {}\n").unwrap();
    fs::write(root.join("stable.rs"), "pub fn stable() {}\n").unwrap();
    commit_fixture_source(root, "source.rs");
    commit_fixture_source(root, "stable.rs");
    start_work_item_with_options(
        root,
        PREDECESSOR,
        "synthetic predecessor review",
        "retain reference-only material",
        &["source.rs".into(), "stable.rs".into(), ".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{PREDECESSOR}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    let profile = serde_json::json!({"schemaVersion":1,"permittedUnknown":"repository_material_inspection_unavailable","permittedCause":"readable_committed_rust_syntax_unknown","assurance":"self_declared","reviewerActor":"agent:fixture","authoritySource":"isolated synthetic fixture","acceptResidualRisk":true});
    contract["governanceProfile"]["materialInspectionReview"] = profile.clone();
    let capabilities = contract["requiredRuntimeCapabilities"]
        .as_array_mut()
        .expect("native protected capabilities");
    capabilities.push(serde_json::json!(
        cockpit_protocol::MATERIAL_INSPECTION_REVIEW_CAPABILITY
    ));
    capabilities.sort_by_key(|value| value.as_str().expect("capability identifier").to_owned());
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    preflight_work_item(root, &contract_path).unwrap();
    checkpoint_work_item(root, PREDECESSOR).unwrap();
    let request = cockpit_repository::plan_work_item_material_review(root, PREDECESSOR).unwrap();
    let refs = ["source.rs", "stable.rs"].map(|path| serde_json::json!({"path":path,"digest":Digest::sha256_bytes(&fs::read(root.join(path)).unwrap())}));
    let mut receipt: MaterialInspectionReviewDecisionReceipt = serde_json::from_value(serde_json::json!({
        "schemaVersion":1,"repositoryId":contract["repositoryId"],"workItemId":PREDECESSOR,
        "contractDigest":request.contract_digest,"materialManifestDigest":request.material_manifest_digest,
        "profileDigest":cockpit_protocol::digest_json(&serde_json::from_value::<cockpit_protocol::Contract>(contract.clone()).unwrap().material_inspection_review_profile().unwrap().unwrap()).unwrap(),"requestDigest":request.request_digest,
        "reviewedSourceHead":request.reviewed_source_head,"decision":"accept_permitted_unknowns",
        "reviewerActor":"agent:fixture","recordedBy":"agent:synthetic-fixture","authoritySource":"isolated synthetic fixture","assurance":"self_declared",
        "evidenceRefs":refs,"rationale":"Synthetic reference data only.","residualRisk":"Not authorization for a successor.",
        "recordedAt":"2026-11-12T00:00:00Z","receiptDigest":Digest::sha256_bytes(b"placeholder")
    })).unwrap();
    receipt.receipt_digest = receipt.canonical_digest().unwrap();
    receipt.validate_integrity().unwrap();
    let relative = format!(
        ".ai/evidence/material-inspection-review/{PREDECESSOR}/{}.json",
        receipt
            .request_digest
            .as_str()
            .strip_prefix("sha256:")
            .unwrap()
    );
    let bytes = serde_json::to_vec_pretty(&receipt).unwrap();
    fs::create_dir_all(root.join(&relative).parent().unwrap()).unwrap();
    fs::write(root.join(&relative), &bytes).unwrap();
    let summary_path = active.join(format!("{PREDECESSOR}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["materialReviewReceipt"] = serde_json::json!({"path":relative,"digest":Digest::sha256_bytes(&bytes),"requestDigest":receipt.request_digest,"receiptDigest":receipt.receipt_digest});

    record_verification(
        root,
        PREDECESSOR,
        &serde_json::json!({"passed":true,"nodesPlanned":1}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .unwrap();
    finish_work_item(root, PREDECESSOR).unwrap();
    archive_work_item(root, PREDECESSOR).unwrap();
    let archived_summary_path =
        root.join(format!(".ai/work-items/archive/{PREDECESSOR}.summary.json"));
    let mut archived_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&archived_summary_path).unwrap()).unwrap();
    archived_summary["materialReviewReceipt"] = summary["materialReviewReceipt"].clone();
    let archived_summary_bytes = serde_json::to_vec_pretty(&archived_summary).unwrap();
    fs::write(&archived_summary_path, &archived_summary_bytes).unwrap();
    let manifest_path = root.join(format!(".ai/work-items/archive/{PREDECESSOR}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["files"]["summaryDigest"] = Digest::sha256_bytes(&archived_summary_bytes)
        .to_string()
        .into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let archive = root.join(".ai/work-items/archive");
    let read = |suffix: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(archive.join(format!("{PREDECESSOR}.{suffix}"))).unwrap())
            .unwrap()
    };
    let runtime = RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"wi136-runtime"),
    };
    let recovery = serde_json::json!({
        "schemaVersion":1,"decisionId":"work-item-recovery","decision":"successor","workItemId":PREDECESSOR,"repositoryId":cockpit_repository::repository_id(root),
        "predecessorWorkItemId":PREDECESSOR,"predecessorContractDigest":cockpit_protocol::digest_json(&read("contract.json")).unwrap(),
        "predecessorSummaryDigest":cockpit_protocol::digest_json(&read("summary.json")).unwrap(),"predecessorOutcomeDigest":cockpit_protocol::digest_json(&read("outcome.json")).unwrap(),
        "predecessorEventsDigest":Digest::sha256_bytes(&fs::read(archive.join(format!("{PREDECESSOR}.events.jsonl"))).unwrap()),
        "successorWorkItemId":SUCCESSOR,"runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
        "actor":"agent:synthetic-fixture","authoritySource":"isolated fixture","reason":"exercise reference-only lineage","evidenceRefs":[],"policyRefs":[],"decidedAt":"2026-11-12T00:00:00Z","resumeCondition":"fresh successor verification"
    });
    record_recovery_decision(root, PREDECESSOR, &recovery, &runtime).unwrap();
    if changed {
        fs::write(root.join("source.rs"), "pub fn changed() {}\n").unwrap();
        commit_fixture_source(root, "source.rs");
    }
    start_work_item_with_options(
        root,
        SUCCESSOR,
        "synthetic successor",
        "do not inherit review authority",
        &["stable.rs".into(), ".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let outcome = outcome_v2(root, SUCCESSOR).unwrap();
    let input = outcome_render_input_from_outcome(root, outcome.clone());
    #[cfg(unix)]
    {
        let aliases = tempfile::tempdir().unwrap();
        let alias = aliases.path().join("repository-alias");
        std::os::unix::fs::symlink(root, &alias).unwrap();
        let via_alias = outcome_render_input_from_outcome(&alias, outcome.clone());
        assert_eq!(via_alias.delivery_continuity, input.delivery_continuity);

        let decision = root.join(format!(".ai/decisions/{PREDECESSOR}.recovery.json"));
        let relocated = aliases.path().join("recovery-receipt.json");
        fs::rename(&decision, &relocated).unwrap();
        std::os::unix::fs::symlink(&relocated, &decision).unwrap();
        let untrusted = outcome_render_input_from_outcome(&alias, outcome);
        let rejected = untrusted.delivery_continuity.unwrap();
        assert_eq!(rejected.state, "unknown");
        assert!(rejected.material_review_reference.is_none());
    }
    let continuity = input
        .delivery_continuity
        .as_ref()
        .expect("bound successor continuity");
    let value = serde_json::to_value(continuity).unwrap();
    let material = value["materialReviewReference"].clone();
    assert!(material.is_object(), "{value}");
    let rendered = render_human_outcome_with_view(&input, "en", OutcomeRenderView::Full);
    (material, rendered)
}

#[test]
fn synthetic_predecessor_material_references_never_grant_successor_review_authority() {
    for changed in [false, true] {
        let (material, rendered) = synthetic_material_reference(changed);
        assert_eq!(material["state"], "context_changed", "{material}");
        assert_eq!(material["referenceOnly"], true);
        assert_eq!(material["satisfiesCurrentReview"], false);
        assert_eq!(material["priorHunkIdentity"], "not_retained");
        assert_eq!(material["priorScannerIdentity"], "not_attested_in_receipt");
        let paths: Vec<_> = material["sameContentBlobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|blob| blob["path"].as_str().unwrap())
            .collect();
        assert_eq!(
            paths,
            if changed {
                vec!["stable.rs"]
            } else {
                vec!["source.rs", "stable.rs"]
            }
        );
        for blob in material["sameContentBlobs"].as_array().unwrap() {
            let bytes: &[u8] = match blob["path"].as_str().unwrap() {
                "source.rs" => b"pub fn current() {}\n",
                "stable.rs" => b"pub fn stable() {}\n",
                path => panic!("unexpected source reference: {path}"),
            };
            assert_eq!(blob["digest"], Digest::sha256_bytes(bytes).to_string());
        }
        for difference in ["contract", "scope"] {
            assert!(
                material["contextDifferences"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == difference)
            );
        }
        assert!(
            rendered.contains("does not authorize the current review"),
            "{rendered}"
        );
        assert!(
            rendered.contains(&format!(
                "Same committed file bytes verified: {}",
                paths.len()
            )),
            "{rendered}"
        );
    }
}

fn commit_fixture_source(path: &std::path::Path, source: &str) {
    assert!(
        Command::new("git")
            .args(["add", "--", source])
            .current_dir(path)
            .status()
            .expect("git add fixture source")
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
                "-m",
                "fixture source baseline",
            ])
            .current_dir(path)
            .status()
            .expect("git commit fixture source")
            .success()
    );
}

fn record_fixture_retry(directory: &tempfile::TempDir, work_item_id: &str) {
    let active = directory.path().join(".ai/work-items/active");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.contract.json"))).expect("Contract"),
    )
    .expect("Contract JSON");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    let outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.outcome.json"))).expect("Outcome"),
    )
    .expect("Outcome JSON");
    let events =
        fs::read(active.join(format!("{work_item_id}.events.jsonl"))).expect("Events bytes");
    let runtime_digest = Digest::sha256_bytes(b"wi136-runtime");
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: runtime_digest.clone(),
    };
    let retry = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": work_item_id,
        "repositoryId": contract["repositoryId"],
        "predecessorWorkItemId": work_item_id,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).expect("Summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).expect("Outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(&events),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:test-fixture",
        "authoritySource": "isolated lifecycle fixture",
        "reason": "source changed after a completed finish",
        "evidenceRefs": [],
        "policyRefs": [],
        "decidedAt": "2026-10-25T12:00:00Z",
        "resumeCondition": "current preflight, replacement verification, and explicit finish"
    });
    record_recovery_decision(directory.path(), work_item_id, &retry, &runtime)
        .expect("bind retry to exact finish predecessor");
}

fn ready(directory: &tempfile::TempDir, id: &str) {
    start_work_item_with_options(
        directory.path(),
        id,
        "generate a typed report",
        "show evidence-bound outcome sections",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect("verify");
}

fn rewrite_archived_report_digest_chain(
    root: &std::path::Path,
    work_item_id: &str,
    report_bytes: &[u8],
) {
    let archive = root.join(".ai/work-items/archive");
    let digest = Digest::sha256_bytes(report_bytes).to_string();
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"]["taskReportJsonDigest"] =
        digest.clone().into();
    let summary_bytes = serde_json::to_vec_pretty(&summary).expect("serialize Summary");
    fs::write(&summary_path, &summary_bytes).expect("rebind Summary");

    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = fs::read_to_string(&events_path).expect("events");
    let rebound_events = events
        .lines()
        .map(|line| {
            let mut event: serde_json::Value = serde_json::from_str(line).expect("event JSON");
            if event["eventType"] == "completed" {
                event["projectionBinding"]["taskReportJsonDigest"] = digest.clone().into();
            }
            serde_json::to_string(&event).expect("serialize event")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&events_path, &rebound_events).expect("rebind completion event");

    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("Outcome")).expect("Outcome JSON");
    outcome["taskReportDigest"] = digest.clone().into();
    let outcome_bytes = serde_json::to_vec_pretty(&outcome).expect("serialize Outcome");
    fs::write(&outcome_path, &outcome_bytes).expect("rebind Outcome");

    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    manifest["files"]["taskReportDigest"] = digest.into();
    manifest["files"]["summaryDigest"] = Digest::sha256_bytes(&summary_bytes).to_string().into();
    manifest["files"]["eventsDigest"] = Digest::sha256_bytes(rebound_events.as_bytes())
        .to_string()
        .into();
    manifest["files"]["outcomeDigest"] = Digest::sha256_bytes(&outcome_bytes).to_string().into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("recompute manifest digest chain");
}

fn ready_with_source_scope(directory: &tempfile::TempDir, id: &str) {
    fs::write(directory.path().join("source.rs"), "pub fn current() {}\n").expect("source fixture");
    commit_fixture_source(directory.path(), "source.rs");
    start_work_item_with_options(
        directory.path(),
        id,
        "verify a source-bound report refresh",
        "preserve finish projections across same-source refresh and native re-finish",
        &["source.rs".into(), ".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect("verify");
}

fn ready_with_source_scope_and_standard_checkpoints(directory: &tempfile::TempDir, id: &str) {
    fs::write(directory.path().join("source.rs"), "pub fn current() {}\n").expect("source fixture");
    commit_fixture_source(directory.path(), "source.rs");
    start_work_item_with_options(
        directory.path(),
        id,
        "verify checkpoint-bound report refresh",
        "require explicit re-finish after source changes",
        &["source.rs".into(), ".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract).expect("Contract")).expect("Contract JSON");
    value["checkpointPolicy"] = serde_json::json!({
        "schemaVersion": 1,
        "profile": "standard",
        "requiredBeforeFinish": true,
        "requiredStages": ["before_edit", "before_finish"],
        "requiredChecks": []
    });
    fs::write(
        &contract,
        serde_json::to_vec_pretty(&value).expect("serialize Contract"),
    )
    .expect("standard checkpoint policy");
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("before-edit checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect("verify");
}

#[test]
fn task_outcome_projection_binding_has_a_strict_versioned_wire_shape() {
    let policy = cockpit_protocol::TaskOutcomeProjectionPolicy {
        schema_version: 1,
        repository_id: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .into(),
        work_item_id: "WI-PROJECTION".into(),
        contract_digest: Digest::sha256_bytes(b"contract"),
        source_snapshot_digest: Digest::sha256_bytes(b"snapshot"),
        producer_runtime_version: "1.0.1-candidate".into(),
        producer_runtime_digest: Digest::sha256_bytes(b"runtime"),
        json_format: "ai-cockpit.task-outcome".into(),
        json_schema_version: 1,
        markdown_renderer: "ai-cockpit.task-outcome-markdown".into(),
        markdown_renderer_version: 2,
    };
    let binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
        schema_version: 1,
        projection_policy_digest: cockpit_protocol::digest_json(&policy).unwrap(),
        task_report_json_digest: Digest::sha256_bytes(b"json report"),
        task_report_markdown_digest: Digest::sha256_bytes(b"markdown report"),
    };
    let encoded = serde_json::to_value(&policy).expect("policy serializes");
    assert_eq!(encoded["schemaVersion"], 1);
    assert_eq!(encoded["jsonSchemaVersion"], 1);
    assert_eq!(encoded["markdownRendererVersion"], 2);
    assert_eq!(
        serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(encoded.clone())
            .expect("policy parses"),
        policy
    );
    let mut unknown = encoded;
    unknown["legacyRendererAllowed"] = serde_json::json!(true);
    assert!(
        serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(unknown).is_err()
    );

    let event = cockpit_protocol::TaskOutcomeEvent {
        schema_version: 1,
        event_id: "event-projection".into(),
        repository_id: policy.repository_id.clone(),
        work_item_id: policy.work_item_id.clone(),
        event_type: "completed".into(),
        timestamp: "2026-10-25T12:00:00Z".into(),
        detail: "Task Outcome generated.".into(),
        evidence_refs: vec![],
        related_event_ids: vec![],
        correction_of: None,
        finding_fingerprint: None,
        projection_binding: Some(binding.clone()),
    };
    let value = serde_json::to_value(&event).expect("event serializes");
    assert_eq!(
        value["projectionBinding"]["projectionPolicyDigest"],
        binding.projection_policy_digest.to_string()
    );
    assert_eq!(
        serde_json::from_value::<cockpit_protocol::TaskOutcomeEvent>(value).unwrap(),
        event
    );
}

#[test]
fn same_source_refresh_freezes_bytes_and_source_change_retains_predecessor() {
    let directory = repository();
    let work_item_id = "WI-PROJECTION-REFRESH";
    ready_with_source_scope(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("initial finish");
    let active = directory.path().join(".ai/work-items/active");
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let first_json = fs::read(&report_path).expect("first report bytes");
    let first_markdown = fs::read(&markdown_path).expect("first Markdown bytes");

    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect("same-source verification refresh");
    assert_eq!(fs::read(&report_path).expect("frozen report"), first_json);
    assert_eq!(
        fs::read(&markdown_path).expect("frozen Markdown"),
        first_markdown
    );

    let prior_outcome = fs::read_to_string(active.join(format!("{work_item_id}.outcome.json")))
        .expect("prior Outcome bytes");
    fs::write(
        directory.path().join("source.rs"),
        "pub fn changed() -> bool { true }\n",
    )
    .expect("source change");
    commit_fixture_source(directory.path(), "source.rs");
    let summary_before_retry: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    let refused = record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 2}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect_err("source change requires native retry and explicit finish");
    assert!(refused.to_string().contains("native retry"), "{refused}");
    assert_eq!(fs::read(&report_path).expect("frozen report"), first_json);
    assert_eq!(
        fs::read(&markdown_path).expect("frozen Markdown"),
        first_markdown
    );

    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    preflight_work_item(directory.path(), &contract_path).expect("current source preflight");
    record_fixture_retry(&directory, work_item_id);
    let evidence = record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 2}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect("replacement verification after native retry");
    finish_work_item(directory.path(), work_item_id).expect("explicit re-finish");

    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    let predecessors = summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
        .as_array()
        .expect("preserved predecessor array");
    assert_eq!(predecessors.len(), 1);
    let predecessor: cockpit_protocol::TaskOutcomeProjectionPredecessor =
        serde_json::from_value(predecessors[0].clone()).expect("typed predecessor");
    assert_eq!(predecessor.task_report_json_utf8.as_bytes(), first_json);
    assert_eq!(
        predecessor.task_report_markdown_utf8.as_bytes(),
        first_markdown
    );
    assert_eq!(predecessor.outcome_json_utf8, prior_outcome);

    let new_report: TaskOutcomeReport =
        serde_json::from_slice(&fs::read(&report_path).expect("new report"))
            .expect("new report JSON");
    assert_eq!(
        new_report.bindings.repository_snapshot_digest.as_ref(),
        serde_json::from_value::<Digest>(evidence["repositorySnapshotDigest"].clone())
            .ok()
            .as_ref()
    );
    let current_policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(summary["taskOutcomeProjectionPolicy"].clone())
            .expect("current policy");
    let current_binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding =
        serde_json::from_value(
            summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
        )
        .expect("new finish binding");
    assert_eq!(
        current_binding.projection_policy_digest,
        cockpit_protocol::digest_json(&current_policy).expect("current policy digest")
    );
    let events = fs::read_to_string(active.join(format!("{work_item_id}.events.jsonl")))
        .expect("events")
        .lines()
        .map(|line| serde_json::from_str::<cockpit_protocol::TaskOutcomeEvent>(line).unwrap())
        .filter(|event| event.event_type == "completed")
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0].projection_binding.as_ref(),
        predecessor.finish_binding.as_ref()
    );
    assert_eq!(
        events[1].projection_binding.as_ref(),
        Some(&current_binding)
    );
    assert_eq!(summary_before_retry["state"], "finish_ready");
    archive_work_item(directory.path(), work_item_id)
        .expect("archive validates current projection and retained predecessor bytes");
}

#[test]
fn source_change_during_finish_refresh_requires_explicit_checkpoint_and_finish() {
    let directory = repository();
    let work_item_id = "WI-PROJECTION-STRICT-REFRESH";
    ready_with_source_scope_and_standard_checkpoints(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id)
        .expect("initial finish with required checkpoints");
    let active = directory.path().join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let before: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary before"))
            .expect("Summary JSON");
    assert_eq!(before["state"], "finish_ready");
    assert!(
        before["checkpointEvidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["stage"] == "before_finish" })
    );

    fs::write(
        directory.path().join("source.rs"),
        "pub fn changed() -> bool { true }\n",
    )
    .expect("source change");
    commit_fixture_source(directory.path(), "source.rs");
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let original_report = fs::read(&report_path).expect("original report");
    let original_markdown = fs::read(&markdown_path).expect("original Markdown");
    let refused = record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true, "nodesPlanned": 2}),
        "0.2.10",
        &Digest::sha256_bytes(b"wi136-runtime"),
    )
    .expect_err("record_verification must not fabricate a replacement finish");
    assert!(refused.to_string().contains("native retry"), "{refused}");

    let after: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary after"))
            .expect("Summary JSON");
    assert_eq!(
        after, before,
        "refused refresh must preserve lifecycle facts"
    );
    assert_eq!(
        fs::read(report_path).expect("report after"),
        original_report
    );
    assert_eq!(
        fs::read(markdown_path).expect("Markdown after"),
        original_markdown
    );
    let archive_error = archive_work_item(directory.path(), work_item_id).expect_err(
        "source-changing refresh has not produced the required before-finish checkpoint",
    );
    assert!(
        archive_error
            .to_string()
            .contains("checkpoint evidence is invalid"),
        "expected the missing before-finish checkpoint to block archive, got {archive_error}"
    );
    assert_eq!(
        after["state"], "finish_ready",
        "a refused refresh must leave the existing finish state and evidence untouched"
    );
}

#[derive(Clone)]
struct RenderFixture {
    state: OutcomeState,
    decision_state: DecisionState,
    historical_status: Option<String>,
    sections: OutcomeReportSections,
    unknowns: Vec<String>,
    evidence_refs: Vec<String>,
}

fn render_fixture(directory: &tempfile::TempDir, id: &str, fixture: RenderFixture) -> String {
    render_fixture_view(directory, id, fixture, OutcomeRenderView::Full)
}

fn render_fixture_view(
    directory: &tempfile::TempDir,
    id: &str,
    fixture: RenderFixture,
    view: OutcomeRenderView,
) -> String {
    render_fixture_view_language(directory, id, fixture, view, "en")
}

fn render_fixture_view_language(
    directory: &tempfile::TempDir,
    id: &str,
    fixture: RenderFixture,
    view: OutcomeRenderView,
    language: &str,
) -> String {
    render_fixture_view_language_with_usage(directory, id, fixture, view, language, None)
}

fn render_fixture_view_language_with_usage(
    directory: &tempfile::TempDir,
    id: &str,
    fixture: RenderFixture,
    view: OutcomeRenderView,
    language: &str,
    usage: Option<UsageSummary>,
) -> String {
    let RenderFixture {
        state,
        decision_state,
        historical_status,
        sections,
        unknowns,
        evidence_refs,
    } = fixture;
    let report = TaskOutcomeReport {
        file_size: None,
        format: "ai-cockpit.task-outcome".into(),
        schema_version: 1,
        work_item_id: id.into(),
        status: state.clone(),
        human_status_color: decision_state.clone(),
        bindings: OutcomeReportBindings {
            repository_id: cockpit_repository::repository_id(directory.path()).to_string(),
            work_item_id: id.into(),
            evidence_refs: evidence_refs.clone(),
            repository_snapshot_digest: None,
        },
        sections,
        usage,
        release: None,
        failed_gate: None,
        recovery_condition: None,
    };
    let outcome = OutcomeV2 {
        schema_version: 2,
        source_coverage: None,
        repository_id: cockpit_repository::repository_id(directory.path()).to_string(),
        work_item_id: id.into(),
        state: state.clone(),
        decision_state: Some(decision_state),
        summary: "fixture summary".into(),
        acceptance_results: vec!["fixture acceptance".into()],
        unknowns: unknowns.clone(),
        evidence_refs: evidence_refs.clone(),
        human_benefit_report: HumanBenefitReport {
            state: OutcomeState::Unknown,
            user_visible_changes: Vec::new(),
            affected_users: Vec::new(),
            unknowns,
            evidence_refs,
        },
        task_outcome_report: Some(report),
        failed_gate: None,
        recovery_condition: None,
        recovery_decision: None,
        historical_status,
        governance_reasons: Vec::new(),
        finalization: None,
    };
    let input = outcome_render_input_from_outcome(directory.path(), outcome);
    render_human_outcome_with_view(&input, language, view)
}

#[test]
fn usage_projection_is_visible_in_summary_and_full_in_three_languages() {
    let directory = repository();
    let id = "WI-USAGE-OUTCOME";
    let fixture = RenderFixture {
        state: OutcomeState::Unknown,
        decision_state: DecisionState::Yellow,
        historical_status: None,
        sections: OutcomeReportSections::default(),
        unknowns: Vec::new(),
        evidence_refs: Vec::new(),
    };
    let cutoff = "2026-10-07T00:00:00Z";
    for (language, label, unknown_count, claim_label) in [
        ("en", "Usage", "input unknown", "caller claim"),
        ("zh", "用量", "输入 未知", "调用方声明"),
        ("ja", "使用量", "入力 不明", "呼び出し元の申告"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let unknown = render_fixture_view_language_with_usage(
                &directory,
                id,
                fixture.clone(),
                view,
                language,
                Some(UsageSummary::unknown(
                    id,
                    cutoff.into(),
                    "no_usage_receipts",
                )),
            );
            assert!(unknown.contains(label), "{language} {view:?}: {unknown}");
            assert!(unknown.contains("no_usage_receipts"), "{unknown}");
            assert!(unknown.contains(cutoff), "{unknown}");
            assert!(unknown.contains(unknown_count), "{unknown}");

            let partial = render_fixture_view_language_with_usage(
                &directory,
                id,
                fixture.clone(),
                view,
                language,
                Some(UsageSummary {
                    schema_version: 1,
                    work_item_id: id.into(),
                    cutoff: cutoff.into(),
                    coverage: UsageCoverage::Partial,
                    unknown_reasons: vec![
                        "caller_reported_usage_only".into(),
                        "token_count_unknown".into(),
                    ],
                    receipt_refs: Vec::new(),
                    agent_estimates: Vec::new(),
                    totals: UsageTokenCounts {
                        input_tokens: Some(10),
                        output_tokens: None,
                        cached_input_tokens: Some(3),
                        reasoning_tokens: None,
                    },
                    subtotals: vec![UsageSubtotal {
                        reported_model: Some("reported-model".into()),
                        configured_models: vec!["configured-model".into()],
                        source_kinds: vec![UsageSourceKind::HostReported],
                        model_assurance: UsageAssurance::CallerClaim,
                        token_assurance: UsageAssurance::CallerClaim,
                        role: "implementer".into(),
                        phase: "implementation".into(),
                        record_count: 1,
                        counts: UsageTokenCounts {
                            input_tokens: Some(10),
                            output_tokens: None,
                            cached_input_tokens: Some(3),
                            reasoning_tokens: None,
                        },
                    }],
                }),
            );
            assert!(partial.contains(label), "{partial}");
            assert!(partial.contains("reported-model"), "{partial}");
            assert!(partial.contains("configured-model"), "{partial}");
            assert!(partial.contains("caller_reported_usage_only"), "{partial}");
            assert!(partial.contains(claim_label), "{partial}");
            assert!(!partial.contains("verified adapter"), "{partial}");
            assert!(partial.contains("10"), "{partial}");
            assert!(partial.contains(cutoff), "{partial}");
        }
    }
    let legacy =
        render_fixture_view_language(&directory, id, fixture, OutcomeRenderView::Summary, "en");
    assert!(legacy.contains("Usage coverage: unknown"), "{legacy}");
    assert!(legacy.contains("historical_usage_not_recorded"), "{legacy}");
    assert!(!legacy.contains("input 0"), "unknown is not zero: {legacy}");
}

#[test]
fn token_usage_reference_is_unavailable_without_numeric_evidence() {
    let directory = repository();
    let id = "WI-TOKEN-REFERENCE";
    let fixture = RenderFixture {
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        historical_status: None,
        sections: OutcomeReportSections::default(),
        unknowns: Vec::new(),
        evidence_refs: Vec::new(),
    };
    let missing = UsageSummary::unknown(id, "2026-10-07T00:00:00Z".into(), "no_usage_receipts");
    let mut empty_estimate = missing.clone();
    empty_estimate
        .agent_estimates
        .push(UsageTokenCounts::default());
    for (language, unavailable, approximate) in [
        ("en", "Token usage: unavailable", "Approximate token usage"),
        ("zh", "令牌用量：不可用", "令牌用量估算"),
        ("ja", "トークン使用量：取得不可", "トークン使用量の概算"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            for usage in [None, Some(missing.clone()), Some(empty_estimate.clone())] {
                let rendered = render_fixture_view_language_with_usage(
                    &directory,
                    id,
                    fixture.clone(),
                    view,
                    language,
                    usage,
                );
                assert!(
                    rendered
                        .lines()
                        .next()
                        .is_some_and(|line| line.contains('🟢')),
                    "{rendered}"
                );
                assert!(rendered.contains(unavailable), "{rendered}");
                assert!(!rendered.contains(approximate), "{rendered}");
            }
        }
    }
}

#[test]
fn token_usage_reference_labels_estimates_without_combining_counts() {
    let directory = repository();
    let id = "WI-TOKEN-REFERENCE";
    let fixture = RenderFixture {
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        historical_status: None,
        sections: OutcomeReportSections::default(),
        unknowns: Vec::new(),
        evidence_refs: Vec::new(),
    };
    let mut usage =
        UsageSummary::unknown(id, "2026-10-07T00:00:00Z".into(), "agent_estimates_only");
    usage.agent_estimates = vec![
        UsageTokenCounts {
            input_tokens: Some(123),
            ..UsageTokenCounts::default()
        },
        UsageTokenCounts {
            input_tokens: Some(456),
            ..UsageTokenCounts::default()
        },
    ];
    for (language, approximate, input, totals, unavailable) in [
        (
            "en",
            "Approximate token usage",
            "input",
            "Usage totals",
            "Token usage: unavailable",
        ),
        ("zh", "令牌用量估算", "输入", "用量小计", "令牌用量：不可用"),
        (
            "ja",
            "トークン使用量の概算",
            "入力",
            "使用量の小計",
            "トークン使用量：取得不可",
        ),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            for recorded in [None, Some(789)] {
                let mut evidence = usage.clone();
                evidence.totals.input_tokens = recorded;
                let rendered = render_fixture_view_language_with_usage(
                    &directory,
                    id,
                    fixture.clone(),
                    view,
                    language,
                    Some(evidence),
                );
                let estimates: Vec<_> = rendered
                    .lines()
                    .filter(|line| line.contains(approximate))
                    .collect();
                assert_eq!(estimates.len(), 2, "{rendered}");
                assert!(estimates[0].contains(&format!("{input} 123")), "{rendered}");
                assert!(estimates[1].contains(&format!("{input} 456")), "{rendered}");
                assert!(!rendered.contains(unavailable), "{rendered}");
                assert!(!rendered.contains(&format!("{input} 579")), "{rendered}");
                if recorded.is_some() {
                    assert!(
                        rendered.contains(&format!("{totals}: {input} 789")),
                        "{rendered}"
                    );
                }
            }
        }
    }
}

#[test]
fn historical_usage_absence_is_explicit_in_every_human_view() {
    let directory = repository();
    let fixture = RenderFixture {
        state: OutcomeState::Unknown,
        decision_state: DecisionState::Yellow,
        historical_status: None,
        sections: OutcomeReportSections::default(),
        unknowns: Vec::new(),
        evidence_refs: Vec::new(),
    };
    for (language, count, cutoff) in [
        ("en", "input unknown", "cutoff: unknown"),
        ("zh", "输入 未知", "截止时间: 未知"),
        ("ja", "入力 不明", "締切時刻: 不明"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let rendered = render_fixture_view_language_with_usage(
                &directory,
                "WI-HISTORICAL-USAGE",
                fixture.clone(),
                view,
                language,
                None,
            );
            assert!(
                rendered.contains("historical_usage_not_recorded"),
                "{rendered}"
            );
            assert!(rendered.contains(count), "{rendered}");
            assert!(rendered.contains(cutoff), "{rendered}");
        }
    }
}

#[test]
fn human_renderer_separates_verification_lifecycle_and_human_decision() {
    let directory = repository();
    let id = "WI-OUTCOME-TRUST";
    fs::write(
        directory
            .path()
            .join(format!(".ai/work-items/active/{id}.summary.json")),
        serde_json::to_vec_pretty(&serde_json::json!({"state":"implementation_active"}))
            .expect("summary"),
    )
    .expect("summary write");
    let text = render_fixture(
        &directory,
        id,
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/WI-OUTCOME-TRUST.verification.json".into()],
        },
    );
    assert!(text.contains("Outcome: 🟢 Declared verification passed — WI-OUTCOME-TRUST"));
    assert!(text.contains("Verification: Declared verification passed"));
    assert!(text.contains("Lifecycle: Implementation active"));
    assert!(text.contains("Human decision: Not recorded"));
    assert!(text.contains("Governance signal: Green; not a human approval"));
    assert!(!text.contains("Outcome: 🟢 Success"));

    let decision_path = directory
        .path()
        .join(format!(".ai/decisions/{id}.close.json"));
    fs::write(
        &decision_path,
        serde_json::to_vec_pretty(&serde_json::json!({
            "workItemId": id,
            "repositoryId": cockpit_repository::repository_id(directory.path()).to_string(),
            "state": "closed",
            "decisionState": "confirmed",
            "humanDecision": "approved",
            "structuredDecision": {
                "decision": "approved",
                "actor": "human:owner",
                "authoritySource": "explicit-user-authorization",
                "reason": "reviewed the evidence",
                "evidenceRefs": [".ai/evidence/WI-OUTCOME-TRUST.verification.json"],
                "policyRefs": ["project-policy"],
                "decidedAt": "2026-09-08T00:00:00Z",
                "resumeCondition": "rerun after base changes"
            }
        }))
        .expect("decision"),
    )
    .expect("decision write");
    let text = render_fixture(
        &directory,
        id,
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/WI-OUTCOME-TRUST.verification.json".into()],
        },
    );
    assert!(text.contains("Human decision: Recorded: approved"));
    assert!(text.contains("Authority source: explicit-user-authorization"));
    assert!(text.contains("Assurance level: Unknown"));
    assert!(!text.contains("Human decision: Not recorded"));

    let mut decision_record: serde_json::Value =
        serde_json::from_slice(&fs::read(&decision_path).expect("decision record"))
            .expect("decision JSON");
    decision_record["assurance"] = serde_json::json!("repository_verified");
    fs::write(
        &decision_path,
        serde_json::to_vec_pretty(&decision_record).expect("decision with assurance"),
    )
    .expect("decision with assurance write");
    let text = render_fixture(
        &directory,
        id,
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/WI-OUTCOME-TRUST.verification.json".into()],
        },
    );
    assert!(text.contains("Assurance level: repository_verified"));
}

#[test]
fn human_renderer_does_not_infer_risk_absence_or_test_strength_from_empty_fields() {
    let directory = repository();
    let id = "WI-OUTCOME-RISK-BOUNDARY";
    let evidence = ".ai/evidence/WI-OUTCOME-RISK-BOUNDARY.verification.json".to_owned();
    let text = render_fixture(
        &directory,
        id,
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![evidence.clone()],
        },
    );
    assert!(text.contains("Risk findings: Not recorded"));
    assert!(!text.contains("No risks"));
    assert!(!text.contains("Tests were not weakened"));

    let mut sections = OutcomeReportSections::default();
    sections.risks.push(OutcomeClaim {
        text: "No test weakening rule was triggered.".into(),
        evidence_refs: vec![evidence],
        inference: false,
    });
    let text = render_fixture(
        &directory,
        id,
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections,
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/WI-OUTCOME-RISK-BOUNDARY.verification.json".into()],
        },
    );
    assert!(
        text.contains(
            "Test-weakening scan: no trigger was recorded for the referenced check scope"
        )
    );
    assert!(text.contains("does not prove that tests were not weakened"));
    assert!(!text.contains("Tests were not weakened."));
}

#[test]
fn committed_changes_remain_visible_after_the_working_tree_is_clean() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-COMMITTED-SOURCE-FACTS";
    start_work_item_with_options(
        root,
        id,
        "publish observed changes",
        "leave an evidence-backed summary",
        &["source.rs".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(root, &contract).unwrap();
    checkpoint_work_item(root, id).unwrap();
    fs::write(
        root.join("source.rs"),
        "pub fn observed_source_change() {}\n",
    )
    .unwrap();
    commit_fixture_source(root, "source.rs");
    assert!(fixture_git(root, &["status", "--porcelain", "--", "source.rs"]).is_empty());
    record_verification(
        root,
        id,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "1.0.1-test",
        &Digest::sha256_bytes(b"source outcome fixture"),
    )
    .unwrap();
    finish_work_item(root, id).unwrap();
    let summary = serde_json::from_slice::<serde_json::Value>(
        &fs::read(root.join(format!(".ai/work-items/active/{id}.summary.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        summary["verifiedSourceChangedPaths"],
        serde_json::json!(["source.rs"])
    );
    let outcome = outcome_v2(root, id).unwrap();
    let report = outcome.task_outcome_report.unwrap();
    assert!(report.sections.delivered_changes.iter().any(|claim| {
        claim.text == "Observed source path: source.rs" && !claim.evidence_refs.is_empty()
    }));
}

#[test]
fn summary_uses_bounded_source_facts_without_claiming_user_benefit() {
    let directory = repository();
    let mut sections = OutcomeReportSections::default();
    for path in [
        "src/a.rs",
        "src/b.rs",
        "src/c.rs",
        "tests/d.rs",
        ".ai/local.json",
    ] {
        sections.delivered_changes.push(OutcomeClaim {
            text: format!("Observed source path: {path}"),
            evidence_refs: vec![".ai/evidence/fixture.verification.json".into()],
            inference: false,
        });
    }
    sections.delivered_changes.push(OutcomeClaim {
        text: "Observed source path: inferred.rs".into(),
        evidence_refs: vec![".ai/evidence/fixture.verification.json".into()],
        inference: true,
    });
    let fixture = RenderFixture {
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        historical_status: None,
        sections,
        unknowns: vec![],
        evidence_refs: vec![".ai/evidence/fixture.verification.json".into()],
    };
    for (language, label) in [
        (
            "en",
            "Source changes recorded for this verification: 4 paths",
        ),
        ("zh", "本次验证记录的源码变更：4 个路径"),
        ("ja", "今回の検証で記録されたソース変更：4 パス"),
    ] {
        let output = render_fixture_view_language(
            &directory,
            "WI-OUTCOME-SOURCE-FACTS",
            fixture.clone(),
            OutcomeRenderView::Summary,
            language,
        );
        assert!(output.contains(label), "{output}");
        assert!(output.contains("src/a.rs, src/b.rs, src/c.rs"));
        assert!(!output.contains("tests/d.rs"));
        assert!(!output.contains(".ai/local.json"));
        assert!(!output.contains("inferred.rs"));
    }
    let mut unverified = fixture;
    unverified.state = OutcomeState::NotReady;
    let output = render_fixture_view_language(
        &directory,
        "WI-OUTCOME-SOURCE-NOTREADY",
        unverified,
        OutcomeRenderView::Summary,
        "en",
    );
    assert!(!output.contains("Source changes recorded for this verification"));
}

#[test]
fn default_summary_is_four_part_and_full_view_retains_audit_sections() {
    let directory = repository();
    let evidence = ".ai/evidence/WI-OUTCOME-SUMMARY.verification.json".to_owned();
    let mut sections = OutcomeReportSections::default();
    sections.delivered_changes.push(OutcomeClaim {
        text: "The evidence-bound summary was generated.".into(),
        evidence_refs: vec![evidence.clone()],
        inference: false,
    });
    sections.risks.push(OutcomeClaim {
        text: "No test weakening rule was triggered.".into(),
        evidence_refs: vec![evidence.clone()],
        inference: false,
    });
    let summary = render_fixture_view(
        &directory,
        "WI-OUTCOME-SUMMARY",
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections,
            unknowns: vec!["scope_not_revalidated".into()],
            evidence_refs: vec![evidence],
        },
        OutcomeRenderView::Summary,
    );
    assert!(summary.contains("Result"));
    assert!(summary.contains("Key changes"));
    assert!(summary.contains("Remaining uncertainty"));
    assert!(
        summary
            .lines()
            .nth(1)
            .is_some_and(|line| line.starts_with("Human next step: ")),
        "{summary}"
    );
    assert!(summary.contains("The evidence-bound summary was generated."));
    assert!(summary.contains("Test-weakening scan: no trigger was recorded"));
    assert!(summary.contains("scope_not_revalidated"));
    assert!(summary.contains("Full evidence report:"));
    assert!(!summary.contains("Problems found"));
    assert!(!summary.contains("Risks avoided"));

    let stale = render_fixture_view(
        &directory,
        "WI-OUTCOME-SUMMARY-STALE",
        RenderFixture {
            state: OutcomeState::NotReady,
            decision_state: DecisionState::Yellow,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec!["evidence_stale".into()],
            evidence_refs: vec![".ai/evidence/stale.json".into()],
        },
        OutcomeRenderView::Summary,
    );
    assert!(
        stale.lines().nth(1).is_some_and(|line| {
            line.starts_with("Human next step: ") && line.contains("Rerun the Work Item")
        }),
        "{stale}"
    );
    assert!(stale.contains("evidence is stale"));
    assert!(!stale.contains("Required verification evidence is not present"));

    let full = render_fixture(
        &directory,
        "WI-OUTCOME-SUMMARY-FULL",
        RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/full.json".into()],
        },
    );
    assert!(full.contains("Problems found"));
    assert!(full.contains("Evidence"));
}

#[test]
fn summary_does_not_present_changed_paths_as_delivered_behavior() {
    let directory = repository();
    let mut sections = OutcomeReportSections::default();
    sections.delivered_changes.push(OutcomeClaim {
        text: "Changed path: crates/example/src/lib.rs".into(),
        evidence_refs: vec![".ai/evidence/WI-OUTCOME-PATHS.verification.json".into()],
        inference: false,
    });
    let fixture = RenderFixture {
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        historical_status: None,
        sections,
        unknowns: vec![],
        evidence_refs: vec![".ai/evidence/WI-OUTCOME-PATHS.verification.json".into()],
    };
    let summary = render_fixture_view(
        &directory,
        "WI-OUTCOME-PATHS",
        fixture.clone(),
        OutcomeRenderView::Summary,
    );
    assert!(!summary.contains("Changed path:"), "summary={summary}");

    let full = render_fixture(&directory, "WI-OUTCOME-PATHS-FULL", fixture);
    assert!(full.contains("Changed path:"), "full={full}");
}

#[test]
fn summary_keeps_missing_benefit_and_localizes_reader_sections() {
    let directory = repository();
    for (language, sections) in [
        ("zh", ["结果", "关键变化", "剩余不确定性", "人的下一步"]),
        (
            "ja",
            ["結果", "主な変更", "残る不確実性", "人間の次のアクション"],
        ),
    ] {
        let text = render_fixture_view_language(
            &directory,
            &format!("WI-OUTCOME-SUMMARY-{language}"),
            RenderFixture {
                state: OutcomeState::Verified,
                decision_state: DecisionState::Green,
                historical_status: None,
                sections: OutcomeReportSections::default(),
                unknowns: vec![],
                evidence_refs: vec![format!(".ai/evidence/{language}.json")],
            },
            OutcomeRenderView::Summary,
            language,
        );
        for heading in sections {
            assert!(text.contains(heading), "missing {heading:?} in {text}");
        }
        assert!(
            text.contains("用户可见收益尚未声明")
                || text.contains("ユーザー向けの効果はまだ宣言されていません")
        );
    }
}

#[test]
fn release_projection_is_visible_in_summary_and_full_views_without_inference() {
    let directory = repository();
    let evidence = ".ai/evidence/WI-OUTCOME-RELEASE.acceptance.json".to_owned();
    let release = OutcomeReleaseProjection {
        version: Some("v0.2.94".into()),
        release_link: Some(
            "https://github.com/example/ai-cockpit-fixture/releases/tag/v0.2.94".into(),
        ),
        install_acceptance: Some("passed".into()),
        upgrade_acceptance: Some("passed".into()),
        cleanup_status: Some("passed".into()),
        evidence_refs: vec![evidence.clone()],
    };
    for (language, expected) in [
        ("en", "Release result"),
        ("zh", "发布结果"),
        ("ja", "リリース結果"),
    ] {
        let fixture = RenderFixture {
            state: OutcomeState::Verified,
            decision_state: DecisionState::Green,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec![],
            evidence_refs: vec![evidence.clone()],
        };
        let text = render_fixture_view_language(
            &directory,
            &format!("WI-OUTCOME-RELEASE-{language}"),
            fixture.clone(),
            OutcomeRenderView::Summary,
            language,
        );
        assert!(!text.contains(expected));

        let report = TaskOutcomeReport {
            file_size: None,
            format: "ai-cockpit.task-outcome".into(),
            schema_version: 1,
            work_item_id: format!("WI-OUTCOME-RELEASE-{language}"),
            status: OutcomeState::Verified,
            human_status_color: DecisionState::Green,
            bindings: OutcomeReportBindings {
                repository_id: cockpit_repository::repository_id(directory.path()).to_string(),
                work_item_id: format!("WI-OUTCOME-RELEASE-{language}"),
                evidence_refs: vec![evidence.clone()],
                repository_snapshot_digest: None,
            },
            sections: fixture.sections,
            usage: None,
            release: Some(release.clone()),
            failed_gate: None,
            recovery_condition: None,
        };
        let outcome = OutcomeV2 {
            schema_version: 2,
            source_coverage: None,
            repository_id: cockpit_repository::repository_id(directory.path()).to_string(),
            work_item_id: format!("WI-OUTCOME-RELEASE-{language}"),
            state: OutcomeState::Verified,
            decision_state: Some(DecisionState::Green),
            summary: "fixture summary".into(),
            acceptance_results: vec![],
            unknowns: vec![],
            evidence_refs: vec![evidence.clone()],
            human_benefit_report: HumanBenefitReport {
                state: OutcomeState::Unknown,
                user_visible_changes: vec![],
                affected_users: vec![],
                unknowns: vec![],
                evidence_refs: vec![evidence.clone()],
            },
            task_outcome_report: Some(report),
            failed_gate: None,
            recovery_condition: None,
            recovery_decision: None,
            historical_status: None,
            governance_reasons: vec![],
            finalization: None,
        };
        let input = outcome_render_input_from_outcome(directory.path(), outcome);
        let summary = render_human_outcome_with_view(&input, language, OutcomeRenderView::Summary);
        let full = render_human_outcome_with_view(&input, language, OutcomeRenderView::Full);
        assert!(summary.contains(expected), "summary={summary}");
        assert!(full.contains(expected), "full={full}");
        for value in ["v0.2.94", "passed", evidence.as_str()] {
            assert!(
                summary.contains(value),
                "summary missing {value}: {summary}"
            );
            assert!(full.contains(value), "full missing {value}: {full}");
        }
    }
}

#[test]
fn human_renderer_preserves_historical_and_superseded_distinctions() {
    let directory = repository();
    let historical = render_fixture(
        &directory,
        "WI-HISTORICAL",
        RenderFixture {
            state: OutcomeState::Unknown,
            decision_state: DecisionState::Yellow,
            historical_status: Some("runtime_historical".into()),
            sections: OutcomeReportSections::default(),
            unknowns: vec!["historical_evidence_not_revalidated".into()],
            evidence_refs: vec![".ai/evidence/historical.json".into()],
        },
    );
    assert!(historical.contains("Historical verification evidence was not revalidated"));
    assert!(!historical.contains("Repair the missing evidence"));
    assert!(historical.contains("not a current failure"));

    let superseded = render_fixture(
        &directory,
        "WI-SUPERSEDED",
        RenderFixture {
            state: OutcomeState::Unknown,
            decision_state: DecisionState::Yellow,
            historical_status: Some("superseded".into()),
            sections: OutcomeReportSections::default(),
            unknowns: vec!["historical_evidence_not_current".into()],
            evidence_refs: vec![".ai/evidence/superseded.json".into()],
        },
    );
    assert!(superseded.contains("Superseded historical item"));
    assert!(superseded.contains("successor owns follow-up work"));
    assert!(!superseded.contains("Repair the missing evidence"));
}

#[test]
fn human_renderer_keeps_partial_missing_and_stale_verification_distinct() {
    let directory = repository();
    let partial = render_fixture(
        &directory,
        "WI-PARTIAL",
        RenderFixture {
            state: OutcomeState::Partial,
            decision_state: DecisionState::Yellow,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec!["verification_scope_incomplete".into()],
            evidence_refs: vec![".ai/evidence/partial.json".into()],
        },
    );
    assert!(partial.contains("Outcome: 🟡 Partial verification — WI-PARTIAL"));
    assert!(partial.contains("verification_scope_incomplete"));

    let missing = render_fixture(
        &directory,
        "WI-MISSING",
        RenderFixture {
            state: OutcomeState::NotReady,
            decision_state: DecisionState::Yellow,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec!["required_evidence_missing".into()],
            evidence_refs: vec![],
        },
    );
    assert!(missing.contains("Outcome: 🟡 Verification not ready — WI-MISSING"));
    assert!(missing.contains("required_evidence_missing"));
    assert!(!missing.contains("No risks"));

    let stale_fixture = RenderFixture {
        state: OutcomeState::Unknown,
        decision_state: DecisionState::Red,
        historical_status: None,
        sections: OutcomeReportSections::default(),
        unknowns: vec!["evidence_snapshot_stale".into(), "identity_mismatch".into()],
        evidence_refs: vec![".ai/evidence/stale.json".into()],
    };
    let stale = render_fixture(&directory, "WI-STALE", stale_fixture.clone());
    assert!(stale.contains("Outcome: 🔴 Verification status unknown — WI-STALE"));
    assert!(stale.contains("evidence_snapshot_stale"));
    assert!(stale.contains("identity_mismatch"));
    assert!(stale.contains("Verification evidence is expired"));
    assert!(stale.contains("Verification evidence identity does not match"));
    assert!(!stale.contains("Verification evidence is invalid or does not match"));

    let summary = render_fixture_view(
        &directory,
        "WI-STALE-SUMMARY",
        stale_fixture,
        OutcomeRenderView::Summary,
    );
    let rerun = "Rerun the Work Item's registered verification against the current checkout";
    assert!(stale.contains(rerun), "{stale}");
    assert!(summary.contains(rerun), "{summary}");
    assert!(!missing.contains(rerun));

    let unknown = render_fixture_view(
        &directory,
        "WI-UNKNOWN-EVIDENCE",
        RenderFixture {
            state: OutcomeState::Unknown,
            decision_state: DecisionState::Yellow,
            historical_status: None,
            sections: OutcomeReportSections::default(),
            unknowns: vec!["evidence_unknown".into()],
            evidence_refs: vec![],
        },
        OutcomeRenderView::Summary,
    );
    assert!(
        unknown.contains("Verification evidence state is unknown"),
        "{unknown}"
    );
    assert!(!unknown.contains(rerun));
}

#[test]
fn human_renderer_names_acceptance_and_intent_gaps_without_invalidating_verification() {
    let directory = repository();
    let id = "WI-VALID-VERIFICATION-GAPS";
    start_work_item_with_options(
        directory.path(),
        id,
        "show the actual governance gap",
        "verification remains valid while acceptance and intent evidence are incomplete",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "A1: acceptance evidence is recorded".into(),
                "A2: intent alignment is recorded".into(),
            ],
            ..Default::default()
        },
    )
    .expect("start");
    preflight_work_item(
        directory.path(),
        &directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json")),
    )
    .expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.89",
        &Digest::sha256_bytes(b"valid-verification"),
    )
    .expect("verification");

    let input =
        cockpit_repository::outcome_render_input(directory.path(), id).expect("assembled outcome");
    for language in ["en", "zh", "ja"] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let text = render_human_outcome_with_view(&input, language, view);
            assert!(
                !text.contains("Verification evidence is invalid or does not match"),
                "{language}/{view:?}: {text}"
            );
            assert!(
                text.contains("acceptance") || text.contains("验收") || text.contains("受入れ"),
                "{language}/{view:?} omitted acceptance gap: {text}"
            );
            assert!(
                text.contains("intent") || text.contains("意图") || text.contains("intent"),
                "{language}/{view:?} omitted intent gap: {text}"
            );
        }
    }
    let summary = render_human_outcome_with_view(&input, "en", OutcomeRenderView::Summary);
    assert!(
        summary.contains("Complete the acceptance-evidence mapping"),
        "{summary}"
    );
    assert!(!summary.contains("verify again"), "{summary}");
}

#[cfg(unix)]
#[test]
fn outcome_observation_rejects_symlinked_active_contract() {
    use std::os::unix::fs::symlink;

    let directory = repository();
    let id = "WI-OUTCOME-SYMLINK-CONTRACT";
    start_work_item_with_options(
        directory.path(),
        id,
        "reject a symlinked active Contract during Outcome observation",
        "preserve the original Contract path identity",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");

    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let target = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.target.json"));
    fs::rename(&contract, &target).expect("move contract target");
    symlink(&target, &contract).expect("contract symlink");

    let error = cockpit_repository::outcome_render_input(directory.path(), id)
        .expect_err("Outcome observation must reject a symlinked active Contract");
    assert!(error.to_string().contains("regular non-symlink"), "{error}");
}

#[test]
fn report_is_typed_evidence_bound_and_serializable() {
    let directory = repository();
    ready(&directory, "WI-136-REPORT");
    let outcome = outcome_v2(directory.path(), "WI-136-REPORT").expect("outcome");
    let report = outcome.task_outcome_report.clone().expect("task report");
    assert_eq!(report.format, "ai-cockpit.task-outcome");
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.bindings.repository_id, outcome.repository_id);
    assert_eq!(report.bindings.work_item_id, outcome.work_item_id);
    assert!(!report.sections.outcome_summary.is_empty());
    assert!(!report.sections.warnings.is_empty());
    assert!(
        report
            .sections
            .outcome_summary
            .iter()
            .all(|claim| !claim.evidence_refs.is_empty() || claim.inference)
    );
    let encoded = serde_json::to_value(&outcome).expect("encode outcome");
    assert!(encoded.get("taskOutcomeReport").is_some());
}

#[test]
fn outcome_reads_only_explicit_evidence_bound_release_projection() {
    let directory = repository();
    let id = "WI-136-RELEASE-PROJECTION";
    ready(&directory, id);
    let evidence_ref = format!(".ai/evidence/{id}.release.json");
    fs::write(
        directory.path().join(&evidence_ref),
        b"{\"releasePublished\":true}",
    )
    .expect("release evidence");
    let summary_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary read"))
            .expect("summary json");
    summary["release"] = serde_json::json!({
        "version": "v0.2.94",
        "releaseLink": "https://github.com/example/ai-cockpit-fixture/releases/tag/v0.2.94",
        "installAcceptance": "passed",
        "upgradeAcceptance": "passed",
        "cleanupStatus": "passed",
        "evidenceRefs": [evidence_ref],
    });
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary encode"),
    )
    .expect("summary write");

    let outcome = outcome_v2(directory.path(), id).expect("outcome");
    let release = outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.release.as_ref())
        .expect("release projection");
    assert_eq!(release.version.as_deref(), Some("v0.2.94"));
    assert_eq!(release.install_acceptance.as_deref(), Some("passed"));
    assert_eq!(release.cleanup_status.as_deref(), Some("passed"));

    summary["release"]["evidenceRefs"] = serde_json::json!([]);
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary encode"),
    )
    .expect("summary rewrite");
    let outcome = outcome_v2(directory.path(), id).expect("outcome without evidence");
    assert!(
        outcome
            .task_outcome_report
            .and_then(|report| report.release)
            .is_none()
    );
}

#[test]
fn finish_writes_event_stream_and_archive_binds_it() {
    let directory = repository();
    ready(&directory, "WI-136-EVENTS");
    finish_work_item(directory.path(), "WI-136-EVENTS").expect("finish");
    let active_report_bytes = fs::read(
        directory
            .path()
            .join(".ai/work-items/active/WI-136-EVENTS.task-report.json"),
    )
    .expect("active report bytes");
    let active_markdown_bytes = fs::read(
        directory
            .path()
            .join(".ai/work-items/active/WI-136-EVENTS.task-report.md"),
    )
    .expect("active Markdown bytes");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-136-EVENTS.summary.json"),
        )
        .expect("active Summary"),
    )
    .expect("Summary JSON");
    let policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(summary["taskOutcomeProjectionPolicy"].clone())
            .expect("finish Summary has a strict projection policy");
    let binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding = serde_json::from_value(
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
    )
    .expect("finish Summary has a typed projection binding");
    assert_eq!(
        binding.projection_policy_digest,
        cockpit_protocol::digest_json(&policy).expect("policy digest")
    );
    assert_eq!(
        binding.task_report_json_digest,
        Digest::sha256_bytes(&active_report_bytes)
    );
    assert_eq!(
        binding.task_report_markdown_digest,
        Digest::sha256_bytes(&active_markdown_bytes)
    );
    let report: TaskOutcomeReport = serde_json::from_slice(&active_report_bytes).expect("report");
    let usage = report
        .usage
        .expect("new finish report has explicit usage state");
    assert_eq!(usage.coverage, cockpit_protocol::UsageCoverage::Unknown);
    assert_eq!(usage.unknown_reasons, ["no_usage_receipts"]);
    assert_eq!(usage.totals.input_tokens, None);
    assert!(!usage.cutoff.is_empty());
    let active_events = directory
        .path()
        .join(".ai/work-items/active/WI-136-EVENTS.events.jsonl");
    assert!(active_events.is_file());
    assert!(
        directory
            .path()
            .join(".ai/work-items/active/WI-136-EVENTS.task-report.json")
            .is_file()
    );
    assert!(
        directory
            .path()
            .join(".ai/work-items/active/WI-136-EVENTS.task-report.md")
            .is_file()
    );
    let text = fs::read_to_string(&active_events).expect("events");
    assert!(text.contains("\"eventType\":\"completed\""));
    let completed_event: cockpit_protocol::TaskOutcomeEvent = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("event JSON"))
        .find(|event: &cockpit_protocol::TaskOutcomeEvent| event.event_type == "completed")
        .expect("completion event");
    assert_eq!(completed_event.projection_binding.as_ref(), Some(&binding));
    archive_work_item(directory.path(), "WI-136-EVENTS").expect("archive");
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.task-report.json")
        )
        .expect("archived report bytes"),
        active_report_bytes
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.task-report.md")
        )
        .expect("archived report Markdown bytes"),
        active_markdown_bytes
    );
    let archived_events = directory
        .path()
        .join(".ai/work-items/archive/WI-136-EVENTS.events.jsonl");
    assert!(archived_events.is_file());
    assert!(
        directory
            .path()
            .join(".ai/work-items/archive/WI-136-EVENTS.task-report.json")
            .is_file()
    );
    assert!(
        directory
            .path()
            .join(".ai/work-items/archive/WI-136-EVENTS.task-report.md")
            .is_file()
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.archive.json"),
        )
        .expect("manifest"),
    )
    .expect("manifest JSON");
    assert!(manifest["files"]["eventsDigest"].is_string());

    let archived_report: TaskOutcomeReport = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.task-report.json"),
        )
        .expect("split archived report bytes"),
    )
    .expect("split archived report schema");
    let archived = outcome_v2(directory.path(), "WI-136-EVENTS")
        .expect("archive reader resolves the separate report and Markdown artifacts");
    let projected = archived
        .task_outcome_report
        .expect("archive reader exposes the frozen report");
    let mut expected_resolved = serde_json::to_value(&archived_report).expect("report value");
    fn resolve_fixture_paths(value: &mut serde_json::Value, work_item_id: &str) {
        match value {
            serde_json::Value::String(text) => {
                *text = text.replace(
                    &format!(".ai/work-items/active/{work_item_id}"),
                    &format!(".ai/work-items/archive/{work_item_id}"),
                );
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    resolve_fixture_paths(value, work_item_id);
                }
            }
            serde_json::Value::Object(values) => {
                for value in values.values_mut() {
                    resolve_fixture_paths(value, work_item_id);
                }
            }
            _ => {}
        }
    }
    resolve_fixture_paths(&mut expected_resolved, "WI-136-EVENTS");
    let expected_resolved: TaskOutcomeReport =
        serde_json::from_value(expected_resolved).expect("resolved frozen report schema");
    assert_eq!(projected, expected_resolved);

    let manifest_bytes = fs::read(
        directory
            .path()
            .join(".ai/work-items/archive/WI-136-EVENTS.archive.json"),
    )
    .expect("archive manifest bytes");
    let repeated = archive_work_item(directory.path(), "WI-136-EVENTS")
        .expect_err("an already archived Work Item is not archived twice");
    assert!(repeated.to_string().contains("active") || repeated.to_string().contains("archive"));
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.archive.json")
        )
        .expect("manifest remains unchanged"),
        manifest_bytes
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-136-EVENTS.task-report.json")
        )
        .expect("report remains unchanged after repeated archive"),
        active_report_bytes
    );
}

#[test]
fn archived_usage_projection_rejects_locally_recomputed_markdown_digests() {
    let directory = repository();
    let work_item_id = "WI-OUTCOME-USAGE-TAMPER";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let archive = directory.path().join(".ai/work-items/archive");
    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let markdown = fs::read_to_string(&markdown_path).expect("Markdown report");
    let tampered = markdown
        .split_once("## Usage\n")
        .map(|(prefix, _)| format!("{prefix}\n"))
        .expect("Usage section exists");
    fs::write(&markdown_path, tampered.as_bytes()).expect("tamper Markdown");

    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("Outcome")).expect("Outcome JSON");
    let tampered_digest = Digest::sha256_bytes(tampered.as_bytes()).to_string();
    outcome["taskReportMarkdownDigest"] = tampered_digest.clone().into();
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&outcome).expect("serialize Outcome"),
    )
    .expect("write Outcome with recomputed local digest");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    manifest["files"]["taskReportMarkdownDigest"] = tampered_digest.into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write manifest with recomputed local digest");

    let outcome = outcome_v2(directory.path(), work_item_id).expect("archived Outcome");
    assert_eq!(outcome.state, OutcomeState::Unknown);
    assert_eq!(outcome.decision_state, Some(DecisionState::Red));
}

#[test]
fn archived_projection_policy_removal_is_rejected_even_with_updated_manifest_digest() {
    let directory = repository();
    let work_item_id = "WI-OUTCOME-POLICY-DOWNGRADE";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let archive = directory.path().join(".ai/work-items/archive");
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    summary
        .as_object_mut()
        .expect("Summary object")
        .remove("taskOutcomeProjectionPolicy");
    let summary_bytes = serde_json::to_vec_pretty(&summary).expect("serialize Summary");
    fs::write(&summary_path, &summary_bytes).expect("remove policy");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    manifest["files"]["summaryDigest"] = Digest::sha256_bytes(&summary_bytes).to_string().into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("write manifest with recomputed local digest");

    let outcome = outcome_v2(directory.path(), work_item_id).expect("archived Outcome");
    assert_eq!(outcome.state, OutcomeState::Unknown);
    assert_eq!(outcome.decision_state, Some(DecisionState::Red));
}

#[test]
fn current_archive_cannot_be_relabelled_legacy_by_committing_self_selected_markers() {
    let directory = repository();
    let work_item_id = "WI-OUTCOME-LEGACY-SELECTOR";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let archive = directory.path().join(".ai/work-items/archive");
    let evidence_path = directory
        .path()
        .join(format!(".ai/evidence/{work_item_id}.verification.json"));
    let original_evidence = fs::read(&evidence_path).expect("original verification receipt");
    let original_archive_paths = [
        format!(".ai/work-items/archive/{work_item_id}.archive.json"),
        format!(".ai/work-items/archive/{work_item_id}.contract.json"),
        format!(".ai/work-items/archive/{work_item_id}.summary.json"),
        format!(".ai/work-items/archive/{work_item_id}.outcome.json"),
        format!(".ai/work-items/archive/{work_item_id}.events.jsonl"),
        format!(".ai/work-items/archive/{work_item_id}.task-report.json"),
        format!(".ai/work-items/archive/{work_item_id}.task-report.md"),
        format!(".ai/evidence/{work_item_id}.verification.json"),
    ];
    let mut git_add = Command::new("git");
    git_add.arg("add").arg("-f").arg("--");
    git_add.args(&original_archive_paths);
    assert!(
        git_add
            .current_dir(directory.path())
            .status()
            .expect("stage original archive and receipt")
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
                "-m",
                "anchor original archive and verification receipt",
            ])
            .current_dir(directory.path())
            .status()
            .expect("commit original archive anchor")
            .success()
    );

    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    summary
        .as_object_mut()
        .expect("Summary object")
        .remove("taskOutcomeProjectionPolicy");
    summary["lifecycleFacts"]
        .as_object_mut()
        .expect("lifecycle facts")
        .remove("taskOutcomeProjectionFinishBinding");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("serialize Summary"),
    )
    .expect("remove policy and finish binding in fixture");

    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = fs::read_to_string(&events_path).expect("event stream");
    let downgraded_events = events
        .lines()
        .map(|line| {
            let mut event: serde_json::Value = serde_json::from_str(line).expect("event JSON");
            event
                .as_object_mut()
                .expect("event object")
                .remove("projectionBinding");
            serde_json::to_string(&event).expect("serialize event")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&events_path, &downgraded_events).expect("remove event bindings in fixture");

    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let markdown = fs::read_to_string(&markdown_path).expect("Markdown");
    let legacy_markdown = markdown
        .split_once("## Usage\n")
        .map(|(prefix, _)| format!("{prefix}\n"))
        .expect("current report has a Usage section");
    fs::write(&markdown_path, legacy_markdown.as_bytes()).expect("legacy-style Markdown fixture");

    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("Outcome")).expect("Outcome JSON");
    outcome["taskReportMarkdownDigest"] = Digest::sha256_bytes(legacy_markdown.as_bytes())
        .to_string()
        .into();
    let outcome_bytes = serde_json::to_vec_pretty(&outcome).expect("serialize Outcome");
    fs::write(&outcome_path, &outcome_bytes).expect("update local Outcome digest");

    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    manifest["files"]["summaryDigest"] =
        Digest::sha256_bytes(&fs::read(&summary_path).expect("rewritten Summary"))
            .to_string()
            .into();
    manifest["files"]["eventsDigest"] = Digest::sha256_bytes(downgraded_events.as_bytes())
        .to_string()
        .into();
    manifest["files"]["outcomeDigest"] = Digest::sha256_bytes(&outcome_bytes).to_string().into();
    manifest["files"]["taskReportMarkdownDigest"] =
        Digest::sha256_bytes(legacy_markdown.as_bytes())
            .to_string()
            .into();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
    )
    .expect("recompute local manifest digests");

    let mut git_add = Command::new("git");
    git_add.arg("add").arg("-f").arg("--");
    git_add.args(&original_archive_paths[..7]);
    assert!(
        git_add
            .current_dir(directory.path())
            .status()
            .expect("stage tampered archive fixture")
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
                "-m",
                "tamper archive and claim legacy format",
            ])
            .current_dir(directory.path())
            .status()
            .expect("commit tampered archive fixture")
            .success()
    );

    let observed = outcome_v2(directory.path(), work_item_id).expect("read archived Outcome");
    assert_ne!(
        observed.state,
        OutcomeState::Verified,
        "a commit created after policy removal must not become a fixed historical legacy anchor"
    );
    assert_eq!(
        fs::read(evidence_path).expect("verification receipt unchanged"),
        original_evidence
    );
}

#[test]
fn archived_task_report_unknown_schema_is_rejected_after_local_digest_rewrite() {
    let directory = repository();
    let work_item_id = "WI-OUTCOME-JSON-SCHEMA-DOWNGRADE";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let archive = directory.path().join(".ai/work-items/archive");
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let mut report: serde_json::Value =
        serde_json::from_slice(&fs::read(&report_path).expect("report")).expect("report JSON");
    report["schemaVersion"] = serde_json::json!(999);
    let report_bytes = serde_json::to_vec_pretty(&report).expect("serialize report");
    fs::write(&report_path, &report_bytes).expect("set unsupported report schema");

    let report_digest = Digest::sha256_bytes(&report_bytes).to_string();
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"]["taskReportJsonDigest"] =
        report_digest.clone().into();
    let summary_bytes = serde_json::to_vec_pretty(&summary).expect("serialize Summary");
    fs::write(&summary_path, &summary_bytes).expect("update local finish binding");

    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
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
    fs::write(&events_path, &rebound_events).expect("update local event binding");

    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("Outcome")).expect("Outcome JSON");
    outcome["taskReportDigest"] = Digest::sha256_bytes(&report_bytes).to_string().into();
    let outcome_bytes = serde_json::to_vec_pretty(&outcome).expect("serialize Outcome");
    fs::write(&outcome_path, &outcome_bytes).expect("update local Outcome digest");

    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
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
    .expect("recompute local manifest digests");

    let observed = outcome_v2(directory.path(), work_item_id).expect("read archived Outcome");
    assert_ne!(
        observed.state,
        OutcomeState::Verified,
        "canonical JSON formatting does not validate the report schema version"
    );
}

#[test]
fn archived_task_report_truncation_is_rejected_after_local_digest_rewrite() {
    let directory = repository();
    let work_item_id = "WI-OUTCOME-JSON-TRUNCATED";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let archive = directory.path().join(".ai/work-items/archive");
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let truncated = br#"{"format":"ai-cockpit.task-outcome","schemaVersion":1"#;
    fs::write(&report_path, truncated).expect("truncate report bytes");
    rewrite_archived_report_digest_chain(directory.path(), work_item_id, truncated);

    let observed = outcome_v2(directory.path(), work_item_id).expect("read archived Outcome");
    assert_ne!(
        observed.state,
        OutcomeState::Verified,
        "a truncated report remains invalid after local digest bindings are recomputed"
    );
}

#[test]
fn archived_projection_policy_downgrade_and_foreign_identity_are_rejected_after_rebinding() {
    for attack in [
        "policy_schema",
        "json_schema",
        "markdown_renderer",
        "repository",
        "contract",
        "source_snapshot",
        "producer_runtime",
    ] {
        let directory = repository();
        let work_item_id = format!("WI-PROJECTION-POLICY-{attack}").to_ascii_uppercase();
        ready(&directory, &work_item_id);
        finish_work_item(directory.path(), &work_item_id).expect("finish");
        archive_work_item(directory.path(), &work_item_id).expect("archive");

        let archive = directory.path().join(".ai/work-items/archive");
        let summary_path = archive.join(format!("{work_item_id}.summary.json"));
        let mut summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
                .expect("Summary JSON");
        {
            let policy = &mut summary["taskOutcomeProjectionPolicy"];
            match attack {
                "policy_schema" => policy["schemaVersion"] = serde_json::json!(0),
                "json_schema" => policy["jsonSchemaVersion"] = serde_json::json!(2),
                "markdown_renderer" => policy["markdownRendererVersion"] = serde_json::json!(1),
                "repository" => {
                    policy["repositoryId"] = Digest::sha256_bytes(b"foreign repository")
                        .to_string()
                        .into()
                }
                "contract" => {
                    policy["contractDigest"] =
                        Digest::sha256_bytes(b"foreign Contract").to_string().into()
                }
                "source_snapshot" => {
                    policy["sourceSnapshotDigest"] =
                        Digest::sha256_bytes(b"foreign source snapshot")
                            .to_string()
                            .into()
                }
                "producer_runtime" => {
                    policy["producerRuntimeDigest"] =
                        Digest::sha256_bytes(b"foreign Runtime").to_string().into()
                }
                _ => unreachable!("test case is listed above"),
            }
        }
        if attack == "source_snapshot" {
            let foreign = summary["taskOutcomeProjectionPolicy"]["sourceSnapshotDigest"]
                .as_str()
                .expect("source snapshot")
                .to_owned();
            summary["checkpointRepositorySnapshotDigest"] = foreign.clone().into();
            summary["preflightRepositorySnapshotDigest"] = foreign.into();
        }
        let policy_digest = cockpit_protocol::digest_json(&summary["taskOutcomeProjectionPolicy"])
            .expect("policy digest");
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"]["projectionPolicyDigest"] =
            policy_digest.to_string().into();
        let summary_bytes = serde_json::to_vec_pretty(&summary).expect("serialize Summary");
        fs::write(&summary_path, &summary_bytes).expect("rebind Summary");

        let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
        let events = fs::read_to_string(&events_path).expect("events");
        let rebound_events = events
            .lines()
            .map(|line| {
                let mut event: serde_json::Value = serde_json::from_str(line).expect("event JSON");
                if event["eventType"] == "completed" {
                    event["projectionBinding"]["projectionPolicyDigest"] =
                        policy_digest.to_string().into();
                }
                serde_json::to_string(&event).expect("serialize event")
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(&events_path, &rebound_events).expect("rebind completion event");

        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
                .expect("manifest JSON");
        manifest["files"]["summaryDigest"] =
            Digest::sha256_bytes(&summary_bytes).to_string().into();
        manifest["files"]["eventsDigest"] = Digest::sha256_bytes(rebound_events.as_bytes())
            .to_string()
            .into();
        fs::write(
            &manifest_path,
            serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
        )
        .expect("recompute local manifest digests");

        let observed = outcome_v2(directory.path(), &work_item_id).expect("read archived Outcome");
        assert_ne!(
            observed.state,
            OutcomeState::Verified,
            "locally rebound {attack} policy must still fail against fixed Contract, source, Runtime, or supported versions"
        );
    }
}

#[test]
fn task_report_markdown_has_one_terminal_newline_in_active_and_archive() {
    let directory = repository();
    let work_item_id = "WI-136-REPORT-EOF";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");

    let active = fs::read_to_string(directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.task-report.md"
    )))
    .expect("active task report");
    assert!(active.ends_with('\n'));
    assert!(
        !active.ends_with("\n\n"),
        "active task report must not end with a blank line"
    );

    archive_work_item(directory.path(), work_item_id).expect("archive");
    let archived = fs::read_to_string(directory.path().join(format!(
        ".ai/work-items/archive/{work_item_id}.task-report.md"
    )))
    .expect("archived task report");
    assert!(archived.ends_with('\n'));
    assert!(
        !archived.ends_with("\n\n"),
        "archived task report must not end with a blank line"
    );
}

#[test]
fn malformed_or_foreign_event_stream_fails_archive_closed() {
    let directory = repository();
    ready(&directory, "WI-136-TAMPER");
    finish_work_item(directory.path(), "WI-136-TAMPER").expect("finish");
    let path = directory
        .path()
        .join(".ai/work-items/active/WI-136-TAMPER.events.jsonl");
    let mut line: serde_json::Value = serde_json::from_str(
        fs::read_to_string(&path)
            .expect("events")
            .lines()
            .next()
            .expect("event"),
    )
    .expect("event JSON");
    line["repositoryId"] = serde_json::Value::String("sha256:foreign".into());
    fs::write(&path, serde_json::to_vec(&line).expect("event JSON")).expect("tamper");
    assert!(archive_work_item(directory.path(), "WI-136-TAMPER").is_err());
}

#[test]
fn archived_report_tamper_is_red_and_not_reprojected_as_verified() {
    let directory = repository();
    ready(&directory, "WI-136-REPORT-TAMPER");
    finish_work_item(directory.path(), "WI-136-REPORT-TAMPER").expect("finish");
    archive_work_item(directory.path(), "WI-136-REPORT-TAMPER").expect("archive");
    let report_path = directory
        .path()
        .join(".ai/work-items/archive/WI-136-REPORT-TAMPER.task-report.json");
    let mut report: serde_json::Value =
        serde_json::from_slice(&fs::read(&report_path).expect("task report"))
            .expect("task report JSON");
    report["sections"]["warnings"] = serde_json::json!([
        {"text":"tampered", "evidenceRefs":[], "inference":true}
    ]);
    fs::write(
        &report_path,
        serde_json::to_vec_pretty(&report).expect("report JSON"),
    )
    .expect("tamper report");
    let outcome = outcome_v2(directory.path(), "WI-136-REPORT-TAMPER").expect("outcome");
    assert_eq!(outcome.state, cockpit_protocol::OutcomeState::Unknown);
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Red)
    );
    assert!(
        outcome
            .unknowns
            .iter()
            .any(|unknown| unknown == "outcome_report_invalid")
    );
}

#[test]
fn required_archived_outcome_absence_or_malformed_content_is_native_red() {
    for corruption in ["missing", "malformed"] {
        let directory = repository();
        let id = "WI-ARCHIVED-OUTCOME-REQUIRED";
        ready(&directory, id);
        finish_work_item(directory.path(), id).expect("finish");
        archive_work_item(directory.path(), id).expect("archive");
        let archive = directory.path().join(".ai/work-items/archive");
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(archive.join(format!("{id}.archive.json"))).unwrap())
                .unwrap();
        assert!(manifest["files"]["taskReportDigest"].is_string());
        let path = archive.join(format!("{id}.outcome.json"));
        if corruption == "missing" {
            fs::remove_file(&path).unwrap();
        } else {
            fs::write(&path, b"{").unwrap();
        }
        let outcome = outcome_v2(directory.path(), id).expect("native Outcome projection");
        assert_eq!(
            outcome.decision_state,
            Some(cockpit_core::DecisionState::Red),
            "{corruption}: {outcome:#?}"
        );
        assert_eq!(outcome.state, cockpit_protocol::OutcomeState::Unknown);
        assert!(outcome.unknowns.contains(&"outcome_report_invalid".into()));
    }
}

#[test]
fn invalid_usage_does_not_downgrade_a_corrupt_archived_report_from_native_red() {
    let directory = repository();
    let id = "WI-ARCHIVED-CORRUPTION-PRECEDENCE";
    ready(&directory, id);
    finish_work_item(directory.path(), id).expect("finish");
    archive_work_item(directory.path(), id).expect("archive");
    let archive = directory.path().join(".ai/work-items/archive");
    let report = archive.join(format!("{id}.task-report.json"));
    fs::write(&report, b"{").unwrap();
    let outcome = outcome_v2(directory.path(), id).expect("native Outcome projection");
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Red),
        "{outcome:#?}"
    );
    assert_eq!(outcome.state, cockpit_protocol::OutcomeState::Unknown);
    assert!(outcome.unknowns.contains(&"outcome_report_invalid".into()));
}

#[test]
fn archived_artifact_single_byte_tamper_is_rejected_without_rewriting_bytes() {
    let directory = repository();
    let work_item_id = "WI-136-SINGLE-BYTE-TAMPER";
    ready(&directory, work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let artifact_path = directory.path().join(format!(
        ".ai/work-items/archive/{work_item_id}.task-report.md"
    ));
    let original = fs::read(&artifact_path).expect("archived Markdown bytes");
    assert!(!original.is_empty(), "fixture report must contain bytes");
    let original_digest = Digest::sha256_bytes(&original);
    let mut tampered = original.clone();
    tampered[0] ^= 1;
    assert_eq!(
        original
            .iter()
            .zip(&tampered)
            .filter(|(left, right)| left != right)
            .count(),
        1,
        "fixture must change exactly one byte"
    );
    let tampered_digest = Digest::sha256_bytes(&tampered);
    assert_ne!(original_digest, tampered_digest);
    fs::write(&artifact_path, &tampered).expect("write exact one-byte mutation");

    let observed = outcome_v2(directory.path(), work_item_id).expect("read tampered archive");
    assert_eq!(observed.state, OutcomeState::Unknown);
    assert!(
        observed
            .unknowns
            .iter()
            .any(|unknown| unknown == "outcome_report_invalid"),
        "a single-byte artifact mutation with its declared digest unchanged must be rejected"
    );
    assert_eq!(
        fs::read(&artifact_path).expect("tampered bytes remain on disk"),
        tampered,
        "read-only projection must not rewrite or normalize the protected artifact"
    );
}

#[test]
fn fresh_archive_handoff_cannot_present_a_different_valid_same_wi_archive() {
    const ID: &str = "WI-ARCHIVE-HANDOFF-IDENTITY";
    const ARCHIVE: &str = ".ai/work-items/archive";
    let published = repository();
    let root = published.path();
    fixture_git(root, &["add", "-f", ".ai/cockpit.toml"]);
    fixture_git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "share the attached repository identity",
        ],
    );
    let replacement = tempfile::tempdir().expect("replacement scratch");
    let replacement_root = replacement.path().join("checkout");
    fixture_git(
        root,
        &["clone", "-q", ".", replacement_root.to_str().unwrap()],
    );
    fixture_git(&replacement_root, &["remote", "remove", "origin"]);
    cockpit_repository::attach(&replacement_root).expect("attach the equivalent checkout");
    let runtime = RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"synthetic-archive-handoff-runtime"),
    };
    let archive = |root: &Path, goal: &str| {
        start_work_item_with_options(
            root,
            ID,
            "exercise exact native archive handoff",
            goal,
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start fixture");
        let contract = root.join(format!(".ai/work-items/active/{ID}.contract.json"));
        preflight_work_item(root, &contract).expect("fixture preflight");
        checkpoint_work_item(root, ID).expect("fixture checkpoint");
        let run = cockpit_repository::run_repository_verification(
            root,
            &cockpit_repository::RepositoryVerificationRequest {
                node_id: "archive-handoff-local-fixture".into(),
                program: "true".into(),
                args: Vec::new(),
                scope: vec![".ai/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("execute disposable verification");
        cockpit_repository::record_verification_with_runtime(
            root,
            ID,
            &serde_json::to_value(run.receipt).unwrap(),
            &runtime,
            &run.final_snapshot,
        )
        .expect("record fixture verification");
        cockpit_repository::finish_work_item_with_runtime(root, ID, &runtime)
            .expect("complete fixture finish");
        cockpit_repository::archive_publication_with_caller(root, ID, &runtime, None)
            .expect("native fixture archive")
    };
    let a = archive(root, "first independent fixture publication");
    let b = archive(&replacement_root, "second independent fixture publication");
    assert_eq!(a.receipt().work_item_id, b.receipt().work_item_id);
    assert_eq!(a.receipt().state, "archived");
    assert_eq!(b.receipt().state, "archived");

    let deliver = |root: &Path| {
        cockpit_repository::prepare_archive_outcome_delivery(root, ID, &runtime, "en")
            .expect("current archived bytes are valid")
    };
    let original_delivery = a.prepare_outcome_delivery(root, "en").unwrap();
    let replacement_delivery = b.prepare_outcome_delivery(&replacement_root, "en").unwrap();
    assert_eq!(
        original_delivery.outcome.as_ref().unwrap().repository_id,
        replacement_delivery.outcome.as_ref().unwrap().repository_id
    );
    assert_ne!(
        original_delivery.archive_identity,
        replacement_delivery.archive_identity
    );

    let original_copy = root.join("original-fixture-archive");
    fs::rename(root.join(ARCHIVE), &original_copy).expect("retain original fixture bytes");
    fs::create_dir(root.join(ARCHIVE)).expect("repoint disposable observation path");
    for item in fs::read_dir(replacement_root.join(ARCHIVE)).unwrap() {
        let item = item.unwrap();
        assert!(item.file_type().unwrap().is_file());
        fs::copy(item.path(), root.join(ARCHIVE).join(item.file_name())).unwrap();
    }
    let evidence = format!(".ai/evidence/{ID}.verification.json");
    fs::rename(
        root.join(&evidence),
        original_copy.join("verification.json"),
    )
    .unwrap();
    fs::copy(replacement_root.join(&evidence), root.join(&evidence)).unwrap();
    assert_eq!(
        deliver(root).archive_identity,
        replacement_delivery.archive_identity
    );
    let failure = a.prepare_outcome_delivery(root, "en").unwrap_err();
    assert!(failure.to_string().contains("published archive changed"));
    assert_eq!(
        a.receipt().state,
        "archived",
        "publication A remains successful"
    );
    assert_eq!(
        Digest::sha256_bytes(&fs::read(original_copy.join(format!("{ID}.archive.json"))).unwrap()),
        original_delivery.archive_identity,
    );
}

#[test]
fn object_file_size_is_advisory_even_with_legacy_block_configuration() {
    let repo = repository();
    let root = repo.path();
    let id = "WI-FILE-SIZE-OUTCOME";
    let config = root.join(".ai/cockpit.toml");
    let unchanged = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{unchanged}\n[file_size]\nred_action = \"block\"\n[file_size.source]\nyellow_bytes = 5\nred_bytes = 10\n[file_size.documentation]\nyellow_bytes = 50\nred_bytes = 100\n")).unwrap();
    ready_with_source_scope(&repo, id);
    finish_work_item(root, id).unwrap();
    archive_work_item(root, id).unwrap();
    let archived = outcome_v2(root, id).unwrap();
    let finish = archived.task_outcome_report.as_ref().unwrap();
    let file_size = finish.file_size.as_deref().expect("completed advisory");
    assert_eq!((file_size.blocked, file_size.advisory_red), (0, 1));
    assert_eq!(file_size.findings[0].path, "source.rs");
    assert_eq!(finish.human_status_color, DecisionState::Green);
    let rendered = render_human_outcome_with_view(
        &outcome_render_input_from_outcome(root, archived.clone()),
        "en",
        OutcomeRenderView::Summary,
    );
    assert!(
        rendered.contains("source.rs") && rendered.contains("not blocked"),
        "{rendered}"
    );
    fs::write(config, unchanged).unwrap();
    let reread = outcome_v2(root, id).unwrap();
    assert_eq!(
        reread.task_outcome_report.unwrap().file_size,
        finish.file_size
    );
}
