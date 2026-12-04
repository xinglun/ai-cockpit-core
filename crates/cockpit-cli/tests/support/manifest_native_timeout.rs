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

#[test]
fn portable_native_manifest_timeout_bounds_child_and_reports_failure() {
    let binary = std::env::current_exe().expect("current Rust fixture binary");
    let fixture = Fixture::new(json!([
        {
            "category": "fixture",
            "id": TIMED_GATE,
            "minimumProfile": "light",
            "impactInputs": ["**"],
            "command": [binary, "--exact", "manifest_native_timeout::write_after_delay", "--ignored"]
        },
        {
            "category": "fixture",
            "id": DEPENDENT_GATE,
            "minimumProfile": "light",
            "impactInputs": ["**"],
            "dependsOn": [TIMED_GATE],
            "command": [binary, "--exact", "manifest_native_timeout::write_dependent_marker", "--ignored"]
        }
    ]));
    let repo = fixture.path();

    let (output, timed_out) = run_with_timeout(repo, "timed-out", "1.5");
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
    assert_eq!(timed_out["gates"][0]["failureCode"], "gate_timeout");
    assert_eq!(timed_out["gates"][0]["state"], "failed");
    assert_eq!(timed_out["gates"][1]["id"], DEPENDENT_GATE);
    assert_eq!(timed_out["gates"][1]["state"], "blocked");
    assert_eq!(timed_out["gates"][1]["blockedBy"], json!([TIMED_GATE]));
    assert!(repo.join(STARTED).is_file());
    assert_bound_receipt(repo, "timed-out", &timed_out, "failed");

    thread::sleep(Duration::from_secs(3));
    assert!(!repo.join(COMPLETED).exists());
    assert!(!repo.join(DEPENDENT).exists());

    let (output, completed) = run_with_timeout(repo, "completed", "10");
    assert_eq!(output.status.code(), Some(0), "{output:?}\n{completed}");
    assert_eq!(completed["state"], "passed");
    assert_eq!(completed["executionOrder"], timed_out["executionOrder"]);
    assert_eq!(
        completed["launchedGateIds"],
        json!([TIMED_GATE, DEPENDENT_GATE])
    );
    assert_eq!(completed["reusedGateIds"], json!([]));
    assert_eq!(completed["gates"][0]["state"], "passed");
    assert_eq!(completed["gates"][1]["state"], "passed");
    assert_eq!(
        completed["route"]["receiptDigest"],
        timed_out["route"]["receiptDigest"]
    );
    assert_bound_receipt(repo, "completed", &completed, "passed");
    assert!(repo.join(COMPLETED).is_file());
    assert!(repo.join(DEPENDENT).is_file());
}
