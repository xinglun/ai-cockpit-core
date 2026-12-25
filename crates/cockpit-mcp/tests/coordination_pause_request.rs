use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{RuntimeCapabilityBinding, RuntimeContext, WorktreeRegistration};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_pause_request_requires_current_target_and_never_claims_a_safe_stop() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec![
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "baseline",
            "--allow-empty",
        ],
        vec!["checkout", "-qb", "codex/pause-fixture"],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let id = "WI-MCP-PAUSE";
    cockpit_repository::attach(root).unwrap();
    cockpit_repository::start_work_item(
        root,
        id,
        "Request pause",
        "Do not claim a stop",
        &["src/**".into()],
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract_before = fs::read(&contract_path).unwrap();
    let summary_before = fs::read(&summary_path).unwrap();
    let contract: Value = serde_json::from_slice(&contract_before).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"pause request fixture runtime"),
    };
    let topology = GitRepository::discover(root).unwrap().topology().unwrap();
    let repository_id = cockpit_repository::repository_id(root);
    let registration = WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id.clone(),
        work_item_id: id.into(),
        contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
        worktree_path: topology.worktree_path.to_string_lossy().into_owned(),
        branch: topology.branch.unwrap(),
        head: topology.head.unwrap(),
        generation: 1,
        declaration: Default::default(),
        runtime: RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            capability: cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into(),
        },
        environment: None,
    };
    let call = |arguments: Value| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":101,"method":"tools/call","params":{
                "name":"work_item_coordination","arguments":arguments
            }}),
            root,
            &runtime,
        )["result"]
            .clone()
    };
    let store = cockpit_repository::CoordinationStore::open_read_only(
        &GitRepository::discover(root).unwrap(),
        registration.runtime.clone(),
    )
    .unwrap();
    let registered = call(json!({"action":"register", "registration":registration}));
    assert_eq!(registered["isError"], false, "{registered}");
    let request = json!({
        "schemaVersion":1,"requestId":"fixture-pause","repositoryId":repository_id,
        "targetWorkItemId":id,"targetGeneration":1,"intent":"request_safe_pause",
        "state":"requested","reason":"cooperative pause request"
    });
    let submit = |request: &Value| call(json!({"action":"request-pause","request":request}));
    let inspect = || call(json!({"action":"inspect"}))["structuredContent"].clone();
    let rejected = |request: &Value, expected: &str| {
        let response = submit(request);
        assert_eq!(response["isError"], true, "{response}");
        assert!(response.to_string().contains(expected), "{response}");
    };

    let before = inspect();
    assert_eq!(before["requests"], json!([]));
    for (key, value, message) in [
        (
            "intent",
            json!("wait_for_dependency"),
            "requires request_safe_pause intent",
        ),
        (
            "state",
            json!("safely_paused"),
            "must start in Requested state",
        ),
        (
            "requestId",
            json!("composition-reconciliation-fixture"),
            "require verified stop evidence",
        ),
        (
            "requestId",
            json!("composition-tracking-fixture"),
            "requires a bound pending attempt",
        ),
        (
            "repositoryId",
            json!(Digest::sha256_bytes(b"wrong repository")),
            "repository identity differs",
        ),
        ("targetGeneration", json!(2), "expected generation"),
    ] {
        let mut wrong = request.clone();
        wrong[key] = value;
        rejected(&wrong, message);
        assert_eq!(inspect(), before);
    }
    let accepted = submit(&request);
    assert_eq!(accepted["isError"], false, "{accepted}");
    assert_eq!(accepted["structuredContent"]["result"], request);
    let after = inspect();
    assert_eq!(after["requests"], json!([request]));
    assert_eq!(after["registrations"], before["registrations"]);
    assert_eq!(after["events"], before["events"]);
    let path = store.root().join("requests/fixture-pause.json");
    let receipt_bytes = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&receipt_bytes).unwrap(),
        request
    );
    assert_eq!(submit(&request), accepted);
    let mut conflict = request.clone();
    conflict["reason"] = json!("different request must not replace existing");
    rejected(&conflict, "identity already exists");
    assert_eq!(inspect(), after);
    assert_eq!(fs::read(path).unwrap(), receipt_bytes);
    assert_eq!(fs::read(contract_path).unwrap(), contract_before);
    assert_eq!(fs::read(summary_path).unwrap(), summary_before);
}
