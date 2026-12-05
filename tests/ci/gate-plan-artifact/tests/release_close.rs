#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn checked(command: &mut Command) -> Output {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    output
}

fn git(root: &Path, args: &[&str]) -> Output {
    checked(Command::new("git").current_dir(root).args(args))
}

fn write(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn close(root: &Path, operation: &str) -> Command {
    let bin = root.join("bin");
    let path = std::env::join_paths(
        [bin]
            .into_iter()
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-release-close"));
    command
        .current_dir(root)
        .arg(operation)
        .env("PATH", path)
        .env("RUNNER_TEMP", root)
        .env("GITHUB_REPOSITORY", "fixture/local")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN");
    command
}

#[test]
fn close_writer_is_published_before_the_lifecycle_handoff_can_fail() {
    let workflow = include_str!("../../../../.github/workflows/release.yml");
    let preflight = workflow
        .split_once("\n  release_input_preflight:\n")
        .expect("release input preflight job")
        .1;
    let plan = preflight
        .find("- name: Resolve release identity with the typed ReleasePlan")
        .expect("typed release plan step");
    let writer = preflight
        .find("- name: Checkout immutable workflow source for the close evidence writer")
        .expect("immutable writer source step");
    let upload = preflight
        .find("- name: Upload the same-run release close evidence writer")
        .expect("same-run writer upload step");
    let handoff = preflight
        .find("- name: Create the identity-bound release lifecycle handoff")
        .expect("lifecycle handoff step");
    assert!(
        plan < writer && writer < upload && upload < handoff,
        "the close job must have its independent evidence writer even when the lifecycle handoff fails"
    );
}

#[test]
fn local_close_writer_requires_an_immutable_checkout_and_a_successful_probe() {
    let close = include_str!("../../../../.github/workflows/release.yml")
        .split_once("\n  release_close:\n")
        .expect("release close job")
        .1;
    let step = |name: &str| -> &'static str {
        let remainder = close.split_once(name).expect("release close step").1;
        remainder
            .split_once("\n      - ")
            .map_or(remainder, |(body, _)| body)
    };
    let checkout = step("- name: Checkout immutable workflow source for the local close writer\n");
    assert!(checkout.contains("close_writer_restored.outcome != 'success'"));
    assert!(checkout.contains("ref: ${{ github.workflow_sha }}"));
    assert!(checkout.contains("persist-credentials: false"));
    let local = step("- name: Build and probe the independent release close evidence writer\n");
    assert!(local.contains("if: steps.close_writer_local_source.outcome == 'success'"));
    assert!(local.contains("continue-on-error: true"));
    assert!(local.contains(
        "--manifest-path target/release-close-writer-local-source/tests/ci/gate-plan-artifact/Cargo.toml"
    ));
    assert!(local.contains("--bin cockpit-ci-release-close -- probe-writer"));
    for name in [
        "Restore close inputs from a completed acceptance run",
        "Restore missing close inputs on rerun",
        "Write release close receipt",
        "Fail when the close receipt is not passed",
    ] {
        let fallback = step(&format!("- name: {name}\n"));
        assert!(fallback.contains("steps.close_writer.outcome != 'success'"));
        assert!(fallback.contains("steps.close_writer_restored.outcome != 'success'"));
    }
}

#[test]
fn workflow_close_only_fallback_preserves_recovery_failure_for_the_receipt() {
    let step = include_str!("../../../../.github/workflows/release.yml")
        .split_once("- name: Restore close inputs from a completed acceptance run\n")
        .unwrap()
        .1
        .split_once("\n      - ")
        .unwrap()
        .0;
    let command = step.split_once("        run: |\n").unwrap().1;
    let command = command
        .lines()
        .map(|line| line.strip_prefix("          ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let root = tempfile::tempdir().unwrap();
    let result = Command::new("bash")
        .args(["-e", "-o", "pipefail", "-c", &command])
        .current_dir(root.path())
        .env("SOURCE_RUN_ID", "42")
        .env("CURRENT_RUN_ID", "42")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let inputs = root.path().join("close-inputs");
    assert_eq!(
        fs::read_to_string(inputs.join("reuse-validation.failure")).unwrap(),
        "close-only acceptance evidence restore failed\n"
    );
    assert!(
        fs::read_to_string(inputs.join("reuse-validation.error"))
            .unwrap()
            .contains("cannot reuse the current workflow run")
    );
}

#[test]
fn failed_close_writes_checksummed_tag_bound_evidence_and_stays_failed() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    git(root, &["init", "--quiet"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(
        root,
        &["commit", "--quiet", "--allow-empty", "-m", "tagged"],
    );
    git(
        root,
        &["tag", "--annotate", "--message", "fixture", "v1.2.3"],
    );
    let commit = String::from_utf8(git(root, &["rev-parse", "HEAD"]).stdout).unwrap();
    git(root, &["commit", "--quiet", "--allow-empty", "-m", "later"]);
    git(root, &["remote", "add", "origin", "."]);
    write(root, "bin/gh", b"#!/bin/sh\nexit 1\n");
    fs::set_permissions(root.join("bin/gh"), fs::Permissions::from_mode(0o755)).unwrap();

    checked(
        close(root, "restore-recovery")
            .env("SOURCE_RUN_ID", "42")
            .env("CURRENT_RUN_ID", "42"),
    );
    let restore_diagnostic =
        fs::read_to_string(root.join("close-inputs/reuse-validation.error")).unwrap();
    assert!(restore_diagnostic.contains("cannot reuse the current workflow run"));
    assert_eq!(
        fs::read_to_string(root.join("close-inputs/reuse-validation.failure")).unwrap(),
        "close-only acceptance evidence restore failed\n"
    );
    let mut command = close(root, "write");
    command
        .env("TAG", "v1.2.3")
        .env("VALIDATOR_BUILD", "failure")
        .env("PLAN_MODE", "close_only")
        .env("PLAN_DIGEST", "fixture-plan")
        .env("SOURCE_RUN_ID", "42")
        .env("GOVERNANCE_WORK_ITEM_ID", "WI-FIXTURE")
        .env("GOVERNANCE_CONTRACT_DIGEST", "fixture-contract")
        .env("INPUT_PREFLIGHT", "success");
    let persisted = checked(&mut command);
    assert!(String::from_utf8_lossy(&persisted.stderr).contains("release close recorded failure"));
    let receipt_path = root.join("release-close/release-close.json");
    let checksum_path = root.join("release-close/SHA256SUMS");
    let receipt_bytes = fs::read(&receipt_path).unwrap();
    let receipt: Value = serde_json::from_slice(&receipt_bytes).unwrap();
    assert_eq!(receipt["tag"], "v1.2.3");
    assert_eq!(receipt["commit"], commit.trim());
    assert_eq!(receipt["releasePlanDigest"], "fixture-plan");
    assert_eq!(receipt["reusedAcceptanceRunId"], 42);
    assert_eq!(receipt["state"], "failed");
    assert_eq!(
        receipt["failureRoots"],
        json!([
            "acceptance_validator_unavailable",
            "missing_handoff_receipt",
            "governance_binding_failed",
            "missing_version_consistency_receipt",
            "missing_install_receipt",
            "missing_install_phases_receipt",
            "missing_upgrade_receipt",
            "provider_release_lookup_failed",
            "reused_acceptance_run_invalid"
        ])
    );
    assert_eq!(
        receipt["requiredReceipts"]["publicInstall"]["phaseDigest"],
        Value::Null
    );
    let checksum = fs::read_to_string(&checksum_path).unwrap();
    assert_eq!(
        checksum,
        format!(
            "{}  release-close.json\n",
            hex::encode(Sha256::digest(&receipt_bytes))
        )
    );

    let result = close(root, "require-passed").output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("close job must remain failed"));
    assert_eq!(fs::read(&receipt_path).unwrap(), receipt_bytes);
    assert_eq!(fs::read_to_string(&checksum_path).unwrap(), checksum);
}

#[test]
fn close_rerun_restores_only_missing_evidence_from_the_previous_attempt() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    write(
        root,
        "bin/gh",
        br#"#!/bin/sh
set -eu
[ "$#" -eq 9 ]
[ "$1 $2 $3 $4 $5 $6 $8" = 'run download 42 --repo fixture/local --name --dir' ]
printf '%s\n' "$7" >> "$RUNNER_TEMP/downloads"
cp -- "$RUNNER_TEMP/artifacts/$7/"* "$9/"
"#,
    );
    fs::set_permissions(root.join("bin/gh"), fs::Permissions::from_mode(0o755)).unwrap();
    let current_version = "close-inputs/version/version-consistency.json";
    write(root, current_version, b"current version evidence");
    let previous_receipts = [
        (
            "handoff",
            "ai-cockpit-publish-handoff-42-2",
            "homebrew-handoff.json",
        ),
        (
            "install",
            "release-adopter-acceptance-v1.2.3-42-2",
            "acceptance.json",
        ),
        (
            "install",
            "release-adopter-acceptance-v1.2.3-42-2",
            "phase-receipts.json",
        ),
        (
            "upgrade",
            "release-adopter-upgrade-v1.2.3-42-2",
            "acceptance.json",
        ),
        (
            "upgrade",
            "release-adopter-upgrade-v1.2.3-42-2",
            "phase-receipts.json",
        ),
    ];
    for (_, artifact, receipt) in previous_receipts {
        let bytes = format!("{artifact}/{receipt}");
        write(root, &format!("artifacts/{bytes}"), bytes.as_bytes());
    }
    let mut command = close(root, "restore-rerun");
    command
        .env("GITHUB_RUN_ID", "42")
        .env("GITHUB_RUN_ATTEMPT", "3")
        .env("RELEASE_TAG", "v1.2.3");
    checked(&mut command);
    assert_eq!(
        fs::read(root.join(current_version)).unwrap(),
        b"current version evidence"
    );
    for (directory, artifact, receipt) in previous_receipts {
        assert_eq!(
            fs::read_to_string(root.join(format!("close-inputs/{directory}/{receipt}"))).unwrap(),
            format!("{artifact}/{receipt}")
        );
    }
    let downloads_path = root.join("downloads");
    let downloads = fs::read_to_string(&downloads_path).unwrap();
    assert_eq!(
        downloads.lines().collect::<Vec<_>>(),
        [
            "ai-cockpit-publish-handoff-42-2",
            "release-adopter-acceptance-v1.2.3-42-2",
            "release-adopter-upgrade-v1.2.3-42-2"
        ]
    );
    checked(&mut command);
    assert_eq!(fs::read_to_string(downloads_path).unwrap(), downloads);
}
