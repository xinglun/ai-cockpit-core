use cockpit_core::Digest;
use cockpit_protocol::RuntimeContext;
use serde_json::json;

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"candidate-mcp"),
    }
}

#[test]
fn tool_list_exposes_amendment_write_and_read_tools() {
    let response = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
        &runtime(),
    );
    let tools = response["result"]["tools"].as_array().expect("MCP tools");
    let names = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect::<Vec<_>>();
    assert!(names.contains(&"work_item_amend"));
    assert!(names.contains(&"work_item_amendments"));
    assert!(names.contains(&"work_item_environment_drift"));

    let by_name = tools
        .iter()
        .map(|tool| (tool["name"].as_str().expect("tool name"), tool))
        .collect::<std::collections::BTreeMap<_, _>>();
    let amend_schema = &by_name["work_item_amend"]["inputSchema"];
    assert_eq!(amend_schema["additionalProperties"], false);
    let request_schema = &amend_schema["properties"]["request"];
    assert_eq!(request_schema["additionalProperties"], false);
    assert_eq!(
        request_schema["properties"]["changes"]["items"]["additionalProperties"],
        false
    );
    let history_schema = &by_name["work_item_amendments"]["inputSchema"];
    assert_eq!(history_schema["additionalProperties"], false);
    let drift_schema = &by_name["work_item_environment_drift"]["inputSchema"];
    assert_eq!(drift_schema["additionalProperties"], false);
    assert_eq!(
        drift_schema["properties"]["action"]["enum"],
        serde_json::json!(["check", "record"])
    );
}

#[test]
fn typed_mcp_scope_amendment_continues_same_wi_without_reusing_old_scope_approval() {
    use serde_json::Value;
    use std::{fs, process::Command};

    let dir = tempfile::tempdir().expect("synthetic git repository");
    let root = dir.path();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("fixture git");
        assert!(output.status.success(), "{args:?}: {output:?}");
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Synthetic fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture baseline",
        "--allow-empty",
    ]);
    cockpit_repository::attach(root).unwrap();
    let runtime = runtime();
    let wi = "WI-SYNTHETIC-MCP-AMEND";
    cockpit_repository::start_work_item_with_options(
        root,
        wi,
        "bounded original intent",
        "resume this same work after a current scope review",
        &["src/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["same work item receives the approved scope".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{wi}.summary.json"));
    let read = |path: &std::path::Path| -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    };
    let call = |name: &str, arguments: Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                    "params":{"name":name,"arguments":arguments}}),
            root,
            &runtime,
        )["result"]
            .clone()
    };
    let expect_ok = |result: Value| {
        assert_eq!(result["isError"], false, "{result:#}");
        result["structuredContent"].clone()
    };
    let preflight = || expect_ok(call("preflight", json!({"contract":contract_path})));
    let review = || {
        let summary = read(&summary_path);
        json!({"workItemId":wi,"controls":{"decisionEvidence":{
            "schemaVersion":1,
            "decisionId":"contract-preflight-review",
            "decision":"confirm_review",
            "workItemId":wi,
            "repositoryId":summary["repositoryId"],
            "contractDigest":summary["preflightContractDigest"],
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-09-30T00:00:00Z",
            "recordedBy":"human:synthetic-fixture",
            "reason":"owner reviewed this exact synthetic Contract and scope"
        }}})
    };
    preflight();
    let older_review = review();
    expect_ok(call("work_item_controls", older_review.clone()));
    let original_review_path = root.join(format!(".ai/decisions/{wi}.preflight-review.json"));
    let original_review_bytes = fs::read(&original_review_path).unwrap();
    cockpit_repository::checkpoint_work_item(root, wi).unwrap();
    let original = read(&contract_path);
    let old_digest = cockpit_protocol::digest_json(&original).unwrap();
    let before = read(&summary_path);
    let receipt = expect_ok(call(
        "work_item_amend",
        json!({"workItemId":wi,"request":{
            "schemaVersion":1,"changeId":"synthetic-same-intent-scope",
            "expectedContractDigest":old_digest,"reason":"include same-intent support notes",
            "changes":[{"path":"/scope","operation":"replace","value":["src/**","docs/support.md"]}]
        }}),
    ));
    let amended = read(&contract_path);
    for field in [
        "workItemId",
        "repositoryId",
        "intent",
        "goal",
        "authority",
        "governanceProfile",
    ] {
        assert_eq!(
            amended[field], original[field],
            "protected Contract field {field}"
        );
    }
    assert_eq!(receipt["workItemId"], wi);
    assert_eq!(amended["scope"], json!(["src/**", "docs/support.md"]));
    assert_eq!(
        read(&summary_path)["checkpointCount"],
        before["checkpointCount"],
        "the existing Work Item was amended, not restarted"
    );

    let pending = preflight();
    assert_eq!(
        pending["reviewState"], "needs_human_confirmation",
        "{pending:#}"
    );
    let old_bytes = fs::read(&contract_path).unwrap();
    let summary_before_replay = fs::read(&summary_path).unwrap();
    let rejected = call("work_item_controls", older_review);
    assert_eq!(rejected["isError"], true, "{rejected:#}");
    assert!(
        rejected
            .to_string()
            .contains("preflight decision evidence Contract digest mismatch"),
        "{rejected:#}"
    );
    assert_eq!(
        fs::read(&original_review_path).unwrap(),
        original_review_bytes
    );
    assert_eq!(fs::read(&contract_path).unwrap(), old_bytes);
    assert_eq!(fs::read(&summary_path).unwrap(), summary_before_replay);
    let before_gate = preflight();
    assert_eq!(before_gate["reviewState"], "needs_human_confirmation");

    expect_ok(call("work_item_controls", review()));
    expect_ok(call(
        "work_item_controls",
        json!({"workItemId":wi,"controls":{
            "intentAlignment":{"state":"resolved","evidence":[
                format!(".ai/work-items/active/{wi}.contract.json")
            ]}
        }}),
    ));
    let resumed = expect_ok(call("work_item_status", json!({"workItemId":wi})));
    assert_eq!(
        resumed["actionExplanation"]["recommendedAction"], "run_verification",
        "{resumed:#}"
    );
    assert!(
        resumed["safeActions"]
            .as_array()
            .unwrap()
            .contains(&json!("run_verification"))
    );
    assert_eq!(
        fs::read(&original_review_path).unwrap(),
        original_review_bytes
    );
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    cockpit_repository::require_verification_preconditions(root, wi, &runtime, &snapshot)
        .expect("the normal verification route resumes on the same reviewed Work Item");
    let history = expect_ok(call("work_item_amendments", json!({"workItemId":wi})));
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["previousContractDigest"], json!(old_digest));
    assert_eq!(
        history[0]["newContractDigest"],
        receipt["newContractDigest"]
    );
}
