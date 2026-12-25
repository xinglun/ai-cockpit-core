#[allow(dead_code)]
#[path = "../../cockpit-repository/tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_repository as repository;
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn record_existing_verification_rejects_a_missing_exact_attempt_without_running() {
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
        "--quiet",
        "--allow-empty",
        "-m",
        "verification record recovery fixture",
    ]);
    cockpit_repository::attach(&root).unwrap();
    let work_item = "WI-EXACT-RECORD";
    cockpit_repository::start_work_item_with_options(
        &root,
        work_item,
        "Recover a verification publication",
        "Do not run verification again",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let summary = root.join(format!(".ai/work-items/active/{work_item}.summary.json"));
    let before = fs::read(&summary).unwrap();
    let digest = cockpit_core::Digest::sha256_bytes(b"synthetic absent attempt");
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    let result = Command::new(binary)
        .args([
            "verify",
            "--work-item",
            work_item,
            "--record-existing-attempt",
            digest.as_str(),
            "--repo",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("verification_record_recovery_attempt_unavailable"),
        "{result:?}"
    );
    assert_eq!(fs::read(&summary).unwrap(), before);

    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"verify","arguments":{"workItemId":work_item,"recordExistingAttempt":digest}
    }});
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let reply: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    assert!(
        reply
            .to_string()
            .contains("verification_record_recovery_attempt_unavailable"),
        "{reply}"
    );
    assert_eq!(fs::read(&summary).unwrap(), before);

    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(&fs::read(binary).unwrap()),
    };
    let contract = root.join(format!(".ai/work-items/active/{work_item}.contract.json"));
    cockpit_repository::preflight_work_item_with_runtime(&root, &contract, &runtime).unwrap();
    cockpit_repository::checkpoint_work_item(&root, work_item).unwrap();
    let command = cockpit_repository::RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: "git".into(),
        args: ["diff", "--check"].into_iter().map(str::to_owned).collect(),
        scope: vec!["README.md".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: crate::declared_verification_fixture::declared_base_revision(&root, work_item),
        workers: 1,
        work_item_id: Some(work_item.into()),
        timeout_seconds: None,
        policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
    };
    let run = declared_verification_fixture::run_declared_request(
        &root,
        &command,
        &runtime,
        None,
        |_, _, _| Ok(()),
    )
    .unwrap();
    assert_eq!(run.receipt.processes_spawned, 1);
    let mut receipt = serde_json::to_value(&run.receipt).unwrap();
    receipt["runtimeVersion"] = serde_json::json!(runtime.runtime_version);
    receipt["runtimeDigest"] = serde_json::json!(runtime.runtime_digest);
    let attempt = cockpit_repository::persist_verification_attempt(
        &root,
        work_item,
        &[command],
        &run.final_snapshot,
        &runtime,
        "execution_completed",
        None,
        Some(&receipt),
    )
    .unwrap();
    let attempt_id = attempt["attemptId"].as_str().unwrap();
    cockpit_repository::record_verification_with_attempt(
        &root,
        work_item,
        &receipt,
        &runtime,
        &run.final_snapshot,
        None,
        &attempt,
    )
    .unwrap();
    let evidence = root.join(format!(".ai/evidence/{work_item}.verification.json"));
    let before_replay = [fs::read(&summary).unwrap(), fs::read(&evidence).unwrap()];
    let selected = root.join(format!(
        ".ai/evidence/.cockpit-transactions/.{work_item}.verification-selected"
    ));
    let fence = root.join(format!(".ai/locks/{work_item}.verification-pending"));
    fs::hard_link(selected, &fence).unwrap();
    let resume = Command::new(binary)
        .args([
            "verify",
            "--work-item",
            work_item,
            "--record-existing-attempt",
            attempt_id,
            "--repo",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(resume.status.success(), "{resume:?}");
    let resumed: serde_json::Value = serde_json::from_slice(&resume.stdout).unwrap();
    assert_eq!(resumed["state"], "recorded", "{resumed}");
    assert_eq!(resumed["attemptId"], attempt_id);
    assert_eq!(resumed["processesSpawned"], 0);
    assert!(!fence.exists());
    assert_eq!(
        [fs::read(&summary).unwrap(), fs::read(&evidence).unwrap()],
        before_replay
    );
    let cli_replay = Command::new(binary)
        .args([
            "verify",
            "--work-item",
            work_item,
            "--record-existing-attempt",
            attempt_id,
            "--repo",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(cli_replay.status.success(), "{cli_replay:?}");
    let cli_replay: serde_json::Value = serde_json::from_slice(&cli_replay.stdout).unwrap();
    assert_eq!(cli_replay["state"], "already_recorded", "{cli_replay}");
    assert_eq!(cli_replay["attemptId"], attempt_id);
    assert_eq!(cli_replay["processesSpawned"], 0);
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
        "name":"verify","arguments":{"workItemId":work_item,"recordExistingAttempt":attempt_id}
    }});
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let reply: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert_eq!(reply["result"]["structuredContent"], cli_replay);
    assert_eq!(
        [fs::read(summary).unwrap(), fs::read(evidence).unwrap()],
        before_replay
    );
}
