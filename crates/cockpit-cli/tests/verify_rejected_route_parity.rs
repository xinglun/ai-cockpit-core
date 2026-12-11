use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn initialize(root: &Path) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "-qb", "trunk"]);
    git(root, &["config", "user.name", "Synthetic parity fixture"]);
    git(root, &["config", "user.email", "parity@example.invalid"]);
    fs::write(root.join("README.md"), "before\n").unwrap();
    commit(root);
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "synthetic fixture"]);
}

fn cli_output(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(root)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap()
}

fn cli(root: &Path, args: &[&str]) -> Value {
    let output = cli_output(root, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn mcp(root: &Path, name: &str, arguments: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(root)
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({"jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params":{"name":name,"arguments":arguments}});
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn attempts(root: &Path, id: &str) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    fs::read_dir(root.join(".ai/evidence"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&format!("{id}.verification-attempt.")))
        })
        .map(|path| {
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect()
}

#[test]
fn rejected_cli_and_mcp_verification_keep_the_same_selected_base_without_spawn() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("checkout");
    initialize(&root);
    let id = "WI-PARITY-VERIFY";
    let base = git(&root, &["rev-parse", "HEAD"]);
    cli(
        &root,
        &[
            "start",
            "--id",
            id,
            "--intent",
            "Check parity of rejected verification",
            "--goal",
            "Preserve exact no-execution evidence",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "No checks on stale source",
            "--required-evidence",
            "verification",
        ],
    );
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    cli(
        &root,
        &["preflight", "--contract", contract.to_str().unwrap()],
    );
    cli(&root, &["checkpoint", "--id", id]);
    fs::write(root.join("README.md"), "after\n").unwrap();
    commit(&root);
    let rejected = cli_output(
        &root,
        &[
            "verify",
            "--work-item",
            id,
            "--command",
            "true",
            "--plan-only",
        ],
    );
    assert!(!rejected.status.success(), "{rejected:?}");
    let before = attempts(&root, id);
    assert_eq!(before.len(), 1, "{rejected:?}");
    let response = mcp(
        &root,
        "verify",
        json!({"workItemId":id,"command":"true","planOnly":true}),
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    let diagnostic = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        diagnostic.contains("preconditions rejected")
            && diagnostic.contains("attempt persisted at"),
        "{response}"
    );
    let after = attempts(&root, id);
    assert!(
        before
            .iter()
            .all(|(path, bytes)| after.get(path) == Some(bytes))
    );
    let (_, relative) = diagnostic
        .rsplit_once("; verification attempt persisted at ")
        .expect("MCP identifies a recorded attempt by repository-relative path");
    let name = relative
        .strip_prefix(".ai/evidence/")
        .expect("evidence path");
    assert!(name.starts_with(&format!("{id}.verification-attempt.")) && !name.contains('/'));
    let reported = root.join(relative);
    assert!(after.contains_key(&reported), "{diagnostic}");
    if after.len() == before.len() {
        assert!(before.contains_key(&reported), "{diagnostic}");
    } else {
        assert_eq!(after.len(), before.len() + 1);
        assert!(!before.contains_key(&reported), "{diagnostic}");
    }
    for bytes in after.values() {
        let attempt: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(attempt["state"], "precondition_rejected");
        assert_eq!(attempt["processesSpawned"], 0);
        assert_eq!(attempt["commands"][0]["baseCommit"], base, "{attempt}");
    }
    assert!(
        !root
            .join(format!(".ai/evidence/{id}.verification.json"))
            .exists()
    );
    cli(
        &root,
        &["preflight", "--contract", contract.to_str().unwrap()],
    );
    let refreshed = mcp(
        &root,
        "verify",
        json!({"workItemId":id,"command":"true","planOnly":true}),
    );
    assert_eq!(refreshed["result"]["isError"], false, "{refreshed}");
    assert_eq!(
        refreshed["result"]["structuredContent"]["state"], "planned",
        "{refreshed}"
    );
    assert_eq!(
        refreshed["result"]["structuredContent"]["processesSpawned"], 0,
        "{refreshed}"
    );
    assert_eq!(attempts(&root, id), after);
}

#[test]
fn ordinary_cleanup_status_uses_the_task_caller_not_the_nested_assessment_caller() {
    let fixture = tempfile::tempdir().unwrap();
    let primary = fixture.path().join("primary");
    let checkout = fixture.path().join("ordinary");
    initialize(&primary);
    cli(&primary, &["attach"]);
    commit(&primary);
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-qb",
            "ordinary",
            checkout.to_str().unwrap(),
            "trunk",
        ],
    );
    let id = "WI-PARITY-STATUS";
    let agent = "agent:fixture";
    let source = "conversation:synthetic-architecture-fixture";
    let caller = json!({"schemaVersion":1,"actor":agent,"authoritySource":source,"assurance":"self_declared"});
    let mut wrong = caller.clone();
    wrong["actor"] = json!("agent:wrong-fixture");
    let policy_path = fixture.path().join("policy.json");
    let caller_path = fixture.path().join("caller.json");
    fs::write(&caller_path, serde_json::to_vec(&caller).unwrap()).unwrap();
    fs::write(&policy_path, serde_json::to_vec(&json!({
        "schemaVersion":1,"agentActor":agent,"authoritySource":source,
        "allowedActions":["checkpoint","run_preflight","run_verification","finish","archive_when_reviewed","cleanup_auxiliary_resources","record_governance_controls"],
        "closeoutActions":["cleanup_auxiliary_resources"],"publicTarget":null,
    })).unwrap()).unwrap();
    let caller_path = caller_path.to_str().unwrap();
    cli(
        &checkout,
        &[
            "start",
            "--id",
            id,
            "--intent",
            "Check exact local recovery visibility",
            "--goal",
            "Protect synthetic branch cleanup",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "README valid",
            "--verification",
            "git diff --check",
            "--required-evidence",
            "verification",
            "--task-authorization",
            policy_path.to_str().unwrap(),
        ],
    );
    let contract_path = checkout.join(format!(".ai/work-items/active/{id}.contract.json"));
    let contract = contract_path.to_str().unwrap();
    cli(&checkout, &["preflight", "--contract", contract]);
    let summary = read(&checkout.join(format!(".ai/work-items/active/{id}.summary.json")));
    let contract_data = read(&contract_path);
    let review = mcp(
        &checkout,
        "work_item_controls",
        json!({"workItemId":id,"controls":{"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":id,"repositoryId":contract_data["repositoryId"],
            "contractDigest":summary["preflightContractDigest"],"preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],"recordedAt":summary["preflightAt"],
            "recordedBy":"human:synthetic-fixture","reason":"Synthetic fixture only.",
        }}}),
    );
    assert_eq!(review["result"]["isError"], false, "{review}");
    cli(
        &checkout,
        &["checkpoint", "--id", id, "--task-caller", caller_path],
    );
    fs::write(checkout.join("README.md"), "after\n").unwrap();
    commit(&checkout);
    cli(
        &checkout,
        &[
            "preflight",
            "--contract",
            contract,
            "--task-caller",
            caller_path,
        ],
    );
    let verified = cli(
        &checkout,
        &["verify", "--work-item", id, "--task-caller", caller_path],
    );
    assert_eq!(verified["passed"], true, "{verified}");
    cli(
        &checkout,
        &["finish", "--id", id, "--task-caller", caller_path],
    );
    cli(
        &checkout,
        &["archive", "--id", id, "--task-caller", caller_path],
    );
    commit(&checkout);
    cli(
        &checkout,
        &[
            "close",
            "--id",
            id,
            "--human-decision",
            "approved",
            "--actor",
            "human:synthetic-fixture",
            "--authority-source",
            "synthetic-fixture-scope",
            "--reason",
            "Synthetic fixture only.",
            "--evidence-ref",
            &format!(".ai/evidence/{id}.verification.json"),
            "--decided-at",
            "2026-09-15T00:00:00Z",
        ],
    );
    git(&checkout, &["switch", "--detach"]);
    commit(&checkout);
    git(
        &primary,
        &[
            "merge",
            "--ff-only",
            &git(&checkout, &["rev-parse", "HEAD"]),
        ],
    );
    git(&checkout, &["switch", "ordinary"]);
    let held = checkout.join("private-fixture-evidence.txt");
    fs::write(&held, b"unpreserved fixture data").unwrap();
    let close = primary.join(format!(".ai/decisions/{id}.close.json"));
    let original_close = fs::read(&close).unwrap();
    let baseline = cli(
        &primary,
        &[
            "work-item",
            "status",
            "--id",
            id,
            "--json",
            "--task-caller",
            caller_path,
        ],
    );
    assert_eq!(
        baseline["ordinaryCleanupContinuation"]["state"],
        "held_unpreserved_files"
    );
    for (top, nested, expected) in [
        (Some(&caller), None, "held_unpreserved_files"),
        (Some(&caller), Some(&wrong), "held_unpreserved_files"),
        (Some(&wrong), Some(&caller), "authorization_required"),
        (None, Some(&caller), "authorization_required"),
    ] {
        let mut args = json!({"workItemId":id});
        if let Some(top) = top {
            args["taskCaller"] = top.clone();
        }
        if let Some(nested) = nested {
            args["authorizationRequest"] =
                json!({"schemaVersion":1,"caller":nested,"action":"cleanup_auxiliary_resources"});
        }
        let response = mcp(&primary, "work_item_status", args);
        assert_eq!(response["result"]["isError"], false, "{response}");
        let result = &response["result"]["structuredContent"];
        let status = match nested {
            Some(_) => {
                assert!(
                    result["authorizationAssessment"]["authorized"].is_boolean(),
                    "{result}"
                );
                &result["status"]
            }
            None => result,
        };
        let continuation = &status["ordinaryCleanupContinuation"];
        assert_eq!(continuation["state"], expected, "{response}");
        assert!(continuation.get("apply").is_none(), "{response}");
    }
    assert_eq!(fs::read(&held).unwrap(), b"unpreserved fixture data");
    assert_eq!(fs::read(&close).unwrap(), original_close);
}
