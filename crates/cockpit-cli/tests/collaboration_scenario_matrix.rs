#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, CompositionBinding, CompositionVerification,
    ENVIRONMENT_DRIFT_CAPABILITY, IntegrationResponsibility, RuntimeCapabilityBinding,
    WorktreeRegistration,
};
use cockpit_repository::{
    CoordinationStore, WorkItemStartOptions, attach, repository_id, start_work_item_with_options,
};
use cockpit_verification::{
    CompositionCommand, CompositionIdentity, CompositionInput, CompositionPrecondition,
    composition_commands_digest,
};
use sha2::{Digest as ShaDigest, Sha256};

mod common;

#[cfg(target_os = "linux")]
#[path = "collaboration_scenario_matrix/parallel_handoff.rs"]
mod parallel_handoff;

#[cfg(not(target_os = "linux"))]
mod parallel_handoff {
    #[test]
    fn parallel_composition_handoff_waits_then_isolates_unconfirmed_cleanup() {
        super::cli_and_mcp_composition_share_exact_runtime_supervisor_and_outcomes();
    }
}

#[path = "collaboration_scenario_matrix/pause_unknown.rs"]
mod pause_unknown;
#[path = "collaboration_scenario_matrix/track_unknown.rs"]
mod track_unknown;

#[cfg(target_os = "linux")]
fn lock_process_observer_fixture() -> std::sync::MutexGuard<'static, ()> {
    static PROCESS_OBSERVER_FIXTURE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    PROCESS_OBSERVER_FIXTURE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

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
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(directory.path())
                .status()
                .expect("git config")
                .success()
        );
    }
    fs::write(directory.path().join("README.md"), "fixture baseline\n").expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(directory.path())
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(directory.path())
            .status()
            .expect("git commit baseline")
            .success()
    );
    directory
}

fn run_git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn candidate_composition_runtime() -> RuntimeCapabilityBinding {
    let pinned_executable = crate::stable_fixture_cli::path();
    let executable = Path::new(&pinned_executable);
    let digest = Digest::sha256_bytes(&fs::read(executable).expect("candidate Runtime bytes"));
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: digest,
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

#[cfg(windows)]
#[path = "support/native_fixture.rs"]
mod native_fixture;

fn composition_fixture(root: &Path) -> (String, CompositionInput) {
    #[cfg(windows)]
    {
        let build = tempfile::tempdir().expect("isolated native composition check build");
        let binary = native_fixture::compile(build.path(), "composition-check", "fn main() {}");
        fs::copy(binary, root.join("composition-check.exe"))
            .expect("stage native composition check");
        run_git(root, &["add", "--", "composition-check.exe"]);
        composition_fixture_with_command(root, "./composition-check.exe", &[])
    }
    #[cfg(not(windows))]
    composition_fixture_with_command(root, "true", &[])
}

fn composition_fixture_with_command(
    root: &Path,
    program: &str,
    args: &[&str],
) -> (String, CompositionInput) {
    run_git(root, &["config", "user.email", "test@example.invalid"]);
    run_git(root, &["config", "user.name", "Test"]);
    fs::write(root.join("README.md"), "composition fixture\n").expect("fixture README");
    run_git(root, &["add", "README.md"]);
    run_git(root, &["commit", "-qm", "composition fixture"]);
    run_git(root, &["branch", "-M", "main"]);
    attach(root).expect("attach composition fixture");
    let id = "WI-CLI-MCP-COMPOSITION";
    (
        id.into(),
        register_composition_fixture(root, id, program, args, None),
    )
}

fn register_composition_fixture(
    root: &Path,
    id: &str,
    program: &str,
    args: &[&str],
    exclusive_resource: Option<&str>,
) -> CompositionInput {
    let check = std::iter::once(program)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ");
    let work_item_id = id.to_owned();
    start_work_item_with_options(
        root,
        &work_item_id,
        "verify the CLI and MCP Runtime route",
        "use one exact Runtime supervisor for both entry points",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["CLI and MCP agree on composition evidence".into()],
            verification_commands: vec![check.clone()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start composition Work Item");

    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    contract["verification"] = serde_json::json!([{"check":check, "required":true}]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("serialize typed verification check"),
    )
    .expect("write explicit required check");
    let contract_digest = cockpit_protocol::digest_json(&contract).expect("Contract digest");
    let git = GitRepository::discover(root).expect("discover test repository");
    let topology = git.topology().expect("test repository topology");
    let head = topology.head.expect("test repository HEAD");
    let runtime = candidate_composition_runtime();
    let declaration = CollaborationDeclaration {
        integration_responsibility: IntegrationResponsibility {
            responsible_work_item_id: work_item_id.clone(),
            target_branch: "main".into(),
            composition_order: vec![work_item_id.clone()],
            rationale: "CLI and MCP supervisor parity fixture".into(),
        },
        composition_verification: CompositionVerification {
            reusable_nodes: vec!["check".into()],
            ..CompositionVerification::default()
        },
        resource_claims: exclusive_resource
            .map(|resource_id| cockpit_protocol::ResourceClaim {
                resource_id: resource_id.into(),
                mode: cockpit_protocol::ResourceClaimMode::Exclusive,
                serial: false,
            })
            .into_iter()
            .collect(),
        ..CollaborationDeclaration::default()
    };
    let store = CoordinationStore::open(&git, runtime.clone()).expect("open test coordination");
    store
        .register(WorktreeRegistration {
            schema_version: 1,
            repository_id: repository_id(root),
            work_item_id: work_item_id.clone(),
            contract_digest: contract_digest.clone(),
            worktree_path: fs::canonicalize(root)
                .expect("canonical composition fixture path")
                .to_string_lossy()
                .into_owned(),
            branch: topology.branch.expect("test repository branch"),
            head: head.clone(),
            generation: 1,
            declaration,
            runtime: runtime.clone(),
            environment: None,
        })
        .expect("register composition Work Item");

    let commands = vec![CompositionCommand {
        node_id: "check".into(),
        program: program.into(),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: vec!["README.md".into()],
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    }];
    let identity = CompositionIdentity {
        command_digest: composition_commands_digest(&commands),
        ..Default::default()
    };
    CompositionInput {
        repository_root: root.to_path_buf(),
        state_dir: root.join("unused-composition-state"),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: repository_id(root),
            binding_id: "cli-mcp-composition".into(),
            target_branch: "main".into(),
            target_sha: head.clone(),
            participant_work_items: vec![work_item_id],
            participant_heads: vec![head],
            contract_digests: vec![contract_digest],
            verifier: runtime,
        },
        identity,
        commands,
        reusable_node_ids: vec!["check".into()],
        preconditions: vec![CompositionPrecondition::satisfied("identity-bound")],
        timeout_seconds: 30,
    }
}

fn cli_composition(
    binary: &str,
    repo: &Path,
    id: &str,
    input: &serde_json::Value,
) -> std::process::Output {
    let file = tempfile::NamedTempFile::new().expect("composition input file");
    fs::write(
        file.path(),
        serde_json::to_vec_pretty(input).expect("input JSON"),
    )
    .expect("write composition input");
    Command::new(binary)
        .args(["work-item", "composition", "--repo"])
        .arg(repo)
        .args(["--id", id, "--generation", "1", "--input"])
        .arg(file.path())
        .current_dir(repo)
        .output()
        .expect("CLI composition")
}

#[cfg(target_os = "linux")]
#[test]
fn cli_composition_retry_uses_the_preserved_attempt_and_mcp_rejects_replay() {
    assert_interrupted_composition_route(InterruptedCompositionAction::Retry);
}

#[cfg(target_os = "linux")]
#[test]
fn cli_can_pause_unknown_composition_and_mcp_reopens_the_same_receipt() {
    assert_interrupted_composition_route(InterruptedCompositionAction::Pause);
}

#[cfg(target_os = "linux")]
#[test]
fn cli_tracks_running_attempt_and_mcp_reuses_pending_request() {
    use std::time::{Duration, Instant};

    let _observer_fixture = lock_process_observer_fixture();
    let root = repository();
    let (id, input) = composition_fixture_with_command(root.path(), "sleep", &["8"]);
    let file = tempfile::NamedTempFile::new().expect("composition input file");
    fs::write(file.path(), serde_json::to_vec(&input).unwrap()).unwrap();
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let command = |action: &str| {
        let mut command = Command::new(binary);
        command
            .args(["work-item", action, "--repo"])
            .arg(root.path());
        command
    };
    let original = command("composition")
        .args(["--id", &id, "--generation", "1", "--input"])
        .arg(file.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run registered composition");
    let outcome = || {
        let response = command("outcome")
            .args(["--id", &id, "--json"])
            .output()
            .expect("read Outcome");
        assert!(response.status.success(), "{response:?}");
        let report: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
        report["collaboration"].clone()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let attempt = loop {
        let observation = outcome();
        let action = observation["nextAction"].as_str().expect("next action");
        if action.contains("track-unknown-composition") && action.contains("is still running") {
            break action
                .strip_prefix("Composition attempt ")
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "wait for running Outcome: {action}"
        );
        std::thread::sleep(Duration::from_millis(25));
    };
    let tracked = Command::new(binary)
        .args([
            "work-item",
            "coordination",
            "track-unknown-composition",
            "--repo",
        ])
        .arg(root.path())
        .args(["--id", &id, "--attempt", &attempt])
        .output()
        .unwrap();
    assert!(tracked.status.success(), "{tracked:?}");
    let body: serde_json::Value = serde_json::from_slice(&tracked.stdout).unwrap();
    assert_eq!(body["result"]["state"], "requested");
    let request_id = body["result"]["requestId"].as_str().unwrap();
    let pending = outcome();
    assert_eq!(pending["executionOutcome"], "unknown", "{pending}");
    assert!(pending["nextAction"].as_str().unwrap().contains(request_id));

    let mut mcp = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("open MCP Runtime");
    let mut stdin = mcp.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"work_item_coordination","arguments":{"action":"track-unknown-composition",
        "workItemId":id,"attemptId":attempt}}})
    )
    .unwrap();
    drop(stdin);
    let response = mcp.wait_with_output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
    assert_eq!(report["result"]["isError"], false, "{report}");
    assert_eq!(
        report["result"]["structuredContent"]["result"],
        body["result"]
    );

    let completed = original.wait_with_output().unwrap();
    assert!(completed.status.success(), "{completed:?}");
    let final_outcome = outcome();
    assert_eq!(
        final_outcome["executionOutcome"], "passed",
        "{final_outcome}"
    );
    assert_eq!(
        final_outcome["executionEvidenceComplete"], true,
        "{final_outcome}"
    );
    let final_action = final_outcome["nextAction"].as_str().unwrap();
    assert!(
        final_action.contains(request_id) && final_action.contains("recorded result"),
        "{final_action}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn cli_and_mcp_track_unconfirmed_termination_without_releasing_protection() {
    assert_interrupted_composition_route(InterruptedCompositionAction::Track);
}

#[cfg(target_os = "linux")]
fn cli_and_mcp_track_passed_execution_with_deferred_cleanup() {
    assert_interrupted_composition_route(InterruptedCompositionAction::TrackDeferredCleanup);
}

#[cfg(target_os = "linux")]
fn mcp_reports_scope_hold_without_creating_an_attempt() {
    assert_interrupted_composition_route(InterruptedCompositionAction::TrackDeferredCleanupMcp);
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum InterruptedCompositionAction {
    Retry,
    Pause,
    Track,
    TrackDeferredCleanup,
    TrackDeferredCleanupMcp,
}

#[cfg(target_os = "linux")]
fn assert_interrupted_composition_route(action: InterruptedCompositionAction) {
    use cockpit_verification::{CompositionAttempt, CompositionExecutionOutcome};
    use std::time::{Duration, Instant};

    let _observer_fixture = lock_process_observer_fixture();
    let root = repository();
    let cleanup_pending = matches!(
        action,
        InterruptedCompositionAction::TrackDeferredCleanup
            | InterruptedCompositionAction::TrackDeferredCleanupMcp
    );
    let track = action == InterruptedCompositionAction::Track || cleanup_pending;
    let (id, mut input) = if track {
        composition_fixture_with_command(root.path(), "sleep", &["8"])
    } else {
        composition_fixture(root.path())
    };
    if action == InterruptedCompositionAction::Retry {
        input.commands[0].input_paths.clear();
    }
    let file = tempfile::NamedTempFile::new().expect("exact composition input file");
    fs::write(file.path(), serde_json::to_vec(&input).unwrap()).unwrap();
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let command = || {
        let mut command = Command::new(binary);
        command
            .args(["work-item", "composition", "--repo"])
            .arg(root.path())
            .args(["--id", &id, "--generation", "1", "--input"])
            .arg(file.path())
            .current_dir(root.path());
        command
    };
    let mut owner = command()
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start CLI fixture");
    let store = CoordinationStore::open_read_only(
        &GitRepository::discover(root.path()).unwrap(),
        candidate_composition_runtime(),
    )
    .unwrap();
    let state = store.root().join("compositions");
    let deadline = Instant::now() + Duration::from_secs(12);
    let locked_worktree = loop {
        let supervisor = fs::read_dir(&state)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|value| value == "json")
            })
            .filter_map(|entry| fs::read(entry.path()).ok())
            .filter_map(|bytes| serde_json::from_slice::<CompositionAttempt>(&bytes).ok())
            .filter(|attempt| attempt.active_execution_node.is_some())
            .filter(|attempt| !track || attempt.active_process_group_identity.is_some())
            .filter_map(|attempt| Some((attempt.supervisor_receipt?, attempt.isolated_worktree)))
            .find(|(receipt, _)| {
                receipt.owner.process_id == owner.id()
                    && cockpit_verification::observe_composition_process_identity(
                        receipt.supervisor.process_id,
                    )
                    .as_ref()
                        == Ok(&receipt.supervisor)
            });
        if let Some((receipt, worktree)) = supervisor {
            if track {
                run_git(root.path(), &["worktree", "lock", &worktree]);
            }
            if !cleanup_pending {
                assert!(
                    Command::new("kill")
                        .args(["-TERM", &receipt.supervisor.process_id.to_string()])
                        .status()
                        .expect("interrupt the exact isolated supervisor")
                        .success()
                );
            }
            break track.then_some(worktree);
        }
        if owner.try_wait().unwrap().is_some() {
            panic!("fixture completed before the isolated supervisor could be interrupted");
        }
        if Instant::now() >= deadline {
            let _ = owner.kill();
            let _ = owner.wait();
            panic!("bounded wait for the owned CLI fixture");
        }
        std::thread::yield_now();
    };
    let interrupted = owner.wait_with_output().unwrap();
    assert!(
        interrupted.status.success(),
        "{}",
        String::from_utf8_lossy(&interrupted.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&interrupted.stdout).unwrap();
    let prior: CompositionAttempt = serde_json::from_value(response["result"].clone()).unwrap();
    let expected_execution = if cleanup_pending {
        assert_eq!(
            response["invocationStatus"]["state"],
            "execution_passed_cleanup_pending"
        );
        assert_eq!(response["invocationStatus"]["automaticRetry"], false);
        assert_eq!(
            prior.cleanup_disposition,
            cockpit_verification::CompositionCleanupDisposition::Deferred
        );
        assert!(!prior.passed);
        assert!(prior.execution_evidence_complete);
        CompositionExecutionOutcome::Passed
    } else {
        CompositionExecutionOutcome::Unknown
    };
    assert_eq!(prior.execution_outcome, expected_execution);
    assert_eq!(prior.processes_spawned, 1);
    let read_only = Command::new(binary)
        .args(["work-item", "outcome", "--repo"])
        .arg(root.path())
        .args(["--id", &id, "--json"])
        .output()
        .expect("public Outcome command");
    assert!(
        read_only.status.success(),
        "{}",
        String::from_utf8_lossy(&read_only.stderr)
    );
    let display = String::from_utf8(read_only.stdout).unwrap();
    if let Some(worktree) = locked_worktree {
        let attempt_path = fs::read_dir(&state)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .expect("durable attempt path");
        let attempt_bytes = fs::read(&attempt_path).expect("durable interrupted attempt");
        let expected_uncertainty = if cleanup_pending {
            "termination or cleanup is unconfirmed"
        } else {
            "termination is unconfirmed"
        };
        assert!(display.contains(expected_uncertainty), "{display}");
        assert!(display.contains("track-unknown-composition"), "{display}");
        assert!(
            !display.contains("coordination pause-unknown-composition"),
            "{display}"
        );
        let coordination = |action: &str| {
            let mut command = Command::new(binary);
            command
                .args(["work-item", "coordination", action, "--repo"])
                .arg(root.path())
                .args(["--id", &id, "--attempt", &prior.attempt_id]);
            command
        };
        assert!(
            !coordination("pause-unknown-composition")
                .output()
                .unwrap()
                .status
                .success()
        );
        let outcome = coordination("track-unknown-composition").output().unwrap();
        assert!(outcome.status.success(), "{outcome:?}");
        let tracked: serde_json::Value = serde_json::from_slice(&outcome.stdout).unwrap();
        assert_eq!(tracked["result"]["state"], "requested");
        let tracking_id = tracked["result"]["requestId"].as_str().unwrap();

        let mut mcp = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start MCP");
        let mut stdin = mcp.stdin.take().unwrap();
        for (request_id, name, arguments) in [
            (
                1,
                "work_item_coordination",
                serde_json::json!({"action":"track-unknown-composition",
                "workItemId":id,"attemptId":prior.attempt_id}),
            ),
            (2, "work_item_outcome", serde_json::json!({"workItemId":id})),
        ] {
            writeln!(
                stdin,
                "{}",
                serde_json::json!({"jsonrpc":"2.0","id":request_id,"method":"tools/call",
                "params":{"name":name,"arguments":arguments}})
            )
            .unwrap();
        }
        drop(stdin);
        let responses = mcp.wait_with_output().unwrap();
        assert!(
            responses.status.success(),
            "MCP must exit the interaction: {responses:?}"
        );
        let response = String::from_utf8(responses.stdout).unwrap();
        let mut responses = response
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
        let mcp_tracking = responses.next().unwrap();
        assert_eq!(mcp_tracking["result"]["isError"], false, "{mcp_tracking}");
        assert_eq!(
            mcp_tracking["result"]["structuredContent"]["result"],
            tracked["result"]
        );
        let mcp_outcome = responses.next().unwrap();
        assert_eq!(mcp_outcome["result"]["isError"], false, "{mcp_outcome}");
        assert!(
            mcp_outcome
                .to_string()
                .contains("Its termination is unconfirmed")
        );
        assert!(mcp_outcome.to_string().contains(tracking_id));

        let independent = "WI-UNRELATED-TO-COMPOSITION";
        let independent_checkout = tempfile::tempdir().expect("independent worktree parent");
        let independent_root = independent_checkout.path().join("worktree");
        run_git(
            root.path(),
            &[
                "worktree",
                "add",
                "-b",
                independent,
                independent_root.to_str().unwrap(),
                "HEAD",
            ],
        );
        attach(&independent_root).expect("attach independent linked worktree");
        start_work_item_with_options(
            &independent_root,
            independent,
            "check independent work",
            "verify independently",
            &["README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["run independent preflight".into()],
                ..Default::default()
            },
        )
        .expect("start an independent Work Item while tracking");
        let independent_contract =
            independent_root.join(format!(".ai/work-items/active/{independent}.contract.json"));
        let independent_preflight = Command::new(binary)
            .args(["preflight", "--repo"])
            .arg(&independent_root)
            .arg("--contract")
            .arg(independent_contract)
            .output()
            .unwrap();
        assert!(
            independent_preflight.status.success(),
            "{independent_preflight:?}"
        );

        if !cleanup_pending {
            for retry in [None, Some(prior.attempt_id.as_str())] {
                let mut duplicate = command();
                if let Some(attempt_id) = retry {
                    duplicate.args(["--retry-attempt", attempt_id]);
                }
                let refusal = duplicate.output().unwrap();
                assert!(!refusal.status.success(), "{refusal:?}");
                let diagnostic = String::from_utf8_lossy(&refusal.stderr);
                assert!(
                    diagnostic.contains("termination is unconfirmed"),
                    "{diagnostic}"
                );
            }
        }
        let reread = Command::new(binary)
            .args(["work-item", "outcome", "--repo"])
            .arg(root.path())
            .args(["--id", &id, "--json"])
            .output()
            .unwrap();
        assert!(reread.status.success(), "{reread:?}");
        let reread: serde_json::Value = serde_json::from_slice(&reread.stdout).unwrap();
        let collaboration = &reread["collaboration"];
        assert_eq!(
            collaboration["executionOutcome"],
            serde_json::to_value(expected_execution).unwrap()
        );
        if cleanup_pending {
            assert_eq!(collaboration["cleanupDisposition"], "deferred");
        }
        let message = collaboration["nextAction"].as_str().unwrap();
        assert!(
            message.contains(tracking_id) && message.contains("Its termination is unconfirmed"),
            "{message}"
        );
        assert_eq!(store.inspect().unwrap().requests.len(), 1);
        let count = fs::read_dir(&state)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json")
            })
            .count();
        assert_eq!(
            count, 1,
            "tracking and review must retain the one original attempt"
        );
        assert_eq!(fs::read(&attempt_path).unwrap(), attempt_bytes);
        if cleanup_pending {
            let supervisors = || {
                fs::read_dir(state.join("supervisors"))
                    .unwrap()
                    .map(|entry| {
                        let path = entry.unwrap().path();
                        (path.clone(), fs::read(path).unwrap())
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            };
            let scope_custody = || {
                fs::read_dir(store.root().join("composition-scopes").join("active"))
                    .unwrap()
                    .map(|entry| {
                        let path = entry.unwrap().path();
                        (path.clone(), fs::read(path).unwrap())
                    })
                    .collect::<std::collections::BTreeMap<_, _>>()
            };
            let before_custody = scope_custody();
            assert!(
                !before_custody.is_empty(),
                "must observe the exact existing lease"
            );
            let before_supervisors = supervisors();
            let report = if action == InterruptedCompositionAction::TrackDeferredCleanupMcp {
                let response = mcp_composition(
                    binary,
                    root.path(),
                    &id,
                    &serde_json::to_value(&input).unwrap(),
                );
                assert_eq!(response["result"]["isError"], true, "{response}");
                response["result"]["structuredContent"].clone()
            } else {
                let refusal = command().output().unwrap();
                assert!(!refusal.status.success(), "{refusal:?}");
                serde_json::from_slice(&refusal.stdout).unwrap_or_else(|error| {
                    panic!(
                        "expected structured composition scope hold: {error}; status={} stdout={} stderr={}",
                        refusal.status,
                        String::from_utf8_lossy(&refusal.stdout),
                        String::from_utf8_lossy(&refusal.stderr)
                    )
                })
            };
            assert_eq!(
                report["invocationStatus"]["state"],
                "blocked_before_execution"
            );
            assert_eq!(
                report["invocationStatus"]["reason"],
                "composition_scope_conflict"
            );
            assert_eq!(
                report["invocationStatus"]["deferredRetryReason"],
                "command_effects_outside_retry_allowlist"
            );
            assert_eq!(report["invocationStatus"]["workItemId"], id);
            assert_eq!(report["invocationStatus"]["owningWorkItemId"], id);
            assert_eq!(
                report["invocationStatus"]["owningAttemptId"],
                prior.attempt_id
            );
            assert_eq!(report["invocationStatus"]["humanActionRequired"], true);
            assert_eq!(report["invocationStatus"]["automaticRetry"], false);
            assert!(
                report.get("result").is_none(),
                "a parent refusal must not create a new attempt"
            );
            assert_eq!(
                supervisors(),
                before_supervisors,
                "must not register or launch another supervisor"
            );
            assert_eq!(
                scope_custody(),
                before_custody,
                "read-only handoff must retain the existing claim and armed marker bytes"
            );
            assert_eq!(
                fs::read_dir(&state)
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                    .count(),
                1,
                "the exact original attempt is the only durable execution"
            );
            assert_eq!(fs::read(&attempt_path).unwrap(), attempt_bytes);
        }
        run_git(root.path(), &["worktree", "unlock", &worktree]);
        return;
    }
    assert!(
        display.contains(&prior.attempt_id)
            && display.contains("--repo <REPO> --id <ID> --generation <GENERATION> --input <INPUT> --retry-attempt <ATTEMPT>"),
        "{display}"
    );
    if action == InterruptedCompositionAction::Pause {
        let refused = command()
            .args(["--retry-attempt", &prior.attempt_id])
            .output()
            .unwrap();
        assert!(!refused.status.success());
        let refusal = String::from_utf8_lossy(&refused.stderr);
        assert!(
            refusal.contains("outside the safe retry rules"),
            "{refusal}"
        );
        assert!(
            refusal.contains("coordination pause-unknown-composition"),
            "{refusal}"
        );
        assert!(
            display.contains("coordination pause-unknown-composition"),
            "{display}"
        );
        let records = || {
            fs::read_dir(&state)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                })
                .collect::<Vec<_>>()
        };
        let previous_path = records().pop().expect("original receipt path");
        let previous_bytes = fs::read(&previous_path).unwrap();
        let registrations = || {
            fs::read_dir(state.join("supervisors"))
                .unwrap()
                .map(|entry| fs::read(entry.unwrap().path()).unwrap())
                .collect::<Vec<_>>()
        };
        let previous_registrations = registrations();
        assert_eq!(previous_registrations.len(), 1);

        let parked = Command::new(binary)
            .args([
                "work-item",
                "coordination",
                "pause-unknown-composition",
                "--repo",
            ])
            .arg(root.path())
            .args(["--id", &id, "--attempt", &prior.attempt_id])
            .output()
            .unwrap();
        assert!(
            parked.status.success(),
            "{}",
            String::from_utf8_lossy(&parked.stderr)
        );
        let parked: serde_json::Value = serde_json::from_slice(&parked.stdout).unwrap();
        let request = &parked["result"];
        let request_id = request["requestId"].as_str().expect("durable pause ID");
        assert_eq!(request["state"], "safely_paused");
        assert_eq!(request["targetGeneration"], 1);

        let mut mcp = Command::new(binary)
            .args(["mcp", "--repo"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("MCP Runtime");
        let mut stdin = mcp.stdin.take().unwrap();
        writeln!(stdin, "{}", serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"work_item_coordination","arguments":{"action":"pause-unknown-composition",
            "workItemId":id,"attemptId":prior.attempt_id}}})).unwrap();
        drop(stdin);
        let response = mcp.wait_with_output().unwrap();
        let response: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(response["result"]["isError"], false, "{response}");
        assert_eq!(response["result"]["structuredContent"]["result"], *request);
        assert_eq!(
            store.inspect().unwrap().requests.len(),
            1,
            "pause replay is idempotent"
        );

        let reread = Command::new(binary)
            .args(["work-item", "outcome", "--repo"])
            .arg(root.path())
            .args(["--id", &id, "--json"])
            .output()
            .expect("reopen Outcome");
        assert!(
            reread.status.success(),
            "{}",
            String::from_utf8_lossy(&reread.stderr)
        );
        let outcome = String::from_utf8(reread.stdout).unwrap();
        assert!(
            outcome.contains(&prior.attempt_id)
                && outcome.contains(&format!("safely paused under request {request_id}"))
                && outcome.contains("remains unknown"),
            "{outcome}"
        );
        let blocked = command()
            .args(["--retry-attempt", &prior.attempt_id])
            .output()
            .unwrap();
        assert!(!blocked.status.success());
        assert!(String::from_utf8_lossy(&blocked.stderr).contains("coordination_safely_paused"));
        let resumed = Command::new(binary)
            .args(["work-item", "coordination", "resume", "--repo"])
            .arg(root.path())
            .args(["--id", &id, "--generation", "1"])
            .output()
            .unwrap();
        assert!(
            resumed.status.success(),
            "{}",
            String::from_utf8_lossy(&resumed.stderr)
        );
        let no_blind_restart = command().output().unwrap();
        assert!(!no_blind_restart.status.success());
        assert!(String::from_utf8_lossy(&no_blind_restart.stderr).contains("unknown result"));
        assert_eq!(records(), vec![previous_path.clone()]);
        assert_eq!(fs::read(previous_path).unwrap(), previous_bytes);
        assert_eq!(registrations(), previous_registrations);
        return;
    }
    let retry = command()
        .args(["--retry-attempt", &prior.attempt_id])
        .output()
        .unwrap();
    assert!(
        retry.status.success(),
        "{}",
        String::from_utf8_lossy(&retry.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&retry.stdout).unwrap();
    let next: CompositionAttempt = serde_json::from_value(response["result"].clone()).unwrap();
    assert!(next.is_coherent_successful_terminal(), "{next:#?}");
    assert_eq!(next.processes_spawned, 1);
    assert_ne!(prior.attempt_id, next.attempt_id);

    let mut mcp = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("MCP Runtime");
    let mut stdin = mcp.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"work_item_composition","arguments":{"workItemId":id,"generation":1,
        "input":input,"retryAttempt":prior.attempt_id}}})
    )
    .unwrap();
    drop(stdin);
    let output = mcp.wait_with_output().unwrap();
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["result"]["isError"], true, "{result}");
    assert!(result.to_string().contains("no longer current"), "{result}");
    assert_eq!(
        fs::read_dir(state)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .count(),
        2
    );
}

fn mcp_composition(
    binary: &str,
    repo: &Path,
    id: &str,
    input: &serde_json::Value,
) -> serde_json::Value {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "work_item_composition",
            "arguments": {"workItemId": id, "generation": 1, "input": input}
        }
    });
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(repo)
        .current_dir(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("MCP composition Runtime");
    let mut bytes = serde_json::to_vec(&request).expect("MCP request JSON");
    bytes.push(b'\n');
    child
        .stdin
        .as_mut()
        .expect("MCP stdin")
        .write_all(&bytes)
        .expect("write MCP composition request");
    let output = child.wait_with_output().expect("MCP composition response");
    assert!(
        output.status.success(),
        "MCP composition process failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("MCP composition JSON-RPC response")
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

fn cli_outcome(binary: &str, repo: &Path, id: &str) -> serde_json::Value {
    let output = Command::new(binary)
        .args(["work-item", "outcome", "--id", id, "--json", "--repo"])
        .arg(repo)
        .current_dir(repo)
        .output()
        .expect("CLI outcome");
    assert!(
        output.status.success(),
        "CLI outcome stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI Outcome JSON")
}

fn cli_handoff(binary: &str, repo: &Path, id: &str, language: &str, view: &str) -> String {
    let output = Command::new(binary)
        .args(["work-item", "outcome", "--id", id, "--view", view, "--repo"])
        .arg(repo)
        .env("AI_COCKPIT_LANGUAGE", language)
        .current_dir(repo)
        .output()
        .expect("CLI human outcome");
    assert!(
        output.status.success(),
        "language={language}, view={view}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("CLI human outcome UTF-8")
}

fn mcp_stdio_response(
    binary: &str,
    repo: &Path,
    id: &str,
    language: &str,
    view: &str,
) -> serde_json::Value {
    mcp_stdio_responses(binary, repo, id, &[(language, view)])
        .pop()
        .expect("one MCP JSON-RPC response")
}

fn mcp_stdio_responses(
    binary: &str,
    repo: &Path,
    id: &str,
    requests: &[(&str, &str)],
) -> Vec<serde_json::Value> {
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(repo)
        .current_dir(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("MCP stdio server");
    let mut stdin = child.stdin.take().expect("MCP stdin");
    for (index, (language, view)) in requests.iter().enumerate() {
        let request = serde_json::json!({
            "jsonrpc": "2.0",
            "id": index + 1,
            "method": "tools/call",
            "params": {
                "name": "work_item_outcome",
                "arguments": {
                    "workItemId": id,
                    "language": language,
                    "view": view
                }
            }
        });
        serde_json::to_writer(&mut stdin, &request).expect("MCP request JSON");
        stdin.write_all(b"\n").expect("MCP request delimiter");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("MCP responses");
    assert!(
        output.status.success(),
        "MCP stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let responses = std::str::from_utf8(&output.stdout)
        .expect("MCP response UTF-8")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("MCP JSON-RPC response"))
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), requests.len(), "MCP response count");
    for (index, response) in responses.iter().enumerate() {
        assert_eq!(response["id"], index + 1, "MCP response identity");
    }
    responses
}

fn expected_language(language: &str) -> &str {
    match language {
        "zh-CN" => "zh",
        "ja" => "ja",
        _ => "en",
    }
}

fn normalized_handoff(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

#[cfg(not(target_os = "macos"))]
fn redacted_diagnostic_json(value: &serde_json::Value) -> String {
    fn redact_sensitive_fields(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                for (key, value) in fields.iter_mut() {
                    let normalized_key = key.to_ascii_lowercase();
                    if normalized_key.contains("environment")
                        || normalized_key.contains("credential")
                        || normalized_key.contains("secret")
                        || matches!(
                            normalized_key.as_str(),
                            "authorization" | "linuxbootid" | "password" | "token"
                        )
                    {
                        *value = serde_json::Value::String("[redacted]".into());
                    } else {
                        redact_sensitive_fields(value);
                    }
                }
            }
            serde_json::Value::Array(values) => {
                for value in values {
                    redact_sensitive_fields(value);
                }
            }
            _ => {}
        }
    }

    let mut redacted = value.clone();
    redact_sensitive_fields(&mut redacted);
    serde_json::to_string_pretty(&redacted)
        .unwrap_or_else(|error| format!("<diagnostic serialization failed: {error}>"))
}

fn expected_headings(language: &str, view: &str) -> Vec<&'static str> {
    match (expected_language(language), view) {
        ("en", "summary") => vec![
            "Result",
            "Key changes",
            "Remaining uncertainty",
            "Human next step",
        ],
        ("zh", "summary") => vec!["结果", "关键变化", "剩余不确定性", "人的下一步"],
        ("ja", "summary") => vec!["結果", "主な変更", "残る不確実性", "人間の次のアクション"],
        ("en", "full") => vec![
            "Task Result",
            "What was completed",
            "Problems found",
            "Stops triggered",
            "Unknowns",
            "Human decisions",
            "Verification",
            "Impact",
            "Next action",
            "Evidence",
        ],
        ("zh", "full") => vec![
            "结果",
            "已完成",
            "发现的问题",
            "触发的停止",
            "未知项",
            "人工决定",
            "验证",
            "影响",
            "下一步",
            "证据",
        ],
        ("ja", "full") => vec![
            "結果",
            "完了したこと",
            "発見された問題",
            "発動した停止",
            "不明点",
            "人間の判断",
            "検証",
            "影響",
            "次のアクション",
            "証拠",
        ],
        (_, _) => unreachable!("unsupported view: {view}"),
    }
}

fn required_fragments(language: &str) -> [&'static str; 2] {
    match expected_language(language) {
        "zh" => ["验证证据有效", "验证证据"],
        "ja" => ["検証 evidence は有効", "検証 evidence"],
        _ => ["Verification evidence is valid", "Verification evidence"],
    }
}

fn assert_outcome_semantics_equal(
    cli_outcome: &serde_json::Value,
    mcp_outcome: &serde_json::Value,
    work_item_id: &str,
) {
    assert_eq!(cli_outcome, mcp_outcome, "CLI/MCP Outcome objects diverged");
    assert_eq!(cli_outcome["workItemId"], work_item_id);
    assert_eq!(cli_outcome["collaboration"]["schemaVersion"], 2);
    assert_eq!(cli_outcome["collaboration"]["executionOutcome"], "unknown");
    assert_eq!(
        cli_outcome["collaboration"]["executionEvidenceComplete"],
        false
    );
    assert_eq!(
        cli_outcome["collaboration"]["cleanupDisposition"],
        "unknown"
    );
    for field in [
        "state",
        "decisionState",
        "unknowns",
        "governanceReasons",
        "finalization",
    ] {
        assert_eq!(
            cli_outcome[field], mcp_outcome[field],
            "CLI/MCP semantic field diverged: {field}"
        );
    }
    assert!(
        cli_outcome["unknowns"]
            .as_array()
            .is_some_and(|unknowns| !unknowns.is_empty()),
        "fixture must expose at least one explicit unknown"
    );
    #[cfg(target_os = "macos")]
    assert_eq!(
        cli_outcome["governanceReasons"],
        serde_json::json!(["unmanaged_descendant_closure_unproved"]),
        "Mac fixture must preserve the unmanaged-descendant proof boundary: {cli_outcome}"
    );
    #[cfg(not(target_os = "macos"))]
    assert!(
        cli_outcome["governanceReasons"].is_null()
            || cli_outcome["governanceReasons"]
                .as_array()
                .is_some_and(Vec::is_empty),
        "fixture must not expose stale governance reasons after pre-verification controls: {cli_outcome}"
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
}

#[test]
fn cli_and_mcp_composition_share_exact_runtime_supervisor_and_outcomes() {
    #[cfg(target_os = "linux")]
    let process_observer_guard = lock_process_observer_fixture();

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let repository = repository();
    let (work_item_id, input) = composition_fixture(repository.path());
    let valid_input = serde_json::to_value(&input).expect("composition input JSON");

    let mut blocked_input = input.clone();
    blocked_input.commands[0].program = "false".into();
    blocked_input.identity.command_digest = composition_commands_digest(&blocked_input.commands);
    let blocked_json = serde_json::to_value(blocked_input).expect("blocked input JSON");
    let cli_blocked = cli_composition(binary, repository.path(), &work_item_id, &blocked_json);
    assert!(!cli_blocked.status.success());
    let cli_blocked_error = String::from_utf8_lossy(&cli_blocked.stderr);
    assert!(
        cli_blocked_error.contains("required_check_identity_mismatch"),
        "CLI must reject the same unadmitted command before starting a supervisor: {cli_blocked_error}"
    );
    let mcp_blocked = mcp_composition(binary, repository.path(), &work_item_id, &blocked_json);
    assert_eq!(mcp_blocked["result"]["isError"], true);
    assert!(
        mcp_blocked["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("required_check_identity_mismatch"),
        "MCP must preserve the same admission blocker: {mcp_blocked}"
    );

    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let cli_output = cli_composition(binary, repository.path(), &work_item_id, &valid_input);
        assert!(!cli_output.status.success());
        assert!(
            cli_output.stdout.is_empty(),
            "unsupported native supervision cannot report a completed attempt"
        );
        assert!(
            String::from_utf8_lossy(&cli_output.stderr)
                .contains("full-owned-descendant supervision is unsupported"),
            "Unsupported CLI backend must reject full descendant supervision before spawning: {}",
            String::from_utf8_lossy(&cli_output.stderr)
        );
        let mcp_output = mcp_composition(binary, repository.path(), &work_item_id, &valid_input);
        assert_eq!(mcp_output["result"]["isError"], true);
        assert!(
            mcp_output["result"].get("structuredContent").is_none(),
            "unsupported native supervision cannot return a structured execution result"
        );
        assert!(
            mcp_output["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .contains("full-owned-descendant supervision is unsupported"),
            "Unsupported MCP backend must preserve the same safety refusal: {mcp_output}"
        );
    }

    #[cfg(any(not(unix), target_os = "linux"))]
    {
        let candidate = candidate_composition_runtime();
        let cli_output = cli_composition(binary, repository.path(), &work_item_id, &valid_input);
        assert!(
            cli_output.status.success(),
            "CLI composition failed: {}",
            String::from_utf8_lossy(&cli_output.stderr)
        );
        let cli_json: serde_json::Value =
            serde_json::from_slice(&cli_output.stdout).expect("CLI composition JSON");
        let cli_attempt = &cli_json["result"];

        let mcp_output = mcp_composition(binary, repository.path(), &work_item_id, &valid_input);
        assert_eq!(
            mcp_output["result"]["isError"],
            false,
            "MCP composition returned an error before producing an attempt.\nCLI attempt:\n{}\nMCP result:\n{}",
            redacted_diagnostic_json(cli_attempt),
            redacted_diagnostic_json(&mcp_output["result"])
        );
        let mcp_attempt = &mcp_output["result"]["structuredContent"]["result"];

        let cli_diagnostics = redacted_diagnostic_json(cli_attempt);
        let mcp_diagnostics = redacted_diagnostic_json(mcp_attempt);
        let failure_diagnostics = format!(
            "CLI failure reason: {}\nCLI attempt:\n{}\nMCP failure reason: {}\nMCP attempt:\n{}",
            redacted_diagnostic_json(&cli_attempt["failure"]),
            cli_diagnostics,
            redacted_diagnostic_json(&mcp_attempt["failure"]),
            mcp_diagnostics
        );
        assert_eq!(
            cli_attempt["passed"], true,
            "CLI composition attempt failed. Full CLI/MCP diagnostics:\n{failure_diagnostics}"
        );
        assert_eq!(
            mcp_attempt["passed"], true,
            "MCP composition attempt failed. Full CLI/MCP diagnostics:\n{failure_diagnostics}"
        );
        assert_eq!(cli_attempt["executionOutcome"], "passed");
        assert_eq!(cli_attempt["cleanupDisposition"], "cleaned");
        assert_eq!(cli_attempt["processesSpawned"], 1);
        let cli_receipt = &cli_attempt["supervisorReceipt"];
        assert_eq!(cli_receipt["runtimeVersion"], candidate.runtime_version);
        assert_eq!(
            cli_receipt["runtimeDigest"],
            candidate.runtime_digest.to_string()
        );
        assert_ne!(
            cli_receipt["supervisor"]["processId"], cli_receipt["owner"]["processId"],
            "the supervisor must be a distinct exact Runtime process"
        );
        let expected_backend = if cfg!(target_os = "linux") {
            "linux_subreaper"
        } else {
            "windows_process_group"
        };
        assert_eq!(cli_receipt["backend"], expected_backend);
        assert_eq!(
            cli_receipt["descendantsReapedToEchild"],
            cfg!(target_os = "linux")
        );
        assert_eq!(
            mcp_attempt["supervisorReceipt"]["backend"],
            expected_backend
        );
        assert_eq!(
            mcp_attempt["supervisorReceipt"]["descendantsReapedToEchild"],
            cfg!(target_os = "linux")
        );
        assert_eq!(
            mcp_attempt["executionOutcome"],
            cli_attempt["executionOutcome"]
        );
        assert_eq!(
            mcp_attempt["cleanupDisposition"],
            cli_attempt["cleanupDisposition"]
        );
        assert_eq!(
            mcp_attempt["supervisorReceipt"]["runtimeVersion"],
            candidate.runtime_version
        );
        assert_eq!(
            mcp_attempt["supervisorReceipt"]["runtimeDigest"],
            candidate.runtime_digest.to_string()
        );
        assert_eq!(
            mcp_attempt["processesSpawned"],
            if cfg!(unix) { 0 } else { 1 },
            "the second exact CLI/MCP action should share the durable reusable result where supported"
        );
        assert!(mcp_output["result"]["structuredContent"]["projection"].is_object());
    }

    #[cfg(target_os = "linux")]
    {
        drop(process_observer_guard);
        cli_and_mcp_track_passed_execution_with_deferred_cleanup();
        mcp_reports_scope_hold_without_creating_an_attempt();
    }
}

#[test]
fn collaboration_matrix_fixture_preserves_outcome_semantics_through_cli_and_mcp_stdio() {
    #[cfg(target_os = "linux")]
    let _process_observer_guard = lock_process_observer_fixture();

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let work_item_id = "WI-COLLABORATION-MATRIX";
    let repository = repository();

    run_json(binary, repository.path(), &["attach"]);
    run_json(
        binary,
        repository.path(),
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            work_item_id,
            "--intent",
            "prove CLI and MCP preserve one repository-bound Outcome",
            "--goal",
            "exercise summary/full and en/zh-CN/ja through production entrypoints",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: compare status, unknowns, reasons, actions, and human handoff",
            "--required-evidence",
            "verification",
        ],
    );
    common::plan(binary, repository.path(), work_item_id);
    run_json(
        binary,
        repository.path(),
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{work_item_id}.contract.json"),
        ],
    );
    run_json(
        binary,
        repository.path(),
        &["checkpoint", "--id", work_item_id],
    );
    let controls_path = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls_path.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
                    "locator": "collaboration_matrix_fixture_preserves_outcome_semantics_through_cli_and_mcp_stdio",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["crates/cockpit-cli/tests/collaboration_scenario_matrix.rs"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls JSON");
    run_json(
        binary,
        repository.path(),
        &[
            "work-item",
            "controls",
            "--id",
            work_item_id,
            "--input",
            controls_path.path().to_str().expect("controls path"),
        ],
    );
    run_json(
        binary,
        repository.path(),
        &["verify", "--work-item", work_item_id, "--command", "true"],
    );

    let cli_outcome = cli_outcome(binary, repository.path(), work_item_id);
    for language in ["en", "zh-CN", "ja"] {
        for view in ["summary", "full"] {
            let cli_handoff = cli_handoff(binary, repository.path(), work_item_id, language, view);
            let mcp_response =
                mcp_stdio_response(binary, repository.path(), work_item_id, language, view);
            assert_eq!(mcp_response["result"]["isError"], false);
            let structured = &mcp_response["result"]["structuredContent"];
            let mcp_outcome = &structured["outcome"];
            assert_outcome_semantics_equal(&cli_outcome, mcp_outcome, work_item_id);
            assert_eq!(structured["language"], expected_language(language));

            let mcp_handoff = structured["humanHandoff"]
                .as_str()
                .expect("MCP structured human handoff");
            assert_eq!(
                mcp_response["result"]["content"][0]["text"], mcp_handoff,
                "MCP content and structured human handoff diverged"
            );
            assert_eq!(
                normalized_handoff(&cli_handoff),
                normalized_handoff(mcp_handoff),
                "CLI and MCP stdio human handoffs diverged for language={language}, view={view}"
            );
            assert!(cli_handoff.starts_with("Outcome:"));
            for heading in expected_headings(language, view) {
                assert!(
                    cli_handoff.contains(heading),
                    "language={language}, view={view}, missing heading {heading:?}: {cli_handoff}"
                );
            }
            for fragment in required_fragments(language) {
                assert!(
                    cli_handoff.contains(fragment),
                    "language={language}, view={view}, missing semantic fragment {fragment:?}: {cli_handoff}"
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum FinalizationCase {
    Retained,
    RetainedProtected,
    Deleted,
    Abandoned,
    Corrupt,
    IdentityMismatch,
    CleanupPending,
}

impl FinalizationCase {
    fn slug(self) -> &'static str {
        match self {
            Self::Retained => "RETAINED",
            Self::RetainedProtected => "RETAINED-PROTECTED",
            Self::Deleted => "DELETED",
            Self::Abandoned => "ABANDONED",
            Self::Corrupt => "CORRUPT",
            Self::IdentityMismatch => "IDENTITY-MISMATCH",
            Self::CleanupPending => "CLEANUP-PENDING",
        }
    }

    fn expected_observation_state(self) -> &'static str {
        match self {
            Self::Retained | Self::RetainedProtected => "verified_retained",
            Self::Deleted => "verified_deleted",
            Self::Abandoned => "verified_abandoned",
            Self::Corrupt => "record_corrupt",
            Self::IdentityMismatch => "identity_mismatch",
            Self::CleanupPending => "cleanup_pending",
        }
    }

    fn expected_next_action(self) -> &'static str {
        match self {
            Self::RetainedProtected => "preserve_historical_evidence",
            Self::Retained | Self::Deleted | Self::Abandoned => "record_close_decision",
            Self::Corrupt | Self::IdentityMismatch => "inspect_recovery_conditions",
            Self::CleanupPending => "verify_finalization_receipt",
        }
    }

    fn disposition(self) -> &'static str {
        match self {
            Self::Retained | Self::RetainedProtected => "retained",
            Self::Deleted | Self::CleanupPending | Self::IdentityMismatch => "deleted",
            Self::Abandoned => "abandoned",
            Self::Corrupt => "deleted",
        }
    }
}

struct FinalizationFixture {
    repository: tempfile::TempDir,
    work_item_id: String,
}

fn git_text(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output UTF-8")
        .trim()
        .to_owned()
}

fn git_success(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn plan_with_context(binary: &str, repo: &Path, work_item_id: &str, context: &serde_json::Value) {
    let context_file = tempfile::NamedTempFile::new().expect("resource context file");
    fs::write(
        context_file.path(),
        serde_json::to_vec_pretty(context).expect("resource context JSON"),
    )
    .expect("write resource context");
    let context_path = context_file.path().to_string_lossy().into_owned();
    run_json(
        binary,
        repo,
        &[
            "work-item",
            "finalize-plan",
            "--id",
            work_item_id,
            "--input",
            &context_path,
        ],
    );
}

fn runtime_digest(binary: &str) -> String {
    let bytes = fs::read(binary).expect("runtime binary");
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn finalization_receipt(
    binary: &str,
    repo: &Path,
    work_item_id: &str,
    context: &serde_json::Value,
    case: FinalizationCase,
) -> serde_json::Value {
    let status = run_json(binary, repo, &["status"]);
    let repository_id = status["repositoryId"]
        .as_str()
        .expect("repository identity")
        .to_owned();
    let contract_path = repo
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract_bytes = fs::read(&contract_path).expect("archived Contract");
    let contract: serde_json::Value =
        serde_json::from_slice(&contract_bytes).expect("archived Contract JSON");
    let branch = context["branch"].as_str().expect("context branch");
    let worktree = context["worktree"].as_str().expect("context worktree");
    let base_branch = context["baseBranch"].as_str().expect("context base branch");
    let base_remote = context["baseRemote"].as_str().expect("context base remote");
    let pull_request = context["pullRequest"].as_str().expect("context PR");
    let head_revision = format!("head-{}", case.slug().to_lowercase());
    let abandoned = matches!(case, FinalizationCase::Abandoned);
    let receipt = serde_json::json!({
        "schemaVersion": 1,
        "receiptId": format!("receipt-{work_item_id}-{}", case.slug()),
        "operationId": format!("operation-{work_item_id}-{}", case.slug()),
        "repositoryId": repository_id,
        "workItemId": work_item_id,
        "runtimeVersion": env!("CARGO_PKG_VERSION"),
        "runtimeDigest": runtime_digest(binary),
        "provider": context["provider"],
        "pullRequest": {
            "number": 1,
            "url": pull_request,
            "headRevision": head_revision,
            "baseBranch": base_branch,
            "baseRemote": base_remote,
            "baseRevision": contract["baseRevision"],
            "mergeCommit": if abandoned { serde_json::Value::Null } else { serde_json::json!("merge-test") }
        },
        "branch": {
            "name": branch,
            "remote": base_remote,
            "headRevision": format!("head-{}", case.slug().to_lowercase())
        },
        "worktree": {
            "worktreeId": format!("wt-{work_item_id}"),
            "path": worktree,
            "branch": branch,
            "headRevision": format!("head-{}", case.slug().to_lowercase())
        },
        "before": {
            "pullRequest": if abandoned { "unmerged" } else { "merged" },
            "branch": "present",
            "worktree": "clean"
        },
        "after": {
            "pullRequest": if abandoned { "unmerged" } else { "merged" },
            "branch": match case {
                FinalizationCase::Retained => "present",
                FinalizationCase::RetainedProtected => "protected",
                _ => "deleted",
            },
            "worktree": if matches!(case, FinalizationCase::Retained | FinalizationCase::RetainedProtected) { "clean" } else { "removed" }
        },
        "result": {
            "disposition": case.disposition(),
            "failureCodes": if abandoned { vec!["unmerged_pull_request"] } else { Vec::<&str>::new() },
            "unknownCodes": []
        },
        "actor": "human:test",
        "authoritySource": "test-policy",
        "reason": "controlled collaboration matrix fixture",
        "timestamp": "2026-08-23T00:00:00Z",
        "contractDigest": format!("sha256:{}", hex::encode(Sha256::digest(&contract_bytes))),
        "resourceContext": context
    });
    if matches!(case, FinalizationCase::IdentityMismatch) {
        let mut mismatched = receipt.clone();
        mismatched["repositoryId"] = format!("sha256:{}", "b".repeat(64)).into();
        return mismatched;
    }
    receipt
}

fn observe_finalization<T>(
    case: FinalizationCase,
    operation: &'static str,
    run: impl FnOnce() -> T,
) -> T {
    #[cfg(target_os = "linux")]
    let mark = |phase: &str| {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "COCKPIT_FINALIZATION:{}:{operation}:{phase}",
            case.slug()
        );
        let _ = stderr.flush();
    };
    #[cfg(not(target_os = "linux"))]
    let mark = |_: &str| {
        let _ = (case, operation);
    };
    mark("begin");
    let result = run();
    mark("end");
    result
}

#[cfg(target_os = "linux")]
#[test]
fn finalization_diagnostic_is_visible_before_libtest_operation_completes() {
    use std::io::{BufRead, BufReader, Read};
    const CHILD: &str = "COCKPIT_TEST_FINALIZATION_DIAGNOSTIC_CHILD";
    if std::env::var_os(CHILD).is_some() {
        observe_finalization(FinalizationCase::Retained, "mcp_outcomes", || {
            let mut release = [0];
            std::io::stdin().read_exact(&mut release).unwrap();
            assert_eq!(release, [1]);
        });
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "finalization_diagnostic_is_visible_before_libtest_operation_completes",
        ])
        .env(CHILD, "1")
        .env_remove("RUST_TEST_NOCAPTURE")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let stream = child.stderr.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        let _ = stream.read_line(&mut line);
        let _ = send.send(line);
    });
    let marker = receive.recv_timeout(std::time::Duration::from_secs(5));
    let verified = marker.as_deref() == Ok("COCKPIT_FINALIZATION:RETAINED:mcp_outcomes:begin\n");
    if verified {
        child.stdin.take().unwrap().write_all(&[1]).unwrap();
    } else {
        let _ = child.kill();
    }
    let result = child.wait().unwrap();
    reader.join().unwrap();
    assert!(
        verified,
        "diagnostic hidden until test completion: {marker:?}"
    );
    assert!(result.success());
}

fn finalization_fixture(binary: &str, case: FinalizationCase) -> FinalizationFixture {
    let repository = observe_finalization(case, "fixture_git", repository);
    let root = repository.path();
    let work_item_id = format!("WI-COLLAB-FINALIZATION-{}", case.slug());
    fs::write(
        root.join("README.md"),
        "collaboration finalization fixture\n",
    )
    .expect("fixture README");
    git_success(root, &["config", "user.email", "tests@example.invalid"]);
    git_success(root, &["config", "user.name", "AI Cockpit Tests"]);
    git_success(root, &["add", "README.md"]);
    git_success(root, &["commit", "-q", "-m", "fixture base"]);
    let cli = |operation, args: &[&str]| {
        observe_finalization(case, operation, || run_json(binary, root, args))
    };
    cli("attach", &["attach"]);
    cli(
        "start",
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            &work_item_id,
            "--intent",
            "exercise a real CLI and MCP finalization observation",
            "--goal",
            "keep typed next_action stable across views and locales",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
        ],
    );

    let current_branch = git_text(root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let cleanup_pending = matches!(case, FinalizationCase::CleanupPending);
    let context = if cleanup_pending {
        serde_json::json!({
            "branch": current_branch,
            "worktree": root.to_string_lossy(),
            "baseBranch": "main",
            "baseRemote": "origin",
            "provider": "github",
            "pullRequest": "https://github.com/example/ai-cockpit/pull/798"
        })
    } else {
        serde_json::json!({
            "branch": format!("feature/{work_item_id}"),
            "worktree": format!("/tmp/removed-{work_item_id}"),
            "baseBranch": "main",
            "baseRemote": "origin",
            "provider": "github",
            "pullRequest": "https://github.com/example/ai-cockpit/pull/798"
        })
    };
    observe_finalization(case, "plan", || {
        plan_with_context(binary, root, &work_item_id, &context)
    });
    cli(
        "preflight",
        &[
            "preflight",
            "--contract",
            &format!(".ai/work-items/active/{work_item_id}.contract.json"),
        ],
    );
    cli("checkpoint", &["checkpoint", "--id", &work_item_id]);
    run_json(
        binary,
        root,
        &["verify", "--work-item", &work_item_id, "--command", "true"],
    );
    cli("finish", &["finish", "--id", &work_item_id]);
    cli("archive", &["archive", "--id", &work_item_id]);

    let receipt = observe_finalization(case, "receipt", || {
        finalization_receipt(binary, root, &work_item_id, &context, case)
    });
    let receipt_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.finalize.json"));
    if matches!(case, FinalizationCase::Corrupt) {
        fs::write(receipt_path, b"{ this is not a finalization receipt").expect("corrupt fixture");
    } else if matches!(
        case,
        FinalizationCase::IdentityMismatch | FinalizationCase::CleanupPending
    ) {
        fs::write(
            receipt_path,
            serde_json::to_vec_pretty(&receipt).expect("non-terminal receipt JSON"),
        )
        .expect("write non-terminal finalization fixture");
    } else {
        let receipt_file = tempfile::NamedTempFile::new().expect("receipt fixture");
        fs::write(
            receipt_file.path(),
            serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
        )
        .expect("write receipt fixture");
        cli(
            "finalize",
            &[
                "work-item",
                "finalize",
                "--id",
                &work_item_id,
                "--input",
                &receipt_file.path().to_string_lossy(),
            ],
        );
    }
    FinalizationFixture {
        repository,
        work_item_id,
    }
}

fn cli_machine_outcome(
    binary: &str,
    repo: &Path,
    work_item_id: &str,
    language: &str,
    view: &str,
) -> serde_json::Value {
    let output = Command::new(binary)
        .args([
            "work-item",
            "outcome",
            "--id",
            work_item_id,
            "--json",
            "--view",
            view,
            "--repo",
        ])
        .arg(repo)
        .env("AI_COCKPIT_LANGUAGE", language)
        .current_dir(repo)
        .output()
        .expect("CLI machine outcome");
    assert!(
        output.status.success(),
        "language={language}, view={view}, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI machine Outcome JSON")
}

fn assert_typed_finalization(
    outcome: &serde_json::Value,
    work_item_id: &str,
    case: FinalizationCase,
    retained_reference: Option<&str>,
) {
    assert_eq!(outcome["workItemId"], work_item_id);
    let finalization = &outcome["finalization"];
    assert_eq!(
        finalization["observationState"],
        case.expected_observation_state(),
        "unexpected typed finalization state for {case:?}: {outcome}"
    );
    assert_eq!(
        finalization["nextAction"]["id"],
        case.expected_next_action(),
        "unexpected typed next_action for {case:?}: {outcome}"
    );
    assert!(
        finalization["nextAction"]["authorization"].is_string(),
        "typed next_action must retain authorization: {outcome}"
    );
    assert!(
        finalization["nextAction"]["safety"].is_string(),
        "typed next_action must retain safety: {outcome}"
    );
    let action = &finalization["nextAction"];
    match case {
        FinalizationCase::Retained => {
            assert_eq!(action["authorization"], "human_required");
            assert_eq!(action["safety"], "human_decision_only");
            assert_eq!(
                action["evidenceRefs"],
                serde_json::json!([retained_reference.expect("exact verified receipt citation")])
            );
            assert!(action["argv"].is_null(), "human decision cannot auto-run");
        }
        FinalizationCase::RetainedProtected => {
            assert_eq!(action["authorization"], "none");
            assert_eq!(action["safety"], "stop_and_preserve_evidence");
            assert!(action["argv"].is_null(), "protected branch cannot auto-run");
            assert!(
                !action["evidenceRefs"]
                    .as_array()
                    .is_some_and(|refs| !refs.is_empty()),
                "protected branch cannot produce a close citation"
            );
        }
        _ => {}
    }
}

#[test]
fn finalization_cases_keep_typed_next_action_equal_across_cli_mcp_views_and_locales() {
    #[cfg(target_os = "linux")]
    let _process_observer_guard = lock_process_observer_fixture();

    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    for case in [
        FinalizationCase::Retained,
        FinalizationCase::RetainedProtected,
        FinalizationCase::Deleted,
        FinalizationCase::Abandoned,
        FinalizationCase::Corrupt,
        FinalizationCase::IdentityMismatch,
        FinalizationCase::CleanupPending,
    ] {
        let fixture = finalization_fixture(binary, case);
        let root = fixture.repository.path();
        let retained_reference = matches!(
            case,
            FinalizationCase::Retained | FinalizationCase::RetainedProtected
        )
        .then(|| {
            let verified = observe_finalization(case, "finalize_verify", || {
                run_json(
                    binary,
                    root,
                    &[
                        "work-item",
                        "finalize-verify",
                        "--id",
                        &fixture.work_item_id,
                    ],
                )
            });
            assert_eq!(verified["disposition"], "retained");
            assert_eq!(verified["receipt"]["after"]["pullRequest"], "merged");
            let expected_branch = if matches!(case, FinalizationCase::Retained) {
                "present"
            } else {
                "protected"
            };
            assert_eq!(verified["receipt"]["after"]["branch"], expected_branch);
            let digest = verified["headDigest"]
                .as_str()
                .expect("verified current digest");
            format!(
                ".ai/decisions/{}.finalize.json@{digest}",
                fixture.work_item_id
            )
        });
        let mut baseline: Option<serde_json::Value> = None;
        let requests = ["en", "zh-CN", "ja"]
            .into_iter()
            .flat_map(|language| ["summary", "full"].map(|view| (language, view)))
            .collect::<Vec<_>>();
        let responses = observe_finalization(case, "mcp_outcomes", || {
            mcp_stdio_responses(binary, root, &fixture.work_item_id, &requests)
        });
        for ((language, view), mcp_response) in requests.into_iter().zip(responses) {
            let cli_outcome = observe_finalization(case, "cli_machine_outcome", || {
                cli_machine_outcome(binary, root, &fixture.work_item_id, language, view)
            });
            assert_typed_finalization(
                &cli_outcome,
                &fixture.work_item_id,
                case,
                retained_reference.as_deref(),
            );
            if let Some(expected) = &baseline {
                assert_eq!(
                    &cli_outcome["finalization"]["nextAction"],
                    &expected["finalization"]["nextAction"],
                    "CLI typed next_action changed for {case:?}, language={language}, view={view}"
                );
                assert_eq!(
                    &cli_outcome["finalization"]["observationState"],
                    &expected["finalization"]["observationState"],
                    "CLI typed observation state changed for {case:?}, language={language}, view={view}"
                );
            } else {
                baseline = Some(cli_outcome.clone());
            }

            assert_eq!(mcp_response["result"]["isError"], false);
            let structured = &mcp_response["result"]["structuredContent"];
            let mcp_outcome = &structured["outcome"];
            assert_typed_finalization(
                mcp_outcome,
                &fixture.work_item_id,
                case,
                retained_reference.as_deref(),
            );
            assert_eq!(
                &cli_outcome["finalization"]["nextAction"],
                &mcp_outcome["finalization"]["nextAction"],
                "CLI/MCP typed next_action diverged for {case:?}, language={language}, view={view}"
            );
            assert_eq!(
                &cli_outcome["finalization"]["observationState"],
                &mcp_outcome["finalization"]["observationState"],
                "CLI/MCP typed observation state diverged for {case:?}, language={language}, view={view}"
            );

            let cli_handoff = observe_finalization(case, "cli_handoff", || {
                cli_handoff(binary, root, &fixture.work_item_id, language, view)
            });
            let mcp_handoff = structured["humanHandoff"]
                .as_str()
                .expect("MCP human handoff");
            assert_eq!(
                normalized_handoff(&cli_handoff),
                normalized_handoff(mcp_handoff),
                "CLI/MCP handoff diverged for {case:?}, language={language}, view={view}"
            );
        }
    }
}

#[test]
fn unknown_finalization_case_is_explicitly_unavailable_in_the_matrix() {
    let matrix: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/reference/collaboration-scenario-matrix.json"
    ))
    .expect("scenario matrix JSON");
    let scenario = matrix["scenarios"]
        .as_array()
        .expect("scenario list")
        .iter()
        .find(|scenario| scenario["id"] == "SCN-033")
        .expect("unknown finalization scenario");
    assert_eq!(scenario["sourceType"], "unavailable");
    assert_eq!(scenario["expected"]["result"], "unavailable");
    assert!(
        scenario["notes"]
            .as_str()
            .is_some_and(|notes| notes.contains("cannot be safely constructed")),
        "unknown case must retain explicit unavailable evidence: {scenario}"
    );
}
