use cockpit_core::Digest;
use cockpit_mcp::handle_request_for_repo;
use cockpit_protocol::{RuntimeContext, digest_json};
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, preflight_work_item, repository_id,
    start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const OLD: &str = "WI-MCP-SUPERSEDE-ORIGINAL";
const NEXT: &str = "WI-MCP-SUPERSEDE-NEXT";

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
fn mcp_supersede_requires_reciprocal_existing_binding_and_appends_once() {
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
        runtime_digest: Digest::sha256_bytes(b"isolated supersede MCP Runtime"),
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
    let mut supersede = request.clone();
    supersede["decision"] = json!("supersede");
    supersede["decidedAt"] = json!("2026-08-23T00:01:00Z");
    supersede["reason"] = json!("replace the predecessor only after strict binding");
    let refused = |receipt: &Value, reason: &str| {
        let result = recover(root, &runtime, receipt.clone());
        assert_eq!(result["result"]["isError"], true, "{result}");
        assert!(result.to_string().contains(reason), "{result}");
    };
    let decisions = root.join(".ai/decisions");
    let recorded_files = || {
        let directory = match fs::read_dir(&decisions) {
            Ok(directory) => directory,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => panic!("read recovery decisions: {error}"),
        };
        let mut entries = directory
            .map(|entry| entry.unwrap().path())
            .filter(|entry| {
                entry
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("{OLD}.recovery"))
            })
            .map(|entry| (entry.clone(), fs::read(entry).unwrap()))
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries
    };

    refused(&supersede, "successor_binding_missing");
    assert!(recorded_files().is_empty());
    assert!(!next_contract.exists() && !next_summary.exists());
    let successor = recover(root, &runtime, request);
    assert_eq!(successor["result"]["isError"], false, "{successor}");

    let before = recorded_files();
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].0, receipt);
    let successor_summary_bytes = fs::read(&next_summary).unwrap();
    let mut invalid: Value = serde_json::from_slice(&successor_summary_bytes).unwrap();
    invalid["predecessorContractDigest"] = json!(Digest::sha256_bytes(b"foreign predecessor"));
    fs::write(&next_summary, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let invalid_bytes = fs::read(&next_summary).unwrap();
    refused(
        &supersede,
        "reciprocal successor Contract and summary binding",
    );
    assert_eq!(recorded_files(), before);
    assert_eq!(fs::read(&next_summary).unwrap(), invalid_bytes);
    fs::write(&next_summary, &successor_summary_bytes).unwrap();

    let mut forged = supersede.clone();
    forged["successorBindingMode"] = json!("legacy_terminal_evidence");
    refused(&forged, "successor_binding_mode_invalid");
    assert_eq!(recorded_files(), before);
    let unchanged = [
        contract,
        summary,
        root.join(outcome_relative),
        events,
        next_contract,
        next_summary,
    ];
    let originals = unchanged.each_ref().map(|path| fs::read(path).unwrap());
    let accepted = recover(root, &runtime, supersede.clone());
    assert_eq!(accepted["result"]["isError"], false, "{accepted}");
    let response = &accepted["result"]["structuredContent"];
    assert_eq!(response["decision"], "supersede");
    assert_eq!(response["successorWorkItemId"], NEXT);
    let digest = digest_json(response).unwrap().to_string();
    let exact_path = decisions.join(format!(
        "{OLD}.recovery.{}.json",
        digest.trim_start_matches("sha256:")
    ));
    let append = recorded_files();
    assert_eq!(append.len(), 2);
    assert!(append.contains(&before[0]));
    let recorded: Value = serde_json::from_slice(&fs::read(exact_path).unwrap()).unwrap();
    assert_eq!(&recorded, response);
    assert_eq!(recover(root, &runtime, supersede), accepted);
    assert_eq!(recorded_files(), append);
    assert_eq!(
        unchanged.each_ref().map(|path| fs::read(path).unwrap()),
        originals
    );
    assert!(
        !root
            .join(format!(".ai/work-items/archive/{OLD}.archive.json"))
            .exists()
    );
}
