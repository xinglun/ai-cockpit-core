use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_intent_alignment_records_only_structurally_complete_claims() {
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
    let id = "WI-MCP-INTENT-ALIGNMENT";
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Preserve declared intent",
        "Do not publish a blocked alignment projection",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "missing".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    let contract_before = fs::read(&contract_path).unwrap();
    let original_summary = fs::read(&summary_path).unwrap();
    let before: Value = serde_json::from_slice(&original_summary).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP intent alignment"),
    };
    let record = |receipt: &Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{
                    "workItemId":id,"controls":{"intentAlignment":receipt}
                }
            }}),
            root,
            &runtime,
        )
    };
    for (claim, reason) in [
        (
            json!({"state":"verified"}),
            "intent_alignment_state_invalid",
        ),
        (
            json!({"state":"resolved","evidence":[" "]}),
            "intent_alignment_evidence_missing",
        ),
        (
            json!({"state":"unresolved"}),
            "intent_alignment_reason_missing",
        ),
    ] {
        let denial = record(&claim);
        assert_eq!(denial["result"]["isError"], true, "{denial}");
        assert!(denial.to_string().contains(reason), "{denial}");
        assert_eq!(fs::read(&summary_path).unwrap(), original_summary);
        assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
    }
    let contract: cockpit_protocol::Contract = serde_json::from_slice(&contract_before).unwrap();
    for claim in [
        json!({"state":"unknown"}),
        json!({"state":"unresolved","reason":"waiting for synthetic scope review"}),
        json!({"state":"resolved","evidence":["synthetic alignment evidence reference"]}),
    ] {
        let result = record(&claim);
        assert_eq!(result["result"]["isError"], false, "{result}");
        assert_eq!(
            result["result"]["structuredContent"]["intentAlignment"],
            claim
        );
        let summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        assert_eq!(summary["intentAlignment"], claim);
        assert_eq!(
            cockpit_repository::validate_intent_alignment_values(&contract, &summary).0,
            claim["state"].as_str().unwrap()
        );
        for field in [
            "state",
            "checkpointCount",
            "verification",
            "preflightState",
            "decisionEvidence",
        ] {
            assert_eq!(summary[field], before[field], "{field}");
        }
    }
    assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
}
