use cockpit_core::Digest;
use cockpit_mcp::handle_request_for_repo;
use cockpit_protocol::{RuntimeContext, digest_json};
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, preflight_work_item, repository_id,
    start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const OLD: &str = "WI-MCP-SUCCESSOR-ORIGINAL";
const NEXT: &str = "WI-MCP-SUCCESSOR-NEXT";
const COMPETING: &str = "WI-MCP-SUCCESSOR-COMPETING";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Synthetic fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .expect("run fixture Git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn recover(root: &Path, runtime: &RuntimeContext, receipt: Value) -> Value {
    handle_request_for_repo(
        &json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "work_item_recover",
                "arguments": {"workItemId": OLD, "receipt": receipt},
            }
        }),
        root,
        runtime,
    )
}

#[test]
fn mcp_successor_recovery_links_same_request_and_rejects_a_competing_item() {
    let tempfile = tempfile::tempdir().unwrap();
    let root = tempfile.path();
    git(root, &["init", "-q"]);
    git(root, &["commit", "--allow-empty", "-qm", "fixture"]);
    attach(root).unwrap();
    start_work_item_with_options(
        root,
        OLD,
        "recover a blocked item",
        "record an explicit successor decision",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["predecessor remains immutable".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{OLD}.contract.json"));
    let summary = active.join(format!("{OLD}.summary.json"));
    preflight_work_item(root, &contract).unwrap();
    checkpoint_work_item(root, OLD).unwrap();
    let outcome_relative = format!(".ai/work-items/active/{OLD}.outcome.json");
    let outcome = json!({"state": "blocked", "workItemId": OLD});
    fs::write(
        root.join(&outcome_relative),
        serde_json::to_vec(&outcome).unwrap(),
    )
    .unwrap();
    let events = active.join(format!("{OLD}.events.jsonl"));
    let event = json!({
        "schemaVersion": 1, "eventId": "blocked-fixture",
        "repositoryId": repository_id(root), "workItemId": OLD,
        "eventType": "blocked", "timestamp": "2026-08-23T00:00:00Z",
        "detail": "blocked for fixture recovery"
    });
    fs::write(&events, format!("{event}\n")).unwrap();
    let contract_bytes = fs::read(&contract).unwrap();
    let summary_bytes = fs::read(&summary).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"isolated successor MCP Runtime"),
    };
    let request = json!({
        "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "successor",
        "workItemId": OLD, "repositoryId": repository_id(root), "predecessorWorkItemId": OLD,
        "predecessorContractDigest": digest_json(&serde_json::from_slice::<Value>(&contract_bytes).unwrap()).unwrap(),
        "predecessorSummaryDigest": digest_json(&serde_json::from_slice::<Value>(&summary_bytes).unwrap()).unwrap(),
        "predecessorOutcomeDigest": digest_json(&outcome).unwrap(),
        "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(&events).unwrap()),
        "successorWorkItemId": NEXT, "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime.runtime_digest,
        "actor": "human:fixture", "authoritySource": "repository-local", "reason": "exact fixture successor",
        "evidenceRefs": [outcome_relative], "policyRefs": [], "decidedAt": "2026-08-23T00:00:00Z",
        "resumeCondition": "fresh verification evidence for the successor"
    });
    let receipt = root.join(format!(".ai/decisions/{OLD}.recovery.json"));
    let next_contract = active.join(format!("{NEXT}.contract.json"));
    let next_summary = active.join(format!("{NEXT}.summary.json"));
    assert!(!receipt.exists() && !next_contract.exists() && !next_summary.exists());
    let mut wrong = request.clone();
    wrong["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"foreign predecessor Summary"));
    let refused = recover(root, &runtime, wrong);
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(!receipt.exists() && !next_contract.exists() && !next_summary.exists());

    let recorded = recover(root, &runtime, request.clone());
    assert_eq!(recorded["result"]["isError"], false, "{recorded}");
    assert_eq!(
        recorded["result"]["structuredContent"]["decision"],
        "successor"
    );
    let originals = [&receipt, &next_contract, &next_summary].map(|path| fs::read(path).unwrap());
    for member in [&originals[1], &originals[2]] {
        let member: Value = serde_json::from_slice(member).unwrap();
        assert_eq!(member["predecessorWorkItemId"], OLD);
        assert_eq!(member["workItemId"], NEXT);
        assert_eq!(
            member["recoveryDecisionPath"],
            format!(".ai/decisions/{OLD}.recovery.json")
        );
    }

    let replay = recover(root, &runtime, request.clone());
    assert_eq!(replay["result"]["isError"], false, "{replay}");
    assert_eq!(
        replay["result"]["structuredContent"],
        recorded["result"]["structuredContent"]
    );
    let mut competing = request;
    competing["successorWorkItemId"] = json!(COMPETING);
    let refused = recover(root, &runtime, competing);
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("competing_successor"),
        "{refused}"
    );
    assert!(!active.join(format!("{COMPETING}.contract.json")).exists());
    assert!(!active.join(format!("{COMPETING}.summary.json")).exists());
    assert_eq!(
        [&receipt, &next_contract, &next_summary].map(|path| fs::read(path).unwrap()),
        originals
    );
    assert_eq!(fs::read(contract).unwrap(), contract_bytes);
    assert_eq!(fs::read(summary).unwrap(), summary_bytes);
}
