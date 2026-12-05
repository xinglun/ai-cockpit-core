use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::json;

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"usage discovery runtime"),
    }
}

#[test]
fn initialize_and_tool_list_expose_native_usage_record_without_hidden_helper() {
    let initialized = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        &runtime(),
    );
    assert_eq!(initialized["result"]["serverInfo"]["name"], "ai-cockpit");
    let listed = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        &runtime(),
    );
    let tools = listed["result"]["tools"].as_array().expect("tools");
    assert_eq!(tools.len(), 46);
    let names = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names.len(), 46);
    assert!(names.contains("gitlab_merge_observe"));
    assert!(!names.contains("evidence_bundle_accept"));
    assert_eq!(
        tools
            .iter()
            .filter(|tool| tool["name"] == "evidence_bundle_plan")
            .count(),
        1
    );
    for (name, required) in [
        ("work_item_activation_recovery_plan", json!(["workItemId"])),
        (
            "work_item_activation_recovery_record",
            json!(["workItemId", "decision"]),
        ),
    ] {
        let matches: Vec<_> = tools.iter().filter(|tool| tool["name"] == name).collect();
        assert_eq!(matches.len(), 1, "exact recovery tool {name}");
        let schema = &matches[0]["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], required);
        if name.ends_with("_record") {
            let decision = &schema["properties"]["decision"];
            assert_eq!(decision["additionalProperties"], false);
            assert_eq!(
                decision["required"],
                json!([
                    "schemaVersion",
                    "decisionId",
                    "response",
                    "humanActor",
                    "recorderActor",
                    "assurance",
                    "authoritySourcePath",
                    "authoritySourceDigest",
                    "respondedAt",
                    "reason"
                ])
            );
            let request_digest = &decision["properties"]["requestDigest"];
            assert_eq!(request_digest["type"], "string");
            assert_eq!(request_digest["pattern"], "^sha256:[0-9a-f]{64}$");
            assert!(
                request_digest["description"]
                    .as_str()
                    .expect("request digest handling")
                    .contains("supplied SHA-256-bound human response source")
            );
            assert_eq!(
                decision["properties"]["response"]["const"],
                "accept_present_baseline"
            );
            assert_eq!(
                decision["properties"]["decisionId"]["const"],
                "activation-present-baseline-review"
            );
            assert_eq!(decision["properties"]["humanActor"]["minLength"], 7);
            assert_eq!(
                decision["properties"]["humanActor"]["pattern"],
                "^human:\\S"
            );
        }
    }
    let usage = tools
        .iter()
        .find(|tool| tool["name"] == "work_item_usage_record")
        .expect("native usage record tool");
    let schema = &usage["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["request"]));
    assert_eq!(
        schema["properties"]["request"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["properties"]["request"]["description"],
        cockpit_protocol::WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION
    );
    assert_eq!(
        schema["properties"]["request"]["properties"]["sourceKind"]["enum"],
        json!(["provider-reported", "host-reported", "agent-declared"])
    );
    assert_eq!(
        schema["properties"]["request"]["properties"]["inputTokens"]["type"],
        json!(["integer", "null"])
    );
    assert!(
        !tools
            .iter()
            .any(|tool| tool["name"] == "__composition-supervisor")
    );
}

#[test]
fn usage_record_requires_explicit_repository_binding() {
    let response = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"work_item_usage_record","arguments":{"request":{}}
        }}),
        &runtime(),
    );
    assert_eq!(response["error"]["code"], -32001);
}

#[test]
fn usage_import_schema_advertises_source_bytes_without_counter_overrides() {
    let listed = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":77,"method":"tools/list","params":{}}),
        &runtime(),
    );
    let matches: Vec<_> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter(|tool| tool["name"] == "work_item_usage_import")
        .collect();
    assert_eq!(matches.len(), 1);
    let request = &matches[0]["inputSchema"]["properties"]["request"];
    assert_eq!(request["additionalProperties"], false);
    assert_eq!(
        request["properties"]["sourceFormat"]["enum"],
        json!(["openai-response-json-v1"])
    );
    for field in [
        "inputTokens",
        "outputTokens",
        "reportedModel",
        "sourceObservedAt",
        "tokenAssurance",
    ] {
        assert!(request["properties"].get(field).is_none(), "{field}");
    }
}

#[test]
fn usage_capability_description_matches_cli_and_mcp_facts() {
    let response = cockpit_mcp::handle_request_for_repo(
        &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"capability_show","arguments":{"surface":"work-item-usage-record"}
        }}),
        std::path::Path::new("."),
        &runtime(),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    assert_eq!(
        response["result"]["structuredContent"],
        serde_json::to_value(cockpit_protocol::work_item_usage_record_interface_description())
            .expect("canonical description")
    );
}
