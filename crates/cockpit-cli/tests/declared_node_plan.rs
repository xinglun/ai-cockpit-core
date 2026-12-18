use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const BINARY: &str = env!("CARGO_BIN_EXE_ai-cockpit");
const ITEM: &str = "WI-DECLARED-PLAN";
const NODE: &str = "cargo check --target-dir <repo>";

fn cli_output(repo: &Path, args: &[&str]) -> std::process::Output {
    let command_words = if matches!(args[0], "work-item" | "profile") {
        2
    } else {
        1
    };
    let (command, options) = args.split_at(command_words);
    let mut child = Command::new(BINARY);
    if args[0] == "verify" && args.contains(&"--plan-only") {
        child.env("COCKPIT_W_DECLARED_PLAN_PHASE", "owned-synthetic-only");
    }
    child
        .args(command)
        .arg("--repo")
        .arg(repo)
        .args(options)
        .output()
        .expect("CLI invocation")
}

fn cli(repo: &Path, args: &[&str]) -> Value {
    let output = cli_output(repo, args);
    if args[0] == "verify" && args.contains(&"--plan-only") {
        let stderr = std::str::from_utf8(&output.stderr).unwrap_or_default();
        let mut markers = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("cockpit_w_declared_plan_phase="));
        let phase = match (markers.next(), markers.next()) {
            (
                Some(
                    value @ ("declared_contract"
                    | "filter_capture_failed"
                    | "filter_lookup_invalid"
                    | "filter_present_system"
                    | "filter_present_global"
                    | "filter_present_local"
                    | "filter_present_multiple"
                    | "filter_present_scope_unknown"
                    | "index_capture_failed"
                    | "index_query_failed"
                    | "index_gitlink"
                    | "snapshot_discover"
                    | "snapshot_helpers"
                    | "snapshot_capture"
                    | "snapshot_root_or_head"
                    | "snapshot_digest"
                    | "route_preconditions"
                    | "node_plan"
                    | "coherent_recheck"),
                ),
                None,
            ) => value,
            _ => "unknown",
        };
        assert!(
            output.status.success(),
            "verify_phase_terminal: {} {phase}",
            output
                .status
                .code()
                .map_or_else(|| "null".into(), |code| code.to_string())
        );
    }
    assert!(
        output.status.success(),
        "{}: {}\n{}",
        args[0],
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn mcp(repo: &Path, arguments: Value) -> Value {
    let mut child = Command::new(BINARY)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("MCP process");
    writeln!(
        child.stdin.take().expect("MCP stdin"),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"verify","arguments":arguments}})
    )
    .expect("MCP request");
    let output = child.wait_with_output().expect("MCP response");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("MCP JSON")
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

fn tree_bytes(path: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn collect(path: &Path, entries: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).expect("directory snapshot") {
            let entry = entry.expect("entry");
            if entry.file_type().expect("file type").is_dir() {
                collect(&entry.path(), entries);
            } else {
                entries.insert(entry.path(), fs::read(entry.path()).expect("file bytes"));
            }
        }
    }
    let mut entries = std::collections::BTreeMap::new();
    collect(path, &mut entries);
    entries
}

#[test]
fn cli_and_mcp_share_a_read_only_plan_and_unauthorized_execution_only_records_rejection() {
    let fixture = tempfile::tempdir().expect("temporary fixture");
    let repo = fixture.path().canonicalize().expect("temporary repo");
    fs::create_dir(repo.join("src")).expect("package source");
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"declared-node-plan-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("package manifest");
    fs::write(repo.join("src/lib.rs"), "pub fn fixture() {}\n").expect("source");
    fs::write(
        repo.join("build.rs"),
        "fn main() { std::fs::write(\"verification-launched\", b\"unexpected\").unwrap(); }",
    )
    .expect("build marker source");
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
    cli(&repo, &["attach"]);
    cli(
        &repo,
        &[
            "profile",
            "confirm",
            "--program",
            "cargo",
            "--args",
            "test,--locked,--workspace",
        ],
    );
    cli(
        &repo,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            ITEM,
            "--intent",
            "plan a local declared check",
            "--goal",
            "prove exact CLI and MCP plan parity",
            "--scope",
            "src/lib.rs",
            "--authority",
            "authorized",
        ],
    );
    let contract_path = repo.join(format!(".ai/work-items/active/{ITEM}.contract.json"));
    let mut contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract bytes"))
            .expect("contract");
    contract["verification"] = json!([{"check":NODE,"required":true}]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract encoding"),
    )
    .expect("fixture contract");
    cli(
        &repo,
        &[
            "preflight",
            "--contract",
            contract_path.to_str().expect("contract path"),
        ],
    );
    cli(&repo, &["checkpoint", "--id", ITEM]);
    let controls = tempfile::NamedTempFile::new().expect("temporary controls");
    fs::write(
        controls.path(),
        br#"{"intentAlignment":{"state":"resolved","evidence":["src/lib.rs"]}}"#,
    )
    .expect("controls fixture");
    cli(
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
    fs::File::options()
        .write(true)
        .open(repo.join("src/lib.rs"))
        .expect("tracked source")
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(120))
        .expect("change tracked stat without changing source");
    let index_path = repo.join(".git/index");
    let index_identity = || {
        (
            fs::read(&index_path).expect("Git index bytes"),
            fs::metadata(&index_path)
                .expect("Git index metadata")
                .modified()
                .expect("Git index modification time"),
        )
    };
    let before_index = index_identity();
    let before = tree_bytes(&repo.join(".ai"));

    let cli_plan = cli(
        &repo,
        &["verify", "--work-item", ITEM, "--node", NODE, "--plan-only"],
    );
    assert_eq!(index_identity(), before_index, "CLI updated Git index");
    let mcp_plan = mcp(
        &repo,
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true}),
    );
    assert_eq!(index_identity(), before_index, "MCP updated Git index");
    assert_eq!(
        cli_plan, mcp_plan["result"]["structuredContent"],
        "{mcp_plan}"
    );
    assert_eq!(cli_plan["state"], "planned");
    assert_eq!(cli_plan["grantsLaunchPermission"], false);
    assert_eq!(cli_plan["processesSpawned"], 0);
    assert_eq!(cli_plan["requests"][0]["nodeId"], NODE);
    assert_eq!(cli_plan["requests"][0]["program"], "cargo");
    assert_eq!(
        cli_plan["requests"][0]["args"],
        json!(["check", "--target-dir", repo])
    );
    assert!(cli_plan["contractFileDigest"].as_str().is_some());
    assert!(cli_plan["head"].as_str().is_some());

    for rejected in [
        json!({"workItemId":ITEM,"nodeId":NODE}),
        json!({"nodeId":NODE,"planOnly":true}),
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true,"command":"true"}),
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true,"args":[]}),
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true,"timeoutSeconds":30}),
        json!({"workItemId":ITEM,"nodeId":"missing","planOnly":true}),
    ] {
        let response = mcp(&repo, rejected);
        assert!(
            response["error"].is_object() || response["result"]["isError"] == true,
            "{response}"
        );
    }

    assert_eq!(tree_bytes(&repo.join(".ai")), before);

    assert_eq!(index_identity(), before_index);
    git(
        &repo,
        &[
            "config",
            "--local",
            "filter.tripwire.process",
            "fixture-helper-must-not-start",
        ],
    );
    let filtered = mcp(
        &repo,
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true}),
    );
    assert!(filtered["result"]["isError"] == true, "{filtered}");
    assert!(
        filtered
            .to_string()
            .contains("does not support Git filters"),
        "{filtered}"
    );
    git(
        &repo,
        &["config", "--local", "--unset", "filter.tripwire.process"],
    );
    assert_eq!(index_identity(), before_index);
    assert_eq!(tree_bytes(&repo.join(".ai")), before);

    contract["goal"] = json!("changed after preflight");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("changed contract encoding"),
    )
    .expect("change fixture contract");
    let after_change = tree_bytes(&repo.join(".ai"));
    let rejected_cli = cli_output(
        &repo,
        &["verify", "--work-item", ITEM, "--node", NODE, "--plan-only"],
    );
    assert!(!rejected_cli.status.success());
    let rejected_mcp = mcp(
        &repo,
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true}),
    );
    assert!(rejected_mcp["result"]["isError"] == true, "{rejected_mcp}");
    assert_eq!(tree_bytes(&repo.join(".ai")), after_change);
    assert_eq!(index_identity(), before_index);

    fs::write(
        repo.join(".ai/policy.json"),
        format!(
            r#"{{
              "schemaVersion": 1,
              "organization": {{
                "policyId": "{policy_id}",
                "layer": "organization",
                "rules": [{{
                  "operation": "modify_source",
                  "approvalMode": "single_authorized_human",
                  "requiredEvidence": [],
                  "verificationRequirement": {{
                    "schemaVersion": 1,
                    "requiredTier": "T0",
                    "requiredAssurance": "repository_verified",
                    "policyRefs": ["{policy_id}"],
                    "stageRefs": ["task"],
                    "gateRefs": [],
                    "reason": "authorized owner is required before verification"
                  }}
                }}]
              }}
            }}"#,
            policy_id = "declared-node-plan-human-authority-v1"
        ),
    )
    .expect("authorization policy fixture");
    contract["authority"] = json!("not_authorized");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("unauthorized contract encoding"),
    )
    .expect("unauthorized contract fixture");
    let before_denial = tree_bytes(&repo.join(".ai"));
    let denied_cli = cli_output(
        &repo,
        &["verify", "--work-item", ITEM, "--node", NODE, "--plan-only"],
    );
    assert!(!denied_cli.status.success());
    let denied_cli_text = format!(
        "{}{}",
        String::from_utf8_lossy(&denied_cli.stdout),
        String::from_utf8_lossy(&denied_cli.stderr)
    );
    assert!(
        denied_cli_text.contains("authorized human before verification"),
        "{denied_cli_text}"
    );
    let denied_mcp = mcp(
        &repo,
        json!({"workItemId":ITEM,"nodeId":NODE,"planOnly":true}),
    );
    assert!(denied_mcp["result"]["isError"] == true, "{denied_mcp}");
    assert!(
        denied_mcp
            .to_string()
            .contains("authorized human before verification"),
        "{denied_mcp}"
    );
    assert_eq!(tree_bytes(&repo.join(".ai")), before_denial);
    assert_eq!(index_identity(), before_index);

    let before_execution = tree_bytes(&repo.join(".ai"));
    let rejected_execution = cli_output(&repo, &["verify", "--work-item", ITEM, "--node", NODE]);
    assert!(!rejected_execution.status.success());
    let rejected_text = format!(
        "{}{}",
        String::from_utf8_lossy(&rejected_execution.stdout),
        String::from_utf8_lossy(&rejected_execution.stderr)
    );
    assert!(
        rejected_text.contains("authorized human before verification"),
        "{rejected_text}"
    );

    let after_execution = tree_bytes(&repo.join(".ai"));
    let removed_paths = before_execution
        .keys()
        .filter(|path| !after_execution.contains_key(*path))
        .collect::<Vec<_>>();
    assert!(removed_paths.is_empty(), "removed state: {removed_paths:?}");
    let changed_paths = after_execution
        .iter()
        .filter(|(path, bytes)| before_execution.get(*path) != Some(*bytes))
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        changed_paths.len(),
        1,
        "unexpected state writes: {changed_paths:?}"
    );
    let attempt_path = &changed_paths[0];
    assert!(
        attempt_path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(&format!("{ITEM}.verification-attempt."))),
        "unexpected audit path: {}",
        attempt_path.display()
    );
    let attempt: Value = serde_json::from_slice(
        after_execution
            .get(attempt_path)
            .expect("rejection audit bytes"),
    )
    .expect("rejection audit JSON");
    assert_eq!(attempt["state"], "precondition_rejected");
    assert_eq!(attempt["processesSpawned"], 0);
    assert_eq!(attempt["passed"], false);
    assert_eq!(attempt["receipt"], Value::Null);
    assert_eq!(attempt["executionRecords"], json!([]));
    assert_eq!(attempt["diagnostic"]["code"], "verification_preconditions");
    assert!(!repo.join("verification-launched").exists());
    assert!(
        !repo
            .join(format!(".ai/evidence/{ITEM}.verification.json"))
            .exists()
    );
    assert!(!repo.join("verification-launched").exists());

    let before_mcp_execution = tree_bytes(&repo.join(".ai"));
    let denied_mcp_execution = mcp(
        &repo,
        json!({
            "workItemId":ITEM,
            "command":"cargo",
            "args":["check","--target-dir","<repo>"]
        }),
    );
    assert!(
        denied_mcp_execution["result"]["isError"] == true,
        "{denied_mcp_execution}"
    );
    assert!(
        denied_mcp_execution
            .to_string()
            .contains("authorized human before verification"),
        "{denied_mcp_execution}"
    );
    let after_mcp_execution = tree_bytes(&repo.join(".ai"));
    let mcp_changed_paths = after_mcp_execution
        .iter()
        .filter(|(path, bytes)| before_mcp_execution.get(*path) != Some(*bytes))
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    assert_eq!(mcp_changed_paths.len(), 1, "{mcp_changed_paths:?}");
    let mcp_attempt: Value = serde_json::from_slice(
        after_mcp_execution
            .get(&mcp_changed_paths[0])
            .expect("MCP rejection audit"),
    )
    .expect("MCP rejection audit JSON");
    assert_eq!(mcp_attempt["state"], "precondition_rejected");
    assert_eq!(mcp_attempt["processesSpawned"], 0);
    assert_eq!(mcp_attempt["passed"], false);
    assert_eq!(mcp_attempt["receipt"], Value::Null);
    assert_eq!(mcp_attempt["executionRecords"], json!([]));
    assert!(!repo.join("verification-launched").exists());
}
