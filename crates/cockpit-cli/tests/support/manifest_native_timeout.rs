#[cfg(windows)]
#[path = "gate_cleanup_assertions.rs"]
mod gate_cleanup_assertions;
use serde_json::{Value, json};
use std::{fs, path::Path, thread, time::Duration};

use super::manifest_native_retry::{Fixture, run_with_timeout};

const TIMED_GATE: &str = "fixture_a_timeout";
const DEPENDENT_GATE: &str = "fixture_b_after_timeout";
const STARTED: &str = "target/timeout-child-started";
const COMPLETED: &str = "target/timeout-child-completed";
const DEPENDENT: &str = "target/timeout-dependent-started";

#[test]
#[ignore = "subprocess fixture"]
fn write_after_delay() {
    fs::write(STARTED, []).expect("record fixture start");
    thread::sleep(Duration::from_secs(3));
    fs::write(COMPLETED, []).expect("record fixture completion");
}

#[test]
#[ignore = "subprocess fixture"]
fn write_dependent_marker() {
    fs::write(DEPENDENT, []).expect("record fixture dependent start");
}

fn assert_bound_receipt(repo: &Path, label: &str, report: &Value, state: &str) {
    let receipt = repo.join(format!(
        "target/{label}/repository-gate-receipts/{TIMED_GATE}.json"
    ));
    let receipt: Value = serde_json::from_slice(&fs::read(receipt).expect("gate receipt"))
        .expect("valid gate receipt");
    assert_eq!(receipt["gateId"], TIMED_GATE);
    assert_eq!(receipt["state"], state);
    assert_eq!(receipt["exitCode"], report["gates"][0]["exitCode"]);
    assert_eq!(
        receipt["route"]["receiptDigest"],
        report["route"]["receiptDigest"]
    );
}

fn timeout_fixture() -> Fixture {
    let binary = std::env::current_exe().expect("current Rust fixture binary");
    Fixture::new(json!([
        {
            "category": "fixture",
            "id": TIMED_GATE,
                "impactInputs": ["**"],
            "command": [binary, "--exact", "manifest_native_timeout::write_after_delay", "--ignored"]
        },
        {
            "category": "fixture",
            "id": DEPENDENT_GATE,
                "impactInputs": ["**"],
            "dependsOn": [TIMED_GATE],
            "command": [binary, "--exact", "manifest_native_timeout::write_dependent_marker", "--ignored"]
        }
    ]))
}

#[test]
fn portable_native_manifest_timeout_bounds_child_and_reports_failure() {
    let fixture = timeout_fixture();
    let repo = fixture.path();

    let (output, timed_out) = run_with_timeout(repo, "timed-out", "1.5");
    eprintln!("timeout fixture report: {timed_out}");
    assert_eq!(output.status.code(), Some(1), "{output:?}\n{timed_out}");
    assert_eq!(timed_out["state"], "failed");
    assert_eq!(
        timed_out["executionOrder"],
        json!([TIMED_GATE, DEPENDENT_GATE])
    );
    assert_eq!(timed_out["launchedGateIds"], json!([TIMED_GATE]));
    assert_eq!(timed_out["reusedGateIds"], json!([]));
    assert_eq!(timed_out["gates"][0]["id"], TIMED_GATE);
    assert_eq!(timed_out["gates"][0]["timedOut"], true);
    #[cfg(windows)]
    gate_cleanup_assertions::assert_unconfirmed_windows_cleanup(&timed_out, "failed");
    #[cfg(not(windows))]
    assert_eq!(timed_out["gates"][0]["failureCode"], "gate_timeout");
    assert_eq!(timed_out["gates"][0]["state"], "failed");
    #[cfg(windows)]
    {
        assert_eq!(timed_out["gates"].as_array().unwrap().len(), 1);
        assert!(
            !repo
                .join(format!(
                    "target/timed-out/repository-gate-receipts/{DEPENDENT_GATE}.json"
                ))
                .exists()
        );
    }
    #[cfg(not(windows))]
    {
        assert_eq!(timed_out["gates"].as_array().unwrap().len(), 2);
        assert_eq!(timed_out["gates"][1]["id"], DEPENDENT_GATE);
        assert_eq!(timed_out["gates"][1]["state"], "blocked");
        assert_eq!(timed_out["gates"][1]["blockedBy"], json!([TIMED_GATE]));
    }
    assert!(repo.join(STARTED).is_file());
    assert_bound_receipt(repo, "timed-out", &timed_out, "failed");

    thread::sleep(Duration::from_secs(3));
    assert!(!repo.join(COMPLETED).exists());
    assert!(!repo.join(DEPENDENT).exists());

    #[cfg(windows)]
    let completed_fixture = timeout_fixture();
    #[cfg(windows)]
    let completed_repo = completed_fixture.path();
    #[cfg(windows)]
    assert_ne!(repo, completed_repo);
    #[cfg(windows)]
    let original_report = fs::read(repo.join("target/timed-out/gates.json")).unwrap();
    #[cfg(not(windows))]
    let completed_repo = repo;

    let (output, completed) = run_with_timeout(completed_repo, "completed", "10");
    eprintln!("completion fixture report: {completed}");
    assert_eq!(output.status.code(), Some(0), "{output:?}\n{completed}");
    assert_eq!(completed["state"], "passed");
    assert_eq!(completed["executionOrder"], timed_out["executionOrder"]);
    assert_eq!(
        completed["launchedGateIds"],
        json!([TIMED_GATE, DEPENDENT_GATE])
    );
    assert_eq!(completed["reusedGateIds"], json!([]));
    assert_eq!(completed["gates"].as_array().unwrap().len(), 2);
    assert_eq!(completed["gates"][0]["id"], TIMED_GATE);
    assert_eq!(completed["gates"][0]["state"], "passed");
    assert_eq!(completed["gates"][1]["id"], DEPENDENT_GATE);
    assert_eq!(completed["gates"][1]["state"], "passed");
    assert_eq!(
        completed["route"]["manifestDigest"],
        timed_out["route"]["manifestDigest"]
    );
    #[cfg(not(windows))]
    assert_eq!(
        completed["route"]["receiptDigest"],
        timed_out["route"]["receiptDigest"]
    );
    assert_bound_receipt(completed_repo, "completed", &completed, "passed");
    assert!(completed_repo.join(COMPLETED).is_file());
    assert!(completed_repo.join(DEPENDENT).is_file());
    #[cfg(windows)]
    {
        assert_eq!(
            fs::read(repo.join("target/timed-out/gates.json")).unwrap(),
            original_report
        );
        assert!(!repo.join(COMPLETED).exists());
        assert!(!repo.join(DEPENDENT).exists());
        assert!(!repo.join("target/completed").exists());
    }
}
