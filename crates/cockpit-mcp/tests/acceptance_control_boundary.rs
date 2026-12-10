use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_acceptance_control_records_unverified_mapping_only_for_declared_criterion() {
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
    let id = "WI-MCP-ACCEPTANCE-MAPPING";
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Plan one acceptance criterion",
        "Keep evidence unverified before execution",
        &["src/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            acceptance_criteria: vec!["S01: synthetic criterion".into()],
            authority: "missing".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract_ref = format!(".ai/work-items/active/{id}.contract.json");
    let summary_path = active.join(format!("{id}.summary.json"));
    let before_bytes = fs::read(&summary_path).unwrap();
    let before: Value = serde_json::from_slice(&before_bytes).unwrap();
    let contract_bytes = fs::read(root.join(&contract_ref)).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP acceptance mapping"),
    };
    let mapping = |acceptance_id| {
        json!({
            "acceptanceId":acceptance_id, "evidence":[{
                "type":"plan","path":contract_ref,"locator":"/acceptanceCriteria/0",
                "verification":"unverified"
            }]
        })
    };
    let call = |items: Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{"workItemId":id,"controls":{"acceptanceEvidence":items}}
            }}),
            root,
            &runtime,
        )
    };
    let valid = mapping("S01");
    for (items, expected) in [
        (json!([mapping("S02")]), "acceptance_id_unknown"),
        (json!([valid, valid]), "acceptance_evidence_duplicate"),
    ] {
        let denied = call(items);
        assert_eq!(denied["result"]["isError"], true, "{denied}");
        assert!(denied.to_string().contains(expected), "{denied}");
        assert_eq!(fs::read(&summary_path).unwrap(), before_bytes);
    }
    let accepted = call(json!([valid]));
    assert_eq!(accepted["result"]["isError"], false, "{accepted}");
    let written: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(written["acceptanceEvidence"], json!([valid]));
    assert_eq!(
        accepted["result"]["structuredContent"]["acceptanceEvidence"],
        written["acceptanceEvidence"]
    );
    for key in [
        "state",
        "checkpointCount",
        "verification",
        "preflightState",
        "decisionEvidence",
    ] {
        assert_eq!(written[key], before[key], "{key}");
    }
    assert_eq!(fs::read(root.join(contract_ref)).unwrap(), contract_bytes);
}
