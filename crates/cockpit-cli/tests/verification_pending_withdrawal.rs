#[allow(dead_code)]
#[path = "../../cockpit-repository/tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_repository as repository;
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationPolicy};
use serde_json::{Value, json};

#[path = "../../../tests/support/native_recovery_output.rs"]
mod native_recovery_output;
use native_recovery_output::{MissingPublicRecoveryBinding, recover_from_visible_binding};

const WI: &str = "WI-BOUND-PENDING-WITHDRAWAL";
const ACTOR: &str = "agent:pending-verification-owner-bound";
const SOURCE: &str = "conversation:pending-verification-fixture";

fn ai_bytes(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn add(path: &Path, map: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                add(&entry.path(), map);
            } else if kind.is_file() {
                map.insert(entry.path(), fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut map = BTreeMap::new();
    add(&root.join(".ai"), &mut map);
    map
}

fn call(binary: &str, root: &Path, name: &str, args: Value) -> Value {
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({
        "jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}
    });
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn control(binary: &str, root: &Path, input: &Value) -> Output {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "{input}").unwrap();
    Command::new(binary)
        .args(["work-item", "controls", "--id", WI, "--repo"])
        .arg(root)
        .arg("--input")
        .arg(file.path())
        .output()
        .unwrap()
}

fn fixture() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    String,
    RuntimeContext,
    TaskAuthorizationCaller,
    Value,
    Value,
) {
    let dir = tempfile::tempdir().unwrap();
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let binary = pin_fixture_cli(runtime_fixture.path());
    let root = dir.path();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    };
    git(&["init", "-q", "--initial-branch=main"]);
    fs::write(root.join("README.md"), "pending verification fixture\n").unwrap();
    git(&["add", "README.md"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(&fs::read(&binary).unwrap()),
    };
    let caller: TaskAuthorizationCaller = serde_json::from_value(json!({
        "schemaVersion":1,"actor":ACTOR,"authoritySource":SOURCE,"assurance":"self_declared"
    }))
    .unwrap();
    cockpit_repository::attach(root).unwrap();
    cockpit_repository::start_work_item_with_options(
        root,
        WI,
        "End the exact grant",
        "Retain pending verification evidence",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["original evidence remains unchanged".into()],
            verification_commands: vec!["git diff --check".into()],
            task_authorization: Some(TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: ACTOR.into(),
                authority_source: SOURCE.into(),
                allowed_actions: vec![
                    "checkpoint".into(),
                    "run_preflight".into(),
                    "run_verification".into(),
                ],
                closeout_actions: vec![],
                expires_at: Some("2099-01-01T00:00:00Z".into()),
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{WI}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    cockpit_repository::preflight_work_item_with_runtime_report(root, &contract_path, &runtime)
        .unwrap();
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    let summary: Value = serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
    cockpit_repository::record_work_item_governance_controls_with_runtime(root, WI, &json!({
        "decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":WI,"repositoryId":cockpit_repository::repository_id(root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"agent:fixture-review-recorder",
            "reason":"An isolated fixture owner review, not an authenticated external owner."
        }
    }), &runtime).unwrap();
    let status =
        cockpit_repository::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
    let status = serde_json::to_value(status).unwrap();
    assert_eq!(status["taskAuthorization"]["state"], "active");
    let termination = json!({"taskAuthorizationTermination":{
        "schemaVersion":1,"grantId":status["taskAuthorization"]["grantId"],
        "decision":"withdrawn","caller":caller,"reason":"End only the exact active synthetic grant"
    }});
    cockpit_repository::checkpoint_work_item_with_caller(root, WI, &runtime, Some(&caller))
        .unwrap();
    let command = cockpit_repository::RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: "git".into(),
        args: vec!["diff".into(), "--check".into()],
        scope: vec!["README.md".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: crate::declared_verification_fixture::declared_base_revision(root, WI),
        workers: 1,
        work_item_id: Some(WI.into()),
        timeout_seconds: None,
        policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
    };
    let run = declared_verification_fixture::run_declared_request(
        root,
        &command,
        &runtime,
        Some(&caller),
        |_, _, _| Ok(()),
    )
    .unwrap();
    assert_eq!(run.receipt.processes_spawned, 1);
    let mut receipt = serde_json::to_value(&run.receipt).unwrap();
    receipt["runtimeVersion"] = json!(runtime.runtime_version);
    receipt["runtimeDigest"] = json!(runtime.runtime_digest);
    let attempt = cockpit_repository::persist_verification_attempt(
        root,
        WI,
        &[command],
        &run.final_snapshot,
        &runtime,
        "execution_completed",
        None,
        Some(&receipt),
    )
    .unwrap();
    cockpit_repository::record_verification_with_attempt(
        root,
        WI,
        &receipt,
        &runtime,
        &run.final_snapshot,
        Some(&caller),
        &attempt,
    )
    .unwrap();
    let pending = root.join(format!(".ai/locks/{WI}.verification-pending"));
    let selected = root.join(format!(
        ".ai/evidence/.cockpit-transactions/.{WI}.verification-selected"
    ));
    fs::hard_link(selected, pending).unwrap();
    (
        dir,
        runtime_fixture,
        binary,
        runtime,
        caller,
        termination,
        attempt,
    )
}

#[test]
fn exact_bound_termination_preserves_a_pending_verification_and_refuses_recording() {
    let (dir, _runtime_fixture, pinned, _runtime, caller, termination, attempt) = fixture();
    let binary = pinned.as_str();
    let root = dir.path();
    let baseline = ai_bytes(root);
    let foreign_attempt = call(
        binary,
        root,
        "verify",
        json!({"workItemId":WI,"recordExistingAttempt":attempt["attemptId"]}),
    );
    assert_eq!(
        foreign_attempt["result"]["isError"], true,
        "{foreign_attempt}"
    );
    assert!(
        foreign_attempt
            .to_string()
            .contains("task_authorization_caller_required"),
        "{foreign_attempt}"
    );
    assert_eq!(ai_bytes(root), baseline);

    let mut wrong = termination.clone();
    wrong["taskAuthorizationTermination"]["caller"]["actor"] = json!("agent:foreign");
    let wrong_caller = control(binary, root, &wrong);
    assert!(!wrong_caller.status.success(), "{wrong_caller:?}");
    assert!(
        String::from_utf8_lossy(&wrong_caller.stderr)
            .contains("task termination caller, grant or input mismatch"),
        "{wrong_caller:?}"
    );
    assert_eq!(ai_bytes(root), baseline);
    let mut wrong = termination.clone();
    wrong["taskAuthorizationTermination"]["grantId"] = json!(Digest::sha256_bytes(b"stale grant"));
    let wrong_grant = control(binary, root, &wrong);
    assert!(!wrong_grant.status.success(), "{wrong_grant:?}");
    assert!(
        String::from_utf8_lossy(&wrong_grant.stderr)
            .contains("task termination caller, grant or input mismatch"),
        "{wrong_grant:?}"
    );
    assert_eq!(ai_bytes(root), baseline);
    let mixed = control(
        binary,
        root,
        &json!({
            "taskAuthorizationTermination":termination["taskAuthorizationTermination"],
            "intentAlignment":{"state":"aligned"}
        }),
    );
    assert!(!mixed.status.success(), "{mixed:?}");
    assert!(
        String::from_utf8_lossy(&mixed.stderr).contains("verification_publication_pending"),
        "{mixed:?}"
    );
    assert_eq!(ai_bytes(root), baseline);
    let real = control(binary, root, &termination);
    assert!(real.status.success(), "{real:?}");
    let stored: Value = serde_json::from_slice(&real.stdout).unwrap();
    assert_eq!(stored["request"]["decision"], "withdrawn");
    let new = ai_bytes(root);
    let added: Vec<_> = new
        .keys()
        .filter(|path| !baseline.contains_key(*path))
        .collect();
    assert_eq!(added.len(), 1, "{added:?}");
    assert!(
        added[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".terminated.json")
    );
    for (path, bytes) in &baseline {
        assert_eq!(new.get(path), Some(bytes), "{path:?}");
    }
    let mut caller_file = tempfile::NamedTempFile::new().unwrap();
    writeln!(caller_file, "{}", json!(caller)).unwrap();
    let cli = Command::new(binary)
        .arg("--task-caller")
        .arg(caller_file.path())
        .args([
            "verify",
            "--work-item",
            WI,
            "--record-existing-attempt",
            attempt["attemptId"].as_str().unwrap(),
            "--repo",
        ])
        .arg(root)
        .output()
        .unwrap();
    assert!(!cli.status.success(), "{cli:?}");
    assert!(
        String::from_utf8_lossy(&cli.stderr).contains("task_authorization_withdrawn"),
        "{cli:?}"
    );
    let mcp = call(
        binary,
        root,
        "verify",
        json!({"workItemId":WI,"recordExistingAttempt":attempt["attemptId"],"taskCaller":caller}),
    );
    assert_eq!(mcp["result"]["isError"], true, "{mcp}");
    assert!(
        mcp.to_string().contains("task_authorization_withdrawn"),
        "{mcp}"
    );
    let withheld = call(
        binary,
        root,
        "work_item_status",
        json!({"workItemId":WI,"taskCaller":caller}),
    );
    assert_eq!(withheld["result"]["isError"], true, "{withheld}");
    assert!(
        withheld
            .to_string()
            .contains("verification_publication_pending"),
        "{withheld}"
    );
    assert!(
        !withheld
            .to_string()
            .contains(attempt["attemptId"].as_str().unwrap()),
        "{withheld}"
    );
    let withheld = status_cli(binary, root, &json!(caller));
    assert!(
        !String::from_utf8_lossy(&withheld.stderr).contains(attempt["attemptId"].as_str().unwrap()),
        "{withheld:?}"
    );
    assert_eq!(ai_bytes(root), new);
}

fn status_cli(binary: &str, root: &Path, caller: &Value) -> Output {
    let mut caller_file = tempfile::NamedTempFile::new().unwrap();
    writeln!(caller_file, "{caller}").unwrap();
    Command::new(binary)
        .arg("--task-caller")
        .arg(caller_file.path())
        .args(["work-item", "status", "--repo"])
        .arg(root)
        .args(["--id", WI, "--json"])
        .output()
        .unwrap()
}

fn visible_attempt_tokens(visible: &str, via_mcp: bool) -> impl Iterator<Item = &str> {
    let (marker, action) = if via_mcp {
        (
            "retained original verification attempt: ",
            "recordExistingAttempt",
        )
    } else {
        (
            "Retained original verification attempt: ",
            "--record-existing-attempt",
        )
    };
    visible
        .match_indices(marker)
        .filter_map(move |(offset, _)| {
            if !visible.contains(action) {
                return None;
            }
            visible[offset + marker.len()..]
                .split_ascii_whitespace()
                .next()
                .map(|token| token.trim_end_matches('.'))
        })
}

fn cli_record_attempt(
    binary: &str,
    root: &Path,
    caller: &Value,
    attempt: Option<&Digest>,
) -> Output {
    let mut caller_file = tempfile::NamedTempFile::new().unwrap();
    writeln!(caller_file, "{caller}").unwrap();
    let mut cli = Command::new(binary);
    cli.arg("--task-caller").arg(caller_file.path()).args([
        "verify",
        "--work-item",
        WI,
        "--record-existing-attempt",
    ]);
    if let Some(attempt) = attempt {
        cli.arg(attempt.as_str());
    }
    cli.arg("--repo").arg(root).output().unwrap()
}

fn mcp_record_attempt(
    binary: &str,
    root: &Path,
    caller: &Value,
    attempt: Option<&Digest>,
) -> Value {
    call(
        binary,
        root,
        "verify",
        json!({
            "workItemId":WI,"recordExistingAttempt":attempt,"taskCaller":caller
        }),
    )
}

#[test]
fn current_caller_status_discovers_only_the_exact_pending_recording_attempt() {
    let (dir, _runtime_fixture, pinned, runtime, caller, _termination, attempt) = fixture();
    let binary = pinned.as_str();
    let root = dir.path();
    let digest = attempt["attemptId"].as_str().unwrap();
    let original = ai_bytes(root);
    let public_error =
        cockpit_repository::work_item_status_snapshot_with_runtime(root, WI, &runtime)
            .expect_err("PublicStatus refuses a pending publication rather than recovering it");
    assert!(
        public_error
            .to_string()
            .contains("verification_publication_pending"),
        "{public_error}"
    );
    let direct_hint = cockpit_repository::verification_pending_attempt_hint(
        root,
        WI,
        &runtime,
        Some(&caller),
        &public_error,
    )
    .expect("PendingStatusHint can read the exact authorized retained attempt");
    assert_eq!(direct_hint.as_str(), digest);
    assert_eq!(ai_bytes(root), original);
    let busy_error = cockpit_repository::ObserverError::State {
        path: root.join(".ai/locks"),
        message: "verification_publication_busy".into(),
    };
    assert!(
        cockpit_repository::verification_pending_attempt_hint(
            root,
            WI,
            &runtime,
            Some(&caller),
            &busy_error
        )
        .is_none()
    );
    let lock = root.join(".ai/locks").join(format!("{WI}.lifecycle.lock"));
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock)
        .unwrap();
    writer.lock().unwrap();
    let held_hint = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let runtime = &runtime;
        let caller = &caller;
        let public_error = &public_error;
        let worker = scope.spawn(move || {
            tx.send(cockpit_repository::verification_pending_attempt_hint(
                root,
                WI,
                runtime,
                Some(caller),
                public_error,
            ))
            .unwrap();
        });
        let observed = rx.recv_timeout(std::time::Duration::from_secs(5));
        writer.unlock().unwrap();
        worker.join().unwrap();
        observed.expect("PendingStatusHint must return before a held writer unlocks")
    });
    assert!(
        held_hint.is_none(),
        "busy PendingStatusHint cannot disclose an attempt"
    );
    assert_eq!(ai_bytes(root), original);
    let cli = status_cli(binary, root, &json!(caller));
    let mcp = call(
        binary,
        root,
        "work_item_status",
        json!({"workItemId":WI,"taskCaller":caller}),
    );
    assert_eq!(ai_bytes(root), original);
    let cli_error = String::from_utf8_lossy(&cli.stderr);
    let mcp_error = mcp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!cli.status.success(), "{cli:?}");
    assert_eq!(mcp["result"]["isError"], true, "{mcp}");
    for error in [&*cli_error, mcp_error] {
        assert!(
            error.contains("verification_publication_pending"),
            "{error}"
        );
    }
    let mut wrong = json!(caller);
    wrong["actor"] = json!("agent:wrong-observer");
    let hidden = |caller: &Value| {
        let cli = status_cli(binary, root, caller);
        let mcp = call(
            binary,
            root,
            "work_item_status",
            json!({"workItemId":WI,"taskCaller":caller}),
        );
        assert!(!cli.status.success(), "{cli:?}");
        assert_eq!(mcp["result"]["isError"], true, "{mcp}");
        for error in [
            String::from_utf8_lossy(&cli.stderr).into_owned(),
            mcp.to_string(),
        ] {
            assert!(
                error.contains("verification_publication_pending"),
                "{error}"
            );
            assert!(!error.contains(digest), "{error}");
            assert!(
                !error.contains("retained original verification attempt:"),
                "{error}"
            );
        }
    };
    hidden(&wrong);
    let absent = call(binary, root, "work_item_status", json!({"workItemId":WI}));
    assert_eq!(absent["result"]["isError"], true, "{absent}");
    assert!(!absent.to_string().contains(digest), "{absent}");
    assert_eq!(ai_bytes(root), original);

    let source = root.join("README.md");
    let old_source = fs::read(&source).unwrap();
    fs::write(&source, "this is not the originally verified source").unwrap();
    hidden(&json!(caller));
    assert_eq!(ai_bytes(root), original);
    fs::write(source, old_source).unwrap();

    let paths = [
        root.join(format!(
            ".ai/work-items/active/.cockpit-transactions/.{WI}.verification-result"
        )),
        root.join(format!(
            ".ai/evidence/.cockpit-transactions/.{WI}.verification-result"
        )),
    ];
    let saved = paths.each_ref().map(|path| fs::read(path).unwrap());
    for legacy in [false, true] {
        for (path, bytes) in paths.iter().zip(&saved) {
            let mut value: Value = serde_json::from_slice(bytes).unwrap();
            if legacy {
                value.as_object_mut().unwrap().remove("recording");
            } else {
                value["recording"]["receiptDigest"] = json!(Digest::sha256_bytes(b"other receipt"));
            }
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        }
        let held = ai_bytes(root);
        hidden(&json!(caller));
        assert_eq!(ai_bytes(root), held);
        for (path, bytes) in paths.iter().zip(&saved) {
            fs::write(path, bytes).unwrap();
        }
    }
    assert_eq!(ai_bytes(root), original);
    let eligible = recover_from_visible_binding(
        "attemptId",
        visible_attempt_tokens(&cli_error, false),
        |id| cli_record_attempt(binary, root, &json!(caller), Some(id)),
    )
    .expect("current caller must be able to act using the CLI status alone");
    assert!(eligible.status.success(), "{eligible:?}");
    let receipt: Value = serde_json::from_slice(&eligible.stdout).unwrap();
    assert_eq!(receipt["state"], "recorded");
    assert_eq!(receipt["processesSpawned"], 0);
    assert_eq!(receipt["attemptId"], digest);
    assert!(
        cli_error.contains(digest)
            && cli_error.contains("--record-existing-attempt")
            && mcp_error.contains(digest)
            && mcp_error.contains("recordExistingAttempt"),
        "exact record-only was legal, but status did not reveal the required ID on CLI or MCP: CLI={cli_error}; MCP={mcp_error}"
    );
}

#[test]
fn native_verification_recovers_only_from_its_visible_attempt_binding() {
    for via_mcp in [false, true] {
        let (dir, _runtime_fixture, pinned, _runtime, caller, _termination, _producer_attempt) =
            fixture();
        let binary = pinned.as_str();
        let root = dir.path();
        let caller = json!(caller);
        let before = ai_bytes(root);
        let visible = if via_mcp {
            let reply = call(
                binary,
                root,
                "work_item_status",
                json!({"workItemId":WI,"taskCaller":caller}),
            );
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        } else {
            let reply = status_cli(binary, root, &caller);
            assert!(!reply.status.success(), "{reply:?}");
            String::from_utf8(reply.stderr).unwrap()
        };
        assert!(
            visible.contains("verification_publication_pending"),
            "{visible}"
        );
        assert_eq!(ai_bytes(root), before);
        let public_token = visible_attempt_tokens(&visible, via_mcp)
            .next()
            .expect("the native status must expose an actionable exact token");
        let masked = visible.replace(public_token, "<withheld>");
        assert!(!masked.contains(public_token));
        let refused = recover_from_visible_binding(
            "attemptId",
            visible_attempt_tokens(&masked, via_mcp),
            |_| panic!("no recovery input may come from the fixture or an internal file"),
        );
        assert_eq!(refused, Err(MissingPublicRecoveryBinding("attemptId")));
        if via_mcp {
            let unavailable = mcp_record_attempt(binary, root, &caller, None);
            assert_eq!(unavailable["result"]["isError"], true, "{unavailable}");
        } else {
            let unavailable = cli_record_attempt(binary, root, &caller, None);
            assert!(!unavailable.status.success(), "{unavailable:?}");
        }
        assert_eq!(ai_bytes(root), before);

        let actual_visible =
            if std::env::var_os("COCKPIT_TEST_MASK_VISIBLE_VERIFICATION_RECOVERY").is_some() {
                &masked
            } else {
                &visible
            };
        let (id, recorded) = recover_from_visible_binding(
            "attemptId",
            visible_attempt_tokens(actual_visible, via_mcp),
            |id| {
                let recorded = if via_mcp {
                    let reply = mcp_record_attempt(binary, root, &caller, Some(id));
                    assert_eq!(reply["result"]["isError"], false, "{reply}");
                    reply["result"]["structuredContent"].clone()
                } else {
                    let reply = cli_record_attempt(binary, root, &caller, Some(id));
                    assert!(reply.status.success(), "{reply:?}");
                    serde_json::from_slice(&reply.stdout).unwrap()
                };
                (id.clone(), recorded)
            },
        )
        .expect("cannot recover: required attemptId absent from the visible status");
        assert_eq!(recorded["state"], "recorded");
        assert_eq!(recorded["attemptId"], json!(id));
        assert_eq!(recorded["processesSpawned"], 0);
        let mut expected = before;
        assert!(
            expected
                .remove(&root.join(format!(".ai/locks/{WI}.verification-pending")))
                .is_some()
        );
        assert_eq!(ai_bytes(root), expected);
    }
}
