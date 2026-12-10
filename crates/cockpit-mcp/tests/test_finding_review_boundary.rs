use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
}

#[test]
fn mcp_test_finding_review_records_only_current_manual_disposition() {
    let directory = tempfile::tempdir().expect("isolated repository");
    let retained = directory.path().canonicalize().unwrap();
    let root = retained.as_path();
    git(root, &["init", "-q"]);
    git(
        root,
        &["config", "--local", "user.name", "Synthetic Fixture"],
    );
    git(
        root,
        &["config", "--local", "user.email", "fixture@example.invalid"],
    );
    let test = root.join("tests/check.rs");
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        &test,
        "#[test]\nfn checks() {\n assert!(true);\n assert_eq!(1, 1);\n}\n",
    )
    .unwrap();
    git(root, &["add", "tests"]);
    git(root, &["commit", "-qm", "baseline"]);
    cockpit_repository::attach(root).unwrap();

    let id = "WI-MCP-FINDING";
    cockpit_repository::start_work_item(
        root,
        id,
        "Review one assertion retirement",
        "Preserve test verification facts",
        &["tests/**".into()],
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    cockpit_repository::preflight_work_item(root, &contract_path).unwrap();
    cockpit_repository::checkpoint_work_item(root, id).unwrap();
    let contract_before = fs::read(&contract_path).unwrap();
    let prior_summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();

    fs::write(&test, "#[test]\nfn checks() {\n assert!(true);\n}\n").unwrap();
    git(root, &["add", "tests"]);
    git(root, &["commit", "-qm", "declared synthetic retirement"]);
    let plan = cockpit_repository::plan_work_item_test_finding_review(root, id).unwrap();
    assert_eq!(plan.findings.len(), 1);
    assert!(plan.ineligible_paths.is_empty());
    let finding = &plan.findings[0];
    let decision = json!({
        "plan":plan, "decision":"accept_declared_coverage_retirement",
        "assurance":"self_declared", "authorizedBy":"fixture-owner",
        "authoritySource":"synthetic test fixture", "recordedBy":"agent:fixture",
        "recordedAt":"2020-01-01T00:00:00Z",
        "dispositions":[{
            "finding":finding, "retiredCoverage":"second synthetic assertion",
            "retainedChecks":["remaining assertion"], "reason":"isolated fixture"
        }]
    });
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"test-finding MCP fixture"),
    };
    let call = |decision: &Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":98,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{"workItemId":id,"controls":{"testFindingReview":decision}}
            }}),
            root,
            &runtime,
        )
    };
    let result = call(&decision);
    assert_eq!(result["result"]["isError"], false, "{result}");
    let receipt = &result["result"]["structuredContent"];
    assert_eq!(receipt["kind"], "test_finding_manual_disposition");
    assert_eq!(receipt["rawFinding"], "test_weakening");
    assert_eq!(receipt["assurance"], "self_declared");
    assert!(receipt["verificationResult"].is_null());
    let receipt_path = root.join(receipt["receiptPath"].as_str().expect("persisted receipt"));
    let receipt_bytes = fs::read(&receipt_path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&receipt_bytes).unwrap(),
        decision
    );
    assert_eq!(
        receipt["receiptDigest"],
        json!(Digest::sha256_bytes(&receipt_bytes))
    );
    let summary_bytes = fs::read(&summary_path).unwrap();
    let mut summary: Value = serde_json::from_slice(&summary_bytes).unwrap();
    let pointer = summary
        .as_object_mut()
        .unwrap()
        .remove("testFindingReviewReceipt")
        .unwrap();
    assert_eq!(pointer["digest"], receipt["receiptDigest"]);
    assert!(pointer["verificationResult"].is_null());
    assert_eq!(
        summary, prior_summary,
        "only the review reference is changed"
    );
    assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
    assert_eq!(
        call(&decision),
        result,
        "exact replay returns the same receipt"
    );

    fs::write(&test, "#[test]\nfn checks() {\n assert!(false);\n}\n").unwrap();
    git(root, &["add", "tests"]);
    git(root, &["commit", "-qm", "different candidate"]);
    let rejected = call(&decision);
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
    assert!(
        rejected
            .to_string()
            .contains("test finding binding mismatch"),
        "{rejected}"
    );
    assert_eq!(fs::read(&summary_path).unwrap(), summary_bytes);
    assert_eq!(fs::read(&receipt_path).unwrap(), receipt_bytes);
    assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
}
