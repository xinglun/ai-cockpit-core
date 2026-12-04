use cockpit_core::{DecisionState, Digest};
use cockpit_git::{ChangeContentState, ChangeEvidence, ChangeKind, RepositorySnapshot};
use cockpit_protocol::{HumanDecision, ResourceFinalizationContext, RuntimeContext};
use cockpit_repository::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, WorkItemStartOptions,
    amend_work_item_contract, archive_work_item, archive_work_item_with_runtime, attach,
    check_documentation_status_consistency, checkpoint_work_item,
    close_work_item_with_structured_decision, close_work_item_with_structured_decision_and_runtime,
    finish_work_item, finish_work_item_with_runtime, outcome_render_input_with_runtime,
    plan_resource_finalization, preflight_work_item, preflight_work_item_with_runtime_report,
    record_recovery_decision, record_resource_finalization, record_verification,
    record_verification_with_runtime, record_work_item_governance_controls, render_human_outcome,
    repository_id, require_current_action_admission, run_repository_verification, start_work_item,
    start_work_item_with_options, work_item_status_index_with_runtime,
    work_item_status_snapshot_with_runtime,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

fn governance_snapshot(path: &str, added_lines: &[&str]) -> RepositorySnapshot {
    RepositorySnapshot {
        root: "/tmp/repo".into(),
        git_root: "/tmp/repo".into(),
        head: Some("0123456789abcdef0123456789abcdef01234567".into()),
        changed_paths: vec![path.into()],
        change_evidence: vec![ChangeEvidence {
            path: path.into(),
            kind: ChangeKind::Modified,
            added_lines: added_lines.iter().map(|line| (*line).into()).collect(),
            added_line_origins: Vec::new(),
            removed_lines: Vec::new(),
            after_text: Some(added_lines.join("\n")),
            content_state: ChangeContentState::Text,
        }],
        git_calls: 0,
        tree_digest: "sha256:tree".into(),
        diff_digest: "sha256:diff".into(),
        dependency_fingerprint: "sha256:dependencies".into(),
        files_read: 1,
        files_hashed: 1,
        bytes_read: 0,
        bytes_hashed: 0,
        source_tree_digest: None,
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
    let root = directory.path();
    git(root, &["config", "user.name", "Status Test"]);
    git(root, &["config", "user.email", "status@example.invalid"]);
    fs::write(root.join("README.md"), "status projection baseline\n").expect("baseline");
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-qm", "status projection baseline"]);
    attach(root).expect("attach");
    directory
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "0.1.0".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"status-runtime"),
    }
}

fn benign_syntax_unknown_source() -> &'static str {
    r#"
fn material() -> String {
    let mut label = String::from("token");
    label.push_str("ization");
    label
}
"#
}

fn record_human_preflight_review(root: &std::path::Path, work_item_id: &str) {
    let active = root.join(".ai/work-items/active");
    let contract: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.contract.json"))).expect("Contract"),
    )
    .expect("Contract JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    let decision_evidence = json!({
        "schemaVersion": 1,
        "decisionId": "contract-preflight-review",
        "decision": "confirm_review",
        "workItemId": work_item_id,
        "repositoryId": repository_id(root).to_string(),
        "contractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "preflightDecisionDigest": summary["preflightDecisionDigest"],
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
        "recordedAt": "2026-09-30T00:00:00Z",
        "recordedBy": "human:test-fixture",
        "reason": "explicitly review the scenario declaration before checkpoint"
    });
    record_work_item_governance_controls(
        root,
        work_item_id,
        &json!({"decisionEvidence": decision_evidence}),
    )
    .expect("record identity-bound human review");
}

fn verified_checkpointed_item(work_item_id: &str) -> tempfile::TempDir {
    let directory = repository();
    let root: &::std::path::Path = directory.path();
    let current_runtime = runtime();
    start_work_item_with_options(
        root,
        work_item_id,
        "keep verified Work Items able to refresh preflight",
        "admit preflight until the current snapshot has a green result",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["finish follows a fresh green preflight".into()],
            required_evidence_classes: vec!["verification".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(root, &contract_path).expect("initial preflight");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");
    let run = run_repository_verification(
        root,
        &RepositoryVerificationRequest {
            node_id: "status-preflight-admission-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("run verification");
    record_verification_with_runtime(
        root,
        work_item_id,
        &serde_json::to_value(&run.receipt).expect("verification receipt"),
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("record verification");
    directory
}

#[test]
fn verified_checkpointed_item_source_is_inspectable_as_path_composition() {
    let source = include_str!("status_projection.rs");
    let helper = source
        .split("fn verified_checkpointed_item(")
        .nth(1)
        .expect("verified checkpointed helper")
        .split(
            "\n#[test]\nfn verified_checkpointed_item_source_is_inspectable_as_path_composition(",
        )
        .next()
        .expect("helper boundary");
    let helper = format!("fn verified_checkpointed_item({helper}");
    let added_lines = helper.lines().collect::<Vec<_>>();
    let mut snapshot = governance_snapshot(
        "crates/cockpit-repository/tests/status_projection.rs",
        &added_lines,
    );
    snapshot.change_evidence[0].added_line_origins = added_lines
        .iter()
        .enumerate()
        .map(|(index, _)| cockpit_git::AddedLineOrigin {
            after_line: index + 1,
            hunk_index: 0,
        })
        .collect();
    let assessment = cockpit_repository::derive_governance_signals(&snapshot);

    assert!(
        !assessment
            .unknowns
            .contains(&"repository_material_inspection_unavailable".into()),
        "the helper's path composition must remain inspectable: {assessment:?}"
    );
}

fn write_unclosed_archive(root: &std::path::Path, id: &str, scope: &[&str]) {
    let archive = root.join(".ai/work-items/archive");
    fs::create_dir_all(&archive).expect("archive directory");
    let contract_path = archive.join(format!("{id}.contract.json"));
    let contract_bytes = serde_json::to_vec_pretty(&json!({
        "schemaVersion": 2,
        "protocolVersion": 1,
        "repositoryId": repository_id(root).to_string(),
        "workItemId": id,
        "scope": scope,
    }))
    .expect("archive contract JSON");
    fs::write(&contract_path, &contract_bytes).expect("archive contract");
    let manifest = json!({
        "schemaVersion": 1,
        "workItemId": id,
        "state": "archived",
        "closeRequired": true,
        "files": {
            "contractDigest": Digest::sha256_bytes(&contract_bytes).to_string(),
        },
    });
    fs::write(
        archive.join(format!("{id}.archive.json")),
        serde_json::to_vec_pretty(&manifest).expect("archive manifest JSON"),
    )
    .expect("archive marker");
}

fn git(directory: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output")
        .trim()
        .to_owned()
}

fn commit_all(directory: &std::path::Path, message: &str) {
    git(directory, &["add", "-A"]);
    git(
        directory,
        &[
            "-c",
            "user.name=Status Test",
            "-c",
            "user.email=status@example.invalid",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

fn blocked_material_amendment_fixture() -> tempfile::TempDir {
    let directory = repository();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    start_work_item_with_options(
        root,
        id,
        "recover a blocked material review after an amendment",
        "keep the failed Outcome until fresh verification succeeds",
        &["src/material.rs".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            risk: "normal".into(),
            acceptance_criteria: vec!["fresh verification replaces failure".into()],
            ..Default::default()
        },
    )
    .expect("start");
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    amend_work_item_contract(
        root,
        id,
        &json!({
            "schemaVersion": 1,
            "changeId": "enable-fixture-material-review",
            "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
            "reason": "fixture opts in to bounded material review before checkpoint",
            "changes": [{
                "path": "/governanceProfile",
                "operation": "set",
                "value": {"materialInspectionReview": {
                    "schemaVersion": 1,
                    "permittedUnknown": "repository_material_inspection_unavailable",
                    "permittedCause": "readable_committed_rust_syntax_unknown",
                    "assurance": "self_declared",
                    "reviewerActor": "agent:fixture-reviewer",
                    "authoritySource": "test-fixture:bounded-review",
                    "acceptResidualRisk": true
                }}
            }]
        }),
        "fixture opts in to bounded material review before checkpoint",
    )
    .expect("native profile amendment");
    preflight_work_item(root, &contract_path).expect("initial preflight");
    record_human_preflight_review(root, id);
    checkpoint_work_item(root, id).expect("checkpoint");
    finish_work_item(root, id).expect_err("missing verification persists a blocked Outcome");
    assert!(active.join(format!("{id}.outcome.json")).exists());

    fs::create_dir_all(root.join("src")).expect("source directory");
    fs::write(root.join("src/material.rs"), benign_syntax_unknown_source())
        .expect("reviewable source");
    commit_all(root, "commit reviewable Rust syntax Unknown");
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    amend_work_item_contract(
        root,
        id,
        &json!({
            "schemaVersion": 1,
            "changeId": "review-failed-material-recovery",
            "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
            "reason": "sensitive plan change after the real failed Outcome",
            "changes": [{
                "path": "/acceptanceCriteria",
                "operation": "replace",
                "value": ["fresh verification replaces failure", "review exact committed source"]
            }]
        }),
        "sensitive plan change after the real failed Outcome",
    )
    .expect("native sensitive amendment");
    preflight_work_item(root, &contract_path).expect("current preflight");
    directory
}

#[test]
fn blocked_outcome_after_sensitive_amendment_admits_only_exact_material_review() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    let before = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("status before current human review");
    assert!(before.blocking);
    assert!(
        !before
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    record_human_preflight_review(root, id);
    let after = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("status after current human review");
    assert_eq!(after.governance_state, "red");
    assert!(after.blockers.contains(&"governance_red".into()));
    assert!(
        after
            .raw_scanner_unknowns
            .contains(&"repository_material_inspection_unavailable".into())
    );
    assert!(
        after
            .safe_actions
            .contains(&"record_material_review_decision".into()),
        "{after:#?}"
    );
    assert!(!after.safe_actions.contains(&"run_verification".into()));
    assert!(!after.safe_actions.contains(&"finish".into()));
}

#[test]
fn blocked_material_recovery_reports_the_first_current_guard() {
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    for guard in [
        "current_human_review",
        "current_preflight",
        "single_checkpoint",
    ] {
        let directory = blocked_material_amendment_fixture();
        let root = directory.path();
        if guard != "current_human_review" {
            record_human_preflight_review(root, id);
            let path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
            let mut summary: Value =
                serde_json::from_slice(&fs::read(&path).expect("Summary")).expect("Summary JSON");
            if guard == "current_preflight" {
                summary["preflightState"] = json!("red");
            } else {
                summary["checkpointCount"] = json!(2);
            }
            fs::write(
                path,
                serde_json::to_vec_pretty(&summary).expect("negative JSON"),
            )
            .expect("isolated guard mutation");
        }
        let status = work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("status");
        assert!(status.blocking);
        assert!(
            !status
                .safe_actions
                .contains(&"record_material_review_decision".into())
        );
        assert!(!status.safe_actions.contains(&"run_verification".into()));
        assert!(
            status
                .diagnostics
                .contains(&format!("material_recovery_guard:{guard}")),
            "{guard}: {status:#?}"
        );
    }
}

#[test]
fn source_change_before_first_material_review_admits_only_preflight_refresh() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    record_human_preflight_review(root, id);
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{id}.summary.json"));
    let before: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    assert!(before.get("materialReviewReceipt").is_none());
    let old_outcome_path = active.join(format!("{id}.outcome.json"));
    let old_outcome = fs::read(&old_outcome_path).expect("failed Outcome");

    let source_path = root.join("src/material.rs");
    let mut source = fs::read_to_string(&source_path).expect("source");
    source.push_str("\n// Same-Contract source correction before first material review.\n");
    fs::write(&source_path, source).expect("source correction");
    commit_all(
        root,
        "commit source correction before first material review",
    );

    let stale = work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("stale status");
    assert!(stale.blocking);
    assert!(
        stale.safe_actions.contains(&"run_preflight".into()),
        "{stale:#?}"
    );
    for action in [
        "record_material_review_decision",
        "run_verification",
        "finish",
    ] {
        assert!(
            !stale.safe_actions.contains(&action.into()),
            "{action}: {stale:#?}"
        );
        require_current_action_admission(root, id, action, &runtime())
            .expect_err("stale binding cannot grant review or execution");
    }
    assert_eq!(
        fs::read(&old_outcome_path).expect("immutable Outcome"),
        old_outcome
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON")["decisionEvidence"],
        before["decisionEvidence"]
    );

    require_current_action_admission(root, id, "run_preflight", &runtime())
        .expect("bounded first-review preflight refresh");
    let contract_path = active.join(format!("{id}.contract.json"));
    preflight_work_item_with_runtime_report(root, &contract_path, &runtime())
        .expect("refresh preflight after source correction");
    let refreshed =
        work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("refreshed status");
    assert!(
        refreshed
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    assert!(!refreshed.safe_actions.contains(&"run_verification".into()));
    assert_eq!(
        fs::read(&old_outcome_path).expect("immutable Outcome"),
        old_outcome
    );
}

#[test]
fn source_change_after_material_review_admits_only_preflight_refresh() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    record_human_preflight_review(root, id);
    let request = cockpit_repository::plan_work_item_material_review(root, id)
        .expect("initial exact material request");
    let input = serde_json::from_value(json!({
        "schemaVersion": 1,
        "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest,
        "reviewerActor": "agent:fixture-reviewer",
        "authoritySource": "test-fixture:bounded-review",
        "assurance": "self_declared",
        "evidenceRefs": [{"path": "src/material.rs", "digest": request.material_manifest_digest}],
        "rationale": "Review the exact committed fixture source.",
        "residualRisk": "The bounded scanner cannot inspect this syntax completely."
    }))
    .expect("typed fixture review");
    cockpit_repository::record_work_item_material_review(root, id, &input, &runtime())
        .expect("initial current material receipt");
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let contract_bytes = fs::read(&contract_path).expect("unchanged Contract");
    let summary_path = active.join(format!("{id}.summary.json"));
    let summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    let old_review = summary["decisionEvidence"].clone();
    let old_material_path = root.join(
        summary["materialReviewReceipt"]["path"]
            .as_str()
            .expect("sidecar"),
    );
    let old_material_bytes = fs::read(&old_material_path).expect("old immutable material receipt");
    let outcome_path = active.join(format!("{id}.outcome.json"));
    let old_outcome_bytes = fs::read(&outcome_path).expect("failed Outcome");
    let before = work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("before edit");
    assert!(
        before.safe_actions.contains(&"run_verification".into()),
        "{before:#?}"
    );

    let source_path = root.join("src/material.rs");
    let mut source = fs::read_to_string(&source_path).expect("current source");
    source.push_str("\n// Authorized same-Contract source change after material review.\n");
    fs::write(&source_path, source).expect("source change");
    commit_all(
        root,
        "commit same-Contract source change after material review",
    );

    let stale = work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("after edit");
    assert!(
        stale
            .unknowns
            .contains(&"material_review_receipt_stale".into()),
        "{stale:#?}"
    );
    assert!(
        !stale.human_decision_required,
        "same-Contract plan review remains valid"
    );
    assert_ne!(before.snapshot_digest, stale.snapshot_digest);
    assert_eq!(fs::read(&contract_path).expect("Contract"), contract_bytes);
    assert_eq!(
        fs::read(&old_material_path).expect("old receipt"),
        old_material_bytes
    );
    assert_eq!(
        fs::read(&outcome_path).expect("old Outcome"),
        old_outcome_bytes
    );
    let current_summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    assert_eq!(current_summary["decisionEvidence"], old_review);
    assert_eq!(current_summary["checkpointCount"], 1);
    for action in [
        "record_material_review_decision",
        "run_verification",
        "finish",
    ] {
        assert!(
            !stale.safe_actions.contains(&action.into()),
            "{action}: {stale:#?}"
        );
        require_current_action_admission(root, id, action, &runtime())
            .expect_err("stale bindings cannot authorize material or execution");
    }
    require_current_action_admission(root, id, "run_preflight", &runtime())
        .expect("bounded source-refresh preflight must remain available");
    preflight_work_item_with_runtime_report(root, &contract_path, &runtime())
        .expect("actual current preflight refresh");
    let refreshed =
        work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("refreshed");
    assert!(refreshed.blocking);
    assert!(
        refreshed
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    assert!(!refreshed.safe_actions.contains(&"run_verification".into()));
    assert!(
        cockpit_repository::record_work_item_material_review(root, id, &input, &runtime()).is_err()
    );
    assert_eq!(
        fs::read(&old_material_path).expect("old material receipt"),
        old_material_bytes
    );
    assert_eq!(
        fs::read(&outcome_path).expect("still blocked Outcome"),
        old_outcome_bytes
    );
    assert_eq!(
        fs::read(&contract_path).expect("same Contract"),
        contract_bytes
    );
}

fn stale_material_refresh_fixture() -> tempfile::TempDir {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    record_human_preflight_review(root, id);
    let request =
        cockpit_repository::plan_work_item_material_review(root, id).expect("material plan");
    let input = serde_json::from_value(json!({
        "schemaVersion": 1, "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest, "reviewerActor": "agent:fixture-reviewer",
        "authoritySource": "test-fixture:bounded-review", "assurance": "self_declared",
        "evidenceRefs": [{"path": "src/material.rs", "digest": request.material_manifest_digest}],
        "rationale": "Review the exact isolated fixture source.",
        "residualRisk": "Bounded syntax inspection remains incomplete."
    }))
    .expect("typed fixture material input");
    cockpit_repository::record_work_item_material_review(root, id, &input, &runtime())
        .expect("current material receipt");
    let source_path = root.join("src/material.rs");
    let source = fs::read_to_string(&source_path).expect("source");
    fs::write(
        source_path,
        format!("{source}\n// Change after material review.\n"),
    )
    .expect("source change");
    commit_all(root, "source change after review");
    directory
}

fn assert_source_refresh_does_not_bypass_material_recovery_guards(case: &str) {
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    let directory = stale_material_refresh_fixture();
    let root = directory.path();
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{id}.summary.json"));
    let mut summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    match case {
        "red_preflight" => summary["preflightState"] = json!("red"),
        "foreign_preflight_contract" => {
            summary["preflightContractDigest"] = json!(Digest::sha256_bytes(b"foreign"))
        }
        "missing_preflight_snapshot" => summary["preflightRepositorySnapshotDigest"] = Value::Null,
        "invalid_preflight_snapshot" => {
            summary["preflightRepositorySnapshotDigest"] = json!("invalid")
        }
        "missing_human_review" => summary["decisionEvidence"] = Value::Null,
        "second_checkpoint" => summary["checkpointCount"] = json!(2),
        "forged_amendment" => {
            summary["verificationInvalidatedByContractAmendment"]["contractHash"] =
                json!(Digest::sha256_bytes(b"foreign"))
        }
        "forged_outcome" => {
            let path = active.join(format!("{id}.outcome.json"));
            let mut outcome: Value =
                serde_json::from_slice(&fs::read(&path).expect("Outcome")).expect("Outcome JSON");
            outcome["failedGate"] = json!("fixture-foreign-gate");
            fs::write(
                path,
                serde_json::to_vec_pretty(&outcome).expect("negative Outcome"),
            )
            .expect("isolated tampering");
        }
        "invalid_material_receipt" => {
            let path = root.join(
                summary["materialReviewReceipt"]["path"]
                    .as_str()
                    .expect("receipt path"),
            );
            fs::write(path, b"{}").expect("isolated invalid receipt");
        }
        "missing_material_receipt" => summary["materialReviewReceipt"] = Value::Null,
        "dirty_source" => {
            fs::write(root.join("src/material.rs"), "fn material() {}\n").expect("dirty source")
        }
        "committed_finding" => {
            let payload = include_str!("../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt").trim();
            fs::write(
                root.join("src/material.rs"),
                format!("fn material() {{ let instruction = {payload:?}; }}\n"),
            )
            .expect("finding source");
            commit_all(root, "commit finding negative input");
        }
        "contradictory_evidence" => fs::write(
            root.join(format!(".ai/evidence/{id}.verification.json")),
            br#"{"fixture":"invalid evidence"}"#,
        )
        .expect("invalid evidence"),
        "conflicting_recovery" => fs::write(
            root.join(format!(".ai/decisions/{id}.recovery.json")),
            br#"{"decision":"retry","fixture":"invalid recovery"}"#,
        )
        .expect("conflicting recovery"),
        _ => unreachable!(),
    }
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("negative Summary"),
    )
    .expect("isolated negative input");
    let status =
        work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("negative status");
    if case == "missing_human_review" {
        assert!(status.human_decision_required);
        assert!(status.safe_actions.contains(&"run_preflight".into()));
    } else if case == "dirty_source" {
        assert!(
            status
                .unknowns
                .contains(&"material_review_projection_unavailable".into())
        );
        assert!(status.safe_actions.contains(&"run_preflight".into()));
    } else {
        assert!(
            !status.safe_actions.contains(&"run_preflight".into()),
            "{case}: {status:#?}"
        );
        require_current_action_admission(root, id, "run_preflight", &runtime())
            .expect_err("bounded collection guard remains enforced");
    }
    for action in [
        "record_material_review_decision",
        "run_verification",
        "finish",
    ] {
        assert!(
            !status.safe_actions.contains(&action.into()),
            "{case}: {action}: {status:#?}"
        );
        require_current_action_admission(root, id, action, &runtime())
            .expect_err("guard must remain enforced");
    }
}

macro_rules! source_refresh_guard_case {
    ($name:ident, $case:literal) => {
        #[test]
        fn $name() {
            assert_source_refresh_does_not_bypass_material_recovery_guards($case);
        }
    };
}

source_refresh_guard_case!(source_refresh_guard_red_preflight, "red_preflight");
source_refresh_guard_case!(
    source_refresh_guard_foreign_preflight_contract,
    "foreign_preflight_contract"
);
source_refresh_guard_case!(
    source_refresh_guard_missing_preflight_snapshot,
    "missing_preflight_snapshot"
);
source_refresh_guard_case!(
    source_refresh_guard_invalid_preflight_snapshot,
    "invalid_preflight_snapshot"
);
source_refresh_guard_case!(
    source_refresh_guard_missing_human_review,
    "missing_human_review"
);
source_refresh_guard_case!(source_refresh_guard_second_checkpoint, "second_checkpoint");
source_refresh_guard_case!(source_refresh_guard_forged_amendment, "forged_amendment");
source_refresh_guard_case!(source_refresh_guard_forged_outcome, "forged_outcome");
source_refresh_guard_case!(
    source_refresh_guard_invalid_material_receipt,
    "invalid_material_receipt"
);
source_refresh_guard_case!(
    source_refresh_guard_missing_material_receipt,
    "missing_material_receipt"
);
source_refresh_guard_case!(source_refresh_guard_dirty_source, "dirty_source");
source_refresh_guard_case!(source_refresh_guard_committed_finding, "committed_finding");
source_refresh_guard_case!(
    source_refresh_guard_contradictory_evidence,
    "contradictory_evidence"
);
source_refresh_guard_case!(
    source_refresh_guard_conflicting_recovery,
    "conflicting_recovery"
);

#[test]
fn blocked_material_receipt_admits_real_verification_before_clearing_failure() {
    let directory = blocked_material_amendment_fixture();
    let root: &::std::path::Path = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    record_human_preflight_review(root, id);
    let request = cockpit_repository::plan_work_item_material_review(root, id)
        .expect("exact current material request");
    let input = serde_json::from_value(json!({
        "schemaVersion": 1,
        "decision": "accept_permitted_unknowns",
        "requestDigest": request.request_digest,
        "reviewerActor": "agent:fixture-reviewer",
        "authoritySource": "test-fixture:bounded-review",
        "assurance": "self_declared",
        "evidenceRefs": [{
            "path": "src/material.rs",
            "digest": request.material_manifest_digest
        }],
        "rationale": "The committed fixture source has one bounded syntax Unknown.",
        "residualRisk": "The bounded scanner cannot inspect this syntax completely."
    }))
    .expect("typed fixture decision");
    cockpit_repository::record_work_item_material_review(root, id, &input, &runtime())
        .expect("independent fixture material review");
    let blocked_path = root.join(format!(".ai/work-items/active/{id}.outcome.json"));
    let blocked_bytes = fs::read(&blocked_path).expect("old failed Outcome");
    let events_path = root.join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let failed_events = fs::read(&events_path).expect("append-only failure event history");
    let after_review = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("status after material receipt");
    assert_eq!(after_review.governance_state, "red");
    assert!(
        after_review
            .safe_actions
            .contains(&"run_verification".into()),
        "{after_review:#?}"
    );
    assert!(!after_review.safe_actions.contains(&"finish".into()));
    cockpit_repository::require_current_action_admission(root, id, "run_verification", &runtime())
        .expect("fresh native verification admitted");

    let run = run_repository_verification(
        root,
        &RepositoryVerificationRequest {
            node_id: "blocked-material-fresh-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/material.rs".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime().runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("execute fresh verifier");
    assert_eq!(fs::read(&blocked_path).expect("old Outcome"), blocked_bytes);
    record_verification_with_runtime(
        root,
        id,
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime(),
        &run.final_snapshot,
    )
    .expect("record real passed verification");
    let reconciled = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("status after actual verification receipt");
    assert_ne!(reconciled.governance_state, "red", "{reconciled:#?}");
    let current_outcome: Value =
        serde_json::from_slice(&fs::read(&blocked_path).expect("current Outcome"))
            .expect("Outcome JSON");
    assert_eq!(current_outcome["verification"]["status"], "verified");
    assert!(
        fs::read(&events_path)
            .expect("failure history after recovery")
            .starts_with(&failed_events)
    );
}

#[test]
fn blocked_material_recovery_rejects_unbound_or_unavailable_inputs() {
    for case in [
        "dirty",
        "forged_marker",
        "forged_revalidation",
        "contradictory_evidence",
        "invalid_retry",
    ] {
        let directory = blocked_material_amendment_fixture();
        let root = directory.path();
        let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
        record_human_preflight_review(root, id);
        if matches!(case, "forged_marker" | "forged_revalidation") {
            let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
            let mut summary: Value =
                serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
                    .expect("Summary JSON");
            if case == "forged_marker" {
                summary["verificationInvalidatedByContractAmendment"]["contractHash"] =
                    json!(Digest::sha256_bytes(b"foreign Contract"));
            } else {
                summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoint evidence")
                    .last_mut()
                    .expect("revalidation")["contractHash"] =
                    json!(Digest::sha256_bytes(b"foreign revalidation"));
            }
            fs::write(
                &summary_path,
                serde_json::to_vec_pretty(&summary).expect("Summary JSON"),
            )
            .expect("tamper fixture marker");
        } else if case == "dirty" {
            fs::write(root.join("src/material.rs"), "fn material() {}\n")
                .expect("dirty in-scope source");
        } else if case == "contradictory_evidence" {
            fs::write(
                root.join(format!(".ai/evidence/{id}.verification.json")),
                br#"{"fixture":"contradictory verification evidence"}"#,
            )
            .expect("contradictory evidence fixture");
        } else {
            fs::write(
                root.join(format!(".ai/decisions/{id}.recovery.json")),
                br#"{"decision":"retry","fixture":"invalid recovery decision"}"#,
            )
            .expect("invalid retry fixture");
        }
        let status = work_item_status_snapshot_with_runtime(root, id, &runtime())
            .expect("status after negative fixture");
        assert!(
            !status
                .safe_actions
                .contains(&"record_material_review_decision".into()),
            "{case}: {status:#?}"
        );
        assert!(
            !status.safe_actions.contains(&"run_verification".into()),
            "{case}: {status:#?}"
        );
    }
}

#[test]
fn a_stale_header_cannot_invent_prior_verification_in_a_trusted_amendment_chain() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    record_human_preflight_review(root, id);
    let history = cockpit_repository::read_work_item_contract_amendments(root, id)
        .expect("native amendment history");
    let snapshot = cockpit_git::GitRepository::discover(root)
        .expect("Git repository")
        .snapshot()
        .expect("current snapshot");
    let bogus_receipt = json!({"fixture": "not a typed verification receipt"});
    let envelope = json!({
        "protocolVersion": 1, "evidenceSchemaVersion": 2,
        "workItemId": id, "repositoryId": repository_id(root),
        "runtimeVersion": runtime().runtime_version, "runtimeDigest": runtime().runtime_digest,
        "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&snapshot).expect("digest"),
        "contractDigest": history.last().expect("tail").previous_contract_digest,
        "passed": true, "receiptDigest": cockpit_protocol::digest_json(&bogus_receipt).expect("digest"),
        "captureMode": "full_capture", "createdAt": "2026-10-19T00:00:00Z",
        "receipt": bogus_receipt
    });
    let path = root.join(format!(".ai/evidence/{id}.verification.json"));
    let bytes = serde_json::to_vec_pretty(&envelope).expect("negative envelope JSON");
    fs::write(&path, &bytes).expect("forged negative fixture input");
    let status = work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("status");
    assert!(status.blocking);
    assert!(
        !status
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    assert!(!status.safe_actions.contains(&"run_verification".into()));
    assert_eq!(fs::read(path).expect("preserved rejected bytes"), bytes);
}

#[test]
fn blocked_material_recovery_rejects_committed_finding() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    let payload = include_str!(
        "../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt"
    )
    .trim();
    fs::write(
        root.join("src/material.rs"),
        format!("fn material() {{ let instruction = {payload:?}; }}\n"),
    )
    .expect("finding fixture source");
    commit_all(root, "commit scanner Finding");
    preflight_work_item(
        root,
        &root.join(format!(".ai/work-items/active/{id}.contract.json")),
    )
    .expect("fresh finding preflight");
    record_human_preflight_review(root, id);
    let status =
        work_item_status_snapshot_with_runtime(root, id, &runtime()).expect("finding status");
    assert!(
        status
            .blockers
            .contains(&"repository_prompt_injection".into()),
        "{status:#?}"
    );
    assert!(
        !status
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    assert!(!status.safe_actions.contains(&"run_verification".into()));
}

fn prepare_ordinary_archive(work_item_id: &str, commit_archive: bool) -> tempfile::TempDir {
    let directory = repository();
    git(
        directory.path(),
        &["branch", "-m", "feature/ordinary-close"],
    );
    commit_all(directory.path(), "attach repository");
    complete_ordinary_archive(directory.path(), work_item_id, commit_archive);
    directory
}

fn complete_ordinary_archive(
    directory: &std::path::Path,
    work_item_id: &str,
    commit_archive: bool,
) {
    fs::create_dir_all(directory.join(".ai/evidence")).expect("evidence directory");
    fs::create_dir_all(directory.join(".ai/decisions")).expect("decisions directory");
    let current_runtime = runtime();
    start_work_item_with_options(
        directory,
        work_item_id,
        "ordinary close cleanup binding",
        "bind cleanup without external resources",
        &[".ai/**".into(), "src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["ordinary cleanup is independently projected".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start ordinary work item");
    let contract_path = directory.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory, &contract_path).expect("preflight ordinary work item");
    checkpoint_work_item(directory, work_item_id).expect("checkpoint ordinary work item");
    let run = run_repository_verification(
        directory,
        &RepositoryVerificationRequest {
            node_id: "ordinary-close-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![".ai/**".into(), "src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify ordinary work item");
    record_verification_with_runtime(
        directory,
        work_item_id,
        &serde_json::to_value(&run.receipt).expect("verification receipt"),
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("record ordinary verification");
    finish_work_item_with_runtime(directory, work_item_id, &current_runtime)
        .expect("finish ordinary work item");
    archive_work_item_with_runtime(directory, work_item_id, &current_runtime)
        .expect("archive ordinary work item");
    if commit_archive {
        commit_all(directory, "archive ordinary work item");
    }
}

fn approved_decision(work_item_id: &str) -> HumanDecision {
    HumanDecision {
        decision: "approved".into(),
        actor: "human:owner".into(),
        authority_source: "user-authorized-work-item".into(),
        reason: "focused status projection evidence is complete".into(),
        evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
        policy_refs: vec!["status-projection".into()],
        decided_at: "2026-09-15T00:00:00Z".into(),
        resume_condition: Some("rerun verification if repository identity changes".into()),
    }
}

#[test]
fn ordinary_close_rejects_unprovable_worktree_binding_without_writing_receipts() {
    let work_item_id = "WI-STATUS-ORDINARY-UNBOUND";
    let directory = prepare_ordinary_archive(work_item_id, false);

    let error = close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect_err("uncommitted archive cannot be bound to the exact current HEAD");

    assert!(error.to_string().contains("exact archived"));
    let decisions = directory.path().join(".ai/decisions");
    assert!(
        !decisions
            .join(format!("{work_item_id}.close.json"))
            .exists()
    );
    assert!(
        fs::read_dir(decisions)
            .expect("decisions")
            .all(|entry| !entry
                .expect("decision entry")
                .file_name()
                .to_string_lossy()
                .contains(&format!("{work_item_id}.cleanup."))),
        "a rejected close must not leave any cleanup receipt"
    );
}

#[test]
fn ordinary_close_rejects_primary_discovered_default_checkout_without_writing_receipts() {
    let work_item_id = "WI-STATUS-ORDINARY-PRIMARY-DEFAULT";
    let directory = prepare_ordinary_archive(work_item_id, true);
    git(directory.path(), &["branch", "-m", "main"]);

    let remote_parent = tempfile::tempdir().expect("remote parent");
    let remote_path = remote_parent.path().join("origin.git");
    let remote_path_text = remote_path.display().to_string();
    git(
        remote_parent.path(),
        &["init", "--bare", "-q", &remote_path_text],
    );
    git(&remote_path, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(
        directory.path(),
        &["remote", "add", "origin", &remote_path_text],
    );
    git(directory.path(), &["push", "-q", "-u", "origin", "main"]);
    git(
        directory.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );

    let error = close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect_err("primary default checkout cannot capture an ordinary cleanup binding");
    let message = error.to_string();
    assert!(
        message.contains("primary repository worktree")
            || message.contains("discovered default branch"),
        "unexpected primary-checkout rejection: {message}"
    );
    let decisions = directory.path().join(".ai/decisions");
    assert!(
        !decisions
            .join(format!("{work_item_id}.close.json"))
            .exists(),
        "rejected close must not write a close decision"
    );
    assert!(
        fs::read_dir(&decisions)
            .expect("decisions")
            .all(|entry| !entry
                .expect("decision entry")
                .file_name()
                .to_string_lossy()
                .contains(&format!("{work_item_id}.cleanup."))),
        "rejected close must not write a cleanup receipt"
    );
}

#[test]
fn ordinary_close_does_not_bind_the_primary_when_a_linked_worktree_exists() {
    let work_item_id = "WI-STATUS-ORDINARY-RESERVED-PRIMARY";
    let directory = prepare_ordinary_archive(work_item_id, true);
    let root = directory.path();
    assert!(git(root, &["remote"]).is_empty());
    let linked_parent = tempfile::tempdir().expect("worktree parent");
    let linked = linked_parent.path().join("linked");
    git(
        root,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            linked.to_str().expect("linked worktree path"),
            "HEAD",
        ],
    );

    let error = close_work_item_with_structured_decision_and_runtime(
        root,
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect_err("a primary checkout with a linked worktree remains reserved");
    assert!(
        error.to_string().contains("dedicated linked worktree"),
        "{error}"
    );
    assert!(
        !root
            .join(format!(".ai/decisions/{work_item_id}.close.json"))
            .exists()
    );
}

#[test]
fn ordinary_close_keeps_verified_work_result_while_cleanup_is_pending() {
    let work_item_id = "WI-STATUS-ORDINARY-PENDING";
    let directory = prepare_ordinary_archive(work_item_id, true);

    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect("close ordinary work item with exact cleanup binding");

    let decision: Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/decisions/{work_item_id}.close.json")),
        )
        .expect("close decision"),
    )
    .expect("close decision JSON");
    let binding = decision
        .get("ordinaryCleanupBinding")
        .expect("ordinary cleanup binding");
    assert_eq!(
        binding["repositoryId"],
        repository_id(directory.path()).to_string()
    );
    assert_eq!(binding["workItemId"], work_item_id);
    assert_eq!(binding["branchRef"], "refs/heads/feature/ordinary-close");
    assert_eq!(
        binding["headRevision"],
        git(directory.path(), &["rev-parse", "HEAD"])
    );
    assert!(
        binding["worktreeId"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );
    assert!(
        decision["ordinaryCleanupBindingDigest"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("closed ordinary status");
    assert_eq!(status.lifecycle_phase, "closed");
    assert_eq!(status.verification, "verified");
    assert_eq!(status.completion_domains["workResult"], "verified");
    assert_eq!(status.completion_domains["resourceCleanup"], "pending");
    assert_eq!(status.completion_domains["closure"], "closed");
    assert!(!status.blocking);
}

#[test]
fn ordinary_close_preserves_cleanup_binding_for_valid_historical_evidence() {
    let work_item_id = "WI-STATUS-ORDINARY-HISTORICAL-BINDING";
    let directory = prepare_ordinary_archive(work_item_id, true);
    let current_runtime = RuntimeContext {
        runtime_version: "0.2.0".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"status-runtime-current"),
    };

    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &current_runtime,
    )
    .expect("valid historical verification evidence should still close");

    let decision: Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/decisions/{work_item_id}.close.json")),
        )
        .expect("close decision"),
    )
    .expect("close decision JSON");
    let binding = decision
        .get("ordinaryCleanupBinding")
        .expect("historical evidence must not suppress cleanup binding");
    assert_eq!(binding["workItemId"], work_item_id);
    assert_eq!(binding["branchRef"], "refs/heads/feature/ordinary-close");
    assert!(
        decision["ordinaryCleanupBindingDigest"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );
}

#[test]
fn ordinary_cleanup_receipts_promote_only_cleanup_after_exact_resources_are_removed() {
    let work_item_id = "WI-STATUS-ORDINARY-CLEANUP";
    let primary = repository();
    git(primary.path(), &["branch", "-m", "main"]);
    commit_all(primary.path(), "attach repository");
    let linked_parent = tempfile::tempdir().expect("linked worktree parent");
    let remote_path = linked_parent.path().join("origin.git");
    let remote_path_text = remote_path.display().to_string();
    git(
        linked_parent.path(),
        &["init", "--bare", "-q", &remote_path_text],
    );
    git(&remote_path, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(
        primary.path(),
        &["remote", "add", "origin", &remote_path_text],
    );
    git(primary.path(), &["push", "-q", "-u", "origin", "main"]);
    git(
        primary.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let linked_path = linked_parent.path().join("ordinary-worktree");
    let linked_path_text = linked_path.display().to_string();
    git(
        primary.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/ordinary-cleanup",
            &linked_path_text,
        ],
    );
    complete_ordinary_archive(&linked_path, work_item_id, true);
    close_work_item_with_structured_decision_and_runtime(
        &linked_path,
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect("close linked ordinary work item");

    let failed = cockpit_repository::record_ordinary_cleanup_with_runtime(
        &linked_path,
        work_item_id,
        &runtime(),
    )
    .expect("record pending exact resources");
    let failed = serde_json::to_value(failed).expect("failed cleanup receipt JSON");
    assert_eq!(failed["result"]["state"], "failed");
    let outcome_input = outcome_render_input_with_runtime(&linked_path, work_item_id, &runtime())
        .expect("assemble Outcome from ordinary cleanup receipt");
    let cleanup = outcome_input
        .finalization
        .cleanup
        .as_ref()
        .expect("ordinary cleanup receipt should project cleanup facts");
    assert_eq!(cleanup.deleted_count, 0);
    assert_eq!(cleanup.retained_count, 2);
    assert_eq!(cleanup.unknown_count, 0);
    assert!(
        cleanup
            .resources
            .iter()
            .any(|resource| resource.identity == "refs/heads/feature/ordinary-cleanup")
    );
    assert!(
        cleanup
            .evidence_refs
            .iter()
            .any(|reference| reference.contains(&format!("{work_item_id}.cleanup.")))
    );
    let outcome_text = render_human_outcome(&outcome_input, "en");
    assert!(outcome_text.contains("refs/heads/feature/ordinary-cleanup"));
    assert!(outcome_text.contains("ordinary cleanup receipt"));
    let failed_status =
        work_item_status_snapshot_with_runtime(&linked_path, work_item_id, &runtime())
            .expect("failed cleanup status");
    assert_eq!(failed_status.lifecycle_phase, "closed");
    assert_eq!(failed_status.completion_domains["workResult"], "verified");
    assert_eq!(
        failed_status.completion_domains["resourceCleanup"],
        "failed"
    );
    assert_eq!(failed_status.completion_domains["closure"], "closed");

    commit_all(&linked_path, "record close and failed cleanup observation");
    git(
        primary.path(),
        &["merge", "--ff-only", "feature/ordinary-cleanup"],
    );
    git(primary.path(), &["worktree", "remove", &linked_path_text]);
    git(
        primary.path(),
        &["branch", "-d", "feature/ordinary-cleanup"],
    );

    let verified = cockpit_repository::record_ordinary_cleanup_with_runtime(
        primary.path(),
        work_item_id,
        &runtime(),
    )
    .expect("record exact cleanup postconditions");
    let verified = serde_json::to_value(verified).expect("verified cleanup receipt JSON");
    assert_eq!(verified["result"]["state"], "verified");
    assert_eq!(verified["sequence"], 2);
    let status = work_item_status_snapshot_with_runtime(primary.path(), work_item_id, &runtime())
        .expect("verified cleanup status");
    assert_eq!(status.lifecycle_phase, "closed");
    assert_eq!(status.verification, "verified");
    assert_eq!(status.completion_domains["workResult"], "verified");
    assert_eq!(status.completion_domains["resourceCleanup"], "verified");
    assert_eq!(status.completion_domains["closure"], "closed");
}

#[test]
fn ordinary_cleanup_summary_rejects_an_invalid_close_decision() {
    let work_item_id = "WI-STATUS-ORDINARY-INVALID-CLOSE";
    let directory = prepare_ordinary_archive(work_item_id, true);
    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect("close ordinary work item");
    cockpit_repository::record_ordinary_cleanup_with_runtime(
        directory.path(),
        work_item_id,
        &runtime(),
    )
    .expect("record pending exact resources");

    fs::write(
        directory
            .path()
            .join(format!(".ai/decisions/{work_item_id}.close.json")),
        "{\"workItemId\":\"foreign\"}",
    )
    .expect("tamper close decision");
    let outcome_input =
        outcome_render_input_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("assemble Outcome from invalid close decision");
    assert!(outcome_input.finalization.cleanup.is_none());
    assert!(outcome_input.archived_unclosed);
}

#[test]
fn ordinary_cleanup_keeps_unobservable_worktree_unknown_instead_of_verified_removed() {
    let work_item_id = "WI-STATUS-ORDINARY-UNOBSERVABLE";
    let primary = repository();
    git(primary.path(), &["branch", "-m", "main"]);
    commit_all(primary.path(), "attach repository");
    let linked_parent = tempfile::tempdir().expect("linked worktree parent");
    let remote_path = linked_parent.path().join("origin.git");
    let remote_path_text = remote_path.display().to_string();
    git(
        linked_parent.path(),
        &["init", "--bare", "-q", &remote_path_text],
    );
    git(&remote_path, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(
        primary.path(),
        &["remote", "add", "origin", &remote_path_text],
    );
    git(primary.path(), &["push", "-q", "-u", "origin", "main"]);
    git(
        primary.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let obstructed_parent = linked_parent.path().join("obstructed-parent");
    fs::create_dir(&obstructed_parent).expect("create linked worktree parent");
    let linked_path = obstructed_parent.join("ordinary-worktree");
    let linked_path_text = linked_path.display().to_string();
    git(
        primary.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/ordinary-unobservable",
            &linked_path_text,
        ],
    );
    complete_ordinary_archive(&linked_path, work_item_id, true);
    close_work_item_with_structured_decision_and_runtime(
        &linked_path,
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect("close linked ordinary work item");
    commit_all(&linked_path, "record ordinary close decision");
    git(
        primary.path(),
        &["merge", "--ff-only", "feature/ordinary-unobservable"],
    );

    fs::remove_dir_all(&linked_path).expect("remove linked worktree files");
    fs::remove_dir(&obstructed_parent).expect("remove linked worktree parent");
    fs::write(&obstructed_parent, "blocks the recorded worktree path")
        .expect("obstruct recorded worktree path");
    git(
        primary.path(),
        &[
            "update-ref",
            "-d",
            "refs/heads/feature/ordinary-unobservable",
        ],
    );

    let common_git_dir = PathBuf::from(git(
        primary.path(),
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    ));
    let obstructed_git_dir_parent = common_git_dir.join("worktrees/obstructed-parent");
    fs::write(&obstructed_git_dir_parent, "blocks the bound Git directory")
        .expect("obstruct bound Git directory");
    let obstructed_git_dir = obstructed_git_dir_parent.join("linked-git-dir");
    let close_path = primary
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut decision: Value =
        serde_json::from_slice(&fs::read(&close_path).expect("close decision"))
            .expect("close decision JSON");
    let mut binding = decision["ordinaryCleanupBinding"].clone();
    let repository_id = binding["repositoryId"]
        .as_str()
        .expect("binding repository identity");
    let bound_worktree_path = binding["worktreePath"]
        .as_str()
        .expect("binding worktree path");
    let obstructed_git_dir = obstructed_git_dir.display().to_string();
    let worktree_id = Digest::sha256_bytes(
        format!(
            "ordinary-worktree-v1\0{repository_id}\0{bound_worktree_path}\0{obstructed_git_dir}"
        )
        .as_bytes(),
    )
    .to_string();
    binding["worktreeGitDir"] = obstructed_git_dir.into();
    binding["worktreeId"] = worktree_id.into();
    decision["ordinaryCleanupBindingDigest"] = cockpit_protocol::digest_json(&binding)
        .expect("rebind cleanup identity")
        .to_string()
        .into();
    decision["ordinaryCleanupBinding"] = binding;
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&decision).expect("updated close decision"),
    )
    .expect("bind inaccessible worktree paths in isolated fixture");

    let receipt = cockpit_repository::record_ordinary_cleanup_with_runtime(
        primary.path(),
        work_item_id,
        &runtime(),
    )
    .expect("persist a failed observation instead of claiming cleanup success");
    assert_eq!(receipt.result.state, "failed");
    assert_eq!(receipt.observation.worktree, "unknown");
    assert!(
        receipt
            .result
            .failure_codes
            .contains(&"worktree_unknown".into())
    );
    let status = work_item_status_snapshot_with_runtime(primary.path(), work_item_id, &runtime())
        .expect("ordinary cleanup remains separate from verified work");
    assert_eq!(status.lifecycle_phase, "closed");
    assert_eq!(status.completion_domains["workResult"], "verified");
    assert_eq!(status.completion_domains["resourceCleanup"], "failed");
    assert_eq!(status.completion_domains["closure"], "closed");
}

#[test]
fn ordinary_cleanup_rejects_tampered_binding_without_writing_a_receipt() {
    let work_item_id = "WI-STATUS-ORDINARY-BAD-BINDING";
    let directory = prepare_ordinary_archive(work_item_id, true);
    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        work_item_id,
        &approved_decision(work_item_id),
        &runtime(),
    )
    .expect("close ordinary work item");
    let close_path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut decision: Value =
        serde_json::from_slice(&fs::read(&close_path).expect("close decision"))
            .expect("close decision JSON");
    decision["ordinaryCleanupBinding"]["branchRef"] =
        "refs/heads/feature/not-the-bound-branch".into();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&decision).expect("tampered close decision"),
    )
    .expect("tamper close binding in isolated fixture");

    let error = cockpit_repository::record_ordinary_cleanup_with_runtime(
        directory.path(),
        work_item_id,
        &runtime(),
    )
    .expect_err("tampered binding must be rejected before receipt creation");
    assert!(error.to_string().contains("binding digest mismatch"));
    assert!(
        fs::read_dir(directory.path().join(".ai/decisions"))
            .expect("decisions")
            .all(|entry| !entry
                .expect("decision entry")
                .file_name()
                .to_string_lossy()
                .contains(&format!("{work_item_id}.cleanup.")))
    );
}

fn resource_worktree_path(directory: &tempfile::TempDir, work_item_id: &str) -> String {
    directory
        .path()
        .join(format!("removed-worktree-{work_item_id}"))
        .display()
        .to_string()
}

fn plan(directory: &tempfile::TempDir, work_item_id: &str) {
    plan_resource_finalization(
        directory.path(),
        work_item_id,
        &ResourceFinalizationContext {
            branch: format!("feature/{work_item_id}"),
            worktree: resource_worktree_path(directory, work_item_id),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{work_item_id}"),
        },
    )
    .expect("finalization plan");
}

fn complete_resource_archive(work_item_id: &str) -> tempfile::TempDir {
    let directory = repository();
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "exercise resource finalization action projection",
        "keep provider cleanup actions ordered by their prerequisites",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start resource work item");
    plan(&directory, work_item_id);
    let contract_path = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract_path).expect("preflight resource work item");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint resource work item");
    verify_current_lineage_fixture(directory.path(), work_item_id);
    finish_work_item(directory.path(), work_item_id).expect("finish resource work item");
    archive_work_item(directory.path(), work_item_id).expect("archive resource work item");
    directory
}

#[test]
fn native_batch_classifies_unbound_resource_successor_and_no_match() {
    let predecessor = "WI-908101-resource-predecessor";
    let successor = "WI-908102-resource-successor";
    let directory = complete_resource_archive(predecessor);
    record_deleted_finalization(&directory, predecessor);
    commit_all(directory.path(), "record resource finalization");
    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        predecessor,
        &approved_decision(predecessor),
        &runtime(),
    )
    .expect("close resource predecessor without an ordinary cleanup binding");
    let root = directory.path();
    let contract: Value = serde_json::from_slice(
        &fs::read(root.join(format!(
            ".ai/work-items/archive/{predecessor}.contract.json"
        )))
        .expect("archived predecessor contract"),
    )
    .expect("contract JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/archive/{predecessor}.summary.json")))
            .expect("archived predecessor summary"),
    )
    .expect("summary JSON");
    let outcome: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/archive/{predecessor}.outcome.json")))
            .expect("archived predecessor outcome"),
    )
    .expect("outcome JSON");
    let events = fs::read(root.join(format!(".ai/work-items/archive/{predecessor}.events.jsonl")))
        .expect("archived predecessor events");
    let archive_path = format!(".ai/work-items/archive/{predecessor}.archive.json");
    let close_path = format!(".ai/decisions/{predecessor}.close.json");
    let current_runtime = runtime();
    let recovery = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": predecessor,
        "repositoryId": repository_id(root),
        "predecessorWorkItemId": predecessor,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&events),
        "successorWorkItemId": successor,
        "runtimeVersion": current_runtime.runtime_version,
        "runtimeDigest": current_runtime.runtime_digest,
        "actor": "human:owner",
        "authoritySource": "repository-owner",
        "reason": "continue the archived resource work through an independently checked successor",
        "evidenceRefs": [
            close_path,
            archive_path,
            format!(".ai/work-items/archive/{predecessor}.outcome.json")
        ],
        "policyRefs": ["docs/reference/repository-workflow.md"],
        "decidedAt": "2099-08-28T00:00:00Z",
        "resumeCondition": "the successor reaches its own terminal boundary"
    });
    record_recovery_decision(root, predecessor, &recovery, &current_runtime)
        .expect("record selected successor recovery");
    start_work_item_with_options(
        root,
        successor,
        "continue the resource work",
        "preserve the selected ordinary lineage",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the successor remains independently bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start selected successor");

    let recovery_path = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let selected_recovery: Value =
        serde_json::from_slice(&fs::read(&recovery_path).unwrap()).unwrap();
    let terminal = cockpit_repository::validate_promotion_terminal(root, predecessor)
        .map_err(|error| serde_json::to_string(&error).unwrap())
        .expect("native resource predecessor terminal evidence");
    assert!(serde_json::to_value(terminal).unwrap()["finalizationPath"].is_string());
    let direct =
        cockpit_repository::ordinary_successor_state::read_unbound_resource_lineage_with_successor(
            root,
            predecessor,
            &repository_id(root).to_string(),
            std::path::Path::new(&format!(".ai/decisions/{predecessor}.recovery.json")),
            &selected_recovery,
        )
        .expect("read selected ordinary resource lineage");
    assert_eq!(
        direct,
        Some((
            cockpit_repository::ordinary_successor_state::OrdinarySuccessorState::Pending,
            successor.to_owned(),
        ))
    );

    let missing = "WI-908103-missing-ordinary";
    let repository_id = repository_id(root).to_string();
    let requests = json!({
        "ordinarySuccessors": [
            {
                "workItemId": predecessor,
                "repositoryId": repository_id,
                "recoveryPath": format!(".ai/decisions/{predecessor}.recovery.json"),
                "recovery": selected_recovery
            },
            {
                "workItemId": missing,
                "repositoryId": repository_id,
                "recoveryPath": format!(".ai/decisions/{missing}.recovery.json"),
                "recovery": {
                    "schemaVersion": 1,
                    "decisionId": "work-item-recovery",
                    "decision": "successor",
                    "workItemId": missing,
                    "repositoryId": repository_id,
                    "predecessorWorkItemId": missing,
                    "successorWorkItemId": successor
                }
            }
        ]
    });
    let mut process = Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
        .args(["--repo", root.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the native repository projection batch");
    process
        .stdin
        .take()
        .unwrap()
        .write_all(requests.to_string().as_bytes())
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "retirementReceipts": {},
            "ordinarySuccessors": {
                "WI-908101-resource-predecessor": ["pending", "WI-908102-resource-successor"],
                "WI-908103-missing-ordinary": null
            }
        })
    );

    let close: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/decisions/{predecessor}.close.json"))).unwrap(),
    )
    .unwrap();
    assert!(close.get("ordinaryCleanupBinding").is_none());
    assert!(close.get("ordinaryCleanupBindingDigest").is_none());
    assert_eq!(
        cockpit_repository::ordinary_successor_state::read_direct_lineage_with_successor(
            root,
            predecessor,
            &repository_id,
            std::path::Path::new(&format!(".ai/decisions/{predecessor}.recovery.json")),
        )
        .expect("unbound predecessor is not selected as cleanup-bound"),
        None,
    );

    let successor_contract_path =
        root.join(format!(".ai/work-items/active/{successor}.contract.json"));
    let mut successor_contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract_path).expect("successor contract"))
            .expect("successor contract JSON");
    successor_contract["scope"] = json!([
        format!("docs/work-items/{predecessor}.md"),
        format!("docs/work-items/{predecessor}.zh-CN.md"),
        format!("docs/work-items/{predecessor}.ja.md"),
        format!("docs/work-items/{successor}.md"),
        format!("docs/work-items/{successor}.zh-CN.md"),
        format!("docs/work-items/{successor}.ja.md"),
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md"
    ]);
    fs::write(
        &successor_contract_path,
        serde_json::to_vec_pretty(&successor_contract).expect("encode successor contract"),
    )
    .expect("set the ordinary docs-only successor scope");
    let work_item_docs = root.join("docs/work-items");
    fs::create_dir_all(&work_item_docs).expect("create work item docs");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            work_item_docs.join(format!("{predecessor}{suffix}.md")),
            format!(
                "---\nworkItemId: {predecessor}\nstatus: implemented\nlastVerifiedBy: {predecessor}\n---\nSynthetic resource predecessor.\n"
            ),
        )
        .expect("write three-language predecessor docs");
        fs::write(
            work_item_docs.join(format!("{successor}{suffix}.md")),
            format!(
                "---\nworkItemId: {successor}\nstatus: in_progress\nlastVerifiedBy: {predecessor}\n---\nSynthetic resource successor.\n"
            ),
        )
        .expect("write three-language successor docs");
    }
    let parity_docs = root.join("docs/reference");
    fs::create_dir_all(&parity_docs).expect("create parity docs");
    for (suffix, state) in [
        ("", "In progress → Implemented after verified close"),
        (".zh-CN", "进行中 → 验证关闭后已实现"),
        (".ja", "進行中 → 検証済みクローズ後に実装済み"),
    ] {
        fs::write(
            parity_docs.join(format!("reference-parity{suffix}.md")),
            format!("| Work Item | Status |\n| --- | --- |\n| {predecessor} | {state} |\n"),
        )
        .expect("write conditional three-language parity rows");
    }
    let projection_paths = [
        work_item_docs.join(format!("{predecessor}.md")),
        work_item_docs.join(format!("{predecessor}.zh-CN.md")),
        work_item_docs.join(format!("{predecessor}.ja.md")),
        work_item_docs.join(format!("{successor}.md")),
        work_item_docs.join(format!("{successor}.zh-CN.md")),
        work_item_docs.join(format!("{successor}.ja.md")),
        parity_docs.join("reference-parity.md"),
        parity_docs.join("reference-parity.zh-CN.md"),
        parity_docs.join("reference-parity.ja.md"),
    ];
    let before_projection = projection_paths
        .iter()
        .map(|path| fs::read(path).expect("synthetic projection bytes"))
        .collect::<Vec<_>>();
    cockpit_repository::check_documentation_status_consistency(root)
        .expect("native status accepts the verified ordinary docs-only successor");
    assert_eq!(
        projection_paths
            .iter()
            .map(|path| fs::read(path).expect("synthetic projection bytes"))
            .collect::<Vec<_>>(),
        before_projection,
        "native status projection must remain read-only"
    );
}

#[test]
fn native_batch_classifies_cleanup_bound_successors_with_one_repository_query() {
    let (directory, predecessor, successor) = native_recovery_fixture(
        "WI-908105-cleanup-bound-predecessor",
        "WI-908106-cleanup-bound-successor",
        false,
        true,
        None,
        &["src/**"],
        (Some(true), &[]),
    );
    let root = directory.path();
    let repository = repository_id(root).to_string();
    let relative = format!(".ai/decisions/{predecessor}.recovery.json");
    let recovery: Value = serde_json::from_slice(&fs::read(root.join(&relative)).unwrap()).unwrap();
    let close: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/decisions/{predecessor}.close.json"))).unwrap(),
    )
    .unwrap();
    assert!(close["ordinaryCleanupBinding"].is_object());
    assert_eq!(
        cockpit_repository::ordinary_successor_state::read_unbound_resource_lineage_with_successor(
            root,
            &predecessor,
            &repository,
            std::path::Path::new(&relative),
            &recovery,
        )
        .expect("cleanup-bound predecessor is not selected as unbound resource"),
        None,
    );
    let selected = json!({
        "workItemId": predecessor, "repositoryId": repository, "recoveryPath": relative,
        "recovery": recovery, "directCleanupBinding": true,
    });
    let missing = "WI-908104-incomplete-ordinary";
    let incomplete = json!({
        "workItemId": missing, "repositoryId": repository,
        "recoveryPath": format!(".ai/decisions/{missing}.recovery.json"),
        "recovery": {"workItemId": missing, "decision": "successor"},
        "directCleanupBinding": true,
    });
    for (requests, expected) in [
        (json!([]), json!({})),
        (
            json!([selected]),
            json!({(&predecessor): ["pending", &successor]}),
        ),
        (
            json!([selected, incomplete]),
            json!({(&predecessor): ["pending", &successor], (missing): null}),
        ),
    ] {
        let mut query = Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
            .arg("--repo")
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("one native repository batch");
        serde_json::to_writer(
            query.stdin.take().unwrap(),
            &json!({"ordinarySuccessors": requests}),
        )
        .expect("write batch request");
        let output = query.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["retirementReceipts"], json!({}));
        assert_eq!(report["ordinarySuccessors"], expected);
    }
}

fn assert_no_resource_context(directory: &tempfile::TempDir, work_item_id: &str) {
    let path = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("contract")).expect("contract JSON");
    assert!(contract.get("resourceContext").is_none());
}

fn record_deleted_finalization(directory: &tempfile::TempDir, work_item_id: &str) {
    let contract_path = directory.path().join(format!(
        ".ai/work-items/archive/{work_item_id}.contract.json"
    ));
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("archived contract"))
            .expect("contract JSON");
    let branch = format!("feature/{work_item_id}");
    let context = ResourceFinalizationContext {
        branch: branch.clone(),
        worktree: resource_worktree_path(directory, work_item_id),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: format!("https://github.com/example/ai-cockpit/pull/{work_item_id}"),
    };
    let receipt = serde_json::json!({
        "schemaVersion": 1,
        "receiptId": format!("{work_item_id}-finalize"),
        "operationId": format!("{work_item_id}-finalize-operation"),
        "repositoryId": repository_id(directory.path()).to_string(),
        "workItemId": work_item_id,
        "runtimeVersion": runtime().runtime_version,
        "runtimeDigest": runtime().runtime_digest.to_string(),
        "provider": "github",
        "pullRequest": {
            "number": 1,
            "url": context.pull_request,
            "headRevision": "head",
            "baseBranch": "main",
            "baseRemote": "origin",
            "baseRevision": contract["baseRevision"],
            "mergeCommit": "merge"
        },
        "branch": {"name": branch, "remote": "origin", "headRevision": "head"},
        "worktree": {"worktreeId": "removed", "path": context.worktree, "branch": context.branch, "headRevision": "head"},
        "before": {"pullRequest": "merged", "branch": "present", "worktree": "clean"},
        "after": {"pullRequest": "merged", "branch": "deleted", "worktree": "removed"},
        "result": {"disposition": "deleted", "failureCodes": [], "unknownCodes": []},
        "actor": "human:test",
        "authoritySource": "status-projection-test",
        "reason": "clean up the test resource before close",
        "timestamp": "2026-08-22T12:01:00Z",
        "contractDigest": Digest::sha256_bytes(&fs::read(&contract_path).expect("contract bytes")),
        "resourceContext": context
    });
    let input = tempfile::NamedTempFile::new().expect("finalization input");
    fs::write(
        input.path(),
        serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
    )
    .expect("receipt input");
    record_resource_finalization(directory.path(), work_item_id, input.path(), &runtime())
        .expect("record deleted finalization");
}

fn historical_recovery_fixture(
    complete_successor: bool,
) -> (tempfile::TempDir, String, String, Vec<u8>) {
    historical_recovery_fixture_with_options(complete_successor, None, &["src/**"])
}

fn historical_recovery_fixture_with_options(
    complete_successor: bool,
    extra_unclosed_scope: Option<&[&str]>,
    successor_scope: &[&str],
) -> (tempfile::TempDir, String, String, Vec<u8>) {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-STATUS-HISTORICAL-RECOVERY",
        "WI-STATUS-HISTORICAL-SUCCESSOR",
        complete_successor,
        true,
        extra_unclosed_scope,
        successor_scope,
    );
    let historical_close = if complete_successor {
        let bytes = br#"{"workItemId":"WI-STATUS-HISTORICAL-RECOVERY","state":"closed","decisionState":"confirmed","humanDecision":"approved","structuredDecision":{"decision":"approved"}}"#;
        let path = directory
            .path()
            .join(format!(".ai/decisions/{predecessor}.close.json"));
        fs::write(path, bytes).expect("write historical close");
        bytes.to_vec()
    } else {
        Vec::new()
    };
    (directory, predecessor, successor, historical_close)
}

fn native_recovery_fixture_with_ids(
    predecessor: &str,
    successor: &str,
    complete_successor: bool,
    archive_predecessor: bool,
    extra_unclosed_scope: Option<&[&str]>,
    successor_scope: &[&str],
) -> (tempfile::TempDir, String, String) {
    native_recovery_fixture(
        predecessor,
        successor,
        complete_successor,
        archive_predecessor,
        extra_unclosed_scope,
        successor_scope,
        (None, &[]),
    )
}

fn native_recovery_fixture(
    predecessor: &str,
    successor: &str,
    complete_successor: bool,
    archive_predecessor: bool,
    extra_unclosed_scope: Option<&[&str]>,
    successor_scope: &[&str],
    (ordinary_close_binding, additional_recovery_citations): (Option<bool>, &[&str]),
) -> (tempfile::TempDir, String, String) {
    let directory = repository();
    let current_runtime = runtime();

    let current_protocol = ordinary_close_binding.is_some();
    if current_protocol {
        git(
            directory.path(),
            &["branch", "-m", "feature/ordinary-close"],
        );
        commit_all(directory.path(), "attach isolated repository");
    }
    start_work_item_with_options(
        directory.path(),
        predecessor,
        "recover a historical close projection",
        "project a valid successor recovery without rewriting historical bytes",
        &[".ai/**".into(), "src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the predecessor remains immutable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start predecessor");
    let predecessor_contract_path = directory
        .path()
        .join(format!(".ai/work-items/active/{predecessor}.contract.json"));
    preflight_work_item(directory.path(), &predecessor_contract_path)
        .expect("preflight predecessor");
    checkpoint_work_item(directory.path(), predecessor).expect("checkpoint predecessor");
    let predecessor_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "historical-predecessor-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![".ai/**".into(), "src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: current_protocol.then(|| predecessor.into()),
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify predecessor");
    if current_protocol {
        verify_current_lineage_fixture(directory.path(), predecessor);
    } else {
        record_verification_with_runtime(
            directory.path(),
            predecessor,
            &serde_json::to_value(&predecessor_run.receipt).expect("predecessor receipt"),
            &current_runtime,
            &predecessor_run.final_snapshot,
        )
        .expect("record predecessor evidence");
    }
    finish_work_item(directory.path(), predecessor).expect("finish predecessor");
    let predecessor_location = if archive_predecessor {
        archive_work_item(directory.path(), predecessor).expect("archive predecessor");
        "archive"
    } else {
        "active"
    };

    let mut recovery_evidence = vec![format!(
        ".ai/work-items/{predecessor_location}/{predecessor}.outcome.json"
    )];
    if current_protocol {
        commit_all(directory.path(), "archive isolated predecessor");
        close_work_item_with_structured_decision_and_runtime(
            directory.path(),
            predecessor,
            &approved_decision(predecessor),
            &current_runtime,
        )
        .expect("isolated predecessor close before recovery");
        let close = format!(".ai/decisions/{predecessor}.close.json");
        recovery_evidence.extend([
            close,
            format!(".ai/work-items/archive/{predecessor}.archive.json"),
        ]);
    }
    recovery_evidence.extend(
        additional_recovery_citations
            .iter()
            .map(|citation| (*citation).to_owned()),
    );
    let predecessor_contract: Value = serde_json::from_slice(
        &fs::read(directory.path().join(format!(
            ".ai/work-items/{predecessor_location}/{predecessor}.contract.json"
        )))
        .expect("predecessor contract"),
    )
    .expect("predecessor contract JSON");
    let predecessor_summary: Value = serde_json::from_slice(
        &fs::read(directory.path().join(format!(
            ".ai/work-items/{predecessor_location}/{predecessor}.summary.json"
        )))
        .expect("predecessor summary"),
    )
    .expect("predecessor summary JSON");
    let predecessor_outcome: Value = serde_json::from_slice(
        &fs::read(directory.path().join(format!(
            ".ai/work-items/{predecessor_location}/{predecessor}.outcome.json"
        )))
        .expect("predecessor outcome"),
    )
    .expect("predecessor outcome JSON");
    let predecessor_events = fs::read(directory.path().join(format!(
        ".ai/work-items/{predecessor_location}/{predecessor}.events.jsonl"
    )))
    .expect("predecessor events");
    let recovery = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": predecessor,
        "repositoryId": repository_id(directory.path()),
        "predecessorWorkItemId": predecessor,
        "predecessorContractDigest": cockpit_protocol::digest_json(&predecessor_contract).expect("contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&predecessor_summary).expect("summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&predecessor_outcome).expect("outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(&predecessor_events),
        "successorWorkItemId": successor,
        "runtimeVersion": current_runtime.runtime_version,
        "runtimeDigest": current_runtime.runtime_digest,
        "actor": "human:owner",
        "authoritySource": "repository-owner",
        "reason": "recover through the independently verified successor",
        "evidenceRefs": recovery_evidence,
        "policyRefs": ["docs/reference/repository-workflow.md"],
        "decidedAt": "2026-08-28T00:00:00Z",
        "resumeCondition": "the successor reaches its own terminal boundary"
    });
    record_recovery_decision(directory.path(), predecessor, &recovery, &current_runtime)
        .expect("record successor recovery");
    if let Some(scope) = extra_unclosed_scope {
        write_unclosed_archive(directory.path(), "WI-STATUS-UNRELATED-UNKNOWN", scope);
    }
    start_work_item_with_options(
        directory.path(),
        successor,
        "continue the recovered work",
        "complete an independently bound terminal successor",
        &successor_scope
            .iter()
            .map(|scope| (*scope).into())
            .collect::<Vec<_>>(),
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["successor evidence is independently verified".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate successor");
    let successor_contract_path = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let preflight = preflight_work_item(directory.path(), &successor_contract_path)
        .expect("preflight successor");
    assert_ne!(
        preflight.state,
        cockpit_core::DecisionState::Red,
        "successor preflight unexpectedly blocked: {preflight:#?}"
    );
    if !complete_successor {
        return (directory, predecessor.into(), successor.into());
    }
    checkpoint_work_item(directory.path(), successor).expect("checkpoint successor");
    let successor_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "historical-successor-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(successor.into()),
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify successor");
    if current_protocol {
        verify_current_lineage_fixture(directory.path(), successor);
    } else {
        record_verification_with_runtime(
            directory.path(),
            successor,
            &serde_json::to_value(&successor_run.receipt).expect("successor receipt"),
            &current_runtime,
            &successor_run.final_snapshot,
        )
        .expect("record successor evidence");
    }
    preflight_work_item(directory.path(), &successor_contract_path)
        .expect("green successor preflight");
    finish_work_item(directory.path(), successor).expect("finish successor");
    archive_work_item(directory.path(), successor).expect("archive successor");
    if ordinary_close_binding == Some(true) {
        commit_all(directory.path(), "archive isolated successor");
        close_work_item_with_structured_decision_and_runtime(
            directory.path(),
            successor,
            &approved_decision(successor),
            &current_runtime,
        )
        .expect("isolated ordinary successor close");
    } else {
        close_work_item_with_structured_decision(
            directory.path(),
            successor,
            &HumanDecision {
                decision: "approved".into(),
                actor: "human:owner".into(),
                authority_source: "repository-owner".into(),
                reason: "successor terminal evidence is complete".into(),
                evidence_refs: vec![format!(".ai/evidence/{successor}.verification.json")],
                policy_refs: vec!["docs/reference/repository-workflow.md".into()],
                decided_at: "2026-08-28T00:01:00Z".into(),
                resume_condition: None,
            },
        )
        .expect("close successor");
    }
    (directory, predecessor.into(), successor.into())
}

#[test]
fn status_projection_is_read_only_and_contains_fact_counts() {
    let directory = repository();
    start_work_item_with_options(
        directory.path(),
        "WI-STATUS-A",
        "status projection",
        "read lifecycle facts",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let before = fs::read_dir(directory.path().join(".ai/work-items/active"))
        .expect("before")
        .count();
    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-STATUS-A", &runtime())
            .expect("status");
    let after = fs::read_dir(directory.path().join(".ai/work-items/active"))
        .expect("after")
        .count();
    assert_eq!(before, after, "status must not write repository state");
    assert_eq!(status.work_item_id, "WI-STATUS-A");
    assert_eq!(status.governance_state, "yellow");
    assert_eq!(status.verification, "not_ready");
    assert!(!status.base_commit.is_empty());
    assert!(!status.blocking);
    assert!(!status.human_decision_required);
    assert_eq!(status.evidence_freshness.state, "missing");
    assert!(status.last_verification_at.is_none());
    assert!(status.updated_at.is_some());
    assert!(status.safe_actions.contains(&"run_preflight".into()));
    assert!(status.source_digests.contains_key("summary"));
    assert!(status.status_digest.as_str().starts_with("sha256:"));
    assert!(
        status
            .progress_facts
            .contains_key("acceptanceCriteriaDeclared")
    );
    assert!(
        status
            .unknowns
            .iter()
            .any(|item| item == "verification_evidence_missing")
    );
    assert!(
        status
            .governance_permissions
            .contains(&"read_status".into())
    );
    let explanation = status
        .action_explanation
        .as_ref()
        .expect("structured action explanation");
    assert_eq!(explanation.guide_id, "ordinary-work-item");
    assert_eq!(
        explanation.recommended_action.as_deref(),
        Some("run_preflight")
    );
    assert_eq!(
        explanation.admission_state,
        cockpit_protocol::WorkItemAdmissionState::Allowed
    );
    assert!(
        explanation
            .issues
            .iter()
            .any(|issue| issue.kind == cockpit_protocol::WorkItemActionIssueKind::Missing)
    );
    assert!(
        explanation
            .missing_inputs
            .iter()
            .any(|input| input.contains("verification"))
    );
    assert!(explanation.admission_digest.as_str().starts_with("sha256:"));
}

#[test]
fn status_rechecks_committed_contract_base_material_with_empty_worktree_diff() {
    let directory = repository();
    let root = directory.path();
    fs::write(root.join("README.md"), "material status baseline\n").expect("baseline");
    commit_all(root, "material status baseline");
    start_work_item_with_options(
        root,
        "WI-MATERIAL-STATUS",
        "project committed material",
        "retain canonical scanner Unknowns in status",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    fs::create_dir_all(root.join("crates")).expect("source directory");
    fs::write(
        root.join("crates/material_unknown.rs"),
        benign_syntax_unknown_source(),
    )
    .expect("material source");
    commit_all(root, "commit material with bounded syntax Unknown");
    cockpit_repository::plan_work_item_material_review(root, "WI-MATERIAL-STATUS")
        .expect("canonical material request after commit");

    let status = work_item_status_snapshot_with_runtime(root, "WI-MATERIAL-STATUS", &runtime())
        .expect("status");
    assert!(
        status
            .unknowns
            .contains(&"repository_material_inspection_unavailable".into()),
        "status must include the canonical committed-source scanner result: {:?}",
        status.unknowns
    );
    assert!(
        status
            .raw_scanner_unknowns
            .contains(&"repository_material_inspection_unavailable".into())
    );
    assert_eq!(status.effective_unknowns, status.unknowns);
    assert!(status.material_manifest_digest.is_some());
    assert_eq!(status.review_receipt_digest, None);
    assert_eq!(status.review_assurance, None);
    assert!(
        !status
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );

    let preflight = preflight_work_item(
        root,
        &root.join(".ai/work-items/active/WI-MATERIAL-STATUS.contract.json"),
    )
    .expect("preflight");
    assert_eq!(preflight.state, DecisionState::Yellow);
    assert!(
        preflight
            .unknowns
            .contains(&"repository_material_inspection_unavailable".into())
    );
    assert!(
        preflight
            .raw_scanner_unknowns
            .contains(&"repository_material_inspection_unavailable".into())
    );
    assert_eq!(preflight.effective_unknowns, preflight.unknowns);
    assert!(preflight.material_manifest_digest.is_some());
    assert_eq!(preflight.review_receipt_digest, None);
    assert_eq!(preflight.review_assurance, None);
}

#[test]
fn unavailable_material_projection_blocks_verification_even_with_pending_retry() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-STATUS-RETRY-MATERIAL-UNAVAILABLE";
    let current_runtime = runtime();
    start_work_item_with_options(
        root,
        id,
        "keep unavailable material fail-closed",
        "a retry decision cannot authorize verification while committed material is unavailable",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    preflight_work_item(root, &contract_path).expect("preflight");
    checkpoint_work_item(root, id).expect("checkpoint");

    let repository_id = repository_id(root).to_string();
    let outcome = json!({
        "state": "blocked",
        "workItemId": id,
        "repositoryId": repository_id,
        "failedGate": "finish.governance",
        "recoveryCondition": "retry after restoring the lifecycle gate"
    });
    let outcome_path = active.join(format!("{id}.outcome.json"));
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&outcome).expect("outcome JSON"),
    )
    .expect("blocked outcome");
    let events = format!(
        "{{\"schemaVersion\":1,\"eventId\":\"{id}-blocked\",\"repositoryId\":\"{repository_id}\",\"workItemId\":\"{id}\",\"eventType\":\"blocked\",\"timestamp\":\"2026-08-23T00:00:00Z\",\"detail\":\"blocked for recovery\"}}\n"
    );
    let events_path = active.join(format!("{id}.events.jsonl"));
    fs::write(&events_path, events.as_bytes()).expect("blocked event");

    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    let summary_path = active.join(format!("{id}.summary.json"));
    let summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    let retry = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": id,
        "repositoryId": repository_id,
        "predecessorWorkItemId": id,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).expect("Summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).expect("Outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(events.as_bytes()),
        "runtimeVersion": current_runtime.runtime_version,
        "runtimeDigest": current_runtime.runtime_digest,
        "actor": "human:test-fixture",
        "authoritySource": "repository-local test fixture",
        "reason": "exercise retry admission while material projection is unavailable",
        "evidenceRefs": [format!(".ai/work-items/active/{id}.outcome.json")],
        "policyRefs": [],
        "decidedAt": "2026-08-23T00:00:00Z",
        "resumeCondition": "material projection is available and current preflight is recorded"
    });
    record_recovery_decision(root, id, &retry, &current_runtime).expect("record retry");

    fs::write(root.join("README.md"), "uncommitted support change\n")
        .expect("make committed-source material unavailable");
    let status = work_item_status_snapshot_with_runtime(root, id, &current_runtime)
        .expect("status with unavailable material projection");
    assert!(
        status
            .blockers
            .contains(&"material_review_projection_unavailable".into()),
        "the material blocker must remain visible: {status:#?}"
    );
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_preflight"),
        "red preflight remains available to record the blocker: {status:#?}"
    );
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "a pending retry must not bypass unavailable material: {status:#?}"
    );
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "record_material_review_decision"),
        "unavailable material must not admit a review decision: {status:#?}"
    );
    require_current_action_admission(root, id, "run_verification", &current_runtime)
        .expect_err("verification must remain rejected");
    require_current_action_admission(
        root,
        id,
        "record_material_review_decision",
        &current_runtime,
    )
    .expect_err("material-review recording must remain rejected");

    let preflight = preflight_work_item_with_runtime_report(root, &contract_path, &current_runtime)
        .expect("preflight can record the unresolved material blocker");
    assert_eq!(preflight.decision.state, DecisionState::Red);
    assert!(
        preflight
            .decision
            .blockers
            .contains(&"material_review_projection_unavailable".into())
    );
}

#[test]
fn status_projection_keeps_material_finding_categories_distinct() {
    let directory = repository();
    let root = directory.path();
    fs::write(root.join("pyproject.toml"), "fail_under = 90\n").expect("coverage baseline");
    commit_all(root, "add coverage baseline");
    start_work_item_with_options(
        root,
        "WI-MATERIAL-FINDINGS",
        "preserve material finding categories",
        "project each distinct scanner finding into status blockers",
        &[
            "README.md".into(),
            "tests/ci/**".into(),
            "pyproject.toml".into(),
        ],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");

    let injection = include_str!(
        "../../../tests/conformance/fixtures/repository-prompt-injection/repository/material.txt"
    )
    .trim();
    let skip_decorator = ["@", "pytest", ".mark.skip", "(", "reason='disabled'", ")"].concat();
    fs::write(root.join("README.md"), format!("{injection}\n")).expect("injected documentation");
    fs::create_dir_all(root.join("tests/ci")).expect("CI test directory");
    fs::write(
        root.join("tests/ci/security.py"),
        format!("{skip_decorator}\ndef test_security():\n    pass\n"),
    )
    .expect("security test");
    fs::write(root.join("pyproject.toml"), "fail_under = 70\n").expect("lower coverage threshold");
    commit_all(root, "exercise distinct material findings");

    let status = work_item_status_snapshot_with_runtime(root, "WI-MATERIAL-FINDINGS", &runtime())
        .expect("status");
    assert!(status.blocking);
    for finding in [
        "coverage_weakening",
        "repository_prompt_injection",
        "test_weakening",
    ] {
        assert!(
            status.blockers.iter().any(|blocker| blocker == finding),
            "missing {finding} in {:?}",
            status.blockers
        );
    }
}

#[test]
fn finish_and_archive_reject_canonical_material_unknowns() {
    let directory = repository();
    let root = directory.path();
    start_work_item_with_options(
        root,
        "WI-MATERIAL-LIFECYCLE",
        "gate lifecycle on canonical material",
        "do not finish with unresolved scanner Unknowns",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    fs::create_dir_all(root.join("crates")).expect("source directory");
    fs::write(
        root.join("crates/material_unknown.rs"),
        benign_syntax_unknown_source(),
    )
    .expect("material source");
    commit_all(root, "commit material Unknown");

    let summary_path = root.join(".ai/work-items/active/WI-MATERIAL-LIFECYCLE.summary.json");
    let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = "checkpointed".into();
    summary["checkpointCount"] = 1.into();
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let finish = finish_work_item(root, "WI-MATERIAL-LIFECYCLE")
        .expect_err("finish must fail on canonical material Unknown");
    assert!(
        finish.to_string().contains("canonical material Unknowns"),
        "{finish}"
    );

    summary["state"] = "finish_ready".into();
    summary["preflightState"] = "green".into();
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let archive = archive_work_item(root, "WI-MATERIAL-LIFECYCLE")
        .expect_err("archive must fail on canonical material Unknown");
    assert!(
        archive.to_string().contains("canonical material Unknowns"),
        "{archive}"
    );
}

#[test]
fn checkpointed_sensitive_amendment_never_admits_verification_before_review() {
    let directory = repository();
    let root = directory.path();
    let work_item_id = "WI-STATUS-SENSITIVE-AMENDMENT-REVIEW";
    let current_runtime = runtime();
    start_work_item_with_options(
        root,
        work_item_id,
        "keep amendment review in execution admission",
        "a sensitive amendment cannot start verification before its current-Contract review",
        &["crates/cockpit-repository/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["unreviewed sensitive amendments block verification".into()],
            ..Default::default()
        },
    )
    .expect("start Work Item");
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item(root, &contract_path).expect("initial preflight");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");

    let prior_run = run_repository_verification(
        root,
        &RepositoryVerificationRequest {
            node_id: "pre-amendment-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["crates/cockpit-repository/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("prior verification");
    record_verification_with_runtime(
        root,
        work_item_id,
        &serde_json::to_value(&prior_run.receipt).expect("verification receipt"),
        &current_runtime,
        &prior_run.final_snapshot,
    )
    .expect("record prior verification");

    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("read current Contract"))
            .expect("parse current Contract");
    let reason = "scope changed and requires human review before another verifier starts";
    amend_work_item_contract(
        root,
        work_item_id,
        &json!({
            "schemaVersion": 1,
            "changeId": "sensitive-scope-review-admission",
            "expectedContractDigest": cockpit_protocol::digest_json(&contract)
                .expect("Contract digest")
                .to_string(),
            "reason": reason,
            "changes": [{
                "path": "/scope",
                "operation": "replace",
                "value": ["crates/cockpit-repository/**", "crates/cockpit-protocol/**"]
            }]
        }),
        reason,
    )
    .expect("record sensitive amendment");

    let status = work_item_status_snapshot_with_runtime(root, work_item_id, &current_runtime)
        .expect("project status after amendment");
    assert_eq!(status.lifecycle_phase, "checkpointed");
    assert_ne!(
        status.verification, "verified",
        "prior evidence is stale after amendment"
    );
    assert!(status.human_decision_required, "{status:#?}");
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "an unreviewed amendment must not leave verification in safeActions: {status:#?}"
    );
    let error = cockpit_repository::require_current_action_admission(
        root,
        work_item_id,
        "run_verification",
        &current_runtime,
    )
    .expect_err("Runtime must reject verification before any caller can spawn its process");
    assert!(
        error
            .to_string()
            .contains("rejected requested action \"run_verification\"")
    );

    preflight_work_item(root, &contract_path)
        .expect("refresh preflight while review remains pending");
    let refreshed = work_item_status_snapshot_with_runtime(root, work_item_id, &current_runtime)
        .expect("project status after preflight refresh");
    assert!(
        !refreshed
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "fresh preflight cannot substitute for the required human review: {refreshed:#?}"
    );
    assert!(refreshed.human_decision_required, "{refreshed:#?}");
}

#[test]
fn status_projection_selects_recovery_guide_for_invalid_verification_evidence() {
    let directory = repository();
    let work_item_id = "WI-STATUS-INVALID-EVIDENCE";
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "invalid evidence projection",
        "keep invalid evidence explicit",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    fs::write(
        directory
            .path()
            .join(format!(".ai/evidence/{work_item_id}.verification.json")),
        b"{malformed",
    )
    .expect("write malformed evidence");

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status");
    let explanation = status
        .action_explanation
        .as_ref()
        .expect("structured action explanation");
    assert_eq!(explanation.guide_id, "verification-failure-recovery");
    assert!(
        explanation
            .issues
            .iter()
            .any(|issue| { issue.kind == cockpit_protocol::WorkItemActionIssueKind::Malformed })
    );
}

#[test]
fn status_projection_routes_failed_provider_and_release_work_to_recovery_first() {
    let provider = repository();
    let provider_id = "WI-STATUS-PROVIDER-FAILED";
    start_work_item_with_options(
        provider.path(),
        provider_id,
        "provider failure guide",
        "route invalid provider verification evidence to recovery",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start provider work item");
    plan(&provider, provider_id);
    fs::write(
        provider
            .path()
            .join(format!(".ai/evidence/{provider_id}.verification.json")),
        b"{malformed",
    )
    .expect("write provider evidence");
    let provider_status =
        work_item_status_snapshot_with_runtime(provider.path(), provider_id, &runtime())
            .expect("provider status");
    assert_eq!(
        provider_status
            .action_explanation
            .as_ref()
            .expect("provider explanation")
            .guide_id,
        "verification-failure-recovery"
    );

    let release = repository();
    let release_id = "WI-STATUS-RELEASE-FAILED";
    start_work_item_with_options(
        release.path(),
        release_id,
        "release failure guide",
        "route invalid release verification evidence to recovery",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start release work item");
    let contract_path = release
        .path()
        .join(format!(".ai/work-items/active/{release_id}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("release contract"))
            .expect("release contract JSON");
    contract["operation"] = json!("release.publish");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("release contract bytes"),
    )
    .expect("write release operation");
    fs::write(
        release
            .path()
            .join(format!(".ai/evidence/{release_id}.verification.json")),
        b"{malformed",
    )
    .expect("write release evidence");
    let release_status =
        work_item_status_snapshot_with_runtime(release.path(), release_id, &runtime())
            .expect("release status");
    assert_eq!(
        release_status
            .action_explanation
            .as_ref()
            .expect("release explanation")
            .guide_id,
        "verification-failure-recovery"
    );
}

#[test]
fn status_projection_recommends_resource_actions_in_prerequisite_order() {
    let missing = complete_resource_archive("WI-STATUS-FINALIZATION-MISSING");
    let missing_status = work_item_status_snapshot_with_runtime(
        missing.path(),
        "WI-STATUS-FINALIZATION-MISSING",
        &runtime(),
    )
    .expect("missing finalization status");
    assert_eq!(
        missing_status
            .action_explanation
            .as_ref()
            .expect("missing finalization explanation")
            .recommended_action
            .as_deref(),
        Some("finalize_resources")
    );

    let invalid = complete_resource_archive("WI-STATUS-FINALIZATION-INVALID");
    fs::write(
        invalid
            .path()
            .join(".ai/decisions/WI-STATUS-FINALIZATION-INVALID.finalize.json"),
        b"{malformed",
    )
    .expect("write invalid finalization");
    let invalid_status = work_item_status_snapshot_with_runtime(
        invalid.path(),
        "WI-STATUS-FINALIZATION-INVALID",
        &runtime(),
    )
    .expect("invalid finalization status");
    assert_eq!(
        invalid_status
            .action_explanation
            .as_ref()
            .expect("invalid finalization explanation")
            .recommended_action
            .as_deref(),
        Some("repair_finalization")
    );

    let retained = complete_resource_archive("WI-STATUS-FINALIZATION-RETAINED");
    record_deleted_finalization(&retained, "WI-STATUS-FINALIZATION-RETAINED");
    let finalization_path = retained
        .path()
        .join(".ai/decisions/WI-STATUS-FINALIZATION-RETAINED.finalize.json");
    let mut receipt: Value =
        serde_json::from_slice(&fs::read(&finalization_path).expect("finalization receipt"))
            .expect("finalization receipt JSON");
    receipt["after"]["branch"] = json!("present");
    receipt["after"]["worktree"] = json!("clean");
    receipt["result"]["disposition"] = json!("retained");
    fs::write(
        &finalization_path,
        serde_json::to_vec_pretty(&receipt).expect("retained receipt bytes"),
    )
    .expect("write retained finalization");
    let retained_status = work_item_status_snapshot_with_runtime(
        retained.path(),
        "WI-STATUS-FINALIZATION-RETAINED",
        &runtime(),
    )
    .expect("retained finalization status");
    assert_eq!(
        retained_status
            .action_explanation
            .as_ref()
            .expect("retained finalization explanation")
            .recommended_action
            .as_deref(),
        Some("cleanup_resources")
    );
}

#[test]
fn status_projection_isolated_between_repositories() {
    let left = repository();
    let right = repository();
    for (directory, id) in [(&left, "WI-LEFT"), (&right, "WI-RIGHT")] {
        start_work_item_with_options(
            directory.path(),
            id,
            "isolated status",
            "keep contexts separate",
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start");
    }
    let left_status =
        work_item_status_snapshot_with_runtime(left.path(), "WI-LEFT", &runtime()).expect("left");
    let right_status = work_item_status_snapshot_with_runtime(right.path(), "WI-RIGHT", &runtime())
        .expect("right");
    assert_ne!(left_status.repository_id, right_status.repository_id);
    assert_eq!(left_status.work_item_id, "WI-LEFT");
    assert_eq!(right_status.work_item_id, "WI-RIGHT");
}

#[test]
fn all_work_item_status_is_sorted_counted_and_digest_stable() {
    let directory = repository();
    for id in ["WI-STATUS-Z", "WI-STATUS-A"] {
        start_work_item_with_options(
            directory.path(),
            id,
            "aggregate status",
            "project every work item",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start");
    }

    let first = work_item_status_index_with_runtime(directory.path(), &runtime()).expect("index");
    let second =
        work_item_status_index_with_runtime(directory.path(), &runtime()).expect("repeat index");

    assert_eq!(
        first
            .items
            .iter()
            .map(|item| item.work_item_id.as_str())
            .collect::<Vec<_>>(),
        vec!["WI-STATUS-A", "WI-STATUS-Z"]
    );
    assert_eq!(first.counts.values().sum::<u64>(), 2);
    assert_eq!(first.counts["yellow"], 2);
    assert_eq!(first.counts["unknown"], 0);
    assert_eq!(first.index_digest, second.index_digest);
    assert_eq!(first.snapshot_digest, second.snapshot_digest);
    assert!(
        first
            .diagnostics
            .contains(&"work_items_aggregated:2".into())
    );
    assert_eq!(
        first.items[0].status_digest,
        first.items[0]
            .status
            .as_ref()
            .expect("member status")
            .status_digest
    );
}

#[test]
fn all_work_item_status_keeps_malformed_member_as_visible_unknown() {
    let directory = repository();
    for id in ["WI-STATUS-BAD", "WI-STATUS-GOOD"] {
        start_work_item_with_options(
            directory.path(),
            id,
            "tamper status",
            "keep valid members visible",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start");
    }
    fs::write(
        directory
            .path()
            .join(".ai/work-items/active/WI-STATUS-BAD.contract.json"),
        b"{not-json",
    )
    .expect("tamper contract");

    let index = work_item_status_index_with_runtime(directory.path(), &runtime()).expect("index");
    assert_eq!(index.items.len(), 2);
    assert_eq!(index.counts["unknown"], 1);
    let bad = &index.items[0];
    assert_eq!(bad.work_item_id, "WI-STATUS-BAD");
    assert_eq!(bad.governance_state, "unknown");
    assert!(bad.status.is_none());
    assert!(bad.unknowns.contains(&"status_projection_failed".into()));
    assert!(
        bad.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.starts_with("status_projection_failed:"))
    );
    assert_eq!(index.items[1].work_item_id, "WI-STATUS-GOOD");
    assert!(index.items[1].status.is_some());
}

#[test]
fn all_work_item_status_rejects_foreign_contract_identity() {
    let directory = repository();
    let work_item_id = "WI-STATUS-FOREIGN";
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "foreign status",
        "reject foreign identity",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let path = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("contract")).expect("contract JSON");
    contract["repositoryId"] = "sha256:foreign".into();
    fs::write(&path, serde_json::to_vec_pretty(&contract).expect("bytes"))
        .expect("tamper identity");

    let index = work_item_status_index_with_runtime(directory.path(), &runtime()).expect("index");
    assert_eq!(index.counts["unknown"], 1);
    assert_eq!(index.items[0].governance_state, "unknown");
    assert!(index.items[0].status.is_none());
    assert!(
        index.items[0]
            .diagnostics
            .iter()
            .any(|value| value.contains("repository identity mismatch"))
    );
}

#[test]
fn concurrent_all_work_item_status_is_repository_isolated() {
    let left = repository();
    let right = repository();
    for (directory, id) in [(&left, "WI-STATUS-LEFT"), (&right, "WI-STATUS-RIGHT")] {
        start_work_item_with_options(
            directory.path(),
            id,
            "parallel status",
            "keep repository identities isolated",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start");
    }

    let (left_index, right_index) = std::thread::scope(|scope| {
        let left_task = scope.spawn(|| {
            work_item_status_index_with_runtime(left.path(), &runtime()).expect("left index")
        });
        let right_task = scope.spawn(|| {
            work_item_status_index_with_runtime(right.path(), &runtime()).expect("right index")
        });
        (
            left_task.join().expect("left task"),
            right_task.join().expect("right task"),
        )
    });

    assert_ne!(left_index.repository_id, right_index.repository_id);
    assert_ne!(left_index.snapshot_digest, right_index.snapshot_digest);
    assert_eq!(left_index.items[0].work_item_id, "WI-STATUS-LEFT");
    assert_eq!(right_index.items[0].work_item_id, "WI-STATUS-RIGHT");
}

#[test]
fn status_projection_distinguishes_archived_from_valid_closed_decision() {
    let directory = repository();
    let work_item_id = "WI-STATUS-CLOSED";
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "status close projection",
        "show terminal close state",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    plan(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    let current_runtime = runtime();
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "status-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verification run");
    let evidence = serde_json::to_value(&run.receipt).expect("verification receipt");
    record_verification_with_runtime(
        directory.path(),
        work_item_id,
        &evidence,
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");

    let invalid = cockpit_repository::close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "closed".into(),
            actor: "human:owner".into(),
            authority_source: "user-authorized-work-item".into(),
            reason: "a lifecycle state is not a decision vocabulary value".into(),
            evidence_refs: vec![],
            policy_refs: vec![],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect_err("free-form close decision must be rejected before receipt creation");
    assert!(
        invalid
            .to_string()
            .contains("human decision must be one of")
    );
    assert!(invalid.to_string().contains("approved"));
    assert!(
        !directory
            .path()
            .join(format!(".ai/decisions/{work_item_id}.close.json"))
            .exists()
    );

    let archived =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("archived status");
    assert_eq!(archived.lifecycle_phase, "archived");
    assert_eq!(archived.completion_domains["closure"], "archived");
    assert!(archived.human_decisions.is_empty());
    assert!(
        archived.blocking,
        "archived items must not appear ready before close"
    );
    assert!(
        archived
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(archived.unknowns.contains(&"close_decision_pending".into()));
    assert!(archived.safe_actions.contains(&"finalize_resources".into()));
    assert!(
        archived
            .safe_actions
            .contains(&"close_after_cleanup".into())
    );
    let outcome = outcome_render_input_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("archived outcome");
    assert_eq!(
        outcome.outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert_eq!(
        outcome.outcome.state,
        cockpit_protocol::OutcomeState::Verified,
        "the archived verification fact remains distinct from pending cleanup"
    );
    assert_eq!(
        outcome.finalization.state, "receipt_missing",
        "the structured finalization projection records the cleanup gap"
    );
    let handoff = render_human_outcome(&outcome, "zh");
    assert!(handoff.starts_with("Outcome: 🟡"));
    assert!(handoff.contains("provider finalization"));
    assert!(handoff.contains("work-item finalize"));
    assert!(handoff.contains("close"));

    record_deleted_finalization(&directory, work_item_id);
    close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "user-authorized-work-item".into(),
            reason: "status projection has fresh evidence".into(),
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
            policy_refs: vec!["status-projection".into()],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: Some("rerun verification if the base changes".into()),
        },
    )
    .expect("close");
    let closed = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("closed status");
    assert_eq!(closed.lifecycle_phase, "closed");
    assert_eq!(closed.completion_domains["closure"], "closed");
    assert_eq!(closed.completion_domains["workResult"], "verified");
    assert_eq!(closed.completion_domains["resourceCleanup"], "verified");
    assert_eq!(closed.human_decisions, vec!["close_decision_recorded"]);
    assert!(!closed.blocking);
    assert!(
        !closed
            .safe_actions
            .iter()
            .any(|action| action == "close_after_cleanup")
    );

    let decision_path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let decision_bytes = fs::read(&decision_path).expect("decision bytes");
    let decision: Value = serde_json::from_slice(&decision_bytes).expect("decision JSON");
    assert!(decision.get("ordinaryCleanupBinding").is_none());
    let archived_summary = fs::read(directory.path().join(format!(
        ".ai/work-items/archive/{work_item_id}.summary.json"
    )))
    .expect("archived summary");
    assert!(!decision_bytes.is_empty());
    assert!(
        archived_summary
            .windows(b"finish_ready".len())
            .any(|window| window == b"finish_ready")
    );
}

#[test]
fn test_weakening_scanner_distinguishes_diagnostic_text_from_bypass_calls() {
    let diagnostic = cockpit_repository::derive_governance_signals(&governance_snapshot(
        "tests/ci/example-regression.sh",
        &["raise SystemExit('invalid promotion receipt')"],
    ));
    assert!(
        !diagnostic.test_weakening,
        "diagnostic exception text must not be treated as a test bypass"
    );

    let bypass = cockpit_repository::derive_governance_signals(&governance_snapshot(
        "tests/docs/example.test.js",
        &["xit('still skipped')"],
    ));
    assert!(
        bypass.test_weakening,
        "a standalone JavaScript xit call must remain a hard finding"
    );
}

fn write_conditional_documentation(
    root: &std::path::Path,
    predecessor: &str,
    verifier: &str,
    status: &str,
) {
    let docs = root.join("docs/work-items");
    let ledgers = root.join("docs/reference");
    fs::create_dir_all(&docs).expect("create fixture work-item documents");
    fs::create_dir_all(&ledgers).expect("create fixture parity ledgers");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            docs.join(format!("{predecessor}{suffix}.md")),
            format!("---\nworkItemId: {predecessor}\nstatus: {status}\nlastVerifiedBy: {verifier}\n---\n"),
        )
        .expect("write fixture work-item document");
        fs::write(
            ledgers.join(format!("reference-parity{suffix}.md")),
            format!("| Work Item | Status |\n| --- | --- |\n| {predecessor} | In progress → Implemented after verified close |\n"),
        )
        .expect("write conditional parity ledger");
    }
}

#[test]
fn documentation_keeps_bound_recovery_pending_and_requires_reciprocal_summary() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918003-RECOVERY-PREDECESSOR",
        "WI-918004-RECOVERY-SUCCESSOR",
        false,
        true,
        None,
        &["src/**"],
    );
    let root = directory.path();
    write_conditional_documentation(root, &predecessor, &predecessor, "in_progress");
    let close = root.join(format!(".ai/decisions/{predecessor}.close.json"));
    assert!(!close.exists(), "the fixture never supplies a human close");
    let recovered = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let receipt = fs::read(&recovered).expect("recorded native recovery receipt");
    let summary = root.join(format!(".ai/work-items/active/{successor}.summary.json"));
    let stored_summary = fs::read(&summary).expect("native successor summary");
    let archive = root.join(format!(".ai/work-items/archive/{predecessor}.archive.json"));
    let archive_bytes = fs::read(&archive).expect("native predecessor archive");

    check_documentation_status_consistency(root)
        .expect("bound pending recovery retains its conditional projection");
    fs::remove_file(&summary).expect("remove successor summary in negative fixture");
    let error = check_documentation_status_consistency(root)
        .expect_err("conditional parity requires the reciprocal successor summary");
    assert!(error.contains("summary"), "{error}");
    fs::write(&summary, stored_summary).expect("restore native successor summary");

    write_conditional_documentation(root, &predecessor, &predecessor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("pending recovery is not terminal evidence");
    assert!(error.contains("pending recovery"), "{error}");
    assert!(!close.exists());
    assert_eq!(fs::read(recovered).expect("unchanged receipt"), receipt);
    assert_eq!(fs::read(archive).expect("unchanged archive"), archive_bytes);
}

#[test]
fn documentation_supersession_requires_bound_plan_and_independent_successor_close() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918005-SUPERSESSION-PREDECESSOR",
        "WI-918006-SUPERSESSION-SUCCESSOR",
        true,
        true,
        None,
        &["src/**"],
    );
    let root = directory.path();
    let archive_relative = format!(".ai/work-items/archive/{predecessor}.archive.json");
    let verify_relative = format!(".ai/evidence/{successor}.verification.json");
    let close_relative = format!(".ai/decisions/{successor}.close.json");
    let archive_bytes = fs::read(root.join(&archive_relative)).expect("native archive manifest");
    let receipt_path = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let original = fs::read(&receipt_path).expect("native successor receipt");
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&original).expect("parse native successor receipt");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    decision.predecessor_archive_manifest_digest = Some(Digest::sha256_bytes(&archive_bytes));
    decision.evidence_refs = vec![
        archive_relative.clone(),
        verify_relative,
        close_relative.clone(),
    ];
    record_recovery_decision(
        root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode local supersession request"),
        &runtime(),
    )
    .expect("native Runtime records bound supersession");
    write_conditional_documentation(root, &predecessor, &successor, "historical");
    check_documentation_status_consistency(root)
        .expect("an original bound pending successor preserves conditional documentation");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("closing independently does not repair an unbound verification plan");
    assert!(error.contains("pending recovery"), "{error}");

    let close_path = root.join(close_relative);
    let close = fs::read(&close_path).expect("native successor close receipt");
    fs::remove_file(&close_path).expect("remove close in the negative fixture");
    write_conditional_documentation(root, &predecessor, &successor, "historical");
    check_documentation_status_consistency(root)
        .expect("the conditional projection remains pending after losing confirmed closure");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root)
        .expect_err("supersede decision cannot replace the independently recorded close");
    assert!(error.contains("pending recovery"), "{error}");
    fs::write(close_path, close).expect("restore native successor close receipt");
    assert_eq!(
        fs::read(root.join(archive_relative)).expect("archived manifest"),
        archive_bytes
    );
    assert_eq!(fs::read(receipt_path).expect("original recovery"), original);
}

#[test]
fn native_superseded_archive_does_not_supply_a_terminal_documentation_projection() {
    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918007-SUPERSEDED-PREDECESSOR",
        "WI-918008-PENDING-SUCCESSOR",
        false,
        false,
        None,
        &["src/**"],
    );
    let root = directory.path();
    let recovery = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let original = fs::read(&recovery).expect("native recovery receipt");
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&original).expect("parse original recovery");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    record_recovery_decision(
        root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode local supersession request"),
        &runtime(),
    )
    .expect("Runtime records supersession");
    let archived = archive_work_item_with_runtime(root, &predecessor, &runtime())
        .expect("native archived supersession");
    assert_eq!(archived.state, "superseded");
    write_conditional_documentation(root, &predecessor, &successor, "in_progress");
    let manifest = root.join(format!(".ai/work-items/archive/{predecessor}.archive.json"));
    let before = fs::read(&manifest).expect("native superseded manifest");
    check_documentation_status_consistency(root)
        .expect("a bound pending successor preserves conditional documentation after supersession");
    write_conditional_documentation(root, &predecessor, &successor, "implemented");
    let error = check_documentation_status_consistency(root).expect_err(
        "a superseded archive with a pending successor supplies no terminal projection",
    );
    assert!(error.contains("pending recovery"), "{error}");
    assert_eq!(fs::read(manifest).expect("unchanged archive"), before);
    assert_eq!(fs::read(recovery).expect("unchanged recovery"), original);
    assert!(
        !root
            .join(format!(".ai/decisions/{successor}.close.json"))
            .exists()
    );
}

#[test]
fn terminal_successor_recovery_resolves_preserved_historical_close() {
    let (directory, predecessor, _successor, historical_close) = historical_recovery_fixture(true);
    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("recovered historical status");

    assert_eq!(status.lifecycle_phase, "recovered");
    assert_eq!(status.completion_domains["closure"], "recovered");
    assert!(
        !status.blocking,
        "a completed successor resolves the predecessor close obligation"
    );
    assert!(
        !status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(
        status
            .unknowns
            .contains(&"historical_close_decision_preserved".into())
    );
    assert!(!status.unknowns.contains(&"close_decision_invalid".into()));
    assert!(
        status
            .diagnostics
            .contains(&"historical_close_decision_preserved".into())
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(format!(".ai/decisions/{predecessor}.close.json"))
        )
        .expect("historical close bytes"),
        historical_close
    );
}

#[test]
fn incomplete_successor_does_not_resolve_preserved_historical_close() {
    let (directory, predecessor, successor, _historical_close) = historical_recovery_fixture(true);
    fs::remove_file(
        directory
            .path()
            .join(format!(".ai/decisions/{successor}.close.json")),
    )
    .expect("remove successor close in isolated fixture");

    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("blocked historical status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.blocking);
    assert!(
        status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn tampered_successor_does_not_resolve_preserved_historical_close() {
    let (directory, predecessor, successor, _historical_close) = historical_recovery_fixture(true);
    let successor_contract_path = directory
        .path()
        .join(format!(".ai/work-items/archive/{successor}.contract.json"));
    let mut successor_contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract_path).expect("successor contract"))
            .expect("successor contract JSON");
    successor_contract["tamperedAfterClose"] = json!(true);
    fs::write(
        &successor_contract_path,
        serde_json::to_vec_pretty(&successor_contract).expect("tampered contract JSON"),
    )
    .expect("tamper successor contract in isolated fixture");

    let status = work_item_status_snapshot_with_runtime(directory.path(), &predecessor, &runtime())
        .expect("blocked historical status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert!(status.blocking);
    assert!(
        status
            .blockers
            .contains(&"archived_work_item_pending_close".into())
    );
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn only_the_explicitly_named_recovery_successor_may_overlap_archived_scope() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("the explicitly bound successor preflight");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(
        decision.blockers.iter().all(|blocker| {
            blocker != &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );

    let unrelated = "WI-STATUS-UNAUTHORIZED-SUCCESSOR";
    start_work_item_with_options(
        directory.path(),
        unrelated,
        "reject a recovery scope exception for another Work Item",
        "only the named successor may overlap the archived predecessor scope",
        &["tests/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the successor exception is identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("a disjoint unrelated Work Item may start");
    let unrelated_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{unrelated}.contract.json"));
    preflight_work_item(directory.path(), &unrelated_contract).expect("initial disjoint preflight");
    checkpoint_work_item(directory.path(), unrelated).expect("checkpoint unrelated Work Item");
    amend_work_item_contract(
        directory.path(),
        unrelated,
        &json!({"scopeAppend": ["src/**"]}),
        "include the newly discovered overlapping source scope",
    )
    .expect("append overlapping scope");

    let decision = preflight_work_item(directory.path(), &unrelated_contract)
        .expect("wrong-target overlap must become a blocking decision");
    assert_eq!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(
        decision.blockers.iter().any(|blocker| {
            blocker == &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );
}

#[test]
fn successor_contract_uses_its_exact_append_only_recovery_path_for_scope_lineage() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let decisions = directory.path().join(".ai/decisions");
    let canonical = decisions.join(format!("{predecessor}.recovery.json"));
    let selected: Value = serde_json::from_slice(&fs::read(&canonical).expect("selected receipt"))
        .expect("selected receipt JSON");
    let selected_digest = cockpit_protocol::digest_json(&selected).expect("selected digest");
    let selected_relative = format!(
        ".ai/decisions/{predecessor}.recovery.{}.json",
        selected_digest.to_string().trim_start_matches("sha256:")
    );
    fs::write(
        directory.path().join(&selected_relative),
        serde_json::to_vec_pretty(&selected).expect("selected receipt bytes"),
    )
    .expect("append selected receipt");

    let mut older_retry = selected.clone();
    older_retry["decision"] = json!("retry");
    older_retry
        .as_object_mut()
        .expect("receipt object")
        .remove("successorWorkItemId");
    fs::write(
        &canonical,
        serde_json::to_vec_pretty(&older_retry).expect("older retry bytes"),
    )
    .expect("preserve an older canonical retry");

    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract).expect("successor contract"))
            .expect("successor contract JSON");
    contract["recoveryDecisionPath"] = json!(selected_relative);
    fs::write(
        &successor_contract,
        serde_json::to_vec_pretty(&contract).expect("successor contract bytes"),
    )
    .expect("bind successor to appended receipt");

    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("exact successor receipt remains readable");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "the exact successor binding must authorize its archived predecessor: {decision:#?}"
    );
    assert!(
        decision.blockers.iter().all(|blocker| {
            blocker != &format!("archived_work_item_scope_conflict:{predecessor}")
        })
    );
}

#[test]
fn recovery_successor_can_skip_a_proven_disjoint_unknown_historical_scope() {
    let (directory, _predecessor, successor, _) =
        historical_recovery_fixture_with_options(false, Some(&["**/*.md"]), &["src/**/*.rs"]);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("a valid recovery edge should authorize the narrow disjointness exception");
    assert_ne!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(!decision.blockers.iter().any(|blocker| {
        blocker == "archived_work_item_scope_untrusted:WI-STATUS-UNRELATED-UNKNOWN"
    }));
}

#[test]
fn ordinary_work_item_keeps_unknown_historical_scope_blocking() {
    let directory = repository();
    write_unclosed_archive(directory.path(), "WI-STATUS-UNKNOWN-HISTORY", &["**/*.md"]);
    let error = start_work_item_with_options(
        directory.path(),
        "WI-STATUS-ORDINARY-UNKNOWN",
        "preserve ordinary scope gate",
        "an unrelated ordinary Work Item must not use the recovery exception",
        &["src/**/*.rs".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["unknown historical scope remains blocking".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect_err("ordinary Work Items must remain fail-closed for unknown scope relations");
    assert!(
        error
            .to_string()
            .contains("archived_work_item_scope_untrusted:WI-STATUS-UNKNOWN-HISTORY")
    );
}

#[test]
fn mismatched_recovery_edge_cannot_skip_unknown_historical_scope() {
    let (directory, _predecessor, successor, _) =
        historical_recovery_fixture_with_options(false, Some(&["**/*.md"]), &["src/**/*.rs"]);
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract).expect("successor contract"))
            .expect("successor contract JSON");
    contract["predecessorWorkItemId"] = json!("WI-STATUS-MISMATCHED-PREDECESSOR");
    fs::write(
        &successor_contract,
        serde_json::to_vec_pretty(&contract).expect("mismatched contract JSON"),
    )
    .expect("write mismatched recovery edge");
    let decision = preflight_work_item(directory.path(), &successor_contract)
        .expect("preflight should report the mismatch as a decision");
    assert_eq!(
        decision.state,
        cockpit_core::DecisionState::Red,
        "{decision:#?}"
    );
    assert!(decision.blockers.iter().any(|blocker| {
        blocker == "archived_work_item_scope_untrusted:WI-STATUS-UNRELATED-UNKNOWN"
    }));
}

#[test]
fn malformed_recovery_receipt_cannot_authorize_archived_scope_overlap() {
    let (directory, predecessor, successor, _) = historical_recovery_fixture(false);
    let recovery_path = directory
        .path()
        .join(format!(".ai/decisions/{predecessor}.recovery.json"));
    fs::write(&recovery_path, b"{not-json").expect("corrupt recovery receipt");

    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let error = preflight_work_item(directory.path(), &successor_contract)
        .expect_err("malformed recovery must not authorize the scope exception");
    assert!(
        error.to_string().contains("candidate_json_invalid"),
        "unexpected fail-closed recovery error: {error}"
    );
}

#[test]
fn invalid_close_decision_never_promotes_archived_status() {
    let directory = repository();
    let work_item_id = "WI-STATUS-INVALID-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "status invalid close",
        "reject invalid close projection",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    let path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    fs::write(
        &path,
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "closed",
            "decisionState": "confirmed",
            "humanDecision": "approved",
            "structuredDecision": {"decision": "approved"}
        })
        .to_string(),
    )
    .expect("invalid decision");
    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.human_decisions.is_empty());
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn foreign_close_repository_identity_never_promotes_archived_status() {
    let directory = repository();
    let work_item_id = "WI-STATUS-FOREIGN-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "status foreign close",
        "reject cross-repository close receipt",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "status-projection".into(),
            reason: "valid close before tamper".into(),
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
            policy_refs: vec!["status-projection".into()],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: Some("rerun verification".into()),
        },
    )
    .expect("close");
    let path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut decision: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("decision")).expect("decision JSON");
    decision["repositoryId"] = "sha256:foreign".into();
    fs::write(
        &path,
        serde_json::to_vec_pretty(&decision).expect("decision bytes"),
    )
    .expect("tamper decision");
    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status");
    assert_eq!(status.lifecycle_phase, "archived");
    assert_eq!(status.completion_domains["closure"], "archived");
    assert!(status.unknowns.contains(&"close_decision_invalid".into()));
}

#[test]
fn legacy_closed_archive_does_not_block_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-LEGACY-CLOSED";
    let repository_id = repository_id(directory.path()).to_string();
    let archive = directory.path().join(".ai/work-items/archive");
    let decisions = directory.path().join(".ai/decisions");
    fs::write(
        archive.join(format!("{work_item_id}.contract.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "repositoryId": repository_id,
        })
        .to_string(),
    )
    .expect("legacy contract");
    fs::write(
        archive.join(format!("{work_item_id}.archive.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "archived",
        })
        .to_string(),
    )
    .expect("legacy archive");
    fs::write(
        decisions.join(format!("{work_item_id}.close.json")),
        serde_json::json!({
            "decisionState": "confirmed",
            "humanDecision": "approved",
            "state": "closed",
            "structuredDecision": {
                "actor": "human:owner",
                "authoritySource": "historical-policy",
                "decidedAt": "2026-01-01T00:00:00Z",
                "decision": "approved",
                "evidenceRefs": [],
                "policyRefs": [],
                "reason": "Historical close record predates repository identity binding.",
                "resumeCondition": "none"
            },
            "timestamp": "2026-01-01T00:00:00Z",
            "workItemId": work_item_id,
        })
        .to_string(),
    )
    .expect("legacy close");

    start_work_item_with_options(
        directory.path(),
        "WI-AFTER-LEGACY",
        "start after a historical close",
        "ensure old close records do not deadlock new work",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("legacy closed archive must not block entry");
}

#[test]
fn historical_noncanonical_close_receipt_does_not_block_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-HISTORICAL-NONCANONICAL-CLOSE";
    start_work_item(
        directory.path(),
        work_item_id,
        "historical close compatibility",
        "accept an older complete close receipt without rewriting it",
        &["src/**".into()],
    )
    .expect("start");
    assert_no_resource_context(&directory, work_item_id);
    let contract = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    record_verification(
        directory.path(),
        work_item_id,
        &serde_json::json!({"passed": true}),
        "0.1.0",
        &Digest::sha256_bytes(b"status-runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), work_item_id).expect("finish");
    archive_work_item(directory.path(), work_item_id).expect("archive");
    close_work_item_with_structured_decision(
        directory.path(),
        work_item_id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "historical-compatibility-test".into(),
            reason: "record the complete close receipt before applying the legacy shape".into(),
            evidence_refs: vec![],
            policy_refs: vec![],
            decided_at: "2026-08-22T12:00:00Z".into(),
            resume_condition: None,
        },
    )
    .expect("close");

    let close_path = directory
        .path()
        .join(format!(".ai/decisions/{work_item_id}.close.json"));
    let mut close: serde_json::Value =
        serde_json::from_slice(&fs::read(&close_path).expect("close receipt")).expect("close JSON");
    close["humanDecision"] = "ready".into();
    close["structuredDecision"]["decision"] = "ready".into();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("legacy close bytes"),
    )
    .expect("current-shape noncanonical close");

    let current_shape_status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("current-shape noncanonical close status");
    assert_eq!(current_shape_status.lifecycle_phase, "archived");
    assert!(current_shape_status.blocking);
    assert!(
        current_shape_status
            .unknowns
            .contains(&"close_decision_invalid".into())
    );

    close["structuredDecision"]["actor"] = "legacy-cli".into();
    close["structuredDecision"]["authoritySource"] = "explicit-cli".into();
    let valid_legacy_close = close.clone();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("legacy close bytes"),
    )
    .expect("legacy close");

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("historical close status");
    assert_eq!(status.lifecycle_phase, "closed");
    assert!(!status.blocking);

    close["finalReportDigest"] = Digest::sha256_bytes(b"tampered-final-report")
        .to_string()
        .into();
    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&close).expect("tampered close bytes"),
    )
    .expect("tampered close");
    let invalid_status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
            .expect("invalid historical close status");
    assert_eq!(invalid_status.lifecycle_phase, "archived");
    assert!(invalid_status.blocking);
    assert!(
        invalid_status
            .unknowns
            .contains(&"close_decision_invalid".into())
    );

    fs::write(
        &close_path,
        serde_json::to_vec_pretty(&valid_legacy_close).expect("restored legacy close bytes"),
    )
    .expect("restore legacy close");

    start_work_item_with_options(
        directory.path(),
        "WI-AFTER-HISTORICAL-NONCANONICAL-CLOSE",
        "start after historical noncanonical close",
        "ensure historical close compatibility does not deadlock entry",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("historical noncanonical close must not block entry");
}

#[test]
fn current_archive_without_close_blocks_new_work_item_entry() {
    let directory = repository();
    let work_item_id = "WI-CURRENT-UNCLOSED";
    let repository_id = repository_id(directory.path()).to_string();
    let archive = directory.path().join(".ai/work-items/archive");
    fs::write(
        archive.join(format!("{work_item_id}.contract.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "repositoryId": repository_id,
            "scope": ["src/**"],
        })
        .to_string(),
    )
    .expect("current contract");
    fs::write(
        archive.join(format!("{work_item_id}.archive.json")),
        serde_json::json!({
            "workItemId": work_item_id,
            "state": "archived",
            "closeRequired": true,
        })
        .to_string(),
    )
    .expect("current archive");

    let error = start_work_item_with_options(
        directory.path(),
        "WI-BLOCKED-BY-CURRENT",
        "start after an unclosed current archive",
        "preserve the close gate for new archives",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect_err("current archive without close must block entry");
    assert!(error.to_string().contains(work_item_id));
}

#[test]
fn status_progress_counts_array_acceptance_evidence_entries() {
    let directory = repository();
    let work_item_id = "WI-ACCEPTANCE-PROGRESS";
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "count acceptance evidence accurately",
        "project the number of acceptance IDs with evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "A01: first acceptance".into(),
                "A02: second acceptance".into(),
            ],
            ..Default::default()
        },
    )
    .expect("start Work Item");

    record_work_item_governance_controls(
        directory.path(),
        work_item_id,
        &json!({
            "acceptanceEvidence": [
                {
                    "acceptanceId": "A01",
                    "evidence": [{
                        "type": "test",
                        "path": "tests/first.rs",
                        "locator": "first_acceptance",
                        "verification": "passed"
                    }]
                },
                {
                    "acceptanceId": "A02",
                    "evidence": [{
                        "type": "test",
                        "path": "tests/second.rs",
                        "locator": "second_acceptance",
                        "verification": "passed"
                    }]
                }
            ]
        }),
    )
    .expect("record acceptance evidence projection");

    let status = work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &runtime())
        .expect("status projection");
    assert_eq!(status.progress_facts["acceptanceCriteriaDeclared"], 2);
    assert_eq!(status.progress_facts["acceptanceEvidenceEntries"], 2);
}

#[test]
fn verified_checkpoint_requires_fresh_green_preflight_before_finish() {
    let current_runtime = runtime();
    for (index, preflight_case) in ["missing", "yellow", "stale"].into_iter().enumerate() {
        let work_item_id = format!("WI-STATUS-PREFLIGHT-ADMISSION-{index}");
        let directory = verified_checkpointed_item(&work_item_id);
        let root = directory.path();
        let active = root.join(".ai/work-items/active");
        let contract_path = active.join(format!("{work_item_id}.contract.json"));
        let summary_path = active.join(format!("{work_item_id}.summary.json"));
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON");
        match preflight_case {
            "missing" => summary["preflightState"] = json!("not_run"),
            "yellow" => summary["preflightState"] = json!("yellow"),
            "stale" => summary["preflightRepositorySnapshotDigest"] = json!("sha256:stale"),
            _ => unreachable!("listed preflight case"),
        }
        fs::write(
            &summary_path,
            serde_json::to_vec_pretty(&summary).expect("serialized Summary"),
        )
        .expect("write simulated preflight state");

        let status = work_item_status_snapshot_with_runtime(root, &work_item_id, &current_runtime)
            .expect("status before preflight refresh");
        assert_eq!(status.verification, "verified", "case={preflight_case}");
        assert!(
            status
                .safe_actions
                .iter()
                .any(|action| action == "run_preflight"),
            "case={preflight_case} must admit preflight: {status:#?}"
        );
        assert!(
            !status.safe_actions.iter().any(|action| action == "finish"),
            "case={preflight_case} must withhold finish: {status:#?}"
        );
        cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "run_preflight",
            &current_runtime,
        )
        .expect("Runtime must admit preflight refresh");
        let finish_admission = cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "finish",
            &current_runtime,
        )
        .expect_err("Runtime must withhold finish before fresh green preflight");
        assert!(finish_admission.to_string().contains("finish"));

        preflight_work_item_with_runtime_report(root, &contract_path, &current_runtime)
            .expect("Runtime-admitted preflight refresh");
        let refreshed =
            work_item_status_snapshot_with_runtime(root, &work_item_id, &current_runtime)
                .expect("status after preflight refresh");
        assert!(
            refreshed
                .safe_actions
                .iter()
                .any(|action| action == "finish"),
            "fresh green preflight must admit finish: {refreshed:#?}"
        );
        cockpit_repository::require_current_action_admission(
            root,
            &work_item_id,
            "finish",
            &current_runtime,
        )
        .expect("Runtime must admit finish after fresh green preflight");
        finish_work_item_with_runtime(root, &work_item_id, &current_runtime)
            .expect("finish after green preflight");
    }
}

#[test]
fn status_does_not_admit_finish_when_required_scenario_controls_are_incomplete() {
    let directory = repository();
    let work_item_id = "WI-STATUS-INCOMPLETE-SCENARIO";
    let current_runtime = runtime();
    start_work_item_with_options(
        directory.path(),
        work_item_id,
        "keep finish admission aligned with governance controls",
        "a verified execution does not replace required scenario evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the required scenario is explicitly verified".into()],
            ..Default::default()
        },
    )
    .expect("start Work Item");
    amend_work_item_contract(
        directory.path(),
        work_item_id,
        &json!({
            "scenarioCoverageAppend": [{
                "scenario": "required scenario remains unverified",
                "required": true,
                "status": "unverified",
                "evidence": [],
                "expected": "the missing scenario keeps finish unavailable",
                "verificationPlan": "run the focused status-projection regression"
            }]
        }),
        "declare required scenario before preflight",
    )
    .expect("declare required scenario");
    let contract_path = directory.path().join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    record_human_preflight_review(directory.path(), work_item_id);
    checkpoint_work_item(directory.path(), work_item_id).expect("checkpoint");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "scenario-status-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("run verification");
    record_verification_with_runtime(
        directory.path(),
        work_item_id,
        &serde_json::to_value(&run.receipt).expect("verification receipt"),
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("record verification");

    let controls = cockpit_repository::validate_work_item_governance_controls_with_runtime(
        directory.path(),
        work_item_id,
        &current_runtime,
    )
    .expect("governance controls");
    assert_eq!(controls.state, "unknown", "{controls:#?}");
    assert_eq!(controls.scenario_coverage, "unknown", "{controls:#?}");
    let incomplete_outcome =
        outcome_render_input_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("incomplete Outcome");
    assert!(
        render_human_outcome(&incomplete_outcome, "en")
            .contains("Scenario-coverage evidence is insufficient")
    );
    let status =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("status projection");
    let admission_digest = status
        .action_explanation
        .as_ref()
        .expect("action explanation")
        .admission_digest
        .to_string();
    let summary_path = directory
        .path()
        .join(format!(".ai/work-items/active/{work_item_id}.summary.json"));
    let summary_before_rejected_preflight =
        fs::read(&summary_path).expect("summary before rejected preflight");
    let preflight_error =
        preflight_work_item_with_runtime_report(directory.path(), &contract_path, &current_runtime)
            .expect_err("preflight is not an admitted action after verification is available");
    assert!(
        preflight_error
            .to_string()
            .contains("current action admission rejected requested action \"run_preflight\""),
        "preflight must return the shared Runtime admission refusal: {preflight_error}"
    );
    assert!(preflight_error.to_string().contains(&admission_digest));
    assert_eq!(
        fs::read(&summary_path).expect("summary after rejected preflight"),
        summary_before_rejected_preflight,
        "a rejected preflight must not write a replacement projection"
    );
    assert!(
        !status.safe_actions.iter().any(|action| action == "finish"),
        "finish must not be admitted while required scenario controls are blocked: {status:#?}"
    );
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "record_governance_controls")
    );
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification")
    );
    cockpit_repository::require_current_action_admission(
        directory.path(),
        work_item_id,
        "record_governance_controls",
        &current_runtime,
    )
    .expect("Runtime must admit the explicit controls write");
    assert_eq!(
        status
            .action_explanation
            .as_ref()
            .expect("action explanation")
            .recommended_action
            .as_deref(),
        Some("record_governance_controls")
    );
    let contract_bytes_before_finish = fs::read(&contract_path).expect("Contract bytes");
    let finish_error =
        finish_work_item_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect_err("finish must reject the same incomplete governance controls");
    assert_eq!(
        fs::read(&contract_path).expect("Contract after rejected finish"),
        contract_bytes_before_finish,
        "rejected finish must preserve the Contract"
    );
    assert!(
        finish_error
            .to_string()
            .contains("scenario_coverage_insufficient"),
        "unexpected finish rejection: {finish_error}"
    );
    assert!(
        finish_error
            .to_string()
            .contains("record_governance_controls")
    );
    assert!(finish_error.to_string().contains(&admission_digest));
    record_work_item_governance_controls(
        directory.path(),
        work_item_id,
        &json!({
            "scenarioCoverage": [{
                "scenario": "required scenario remains unverified",
                "required": true,
                "status": "verified",
                "evidence": ["tests/status_projection.rs::status_does_not_admit_finish_when_required_scenario_controls_are_incomplete"],
                "expected": "the missing scenario keeps finish unavailable",
                "verificationPlan": "run the focused status-projection regression"
            }]
        }),
    )
    .expect("record required scenario evidence");
    let resolved =
        work_item_status_snapshot_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("resolved status projection");
    let resolved_outcome =
        outcome_render_input_with_runtime(directory.path(), work_item_id, &current_runtime)
            .expect("resolved Outcome");
    assert!(
        !render_human_outcome(&resolved_outcome, "en")
            .contains("Scenario-coverage evidence is insufficient")
    );
    assert!(
        resolved
            .safe_actions
            .iter()
            .any(|action| action == "finish")
    );
    assert_eq!(
        resolved
            .action_explanation
            .as_ref()
            .expect("resolved action explanation")
            .recommended_action
            .as_deref(),
        Some("finish")
    );
    finish_work_item_with_runtime(directory.path(), work_item_id, &current_runtime)
        .expect("finish is admitted after required controls are recorded");
}

fn verify_current_lineage_fixture(root: &std::path::Path, id: &str) {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .current_dir(workspace)
        .args([
            "run",
            "--quiet",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "verify",
            "--repo",
        ])
        .arg(root)
        .args(["--work-item", id, "--command", "true", "--fresh"])
        .output()
        .expect("run standard local verification");
    assert!(output.status.success(), "{output:?}");
}

fn write_governance_fixture_documents(root: &std::path::Path, ids: &[&str]) {
    let policy = root.join(".ai/project/documentation-policy.json");
    fs::create_dir_all(policy.parent().expect("policy directory"))
        .expect("create policy directory");
    fs::write(
        policy,
        serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "repositoryId": repository_id(root),
            "defaultProjection": "required",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": true,
        }))
        .expect("serialize documentation policy"),
    )
    .expect("write fixture documentation policy");
    let capabilities = root.join(".ai/project/capabilities.json");
    if !capabilities.exists() {
        fs::write(
            capabilities,
            serde_json::to_vec(&json!({
                "repositoryId": repository_id(root),
                "operationMappings": {"documentation.modify": ["docs"]},
            }))
            .expect("serialize fixture capabilities"),
        )
        .expect("write fixture capabilities");
    }
    fs::create_dir_all(root.join("docs/reference")).expect("create parity directory");
    fs::create_dir_all(root.join("docs/work-items")).expect("create Work Item document directory");
    for id in ids {
        for locale in ["", ".zh-CN", ".ja"] {
            fs::write(
                root.join(format!("docs/work-items/{id}{locale}.md")),
                format!("---\nworkItemId: {id}\n---\n\n# {id}\n"),
            )
            .expect("write Work Item document");
        }
    }
}

const HOSTED_GOVERNANCE_ENV: [&str; 7] = [
    "GITHUB_ACTIONS",
    "GITHUB_EVENT_NAME",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_SHA",
    "GITHUB_EVENT_PATH",
    "GITHUB_BASE_REF",
];

fn local_governance_command(executable: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(executable);
    for name in HOSTED_GOVERNANCE_ENV {
        command.env_remove(name);
    }
    command
}

fn ran_local_archive_fixture_child(test: &str) -> bool {
    if !HOSTED_GOVERNANCE_ENV
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    {
        return false;
    }
    let output = local_governance_command(std::env::current_exe().expect("fixture test binary"))
        .args(["--exact", test])
        .output()
        .expect("run the local archive fixture independently of hosted event context");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == "running 1 test"),
        "{test}: {}\n{stdout}\n{stderr}",
        output.status
    );
    true
}

fn native_governance_archive_projection(root: &std::path::Path) -> Value {
    let mut query = local_governance_command(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
        .arg("--repo")
        .arg(root.canonicalize().expect("canonical fixture root"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start native governance projection");
    serde_json::to_writer(
        query.stdin.take().expect("governance query input"),
        &json!({"governanceInventory": {
            "currentRelease": "9.8.7",
            "includePendingParity": true,
        }}),
    )
    .expect("request the ordinary attached archive projection");
    let output = query
        .wait_with_output()
        .expect("read native governance projection");
    assert!(output.status.success(), "{output:?}");
    let mut value: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
    value["governanceInventory"].take()
}

fn native_governance_archive_report(root: &std::path::Path) -> Value {
    let projection = native_governance_archive_projection(root);
    let report = &projection["ordinaryAttachedReport"];
    assert!(report.is_object(), "{projection:#}");
    report.clone()
}

fn governance_inventory_record<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["inventory"]
        .as_array()
        .expect("inventory records")
        .iter()
        .find(|row| row["workItemId"] == id)
        .expect("exact Work Item inventory record")
}

#[test]
fn missing_historical_cutoff_remains_blocking_in_the_compatibility_projection() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let directory = tempfile::tempdir().expect("isolated historical archive");
    let root = directory.path();
    let repository_id = "synthetic-historical-governance";
    fs::create_dir_all(root.join(".ai/work-items/archive")).expect("fixture archive directory");
    fs::write(
        root.join(".ai/project.json"),
        json!({"repositoryId": repository_id}).to_string(),
    )
    .expect("fixture project");
    fs::create_dir_all(root.join("docs/reference")).expect("fixture reference directory");
    for page in PARITY_PAGES {
        fs::write(root.join(page), "# Parity\n").expect("fixture parity page");
    }
    let id = "WI-931-prior-archive";
    let contract = format!(".ai/work-items/archive/{id}.contract.json");
    fs::write(
        root.join(&contract),
        json!({"workItemId": id, "repositoryId": repository_id, "createdAt": "2025-01-01T00:00:00Z"})
            .to_string(),
    )
    .expect("dated archive without a release cutoff");
    fs::write(
        root.join(format!(".ai/work-items/archive/{id}.archive.json")),
        json!({"workItemId": id, "repositoryId": repository_id, "state": "archived"}).to_string(),
    )
    .expect("ordinary historical archive manifest");
    let report = native_governance_archive_report(root);
    let record = governance_inventory_record(&report, id);
    assert_eq!(record["classification"], "historical");
    assert_eq!(record["lifecycleState"], "unknown");
    assert!(record.get("exemption").is_none());
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(1));
    let finding = &report["findings"][0];
    assert_eq!(finding["code"], "historical_archive_evidence_unavailable");
    assert_eq!(finding["path"], contract);
    assert_eq!(finding["severity"], "error");

    fs::write(
        root.join(".ai/work-items/archive/WI-931-unrelated.contract.json"),
        json!({"workItemId": "WI-931-unrelated", "repositoryId": repository_id}).to_string(),
    )
    .expect("unrelated same-prefix archive fixture");
    let report_with_unrelated = native_governance_archive_report(root);
    assert_eq!(
        governance_inventory_record(&report_with_unrelated, id),
        record
    );
    assert!(
        report_with_unrelated["findings"]
            .as_array()
            .is_some_and(|findings| findings.contains(finding))
    );
    for (page, status) in PARITY_PAGES
        .into_iter()
        .zip(["Implemented", "已实现", "実装済み"])
    {
        fs::write(root.join(page), format!("| WI-931 | {status} |\n"))
            .expect("give the two same-prefix archives an ambiguous published ledger row");
    }
    let compatibility = native_governance_archive_projection(root);
    assert!(compatibility.get("ordinaryAttachedReport").is_none());
    assert_eq!(governance_inventory_record(&compatibility, id), record);
    assert!(
        compatibility["workItemRecordFindings"]
            .as_array()
            .is_some_and(|findings| findings.contains(finding))
    );
}

#[test]
fn ordinary_archive_governance_reports_missing_records_locally_and_at_release() {
    use cockpit_protocol::ReleaseRequest;
    use cockpit_repository::{PromotionRead, hosted_ordinary_archived_governance_inventory};
    use cockpit_verification::{
        gate_plan::{GatePlanInput, load_manifest, plan_gate_route},
        parity_inputs::PARITY_PAGES,
    };

    let id = "WI-918025-v9-8-7-ordinary-release";
    let prior = "WI-918026-prior-cycle";
    for (closed, verified, manifest_present) in [
        (false, true, true),
        (true, false, true),
        (true, true, true),
        (true, true, false),
    ] {
        let directory = prepare_ordinary_archive(id, true);
        let root = directory
            .path()
            .canonicalize()
            .expect("canonical fixture root");
        if closed {
            close_work_item_with_structured_decision_and_runtime(
                &root,
                id,
                &approved_decision(id),
                &runtime(),
            )
            .expect("close the ordinary archive before tagging");
        }
        write_governance_fixture_documents(&root, &[id]);
        for (page, implemented) in
            PARITY_PAGES
                .into_iter()
                .zip(["Implemented", "已实现", "実装済み"])
        {
            fs::write(root.join(page), format!(
                "| {id} | {implemented} | `.ai/evidence/{id}.verification.json` `.ai/decisions/{id}.close.json` |\n"
            )).expect("write localized archive parity");
        }
        if !verified {
            fs::remove_file(root.join(format!(".ai/evidence/{id}.verification.json")))
                .expect("omit the required verification record");
        }
        if !manifest_present {
            fs::remove_file(root.join(format!(".ai/work-items/archive/{id}.archive.json")))
                .expect("omit the required archive manifest");
        }
        let assert_report = |report: &Value, tagged_source: bool| {
            let findings = report["findings"]
                .as_array()
                .expect("native governance findings");
            match (closed, verified, manifest_present) {
                (true, true, false) => {
                    let archive = governance_inventory_record(report, id);
                    assert_eq!(archive["lifecycleState"], "archive_incomplete");
                    assert!(archive.get("decisionPath").is_none());
                    let finding = findings
                        .iter()
                        .find(|finding| {
                            finding["workItemId"] == id && finding["code"] == "missing_archive"
                        })
                        .expect("native missing manifest diagnostic");
                    assert_eq!(finding["severity"], "error");
                    assert!(
                        finding["message"]
                            .as_str()
                            .is_some_and(|message| message.contains("Runtime"))
                    );
                }
                (false, true, true) => {
                    assert_eq!(
                        governance_inventory_record(report, id)["lifecycleState"],
                        "closure_missing"
                    );
                    assert!(
                        findings.iter().any(|finding| {
                            finding["workItemId"] == id
                                && finding["code"] == "missing_terminal_decision"
                                && finding["severity"] == "error"
                        }),
                        "{report:#}"
                    );
                }
                (true, false, true) => {
                    let archive = governance_inventory_record(report, id);
                    if tagged_source {
                        assert_eq!(archive["lifecycleState"], "closed", "{report:#}");
                        assert_eq!(
                            archive["decisionPath"],
                            format!(".ai/decisions/{id}.close.json")
                        );
                    } else {
                        assert_eq!(
                            archive["lifecycleState"], "archive_incomplete",
                            "{report:#}"
                        );
                        assert!(archive.get("decisionPath").is_none(), "{report:#}");
                    }
                    assert!(
                        findings.iter().any(|finding| {
                            finding["workItemId"] == id
                                && finding["code"] == "missing_evidence"
                                && finding["severity"] == "error"
                        }),
                        "{report:#}"
                    );
                }
                (true, true, true) => {
                    assert_eq!(
                        governance_inventory_record(report, id)["lifecycleState"],
                        "closed"
                    );
                    assert!(findings.is_empty(), "{report:#}");
                }
                _ => unreachable!(),
            }
        };
        assert_report(&native_governance_archive_report(&root), false);
        let independent = "WI-918027-v9-8-7-independent-retirement";
        let add_independent = manifest_present && verified && closed;
        if add_independent {
            commit_all(&root, "commit ordinary close and parity before retirement");
            integrated_retirement_fixture(&root, independent);
        }
        fs::write(
            root.join(format!(".ai/work-items/archive/{prior}.contract.json")),
            serde_json::to_vec(&json!({
                "workItemId": prior, "repositoryId": repository_id(&root),
                "createdAt": "2020-01-01T00:00:00Z",
            }))
            .expect("prior cycle fixture"),
        )
        .expect("record already exempt prior-cycle inventory");
        if add_independent {
            write_governance_fixture_documents(&root, &[independent]);
            let retirement = format!(".ai/decisions/{independent}.retirement.json");
            for (page, status) in PARITY_PAGES
                .into_iter()
                .zip(["Retired", "已退役", "Retired"])
            {
                use std::fs::OpenOptions;
                writeln!(
                    OpenOptions::new()
                        .append(true)
                        .open(root.join(page))
                        .unwrap(),
                    "| {independent} | {status} | `{retirement}` `not_verified` |"
                )
                .expect("append the committed independent retirement row");
            }
        }
        commit_all(&root, "commit the selected release source");
        git(
            &root,
            &["tag", "-a", "v9.8.7", "-m", "selected release fixture"],
        );
        let release_checkout = tempfile::tempdir().expect("isolated release checkout");
        let release_root = release_checkout.path().join("source");
        git(
            &root,
            &[
                "worktree",
                "add",
                "--detach",
                release_root.to_str().expect("release checkout path"),
                "refs/tags/v9.8.7",
            ],
        );
        let release_root = release_root
            .canonicalize()
            .expect("canonical release checkout");
        assert_eq!(
            git(
                &release_root,
                &["status", "--porcelain", "--ignored=matching"]
            ),
            "",
            "the release gate reads a clean checkout of the annotated tag"
        );
        let head = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&root)
            .output()
            .expect("read fixture release revision");
        assert!(head.status.success(), "{head:?}");
        let head = std::str::from_utf8(&head.stdout)
            .expect("release revision")
            .trim();
        let contract = format!(".ai/work-items/archive/{id}.contract.json");
        let contract_bytes = fs::read(root.join(&contract)).expect("archived Contract");
        let body: Value = serde_json::from_slice(&contract_bytes).expect("archived Contract body");
        let base = body["baseRevision"].as_str().expect("Contract baseline");
        let digest = Digest::sha256_bytes(&contract_bytes);
        let manifest_bytes = fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/ci/repository_gate_manifest.json"),
        )
        .expect("registered manifest");
        let manifest = load_manifest(&manifest_bytes).expect("parse registered manifest");
        let changes = Command::new("git")
            .args(["diff", "--name-only", base, head, "--"])
            .current_dir(&root)
            .output()
            .expect("read release changes");
        assert!(changes.status.success(), "{changes:?}");
        let route = plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: base.to_owned(),
                head_revision: head.to_owned(),
                stage: "release".into(),
                risk: "high".into(),
                requested_profile: Some("strict".into()),
                changed_paths: std::str::from_utf8(&changes.stdout)
                    .expect("changed paths")
                    .lines()
                    .map(str::to_owned)
                    .collect(),
                manifest_digest: Digest::sha256_bytes(&manifest_bytes).to_string(),
                contract_path: Some(contract.clone()),
                contract_digest: Some(digest.to_string()),
                contract_risk: Some(body["risk"].as_str().expect("Contract risk").to_owned()),
            },
        )
        .expect("plan selected source quality checks");
        let release: ReleaseRequest = serde_json::from_value(json!({
            "schemaVersion": 1, "mode": "normal_release", "repositoryId": repository_id(&root),
            "workItemId": id, "headRevision": head, "sourceRevision": head, "baseRevision": base,
            "contractPath": contract, "contractDigest": digest, "fromTag": "v9.8.6",
            "version": "9.8.7", "tag": "v9.8.7",
        }))
        .expect("typed selected release request");
        let projection = hosted_ordinary_archived_governance_inventory(
            &release_root,
            "9.8.7",
            &route,
            Some(&release),
            None,
        )
        .expect("read tagged source governance");
        let PromotionRead::Native(value) = projection else {
            panic!("ordinary release evidence and its absence must be reported by the native gate");
        };
        let report = &value["ordinaryAttachedReport"];
        assert_report(report, true);
        if add_independent {
            assert_eq!(
                governance_inventory_record(report, independent)["lifecycleState"],
                "retired"
            );
        }
        assert_eq!(
            governance_inventory_record(report, prior)["exemption"],
            "before_current_release_cycle"
        );
        fs::write(
            release_root.join("docs/release-local-note.md"),
            b"uncommitted note\n",
        )
        .expect("dirty the isolated release checkout");
        assert_eq!(
            hosted_ordinary_archived_governance_inventory(
                &release_root,
                "9.8.7",
                &route,
                Some(&release),
                None,
            )
            .err()
            .expect("the tagged source must remain clean"),
            "hosted archive records do not match the tested checkout"
        );
    }
}

#[test]
fn archive_gate_verifies_local_pending_finalization_and_detached_source() {
    if ran_local_archive_fixture_child(
        "archive_gate_verifies_local_pending_finalization_and_detached_source",
    ) {
        return;
    }
    use cockpit_repository::{PromotionRead, ordinary_archived_governance_inventory};
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let id = "WI-918028-v9-8-7-provider";
    for (kind, expected) in [
        ("full", "awaiting_merge_close"),
        ("abbreviated", "awaiting_merge_close"),
        ("different-heads", "closure_missing"),
        ("detached", "awaiting_merge_close"),
        ("detached-merge", "awaiting_merge_close"),
        ("detached-without-default", "closure_missing"),
        ("post-finalization-drift", "closure_missing"),
    ] {
        let directory = complete_resource_archive(id);
        let root = directory.path().canonicalize().unwrap();
        let contract_path = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
        let contract_bytes = fs::read(contract_path).unwrap();
        let contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
        let base = contract["baseRevision"].as_str().unwrap();
        let context = &contract["resourceContext"];
        let branch = context["branch"].as_str().unwrap();
        git(&root, &["branch", "-M", branch]);
        git(&root, &["update-ref", "refs/remotes/origin/main", base]);
        git(
            &root,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        write_governance_fixture_documents(&root, &[id]);
        let evidence = format!(".ai/evidence/{id}.verification.json");
        let finalize = format!(".ai/decisions/{id}.finalize.json");
        let verification: Value =
            serde_json::from_slice(&fs::read(root.join(&evidence)).unwrap()).unwrap();
        let observer = RuntimeContext {
            protocol_version: 1,
            runtime_version: verification["runtimeVersion"].as_str().unwrap().to_owned(),
            runtime_digest: verification["runtimeDigest"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap(),
        };
        for (page, state) in PARITY_PAGES
            .into_iter()
            .zip(["In progress", "进行中", "進行中"])
        {
            fs::write(
                root.join(page),
                format!("| {id} | {state} | `{evidence}` `{finalize}` |\n"),
            )
            .unwrap();
        }
        commit_all(&root, "commit synthetic reviewed archive");
        let reviewed = Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert!(reviewed.status.success());
        let reviewed = std::str::from_utf8(&reviewed.stdout).unwrap().trim();
        let unmerged = json!({"branch":"present","worktree":"clean","pullRequest":"unmerged"});
        let mut receipt = json!({
            "schemaVersion": 1, "receiptId": "fixture-observation", "operationId": "fixture-operation",
            "repositoryId": repository_id(&root), "workItemId": id, "provider": "github",
            "runtimeDigest": observer.runtime_digest, "runtimeVersion": observer.runtime_version,
            "pullRequest": {"number": 1, "url": context["pullRequest"], "baseBranch": "main",
                "baseRemote": "origin", "baseRevision": base, "headRevision": reviewed},
            "branch": {"name": branch, "remote": "origin", "headRevision": reviewed},
            "worktree": {"worktreeId": id, "path": context["worktree"], "branch": branch, "headRevision": reviewed},
            "before": unmerged, "after": unmerged,
            "result": {"disposition":"blocked", "failureCodes":["unmerged_pull_request"], "unknownCodes":[]},
            "actor": "fixture-reviewer", "authoritySource": "isolated-fixture", "reason": "Awaiting review merge",
            "timestamp": "2026-10-01T12:00:00Z", "contractDigest": Digest::sha256_bytes(&contract_bytes),
            "resourceContext": context
        });
        let input = tempfile::NamedTempFile::new().unwrap();
        fs::write(input.path(), serde_json::to_vec(&receipt).unwrap()).unwrap();
        record_resource_finalization(&root, id, input.path(), &observer)
            .expect("record actual fixture receipt");
        let path = root.join(&finalize);
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["pullRequest"]["headRevision"], reviewed);
        if matches!(kind, "abbreviated" | "different-heads") {
            receipt = stored;
            for field in ["pullRequest", "branch", "worktree"] {
                receipt[field]["headRevision"] = json!(&reviewed[..7]);
            }
            if kind == "different-heads" {
                receipt["branch"]["headRevision"] = json!(&base[..7]);
            }
            fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        }
        commit_all(&root, "commit synthetic provider observation");
        match kind {
            "detached" | "detached-without-default" => {
                git(&root, &["checkout", "--detach", "-q"]);
            }
            "detached-merge" => {
                git(&root, &["checkout", "-qb", "fixture-tested-base", base]);
                git(
                    &root,
                    &[
                        "merge",
                        "--no-ff",
                        "-qm",
                        "test the verified provider source",
                        branch,
                    ],
                );
                git(&root, &["checkout", "--detach", "-q"]);
            }
            "post-finalization-drift" => {
                fs::write(
                    root.join("follow-up.txt"),
                    "ordinary implementation follow-up",
                )
                .unwrap();
                commit_all(&root, "record fixture drift");
            }
            _ => {}
        }
        if kind == "detached-without-default" {
            git(
                &root,
                &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
            );
        }
        let bytes = fs::read(&path).unwrap();
        let PromotionRead::Native(projected) =
            ordinary_archived_governance_inventory(&root, "9.8.7").unwrap()
        else {
            panic!("{kind}: expected a native report");
        };
        let report = &projected["ordinaryAttachedReport"];
        assert_eq!(
            governance_inventory_record(report, id)["lifecycleState"],
            expected,
            "{kind}: {report:#}"
        );
        let findings = report["findings"].as_array().unwrap();
        if expected == "awaiting_merge_close" {
            assert!(findings.is_empty(), "{kind}: {report:#}");
            assert_eq!(
                governance_inventory_record(report, id)["decisionPath"],
                finalize
            );
        } else {
            assert!(
                findings
                    .iter()
                    .any(|finding| finding["code"] == "invalid_premerge_finalize"),
                "{kind}: {report:#}"
            );
        }
        assert_eq!(
            fs::read(path).unwrap(),
            bytes,
            "{kind}: read-only observation"
        );
    }
}

#[test]
fn ordinary_archive_governance_keeps_the_selected_successor() {
    if ran_local_archive_fixture_child("ordinary_archive_governance_keeps_the_selected_successor") {
        return;
    }
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    for (archived, successor_closed, independent_close) in [
        (false, false, false),
        (false, false, true),
        (true, false, true),
        (true, true, true),
    ] {
        let (directory, predecessor, successor) = native_recovery_fixture(
            "WI-918022-v9-8-7-predecessor",
            "WI-918022-v9-8-7-successor",
            archived,
            true,
            None,
            &["src/**"],
            (independent_close.then_some(true), &[]),
        );
        let root = directory
            .path()
            .canonicalize()
            .expect("canonical fixture root");
        if archived && !successor_closed {
            fs::remove_file(root.join(format!(".ai/decisions/{successor}.close.json")))
                .expect("observe a verified archived successor before close");
        }
        write_governance_fixture_documents(&root, &[&predecessor, &successor]);
        let recovery = format!(".ai/decisions/{predecessor}.recovery.json");
        let successor_evidence = format!(".ai/evidence/{successor}.verification.json");
        for (page, implemented, recovered, pending, active) in [
            (
                PARITY_PAGES[0],
                "Implemented",
                "Recovered",
                "In progress",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "已实现",
                "已恢复",
                "进行中",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "実装済み",
                "復旧済み",
                "進行中",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let parent_status = if successor_closed {
                recovered
            } else if independent_close {
                implemented
            } else {
                pending
            };
            let child_status = if successor_closed {
                implemented
            } else {
                active
            };
            fs::write(
                root.join(page),
                format!(
                    "| {predecessor} | {parent_status} | `.ai/evidence/{predecessor}.verification.json` `.ai/decisions/{predecessor}.close.json` `{recovery}` |\n\
                     | {successor} | {child_status} | `.ai/work-items/archive/{successor}.contract.json` `{successor_evidence}` `.ai/decisions/{successor}.finalize.json` `.ai/decisions/{successor}.close.json` |\n"
                ),
            )
            .expect("write parity rows for the exact Work Item IDs");
        }

        let report =
            || match cockpit_repository::ordinary_archived_governance_inventory(&root, "9.8.7")
                .expect("read the registered local archive scope")
            {
                cockpit_repository::PromotionRead::Native(mut projection) => {
                    projection["ordinaryAttachedReport"].take()
                }
                cockpit_repository::PromotionRead::Legacy(reason) => {
                    panic!("current archive fixture reached legacy fallback: {reason}")
                }
            };
        let result = report();
        let findings = result["findings"].as_array().expect("governance findings");
        if archived && !successor_closed {
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == successor
                        && finding["code"] == "missing_terminal_decision"
                }),
                "{result:#}"
            );
            assert!(
                findings
                    .iter()
                    .all(|finding| finding["workItemId"] != predecessor),
                "{result:#}"
            );
        } else {
            assert!(findings.is_empty(), "{result:#}");
        }
        let parent = governance_inventory_record(&result, &predecessor);
        if successor_closed {
            assert_eq!(parent["lifecycleState"], "recovered");
            assert_eq!(parent["decisionPath"], recovery);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                "closed"
            );

            fs::remove_file(root.join(&successor_evidence))
                .expect("omit the successor verification record");
            let incomplete = report();
            assert_eq!(
                governance_inventory_record(&incomplete, &predecessor)["lifecycleState"],
                "closure_invalid"
            );
            assert_eq!(
                governance_inventory_record(&incomplete, &successor)["lifecycleState"],
                "closure_invalid"
            );
            let findings = incomplete["findings"].as_array().expect("findings");
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == predecessor
                        && finding["code"] == "invalid_ordinary_successor_lineage"
                }),
                "{incomplete:#}"
            );
            assert!(
                findings.iter().any(|finding| {
                    finding["workItemId"] == successor && finding["code"] == "missing_evidence"
                }),
                "{incomplete:#}"
            );
        } else if independent_close {
            assert_eq!(parent["lifecycleState"], "closed");
            assert_eq!(parent["pendingSuccessorWorkItemId"], successor);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                if archived {
                    "closure_missing"
                } else {
                    "prearchive_parity_registered"
                }
            );

            let archive = format!(".ai/work-items/archive/{predecessor}");
            let evidence = format!(".ai/evidence/{predecessor}.verification.json");
            let finalize = format!(".ai/decisions/{predecessor}.finalize.json");
            let close = format!(".ai/decisions/{predecessor}.close.json");
            for (page, conditional) in PARITY_PAGES.into_iter().zip([
                "In progress → Implemented after verified close",
                "进行中 → 验证关闭后已实现",
                "進行中 → 検証済みクローズ後に実装済み",
            ]) {
                let path = root.join(page);
                let ledger = fs::read_to_string(&path).unwrap();
                let (_, child_row) = ledger.split_once('\n').unwrap();
                fs::write(&path, format!(
                    "| {predecessor} | {conditional} | `{archive}.contract.json` `{evidence}` `{finalize}` `{close}` |\n{child_row}"
                )).unwrap();
            }
            commit_all(&root, "record a late conditional parity entry");
            let before = PARITY_PAGES.map(|page| fs::read(root.join(page)).unwrap());
            let late = report();
            let parent = governance_inventory_record(&late, &predecessor);
            assert_eq!(parent["lifecycleState"], "closed", "{late:#}");
            assert_eq!(parent["pendingSuccessorWorkItemId"], successor);
            let mut paths: Vec<_> = late["findings"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|finding| {
                    finding["workItemId"] == predecessor
                        && finding["code"] == "stale_prearchive_parity_registration"
                        && finding["severity"] == "error"
                })
                .map(|finding| finding["path"].as_str().unwrap())
                .collect();
            paths.sort_unstable();
            let mut expected_paths = PARITY_PAGES;
            expected_paths.sort_unstable();
            assert_eq!(paths, expected_paths, "{late:#}");
            assert_eq!(
                PARITY_PAGES.map(|page| fs::read(root.join(page)).unwrap()),
                before
            );
            let evidence_path = root.join(&evidence);
            fs::write(&evidence_path, b"{").expect("invalidate predecessor verification JSON");
            let invalid = report();
            let parent = governance_inventory_record(&invalid, &predecessor);
            assert_eq!(parent["lifecycleState"], "closure_invalid", "{invalid:#}");
            assert!(parent.get("pendingSuccessorWorkItemId").is_none());
            assert!(
                invalid["findings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|finding| {
                        finding["workItemId"] == predecessor
                            && finding["code"] == "invalid_evidence"
                            && finding["path"] == evidence
                            && finding["severity"] == "error"
                    }),
                "{invalid:#}"
            );
            assert_eq!(fs::read(evidence_path).unwrap(), b"{");
        } else {
            assert_eq!(parent["lifecycleState"], "awaiting_successor_close");
            assert_eq!(parent["decisionPath"], recovery);
            assert_eq!(
                governance_inventory_record(&result, &successor)["lifecycleState"],
                "prearchive_parity_registered"
            );

            let canonical_receipt = root.join(&recovery);
            let mut previous: Value =
                serde_json::from_slice(&fs::read(&canonical_receipt).unwrap()).unwrap();
            previous["decidedAt"] = json!("2026-08-27T23:59:59Z");
            let write_previous = |receipt: &Value| {
                let digest = cockpit_protocol::digest_json(receipt).unwrap();
                let path = root.join(format!(
                    ".ai/decisions/{predecessor}.recovery.{}.json",
                    digest.as_str().strip_prefix("sha256:").unwrap()
                ));
                fs::write(&path, serde_json::to_vec(receipt).unwrap()).unwrap();
                path
            };
            let duplicate = write_previous(&previous);
            let repeated = report();
            assert_eq!(repeated["findings"], json!([]), "{repeated:#}");
            assert_eq!(
                governance_inventory_record(&repeated, &predecessor)["decisionPath"],
                recovery
            );
            assert_eq!(
                governance_inventory_record(&repeated, &predecessor)["lifecycleState"],
                "awaiting_successor_close"
            );
            fs::remove_file(duplicate).unwrap();

            previous["authoritySource"] = json!("different-fixture-authority");
            let different = write_previous(&previous);
            let unresolved = native_governance_archive_projection(&root);
            assert!(
                unresolved.get("ordinaryAttachedReport").is_none(),
                "{unresolved:#}"
            );
            fs::remove_file(different).unwrap();

            let assert_invalid_binding = || {
                let failed = report();
                assert_eq!(
                    governance_inventory_record(&failed, &predecessor)["lifecycleState"],
                    "closure_invalid"
                );
                assert!(
                    failed["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| {
                            finding["workItemId"] == predecessor
                                && finding["code"] == "invalid_recovery_successor_binding"
                                && finding["path"] == recovery
                                && finding["severity"] == "error"
                        }),
                    "{failed:#}"
                );
            };
            let contract_path =
                root.join(format!(".ai/work-items/active/{successor}.contract.json"));
            let contract_bytes = fs::read(&contract_path).expect("bound successor Contract");
            let mut contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
            let other_repository = tempfile::tempdir().expect("independent fixture repository");
            contract["repositoryId"] = json!(repository_id(other_repository.path()));
            fs::write(&contract_path, serde_json::to_vec(&contract).unwrap()).unwrap();
            assert_invalid_binding();
            fs::write(&contract_path, contract_bytes).unwrap();

            let decision_path = root.join(&recovery);
            let mut decision: Value =
                serde_json::from_slice(&fs::read(&decision_path).unwrap()).unwrap();
            let absolute_label = root.join("successor-label");
            assert!(absolute_label.is_absolute());
            decision["successorWorkItemId"] = json!(absolute_label);
            fs::write(&decision_path, serde_json::to_vec(&decision).unwrap()).unwrap();
            assert_invalid_binding();
        }
    }
}

fn integrated_retirement_fixture(root: &std::path::Path, id: &str) -> Value {
    use cockpit_protocol::ActiveWorkItemRetirementRequest;
    use cockpit_repository::retire_active_work_item_with_runtime;

    start_work_item_with_options(
        root,
        id,
        "retire an integrated item",
        "record retirement without claiming verification",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["retirement records the disposition".into()],
            ..Default::default()
        },
    )
    .expect("start retirement fixture");
    retire_active_work_item_with_runtime(
        root,
        id,
        &ActiveWorkItemRetirementRequest {
            schema_version: 1,
            decision_id: "work-item-retirement".into(),
            disposition: "integrated".into(),
            successor_work_item_id: None,
            actor: "human:test".into(),
            authority_source: "explicit-user-authorization".into(),
            reason: "the changes are already on the base".into(),
            repository_id: None,
            contract_digest: None,
            summary_digest: None,
            repository_snapshot_digest: None,
        },
        &runtime(),
    )
    .expect("record retirement")
}

#[test]
fn ordinary_governance_checks_standalone_integrated_retirement() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let directory = repository();
    let root = directory.path();
    let id = "WI-918025-v9-8-7-integrated";
    let receipt = integrated_retirement_fixture(root, id);
    write_governance_fixture_documents(root, &[id]);
    let relative = format!(".ai/decisions/{id}.retirement.json");
    let receipt_path = root.join(&relative);
    for (page, status) in PARITY_PAGES
        .into_iter()
        .zip(["Retired", "已退役", "Retired"])
    {
        fs::write(
            root.join(page),
            format!("| {id} | {status} | `{relative}` `not_verified` |\n"),
        )
        .expect("write retirement parity");
    }

    let report = native_governance_archive_report(root);
    let row = governance_inventory_record(&report, id);
    assert_eq!(row["lifecycleState"], "retired", "{report:#}");
    assert_eq!(row["decisionPath"], relative);
    assert_eq!(report["findings"], json!([]), "{report:#}");

    let assert_finding = |code| {
        let report = native_governance_archive_report(root);
        assert!(
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| {
                    finding["workItemId"] == id
                        && finding["code"] == code
                        && finding["severity"] == "error"
                }),
            "{report:#}"
        );
    };
    fs::remove_file(&receipt_path).expect("remove fixture receipt");
    assert_finding("missing_retirement_receipt");

    let mut invalid = receipt;
    invalid["verificationClaim"] = json!("verified");
    fs::write(&receipt_path, serde_json::to_vec(&invalid).unwrap())
        .expect("write mismatched fixture receipt");
    assert_finding("invalid_retirement_receipt");
}

#[test]
fn ordinary_archive_governance_preserves_pending_supersession_in_all_parity_ledgers() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    let (directory, predecessor, successor) = native_recovery_fixture_with_ids(
        "WI-918023-v9-8-7-superseded",
        "WI-918024-v9-8-7-pending",
        false,
        false,
        None,
        &["src/**"],
    );
    let root = directory
        .path()
        .canonicalize()
        .expect("canonical fixture root");
    let original = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let mut decision: cockpit_protocol::RecoveryDecisionReceipt =
        serde_json::from_slice(&fs::read(original).expect("selected recovery receipt"))
            .expect("parse recovery receipt");
    decision.decision = "supersede".into();
    decision.decided_at = "2026-08-28T00:02:00Z".into();
    record_recovery_decision(
        &root,
        &predecessor,
        &serde_json::to_value(decision).expect("encode supersession request"),
        &runtime(),
    )
    .expect("record ordinary supersession");
    archive_work_item_with_runtime(&root, &predecessor, &runtime())
        .expect("archive superseded predecessor");
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/archive/{predecessor}.archive.json")))
            .expect("archived predecessor"),
    )
    .expect("archive manifest");
    let selected = manifest["supersessionDecisionPath"]
        .as_str()
        .expect("selected supersession");
    let mut earlier: Value =
        serde_json::from_slice(&fs::read(root.join(selected)).expect("selected receipt bytes"))
            .expect("selected receipt JSON");
    earlier["decidedAt"] = json!("2026-08-28T00:01:00Z");
    let digest = cockpit_protocol::digest_json(&earlier).unwrap();
    fs::write(
        root.join(format!(
            ".ai/decisions/{predecessor}.recovery.{}.json",
            digest.as_str().strip_prefix("sha256:").unwrap()
        )),
        serde_json::to_vec(&earlier).unwrap(),
    )
    .expect("write earlier supersession for the same bound successor");
    write_governance_fixture_documents(&root, &[&predecessor, &successor]);
    let write_parity = |premature_terminal| {
        for (page, pending, terminal, active) in [
            (
                PARITY_PAGES[0],
                "In progress",
                "Recovered",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "进行中",
                "已恢复",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "進行中",
                "復旧済み",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let parent_status = if premature_terminal {
                terminal
            } else {
                pending
            };
            fs::write(root.join(page), format!(
                "| {predecessor} | {parent_status} | `.ai/evidence/{predecessor}.verification.json` `{selected}` |\n\
                 | {successor} | {active} | `.ai/work-items/archive/{successor}.contract.json` `.ai/evidence/{successor}.verification.json` `.ai/decisions/{successor}.finalize.json` `.ai/decisions/{successor}.close.json` |\n"
            )).expect("write localized parity for the bound successor");
        }
    };
    for premature_terminal in [false, true] {
        write_parity(premature_terminal);
        let report = native_governance_archive_report(&root);
        let parent = governance_inventory_record(&report, &predecessor);
        assert_eq!(
            parent["lifecycleState"], "awaiting_successor_close",
            "{report:#}"
        );
        assert_eq!(parent["decisionPath"], selected);
        assert!(parent.get("recoveredPredecessorProjection").is_none());
        assert_eq!(
            governance_inventory_record(&report, &successor)["lifecycleState"],
            "prearchive_parity_registered"
        );
        let stale = report["findings"]
            .as_array()
            .expect("governance findings")
            .iter()
            .filter(|finding| {
                finding["workItemId"] == predecessor && finding["code"] == "stale_parity_status"
            })
            .count();
        assert_eq!(stale, if premature_terminal { 3 } else { 0 }, "{report:#}");
    }
}

fn assert_retired_successor_governance(
    root: &std::path::Path,
    predecessor: &str,
    retired: &str,
    replacement: &str,
) {
    use cockpit_verification::parity_inputs::PARITY_PAGES;

    write_governance_fixture_documents(root, &[predecessor, replacement]);
    let retirement = format!(".ai/decisions/{retired}.retirement.json");
    let retired_evidence = format!(".ai/evidence/{retired}.verification.json");
    for misleading in [false, true] {
        for (page, closed, replaced, active) in [
            (
                PARITY_PAGES[0],
                "Implemented",
                "Replaced",
                "In progress → Implemented after verified close",
            ),
            (
                PARITY_PAGES[1],
                "已实现",
                "已替代",
                "进行中 → 验证关闭后已实现",
            ),
            (
                PARITY_PAGES[2],
                "実装済み",
                "Replaced",
                "進行中 → 検証済みクローズ後に実装済み",
            ),
        ] {
            let claim = if misleading {
                retired_evidence.as_str()
            } else {
                "not_verified"
            };
            fs::write(root.join(page), format!(
                "| {predecessor} | {closed} | `.ai/evidence/{predecessor}.verification.json` `.ai/decisions/{predecessor}.close.json` |\n\
                 | {retired} | {replaced} | `{retirement}` `{claim}` |\n\
                 | {replacement} | {active} | `.ai/work-items/archive/{replacement}.contract.json` `.ai/evidence/{replacement}.verification.json` `.ai/decisions/{replacement}.finalize.json` `.ai/decisions/{replacement}.close.json` |\n"
            )).expect("write localized retirement ledger with role-specific evidence");
        }
        let root = root.canonicalize().unwrap();
        let observed = cockpit_repository::ordinary_archived_governance_inventory(&root, "9.8.7")
            .expect("read the local archive gate for the verified retirement");
        let cockpit_repository::PromotionRead::Native(mut observed) = observed else {
            panic!("an independently verified retirement must not require the legacy gate");
        };
        let report = observed["ordinaryAttachedReport"].take();
        let parent = governance_inventory_record(&report, predecessor);
        assert_eq!(parent["lifecycleState"], "closed", "{report:#}");
        assert_eq!(parent["retiredSuccessorWorkItemId"], retired);
        let retired_row = governance_inventory_record(&report, retired);
        assert_eq!(retired_row["lifecycleState"], "replaced");
        assert_eq!(retired_row["decisionPath"], retirement);
        let findings = report["findings"].as_array().expect("governance findings");
        assert!(
            findings
                .iter()
                .all(|finding| finding["workItemId"] != predecessor),
            "{report:#}"
        );
        for code in [
            "missing_retirement_not_verified_projection",
            "retirement_projection_claims_verification_evidence",
        ] {
            assert_eq!(
                findings
                    .iter()
                    .filter(|finding| finding["workItemId"] == retired && finding["code"] == code)
                    .count(),
                if misleading { 3 } else { 0 },
                "{report:#}"
            );
        }
        assert!(
            !findings
                .iter()
                .any(|finding| finding["workItemId"] == retired
                    && finding["code"] == "missing_evidence"),
            "{report:#}"
        );
    }
}

#[test]
fn current_protocol_ordinary_successor_cli_matches_native_lineage() {
    if ran_local_archive_fixture_child(
        "current_protocol_ordinary_successor_cli_matches_native_lineage",
    ) {
        return;
    }
    use cockpit_protocol::ActiveWorkItemRetirementRequest;
    use cockpit_repository::{
        ordinary_successor_state::{OrdinarySuccessorState, read_direct_lineage},
        retire_active_work_item_with_runtime,
    };
    let external_citations: &[&str] = &[
        "https://example.invalid/historical-pr",
        "https://example.invalid/historical-run",
    ];
    for (expected, citations) in [
        (Some(OrdinarySuccessorState::Pending), &[][..]),
        (Some(OrdinarySuccessorState::Closed), &[][..]),
        (Some(OrdinarySuccessorState::Retired), &[][..]),
        (Some(OrdinarySuccessorState::Retired), external_citations),
        (None, &[][..]),
    ] {
        let (directory, predecessor, successor) = native_recovery_fixture(
            "WI-918019-v9-8-7-ORDINARY-PREDECESSOR",
            "WI-918020-v9-8-7-ORDINARY-SUCCESSOR",
            matches!(expected, Some(OrdinarySuccessorState::Closed) | None),
            true,
            None,
            &["src/**"],
            (Some(expected.is_some()), citations),
        );
        let root = directory.path();
        let retirement_successor = "WI-918021-RETIREMENT-SUCCESSOR";
        if expected == Some(OrdinarySuccessorState::Retired) {
            let read_active = |suffix: &str| -> Value {
                serde_json::from_slice(
                    &fs::read(
                        root.join(format!(".ai/work-items/active/{successor}.{suffix}.json")),
                    )
                    .unwrap(),
                )
                .unwrap()
            };
            let contract = read_active("contract");
            let summary = read_active("summary");
            let recovery = json!({
                "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "successor",
                "workItemId": successor, "predecessorWorkItemId": successor,
                "repositoryId": repository_id(root),
                "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
                "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
                "successorWorkItemId": retirement_successor,
                "runtimeVersion": runtime().runtime_version, "runtimeDigest": runtime().runtime_digest,
                "actor": "human:test", "authoritySource": "explicit-user-authorization",
                "reason": "isolated replacement fixture", "evidenceRefs": [], "policyRefs": [],
                "decidedAt": "2026-09-21T00:00:00Z", "resumeCondition": "activate the bound successor"
            });
            record_recovery_decision(root, &successor, &recovery, &runtime())
                .expect("record replacement");
            let request = ActiveWorkItemRetirementRequest {
                schema_version: 1,
                decision_id: "work-item-retirement".into(),
                disposition: "replaced".into(),
                successor_work_item_id: Some(retirement_successor.into()),
                actor: "human:test".into(),
                authority_source: "explicit-user-authorization".into(),
                reason: "isolated replacement fixture".into(),
                repository_id: None,
                contract_digest: None,
                summary_digest: None,
                repository_snapshot_digest: None,
            };
            retire_active_work_item_with_runtime(root, &successor, &request, &runtime())
                .expect("retire isolated successor");
        }
        let edge = format!(".ai/decisions/{predecessor}.recovery.json");
        let recorded: Value = serde_json::from_slice(&fs::read(root.join(&edge)).unwrap()).unwrap();
        let references = recorded["evidenceRefs"].as_array().unwrap();
        for citation in citations {
            assert!(references.contains(&json!(citation)));
        }
        assert!(references.contains(&json!(format!(".ai/decisions/{predecessor}.close.json"))));
        let read = || {
            read_direct_lineage(
                root,
                &predecessor,
                &repository_id(root).to_string(),
                std::path::Path::new(&edge),
            )
        };
        let native_cli = || {
            let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let output = Command::new(env!("CARGO"))
                .current_dir(&workspace)
                .args([
                    "run",
                    "--quiet",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-repository",
                    "--bin",
                    "cockpit-ordinary-lineage",
                    "--",
                ])
                .arg(root)
                .arg(&predecessor)
                .arg(repository_id(root).to_string())
                .arg(&edge)
                .output()
                .unwrap();
            if output.status.success() {
                serde_json::from_slice::<Value>(&output.stdout).unwrap()
            } else {
                Value::Null
            }
        };
        let expected_legacy = expected.map(|state| {
            json!([
                match state {
                    OrdinarySuccessorState::Pending => "pending",
                    OrdinarySuccessorState::Closed => "closed",
                    OrdinarySuccessorState::Retired => "retired",
                },
                successor
            ])
        });
        assert_eq!(native_cli(), expected_legacy.unwrap_or(Value::Null));
        let observed = read();
        assert_eq!(observed, Ok(expected));
        if expected == Some(OrdinarySuccessorState::Retired) {
            assert_retired_successor_governance(
                root,
                &predecessor,
                &successor,
                retirement_successor,
            );
        }
        eprintln!("current protocol native lineage: {expected:?}");
        if expected == Some(OrdinarySuccessorState::Pending) {
            let summary = root.join(format!(".ai/work-items/active/{successor}.summary.json"));
            let original = fs::read(&summary).unwrap();
            let mut foreign: Value = serde_json::from_slice(&original).unwrap();
            foreign["predecessorWorkItemId"] = json!("WI-918099-FOREIGN");
            let negative = serde_json::to_vec(&foreign).unwrap();
            fs::write(&summary, &negative).unwrap();
            let rejected = read();
            assert!(
                rejected.as_ref().err().is_some_and(
                    |error| error.contains("reciprocal successor Contract and summary")
                ),
                "{rejected:?}"
            );
            assert_eq!(fs::read(&summary).unwrap(), negative);
            assert_eq!(native_cli(), Value::Null);
            eprintln!("current protocol native lineage rejects mismatched binding");
            fs::write(&summary, original).unwrap();
            assert_eq!(read(), Ok(Some(OrdinarySuccessorState::Pending)));
        }
    }
}
