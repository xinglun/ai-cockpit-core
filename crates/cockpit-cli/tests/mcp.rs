#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[cfg(target_os = "macos")]
#[path = "support/native_fixture.rs"]
mod native_fixture;

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "macos")]
use std::{fs, path::Path};

#[test]
fn mcp_command_serves_json_rpc_over_stdio() {
    let git_directory = tempfile::tempdir().expect("Git fixture");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(git_directory.path())
            .status()
            .expect("git init")
            .success()
    );
    let outside = tempfile::tempdir().expect("empty directory outside Git");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            &std::fs::read(binary).expect("read exact executable under test"),
        ),
    };
    let initialize = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "fixture", "version": "1"}
        }
    });
    let initialized = serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let list = serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}});
    let expected_tools = cockpit_mcp::handle_request(&list, &runtime);
    let hosted_invocation = serde_json::json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "invoke_hosted_object_effect", "arguments": {}}
    });
    for repository in [git_directory.path(), outside.path()] {
        let mut child = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(repository)
            .current_dir(outside.path())
            .env("PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("MCP over stdio");
        let mut stdin = child.stdin.take().expect("MCP request stream");
        for request in [&initialize, &initialized, &list, &hosted_invocation] {
            writeln!(stdin, "{request}").expect("MCP request");
        }
        drop(stdin);
        let output = child.wait_with_output().expect("MCP responses");
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        let responses = String::from_utf8(output.stdout).expect("UTF-8 JSON");
        let responses: Vec<serde_json::Value> = responses
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON-RPC frame per line"))
            .collect();
        assert_eq!(responses.len(), 3, "notification does not emit a response");
        assert_eq!(
            responses[0],
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools":{"listChanged":false}},
                    "serverInfo": {
                        "name": "ai-cockpit",
                        "version": runtime.runtime_version,
                        "runtimeDigest": runtime.runtime_digest,
                    },
                    "instructions": "When composing CLI calls, consult `ai-cockpit help --format json`. For MCP tools, use their declared schemas. Find capability_show in tools/list and pass only {\"document\":\"first-start\"} for the first-start procedure. Use only listed and authorized tools. Other operations require another authorized channel or a person."
                }
            })
        );
        assert_eq!(responses[1], expected_tools);
        let tools = responses[1]["result"]["tools"].as_array().unwrap();
        assert!(!tools.is_empty());
        assert!(
            !tools
                .iter()
                .any(|tool| tool["name"] == "invoke_hosted_object_effect")
        );
        assert_eq!(
            responses[2],
            serde_json::json!({
                "jsonrpc": "2.0", "id": 3,
                "error": {"code": -32602, "message": "unknown tool"}
            }),
        );
        assert!(!repository.join(".ai").exists());
    }
    assert_eq!(outside.path().read_dir().expect("empty fixture").count(), 0);
}

#[test]
fn cli_and_mcp_subprocesses_expose_equivalent_verification_decisions_and_metrics() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let repository = std::env::temp_dir().join(format!(
        "cockpit-cli-mcp-parity-{}-{suffix}",
        std::process::id()
    ));
    std::fs::create_dir_all(&repository).expect("repository");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&repository)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let cli = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&repository)
        .args(["--command", "true"])
        .output()
        .expect("CLI verify");
    #[cfg(not(target_os = "macos"))]
    assert!(cli.status.success());
    #[cfg(target_os = "macos")]
    assert!(cli.status.success());
    let cli: serde_json::Value = serde_json::from_slice(&cli.stdout).expect("CLI JSON");

    let mut mcp = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(&repository)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("MCP");
    mcp.stdin
        .as_mut()
        .expect("stdin")
        .write_all(
            br#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"verify","arguments":{"command":"true"}}}
"#,
        )
        .expect("MCP request");
    let mcp = mcp.wait_with_output().expect("MCP response");
    assert!(mcp.status.success());
    let mcp: serde_json::Value = serde_json::from_slice(&mcp.stdout).expect("MCP JSON");
    let mcp = &mcp["result"]["structuredContent"];

    for field in [
        "nodesPlanned",
        "nodesExecuted",
        "nodesReused",
        "rerunStale",
        "rerunUnknown",
        "protectedNodesExecuted",
        "protectedNodesSkipped",
        "processesSpawned",
        "processSpawnFailures",
        "gitCalls",
        "filesRead",
        "filesHashed",
        "passed",
        "results",
    ] {
        assert_eq!(cli[field], mcp[field], "parity field {field}");
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(cli["passed"], true);
        assert_eq!(mcp["passed"], true);
        for receipt in [&cli, mcp] {
            assert_eq!(receipt["executionRecords"][0]["exitCode"], 0);
            assert_eq!(receipt["executionRecords"][0]["commandResult"], "succeeded");
            assert!(receipt["executionRecords"][0]["cleanupUncertainty"].is_null());
            assert_eq!(
                receipt["executionRecords"][0]["unmanagedDescendantsUnproved"],
                true
            );
            assert_eq!(receipt["receiptCandidates"], serde_json::json!([]));
        }
    }
    std::fs::remove_dir_all(repository).expect("cleanup");
}

#[cfg(target_os = "macos")]
fn mcp_request(binary: &str, root: &Path, request: &serde_json::Value) -> serde_json::Value {
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("exact CLI-hosted MCP Runtime");
    let mut bytes = serde_json::to_vec(request).expect("MCP request JSON");
    bytes.push(b'\n');
    child
        .stdin
        .as_mut()
        .expect("MCP stdin")
        .write_all(&bytes)
        .expect("write MCP request");
    let output = child.wait_with_output().expect("MCP response");
    assert!(
        output.status.success(),
        "MCP host failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("MCP response JSON")
}

#[cfg(target_os = "macos")]
#[test]
fn mac_cli_hosted_mcp_preserves_failed_command_and_non_reuse() {
    let child = tempfile::tempdir().expect("failure fixture directory");
    let (manifest, target) = native_fixture::write_cargo_fixture(
        child.path(),
        "fn main() { std::process::exit(std::env::args().nth(1).unwrap().parse().unwrap()); }",
    );
    for (work_item_id, program, args, exit_code, command_result) in [(
        "WI-MCP-MAC-COMMAND-FAIL",
        "cargo",
        vec![
            "run",
            "--quiet",
            "--offline",
            "--manifest-path",
            manifest.to_str().unwrap(),
            "--target-dir",
            target.to_str().unwrap(),
            "--",
            "7",
        ],
        7,
        "failed",
    )] {
        let directory = tempfile::tempdir().expect("isolated repository");
        let root = fs::canonicalize(directory.path()).expect("canonical repository");
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .expect("git init")
                .success()
        );
        fs::write(root.join("README.md"), "Mac MCP cleanup fixture\n").expect("README");
        assert!(
            Command::new("git")
                .args(["add", "README.md"])
                .current_dir(&root)
                .status()
                .expect("git add")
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
                    "-qm",
                    "fixture",
                ])
                .current_dir(&root)
                .status()
                .expect("git commit")
                .success()
        );
        let pinned_executable = crate::stable_fixture_cli::path();
        let binary = pinned_executable.as_str();
        let run = |args: &[&str]| {
            Command::new(binary)
                .args(args)
                .args(["--repo"])
                .arg(&root)
                .output()
                .expect("exact CLI Runtime")
        };
        for args in [
            vec![
                "start",
                "--deliverable",
                "repository_work",
                "--id",
                work_item_id,
                "--intent",
                "record Mac MCP command results honestly",
                "--goal",
                "keep descendant cleanup uncertainty visible",
                "--scope",
                "README.md",
                "--authority",
                "authorized",
                "--acceptance",
                "A1: cleanup remains unknown",
                "--required-evidence",
                "verification",
            ],
            vec![
                "preflight",
                "--contract",
                ".ai/work-items/active/WI-MCP-MAC-COMMAND-FAIL.contract.json",
            ],
            vec!["checkpoint", "--id", work_item_id],
        ] {
            let output = run(&args);
            assert!(
                output.status.success(),
                "args={args:?}, stderr={}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let controls = tempfile::NamedTempFile::new().expect("controls input");
        fs::write(
            controls.path(),
            serde_json::to_vec(&serde_json::json!({
                "acceptanceEvidence": [{
                    "acceptanceId": "A1",
                    "evidence": [{
                        "type": "test", "path": "README.md",
                        "locator": "Mac MCP cleanup fixture", "verification": "passed"
                    }]
                }],
                "intentAlignment": {"state": "resolved", "evidence": ["README.md"]}
            }))
            .expect("controls JSON"),
        )
        .expect("write controls");
        let controlled = run(&[
            "work-item",
            "controls",
            "--id",
            work_item_id,
            "--input",
            controls.path().to_str().expect("controls path"),
        ]);
        assert!(
            controlled.status.success(),
            "controls: {}",
            String::from_utf8_lossy(&controlled.stderr)
        );

        let verification = mcp_request(
            binary,
            &root,
            &serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "verify", "arguments": {
                    "workItemId": work_item_id, "command": program, "args": args
                }}
            }),
        );
        assert_eq!(verification["result"]["isError"], true, "{verification}");
        let attempts = fs::read_dir(root.join(".ai/evidence"))
            .expect("durable evidence")
            .map(|entry| entry.expect("evidence entry"))
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("{work_item_id}.verification-attempt."))
            })
            .map(|entry| {
                serde_json::from_slice::<serde_json::Value>(
                    &fs::read(entry.path()).expect("attempt bytes"),
                )
                .expect("attempt JSON")
            })
            .filter(|value| value["kind"] == "verification_attempt")
            .collect::<Vec<_>>();
        assert_eq!(attempts.len(), 1, "one durable terminal attempt");
        let attempt = &attempts[0];
        let record = &attempt["executionRecords"][0];
        assert_eq!(attempt["state"], "execution_failed");
        assert_eq!(attempt["passed"], false);
        assert_eq!(record["exitCode"], exit_code);
        assert_eq!(record["commandResult"], command_result);
        assert!(record["cleanupUncertainty"].is_null());
        assert_eq!(record["unmanagedDescendantsUnproved"], true);
        assert_eq!(
            attempt["receipt"]["receiptCandidates"],
            serde_json::json!([])
        );
        assert!(
            !root
                .join(format!(".ai/evidence/{work_item_id}.verification.json"))
                .exists()
        );

        let outcome = mcp_request(
            binary,
            &root,
            &serde_json::json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "work_item_outcome", "arguments": {
                    "workItemId": work_item_id, "delivery": false
                }}
            }),
        );
        assert_eq!(outcome["result"]["isError"], false);
        assert_ne!(
            outcome["result"]["structuredContent"]["outcome"]["decisionState"],
            "green"
        );

        let runtime = cockpit_protocol::RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest: cockpit_core::Digest::sha256_bytes(
                &fs::read(binary).expect("exact Runtime bytes"),
            ),
        };
        let snapshot = cockpit_git::GitRepository::discover(&root)
            .expect("repository")
            .snapshot()
            .expect("current snapshot");
        assert_eq!(
            attempt["repositorySnapshotDigest"],
            cockpit_repository::snapshot_digest(&snapshot)
                .expect("snapshot digest")
                .to_string()
        );
        let request = cockpit_repository::RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program: program.into(),
            args: args.into_iter().map(str::to_owned).collect(),
            scope: vec!["**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 2,
            work_item_id: Some(work_item_id.into()),
            timeout_seconds: None,
            policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
        };
        assert!(
            cockpit_repository::load_reusable_verification_attempt(
                &root,
                work_item_id,
                &[request],
                &snapshot,
                &runtime,
            )
            .expect("reuse admission")
            .is_none(),
            "a failed command cannot be reused even with matching current identity"
        );
    }
}

fn files_outside_git(root: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).expect("list fixture") {
            let entry = entry.expect("fixture entry");
            let path = entry.path();
            if entry.file_type().expect("entry type").is_dir() {
                if entry.file_name() != ".git" {
                    pending.push(path);
                }
                continue;
            }
            let name = path
                .strip_prefix(root)
                .expect("fixture relative path")
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            files.insert(name, std::fs::read(&path).expect("read fixture file"));
        }
    }
    files
}

#[test]
fn mcp_index_knowledge_query_filters_match_cli() {
    const FIRST: &str = "WI-990001-first";
    const SECOND: &str = "WI-990002-second";
    let repository = tempfile::tempdir().expect("repository fixture");
    let root = repository.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init")
            .success()
    );
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let attached = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(root)
        .output()
        .expect("attach fixture");
    assert!(
        attached.status.success(),
        "{}",
        String::from_utf8_lossy(&attached.stderr)
    );
    let archive = root.join(".ai/work-items/archive");
    std::fs::create_dir_all(&archive).expect("archive directory");
    for id in [FIRST, SECOND] {
        std::fs::write(archive.join(format!("{id}.archive.json")), "{}")
            .expect("synthetic archive marker");
        std::fs::write(
            archive.join(format!("{id}.contract.json")),
            serde_json::json!({
                "intent": format!("synthetic transport record {id}"),
                "scope": ["docs/**"]
            })
            .to_string(),
        )
        .expect("synthetic contract");
    }
    let before = files_outside_git(root);

    let cases: [(&[&str], serde_json::Value, usize); 4] = [
        (&[], serde_json::json!({}), 2),
        (
            &["--state", "archived"],
            serde_json::json!({"state": "archived"}),
            2,
        ),
        (
            &["--work-item-id", SECOND],
            serde_json::json!({"workItemId": SECOND}),
            1,
        ),
        (
            &["--topic", "absent-topic"],
            serde_json::json!({"topic": "absent-topic"}),
            0,
        ),
    ];
    let mut derived = None;
    for (index, (flags, arguments, expected)) in cases.into_iter().enumerate() {
        let output = Command::new(binary)
            .args(["knowledge", "query", "--repo"])
            .arg(root)
            .args(flags)
            .output()
            .expect("CLI knowledge query");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let cli: serde_json::Value = serde_json::from_slice(&output.stdout).expect("CLI JSON");

        let mut child = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("MCP");
        let request = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "knowledge_query", "arguments": arguments}
        });
        writeln!(child.stdin.take().expect("MCP stdin"), "{request}").expect("MCP request");
        let output = child.wait_with_output().expect("MCP response");
        assert!(output.status.success());
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).expect("MCP JSON");
        let mcp = &response["result"]["structuredContent"];

        for field in ["schemaVersion", "matchCount", "results"] {
            assert_eq!(cli[field], mcp[field], "case {index} field {field}");
        }
        assert_eq!(
            cli["projection"]["sourceDigest"], mcp["projection"]["sourceDigest"],
            "case {index}"
        );
        assert!(cli["projection"]["sourceDigest"].is_string());
        assert_eq!(cli["matchCount"], expected, "case {index}");
        assert_eq!(
            cli["projection"]["materialization"],
            if index == 0 { "created" } else { "reused" },
            "case {index}"
        );
        assert_eq!(mcp["projection"]["materialization"], "reused");
        let ids = cli["results"]
            .as_array()
            .expect("results")
            .iter()
            .map(|record| record["workItemId"].as_str().expect("identity").to_owned())
            .collect::<Vec<_>>();
        match expected {
            2 => assert_eq!(ids, [FIRST, SECOND]),
            1 => assert_eq!(ids, [SECOND]),
            _ => assert!(ids.is_empty()),
        }

        let mut after = files_outside_git(root);
        let added = [
            ".ai/knowledge/index.json".to_owned(),
            format!(".ai/knowledge/{FIRST}.json"),
            format!(".ai/knowledge/{SECOND}.json"),
        ]
        .map(|name| {
            let bytes = after.remove(&name).expect("derived knowledge file");
            (name, bytes)
        });
        assert_eq!(after, before, "case {index} changed other files");
        match &derived {
            None => derived = Some(added),
            Some(first) => assert_eq!(&added, first, "case {index} rewrote derived files"),
        }
    }
}
