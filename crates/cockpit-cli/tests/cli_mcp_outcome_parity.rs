#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use sha2::{Digest as ShaDigest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use cockpit_interface::interface_description::work_item_outcome_interface_specs;

mod common;

#[path = "support/native_fixture.rs"]
mod native_fixture;

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "fixture baseline",
            ])
            .current_dir(directory.path())
            .status()
            .expect("git commit baseline")
            .success()
    );
    directory
}

#[test]
fn cli_outcome_help_projects_protocol_owned_parameter_descriptions() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let output = Command::new(binary)
        .args(["work-item", "outcome", "--help"])
        .output()
        .expect("run outcome help");
    assert!(output.status.success(), "outcome help failed");
    let help = String::from_utf8_lossy(&output.stdout);
    let specs = work_item_outcome_interface_specs("cli").expect("CLI outcome surface");
    for name in ["delivery", "json", "view", "language", "display-timezone"] {
        let spec = specs
            .iter()
            .find(|spec| spec.name == name)
            .unwrap_or_else(|| panic!("missing protocol-owned spec: {name}"));
        assert!(
            help.contains(&spec.description),
            "CLI help for --{name} must be projected from the protocol description: {}",
            spec.description
        );
        assert!(
            help.contains(&format!("--{}", spec.name)),
            "CLI descriptor must use actual public flag spelling: {}",
            spec.name
        );
    }
}

#[test]
fn public_help_localized_tables_and_mcp_discovery_include_timezone_without_hidden_helper() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    for args in [
        vec!["--help"],
        vec!["work-item", "--help"],
        vec!["work-item", "outcome", "--help"],
        vec!["work-item", "usage", "--help"],
        vec!["work-item", "usage", "record", "--help"],
        vec!["work-item", "authorization-manifest", "--help"],
        vec!["work-item", "authorization-manifest", "plan", "--help"],
        vec!["work-item", "authorization-manifest", "review", "--help"],
        vec!["work-item", "authorization-manifest", "start", "--help"],
        vec!["work-item", "authorization-manifest", "check", "--help"],
        vec!["work-item", "authorization-manifest", "outcome", "--help"],
        vec!["work-item", "authorization-manifest", "inspect", "--help"],
        vec!["work-item", "authorization-manifest", "terminate", "--help"],
        vec!["work-item", "authorization-manifest", "ledger", "--help"],
        vec!["audit", "--help"],
        vec!["audit", "query", "--help"],
        vec!["audit", "export", "--help"],
    ] {
        let output = Command::new(binary)
            .args(&args)
            .output()
            .expect("public help");
        assert!(output.status.success(), "{args:?}");
        let help = String::from_utf8(output.stdout).expect("help UTF-8");
        assert!(!help.contains("__composition-supervisor"), "{args:?}");
        if args == ["work-item", "outcome", "--help"] {
            assert!(help.contains("--display-timezone"));
            assert!(help.contains("IANA timezone"));
        }
        if args == ["work-item", "authorization-manifest", "plan", "--help"] {
            assert!(help.contains("--repo"));
            assert!(help.contains("--input"));
        }
    }
    for docs in [
        include_str!("../../../docs/reference/commands.md"),
        include_str!("../../../docs/reference/commands.zh-CN.md"),
        include_str!("../../../docs/reference/commands.ja.md"),
    ] {
        for name in [
            "work_item_outcome",
            "work_item_usage_record",
            "work_item_usage_import",
            "audit_query",
            "displayTimezone",
            "| `display-timezone` |",
            "--display-timezone",
        ] {
            assert!(docs.contains(name), "missing {name}");
        }
        assert!(!docs.contains("| `display_timezone` |"));
        assert!(!docs.contains("__composition-supervisor"));
    }
    let repo = repository();
    cockpit_repository::attach(repo.path()).expect("attach");
    let runtime = current_runtime_context(binary);
    let initialize = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"surface-test","version":"1"}
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(initialize["result"]["serverInfo"]["name"], "ai-cockpit");
    let list = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        repo.path(),
        &runtime,
    );
    let tools = list["result"]["tools"].as_array().expect("tools");
    assert!(
        !tools
            .iter()
            .any(|tool| tool["name"] == "__composition-supervisor")
    );
    for name in ["work_item_outcome", "work_item_usage_record", "audit_query"] {
        assert!(
            tools.iter().any(|tool| tool["name"] == name),
            "missing {name}"
        );
    }
    let outcome = tools
        .iter()
        .find(|tool| tool["name"] == "work_item_outcome")
        .expect("outcome tool");
    assert!(outcome["inputSchema"]["properties"]["displayTimezone"].is_object());
}

fn run_json(binary: &str, repo: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(binary)
        .args(args)
        .args(["--repo"])
        .arg(repo)
        .current_dir(repo)
        .output()
        .expect("run ai-cockpit");
    assert!(
        output.status.success(),
        "args={args:?}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("machine-readable stdout JSON")
}

#[test]
fn cli_outcome_view_uses_protocol_values_for_parsing() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    let accepted = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo.path())
        .args(["--id", "WI-CLI-VIEW-PARSER", "--view", "full"])
        .output()
        .expect("run accepted view");
    let accepted_stderr = String::from_utf8_lossy(&accepted.stderr);
    assert!(
        !accepted_stderr.contains("invalid value") && !accepted_stderr.contains("invalid view"),
        "full must be accepted by the CLI parser: {accepted_stderr}"
    );

    let rejected = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo.path())
        .args(["--id", "WI-CLI-VIEW-PARSER", "--view", "compact"])
        .output()
        .expect("run rejected view");
    let rejected_stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        rejected_stderr.contains("invalid value")
            && rejected_stderr.contains("summary")
            && rejected_stderr.contains("full"),
        "unknown view must fail with protocol-owned values: {rejected_stderr}"
    );
}

#[test]
fn ordinary_outcome_without_coordination_does_not_suggest_dependency_work() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    let id = "WI-NO-COORDINATION";
    cockpit_repository::attach(repo.path()).unwrap();
    let runtime = current_runtime_context(binary);
    cockpit_repository::start_work_item_with_options_and_runtime(
        repo.path(),
        id,
        "show only applicable work",
        "read an ordinary WI without cross-WI participants or dependencies",
        &[".ai/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
        &runtime,
    )
    .unwrap();
    let before = ai_tree(repo.path());
    let coordination_store = repo.path().join(".git/.ai-cockpit/coordination/v1");
    assert!(!coordination_store.exists());
    for (language, section) in [
        ("en", "Cross-WI coordination:"),
        ("zh-CN", "跨 WI 协调:"),
        ("ja", "WI 間調整:"),
    ] {
        let cli = human_cli_output(binary, repo.path(), id, language);
        let response = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"work_item_outcome","arguments":{"workItemId":id,"language":language}
            }}),
            repo.path(),
            &runtime,
        );
        assert_eq!(response["result"]["isError"], false, "{response}");
        let content = &response["result"]["structuredContent"];
        assert_eq!(content["workItemId"], id);
        assert_eq!(
            content["collaboration"]["integrationOwner"],
            serde_json::Value::Null
        );
        for field in [
            "providers",
            "consumers",
            "waitingEdges",
            "blockers",
            "unknowns",
        ] {
            assert_eq!(
                content["collaboration"][field],
                serde_json::json!([]),
                "{field}"
            );
        }
        let mcp = content["humanHandoff"].as_str().unwrap();
        assert_eq!(cli, mcp, "ordinary handoff bytes for {language}");
        assert!(cli.contains(id) && mcp.contains(id));
        for handoff in [cli.as_str(), mcp] {
            assert!(!handoff.contains(section), "{language}: {handoff}");
            assert!(
                !handoff.contains("refresh dependency state before the next dependent action"),
                "{language}: {handoff}"
            );
        }
    }
    assert_eq!(ai_tree(repo.path()), before);
    assert!(!coordination_store.exists());

    fs::create_dir_all(coordination_store.parent().unwrap()).unwrap();
    fs::write(&coordination_store, b"invalid synthetic private store").unwrap();
    let cli = human_cli_output(binary, repo.path(), id, "en");
    assert!(cli.contains("Cross-WI coordination:"));
    assert!(cli.contains("recovery unknowns"));
    let response = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_outcome","arguments":{"workItemId":id,"language":"en"}
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let content = &response["result"]["structuredContent"];
    assert_eq!(content["collaboration"]["state"], "unknown");
    assert!(
        !content["collaboration"]["unknowns"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        content["humanHandoff"]
            .as_str()
            .unwrap()
            .contains("Cross-WI coordination:")
    );
    assert_eq!(
        cli,
        content["humanHandoff"].as_str().unwrap(),
        "coordinated handoff bytes"
    );
    assert_eq!(
        fs::read(&coordination_store).unwrap(),
        b"invalid synthetic private store"
    );
    assert_eq!(ai_tree(repo.path()), before);

    #[cfg(unix)]
    {
        let checkout_admin = repo.path().join(".git");
        let namespace = checkout_admin.join(".ai-cockpit");
        fs::rename(
            &namespace,
            checkout_admin.join("fixture-malformed-namespace"),
        )
        .unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), &namespace).unwrap();
        let aliased = human_cli_output(binary, repo.path(), id, "en");
        assert!(aliased.contains("Cross-WI coordination:"));
        assert!(aliased.contains("recovery unknowns"));
        assert!(!elsewhere.path().join("coordination").exists());
        assert_eq!(ai_tree(repo.path()), before);
    }
}

#[test]
fn outcome_timezone_view_is_shared_by_cli_and_mcp_without_changing_facts() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    cockpit_repository::attach(repo.path()).expect("attach");
    let runtime = current_runtime_context(binary);
    cockpit_repository::start_work_item_with_options_and_runtime(
        repo.path(),
        "WI-OUTCOME-ZONE",
        "show lifecycle time",
        "show a requested IANA view",
        &[".ai/**".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
        &runtime,
    )
    .expect("start");
    let summary_path = repo
        .path()
        .join(".ai/work-items/active/WI-OUTCOME-ZONE.summary.json");
    let original_summary = fs::read(&summary_path).expect("UTC lifecycle source");
    let default = human_cli_output(binary, repo.path(), "WI-OUTCOME-ZONE", "en");
    let cli = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo.path())
        .args([
            "--id",
            "WI-OUTCOME-ZONE",
            "--language",
            "en",
            "--display-timezone",
            "Asia/Tokyo",
        ])
        .output()
        .expect("CLI Tokyo view");
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli = String::from_utf8(cli.stdout).expect("CLI UTF-8");
    assert!(!default.contains("Time zone: Asia/Tokyo"));
    assert!(cli.contains("Time zone: Asia/Tokyo"));
    assert!(cli.contains("+09:00"));
    assert!(cli.contains("finish: unknown"));
    assert!(cli.contains("wall elapsed (includes waiting): unknown"));
    let response = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_outcome","arguments":{
                "workItemId":"WI-OUTCOME-ZONE", "language":"en",
                "displayTimezone":"Asia/Tokyo"
            }
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let mcp_handoff = response["result"]["structuredContent"]["humanHandoff"]
        .as_str()
        .expect("MCP handoff");
    assert_eq!(
        mcp_handoff
            .lines()
            .find(|line| line.starts_with("Time zone:")),
        cli.lines().find(|line| line.starts_with("Time zone:")),
        "the timezone projection must agree across transports"
    );
    let invalid = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo.path())
        .args([
            "--id",
            "WI-OUTCOME-ZONE",
            "--display-timezone",
            "Invalid/Zone",
        ])
        .output()
        .expect("invalid zone");
    assert!(!invalid.status.success());
    assert_eq!(
        fs::read(summary_path).expect("unchanged UTC facts"),
        original_summary
    );
}

fn current_runtime_context(binary: &str) -> cockpit_protocol::RuntimeContext {
    let bytes = fs::read(binary).expect("read runtime binary");
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
        .parse::<cockpit_core::Digest>()
        .expect("valid digest");
    cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: digest,
    }
}

fn ai_tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn collect(root: &Path, path: &Path, entries: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).expect("AI state directory") {
            let entry = entry.expect("AI state entry");
            let path = entry.path();
            if entry.file_type().expect("AI state file type").is_dir() {
                collect(root, &path, entries);
            } else {
                entries.insert(
                    path.strip_prefix(root)
                        .expect("AI state path")
                        .to_path_buf(),
                    fs::read(&path).expect("AI state bytes"),
                );
            }
        }
    }
    let mut entries = BTreeMap::new();
    collect(root, &root.join(".ai"), &mut entries);
    entries
}

#[test]
fn cli_and_mcp_preflight_share_one_idempotent_work_item_state_transition() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    for first_surface in ["cli", "mcp"] {
        let repo = repository();
        cockpit_repository::attach(repo.path()).expect("attach synthetic repository");
        let runtime = current_runtime_context(binary);
        let work_item_id = "WI-CLI-MCP-PREFLIGHT";
        cockpit_repository::start_work_item_with_options(
            repo.path(),
            work_item_id,
            "record a local preflight decision",
            "keep CLI and MCP state behavior aligned",
            &["README.md".into()],
            &cockpit_repository::WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["preflight is repeatable across adapters".into()],
                verification_commands: vec!["git diff --check".into()],
                ..Default::default()
            },
        )
        .expect("start synthetic Work Item");
        let contract = format!(".ai/work-items/active/{work_item_id}.contract.json");
        let summary = format!(".ai/work-items/active/{work_item_id}.summary.json");
        let invoke = |surface: &str| {
            if surface == "cli" {
                run_json(binary, repo.path(), &["preflight", "--contract", &contract])
            } else {
                let response = cockpit_mcp::handle_request_for_repo(
                    &serde_json::json!({
                        "jsonrpc":"2.0",
                        "id":1,
                        "method":"tools/call",
                        "params":{"name":"preflight","arguments":{"contract":contract}}
                    }),
                    repo.path(),
                    &runtime,
                );
                assert_eq!(response["result"]["isError"], false, "{response}");
                response["result"]["structuredContent"].clone()
            }
        };
        let first = invoke(first_surface);
        assert!(first["state"].as_str().is_some());
        assert!(first["changedPaths"].as_array().is_some());
        assert!(
            first["changedPaths"]
                .as_array()
                .expect("changed paths")
                .iter()
                .any(|path| path.as_str() == Some(summary.as_str()))
        );
        let state_after_first = ai_tree(repo.path());
        let second_surface = if first_surface == "cli" { "mcp" } else { "cli" };
        let second = invoke(second_surface);
        let mut first_decision = first.clone();
        let first_object = first_decision
            .as_object_mut()
            .expect("preflight result object");
        first_object.remove("changedPaths");
        first_object.remove("actionAdmission");
        let mut second_decision = second.clone();
        let second_object = second_decision
            .as_object_mut()
            .expect("preflight result object");
        second_object.remove("changedPaths");
        second_object.remove("actionAdmission");
        assert_eq!(first_decision, second_decision);
        assert_eq!(first["actionAdmission"], second["actionAdmission"]);
        assert_eq!(second["changedPaths"], serde_json::json!([]));
        assert_eq!(ai_tree(repo.path()), state_after_first);
    }
}

#[test]
fn scope_membership_is_shared_by_cli_mcp_and_verification() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let runtime = current_runtime_context(binary);
    let id = "WI-SCOPE-MEMBERSHIP";
    let contract = format!(".ai/work-items/active/{id}.contract.json");
    for (scope, excluded, changed, blocker) in [
        ("*", "", "nested/example.txt", Some("scope_exceeded")),
        ("*", "", "example.txt", None),
        ("**", "*", "nested/example.txt", None),
        ("**", "*", "example.txt", Some("out_of_scope_changed")),
    ] {
        let mut verdicts = Vec::new();
        for surface in ["cli", "mcp"] {
            let repo = repository();
            let root = repo.path();
            cockpit_repository::attach(root).expect("attach synthetic repository");
            let mut start = vec![
                "start",
                "--deliverable",
                "repository_work",
                "--id",
                id,
                "--intent",
                "Check declared path scope",
                "--goal",
                "Use one scope decision across real entry points",
                "--scope",
                scope,
                "--authority",
                "authorized",
                "--acceptance",
                "Preflight and verification use the same scope",
                "--verification",
                "git diff --check",
                "--prepare",
            ];
            if !excluded.is_empty() {
                start.extend(["--out-of-scope", excluded]);
            }
            let context = run_json(binary, root, &start);
            assert_eq!(context["state"], "checkpointed", "{context}");
            let changed_path = root.join(changed);
            fs::create_dir_all(changed_path.parent().expect("parent")).expect("create fixture");
            fs::write(changed_path, "synthetic change\n").expect("write fixture");
            assert!(
                Command::new("git")
                    .current_dir(root)
                    .args(["add", "--", changed])
                    .status()
                    .expect("stage fixture")
                    .success()
            );
            assert!(
                Command::new("git")
                    .current_dir(root)
                    .args([
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=fixture@example.invalid",
                        "commit",
                        "-qm",
                        "commit synthetic candidate",
                    ])
                    .status()
                    .expect("commit synthetic candidate")
                    .success()
            );
            let cli = if surface == "cli" {
                run_json(binary, root, &["preflight", "--contract", &contract])
            } else {
                let rpc = cockpit_mcp::handle_request_for_repo(
                    &serde_json::json!({
                        "jsonrpc":"2.0",
                        "id":1,
                        "method":"tools/call",
                        "params":{"name":"preflight","arguments":{"contract":contract}}
                    }),
                    root,
                    &runtime,
                );
                assert_eq!(rpc["result"]["isError"], false, "{rpc}");
                rpc["result"]["structuredContent"].clone()
            };
            assert!(
                !cli["material_manifest_digest"].is_null(),
                "both fixtures must present committed candidate material: {cli}"
            );
            verdicts.push((cli["state"].clone(), cli["blockers"].clone()));
            for reason in ["scope_exceeded", "out_of_scope_changed"] {
                assert_eq!(
                    cli["blockers"]
                        .as_array()
                        .expect("blockers")
                        .iter()
                        .any(|v| v == reason),
                    blocker == Some(reason),
                    "scope={scope} exclusion={excluded} path={changed}: {cli}"
                );
            }
            let verification = Command::new(binary)
                .current_dir(root)
                .args(["verify", "--work-item", id, "--plan-only", "--repo"])
                .arg(root)
                .output()
                .expect("plan real verification");
            let plan: serde_json::Value = serde_json::from_slice(&verification.stdout)
                .unwrap_or_else(|_| {
                    panic!(
                        "plan response: {}",
                        String::from_utf8_lossy(&verification.stderr)
                    )
                });
            if blocker.is_some() {
                assert!(!verification.status.success(), "{plan}");
                assert_eq!(plan["gate"], "verification_preconditions", "{plan}");
            } else {
                assert!(verification.status.success(), "{plan}");
                assert_eq!(plan["state"], "planned", "{plan}");
            }
        }
        assert_eq!(
            verdicts[0], verdicts[1],
            "scope={scope} excluded={excluded} changed={changed}"
        );
    }
}

#[test]
fn explicit_batch_authorization_manifest_has_cli_mcp_parity() {
    assert_batch_authorization_cli_mcp_parity(BatchParityCase::Lifecycle);
}

#[test]
fn mcp_batch_start_and_check_respect_parent_authority_without_writing_after_withdrawal() {
    assert_batch_authorization_cli_mcp_parity(BatchParityCase::ParentWithdrawal);
}

#[test]
fn mcp_batch_outcome_records_and_replays_only_the_exact_reserved_member_attempt() {
    assert_batch_authorization_cli_mcp_parity(BatchParityCase::Outcome);
}

#[test]
fn mcp_batch_ledger_observes_committed_state_without_waiting_for_or_repairing_writers() {
    assert_batch_authorization_cli_mcp_parity(BatchParityCase::LedgerRead);
}

#[derive(Clone, Copy)]
enum BatchParityCase {
    Lifecycle,
    ParentWithdrawal,
    Outcome,
    LedgerRead,
}

fn batch_ledger_fixture_files(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.insert(path.clone(), None);
            files.extend(batch_ledger_fixture_files(&path));
        } else {
            files.insert(path.clone(), Some(fs::read(&path).unwrap()));
        }
    }
    files
}

fn assert_batch_authorization_cli_mcp_parity(case: BatchParityCase) {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    cockpit_repository::attach(repo.path()).expect("attach repository");
    let runtime = current_runtime_context(binary);
    let work_item_id = "WI-CLI-MCP-BATCH";
    let actor = "agent:batch-worker";
    let authority_source = "conversation:batch-owner-selected-WI-CLI-MCP-BATCH";
    let sibling_id = "WI-CLI-MCP-BATCH-SIBLING";
    let sibling_actor = "agent:batch-worker-sibling";
    let sibling_authority_source = "conversation:batch-owner-selected-WI-CLI-MCP-BATCH-SIBLING";
    let add_member = |work_item_id: &str, actor: &str, authority_source: &str, scope: &str| {
        let policy = cockpit_protocol::TaskAuthorizationPolicy {
            schema_version: 1,
            agent_actor: actor.into(),
            authority_source: authority_source.into(),
            allowed_actions: vec!["run_verification".into()],
            closeout_actions: Vec::new(),
            expires_at: Some("2099-01-01T00:00:00Z".into()),
            public_target: None,
        };
        cockpit_repository::start_work_item_with_options(
            repo.path(),
            work_item_id,
            "prepare one explicit batch member",
            "exercise CLI and MCP batch lifecycle parity",
            &[scope.into()],
            &cockpit_repository::WorkItemStartOptions {
                task_authorization: Some(policy),
                authority: "authorized".into(),
                acceptance_criteria: vec![
                    "only the exact member and its finite budget are recorded".into(),
                ],
                verification_commands: vec!["git diff --check".into()],
                ..Default::default()
            },
        )
        .expect("start bounded member");
        let contract_path = repo.path().join(format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        ));
        cockpit_repository::preflight_work_item_with_runtime_report(
            repo.path(),
            &contract_path,
            &runtime,
        )
        .expect("preflight member policy");
        let contract: serde_json::Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("member Contract"))
                .expect("Contract JSON");
        let summary: serde_json::Value = serde_json::from_slice(
            &fs::read(
                repo.path()
                    .join(format!(".ai/work-items/active/{work_item_id}.summary.json")),
            )
            .expect("member Summary"),
        )
        .expect("Summary JSON");
        cockpit_repository::record_work_item_governance_controls_with_runtime(
            repo.path(),
            work_item_id,
            &serde_json::json!({"decisionEvidence":{
                "schemaVersion":1,
                "decisionId":"contract-preflight-review",
                "decision":"confirm_review",
                "workItemId":work_item_id,
                "repositoryId":cockpit_repository::repository_id(repo.path()),
                "contractDigest":cockpit_protocol::digest_json(&contract).expect("Contract digest"),
                "preflightDecisionDigest":summary["preflightDecisionDigest"],
                "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
                "recordedAt":"2026-10-27T00:00:00Z",
                "recordedBy":"agent:test-recorder",
                "reason":"synthetic isolated member owner confirmation"
            }}),
            &runtime,
        )
        .expect("confirm exact member policy in isolated fixture");
    };
    add_member(work_item_id, actor, authority_source, "README.md");
    if matches!(case, BatchParityCase::Outcome) {
        add_member(
            sibling_id,
            sibling_actor,
            sibling_authority_source,
            "sibling.txt",
        );
    }

    let make_input = |value: &serde_json::Value| {
        let file = tempfile::NamedTempFile::new().expect("temporary request file");
        fs::write(
            file.path(),
            serde_json::to_vec(value).expect("request JSON"),
        )
        .expect("write request JSON");
        file
    };
    let batch_member = |id| {
        serde_json::json!({
            "workItemId":id,
            "actions":["run_verification"],
            "expiresAt":"2098-01-01T00:00:00Z",
            "budget":{"startQuota":1,"retryBudgetByCheck":{"git diff --check":1}}
        })
    };
    let mut members = vec![batch_member(work_item_id)];
    if matches!(case, BatchParityCase::Outcome) {
        members.push(batch_member(sibling_id));
    }
    let request = serde_json::json!({
        "schemaVersion":1,
        "repositoryId":cockpit_repository::repository_id(repo.path()),
        "members":members
    });
    let request_file = make_input(&request);
    let cli_plan = Command::new(binary)
        .args(["work-item", "authorization-manifest", "plan", "--repo"])
        .arg(repo.path())
        .args(["--input"])
        .arg(request_file.path())
        .output()
        .expect("CLI manifest plan");
    assert!(
        cli_plan.status.success(),
        "CLI plan failed: {}",
        String::from_utf8_lossy(&cli_plan.stderr)
    );
    let cli_manifest: serde_json::Value =
        serde_json::from_slice(&cli_plan.stdout).expect("CLI manifest JSON");
    let mcp_plan = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_authorization_manifest_plan","arguments":{"request":request}
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(mcp_plan["result"]["isError"], false, "{mcp_plan}");
    let mcp_manifest = &mcp_plan["result"]["structuredContent"];
    assert_eq!(
        cli_manifest, *mcp_manifest,
        "canonical member manifest differs"
    );
    let manifest_digest = cli_manifest["manifestDigest"]
        .as_str()
        .expect("manifest digest");

    let manifest_file = make_input(&cli_manifest);
    let review = serde_json::json!({
        "schemaVersion":1,
        "repositoryId":cli_manifest["repositoryId"],
        "manifestDigest":manifest_digest,
        "decision":"confirm_review",
        "reviewerActor":"human:fixture-owner",
        "authoritySource":"conversation:owner-confirmed-exact-batch",
        "recordedAt":"2026-10-27T00:01:00Z",
        "reason":"confirm this exact member, action, destination, and finite budget"
    });
    let record_review = |decision: &serde_json::Value| {
        cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
                "name":"work_item_authorization_manifest_review","arguments":{
                    "manifest":cli_manifest,
                    "review":decision
                }
            }}),
            repo.path(),
            &runtime,
        )
    };
    let before_review = ai_tree(repo.path());
    let mut stale = review.clone();
    stale["manifestDigest"] = serde_json::json!(cockpit_core::Digest::sha256_bytes(
        b"synthetic stale manifest"
    ));
    let mut foreign = review.clone();
    foreign["repositoryId"] = serde_json::json!("synthetic-foreign-repository");
    for decision in [stale, foreign] {
        let denial = record_review(&decision);
        assert_eq!(denial["result"]["isError"], true, "{denial}");
        let message = denial["result"]["content"][0]["text"]
            .as_str()
            .expect("native review denial");
        assert!(
            message.contains(
                "task authorization batch review claim does not confirm this exact manifest"
            ),
            "{denial}"
        );
    }
    assert_eq!(
        ai_tree(repo.path()),
        before_review,
        "no invalid decision can publish"
    );

    let mcp_review = record_review(&review);
    assert_eq!(mcp_review["result"]["isError"], false, "{mcp_review}");
    let mcp_receipt = &mcp_review["result"]["structuredContent"];
    assert_eq!(mcp_receipt["review"], review);
    assert_eq!(mcp_receipt["manifest"], cli_manifest);
    let after_publication = ai_tree(repo.path());
    assert_ne!(
        before_review, after_publication,
        "first MCP call must persist evidence"
    );
    let review_file = make_input(&review);
    let cli_review = Command::new(binary)
        .args(["work-item", "authorization-manifest", "review", "--repo"])
        .arg(repo.path())
        .args(["--manifest"])
        .arg(manifest_file.path())
        .args(["--review"])
        .arg(review_file.path())
        .output()
        .expect("CLI exact manifest review replay");
    assert!(
        cli_review.status.success(),
        "CLI review failed: {}",
        String::from_utf8_lossy(&cli_review.stderr)
    );
    let cli_receipt: serde_json::Value =
        serde_json::from_slice(&cli_review.stdout).expect("CLI receipt JSON");
    assert_eq!(
        &cli_receipt, mcp_receipt,
        "CLI must replay the exact MCP receipt"
    );

    let mut conflicting = review.clone();
    conflicting["reason"] = serde_json::json!("a different synthetic decision payload");
    let denial = record_review(&conflicting);
    assert_eq!(denial["result"]["isError"], true, "{denial}");
    let message = denial["result"]["content"][0]["text"]
        .as_str()
        .expect("native conflicting decision denial");
    assert!(
        message
            .contains("task_authorization_batch_manifest_already_reviewed_with_different_decision"),
        "{denial}"
    );
    assert_eq!(
        ai_tree(repo.path()),
        after_publication,
        "replay cannot rewrite the decision"
    );

    let member_caller = serde_json::json!({
        "schemaVersion":1,
        "actor":actor,
        "authoritySource":authority_source,
        "assurance":"self_declared"
    });
    let start_request = serde_json::json!({
        "schemaVersion":1,
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id,
        "operationId":"parity-check-run",
        "action":"run_verification",
        "caller":member_caller
    });
    let mcp_batch = |tool: &str, arguments: serde_json::Value| {
        cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{
                "name":tool,"arguments":arguments
            }}),
            repo.path(),
            &runtime,
        )
    };
    let mcp_start = mcp_batch(
        "work_item_authorization_batch_start",
        serde_json::json!({"request":start_request}),
    );
    assert_eq!(mcp_start["result"]["isError"], false, "{mcp_start}");
    let mcp_start_event = &mcp_start["result"]["structuredContent"];
    assert_eq!(mcp_start_event["kind"], "start_reserved");

    let start_file = make_input(&start_request);
    let cli_start = Command::new(binary)
        .args(["work-item", "authorization-manifest", "start", "--repo"])
        .arg(repo.path())
        .args(["--input"])
        .arg(start_file.path())
        .output()
        .expect("CLI batch start");
    assert!(
        cli_start.status.success(),
        "CLI start failed: {}",
        String::from_utf8_lossy(&cli_start.stderr)
    );
    let cli_start_event: serde_json::Value =
        serde_json::from_slice(&cli_start.stdout).expect("CLI start event");
    assert_eq!(&cli_start_event, mcp_start_event, "exact CLI replay");
    let ledger_args = serde_json::json!({
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id
    });
    let mcp_ledger = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name":"work_item_authorization_batch_ledger","arguments":ledger_args
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(mcp_ledger["result"]["isError"], false, "{mcp_ledger}");
    assert_eq!(
        mcp_ledger["result"]["structuredContent"]["events"][0],
        cli_start_event
    );

    if matches!(case, BatchParityCase::LedgerRead) {
        let read_ledger = || {
            cockpit_mcp::handle_request_for_repo(
                &serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
                    "name":"work_item_authorization_batch_ledger","arguments":ledger_args
                }}),
                repo.path(),
                &runtime,
            )
        };
        let lock_dir = repo.path().join(".ai/locks");
        let lock_path = lock_dir.join(format!("{work_item_id}.lifecycle.lock"));
        let fence = lock_dir.join(format!("{work_item_id}.verification-pending"));
        let files = || batch_ledger_fixture_files(&repo.path().join(".ai"));
        let initial = files();
        let writer = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .unwrap();
        writer.lock().unwrap();
        let busy = std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            let read = &read_ledger;
            let reader = scope.spawn(move || tx.send(read()).unwrap());
            let result = rx.recv_timeout(std::time::Duration::from_secs(3));
            writer.unlock().unwrap();
            reader.join().unwrap();
            result.expect("ledger must answer before the writer releases its lock")
        });
        assert_eq!(busy["result"]["isError"], true, "{busy:#}");
        assert!(
            busy.to_string().contains("verification_publication_busy"),
            "{busy:#}"
        );
        assert_eq!(files(), initial);

        fs::write(&fence, b"").unwrap();
        let pending_files = files();
        let pending = read_ledger();
        assert_eq!(pending["result"]["isError"], true, "{pending:#}");
        assert!(
            pending
                .to_string()
                .contains("verification_publication_incomplete"),
            "{pending:#}"
        );
        assert_eq!(files(), pending_files);
        fs::remove_file(&fence).unwrap();

        let current = read_ledger();
        assert_eq!(current, mcp_ledger, "{current:#}");
        assert_eq!(files(), initial);

        fs::remove_file(lock_path).unwrap();
        let missing_lock_files = files();
        let missing_lock = read_ledger();
        assert_eq!(missing_lock["result"]["isError"], true, "{missing_lock:#}");
        assert!(
            missing_lock
                .to_string()
                .contains("batch_ledger_committed_read_lock_missing"),
            "{missing_lock:#}"
        );
        assert_eq!(files(), missing_lock_files);
        return;
    }

    let check_request = serde_json::json!({
        "schemaVersion":1,
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id,
        "operationId":"parity-check-run",
        "checkId":"git diff --check",
        "caller":member_caller
    });
    let mcp_check = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"work_item_authorization_batch_check","arguments":{"request":check_request}
        }}),
        repo.path(),
        &runtime,
    );
    assert_eq!(mcp_check["result"]["isError"], false, "{mcp_check}");
    assert_eq!(mcp_check["result"]["structuredContent"]["attempt"], 1);

    if matches!(case, BatchParityCase::ParentWithdrawal) {
        let status = cockpit_repository::work_item_status_snapshot_with_runtime(
            repo.path(),
            work_item_id,
            &runtime,
        )
        .expect("active parent grant");
        let status = serde_json::to_value(status).expect("serialize parent grant");
        let parent_grant = status["taskAuthorization"]["grantId"]
            .as_str()
            .expect("exact parent grant ID");
        cockpit_repository::record_work_item_governance_controls_with_runtime(
            repo.path(),
            work_item_id,
            &serde_json::json!({"taskAuthorizationTermination":{
                "schemaVersion":1,
                "grantId":parent_grant,
                "decision":"withdrawn",
                "caller":member_caller,
                "reason":"withdraw the exact synthetic parent grant"
            }}),
            &runtime,
        )
        .expect("withdraw the parent, not just the batch member");

        let ledger = || {
            let response = mcp_batch("work_item_authorization_batch_ledger", ledger_args.clone());
            assert_eq!(response["result"]["isError"], false, "{response}");
            response["result"]["structuredContent"].clone()
        };
        let ledger_before = ledger();
        assert_eq!(ledger_before["authorizationState"], "parent_withdrawn");
        assert_eq!(
            ledger_before["events"],
            serde_json::json!([mcp_start_event, mcp_check["result"]["structuredContent"]])
        );
        let ai_before = ai_tree(repo.path());
        let mut fresh_start = start_request.clone();
        fresh_start["operationId"] = serde_json::json!("withdrawn-new-operation");
        for (tool, request) in [
            ("work_item_authorization_batch_start", start_request),
            ("work_item_authorization_batch_start", fresh_start),
            ("work_item_authorization_batch_check", check_request),
        ] {
            let denial = mcp_batch(tool, serde_json::json!({"request":request}));
            assert_eq!(denial["result"]["isError"], true, "{denial}");
            let message = denial["result"]["content"][0]["text"]
                .as_str()
                .expect("native MCP denial");
            assert!(
                message.contains("task_authorization_batch_member_parent_withdrawn"),
                "{tool}: {denial}"
            );
        }
        assert_eq!(
            ai_tree(repo.path()),
            ai_before,
            "denial must not write AI state"
        );
        assert_eq!(ledger(), ledger_before, "denial must not change the ledger");
        return;
    }

    let unknown_outcome = serde_json::json!({
        "schemaVersion":1,
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id,
        "operationId":"parity-check-run",
        "checkId":"git diff --check",
        "attempt":1,
        "outcome":"unknown",
        "evidenceRef":"local:interrupted-check",
        "evidenceDigest":cockpit_core::Digest::sha256_bytes(b"interrupted result"),
        "reason":"the check process exited before its result was observed",
        "caller":member_caller
    });
    let record_outcome = |request: &serde_json::Value| {
        mcp_batch(
            "work_item_authorization_batch_outcome",
            serde_json::json!({"request":request}),
        )
    };
    let mcp_recorded = if matches!(case, BatchParityCase::Outcome) {
        let sibling_caller = serde_json::json!({
            "schemaVersion":1,
            "actor":sibling_actor,
            "authoritySource":sibling_authority_source,
            "assurance":"self_declared"
        });
        let mut sibling_start = start_request.clone();
        sibling_start["workItemId"] = serde_json::json!(sibling_id);
        sibling_start["caller"] = sibling_caller.clone();
        let sibling_start = mcp_batch(
            "work_item_authorization_batch_start",
            serde_json::json!({"request":sibling_start}),
        );
        assert_eq!(sibling_start["result"]["isError"], false, "{sibling_start}");
        let sibling_ledger = || {
            let response = mcp_batch(
                "work_item_authorization_batch_ledger",
                serde_json::json!({"manifestDigest":manifest_digest,"workItemId":sibling_id}),
            );
            assert_eq!(response["result"]["isError"], false, "{response}");
            response["result"]["structuredContent"].clone()
        };
        let sibling_before = sibling_ledger();
        let recorded = record_outcome(&unknown_outcome);
        assert_eq!(recorded["result"]["isError"], false, "{recorded}");
        let event = recorded["result"]["structuredContent"].clone();
        assert_eq!(event["kind"], "check_outcome_recorded");
        for field in [
            "manifestDigest",
            "workItemId",
            "operationId",
            "checkId",
            "attempt",
            "outcome",
            "evidenceRef",
            "evidenceDigest",
        ] {
            assert_eq!(event[field], unknown_outcome[field], "{field}");
        }
        assert_eq!(
            sibling_ledger(),
            sibling_before,
            "publication is member-local"
        );

        let before = ai_tree(repo.path());
        let replay = record_outcome(&unknown_outcome);
        assert_eq!(replay["result"]["isError"], false, "{replay}");
        assert_eq!(
            replay["result"]["structuredContent"], event,
            "exact MCP replay"
        );
        let mut changed = unknown_outcome.clone();
        changed["reason"] = serde_json::json!("different synthetic outcome evidence reason");
        let mut cross_member = unknown_outcome.clone();
        cross_member["workItemId"] = serde_json::json!(sibling_id);
        let mut unreserved = cross_member.clone();
        unreserved["caller"] = sibling_caller;
        for (request, code) in [
            (changed, "task_authorization_batch_attempt_result_conflict"),
            (cross_member, "task_authorization_batch_caller_mismatch"),
            (unreserved, "task_authorization_batch_attempt_not_reserved"),
        ] {
            let denied = record_outcome(&request);
            assert_eq!(denied["result"]["isError"], true, "{denied}");
            assert!(
                denied["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains(code),
                "{denied}"
            );
        }
        assert_eq!(
            ai_tree(repo.path()),
            before,
            "replay and denials must not write"
        );
        assert_eq!(
            sibling_ledger(),
            sibling_before,
            "denial cannot change sibling"
        );
        Some(event)
    } else {
        None
    };
    let outcome_file = make_input(&unknown_outcome);
    let cli_unknown = Command::new(binary)
        .args(["work-item", "authorization-manifest", "outcome", "--repo"])
        .arg(repo.path())
        .args(["--input"])
        .arg(outcome_file.path())
        .output()
        .expect("CLI uncertain result record");
    assert!(
        cli_unknown.status.success(),
        "CLI unknown result failed: {}",
        String::from_utf8_lossy(&cli_unknown.stderr)
    );
    if let Some(event) = mcp_recorded {
        let cli_event: serde_json::Value =
            serde_json::from_slice(&cli_unknown.stdout).expect("CLI outcome replay JSON");
        assert_eq!(
            cli_event, event,
            "exact CLI replay of first MCP publication"
        );
        let response = mcp_batch("work_item_authorization_batch_ledger", ledger_args);
        assert_eq!(response["result"]["isError"], false, "{response}");
        assert_eq!(
            response["result"]["structuredContent"]["events"],
            serde_json::json!([
                mcp_start_event,
                mcp_check["result"]["structuredContent"],
                event
            ])
        );
        return;
    }
    let retry_file = make_input(&check_request);
    let blocked_retry = Command::new(binary)
        .args(["work-item", "authorization-manifest", "check", "--repo"])
        .arg(repo.path())
        .args(["--input"])
        .arg(retry_file.path())
        .output()
        .expect("CLI blocked retry");
    assert!(!blocked_retry.status.success());
    assert!(
        String::from_utf8_lossy(&blocked_retry.stderr)
            .contains("uncertain_outcome_requires_inspection")
    );

    let inspection_request = serde_json::json!({
        "schemaVersion":1,
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id,
        "operationId":"parity-check-run",
        "checkId":"git diff --check",
        "attempt":1,
        "inspectedOutcome":"not_started",
        "evidenceRef":"local:process-inspection",
        "evidenceDigest":cockpit_core::Digest::sha256_bytes(b"verified no process effect"),
        "reason":"inspection confirms the check never started",
        "caller":member_caller
    });
    let inspect = |request: &serde_json::Value| {
        mcp_batch(
            "work_item_authorization_batch_inspect",
            serde_json::json!({"request":request}),
        )
    };
    let mcp_inspection = inspect(&inspection_request);
    assert_eq!(
        mcp_inspection["result"]["isError"], false,
        "{mcp_inspection}"
    );
    let inspected = &mcp_inspection["result"]["structuredContent"];
    assert_eq!(inspected["kind"], "check_outcome_inspected");
    assert_eq!(inspected["outcome"], "not_started");
    for field in [
        "manifestDigest",
        "workItemId",
        "operationId",
        "checkId",
        "attempt",
        "evidenceRef",
        "evidenceDigest",
        "reason",
    ] {
        assert_eq!(inspected[field], inspection_request[field], "{field}");
    }

    let after_inspection = ai_tree(repo.path());
    let replay = inspect(&inspection_request);
    assert_eq!(replay["result"]["isError"], false, "{replay}");
    assert_eq!(&replay["result"]["structuredContent"], inspected);

    let mut conflict = inspection_request.clone();
    conflict["evidenceDigest"] = serde_json::json!(cockpit_core::Digest::sha256_bytes(
        b"other synthetic inspection evidence"
    ));
    let mut unreserved = inspection_request.clone();
    unreserved["attempt"] = serde_json::json!(2);
    for (request, code) in [
        (
            conflict,
            "task_authorization_batch_attempt_is_not_uncertain",
        ),
        (unreserved, "task_authorization_batch_attempt_not_reserved"),
    ] {
        let denial = inspect(&request);
        assert_eq!(denial["result"]["isError"], true, "{denial}");
        assert!(
            denial["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains(code),
            "{denial}"
        );
    }
    assert_eq!(
        ai_tree(repo.path()),
        after_inspection,
        "only the first exact inspection writes"
    );

    let retry = Command::new(binary)
        .args(["work-item", "authorization-manifest", "check", "--repo"])
        .arg(repo.path())
        .args(["--input"])
        .arg(retry_file.path())
        .output()
        .expect("CLI admitted retry after inspection");
    assert!(
        retry.status.success(),
        "CLI retry failed: {}",
        String::from_utf8_lossy(&retry.stderr)
    );
    let retry_event: serde_json::Value =
        serde_json::from_slice(&retry.stdout).expect("retry event");
    assert_eq!(retry_event["attempt"], 2);

    let termination = serde_json::json!({
        "schemaVersion":1,
        "manifestDigest":manifest_digest,
        "workItemId":work_item_id,
        "decision":"withdrawn",
        "caller":member_caller,
        "reason":"fixture member authority is no longer required"
    });
    let terminate = |request: &serde_json::Value| {
        mcp_batch(
            "work_item_authorization_batch_terminate",
            serde_json::json!({"request":request}),
        )
    };
    let mcp_termination = terminate(&termination);
    assert_eq!(
        mcp_termination["result"]["isError"], false,
        "{mcp_termination}"
    );
    let terminal = &mcp_termination["result"]["structuredContent"];
    assert_eq!(terminal["kind"], "terminated");
    assert_eq!(terminal["workItemId"], work_item_id);
    assert_eq!(terminal["action"], "withdrawn");
    let after_termination = ai_tree(repo.path());
    let duplicate = terminate(&termination);
    assert_eq!(duplicate["result"]["isError"], false, "{duplicate}");
    assert_eq!(&duplicate["result"]["structuredContent"], terminal);

    let mut amended_reason = termination.clone();
    amended_reason["reason"] = serde_json::json!("a different synthetic reason");
    let mut amended_decision = termination.clone();
    amended_decision["decision"] = serde_json::json!("completed");
    let mut foreign = termination.clone();
    foreign["caller"]["actor"] = serde_json::json!("agent:not-the-member");
    for (request, code) in [
        (
            amended_reason,
            "task_authorization_batch_termination_conflict",
        ),
        (
            amended_decision,
            "task_authorization_batch_termination_conflict",
        ),
        (foreign, "task_authorization_batch_caller_mismatch"),
    ] {
        let denial = terminate(&request);
        assert_eq!(denial["result"]["isError"], true, "{denial}");
        assert!(
            denial["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains(code),
            "{denial}"
        );
    }
    assert_eq!(
        ai_tree(repo.path()),
        after_termination,
        "only the first MCP termination writes"
    );
    let cli_ledger = Command::new(binary)
        .args(["work-item", "authorization-manifest", "ledger", "--repo"])
        .arg(repo.path())
        .args([
            "--manifest-digest",
            manifest_digest,
            "--work-item-id",
            work_item_id,
        ])
        .output()
        .expect("CLI member ledger");
    assert!(
        cli_ledger.status.success(),
        "CLI ledger failed: {}",
        String::from_utf8_lossy(&cli_ledger.stderr)
    );
    let cli_ledger: serde_json::Value =
        serde_json::from_slice(&cli_ledger.stdout).expect("CLI ledger JSON");
    assert_eq!(cli_ledger["authorizationState"], "withdrawn");
    assert_eq!(cli_ledger["events"].as_array().expect("events").len(), 6);
    assert_eq!(&cli_ledger["events"][5], terminal);
}

fn human_cli_output(binary: &str, repo: &Path, id: &str, language: &str) -> String {
    let output = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo)
        .args(["--id", id])
        .env("AI_COCKPIT_LANGUAGE", language)
        .output()
        .expect("cli human outcome");
    assert!(
        output.status.success(),
        "language={language}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("human CLI UTF-8")
}

fn continuity_section<'a>(handoff: &'a str, heading: &str) -> &'a str {
    let start = handoff
        .find(heading)
        .expect("continuity heading is present");
    let tail = &handoff[start..];
    let end = [
        "\nCross-WI coordination:",
        "\n跨 WI 协调:",
        "\nCross-WI coordination",
        "\nWI 間調整:",
    ]
    .iter()
    .filter_map(|marker| tail.find(marker))
    .min()
    .unwrap_or(tail.len());
    &tail[..end]
}

fn human_semantic_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| {
            line.starts_with("Outcome:")
                || line.starts_with("- Verification:")
                || line.starts_with("- 验证状态:")
                || line.starts_with("- 検証状態:")
                || line.starts_with("- Lifecycle:")
                || line.starts_with("- 生命周期状态:")
                || line.starts_with("- ライフサイクル状態:")
                || line.starts_with("- Human decision:")
                || line.starts_with("- 人工决定状态:")
                || line.starts_with("- 人間の判断状態:")
                || line.starts_with("- Governance signal:")
                || line.starts_with("- 治理信号:")
                || line.starts_with("- ガバナンスシグナル:")
                || line.starts_with("Human next step")
                || line.starts_with("人的下一步")
                || line.starts_with("人間の次のアクション")
        })
        .collect()
}

fn human_semantic_tokens(text: &str, language: &str) -> BTreeSet<&'static str> {
    let mut tokens = BTreeSet::new();
    let contains_any = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if text.starts_with("Outcome:") {
        tokens.insert("outcome_marker");
    }
    if contains_any(&["Verification:", "验证状态:", "検証状態:"]) {
        tokens.insert("verification_state");
    }
    if contains_any(&[
        "acceptance evidence",
        "受入れ evidence",
        "受入 evidence",
        "验收证据",
    ]) {
        tokens.insert("acceptance_gap");
    }
    if contains_any(&[
        "intent alignment",
        "intent-alignment",
        "意図",
        "意図の整合",
        "意图对齐",
    ]) {
        tokens.insert("intent_gap");
    }
    if contains_any(&["authorization", "権限", "授权"]) {
        tokens.insert("authorization_scope");
    }
    if contains_any(&["finalization", "finalization", "收尾", "終結"]) {
        tokens.insert("finalization");
    }
    if contains_any(&["Human next step", "人的下一步", "人間の次のアクション"]) {
        tokens.insert("next_action");
    }
    if language == "ja" && text.contains("人間の判断状態:") {
        tokens.insert("localized_human_decision_label");
    }
    tokens
}

fn registry_semantic_tokens(check_id: &str) -> Vec<String> {
    let matrix: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/reference/collaboration-scenario-matrix.json"
    ))
    .expect("scenario matrix JSON");
    matrix["executableCheckRegistry"][check_id]["expectedSemantics"]["semanticTokens"]
        .as_array()
        .unwrap_or_else(|| panic!("{check_id} semanticTokens missing"))
        .iter()
        .map(|token| token.as_str().expect("semantic token string").to_owned())
        .collect()
}

#[test]
fn cli_subprocess_and_mcp_handler_agree_on_the_same_outcome() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let id = "WI-CLI-MCP-PARITY";
    let repo = repository();

    run_json(binary, repo.path(), &["attach"]);
    run_json(
        binary,
        repo.path(),
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "prove CLI and MCP agree on the same Outcome for the same repository and Work Item",
            "--goal",
            "a cross-entry-point regression is caught automatically instead of relying on manual review",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: CLI stdout outcome and MCP structuredContent.outcome are identical",
            "--required-evidence",
            "verification",
        ],
    );
    common::plan(binary, repo.path(), id);
    run_json(
        binary,
        repo.path(),
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{id}.contract.json"),
        ],
    );
    run_json(binary, repo.path(), &["checkpoint", "--id", id]);
    let controls_path = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls_path.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
                    "locator": "cli_subprocess_and_mcp_handler_agree_on_the_same_outcome",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls JSON");
    run_json(
        binary,
        repo.path(),
        &[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            controls_path.path().to_str().expect("controls path"),
        ],
    );
    run_json(
        binary,
        repo.path(),
        &["verify", "--work-item", id, "--command", "true"],
    );

    let cli_output = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(repo.path())
        .args(["--id", id, "--json"])
        .output()
        .expect("cli outcome");
    assert!(
        cli_output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_outcome: serde_json::Value =
        serde_json::from_slice(&cli_output.stdout).expect("cli outcome JSON");

    let runtime_context = current_runtime_context(binary);
    let response = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "work_item_outcome", "arguments": {"workItemId": id}}
        }),
        repo.path(),
        &runtime_context,
    );
    assert_eq!(
        response["result"]["isError"], false,
        "MCP call failed: response={response}"
    );
    let mcp_outcome = &response["result"]["structuredContent"]["outcome"];

    assert_eq!(
        &cli_outcome, mcp_outcome,
        "CLI stdout outcome and MCP structuredContent.outcome diverged for the same repository and Work Item"
    );

    assert_eq!(cli_outcome["workItemId"], id);
    assert_eq!(mcp_outcome["workItemId"], id);
    assert_eq!(cli_outcome["decisionState"], "green");
    #[cfg(target_os = "macos")]
    assert_eq!(
        cli_outcome["governanceReasons"],
        serde_json::json!(["unmanaged_descendant_closure_unproved"]),
        "Mac Outcome must retain the unmanaged-descendant proof boundary: {cli_outcome}"
    );
    #[cfg(not(target_os = "macos"))]
    assert!(
        cli_outcome["governanceReasons"].is_null()
            || cli_outcome["governanceReasons"]
                .as_array()
                .is_some_and(Vec::is_empty),
        "machine Outcome must not retain stale governance gaps after the pre-verification controls are recorded: {cli_outcome}"
    );
    assert_eq!(
        cli_outcome["governanceReasons"],
        mcp_outcome["governanceReasons"]
    );
    assert_eq!(cli_outcome["finalization"]["state"], "receipt_missing");
    assert_eq!(
        cli_outcome["finalization"]["action"],
        "record_finalization_receipt"
    );
    assert_eq!(
        cli_outcome["finalization"]["nextAction"]["id"],
        "record_finalization_receipt"
    );

    for (language, required_fragments) in [
        ("en", vec!["Verification evidence is valid"]),
        ("zh", vec!["验证证据有效"]),
        ("ja", vec!["検証 evidence は有効"]),
    ] {
        let cli_handoff = human_cli_output(binary, repo.path(), id, language);
        let mcp_response = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {"name": "work_item_outcome", "arguments": {"workItemId": id, "language": language}}
            }),
            repo.path(),
            &runtime_context,
        );
        assert_eq!(mcp_response["result"]["isError"], false);
        let mcp_handoff = mcp_response["result"]["structuredContent"]["humanHandoff"]
            .as_str()
            .expect("MCP human handoff");
        assert_eq!(
            human_semantic_lines(&cli_handoff),
            human_semantic_lines(mcp_handoff)
        );
        assert_eq!(
            human_semantic_tokens(&cli_handoff, language),
            human_semantic_tokens(mcp_handoff, language),
            "language={language}: CLI and MCP human handoffs must preserve the same semantic token set"
        );
        let actual_tokens = human_semantic_tokens(&cli_handoff, language);
        for expected in registry_semantic_tokens("human_report_entrypoint_parity") {
            assert!(
                actual_tokens.contains(expected.as_str()),
                "language={language}: human handoff missed registry semantic token {expected}: {cli_handoff}"
            );
        }
        assert!(
            cli_handoff.contains("Outcome:"),
            "{language}: {cli_handoff}"
        );
        assert!(
            cli_handoff.contains("Human next step")
                || cli_handoff.contains("人的下一步")
                || cli_handoff.contains("人間の次のアクション"),
            "{language}: {cli_handoff}"
        );
        for fragment in required_fragments {
            assert!(
                cli_handoff.contains(fragment) && mcp_handoff.contains(fragment),
                "language={language}, fragment={fragment:?}, cli={cli_handoff}, mcp={mcp_handoff}"
            );
        }
    }
}

#[test]
fn successor_continuity_handoff_is_identical_across_cli_and_mcp_without_rewriting_archive() {
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    let predecessor = "WI-CLI-MCP-CONTINUITY-PREDECESSOR";
    let successor = "WI-CLI-MCP-CONTINUITY-SUCCESSOR";
    let repo = repository();
    run_json(binary, repo.path(), &["attach"]);
    run_json(
        binary,
        repo.path(),
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            predecessor,
            "--intent",
            "preserve the original local delivery while continuing externally",
            "--goal",
            "show the archived predecessor and active successor in the handoff",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: the successor handoff distinguishes local archive from pending external validation",
            "--required-evidence",
            "verification",
        ],
    );
    common::plan(binary, repo.path(), predecessor);
    run_json(
        binary,
        repo.path(),
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{predecessor}.contract.json"),
        ],
    );
    run_json(binary, repo.path(), &["checkpoint", "--id", predecessor]);
    let controls_path = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls_path.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
                    "locator": "successor_continuity_handoff_is_identical_across_cli_and_mcp_without_rewriting_archive",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    run_json(
        binary,
        repo.path(),
        &[
            "work-item",
            "controls",
            "--id",
            predecessor,
            "--input",
            controls_path.path().to_str().expect("controls path"),
        ],
    );
    run_json(
        binary,
        repo.path(),
        &["verify", "--work-item", predecessor, "--command", "true"],
    );
    run_json(binary, repo.path(), &["finish", "--id", predecessor]);
    run_json(binary, repo.path(), &["archive", "--id", predecessor]);

    let archive = repo.path().join(".ai/work-items/archive");
    let archived_bytes = [
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
        "archive.json",
    ]
    .into_iter()
    .map(|suffix| {
        let path = archive.join(format!("{predecessor}.{suffix}"));
        (
            path.clone(),
            fs::read(path).expect("read frozen archive artifact"),
        )
    })
    .collect::<Vec<_>>();
    let archived_contract: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{predecessor}.contract.json"))).expect("archived Contract"),
    )
    .expect("Contract JSON");
    let archived_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{predecessor}.summary.json"))).expect("archived Summary"),
    )
    .expect("Summary JSON");
    let archived_outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(archive.join(format!("{predecessor}.outcome.json"))).expect("archived Outcome"),
    )
    .expect("Outcome JSON");
    let archived_events =
        fs::read(archive.join(format!("{predecessor}.events.jsonl"))).expect("archived Events");
    let runtime = current_runtime_context(binary);
    let recovery = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": predecessor,
        "repositoryId": archived_contract["repositoryId"],
        "predecessorWorkItemId": predecessor,
        "predecessorContractDigest": cockpit_protocol::digest_json(&archived_contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&archived_summary).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&archived_outcome).unwrap(),
        "predecessorEventsDigest": format!("sha256:{}", hex::encode(Sha256::digest(&archived_events))),
        "successorWorkItemId": successor,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:test-owner",
        "authoritySource": "test-fixture",
        "reason": "continue the delivery after preserving its verified local archive",
        "evidenceRefs": [format!(".ai/work-items/archive/{predecessor}.outcome.json")],
        "policyRefs": ["docs/reference/agent-workflow.md"],
        "decidedAt": "2026-10-26T00:00:00Z",
        "resumeCondition": "continue and verify the successor Work Item"
    });
    let recovery_path = tempfile::NamedTempFile::new().expect("recovery input");
    fs::write(
        recovery_path.path(),
        serde_json::to_vec_pretty(&recovery).expect("recovery JSON"),
    )
    .expect("write recovery input");
    run_json(
        binary,
        repo.path(),
        &[
            "work-item",
            "recover",
            "--id",
            predecessor,
            "--input",
            recovery_path.path().to_str().expect("recovery path"),
        ],
    );
    run_json(
        binary,
        repo.path(),
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            successor,
            "--intent",
            "repair the externally failed delivery without rewriting history",
            "--goal",
            "preserve predecessor history and make the current next action clear",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: successor lineage is shown without claiming provider delivery",
            "--required-evidence",
            "verification",
        ],
    );

    let runtime = current_runtime_context(binary);
    for (language, continuity_heading, pending_fragment) in [
        (
            "en",
            "Delivery continuity v1",
            "External validation: pending",
        ),
        ("zh", "交付连续性 v1", "外部验证：待完成"),
        ("ja", "引き継ぎ継続性 v1", "外部検証：保留中"),
    ] {
        let cli_handoff = human_cli_output(binary, repo.path(), successor, language);
        let response = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "work_item_outcome", "arguments": {"workItemId": successor, "language": language}}
            }),
            repo.path(),
            &runtime,
        );
        assert_eq!(response["result"]["isError"], false, "{response}");
        let mcp_handoff = response["result"]["structuredContent"]["humanHandoff"]
            .as_str()
            .expect("MCP human handoff");
        assert_eq!(
            continuity_section(&cli_handoff, continuity_heading),
            continuity_section(mcp_handoff, continuity_heading),
            "language={language}: CLI and MCP must render the same continuity facts"
        );
        assert!(cli_handoff.contains(continuity_heading), "{cli_handoff}");
        assert!(cli_handoff.contains(predecessor), "{cli_handoff}");
        assert!(cli_handoff.contains(pending_fragment), "{cli_handoff}");
    }
    for (path, bytes) in archived_bytes {
        assert_eq!(fs::read(&path).expect("read preserved archive"), bytes);
    }
}

fn replaced_continuity_fixture() -> (tempfile::TempDir, cockpit_protocol::RuntimeContext) {
    let repo = repository();
    let root = repo
        .path()
        .canonicalize()
        .expect("canonical continuity fixture");
    let runtime = current_runtime_context(&crate::stable_fixture_cli::path());
    let predecessor = "WI-CONTINUITY-REPLACED";
    let successor = "WI-CONTINUITY-ACTIVE";
    cockpit_repository::attach(&root).expect("attach continuity fixture");
    let options = cockpit_repository::WorkItemStartOptions {
        authority: "authorized".into(),
        acceptance_criteria: vec!["retirement is not verification or provider delivery".into()],
        ..Default::default()
    };
    cockpit_repository::start_work_item_with_options_and_runtime(
        &root,
        predecessor,
        "replace an unverified predecessor",
        "preserve original lineage facts",
        &["README.md".into()],
        &options,
        &runtime,
    )
    .expect("start genuine predecessor");
    let unverified =
        cockpit_repository::outcome_v2_with_runtime(&root, predecessor, &runtime).unwrap();
    assert_ne!(unverified.state, cockpit_protocol::OutcomeState::Verified);
    fs::write(
        root.join(format!(
            ".ai/work-items/active/{predecessor}.outcome.snapshot.json"
        )),
        serde_json::to_vec_pretty(&unverified).unwrap(),
    )
    .unwrap();
    let read = |suffix: &str| -> serde_json::Value {
        serde_json::from_slice(
            &fs::read(root.join(format!(".ai/work-items/active/{predecessor}.{suffix}.json")))
                .unwrap(),
        )
        .unwrap()
    };
    let recovery = serde_json::json!({
        "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "successor",
        "workItemId": predecessor, "repositoryId": cockpit_repository::repository_id(&root),
        "predecessorWorkItemId": predecessor,
        "predecessorContractDigest": cockpit_protocol::digest_json(&read("contract")).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&read("summary")).unwrap(),
        "successorWorkItemId": successor,
        "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime.runtime_digest,
        "actor": "human:synthetic-fixture-owner", "authoritySource": "isolated-native-test-fixture",
        "reason": "replace without claiming a verified predecessor",
        "evidenceRefs": [], "policyRefs": [], "decidedAt": "2026-10-26T00:00:00Z",
        "resumeCondition": "activate the exact native successor"
    });
    cockpit_repository::record_recovery_decision(&root, predecessor, &recovery, &runtime)
        .expect("record genuine successor recovery");
    let retirement = cockpit_repository::retire_active_work_item_with_runtime(
        &root,
        predecessor,
        &cockpit_protocol::ActiveWorkItemRetirementRequest {
            schema_version: 1,
            decision_id: "work-item-retirement".into(),
            disposition: "replaced".into(),
            successor_work_item_id: Some(successor.into()),
            actor: "human:synthetic-fixture-owner".into(),
            authority_source: "isolated-native-test-fixture".into(),
            reason: "retain unverified original records".into(),
            repository_id: None,
            contract_digest: None,
            summary_digest: None,
            repository_snapshot_digest: None,
        },
        &runtime,
    )
    .expect("native replaced retirement");
    assert_eq!(retirement["disposition"], "replaced");
    assert_eq!(retirement["verificationClaim"], "not_verified");
    cockpit_repository::start_work_item_with_options_and_runtime(
        &root,
        successor,
        "continue the actual successor",
        "show replaced and active facts without completion",
        &["README.md".into()],
        &options,
        &runtime,
    )
    .expect("activate exact native successor after retirement");
    (repo, runtime)
}

#[test]
fn continuity_projection_marks_replaced_predecessor_and_active_successor() {
    let (repo, runtime) = replaced_continuity_fixture();
    let root = repo.path().canonicalize().unwrap();
    let predecessor = "WI-CONTINUITY-REPLACED";
    let successor = "WI-CONTINUITY-ACTIVE";
    let retirement_path = root.join(format!(".ai/decisions/{predecessor}.retirement.json"));
    let retirement_bytes = fs::read(&retirement_path).expect("native retirement receipt");
    let predecessor_outcome =
        cockpit_repository::outcome_v2_with_runtime(&root, predecessor, &runtime)
            .expect("native predecessor outcome");
    assert_eq!(
        predecessor_outcome.historical_status.as_deref(),
        Some("replaced")
    );
    let input = cockpit_repository::outcome_render_input_with_runtime(&root, successor, &runtime)
        .expect("actual successor continuity reader");
    let continuity = input
        .delivery_continuity
        .as_ref()
        .expect("successor continuity projection");
    assert_ne!(
        continuity.state, "unknown",
        "validated native replaced/not_verified lineage must remain distinguishable: {continuity:?}"
    );
    assert_eq!(
        continuity.predecessor_work_item_id.as_deref(),
        Some(predecessor)
    );
    assert_eq!(continuity.external_validation_state, "pending");
    assert_eq!(
        continuity.predecessor_archive_state,
        "replaced_not_verified"
    );
    let status =
        cockpit_repository::work_item_status_snapshot_with_runtime(&root, successor, &runtime)
            .unwrap();
    let next = continuity
        .runtime_admitted_next_action
        .as_ref()
        .expect("current Runtime next action");
    assert!(status.safe_actions.contains(next));
    let human = human_cli_output(&crate::stable_fixture_cli::path(), &root, successor, "en");
    assert!(human.contains(predecessor));
    assert!(human.contains("External validation: pending"));
    assert!(human.contains("not_verified"));
    assert!(!human.contains("is verified and preserved"));
    for (language, heading) in [
        ("en", "Delivery continuity v1"),
        ("zh", "交付连续性 v1"),
        ("ja", "引き継ぎ継続性 v1"),
    ] {
        let cli = human_cli_output(
            &crate::stable_fixture_cli::path(),
            &root,
            successor,
            language,
        );
        let mcp = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({
                "jsonrpc":"2.0","id":51,"method":"tools/call",
                "params":{"name":"work_item_outcome","arguments":{"workItemId":successor,"language":language}}
            }),
            &root,
            &runtime,
        );
        assert_eq!(mcp["result"]["isError"], false, "{mcp}");
        let mcp_human = mcp["result"]["structuredContent"]["humanHandoff"]
            .as_str()
            .unwrap();
        assert_eq!(
            continuity_section(&cli, heading),
            continuity_section(mcp_human, heading),
            "{language}"
        );
        assert!(continuity_section(&cli, heading).contains("not_verified"));
    }
    assert_eq!(fs::read(retirement_path).unwrap(), retirement_bytes);
}

type ContinuityFixtureRecord = (std::path::PathBuf, Vec<u8>, fs::Permissions);

fn continuity_fixture_records(root: &Path) -> Vec<ContinuityFixtureRecord> {
    let mut records = Vec::new();
    for directory in [
        ".ai/work-items/active",
        ".ai/work-items/archive",
        ".ai/decisions",
    ] {
        for entry in fs::read_dir(root.join(directory)).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("WI-CONTINUITY-")
            {
                records.push((
                    path.clone(),
                    fs::read(&path).unwrap(),
                    fs::metadata(path).unwrap().permissions(),
                ));
            }
        }
    }
    records.sort_by(|a, b| a.0.cmp(&b.0));
    records
}

fn restore_continuity_fixture(records: &[ContinuityFixtureRecord]) {
    for (path, bytes, permissions) in records {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, permissions.clone()).unwrap();
        assert_eq!(fs::read(path).unwrap(), *bytes);
        assert_eq!(
            fs::metadata(path).unwrap().permissions().readonly(),
            permissions.readonly()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode(),
                permissions.mode()
            );
        }
    }
}

fn assert_replaced_continuity(root: &Path, runtime: &cockpit_protocol::RuntimeContext) {
    let input = cockpit_repository::outcome_render_input_with_runtime(
        root,
        "WI-CONTINUITY-ACTIVE",
        runtime,
    )
    .unwrap();
    let continuity = input.delivery_continuity.unwrap();
    assert_eq!(continuity.state, "in_progress");
    assert_eq!(
        continuity.predecessor_archive_state,
        "replaced_not_verified"
    );
    assert_eq!(continuity.external_validation_state, "pending");
}

fn assert_untrusted_continuity(
    root: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    case: &str,
    own_retirement_check: bool,
) {
    match cockpit_repository::outcome_render_input_with_runtime(
        root,
        "WI-CONTINUITY-ACTIVE",
        runtime,
    ) {
        Ok(input) => {
            let continuity = input
                .delivery_continuity
                .expect("invalid lineage remains explicitly untrusted");
            assert_eq!(continuity.state, "unknown", "{case}: {continuity:?}");
            assert!(
                continuity.runtime_admitted_next_action.is_none(),
                "{case}: no action from invalid continuity"
            );
            if own_retirement_check {
                assert_eq!(
                    continuity.reason.as_deref(),
                    Some("predecessor_retirement_unverified"),
                    "{case}"
                );
            }
            eprintln!(
                "continuity negative rejected: {case}: {:?}",
                continuity.reason
            );
        }
        Err(error) => {
            assert!(
                !own_retirement_check,
                "{case}: must exercise the retirement checker: {error}"
            );
            let text = error.to_string().to_ascii_lowercase();
            assert!(
                [
                    "contract",
                    "recovery",
                    "lineage",
                    "archive",
                    "repository",
                    "outcome",
                    "summary",
                    "receipt",
                    "retirement"
                ]
                .iter()
                .any(|part| text.contains(part)),
                "{case}: unrelated failure: {error}"
            );
            eprintln!("continuity native refusal: {case}: {error}");
        }
    }
}

#[test]
fn continuity_projection_rejects_missing_foreign_or_inconsistent_lineage() {
    let (repo, runtime) = replaced_continuity_fixture();
    let root = repo.path().canonicalize().unwrap();
    let baseline = continuity_fixture_records(&root);
    assert_replaced_continuity(&root, &runtime);
    let files = [
        (
            "successor",
            ".ai/work-items/active/WI-CONTINUITY-ACTIVE.contract.json",
            "repositoryId",
        ),
        (
            "predecessor",
            ".ai/work-items/archive/WI-CONTINUITY-REPLACED.contract.json",
            "repositoryId",
        ),
        (
            "summary",
            ".ai/work-items/archive/WI-CONTINUITY-REPLACED.summary.json",
            "repositoryId",
        ),
        (
            "outcome",
            ".ai/work-items/archive/WI-CONTINUITY-REPLACED.outcome.json",
            "repositoryId",
        ),
        (
            "historical-outcome",
            ".ai/work-items/archive/WI-CONTINUITY-REPLACED.outcome.snapshot.json",
            "repositoryId",
        ),
        (
            "recovery",
            ".ai/decisions/WI-CONTINUITY-REPLACED.recovery.json",
            "repositoryId",
        ),
        (
            "manifest",
            ".ai/work-items/archive/WI-CONTINUITY-REPLACED.archive.json",
            "workItemId",
        ),
        (
            "retirement",
            ".ai/decisions/WI-CONTINUITY-REPLACED.retirement.json",
            "repositoryId",
        ),
    ];
    for (label, relative, field) in files {
        for variant in ["missing", "malformed", "foreign"] {
            let path = root.join(relative);
            match variant {
                "missing" => fs::remove_file(&path).unwrap(),
                "malformed" => fs::write(&path, b"{invalid-json").unwrap(),
                "foreign" => {
                    let mut value: serde_json::Value =
                        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                    value[field] = serde_json::json!(if field == "workItemId" {
                        "WI-FOREIGN"
                    } else {
                        "sha256:1111111111111111111111111111111111111111111111111111111111111111"
                    });
                    fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
                }
                _ => unreachable!(),
            }
            assert_untrusted_continuity(&root, &runtime, &format!("{label}-{variant}"), false);
            restore_continuity_fixture(&baseline);
            assert_replaced_continuity(&root, &runtime);
        }
    }
    let receipt_path = root.join(".ai/decisions/WI-CONTINUITY-REPLACED.retirement.json");
    let manifest_path = root.join(".ai/work-items/archive/WI-CONTINUITY-REPLACED.archive.json");
    for (field, value, own_check) in [
        (
            "archiveManifestDigest",
            serde_json::json!(format!("sha256:{}", "2".repeat(64))),
            true,
        ),
        ("verificationClaim", serde_json::json!("verified"), false),
        ("originalBytesPreserved", serde_json::json!(false), true),
        (
            "successorWorkItemId",
            serde_json::json!("WI-FOREIGN-SUCCESSOR"),
            false,
        ),
        ("schemaVersion", serde_json::json!(2), true),
        ("runtimeDigest", serde_json::json!("malformed"), true),
        (
            "repositorySnapshotDigest",
            serde_json::json!("malformed"),
            true,
        ),
        ("recordedAt", serde_json::json!("not-a-time"), true),
    ] {
        let mut receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
        receipt[field] = value;
        fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
        assert_untrusted_continuity(&root, &runtime, field, own_check);
        restore_continuity_fixture(&baseline);
        assert_replaced_continuity(&root, &runtime);
    }
    let foreign_relative = ".ai/evidence/external/foreign-contract.json";
    let foreign_path = root.join(foreign_relative);
    fs::create_dir_all(foreign_path.parent().unwrap()).unwrap();
    let contract_bytes =
        fs::read(root.join(".ai/work-items/archive/WI-CONTINUITY-REPLACED.contract.json")).unwrap();
    fs::write(&foreign_path, &contract_bytes).unwrap();
    let mut receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    receipt["artifacts"]["contract"]["path"] = serde_json::json!(foreign_relative);
    manifest["files"]["contractPath"] = receipt["artifacts"]["contract"]["path"].clone();
    receipt["archiveManifestDigest"] =
        serde_json::json!(cockpit_protocol::digest_json(&manifest).unwrap());
    fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    assert_untrusted_continuity(&root, &runtime, "locally-resealed-foreign-path", true);
    assert_eq!(fs::read(&foreign_path).unwrap(), contract_bytes);
    restore_continuity_fixture(&baseline);
    assert_replaced_continuity(&root, &runtime);
    let receipt_bytes = fs::read(&receipt_path).unwrap();
    let mut duplicate = receipt_bytes.clone();
    let closing = duplicate.iter().rposition(|b| *b == b'}').unwrap();
    duplicate.splice(closing..closing, b",\"schemaVersion\":1".iter().copied());
    fs::write(&receipt_path, duplicate).unwrap();
    assert_untrusted_continuity(&root, &runtime, "duplicate-retirement-field", false);
    restore_continuity_fixture(&baseline);
    assert_replaced_continuity(&root, &runtime);
    let mut oversized = receipt_bytes;
    oversized.resize(cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES + 1, b' ');
    fs::write(&receipt_path, oversized).unwrap();
    assert_untrusted_continuity(&root, &runtime, "over-budget-retirement-record", false);
    restore_continuity_fixture(&baseline);
    assert_replaced_continuity(&root, &runtime);
}

#[cfg(unix)]
#[test]
fn continuity_projection_rejects_fifo_retirement_artifact_without_waiting_for_peer() {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const CHILD_ROOT: &str = "WI1113_CONTINUITY_FIFO_CHILD_ROOT";
    const CHILD_RUNTIME: &str = "WI1113_CONTINUITY_FIFO_CHILD_RUNTIME";
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let runtime = serde_json::from_str(&std::env::var(CHILD_RUNTIME).unwrap()).unwrap();
        assert_untrusted_continuity(Path::new(&root), &runtime, "historical-artifact-fifo", true);
        return;
    }

    let (repo, runtime) = replaced_continuity_fixture();
    let root = repo.path().canonicalize().unwrap();
    let baseline = continuity_fixture_records(&root);
    assert_replaced_continuity(&root, &runtime);
    let artifact = root.join(".ai/work-items/archive/WI-CONTINUITY-REPLACED.outcome.snapshot.json");
    fs::remove_file(&artifact).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&artifact)
            .status()
            .unwrap()
            .success()
    );

    struct OwnedProbe(std::process::Child);
    impl Drop for OwnedProbe {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut log = tempfile::tempfile().unwrap();
    let mut child = OwnedProbe(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "continuity_projection_rejects_fifo_retirement_artifact_without_waiting_for_peer",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_ROOT, &root)
            .env(CHILD_RUNTIME, serde_json::to_string(&runtime).unwrap())
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log.try_clone().unwrap()))
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            child.0.kill().unwrap();
            child.0.wait().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    use std::io::Seek;
    log.rewind().unwrap();
    let mut output = String::new();
    log.take(65536).read_to_string(&mut output).unwrap();
    fs::remove_file(&artifact).unwrap();
    restore_continuity_fixture(&baseline);
    assert_replaced_continuity(&root, &runtime);
    assert!(
        status.is_some(),
        "retirement reader waited for a FIFO peer; owned probe killed and reaped: {output}"
    );
    assert!(
        status.unwrap().success(),
        "FIFO must remain untrusted: {output}"
    );
}

#[test]
fn continuity_projection_keeps_archive_and_provider_delivery_state_separate() {
    for (case, validity) in [
        ("missing", None),
        ("stale", Some(cockpit_protocol::EvidenceValidity::Expired)),
        ("failed", Some(cockpit_protocol::EvidenceValidity::Valid)),
        ("pending", Some(cockpit_protocol::EvidenceValidity::Unknown)),
    ] {
        let (repo, runtime) = replaced_continuity_fixture();
        let root = repo.path().canonicalize().unwrap();
        let baseline = continuity_fixture_records(&root);
        if let Some(validity) = validity {
            let raw = serde_json::to_vec(&serde_json::json!({"status":case,"conclusion":if case == "failed" { Some("failure") } else { None::<&str> }})).unwrap();
            let evidence = cockpit_protocol::DelegatedEvidence {
                provider: "github".into(),
                subject: format!("https://github.com/example/fixture/actions/runs/{case}"),
                origin: "isolated-negative-provider-fixture".into(),
                assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
                collected_at: "2026-10-28T00:00:00Z".into(),
                digest: cockpit_core::Digest::sha256_bytes(&raw),
                validity: validity.clone(),
                raw_evidence_ref: format!(".ai/evidence/external/continuity-{case}.json"),
            };
            let observation = cockpit_repository::import_delegated_evidence_observation(
                &root,
                "WI-CONTINUITY-ACTIVE",
                &evidence,
                &raw,
                &runtime,
            )
            .expect("native binding of negative provider fixture bytes");
            assert_eq!(observation.receipt.evidence.validity, validity);
            let observations = cockpit_repository::list_delegated_evidence_observations(
                &root,
                "WI-CONTINUITY-ACTIVE",
            )
            .unwrap();
            assert_eq!(observations.len(), 1);
            assert_eq!(observations[0].selector, observation.selector);
        } else {
            assert!(
                cockpit_repository::list_delegated_evidence_observations(
                    &root,
                    "WI-CONTINUITY-ACTIVE"
                )
                .unwrap()
                .is_empty()
            );
        }
        let input = cockpit_repository::outcome_render_input_with_runtime(
            &root,
            "WI-CONTINUITY-ACTIVE",
            &runtime,
        )
        .unwrap();
        let continuity = input.delivery_continuity.as_ref().unwrap();
        assert_eq!(continuity.state, "in_progress", "{case}");
        assert_eq!(
            continuity.predecessor_archive_state, "replaced_not_verified",
            "{case}"
        );
        assert!(
            matches!(
                continuity.external_validation_state.as_str(),
                "pending" | "unknown"
            ),
            "{case}: no negative provider claim can prove delivery"
        );
        assert_eq!(continuity.external_binding_state, "not_bound");
        assert_ne!(
            input.outcome.state,
            cockpit_protocol::OutcomeState::Verified
        );
        let human = human_cli_output(
            &crate::stable_fixture_cli::path(),
            &root,
            "WI-CONTINUITY-ACTIVE",
            "en",
        );
        assert!(
            human.contains("Overall delivery: in progress"),
            "{case}: {human}"
        );
        for (path, bytes, _) in &baseline {
            assert_eq!(
                fs::read(path).unwrap(),
                *bytes,
                "{case}: native predecessor/successor records are read-only"
            );
        }
        eprintln!("negative provider observation remains pending: {case}");
    }
}

#[test]
fn cli_and_mcp_interface_descriptions_share_the_registered_facts() {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    for (index, surface) in cockpit_interface::interface_description::CAPABILITY_SHOW_SURFACE_VALUES
        .iter()
        .enumerate()
    {
        let cli_output = Command::new(binary)
            .args(["capability", "show", "--repo"])
            .arg(repo.path())
            .args(["--surface", surface, "--format", "json"])
            .output()
            .expect("cli interface description");
        assert!(
            cli_output.status.success(),
            "stderr={}",
            String::from_utf8_lossy(&cli_output.stderr)
        );
        let cli_description: serde_json::Value =
            serde_json::from_slice(&cli_output.stdout).expect("CLI description JSON");

        let response = cockpit_mcp::handle_request_for_repo(
            &serde_json::json!({
                "jsonrpc": "2.0",
                "id": 18 + index,
                "method": "tools/call",
                "params": {
                    "name": "capability_show",
                    "arguments": {"surface": surface, "format": "json"}
                }
            }),
            repo.path(),
            &current_runtime_context(binary),
        );
        assert_eq!(response["result"]["isError"], false);
        assert_eq!(
            cli_description, response["result"]["structuredContent"],
            "{surface}: CLI and MCP must project the same registered interface facts"
        );
    }
}

fn mcp_description_schema_issues(
    description: &cockpit_interface::interface_description::InterfaceDescription,
    schema: &serde_json::Value,
) -> Vec<String> {
    use std::collections::BTreeSet;
    let surface = description
        .surfaces
        .iter()
        .find(|surface| surface.name == "mcp")
        .expect("MCP surface");
    let properties = schema["properties"]
        .as_object()
        .expect("tool object properties");
    let expected = surface
        .parameters
        .iter()
        .flat_map(|parameter| {
            std::iter::once(parameter.name.clone()).chain(parameter.aliases.iter().cloned())
        })
        .collect::<BTreeSet<_>>();
    let mut issues = Vec::new();
    if expected.len()
        != surface
            .parameters
            .iter()
            .map(|parameter| 1 + parameter.aliases.len())
            .sum::<usize>()
    {
        issues.push("MCP description repeats a property".into());
    }
    if properties.keys().cloned().collect::<BTreeSet<_>>() != expected {
        issues.push("MCP property inventory differs".into());
    }
    let required = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect::<BTreeSet<_>>();
    for parameter in &surface.parameters {
        let names = std::iter::once(parameter.name.as_str())
            .chain(parameter.aliases.iter().map(String::as_str))
            .collect::<BTreeSet<_>>();
        let alias_requirement = schema["oneOf"].as_array().is_some_and(|branches| {
            branches.len() == names.len()
                && branches.iter().all(|branch| {
                    branch["required"].as_array().is_some_and(|fields| {
                        fields.len() == 1
                            && fields[0].as_str().is_some_and(|name| names.contains(name))
                    })
                })
                && branches
                    .iter()
                    .filter_map(|branch| branch["required"][0].as_str())
                    .collect::<BTreeSet<_>>()
                    == names
        });
        if parameter.required
            != (names.iter().any(|name| required.contains(name)) || alias_requirement)
        {
            issues.push(format!("{}: required differs", parameter.name));
        }
        for name in names {
            let Some(field) = properties.get(name) else {
                continue;
            };
            let wire_type = if parameter.wire_type == "enum" {
                "string"
            } else {
                &parameter.wire_type
            };
            if field["type"].as_str() != Some(wire_type) {
                issues.push(format!("{name}: type differs"));
            }
            let expected_default =
                parameter
                    .default
                    .as_ref()
                    .map(|value| match parameter.wire_type.as_str() {
                        "boolean" | "integer" => {
                            serde_json::from_str::<serde_json::Value>(value).expect("typed default")
                        }
                        _ => serde_json::Value::String(value.clone()),
                    });
            if field.get("default") != expected_default.as_ref() {
                issues.push(format!("{name}: default differs"));
            }
            let values = field["enum"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .collect::<Vec<_>>();
            if values
                != parameter
                    .enum_values
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
            {
                issues.push(format!("{name}: enum differs"));
            }
        }
    }
    issues
}

#[test]
fn discoverable_mcp_descriptions_match_actual_tool_schemas() {
    let repo = repository();
    let runtime = current_runtime_context(&crate::stable_fixture_cli::path());
    let response = cockpit_mcp::handle_request_for_repo(
        &serde_json::json!({"jsonrpc":"2.0","id":400,"method":"tools/list"}),
        repo.path(),
        &runtime,
    );
    let tools = response["result"]["tools"]
        .as_array()
        .expect("actual tools/list");
    for surface in cockpit_interface::interface_description::CAPABILITY_SHOW_SURFACE_VALUES {
        let description =
            cockpit_interface::interface_description::interface_description_for_surface(surface)
                .expect("description");
        if !description
            .surfaces
            .iter()
            .any(|surface| surface.name == "mcp")
        {
            continue;
        }
        let tool_name = description.mcp_tool_name().expect("MCP tool name");
        let matching = tools
            .iter()
            .filter(|tool| tool["name"].as_str() == Some(tool_name.as_ref()))
            .collect::<Vec<_>>();
        assert_eq!(matching.len(), 1, "one actual tool for {surface}");
        let issues = mcp_description_schema_issues(&description, &matching[0]["inputSchema"]);
        assert!(issues.is_empty(), "{surface}: {issues:?}");
        for field in ["default", "type", "name", "enum"] {
            let mut changed = matching[0]["inputSchema"].clone();
            let parameter = &description
                .surfaces
                .iter()
                .find(|surface| surface.name == "mcp")
                .expect("MCP")
                .parameters[0];
            if field == "name" {
                changed["properties"]
                    .as_object_mut()
                    .expect("properties")
                    .remove(&parameter.name);
            } else {
                changed["properties"][&parameter.name][field] = if field == "enum" {
                    serde_json::json!(["wrong-enum"])
                } else {
                    serde_json::json!("wrong-value")
                };
            }
            assert!(
                !mcp_description_schema_issues(&description, &changed).is_empty(),
                "{surface}: {field} mutation escaped"
            );
        }
    }
}

#[test]
fn failed_cli_attempt_allows_mcp_retry_and_preserves_batch_audit_boundaries() {
    use serde_json::{Value, json};
    use std::{io::Write, process::Stdio};

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let repo = repository();
    let root = repo.path();
    let flag_dir = tempfile::tempdir().expect("retry marker directory");
    let marker = flag_dir.path().join("ordinary-input-ready");
    let marker = marker.to_str().expect("marker path");
    let id = "WI-ORDINARY-RETRY";
    let json_file = |path: &Path| -> Value {
        serde_json::from_slice(&fs::read(path).expect("read state or evidence")).expect("JSON")
    };
    let mcp = |name: &str, arguments: Value| -> Value {
        let mut process = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start real MCP stdio");
        writeln!(
            process.stdin.take().expect("MCP stdin"),
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                   "params":{"name":name,"arguments":arguments}})
        )
        .expect("write request");
        let output = process.wait_with_output().expect("MCP result");
        assert!(output.status.success(), "{output:?}");
        let response: Value = serde_json::from_slice(&output.stdout).expect("MCP JSON response");
        assert_eq!(response["result"]["isError"], false, "{response}");
        response["result"]["structuredContent"].clone()
    };
    let receipt = root.join(format!(".ai/evidence/{id}.verification.json"));
    let active = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let attempts = || -> BTreeMap<PathBuf, Vec<u8>> {
        fs::read_dir(root.join(".ai/evidence"))
            .into_iter()
            .flatten()
            .map(|entry| entry.expect("read evidence entry").path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&format!("{id}.verification-attempt.")))
            })
            .map(|path| {
                let bytes = fs::read(&path).expect("read durable attempt");
                (path, bytes)
            })
            .collect()
    };
    let states_since = |previous: &BTreeMap<PathBuf, Vec<u8>>| -> Vec<String> {
        let current = attempts();
        for (path, content) in previous {
            assert_eq!(current.get(path), Some(content), "{}", path.display());
        }
        current
            .iter()
            .filter(|(path, _)| !previous.contains_key(*path))
            .map(|(_, content)| {
                let record: Value = serde_json::from_slice(content).expect("attempt JSON");
                record["state"].as_str().expect("attempt state").to_owned()
            })
            .collect()
    };

    run_json(binary, root, &["attach"]);
    run_json(
        binary,
        root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "Exercise an ordinary retry",
            "--goal",
            "Retain the failed attempt and persist evidence only on success",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--required-evidence",
            "verification",
        ],
    );
    let contract = format!(".ai/work-items/active/{id}.contract.json");
    run_json(binary, root, &["preflight", "--contract", &contract]);
    run_json(binary, root, &["checkpoint", "--id", id]);
    let (manifest, target) = native_fixture::write_cargo_fixture(
        flag_dir.path(),
        "fn main() { let path = std::env::args_os().nth(1).unwrap(); std::process::exit(if std::path::Path::new(&path).is_file() { 0 } else { 7 }); }",
    );
    let args = [
        "run",
        "--quiet",
        "--offline",
        "--manifest-path",
        manifest.to_str().unwrap(),
        "--target-dir",
        target.to_str().unwrap(),
        "--",
        marker,
    ];
    let rpc_args = json!({"workItemId":id,"command":"cargo","args":args});
    let before_attempt = attempts();
    let before_summary = json_file(&active);
    let plan = mcp("verify", {
        let mut plan_args = rpc_args.clone();
        plan_args["planOnly"] = json!(true);
        plan_args
    });
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(attempts(), before_attempt);
    let cli_args = format!("--args={}", args.join(","));
    let failure = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(root)
        .args(["--work-item", id, "--command", "cargo", &cli_args])
        .output()
        .expect("run ordinary failing CLI verification");
    assert_eq!(failure.status.code(), Some(1), "{failure:?}");
    let failed_receipt: Value = serde_json::from_slice(&failure.stdout).expect("failure JSON");
    assert_eq!(failed_receipt["executionRecords"][0]["exitCode"], 7);
    assert!(!receipt.exists());
    assert_eq!(json_file(&active)["state"], before_summary["state"]);
    assert_eq!(
        json_file(&active)["verification"],
        before_summary["verification"]
    );
    assert_eq!(
        states_since(&before_attempt)
            .iter()
            .filter(|state| *state == "execution_failed")
            .count(),
        1
    );
    let failed_attempts = attempts();

    fs::write(marker, b"ready\n").expect("make the ordinary command input available");
    let retry = mcp("verify", rpc_args);
    assert_eq!(retry["processesSpawned"], 1);
    let formal = json_file(&receipt);
    assert_eq!(formal["evidenceSchemaVersion"], 2);
    assert_eq!(formal["passed"], true);
    assert_eq!(formal["workItemId"], id);
    assert!(
        json_file(&active)
            .get("verificationRecoveryReconciled")
            .is_none()
    );
    for suffix in ["outcome.json", "task-report.json", "task-report.md"] {
        assert!(
            !root
                .join(format!(".ai/work-items/active/{id}.{suffix}"))
                .exists(),
            "{suffix}"
        );
    }
    let mcp_states = states_since(&failed_attempts);
    assert!(
        mcp_states
            .iter()
            .any(|state| state == "node_execution_completed")
    );
    assert!(
        !mcp_states
            .iter()
            .any(|state| matches!(state.as_str(), "execution_completed" | "run_completed"))
    );

    let before_batch = attempts();
    let batch = run_json(
        binary,
        root,
        &[
            "verify",
            "--work-item",
            id,
            "--command",
            "true",
            "--command",
            "true",
        ],
    );
    assert_eq!(batch["processesSpawned"], 2);
    let cli_states = states_since(&before_batch);
    assert!(
        cli_states
            .iter()
            .any(|state| state == "execution_completed")
    );
    assert!(cli_states.iter().any(|state| state == "run_completed"));
    let batch_formal = json_file(&receipt);
    assert_eq!(batch_formal["receipt"]["processesSpawned"], 2);
    let batch_results = batch_formal["receipt"]["results"]
        .as_array()
        .expect("batch results");
    let nodes = batch_results
        .iter()
        .map(|result| result["nodeId"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        nodes,
        [Some("project-command-0"), Some("project-command-1")]
    );
    for key in [
        "workItemId",
        "repositoryId",
        "contractDigest",
        "runtimeDigest",
        "repositorySnapshotDigest",
    ] {
        assert_eq!(formal[key], batch_formal[key], "{key}");
    }
    let cli_status = run_json(binary, root, &["work-item", "status", "--id", id, "--json"]);
    let mcp_status = mcp("work_item_status", json!({"workItemId":id}));
    assert_eq!(mcp_status["verification"], "verified");
    for key in [
        "workItemId",
        "lifecyclePhase",
        "governanceState",
        "verification",
    ] {
        assert_eq!(cli_status[key], mcp_status[key], "{key}");
    }
}

#[test]
fn one_local_owner_decision_activates_two_explicit_prepared_wis() {
    exercise_initial_owner_batch(false);
}

#[test]
fn one_local_owner_decision_activates_two_linked_worktrees() {
    exercise_initial_owner_batch(true);
}

fn exercise_initial_owner_batch(linked: bool) {
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let repo = repository();
    let root = repo.path();
    let runtime = current_runtime_context(binary);
    cockpit_repository::attach(root).expect("attach");
    let sibling = tempfile::tempdir().unwrap();
    let worktrees = [
        sibling.path().join("linked-a"),
        sibling.path().join("linked-b"),
    ];
    if linked {
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
        };
        git(&["add", ".ai"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "tracked synthetic worktree config",
        ]);
        for (index, worktree) in worktrees.iter().enumerate() {
            let branch = format!("linked-{index}");
            git(&[
                "worktree",
                "add",
                "-qb",
                &branch,
                worktree.to_str().unwrap(),
            ]);
            cockpit_repository::attach(worktree).expect("attach linked checkout");
        }
    }
    let member_root = |index: usize| {
        if linked {
            worktrees[index].as_path()
        } else {
            root
        }
    };
    let ids = ["WI-INITIAL-AUTH-A", "WI-INITIAL-AUTH-B"];
    for (index, (id, path)) in ids.into_iter().zip(["a.txt", "b.txt"]).enumerate() {
        let root = member_root(index);
        let policy = cockpit_protocol::TaskAuthorizationPolicy {
            schema_version: 1,
            agent_actor: format!("agent:{id}"),
            authority_source: "conversation:fixture-owner-exact-two".into(),
            allowed_actions: vec!["checkpoint".into(), "run_verification".into()],
            closeout_actions: Vec::new(),
            expires_at: Some("2099-01-01T00:00:00Z".into()),
            public_target: None,
        };
        cockpit_repository::start_work_item_with_options(
            root,
            id,
            "prepare scoped work",
            "bind one exact local review",
            &[path.into()],
            &cockpit_repository::WorkItemStartOptions {
                task_authorization: Some(policy),
                authority: "authorized".into(),
                acceptance_criteria: vec!["continue only the exact member".into()],
                verification_commands: vec!["true".into()],
                ..Default::default()
            },
        )
        .expect("stage member");
        let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        cockpit_repository::preflight_work_item_with_runtime_report(root, &contract, &runtime)
            .expect("prepare native preflight");
        assert!(
            !root
                .join(format!(".ai/decisions/{id}.preflight-review.json"))
                .exists(),
            "fixture must not individually approve these WIs"
        );
    }
    let invoke_raw = |action: &str, request: &serde_json::Value| {
        let input = tempfile::NamedTempFile::new().unwrap();
        fs::write(input.path(), serde_json::to_vec(request).unwrap()).unwrap();
        Command::new(binary)
            .args(["work-item", "authorization-manifest", action, "--repo"])
            .arg(root)
            .arg("--input")
            .arg(input.path())
            .output()
            .unwrap()
    };
    let invoke = |action: &str, request: &serde_json::Value| -> serde_json::Value {
        let output = invoke_raw(action, request);
        assert!(
            output.status.success(),
            "{action}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let plan = invoke(
        "initial-plan",
        &serde_json::json!({
            "schemaVersion":1,
            "members": ids.into_iter().enumerate().map(|(index,id)| serde_json::json!({"workItemId":id,"checkout":member_root(index).canonicalize().unwrap()})).collect::<Vec<_>>()
        }),
    );
    assert_eq!(plan["members"].as_array().unwrap().len(), 2);
    let request = serde_json::json!({
        "schemaVersion":1,
        "plan":plan,
        "review":{"planDigest":plan["planDigest"], "decision":"confirm_review", "recordedBy":"owner:fixture", "reason":"review precisely these two scoped members"}
    });
    let mut substituted = request.clone();
    substituted["plan"]["members"][0]["goal"] = serde_json::json!("different unreviewed task");
    let rejected = invoke_raw("initial-review", &substituted);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("initial_owner_batch_review_binding_invalid")
    );
    assert!(
        !root
            .join(".ai/evidence/task-authorization-batches")
            .exists()
    );
    let summary_path = |index: usize| {
        member_root(index).join(format!(".ai/work-items/active/{}.summary.json", ids[index]))
    };
    #[cfg(unix)]
    for relative in [".ai/decisions", ".ai/work-items/active"] {
        let member = member_root(1);
        let destination = member.join(relative);
        let preserved = sibling.path().join(if relative.ends_with("active") {
            "synthetic-preserved-active"
        } else {
            "synthetic-preserved-decisions"
        });
        let unrelated = tempfile::tempdir().unwrap();
        let original_summary = fs::read(summary_path(1)).unwrap();
        fs::rename(&destination, &preserved).unwrap();
        std::os::unix::fs::symlink(unrelated.path(), &destination).unwrap();
        let blocked = invoke_raw("initial-review", &request);
        assert!(!blocked.status.success(), "{blocked:?}");
        assert!(unrelated.path().read_dir().unwrap().next().is_none());
        assert!(
            !root
                .join(".ai/evidence/task-authorization-batches")
                .exists()
        );
        assert!(
            !member_root(0)
                .join(format!(".ai/decisions/{}.preflight-review.json", ids[0]))
                .exists()
        );
        fs::remove_file(&destination).unwrap();
        fs::rename(&preserved, &destination).unwrap();
        assert_eq!(fs::read(summary_path(1)).unwrap(), original_summary);
    }
    if linked {
        let config = member_root(1).join(".ai/cockpit.toml");
        let original = fs::read_to_string(&config).unwrap();
        let incompatible = original
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("repository_schema_version") {
                    "repository_schema_version = 999"
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_ne!(incompatible, original);
        fs::write(&config, incompatible).unwrap();
        let files = ["project.json", "agent-interface.json"]
            .map(|name| member_root(1).join(".ai").join(name));
        let originals = files.each_ref().map(|file| fs::read(file).unwrap());
        for (file, bytes) in files.iter().zip(&originals) {
            let mut value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            value["repositorySchemaVersion"] = serde_json::json!(999);
            fs::write(file, serde_json::to_vec(&value).unwrap()).unwrap();
        }
        let blocked = invoke_raw("initial-review", &request);
        assert!(!blocked.status.success(), "{blocked:?}");
        assert!(
            String::from_utf8_lossy(&blocked.stderr)
                .contains("initial_owner_batch_member_runtime_incompatible"),
            "{blocked:?}"
        );
        assert!(
            !root
                .join(".ai/evidence/task-authorization-batches")
                .exists()
        );
        fs::write(&config, original).unwrap();
        for (file, bytes) in files.iter().zip(originals) {
            fs::write(file, bytes).unwrap();
        }

        let git = cockpit_git::GitRepository::discover(member_root(1)).unwrap();
        let topology = git.topology().unwrap();
        let registration = topology.git_dir.join("gitdir");
        let preserved = topology.git_dir.join("gitdir.fixture-preserved");
        let original_summary = fs::read(summary_path(1)).unwrap();
        fs::rename(&registration, &preserved).unwrap();
        let blocked = invoke_raw("initial-review", &request);
        assert!(!blocked.status.success(), "{blocked:?}");
        assert!(
            !root
                .join(".ai/evidence/task-authorization-batches")
                .exists()
        );
        assert_eq!(fs::read(summary_path(1)).unwrap(), original_summary);
        fs::rename(&preserved, &registration).unwrap();
    }
    let original_b_summary = linked.then(|| fs::read(summary_path(1)).unwrap());
    let approval = if linked {
        let barrier = std::sync::Barrier::new(2);
        let [first, second] = std::thread::scope(|scope| {
            let review = || {
                barrier.wait();
                invoke("initial-review", &request)
            };
            let first = scope.spawn(review);
            let second = scope.spawn(review);
            [first.join().unwrap(), second.join().unwrap()]
        });
        assert_eq!(first["decisionDigest"], second["decisionDigest"]);
        assert_eq!(first["recordedAt"], second["recordedAt"]);
        for index in 0..2 {
            let states = [
                &first["application"][index]["state"],
                &second["application"][index]["state"],
            ];
            assert_eq!(
                states
                    .iter()
                    .filter(|state| state.as_str() == Some("recorded"))
                    .count(),
                1,
                "{first} {second}"
            );
            assert_eq!(
                states
                    .iter()
                    .filter(|state| state.as_str() == Some("already_recorded"))
                    .count(),
                1,
                "{first} {second}"
            );
        }
        first
    } else {
        let approval = invoke("initial-review", &request);
        assert!(
            approval["application"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["state"] == "recorded"),
            "{approval}"
        );
        approval
    };
    assert_eq!(approval["assurance"], "self_declared");
    assert_eq!(approval["members"].as_array().unwrap().len(), 2);
    let decision = |index: usize| {
        fs::read(member_root(index).join(format!(
            ".ai/decisions/{}.preflight-review.json",
            ids[index]
        )))
        .unwrap()
    };
    let before = [0, 1].map(decision);
    let repeated = invoke("initial-review", &request);
    assert_eq!(approval["decisionDigest"], repeated["decisionDigest"]);
    assert_eq!(before, [0, 1].map(decision));
    assert!(
        repeated["application"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["state"] == "already_recorded")
    );
    if let Some(original_b_summary) = original_b_summary {
        fs::write(summary_path(1), original_b_summary).unwrap();
        let aggregate = root
            .join(".ai/evidence/task-authorization-batches")
            .join(format!(
                "initial-{}.json",
                plan["planDigest"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches("sha256:")
            ));
        let retained = aggregate.with_extension("fixture-preserved");
        let before_summary = fs::read(summary_path(1)).unwrap();
        fs::rename(&aggregate, &retained).unwrap();
        let rejected = invoke_raw("initial-review", &request);
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(!aggregate.exists());
        assert_eq!(before_summary, fs::read(summary_path(1)).unwrap());
        assert_eq!(before, [0, 1].map(decision));
        fs::rename(&retained, &aggregate).unwrap();
        let checkout_a = member_root(0);
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(checkout_a)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
        };
        git(&["switch", "-qc", "synthetic-drift-after-decision"]);
        let resumed = invoke("initial-review", &request);
        let steps = resumed["application"].as_array().unwrap();
        assert_eq!(steps[0]["state"], "pending", "{resumed}");
        assert_eq!(steps[1]["state"], "recorded", "{resumed}");
        assert_eq!(resumed["decisionDigest"], approval["decisionDigest"]);
        assert_eq!(before, [0, 1].map(decision));
        git(&["switch", "-q", "linked-0"]);
    }
    for (index, id) in ids.into_iter().enumerate() {
        let root = member_root(index);
        let status =
            cockpit_repository::work_item_status_snapshot_with_runtime(root, id, &runtime).unwrap();
        let value = serde_json::to_value(status).unwrap();
        assert_eq!(
            value["taskAuthorization"]["state"], "active",
            "{id} {value}"
        );
        assert_eq!(value["taskAuthorization"]["assurance"], "self_declared");
        let caller = serde_json::json!({
            "schemaVersion": 1, "actor": format!("agent:{id}"), "assurance": "self_declared",
            "authoritySource":"conversation:fixture-owner-exact-two"
        });
        let status_with = |caller: &serde_json::Value, path: &str| {
            let response = cockpit_mcp::handle_request_for_repo(
                &serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                    "name":"work_item_status","arguments":{"workItemId":id,"authorizationRequest":{
                        "schemaVersion":1,"action":"run_verification","caller":caller,"paths":[path]
                    }}
                }}),
                root,
                &runtime,
            );
            assert_eq!(response["result"]["isError"], false, "{response}");
            response["result"]["structuredContent"]["authorizationAssessment"].clone()
        };
        let own_path = ["a.txt", "b.txt"][index];
        let other_path = ["b.txt", "a.txt"][index];
        assert_eq!(status_with(&caller, own_path)["authorized"], true);
        assert_eq!(status_with(&caller, other_path)["authorized"], false);
        let mut foreign = caller.clone();
        foreign["actor"] = serde_json::json!(format!("agent:{}", ids[1 - index]));
        assert_eq!(status_with(&foreign, own_path)["authorized"], false);
        let caller_file = tempfile::NamedTempFile::new().unwrap();
        fs::write(caller_file.path(), serde_json::to_vec(&caller).unwrap()).unwrap();
        let checkpoint = Command::new(binary)
            .args(["--task-caller"])
            .arg(caller_file.path())
            .args(["checkpoint", "--id", id, "--repo"])
            .arg(root)
            .output()
            .unwrap();
        assert!(
            checkpoint.status.success(),
            "{id}: {}",
            String::from_utf8_lossy(&checkpoint.stderr)
        );
        let request = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"verify","arguments":{"workItemId":id,"command":"true","args":[],"taskCaller":caller}
        }});
        let mut mcp = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
        }
        let result = mcp.wait_with_output().unwrap();
        assert!(result.status.success(), "{result:?}");
        let verified: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(verified["result"]["isError"], false, "{verified}");
        assert_eq!(
            verified["result"]["structuredContent"]["passed"], true,
            "{verified}"
        );
        assert_eq!(
            verified["result"]["structuredContent"]["processesSpawned"], 1,
            "{verified}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ordinary_cli_and_mcp_status_observe_hosted_common_directory_without_full_topology() {
    use std::io::Write;
    use std::process::Stdio;

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let repo = repository();
    let fixture = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    let linked = fixture.path().join("linked checkout 雪");
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    };
    cockpit_repository::attach(&root).unwrap();
    git(&["add", ".ai"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "synthetic attached baseline",
    ]);
    let mut observed = Vec::new();
    for (checkout, root, id) in [
        ("primary", &root, "WI-HOSTED-STATUS-PRIMARY"),
        ("linked", &linked, "WI-HOSTED-STATUS-LINKED"),
    ] {
        if checkout == "linked" {
            git(&[
                "worktree",
                "add",
                "-qb",
                "status-linked",
                linked.to_str().unwrap(),
            ]);
            cockpit_repository::attach(&linked).unwrap();
        }
        cockpit_repository::start_work_item_with_options(
            root,
            id,
            "read native status",
            "preserve ordinary status facts",
            &["README.md".into()],
            &cockpit_repository::WorkItemStartOptions {
                authority: "authorized".into(),
                verification_commands: vec!["git diff --check".into()],
                ..Default::default()
            },
        )
        .expect("start synthetic work item");
        let invoke = |surface: &str| {
            let trace = fixture
                .path()
                .canonicalize()
                .unwrap()
                .join(format!("{checkout}-{surface}.trace"));
            let mut command = Command::new(binary);
            command.env("GIT_TRACE2_EVENT", trace.as_os_str());
            let result = if surface == "cli" {
                command
                    .args(["work-item", "status", "--id", id, "--json", "--repo"])
                    .arg(root)
                    .output()
                    .unwrap()
            } else {
                let mut mcp = command
                    .args(["mcp", "--repo"])
                    .arg(root)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap();
                let request = serde_json::json!({
                    "jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                        "name":"work_item_status","arguments":{"workItemId":id}
                    }
                });
                writeln!(mcp.stdin.take().unwrap(), "{request}").unwrap();
                mcp.wait_with_output().unwrap()
            };
            assert!(result.status.success(), "{checkout}/{surface}: {result:?}");
            let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            let status = if surface == "cli" {
                response
            } else {
                assert_eq!(response["result"]["isError"], false, "{response}");
                response["result"]["structuredContent"].clone()
            };
            assert_eq!(status["workItemId"], id);
            assert!(status.get("hostedHandoff").is_none(), "{status}");
            let starts: Vec<Vec<String>> = std::fs::read_to_string(trace)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .filter(|event| event["event"] == "start")
                .map(|event| serde_json::from_value(event["argv"].clone()).unwrap())
                .collect();
            let count = |needle: &[&str]| {
                starts
                    .iter()
                    .filter(|args| {
                        args.iter().any(|arg| arg == "diff.autoRefreshIndex=false")
                            && args.windows(needle.len()).any(|window| {
                                window.iter().map(String::as_str).eq(needle.iter().copied())
                            })
                    })
                    .count()
            };
            let combined = count(&["rev-parse", "--is-inside-work-tree", "--git-common-dir"]);
            let relative = count(&["rev-parse", "--git-common-dir"]);
            let admin = count(&["rev-parse", "--git-dir"]);
            let branch = count(&["branch", "--show-current"]);
            eprintln!(
                "{checkout}/{surface}: git starts={}, combined={combined}, relative={relative}, admin={admin}, branch={branch}",
                starts.len()
            );
            (status, (combined, relative, admin, branch))
        };
        let (cli, cli_trace) = invoke("cli");
        let (mcp, mcp_trace) = invoke("mcp");
        assert_eq!(cli, mcp, "{checkout}");
        observed.push((checkout, cli_trace, mcp_trace));
    }
    for (checkout, cli_trace, mcp_trace) in observed {
        assert_eq!(cli_trace, (1, 0, 0, 0), "{checkout}/cli");
        assert_eq!(mcp_trace, (1, 0, 0, 0), "{checkout}/mcp");
    }
}
