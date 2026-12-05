use std::{
    fs::{self, File},
    process::{Command, Stdio},
};

use cockpit_release::upgrade_acceptance_summary::{
    UpgradeAcceptanceSummaryInput, UpgradeCloseDecision, render,
};
use serde_json::{Value, json};

fn run_cli(
    exit_code: i32,
    published: bool,
    staged: bool,
    failure: &str,
    steps_jsonl: Option<&str>,
) -> (std::process::Output, Vec<u8>) {
    let directory = tempfile::tempdir().unwrap();
    let report = directory.path().join("acceptance.json");
    let steps_path = directory.path().join("steps.jsonl");
    if let Some(steps_jsonl) = steps_jsonl {
        fs::write(&steps_path, steps_jsonl).unwrap();
    }
    let steps_path_argument = if steps_jsonl.is_some() {
        steps_path.to_str().unwrap()
    } else {
        ""
    };
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args([
            "render-upgrade-acceptance-summary",
            "--started-at",
            "2026-11-30T10:00:00Z",
            "--finished-at",
            "2026-11-30T10:01:00Z",
            "--adopter-acceptance",
            if exit_code == 0 { "passed" } else { "failed" },
            "--release-published",
            if published { "true" } else { "false" },
            "--staged-candidate",
            if staged { "true" } else { "false" },
            "--repository",
            "example/consumer",
            "--from-tag",
            "v1.0.0",
            "--to-tag",
            "v1.1.0",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--rust-toolchain",
            if exit_code == 0 { "1.98.1" } else { "" },
            "--from-runtime-version",
            if exit_code == 0 { "1.0.0" } else { "" },
            "--to-runtime-version",
            if exit_code == 0 { "1.1.0" } else { "" },
            "--from-runtime-digest",
            if exit_code == 0 {
                "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            } else {
                ""
            },
            "--to-runtime-digest",
            if exit_code == 0 {
                "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            } else {
                ""
            },
            "--repository-id",
            if exit_code == 0 {
                "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
            } else {
                ""
            },
            "--source-repository-id",
            if exit_code == 0 {
                "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"
            } else {
                ""
            },
            "--close-decision-validated",
            if exit_code == 0 { "true" } else { "false" },
            "--close-decision-work-item",
            if exit_code == 0 { "WI-123" } else { "" },
            "--close-decision-repository-id",
            if exit_code == 0 {
                "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
            } else {
                ""
            },
            "--close-decision-path",
            if exit_code == 0 {
                "artifacts/close.json"
            } else {
                ""
            },
            "--close-decision-digest",
            if exit_code == 0 {
                "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
            } else {
                ""
            },
            "--steps-jsonl",
            steps_path_argument,
            "--failure-reason",
            failure,
        ])
        .stdout(Stdio::from(File::create(&report).unwrap()))
        .output()
        .unwrap();
    let bytes = fs::read(report).unwrap();
    (output, bytes)
}

fn render_to_value(
    exit_code: i32,
    published: bool,
    staged: bool,
    failure: &str,
    steps_jsonl: &str,
) -> Value {
    let (output, bytes) = run_cli(exit_code, published, staged, failure, Some(steps_jsonl));
    assert!(
        output.status.success(),
        "summary rendering failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert!(bytes.ends_with(b"\n"), "summary must end with a newline");
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn cli_writes_success_and_ordinary_failure_reports_to_stdout() {
    let passed = render_to_value(
        0,
        true,
        false,
        "",
        "{\"name\":\"precheck\",\"state\":\"passed\"}\n{\"name\":\"runtime_acceptance\",\"state\":\"passed\"}\n",
    );
    assert_eq!(
        passed,
        json!({
            "schemaVersion": 1,
            "startedAt": "2026-11-30T10:00:00Z",
            "finishedAt": "2026-11-30T10:01:00Z",
            "releasePublished": true,
            "stagedCandidate": false,
            "adopterAcceptance": "passed",
            "repository": "example/consumer",
            "fromTag": "v1.0.0",
            "toTag": "v1.1.0",
            "target": "x86_64-unknown-linux-gnu",
            "rustToolchain": "1.98.1",
            "fromRuntimeVersion": "1.0.0",
            "toRuntimeVersion": "1.1.0",
            "fromRuntimeDigest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "toRuntimeDigest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "repositoryId": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "sourceRepositoryId": "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            "closeDecision": {
                "validated": true,
                "workItemId": "WI-123",
                "repositoryId": "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
                "artifactPath": "artifacts/close.json",
                "digest": "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
            },
            "cleanupState": "pending",
            "cleanupError": null,
            "steps": [
                {"name":"precheck","state":"passed"},
                {"name":"runtime_acceptance","state":"passed"}
            ],
            "failureReason": null
        })
    );

    let failed = render_to_value(
        17,
        false,
        true,
        "runtime acceptance failed",
        "{\"name\":\"precheck\",\"state\":\"passed\"}\n{\"name\":\"runtime_acceptance\",\"state\":\"failed\",\"reason\":\"test command exited with status 17\"}\n",
    );
    assert_eq!(
        failed,
        json!({
            "schemaVersion": 1,
            "startedAt": "2026-11-30T10:00:00Z",
            "finishedAt": "2026-11-30T10:01:00Z",
            "releasePublished": false,
            "stagedCandidate": true,
            "adopterAcceptance": "failed",
            "repository": "example/consumer",
            "fromTag": "v1.0.0",
            "toTag": "v1.1.0",
            "target": "x86_64-unknown-linux-gnu",
            "rustToolchain": null,
            "fromRuntimeVersion": null,
            "toRuntimeVersion": null,
            "fromRuntimeDigest": null,
            "toRuntimeDigest": null,
            "repositoryId": null,
            "sourceRepositoryId": null,
            "closeDecision": {
                "validated": false,
                "workItemId": null,
                "repositoryId": null,
                "artifactPath": null,
                "digest": null
            },
            "cleanupState": "pending",
            "cleanupError": null,
            "steps": [
                {"name":"precheck","state":"passed"},
                {
                    "name":"runtime_acceptance",
                    "state":"failed",
                    "reason":"test command exited with status 17"
                }
            ],
            "failureReason": "runtime acceptance failed"
        })
    );
}

#[test]
fn empty_step_file_means_empty_array_and_broken_nonempty_file_fails_before_report_write() {
    let (unset_output, unset_bytes) = run_cli(0, false, false, "", None);
    assert!(unset_output.status.success());
    let unset: Value = serde_json::from_slice(&unset_bytes).unwrap();
    assert_eq!(unset["steps"], json!([]));

    let (empty_output, empty_bytes) = run_cli(0, false, false, "", Some(""));
    assert!(empty_output.status.success());
    let empty: Value = serde_json::from_slice(&empty_bytes).unwrap();
    assert_eq!(empty["steps"], json!([]));

    let (whitespace_output, whitespace_bytes) = run_cli(0, false, false, "", Some(" \n\t"));
    assert!(whitespace_output.status.success());
    let whitespace: Value = serde_json::from_slice(&whitespace_bytes).unwrap();
    assert_eq!(whitespace["steps"], json!([]));

    let (broken_output, broken_bytes) = run_cli(
        0,
        false,
        false,
        "",
        Some("{\"name\":\"precheck\",\"state\":\"passed\"}\nnot-json\n"),
    );
    assert_eq!(broken_output.status.code(), Some(2));
    assert!(broken_bytes.is_empty());
    assert!(!broken_output.stderr.is_empty());
}

#[test]
fn step_writer_cli_appends_compact_shell_compatible_jsonl_rows() {
    let directory = tempfile::tempdir().unwrap();
    let steps = directory.path().join("steps.jsonl");
    let success = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args([
            "render-upgrade-acceptance-step",
            "--name",
            "phase-prepare",
            "--state",
            "passed",
            "--reason",
            "",
        ])
        .stdout(Stdio::from(File::create(&steps).unwrap()))
        .output()
        .unwrap();
    assert!(success.status.success(), "{success:?}");
    assert!(success.stdout.is_empty());
    assert!(success.stderr.is_empty());

    let failure = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args([
            "render-upgrade-acceptance-step",
            "--name",
            "runtime_acceptance",
            "--state",
            "failed",
            "--reason",
            "exit 12",
        ])
        .stdout(Stdio::from(
            fs::OpenOptions::new().append(true).open(&steps).unwrap(),
        ))
        .output()
        .unwrap();
    assert!(failure.status.success(), "{failure:?}");
    assert!(failure.stdout.is_empty());
    assert!(failure.stderr.is_empty());
    assert_eq!(
        fs::read(steps).unwrap(),
        b"{\"name\":\"phase-prepare\",\"state\":\"passed\"}\n{\"name\":\"runtime_acceptance\",\"state\":\"failed\",\"reason\":\"exit 12\"}\n"
    );
}

fn acceptance_report(failure_reason: Option<String>) -> Vec<u8> {
    render(UpgradeAcceptanceSummaryInput {
        started_at: "2026-11-30T10:00:00Z".into(),
        finished_at: "2026-11-30T10:01:00Z".into(),
        exit_code: 0,
        release_published: true,
        staged_candidate: false,
        repository: "example/consumer".into(),
        from_tag: "v1.0.0".into(),
        to_tag: "v1.1.0".into(),
        target: "x86_64-unknown-linux-gnu".into(),
        rust_toolchain: Some("1.98.1".into()),
        from_runtime_version: Some("1.0.0".into()),
        to_runtime_version: Some("1.1.0".into()),
        from_runtime_digest: Some("sha256:from".into()),
        to_runtime_digest: Some("sha256:to".into()),
        repository_id: Some("sha256:repository".into()),
        source_repository_id: Some("sha256:source".into()),
        close_decision: UpgradeCloseDecision {
            validated: true,
            work_item_id: Some("WI-123".into()),
            repository_id: Some("sha256:close".into()),
            artifact_path: Some("work-items/WI-123.close.json".into()),
            digest: Some("sha256:decision".into()),
        },
        steps: vec![json!({"name":"runtime_acceptance","state":"passed"})],
        failure_reason,
    })
    .unwrap()
    .into_bytes()
}

fn update_acceptance_report(input: &[u8], args: &[String]) -> (std::process::Output, Vec<u8>) {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("acceptance.json");
    let updated = directory.path().join("acceptance.json.tmp");
    fs::write(&source, input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("__update-upgrade-acceptance-report")
        .args(args)
        .stdin(Stdio::from(File::open(source).unwrap()))
        .stdout(Stdio::from(File::create(&updated).unwrap()))
        .output()
        .unwrap();
    (output, fs::read(updated).unwrap())
}

#[test]
fn report_updates_keep_shell_owned_file_publication_and_jq_field_rules() {
    let initial = acceptance_report(None);
    let mut success_args = vec!["cleanup".into(), "--state".into(), "passed".into()];
    success_args.extend(["--reason".into(), "unused on passed cleanup".into()]);
    let (success, success_bytes) = update_acceptance_report(&initial, &success_args);
    assert!(success.status.success(), "{success:?}");
    assert!(success.stdout.is_empty());
    assert!(success.stderr.is_empty());
    assert!(success_bytes.ends_with(b"\n"));
    let success_report: Value = serde_json::from_slice(&success_bytes).unwrap();
    let mut expected_success: Value = serde_json::from_slice(&initial).unwrap();
    expected_success["cleanupState"] = json!("passed");
    expected_success["cleanupError"] = Value::Null;
    assert_eq!(success_report, expected_success);

    let initial = acceptance_report(Some("prior failure".into()));
    let cleanup_args = vec![
        "cleanup".into(),
        "--state".into(),
        "failed".into(),
        "--reason".into(),
        "temporary cleanup failed".into(),
    ];
    let (cleanup_failure, cleanup_bytes) = update_acceptance_report(&initial, &cleanup_args);
    assert!(cleanup_failure.status.success(), "{cleanup_failure:?}");
    let cleanup_report: Value = serde_json::from_slice(&cleanup_bytes).unwrap();
    assert_eq!(cleanup_report["cleanupState"], "failed");
    assert_eq!(cleanup_report["cleanupError"], "temporary cleanup failed");
    assert_eq!(cleanup_report["adopterAcceptance"], "failed");
    assert_eq!(cleanup_report["failureReason"], "prior failure");

    let mark_args = vec![
        "mark-failed".into(),
        "--reason".into(),
        "close receipt could not be persisted".into(),
    ];
    let (marked_failure, marked_bytes) = update_acceptance_report(&cleanup_bytes, &mark_args);
    assert!(marked_failure.status.success(), "{marked_failure:?}");
    let marked_report: Value = serde_json::from_slice(&marked_bytes).unwrap();
    assert_eq!(marked_report["cleanupError"], "temporary cleanup failed");
    assert_eq!(marked_report["adopterAcceptance"], "failed");
    assert_eq!(
        marked_report["failureReason"],
        "close receipt could not be persisted"
    );

    let malformed_args = vec![
        "mark-failed".into(),
        "--reason".into(),
        "close failed".into(),
    ];
    let (malformed, malformed_bytes) = update_acceptance_report(b"{not-json\n", &malformed_args);
    assert!(!malformed.status.success());
    assert!(malformed_bytes.is_empty());
}

#[test]
fn internal_report_update_is_not_exposed_as_a_release_command() {
    let help = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(!String::from_utf8_lossy(&help.stdout).contains("__update-upgrade-acceptance-report"));
}
