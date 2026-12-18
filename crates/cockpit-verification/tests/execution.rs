use cockpit_evidence::{DiffIdentity, EvidenceContext, ReusableReceipt};
use cockpit_verification::{
    DEFAULT_EXECUTION_SECONDS, ExecutionError, MAX_ALLOWED_EXECUTION_SECONDS,
    MAX_CAPTURE_BYTES_PER_STREAM, PlannedAction, PlannedSatisfaction, ProtectedGateClass,
    VerificationCommand, VerificationReusePolicy, execute_bounded, execute_bounded_at,
    execute_bounded_with_resource_budget, execute_verification_plan_bounded,
    plan_verification_commands,
};
use std::sync::{
    Arc, Barrier,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

const NOW: i64 = 1_800_000_000;

fn digest(fill: char) -> String {
    format!("sha256:{}", fill.to_string().repeat(64))
}

fn context(command_digest: String) -> EvidenceContext {
    EvidenceContext {
        content_digest: digest('a'),
        diff: DiffIdentity {
            base_commit: "1111111111111111111111111111111111111111".into(),
            head_commit: "2222222222222222222222222222222222222222".into(),
            changed_paths_digest: digest('b'),
        },
        environment_digest: digest('c'),
        command_digest,
        scope_digest: digest('e'),
        governance_digest: digest('f'),
        toolchain_digest: digest('1'),
        policy_digest: digest('2'),
        profile_digest: digest('6'),
        stage: "task".into(),
        runner: "local".into(),
    }
}

fn receipt(node_id: &str, context: &EvidenceContext) -> ReusableReceipt {
    ReusableReceipt::new(
        node_id,
        true,
        context.clone(),
        &digest('3'),
        NOW - 60,
        NOW + 60,
    )
    .expect("valid receipt")
}

fn reusable_command(id: &str, program: &str, args: Vec<String>) -> VerificationCommand {
    VerificationCommand::new(id, program, args, VerificationReusePolicy::Reusable)
}

fn always_command(id: &str, program: &str, args: Vec<String>) -> VerificationCommand {
    VerificationCommand::new(id, program, args, VerificationReusePolicy::NeverReuse)
}

#[cfg(windows)]
#[test]
fn windows_git_version_exits_inside_owned_job() {
    let direct = std::process::Command::new("git")
        .arg("--version")
        .output()
        .expect("run direct git version control");
    assert!(direct.status.success(), "direct git version: {direct:?}");

    let command =
        always_command("git-version", "git", vec!["--version".into()]).with_timeout_seconds(15);
    let result = execute_bounded_at(vec![command], 1, NOW).expect("execute bounded git version");
    let record = &result.execution_records[0];
    assert!(record.passed, "bounded git version: {record:?}");
    assert_eq!(record.exit_code, Some(0));
}

#[cfg(windows)]
#[test]
fn windows_pinned_git_version_with_canonical_cwd_exits_inside_owned_job() {
    fn observe_io<T>(phase: &str, result: &std::io::Result<T>) {
        match result {
            Ok(_) => eprintln!("windows_git_probe_v2 phase={phase} state=ok"),
            Err(error) => {
                let code = error
                    .raw_os_error()
                    .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
                eprintln!("windows_git_probe_v2 phase={phase} state=io code={code}");
            }
        }
    }
    eprintln!("windows_git_probe_v2 phase=locate state=enter");
    let found = std::process::Command::new("where.exe").arg("git").output();
    observe_io("locate", &found);
    let found = found.expect("locate Git using the runner PATH");
    let code = found
        .status
        .code()
        .map_or_else(|| "unknown".to_owned(), |n| n.to_string());
    eprintln!("windows_git_probe_v2 phase=locate_exit state=exit code={code}");
    assert!(found.status.success(), "where git: {found:?}");
    let paths = String::from_utf8(found.stdout);
    eprintln!(
        "windows_git_probe_v2 phase=utf8 state={}",
        if paths.is_ok() { "ok" } else { "invalid" }
    );
    let paths = paths.expect("where git UTF-8 output");
    let first = paths.lines().next();
    eprintln!(
        "windows_git_probe_v2 phase=first_path state={}",
        if first.is_some() { "ok" } else { "missing" }
    );
    let executable = std::path::PathBuf::from(first.expect("Git executable path"));
    let parent = executable.parent();
    eprintln!(
        "windows_git_probe_v2 phase=parent_input state={}",
        if parent.is_some() { "ok" } else { "missing" }
    );
    eprintln!("windows_git_probe_v2 phase=git_parent state=enter");
    let pinned_parent = std::fs::canonicalize(parent.expect("Git parent"));
    observe_io("git_parent", &pinned_parent);
    let pinned_parent = pinned_parent.expect("canonical Git parent");
    let basename = executable.file_name();
    eprintln!(
        "windows_git_probe_v2 phase=basename state={}",
        if basename.is_some() { "ok" } else { "missing" }
    );
    let pinned = pinned_parent.join(basename.expect("Git file name"));
    eprintln!("windows_git_probe_v2 phase=tmp state=enter");
    let cwd = std::fs::canonicalize(std::env::temp_dir());
    observe_io("tmp", &cwd);
    let cwd = cwd.expect("canonical current directory");

    let pinned_only = always_command(
        "git-pinned",
        pinned.to_string_lossy().as_ref(),
        vec!["--version".into()],
    )
    .with_timeout_seconds(15);
    let pinned_cwd = always_command(
        "git-pinned-cwd",
        pinned.to_string_lossy().as_ref(),
        vec!["--version".into()],
    )
    .with_current_dir(cwd)
    .with_timeout_seconds(15);
    eprintln!("windows_git_probe_v2 phase=pinned_only state=enter");
    let first = execute_bounded_at(vec![pinned_only], 1, NOW);
    if first.is_err() {
        eprintln!("windows_git_probe_v2 phase=pinned_only state=executor_error");
    }
    let first = first.expect("execute pinned Git");
    if let Some(record) = first.execution_records.first() {
        eprintln!(
            "windows_git_probe_v2 phase=pinned_only state=observed spawned={} passed={} timeout={} uncertain={} code={}",
            record.spawned,
            record.passed,
            record.timed_out,
            record.cleanup_uncertainty.is_some(),
            record
                .exit_code
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string())
        );
    } else {
        eprintln!("windows_git_probe_v2 phase=pinned_only state=no_record");
    }
    eprintln!("windows_git_probe_v2 phase=pinned_cwd state=enter");
    let second = execute_bounded_at(vec![pinned_cwd], 1, NOW);
    if second.is_err() {
        eprintln!("windows_git_probe_v2 phase=pinned_cwd state=executor_error");
    }
    let second = second.expect("execute pinned Git in cwd");
    if let Some(record) = second.execution_records.first() {
        eprintln!(
            "windows_git_probe_v2 phase=pinned_cwd state=observed spawned={} passed={} timeout={} uncertain={} code={}",
            record.spawned,
            record.passed,
            record.timed_out,
            record.cleanup_uncertainty.is_some(),
            record
                .exit_code
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string())
        );
    } else {
        eprintln!("windows_git_probe_v2 phase=pinned_cwd state=no_record");
    }
    assert!(
        first.execution_records[0].passed && second.execution_records[0].passed,
        "pinned Git: {:?}; pinned Git with canonical cwd: {:?}",
        first.execution_records[0],
        second.execution_records[0]
    );
}

#[test]
fn timeout_is_bound_into_command_and_execution_receipt_identity() {
    let default = fixture_exit("timeout-default", 0, VerificationReusePolicy::NeverReuse);
    let override_command = default.clone().with_timeout_seconds(1);

    assert_eq!(default.timeout_seconds(), DEFAULT_EXECUTION_SECONDS);
    assert_eq!(override_command.timeout_seconds(), 1);
    assert_ne!(default.command_digest(), override_command.command_digest());

    let receipt = execute_bounded_at(vec![override_command], 1, NOW).expect("execute");
    assert_eq!(receipt.timeout_seconds, Some(1));
    assert_eq!(receipt.execution_records[0].timeout_seconds, 1);
    assert!(receipt.execution_records[0].deadline_ms >= receipt.execution_records[0].elapsed_ms);
}

#[test]
fn timeout_above_runtime_cap_is_rejected_before_spawn() {
    let command = fixture_exit("too-long", 0, VerificationReusePolicy::NeverReuse)
        .with_timeout_seconds(MAX_ALLOWED_EXECUTION_SECONDS + 1);

    assert!(matches!(
        execute_bounded_at(vec![command], 1, NOW),
        Err(ExecutionError::InvalidTimeout { .. })
    ));
}

#[cfg(unix)]
#[test]
fn timeout_terminates_the_process_tree_and_fails_closed() {
    let fixture = tempfile::tempdir().expect("timeout tree fixture directory");
    let ready = fixture.path().join("ready");
    let command = always_command(
        "timeout-tree",
        PROCESS_FIXTURE,
        vec![
            "wait-for-sleep".into(),
            "30".into(),
            ready.to_str().expect("UTF-8 ready path").into(),
        ],
    )
    .with_timeout_seconds(1);
    let started = std::time::Instant::now();

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute timeout");

    assert_eq!(
        std::fs::read(&ready).as_deref().ok(),
        Some(b"ready".as_slice())
    );
    assert!(!receipt.passed);
    let record = &receipt.execution_records[0];
    assert!(record.timed_out);
    assert_eq!(record.exit_code, None);
    assert!(record.elapsed_ms >= 900);
    assert!(record.stdout_hex.is_empty());
    let fixture_diagnostic = b"verification process fixture:"
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert!(
        !record.stderr_hex.contains(&fixture_diagnostic),
        "{record:?}"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn signal_termination_is_recorded_and_never_becomes_reusable_success() {
    let command = always_command(
        "signal-termination",
        PROCESS_FIXTURE,
        vec!["sigint-self".into()],
    );

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute signal termination");

    assert!(!receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    let serialized = serde_json::to_value(record).expect("serialize execution record");
    assert_eq!(serialized["terminationSignal"], 2);
    assert_eq!(record.exit_code, None);
    assert!(!record.timed_out);
}

const PROCESS_FIXTURE: &str = env!("CARGO_BIN_EXE_cockpit-verification-process-fixture");

fn fixture_exit(id: &str, code: u8, policy: VerificationReusePolicy) -> VerificationCommand {
    VerificationCommand::new(
        id,
        PROCESS_FIXTURE,
        vec!["exit".into(), code.to_string()],
        policy,
    )
}

fn diagnostic_command() -> VerificationCommand {
    always_command("diagnostic", PROCESS_FIXTURE, vec!["diagnostic".into()])
}

#[test]
fn pinned_execution_paths_do_not_change_the_logical_command_identity() {
    let first = VerificationCommand::new_pinned(
        "tests",
        "/private/staging/one",
        vec!["--internal".into()],
        "cargo",
        vec!["test".into()],
        VerificationReusePolicy::Reusable,
    );
    let second = VerificationCommand::new_pinned(
        "tests",
        "/private/staging/two",
        vec!["--different-internal".into()],
        "cargo",
        vec!["test".into()],
        VerificationReusePolicy::Reusable,
    );
    let changed_arguments = VerificationCommand::new_pinned(
        "tests",
        "/private/staging/two",
        vec!["--different-internal".into()],
        "cargo",
        vec!["clippy".into()],
        VerificationReusePolicy::Reusable,
    );

    assert_eq!(first.command_digest(), second.command_digest());
    assert_ne!(first.command_digest(), changed_arguments.command_digest());
}

#[test]
fn bounded_execution_reports_plan_and_process_telemetry() {
    let receipt = execute_bounded(
        vec![
            fixture_exit("one", 0, VerificationReusePolicy::NeverReuse),
            fixture_exit("two", 0, VerificationReusePolicy::NeverReuse),
        ],
        2,
    )
    .expect("execute");
    assert_eq!(receipt.nodes_planned, 2);
    assert_eq!(receipt.nodes_executed, 2);
    assert_eq!(receipt.processes_spawned, 2);
    assert!(
        receipt.passed,
        "failed node telemetry: {:?}",
        receipt
            .execution_records
            .iter()
            .filter(|record| !record.passed)
            .map(|record| serde_json::json!({
                "nodeId": record.node_id,
                "exitCode": record.exit_code,
                "terminationSignal": record.termination_signal,
                "timedOut": record.timed_out,
                "outputDigestPresent": receipt.results.iter().any(|result| {
                    result.node_id == record.node_id && result.output_digest.is_some()
                }),
                "stdoutTruncated": record.stdout_truncated,
                "stderrTruncated": record.stderr_truncated,
                "cleanupPhase": record.cleanup_uncertainty.as_ref().map(|value| &value.phase),
            }))
            .collect::<Vec<_>>()
    );
}

#[test]
fn execution_receipt_preserves_command_identity_exit_status_and_bounded_logs() {
    let command = diagnostic_command();
    let expected_digest = command.command_digest();

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute diagnostic");

    assert!(!receipt.passed);
    assert_eq!(receipt.execution_records.len(), 1);
    let record = &receipt.execution_records[0];
    assert_eq!(record.node_id, "diagnostic");
    assert_eq!(record.command_digest, expected_digest);
    assert_eq!(record.exit_code, Some(7));
    assert!(!record.timed_out);
    assert!(record.elapsed_ms < 5_000);
    assert!(!record.stdout_hex.is_empty());
    assert!(!record.stderr_hex.is_empty());
}

#[test]
fn resource_budget_rejects_zero_and_overweight_commands_fail_closed() {
    let zero = fixture_exit("zero", 0, VerificationReusePolicy::NeverReuse).with_resource_weight(0);
    assert!(matches!(
        execute_bounded_with_resource_budget(vec![zero], 1, 1),
        Err(ExecutionError::CommandExceedsResourceBudget(id)) if id == "zero"
    ));

    let overweight =
        fixture_exit("heavy", 0, VerificationReusePolicy::NeverReuse).with_resource_weight(2);
    assert!(matches!(
        execute_bounded_with_resource_budget(vec![overweight], 2, 1),
        Err(ExecutionError::CommandExceedsResourceBudget(id)) if id == "heavy"
    ));
}

#[test]
fn resource_budget_allows_weighted_commands_within_bound() {
    let first =
        fixture_exit("first", 0, VerificationReusePolicy::NeverReuse).with_resource_weight(2);
    let second =
        fixture_exit("second", 0, VerificationReusePolicy::NeverReuse).with_resource_weight(1);
    let result = execute_bounded_with_resource_budget(vec![first, second], 2, 2)
        .expect("weighted execution");
    assert!(result.passed);
    assert_eq!(result.processes_spawned, 2);
}

#[test]
fn single_flight_coalesces_same_repository_work_item_and_runtime_identity() {
    let coordinator = Arc::new(cockpit_verification::SingleFlightCoordinator::default());
    let key = cockpit_verification::SingleFlightKey {
        repository_id: digest('r'),
        work_item_id: "WI-SINGLE".into(),
        command_digest: digest('c'),
        runtime_digest: digest('v'),
    };
    let barrier = Arc::new(Barrier::new(3));
    let calls = Arc::new(AtomicUsize::new(0));
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..2 {
            let coordinator = Arc::clone(&coordinator);
            let key = key.clone();
            let barrier = Arc::clone(&barrier);
            let calls = Arc::clone(&calls);
            handles.push(scope.spawn(move || {
                barrier.wait();
                coordinator.execute(key, || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    Ok(execute_bounded(
                        vec![fixture_exit(
                            "check",
                            0,
                            VerificationReusePolicy::NeverReuse,
                        )],
                        1,
                    )
                    .expect("receipt"))
                })
            }));
        }
        barrier.wait();
        let first = handles.remove(0).join().expect("first").expect("result");
        let second = handles.remove(0).join().expect("second").expect("result");
        assert!(Arc::ptr_eq(&first, &second));
        assert!(first.passed);
        assert_eq!(first.processes_spawned, 1);
        assert_eq!(first.execution_records[0].exit_code, Some(0));
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(coordinator.active_count().expect("count"), 0);
}

#[test]
fn single_flight_rejects_unbound_repository_identity() {
    let coordinator = cockpit_verification::SingleFlightCoordinator::default();
    let key = cockpit_verification::SingleFlightKey {
        repository_id: String::new(),
        work_item_id: "WI-SINGLE".into(),
        command_digest: digest('c'),
        runtime_digest: digest('v'),
    };
    let error = coordinator
        .execute(key, || Ok(execute_bounded(vec![], 1).expect("receipt")))
        .expect_err("unbound key must fail closed");
    assert_eq!(error, "single_flight_key_invalid");
}

#[test]
fn fresh_typed_receipt_skips_the_actual_failing_process() {
    let command = fixture_exit("tests", 1, VerificationReusePolicy::Reusable);
    let current = context(command.command_digest());
    let candidate = receipt("tests", &current);
    let command = command.with_reuse_candidate(Some(candidate), current);

    let plan = plan_verification_commands(vec![command], NOW).expect("plan");
    assert_eq!(plan.commands()[0].action, PlannedAction::Reuse);
    assert_eq!(
        plan.commands()[0].satisfied_by,
        PlannedSatisfaction::ReusedReceipt
    );
    assert!(plan.commands()[0].receipt_id.is_some());
    let expected_receipt_id = plan.commands()[0].receipt_id.clone();

    let receipt = execute_verification_plan_bounded(plan, 1).expect("execute");
    assert_eq!(receipt.nodes_reused, 1);
    assert_eq!(receipt.nodes_executed, 0);
    assert_eq!(receipt.processes_spawned, 0);
    assert_eq!(receipt.results.len(), 1);
    assert_eq!(receipt.results[0].action, PlannedAction::Reuse);
    assert_eq!(receipt.results[0].receipt_id, expected_receipt_id);
    assert!(
        receipt.passed,
        "the failing command must not have been called"
    );
}

#[test]
fn stale_and_missing_receipts_execute_and_report_rerun_state() {
    let stale_command = fixture_exit("stale", 0, VerificationReusePolicy::Reusable);
    let bound = context(stale_command.command_digest());
    let candidate = receipt("stale", &bound);
    let mut current = bound;
    current.environment_digest = digest('9');
    let stale_command = stale_command.with_reuse_candidate(Some(candidate), current);

    let missing_command = fixture_exit("missing", 0, VerificationReusePolicy::Reusable);
    let missing_context = context(missing_command.command_digest());
    let missing_command = missing_command.with_reuse_candidate(None, missing_context);

    let receipt = execute_bounded_at(vec![stale_command, missing_command], 2, NOW)
        .expect("execute fail closed");
    assert_eq!(receipt.nodes_executed, 2);
    assert_eq!(receipt.nodes_reused, 0);
    assert_eq!(receipt.rerun_stale, 1);
    assert_eq!(receipt.rerun_unknown, 1);
    assert!(receipt.passed);
}

#[test]
fn protected_fresh_candidate_executes_and_cannot_be_reported_skipped() {
    let command = fixture_exit(
        "scope",
        1,
        VerificationReusePolicy::Protected(ProtectedGateClass::Scope),
    );
    let current = context(command.command_digest());
    let candidate = receipt("scope", &current);
    let command = command.with_reuse_candidate(Some(candidate), current);

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute protected");
    assert_eq!(receipt.nodes_reused, 0);
    assert_eq!(receipt.nodes_executed, 1);
    assert_eq!(receipt.protected_nodes_executed, 1);
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.execution_records[0].exit_code, Some(1));
    assert_eq!(receipt.protected_nodes_skipped, 0);
    assert_eq!(receipt.rerun_unknown, 1);
    assert!(!receipt.passed, "the protected failing command must run");
}

#[test]
fn never_reuse_policy_cannot_be_overridden_by_a_fresh_candidate() {
    let command = fixture_exit("required", 1, VerificationReusePolicy::NeverReuse);
    let current = context(command.command_digest());
    let candidate = receipt("required", &current);
    let command = command.with_reuse_candidate(Some(candidate), current);

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute never-reuse node");

    assert_eq!(receipt.nodes_reused, 0);
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.execution_records[0].exit_code, Some(1));
    assert!(!receipt.passed, "typed NeverReuse policy must win");
}

#[test]
fn dependency_rerun_forces_an_otherwise_fresh_downstream_command_to_execute() {
    let upstream = fixture_exit("upstream", 0, VerificationReusePolicy::Reusable);
    let upstream_bound = context(upstream.command_digest());
    let upstream_receipt = receipt("upstream", &upstream_bound);
    let mut upstream_current = upstream_bound;
    upstream_current.content_digest = digest('9');
    let upstream = upstream.with_reuse_candidate(Some(upstream_receipt), upstream_current);

    let downstream = fixture_exit("downstream", 1, VerificationReusePolicy::Reusable)
        .with_dependencies(vec!["upstream".into()]);
    let downstream_current = context(downstream.command_digest());
    let downstream_receipt = receipt("downstream", &downstream_current);
    let downstream = downstream.with_reuse_candidate(Some(downstream_receipt), downstream_current);

    let receipt =
        execute_bounded_at(vec![downstream, upstream], 2, NOW).expect("execute dependency closure");
    assert_eq!(receipt.nodes_executed, 2);
    assert_eq!(receipt.nodes_reused, 0);
    assert_eq!(receipt.rerun_stale, 2);
    assert_eq!(receipt.processes_spawned, 2);
    for (id, code) in [("upstream", 0), ("downstream", 1)] {
        let record = receipt
            .execution_records
            .iter()
            .find(|record| record.node_id == id)
            .expect("executed node");
        assert!(record.spawned);
        assert_eq!(record.exit_code, Some(code));
    }
    assert!(
        !receipt.passed,
        "the downstream exit-1 fixture must have executed"
    );
}

#[test]
fn planner_derives_identity_from_the_final_actual_command() {
    let fixture_directory = tempfile::tempdir().expect("private planned program directory");
    let prior_program = fixture_directory
        .path()
        .join(["planned-verification-fixture", std::env::consts::EXE_SUFFIX].concat());
    std::fs::copy(PROCESS_FIXTURE, &prior_program).expect("copy trusted planned program");
    let command = reusable_command(
        "tests",
        prior_program.to_str().expect("UTF-8 planned program path"),
        vec!["exit".into(), "1".into()],
    );
    let current = context(command.command_digest());
    let candidate = receipt("tests", &current);
    let mut command = command.with_reuse_candidate(Some(candidate), current);
    command.program = PROCESS_FIXTURE.into();

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute changed command");
    assert_eq!(receipt.rerun_stale, 1);
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.execution_records[0].exit_code, Some(1));
    assert!(
        !receipt.passed,
        "changed actual command must not reuse evidence"
    );
}

#[test]
fn planner_includes_actual_arguments_in_command_identity() {
    let command = reusable_command(
        "tests",
        PROCESS_FIXTURE,
        vec!["print-line".into(), "before".into()],
    );
    let current = context(command.command_digest());
    let candidate = receipt("tests", &current);
    let mut command = command.with_reuse_candidate(Some(candidate), current);
    command.args[1] = "changed-argument".into();

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("execute changed arguments");

    assert_eq!(receipt.rerun_stale, 1);
    assert_eq!(receipt.processes_spawned, 1);
    assert!(
        receipt.passed,
        "the native fixture accepts the changed argument"
    );
    assert_eq!(receipt.execution_records[0].exit_code, Some(0));
    let expected_output = b"changed-argument"
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let suffix = receipt.execution_records[0]
        .stdout_hex
        .strip_prefix(&expected_output);
    assert!(matches!(suffix, Some("0a" | "0d0a")));
}

#[test]
fn failed_spawn_is_not_reported_as_a_spawned_or_executed_protected_process() {
    let command = VerificationCommand::new(
        "scope",
        "ai-cockpit-command-that-does-not-exist-wi32",
        vec![],
        VerificationReusePolicy::Protected(ProtectedGateClass::Scope),
    );

    let receipt = execute_bounded_at(vec![command], 1, NOW).expect("record spawn failure");

    assert_eq!(receipt.nodes_executed, 1);
    assert_eq!(receipt.processes_spawned, 0);
    assert_eq!(receipt.process_spawn_failures, 1);
    assert_eq!(receipt.protected_nodes_executed, 0);
    assert!(!receipt.results[0].passed);
    assert!(!receipt.passed);
}

#[test]
fn bounded_executor_starts_a_dependent_only_after_its_dependency_finishes() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let marker = std::env::temp_dir().join(format!(
        "cockpit-verification-dependency-{}-{suffix}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);
    let marker_arg = marker.to_string_lossy().into_owned();
    let upstream = always_command(
        "upstream",
        PROCESS_FIXTURE,
        vec![
            "write-marker-after".into(),
            "200".into(),
            marker_arg.clone(),
            "ready".into(),
        ],
    );
    let downstream = always_command(
        "downstream",
        PROCESS_FIXTURE,
        vec!["is-file".into(), marker_arg],
    )
    .with_dependencies(vec!["upstream".into()]);

    let receipt = execute_bounded_at(vec![downstream, upstream], 2, NOW)
        .expect("execute dependency-aware schedule");

    assert!(
        receipt.passed,
        "dependent process must wait for its dependency to finish"
    );
    std::fs::remove_file(marker).expect("cleanup marker");
}

#[test]
fn failed_dependency_is_reported_without_running_dependents_or_blocking_independent_nodes() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let marker = std::env::temp_dir().join(format!(
        "cockpit-verification-failed-dependency-{}-{suffix}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&marker);

    let upstream = fixture_exit("upstream", 1, VerificationReusePolicy::NeverReuse);
    let dependent = always_command(
        "dependent",
        PROCESS_FIXTURE,
        vec![
            "write-marker-after".into(),
            "0".into(),
            marker.to_string_lossy().into_owned(),
            "ran".into(),
        ],
    )
    .with_dependencies(vec!["upstream".into()]);
    let independent = fixture_exit("independent", 0, VerificationReusePolicy::NeverReuse);

    let receipt = execute_bounded_at(vec![dependent, independent, upstream], 2, NOW)
        .expect("failed dependency must terminate the schedule");

    assert!(!receipt.passed);
    assert_eq!(receipt.nodes_executed, 2);
    assert_eq!(receipt.processes_spawned, 2);
    assert_eq!(receipt.process_spawn_failures, 0);
    assert!(
        !marker.exists(),
        "a dependent of a failed node must not be spawned"
    );
    assert!(
        !receipt
            .results
            .iter()
            .find(|result| result.node_id == "upstream")
            .expect("failed node result")
            .passed,
        "the original failure must remain in the report"
    );
    assert!(
        receipt
            .results
            .iter()
            .find(|result| result.node_id == "independent")
            .expect("independent node result")
            .passed,
        "independent nodes must still execute"
    );
    assert!(
        !receipt
            .results
            .iter()
            .find(|result| result.node_id == "dependent")
            .expect("dependent node result")
            .passed,
        "blocked dependents must remain unsuccessful in the report"
    );
}

#[test]
fn bounded_executor_still_runs_independent_nodes_in_parallel() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let first_marker = std::env::temp_dir().join(format!(
        "cockpit-verification-parallel-first-{}-{suffix}",
        std::process::id()
    ));
    let second_marker = std::env::temp_dir().join(format!(
        "cockpit-verification-parallel-second-{}-{suffix}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&first_marker);
    let _ = std::fs::remove_file(&second_marker);
    let peer = |id: &str, mine: &std::path::Path, other: &std::path::Path| {
        always_command(
            id,
            PROCESS_FIXTURE,
            vec![
                "peer-barrier".into(),
                mine.to_string_lossy().into_owned(),
                other.to_string_lossy().into_owned(),
            ],
        )
    };
    let first = peer("first", &first_marker, &second_marker);
    let second = peer("second", &second_marker, &first_marker);

    let receipt = execute_bounded_at(vec![first, second], 2, NOW)
        .expect("execute independent nodes in parallel");

    assert!(receipt.passed, "independent nodes must overlap");
    assert_eq!(receipt.processes_spawned, 2);
    std::fs::remove_file(first_marker).expect("cleanup first marker");
    std::fs::remove_file(second_marker).expect("cleanup second marker");
}

#[test]
fn successful_reusable_execution_returns_an_output_bound_receipt_candidate() {
    let command = reusable_command(
        "tests",
        PROCESS_FIXTURE,
        vec!["print-line".into(), "bounded evidence".into()],
    );
    let current = context(command.command_digest());
    let command = command.with_reuse_candidate(None, current.clone());

    let result = execute_bounded_at(vec![command], 1, NOW).expect("execute");

    assert!(result.passed);
    #[cfg(target_os = "macos")]
    {
        assert!(result.receipt_candidates.is_empty());
        assert!(result.results[0].receipt_id.is_none());
        assert!(result.results[0].output_digest.is_some());
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(result.receipt_candidates.len(), 1);
        let candidate = &result.receipt_candidates[0];
        assert!(candidate.validate().is_ok());
        assert_eq!(candidate.node_id, "tests");
        assert_eq!(candidate.context, current);
        assert_eq!(
            result.results[0].receipt_id,
            Some(candidate.receipt_id.clone())
        );
        assert_eq!(
            result.results[0].output_digest,
            Some(candidate.output_digest.clone())
        );
    }
}

#[test]
fn failed_spawn_nonzero_exit_and_truncated_output_create_no_passed_candidate() {
    let cases = [
        reusable_command("spawn", "command-that-does-not-exist-wi33", vec![]),
        fixture_exit("exit", 1, VerificationReusePolicy::Reusable),
        reusable_command(
            "truncated",
            PROCESS_FIXTURE,
            vec![
                "write-output".into(),
                (MAX_CAPTURE_BYTES_PER_STREAM + 2).to_string(),
            ],
        ),
    ];
    let commands = cases
        .into_iter()
        .map(|command| {
            let current = context(command.command_digest());
            command.with_reuse_candidate(None, current)
        })
        .collect();

    let result = execute_bounded_at(commands, 3, NOW).expect("execute failures");

    let spawn = result
        .execution_records
        .iter()
        .find(|record| record.node_id == "spawn")
        .expect("failed spawn");
    assert!(!spawn.spawned);
    assert_eq!(spawn.exit_code, None);
    let exit = result
        .execution_records
        .iter()
        .find(|record| record.node_id == "exit")
        .expect("actual nonzero exit");
    assert!(exit.spawned);
    assert_eq!(exit.exit_code, Some(1));
    assert!(result.receipt_candidates.is_empty());
    assert!(
        result
            .results
            .iter()
            .all(|result| result.receipt_id.is_none())
    );
    assert!(
        result
            .results
            .iter()
            .find(|result| result.node_id == "truncated")
            .expect("truncated result")
            .output_truncated
    );
}

#[test]
fn output_identity_changes_when_successful_command_output_changes() {
    let run = |text: &str| {
        let command = reusable_command(
            "tests",
            PROCESS_FIXTURE,
            vec!["print-line".into(), text.into()],
        );
        let current = context(command.command_digest());
        execute_bounded_at(vec![command.with_reuse_candidate(None, current)], 1, NOW)
            .expect("execute")
            .results
            .remove(0)
            .output_digest
            .expect("output digest")
    };

    assert_ne!(run("first"), run("second"));
}

#[cfg(unix)]
#[test]
fn descendant_inheriting_capture_pipes_cannot_hold_the_executor_open() {
    let fixture = tempfile::tempdir().expect("descendant fixture directory");
    let ready = fixture.path().join("ready");
    let command = always_command(
        "descendant",
        PROCESS_FIXTURE,
        vec![
            "spawn-sleep".into(),
            "30".into(),
            ready.to_string_lossy().into_owned(),
        ],
    );
    let started = std::time::Instant::now();

    let result = execute_bounded_at(vec![command], 1, NOW).expect("execute descendant");
    assert_eq!(std::fs::read(&ready).expect("descendant started"), b"ready");

    #[cfg(target_os = "linux")]
    assert!(
        result.passed,
        "Linux must preserve the positive supervised result"
    );
    #[cfg(target_os = "macos")]
    {
        assert!(
            !result.passed,
            "Mac cannot promote inherited descendant pipes to a clean result"
        );
        assert!(
            result.receipt_candidates.is_empty(),
            "Mac cleanup uncertainty cannot produce reusable evidence"
        );
        assert!(
            result.execution_records[0].cleanup_uncertainty.is_some(),
            "Mac must explain the descendant cleanup boundary: {result:?}"
        );
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "descendant must not retain the capture pipes"
    );
}

#[cfg(unix)]
#[test]
fn detached_descendant_pipe_is_cancelled_and_fails_closed() {
    let fixture = tempfile::tempdir().expect("descendant fixture directory");
    let ready = fixture.path().join("ready");
    let command = always_command(
        "detached-descendant",
        PROCESS_FIXTURE,
        vec![
            "spawn-detached-sleep".into(),
            "3".into(),
            ready.to_string_lossy().into_owned(),
        ],
    );
    let started = std::time::Instant::now();

    let result = execute_bounded_at(vec![command], 1, NOW).expect("execute detached descendant");
    assert_eq!(std::fs::read(&ready).expect("descendant started"), b"ready");

    assert!(!result.passed, "unclosed capture identity must fail closed");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "detached descendant must not retain a capture worker"
    );
}

#[cfg(windows)]
#[test]
fn descendant_cannot_escape_the_windows_job_before_assignment() {
    let fixture = tempfile::tempdir().expect("Windows descendant marker directory");
    let ready = fixture.path().join("descendant ready 'marker'.txt");
    let marker = fixture.path().join("descendant escape 'marker'.txt");
    let command = always_command(
        "windows-descendant",
        PROCESS_FIXTURE,
        vec![
            "spawn-delayed-writer".into(),
            ready.to_str().expect("UTF-8 ready path").into(),
            marker.to_str().expect("UTF-8 escape path").into(),
        ],
    );

    let result = execute_bounded_at(vec![command], 1, NOW).expect("execute descendant");
    std::thread::sleep(std::time::Duration::from_secs(3));

    assert!(
        result.passed,
        "the fixture parent did not complete: {result:?}"
    );
    assert_eq!(
        std::fs::read(&ready).expect("Windows descendant started"),
        b"ready"
    );
    assert!(!marker.exists(), "descendant escaped the kill-on-close job");
}

#[test]
fn rust_process_fixture_executes_file_environment_and_descendant_actions() {
    let fixture = tempfile::tempdir().expect("process fixture directory");
    let command = |args: &[&str]| {
        let mut process = std::process::Command::new(PROCESS_FIXTURE);
        process.current_dir(fixture.path()).args(args);
        process
    };

    let marker = "path with spaces 'and quotes'.txt";
    let missing = command(&["is-file", marker])
        .status()
        .expect("probe missing file");
    assert_eq!(missing.code(), Some(1));
    assert!(
        command(&["write-started", marker])
            .status()
            .expect("write marker")
            .success()
    );
    assert!(
        command(&["is-file", marker])
            .status()
            .expect("probe marker")
            .success()
    );
    let output = command(&["read-file", marker])
        .output()
        .expect("read marker");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"started");

    let name = "COCKPIT_PROCESS_FIXTURE_FLAVOR";
    for (actual, expected) in [("one", 0), ("two", 1)] {
        let status = command(&["env-equals", name, "one"])
            .env(name, actual)
            .status()
            .expect("check supplied process environment");
        assert_eq!(status.code(), Some(expected));
    }

    let ready = fixture.path().join("descendant ready 'marker'.txt");
    let delayed = fixture.path().join("descendant output 'marker'.txt");
    let output = command(&[
        "spawn-delayed-writer",
        ready.to_str().expect("UTF-8 path"),
        delayed.to_str().expect("UTF-8 path"),
    ])
    .output()
    .expect("spawn marker descendant without job supervision");
    assert!(output.status.success(), "fixture parent failed: {output:?}");
    assert_eq!(std::fs::read(&ready).expect("child start marker"), b"ready");
    assert_eq!(
        std::fs::read(&delayed).expect("unsupervised child completes"),
        b"escaped"
    );
}

#[cfg(unix)]
#[test]
fn rust_process_fixture_uses_a_real_sigint_not_an_exit_code() {
    use std::os::unix::process::ExitStatusExt;

    let result = std::process::Command::new(PROCESS_FIXTURE)
        .arg("sigint-self")
        .status()
        .expect("run isolated native signal fixture");
    assert_eq!(result.signal(), Some(2));
    assert_eq!(result.code(), None);
}
