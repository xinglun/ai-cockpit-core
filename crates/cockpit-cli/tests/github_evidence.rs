use std::process::Command;

fn assert_parser_rejection(args: &[&str], diagnostic: &str) {
    let out = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(args)
        .output()
        .expect("run actual CLI process");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(
        error.contains(diagnostic),
        "missing {diagnostic:?}: {error}"
    );
}

#[test]
fn retired_subcommands_are_unknown_to_the_actual_cli_process() {
    for (args, name) in [
        (vec!["evidence", "github", "plan"], "github"),
        (vec!["evidence", "bundle", "accept"], "accept"),
        (
            vec!["__portable-source-observe", "{}"],
            "__portable-source-observe",
        ),
        (
            vec!["__portable-native-publish", "{}"],
            "__portable-native-publish",
        ),
    ] {
        assert_parser_rejection(&args, &format!("unrecognized subcommand '{name}'"));
    }
}

#[test]
fn retired_flags_are_unknown_before_repository_io() {
    for (args, name) in [
        (
            vec![
                "verify",
                "--repo",
                "/nonexistent-retired-fixture",
                "--work-item",
                "WI-TEST",
                "--source-bundle",
                "/nonexistent-input",
            ],
            "--source-bundle",
        ),
        (
            vec![
                "profile",
                "confirm",
                "--repo",
                "/nonexistent-retired-fixture",
                "--program",
                "git",
                "--execution-recipe",
                "/nonexistent-input",
            ],
            "--execution-recipe",
        ),
    ] {
        assert_parser_rejection(&args, &format!("unexpected argument '{name}'"));
    }
}

#[test]
fn portable_bundle_plan_help_describes_untrusted_read_only_inspection() {
    let out = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["evidence", "bundle", "plan", "--help"])
        .output()
        .expect("candidate help");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let help = String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for text in [
        "--repo",
        "--input",
        "--work-item",
        "without execution or writes",
        "unverified",
    ] {
        assert!(help.contains(text), "missing {text}: {help}");
    }
    for retired in [
        "--expected-plan-digest",
        "--source-request",
        "--node",
        "accept",
        "__portable-source-observe",
        "__portable-native-publish",
    ] {
        assert!(!help.contains(retired), "retired {retired}: {help}");
    }
}

#[test]
fn portable_bundle_plan_rejects_authority_and_command_injection_before_repository_io() {
    for flag in [
        "--trusted",
        "--authenticated",
        "--source-verifier",
        "--worker-path",
        "--tool-digest",
        "--url",
        "--command",
        "--source-request",
        "--expected-plan-digest",
        "--node",
    ] {
        assert_parser_rejection(
            &[
                "evidence",
                "bundle",
                "plan",
                "--repo",
                "/nonexistent-portable-fixture",
                "--input",
                "/nonexistent-input",
                flag,
                "forged",
            ],
            &format!("unexpected argument '{flag}'"),
        );
    }
}

fn portable_unverified_fixture() -> String {
    serde_json::to_string(&serde_json::json!({
        "schemaVersion": 1,
        "nativeInput": {
            "schemaVersion": 1,
            "nodeId": "synthetic-command-0",
            "producer": "synthetic_untrusted_fixture",
            "assurance": "self_declared"
        },
        "nativeEvidence": synthetic_native_evidence()
    }))
    .unwrap()
}

fn synthetic_native_evidence() -> serde_json::Value {
    let work_item_id = "WI-SYNTHETIC-PORTABLE";
    let repository_id =
        cockpit_core::Digest::sha256_bytes(b"synthetic portable repository").to_string();
    let runtime_version = "0.0.1";
    let runtime_digest =
        cockpit_core::Digest::sha256_bytes(b"synthetic portable runtime").to_string();
    let contract_digest =
        cockpit_core::Digest::sha256_bytes(b"synthetic portable contract").to_string();
    let snapshot_digest =
        cockpit_core::Digest::sha256_bytes(b"synthetic portable source").to_string();
    let command_digest =
        cockpit_core::Digest::sha256_bytes(b"synthetic portable command").to_string();
    let output_digest = cockpit_core::Digest::sha256_bytes(
        br#"{"success":true,"exitCode":0,"terminationSignal":null,"stdout":[],"stderr":[],"stdoutTruncated":false,"stderrTruncated":false,"timedOut":false}"#,
    )
    .to_string();
    let result = serde_json::json!({
        "nodeId": "synthetic-command-0",
        "passed": true,
        "reused": false,
        "protected": false,
        "action": "execute",
        "state": "not_applicable",
        "reason": "reuse_not_configured",
        "receiptId": null,
        "outputDigest": output_digest,
        "outputTruncated": false,
        "timedOut": false,
        "satisfiedBy": "execution"
    });
    let record = serde_json::json!({
        "nodeId": "synthetic-command-0",
        "commandDigest": command_digest,
        "timeoutSeconds": 60,
        "deadlineMs": 60001,
        "spawned": true,
        "passed": true,
        "exitCode": 0,
        "terminationSignal": null,
        "stdout": "",
        "stderr": "",
        "stdoutTruncated": false,
        "stderrTruncated": false,
        "timedOut": false,
        "elapsedMs": 1
    });
    let plan_receipt = serde_json::json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "repositorySnapshotDigest": snapshot_digest,
        "baseRevision": "1111111111111111111111111111111111111111",
        "timeoutSeconds": 60,
        "stage": "task",
        "initialTier": "T0",
        "finalTier": "T0",
        "assurance": "self_declared",
        "requiredTier": "T0",
        "requiredAssurance": "self_declared",
        "policyRefs": ["synthetic-fixture-policy"],
        "affectedPaths": ["src/synthetic.rs"],
        "selectionReasons": ["synthetic parser fixture"],
        "executedNodes": ["synthetic-command-0"],
        "reusedNodes": [],
        "sharedNodes": [],
        "escalations": [],
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "savedExecutions": 0
    });
    let cost_observation = serde_json::json!({
        "schemaVersion": 1,
        "confidence": "complete",
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "protectedNodesExecuted": 0,
        "processesSpawned": 1,
        "maxConcurrentProcesses": 1,
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "elapsedMs": 1,
        "passed": true,
        "advisoryOnly": true,
        "unknowns": []
    });
    let receipt = serde_json::json!({
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "timeoutSeconds": 60,
        "results": [result],
        "executionRecords": [record],
        "receiptCandidates": [],
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "rerunStale": 0,
        "rerunUnknown": 0,
        "protectedNodesExecuted": 0,
        "protectedNodesSkipped": 0,
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "processesSpawned": 1,
        "maxConcurrentProcesses": 1,
        "processSpawnFailures": 0,
        "gitCalls": 0,
        "filesRead": 0,
        "filesHashed": 0,
        "elapsedMs": 1,
        "passed": true,
        "planReceipt": plan_receipt,
        "costObservation": cost_observation
    });
    let receipt_digest = cockpit_protocol::digest_json(&receipt).unwrap();
    serde_json::json!({
        "protocolVersion": 1,
        "evidenceSchemaVersion": 2,
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "contractDigest": contract_digest,
        "repositorySnapshotDigest": snapshot_digest,
        "passed": true,
        "receiptDigest": receipt_digest,
        "captureMode": "full_capture",
        "createdAt": "2025-01-01T00:00:00Z",
        "receipt": receipt
    })
}

fn portable_ai_bytes(
    root: &std::path::Path,
) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn walk(
        base: &std::path::Path,
        dir: &std::path::Path,
        bytes: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            assert!(!metadata.file_type().is_symlink());
            if metadata.is_dir() {
                walk(base, &path, bytes);
            } else {
                bytes.insert(
                    path.strip_prefix(base).unwrap().to_owned(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut bytes = std::collections::BTreeMap::new();
    walk(root, &root.join(".ai"), &mut bytes);
    bytes
}

#[test]
fn portable_bundle_real_cli_inspects_cold_data_without_work_item_or_grant() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "portable fixture"
            ])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    cockpit_repository::attach(root).unwrap();
    let input = directory.path().join("untrusted-bundle.json");
    std::fs::write(&input, portable_unverified_fixture()).unwrap();
    let before = portable_ai_bytes(root);
    let out = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["evidence", "bundle", "plan", "--repo"])
        .arg(root)
        .arg("--input")
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["schemaVersion"], 1);
    assert_eq!(plan["integrityValid"], true);
    assert_eq!(plan["sourceVerification"], "unverified");
    assert_eq!(plan["mayReplaceExecution"], false);
    assert_eq!(plan["workItemId"], serde_json::Value::Null);
    assert_eq!(plan["writesPerformed"], 0);
    assert_eq!(plan["verificationCommandsExecuted"], 0);
    assert!(!plan["gaps"].as_array().unwrap().is_empty());
    assert_eq!(
        plan["inputDigest"],
        cockpit_core::Digest::sha256_bytes(portable_unverified_fixture().as_bytes()).to_string()
    );
    assert_eq!(
        portable_ai_bytes(root),
        before,
        "inspection must preserve native records"
    );
}
