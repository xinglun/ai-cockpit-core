use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, CoordinationIntent, CoordinationRequest, CoordinationRequestState,
    ENVIRONMENT_DRIFT_CAPABILITY, PROTOCOL_VERSION, RuntimeCapabilityBinding, RuntimeContext,
    WorktreeRegistration,
};
use cockpit_repository::{
    CoordinationStore, WorkItemStartOptions, acknowledge_pause, attach, repository_id,
    request_safe_pause, start_work_item_with_options,
};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn mcp_coordination_resume_updates_only_exact_safely_paused_requests() {
    const WI: &str = "WI-RESUME-MCP";
    const SIBLING: &str = "WI-RESUME-SIBLING";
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
    git(&["checkout", "-qb", "codex/resume-mcp"]);
    attach(&root).unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"resume-mcp-native-fixture"),
    };
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    };
    let repo = GitRepository::discover(&root).unwrap();
    let topology = repo.topology().unwrap();
    let store = CoordinationStore::open(&repo, binding.clone()).unwrap();
    for id in [WI, SIBLING] {
        start_work_item_with_options(
            &root,
            id,
            "synthetic coordination",
            "exercise exact resume selection",
            &["README.md".into(), ".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["resume preserves unrelated requests".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let contract: Value = serde_json::from_slice(
            &fs::read(root.join(format!(".ai/work-items/active/{id}.contract.json"))).unwrap(),
        )
        .unwrap();
        store
            .register(WorktreeRegistration {
                schema_version: 1,
                repository_id: repository_id(&root),
                work_item_id: id.into(),
                contract_digest: cockpit_protocol::digest_json(&contract).unwrap(),
                worktree_path: topology.repository_root.to_string_lossy().into_owned(),
                branch: topology.branch.clone().unwrap(),
                head: topology.head.clone().unwrap(),
                generation: 1,
                declaration: CollaborationDeclaration::default(),
                runtime: binding.clone(),
                environment: None,
            })
            .unwrap();
    }
    for (request, target, safely_paused) in [
        ("resume-exact", WI, true),
        ("resume-requested", WI, false),
        ("resume-sibling", SIBLING, true),
    ] {
        request_safe_pause(
            &store,
            CoordinationRequest {
                schema_version: 1,
                request_id: request.into(),
                repository_id: repository_id(&root),
                target_work_item_id: target.into(),
                target_generation: 1,
                intent: CoordinationIntent::RequestSafePause,
                state: CoordinationRequestState::Requested,
                reason: "synthetic pause lifecycle".into(),
            },
        )
        .unwrap();
        if safely_paused {
            acknowledge_pause(&store, request, CoordinationRequestState::Acknowledged).unwrap();
            acknowledge_pause(&store, request, CoordinationRequestState::SafelyPaused).unwrap();
        }
    }
    let paths = ["resume-exact", "resume-requested", "resume-sibling"];
    let snapshot = || {
        paths.map(|id| fs::read(store.root().join("requests").join(format!("{id}.json"))).unwrap())
    };
    let resume = |generation| {
        cockpit_mcp::handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"work_item_coordination","arguments":{
                    "action":"resume","workItemId":WI,"generation":generation
                }
            }}),
            &root,
            &runtime,
        )["result"]
            .clone()
    };

    let before = snapshot();
    let stale = resume(2);
    let denied =
        stale["isError"] == true || stale["structuredContent"]["result"]["allowed"] == false;
    assert!(
        denied && stale.to_string().contains("generation"),
        "{stale:#}"
    );
    assert_eq!(snapshot(), before, "stale generation cannot publish");

    let accepted = resume(1);
    let result = &accepted["structuredContent"]["result"];
    assert_eq!(result["allowed"], true, "{accepted:#}");
    assert_eq!(result["generation"], 1, "{accepted:#}");
    let after = snapshot();
    let mut expected: CoordinationRequest = serde_json::from_slice(&before[0]).unwrap();
    expected.state = CoordinationRequestState::Resumed;
    assert_eq!(
        serde_json::from_slice::<CoordinationRequest>(&after[0]).unwrap(),
        expected
    );
    assert_eq!(after[1..], before[1..], "unrelated requests are unchanged");
    assert_eq!(
        resume(1),
        accepted,
        "resume replay returns refreshed admission"
    );
    assert_eq!(snapshot(), after, "resume replay cannot republish");
}
