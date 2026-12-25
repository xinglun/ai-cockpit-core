#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

const ITEM: &str = "WI-SYNTHETIC-DECLARED-SUCCESS";

fn output(repo: &Path, args: &[&str]) -> Output {
    let command_words = if matches!(args[0], "work-item" | "profile") {
        2
    } else {
        1
    };
    let (command, options) = args.split_at(command_words);
    Command::new(crate::stable_fixture_cli::path())
        .args(command)
        .arg("--repo")
        .arg(repo)
        .args(options)
        .env("CARGO_TARGET_DIR", repo.join("target"))
        .current_dir(repo)
        .output()
        .expect("CLI invocation")
}

fn run(repo: &Path, args: &[&str]) -> Value {
    let result = output(repo, args);
    assert!(
        result.status.success(),
        "args={args:?}, stdout={}, stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).expect("CLI JSON")
}

fn mcp(repo: &Path, arguments: Value) -> Value {
    let mut child = Command::new(crate::stable_fixture_cli::path())
        .args(["mcp", "--repo"])
        .arg(repo)
        .env("CARGO_TARGET_DIR", repo.join("target"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("MCP process");
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "verify", "arguments": arguments}
    });
    std::io::Write::write_all(
        child.stdin.as_mut().expect("MCP stdin"),
        format!("{request}\n").as_bytes(),
    )
    .expect("MCP request");
    let response = child.wait_with_output().expect("MCP response");
    assert!(response.status.success());
    serde_json::from_slice(&response.stdout).expect("MCP JSON")
}

fn git(repo: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(repo)
            .args(args)
            .status()
            .expect("Git")
            .success()
    );
}

fn state_tree(path: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn collect(
        path: &Path,
        root: &Path,
        entries: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) {
        for entry in fs::read_dir(path).expect("state directory") {
            let entry = entry.expect("state entry");
            let kind = entry.file_type().expect("state entry type");
            if kind.is_dir() {
                collect(&entry.path(), root, entries);
            } else {
                assert!(kind.is_file(), "state contains a non-regular entry");
                let relative = entry
                    .path()
                    .strip_prefix(root)
                    .expect("state relative path")
                    .to_path_buf();
                entries.insert(relative, fs::read(entry.path()).expect("state file bytes"));
            }
        }
    }
    let mut entries = std::collections::BTreeMap::new();
    collect(path, path, &mut entries);
    entries
}

fn head(repo: &Path) -> Vec<u8> {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("Git HEAD");
    assert!(output.status.success());
    output.stdout
}

fn prepared_failure_fixture(item: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let fixture = tempfile::tempdir().expect("temporary failure fixture");
    let repo = fixture.path().canonicalize().expect("temporary repo");
    fs::create_dir(repo.join("src")).expect("source directory");
    fs::write(
        repo.join("src/lib.rs"),
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn benign_fixture_fails_validation() {\n        assert_eq!(1, 2);\n    }\n}\n",
    )
    .expect("source file");
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"declared-failure-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("Cargo manifest fixture");
    fs::write(
        repo.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"declared-failure-fixture\"\nversion = \"0.1.0\"\n",
    )
    .expect("Cargo lock fixture");
    fs::write(repo.join(".gitignore"), "target/\n").expect("fixture ignore");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    run(&repo, &["attach"]);
    run(
        &repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            item,
            "--intent",
            "record a failed declared check accurately",
            "--goal",
            "retain nonzero validation as incomplete evidence",
            "--scope",
            "src/lib.rs",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: the validation failure remains visible",
            "--required-evidence",
            "verification",
        ],
    );
    let contract_path = repo.join(format!(".ai/work-items/active/{item}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    contract["verification"] = json!([{
        "check":"cargo test --locked --offline",
        "required":true
    }]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("Contract encoding"),
    )
    .expect("write Contract fixture");
    run(
        &repo,
        &[
            "preflight",
            "--contract",
            contract_path.to_str().expect("Contract path"),
        ],
    );
    run(&repo, &["checkpoint", "--id", item]);
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "src/lib.rs",
                    "locator": "synthetic failing validation",
                    "verification": "pending"
                }]
            }],
            "intentAlignment": {"state":"resolved","evidence":["src/lib.rs"]}
        }))
        .expect("controls encoding"),
    )
    .expect("write controls fixture");
    run(
        &repo,
        &[
            "work-item",
            "controls",
            "--id",
            item,
            "--input",
            controls.path().to_str().expect("controls path"),
        ],
    );
    (fixture, repo)
}

#[cfg(target_os = "linux")]
fn execution_failed_attempts(repo: &Path, item: &str) -> Vec<Value> {
    fs::read_dir(repo.join(".ai/evidence"))
        .expect("evidence entries")
        .map(|entry| entry.expect("evidence entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&format!("{item}.verification-attempt.")))
        })
        .map(|path| {
            serde_json::from_slice::<Value>(&fs::read(path).expect("attempt bytes"))
                .expect("attempt JSON")
        })
        .filter(|attempt| attempt["state"] == "execution_failed")
        .collect()
}

#[test]
fn one_authorized_declared_benign_check_writes_a_bound_receipt() {
    let fixture = tempfile::tempdir().expect("temporary fixture");
    let repo = fixture.path().canonicalize().expect("temporary repo");
    fs::create_dir(repo.join("src")).expect("source directory");
    fs::write(repo.join("src/lib.rs"), "pub fn fixture() {}\n").expect("source file");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    run(&repo, &["attach"]);
    run(
        &repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            ITEM,
            "--intent",
            "run a declared benign verification check",
            "--goal",
            "record a bound verification receipt",
            "--scope",
            "src/lib.rs",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: the declared check passes",
            "--required-evidence",
            "verification",
        ],
    );
    let contract_path = repo.join(format!(".ai/work-items/active/{ITEM}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    contract["verification"] = json!([{"check":"true","required":true}]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("Contract encoding"),
    )
    .expect("write Contract fixture");
    run(
        &repo,
        &[
            "preflight",
            "--contract",
            contract_path.to_str().expect("Contract path"),
        ],
    );
    run(&repo, &["checkpoint", "--id", ITEM]);
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "src/lib.rs",
                    "locator": "declared benign check",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {"state":"resolved","evidence":["src/lib.rs"]}
        }))
        .expect("controls encoding"),
    )
    .expect("write controls fixture");
    run(
        &repo,
        &[
            "work-item",
            "controls",
            "--id",
            ITEM,
            "--input",
            controls.path().to_str().expect("controls path"),
        ],
    );

    let source_before =
        fs::read(repo.join("src/lib.rs")).expect("source bytes before verification");
    let head_before = head(&repo);
    let state_before = state_tree(&repo.join(".ai"));
    let contract_before = fs::read(&contract_path).expect("Contract before verification");
    let result = run(&repo, &["verify", "--work-item", ITEM, "--node", "true"]);
    let contract_after = fs::read(&contract_path).expect("Contract after verification");
    let state_after = state_tree(&repo.join(".ai"));
    let changed_state_paths = state_after
        .iter()
        .filter(|(path, bytes)| state_before.get(*path) != Some(*bytes))
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    let removed_state_paths = state_before
        .keys()
        .filter(|path| !state_after.contains_key(*path))
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        removed_state_paths.is_empty(),
        "removed state paths: {removed_state_paths:?}"
    );
    assert_eq!(
        fs::read(repo.join("src/lib.rs")).expect("source bytes after verification"),
        source_before
    );
    assert_eq!(contract_after, contract_before);
    assert_eq!(head(&repo), head_before);
    let transaction_initialization: [(&str, &[u8]); 5] = [
        ("evidence/.cockpit-transactions/.gitignore", b"*\n"),
        ("work-items/active/.cockpit-transactions/.gitignore", b"*\n"),
        ("locks/.cockpit-transactions/.gitignore", b"*\n"),
        (
            "locks/.cockpit-transactions/fence-ignore",
            b"/.gitignore\n/*.verification-pending\n",
        ),
        (
            "locks/.gitignore",
            b"/.gitignore\n/*.verification-pending\n",
        ),
    ];
    for (path, expected) in transaction_initialization {
        let path = Path::new(path);
        assert!(
            !state_before.contains_key(path),
            "expected first publication at {path:?}"
        );
        assert_eq!(
            state_after.get(path).map(Vec::as_slice),
            Some(expected),
            "unexpected transaction initialization at {path:?}"
        );
    }
    let selected_path = format!("evidence/.cockpit-transactions/.{ITEM}.verification-selected");
    let result_paths = [
        format!("evidence/.cockpit-transactions/.{ITEM}.verification-result"),
        format!("work-items/active/.cockpit-transactions/.{ITEM}.verification-result"),
    ];
    assert!(!state_before.contains_key(Path::new(&selected_path)));
    assert_eq!(
        state_after
            .get(Path::new(&selected_path))
            .map(Vec::as_slice),
        Some(b"verification-record-v1".as_slice())
    );
    for path in &result_paths {
        assert!(!state_before.contains_key(Path::new(path)));
    }
    let evidence_generation = state_after.get(Path::new(&result_paths[0])).unwrap();
    let active_generation = state_after.get(Path::new(&result_paths[1])).unwrap();
    assert_eq!(evidence_generation, active_generation);
    let generation: Value = serde_json::from_slice(evidence_generation).unwrap();
    assert_eq!(generation["schema_version"], 1);
    assert_eq!(generation["work_item"], ITEM);
    assert_eq!(
        generation["contract"]["digest"],
        cockpit_core::Digest::sha256_bytes(&contract_before).to_string()
    );
    assert!(generation["files"][0]["digest"].as_str().is_some());
    let active_prefix = format!("work-items/active/{ITEM}.");
    let evidence_prefix = format!("evidence/{ITEM}.");
    assert!(
        changed_state_paths
            .iter()
            .all(|path| path.to_string_lossy().starts_with(&evidence_prefix)
                || path.to_string_lossy().starts_with(&active_prefix)
                || path == Path::new(&selected_path)
                || result_paths
                    .iter()
                    .any(|expected| path == Path::new(expected))
                || transaction_initialization
                    .iter()
                    .any(|(initialized, _)| path == Path::new(initialized))),
        "unexpected lifecycle writes: {changed_state_paths:?}"
    );
    assert_eq!(result["passed"], true);
    assert_eq!(result["nodesPlanned"], 1);
    assert_eq!(result["nodesExecuted"], 1);
    assert_eq!(result["processesSpawned"], 1);
    assert_eq!(result["executionRecords"].as_array().map(Vec::len), Some(1));
    assert_eq!(result["executionRecords"][0]["nodeId"], "true");
    assert_eq!(result["executionRecords"][0]["spawned"], true);
    assert_eq!(result["executionRecords"][0]["exitCode"], 0);

    let evidence_path = repo.join(format!(".ai/evidence/{ITEM}.verification.json"));
    let evidence: Value =
        serde_json::from_slice(&fs::read(evidence_path).expect("evidence")).expect("evidence JSON");
    let receipt = &evidence["receipt"];
    assert_eq!(receipt["workItemId"], ITEM);
    assert_eq!(receipt["processesSpawned"], 1);
    assert_eq!(
        receipt["executionRecords"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(receipt["executionRecords"][0]["nodeId"], "true");
    assert_eq!(receipt["executionRecords"][0]["spawned"], true);
    assert_eq!(receipt["executionRecords"][0]["passed"], true);
    assert_eq!(receipt["executionRecords"][0]["exitCode"], 0);
    assert!(
        receipt["repositoryId"]
            .as_str()
            .is_some_and(|x| x.starts_with("sha256:"))
    );
    assert!(
        receipt["runtimeDigest"]
            .as_str()
            .is_some_and(|x| x.starts_with("sha256:"))
    );
    assert!(
        evidence["repositorySnapshotDigest"]
            .as_str()
            .is_some_and(|x| x.starts_with("sha256:"))
    );
    assert!(
        evidence["contractDigest"]
            .as_str()
            .is_some_and(|x| x.starts_with("sha256:"))
    );
    assert_eq!(receipt["repositoryId"], evidence["repositoryId"]);
    assert_eq!(receipt["runtimeDigest"], evidence["runtimeDigest"]);

    let completed_attempts = fs::read_dir(repo.join(".ai/evidence"))
        .expect("evidence entries")
        .map(|entry| entry.expect("evidence entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&format!("{ITEM}.verification-attempt.")))
        })
        .map(|path| {
            serde_json::from_slice::<Value>(&fs::read(path).expect("attempt bytes"))
                .expect("attempt JSON")
        })
        .filter(|attempt| attempt["state"] == "execution_completed")
        .collect::<Vec<_>>();
    assert_eq!(completed_attempts.len(), 1);
    let attempt = &completed_attempts[0];
    assert_eq!(attempt["kind"], "verification_attempt");
    assert_eq!(attempt["passed"], true);
    assert_eq!(attempt["workItemId"], ITEM);
    assert_eq!(attempt["repositoryId"], evidence["repositoryId"]);
    assert_eq!(attempt["contractDigest"], evidence["contractDigest"]);
    assert_eq!(
        attempt["repositorySnapshotDigest"],
        evidence["repositorySnapshotDigest"]
    );
    assert_eq!(attempt["runtimeDigest"], evidence["runtimeDigest"]);
    assert_eq!(attempt["processesSpawned"], 1);
    assert_eq!(&attempt["receipt"], receipt);
    assert_eq!(evidence["passed"], true);
}

#[cfg(target_os = "linux")]
#[test]
fn cli_and_mcp_keep_a_real_nonzero_declared_check_incomplete() {
    let cli_item = "WI-SYNTHETIC-DECLARED-FAILURE-CLI";
    let (_cli_fixture, cli_repo) = prepared_failure_fixture(cli_item);
    let cli_output = output(&cli_repo, &["verify", "--work-item", cli_item]);
    assert!(!cli_output.status.success());
    let cli_receipt: Value = serde_json::from_slice(&cli_output.stdout).unwrap_or_else(|error| {
        panic!(
            "CLI failure receipt JSON: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&cli_output.stdout),
            String::from_utf8_lossy(&cli_output.stderr)
        )
    });
    assert_eq!(cli_receipt["passed"], false);
    assert_eq!(cli_receipt["processesSpawned"], 1);
    assert!(
        cli_receipt["executionRecords"][0]["exitCode"]
            .as_i64()
            .is_some_and(|code| code != 0)
    );
    assert_eq!(cli_receipt["executionRecords"][0]["passed"], false);
    let cli_attempts = execution_failed_attempts(&cli_repo, cli_item);
    assert_eq!(cli_attempts.len(), 1);
    assert_eq!(cli_attempts[0]["passed"], false);
    assert_eq!(cli_attempts[0]["receipt"]["passed"], false);
    assert!(
        !cli_repo
            .join(format!(".ai/evidence/{cli_item}.verification.json"))
            .exists()
    );

    let mcp_item = "WI-SYNTHETIC-DECLARED-FAILURE-MCP";
    let (_mcp_fixture, mcp_repo) = prepared_failure_fixture(mcp_item);
    let response = mcp(
        &mcp_repo,
        json!({
            "workItemId":mcp_item,
            "command":"cargo",
            "args":["test","--locked","--offline"]
        }),
    );
    assert!(response["result"]["isError"] == true, "{response}");
    let mcp_attempts = execution_failed_attempts(&mcp_repo, mcp_item);
    assert_eq!(mcp_attempts.len(), 1, "{response}");
    assert_eq!(mcp_attempts[0]["passed"], false);
    assert_eq!(mcp_attempts[0]["receipt"]["passed"], false);
    assert_eq!(mcp_attempts[0]["processesSpawned"], 1);
    assert!(
        mcp_attempts[0]["executionRecords"][0]["exitCode"]
            .as_i64()
            .is_some_and(|code| code != 0)
    );
    assert_eq!(mcp_attempts[0]["executionRecords"][0]["passed"], false);
    assert!(
        !mcp_repo
            .join(format!(".ai/evidence/{mcp_item}.verification.json"))
            .exists()
    );
}

#[test]
fn declared_resolution_preserves_multiple_checks_and_rejects_duplicate_node_identity() {
    let item = "WI-SYNTHETIC-DECLARED-RESOLUTION";
    let (_fixture, repo) = prepared_failure_fixture(item);
    let contract_path = repo.join(format!(".ai/work-items/active/{item}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    contract["verification"] = json!([
        {"check":"cargo test --locked --offline","required":true},
        {"check":"cargo check --target-dir <repo>","required":true}
    ]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("Contract encoding"),
    )
    .expect("write multiple-check Contract");

    let commands = cockpit_repository::resolve_declared_verification_commands(&repo, item, false)
        .expect("resolve multiple declared checks")
        .commands;
    assert_eq!(commands.len(), 2);
    assert_eq!(
        commands[0].node_id.as_deref(),
        Some("cargo test --locked --offline")
    );
    assert_eq!(commands[0].program, "cargo");
    assert_eq!(
        commands[0].args,
        vec![
            "test".to_owned(),
            "--locked".to_owned(),
            "--offline".to_owned()
        ]
    );
    assert_eq!(
        commands[1].node_id.as_deref(),
        Some("cargo check --target-dir <repo>")
    );
    assert_eq!(commands[1].program, "cargo");
    assert_eq!(
        commands[1].args,
        vec![
            "check".to_owned(),
            "--target-dir".to_owned(),
            repo.to_string_lossy().into_owned()
        ]
    );

    contract["verification"] = json!([
        {"check":"cargo test --locked --offline","required":true},
        {"check":"cargo  test --locked --offline","required":true}
    ]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("duplicate Contract encoding"),
    )
    .expect("write duplicate-check Contract");
    let duplicate = cockpit_repository::resolve_declared_verification_commands(&repo, item, false);
    assert!(
        duplicate
            .expect_err("normalized duplicate command identity must be rejected")
            .to_string()
            .contains("duplicate declared verification command")
    );
}

#[test]
fn default_verification_plan_uses_the_same_locked_workspace_command_in_cli_and_mcp() {
    let fixture = tempfile::tempdir().expect("temporary default-command fixture");
    let repo = fixture.path().canonicalize().expect("fixture repository");
    fs::create_dir(repo.join("src")).expect("source directory");
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"default-command-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    fs::write(
        repo.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"default-command-fixture\"\nversion = \"0.1.0\"\n",
    )
    .expect("lockfile");
    fs::write(repo.join("src/lib.rs"), "pub fn fixture() {}\n").expect("source");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );

    let cli_output = output(&repo, &["verify", "--plan-only"]);
    assert!(
        cli_output.status.success(),
        "stdout={}, stderr={}",
        String::from_utf8_lossy(&cli_output.stdout),
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_plan: Value = serde_json::from_slice(&cli_output.stdout).expect("CLI plan JSON");
    let mcp_response = mcp(&repo, json!({"planOnly":true}));
    assert_eq!(mcp_response["result"]["isError"], false, "{mcp_response}");
    let mcp_plan = &mcp_response["result"]["structuredContent"];
    let expected_args = json!(["test", "--locked", "--workspace"]);

    assert_eq!(cli_plan["state"], "planned");
    assert_eq!(cli_plan["processesSpawned"], 0);
    assert_eq!(cli_plan["coverageManifest"]["sourceArgs"], expected_args);
    assert_eq!(mcp_plan["state"], "planned");
    assert_eq!(mcp_plan["processesSpawned"], 0);
    assert_eq!(mcp_plan["requests"][0]["program"], "cargo");
    assert_eq!(mcp_plan["requests"][0]["args"], expected_args);
}

#[test]
fn explicit_single_command_plan_matches_cli_mcp_request_projection() {
    let fixture = tempfile::tempdir().expect("temporary command-plan fixture");
    let repo = fixture.path();
    fs::write(repo.join("README.md"), "synthetic plan fixture\n").expect("fixture file");
    git(repo, &["init", "-q"]);
    git(repo, &["add", "."]);
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    let cli_output = output(
        repo,
        &[
            "verify",
            "--plan-only",
            "--command",
            "true",
            "--args",
            "alpha,beta",
        ],
    );
    assert!(
        cli_output.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_output.stderr)
    );
    let cli_plan: Value = serde_json::from_slice(&cli_output.stdout).expect("CLI plan JSON");
    let mcp_response = mcp(
        repo,
        json!({"planOnly":true,"command":"true","args":["alpha","beta"]}),
    );
    assert_eq!(mcp_response["result"]["isError"], false, "{mcp_response}");
    let mcp_plan = &mcp_response["result"]["structuredContent"];
    assert_eq!(cli_plan["state"], "planned");
    assert_eq!(mcp_plan["state"], "planned");
    assert_eq!(cli_plan["processesSpawned"], 0);
    assert_eq!(mcp_plan["processesSpawned"], 0);
    assert_eq!(cli_plan["requests"][0], mcp_plan["requests"][0]);
    assert_eq!(cli_plan["requests"][0]["nodeId"], "project-command-0");
    assert_eq!(cli_plan["requests"][0]["program"], "true");
    assert_eq!(cli_plan["requests"][0]["args"], json!(["alpha", "beta"]));
}

#[test]
fn shared_default_verification_detection_uses_project_files_only() {
    let fixture = tempfile::tempdir().expect("temporary command-detection fixture");
    let root = fixture.path();
    fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n").expect("workspace manifest");
    fs::write(root.join("Cargo.lock"), "version = 4\n").expect("workspace lockfile");

    let locked = cockpit_repository::detect_default_verification_commands(root);
    assert_eq!(
        locked,
        vec![cockpit_repository::ResolvedDeclaredVerificationCommand {
            node_id: None,
            program: "cargo".into(),
            args: vec!["test".into(), "--locked".into(), "--workspace".into()],
        }]
    );

    fs::remove_file(root.join("Cargo.lock")).expect("remove lockfile");
    let unlocked = cockpit_repository::detect_default_verification_commands(root);
    assert_eq!(
        unlocked[0].args,
        vec!["test".to_owned(), "--workspace".to_owned()]
    );

    fs::remove_file(root.join("Cargo.toml")).expect("remove workspace manifest");
    fs::write(root.join("package.json"), "{}\n").expect("package manifest");
    let node = cockpit_repository::detect_default_verification_commands(root);
    assert_eq!(
        node,
        vec![cockpit_repository::ResolvedDeclaredVerificationCommand {
            node_id: None,
            program: "npm".into(),
            args: vec!["test".into()],
        }]
    );

    fs::remove_file(root.join("package.json")).expect("remove package manifest");
    assert!(cockpit_repository::detect_default_verification_commands(root).is_empty());
}

fn exact_verification_binding_fixture(item: &str) -> tempfile::TempDir {
    let fixture = tempfile::tempdir().expect("verification binding fixture");
    let repo = fixture.path();
    fs::write(repo.join("README.md"), "Synthetic glossary.\n").expect("README");
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["add", "README.md"]);
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "baseline",
        ],
    );
    run(repo, &["attach", "--non-interactive"]);
    let started = run(
        repo,
        &[
            "start",
            "--prepare",
            "--id",
            item,
            "--deliverable",
            "repository_work",
            "--intent",
            "Update synthetic README glossary",
            "--goal",
            "Improve local documentation",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--verification",
            "git diff --check",
            "--required-evidence",
            "verification",
        ],
    );
    assert_eq!(started["state"], "checkpointed", "{started}");
    fs::write(
        repo.join("README.md"),
        "Synthetic glossary.\nUpdated term.\n",
    )
    .expect("README update");
    git(repo, &["add", "README.md"]);
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "README change",
        ],
    );
    let material = Command::new(crate::stable_fixture_cli::path())
        .args(["work-item", "material-review", "plan", "--repo"])
        .arg(repo)
        .args(["--id", item])
        .current_dir(repo)
        .output()
        .expect("material plan");
    assert!(
        material.status.success(),
        "material plan: {}",
        String::from_utf8_lossy(&material.stderr)
    );
    let contract = repo.join(format!(".ai/work-items/active/{item}.contract.json"));
    run(
        repo,
        &[
            "preflight",
            "--contract",
            contract.to_str().expect("Contract path"),
        ],
    );
    let status = run(repo, &["work-item", "status", "--id", item, "--json"]);
    assert_eq!(status["blocking"], false, "{status}");
    assert_eq!(status["blockers"], json!([]), "{status}");
    assert!(
        status["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("run_verification")),
        "{status}"
    );
    fixture
}

#[test]
fn explicit_work_item_verification_rejects_undeclared_program_and_args_before_spawn() {
    let item = "WI-VERIFY-BINDING";
    for (program, arg) in [("true", None), ("git", Some("--args=diff,--stat"))] {
        for mode in ["--plan-only", "--fresh"] {
            let fixture = exact_verification_binding_fixture(item);
            let mut args = vec!["verify", "--work-item", item, "--command", program, mode];
            if let Some(arg) = arg {
                args.push(arg);
            }
            let result = output(fixture.path(), &args);
            assert!(
                !result.status.success(),
                "undeclared command admitted: args={args:?}, stdout={}, stderr={}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            let blocked: Value =
                serde_json::from_slice(&result.stdout).expect("structured rejection");
            assert_eq!(blocked["state"], "blocked", "{blocked}");
            assert_eq!(blocked["attempt"]["processesSpawned"], 0, "{blocked}");
            assert!(
                blocked["diagnostic"]
                    .as_str()
                    .expect("diagnostic")
                    .contains("verification_command_not_declared"),
                "{blocked}"
            );
        }
    }
}

#[test]
fn exact_work_item_verification_explicit_and_implicit_commands_remain_admitted() {
    let item = "WI-VERIFY-BINDING";
    for explicit in [false, true] {
        let fixture = exact_verification_binding_fixture(item);
        let mut args = vec!["verify", "--work-item", item];
        if explicit {
            args.extend(["--command", "git", "--args=diff,--check"]);
        }
        args.push("--plan-only");
        let plan = run(fixture.path(), &args);
        assert_eq!(plan["state"], "planned", "{plan}");
        assert_eq!(plan["processesSpawned"], 0, "{plan}");
        assert_eq!(plan["requests"][0]["program"], "git", "{plan}");
        assert_eq!(
            plan["requests"][0]["args"],
            json!(["diff", "--check"]),
            "{plan}"
        );
        assert_eq!(plan["declaredCoverage"]["complete"], true, "{plan}");
        args.pop();
        args.push("--fresh");
        let verified = run(fixture.path(), &args);
        assert_eq!(verified["processesSpawned"], 1, "{verified}");
        assert_eq!(verified["passed"], true, "{verified}");
        assert_eq!(verified["declaredCoverage"]["complete"], true, "{verified}");
    }
}

#[test]
fn mcp_work_item_verification_rejects_allowlisted_but_undeclared_program() {
    let item = "WI-VERIFY-BINDING";
    for plan_only in [true, false] {
        let fixture = exact_verification_binding_fixture(item);
        let response = mcp(
            fixture.path(),
            json!({
                "workItemId": item, "command": "true", "args": [], "planOnly": plan_only
            }),
        );
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert!(
            response
                .to_string()
                .contains("verification_command_not_declared"),
            "{response}"
        );
    }
}

#[test]
fn frozen_ordinary_execution_permit_rejects_identity_drift_and_unsealed_calls() {
    use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext, VerificationStage};
    use cockpit_repository::{
        DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
        LocalVerificationRequestSchedule, RepositoryVerificationPolicy,
        VerificationCommandExecutionInput, VerificationCommandExecutionMode,
        VerificationRouteResolutionInput, check_declared_verification_preconditions,
        execute_verification_command, resolve_declared_verification_commands,
        resolve_verification_route_for_execution, schedule_local_verification_request,
        verification_input_snapshot,
    };
    let item = "WI-FROZEN-EXECUTION-PERMIT";
    let fixture = exact_verification_binding_fixture(item);
    let root = fixture.path().canonicalize().unwrap();
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            &fs::read(crate::stable_fixture_cli::path()).unwrap(),
        ),
    };
    let snapshot = verification_input_snapshot(&root, Some(item)).unwrap();
    let route = resolve_verification_route_for_execution(VerificationRouteResolutionInput {
        root: &root,
        work_item_id: item,
        stage: VerificationStage::Task,
        runner: "local",
        snapshot: &snapshot,
        archived_recovery: false,
    })
    .unwrap();
    let runtime_digest = runtime.runtime_digest.to_string();
    let commands = resolve_declared_verification_commands(&root, item, false)
        .unwrap()
        .commands;
    let request = schedule_local_verification_request(
        commands[0].clone(),
        0,
        LocalVerificationRequestSchedule {
            stage: Some(VerificationStage::Task),
            runtime_digest: &runtime_digest,
            base_commit: route.base_revision.as_deref(),
            workers: 1,
            work_item_id: Some(item),
            timeout_seconds: None,
            policy: &RepositoryVerificationPolicy::NeverReuse,
        },
    );
    let mint = |purpose| {
        check_declared_verification_preconditions(
            DeclaredVerificationPreflightInput {
                purpose,
                root: &root,
                work_item_id: item,
                runtime: &runtime,
                snapshot: &snapshot,
                caller: None,
            },
            std::slice::from_ref(&request),
        )
        .unwrap_or_else(|rejection| panic!("preflight: {}", rejection.error))
        .freeze()
        .unwrap()
    };
    let plan_only = mint(DeclaredVerificationPurpose::PlanOnly);
    assert!(
        plan_only
            .require_current_node(&root, &request, &runtime, None)
            .is_err()
    );
    let spawned = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = spawned.clone();
    let denied = execute_verification_command(VerificationCommandExecutionInput {
        root: &root,
        request: &request,
        runtime: &runtime,
        caller: None,
        frozen_plan: &plan_only,
        mode: VerificationCommandExecutionMode::TaskAuthorized,
        process_observer: move |_: &str, _: u32, started: bool| {
            if started {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(())
        },
    })
    .into_result();
    assert!(denied.is_err(), "planning must never authorize execution");
    let permit = mint(DeclaredVerificationPurpose::Execute);
    assert!(
        permit
            .require_current_node(&root, &request, &runtime, None)
            .is_ok()
    );
    for mutated in [
        {
            let mut value = request.clone();
            value.program = "true".into();
            value
        },
        {
            let mut value = request.clone();
            value.args.reverse();
            value
        },
        {
            let mut value = request.clone();
            value.node_id.push_str("-different");
            value
        },
        {
            let mut value = request.clone();
            value.work_item_id = Some("WI-OTHER".into());
            value
        },
    ] {
        assert!(
            permit
                .require_current_node(&root, &mutated, &runtime, None)
                .is_err()
        );
    }
    let mut changed_runtime = runtime.clone();
    changed_runtime.runtime_digest =
        cockpit_core::Digest::sha256_bytes(b"another synthetic runtime");
    assert!(
        permit
            .require_current_node(&root, &request, &changed_runtime, None)
            .is_err()
    );
    assert!(
        cockpit_repository::UnboundVerificationPermit::mint(&root, &request).is_err(),
        "a Work Item request must not obtain an unbound execution Permit"
    );
    let contract = root.join(format!(".ai/work-items/active/{item}.contract.json"));
    let original = fs::read(&contract).unwrap();
    let mut modified = original.clone();
    modified.push(b'\n');
    fs::write(&contract, modified).unwrap();
    assert!(
        permit
            .require_current_node(&root, &request, &runtime, None)
            .is_err(),
        "same logical command but changed raw Contract bytes must invalidate the Permit"
    );
    let moved = contract.with_extension("temporary-test-original");
    fs::rename(&contract, &moved).unwrap();
    assert!(
        permit
            .require_current_node(&root, &request, &runtime, None)
            .is_err(),
        "missing Contract must fail closed"
    );
    fs::rename(moved, &contract).unwrap();
    fs::write(&contract, original).unwrap();
    assert_eq!(spawned.load(std::sync::atomic::Ordering::SeqCst), 0);

    let permit = mint(DeclaredVerificationPurpose::Execute);
    let genuine = cockpit_repository::execute_bound_ordinary(VerificationCommandExecutionInput {
        root: &root,
        request: &request,
        runtime: &runtime,
        caller: None,
        frozen_plan: &permit,
        mode: VerificationCommandExecutionMode::TaskAuthorized,
        process_observer: |_: &str, _: u32, _: bool| Ok(()),
    })
    .unwrap();
    assert!(genuine.receipt().passed);
    assert_eq!(genuine.receipt().processes_spawned, 1);
    let observation = genuine.receipt().execution_records[0]
        .partial_execution_observation
        .as_ref()
        .expect("actual execution observation");
    assert!(observation.executable_digest_before.is_some());
    assert_eq!(
        observation.executable_digest_before,
        observation.executable_digest_after
    );
    let prior_receipt = genuine.receipt().clone();
    let Err((error, mut recovered)) = cockpit_repository::aggregate_bound_ordinary(
        &root,
        &permit,
        &[],
        &runtime,
        None,
        vec![genuine],
    ) else {
        panic!("empty aggregate must fail closed");
    };
    assert!(error.to_string().contains("missing execution results"));
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].receipt(), &prior_receipt);
    let genuine = recovered.pop().unwrap();
    let mut substituted = genuine.diagnostic_run();
    substituted.receipt.results[0]
        .node_id
        .push_str("-fabricated");
    let aggregate = cockpit_repository::aggregate_bound_ordinary(
        &root,
        &permit,
        std::slice::from_ref(&request),
        &runtime,
        None,
        vec![genuine],
    )
    .unwrap_or_else(|(error, _)| panic!("aggregate: {error}"));
    let evidence = root.join(format!(".ai/evidence/{item}.verification.json"));
    assert!(!evidence.exists());
    let result = cockpit_repository::record_bound_ordinary_handoff(
        cockpit_repository::BoundOrdinaryHandoffInput {
            root: &root,
            work_item_id: item,
            initial_snapshot: &snapshot,
            runtime: &runtime,
            caller: None,
            checkpoint: None,
            aggregate,
            finalized: &substituted,
        },
    );
    assert!(matches!(
        result,
        Err(cockpit_repository::DeclaredVerificationHandoffError::PersistAttempt(error))
            if error.to_string().contains("does not match bound execution outcomes")
    ));
    assert!(
        !evidence.exists(),
        "substituted diagnostic receipt must not publish evidence"
    );
    for mutation in ["record", "candidate", "count", "route"] {
        let permit = mint(DeclaredVerificationPurpose::Execute);
        let genuine =
            cockpit_repository::execute_bound_ordinary(VerificationCommandExecutionInput {
                root: &root,
                request: &request,
                runtime: &runtime,
                caller: None,
                frozen_plan: &permit,
                mode: VerificationCommandExecutionMode::TaskAuthorized,
                process_observer: |_: &str, _: u32, _: bool| Ok(()),
            })
            .unwrap();
        assert!(genuine.receipt().passed);
        assert_eq!(genuine.receipt().processes_spawned, 1);
        let mut substituted = genuine.diagnostic_run();
        substituted.receipt.repository_id =
            Some(cockpit_repository::repository_id(&root).to_string());
        substituted.receipt.runtime_version = Some(runtime.runtime_version.clone());
        substituted.receipt.runtime_digest = Some(runtime.runtime_digest.to_string());
        substituted.receipt.work_item_id = Some(item.into());
        let expected_error = match mutation {
            "record" => {
                assert!(!substituted.receipt.execution_records.is_empty());
                substituted.receipt.execution_records.clear();
                "does not match bound execution outcomes"
            }
            "candidate" => {
                assert!(substituted.receipt.receipt_candidates.is_empty());
                let synthetic =
                    cockpit_core::Digest::sha256_bytes(b"test-only untrusted candidate")
                        .to_string();
                let candidate = serde_json::from_value(json!({
                    "schemaVersion":2,"receiptId":synthetic,"nodeId":request.node_id,"passed":true,
                    "context":{"contentDigest":synthetic,"diff":{"baseCommit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","headCommit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","changedPathsDigest":synthetic},"environmentDigest":synthetic,"commandDigest":synthetic,"scopeDigest":synthetic,"governanceDigest":synthetic,"toolchainDigest":synthetic,"policyDigest":synthetic,"profileDigest":synthetic,"stage":"task","runner":"local"},
                    "outputDigest":synthetic,"createdAtEpochSeconds":1,"expiresAtEpochSeconds":2
                })).expect("synthetic typed candidate for rejection only");
                substituted.receipt.receipt_candidates.push(candidate);
                "does not match bound execution outcomes"
            }
            "count" => {
                substituted.receipt.nodes_reused += 1;
                "does not match bound execution outcomes"
            }
            "route" => {
                substituted
                    .receipt
                    .plan_receipt
                    .as_mut()
                    .unwrap()
                    .affected_paths
                    .push("unobserved-synthetic.txt".into());
                "route metadata does not match frozen provenance"
            }
            _ => unreachable!(),
        };
        substituted.receipt.cost_observation = Some(substituted.receipt.cost_observation());
        let aggregate = cockpit_repository::aggregate_bound_ordinary(
            &root,
            &permit,
            std::slice::from_ref(&request),
            &runtime,
            None,
            vec![genuine],
        )
        .unwrap_or_else(|(error, _)| panic!("aggregate: {error}"));
        let result = cockpit_repository::record_bound_ordinary_handoff(
            cockpit_repository::BoundOrdinaryHandoffInput {
                root: &root,
                work_item_id: item,
                initial_snapshot: &snapshot,
                runtime: &runtime,
                caller: None,
                checkpoint: None,
                aggregate,
                finalized: &substituted,
            },
        );
        assert!(
            matches!(result, Err(cockpit_repository::DeclaredVerificationHandoffError::PersistAttempt(error)) if error.to_string().contains(expected_error)),
            "{mutation}"
        );
        assert!(
            !evidence.exists(),
            "{mutation} substitution must not publish evidence"
        );
    }
    let mut other_runner = request.clone();
    other_runner.runner = "hosted".into();
    let rejected = check_declared_verification_preconditions(
        DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root: &root,
            work_item_id: item,
            runtime: &runtime,
            snapshot: &snapshot,
            caller: None,
        },
        std::slice::from_ref(&other_runner),
    );
    assert!(
        matches!(rejected, Err(error) if error.error.to_string().contains("differs from local execution"))
    );
    assert!(!evidence.exists());
}
