use serde_json::{Value, json};
use std::process::Command;

fn reduce(reasons: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args(["reduce-close-state", "--"])
        .args(reasons)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn close_state_retains_order_and_repeated_failures() {
    let reasons = [
        "missing_install_receipt",
        "upgrade_receipt_invalid",
        "missing_install_receipt",
    ];
    assert_eq!(
        reduce(&reasons),
        json!({"state":"failed","failureRoots":reasons})
    );
    assert_eq!(reduce(&[]), json!({"state":"passed","failureRoots":[]}));
}

#[test]
fn reused_acceptance_failure_blocks_close_even_with_successful_jobs() {
    let mut receipt = reduce(&["reused_acceptance_run_invalid"]);
    receipt["requiredReceipts"] = json!({
        "publishHandoff":{"jobState":"success"},
        "versionConsistency":{"jobState":"success"},
        "publicInstall":{"jobState":"success"},
        "publicUpgrade":{"jobState":"success"}
    });
    assert_eq!(receipt["state"], "failed");
    assert_ne!(receipt["state"], "passed");
    assert_eq!(
        receipt["failureRoots"],
        json!(["reused_acceptance_run_invalid"])
    );
    assert!(
        receipt["requiredReceipts"]
            .as_object()
            .unwrap()
            .values()
            .all(|entry| entry["jobState"] == "success")
    );
}
