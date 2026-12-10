use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const WI: &str = "WI-MCP-MIXED-CONTROLS";

fn mixed_governance_fixture() -> (tempfile::TempDir, RuntimeContext, Value, Value) {
    let fixture = tempfile::tempdir().expect("isolated repository");
    let root = fixture.path();
    for git_args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
            "--allow-empty",
        ],
    ] {
        let output = Command::new("git")
            .args(git_args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    cockpit_repository::attach(root).unwrap();
    cockpit_repository::start_work_item_with_options(
        root,
        WI,
        "Plan a bounded approval and acceptance mapping",
        "Validate the entire controls request before publishing",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            acceptance_criteria: vec!["S01: synthetic acceptance criterion".into()],
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP mixed-governance fixture"),
    };
    let contract_ref = format!(".ai/work-items/active/{WI}.contract.json");
    let preflight = mcp_call(
        root,
        &runtime,
        "preflight",
        json!({"contract":contract_ref}),
    );
    assert_eq!(preflight["result"]["isError"], false, "{preflight}");
    let summary: Value = serde_json::from_slice(&fs::read(summary_path(root)).unwrap()).unwrap();
    let contract: Value =
        serde_json::from_slice(&fs::read(root.join(&contract_ref)).unwrap()).unwrap();
    let review = json!({
        "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
        "workItemId":WI, "repositoryId":cockpit_repository::repository_id(root),
        "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
        "preflightDecisionDigest":summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":"2026-10-27T00:00:00Z", "recordedBy":"human:synthetic-mcp-fixture",
        "reason":"test fixture review of this exact recorded preflight"
    });
    let mapping = json!({
        "acceptanceId":"S01", "evidence":[{
            "type":"plan","path":contract_ref,"locator":"/acceptanceCriteria/0",
            "verification":"unverified"
        }]
    });
    (fixture, runtime, review, mapping)
}

fn mcp_call(root: &Path, runtime: &RuntimeContext, tool: &str, arguments: Value) -> Value {
    cockpit_mcp::handle_request_for_repo(
        &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
            "name":tool,"arguments":arguments
        }}),
        root,
        runtime,
    )
}

fn record_mixed(root: &Path, runtime: &RuntimeContext, review: &Value, mapping: &Value) -> Value {
    mcp_call(
        root,
        runtime,
        "work_item_controls",
        json!({"workItemId":WI,"controls":{
            "decisionEvidence":review, "acceptanceEvidence":[mapping]
        }}),
    )
}

fn summary_path(root: &Path) -> PathBuf {
    root.join(format!(".ai/work-items/active/{WI}.summary.json"))
}

fn decision_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fs::read_dir(root.join(".ai/decisions"))
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (path.clone(), fs::read(path).unwrap())
        })
        .collect()
}

#[test]
fn mcp_mixed_control_validation_precedes_summary_and_receipt_publication() {
    let (fixture, runtime, review, mapping) = mixed_governance_fixture();
    let root = fixture.path();
    let path = summary_path(root);
    let summary_before = fs::read(&path).unwrap();
    let decisions_before = decision_files(root);
    let canonical = root.join(format!(".ai/decisions/{WI}.preflight-review.json"));
    assert!(!canonical.exists(), "fresh fixture must not have a review");
    let mut bad_mapping = mapping.clone();
    bad_mapping["acceptanceId"] = json!("S02");
    let mut stale_review = review.clone();
    stale_review["contractDigest"] = json!(Digest::sha256_bytes(b"older synthetic Contract"));
    for (review, mapping, error) in [
        (&review, &bad_mapping, "acceptance_id_unknown"),
        (&stale_review, &mapping, "Contract digest mismatch"),
    ] {
        let response = record_mixed(root, &runtime, review, mapping);
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(response.to_string().contains(error), "{response}");
        assert_eq!(fs::read(&path).unwrap(), summary_before);
        assert_eq!(decision_files(root), decisions_before);
    }

    let response = record_mixed(root, &runtime, &review, &mapping);
    assert_eq!(response["result"]["isError"], false, "{response}");
    let summary: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let receipt: Value = serde_json::from_slice(&fs::read(canonical).unwrap()).unwrap();
    assert_eq!(receipt, review);
    assert_eq!(summary["decisionEvidence"], receipt);
    assert_eq!(summary["acceptanceEvidence"], json!([mapping]));
    assert_eq!(
        response["result"]["structuredContent"]["decisionEvidence"],
        receipt
    );
    assert_eq!(
        response["result"]["structuredContent"]["acceptanceEvidence"],
        json!([mapping])
    );
}
