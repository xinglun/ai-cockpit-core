use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, CoordinationEvent, CoordinationEventKind,
    ENVIRONMENT_DRIFT_CAPABILITY, PROTOCOL_VERSION, RuntimeCapabilityBinding, RuntimeContext,
    WorktreeRegistration, digest_json,
};
use cockpit_repository::{
    CoordinationStore, WorkItemStartOptions, attach, repository_id, start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("synthetic Git command");
    assert!(output.status.success(), "{args:?}: {output:?}");
}

#[test]
fn mcp_coordination_recover_rejects_wrong_event_before_write_and_replays_exactly() {
    let directory = tempfile::tempdir().expect("isolated coordination repository");
    let root = directory.path().canonicalize().expect("canonical fixture");
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Synthetic Coordination"]);
    git(&root, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(root.join("README.md"), "fixture evidence\n").expect("evidence file");
    git(&root, &["add", "README.md"]);
    git(&root, &["commit", "-qm", "fixture evidence"]);
    git(&root, &["checkout", "-qb", "fixture-coordination"]);
    attach(&root).expect("bind synthetic repository");

    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic-mcp-coordination-recover"),
    };
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    };
    let git = GitRepository::discover(&root).expect("discover bound repo");
    let topology = git.topology().expect("exact Git topology");
    let store = CoordinationStore::open(&git, binding.clone()).expect("open bound fixture store");
    let provider = "WI-MCP-RECOVERY-PROVIDER";
    let consumer = "WI-MCP-RECOVERY-CONSUMER";
    let registration = |id: &str, generation| {
        let path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        let contract: Value = serde_json::from_slice(&fs::read(&path).expect("exact Contract"))
            .expect("Contract JSON");
        WorktreeRegistration {
            schema_version: 1,
            repository_id: repository_id(&root),
            work_item_id: id.into(),
            contract_digest: digest_json(&contract).expect("exact Contract digest"),
            worktree_path: topology.repository_root.to_string_lossy().into_owned(),
            branch: topology.branch.clone().expect("branch"),
            head: topology.head.clone().expect("HEAD"),
            generation,
            declaration: CollaborationDeclaration::default(),
            runtime: binding.clone(),
            environment: None,
        }
    };
    for id in [provider, consumer] {
        start_work_item_with_options(
            &root,
            id,
            "test a synthetic coordination recovery",
            "bind recovery to the actual event and consumer",
            &[".ai/**".into(), "README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["recovery binding is exact".into()],
                ..Default::default()
            },
        )
        .expect("create synthetic WI through native start");
        store.register(registration(id, 1)).expect("bind actual WI");
    }
    let event = store
        .publish_event(CoordinationEvent {
            schema_version: 1,
            event_id: "mcp-exact-impact".into(),
            repository_id: repository_id(&root),
            work_item_id: provider.into(),
            generation: 1,
            kind: CoordinationEventKind::Impact,
            source: "synthetic-coordination-recover".into(),
            evidence_refs: vec!["README.md".into()],
            evidence_digests: Default::default(),
            outcome_ids: Vec::new(),
            environment_change: None,
        })
        .expect("publish bound synthetic impact");
    store
        .register(registration(provider, 2))
        .expect("advance current provider");

    let event_path = store.root().join("events/mcp-exact-impact.json");
    let recoveries = store.root().join("recoveries");
    let valid_event = fs::read(&event_path).expect("read native event bytes");
    let mut wrong_event = event.clone();
    wrong_event.event_id = "unrelated-impact".into();
    fs::write(
        &event_path,
        serde_json::to_vec(&wrong_event).expect("synthetic substitution"),
    )
    .expect("stage wrong ID in owned fixture");
    let call = || {
        cockpit_mcp::handle_request_for_repo(
            &json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"work_item_coordination","arguments":{
                    "action":"recover","eventId":event.event_id,
                    "consumerWorkItemId":consumer,"consumerGeneration":1,
                }}
            }),
            &root,
            &runtime,
        )["result"]
            .clone()
    };
    let refused = call();
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused
            .to_string()
            .contains("recovery event filename does not match its stored identity"),
        "{refused}"
    );
    assert_eq!(
        fs::read_dir(&recoveries)
            .expect("recovery directory")
            .count(),
        0
    );

    fs::write(&event_path, valid_event).expect("restore exact native event");
    let accepted = call();
    assert_eq!(accepted["isError"], false, "{accepted}");
    let recovery = &accepted["structuredContent"]["result"];
    assert_eq!(recovery["eventId"], event.event_id);
    assert_eq!(recovery["providerWorkItemId"], provider);
    assert_eq!(recovery["providerGeneration"], 1);
    assert_eq!(recovery["currentProviderGeneration"], 2);
    assert_eq!(recovery["consumerWorkItemId"], consumer);
    assert_eq!(recovery["consumerGeneration"], 1);
    let expected_receipt =
        recoveries.join(format!("recovery-{}-{consumer}-1.json", event.event_id));
    let bytes = fs::read(&expected_receipt).expect("single original receipt");
    assert_eq!(call(), accepted, "exact MCP replay");
    assert_eq!(
        fs::read(expected_receipt).expect("unchanged receipt"),
        bytes
    );
    assert_eq!(
        fs::read_dir(recoveries)
            .expect("recovery directory")
            .count(),
        1
    );
}
