use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_standard_overlay_never_partially_writes_summary() {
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
    let id = "WI-MCP-STANDARD-CONTROLS";
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Record a bounded standard overlay",
        "Apply all projections or none if validation fails",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "missing".into(),
            acceptance_criteria: vec!["S01: synthetic criterion".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let contract_ref = format!(".ai/work-items/active/{id}.contract.json");
    let contract_path = root.join(&contract_ref);
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract_before = fs::read(&contract_path).unwrap();
    let summary_before: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    let decisions = || {
        fs::read_dir(root.join(".ai/decisions"))
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (
                    path.file_name().unwrap().to_os_string(),
                    fs::read(&path).unwrap(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let decisions_before = decisions();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic MCP standard multi-field overlay"),
    };
    let mapping = |locator| {
        json!({
            "acceptanceId":"S01",
            "evidence":[{
                "type":"plan","path":contract_ref,"locator":locator,
                "verification":"unverified"
            }]
        })
    };
    let call = |controls: Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":100,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{"workItemId":id,"controls":controls}
            }}),
            root,
            &runtime,
        )
    };
    let accepted_mapping = json!([mapping("/acceptanceCriteria/0")]);
    let accepted_alignment = json!({"state":"resolved","evidence":["synthetic intent reference"]});
    let accepted = call(json!({
        "acceptanceEvidence":accepted_mapping,"intentAlignment":accepted_alignment
    }));
    assert_eq!(accepted["result"]["isError"], false, "{accepted}");
    let overlay_bytes = fs::read(&summary_path).unwrap();
    let overlay: Value = serde_json::from_slice(&overlay_bytes).unwrap();
    assert_eq!(accepted["result"]["structuredContent"], overlay);
    let mut expected = summary_before;
    expected["updatedAt"] = overlay["updatedAt"].clone();
    expected["acceptanceEvidence"] = accepted_mapping;
    expected["intentAlignment"] = accepted_alignment;
    assert_eq!(
        overlay, expected,
        "only the two supplied projections and timestamp changed"
    );

    let alternative = mapping("/acceptanceCriteria");
    for (request, reason) in [
        (
            json!({
                "acceptanceEvidence":[alternative],
                "intentAlignment":{"state":"resolved","evidence":[]}
            }),
            "intent_alignment_evidence_missing",
        ),
        (
            json!({
                "acceptanceEvidence":[alternative],
                "unsupportedProjection":{"value":true}
            }),
            "unsupported governance projection field",
        ),
    ] {
        let denied = call(request);
        assert_eq!(denied["result"]["isError"], true, "{denied}");
        assert!(denied.to_string().contains(reason), "{denied}");
        assert_eq!(fs::read(&summary_path).unwrap(), overlay_bytes);
        assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
        assert_eq!(decisions(), decisions_before);
    }

    let empty = call(json!({}));
    assert_eq!(empty["result"]["isError"], false, "{empty}");
    let final_summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    let mut same_except_timestamp = overlay;
    same_except_timestamp["updatedAt"] = final_summary["updatedAt"].clone();
    assert_eq!(final_summary, same_except_timestamp);
    assert_eq!(fs::read(&contract_path).unwrap(), contract_before);
    assert_eq!(decisions(), decisions_before);
}
