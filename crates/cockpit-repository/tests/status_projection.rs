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

include!("status_projection/status_index.rs");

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
fn amended_material_recovery_needs_current_facts_but_no_blocked_outcome_marker() {
    let directory = blocked_material_amendment_fixture();
    let root = directory.path();
    let id = "WI-STATUS-BLOCKED-MATERIAL-AMENDMENT";
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{id}.outcome.json"));
    fs::remove_file(&outcome_path).unwrap();
    let summary_path = active.join(format!("{id}.summary.json"));
    let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    for key in ["outcomeState", "failedGate", "recoveryCondition"] {
        summary.as_object_mut().unwrap().remove(key);
    }
    fs::write(&summary_path, serde_json::to_vec(&summary).unwrap()).unwrap();

    let before = work_item_status_snapshot_with_runtime(root, id, &runtime()).unwrap();
    assert!(before.blocking);
    assert!(
        !before
            .safe_actions
            .contains(&"record_material_review_decision".into())
    );
    assert!(!before.safe_actions.contains(&"run_verification".into()));
    record_human_preflight_review(root, id);
    let status = work_item_status_snapshot_with_runtime(root, id, &runtime()).unwrap();
    assert!(
        status
            .safe_actions
            .contains(&"record_material_review_decision".into()),
        "{status:#?}"
    );
    assert!(!status.safe_actions.contains(&"run_verification".into()));
    assert!(!status.safe_actions.contains(&"finish".into()));
    assert!(!outcome_path.exists());
    let outcome = cockpit_repository::outcome_v2_with_runtime(root, id, &runtime()).unwrap();
    assert!(
        !outcome
            .unknowns
            .iter()
            .any(|reason| reason == "lifecycle_gate_failed")
    );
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
    } else if case == "forged_outcome" {
        assert!(
            status.safe_actions.contains(&"run_preflight".into()),
            "{status:#?}"
        );
        require_current_action_admission(root, id, "run_preflight", &runtime())
            .expect("the independently bound preflight refresh is not controlled by display JSON");
    } else if case == "dirty_source" {
        assert!(
            status
                .effective_unknowns
                .contains(&"material_candidate_not_committed".into()),
            "{status:#?}"
        );
        assert!(!status.safe_actions.contains(&"run_preflight".into()));
        assert!(
            status
                .safe_actions
                .contains(&"preserve_local_candidate".into())
        );
        assert_eq!(
            status
                .action_explanation
                .as_ref()
                .and_then(|view| view.recommended_action.as_deref()),
            Some("preserve_local_candidate")
        );
        require_current_action_admission(root, id, "run_preflight", &runtime())
            .expect_err("dirty source cannot be refreshed until it is safely handled");
        require_current_action_admission(root, id, "preserve_local_candidate", &runtime())
            .expect("preserve-only exit is admitted without expanding authority");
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

fn finish_ordinary_for_close(directory: &std::path::Path, work_item_id: &str) {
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
}

fn complete_ordinary_archive(
    directory: &std::path::Path,
    work_item_id: &str,
    commit_archive: bool,
) {
    finish_ordinary_for_close(directory, work_item_id);
    let current_runtime = runtime();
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
fn ordinary_close_status_requires_archive_bytes_in_head() {
    let work_item_id = "WI-STATUS-ORDINARY-COMMITTED-ARCHIVE";
    let directory = prepare_ordinary_archive(work_item_id, false);
    let root = directory.path();
    let runtime = runtime();
    let assert_pending = || {
        let status = work_item_status_snapshot_with_runtime(root, work_item_id, &runtime)
            .expect("archive status");
        assert!(
            !status
                .safe_actions
                .iter()
                .any(|action| action == "close_after_review"),
            "status must not advertise close before the exact archive is in HEAD"
        );
        assert!(
            status
                .blockers
                .iter()
                .any(|code| code == "ordinary_close_archive_not_in_head")
        );
    };
    assert_pending();
    git(root, &["add", ".ai/work-items/archive"]);
    assert_pending();
    commit_all(root, "commit the exact ordinary archive");
    let status = work_item_status_snapshot_with_runtime(root, work_item_id, &runtime)
        .expect("committed archive status");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "close_after_review")
    );
    let manifest = root.join(format!(
        ".ai/work-items/archive/{work_item_id}.archive.json"
    ));
    let original = fs::read(&manifest).expect("read archive manifest");
    let mut changed = original.clone();
    changed.push(b' ');
    fs::write(&manifest, changed).expect("change archive bytes without changing its JSON");
    assert_pending();
    fs::write(&manifest, original).expect("restore committed archive bytes");
    close_work_item_with_structured_decision_and_runtime(
        root,
        work_item_id,
        &approved_decision(work_item_id),
        &runtime,
    )
    .expect("close reuses the existing archive commit");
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

    assert!(
        error
            .to_string()
            .contains("ordinary_close_archive_not_in_head")
    );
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
    assert!(
        failed_status
            .safe_actions
            .iter()
            .any(|action| action == "cleanup_auxiliary_resources")
    );
    assert!(linked_path.is_dir(), "status must not remove a worktree");

    let bound_head = git(&linked_path, &["rev-parse", "HEAD"]);
    git(&linked_path, &["switch", "--detach", &bound_head]);
    commit_all(&linked_path, "record close and failed cleanup observation");
    let close_head = git(&linked_path, &["rev-parse", "HEAD"]);
    git(primary.path(), &["merge", "--ff-only", &close_head]);
    let target_ref = "refs/heads/feature/ordinary-cleanup";
    let expected_binding: Digest = failed["bindingDigest"]
        .as_str()
        .expect("binding digest")
        .parse()
        .expect("valid digest");

    git(&linked_path, &["switch", "feature/ordinary-cleanup"]);
    let unique_evidence = linked_path.join("unpreserved.txt");
    std::fs::write(&unique_evidence, b"unpreserved original").unwrap();
    let held = cockpit_repository::resume_ordinary_cleanup_with_caller(
        primary.path(),
        work_item_id,
        &expected_binding,
        &runtime(),
        None,
    )
    .expect("record an authorized cleanup hold against the original Work Item");
    assert_eq!(held.result.state, "failed");
    assert!(
        held.result
            .failure_codes
            .iter()
            .any(|code| code == "worktree_unpreserved_files")
    );
    assert_eq!(
        std::fs::read(&unique_evidence).unwrap(),
        b"unpreserved original"
    );
    assert_eq!(git(primary.path(), &["rev-parse", target_ref]), bound_head);
    let repeated_hold = cockpit_repository::resume_ordinary_cleanup_with_caller(
        primary.path(),
        work_item_id,
        &expected_binding,
        &runtime(),
        None,
    )
    .expect("the same pending state does not produce another receipt");
    assert_eq!(held, repeated_hold);

    std::fs::remove_file(unique_evidence).unwrap();
    git(primary.path(), &["worktree", "remove", &linked_path_text]);

    let other_binding = Digest::sha256_bytes(b"different cleanup binding");
    assert!(
        cockpit_repository::resume_ordinary_cleanup_with_caller(
            primary.path(),
            work_item_id,
            &other_binding,
            &runtime(),
            None,
        )
        .expect_err("unapproved binding never reaches the executor")
        .to_string()
        .contains("approval")
    );
    assert_eq!(git(primary.path(), &["rev-parse", target_ref]), bound_head);

    git(
        primary.path(),
        &["update-ref", target_ref, &close_head, &bound_head],
    );
    assert!(
        cockpit_repository::resume_ordinary_cleanup_with_caller(
            primary.path(),
            work_item_id,
            &expected_binding,
            &runtime(),
            None,
        )
        .is_err()
    );
    assert_eq!(git(primary.path(), &["rev-parse", target_ref]), close_head);
    git(
        primary.path(),
        &["update-ref", target_ref, &bound_head, &close_head],
    );

    let verified = cockpit_repository::resume_ordinary_cleanup_with_caller(
        primary.path(),
        work_item_id,
        &expected_binding,
        &runtime(),
        None,
    )
    .expect("resume after interrupted worktree removal");
    let replay = cockpit_repository::resume_ordinary_cleanup_with_caller(
        primary.path(),
        work_item_id,
        &expected_binding,
        &runtime(),
        None,
    )
    .expect("resume without repeating side effects");
    assert_eq!(verified, replay);
    let verified = serde_json::to_value(verified).expect("verified cleanup receipt JSON");
    assert_eq!(verified["result"]["state"], "verified");
    assert_eq!(verified["sequence"], 3);
    let status = work_item_status_snapshot_with_runtime(primary.path(), work_item_id, &runtime())
        .expect("verified cleanup status");
    assert_eq!(status.lifecycle_phase, "closed");
    assert_eq!(status.verification, "verified");
    assert_eq!(status.completion_domains["workResult"], "verified");
    assert_eq!(status.completion_domains["resourceCleanup"], "verified");
    assert_eq!(status.completion_domains["closure"], "closed");
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "cleanup_auxiliary_resources")
    );
}

#[test]
fn ordinary_cleanup_continues_after_exact_normal_topic_close_commit_lands() {
    let id = "WI-STATUS-ORDINARY-REAL-LANDING";
    let runtime = runtime();
    let primary = repository();
    let root = primary.path();
    git(root, &["branch", "-m", "main"]);
    commit_all(root, "commit attached local profile");
    assert!(git(root, &["remote"]).is_empty());
    cockpit_repository::refresh_local_cleanup_discovery(root).expect("prime primary backfill");

    let sibling = tempfile::tempdir().expect("private linked worktree fixtures");
    let original = sibling.path().join("original");
    let topic = "topic/ordinary-close";
    git(
        root,
        &[
            "worktree",
            "add",
            "-qb",
            topic,
            original.to_str().unwrap(),
            "main",
        ],
    );
    finish_ordinary_for_close(&original, id);

    let live_path = root.join(".git/cockpit-cleanup-live-v1");
    fs::create_dir_all(&live_path).expect("existing discovery lane");
    let publisher =
        fs::File::create(live_path.join("publisher.lock")).expect("discovery publisher lock");
    publisher.lock().expect("hold discovery publisher");
    let archived = archive_work_item_with_runtime(&original, id, &runtime)
        .expect("only discovery was busy, so canonical archive must succeed");
    assert_eq!(archived.state, "archived");
    assert_eq!(
        serde_json::to_value(&archived).unwrap()["cleanupDiscovery"],
        "pending_reindex_after_primary_commit"
    );
    assert!(!live_path.join("published").exists());
    commit_all(&original, "commit ordinary archive");
    let bound_head = git(&original, &["rev-parse", "HEAD"]);

    let closed = close_work_item_with_structured_decision_and_runtime(
        &original,
        id,
        &approved_decision(id),
        &runtime,
    )
    .expect("authorized ordinary close");
    assert_eq!(closed.state, "closed");
    let close_path = format!(".ai/decisions/{id}.close.json");
    let close_bytes = fs::read(original.join(&close_path)).expect("canonical close");
    let close: Value = serde_json::from_slice(&close_bytes).expect("close decision JSON");
    assert_eq!(close["ordinaryCleanupBinding"]["headRevision"], bound_head);

    git(&original, &["add", "--", &close_path]);
    git(
        &original,
        &[
            "-c",
            "user.name=Status Test",
            "-c",
            "user.email=status@example.invalid",
            "commit",
            "-qm",
            "commit only the approved close on the ordinary topic",
        ],
    );
    assert_eq!(git(&original, &["branch", "--show-current"]), topic);
    let topic_head = git(&original, &["rev-parse", "HEAD"]);
    assert_ne!(bound_head, topic_head);
    assert_eq!(git(&original, &["rev-parse", "HEAD^"]), bound_head);
    assert_eq!(
        git(
            &original,
            &["status", "--porcelain", "--untracked-files=all"]
        ),
        "",
        "the ordinary topic has no uncommitted tracked or untracked source"
    );
    assert_eq!(
        git(
            &original,
            &["diff", "--name-status", &bound_head, &topic_head]
        ),
        format!("A\t{close_path}"),
    );

    git(root, &["merge", "--ff-only", topic]);
    assert_eq!(git(root, &["rev-parse", "HEAD"]), topic_head);
    git(root, &["merge-base", "--is-ancestor", &bound_head, "HEAD"]);
    for relative in [
        close_path.clone(),
        format!(".ai/work-items/archive/{id}.archive.json"),
        format!(".ai/work-items/archive/{id}.contract.json"),
    ] {
        assert_eq!(
            git(root, &["rev-parse", &format!("HEAD:{relative}")]),
            git(root, &["rev-parse", &format!("{topic}:{relative}")]),
            "exact canonical evidence at primary HEAD: {relative}"
        );
        assert_eq!(
            fs::read(root.join(&relative)).unwrap(),
            fs::read(original.join(&relative)).unwrap()
        );
    }
    assert!(cockpit_repository::local_cleanup_discovery_needs_refresh(
        root
    ));

    let next = sibling.path().join("next");
    git(
        root,
        &[
            "worktree",
            "add",
            "-qb",
            "topic/next",
            next.to_str().unwrap(),
            "main",
        ],
    );
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["continue new work with no provider".into()],
        ..WorkItemStartOptions::default()
    };
    let mut declaration = cockpit_repository::WorkItemStartDeclaration {
        work_item_id: "WI-STATUS-ORDINARY-NEXT-START",
        intent: "start independent work after a committed close",
        goal: "reindex ordinary cleanup without contacting a remote",
        scope: &["later.rs".into()],
        options: &options,
        sources: &[],
        prepare: false,
    };
    let scheduled = std::cell::Cell::new(0);
    let schedule = |path: &std::path::Path| {
        scheduled.set(scheduled.get() + 1);
        if cockpit_repository::local_cleanup_discovery_needs_refresh(path) {
            cockpit_repository::refresh_local_cleanup_discovery(path)
                .expect("existing primary backfill scheduler");
        }
    };
    let started = cockpit_repository::start_work_item_with_preparation_and_cleanup_discovery(
        &next,
        &declaration,
        &runtime,
        None,
        &schedule,
    )
    .expect("draft does not schedule ordinary recovery");
    assert_eq!(started["state"], "implementation_active");
    assert_eq!(scheduled.get(), 0);
    assert!(cockpit_repository::local_cleanup_discovery_needs_refresh(
        root
    ));
    assert!(
        !live_path.join("published").exists(),
        "publisher still held"
    );

    declaration.prepare = true;
    let prepared = cockpit_repository::start_work_item_with_preparation_and_cleanup_discovery(
        &next,
        &declaration,
        &runtime,
        None,
        &schedule,
    )
    .expect("normal prepared continuation");
    assert_eq!(prepared["state"], "checkpointed", "{prepared:#}");
    assert_eq!(scheduled.get(), 1);
    assert!(prepared.get("cleanupRecheck").is_none(), "{prepared:#}");
    let recheck = &cockpit_repository::reconcile_local_cleanup_in_worker(&next, &runtime)
        .expect("runtime worker probes the old Work Item separately");
    assert_eq!(
        recheck["networkObservation"], "not_attempted",
        "{recheck:#}"
    );
    let candidates: Vec<_> = recheck["items"]
        .as_array()
        .expect("no-network cleanup candidates")
        .iter()
        .filter(|item| item["workItemId"] == id)
        .collect();
    assert_eq!(
        candidates.len(),
        1,
        "one handoff for the original closed WI"
    );
    assert_eq!(candidates[0]["recordedCleanup"], "pending");

    let read_continuation = || {
        let snapshot =
            work_item_status_snapshot_with_runtime(root, id, &runtime).expect("closed status");
        assert_eq!(snapshot.lifecycle_phase, "closed");
        assert_eq!(snapshot.completion_domains["workResult"], "verified");
        assert_eq!(snapshot.completion_domains["resourceCleanup"], "pending");
        let continuation = cockpit_repository::ordinary_cleanup_continuation_with_caller(
            root, &snapshot, &runtime, None,
        )
        .expect("selected cleanup continuation");
        serde_json::to_value(continuation).unwrap()
    };
    let continuation = read_continuation();
    assert_eq!(
        continuation["state"], "ready",
        "one authorized close-only child landed at primary HEAD: {continuation:#}"
    );
    assert_eq!(
        continuation["apply"]["applyBinding"],
        close["ordinaryCleanupBindingDigest"]
    );

    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let other_landing = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &bound_head,
            "-m",
            "different commit, same close bytes",
        ],
    );
    assert_ne!(other_landing, topic_head);
    git(root, &["reset", "--keep", &other_landing]);
    assert_eq!(fs::read(root.join(&close_path)).unwrap(), close_bytes);
    assert_eq!(
        read_continuation()["state"],
        "unconfirmed",
        "the same tree is not primary ancestry of the actual registered topic head"
    );
    git(root, &["reset", "--keep", &topic_head]);

    let review_fixture = sibling.path().join("review-fixture");
    git(
        root,
        &[
            "worktree",
            "add",
            "--detach",
            review_fixture.to_str().unwrap(),
            &topic_head,
        ],
    );
    git(&review_fixture, &["rm", "--cached", "--", "README.md"]);
    let changed_tree = git(&review_fixture, &["write-tree"]);
    let disallowed_child = git(
        root,
        &[
            "commit-tree",
            &changed_tree,
            "-p",
            &bound_head,
            "-m",
            "the close receipt plus an unrelated deletion",
        ],
    );
    git(&original, &["reset", "--keep", &disallowed_child]);
    git(root, &["reset", "--keep", &disallowed_child]);
    assert_eq!(fs::read(root.join(&close_path)).unwrap(), close_bytes);
    assert_eq!(
        read_continuation()["state"],
        "unconfirmed",
        "a direct child reachable at primary with the exact close blob cannot delete another file"
    );
    git(&original, &["reset", "--keep", &topic_head]);
    git(root, &["reset", "--keep", &topic_head]);

    let moved = sibling.path().join("moved");
    git(
        root,
        &[
            "worktree",
            "move",
            original.to_str().unwrap(),
            moved.to_str().unwrap(),
        ],
    );
    assert_eq!(
        read_continuation()["state"],
        "unconfirmed",
        "a moved worktree with the same branch and commit is not the registered target"
    );
    git(
        root,
        &[
            "worktree",
            "move",
            moved.to_str().unwrap(),
            original.to_str().unwrap(),
        ],
    );
    assert_eq!(
        read_continuation()["apply"]["applyBinding"],
        close["ordinaryCleanupBindingDigest"]
    );

    let approved: Digest = continuation["apply"]["applyBinding"]
        .as_str()
        .expect("exact same-WI cleanup approval")
        .parse()
        .expect("cleanup binding digest");
    let pending_file = original.join("local-unpreserved.txt");
    fs::write(
        &pending_file,
        b"disposable evidence retained while unresolved",
    )
    .unwrap();
    let status =
        work_item_status_snapshot_with_runtime(root, id, &runtime).expect("closed original");
    let held_plan = cockpit_repository::ordinary_cleanup_continuation_with_caller(
        root, &status, &runtime, None,
    )
    .expect("report why cleanup cannot proceed");
    assert_eq!(
        serde_json::to_value(held_plan).unwrap()["state"],
        "held_unpreserved_files"
    );
    let held = cockpit_repository::resume_ordinary_cleanup_with_caller(
        root, id, &approved, &runtime, None,
    )
    .expect("same-WI receipt retains both resources");
    assert_eq!(held.sequence, 1);
    assert_eq!(held.observation.branch, "present");
    assert_eq!(held.observation.worktree, "present");
    assert_eq!(held.result.state, "failed");
    assert!(
        held.result
            .failure_codes
            .iter()
            .any(|code| code == "worktree_unpreserved_files")
    );
    assert_eq!(git(root, &["rev-parse", topic]), topic_head);
    assert_eq!(
        fs::read(&pending_file).unwrap(),
        b"disposable evidence retained while unresolved"
    );

    let unrelated = sibling.path().join("unrelated");
    git(
        root,
        &[
            "worktree",
            "add",
            "-qb",
            "topic/unrelated",
            unrelated.to_str().unwrap(),
            "main",
        ],
    );
    declaration.work_item_id = "WI-STATUS-ORDINARY-UNRELATED-START";
    let started = cockpit_repository::start_work_item_with_preparation_and_cleanup_discovery(
        &unrelated,
        &declaration,
        &runtime,
        None,
        &schedule,
    )
    .expect("ordinary cleanup hold must not block independent checkpoint");
    assert_eq!(started["state"], "checkpointed", "{started:#}");
    assert!(pending_file.is_file());
    assert_eq!(git(root, &["rev-parse", topic]), topic_head);

    fs::rename(
        &pending_file,
        sibling.path().join("preserved-fixture-evidence.txt"),
    )
    .unwrap();
    git(
        root,
        &["worktree", "remove", "--", original.to_str().unwrap()],
    );
    assert!(!original.exists());
    assert_eq!(git(root, &["rev-parse", topic]), topic_head);
    let completed = cockpit_repository::resume_ordinary_cleanup_with_caller(
        root, id, &approved, &runtime, None,
    )
    .expect("ordinary executor records the already-absent worktree and cleans the exact landed disposable topic");
    assert_eq!(completed.sequence, 2);
    assert_eq!(completed.observation.branch, "removed");
    assert_eq!(completed.observation.worktree, "removed");
    assert_eq!(completed.result.state, "verified");
    assert!(completed.predecessor_receipt_digest.is_some());
    let replay = cockpit_repository::resume_ordinary_cleanup_with_caller(
        root, id, &approved, &runtime, None,
    )
    .expect("both local resources are already absent");
    assert_eq!(
        replay, completed,
        "one terminal receipt, no duplicated cleanup"
    );
    assert!(
        git(root, &["branch", "--list", topic]).is_empty(),
        "only the intended disposable topic was removed"
    );
    assert!(unrelated.is_dir());
    assert!(next.is_dir());
    assert!(git(root, &["remote"]).is_empty());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), topic_head);
    assert_eq!(fs::read(root.join(close_path)).unwrap(), close_bytes);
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
    archive_and_lineage::verify_current_lineage_fixture(directory.path(), work_item_id);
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
        archive_and_lineage::verify_current_lineage_fixture(directory.path(), predecessor);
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
        archive_and_lineage::verify_current_lineage_fixture(directory.path(), successor);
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
    let explanation = status
        .action_explanation
        .as_ref()
        .expect("shared explanation");
    assert_eq!(
        explanation.admission_state,
        cockpit_protocol::WorkItemAdmissionState::Blocked
    );
    assert_eq!(
        explanation.recommended_action.as_deref(),
        Some("resolve_blockers")
    );
    for detail in [
        "material_review_projection_unavailable",
        "read-only CLI",
        "work-item material-review plan --repo",
        "work_item_material_review_plan",
        "Preserve and isolate any unrelated source changes",
        "same Work Item only after the reported prerequisite changes",
    ] {
        assert!(
            explanation.recommendation_reason.contains(detail),
            "missing recovery guidance {detail:?}: {explanation:#?}"
        );
    }
    require_current_action_admission(root, id, "run_preflight", &current_runtime)
        .expect("the current retry's bounded preflight remains callable");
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

    let id = "WI-STATUS-FINALIZATION-RETAINED";
    let retained = complete_resource_archive(id);
    record_deleted_finalization(&retained, id);
    let root = retained.path();
    let branch = format!("feature/{id}");
    let worktree = resource_worktree_path(&retained, id);
    git(root, &["branch", &branch]);
    git(root, &["worktree", "add", "--detach", &worktree, "HEAD"]);
    let finalization_path = root.join(format!(".ai/decisions/{id}.finalize.json"));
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
    .expect("write merged retained finalization");
    let merged_retained = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("merged retained finalization status");
    assert_eq!(
        merged_retained
            .action_explanation
            .as_ref()
            .expect("merged retained finalization explanation")
            .recommended_action
            .as_deref(),
        Some("finalize_verify")
    );
    for expected in ["finalize_verify", "close"] {
        assert!(
            merged_retained
                .safe_actions
                .iter()
                .any(|action| action == expected)
        );
    }
    assert!(
        !merged_retained
            .safe_actions
            .iter()
            .any(|action| action == "cleanup_resources")
    );

    git(root, &["branch", "-D", &branch]);
    assert!(std::path::Path::new(&worktree).is_dir());
    receipt["after"]["branch"] = json!("deleted");
    fs::write(
        &finalization_path,
        serde_json::to_vec_pretty(&receipt).expect("partially cleaned receipt bytes"),
    )
    .expect("write retained worktree after branch deletion");
    let cleanup_pending = work_item_status_snapshot_with_runtime(root, id, &runtime())
        .expect("partially cleaned finalization status");
    assert_eq!(
        cleanup_pending
            .action_explanation
            .as_ref()
            .expect("partially cleaned finalization explanation")
            .recommended_action
            .as_deref(),
        Some("cleanup_resources")
    );
    for expected in [
        "cleanup_resources",
        "record_finalization",
        "finalize_verify",
        "close_after_cleanup",
    ] {
        assert!(
            cleanup_pending
                .safe_actions
                .iter()
                .any(|action| action == expected)
        );
    }
    assert!(
        !cleanup_pending
            .safe_actions
            .iter()
            .any(|action| action == "close")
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

#[path = "status_projection/archive_and_lineage.rs"]
mod archive_and_lineage;

#[test]
fn archive_gate_verifies_local_pending_finalization_and_detached_source() {
    archive_and_lineage::archive_gate_verifies_local_pending_finalization_and_detached_source();
}

#[test]
fn ordinary_archive_governance_keeps_the_selected_successor() {
    archive_and_lineage::ordinary_archive_governance_keeps_the_selected_successor();
}

#[test]
fn current_protocol_ordinary_successor_cli_matches_native_lineage() {
    archive_and_lineage::current_protocol_ordinary_successor_cli_matches_native_lineage();
}
