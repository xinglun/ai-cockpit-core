use cockpit_core::{DecisionState, Digest};
use cockpit_protocol::{HumanDecision, OutcomeState, ResourceFinalizationContext, RuntimeContext};
use cockpit_repository::{
    ArchivedContractRevalidationRequest, RepositoryVerificationPolicy,
    RepositoryVerificationRequest, WorkItemStartOptions, amend_work_item_contract,
    archive_work_item, archive_work_item_with_runtime, attach, checkpoint_work_item,
    close_work_item_with_structured_decision, close_work_item_with_structured_decision_and_runtime,
    finish_work_item, finish_work_item_with_runtime, outcome_render_input,
    outcome_render_input_with_runtime, outcome_v2, outcome_v2_with_runtime,
    plan_resource_finalization, preflight_work_item, preflight_work_item_with_runtime,
    record_recovery_decision, record_verification_with_runtime,
    record_work_item_governance_controls, render_human_outcome, repository_id,
    require_current_action_admission, require_verification_preconditions,
    revalidate_archived_work_item_with_runtime, revalidate_contract_amendment,
    run_repository_verification, scaffold_work_item, snapshot_digest, start_work_item_with_options,
    status, work_item_status_snapshot_with_runtime,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Command;

fn commit_empty_baseline(path: &std::path::Path) {
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit test fixture",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "test fixture baseline",
            ])
            .current_dir(path)
            .status()
            .expect("git baseline commit")
            .success()
    );
}

fn commit(path: &std::path::Path, message: &str) {
    assert!(
        Command::new("git")
            .args(["add", "."])
            .current_dir(path)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "user.name=test",
                "commit",
                "-qm",
                message,
            ])
            .current_dir(path)
            .status()
            .expect("git commit")
            .success()
    );
}

fn repository_snapshot_digest(path: &std::path::Path) -> Digest {
    let snapshot = cockpit_git::GitRepository::discover(path)
        .expect("discover")
        .snapshot()
        .expect("snapshot");
    snapshot_digest(&snapshot).expect("snapshot digest")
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
    commit_empty_baseline(directory.path());
    attach(directory.path()).expect("attach");
    start_work_item_with_options(
        directory.path(),
        "WI-BLOCKED",
        "recover a blocked item",
        "record an explicit recovery decision",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["predecessor remains immutable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), "WI-BLOCKED").expect("checkpoint");
    fs::write(
        directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.outcome.json"),
        br#"{"state":"blocked","workItemId":"WI-BLOCKED"}"#,
    )
    .unwrap();
    fs::write(
        directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.events.jsonl"),
        br#"{"schemaVersion":1,"eventId":"blocked-1","repositoryId":"REPOSITORY_ID","workItemId":"WI-BLOCKED","eventType":"blocked","timestamp":"2026-08-23T00:00:00Z","detail":"blocked for recovery"}
"#,
    )
    .unwrap();
    let events_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.events.jsonl");
    let mut events = fs::read_to_string(&events_path).unwrap();
    events = events.replace(
        "REPOSITORY_ID",
        &repository_id(directory.path()).to_string(),
    );
    fs::write(events_path, events).unwrap();
    directory
}

fn receipt(directory: &tempfile::TempDir, reason: &str) -> serde_json::Value {
    let root = directory.path();
    let contract_path = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let summary_path = root.join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let outcome_path = root.join(".ai/work-items/active/WI-BLOCKED.outcome.json");
    let events_path = root.join(".ai/work-items/active/WI-BLOCKED.events.jsonl");
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": "WI-BLOCKED",
        "repositoryId": repository_id(root),
        "predecessorWorkItemId": "WI-BLOCKED",
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&serde_json::from_slice::<serde_json::Value>(&fs::read(&outcome_path).unwrap()).unwrap()).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(events_path).unwrap()),
        "successorWorkItemId": "WI-SUCCESSOR",
        "runtimeVersion": "0.2.12",
        "runtimeDigest": Digest::sha256_bytes(b"runtime"),
        "actor": "human:owner",
        "authoritySource": "repository-local",
        "reason": reason,
        "evidenceRefs": [".ai/work-items/active/WI-BLOCKED.outcome.json"],
        "policyRefs": [],
        "decidedAt": "2026-08-23T00:00:00Z",
        "resumeCondition": "fresh verification evidence for the successor"
    })
}

fn current_runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "0.2.31".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.31"),
    }
}

fn assert_action_admitted(root: &Path, id: &str, action: &str, runtime: &RuntimeContext) {
    let status = work_item_status_snapshot_with_runtime(root, id, runtime)
        .expect("current Work Item status");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|safe_action| safe_action == action),
        "Runtime must admit {action} for {id}: {status:#?}"
    );
    require_current_action_admission(root, id, action, runtime)
        .unwrap_or_else(|error| panic!("Runtime action admission must agree with status: {error}"));
}

fn record_human_preflight_review(root: &Path, work_item_id: &str) {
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
        "reason": "explicitly review the amended Contract before retry execution"
    });
    record_work_item_governance_controls(
        root,
        work_item_id,
        &json!({"decisionEvidence": decision_evidence}),
    )
    .expect("record identity-bound human review");
}

fn anchor_resource_binding(root: &Path, id: &str) {
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/work-items/active/{id}.contract.json"),
            &format!(".ai/evidence/{id}.contract-amendments"),
        ],
    );
    git(
        root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "anchor the native resource binding",
        ],
    );
}

fn review_bound_resource(root: &Path, id: &str) {
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let preflight = preflight_work_item(root, &contract).expect("preflight bound resource");
    assert_eq!(
        preflight.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    record_human_preflight_review(root, id);
}

fn git(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git command")
            .success(),
        "git {:?} failed",
        args
    );
}

fn git_output(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git command");
    assert!(output.status.success(), "git {:?} failed", args);
    String::from_utf8(output.stdout).expect("git output")
}

#[test]
fn recovery_activation_binds_the_discovered_default_base() {
    let directory = tempfile::tempdir().expect("repository");
    git(directory.path(), &["init", "-q"]);
    fs::write(directory.path().join("README.md"), "base\n").expect("base file");
    git(directory.path(), &["add", "README.md"]);
    git(
        directory.path(),
        &[
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=test",
            "commit",
            "-qm",
            "base",
        ],
    );
    git(directory.path(), &["branch", "-M", "main"]);
    let base = git_output(directory.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(
        directory.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/origin.git",
        ],
    );
    git(
        directory.path(),
        &["update-ref", "refs/remotes/origin/main", &base],
    );
    git(
        directory.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(directory.path(), &["checkout", "-qb", "recovery"]);
    scaffold_work_item(directory.path(), "WI-RECOVERY-BASE", "implementation")
        .expect("recovery scaffold");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY-BASE.contract.json");
    let mut contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["predecessorWorkItemId"] = json!("WI-PREDECESSOR");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    git(directory.path(), &["add", "."]);
    git(
        directory.path(),
        &[
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=test",
            "commit",
            "-qm",
            "reserve recovery continuation",
        ],
    );

    start_work_item_with_options(
        directory.path(),
        "WI-RECOVERY-BASE",
        "continue the recovery",
        "bind the continuation to the provider base",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["provider merge parent remains matchable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("recovery continuation");

    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    assert_eq!(contract["baseRevision"], json!(base));
    assert_ne!(
        contract["baseRevision"],
        json!(git_output(directory.path(), &["rev-parse", "HEAD"]).trim())
    );
}

fn ready_archived_repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    commit_empty_baseline(directory.path());
    attach(directory.path()).expect("attach");
    let id = "WI-ARCHIVED-RECOVERY";
    start_work_item_with_options(
        directory.path(),
        id,
        "recover an archived item",
        "preserve immutable archive truth",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["archive remains immutable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/archived-recovery".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/340".into(),
        },
    )
    .expect("finalization plan");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "archived-recovery-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify");
    let raw = serde_json::to_value(&run.receipt).expect("receipt JSON");
    record_verification_with_runtime(directory.path(), id, &raw, &runtime, &run.final_snapshot)
        .expect("verification");
    finish_work_item(directory.path(), id).expect("finish");
    archive_work_item(directory.path(), id).expect("archive");
    directory
}

fn amend_archived_contract_without_revalidation_chain(
    directory: &tempfile::TempDir,
    goal: &str,
    message: &str,
) {
    let archive = directory.path().join(".ai/work-items/archive");
    let contract_path = archive.join("WI-ARCHIVED-RECOVERY.contract.json");
    let mut contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["goal"] = json!(goal);
    let contract_bytes = serde_json::to_vec_pretty(&contract).unwrap();
    fs::write(&contract_path, &contract_bytes).unwrap();

    let manifest_path = archive.join("WI-ARCHIVED-RECOVERY.archive.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["files"]["contractDigest"] = json!(Digest::sha256_bytes(&contract_bytes).to_string());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    commit(directory.path(), message);
}

fn ready_finished_active_repository() -> (tempfile::TempDir, RuntimeContext) {
    let directory = tempfile::tempdir().expect("fixture directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    commit_empty_baseline(directory.path());
    attach(directory.path()).expect("attach");
    let id = "WI-BLOCKED";
    start_work_item_with_options(
        directory.path(),
        id,
        "recover a blocked item",
        "record an explicit recovery decision",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["predecessor remains immutable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/retry-after-completion".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/retry-after-completion"
                .into(),
        },
    )
    .expect("finalization plan");
    let contract_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let runtime = current_runtime();
    preflight_work_item_with_runtime(directory.path(), &contract_path, &runtime)
        .expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
    let snapshot = git.snapshot().expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "retry-after-completion-initial-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("initial verification");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &snapshot,
    )
    .expect("record initial verification");
    finish_work_item_with_runtime(directory.path(), id, &runtime).expect("initial finish");
    (directory, runtime)
}

fn archived_recovery_receipt(
    directory: &tempfile::TempDir,
    decision: &str,
    successor: Option<&str>,
    runtime: &RuntimeContext,
) -> serde_json::Value {
    archived_recovery_receipt_for(
        directory,
        "WI-ARCHIVED-RECOVERY",
        decision,
        successor,
        runtime,
    )
}

fn archived_recovery_receipt_for(
    directory: &tempfile::TempDir,
    id: &str,
    decision: &str,
    successor: Option<&str>,
    runtime: &RuntimeContext,
) -> serde_json::Value {
    let root = directory.path();
    let archive = root.join(".ai/work-items/archive");
    let contract: serde_json::Value =
        serde_json::from_slice(&fs::read(archive.join(format!("{id}.contract.json"))).unwrap())
            .unwrap();
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(archive.join(format!("{id}.summary.json"))).unwrap())
            .unwrap();
    let outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(archive.join(format!("{id}.outcome.json"))).unwrap())
            .unwrap();
    let events_path = archive.join(format!("{id}.events.jsonl"));
    let mut receipt = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": decision,
        "workItemId": id,
        "repositoryId": repository_id(root),
        "predecessorWorkItemId": id,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(events_path).unwrap()),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:owner",
        "authoritySource": "repository-owner",
        "reason": "recover archived predecessor after immutable base mismatch",
        "evidenceRefs": [format!(".ai/work-items/archive/{id}.outcome.json")],
        "policyRefs": ["docs/reference/agent-workflow.md"],
        "decidedAt": "2026-08-28T00:00:00Z",
        "resumeCondition": "continue on the successor Work Item"
    });
    if let Some(successor) = successor {
        receipt["successorWorkItemId"] = json!(successor);
    }
    receipt
}

#[test]
fn recovery_successor_can_continue_a_bound_archived_ancestor_chain() {
    let directory = ready_archived_repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.100".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let first = "WI-ARCHIVED-RECOVERY";
    let second = "WI-ARCHIVED-RECOVERY-NEXT";
    let third = "WI-ARCHIVED-RECOVERY-FINAL";

    let first_successor =
        archived_recovery_receipt_for(&directory, first, "successor", Some(second), &runtime);
    record_recovery_decision(directory.path(), first, &first_successor, &runtime)
        .expect("bind first successor");
    start_work_item_with_options(
        directory.path(),
        second,
        "continue the first recovery",
        "produce an archived successor for the bounded chain",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the recovery chain remains identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate direct successor");
    let second_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{second}.contract.json"));
    preflight_work_item(directory.path(), &second_contract).expect("preflight second successor");
    checkpoint_work_item(directory.path(), second).expect("checkpoint second successor");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "archived-chain-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify second successor");
    record_verification_with_runtime(
        directory.path(),
        second,
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &run.final_snapshot,
    )
    .expect("record second verification");
    finish_work_item(directory.path(), second).expect("finish second successor");
    archive_work_item(directory.path(), second).expect("archive second successor");

    let second_successor =
        archived_recovery_receipt_for(&directory, second, "successor", Some(third), &runtime);
    record_recovery_decision(directory.path(), second, &second_successor, &runtime)
        .expect("bind second successor");
    start_work_item_with_options(
        directory.path(),
        third,
        "continue the bound recovery chain",
        "repair the current delivery without authorizing unrelated archived scope",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["only the selected predecessor chain is exempt".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("a selected ancestor chain must not self-block the successor start");

    let predecessor_archive = directory
        .path()
        .join(format!(".ai/work-items/archive/{second}"));
    let frozen_archive_bytes = [
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
        "archive.json",
    ]
    .into_iter()
    .map(|suffix| {
        let path = predecessor_archive.with_file_name(format!("{second}.{suffix}"));
        (
            path.clone(),
            fs::read(path).expect("predecessor archive artifact"),
        )
    })
    .collect::<Vec<_>>();
    let handoff = outcome_render_input_with_runtime(directory.path(), third, &runtime)
        .expect("successor handoff derives continuity from its validated lineage");
    let continuity = handoff
        .delivery_continuity
        .as_ref()
        .expect("active successor handoff includes continuity");
    assert_eq!(continuity.schema_version, 1);
    assert_eq!(continuity.state, "in_progress");
    assert_eq!(continuity.predecessor_work_item_id.as_deref(), Some(second));
    assert_eq!(continuity.predecessor_archive_state, "verified_archived");
    assert_eq!(continuity.external_validation_state, "pending");
    assert_eq!(
        continuity.successor_lifecycle_state,
        "implementation_active"
    );
    let status = work_item_status_snapshot_with_runtime(directory.path(), third, &runtime)
        .expect("current action admission");
    let action = continuity
        .runtime_admitted_next_action
        .as_deref()
        .expect("a supplied Runtime produces an admitted next action");
    assert!(status.safe_actions.iter().any(|safe| safe == action));
    let rendered = render_human_outcome(&handoff, "en");
    assert!(rendered.contains("Delivery continuity v1"));
    assert!(rendered.contains("External validation: pending"));
    for (path, bytes) in frozen_archive_bytes {
        assert_eq!(
            fs::read(&path).expect("read frozen predecessor artifact"),
            bytes
        );
    }

    let successor_contract_path = directory
        .path()
        .join(format!(".ai/work-items/active/{third}.contract.json"));
    let successor_contract: Value =
        serde_json::from_slice(&fs::read(&successor_contract_path).unwrap()).unwrap();
    let recovery_path = directory.path().join(
        successor_contract["recoveryDecisionPath"]
            .as_str()
            .expect("bound recovery path"),
    );
    let mut damaged_recovery: Value =
        serde_json::from_slice(&fs::read(&recovery_path).unwrap()).unwrap();
    damaged_recovery["successorWorkItemId"] = json!("WI-UNRELATED");
    fs::write(
        &recovery_path,
        serde_json::to_vec_pretty(&damaged_recovery).unwrap(),
    )
    .unwrap();
    let invalid = outcome_render_input_with_runtime(directory.path(), third, &runtime)
        .expect("invalid lineage remains explainable in the handoff");
    let continuity = invalid
        .delivery_continuity
        .as_ref()
        .expect("a declared but invalid predecessor remains visible as unknown");
    assert_eq!(continuity.state, "unknown");
    assert_eq!(continuity.predecessor_work_item_id, None);
    assert_eq!(continuity.runtime_admitted_next_action, None);
    let rendered = render_human_outcome(&invalid, "en");
    assert!(rendered.contains("lineage is unverified"));
    assert!(!rendered.contains("delivery complete"));
}

fn write_forged_supersede(
    directory: &tempfile::TempDir,
    mutate: impl FnOnce(&mut serde_json::Value),
) {
    let runtime = current_runtime();
    let mut forged = receipt(directory, "forged read-side supersession");
    forged["decision"] = json!("supersede");
    forged["runtimeVersion"] = json!(runtime.runtime_version);
    forged["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    mutate(&mut forged);
    fs::write(
        directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json"),
        serde_json::to_vec_pretty(&forged).unwrap(),
    )
    .unwrap();
}

fn record_valid_supersede(directory: &tempfile::TempDir, runtime: &RuntimeContext) {
    let mut successor = receipt(directory, "create a bound successor");
    successor["runtimeVersion"] = json!(runtime.runtime_version);
    successor["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &successor, runtime)
        .expect("successor recovery");
    start_work_item_with_options(
        directory.path(),
        "WI-SUCCESSOR",
        "continue on the successor",
        "preserve predecessor recovery bindings",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["successor remains bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate successor scaffold");

    let mut supersede = receipt(directory, "supersede the bound predecessor");
    supersede["decision"] = json!("supersede");
    supersede["decidedAt"] = json!("2026-08-23T00:01:00Z");
    supersede["runtimeVersion"] = json!(runtime.runtime_version);
    supersede["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &supersede, runtime)
        .expect("supersede recovery");
}

#[test]
fn existing_active_successor_accepts_same_version_candidate_rebuild() {
    let directory = repository();
    let runtime = current_runtime();
    start_work_item_with_options(
        directory.path(),
        "WI-SUCCESSOR",
        "continue the recovery",
        "preserve the predecessor binding",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["binding remains identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate same-base successor");

    let mut decision = receipt(&directory, "bind the existing active successor");
    decision["successorBindingMode"] = json!("existing_active_successor");
    decision["runtimeVersion"] = json!(runtime.runtime_version);
    decision["runtimeDigest"] = json!(Digest::sha256_bytes(b"same-version-candidate").to_string());

    let recorded = record_recovery_decision(directory.path(), "WI-BLOCKED", &decision, &runtime)
        .expect("bind explicit existing active successor");

    assert_eq!(recorded["runtimeVersion"], json!(runtime.runtime_version));
    assert_eq!(
        recorded["runtimeDigest"],
        json!(runtime.runtime_digest.to_string())
    );

    let contract: Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-SUCCESSOR.contract.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(contract["predecessorWorkItemId"], json!("WI-BLOCKED"));
    assert!(
        contract["recoveryDecisionPath"]
            .as_str()
            .is_some_and(|path| path.ends_with("WI-BLOCKED.recovery.json"))
    );
}

#[test]
fn existing_active_successor_rejects_a_different_base() {
    let directory = repository();
    let runtime = current_runtime();
    start_work_item_with_options(
        directory.path(),
        "WI-SUCCESSOR",
        "continue the recovery",
        "preserve the predecessor binding",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["binding remains identity-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate successor");
    let successor_path = directory
        .path()
        .join(".ai/work-items/active/WI-SUCCESSOR.contract.json");
    let mut successor: Value = serde_json::from_slice(&fs::read(&successor_path).unwrap()).unwrap();
    successor["baseRevision"] = json!("foreign-base");
    fs::write(
        &successor_path,
        serde_json::to_vec_pretty(&successor).unwrap(),
    )
    .unwrap();

    let mut decision = receipt(&directory, "reject a different-base successor");
    decision["successorBindingMode"] = json!("existing_active_successor");
    decision["runtimeVersion"] = json!(runtime.runtime_version);
    decision["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    let error = record_recovery_decision(directory.path(), "WI-BLOCKED", &decision, &runtime)
        .expect_err("different-base successor must fail closed");
    assert!(
        error
            .to_string()
            .contains("existing_successor_identity_mismatch"),
        "unexpected error: {error}"
    );
    assert!(
        !directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json")
            .exists(),
        "rejected candidate must not append a recovery receipt"
    );
}

#[test]
fn outcome_rejects_a_foreign_current_recovery_with_a_stable_unknown() {
    let directory = repository();
    write_forged_supersede(&directory, |forged| {
        forged["repositoryId"] = json!(Digest::sha256_bytes(b"foreign-repository"));
    });

    let outcome = outcome_v2_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime())
        .expect("invalid recovery remains a renderable fail-closed Outcome");

    assert_eq!(outcome.state, OutcomeState::Unknown);
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Red)
    );
    assert!(
        outcome
            .unknowns
            .contains(&"recovery_decision_invalid".into()),
        "{:?}",
        outcome.unknowns
    );
    assert!(outcome.recovery_decision.is_none());
    assert_ne!(outcome.historical_status.as_deref(), Some("superseded"));
}

#[test]
fn readiness_accepts_a_closed_terminal_recovery_successor() {
    let directory = ready_archived_repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let predecessor = "WI-ARCHIVED-RECOVERY";
    let successor = "WI-SUCCESSOR";
    let recovery = archived_recovery_receipt(&directory, "successor", Some(successor), &runtime);
    record_recovery_decision(directory.path(), predecessor, &recovery, &runtime)
        .expect("record successor recovery");
    start_work_item_with_options(
        directory.path(),
        successor,
        "continue the recovered work",
        "complete a terminal successor with independently bound evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["successor remains independently governed".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate recovery successor");
    let successor_contract = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    let successor_contract_value: Value =
        serde_json::from_slice(&fs::read(&successor_contract).expect("successor contract"))
            .expect("successor contract JSON");
    assert!(successor_contract_value.get("resourceContext").is_none());
    let contract_path = directory
        .path()
        .join(format!(".ai/work-items/active/{successor}.contract.json"));
    preflight_work_item(directory.path(), &contract_path).expect("preflight before evidence");
    checkpoint_work_item(directory.path(), successor).expect("checkpoint successor");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "successor-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verify successor");
    let verification = serde_json::to_value(&run.receipt).expect("verification JSON");
    record_verification_with_runtime(
        directory.path(),
        successor,
        &verification,
        &runtime,
        &run.final_snapshot,
    )
    .expect("record successor evidence");
    preflight_work_item(directory.path(), &contract_path).expect("green preflight");
    finish_work_item(directory.path(), successor).expect("finish successor");
    archive_work_item(directory.path(), successor).expect("archive successor");
    let pending_before_close = status(directory.path())
        .expect("repository status before successor close")
        .readiness
        .unclosed_archived_work_items;
    assert!(pending_before_close.contains(&predecessor.to_owned()));
    assert!(pending_before_close.contains(&successor.to_owned()));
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

    let readiness = status(directory.path())
        .expect("repository status")
        .readiness;
    assert!(readiness.unclosed_archived_work_items.is_empty());
}

#[test]
fn archive_rejects_forged_current_recovery_bindings_without_moving_artifacts() {
    for case in [
        "repository",
        "runtime",
        "contract",
        "summary",
        "outcome",
        "events",
        "successor",
        "timestamp",
    ] {
        let directory = repository();
        write_forged_supersede(&directory, |forged| match case {
            "repository" => {
                forged["repositoryId"] = json!(Digest::sha256_bytes(b"foreign-repository"));
            }
            "runtime" => {
                forged["runtimeDigest"] = json!(Digest::sha256_bytes(b"foreign-runtime"));
            }
            "contract" => {
                forged["predecessorContractDigest"] =
                    json!(Digest::sha256_bytes(b"stale-contract"));
            }
            "summary" => {
                forged["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"stale-summary"));
            }
            "outcome" => {
                forged["predecessorOutcomeDigest"] = json!(Digest::sha256_bytes(b"stale-outcome"));
            }
            "events" => {
                forged["predecessorEventsDigest"] = json!(Digest::sha256_bytes(b"stale-events"));
            }
            "successor" => forged["successorWorkItemId"] = json!("WI-MISSING-SUCCESSOR"),
            "timestamp" => forged["decidedAt"] = json!("not-a-timestamp"),
            _ => unreachable!(),
        });

        let error =
            archive_work_item_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime())
                .expect_err("forged current recovery must fail closed");
        assert!(
            error.to_string().contains("recovery_decision_invalid"),
            "{case}: {error}"
        );
        assert!(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.contract.json")
                .is_file(),
            "{case} moved the predecessor"
        );
        assert!(
            !directory
                .path()
                .join(".ai/work-items/archive/WI-BLOCKED.archive.json")
                .exists(),
            "{case} created an archive manifest"
        );
    }
}

#[test]
fn recovery_read_side_detects_predecessor_and_successor_tamper_after_recording() {
    for target in ["predecessor-summary", "successor-contract"] {
        let directory = repository();
        let runtime = current_runtime();
        record_valid_supersede(&directory, &runtime);
        let path = match target {
            "predecessor-summary" => directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.summary.json"),
            "successor-contract" => directory
                .path()
                .join(".ai/work-items/active/WI-SUCCESSOR.contract.json"),
            _ => unreachable!(),
        };
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["tamperedAfterRecovery"] = json!(true);
        fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        let error = archive_work_item_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
            .expect_err("post-recovery artifact tamper must fail closed");
        assert!(
            error.to_string().contains("recovery_decision_invalid"),
            "{target}: {error}"
        );
        assert!(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.contract.json")
                .is_file(),
            "{target} moved the predecessor"
        );
    }
}

#[test]
fn archive_rejects_malformed_duplicate_and_oversized_current_candidates() {
    for case in ["malformed", "duplicate-key", "oversized"] {
        let directory = repository();
        let path = directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json");
        let bytes = match case {
            "malformed" => b"{".to_vec(),
            "duplicate-key" => {
                let serialized = serde_json::to_string(&receipt(&directory, "duplicate")).unwrap();
                serialized
                    .replacen('{', "{\"schemaVersion\":1,", 1)
                    .into_bytes()
            }
            "oversized" => vec![b' '; 4 * 1024 * 1024 + 1],
            _ => unreachable!(),
        };
        fs::write(path, bytes).unwrap();

        let error =
            archive_work_item_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime())
                .expect_err("invalid current candidate must fail closed");
        assert!(
            error.to_string().contains("recovery_decision_invalid"),
            "{case}: {error}"
        );
        assert!(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.contract.json")
                .is_file(),
            "{case} moved the predecessor"
        );
    }
}

#[cfg(unix)]
#[test]
fn archive_rejects_a_symlink_current_candidate() {
    use std::os::unix::fs::symlink;

    let directory = repository();
    let target = tempfile::NamedTempFile::new().expect("outside recovery fixture");
    fs::write(
        target.path(),
        serde_json::to_vec(&receipt(&directory, "symlink")).unwrap(),
    )
    .unwrap();
    symlink(
        target.path(),
        directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json"),
    )
    .unwrap();

    let error = archive_work_item_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime())
        .expect_err("symlink recovery candidate must fail closed");
    assert!(
        error.to_string().contains("recovery_decision_invalid"),
        "{error}"
    );
}

#[test]
fn archive_rejects_a_misnamed_or_invalid_newer_candidate_instead_of_falling_back() {
    for case in ["misnamed", "invalid-newer"] {
        let directory = repository();
        let runtime = current_runtime();
        record_valid_supersede(&directory, &runtime);
        let decisions = directory.path().join(".ai/decisions");
        match case {
            "misnamed" => {
                let versioned = fs::read_dir(&decisions)
                    .unwrap()
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|path| {
                        let name = path.file_name().unwrap().to_string_lossy();
                        name.starts_with("WI-BLOCKED.recovery.") && name.ends_with(".json")
                    })
                    .expect("versioned supersession receipt");
                fs::rename(
                    versioned,
                    decisions.join("WI-BLOCKED.recovery.not-the-content-digest.json"),
                )
                .unwrap();
            }
            "invalid-newer" => {
                fs::write(
                    decisions.join("WI-BLOCKED.recovery.ffffffff.json"),
                    b"{not-json",
                )
                .unwrap();
            }
            _ => unreachable!(),
        }

        let error = archive_work_item_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
            .expect_err("an invalid candidate must not be skipped in favor of an older valid one");
        assert!(
            error.to_string().contains("recovery_decision_invalid"),
            "{case}: {error}"
        );
    }
}

#[test]
fn equally_timed_valid_candidates_are_selected_by_a_deterministic_path_order() {
    let directory = repository();
    let runtime = current_runtime();
    record_valid_supersede(&directory, &runtime);

    let mut tied = receipt(&directory, "second equally timed supersession");
    tied["decision"] = json!("supersede");
    tied["decidedAt"] = json!("2026-08-23T00:01:00Z");
    tied["runtimeVersion"] = json!(runtime.runtime_version);
    tied["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &tied, &runtime)
        .expect("second equally timed supersession");

    let decisions = directory.path().join(".ai/decisions");
    let mut tied_paths = fs::read_dir(&decisions)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("WI-BLOCKED.recovery.") && name.ends_with(".json")
        })
        .filter(|path| {
            let value: serde_json::Value =
                serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            value["decidedAt"] == "2026-08-23T00:01:00Z"
        })
        .collect::<Vec<_>>();
    tied_paths.sort();
    let expected: serde_json::Value =
        serde_json::from_slice(&fs::read(tied_paths.last().expect("tied receipts")).unwrap())
            .unwrap();

    let outcome = outcome_v2_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
        .expect("valid tied recovery candidates");
    assert_eq!(
        outcome.recovery_decision.unwrap().reason,
        expected["reason"].as_str().unwrap()
    );
}

#[test]
fn recovery_decision_binds_predecessor_and_projects_in_outcome() {
    let directory = repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.12".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime"),
    };
    let mut first = receipt(&directory, "create an explicit successor");
    first["runtimeVersion"] = json!(runtime.runtime_version);
    first["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &first, &runtime)
        .expect("first recovery receipt");
    let successor_contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-SUCCESSOR.contract.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(successor_contract["predecessorWorkItemId"], "WI-BLOCKED");
    assert_eq!(
        successor_contract["predecessorContractDigest"],
        first["predecessorContractDigest"]
    );
    let successor_contract =
        serde_json::from_value::<cockpit_protocol::Contract>(successor_contract).unwrap();
    successor_contract
        .validate()
        .expect("valid successor Contract");
    let mut second = receipt(&directory, "record a retry after the successor decision");
    second["decidedAt"] = json!("2026-08-23T00:01:00Z");
    second["decision"] = json!("retry");
    second
        .as_object_mut()
        .unwrap()
        .remove("successorWorkItemId");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &second, &runtime)
        .expect("second recovery receipt is append-only");

    let decisions = fs::read_dir(directory.path().join(".ai/decisions"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("WI-BLOCKED.recovery")
        })
        .count();
    assert_eq!(decisions, 2);
    let outcome = outcome_v2(directory.path(), "WI-BLOCKED").expect("outcome");
    assert_eq!(
        outcome.recovery_decision.as_ref().unwrap().reason,
        "record a retry after the successor decision"
    );
}

#[test]
fn recovery_rejects_competing_successor_for_same_predecessor() {
    let directory = repository();
    let runtime = current_runtime();
    let mut first = receipt(&directory, "select the first successor");
    first["runtimeVersion"] = json!(runtime.runtime_version);
    first["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &first, &runtime)
        .expect("first successor recovery");

    let mut competing = receipt(&directory, "attempt a competing successor");
    competing["successorWorkItemId"] = json!("WI-OTHER-SUCCESSOR");
    competing["runtimeVersion"] = json!(runtime.runtime_version);
    competing["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    let error = record_recovery_decision(directory.path(), "WI-BLOCKED", &competing, &runtime)
        .expect_err("a predecessor must not accumulate competing successors");
    assert!(error.to_string().contains("competing_successor"));
    assert!(
        !directory
            .path()
            .join(".ai/work-items/active/WI-OTHER-SUCCESSOR.contract.json")
            .exists()
    );
}

#[test]
fn recovery_rejects_foreign_runtime_and_predecessor_digest() {
    let directory = repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.12".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime"),
    };
    let mut foreign = receipt(&directory, "foreign");
    foreign["repositoryId"] = json!(Digest::sha256_bytes(b"foreign"));
    assert!(record_recovery_decision(directory.path(), "WI-BLOCKED", &foreign, &runtime).is_err());
    let mut stale = receipt(&directory, "stale");
    stale["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"stale"));
    assert!(record_recovery_decision(directory.path(), "WI-BLOCKED", &stale, &runtime).is_err());
}

#[test]
fn retry_recovery_restores_checkpointed_state_after_failed_finish() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["checkpointEvidence"] = json!([
        {"stage": "before_finish", "recorded": true}
    ]);
    summary["state"] = json!("finish_ready");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after repairing the lifecycle gate");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(&directory, "retry after a failed finish projection");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:04:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should reopen the legal checkpointed state");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["checkpointCount"], 1);
    assert_eq!(recovered["preflightState"], "green");
    assert_eq!(
        recovered["checkpointEvidence"]
            .as_array()
            .expect("checkpoint evidence")
            .iter()
            .filter(|entry| entry.get("stage") == Some(&json!("before_finish")))
            .count(),
        0,
        "retry must refresh a stale terminal checkpoint candidate"
    );
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
    assert!(
        recovered["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "failed pre-finish artifacts must not become a completed predecessor"
    );
    let outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.outcome.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(outcome["state"], "blocked");
}

#[test]
fn future_dated_stale_retry_does_not_strand_current_runtime_recovery() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();

    let mut retry = receipt(
        &directory,
        "record a current retry before a clock-skewed receipt",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:02:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime)
        .expect("current retry recovery");

    let mut clock_skewed = retry;
    clock_skewed["runtimeDigest"] = json!(Digest::sha256_bytes(b"older-runtime").to_string());
    clock_skewed["decidedAt"] = json!("2099-01-01T00:00:00Z");
    let digest = cockpit_protocol::digest_json(&clock_skewed).expect("recovery digest");
    let path = directory.path().join(format!(
        ".ai/decisions/{id}.recovery.{}.json",
        digest.to_string().trim_start_matches("sha256:")
    ));
    fs::write(
        path,
        serde_json::to_vec_pretty(&clock_skewed).expect("recovery JSON"),
    )
    .expect("clock-skewed recovery");

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);
}

#[test]
fn retry_recovery_clears_failed_finish_marker_when_state_is_already_checkpointed() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("checkpointed");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after restoring the lifecycle state");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(&directory, "retry a checkpointed failed finish");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:06:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should clear a stale failed-finish marker");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["recoveryRetryPending"], true);
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
    assert!(
        recovered["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "partial blocked artifacts must remain provisional"
    );
}

#[test]
fn retry_recovery_admits_verification_after_a_blocked_finish_projection() {
    let directory = repository();
    let runtime = current_runtime();
    let outcome_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.outcome.json");
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&json!({
            "state": "blocked",
            "workItemId": "WI-BLOCKED",
            "repositoryId": repository_id(directory.path()),
            "failedGate": "finish.governance",
            "recoveryCondition": "retry after restoring the lifecycle state"
        }))
        .expect("blocked outcome JSON"),
    )
    .expect("blocked outcome");

    let mut retry = receipt(
        &directory,
        "retry a blocked finish through the public action path",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should be recorded");

    let status = work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
        .expect("status after retry recovery");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "an explicit retry must admit fresh verification even while the old blocked projection is visible: {status:#?}"
    );
    require_current_action_admission(directory.path(), "WI-BLOCKED", "run_verification", &runtime)
        .expect("the execution admission must consume the same retry authorization");
}

#[test]
fn pending_retry_remains_idempotent_after_same_version_runtime_rebuild() {
    let directory = repository();
    let original_runtime = current_runtime();
    let mut retry = receipt(&directory, "retry remains bound across a rebuild");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(original_runtime.runtime_version);
    retry["runtimeDigest"] = json!(original_runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:06:30Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &original_runtime)
        .expect("initial retry recovery");

    let rebuilt_runtime = RuntimeContext {
        runtime_version: original_runtime.runtime_version.clone(),
        protocol_version: original_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-0.2.31"),
    };
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &rebuilt_runtime)
        .expect("the exact pending retry marker remains idempotent after a same-version rebuild");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &rebuilt_runtime)
            .expect("status after same-version rebuild");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "the current Runtime action, rather than a redundant preflight, must remain admitted: {status:#?}"
    );
    require_current_action_admission(
        directory.path(),
        "WI-BLOCKED",
        "run_verification",
        &rebuilt_runtime,
    )
    .expect("same-version rebuild retains current verification admission");
}

#[test]
fn pending_retry_survives_finalize_plan_but_rejects_unbound_contract_mutation() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    let mut retry = receipt(&directory, "retry before binding the reviewed resource");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding-finalize-plan".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request:
                "https://github.com/example/ai-cockpit/pull/recovery-binding-finalize-plan".into(),
        },
    )
    .expect("finalize-plan should preserve the authorized retry");
    anchor_resource_binding(directory.path(), id);
    review_bound_resource(directory.path(), id);

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("contract");
    contract["title"] = json!("unbound contract mutation");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract JSON"),
    )
    .expect("tamper contract");
    let error = preflight_work_item_with_runtime(directory.path(), &contract_path, &runtime)
        .expect_err("unbound Contract mutation must invalidate the pending retry");
    let broken_chain = "amendment Contract transition chain is discontinuous";
    assert!(
        error.to_string().contains(broken_chain),
        "unexpected error: {error}"
    );
    let status_error = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime)
        .expect_err("status must not project the tampered Contract as an admissible retry");
    assert!(
        status_error
            .to_string()
            .contains("exact start/checkpoint/history bindings"),
        "{status_error}"
    );
    assert!(
        require_current_action_admission(directory.path(), id, "run_verification", &runtime)
            .is_err(),
        "an unbound Contract must not be verified under the old retry"
    );
}

#[test]
fn pending_retry_survives_a_bounded_contract_amendment() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    let mut retry = receipt(&directory, "retry before a bounded Contract amendment");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:03:30Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding-amendment".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/recovery-binding-amendment"
                .into(),
        },
    )
    .expect("finalize-plan");
    anchor_resource_binding(directory.path(), id);
    amend_work_item_contract(
        directory.path(),
        id,
        &json!({
            "acceptanceAppend": ["the bounded amendment remains linked to the retry"]
        }),
        "cover a bounded Contract amendment after retry",
    )
    .expect("bounded Contract amendment");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    preflight_work_item(directory.path(), &contract_path)
        .expect("preflight after bounded Contract amendment");
    record_human_preflight_review(directory.path(), id);

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);
}

#[test]
fn retry_recovery_accepts_a_lifecycle_state_failure_with_red_preflight() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("finish_ready");
    summary["preflightState"] = json!("red");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after restoring the lifecycle state");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(
        &directory,
        "retry the governance transition after a red preflight",
    );
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:05:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("lifecycle state failure remains explicitly retryable");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["preflightState"], "red");
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
}

#[test]
fn same_version_runtime_rebuild_marks_old_receipt_stale_without_retry_recovery() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-same-version"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "same-version-runtime-rebuild".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_ne!(
        summary.get("recoveryRetryPending"),
        Some(&json!(true)),
        "a same-version executable rebuild must not require a retry decision"
    );

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status before candidate action");
    assert!(
        !status.blockers.contains(&"governance_red".into()),
        "a valid prior receipt from a rebuilt same-version Runtime is stale, not contradictory"
    );
    assert!(status.missing_evidence.contains(&"evidence_stale".into()));

    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "the candidate must admit a new exact-executable verification, not reuse the old receipt: {status:#?}"
    );
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "rebuilt-runtime-fresh-verification".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    let original_summary = fs::read(&summary_path).unwrap();
    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let original_evidence = fs::read(&evidence_path).unwrap();
    let mut corrupted_policy: serde_json::Value =
        serde_json::from_slice(&original_summary).unwrap();
    corrupted_policy["taskOutcomeProjectionPolicy"]["producerRuntimeDigest"] =
        json!(Digest::sha256_bytes(b"foreign").to_string());
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&corrupted_policy).unwrap(),
    )
    .unwrap();
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err(),
        "foreign prior policy must be rejected"
    );
    assert_eq!(
        fs::read(&evidence_path).unwrap(),
        original_evidence,
        "failed publication must preserve prior evidence"
    );
    fs::write(&summary_path, &original_summary).unwrap();
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).unwrap(),
        &candidate_runtime,
        &snapshot,
    )
    .expect("record new executable's fresh evidence");
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/evidence/WI-BLOCKED.verification.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        evidence["runtimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
    assert_eq!(
        evidence["receipt"]["runtimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(
        summary["taskOutcomeProjectionPolicy"]["producerRuntimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
}

#[test]
fn source_and_runtime_change_require_retry_before_verification_execution() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"changed-source-and-runtime"),
    };
    let original_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "before-source-and-runtime-change".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("old verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt"),
        &previous_runtime,
        &original_snapshot,
    )
    .expect("record old verification");
    fs::create_dir_all(directory.path().join("src")).expect("src directory");
    fs::write(directory.path().join("src/lib.rs"), "pub fn changed() {}\n").expect("source change");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    preflight_work_item_with_runtime(directory.path(), &contract_path, &candidate_runtime)
        .expect("current preflight");
    let candidate_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("candidate snapshot");
    let source_only = require_verification_preconditions(
        directory.path(),
        "WI-BLOCKED",
        &previous_runtime,
        &candidate_snapshot,
    );
    assert!(
        source_only.err().is_none_or(|error| !error
            .to_string()
            .contains("source and Runtime identity both changed")),
        "a source-only edit must keep its separate admission path"
    );
    let error = require_verification_preconditions(
        directory.path(),
        "WI-BLOCKED",
        &candidate_runtime,
        &candidate_snapshot,
    )
    .expect_err("a replacement receipt would be rejected after an expensive run");
    assert!(
        error.to_string().contains("native retry"),
        "the pre-execution reason must identify the required native retry: {error}"
    );
}

#[test]
fn same_version_runtime_rebuild_does_not_hide_a_malformed_old_receipt() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-with-invalid-receipt"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "same-version-runtime-malformed-receipt".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let mut evidence: serde_json::Value =
        serde_json::from_slice(&fs::read(&evidence_path).unwrap()).unwrap();
    evidence["receipt"]["passed"] = json!(false);
    evidence["receiptDigest"] = json!(
        cockpit_protocol::digest_json(&evidence["receipt"])
            .expect("recompute receipt digest")
            .to_string()
    );
    fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status with malformed predecessor receipt");
    assert!(
        status.blockers.contains(&"governance_red".into())
            && status
                .missing_evidence
                .contains(&"evidence_contradictory".into()),
        "same-version Runtime rebuild must not downgrade a malformed receipt to stale: {status:#?}"
    );
    let damaged = fs::read(&evidence_path).unwrap();
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "malformed-prior-candidate".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err(),
        "malformed predecessor must block replacement"
    );
    assert_eq!(
        fs::read(&evidence_path).unwrap(),
        damaged,
        "failed publication must preserve damaged historical bytes"
    );
}

#[test]
fn different_runtime_version_still_requires_an_explicit_retry_recovery() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: "0.2.32".into(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.32"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "different-runtime-version".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-version verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-version evidence");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status after Runtime version change");
    assert!(
        status.blockers.contains(&"governance_red".into())
            && status
                .missing_evidence
                .contains(&"evidence_contradictory".into()),
        "a Runtime version change must retain the explicit recovery boundary: {status:#?}"
    );
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification")
    );
    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let original = fs::read(&evidence_path).unwrap();
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "different-version-candidate".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err()
    );
    assert_eq!(fs::read(&evidence_path).unwrap(), original);
}

#[test]
fn retry_recovery_classifies_previous_runtime_evidence_as_stale_before_verify() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let current_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"runtime-current"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "runtime-transition-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("checkpointed");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after the Runtime changed");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["title"] = json!("Contract revised before replacement verification");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();

    let mut retry = receipt(&directory, "retry after the Runtime changed");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(current_runtime.runtime_version);
    retry["runtimeDigest"] = json!(current_runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &current_runtime)
        .expect("retry recovery");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime)
            .expect("status before replacement verification");
    assert!(
        !status
            .missing_evidence
            .contains(&"evidence_contradictory".into()),
        "runtime transition should be stale under an explicit retry"
    );
    assert!(status.missing_evidence.contains(&"evidence_stale".into()));
    assert_action_admitted(
        directory.path(),
        "WI-BLOCKED",
        "run_verification",
        &current_runtime,
    );
}

#[test]
fn retry_verify_preflight_finish_keeps_recovery_receipt_bound_to_the_attempt() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/recovery-binding".into(),
        },
    )
    .expect("finalization plan");
    anchor_resource_binding(directory.path(), id);
    review_bound_resource(directory.path(), id);

    let mut retry = receipt(&directory, "retry the failed lifecycle attempt");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:00:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let outcome_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.outcome.json"));
    let mut projected_outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("outcome")).expect("outcome JSON");
    projected_outcome["summary"] = json!("A later Runtime projection kept the item recoverable.");
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&projected_outcome).expect("projected outcome bytes"),
    )
    .expect("projected outcome");
    let events_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let event = json!({
        "schemaVersion": 1,
        "eventId": "blocked-after-retry",
        "repositoryId": repository_id(directory.path()),
        "workItemId": id,
        "eventType": "blocked",
        "timestamp": "2026-08-28T05:01:00Z",
        "detail": "Runtime projected a recoverable retry state",
        "evidenceRefs": [],
        "relatedEventIds": [],
        "correctionOf": null
    });
    use std::io::Write;
    let mut events = fs::OpenOptions::new()
        .append(true)
        .open(&events_path)
        .expect("events");
    writeln!(
        events,
        "{}",
        serde_json::to_string(&event).expect("event JSON")
    )
    .expect("append event");

    let projected = outcome_v2_with_runtime(directory.path(), id, &runtime)
        .expect("Runtime-owned retry projection remains readable");
    assert_eq!(
        projected
            .recovery_decision
            .as_ref()
            .map(|value| value.decision.as_str()),
        Some("retry")
    );

    let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
    let snapshot = git.snapshot().expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "recovery-binding-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &snapshot,
    )
    .expect("record verification");

    let recovered_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/work-items/active/{id}.summary.json")),
        )
        .expect("summary after retry verification"),
    )
    .expect("summary JSON");
    assert!(
        recovered_summary.get("recoveryRetryPending").is_none(),
        "fresh verification must consume the retry marker projection"
    );
    assert!(
        recovered_summary.get("recoveryRetryDecisionPath").is_none(),
        "fresh verification must not leave a stale retry path projection"
    );

    assert_action_admitted(directory.path(), id, "finish", &runtime);
    finish_work_item_with_runtime(directory.path(), id, &runtime)
        .expect("finish after retry verification");
}

#[test]
fn retry_after_previous_completion_appends_a_new_completion_without_rewriting_history() {
    let (directory, runtime) = ready_finished_active_repository();
    let id = "WI-BLOCKED";
    let events_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let historical_event_bytes = fs::read(&events_path).expect("historical events");

    let mut retry = receipt(&directory, "retry after a previously completed attempt");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:02:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
    let snapshot = git.snapshot().expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "retry-after-completion-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &snapshot,
    )
    .expect("record verification");
    assert_action_admitted(directory.path(), id, "finish", &runtime);
    finish_work_item_with_runtime(directory.path(), id, &runtime)
        .expect("retry finish must append after a previous completion");

    let events_after = fs::read(&events_path).expect("events after retry");
    assert!(
        events_after.starts_with(&historical_event_bytes),
        "retry must preserve the prior completion event bytes"
    );
    assert_eq!(
        String::from_utf8_lossy(&events_after)
            .matches("\"eventType\":\"completed\"")
            .count(),
        2,
        "retry should append exactly one current completion"
    );
}

#[test]
fn retry_cannot_downgrade_a_completed_predecessor_after_finish_markers_are_removed() {
    for remove_event_binding in [false, true] {
        let (directory, runtime) = ready_finished_active_repository();
        let id = "WI-BLOCKED";
        let active = directory.path().join(".ai/work-items/active");
        let summary_path = active.join(format!("{id}.summary.json"));
        let mut summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        summary
            .as_object_mut()
            .unwrap()
            .remove("taskOutcomeProjectionPolicy");
        summary["lifecycleFacts"]
            .as_object_mut()
            .unwrap()
            .remove("taskOutcomeProjectionFinishBinding");
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

        if remove_event_binding {
            let events_path = active.join(format!("{id}.events.jsonl"));
            let mut events = String::new();
            for line in fs::read_to_string(&events_path).unwrap().lines() {
                let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
                if value["eventType"] == "completed" {
                    value.as_object_mut().unwrap().remove("projectionBinding");
                }
                events.push_str(&serde_json::to_string(&value).unwrap());
                events.push('\n');
            }
            fs::write(events_path, events).unwrap();
        }

        let mut retry = receipt(&directory, "reject marker deletion after completion");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-23T00:08:00Z");
        let error = record_recovery_decision(directory.path(), id, &retry, &runtime)
            .expect_err("a completion declaration cannot be downgraded into an early retry");
        assert!(
            error.to_string().contains("completion event exists"),
            "unexpected rejection for remove_event_binding={remove_event_binding}: {error}"
        );
        let unchanged: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        assert_eq!(unchanged["state"], "finish_ready");
        assert!(unchanged.get("recoveryRetryPending").is_none());
        assert!(
            !directory
                .path()
                .join(format!(".ai/decisions/{id}.recovery.json"))
                .exists()
        );
    }
}

#[test]
fn contract_amendment_allows_fresh_verification_to_reconcile_stale_evidence() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();

    let initial_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("initial snapshot");
    let initial_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "contract-amendment-initial-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("initial verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&initial_run.receipt).expect("initial receipt JSON"),
        &runtime,
        &initial_snapshot,
    )
    .expect("initial verification");

    let mut retry = receipt(
        &directory,
        "retry after binding the reviewed resource context",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:04:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(directory.path(), &contract).expect("refresh preflight before binding");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/contract-amendment-recovery".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/355".into(),
        },
    )
    .expect("finalization plan");
    anchor_resource_binding(directory.path(), id);
    let history = cockpit_repository::read_work_item_contract_amendments(directory.path(), id)
        .expect("native resource binding journal");
    assert_eq!(history.len(), 1);
    assert_ne!(
        history[0].previous_contract_digest,
        history[0].new_contract_digest
    );
    review_bound_resource(directory.path(), id);

    let stale_status = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime)
        .expect("stale predecessor evidence should remain recoverable");
    assert!(
        !stale_status
            .missing_evidence
            .contains(&"evidence_contradictory".into())
    );
    assert_action_admitted(directory.path(), id, "run_verification", &runtime);

    let refreshed_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("refreshed snapshot");
    let refreshed_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "contract-amendment-fresh-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("fresh verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&refreshed_run.receipt).expect("fresh receipt JSON"),
        &runtime,
        &refreshed_snapshot,
    )
    .expect("fresh verification should reconcile the amendment");

    assert_action_admitted(directory.path(), id, "finish", &runtime);
}

#[test]
fn pending_retry_requires_a_matching_receipt_at_each_lifecycle_boundary() {
    for case in ["missing", "misnamed", "tampered"] {
        let directory = repository();
        let id = "WI-BLOCKED";
        let runtime = current_runtime();
        plan_resource_finalization(
            directory.path(),
            id,
            &ResourceFinalizationContext {
                branch: "feature/recovery-binding-negative".into(),
                worktree: directory.path().display().to_string(),
                base_branch: "main".into(),
                base_remote: "origin".into(),
                provider: "github".into(),
                pull_request:
                    "https://github.com/example/ai-cockpit/pull/recovery-binding-negative".into(),
            },
        )
        .expect("finalization plan");

        let mut retry = receipt(&directory, "retry with a pending current receipt");
        retry["decision"] = json!("retry");
        retry
            .as_object_mut()
            .expect("retry receipt object")
            .remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:02:00Z");
        record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

        let canonical = directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json");
        match case {
            "missing" => fs::remove_file(&canonical).expect("remove retry receipt"),
            "misnamed" => fs::rename(
                &canonical,
                directory
                    .path()
                    .join(".ai/decisions/WI-BLOCKED.recovery.misnamed.json"),
            )
            .expect("rename retry receipt"),
            "tampered" => {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&fs::read(&canonical).expect("retry receipt"))
                        .expect("retry receipt JSON");
                value["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"stale-summary"));
                fs::write(
                    &canonical,
                    serde_json::to_vec_pretty(&value).expect("receipt JSON"),
                )
                .expect("tamper retry receipt");
            }
            _ => unreachable!(),
        }

        let outcome = outcome_v2_with_runtime(directory.path(), id, &runtime)
            .expect("invalid pending retry remains renderable");
        assert_eq!(outcome.state, OutcomeState::Unknown, "{case}");
        assert_eq!(
            outcome.decision_state,
            Some(cockpit_core::DecisionState::Red),
            "{case}"
        );
        assert!(
            outcome
                .unknowns
                .contains(&"recovery_decision_invalid".into()),
            "{case}: {:?}",
            outcome.unknowns
        );

        let contract_path = directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.contract.json");
        let preflight =
            preflight_work_item_with_runtime(directory.path(), &contract_path, &runtime)
                .expect_err("preflight must not trust a pending marker alone");
        assert!(
            preflight.to_string().contains("recovery_decision_invalid"),
            "{case}: {preflight}"
        );

        let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
        let snapshot = git.snapshot().expect("snapshot");
        let run = run_repository_verification(
            directory.path(),
            &RepositoryVerificationRequest {
                node_id: "recovery-binding-negative-check".into(),
                program: "true".into(),
                args: Vec::new(),
                scope: vec!["src/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("verification run");
        let record = record_verification_with_runtime(
            directory.path(),
            id,
            &serde_json::to_value(&run.receipt).expect("receipt JSON"),
            &runtime,
            &snapshot,
        )
        .expect_err("verification must not trust a pending marker alone");
        assert!(
            record.to_string().contains("recovery_decision_invalid"),
            "{case}: {record}"
        );

        let finish = finish_work_item_with_runtime(directory.path(), id, &runtime)
            .expect_err("finish must not trust a pending marker alone");
        assert!(
            finish.to_string().contains("recovery_decision_invalid"),
            "{case}: {finish}"
        );
    }
}

#[test]
fn newer_retry_receipt_supersedes_stale_contract_binding_in_append_only_chain() {
    let directory = repository();
    let runtime = current_runtime();

    let mut first = receipt(&directory, "record the initial retry");
    first["decision"] = json!("retry");
    first.as_object_mut().unwrap().remove("successorWorkItemId");
    first["runtimeVersion"] = json!(runtime.runtime_version);
    first["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    first["decidedAt"] = json!("2026-08-23T00:06:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &first, &runtime)
        .expect("initial retry receipt");

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["title"] = json!("amended recovery");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();

    let mut second = receipt(&directory, "record the amended retry");
    second["decision"] = json!("retry");
    second
        .as_object_mut()
        .unwrap()
        .remove("successorWorkItemId");
    second["runtimeVersion"] = json!(runtime.runtime_version);
    second["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    second["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &second, &runtime)
        .expect("amended retry receipt");

    let outcome = outcome_v2_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
        .expect("newer valid recovery receipt should be selected");
    assert_eq!(
        outcome.recovery_decision.as_ref().unwrap().reason,
        "record the amended retry"
    );
}

#[test]
fn superseded_predecessor_preserves_bytes_and_closes_without_current_verification() {
    let directory = repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.13".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.13"),
    };
    let mut first = receipt(&directory, "create an explicit successor");
    first["runtimeVersion"] = json!(runtime.runtime_version);
    first["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &first, &runtime)
        .expect("successor receipt");
    let successor_contract = directory
        .path()
        .join(".ai/work-items/active/WI-SUCCESSOR.contract.json");
    let mut successor =
        serde_json::from_slice::<serde_json::Value>(&fs::read(&successor_contract).unwrap())
            .unwrap();
    successor["predecessorWorkItemId"] = json!("WI-BLOCKED");
    successor["predecessorContractDigest"] = first["predecessorContractDigest"].clone();
    fs::write(
        &successor_contract,
        serde_json::to_vec_pretty(&successor).unwrap(),
    )
    .unwrap();
    start_work_item_with_options(
        directory.path(),
        "WI-SUCCESSOR",
        "continue on the successor",
        "continue the bounded successor work",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["successor remains independently governed".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("activate recovery successor scaffold");

    let predecessor_contract = fs::read(
        directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.contract.json"),
    )
    .unwrap();
    let predecessor_summary = fs::read(
        directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.summary.json"),
    )
    .unwrap();
    let predecessor_outcome = fs::read(
        directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.outcome.json"),
    )
    .unwrap();
    let mut supersede = receipt(&directory, "supersede the historical predecessor");
    supersede["decision"] = json!("supersede");
    supersede["decidedAt"] = json!("2026-08-23T00:02:00Z");
    supersede["runtimeVersion"] = json!(runtime.runtime_version);
    supersede["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &supersede, &runtime)
        .expect("supersession receipt");

    let historical_variant = "WI-BLOCKED.outcome.finish-recovery.json";
    let historical_bytes = br#"{"state":"blocked","workItemId":"WI-BLOCKED"}"#;
    fs::write(
        directory
            .path()
            .join(".ai/work-items/active")
            .join(historical_variant),
        historical_bytes,
    )
    .expect("historical supersession variant");

    archive_work_item(directory.path(), "WI-BLOCKED").expect("superseded archive");
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive")
                .join(historical_variant),
        )
        .expect("archived historical supersession variant"),
        historical_bytes
    );
    let superseded_manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-BLOCKED.archive.json"),
        )
        .expect("superseded manifest"),
    )
    .expect("superseded manifest JSON");
    assert_eq!(
        superseded_manifest["historicalArtifacts"][0]["path"],
        format!(".ai/work-items/archive/{historical_variant}")
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-BLOCKED.contract.json")
        )
        .unwrap(),
        predecessor_contract
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-BLOCKED.summary.json")
        )
        .unwrap(),
        predecessor_summary
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(".ai/work-items/archive/WI-BLOCKED.outcome.json")
        )
        .unwrap(),
        predecessor_outcome
    );

    let archive_root = directory.path().join(".ai/work-items/archive");
    let archived_contract: serde_json::Value =
        serde_json::from_slice(&fs::read(archive_root.join("WI-BLOCKED.contract.json")).unwrap())
            .unwrap();
    let archived_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(archive_root.join("WI-BLOCKED.summary.json")).unwrap())
            .unwrap();
    let archived_outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(archive_root.join("WI-BLOCKED.outcome.json")).unwrap())
            .unwrap();
    let archived_events = fs::read(archive_root.join("WI-BLOCKED.events.jsonl")).unwrap();
    let mut invalid_historical = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": "WI-BLOCKED",
        "repositoryId": repository_id(directory.path()),
        "predecessorWorkItemId": "WI-BLOCKED",
        "predecessorContractDigest": cockpit_protocol::digest_json(&archived_contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&archived_summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&archived_outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&archived_events),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:owner",
        "authoritySource": "repository-owner",
        "reason": "historical unbound successor",
        "evidenceRefs": [".ai/work-items/archive/WI-BLOCKED.outcome.json"],
        "policyRefs": ["docs/reference/agent-workflow.md"],
        "decidedAt": "2026-08-23T00:01:00Z",
        "resumeCondition": "continue on the successor Work Item"
    });
    invalid_historical["successorWorkItemId"] = json!("WI-SUCCESSOR");
    invalid_historical["successorBindingMode"] = json!("legacy_terminal_evidence");
    let invalid_digest = cockpit_protocol::digest_json(&invalid_historical).unwrap();
    fs::write(
        directory.path().join(format!(
            ".ai/decisions/WI-BLOCKED.recovery.{}.json",
            invalid_digest.to_string().strip_prefix("sha256:").unwrap()
        )),
        serde_json::to_vec_pretty(&invalid_historical).unwrap(),
    )
    .expect("historical invalid recovery receipt");

    close_work_item_with_structured_decision(
        directory.path(),
        "WI-BLOCKED",
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "repository-owner".into(),
            reason: "historical predecessor superseded without rewriting evidence".into(),
            evidence_refs: vec![".ai/decisions/WI-BLOCKED.recovery.json".into()],
            policy_refs: vec!["docs/reference/agent-workflow.md".into()],
            decided_at: "2026-08-23T00:03:00Z".into(),
            resume_condition: Some("continue on the successor Work Item".into()),
        },
    )
    .expect("close superseded predecessor");

    let input = outcome_render_input(directory.path(), "WI-BLOCKED").expect("historical outcome");
    assert_eq!(
        input.outcome.historical_status.as_deref(),
        Some("superseded")
    );
    assert_eq!(
        input.outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    let handoff = render_human_outcome(&input, "zh");
    assert!(handoff.starts_with("Outcome: 🟡"), "{handoff}");
    assert!(!handoff.contains("失败 gate"), "{handoff}");
    assert!(!handoff.contains("修复失败的治理条件"), "{handoff}");

    let current_runtime_outcome =
        outcome_v2_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime())
            .expect("older archived recovery remains historical under the current Runtime");
    assert_eq!(
        current_runtime_outcome.historical_status.as_deref(),
        Some("superseded")
    );
    assert!(
        !current_runtime_outcome
            .unknowns
            .contains(&"recovery_decision_invalid".into())
    );
}

#[test]
fn supersede_accepts_a_successor_bound_before_a_predecessor_amendment() {
    let directory = repository();
    let root = directory.path();
    let runtime = current_runtime();

    let mut successor = receipt(&directory, "continue the bounded recovery");
    successor["runtimeVersion"] = json!(runtime.runtime_version);
    successor["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(root, "WI-BLOCKED", &successor, &runtime).expect("successor receipt");
    let historical_contract_digest = successor["predecessorContractDigest"].clone();

    amend_work_item_contract(
        root,
        "WI-BLOCKED",
        &json!({
            "acceptanceAppend": [
                "the historical successor binding remains authoritative after a bounded amendment"
            ]
        }),
        "cover the amended predecessor cleanup boundary",
    )
    .expect("bounded predecessor amendment");

    let contract_path = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let amended_contract = fs::read(&contract_path).expect("amended Contract");
    let amended_contract_digest = cockpit_protocol::digest_json(
        &serde_json::from_slice::<serde_json::Value>(&amended_contract).unwrap(),
    )
    .unwrap()
    .to_string();
    assert_ne!(
        amended_contract_digest,
        historical_contract_digest.as_str().unwrap()
    );

    let summary_path = root.join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let outcome_path = root.join(".ai/work-items/active/WI-BLOCKED.outcome.json");
    let events_path = root.join(".ai/work-items/active/WI-BLOCKED.events.jsonl");
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).expect("amended Summary");
    let outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).unwrap()).expect("predecessor Outcome");
    let supersede = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "supersede",
        "workItemId": "WI-BLOCKED",
        "repositoryId": repository_id(root),
        "predecessorWorkItemId": "WI-BLOCKED",
        "predecessorContractDigest": historical_contract_digest,
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(&events_path).unwrap()),
        "successorWorkItemId": "WI-SUCCESSOR",
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:owner",
        "authoritySource": "repository-owner",
        "reason": "close the amended predecessor through its existing successor lineage",
        "evidenceRefs": [
            ".ai/decisions/WI-BLOCKED.recovery.json",
            ".ai/work-items/active/WI-SUCCESSOR.contract.json"
        ],
        "policyRefs": ["docs/reference/agent-workflow.md"],
        "decidedAt": "2026-08-23T00:02:30Z",
        "resumeCondition": "continue on the existing successor Work Item"
    });
    record_recovery_decision(root, "WI-BLOCKED", &supersede, &runtime)
        .expect("supersede should consume the historical checkpoint binding");

    archive_work_item(root, "WI-BLOCKED").expect("superseded archive");
    assert_eq!(
        fs::read(root.join(".ai/work-items/archive/WI-BLOCKED.contract.json"))
            .expect("archived Contract"),
        amended_contract
    );
}

#[test]
fn snapshot_digest_is_stable_when_the_same_source_change_is_committed() {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    fs::write(
        directory.path().join("src.rs"),
        "pub fn value() -> u8 { 1 }\n",
    )
    .expect("source");
    commit(directory.path(), "initial source");

    fs::write(
        directory.path().join("src.rs"),
        "pub fn value() -> u8 { 2 }\n",
    )
    .expect("updated source");
    let dirty = repository_snapshot_digest(directory.path());
    commit(directory.path(), "commit the same source change");
    let committed = repository_snapshot_digest(directory.path());

    assert_eq!(dirty, committed);
}

#[test]
fn successor_does_not_transfer_predecessor_pr_or_branch_resource() {
    let directory = ready_archived_repository();
    let root = directory
        .path()
        .canonicalize()
        .expect("canonical resource fixture");
    let predecessor = "WI-ARCHIVED-RECOVERY";
    let successor = "WI-RESOURCE-INDEPENDENT-SUCCESSOR";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let archive = root.join(".ai/work-items/archive");
    let original = [
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "archive.json",
    ]
    .map(|suffix| {
        let path = archive.join(format!("{predecessor}.{suffix}"));
        let bytes = fs::read(&path).expect("original predecessor artifact");
        (path, bytes)
    });
    let contract: Value = serde_json::from_slice(&original[0].1).unwrap();
    assert_eq!(
        contract["resourceContext"]["branch"],
        "feature/archived-recovery"
    );
    assert_eq!(
        contract["resourceContext"]["pullRequest"],
        "https://github.com/example/ai-cockpit/pull/340"
    );
    let decision = archived_recovery_receipt(&directory, "successor", Some(successor), &runtime);
    record_recovery_decision(&root, predecessor, &decision, &runtime)
        .expect("native successor decision");
    let recovery_path = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let recovery_bytes = fs::read(&recovery_path).expect("native recovery receipt");
    cockpit_repository::start_work_item_with_options_and_runtime(
        &root,
        successor,
        "continue without resource inheritance",
        "keep predecessor resources bound to the predecessor",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["no implicit predecessor PR or branch binding".into()],
            ..WorkItemStartOptions::default()
        },
        &runtime,
    )
    .expect("normal native successor activation without a resource override");
    let current: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{successor}.contract.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(current["predecessorWorkItemId"], predecessor);
    assert!(
        current.get("resourceContext").is_none_or(Value::is_null),
        "successor must not inherit the predecessor context: {current}"
    );
    assert!(
        !root
            .join(format!(".ai/decisions/{successor}.resource-context.json"))
            .exists()
    );
    assert_eq!(
        fs::read(recovery_path).unwrap(),
        recovery_bytes,
        "activation preserves the original native recovery receipt"
    );
    for (path, bytes) in original {
        assert_eq!(
            fs::read(&path).unwrap(),
            bytes,
            "predecessor artifact changed: {path:?}"
        );
    }
}

#[test]
fn archived_pending_finalization_requires_explicit_supersede_recovery_before_close() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };

    let before =
        outcome_render_input_with_runtime(directory.path(), id, &runtime).expect("outcome");
    assert_eq!(
        before.outcome.state,
        OutcomeState::Verified,
        "the archive preserves the successful verification fact"
    );
    assert_eq!(
        before.outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow),
        "pending finalization remains an actionable non-terminal decision state"
    );
    assert_eq!(
        before.finalization.state, "receipt_missing",
        "the structured finalization projection carries the resource-cleanup gap"
    );
    assert!(
        before
            .outcome
            .unknowns
            .contains(&"close_decision_pending".into()),
        "the independent close authorization gap remains explicit"
    );
    assert!(
        render_human_outcome(&before, "zh").starts_with("Outcome: 🟡"),
        "the current observation keeps the verification fact but visibly marks closure as pending"
    );

    let predecessor_contract = fs::read(
        directory
            .path()
            .join(format!(".ai/work-items/archive/{id}.contract.json")),
    )
    .unwrap();
    let successor =
        archived_recovery_receipt(&directory, "successor", Some("WI-ARCHIVED-NEXT"), &runtime);
    record_recovery_decision(directory.path(), id, &successor, &runtime)
        .expect("successor recovery decision");
    let mut wrong_binding =
        archived_recovery_receipt(&directory, "supersede", Some("WI-ARCHIVED-NEXT"), &runtime);
    wrong_binding["decidedAt"] = json!("2026-08-28T00:00:30Z");
    wrong_binding["predecessorArchiveManifestDigest"] =
        json!(Digest::sha256_bytes(b"wrong-manifest").to_string());
    let error = record_recovery_decision(directory.path(), id, &wrong_binding, &runtime)
        .expect_err("foreign manifest binding must fail closed");
    assert!(
        error
            .to_string()
            .contains("archive_manifest_digest_mismatch")
    );
    let mut supersede =
        archived_recovery_receipt(&directory, "supersede", Some("WI-ARCHIVED-NEXT"), &runtime);
    supersede["decidedAt"] = json!("2026-08-28T00:01:00Z");
    record_recovery_decision(directory.path(), id, &supersede, &runtime)
        .expect("supersede recovery decision");

    let close = close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "repository-owner".into(),
            reason: "close the immutable predecessor after explicit supersede recovery".into(),
            evidence_refs: vec![format!(".ai/decisions/{id}.recovery.json")],
            policy_refs: vec!["docs/reference/agent-workflow.md".into()],
            decided_at: "2026-08-28T00:01:00Z".into(),
            resume_condition: Some("continue on WI-ARCHIVED-NEXT".into()),
        },
        &runtime,
    );
    assert!(
        close.is_ok(),
        "valid supersede recovery should permit close: {close:?}"
    );
    assert_eq!(
        fs::read(
            directory
                .path()
                .join(format!(".ai/work-items/archive/{id}.contract.json")),
        )
        .unwrap(),
        predecessor_contract,
        "recovery must not rewrite predecessor archive bytes"
    );
}

#[test]
fn supersede_quarantines_a_bound_optional_archive_report_mismatch() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let archive = directory.path().join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{id}.archive.json"));
    let manifest_bytes = fs::read(&manifest_path).unwrap();
    let manifest_digest = Digest::sha256_bytes(&manifest_bytes);
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
    let expected_markdown_digest: Digest =
        serde_json::from_value(manifest["files"]["taskReportMarkdownDigest"].clone()).unwrap();
    let markdown_path = archive.join(format!("{id}.task-report.md"));
    let mut markdown = fs::read(&markdown_path).expect("archived Task Outcome Markdown");
    markdown.extend_from_slice(b"\nHistorical recovery note.");
    fs::write(&markdown_path, markdown).expect("tamper only optional report bytes");

    let successor =
        archived_recovery_receipt(&directory, "successor", Some("WI-ARCHIVED-NEXT"), &runtime);
    record_recovery_decision(directory.path(), id, &successor, &runtime)
        .expect("successor recovery decision");
    let mut supersede =
        archived_recovery_receipt(&directory, "supersede", Some("WI-ARCHIVED-NEXT"), &runtime);
    supersede["decidedAt"] = json!("2026-08-28T00:01:00Z");
    supersede["predecessorArchiveManifestDigest"] = json!(manifest_digest.to_string());
    record_recovery_decision(directory.path(), id, &supersede, &runtime)
        .expect("manifest-bound supersede recovery decision");

    let close = close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        id,
        &HumanDecision {
            decision: "superseded".into(),
            actor: "human:owner".into(),
            authority_source: "repository-owner".into(),
            reason: "quarantine an immutable historical report mismatch without rewriting it"
                .into(),
            evidence_refs: vec![format!(".ai/decisions/{id}.recovery.json")],
            policy_refs: vec!["docs/reference/agent-workflow.md".into()],
            decided_at: "2026-08-28T00:01:00Z".into(),
            resume_condition: Some("continue on WI-ARCHIVED-NEXT".into()),
        },
        &runtime,
    )
    .expect("bound optional mismatch may be quarantined");
    assert_eq!(close.state, "closed");

    let decision: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/decisions/{id}.close.json")),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        decision["historicalArchiveIntegrity"]["state"],
        json!("quarantined")
    );
    assert_eq!(
        decision["historicalArchiveIntegrity"]["artifact"],
        json!("taskReportMarkdown")
    );
    assert_eq!(
        decision["historicalArchiveIntegrity"]["expectedDigest"],
        json!(expected_markdown_digest.to_string())
    );
    assert_eq!(
        decision["historicalArchiveIntegrity"]["actualDigest"],
        json!(Digest::sha256_bytes(&fs::read(&markdown_path).unwrap()).to_string())
    );
    assert_eq!(
        decision["historicalArchiveIntegrity"]["manifestDigest"],
        json!(manifest_digest.to_string())
    );

    let input = outcome_render_input_with_runtime(directory.path(), id, &runtime).expect("outcome");
    assert_eq!(
        input.outcome.historical_status.as_deref(),
        Some("superseded")
    );
    assert_eq!(
        input.outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert!(render_human_outcome(&input, "en").starts_with("Outcome: 🟡"));
    assert!(
        !input
            .outcome
            .unknowns
            .contains(&"outcome_report_invalid".into())
    );
}

#[test]
fn supersede_quarantine_requires_the_exact_manifest_and_unchanged_required_artifacts() {
    for attack in ["missing_manifest_binding", "outcome_json", "events"] {
        let directory = ready_archived_repository();
        let id = "WI-ARCHIVED-RECOVERY";
        let runtime = RuntimeContext {
            runtime_version: "0.2.33".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
        };
        let archive = directory.path().join(".ai/work-items/archive");
        let manifest_path = archive.join(format!("{id}.archive.json"));
        let manifest_digest = Digest::sha256_bytes(&fs::read(&manifest_path).unwrap());
        let markdown_path = archive.join(format!("{id}.task-report.md"));
        let mut markdown = fs::read(&markdown_path).unwrap();
        markdown.extend_from_slice(b"\nHistorical recovery note.");
        fs::write(&markdown_path, markdown).unwrap();

        let successor =
            archived_recovery_receipt(&directory, "successor", Some("WI-ARCHIVED-NEXT"), &runtime);
        record_recovery_decision(directory.path(), id, &successor, &runtime)
            .expect("successor recovery decision");
        let mut supersede =
            archived_recovery_receipt(&directory, "supersede", Some("WI-ARCHIVED-NEXT"), &runtime);
        supersede["decidedAt"] = json!("2026-08-28T00:01:00Z");
        if attack != "missing_manifest_binding" {
            supersede["predecessorArchiveManifestDigest"] = json!(manifest_digest.to_string());
        }
        record_recovery_decision(directory.path(), id, &supersede, &runtime)
            .expect("supersede recovery decision");

        if attack == "outcome_json" {
            let outcome_path = archive.join(format!("{id}.outcome.json"));
            let mut bytes = fs::read(&outcome_path).unwrap();
            bytes.extend_from_slice(b" ");
            fs::write(outcome_path, bytes).unwrap();
        } else if attack == "events" {
            let events_path = archive.join(format!("{id}.events.jsonl"));
            let mut bytes = fs::read(&events_path).unwrap();
            bytes.extend_from_slice(b"\n");
            fs::write(events_path, bytes).unwrap();
        }

        let close = close_work_item_with_structured_decision_and_runtime(
            directory.path(),
            id,
            &HumanDecision {
                decision: "superseded".into(),
                actor: "human:owner".into(),
                authority_source: "repository-owner".into(),
                reason: "reject an incompletely bound historical report quarantine".into(),
                evidence_refs: vec![format!(".ai/decisions/{id}.recovery.json")],
                policy_refs: vec!["docs/reference/agent-workflow.md".into()],
                decided_at: "2026-08-28T00:01:00Z".into(),
                resume_condition: Some("continue on WI-ARCHIVED-NEXT".into()),
            },
            &runtime,
        );
        assert!(
            close.is_err(),
            "quarantine must reject attack case {attack}"
        );
        assert!(
            !directory
                .path()
                .join(format!(".ai/decisions/{id}.close.json"))
                .exists(),
            "a rejected quarantine must not record a close receipt"
        );
    }
}

#[test]
fn ordinary_unanchored_legacy_archive_is_not_accepted_as_terminal_recovery_evidence() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let archive = directory.path().join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{id}.archive.json"));
    let summary_path = archive.join(format!("{id}.summary.json"));
    let events_path = archive.join(format!("{id}.events.jsonl"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).expect("archived Summary");
    summary
        .as_object_mut()
        .unwrap()
        .remove("taskOutcomeProjectionPolicy");
    summary["lifecycleFacts"]
        .as_object_mut()
        .unwrap()
        .remove("taskOutcomeProjectionFinishBinding");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut events = String::new();
    for line in fs::read_to_string(&events_path).unwrap().lines() {
        let mut event: serde_json::Value = serde_json::from_str(line).unwrap();
        event.as_object_mut().unwrap().remove("projectionBinding");
        events.push_str(&serde_json::to_string(&event).unwrap());
        events.push('\n');
    }
    fs::write(&events_path, events).unwrap();

    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["files"]["summaryDigest"] =
        json!(Digest::sha256_bytes(&fs::read(&summary_path).unwrap()).to_string());
    manifest["files"]["eventsDigest"] =
        json!(Digest::sha256_bytes(&fs::read(&events_path).unwrap()).to_string());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let outcome = outcome_v2_with_runtime(directory.path(), id, &current_runtime())
        .expect("unanchored legacy evidence remains a fail-closed Outcome");
    assert!(
        outcome.state != OutcomeState::Verified
            && outcome.unknowns.contains(&"outcome_report_invalid".into()),
        "a locally recomputed manifest cannot establish an ordinary legacy anchor: {outcome:#?}"
    );
}

#[test]
fn archived_consumes_a_stale_retry_receipt_as_historical_evidence() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let mut retry = archived_recovery_receipt(&directory, "retry", None, &runtime);
    retry["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"previous-summary"));
    fs::write(
        directory
            .path()
            .join(format!(".ai/decisions/{id}.recovery.json")),
        serde_json::to_vec_pretty(&retry).unwrap(),
    )
    .unwrap();

    let outcome = outcome_v2_with_runtime(directory.path(), id, &runtime)
        .expect("stale archived retry should remain a renderable historical outcome");
    assert!(
        !outcome
            .unknowns
            .contains(&"recovery_decision_invalid".into()),
        "{outcome:?}"
    );
    assert!(outcome.recovery_decision.is_none());
    assert_ne!(outcome.historical_status.as_deref(), Some("superseded"));
}

#[test]
fn invalid_archived_recovery_cannot_bypass_finalization_gate() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    fs::write(
        directory
            .path()
            .join(format!(".ai/decisions/{id}.recovery.json")),
        b"{not-json",
    )
    .unwrap();
    let close = close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "repository-owner".into(),
            reason: "invalid recovery must not bypass finalization".into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: "2026-08-28T00:02:00Z".into(),
            resume_condition: Some("repair recovery evidence".into()),
        },
        &runtime,
    )
    .expect_err("malformed archived recovery must fail closed");
    assert!(close.to_string().contains("recovery_decision_invalid"));
}

#[test]
fn contract_amendment_accepts_legacy_checkpoint_without_typed_evidence() {
    let directory = repository();
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["title"] = json!("amended after legacy checkpoint");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();

    let amendment = revalidate_contract_amendment(
        directory.path(),
        "WI-BLOCKED",
        "bind recovery evidence scope after a legacy checkpoint",
    )
    .expect("legacy checkpoint should be upgraded during amendment");
    assert_eq!(amendment["stage"], "contract_amendment_revalidation");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.summary.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        summary["checkpointEvidence"]
            .as_array()
            .is_some_and(|entries| { entries.iter().any(|entry| entry["stage"] == "before_edit") })
    );
}

#[test]
fn supersede_requires_a_matching_existing_successor() {
    let directory = repository();
    let runtime = RuntimeContext {
        runtime_version: "0.2.13".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.13"),
    };
    let mut missing = receipt(&directory, "supersede without successor");
    missing["decision"] = json!("supersede");
    missing["runtimeVersion"] = json!(runtime.runtime_version);
    missing["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    assert!(record_recovery_decision(directory.path(), "WI-BLOCKED", &missing, &runtime).is_err());

    let mut successor = receipt(&directory, "create successor");
    successor["runtimeVersion"] = json!(runtime.runtime_version);
    successor["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &successor, &runtime)
        .expect("successor receipt");
    let successor_path = directory
        .path()
        .join(".ai/work-items/active/WI-SUCCESSOR.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&successor_path).unwrap()).unwrap();
    contract["predecessorContractDigest"] = json!(Digest::sha256_bytes(b"foreign"));
    fs::write(
        &successor_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    let mut mismatch = receipt(&directory, "supersede mismatch");
    mismatch["decision"] = json!("supersede");
    mismatch["runtimeVersion"] = json!(runtime.runtime_version);
    mismatch["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    assert!(record_recovery_decision(directory.path(), "WI-BLOCKED", &mismatch, &runtime).is_err());
}

#[test]
fn strict_successor_rejects_a_forged_legacy_binding_marker() {
    let directory = repository();
    let runtime = current_runtime();
    let mut successor = receipt(&directory, "create successor");
    successor["runtimeVersion"] = json!(runtime.runtime_version);
    successor["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    record_recovery_decision(directory.path(), "WI-BLOCKED", &successor, &runtime)
        .expect("successor receipt");

    let mut supersede = receipt(&directory, "forge legacy marker on strict successor");
    supersede["decision"] = json!("supersede");
    supersede["runtimeVersion"] = json!(runtime.runtime_version);
    supersede["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    supersede["successorBindingMode"] = json!("legacy_terminal_evidence");
    let error = record_recovery_decision(directory.path(), "WI-BLOCKED", &supersede, &runtime)
        .expect_err("strict successor must not claim legacy compatibility");
    assert!(
        error.to_string().contains("successor_binding_mode_invalid"),
        "unexpected error: {error}"
    );
}

#[test]
fn archived_legacy_binding_candidate_is_stale_when_newer_supersede_exists() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let successor_id = "WI-ARCHIVED-NEXT";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };

    let successor =
        archived_recovery_receipt(&directory, "successor", Some(successor_id), &runtime);
    record_recovery_decision(directory.path(), id, &successor, &runtime)
        .expect("successor recovery receipt");

    let mut legacy =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    legacy["successorBindingMode"] = json!("legacy_terminal_evidence");
    legacy["decidedAt"] = json!("2026-08-28T00:00:01Z");
    let digest = cockpit_protocol::digest_json(&legacy).unwrap();
    fs::write(
        directory.path().join(format!(
            ".ai/decisions/{id}.recovery.{}.json",
            digest.to_string().strip_prefix("sha256:").unwrap()
        )),
        serde_json::to_vec_pretty(&legacy).unwrap(),
    )
    .expect("legacy historical candidate");

    let mut supersede =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    supersede["decidedAt"] = json!("2026-08-28T00:01:00Z");
    record_recovery_decision(directory.path(), id, &supersede, &runtime)
        .expect("newer supersede recovery receipt");

    let outcome = outcome_v2_with_runtime(directory.path(), id, &runtime)
        .expect("legacy marker is stale once a newer valid receipt exists");
    assert_eq!(
        outcome
            .recovery_decision
            .as_ref()
            .map(|value| value.decision.as_str()),
        Some("supersede")
    );
    assert!(
        !outcome
            .unknowns
            .contains(&"recovery_decision_invalid".into()),
        "{outcome:?}"
    );
}

#[test]
fn supersede_accepts_a_terminal_legacy_successor_bound_by_recovery_receipt() {
    let directory = ready_archived_repository();
    let id = "WI-ARCHIVED-RECOVERY";
    let runtime = RuntimeContext {
        runtime_version: "0.2.33".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"archived-recovery-runtime"),
    };
    let successor_id = "WI-ARCHIVED-NEXT";
    let successor_receipt =
        archived_recovery_receipt(&directory, "successor", Some(successor_id), &runtime);
    record_recovery_decision(directory.path(), id, &successor_receipt, &runtime)
        .expect("successor recovery receipt");

    start_work_item_with_options(
        directory.path(),
        successor_id,
        "continue the recovered change",
        "complete the recovered change with terminal evidence",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the recovered successor is auditable".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start successor");

    let successor_contract_path = directory.path().join(format!(
        ".ai/work-items/active/{successor_id}.contract.json"
    ));
    let mut successor_contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&successor_contract_path).unwrap()).unwrap();
    successor_contract
        .as_object_mut()
        .unwrap()
        .remove("predecessorWorkItemId");
    successor_contract
        .as_object_mut()
        .unwrap()
        .remove("predecessorContractDigest");
    successor_contract
        .as_object_mut()
        .unwrap()
        .remove("recoveryDecisionPath");
    successor_contract
        .as_object_mut()
        .unwrap()
        .remove("resourceContext");
    fs::write(
        &successor_contract_path,
        serde_json::to_vec_pretty(&successor_contract).unwrap(),
    )
    .unwrap();

    let successor_contract_path = directory.path().join(format!(
        ".ai/work-items/active/{successor_id}.contract.json"
    ));
    let contract_bytes = serde_json::to_vec_pretty(&successor_contract).unwrap();
    let summary = json!({
        "protocolVersion": 1,
        "workItemId": successor_id,
        "state": "finish_ready",
        "checkpointCount": 1,
        "preflightState": "green"
    });
    let outcome = json!({
        "protocolVersion": 1,
        "workItemId": successor_id,
        "state": "verified",
        "verification": {"status": "verified"}
    });
    let archive = directory.path().join(".ai/work-items/archive");
    fs::create_dir_all(&archive).unwrap();
    let archived_contract = archive.join(format!("{successor_id}.contract.json"));
    let archived_summary = archive.join(format!("{successor_id}.summary.json"));
    let archived_outcome = archive.join(format!("{successor_id}.outcome.json"));
    fs::write(&archived_contract, &contract_bytes).unwrap();
    let summary_bytes = serde_json::to_vec_pretty(&summary).unwrap();
    let outcome_bytes = serde_json::to_vec_pretty(&outcome).unwrap();
    fs::write(&archived_summary, &summary_bytes).unwrap();
    fs::write(&archived_outcome, &outcome_bytes).unwrap();
    let evidence = json!({
        "protocolVersion": 1,
        "evidenceSchemaVersion": 2,
        "workItemId": successor_id,
        "repositoryId": repository_id(directory.path()),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "contractDigest": cockpit_protocol::digest_json(&successor_contract).unwrap(),
        "repositorySnapshotDigest": Digest::sha256_bytes(b"legacy-successor-snapshot"),
        "passed": true,
        "captureMode": "digest_only"
    });
    fs::write(
        directory
            .path()
            .join(format!(".ai/evidence/{successor_id}.verification.json")),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    fs::remove_file(&successor_contract_path).unwrap();
    fs::remove_file(
        directory
            .path()
            .join(format!(".ai/work-items/active/{successor_id}.summary.json")),
    )
    .unwrap();
    let manifest = json!({
        "protocolVersion": 1,
        "workItemId": successor_id,
        "state": "archived",
        "closeRequired": true,
        "files": {
            "contractPath": format!(".ai/work-items/archive/{successor_id}.contract.json"),
            "contractDigest": Digest::sha256_bytes(&contract_bytes),
            "summaryPath": format!(".ai/work-items/archive/{successor_id}.summary.json"),
            "summaryDigest": Digest::sha256_bytes(&summary_bytes),
            "outcomePath": format!(".ai/work-items/archive/{successor_id}.outcome.json"),
            "outcomeDigest": Digest::sha256_bytes(&outcome_bytes)
        },
        "historicalArtifacts": [],
        "createdAt": "2026-08-28T00:04:00Z"
    });
    let successor_manifest_path = archive.join(format!("{successor_id}.archive.json"));
    let successor_manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    fs::write(&successor_manifest_path, &successor_manifest_bytes).unwrap();
    let close = json!({
        "protocolVersion": 1,
        "workItemId": successor_id,
        "repositoryId": repository_id(directory.path()),
        "state": "closed",
        "decisionState": "confirmed",
        "humanDecision": "approved",
        "structuredDecision": {
            "decision": "approved",
            "actor": "human:owner",
            "authoritySource": "repository-owner",
            "reason": "terminal legacy successor evidence is complete",
            "evidenceRefs": [],
            "policyRefs": [],
            "decidedAt": "2026-08-28T00:04:00Z",
            "resumeCondition": "none"
        }
    });
    fs::write(
        directory
            .path()
            .join(format!(".ai/decisions/{successor_id}.close.json")),
        serde_json::to_vec_pretty(&close).unwrap(),
    )
    .unwrap();

    let evidence_path = directory
        .path()
        .join(format!(".ai/evidence/{successor_id}.verification.json"));
    let evidence_bytes = fs::read(&evidence_path).unwrap();

    for (field, forged_value) in [
        (
            "repositoryId",
            json!(Digest::sha256_bytes(b"foreign-repository")),
        ),
        ("workItemId", json!("WI-FOREIGN-SUCCESSOR")),
    ] {
        let mut forged_contract: serde_json::Value =
            serde_json::from_slice(&contract_bytes).unwrap();
        forged_contract[field] = forged_value;
        let forged_contract_bytes = serde_json::to_vec_pretty(&forged_contract).unwrap();
        fs::write(&archived_contract, &forged_contract_bytes).unwrap();
        let mut forged_manifest = manifest.clone();
        forged_manifest["files"]["contractDigest"] =
            json!(Digest::sha256_bytes(&forged_contract_bytes).to_string());
        fs::write(
            &successor_manifest_path,
            serde_json::to_vec_pretty(&forged_manifest).unwrap(),
        )
        .unwrap();
        let mut invalid_identity =
            archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
        invalid_identity["decidedAt"] = json!(format!("2026-08-28T00:04:2{}Z", field.len() % 10));
        let error = record_recovery_decision(directory.path(), id, &invalid_identity, &runtime)
            .expect_err("foreign legacy terminal Contract identity must be rejected");
        assert!(
            error.to_string().contains("successor_binding_mismatch")
                || error
                    .to_string()
                    .contains("legacy_successor_evidence_invalid"),
            "unexpected {field} rejection: {error}"
        );
        fs::write(&archived_contract, &contract_bytes).unwrap();
        fs::write(&successor_manifest_path, &successor_manifest_bytes).unwrap();
    }

    let mut tampered_evidence: serde_json::Value = serde_json::from_slice(&evidence_bytes).unwrap();
    tampered_evidence["passed"] = json!(false);
    fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&tampered_evidence).unwrap(),
    )
    .unwrap();
    let mut tampered =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    tampered["decidedAt"] = json!("2026-08-28T00:04:30Z");
    let error = record_recovery_decision(directory.path(), id, &tampered, &runtime)
        .expect_err("tampered legacy evidence must be rejected");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_evidence_invalid"),
        "unexpected error: {error}"
    );
    fs::write(&evidence_path, &evidence_bytes).unwrap();

    let mut wrong_contract_evidence: serde_json::Value =
        serde_json::from_slice(&evidence_bytes).unwrap();
    wrong_contract_evidence["contractDigest"] =
        json!(Digest::sha256_bytes(b"wrong-legacy-contract"));
    fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&wrong_contract_evidence).unwrap(),
    )
    .unwrap();
    let mut wrong_evidence_contract =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    wrong_evidence_contract["decidedAt"] = json!("2026-08-28T00:04:40Z");
    let error = record_recovery_decision(directory.path(), id, &wrong_evidence_contract, &runtime)
        .expect_err("legacy terminal evidence bound to another Contract must be rejected");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_evidence_invalid")
    );
    fs::write(&evidence_path, &evidence_bytes).unwrap();

    fs::remove_file(&evidence_path).unwrap();
    let mut missing_evidence =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    missing_evidence["decidedAt"] = json!("2026-08-28T00:04:42Z");
    let error = record_recovery_decision(directory.path(), id, &missing_evidence, &runtime)
        .expect_err("missing legacy verification evidence must be rejected");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_evidence_missing")
    );
    fs::write(&evidence_path, &evidence_bytes).unwrap();

    let close_path = directory
        .path()
        .join(format!(".ai/decisions/{successor_id}.close.json"));
    let close_bytes = fs::read(&close_path).unwrap();
    fs::remove_file(&close_path).unwrap();
    let mut missing_close =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    missing_close["decidedAt"] = json!("2026-08-28T00:04:45Z");
    let error = record_recovery_decision(directory.path(), id, &missing_close, &runtime)
        .expect_err("legacy successor without close evidence must be rejected");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_evidence_missing"),
        "unexpected error: {error}"
    );
    fs::write(&close_path, &close_bytes).unwrap();

    let summary_path = archive.join(format!("{successor_id}.summary.json"));
    let outcome_path = archive.join(format!("{successor_id}.outcome.json"));
    let manifest_path = archive.join(format!("{successor_id}.archive.json"));
    let summary_before = fs::read(&summary_path).unwrap();
    let outcome_before = fs::read(&outcome_path).unwrap();
    let manifest_before = fs::read(&manifest_path).unwrap();
    let events_path = archive.join(format!("{successor_id}.events.jsonl"));
    let report_json_path = archive.join(format!("{successor_id}.task-report.json"));
    let report_markdown_path = archive.join(format!("{successor_id}.task-report.md"));
    let projection_digest = Digest::sha256_bytes(b"current projection marker");
    let finish_binding = json!({
        "schemaVersion": 1,
        "projectionPolicyDigest": projection_digest,
        "taskReportJsonDigest": projection_digest,
        "taskReportMarkdownDigest": projection_digest
    });
    let mut current_summary: Value = serde_json::from_slice(&summary_before).unwrap();
    current_summary["taskOutcomeProjectionPolicy"] = json!({"schemaVersion": 1});
    current_summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] =
        finish_binding.clone();
    current_summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"] = json!([]);
    let current_summary_bytes = serde_json::to_vec_pretty(&current_summary).unwrap();
    fs::write(&summary_path, &current_summary_bytes).unwrap();

    let mut current_outcome: Value = serde_json::from_slice(&outcome_before).unwrap();
    current_outcome["taskOutcomeReport"] = json!({
        "format": "ai-cockpit.task-outcome",
        "schemaVersion": 1,
        "workItemId": successor_id
    });
    current_outcome["taskReportDigest"] = json!(projection_digest.to_string());
    current_outcome["taskReportMarkdownDigest"] = json!(projection_digest.to_string());
    let current_outcome_bytes = serde_json::to_vec_pretty(&current_outcome).unwrap();
    fs::write(&outcome_path, &current_outcome_bytes).unwrap();

    let current_event = json!({
        "schemaVersion": 1,
        "eventId": "current-format-completed",
        "repositoryId": repository_id(directory.path()),
        "workItemId": successor_id,
        "eventType": "completed",
        "timestamp": "2026-08-28T00:04:56Z",
        "detail": "current projection marker",
        "projectionBinding": finish_binding
    });
    fs::write(
        &events_path,
        format!("{}\n", serde_json::to_string(&current_event).unwrap()),
    )
    .unwrap();
    fs::write(
        &report_json_path,
        br#"{"format":"ai-cockpit.task-outcome"}"#,
    )
    .unwrap();
    fs::write(&report_markdown_path, "# current Task Outcome\n").unwrap();

    let mut downgraded_manifest: Value = serde_json::from_slice(&manifest_before).unwrap();
    downgraded_manifest["files"]["summaryDigest"] =
        json!(Digest::sha256_bytes(&current_summary_bytes).to_string());
    downgraded_manifest["files"]["outcomeDigest"] =
        json!(Digest::sha256_bytes(&current_outcome_bytes).to_string());
    for key in [
        "taskReportPath",
        "taskReportDigest",
        "taskReportMarkdownPath",
        "taskReportMarkdownDigest",
        "eventsPath",
        "eventsDigest",
    ] {
        downgraded_manifest["files"]
            .as_object_mut()
            .unwrap()
            .remove(key);
    }
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&downgraded_manifest).unwrap(),
    )
    .unwrap();
    let mut current_projection =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    current_projection["decidedAt"] = json!("2026-08-28T00:04:56Z");
    let error = record_recovery_decision(directory.path(), id, &current_projection, &runtime)
        .expect_err("current projection residue cannot qualify for the no-Git legacy adapter");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_evidence_invalid"),
        "unexpected current projection downgrade rejection: {error}"
    );

    fs::write(&summary_path, &summary_before).unwrap();
    fs::write(&outcome_path, &outcome_before).unwrap();
    fs::write(&manifest_path, &manifest_before).unwrap();
    fs::remove_file(&events_path).unwrap();
    fs::remove_file(&report_json_path).unwrap();
    fs::remove_file(&report_markdown_path).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let backup = evidence_path.with_extension("json.legacy-backup");
        fs::rename(&evidence_path, &backup).unwrap();
        symlink(&backup, &evidence_path).unwrap();
        let mut symlinked =
            archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
        symlinked["decidedAt"] = json!("2026-08-28T00:04:55Z");
        let error = record_recovery_decision(directory.path(), id, &symlinked, &runtime)
            .expect_err("symlinked legacy evidence must be rejected");
        assert!(
            error
                .to_string()
                .contains("legacy_successor_evidence_missing"),
            "unexpected error: {error}"
        );
        fs::remove_file(&evidence_path).unwrap();
        fs::rename(backup, &evidence_path).unwrap();
    }

    let selected_successor_path = directory
        .path()
        .join(format!(".ai/decisions/{id}.recovery.json"));
    let selected_successor: serde_json::Value =
        serde_json::from_slice(&fs::read(&selected_successor_path).unwrap()).unwrap();
    let selected_digest = cockpit_protocol::digest_json(&selected_successor).unwrap();
    let duplicate_selection_path = directory.path().join(format!(
        ".ai/decisions/{id}.recovery.{}.json",
        selected_digest.to_string().trim_start_matches("sha256:")
    ));
    fs::write(
        &duplicate_selection_path,
        serde_json::to_vec_pretty(&selected_successor).unwrap(),
    )
    .expect("append a duplicate successor selection candidate");
    let mut ambiguous =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    ambiguous["decidedAt"] = json!("2026-08-28T00:04:58Z");
    let error = record_recovery_decision(directory.path(), id, &ambiguous, &runtime)
        .expect_err("duplicate successor selections are not an exact unique anchor");
    assert!(
        error
            .to_string()
            .contains("legacy_successor_selection_ambiguous"),
        "unexpected duplicate-selection rejection: {error}"
    );
    fs::remove_file(&duplicate_selection_path).unwrap();

    let mut supersede =
        archived_recovery_receipt(&directory, "supersede", Some(successor_id), &runtime);
    supersede["decidedAt"] = json!("2026-08-28T00:05:00Z");
    let recorded = record_recovery_decision(directory.path(), id, &supersede, &runtime)
        .expect("legacy successor should be accepted only after terminal evidence");
    assert_eq!(
        recorded["successorBindingMode"],
        json!("legacy_terminal_evidence"),
        "legacy compatibility must be explicitly marked in the append-only recovery receipt"
    );

    let projected = outcome_v2_with_runtime(directory.path(), id, &runtime)
        .expect("legacy digest-only terminal evidence remains a historical supersede");
    assert_eq!(projected.state, OutcomeState::Unknown);
    assert_eq!(
        projected.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert_eq!(projected.historical_status.as_deref(), Some("superseded"));

    close_work_item_with_structured_decision_and_runtime(
        directory.path(),
        id,
        &HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "repository-owner".into(),
            reason: "close predecessor after its terminal successor".into(),
            evidence_refs: vec![format!(".ai/decisions/{id}.recovery.json")],
            policy_refs: Vec::new(),
            decided_at: "2026-08-28T00:06:00Z".into(),
            resume_condition: Some(format!("continue on {successor_id}")),
        },
        &runtime,
    )
    .expect("superseded predecessor should close");
}

#[test]
fn ordinary_archive_read_rejects_contract_change_without_revalidation_chain() {
    let directory = ready_archived_repository();
    amend_archived_contract_without_revalidation_chain(
        &directory,
        "unlinked Contract edit",
        "commit unlinked archived Contract edit",
    );

    let outcome =
        outcome_v2_with_runtime(directory.path(), "WI-ARCHIVED-RECOVERY", &current_runtime())
            .expect(
                "ordinary archived Outcome reads return a stopped projection for invalid evidence",
            );
    assert!(
        outcome.task_outcome_report.as_ref().is_some_and(|report| {
            report.status == OutcomeState::Unknown
                && report.human_status_color == DecisionState::Red
        }),
        "an unlinked Contract change must project an explicitly invalid report, never the frozen Verified report: {outcome:?}"
    );
    assert!(
        outcome
            .unknowns
            .iter()
            .any(|unknown| unknown == "outcome_report_invalid"),
        "an unlinked Contract change must remain visibly contradictory: {outcome:?}"
    );
}

#[test]
fn archived_contract_revalidation_is_the_only_pre_receipt_exception() {
    let directory = ready_archived_repository();
    let work_item_id = "WI-ARCHIVED-RECOVERY";
    amend_archived_contract_without_revalidation_chain(
        &directory,
        "reviewed archived Contract amendment",
        "commit reviewed archived Contract amendment",
    );
    let runtime = current_runtime();

    let unlinked = outcome_v2_with_runtime(directory.path(), work_item_id, &runtime)
        .expect("ordinary invalid archived reads produce a stopped projection");
    assert!(
        unlinked.task_outcome_report.as_ref().is_some_and(|report| {
            report.status == OutcomeState::Unknown
                && report.human_status_color == DecisionState::Red
        }),
        "ordinary reads must reject the old report before an explicit revalidation receipt"
    );
    assert!(
        unlinked
            .unknowns
            .iter()
            .any(|unknown| unknown == "outcome_report_invalid")
    );

    revalidate_archived_work_item_with_runtime(
        directory.path(),
        work_item_id,
        &ArchivedContractRevalidationRequest {
            successor_work_item_id: "WI-ARCHIVED-RECOVERY-REVALIDATION".into(),
            reason: "the archived Contract change requires successor verification".into(),
            actor: "human:test-reviewer".into(),
            authority_source: "explicit-test-authorization".into(),
            resume_condition: "verify the successor before relying on amended intent".into(),
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
            policy_refs: vec!["docs/reference/agent-workflow.md".into()],
        },
        &runtime,
    )
    .expect("explicit archived revalidation should validate and record the exact chain");

    let linked = outcome_v2_with_runtime(directory.path(), work_item_id, &runtime)
        .expect("ordinary reads may accept the exact recorded revalidation chain");
    assert_eq!(
        linked.historical_status.as_deref(),
        Some("contract_amendment_revalidation")
    );
    assert_eq!(linked.state, OutcomeState::NotReady);

    amend_archived_contract_without_revalidation_chain(
        &directory,
        "second unrelated Contract edit",
        "commit second unrelated archived Contract edit",
    );
    let stale = outcome_v2_with_runtime(directory.path(), work_item_id, &runtime)
        .expect("stale chain is represented as stopped Outcome");
    assert!(
        stale.task_outcome_report.as_ref().is_some_and(|report| {
            report.status == OutcomeState::Unknown
                && report.human_status_color == DecisionState::Red
        }) && stale.historical_status.is_none()
            && stale.decision_state == Some(DecisionState::Red)
            && stale.unknowns.iter().any(|unknown| {
                unknown == "outcome_report_invalid" || unknown == "recovery_decision_invalid"
            }),
        "an earlier revalidation receipt must not authorize a later Contract edit: {stale:?}"
    );
}
