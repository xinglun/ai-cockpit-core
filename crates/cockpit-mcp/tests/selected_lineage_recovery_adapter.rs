#[path = "../../cockpit-repository/tests/support/unbound_verification_fixture.rs"]
mod unbound_verification_fixture;
use cockpit_repository as repository;
#[path = "../../cockpit-repository/tests/support/selected_lineage_fixture.rs"]
mod fixture;

use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::{Value, json};
use std::{fs, path::Path};

const ROOT: &str = "WI-MCP-LINEAGE-ROOT";
const MIDDLE: &str = "WI-MCP-LINEAGE-MIDDLE";
const LEAF: &str = "WI-MCP-LINEAGE-LEAF";

fn record(root: &Path, runtime: &RuntimeContext, arguments: Value) -> Value {
    cockpit_mcp::handle_request_for_repo(
        &json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "work_item_recover_selected_lineage",
                "arguments": arguments,
            }
        }),
        root,
        runtime,
    )
}

#[test]
fn selected_lineage_mcp_records_and_replays_only_the_exact_archive_binding() {
    let temporary = fixture::repository();
    let root = temporary.path();
    for id in [ROOT, MIDDLE, LEAF] {
        fixture::complete_resource_work_item(root, id);
    }

    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").to_owned(),
        runtime_digest: Digest::sha256_bytes(b"selected lineage synthetic MCP Runtime"),
        ..fixture::runtime()
    };
    let mut receipt = fixture::aggregate(root, ROOT, MIDDLE, LEAF);
    receipt["runtimeVersion"] = json!(runtime.runtime_version);
    receipt["runtimeDigest"] = json!(runtime.runtime_digest);
    let exact = json!({"workItemId": ROOT, "receipt": receipt});
    let path = root.join(format!(
        ".ai/decisions/{ROOT}.selected-successor-lineage-recovery.json"
    ));
    assert!(!path.exists());

    let duplicate = record(
        root,
        &runtime,
        json!({"workItemId": ROOT, "receipt": receipt, "input": receipt}),
    );
    assert_eq!(duplicate["result"]["isError"], true, "{duplicate}");
    assert!(duplicate.to_string().contains("exactly one"), "{duplicate}");
    assert!(!path.exists());

    let written = record(root, &runtime, exact.clone());
    assert_eq!(written["result"]["isError"], false, "{written}");
    assert_eq!(written["result"]["structuredContent"], receipt, "{written}");
    let original = fs::read(&path).expect("native selected lineage decision");
    assert_eq!(
        serde_json::from_slice::<Value>(&original).expect("valid persisted receipt"),
        receipt
    );

    let replay = record(root, &runtime, exact.clone());
    assert_eq!(replay["result"]["isError"], false, "{replay}");
    assert_eq!(replay["result"]["structuredContent"], receipt, "{replay}");
    assert_eq!(
        fs::read(&path).expect("exact replay leaves bytes"),
        original
    );

    let changed_node = root.join(format!(".ai/work-items/archive/{MIDDLE}.summary.json"));
    let mut changed = fs::read(&changed_node).expect("archived Summary");
    changed.push(b'\n');
    fs::write(&changed_node, &changed).expect("change the synthetic archive");
    let refused = record(root, &runtime, exact);
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(refused.to_string().contains("digest"), "{refused}");
    assert_eq!(
        fs::read(&path).expect("refusal preserves decision"),
        original
    );
    assert_eq!(
        fs::read(&changed_node).expect("refusal preserves archive"),
        changed
    );
}
