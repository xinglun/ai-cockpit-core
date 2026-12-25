use super::*;
use cockpit_verification::composition::{
    CompositionAttempt, CompositionCleanupDisposition, CompositionExecutionOutcome,
    CompositionProcessIdentity,
};
use serde_json::{Value, json};
use std::{
    process::Child,
    time::{Duration, Instant},
};

const A: &str = "WI-CUSTODY-OWNER";
const B: &str = "WI-WAITING-CONSUMER";
const C: &str = "WI-INDEPENDENT-CHECK";
const RESOURCE: &str = "shared-fixture-scope";

struct Owner {
    child: Child,
    supervisor: Option<CompositionProcessIdentity>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(process) = &self.supervisor {
            signal_owned_process(process, "-TERM");
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn signal_owned_process(identity: &CompositionProcessIdentity, signal: &str) -> bool {
    cockpit_verification::observe_composition_process_identity(identity.process_id)
        .as_ref()
        .is_ok_and(|observed| observed == identity)
        && Command::new("kill")
            .args([signal, &identity.process_id.to_string()])
            .status()
            .is_ok_and(|status| status.success())
}

fn linked(root: &Path, path: &Path, id: &str) {
    run_git(
        root,
        &["worktree", "add", "-b", id, path.to_str().unwrap(), "HEAD"],
    );
    attach(path).expect("attach isolated linked Work Item");
}

fn real_blocker(bin: &str, root: &Path, owner_root: &Path, input: &Value, human: bool) -> Value {
    let cli = cli_composition(bin, root, B, input);
    assert!(!cli.status.success(), "{cli:?}");
    assert!(
        !String::from_utf8_lossy(&cli.stderr).contains("inspect the owning Work Item Outcome"),
        "the CLI must not repeat the structured next action on stderr"
    );
    let cli: Value = serde_json::from_slice(&cli.stdout)
        .unwrap_or_else(|error| panic!("blocked CLI structure: {error}; {cli:?}"));
    let mcp = mcp_composition(bin, root, B, input);
    assert_eq!(mcp["result"]["isError"], true, "{mcp}");
    assert_eq!(cli, mcp["result"]["structuredContent"], "{mcp}");
    assert!(
        cli.get("result").is_none(),
        "waiting request must not create an attempt: {cli}"
    );
    let status = &cli["invocationStatus"];
    let content = mcp["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 1, "one user-visible handoff only: {mcp}");
    assert!(
        ["en", "ja", "zh"]
            .into_iter()
            .any(|language| { content[0]["text"] == status["guidance"][language] }),
        "MCP text must show one localized handoff, not the full multilingual JSON: {mcp}"
    );
    assert_eq!(status["state"], "blocked_before_execution");
    assert_eq!(status["reason"], "composition_scope_conflict");
    assert_eq!(status["subject"], format!("resource {RESOURCE}"));
    assert_eq!(status["workItemId"], B);
    assert_eq!(status["owningWorkItemId"], A);
    assert_eq!(status["humanActionRequired"], human);
    assert_eq!(status["automaticRetry"], false);
    assert_eq!(status["nextAction"], "inspect_owning_work_item_outcome");
    assert_eq!(status["outcomeMcpRepo"], owner_root.to_str().unwrap());
    assert_eq!(status["outcomeMcpArguments"], json!({"workItemId": A}));
    assert_eq!(
        status["outcomeCliArgs"],
        json!([
            "work-item",
            "outcome",
            "--repo",
            owner_root,
            "--id",
            A,
            "--json"
        ])
    );
    for lang in ["en", "ja", "zh"] {
        assert_eq!(
            status["guidance"][lang]
                .as_str()
                .unwrap()
                .matches("Outcome")
                .count(),
            1
        );
    }
    status.clone()
}

fn bounded_observer_failure(error: &str) -> String {
    let Some(detail) = error.strip_prefix("verifier_process_state_unknown:") else {
        return String::new();
    };
    let digits = |value: &str| {
        !value.is_empty() && value.len() <= 10 && value.bytes().all(|byte| byte.is_ascii_digit())
    };
    let mut facts = Vec::new();
    for (key, valid) in [
        ("pid", digits as fn(&str) -> bool),
        ("phase", |value| {
            matches!(
                value,
                "procfs.process-metadata"
                    | "procfs.cwd"
                    | "procfs.fd-directory"
                    | "procfs.fd-entry"
            ) || value
                .strip_prefix("procfs.fd-target:")
                .is_some_and(|fd| fd.parse::<u32>().is_ok())
        }),
        ("errno", |value| value.parse::<u16>().is_ok()),
        ("identity_state", |value| {
            matches!(value, "observed" | "unknown")
        }),
    ] {
        let prefix = format!("{key}=");
        if let Some(word) = detail
            .split_ascii_whitespace()
            .take_while(|word| !word.starts_with("message="))
            .find(|word| word.strip_prefix(&prefix).is_some_and(valid))
        {
            facts.push(word);
        }
    }
    facts.join(" ")
}

#[test]
fn cleanup_observation_diagnostic_keeps_only_bounded_host_facts() {
    let input = "verifier_process_state_unknown:cannot inspect process pid=47 filter_uid=Some(1000) phase=procfs.fd-target:3 error_kind=PermissionDenied errno=13 identity_state=observed message=private-synthetic-data";
    assert_eq!(
        bounded_observer_failure(input),
        "pid=47 phase=procfs.fd-target:3 errno=13 identity_state=observed"
    );
    let malformed = "verifier_process_state_unknown: pid=/private/path phase=private-synthetic-data errno=-x identity_state=arbitrary";
    assert_eq!(bounded_observer_failure(malformed), "");
    assert_eq!(bounded_observer_failure("other_error:pid=47 errno=13"), "");
}

#[test]
fn parallel_composition_handoff_waits_then_isolates_unconfirmed_cleanup() {
    let _observer_fixture = lock_process_observer_fixture();
    let parent = tempfile::tempdir().unwrap();
    let base = repository();
    let primary = base.path().canonicalize().unwrap();
    run_git(&primary, &["branch", "-M", "main"]);
    attach(&primary).unwrap();
    let parent = parent.path().canonicalize().unwrap();
    let root = parent.join("owner worktree");
    let b_root = parent.join("waiting worktree");
    let c_root = parent.join("independent worktree");
    linked(&primary, &root, A);
    linked(&primary, &b_root, B);
    linked(&primary, &c_root, C);
    let mut a = register_composition_fixture(&root, A, "sleep", &["90"], Some(RESOURCE));
    a.timeout_seconds = 120;
    let b = json!(register_composition_fixture(
        &b_root,
        B,
        "true",
        &[],
        Some(RESOURCE)
    ));
    let c = json!(register_composition_fixture(
        &c_root,
        C,
        "sleep",
        &["4"],
        None
    ));
    let path = tempfile::NamedTempFile::new().unwrap();
    fs::write(path.path(), serde_json::to_vec(&a).unwrap()).unwrap();
    let pinned_executable = crate::stable_fixture_cli::path();
    let bin = pinned_executable.as_str();
    let child = Command::new(bin)
        .args(["work-item", "composition", "--repo"])
        .arg(&root)
        .args(["--id", A, "--generation", "1", "--input"])
        .arg(path.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut owner = Owner {
        child,
        supervisor: None,
    };
    let store = CoordinationStore::open_read_only(
        &GitRepository::discover(&root).unwrap(),
        candidate_composition_runtime(),
    )
    .unwrap();
    let state = store.root().join("compositions");
    let deadline = Instant::now() + Duration::from_secs(15);
    let (id, worktree) = loop {
        let observed = fs::read_dir(&state)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| fs::read(entry.path()).ok())
            .filter_map(|bytes| serde_json::from_slice::<CompositionAttempt>(&bytes).ok())
            .find(|attempt| {
                attempt.active_process_group_identity.is_some()
                    && attempt
                        .supervisor_receipt
                        .as_ref()
                        .is_some_and(|receipt| receipt.owner.process_id == owner.child.id())
            });
        if let Some(attempt) = observed {
            owner.supervisor = Some(attempt.supervisor_receipt.unwrap().supervisor);
            break (attempt.attempt_id, attempt.isolated_worktree);
        }
        assert!(
            owner.child.try_wait().unwrap().is_none(),
            "owner exited before running"
        );
        assert!(Instant::now() < deadline, "did not observe owned execution");
        std::thread::sleep(Duration::from_millis(25));
    };
    eprintln!("owner live; compare waiting CLI and MCP");
    let waiting = real_blocker(bin, &b_root, &root, &b, false);
    assert_eq!(waiting["owningAttemptId"], id);
    let running = cli_outcome(bin, &root, A);
    let running_mcp = mcp_stdio_response(bin, &root, A, "en", "summary");
    assert_eq!(
        running["collaboration"],
        running_mcp["result"]["structuredContent"]["collaboration"]
    );
    assert_eq!(running["collaboration"]["humanDecisionRequired"], false);
    assert_eq!(
        running["collaboration"]["custodyHandoff"],
        waiting["custodyHandoff"]
    );
    assert_eq!(waiting["custodyHandoff"]["disposition"], "wait_for_owner");

    eprintln!("waiting Outcome agrees; interrupt exactly this supervisor");
    run_git(&root, &["worktree", "lock", &worktree]);
    assert!(signal_owned_process(
        owner.supervisor.as_ref().unwrap(),
        "-TERM"
    ));
    let deadline = Instant::now() + Duration::from_secs(15);
    while owner.child.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < deadline,
            "owner did not handle its interrupted supervisor"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    let retained = fs::read_dir(store.root().join("composition-scopes/active"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find_map(|path| {
            let bytes = fs::read(&path).ok()?;
            let claim: Value = serde_json::from_slice(&bytes).ok()?;
            (claim["attemptId"] == id).then_some((path, bytes))
        })
        .expect("the exact owner claim remains after interruption");
    eprintln!("owner interrupted; compare the retained-evidence handoff");
    let handoff = real_blocker(bin, &b_root, &root, &b, true);
    assert_eq!(handoff["owningAttemptId"], id);
    eprintln!("overlap remains held; execute unrelated C");
    let c_path = tempfile::NamedTempFile::new().unwrap();
    fs::write(c_path.path(), serde_json::to_vec(&c).unwrap()).unwrap();
    let mut c_running = Command::new(bin)
        .args(["work-item", "composition", "--repo"])
        .arg(&c_root)
        .args(["--id", C, "--generation", "1", "--input"])
        .arg(c_path.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let active = store.root().join("composition-scopes/active");
    let deadline = Instant::now() + Duration::from_secs(20);
    let (claim_path, claim, armed_path, armed) = loop {
        let observed = fs::read_dir(&active)
            .unwrap()
            .filter_map(Result::ok)
            .find_map(|entry| {
                let path = entry.path();
                let file = entry.file_name();
                let key = file.to_str()?.strip_suffix(".scope.json")?;
                let claim = fs::read(&path).ok()?;
                let object: Value = serde_json::from_slice(&claim).ok()?;
                if object["ownerWorkItemId"] != C {
                    return None;
                }
                let armed_path = active.join(format!("{key}.release"));
                let armed = fs::read(&armed_path).ok()?;
                Some((path, claim, armed_path, armed))
            });
        if let Some(actual) = observed {
            break actual;
        }
        assert!(
            c_running.try_wait().unwrap().is_none() && Instant::now() < deadline,
            "did not observe independent C's real armed claim"
        );
        std::thread::sleep(Duration::from_millis(25));
    };
    let c_passed = c_running.wait_with_output().unwrap();
    assert!(
        c_passed.status.success(),
        "unrelated C did not continue: {c_passed:?}"
    );
    let c_passed: Value = serde_json::from_slice(&c_passed.stdout).unwrap();
    let result: CompositionAttempt = serde_json::from_value(c_passed["result"].clone()).unwrap();
    let cleanup = result
        .cleanup
        .as_ref()
        .expect("C has an exact cleanup disposition");
    let cleanup_error = cleanup.error.as_deref().unwrap_or_default();
    let observer_failure = bounded_observer_failure(cleanup_error);
    assert_eq!(result.processes_spawned, 1);
    assert_eq!(result.execution_records.len(), 1);
    let node = &result.execution_records[0];
    assert_eq!(node.exit_code, Some(0));
    assert!(node.termination_signal.is_none() && !node.timed_out);
    assert_eq!(
        result.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    assert!(result.execution_evidence_complete && result.has_verified_execution_success());
    assert!(
        result
            .supervisor_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.descendants_reaped_to_echild)
    );

    let registration = Command::new("git")
        .current_dir(&root)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    assert!(registration.status.success());
    let registration = std::str::from_utf8(&registration.stdout).unwrap();
    let worktree_registered = registration
        .lines()
        .any(|line| line.strip_prefix("worktree ") == Some(result.isolated_worktree.as_str()));
    match result.cleanup_disposition {
        CompositionCleanupDisposition::Cleaned => {
            assert!(result.is_coherent_successful_terminal());
            assert!(cleanup.attempted && cleanup.removed && cleanup.error.is_none());
            assert!(!Path::new(&result.isolated_worktree).exists() && !worktree_registered);
            assert!(!claim_path.exists() && !armed_path.exists());
            fs::write(&claim_path, &claim).unwrap();
            fs::write(&armed_path, &armed).unwrap();
            let c_outcome = cli_outcome(bin, &c_root, C);
            assert!(
                c_outcome["collaboration"].get("custodyHandoff").is_none(),
                "a stopped, verified C must not get A's handoff or a false new prompt: {c_outcome}"
            );
            assert_eq!(fs::read(&claim_path).unwrap(), claim);
            assert_eq!(fs::read(&armed_path).unwrap(), armed);
            fs::remove_file(claim_path).unwrap();
            fs::remove_file(armed_path).unwrap();
        }
        CompositionCleanupDisposition::Deferred => {
            assert!(!result.passed && !result.is_coherent_successful_terminal());
            assert_eq!(
                result.failure.as_deref(),
                Some("composition_cleanup_deferred")
            );
            assert!(!cleanup.attempted && !cleanup.removed);
            assert!(
                cleanup_error.starts_with("verifier_process_state_unknown:"),
                "unexpected deferred reason: observer={observer_failure}"
            );
            assert!(Path::new(&result.isolated_worktree).is_dir() && worktree_registered);
            assert_eq!(fs::read(&claim_path).unwrap(), claim);
            assert_eq!(fs::read(&armed_path).unwrap(), armed);
            eprintln!(
                "independent C execution passed; cleanup deferred, custody retained: observer={observer_failure}"
            );
        }
        other => panic!(
            "independent C has unexpected cleanup disposition {other:?}: observer={observer_failure}"
        ),
    }
    eprintln!("independent C execution passed; inspect A evidence and B non-execution");
    let unresolved = cli_outcome(bin, &root, A);
    let unresolved_mcp = mcp_stdio_response(bin, &root, A, "en", "summary");
    assert_eq!(
        unresolved["collaboration"],
        unresolved_mcp["result"]["structuredContent"]["collaboration"]
    );
    assert_eq!(unresolved["collaboration"]["humanDecisionRequired"], false);
    assert_eq!(
        unresolved["collaboration"]["custodyHandoff"],
        handoff["custodyHandoff"]
    );
    assert_eq!(
        handoff["custodyHandoff"]["disposition"],
        "review_owner_evidence"
    );
    assert_eq!(handoff["custodyHandoff"]["approvalRequired"], false);
    assert_eq!(
        handoff["custodyHandoff"]["nextAction"],
        "inspect_owning_work_item_outcome"
    );
    let b_outcome = cli_outcome(bin, &b_root, B);
    assert_eq!(
        b_outcome["collaboration"]["compositionApplicability"],
        "not_observed"
    );
    assert_eq!(
        b_outcome["collaboration"]["executionEvidenceComplete"],
        false
    );
    assert_eq!(
        fs::read(&retained.0).unwrap(),
        retained.1,
        "repeat guidance and unrelated C must neither release nor rewrite A's evidence"
    );
    run_git(&root, &["worktree", "unlock", &worktree]);
    if std::env::var_os("AI_COCKPIT_TEST_REQUIRE_C_CLEANUP").is_some() {
        assert_eq!(
            result.cleanup_disposition,
            CompositionCleanupDisposition::Cleaned,
            "strict isolated C cleanup required: observer={observer_failure}"
        );
    }
}
