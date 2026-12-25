use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use cockpit_repository::FINAL_DIMENSIONS;
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_final_dimensions_only_publishes_current_repository_and_runtime_receipts() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for args in [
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
        let result = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    cockpit_repository::attach(root).unwrap();
    let id = "WI-FINAL-DIMENSIONS-MCP";
    cockpit_repository::start_work_item_with_options(
        root,
        id,
        "Synthetic final dimensions",
        "Record current-context observations",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "missing".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let contract_before = fs::read(&contract).unwrap();
    let summary_before = fs::read(&summary).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic current dimensions runtime"),
    };
    let dimensions = FINAL_DIMENSIONS
        .iter()
        .map(|name| {
            (
                (*name).into(),
                json!({"status":"conditional","evidence":[]}),
            )
        })
        .collect::<serde_json::Map<String, Value>>();
    let receipt = json!({
        "schemaVersion":1, "repositoryId":cockpit_repository::repository_id(&root.canonicalize().unwrap()),
        "workItemId":id, "contractDigest":Digest::sha256_bytes(&contract_before),
        "summaryDigest":Digest::sha256_bytes(&summary_before),
        "runtimeVersion":runtime.runtime_version, "runtimeDigest":runtime.runtime_digest,
        "decision":"CONDITIONAL_GO", "dimensions":dimensions,
    });
    let call = |value: &Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":{
                    "workItemId":id,"controls":{"finalDimensions":value}
                }
            }}),
            root,
            &runtime,
        )
    };
    let recorded = call(&receipt);
    assert_eq!(recorded["result"]["isError"], false, "{recorded}");
    let approved_before = fs::read(&summary).unwrap();
    let approved: Value = serde_json::from_slice(&approved_before).unwrap();
    assert_eq!(approved["finalDimensions"], receipt);

    let cases = [
        (
            "repositoryId",
            json!(Digest::sha256_bytes(b"foreign repository")),
            "final_dimensions_repository_mismatch",
        ),
        (
            "runtimeVersion",
            json!("0.0.0-synthetic-stale"),
            "final_runtime_version_mismatch",
        ),
        (
            "runtimeDigest",
            json!(Digest::sha256_bytes(b"other runtime")),
            "final_runtime_digest_mismatch",
        ),
        (
            "workItemId",
            json!("WI-OTHER"),
            "final_dimensions_work_item_mismatch",
        ),
        ("decision", json!("GO"), "go_prerequisite_missing"),
    ];
    let mut failed_to_reject = Vec::new();
    for (field, value, expected) in cases {
        let mut changed = receipt.clone();
        changed[field] = value;
        let reply = call(&changed);
        if reply["result"]["isError"] != true
            || !reply.to_string().contains(expected)
            || fs::read(&summary).unwrap() != approved_before
        {
            failed_to_reject.push((field, reply));
            let restored = call(&receipt);
            assert_eq!(restored["result"]["isError"], false, "{restored}");
        }
    }
    assert!(failed_to_reject.is_empty(), "{failed_to_reject:?}");
    let same_prefix_digest = |field: &str| {
        let mut text = receipt[field].as_str().unwrap().to_owned();
        let last = text.pop().unwrap();
        text.push(if last == '0' { '1' } else { '0' });
        assert!(Digest::is_valid(&text));
        text
    };
    let mut changed = receipt.clone();
    changed["repositoryId"] = json!(same_prefix_digest("repositoryId"));
    changed["workItemId"] = json!(format!("{id}-OTHER"));
    changed["runtimeVersion"] = json!(format!(
        "{}-other",
        receipt["runtimeVersion"].as_str().unwrap()
    ));
    changed["runtimeDigest"] = json!(same_prefix_digest("runtimeDigest"));
    let reply = call(&changed);
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    for code in [
        "final_dimensions_repository_mismatch",
        "final_dimensions_work_item_mismatch",
        "final_runtime_version_mismatch",
        "final_runtime_digest_mismatch",
    ] {
        assert!(reply.to_string().contains(code), "{reply}");
    }
    assert_eq!(fs::read(&summary).unwrap(), approved_before);
    assert_eq!(fs::read(&contract).unwrap(), contract_before);
    let removed = call(&Value::Null);
    assert_eq!(removed["result"]["isError"], false, "{removed}");
    let after: Value = serde_json::from_slice(&fs::read(&summary).unwrap()).unwrap();
    assert!(!after.as_object().unwrap().contains_key("finalDimensions"));
    assert_eq!(fs::read(&contract).unwrap(), contract_before);
}
