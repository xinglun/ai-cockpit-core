use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, CoordinationIntent, CoordinationRequest, CoordinationRequestState,
    ENVIRONMENT_DRIFT_CAPABILITY, IntegrationResponsibility, PROTOCOL_VERSION,
    RuntimeCapabilityBinding, RuntimeContext, WorktreeRegistration,
};
use cockpit_repository::{
    CoordinationStore, WorkItemStartOptions, attach, repository_id, request_safe_pause,
    start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_acknowledge_moves_only_the_current_requested_record_once() {
    const WI: &str = "WI-ACK-MCP";
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    };
    git(&["init", "-q", "-b", "main", "--template="]);
    fs::write(root.join("README.md"), b"fixture\n").unwrap();
    git(&["add", "README.md"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "initial",
    ]);
    git(&["checkout", "-qb", "codex/ack-mcp"]);
    attach(&root).unwrap();
    start_work_item_with_options(
        &root,
        WI,
        "fixture",
        "acknowledge an existing request",
        &["README.md".into(), ".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["acknowledge exactly the current request".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"ack-mcp-native-fixture"),
    };
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    };
    let git_repo = GitRepository::discover(&root).unwrap();
    let topology = git_repo.topology().unwrap();
    let contract: Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{WI}.contract.json"))).unwrap(),
    )
    .unwrap();
    let repository_id = repository_id(&root);
    let registration = WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id.clone(),
        work_item_id: WI.into(),
        contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.unwrap(),
        head: topology.head.unwrap(),
        generation: 1,
        declaration: CollaborationDeclaration {
            integration_responsibility: IntegrationResponsibility {
                responsible_work_item_id: WI.into(),
                target_branch: "main".into(),
                composition_order: vec![WI.into()],
                rationale: "synthetic fixture owner".into(),
            },
            ..Default::default()
        },
        runtime: binding.clone(),
        environment: None,
    };
    let store = CoordinationStore::open(&git_repo, binding).unwrap();
    store.register(registration.clone()).unwrap();
    let request = |request_id: &str| CoordinationRequest {
        schema_version: 1,
        request_id: request_id.into(),
        repository_id: repository_id.clone(),
        target_work_item_id: WI.into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "existing synthetic pending request".into(),
    };
    let ack = |request_id: &str| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"work_item_coordination","arguments":{
                    "action":"acknowledge","requestId":request_id,"state":"acknowledged"
                }
            }}),
            &root,
            &runtime,
        )["result"]
            .clone()
    };
    let path = |id: &str| store.root().join("requests").join(format!("{id}.json"));
    let snapshot = || {
        fs::read_dir(store.root().join("requests"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };

    request_safe_pause(&store, request("ack-exact")).unwrap();
    request_safe_pause(&store, request("ack-stale")).unwrap();
    request_safe_pause(&store, request("ack-foreign")).unwrap();
    let starting = snapshot();
    let mut expected = request("ack-exact");
    expected.state = CoordinationRequestState::Acknowledged;
    let response = ack("ack-exact");
    assert_ne!(response["isError"], true, "{response}");
    assert_eq!(response["structuredContent"]["result"], json!(expected));
    let acknowledged = fs::read(path("ack-exact")).unwrap();
    assert_eq!(
        serde_json::from_slice::<CoordinationRequest>(&acknowledged).unwrap(),
        expected
    );
    assert_ne!(
        acknowledged,
        starting[std::ffi::OsStr::new("ack-exact.json")]
    );
    let exact_state = snapshot();
    for id in ["ack-stale.json", "ack-foreign.json"] {
        assert_eq!(
            exact_state[std::ffi::OsStr::new(id)],
            starting[std::ffi::OsStr::new(id)]
        );
    }
    let reject = |id: &str, diagnostic: &str| {
        let before = snapshot();
        let denied = ack(id);
        assert_eq!(denied["isError"], true, "{denied}");
        let message = denied["content"][0]["text"].as_str().unwrap();
        assert!(message.contains(diagnostic), "{message}");
        assert_eq!(
            snapshot(),
            before,
            "refused acknowledgement rewrote a request"
        );
    };
    reject("ack-exact", "Acknowledged");
    let mut foreign = request("ack-foreign");
    foreign.repository_id = Digest::sha256_bytes(b"foreign synthetic repository");
    fs::write(
        path("ack-foreign"),
        serde_json::to_vec_pretty(&foreign).unwrap(),
    )
    .unwrap();
    reject("ack-foreign", "request repository identity differs");

    let newer = WorktreeRegistration {
        generation: 2,
        ..registration
    };
    store.register(newer).unwrap();
    reject("ack-stale", "expected generation 2, got 1");
}
