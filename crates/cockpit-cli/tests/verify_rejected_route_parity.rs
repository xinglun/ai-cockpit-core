#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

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
    cli_output_for(&crate::stable_fixture_cli::path(), root, args)
}

fn cli_output_for(binary: &str, root: &Path, args: &[&str]) -> Output {
    Command::new(binary)
        .current_dir(root)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap()
}

fn cli(root: &Path, args: &[&str]) -> Value {
    cli_for(&crate::stable_fixture_cli::path(), root, args)
}

fn cli_for(binary: &str, root: &Path, args: &[&str]) -> Value {
    let output = cli_output_for(binary, root, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn mcp(root: &Path, name: &str, arguments: Value) -> Value {
    mcp_for(&crate::stable_fixture_cli::path(), root, name, arguments)
}

fn mcp_for(binary: &str, root: &Path, name: &str, arguments: Value) -> Value {
    let mut child = Command::new(binary)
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
            "--deliverable",
            "repository_work",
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
            "--deliverable",
            "repository_work",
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
    assert!(
        read(&checkout.join(format!(".ai/work-items/active/{id}.outcome.json")))
            .get("probeSummary")
            .is_none()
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

#[test]
fn linked_declaration_is_enforced_at_finish_not_during_verification() {
    run_linked_finish_case(true);
    run_linked_finish_case(false);
}

fn run_linked_finish_case(corrected: bool) {
    let fixture = tempfile::tempdir().unwrap();
    let runtime = pin_fixture_cli(fixture.path());
    let binary = runtime.as_str();
    let root = fixture.path().canonicalize().unwrap().join("checkout");
    initialize(&root);
    cli_for(binary, &root, &["attach"]);
    commit(&root);
    let id = "WI-PARITY-LINKED-VERIFY";
    let policy_path = ".ai/project/profile-policy.json";
    let old = "src/orders.ts";
    let new = "src/purchases.ts";
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".ai/project")).unwrap();
    fs::write(root.join(old), "export const orderLimit = 42;\n").unwrap();
    let policy = |critical: &str| {
        let snapshot = cockpit_git::GitRepository::discover(&root)
            .unwrap()
            .snapshot()
            .unwrap();
        serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "repositoryId": cockpit_repository::repository_id(&root),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&snapshot).unwrap(),
            "approvedBoundaries": {
                "productionRoots": ["src"], "featureRoots": [], "testRoots": [],
                "generatedPaths": [], "criticalPaths": [critical]
            },
            "criticalDomains": [], "reviewRequirements": [], "unknowns": []
        }))
        .unwrap()
    };
    fs::write(root.join(policy_path), policy(old)).unwrap();
    commit(&root);
    cli_for(
        binary,
        &root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "Rename a critical source file",
            "--goal",
            "Keep critical declarations current",
            "--scope",
            "src/**",
            "--scope",
            policy_path,
            "--authority",
            "authorized",
            "--acceptance",
            "Do not verify a candidate with stale declarations",
            "--required-evidence",
            "verification",
        ],
    );
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    cli_for(
        binary,
        &root,
        &["preflight", "--contract", contract.to_str().unwrap()],
    );
    cli_for(binary, &root, &["checkpoint", "--id", id]);
    let refresh_if_needed = || {
        let status = cli_for(
            binary,
            &root,
            &["work-item", "status", "--id", id, "--json"],
        );
        if status["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "run_preflight")
        {
            cli_for(
                binary,
                &root,
                &["preflight", "--contract", contract.to_str().unwrap()],
            );
        }
    };
    let cli_verify = |plan_only| {
        let mut args = vec!["verify", "--work-item", id, "--command", "true"];
        if plan_only {
            args.push("--plan-only");
        }
        cli_output_for(binary, &root, &args)
    };
    let mcp_verify = |plan_only| {
        mcp_for(
            binary,
            &root,
            "verify",
            json!({"workItemId":id,"command":"true","planOnly":plan_only}),
        )
    };
    let unbound: cockpit_protocol::TaskAuthorizationCaller = serde_json::from_value(json!({
        "schemaVersion":1,"actor":"agent:test","authoritySource":"fixture","assurance":"self_declared"
    })).unwrap();
    assert!(
        cockpit_repository::LinkedImplementerRecipient::capture(&root, id, Some(&unbound))
            .is_none()
    );
    let assert_plans = || {
        let command = cli_verify(true);
        let tool = mcp_verify(true);
        assert!(command.status.success(), "{command:?}");
        assert_eq!(tool["result"]["isError"], false, "{tool}");
        let cli_result: Value = serde_json::from_slice(&command.stdout).unwrap();
        assert_eq!(cli_result["state"], "planned", "{cli_result}");
        assert_eq!(
            tool["result"]["structuredContent"]["state"], "planned",
            "{tool}"
        );
        assert_eq!(
            tool["result"]["structuredContent"]["processesSpawned"], 0,
            "{tool}"
        );
    };
    assert_plans();
    git(&root, &["mv", old, new]);
    assert!(git(&root, &["diff", "--cached", "--name-status"]).contains("R100"));
    for plan_only in [true, false] {
        let command = cli_verify(plan_only);
        let tool = mcp_verify(plan_only);
        assert!(!command.status.success() && tool["result"]["isError"] == true);
        for diagnostic in [
            String::from_utf8(command.stderr).unwrap(),
            tool["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned(),
        ] {
            assert!(
                diagnostic.contains("material_candidate_not_committed"),
                "{diagnostic}"
            );
        }
    }
    let evidence = attempts(&root, id);
    assert!(!evidence.is_empty());
    for bytes in evidence.values() {
        let attempt: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(attempt["state"], "precondition_rejected", "{attempt}");
        assert_eq!(attempt["processesSpawned"], 0, "{attempt}");
    }
    assert!(
        !root
            .join(format!(".ai/evidence/{id}.verification.json"))
            .exists()
    );

    let before = cockpit_repository::verification_input_snapshot(&root, Some(id)).unwrap();
    let before_digest = cockpit_repository::snapshot_digest(&before).unwrap();
    fs::write(root.join(policy_path), policy(new)).unwrap();
    git(&root, &["add", policy_path]);
    let after = cockpit_repository::verification_input_snapshot(&root, Some(id)).unwrap();
    assert_eq!(before.head, after.head);
    assert_eq!(
        before_digest,
        cockpit_repository::snapshot_digest(&after).unwrap()
    );
    if !corrected {
        git(
            &root,
            &[
                "restore",
                "--source=HEAD",
                "--staged",
                "--worktree",
                policy_path,
            ],
        );
    }
    commit(&root);
    refresh_if_needed();
    assert_plans();
    let controls = mcp_for(
        binary,
        &root,
        "work_item_controls",
        json!({"workItemId":id,"controls":{
            "acceptanceEvidence":[{"acceptanceId":"A1","evidence":[{"type":"test","path":new,"locator":"Synthetic rules are present","verification":"passed"}]}],
            "intentAlignment":{"state":"resolved","evidence":[new]}
        }}),
    );
    assert_eq!(controls["result"]["isError"], false, "{controls}");
    let cli_actual = cli_verify(false);
    let mcp_actual = mcp_verify(false);
    assert!(cli_actual.status.success(), "{cli_actual:?}");
    assert_eq!(mcp_actual["result"]["isError"], false, "{mcp_actual}");
    assert_eq!(
        serde_json::from_slice::<Value>(&cli_actual.stdout).unwrap()["passed"],
        true
    );
    assert_eq!(mcp_actual["result"]["structuredContent"]["passed"], true);
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{id}.outcome.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    assert!(
        !outcome_path.exists(),
        "ordinary internal verification must not publish a terminal human Outcome"
    );
    assert_eq!(read(&summary_path)["state"], "checkpointed");
    let finish = cli_output_for(binary, &root, &["finish", "--id", id]);
    if corrected {
        assert!(finish.status.success(), "corrected case: {finish:?}");
        assert_eq!(read(&summary_path)["state"], "finish_ready");
        let persisted = read(&outcome_path);
        let probes = &persisted["probeSummary"];
        assert_eq!(
            probes["observed"].as_array().map(Vec::len),
            Some(1),
            "{persisted}"
        );
        assert_eq!(
            probes["updated"].as_array().map(Vec::len),
            Some(1),
            "{probes}"
        );
        assert_eq!(probes["remaining"], json!([]), "{probes}");
        assert_ne!(
            probes["observed"][0]["evidenceDigest"],
            probes["updated"][0]["evidenceDigest"]
        );
        assert_eq!(probes["updated"][0]["evidenceRef"], policy_path);
        assert_eq!(probes["binding"]["workItemId"], id);
        let view = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en"}),
        );
        assert_eq!(view["result"]["isError"], false, "{view}");
        assert_eq!(
            view["result"]["structuredContent"]["outcome"]["probeSummary"], *probes,
            "{view}"
        );
        assert!(
            view["result"]["structuredContent"]["humanHandoff"]
                .as_str()
                .unwrap()
                .contains("1 observed, 1 recorded updates, 0 recorded remaining")
        );
        let rendered = cli_for(
            binary,
            &root,
            &["work-item", "outcome", "--id", id, "--json"],
        );
        assert_eq!(rendered["probeSummary"], *probes, "{rendered}");
        let policy_bytes = fs::read(root.join(policy_path)).unwrap();
        let policy_digest = cockpit_core::Digest::sha256_bytes(&policy_bytes);
        assert_eq!(
            probes["binding"]["declarationPolicyDigest"],
            policy_digest.to_string()
        );
        assert_eq!(
            probes["updated"][0]["evidenceDigest"],
            policy_digest.to_string()
        );
        let bound_source =
            cockpit_repository::verification_input_snapshot(&root, Some(id)).unwrap();
        let mut altered = policy_bytes.clone();
        altered.push(b'\n');
        fs::write(root.join(policy_path), altered).unwrap();
        let same_source = cockpit_repository::verification_input_snapshot(&root, Some(id)).unwrap();
        assert_eq!(
            cockpit_repository::snapshot_digest(&bound_source).unwrap(),
            cockpit_repository::snapshot_digest(&same_source).unwrap()
        );
        let stale_view = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en"}),
        );
        assert_eq!(stale_view["result"]["isError"], false, "{stale_view}");
        assert!(
            stale_view["result"]["structuredContent"]["outcome"]
                .get("probeSummary")
                .is_none(),
            "{stale_view}"
        );
        assert_eq!(read(&outcome_path), persisted);
        fs::write(root.join(policy_path), policy_bytes).unwrap();
        let archive_delivery = cli_for(
            binary,
            &root,
            &["archive", "--id", id, "--language", "en", "--json"],
        );
        let guidance = cli_output_for(binary, &root, &["agent", "first-start"]);
        assert!(guidance.status.success());
        let guidance = String::from_utf8(guidance.stdout).unwrap();
        assert!(
            guidance
                .contains("Post the official summary as your reply in your current conversation")
        );
        assert!(guidance.contains("name the recorded updates and remaining items"));
        assert!(guidance.contains("not evidence of zero findings"));
        let handoff = &archive_delivery["conversationHandoff"];
        assert_eq!(handoff["action"], "present_outcome_summary_now");
        assert_eq!(handoff["audience"], "current_conversation");
        assert_eq!(
            handoff["archiveIdentity"],
            archive_delivery["outcomeDelivery"]["archiveIdentity"]
        );
        let facts = archive_delivery
            .pointer(handoff["inlineSummary"]["factsRef"].as_str().unwrap())
            .unwrap();
        assert_eq!(facts["probeSummary"], *probes);
        assert_eq!(handoff["replyLanguage"]["mode"], "explicit");
        assert_eq!(handoff["replyLanguage"]["explicitLanguage"], "en");
        let reply = &handoff["inlineSummary"]["probeReply"];
        assert_eq!(
            reply["updated"], probes["updated"],
            "the active session needs the recorded update names and references inline"
        );
        assert_eq!(reply["remaining"], probes["remaining"]);
        let instruction = reply["instruction"].as_str().unwrap();
        assert!(instruction.contains("name each recorded update"));
        assert!(
            facts["probeSummary"]["updated"][0]["probeId"]
                .as_str()
                .is_some_and(|name| name.contains(old) && name.contains(new))
        );
        let delivered = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en","delivery":true}),
        );
        assert_eq!(delivered["result"]["isError"], false, "{delivered}");
        let mcp_delivery = &delivered["result"]["structuredContent"];
        assert_eq!(
            archive_delivery["assistantMessageEvents"],
            mcp_delivery["assistantMessageEvents"]
        );
        for handoff in [&archive_delivery, mcp_delivery] {
            let events = handoff["assistantMessageEvents"].as_array().unwrap();
            let segments = handoff["outcomeDelivery"]["segments"].as_array().unwrap();
            assert_eq!(events.len(), segments.len());
            assert!(events.iter().zip(segments).all(|(event, segment)| {
                event["event"] == "assistant_message"
                    && event["segment"] == *segment
                    && segment["workItemId"] == id
            }));
            assert!(events.iter().any(|event| {
                event["segment"]["body"].as_str().is_some_and(|body| {
                    body.contains("1 observed, 1 recorded updates, 0 recorded remaining")
                })
            }));
            assert_eq!(handoff["hostDeliveryMode"], "full_handoff_only");
            assert_eq!(handoff["hostDisplayConfirmation"], "unknown");
        }
        let archive_outcome = root.join(format!(".ai/work-items/archive/{id}.outcome.json"));
        let frozen = read(&archive_outcome);
        assert_eq!(frozen["probeSummary"], *probes);
        fs::remove_file(root.join(policy_path)).unwrap();
        let archived = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en"}),
        );
        assert_eq!(archived["result"]["isError"], false, "{archived}");
        assert_eq!(
            archived["result"]["structuredContent"]["outcome"]["probeSummary"],
            *probes
        );
        let archived_cli = cli_for(
            binary,
            &root,
            &["work-item", "outcome", "--id", id, "--json"],
        );
        assert_eq!(archived_cli["probeSummary"], *probes);
        assert_eq!(read(&archive_outcome), frozen);
        let mut corrupt = frozen;
        corrupt["probeSummary"]["observed"] = json!([]);
        fs::write(&archive_outcome, serde_json::to_vec(&corrupt).unwrap()).unwrap();
        let unbound = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en"}),
        );
        assert!(
            unbound["result"]["structuredContent"]["outcome"]
                .get("probeSummary")
                .is_none(),
            "{unbound}"
        );
        let corrupt_delivery = mcp_for(
            binary,
            &root,
            "work_item_outcome",
            json!({"workItemId":id,"language":"en","delivery":true}),
        );
        assert_eq!(
            corrupt_delivery["result"]["isError"], true,
            "{corrupt_delivery}"
        );
        assert!(
            corrupt_delivery["result"]["structuredContent"]
                .get("assistantMessageEvents")
                .is_none(),
            "{corrupt_delivery}"
        );
        assert_eq!(read(&archive_outcome), corrupt);

        return;
    }
    assert!(
        !finish.status.success(),
        "stale committed declaration admitted at finish"
    );
    assert_eq!(read(&summary_path)["state"], "checkpointed");
    let outcome = read(&outcome_path);
    assert_eq!(outcome["decisionState"], "red", "{outcome}");
    let view = mcp_for(
        binary,
        &root,
        "work_item_outcome",
        json!({"workItemId":id,"language":"en"}),
    );
    assert_eq!(view["result"]["isError"], false, "{view}");
    let presented = view["result"]["structuredContent"].to_string();
    for expected in [old, policy_path] {
        assert!(
            presented.contains(expected),
            "{expected:?} missing from Outcome: {view}"
        );
    }
}

#[test]
fn linked_notice_is_returned_only_to_the_current_implementer_plan() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap().join("checkout");
    initialize(&root);
    cli(&root, &["attach"]);
    commit(&root);
    let id = "WI-PARITY-NOTICE";
    let declaration = ".ai/project/profile-policy.json";
    let reference = "src/orders.ts";
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".ai/project")).unwrap();
    fs::write(root.join(reference), "export const orderLimit = 42;\n").unwrap();
    let snapshot = cockpit_git::GitRepository::discover(&root)
        .unwrap()
        .snapshot()
        .unwrap();
    fs::write(root.join(declaration), serde_json::to_vec(&json!({
        "schemaVersion":1, "repositoryId":cockpit_repository::repository_id(&root),
        "repositorySnapshotDigest":cockpit_repository::snapshot_digest(&snapshot).unwrap(),
        "approvedBoundaries":{"productionRoots":["src"],"featureRoots":[],"testRoots":[],"generatedPaths":[],"criticalPaths":[reference]},
        "criticalDomains":[],"reviewRequirements":[],"unknowns":[]
    })).unwrap()).unwrap();
    commit(&root);
    let caller = json!({"schemaVersion":1,"actor":"agent:linked-fixture","authoritySource":"conversation:linked-fixture","assurance":"self_declared"});
    let caller_path = fixture.path().join("caller.json");
    fs::write(&caller_path, serde_json::to_vec(&caller).unwrap()).unwrap();
    let policy_path = fixture.path().join("task-policy.json");
    fs::write(&policy_path, serde_json::to_vec(&json!({
        "schemaVersion":1,"agentActor":caller["actor"],"authoritySource":caller["authoritySource"],
        "allowedActions":["checkpoint","run_preflight","run_verification","record_governance_controls"],
        "closeoutActions":[],"publicTarget":null
    })).unwrap()).unwrap();
    cli(
        &root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "Rename synthetic source",
            "--goal",
            "Keep project declarations current",
            "--scope",
            "src/**",
            "--scope",
            declaration,
            "--authority",
            "authorized",
            "--acceptance",
            "Fixture source remains valid",
            "--verification",
            "true",
            "--required-evidence",
            "verification",
            "--task-authorization",
            policy_path.to_str().unwrap(),
        ],
    );
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    cli(
        &root,
        &["preflight", "--contract", contract.to_str().unwrap()],
    );
    let seen = read(&summary);
    let doc = read(&contract);
    let reviewed = mcp(
        &root,
        "work_item_controls",
        json!({"workItemId":id,"controls":{"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":id,"repositoryId":doc["repositoryId"],
            "contractDigest":seen["preflightContractDigest"],"preflightDecisionDigest":seen["preflightDecisionDigest"],
            "repositorySnapshotDigest":seen["preflightRepositorySnapshotDigest"],"recordedAt":seen["preflightAt"],
            "recordedBy":"human:synthetic-fixture","reason":"Synthetic fixture only.",
        }}}),
    );
    assert_eq!(reviewed["result"]["isError"], false, "{reviewed}");
    let caller_path = caller_path.to_str().unwrap();
    cli(
        &root,
        &["checkpoint", "--id", id, "--task-caller", caller_path],
    );
    git(&root, &["mv", reference, "src/purchases.ts"]);
    commit(&root);
    cli(
        &root,
        &[
            "preflight",
            "--contract",
            contract.to_str().unwrap(),
            "--task-caller",
            caller_path,
        ],
    );

    let read_only = fs::read(&summary).unwrap();
    let cli_plan = cli(
        &root,
        &[
            "verify",
            "--work-item",
            id,
            "--command",
            "true",
            "--plan-only",
            "--task-caller",
            caller_path,
        ],
    );
    let response = mcp(
        &root,
        "verify",
        json!({"workItemId":id,"command":"true","planOnly":true,"taskCaller":caller}),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let mcp_plan = &response["result"]["structuredContent"];
    let notice = &cli_plan["implementerNotices"][0];
    assert_eq!(notice["kind"], "linked_declaration_stale", "{cli_plan}");
    assert_eq!(notice["reference"], reference, "{notice}");
    assert_eq!(notice["declaration"], declaration, "{notice}");
    assert_eq!(notice["workItemId"], id, "{notice}");
    assert!(notice["projectPolicyDigest"].is_string(), "{notice}");
    assert_eq!(
        mcp_plan["implementerNotices"],
        cli_plan["implementerNotices"]
    );
    assert!(
        !response["result"]["content"]
            .to_string()
            .contains("implementerNotices")
    );
    let task_caller: cockpit_protocol::TaskAuthorizationCaller =
        serde_json::from_value(caller.clone()).unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: cli_plan["runtimeVersion"].as_str().unwrap().into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cli_plan["runtimeDigest"].as_str().unwrap().parse().unwrap(),
    };
    for (key, changed) in [
        ("workItemId", "WI-SIBLING"),
        ("repositorySnapshotDigest", "wrong"),
    ] {
        let recipient =
            cockpit_repository::LinkedImplementerRecipient::capture(&root, id, Some(&task_caller))
                .unwrap();
        let mut replay = cli_plan.clone();
        replay.as_object_mut().unwrap().remove("implementerNotices");
        replay[key] = json!(changed);
        recipient.annotate(&runtime, Some(&task_caller), &mut replay);
        assert!(replay.get("implementerNotices").is_none(), "{replay}");
    }
    for plan in [&cli_plan, mcp_plan] {
        assert_eq!(plan["processesSpawned"], 0);
        assert_eq!(plan["state"], "planned");
    }

    let mut wrong = caller.clone();
    wrong["actor"] = json!("agent:wrong");
    for (target, claim) in [
        (id, wrong),
        (id, Value::Null),
        ("WI-SIBLING", caller.clone()),
    ] {
        let mut args = json!({"workItemId":target,"command":"true","planOnly":true});
        if !claim.is_null() {
            args["taskCaller"] = claim;
        }
        let checked = mcp(&root, "verify", args);
        assert!(
            !checked.to_string().contains("implementerNotices"),
            "{checked}"
        );
        assert!(!checked.to_string().contains(reference), "{checked}");
    }
    assert_eq!(fs::read(&summary).unwrap(), read_only);
    assert!(!active.join(format!("{id}.outcome.json")).exists());
}
