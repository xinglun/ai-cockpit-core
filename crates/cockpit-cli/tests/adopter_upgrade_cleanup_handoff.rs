use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn cleanup(
    output: &Path,
    state: &str,
    reason: &str,
    [target_path, target_parent, target_basename, target_identity]: [&str; 4],
    removed: bool,
    validated: bool,
) -> std::process::Output {
    let mut command = Command::new(binary());
    command
        .args(["record-adopter-cleanup", "--output"])
        .arg(output)
        .args(["--state", state, "--reason", reason])
        .args([
            "--target-path",
            target_path,
            "--target-parent",
            target_parent,
        ])
        .args([
            "--target-basename",
            target_basename,
            "--target-identity",
            target_identity,
            "--prior-state",
            "not_attempted",
            "--prior-reason",
            "",
        ]);
    if removed {
        command.arg("--removed");
    }
    if validated {
        command.arg("--validated");
    }
    command.output().unwrap()
}

fn acceptance() -> Value {
    json!({
        "schemaVersion": 1,
        "startedAt": "2026-11-30T10:00:00Z",
        "finishedAt": "2026-11-30T10:05:00Z",
        "releasePublished": false,
        "stagedCandidate": true,
        "adopterAcceptance": "passed",
        "repository": "fixture/adopter",
        "fromTag": "v1.2.0",
        "toTag": "v1.3.0",
        "target": "x86_64-unknown-linux-gnu",
        "rustToolchain": "1.98.1",
        "fromRuntimeVersion": "1.2.0",
        "toRuntimeVersion": "1.3.0",
        "fromRuntimeDigest": "sha256:from",
        "toRuntimeDigest": "sha256:to",
        "repositoryId": "sha256:repository",
        "sourceRepositoryId": "sha256:source",
        "closeDecision": {
            "validated": false,
            "workItemId": null,
            "repositoryId": null,
            "artifactPath": null,
            "digest": null
        },
        "cleanupState": "pending",
        "cleanupError": null,
        "steps": [{"name":"prepare","state":"passed"}],
        "failureReason": null
    })
}

#[test]
fn n_minus_one_cleanup_handoff_preserves_report_and_failure_contract() {
    let source = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/finish.rs");
    let finish = source
        .split_once("fn finish_with_cleanup(")
        .unwrap()
        .1
        .split_once("pub(super) fn load_close_binding")
        .unwrap()
        .0;
    let cleanup_index = finish.find("remove_current(state, cleanup)").unwrap();
    let handoff_index = finish.find("report::seal(report::SealInputs").unwrap();
    assert!(cleanup_index < handoff_index);
    assert!(finish.contains("cleanup_result: u8::from(!cleanup_passed)"));
    assert!(finish.contains("state: if cleanup_passed"));
    assert!(finish.contains("removed: cleanup_report.removed"));
    assert!(finish.contains("validated: cleanup_report.validated || cleanup_report.removed"));
    assert!(finish.contains("close_ready: state.close_ready && status == 0"));

    let root = tempfile::tempdir().unwrap();
    let success = root.path().join("success");
    fs::create_dir(&success).unwrap();
    fs::write(
        success.join("acceptance.json"),
        serde_json::to_vec(&acceptance()).unwrap(),
    )
    .unwrap();
    let success_call = cleanup(
        &success,
        "passed",
        "",
        [
            "/tmp/ai-cockpit-n-minus-one.fixture",
            "/tmp",
            "ai-cockpit-n-minus-one.fixture",
            "device:inode",
        ],
        true,
        true,
    );
    assert_eq!(success_call.status.code(), Some(0), "{success_call:?}");
    assert!(success_call.stdout.is_empty(), "{success_call:?}");
    assert!(success_call.stderr.is_empty(), "{success_call:?}");
    let success_report: Value =
        serde_json::from_slice(&fs::read(success.join("acceptance.json")).unwrap()).unwrap();
    assert_eq!(success_report["adopterAcceptance"], "passed");
    assert_eq!(success_report["cleanupState"], "passed");
    assert_eq!(success_report["cleanupError"], Value::Null);
    assert_eq!(
        success_report["steps"],
        json!([{"name":"prepare","state":"passed"}])
    );
    let cleanup_report: Value =
        serde_json::from_slice(&fs::read(success.join("cleanup.json")).unwrap()).unwrap();
    assert_eq!(
        cleanup_report,
        json!({
            "schemaVersion": 1,
            "kind": "run_root_cleanup",
            "state": "passed",
            "removed": true,
            "validated": true,
            "reason": null,
            "target": {
                "path": "/tmp/ai-cockpit-n-minus-one.fixture",
                "parent": "/tmp",
                "basename": "ai-cockpit-n-minus-one.fixture",
                "deviceInode": "device:inode"
            },
            "priorTargetRecovery": {"state":"not_attempted","reason":null}
        })
    );

    let failed = root.path().join("failed");
    fs::create_dir(&failed).unwrap();
    fs::write(
        failed.join("acceptance.json"),
        serde_json::to_vec(&acceptance()).unwrap(),
    )
    .unwrap();
    let failed_call = cleanup(
        &failed,
        "failed",
        "synthetic cleanup failure",
        [""; 4],
        false,
        false,
    );
    assert_eq!(failed_call.status.code(), Some(0), "{failed_call:?}");
    let failed_report: Value =
        serde_json::from_slice(&fs::read(failed.join("acceptance.json")).unwrap()).unwrap();
    assert_eq!(failed_report["adopterAcceptance"], "failed");
    assert_eq!(failed_report["cleanupState"], "failed");
    assert_eq!(failed_report["cleanupError"], "synthetic cleanup failure");
    assert_eq!(
        failed_report["failureReason"],
        "cleanup failed: synthetic cleanup failure"
    );
    let failed_cleanup: Value =
        serde_json::from_slice(&fs::read(failed.join("cleanup.json")).unwrap()).unwrap();
    assert_eq!(failed_cleanup["state"], "failed");
    assert_eq!(failed_cleanup["target"], Value::Null);
    assert_eq!(
        failed_cleanup["priorTargetRecovery"],
        json!({"state":"not_attempted","reason":null})
    );

    let invalid = root.path().join("invalid");
    fs::create_dir(&invalid).unwrap();
    fs::write(invalid.join("acceptance.json"), b"[]").unwrap();
    let invalid_call = cleanup(&invalid, "passed", "", [""; 4], false, false);
    assert_eq!(invalid_call.status.code(), Some(1), "{invalid_call:?}");
    assert!(invalid.join("cleanup.json").is_file());
}
