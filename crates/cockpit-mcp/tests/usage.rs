use cockpit_core::Digest;
use cockpit_interface::interface_description::work_item_usage_record_interface_description;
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
    let names = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        names.len(),
        tools.len(),
        "registered tool names must be unique"
    );
    assert!(names.contains("work_item_usage_import"));
    assert!(names.contains("work_item_usage_record"));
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
        json!([
            "provider-reported",
            "host-reported",
            "agent-declared",
            "agent-estimate"
        ])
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
        serde_json::to_value(work_item_usage_record_interface_description())
            .expect("canonical description")
    );
}

#[test]
fn mcp_usage_record_and_import_are_durable_supplemental_evidence() {
    use serde_json::Value;
    use std::{fs, process::Command};

    let directory = tempfile::tempdir().expect("isolated usage repository");
    let root = directory.path();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("fixture Git");
        assert!(output.status.success(), "{:?}: {:?}", args, output);
    };
    git(&["init", "-q"]);
    git(&["config", "--local", "user.name", "Usage Fixture"]);
    git(&["config", "--local", "user.email", "usage@example.invalid"]);
    fs::write(root.join("README.md"), "usage fixture\n").expect("baseline");
    git(&["add", "README.md"]);
    git(&["commit", "-qm", "fixture baseline"]);
    cockpit_repository::attach(root).expect("attach usage fixture");

    let id = "WI-MCP-SUPPLEMENTAL-USAGE";
    let runtime = runtime();
    let record_source = b"synthetic host source\n";
    let record_ref = ".ai/evidence/usage-record-fixture.txt";
    let import_ref = ".ai/evidence/usage-import-fixture.json";
    let import_source = serde_json::to_vec(&json!({
        "object":"response", "id":"resp_usage_fixture", "status":"completed",
        "model":"fixture-model", "created_at":1_700_000_000,
        "usage":{"input_tokens":11, "output_tokens":7, "total_tokens":18}
    }))
    .expect("import source");
    fs::write(root.join(record_ref), record_source).expect("record source");
    fs::write(root.join(import_ref), &import_source).expect("import source");
    cockpit_repository::start_work_item(
        root,
        id,
        "Synthetic usage observation",
        "Keep usage outside governance decisions",
        &["src/**".into()],
    )
    .expect("start active work item without approval");

    let call = |name: &str, arguments: Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":91,"method":"tools/call","params":{
                "name":name,"arguments":arguments
            }}),
            root,
            &runtime,
        )
    };
    let successful = |name: &str, arguments: Value| {
        let response = call(name, arguments);
        assert_eq!(response["result"]["isError"], false, "{response}");
        response["result"]["structuredContent"].clone()
    };
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    let contract = fs::read(&contract_path).expect("Contract before usage");
    let summary = fs::read(&summary_path).expect("Summary before usage");
    let status = || successful("work_item_status", json!({"workItemId":id}));
    let outcome = || {
        successful(
            "work_item_outcome",
            json!({"workItemId":id,"language":"zh-CN"}),
        )
    };
    let initial_status = status();
    assert!(initial_status["safeActions"].is_array(), "{initial_status}");
    let initial_outcome = outcome();
    let usage_path = "/outcome/taskOutcomeReport/usage";
    let missing = initial_outcome
        .pointer(usage_path)
        .expect("usage projection");
    assert_eq!(missing["coverage"], "unknown");
    assert_eq!(missing["receiptRefs"], json!([]));
    assert!(missing["totals"]["inputTokens"].is_null());

    let repository = cockpit_repository::repository_id(root).to_string();
    let record = json!({
        "schemaVersion":1, "repositoryId":repository, "workItemId":id,
        "sourceKind":"host-reported", "sourceEventId":"fixture-invocation",
        "role":"implementer", "phase":"implementation", "unit":"invocation",
        "inputTokens":10, "evidenceRef":record_ref,
        "evidenceDigest":Digest::sha256_bytes(record_source)
    });
    let import = json!({
        "schemaVersion":1, "repositoryId":repository, "workItemId":id,
        "sourceFormat":"openai-response-json-v1", "sourceRef":import_ref,
        "sourceDigest":Digest::sha256_bytes(&import_source),
        "role":"implementer", "phase":"implementation"
    });

    let mut unavailable = import.clone();
    unavailable["sourceRef"] = json!(".ai/evidence/usage-unavailable.json");
    let rejection = call("work_item_usage_import", json!({"request":unavailable}));
    assert_eq!(rejection["result"]["isError"], true, "{rejection}");
    assert!(
        cockpit_repository::read_work_item_usage_receipts(root, id, None)
            .expect("receipts after unavailable source")
            .is_empty()
    );
    let after_unavailable = status();
    for key in [
        "lifecyclePhase",
        "safeActions",
        "blockers",
        "actionExplanation",
    ] {
        assert_eq!(after_unavailable[key], initial_status[key], "{key}");
    }

    let direct = successful("work_item_usage_record", json!({"request":record}));
    let imported = successful("work_item_usage_import", json!({"request":import}));
    assert_eq!(direct["request"]["sourceEventId"], "fixture-invocation");
    assert_eq!(direct["request"]["inputTokens"], 10);
    assert!(direct["request"]["outputTokens"].is_null());
    assert_eq!(
        imported["request"]["sourceEventId"],
        "openai-response:resp_usage_fixture"
    );
    assert_eq!(imported["request"]["inputTokens"], 11);
    assert_eq!(imported["request"]["outputTokens"], 7);
    for receipt in [&direct, &imported] {
        assert_eq!(receipt["tokenAssurance"], "caller_claim");
    }
    let durable = cockpit_repository::read_work_item_usage_receipts(root, id, None)
        .expect("reopen persisted receipts");
    let durable: Vec<Value> = durable
        .into_iter()
        .map(|receipt| serde_json::to_value(receipt).expect("receipt JSON"))
        .collect();
    assert_eq!(durable.len(), 2);
    assert!(durable.contains(&direct) && durable.contains(&imported));

    let updated = outcome();
    assert_eq!(
        updated.pointer(usage_path).expect("bound Outcome usage"),
        missing,
        "supplemental writes must not advance the committed Outcome cutoff"
    );
    let usage = serde_json::to_value(
        cockpit_repository::read_work_item_usage(root, id, None).expect("current usage summary"),
    )
    .expect("usage summary JSON");
    assert_eq!(
        usage["receiptRefs"]
            .as_array()
            .expect("receipt references")
            .len(),
        2
    );
    assert_eq!(usage["totals"]["inputTokens"], 21);
    assert!(usage["totals"]["outputTokens"].is_null());
    assert_eq!(usage["coverage"], "partial");
    assert!(
        usage["unknownReasons"]
            .as_array()
            .unwrap()
            .contains(&json!("token_count_unknown"))
    );
    for key in ["state", "decisionState", "failedGate", "acceptanceResults"] {
        assert_eq!(
            updated["outcome"][key], initial_outcome["outcome"][key],
            "{key}"
        );
    }
    let updated_status = status();
    for key in [
        "lifecyclePhase",
        "safeActions",
        "blockers",
        "actionExplanation",
    ] {
        assert_eq!(updated_status[key], initial_status[key], "{key}");
    }
    assert_eq!(fs::read(contract_path).unwrap(), contract);
    assert_eq!(fs::read(summary_path).unwrap(), summary);
}
