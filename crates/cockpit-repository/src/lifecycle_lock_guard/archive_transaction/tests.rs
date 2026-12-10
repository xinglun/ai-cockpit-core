use super::*;
use std::process::Command;

const WI: &str = "WI-ARCHIVE-NATIVE-CUT";
const FIXTURE: &str = "COCKPIT_ARCHIVE_SYNTHETIC_CUT_ROOT";
const STAGE: &str = "COCKPIT_ARCHIVE_SYNTHETIC_CUT_STAGE";
const ROUTE: &str = "COCKPIT_ARCHIVE_SYNTHETIC_CUT_ROUTE";
const RUNTIME: &str = "COCKPIT_ARCHIVE_SYNTHETIC_CUT_RUNTIME";

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    }
}

fn request() -> cockpit_protocol::ActiveWorkItemRetirementRequest {
    serde_json::from_value(serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-retirement",
        "disposition": "integrated",
        "actor": "test-actor",
        "authoritySource": "synthetic approved retirement",
        "reason": "exercise actual process interruption"
    }))
    .expect("retirement request")
}

fn retire(root: &Path) -> Result<serde_json::Value, ObserverError> {
    retire_active_work_item_with_runtime(root, WI, &request(), &runtime())
}

#[test]
fn synthetic_retirement_child() {
    let Some(root) = std::env::var_os(FIXTURE) else {
        return;
    };
    let Some(stage) = std::env::var_os(STAGE) else {
        return;
    };
    let root = PathBuf::from(root);
    assert_eq!(
        fs::read(root.join(".synthetic-retirement-cut")).unwrap(),
        b"test-only"
    );
    PROCESS_CUT.with_borrow_mut(|cut| *cut = stage.into_string().ok());
    match std::env::var(ROUTE).as_deref() {
        Ok("archive") => {
            archive_work_item(&root, WI).expect("archive subprocess succeeds unless cut");
        }
        Ok("protected-archive") => {
            let runtime = std::env::var(RUNTIME)
                .ok()
                .map(|value| serde_json::from_str(&value).expect("fixture adapter Runtime"))
                .unwrap_or_else(runtime);
            crate::archive_work_item_with_caller(&root, WI, &runtime, Some(&protected_caller()))
                .expect("approved archive subprocess succeeds unless cut");
        }
        _ => {
            retire(&root).expect("retirement subprocess succeeds unless cut");
        }
    }
}

fn child(root: &Path, cut: &str, route: &str) {
    child_with_runtime(root, cut, route, None);
}

fn child_with_runtime(
    root: &Path,
    cut: &str,
    route: &str,
    adapter_runtime: Option<&RuntimeContext>,
) {
    let executable = std::env::current_exe().expect("test runner");
    let mut command = Command::new(executable);
    command.env_remove(RUNTIME);
    if let Some(runtime) = adapter_runtime {
        command.env(RUNTIME, serde_json::to_string(runtime).unwrap());
    }
    let result = command
        .arg("--exact")
        .arg("lifecycle_lock_guard::archive_transaction::tests::synthetic_retirement_child")
        .env(FIXTURE, root)
        .env(STAGE, cut)
        .env(ROUTE, route)
        .output()
        .expect("run isolated retirement");
    assert_eq!(
        result.status.code(),
        Some(87),
        "cut {cut}: {} / {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn native_retirement_transaction_retries_each_persisted_boundary() {
    for cut in [
        "intent",
        "artifact",
        "manifest",
        "receipt",
        "active-removed",
        "clear-pending",
    ] {
        let directory = tempfile::tempdir().expect("repository");
        let root = directory.path();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .expect("git init")
                .success()
        );
        attach(root).expect("attach repository");
        start_work_item_with_options(
            root,
            WI,
            "exercise actual interruption",
            "write retirement only once",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["retirement remains explicit".into()],
                ..Default::default()
            },
        )
        .expect("start synthetic work");
        fs::write(root.join(".synthetic-retirement-cut"), b"test-only").unwrap();
        let active = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
        let target = root.join(format!(".ai/work-items/archive/{WI}.contract.json"));
        let receipt_path = root.join(format!(".ai/decisions/{WI}.retirement.json"));
        let original = fs::read(&active).unwrap();
        child(root, cut, "retire");
        let first_receipt = fs::read(&receipt_path).ok();
        if matches!(cut, "intent" | "artifact" | "manifest") {
            assert_eq!(fs::read(&active).unwrap(), original, "{cut}");
            assert!(first_receipt.is_none(), "{cut}");
            child(root, "receipt", "retire");
        }
        let expected_receipt = first_receipt.unwrap_or_else(|| fs::read(&receipt_path).unwrap());
        child(root, "clear-pending", "retire");
        retire(root).expect("resume the original retirement without reissuing a receipt");
        assert_eq!(fs::read(&receipt_path).unwrap(), expected_receipt, "{cut}");
        assert_eq!(fs::read(&target).unwrap(), original, "{cut}");
        assert!(!active.exists(), "{cut}");
        assert!(
            !root
                .join(format!(
                    ".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json"
                ))
                .exists()
        );
    }
}

fn archive_fixture_repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("repository");
    let root = directory.path();
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .status()
            .expect("run git");
        assert!(status.success(), "{arguments:?}");
    };
    git(&["init", "-q"]);
    fs::write(root.join(".synthetic-retirement-cut"), b"test-only").unwrap();
    git(&["add", ".synthetic-retirement-cut"]);
    git(&[
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "user.name=Fixture",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "baseline",
    ]);
    attach(root).expect("attach repository");
    directory
}

fn ordinary_archive_fixture() -> tempfile::TempDir {
    let directory = archive_fixture_repository();
    let root = directory.path();
    start_work_item(
        root,
        WI,
        "exercise ordinary archive interruption",
        "show terminal identity survives recovery",
        &[".ai/**".into()],
    )
    .expect("start synthetic work");
    let active = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    preflight_work_item(root, &active).expect("preflight");
    checkpoint_work_item(root, WI).expect("checkpoint");
    record_verification(
        root,
        WI,
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(root, WI).expect("finish");
    directory
}

#[test]
fn native_archive_restart_preserves_terminal_identity_when_recovery_is_interrupted() {
    let directory = ordinary_archive_fixture();
    let root = directory.path();
    let active = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let archived = root.join(format!(".ai/work-items/archive/{WI}.contract.json"));
    let manifest = root.join(format!(".ai/work-items/archive/{WI}.archive.json"));
    let original = fs::read(&active).unwrap();
    child(root, "artifact", "archive");
    assert_eq!(fs::read(&active).unwrap(), original);
    assert!(!manifest.exists());
    child(root, "manifest", "archive");
    let committed = fs::read(&manifest).unwrap();
    child(root, "clear-pending", "archive");
    let result = archive_work_item(root, WI).expect("original archive entry resumes");
    assert_eq!(result.state, "archived");
    assert_eq!(fs::read(&manifest).unwrap(), committed);
    assert_eq!(fs::read(&archived).unwrap(), original);
    assert!(!active.exists());
}

fn bytes_by_name(directory: &Path) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    fs::read_dir(directory)
        .expect("read fixture artifact directory")
        .map(|entry| entry.expect("artifact directory entry"))
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{WI}."))
        })
        .map(|entry| {
            (
                entry.file_name(),
                fs::read(entry.path()).expect("artifact bytes"),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>()
}

#[test]
fn native_archive_recovery_preserves_unexpected_staged_bytes_before_and_after_commit() {
    for cut in ["artifact", "manifest"] {
        let directory = ordinary_archive_fixture();
        let root = directory.path();
        let active = root.join(".ai/work-items/active");
        let archive = root.join(".ai/work-items/archive");
        let planned_contract = active.join(format!("{WI}.contract.json"));
        let staged_contract = archive.join(format!("{WI}.contract.json"));
        let manifest = archive.join(format!("{WI}.archive.json"));
        let pending = root.join(format!(
            ".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json"
        ));
        let original = bytes_by_name(&active);
        let original_contract = fs::read(&planned_contract).expect("original Contract");
        child(root, cut, "archive");
        assert_eq!(bytes_by_name(&active), original, "{cut}");
        assert_eq!(
            fs::read(&staged_contract).expect("staged Contract before divergence"),
            original_contract,
            "{cut}"
        );
        assert_eq!(manifest.is_file(), cut == "manifest");
        let pending_bytes = fs::read(&pending).expect("immutable pending record");
        let mut divergent = original_contract.clone();
        divergent.extend_from_slice(b"\n\n");
        fs::write(&staged_contract, &divergent).expect("different but valid Contract bytes");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&divergent).expect("valid JSON"),
            serde_json::from_slice::<serde_json::Value>(&original_contract).expect("original JSON")
        );
        let archive_before = bytes_by_name(&archive);
        let decisions = root.join(".ai/decisions");
        let decisions_before = bytes_by_name(&decisions);

        for _ in 0..2 {
            let error = archive_work_item(root, WI)
                .expect_err("divergent bound archive bytes must never report success");
            assert!(
                matches!(&error, ObserverError::State { path, message }
                    if path.ends_with(pending.file_name().expect("pending filename"))
                       && message.contains("archive transaction contents changed")),
                "{cut}: {error}"
            );
            assert_eq!(
                fs::read(&pending).expect("preserved pending"),
                pending_bytes
            );
            assert_eq!(bytes_by_name(&active), original, "{cut}: original changes");
            assert_eq!(
                bytes_by_name(&archive),
                archive_before,
                "{cut}: staged changes"
            );
            assert_eq!(
                bytes_by_name(&decisions),
                decisions_before,
                "{cut}: decisions changed"
            );
        }
    }
}

fn protected_caller() -> cockpit_protocol::TaskAuthorizationCaller {
    cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:fixture".into(),
        authority_source: "conversation:fixture".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    }
}

fn protected_archive_fixture() -> (tempfile::TempDir, serde_json::Value) {
    protected_archive_fixture_with_runtime(runtime())
}

fn protected_archive_fixture_with_runtime(
    runtime: RuntimeContext,
) -> (tempfile::TempDir, serde_json::Value) {
    let directory = archive_fixture_repository();
    let root = directory.path();
    let caller = protected_caller();
    start_work_item_with_options(
        root,
        WI,
        "archive an owner-approved synthetic change",
        "observe withdrawal at archive reentry",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "material stays recoverable under its original authority".into(),
            ],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: [
                    "checkpoint",
                    "run_preflight",
                    "run_verification",
                    "finish",
                    "archive_when_reviewed",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
                closeout_actions: Vec::new(),
                expires_at: None,
                public_target: None,
            }),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start protected work item");
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{WI}.contract.json"));
    crate::preflight_work_item_with_runtime_report(root, &contract, &runtime)
        .expect("bound owner review request");
    let summary = read_json(&active.join(format!("{WI}.summary.json"))).expect("preflight summary");
    crate::record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &serde_json::json!({"decisionEvidence": {
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": WI,
            "repositoryId": repository_id(root),
            "contractDigest": summary["preflightContractDigest"],
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": summary["preflightAt"],
            "recordedBy": "human:fixture",
            "reason": "Owner decision for this exact synthetic protected archive."
        }}),
        &runtime,
    )
    .expect("record actual owner-reviewed binding");
    crate::checkpoint_work_item_with_caller(root, WI, &runtime, Some(&caller))
        .expect("checkpoint under exact caller");
    let run = crate::run_repository_verification_with_task_authorization(
        root,
        &crate::RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program: "git".into(),
            args: vec!["diff".into(), "--check".into()],
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(WI.into()),
            timeout_seconds: None,
            policy: crate::RepositoryVerificationPolicy::ProfileAuthorized,
        },
        &runtime,
        Some(&caller),
        |_node, _pid, _started| Ok(()),
    )
    .expect("real authorized verification");
    assert!(run.receipt.passed);
    crate::record_verification_with_caller(
        root,
        WI,
        &serde_json::to_value(run.receipt).expect("serialize real receipt"),
        &runtime,
        &run.final_snapshot,
        Some(&caller),
    )
    .expect("record real verification");
    crate::finish_work_item_with_caller(root, WI, &runtime, Some(&caller))
        .expect("finish under exact caller");
    let status = serde_json::to_value(
        crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).expect("status"),
    )
    .expect("serialize status");
    assert_eq!(status["taskAuthorization"]["state"], "active");
    let grant = status["taskAuthorization"]["grantId"].clone();
    assert!(grant.as_str().is_some(), "native persisted grant identity");
    (directory, grant)
}

#[test]
fn native_archive_recovery_respects_withdrawal_before_and_after_commit() {
    for cut in ["artifact", "manifest"] {
        let (directory, grant) = protected_archive_fixture();
        let root = directory.path();
        let runtime = runtime();
        let caller = protected_caller();
        let active = root.join(".ai/work-items/active");
        let archive = root.join(".ai/work-items/archive");
        let pending = root.join(format!(
            ".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json"
        ));
        let manifest = archive.join(format!("{WI}.archive.json"));
        let original = bytes_by_name(&active);
        child(root, cut, "protected-archive");
        assert_eq!(manifest.is_file(), cut == "manifest");
        assert_eq!(bytes_by_name(&active), original, "{cut}");
        let pending_bytes = fs::read(&pending).expect("real pending archive plan");
        let archive_before_withdrawal = bytes_by_name(&archive);
        crate::record_work_item_governance_controls_with_runtime(
            root,
            WI,
            &serde_json::json!({"taskAuthorizationTermination": {
                "schemaVersion": 1,
                "grantId": grant,
                "decision": "withdrawn",
                "caller": caller,
                "reason": "Withdraw the exact synthetic grant before archival reentry."
            }}),
            &runtime,
        )
        .expect("withdraw actual archive caller grant");
        assert_eq!(bytes_by_name(&archive), archive_before_withdrawal, "{cut}");
        assert_eq!(fs::read(&pending).unwrap(), pending_bytes, "{cut}");
        let after_withdrawal = bytes_by_name(&active);
        let decisions = root.join(".ai/decisions");
        let evidence = root.join(".ai/evidence");
        let decisions_before = bytes_by_name(&decisions);
        let evidence_before = bytes_by_name(&evidence);

        for _ in 0..2 {
            let error = crate::archive_work_item_with_caller(root, WI, &runtime, Some(&caller))
                .expect_err("withdrawal precludes both archive restart and committed cleanup");
            assert!(
                error.to_string().contains("task_authorization_withdrawn"),
                "{cut}: {error}"
            );
            assert_eq!(bytes_by_name(&active), after_withdrawal, "{cut}: active");
            assert_eq!(
                bytes_by_name(&archive),
                archive_before_withdrawal,
                "{cut}: archive"
            );
            assert_eq!(
                bytes_by_name(&decisions),
                decisions_before,
                "{cut}: decisions"
            );
            assert_eq!(bytes_by_name(&evidence), evidence_before, "{cut}: evidence");
            assert_eq!(fs::read(&pending).unwrap(), pending_bytes, "{cut}: pending");
        }
    }
}

#[test]
fn native_superseded_archive_resumes_its_bound_publication() {
    let directory = tempfile::tempdir().expect("repository");
    let root = directory.path();
    let git = |arguments: &[&str]| {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .status()
            .expect("run git");
        assert!(status.success(), "{arguments:?}");
    };
    git(&["init", "-q"]);
    fs::write(root.join(".synthetic-retirement-cut"), b"test-only").unwrap();
    git(&["add", ".synthetic-retirement-cut"]);
    git(&[
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "user.name=Fixture",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "baseline",
    ]);
    attach(root).expect("attach repository");
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["predecessor remains immutable".into()],
        ..Default::default()
    };
    start_work_item_with_options(
        root,
        WI,
        "create a blocked predecessor",
        "recover without rewriting its evidence",
        &["src/**".into()],
        &options,
    )
    .expect("start predecessor");
    let active = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let archived = root.join(format!(".ai/work-items/archive/{WI}.contract.json"));
    let manifest = root.join(format!(".ai/work-items/archive/{WI}.archive.json"));
    let summary = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    let outcome_path = root.join(format!(".ai/work-items/active/{WI}.outcome.json"));
    let events_path = root.join(format!(".ai/work-items/active/{WI}.events.jsonl"));
    preflight_work_item(root, &active).expect("preflight");
    checkpoint_work_item(root, WI).expect("checkpoint");
    let outcome = serde_json::json!({"state": "blocked", "workItemId": WI});
    fs::write(&outcome_path, serde_json::to_vec(&outcome).unwrap()).unwrap();
    let event = serde_json::json!({
        "schemaVersion": 1,
        "eventId": "blocked-synthetic",
        "repositoryId": repository_id(root),
        "workItemId": WI,
        "eventType": "blocked",
        "timestamp": "2026-08-23T00:00:00Z",
        "detail": "blocked for recovery"
    });
    fs::write(&events_path, format!("{event}\n")).unwrap();
    let runtime = RuntimeContext {
        runtime_version: "0.2.13".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.13"),
    };
    let successor = "WI-NATIVE-CUT-SUCCESSOR";
    let mut decision = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": WI,
        "repositoryId": repository_id(root),
        "predecessorWorkItemId": WI,
        "predecessorContractDigest": cockpit_protocol::digest_json(&read_json(&active).unwrap()).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&read_json(&summary).unwrap()).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(events_path).unwrap()),
        "successorWorkItemId": successor,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:fixture",
        "authoritySource": "repository-local",
        "reason": "synthetic supersession",
        "evidenceRefs": [format!(".ai/work-items/active/{WI}.outcome.json")],
        "policyRefs": [],
        "decidedAt": "2026-08-23T00:00:00Z",
        "resumeCondition": "fresh verification for successor"
    });
    record_recovery_decision(root, WI, &decision, &runtime).expect("register recovery successor");
    start_work_item_with_options(
        root,
        successor,
        "activate the bound successor",
        "preserve the predecessor",
        &["src/**".into()],
        &options,
    )
    .expect("activate successor");
    decision["decision"] = serde_json::json!("supersede");
    decision["decidedAt"] = serde_json::json!("2026-08-23T00:01:00Z");
    record_recovery_decision(root, WI, &decision, &runtime).expect("accept supersession");
    let original = fs::read(&active).unwrap();
    child(root, "artifact", "archive");
    assert_eq!(fs::read(&active).unwrap(), original);
    assert!(!manifest.exists());
    child(root, "manifest", "archive");
    let committed = fs::read(&manifest).unwrap();
    child(root, "clear-pending", "archive");
    let result = archive_work_item(root, WI).expect("resume the bound supersession");
    assert_eq!(result.state, "superseded");
    assert_eq!(fs::read(&manifest).unwrap(), committed);
    assert_eq!(fs::read(&archived).unwrap(), original);
}

#[path = "tests/withdrawn_status.rs"]
mod withdrawn_status;

#[path = "tests/terminal_reply.rs"]
mod terminal_reply;

#[path = "tests/protected_settlement.rs"]
mod protected_settlement;
