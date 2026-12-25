#![cfg(unix)]

use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn base_identity() -> Value {
    json!({
        "source": {
            "repository": "sha256:source",
            "commit": COMMIT,
            "cargoLockDigest": format!("sha256:{}", "c".repeat(64))
        },
        "candidate": {
            "version": "1.3.0",
            "tag": "v1.3.0",
            "manifestDigest": format!("sha256:{}", "d".repeat(64)),
            "assets": {format!("ai-cockpit-v1.3.0-{TARGET}.tar.gz"): "e".repeat(64)}
        },
        "previous": null,
        "runtime": {
            "version": "1.3.0",
            "digest": format!("sha256:{}", "b".repeat(64))
        },
        "target": TARGET,
        "isolation": {
            "home": "/tmp/adopter/home",
            "xdgConfigHome": "/tmp/adopter/xdg",
            "tmp": "/tmp/adopter/tmp",
            "cargoHome": "/tmp/adopter/cargo"
        }
    })
}

fn action(plan: &Path) -> std::process::Output {
    Command::new(binary())
        .args(["adopter-phase-progress", "action", "--plan"])
        .arg(plan)
        .args(["--phase", "prepare"])
        .output()
        .unwrap()
}

fn refresh(identity: &Path, receipts: &Path, plan: &Path) -> std::process::Output {
    Command::new(binary())
        .args([
            "adopter-phase-progress",
            "refresh",
            "--scope",
            "candidate",
            "--identity",
        ])
        .arg(identity)
        .args(["--receipts"])
        .arg(receipts)
        .args(["--output"])
        .arg(plan)
        .output()
        .unwrap()
}

fn record_success(
    identity: &Path,
    receipts: &Path,
    plan: &Path,
    evidence: &Path,
    steps: &Path,
    attempt: &str,
) -> std::process::Output {
    Command::new(binary())
        .args([
            "adopter-phase-progress",
            "record-success",
            "--scope",
            "candidate",
            "--identity",
        ])
        .arg(identity)
        .args(["--receipts"])
        .arg(receipts)
        .args(["--plan"])
        .arg(plan)
        .args(["--plan-output"])
        .arg(plan)
        .args(["--phase", "prepare", "--evidence"])
        .arg(evidence)
        .args(["--attempt", attempt, "--steps-jsonl"])
        .arg(steps)
        .output()
        .unwrap()
}

fn record_failure(
    identity: &Path,
    receipts: &Path,
    plan: &Path,
    diagnostic: &str,
    failure_receipt: &Path,
) -> std::process::Output {
    Command::new(binary())
        .args([
            "adopter-phase-progress",
            "record-failure",
            "--scope",
            "candidate",
            "--identity",
        ])
        .arg(identity)
        .args(["--receipts"])
        .arg(receipts)
        .args(["--plan"])
        .arg(plan)
        .args(["--phase", "", "--fallback-phase", "unknown"])
        .args([
            "--failure-kind",
            "runner",
            "--failure-code",
            "acceptance_phase_failed",
            "--diagnostic",
            diagnostic,
        ])
        .args(["--failure-receipt"])
        .arg(failure_receipt)
        .args(["--attempt", "1"])
        .output()
        .unwrap()
}

#[test]
#[ignore]
fn fixture_ordinary_runner_exit() {
    if std::env::var_os("COCKPIT_PHASE_PROGRESS_EXIT_FIXTURE").as_deref()
        == Some(std::ffi::OsStr::new("7"))
    {
        std::process::exit(7);
    }
}

#[test]
fn phase_progress_recovers_runner_failure_and_records_reused_phase() {
    let root = tempfile::tempdir().unwrap();
    let identity = root.path().join("identity.json");
    fs::write(&identity, serde_json::to_vec(&base_identity()).unwrap()).unwrap();
    let receipts = root.path().join("phase-receipts.json");
    let plan = root.path().join("phase-plan.json");
    let steps = root.path().join("steps.jsonl");
    fs::write(&steps, b"").unwrap();
    let evidence = root.path().join("prepare-evidence.json");
    fs::write(&evidence, br#"{"state":"prepared"}"#).unwrap();

    let refreshed = refresh(&identity, &receipts, &plan);
    assert_eq!(refreshed.status.code(), Some(0), "{refreshed:?}");
    assert!(refreshed.stdout.is_empty(), "{refreshed:?}");
    assert_eq!(action(&plan).stdout, b"run\n");

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "fixture_ordinary_runner_exit", "--ignored"])
        .env("COCKPIT_PHASE_PROGRESS_EXIT_FIXTURE", "7")
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(7));
    let unbound = root.path().join("phase-failure.json");
    let failure = record_failure(
        &identity,
        &receipts,
        &plan,
        &format!(
            "ordinary child exited with status {}",
            child.code().unwrap()
        ),
        &unbound,
    );
    assert_eq!(failure.status.code(), Some(0), "{failure:?}");
    assert!(failure.stdout.is_empty(), "{failure:?}");
    assert!(!unbound.exists());
    let receipt: Value = serde_json::from_slice(&fs::read(&receipts).unwrap()).unwrap();
    assert_eq!(receipt["results"][0]["status"], "failed");
    assert_eq!(receipt["results"][0]["failure"]["kind"], "runner");
    assert_eq!(
        receipt["results"][0]["failure"]["diagnostic"],
        "ordinary child exited with status 7"
    );
    let refreshed = refresh(&identity, &receipts, &plan);
    assert_eq!(refreshed.status.code(), Some(0), "{refreshed:?}");
    assert_eq!(action(&plan).stdout, b"retry:retry_current_phase\n");

    let recorded = record_success(&identity, &receipts, &plan, &evidence, &steps, "2");
    assert_eq!(recorded.status.code(), Some(0), "{recorded:?}");
    assert_eq!(recorded.stdout, b"recorded\n");
    let receipt: Value = serde_json::from_slice(&fs::read(&receipts).unwrap()).unwrap();
    assert_eq!(receipt["results"][0]["status"], "succeeded");
    assert_eq!(receipt["results"][0]["attempt"], 2);
    assert_eq!(receipt["history"][0]["status"], "failed");
    assert_eq!(receipt["history"][0]["failure"]["kind"], "runner");
    assert_eq!(action(&plan).stdout, b"reuse\n");

    let reused = record_success(&identity, &receipts, &plan, &evidence, &steps, "2");
    assert_eq!(reused.status.code(), Some(0), "{reused:?}");
    assert_eq!(reused.stdout, b"reused\n");
    let step: Value =
        serde_json::from_slice(fs::read_to_string(steps).unwrap().trim().as_bytes()).unwrap();
    assert_eq!(
        step,
        json!({
            "name": "phase-prepare",
            "state": "passed",
            "reason": "reused identity-bound phase receipt"
        })
    );

    let entry = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry.rs");
    let mut execution = entry
        .split_once("    fn execute(&self, state: &mut State)")
        .unwrap()
        .1
        .split_once("    fn scope_name")
        .unwrap()
        .0;
    for step in [
        "phase::source_verification_with(",
        "phase::phase_should_run(&phase::read_plan(&plan)?, acceptance)?",
        "predecessor::run(predecessor::Inputs",
        "upgrade::run(upgrade::Inputs",
        "record(",
        "install::validate_persisted_acceptance(",
    ] {
        execution = execution
            .split_once(step)
            .unwrap_or_else(|| panic!("native upgrade phase step missing or out of order: {step}"))
            .1;
    }
    assert!(entry.contains("phase::record_success_with(input,"));
    let progress = include_str!("../src/bin/cockpit-release/adopter_phase_progress.rs");
    let (_, source_verification) = progress
        .split_once("pub(crate) fn source_verification_with(")
        .unwrap();
    assert!(
        source_verification
            .split_once("refresh(RefreshInputs")
            .unwrap()
            .1
            .contains("phase: ReleasePhase::Prepare")
    );

    let finish = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry/finish.rs");
    let failure = finish
        .split_once("fn record_failure(")
        .unwrap()
        .1
        .split_once("#[cfg(test)]")
        .unwrap()
        .0;
    assert!(failure.contains("entry.inputs.output.join(\"phase-failure.json\")"));
    assert!(failure.contains("phase::record_failure_with_diagnostic(phase::RecordFailureInputs"));
    assert!(failure.contains("failure_receipt: output"));
    assert!(failure.contains("diagnostic: reason.into()"));
    assert!(!failure.contains("Command::new"));
}
