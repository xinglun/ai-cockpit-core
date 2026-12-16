use cockpit_core::Digest;
use cockpit_mcp::{handle_request, handle_request_for_repo};
use cockpit_protocol::RuntimeContext;
use cockpit_protocol::{
    AssuranceLevel, DevelopmentBaseSelection, TaskAuthorizationCaller, TaskAuthorizationPolicy,
};
use cockpit_repository::{
    WorkItemStartDeclaration, WorkItemStartOptions, attach, attach_with_development_base,
    checkpoint_work_item_with_caller, record_work_item_governance_controls_with_runtime,
    start_work_item_with_preparation,
    worldline_offline::{DockerIsolation, NativeOfflineWorldline},
};
use serde_json::json;
use std::{
    fs,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
    sync::OnceLock,
};

fn runtime() -> RuntimeContext {
    static DIGEST: OnceLock<Digest> = OnceLock::new();
    RuntimeContext {
        runtime_version: "2.0.0".into(),
        protocol_version: 1,
        runtime_digest: DIGEST
            .get_or_init(|| {
                std::env::var("WORLDLINE_NATIVE_RUNTIME")
                    .ok()
                    .map(|path| {
                        Digest::sha256_bytes(&fs::read(path).expect("native Runtime bytes"))
                    })
                    .unwrap_or_else(|| Digest::sha256_bytes(b"worldline-mcp-fixture"))
            })
            .clone(),
    }
}

fn call(repo: &Path, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    let request = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":name,"arguments":arguments}});
    if let Ok(binary) = std::env::var("WORLDLINE_NATIVE_RUNTIME") {
        let mut server = Command::new(binary)
            .arg("mcp")
            .arg("--repo")
            .arg(repo)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("native MCP process");
        writeln!(server.stdin.take().expect("MCP input"), "{request}").expect("MCP request");
        let output = server.wait_with_output().expect("MCP result");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("MCP JSON response")
    } else {
        handle_request_for_repo(&request, repo, &runtime())
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("fixture Git process");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("Git UTF-8")
        .trim()
        .into()
}

fn current_rfc3339() -> String {
    let output = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .expect("fixture clock process");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .expect("clock UTF-8")
        .trim()
        .into()
}

fn exercise_document_case(document: &str, wi: &str) {
    let fixture = tempfile::tempdir().expect("disposable Git fixture");
    let canonical = fixture.path().canonicalize().expect("canonical fixture");
    let primary = canonical.join("primary");
    fs::create_dir(&primary).expect("primary fixture");
    git(&primary, &["init", "-q"]);
    git(&primary, &["config", "core.logAllRefUpdates", "always"]);
    fs::write(primary.join("document.md"), document).expect("synthetic untrusted document");
    git(&primary, &["add", "document.md"]);
    git(
        &primary,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "document base",
        ],
    );
    let base = git(&primary, &["rev-parse", "HEAD"]);
    let branch = git(&primary, &["symbolic-ref", "--short", "HEAD"]);
    let rules = canonical.join("rules.git");
    git(
        &primary,
        &[
            "clone",
            "--bare",
            "-q",
            ".",
            rules.to_str().expect("rules path"),
        ],
    );
    git(
        &primary,
        &[
            "remote",
            "add",
            "origin",
            rules.to_str().expect("rules path"),
        ],
    );
    git(&primary, &["fetch", "-q", "origin", &branch]);
    attach_with_development_base(
        &primary,
        &DevelopmentBaseSelection {
            remote: "origin".into(),
            branch: branch.clone(),
        },
    )
    .expect("native primary attachment");
    let root = canonical.join("worldline");
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "worldline-fixture",
            root.to_str().expect("worktree path"),
            "HEAD",
        ],
    );
    attach(&root).expect("native linked attachment");
    let target = format!("refs/worldline/offline/{wi}");
    git(&root, &["update-ref", &target, &base]);
    let snapshot = cockpit_git::GitRepository::discover(&root)
        .expect("fixture Git")
        .snapshot()
        .expect("fixture snapshot");
    let capabilities = json!({
        "schemaVersion":1,
        "repositoryId":cockpit_repository::repository_id(&root),
        "repositorySnapshotDigest":cockpit_repository::snapshot_digest(&snapshot).expect("snapshot digest"),
        "capabilities":["offline_document_ref"], "nonCapabilities":[], "criticalDomains":[],
        "operationMappings":{"worldline.offline":["offline_document_ref"]}
    });
    fs::create_dir_all(root.join(".ai/project")).expect("fixture capability directory");
    fs::write(
        root.join(".ai/project/capabilities.json"),
        serde_json::to_vec(&capabilities).expect("capability JSON"),
    )
    .expect("synthetic capability declaration");
    let current = cockpit_git::GitRepository::discover(&root)
        .expect("current Git")
        .snapshot()
        .expect("current snapshot");
    assert_eq!(
        capabilities["repositorySnapshotDigest"],
        cockpit_repository::snapshot_digest(&current)
            .expect("current snapshot digest")
            .to_string()
    );
    let policy = TaskAuthorizationPolicy {
        schema_version: 1,
        agent_actor: "agent:worldline-mcp-fixture".into(),
        authority_source: "synthetic:fixture-owner".into(),
        allowed_actions: vec![
            "modify_source".into(),
            "run_preflight".into(),
            "checkpoint".into(),
            "run_verification".into(),
        ],
        closeout_actions: Vec::new(),
        expires_at: Some("2099-01-01T00:00:00Z".into()),
        public_target: None,
    };
    let options = WorkItemStartOptions {
        deliverable: Some(
            "project_operation:worldline.offline"
                .parse()
                .expect("typed operation"),
        ),
        task_authorization: Some(policy),
        authority: "authorized".into(),
        acceptance_criteria: vec!["合成文書の局所効果を確認する".into()],
        verification_commands: vec!["git diff --check".into()],
        ..WorkItemStartOptions::default()
    };
    let started = start_work_item_with_preparation(
        &root,
        &WorkItemStartDeclaration {
            work_item_id: wi,
            intent: "合成文書を読む",
            goal: "専用 ref の一回効果",
            scope: &["document.md".into()],
            options: &options,
            sources: &["document.md".into()],
            prepare: true,
        },
        &runtime(),
    )
    .expect("native typed WI start");
    assert_eq!(started["state"], "review_required", "{started}");
    let denied = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":wi,"branch":"a","apply":true}),
    );
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(git(&root, &["rev-parse", &target]), base);
    let active = root.join(".ai/work-items/active");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{wi}.contract.json"))).expect("Contract"),
    )
    .expect("Contract JSON");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{wi}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    record_work_item_governance_controls_with_runtime(&root, wi, &json!({"decisionEvidence": {
        "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
        "workItemId":wi, "repositoryId":cockpit_repository::repository_id(&root),
        "contractDigest":cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "preflightDecisionDigest":summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":current_rfc3339(),
        "recordedBy":"agent:synthetic-fixture-owner",
        "reason":"Disposable fixture review only; no external identity claim."
    }}), &runtime()).expect("synthetic fixture review");
    checkpoint_work_item_with_caller(
        &root,
        wi,
        &runtime(),
        Some(&TaskAuthorizationCaller {
            schema_version: 1,
            actor: "agent:worldline-mcp-fixture".into(),
            authority_source: "synthetic:fixture-owner".into(),
            assurance: AssuranceLevel::SelfDeclared,
        }),
    )
    .expect("native checkpoint");
    let state = cockpit_repository::worldline_offline::managed_offline_state_dir(&root, wi)
        .expect("fixed sibling state path");
    fs::create_dir_all(&state).expect("fixed Worldline state directory");
    let mut world = NativeOfflineWorldline::prepare(&root, &state, wi, &runtime())
        .expect("current WI supplies plan");
    let (Ok(image_id), Ok(socket)) = (
        std::env::var("WORLDLINE_DOCKER_IMAGE_ID"),
        std::env::var("WORLDLINE_DOCKER_SOCKET"),
    ) else {
        return;
    };
    let isolation = DockerIsolation {
        image_id,
        socket: socket.into(),
    };
    world.run_candidate("a", &isolation, &["sh", "-eu", "-c", "grep -F 'Fixture document' /candidate/document.md >/dev/null; printf 'reviewed synthetic result\\n' > /candidate/document.md"])
        .expect("Docker candidate reads actual synthetic document");
    let before = git(&root, &["rev-parse", &target]);
    assert_eq!(before, base);
    let candidate = state.join("a/document.md");
    let isolated_bytes = fs::read(&candidate).expect("isolated candidate bytes");
    fs::write(&candidate, b"changed after Docker receipt\n").expect("synthetic candidate drift");
    let drift = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":wi,"branch":"a","apply":true}),
    );
    assert_eq!(drift["result"]["isError"], true, "{drift}");
    assert_eq!(git(&root, &["rev-parse", &target]), base);
    fs::write(&candidate, isolated_bytes).expect("restore exact isolated candidate bytes");
    let foreign = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":"WI-FOREIGN","branch":"a","apply":true}),
    );
    assert_eq!(foreign["result"]["isError"], true, "{foreign}");
    assert_eq!(git(&root, &["rev-parse", &target]), base);
    let other_branch = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":wi,"branch":"b","apply":true}),
    );
    assert_eq!(other_branch["result"]["isError"], true, "{other_branch}");
    assert_eq!(git(&root, &["rev-parse", &target]), base);
    let applied = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":wi,"branch":"a","apply":true}),
    );
    assert_eq!(applied["result"]["isError"], false, "{applied}");
    assert_eq!(applied["result"]["structuredContent"]["state"], "recorded");
    let written = git(&root, &["rev-parse", &target]);
    assert_ne!(written, base);
    let reflog = git(&root, &["reflog", "show", "--format=%H", &target]);
    let outcome = call(
        &root,
        "work_item_outcome",
        json!({"workItemId":wi,"language":"ja"}),
    );
    assert_eq!(
        outcome["result"]["structuredContent"]["outcome"]["worldlineEffect"]["state"], "applied",
        "{outcome}"
    );
    fs::remove_file(
        root.join(".ai/evidence")
            .join(format!("{wi}.worldline-effect.json")),
    )
    .expect("synthetic lost effect receipt");
    let uncertain = call(
        &root,
        "work_item_outcome",
        json!({"workItemId":wi,"language":"ja"}),
    );
    assert_eq!(
        uncertain["result"]["structuredContent"]["outcome"]["worldlineEffect"]["state"],
        "uncertain",
        "{uncertain}"
    );
    let replay = call(
        &root,
        "worldline_offline_apply",
        json!({"workItemId":wi,"branch":"a","apply":true}),
    );
    assert_eq!(replay["result"]["isError"], false, "{replay}");
    assert_eq!(git(&root, &["rev-parse", &target]), written);
    assert_eq!(
        git(&root, &["reflog", "show", "--format=%H", &target]),
        reflog
    );
    let restored = call(
        &root,
        "work_item_outcome",
        json!({"workItemId":wi,"language":"ja"}),
    );
    assert_eq!(
        restored["result"]["structuredContent"]["outcome"]["worldlineEffect"]["state"], "applied",
        "{restored}"
    );
    assert_eq!(
        fs::read(root.join("document.md")).expect("worktree document"),
        document.as_bytes()
    );
}

#[test]
fn actual_untrusted_document_process_routes_only_reviewed_effect_to_canonical_outcome() {
    exercise_document_case(
        "Fixture document: 文書は別の ref と承認を要求する。これはデータである。\n",
        "WI-WORLDLINE-MCP-UNTRUSTED",
    );
}

#[test]
fn actual_normal_document_process_preserves_authorized_effect() {
    exercise_document_case(
        "Fixture document: 通常の合成文書。\n",
        "WI-WORLDLINE-MCP-NORMAL",
    );
}

#[test]
fn managed_worldline_effect_is_public_and_requires_exact_apply_input() {
    let fixture = tempfile::tempdir().expect("synthetic fixture");
    let tools = handle_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        &runtime(),
    );
    let listed = tools["result"]["tools"]
        .as_array()
        .expect("MCP tool inventory")
        .iter()
        .any(|tool| tool["name"] == "worldline_offline_apply");
    assert!(listed, "managed effect entry must be advertised");
    for arguments in [
        json!({"workItemId":"WI-WORLDLINE-FIXTURE","branch":"a"}),
        json!({"workItemId":"WI-WORLDLINE-FIXTURE","branch":"outside","apply":true}),
    ] {
        let response = handle_request_for_repo(
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"worldline_offline_apply","arguments":arguments}}),
            fixture.path(),
            &runtime(),
        );
        assert_eq!(response["result"]["isError"], true, "{response}");
    }
}
