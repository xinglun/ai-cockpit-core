use super::*;
use crate::{RepositoryVerificationPolicy, run_repository_verification};
use std::process::Command;

#[test]
fn explicit_full_capture_recovers_first_record_without_rerunning_verification() {
    const ID: &str = "WI-RETAINED-PUBLICATION-EXIT";
    const CHILD: &str = "COCKPIT_TEST_RETAINED_VERIFICATION_CUT";
    const TEST: &str = "lifecycle::verification_publication::verification_retained_generation_tests::explicit_full_capture_recovers_first_record_without_rerunning_verification";
    let runtime = RuntimeContext {
        runtime_version: "2.0.2-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"retained-verification-publication"),
    };
    if let Some(receipt_path) = std::env::var_os(CHILD) {
        let root = std::env::current_dir().unwrap();
        let receipt = serde_json::from_slice(&std::fs::read(receipt_path).unwrap()).unwrap();
        let snapshot = cockpit_git::GitRepository::discover(&root)
            .unwrap()
            .snapshot()
            .unwrap();
        EXIT_AT_PUBLICATION.set(Some(PublicationPoint::Evidence));
        record_verification_with_runtime(&root, ID, &receipt, &runtime, &snapshot).unwrap();
        panic!("record returned past exact cut");
    }
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "synthetic baseline",
    ]);
    crate::attach(&root).unwrap();
    start_work_item_with_options(
        &root,
        ID,
        "record retained verification safely",
        "restore the exact prior state or finish recording the original receipt",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["verification passes".into()],
            required_evidence_classes: vec!["verification".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let policy = crate::set_evidence_retention_policy(
        &root,
        ID,
        cockpit_protocol::EvidenceRetention {
            classification: cockpit_protocol::DataClassification::Public,
            persistence: cockpit_protocol::EvidencePersistence::FullCapture,
            retention_days: Some(7),
            expires_at: None,
            disposal_action: "delete".into(),
        },
        &runtime,
    )
    .unwrap();
    let contract = root.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item_with_runtime(&root, &contract, &runtime).unwrap();
    checkpoint_work_item(&root, ID).unwrap();
    let command = RepositoryVerificationRequest {
        node_id: "retained-local-status".into(),
        program: "git".into(),
        args: vec!["status".into(), "--short".into()],
        scope: vec!["src/**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: None,
        workers: 1,
        work_item_id: Some(ID.into()),
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::NeverReuse,
    };
    let run = run_repository_verification(&root, &command).unwrap();
    let mut receipt = serde_json::to_value(&run.receipt).unwrap();
    receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
    receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    let fixture = tempfile::tempdir().unwrap();
    let receipt_path = fixture.path().join("original-receipt.json");
    std::fs::write(&receipt_path, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let summary = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
    let before = std::fs::read(&summary).unwrap();
    let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture"])
        .env(CHILD, &receipt_path)
        .current_dir(&root)
        .stdout(tempfile::tempfile().unwrap())
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(73));
    assert!(
        evidence.is_file(),
        "the original receipt write was actually reached"
    );
    let interrupted_evidence = std::fs::read(&evidence).unwrap();
    let pending = root.join(format!(".ai/locks/{ID}.verification-pending"));
    let interrupted_marker = std::fs::read(&pending).unwrap();
    let observation = work_item_status_snapshot_with_runtime(&root, ID, &runtime);
    assert!(
        observation
            .unwrap_err()
            .to_string()
            .contains("verification_publication_incomplete"),
        "read-only status must distinguish an unfinished publication"
    );
    assert_eq!(std::fs::read(&summary).unwrap(), before);
    assert_eq!(std::fs::read(&evidence).unwrap(), interrupted_evidence);
    assert_eq!(std::fs::read(&pending).unwrap(), interrupted_marker);
    let policy_path = root.join(format!(".ai/evidence/{ID}.retention.json"));
    let policy_bytes = std::fs::read(&policy_path).unwrap();
    let mut changed_policy = serde_json::to_value(&policy).unwrap();
    changed_policy["retention"]["retentionDays"] = 8.into();
    std::fs::write(&policy_path, serde_json::to_vec(&changed_policy).unwrap()).unwrap();
    let wrong_policy =
        record_verification_with_runtime(&root, ID, &receipt, &runtime, &run.final_snapshot)
            .unwrap_err();
    assert!(
        wrong_policy
            .to_string()
            .contains("verification_publication_incomplete"),
        "{wrong_policy}"
    );
    assert_eq!(std::fs::read(&summary).unwrap(), before);
    assert_eq!(std::fs::read(&evidence).unwrap(), interrupted_evidence);
    assert_eq!(std::fs::read(&pending).unwrap(), interrupted_marker);
    std::fs::write(&policy_path, &policy_bytes).unwrap();
    record_verification_with_runtime(&root, ID, &receipt, &runtime, &run.final_snapshot)
        .expect("record the exact original receipt without re-running the command");
    assert!(
        !pending.exists(),
        "completed owned record removes its fence"
    );
    let status = work_item_status_snapshot_with_runtime(&root, ID, &runtime).unwrap();
    assert_eq!(status.verification, "verified");
    assert_eq!(
        read_json(&evidence).unwrap()["retention"],
        serde_json::to_value(&policy).unwrap()
    );
    assert_eq!(
        crate::read_evidence_retention_policy(&root, ID).unwrap(),
        Some(policy)
    );
}

#[test]
fn bound_attempt_original_and_recovery_cuts_preserve_one_recording_without_running() {
    const ID: &str = "WI-BOUND-VERIFICATION-RECORD";
    const CHILD: &str = "COCKPIT_TEST_BOUND_ATTEMPT";
    const CUT: &str = "COCKPIT_TEST_BOUND_ATTEMPT_CUT";
    const TEST: &str = "lifecycle::verification_publication::verification_retained_generation_tests::bound_attempt_original_and_recovery_cuts_preserve_one_recording_without_running";
    let runtime = RuntimeContext {
        runtime_version: "2.0.2-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"bound-verification-record"),
    };
    if let Some(attempt) = std::env::var_os(CHILD) {
        let root = std::env::current_dir().unwrap();
        let attempt_id: Digest = attempt.to_str().unwrap().parse().unwrap();
        if std::env::var_os(CUT).as_deref() == Some(std::ffi::OsStr::new("original")) {
            let selected = serde_json::json!({"attemptId":attempt_id});
            let found =
                crate::verification_admission::load_recorded_attempt(&root, ID, &selected).unwrap();
            let snapshot = cockpit_git::GitRepository::discover(&root)
                .unwrap()
                .snapshot()
                .unwrap();
            EXIT_AT_PUBLICATION.set(Some(PublicationPoint::Evidence));
            record_verification_with_attempt(
                &root,
                ID,
                &found["receipt"],
                &runtime,
                &snapshot,
                None,
                &selected,
            )
            .unwrap();
        } else {
            EXIT_AT_PUBLICATION.set(Some(PublicationPoint::RestoredForRecording));
            record_existing_verification_attempt(&root, ID, &attempt_id, &runtime, None).unwrap();
        }
        panic!("recording returned past requested process cut");
    }
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-qm",
        "fixture",
    ]);
    crate::attach(&root).unwrap();
    start_work_item_with_options(
        &root,
        ID,
        "Recover exact verification",
        "Do not re-execute checks",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["verification".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let contract = root.join(format!(".ai/work-items/active/{ID}.contract.json"));
    preflight_work_item_with_runtime(&root, &contract, &runtime).unwrap();
    checkpoint_work_item(&root, ID).unwrap();
    let command = RepositoryVerificationRequest {
        node_id: "owned-check".into(),
        program: "git".into(),
        args: vec!["status".into(), "--short".into()],
        scope: vec!["src/**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: None,
        workers: 1,
        work_item_id: Some(ID.into()),
        timeout_seconds: None,
        policy: RepositoryVerificationPolicy::NeverReuse,
    };
    let run = run_repository_verification(&root, &command).unwrap();
    assert_eq!(run.receipt.processes_spawned, 1);
    let attempt = crate::persist_verification_attempt(
        &root,
        ID,
        &[command],
        &run.final_snapshot,
        &runtime,
        "execution_completed",
        None,
        Some(&serde_json::to_value(&run.receipt).unwrap()),
    )
    .unwrap();
    let id: Digest = attempt["attemptId"].as_str().unwrap().parse().unwrap();
    let active = root.join(".ai/work-items/active");
    let summary = active.join(format!("{ID}.summary.json"));
    let prior = std::fs::read(&summary).unwrap();
    let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let pending = root.join(format!(".ai/locks/{ID}.verification-pending"));
    let cut = |phase| {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, id.as_str())
            .env(CUT, phase)
            .current_dir(&root)
            .stdout(tempfile::tempfile().unwrap())
            .status()
            .unwrap();
        assert_eq!(child.code(), Some(73));
    };
    cut("original");
    let durable = std::fs::read(&evidence).unwrap();
    let pending_bytes = std::fs::read(&pending).unwrap();
    let refused = crate::verification_input_snapshot(&root, Some(ID))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("verification_publication_pending"),
        "{refused}"
    );
    assert_eq!(std::fs::read(&evidence).unwrap(), durable);
    let wrong = Digest::sha256_bytes(b"not the exact original stored attempt");
    assert!(record_existing_verification_attempt(&root, ID, &wrong, &runtime, None).is_err());
    assert_eq!(std::fs::read(&evidence).unwrap(), durable);
    assert_eq!(std::fs::read(&pending).unwrap(), pending_bytes);
    let stale_runtime = RuntimeContext {
        runtime_digest: Digest::sha256_bytes(b"not the executing runtime"),
        ..runtime.clone()
    };
    assert!(record_existing_verification_attempt(&root, ID, &id, &stale_runtime, None).is_err());
    assert_eq!(std::fs::read(&evidence).unwrap(), durable);
    assert_eq!(std::fs::read(&pending).unwrap(), pending_bytes);
    cut("restored");
    assert!(!evidence.exists());
    assert_eq!(std::fs::read(&summary).unwrap(), prior);
    assert_eq!(std::fs::read(&pending).unwrap(), pending_bytes);
    let result = record_existing_verification_attempt(&root, ID, &id, &runtime, None).unwrap();
    assert_eq!(result["state"], "recorded");
    assert_eq!(result["processesSpawned"], 0);
    assert!(!pending.exists());
    let committed = std::fs::read(&evidence).unwrap();
    let replay = record_existing_verification_attempt(&root, ID, &id, &runtime, None).unwrap();
    assert_eq!(replay["state"], "already_recorded");
    assert_eq!(replay["processesSpawned"], 0);
    assert_eq!(std::fs::read(&evidence).unwrap(), committed);
}
