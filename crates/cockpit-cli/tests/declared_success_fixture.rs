use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

const BINARY: &str = env!("CARGO_BIN_EXE_ai-cockpit");
const ITEM: &str = "WI-SYNTHETIC-DECLARED-SUCCESS";

fn output(repo: &Path, args: &[&str]) -> Output {
    let command_words = if matches!(args[0], "work-item" | "profile") {
        2
    } else {
        1
    };
    let (command, options) = args.split_at(command_words);
    Command::new(BINARY)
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
    let mut child = Command::new(BINARY)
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
