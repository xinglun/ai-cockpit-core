use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn initial(output: &Path, steps: &Path, state: &str, reason: &str) -> Output {
    Command::new(binary())
        .args(["adopter-upgrade-report-finish", "initial", "--output-dir"])
        .arg(output)
        .args([
            "--started-at",
            "2026-11-30T10:00:00Z",
            "--finished-at",
            "2026-11-30T10:01:00Z",
            "--adopter-acceptance",
            state,
            "--release-published",
            "true",
            "--staged-candidate",
            "false",
            "--repository",
            "example/consumer",
            "--from-tag",
            "v1.0.0",
            "--to-tag",
            "v1.1.0",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--rust-toolchain",
            "1.98.1",
            "--from-runtime-version",
            "1.0.0",
            "--to-runtime-version",
            "1.1.0",
            "--from-runtime-digest",
            "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "--to-runtime-digest",
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "--repository-id",
            "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "--source-repository-id",
            "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            "--close-decision-validated",
            "true",
            "--close-decision-work-item",
            "upgrade-fixture",
            "--close-decision-repository-id",
            "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "--close-decision-path",
            "work-items/upgrade-fixture.close.json",
            "--close-decision-digest",
            "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "--steps-jsonl",
        ])
        .arg(steps)
        .args(["--failure-reason", reason])
        .output()
        .unwrap()
}

fn finalize(
    output: &Path,
    exit_code: u8,
    cleanup_state: &str,
    cleanup_reason: &str,
    close_result: u8,
    failure_reason: &str,
) -> Output {
    Command::new(binary())
        .args(["adopter-upgrade-report-finish", "finalize", "--output-dir"])
        .arg(output)
        .args([
            "--exit-code",
            &exit_code.to_string(),
            "--cleanup-state",
            cleanup_state,
            "--cleanup-reason",
            cleanup_reason,
            "--acceptance-update-result",
            "0",
            "--cleanup-result",
            "0",
            "--cleanup-receipt-result",
            "0",
            "--close-result",
            &close_result.to_string(),
            "--failure-reason",
            failure_reason,
        ])
        .output()
        .unwrap()
}

fn verify_sums(output: &Path, expected: &[&str]) {
    let rows = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
    let parsed = rows
        .lines()
        .map(|line| {
            let (digest, path) = line.split_once("  ").unwrap();
            (digest.to_owned(), path.to_owned())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        parsed
            .iter()
            .map(|(_, path)| path.as_str())
            .collect::<Vec<_>>(),
        expected
    );
    for (digest, path) in parsed {
        let bytes = fs::read(output.join(path)).unwrap();
        assert_eq!(digest, format!("{:x}", Sha256::digest(bytes)));
    }
}

fn output_directory(root: &Path) -> PathBuf {
    let output = root.join("output");
    fs::create_dir(&output).unwrap();
    output
}

#[test]
fn finish_initial_and_final_reports_keep_steps_checksum_order_and_cleanup_timing() {
    let root = tempfile::tempdir().unwrap();
    let output = output_directory(root.path());
    let steps = root.path().join("steps.jsonl");
    fs::write(
        &steps,
        b"{\"name\":\"precheck\",\"state\":\"passed\"}\n{\"name\":\"runtime\",\"state\":\"passed\"}\n",
    )
    .unwrap();

    let written = initial(&output, &steps, "passed", "");
    assert!(written.status.success(), "{written:?}");
    assert!(written.stderr.is_empty(), "{written:?}");
    let outcome: Value = serde_json::from_slice(&written.stdout).unwrap();
    assert_eq!(outcome, json!({"summaryStatus": 0, "initialSumsStatus": 0}));
    let report: Value =
        serde_json::from_slice(&fs::read(output.join("acceptance.json")).unwrap()).unwrap();
    assert_eq!(report["adopterAcceptance"], "passed");
    assert_eq!(report["failureReason"], Value::Null);
    assert_eq!(report["steps"][0]["name"], "precheck");
    assert_eq!(report["steps"][1]["name"], "runtime");
    verify_sums(&output, &["acceptance.json"]);

    fs::write(output.join("cleanup.json"), br#"{"state":"passed"}"#).unwrap();
    fs::create_dir(output.join("nested")).unwrap();
    fs::write(output.join("nested/result.json"), b"result\n").unwrap();
    fs::write(output.join("nested/SHA256SUMS"), b"ignored\n").unwrap();
    let finalized = finalize(&output, 0, "passed", "", 0, "");
    assert!(finalized.status.success(), "{finalized:?}");
    assert!(finalized.stdout.is_empty(), "{finalized:?}");
    assert!(finalized.stderr.is_empty(), "{finalized:?}");
    verify_sums(
        &output,
        &["acceptance.json", "cleanup.json", "nested/result.json"],
    );

    let entry = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/finish.rs");
    let finish = entry
        .split_once("fn finish_with_cleanup(")
        .unwrap()
        .1
        .split_once("pub(super) fn load_close_binding")
        .unwrap()
        .0;
    let initial_call = finish
        .find("report::initialize(report::InitialInputs")
        .unwrap();
    let cleanup_call = finish.find("remove_current(state, cleanup)").unwrap();
    let seal_call = finish.find("report::seal(report::SealInputs").unwrap();
    assert!(initial_call < cleanup_call && cleanup_call < seal_call);
    assert_eq!(finish.matches("report::seal(").count(), 1);
    assert!(
        entry.contains(
            "finish_with_cleanup(entry, state, status, reason, cleanup::cleanup_upgrade)"
        )
    );
    assert!(!finish.contains("Command::new"));
}

#[test]
fn finish_initial_input_failure_keeps_report_error_and_writes_available_sums() {
    let root = tempfile::tempdir().unwrap();
    let output = output_directory(root.path());
    let steps = root.path().join("steps.jsonl");
    fs::write(&steps, b"not-json\n").unwrap();

    let written = initial(&output, &steps, "failed", "ordinary runner failure");
    assert!(written.status.success(), "{written:?}");
    let outcome: Value = serde_json::from_slice(&written.stdout).unwrap();
    assert_eq!(outcome, json!({"summaryStatus": 2, "initialSumsStatus": 0}));
    assert!(String::from_utf8_lossy(&written.stderr).contains("invalid upgrade acceptance steps"));
    assert_eq!(fs::read(output.join("acceptance.json")).unwrap(), b"");
    verify_sums(&output, &["acceptance.json"]);
}

#[test]
fn finish_close_failure_updates_report_before_checksums_and_propagates_failure() {
    let root = tempfile::tempdir().unwrap();
    let output = output_directory(root.path());
    let steps = root.path().join("steps.jsonl");
    fs::write(&steps, b"{\"name\":\"runtime\",\"state\":\"passed\"}\n").unwrap();
    let written = initial(&output, &steps, "passed", "");
    assert!(written.status.success(), "{written:?}");
    fs::write(output.join("cleanup.json"), br#"{"state":"passed"}"#).unwrap();

    let finalized = finalize(
        &output,
        7,
        "passed",
        "",
        7,
        "close phase receipt could not be persisted",
    );
    assert_eq!(finalized.status.code(), Some(1), "{finalized:?}");
    let report: Value =
        serde_json::from_slice(&fs::read(output.join("acceptance.json")).unwrap()).unwrap();
    assert_eq!(report["adopterAcceptance"], "failed");
    assert_eq!(
        report["failureReason"],
        "close phase receipt could not be persisted"
    );
    verify_sums(&output, &["acceptance.json", "cleanup.json"]);
}

#[test]
fn finish_missing_acceptance_report_still_writes_sums_and_returns_failure() {
    let root = tempfile::tempdir().unwrap();
    let output = output_directory(root.path());
    fs::write(output.join("cleanup.json"), br#"{"state":"passed"}"#).unwrap();

    let finalized = finalize(
        &output,
        7,
        "passed",
        "",
        7,
        "close phase receipt could not be persisted",
    );
    assert_eq!(finalized.status.code(), Some(1), "{finalized:?}");
    assert!(finalized.stdout.is_empty(), "{finalized:?}");
    assert!(
        String::from_utf8_lossy(&finalized.stderr)
            .contains("adopter upgrade acceptance failure metadata could not be updated"),
        "{finalized:?}"
    );
    assert!(!output.join("acceptance.json").exists());
    verify_sums(&output, &["cleanup.json"]);
}
