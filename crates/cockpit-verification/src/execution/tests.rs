use super::*;

#[test]
fn retired_native_invocation_wire_is_an_unknown_variant() {
    let wire = serde_json::json!({
        "portable_native_invocation": {"publicationDigest": digest('a')}
    });
    let error = serde_json::from_value::<PlannedSatisfaction>(wire)
        .expect_err("retired native invocation must not remain a supported wire variant");
    assert_eq!(error.classify(), serde_json::error::Category::Data);
    assert!(
        error
            .to_string()
            .contains("unknown variant `portable_native_invocation`")
    );
}

#[test]
fn retired_source_observation_wire_is_an_unknown_variant() {
    let wire = serde_json::json!({
        "portable_source_observation": {"admissionRef": "historical", "sourceRoot": digest('b')}
    });
    let error = serde_json::from_value::<PlannedSatisfaction>(wire)
        .expect_err("retired source observation must not remain a supported wire variant");
    assert_eq!(error.classify(), serde_json::error::Category::Data);
    assert!(
        error
            .to_string()
            .contains("unknown variant `portable_source_observation`")
    );
}

#[test]
fn ordinary_execution_and_receipt_reuse_wire_roundtrip() {
    for (state, wire) in [
        (PlannedSatisfaction::Execution, "execution"),
        (PlannedSatisfaction::ReusedReceipt, "reused_receipt"),
    ] {
        let encoded = serde_json::to_value(&state).unwrap();
        assert_eq!(encoded, serde_json::json!(wire));
        assert_eq!(
            serde_json::from_value::<PlannedSatisfaction>(encoded).unwrap(),
            state
        );
    }
}

fn digest(byte: char) -> String {
    format!("sha256:{}", byte.to_string().repeat(64))
}

fn context(command_digest: String) -> EvidenceContext {
    EvidenceContext {
        content_digest: digest('a'),
        diff: cockpit_evidence::DiffIdentity {
            base_commit: "a".repeat(40),
            head_commit: "b".repeat(40),
            changed_paths_digest: digest('c'),
        },
        environment_digest: digest('d'),
        command_digest,
        scope_digest: digest('e'),
        governance_digest: digest('f'),
        toolchain_digest: digest('1'),
        policy_digest: digest('2'),
        profile_digest: digest('3'),
        stage: "task".into(),
        runner: "local".into(),
    }
}

#[test]
fn process_start_gate_rejection_does_not_spawn_the_child() {
    let marker = std::env::temp_dir().join(format!(
        "ai-cockpit-process-start-gate-{}-{}.marker",
        std::process::id(),
        unix_epoch_millis()
    ));
    let _ = std::fs::remove_file(&marker);
    let command = VerificationCommand::new(
        "late-admission",
        "sh",
        vec![
            "-c".into(),
            "printf started > \"$1\"".into(),
            "sh".into(),
            marker.to_string_lossy().into_owned(),
        ],
        VerificationReusePolicy::NeverReuse,
    );
    let gate: ProcessStartGate =
        Arc::new(|_node_id, _spawn| Err("admission changed before spawn".into()));

    let receipt = execute_bounded_with_process_observer_and_start_gate(
        vec![command],
        1,
        |_node_id, _process_group_id, _active| Ok(()),
        gate,
    )
    .expect("a rejected process start remains a durable failed receipt");

    assert_eq!(receipt.processes_spawned, 0);
    assert!(
        !marker.exists(),
        "rejected command must not create its marker"
    );
    assert!(
        !receipt.execution_records[0].spawned,
        "the receipt must preserve that no child was started"
    );
    assert!(!receipt.results[0].passed);
}

#[test]
fn plan_reports_the_bound_fields_that_make_cached_evidence_stale() {
    let now = 1_000;
    let command = VerificationCommand::new(
        "node",
        "true",
        Vec::new(),
        VerificationReusePolicy::Reusable,
    );
    let receipt_context = context(command.command_digest());
    let receipt = ReusableReceipt::new("node", true, receipt_context, &digest('4'), now, now + 60)
        .expect("valid reusable receipt");
    let mut current_context = context(command.command_digest());
    current_context.environment_digest = digest('5');
    let command = command.with_reuse_candidate(Some(receipt), current_context);

    let plan = plan_verification_commands(vec![command], now).expect("plan");
    let planned = plan.commands().first().expect("planned node");

    assert_eq!(planned.action, PlannedAction::Execute);
    assert_eq!(planned.state, PlannedState::Stale);
    assert_eq!(
        planned.reason,
        PlannedReason::Evidence(ReuseReason::BindingMismatch)
    );
    assert_eq!(planned.binding_mismatches, vec!["environmentDigest"]);
}

#[test]
fn failed_dependency_is_not_made_ready() {
    let upstream = VerificationCommand::new(
        "a-upstream",
        "false",
        Vec::new(),
        VerificationReusePolicy::NeverReuse,
    );
    let dependent = VerificationCommand::new(
        "b-dependent",
        "true",
        Vec::new(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_dependencies(vec!["a-upstream".into()]);
    let independent = VerificationCommand::new(
        "c-independent",
        "true",
        Vec::new(),
        VerificationReusePolicy::NeverReuse,
    );
    let mut state = SchedulerState::new(vec![upstream, dependent, independent], 3);

    let command = state.take_ready().expect("upstream starts first");
    assert_eq!(command.id, "a-upstream");
    let timeout_seconds = command.timeout_seconds;
    state.complete(
        command,
        ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: 0,
            timeout_seconds,
            deadline_ms: 0,
            cleanup_uncertain: None,
            task_output_capture: None,
        },
    );

    let next = state
        .take_ready()
        .expect("independent node remains runnable");
    assert_eq!(next.id, "c-independent");
    assert!(
        state.take_ready().is_none(),
        "failed dependency must not make its dependent ready"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn proc_stat_scan_classifies_only_a_disappearing_read() {
    struct ReadError(i32);

    impl Read for ReadError {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from_raw_os_error(self.0))
        }
    }

    for errno in [libc::EACCES, libc::EIO, libc::ENOENT, libc::EAGAIN] {
        for observation in [
            ProcStatObservation::Scan,
            ProcStatObservation::ConfirmIdentity,
        ] {
            assert_eq!(
                observation
                    .read(ReadError(errno))
                    .unwrap_err()
                    .raw_os_error(),
                Some(errno)
            );
        }
    }
    assert_eq!(
        ProcStatObservation::ConfirmIdentity
            .read(ReadError(libc::ESRCH))
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ESRCH)
    );
    assert_eq!(
        ProcStatObservation::Scan
            .read(ReadError(libc::ESRCH))
            .unwrap(),
        None
    );
}

#[cfg(target_os = "linux")]
#[test]
fn proc_stat_scan_recognizes_a_normally_exited_child() {
    use std::process::{Command, Stdio};

    let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
    let path = format!("/proc/{}/stat", child.id());
    let scan = std::fs::File::open(&path).unwrap();
    let confirm = std::fs::File::open(&path).unwrap();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(
        ProcStatObservation::ConfirmIdentity
            .read(confirm)
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ESRCH)
    );
    assert_eq!(ProcStatObservation::Scan.read(scan).unwrap(), None);
}

#[cfg(target_os = "linux")]
#[test]
fn proc_fallback_bounds_live_scan_without_treating_disappearance_as_empty() {
    let started = Instant::now();
    let mut budget = VerificationProcScanBudget::default();
    let result = observe_verification_supervisor_children(
        std::process::id(),
        started + Duration::from_secs(9),
        &mut budget,
    );
    let elapsed_ms = started.elapsed().as_millis();
    assert!(budget.entries_scanned > 0);
    assert!(elapsed_ms < 9_000, "bounded scan took {elapsed_ms}ms");
    match result {
        Ok(snapshot) => {
            assert!(budget.stat_bytes_read > 0);
            eprintln!(
                "verification_proc_scan_entries={} stat_bytes={} direct_children={} elapsed_ms={elapsed_ms}",
                budget.entries_scanned,
                budget.stat_bytes_read,
                snapshot.children.len(),
            );
        }
        Err(error) => {
            assert_eq!(error.phase, "proc_entry_race");
            assert!(error.retryable);
            eprintln!(
                "verification_proc_scan_entries={} stat_bytes={} outcome=retryable_proc_entry_race elapsed_ms={elapsed_ms}",
                budget.entries_scanned, budget.stat_bytes_read,
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn verifier_command_supervisor_reaps_detached_descendant() {
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    );
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("detached-descendant-probe", "detached-stdout-exit")
        .with_timeout_seconds(2);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("execute detached-descendant probe under supervisor");
    assert!(receipt.passed, "supervised probe failed: {receipt:?}");
    let stdout = decode_hex_bytes(&receipt.execution_records[0].stdout_hex)
        .expect("decode supervised child stdout");
    let child_pid = String::from_utf8_lossy(&stdout)
        .trim()
        .parse::<libc::pid_t>()
        .expect("read detached child PID");
    eprintln!("supervisor_detached_descendant_pid={child_pid}");
    assert!(
        !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
        "verification must reap a descendant that detached into another process group"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn workspace_coverage_supervisor_timeout_cleans_owned_descendants_preserves_foreign_group_and_recovers()
 {
    use std::os::unix::process::CommandExt;

    struct ChildCleanup(Child);
    impl Drop for ChildCleanup {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }

    let mut unrelated = ChildCleanup(
        Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .expect("spawn an unrelated process in its own group"),
    );
    let fixture = NativeSupervisorFixture::new();
    let started = Instant::now();
    let (timed_out, command_pid) = run_direct_supervisor_command(
        fixture
            .command(
                "workspace-coverage-timeout-owned-descendants",
                "detached-stdout-wait",
            )
            .with_timeout_seconds(1),
        direct_test_supervisor(),
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(
        !timed_out.passed,
        "timed-out work cannot pass: {timed_out:?}"
    );
    assert_eq!(timed_out.execution_records.len(), 1);
    assert!(timed_out.execution_records[0].timed_out);
    assert_eq!(timed_out.execution_records[0].exit_code, None);
    assert!(timed_out.execution_records[0].cleanup_uncertainty.is_none());
    assert_ne!(command_pid, 0);

    let descendant = decode_hex_bytes(&timed_out.execution_records[0].stdout_hex)
        .expect("decode detached descendant PID");
    let descendant: libc::pid_t = String::from_utf8_lossy(&descendant)
        .trim()
        .parse()
        .expect("parse detached descendant PID");
    assert!(descendant > 0 && descendant as u32 != command_pid);
    assert!(
        !std::path::PathBuf::from(format!("/proc/{descendant}/stat")).exists(),
        "timeout cleanup must reap its detached descendant"
    );
    assert!(
        unrelated
            .0
            .try_wait()
            .expect("observe unrelated group")
            .is_none(),
        "cleanup must leave an unrelated process group running"
    );
    unrelated.0.kill().expect("stop unrelated fixture");
    unrelated.0.wait().expect("reap unrelated fixture");

    let (after_cleanup, next_pid) = run_direct_supervisor_probe(
        "workspace-coverage-after-timeout",
        "/usr/bin/true",
        vec![],
        5,
    );
    assert!(
        after_cleanup.passed,
        "the supervisor must remain usable after cleanup: {after_cleanup:?}"
    );
    assert_eq!(after_cleanup.execution_records[0].exit_code, Some(0));
    assert_ne!(next_pid, 0);
    assert!(
        !std::path::PathBuf::from(format!("/proc/{next_pid}/stat")).exists(),
        "successful work must leave no direct child behind"
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
struct NativeSupervisorFixture {
    directory: tempfile::TempDir,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl NativeSupervisorFixture {
    fn new() -> Self {
        static IMAGE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let image = IMAGE.get_or_init(|| {
            let build = tempfile::tempdir().expect("native supervisor fixture build directory");
            let source = build.path().join("fixture.rs");
            let executable = build.path().join("fixture");
            std::fs::write(&source, include_bytes!("../supervisor_native_fixture.rs"))
                .expect("write Rust supervisor fixture");
            let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
                .args([
                    "--edition=2024",
                    "-D",
                    "warnings",
                    "-C",
                    "strip=symbols",
                    "-o",
                ])
                .arg(&executable)
                .arg(&source)
                .output()
                .expect("run pinned Rust fixture compiler");
            assert!(
                output.status.success(),
                "native supervisor fixture compilation failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            std::fs::read(executable).expect("read native supervisor fixture image")
        });
        Self::from_image(image)
    }

    fn from_image(image: &[u8]) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().expect("isolated native supervisor fixture");
        let fixture = Self { directory };
        let executable = fixture.executable();
        std::fs::write(&executable, image).expect("materialize native fixture");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
            .expect("mark the exact fixture executable");
        fixture
    }

    fn executable(&self) -> std::path::PathBuf {
        self.directory.path().join("fixture")
    }

    #[cfg(target_os = "linux")]
    fn command(&self, id: &str, action: &str) -> VerificationCommand {
        VerificationCommand::new(
            id,
            self.executable()
                .to_str()
                .expect("UTF-8 supervisor fixture executable"),
            vec![action.to_owned()],
            VerificationReusePolicy::NeverReuse,
        )
    }
}

#[cfg(target_os = "macos")]
#[test]
fn supervisor_native_fixture_preserves_capture_bytes_and_exit_status() {
    let fixture = NativeSupervisorFixture::new();
    let mut late_warning = vec![b' '; 65_540];
    late_warning.extend_from_slice(b"\nwarning: late synthetic diagnostic\n");
    for (action, code, stdout, stderr) in [
        (
            "normal-output",
            0,
            b"normal local output".to_vec(),
            b"".as_slice(),
        ),
        (
            "late-warning",
            0,
            late_warning,
            b"stderr marker\n".as_slice(),
        ),
        (
            "large-error",
            7,
            vec![b' '; 100_000],
            b"clean stderr fixture\n".as_slice(),
        ),
        ("check-detached-topology", 0, Vec::new(), b"".as_slice()),
        ("overflow", 0, vec![b' '; 10_000], b"drained\n".as_slice()),
    ] {
        let captured = Command::new(fixture.executable())
            .arg(action)
            .output()
            .expect("run the real native supervisor fixture");
        assert_eq!(captured.status.code(), Some(code), "{action}");
        assert_eq!(captured.stdout, stdout, "{action} stdout");
        assert_eq!(captured.stderr, stderr, "{action} stderr");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_direct_supervisor_probe(
    node_id: &str,
    program: &str,
    args: Vec<String>,
    timeout_seconds: u64,
) -> (VerificationReceipt, u32) {
    run_direct_supervisor_probe_with_launch(
        node_id,
        program,
        args,
        timeout_seconds,
        direct_test_supervisor(),
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn direct_test_supervisor() -> VerificationSupervisorLaunch {
    let executable = std::env::current_exe().expect("resolve test executable");
    VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_direct_supervisor_probe_with_launch(
    node_id: &str,
    program: &str,
    args: Vec<String>,
    timeout_seconds: u64,
    supervisor: VerificationSupervisorLaunch,
) -> (VerificationReceipt, u32) {
    let command =
        VerificationCommand::new(node_id, program, args, VerificationReusePolicy::NeverReuse)
            .with_timeout_seconds(timeout_seconds);
    run_direct_supervisor_command(command, supervisor)
}

#[cfg(target_os = "macos")]
fn run_macos_native_fixture_probe(
    node_id: &str,
    mode: &str,
    marker: Option<&std::path::Path>,
    directory: Option<&std::path::Path>,
    timeout_seconds: u64,
) -> (VerificationReceipt, u32) {
    use crate::macos_native_test_process::{DIRECTORY, MARKER, MODE, PROCESS_ARGS};

    let executable = std::env::current_exe().expect("resolve native fixture executable");
    let mut environment = vec![(MODE.into(), mode.into())];
    if let Some(marker) = marker {
        environment.push((MARKER.into(), marker.as_os_str().to_owned()));
    }
    if let Some(directory) = directory {
        environment.push((DIRECTORY.into(), directory.as_os_str().to_owned()));
    }
    let command = VerificationCommand::new(
        node_id,
        executable.to_str().expect("UTF-8 fixture executable"),
        PROCESS_ARGS.into_iter().map(str::to_owned).collect(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_timeout_seconds(timeout_seconds)
    .with_environment(environment);
    run_direct_supervisor_command(command, direct_test_supervisor())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_direct_supervisor_command(
    command: VerificationCommand,
    supervisor: VerificationSupervisorLaunch,
) -> (VerificationReceipt, u32) {
    use std::sync::atomic::{AtomicU32, Ordering};

    let child_pid = Arc::new(AtomicU32::new(0));
    let observed_pid = Arc::clone(&child_pid);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        move |_node_id, process_id, started| {
            if started {
                observed_pid.store(process_id, Ordering::Release);
            }
            Ok(())
        },
        gate,
        supervisor,
    )
    .expect("execute direct-child probe under supervisor");
    (receipt, child_pid.load(Ordering::Acquire))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn supervisor_owner_deadline_bounds_spawn_worker_and_late_finalization() {
    let (short, pid) = run_direct_supervisor_probe_with_launch(
        "short-owner-deadline",
        "/usr/bin/true",
        vec![],
        10,
        direct_test_supervisor().with_owner_deadline(Instant::now() + Duration::from_secs(3)),
    );
    assert!(short.passed && pid != 0, "{short:?}");

    let started = Instant::now();
    let (slow, pid) = run_direct_supervisor_probe_with_launch(
        "slow-owner-deadline",
        "/bin/sleep",
        vec!["30".into()],
        10,
        direct_test_supervisor().with_owner_deadline(started + Duration::from_secs(1)),
    );
    assert!(pid != 0, "the slow process must have started");
    assert!(
        !slow.passed && slow.execution_records[0].timed_out,
        "{slow:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(9));
    #[cfg(target_os = "linux")]
    {
        assert!(slow.execution_records[0].cleanup_uncertainty.is_none());
        assert!(!PathBuf::from(format!("/proc/{pid}/stat")).exists());
    }

    let (expired, pid) = run_direct_supervisor_probe_with_launch(
        "expired-owner-deadline",
        "/usr/bin/true",
        vec![],
        10,
        direct_test_supervisor().with_owner_deadline(Instant::now()),
    );
    assert_eq!(pid, 0);
    assert!(
        !expired.passed && expired.execution_records[0].timed_out,
        "{expired:?}"
    );
    assert_eq!(expired.processes_spawned, 0);

    let deadline = Instant::now() + Duration::from_secs(1);
    let command = VerificationCommand::new(
        "late-terminal",
        "/usr/bin/true",
        vec![],
        VerificationReusePolicy::NeverReuse,
    )
    .with_timeout_seconds(10);
    let start_gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let late = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        move |_id, _pid, started| {
            if !started {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            Ok(())
        },
        start_gate,
        direct_test_supervisor().with_owner_deadline(deadline),
    )
    .expect("run late terminal fixture");
    assert_eq!(late.processes_spawned, 1);
    assert!(
        !late.passed && late.execution_records[0].timed_out,
        "{late:?}"
    );
    assert!(late.receipt_candidates.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_supervisor_accepts_reaped_managed_child_without_claiming_descendant_cleanup() {
    let (receipt, child_pid) =
        run_direct_supervisor_probe("mac-direct-exit", "/usr/bin/true", vec![], 5);
    assert_ne!(child_pid, 0);
    assert!(receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    assert_eq!(record.exit_code, Some(0));
    assert_eq!(
        record.command_result,
        Some(ObservedCommandResult::Succeeded)
    );
    assert!(record.cleanup_uncertainty.is_none());
    assert!(record.unmanaged_descendants_unproved);
    assert!(!record.timed_out);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_supervisor_timeout_is_uncertain_and_does_not_signal_unrelated_child() {
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("spawn exact test-owned unrelated child");
    let (receipt, child_pid) =
        run_direct_supervisor_probe("mac-timeout", "/bin/sleep", vec!["30".into()], 1);
    let unrelated_status = unrelated.try_wait().expect("observe exact unrelated child");
    let _ = unrelated.kill();
    let _ = unrelated.wait();
    assert!(unrelated_status.is_none(), "unrelated child must survive");
    assert_ne!(child_pid, 0);
    assert!(!receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    assert!(record.timed_out);
    assert_eq!(record.exit_code, None);
    assert_eq!(record.command_result, Some(ObservedCommandResult::Unknown));
    assert!(record.unmanaged_descendants_unproved);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_timeout_bounds_an_original_group_member_without_claiming_all_descendants() {
    let marker = std::env::temp_dir().join(format!(
        "ai-cockpit-mac-original-group-{}-{}.started",
        std::process::id(),
        unix_epoch_millis()
    ));
    let survived = marker.with_extension("survived");
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_file(&survived);
    let (receipt, leader_pid) = run_macos_native_fixture_probe(
        "mac-original-group-timeout",
        "same-group-leader",
        Some(&marker),
        None,
        2,
    );
    assert!(marker.exists(), "the same-group member must start");
    assert_eq!(
        std::fs::read_to_string(&marker)
            .expect("same-group member marker")
            .parse::<u32>()
            .expect("member process-group ID"),
        leader_pid,
        "the member must remain in the verifier's original group"
    );
    let record = &receipt.execution_records[0];
    assert!(record.timed_out);
    assert!(!receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let stderr = decode_hex_bytes(&record.stderr_hex).expect("decode bounded diagnostic");
    assert!(
        String::from_utf8_lossy(&stderr)
            .contains("mac_original_group_signal: attempted=true return="),
        "the actual original-group syscall return must be retained"
    );
    std::thread::sleep(Duration::from_secs(5));
    assert!(!survived.exists(), "original-group member survived timeout");
    let _ = std::fs::remove_file(marker);
    let _ = std::fs::remove_file(survived);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_supervisor_does_not_claim_an_unregistered_escaped_descendant() {
    let (receipt, _) = run_macos_native_fixture_probe(
        "mac-escaped-descendant",
        "new-session-leader",
        None,
        None,
        5,
    );
    assert!(receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    assert_eq!(receipt.execution_records[0].exit_code, Some(0));
    assert_eq!(
        receipt.execution_records[0].command_result,
        Some(ObservedCommandResult::Succeeded)
    );
    assert!(receipt.execution_records[0].cleanup_uncertainty.is_none());
    assert!(receipt.execution_records[0].unmanaged_descendants_unproved);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_double_fork_closed_pipes_and_changed_cwd_remain_outside_managed_scope() {
    let directory = std::env::temp_dir().join(format!(
        "ai-cockpit-mac-double-fork-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    std::fs::create_dir(&directory).expect("create isolated fixture directory");
    let marker = directory.join("grandchild-cwd");
    let (receipt, _) = run_macos_native_fixture_probe(
        "mac-double-fork-chdir",
        "double-child-leader",
        Some(&marker),
        Some(&directory),
        5,
    );
    assert_eq!(
        std::fs::read_to_string(&marker).expect("escaped grandchild marker"),
        std::fs::canonicalize(&directory)
            .expect("canonical fixture directory")
            .to_string_lossy()
    );
    assert!(receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    assert_eq!(record.exit_code, Some(0));
    assert_eq!(
        record.command_result,
        Some(ObservedCommandResult::Succeeded)
    );
    assert!(record.cleanup_uncertainty.is_none());
    assert!(record.unmanaged_descendants_unproved);
    std::thread::sleep(Duration::from_secs(3));
    std::fs::remove_dir_all(directory).expect("remove fixture files");
}

#[cfg(target_os = "macos")]
fn wait_mac_test_worker(child: &mut Child) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = mac_reap_owned_child_bounded_with(
                    child,
                    Duration::from_secs(1),
                    Child::try_wait,
                );
                panic!("isolated supervisor did not exit within its test watchdog");
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_parent_disconnect_keeps_command_unpassed_after_owned_child_cancellation() {
    use std::os::unix::process::CommandExt;

    let command = VerificationCommand::new(
        "mac-parent-disconnect",
        "/bin/sleep",
        vec!["3".into()],
        VerificationReusePolicy::NeverReuse,
    )
    .with_timeout_seconds(5);
    let request = VerificationSupervisorRequest::from_command(&command, None, None);
    let mut request_bytes = serde_json::to_vec(&request).expect("encode supervisor request");
    request_bytes.push(b'\n');
    let executable = std::env::current_exe().expect("resolve test executable");
    let mut worker = Command::new(executable)
        .args([
            "--exact",
            "tests::verifier_supervisor_worker_entry",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .expect("spawn test-owned supervisor");
    let mut stdin = worker.stdin.take().expect("supervisor stdin");
    stdin
        .write_all(&request_bytes)
        .and_then(|()| stdin.flush())
        .expect("send verifier request");
    let stderr = worker.stderr.take().expect("supervisor stderr");
    let (sender, receiver) = mpsc::sync_channel(4);
    let reader = std::thread::spawn(move || read_supervisor_messages(stderr, sender));
    let started = receiver.recv_timeout(SUPERVISOR_STARTUP_DEADLINE);
    drop(stdin);
    let response = receiver.recv_timeout(SUPERVISOR_PARENT_CLEANUP_GRACE);
    let status = wait_mac_test_worker(&mut worker);
    reader.join().expect("join bounded message reader");
    assert!(matches!(
        started,
        Ok(Ok(VerificationSupervisorMessage::Started {
            process_id: Some(_),
            error: None
        }))
    ));
    let Ok(Ok(VerificationSupervisorMessage::Outcome { outcome })) = response else {
        panic!("parent disconnect must yield a bounded outcome: {response:?}");
    };
    let outcome = ExecutionOutcome::try_from(*outcome).expect("decode bounded outcome");
    assert!(status.success());
    assert!(!outcome.passed);
    assert_eq!(outcome.exit_code, None);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_supervisor_owner_death_keeps_command_and_cleanup_unknown() {
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
    .with_test_environment(
        "AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_EXIT_AFTER_STARTED",
        "1",
    );
    let (receipt, child_pid) = run_direct_supervisor_probe_with_launch(
        "mac-owner-death",
        "/bin/sleep",
        vec!["2".into()],
        5,
        supervisor,
    );
    assert_ne!(child_pid, 0, "missing observed PID; receipt: {receipt:?}");
    assert!(!receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    assert_eq!(record.exit_code, None);
    assert_eq!(record.command_result, Some(ObservedCommandResult::Unknown));
    assert!(record.cleanup_uncertainty.is_some());
    std::thread::sleep(Duration::from_secs(3));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_supervisor_output_saturation_preserves_uncertainty() {
    let (receipt, _) =
        run_macos_native_fixture_probe("mac-output-cap", "saturate-output", None, None, 5);
    assert!(!receipt.passed);
    assert!(receipt.receipt_candidates.is_empty());
    let record = &receipt.execution_records[0];
    assert!(record.stdout_truncated);
    let stderr = decode_hex_bytes(&record.stderr_hex).expect("decode bounded diagnostic");
    assert!(!String::from_utf8_lossy(&stderr).contains("mac_descendant_boundary"));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_owned_child_birth_read_diagnostic() {
    use std::os::unix::process::CommandExt;

    let mut running = Command::new("/bin/sleep")
        .arg("2")
        .process_group(0)
        .spawn()
        .expect("spawn live test-owned child");
    let live_identity = mac_process_identity(running.id());
    eprintln!("live owned child identity: {live_identity:?}");
    let _ = running.kill();
    let _ = running.wait();

    let mut exited = Command::new("/usr/bin/true")
        .process_group(0)
        .spawn()
        .expect("spawn exiting test-owned child");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if supervisor_pipe::observe_owned_child_exit(&exited)
            .expect("observe exact test-owned child")
        {
            break;
        }
        assert!(Instant::now() < deadline, "child did not exit in time");
        std::thread::sleep(Duration::from_millis(10));
    }
    let zombie_identity = mac_process_identity(exited.id());
    eprintln!("unreaped exited child identity: {zombie_identity:?}");
    exited.wait().expect("reap exact test-owned child");
    assert!(
        live_identity.is_ok(),
        "running owned child identity must be readable"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mac_same_numeric_pid_changed_birth_never_reaches_signal_sink() {
    let original = MacOwnedChildIdentity {
        pid: 42,
        started_seconds: 100,
        started_microseconds: 1,
    };
    let changed = MacOwnedChildIdentity {
        started_microseconds: 2,
        ..original
    };
    MAC_SPAWN_IDENTITIES.with(|recorded| {
        recorded.borrow_mut().insert(original.pid, Some(original));
    });
    let mut observations = [original, changed].into_iter();
    let mut signals = Vec::new();
    let authorized = mac_signal_registered_group_with(
        original.pid,
        || Ok(observations.next().expect("two observations")),
        |pid| {
            signals.push(pid);
            (0, None)
        },
    );
    assert!(
        !authorized.attempted(),
        "identity change at the final check must refuse the signal"
    );
    assert!(signals.is_empty(), "no numeric PID reaches the signal sink");

    let mut signals = Vec::new();
    let authorized = mac_signal_registered_group_with(
        original.pid,
        || Ok(changed),
        |pid| {
            signals.push(pid);
            (0, None)
        },
    );
    assert!(
        !authorized.attempted(),
        "a changed birth before the first check also refuses the signal"
    );
    assert!(signals.is_empty());

    let mut signals = Vec::new();
    let authorized = mac_signal_registered_group_with(
        original.pid,
        || Ok(original),
        |pid| {
            signals.push(pid);
            (0, None)
        },
    );
    assert!(
        authorized.attempted(),
        "the recorded sink must be reachable for a matching identity"
    );
    assert_eq!(signals, [original.pid]);
    MAC_SPAWN_IDENTITIES.with(|recorded| {
        recorded.borrow_mut().remove(&original.pid);
    });
}

#[cfg(target_os = "macos")]
#[test]
fn mac_failed_original_group_signal_records_return_and_reaps_direct_child() {
    use std::os::unix::process::CommandExt;

    let mut owned = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn exact owned child");
    mac_register_spawned_child(&owned);
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn separate unrelated child");
    let owned_id = owned.id();
    let mut signal_calls = Vec::new();
    let mut diagnostic = None;
    let attempted = mac_terminate_owned_tree_with(&mut owned, owned_id, &mut diagnostic, |pid| {
        signal_calls.push(pid);
        (-1, Some(libc::EPERM))
    });
    let direct_status = owned.wait().expect("reap exact owned child");
    let unrelated_alive = unrelated
        .try_wait()
        .expect("observe exact unrelated child")
        .is_none();
    let _ = unrelated.kill();
    let _ = unrelated.wait();

    assert!(attempted, "the exact child remains safe to reap");
    assert_eq!(signal_calls, [owned_id]);
    assert!(
        diagnostic
            .as_deref()
            .is_some_and(|value| value.contains("attempted=true return=-1")),
        "the failed syscall return must be recorded"
    );
    assert!(!direct_status.success());
    assert!(unrelated_alive, "unrelated child must survive");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_failed_group_and_direct_kill_return_after_bounded_observation() {
    use std::os::unix::process::CommandExt;

    let mut owned = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn exact owned child");
    mac_register_spawned_child(&owned);
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn separate unrelated child");
    let owned_id = owned.id();
    let mut group_calls = Vec::new();
    let mut direct_calls = 0;
    let mut diagnostic = None;
    let attempted = mac_terminate_owned_tree_with_operations(
        &mut owned,
        owned_id,
        &mut diagnostic,
        |pid| {
            group_calls.push(pid);
            (-1, Some(libc::EPERM))
        },
        |_child| {
            direct_calls += 1;
            Err(std::io::Error::from_raw_os_error(libc::EPERM))
        },
    );
    let started = Instant::now();
    let reaped =
        mac_reap_owned_child_bounded_with(&mut owned, Duration::from_millis(50), Child::try_wait)
            .expect("observe exact child without a signal");
    let observation_elapsed = started.elapsed();
    let owned_alive = owned.try_wait().expect("owned child observation").is_none();
    let unrelated_alive = unrelated
        .try_wait()
        .expect("unrelated child observation")
        .is_none();
    let _ = owned.kill();
    let _ = owned.wait();
    let _ = unrelated.kill();
    let _ = unrelated.wait();

    assert!(attempted);
    assert_eq!(group_calls, [owned_id]);
    assert_eq!(direct_calls, 1);
    assert!(
        diagnostic.as_deref().is_some_and(|value| {
            value.contains("return=-1")
                && value.contains("direct_child_kill: attempted=true result=error")
                && value.contains("errno=Some(1)")
        }),
        "both failed termination results must remain visible"
    );
    assert!(reaped.is_none(), "an attempted signal is not an exit");
    assert!(observation_elapsed < Duration::from_secs(1));
    assert!(owned_alive, "the fixture retains its live Child handle");
    assert!(unrelated_alive, "no unrelated process was signalled");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_direct_reap_observation_error_preserves_owned_handle() {
    use std::os::unix::process::CommandExt;

    let mut owned = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn exact owned child");
    let result =
        mac_reap_owned_child_bounded_with(&mut owned, Duration::from_millis(50), |_child| {
            Err(std::io::Error::from_raw_os_error(libc::ECHILD))
        });
    let alive = owned.try_wait().expect("owned child observation").is_none();
    let _ = owned.kill();
    let _ = owned.wait();

    assert_eq!(result.unwrap_err().raw_os_error(), Some(libc::ECHILD));
    assert!(alive, "an observation failure does not prove exit");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_direct_reap_pending_observation_expires_without_losing_ownership() {
    let mut owned = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("spawn exact owned child");
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("spawn unrelated child");
    let started = Instant::now();
    let result =
        mac_reap_owned_child_bounded_with(&mut owned, Duration::from_millis(50), |_child| Ok(None))
            .expect("pending observation is bounded");
    let elapsed = started.elapsed();
    let owned_alive = owned.try_wait().expect("owned observation").is_none();
    let unrelated_alive = unrelated
        .try_wait()
        .expect("unrelated observation")
        .is_none();
    let _ = owned.kill();
    let _ = owned.wait();
    let _ = unrelated.kill();
    let _ = unrelated.wait();

    assert!(result.is_none(), "pending wait cannot prove direct reaping");
    assert!(elapsed < Duration::from_secs(1), "wait took {elapsed:?}");
    assert!(owned_alive, "the fixture still owns its live Child handle");
    assert!(unrelated_alive, "the unrelated process must survive");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_echild_observation_never_signals_owned_or_unrelated_child() {
    use std::os::unix::process::CommandExt;

    fn ownership_lost(_: &mut Child) -> std::io::Result<bool> {
        Err(std::io::Error::from_raw_os_error(libc::ECHILD))
    }

    let mut owned = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn exact owned child");
    mac_register_spawned_child(&owned);
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn separate unrelated child");

    let owned_id = owned.id();
    let identity_registered = mac_expected_child_identity(owned_id).is_ok();
    let mut signals = Vec::new();
    let mut identity_observations = 0;
    let signal_authorized = mac_signal_registered_group_with(
        owned_id,
        || {
            identity_observations += 1;
            Err(std::io::Error::from_raw_os_error(libc::ECHILD))
        },
        |pid| {
            signals.push(pid);
            (0, None)
        },
    );
    let mut forced = false;
    let cleanup_result = wait_supervisor_cleanup_with_operations(
        &mut owned,
        owned_id,
        Duration::from_millis(80),
        &mut forced,
        None,
        ownership_lost,
        Child::try_wait,
    );
    let owned_alive = owned
        .try_wait()
        .expect("observe exact owned child")
        .is_none();
    let unrelated_alive = unrelated
        .try_wait()
        .expect("observe exact unrelated child")
        .is_none();
    let _ = owned.kill();
    let _ = owned.wait();
    let _ = unrelated.kill();
    let _ = unrelated.wait();

    assert!(identity_registered, "live owned identity must be recorded");
    assert_eq!(
        identity_observations, 1,
        "the production check must observe ECHILD"
    );
    assert!(
        !signal_authorized.attempted(),
        "ECHILD cannot authorize a group signal"
    );
    assert!(signals.is_empty(), "no numeric PID reached the signal sink");
    assert!(
        cleanup_result.is_none() && forced,
        "ECHILD must leave supervisor cleanup unproved"
    );
    assert!(
        owned_alive,
        "owned child must survive until fixture cleanup"
    );
    assert!(
        unrelated_alive,
        "unrelated child must survive until fixture cleanup"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mac_reaped_child_grants_no_later_numeric_group_signal() {
    use std::os::unix::process::CommandExt;

    let mut old_child = Command::new("/usr/bin/true")
        .process_group(0)
        .spawn()
        .expect("spawn exact test-owned child");
    mac_register_spawned_child(&old_child);
    let old_id = old_child.id();
    old_child
        .wait()
        .expect("reap old child before stale cleanup");
    assert!(
        supervisor_pipe::observe_owned_child_exit(&old_child).is_err(),
        "a reaped handle cannot authorize a later numeric group signal"
    );
    let mut unrelated = Command::new("/bin/sleep")
        .arg("5")
        .process_group(0)
        .spawn()
        .expect("spawn exact unrelated child");
    assert_ne!(old_id, unrelated.id(), "these are distinct owned children");
    let mut signal_diagnostic = None;
    terminate_process_tree(&mut old_child, old_id, &mut signal_diagnostic);
    assert_eq!(
        signal_diagnostic.as_deref(),
        Some("not_attempted_identity_unconfirmed")
    );
    let unrelated_status = unrelated.try_wait().expect("observe unrelated child");
    let _ = unrelated.kill();
    let _ = unrelated.wait();
    assert!(unrelated_status.is_none(), "stale PID must grant no signal");
}

#[cfg(target_os = "linux")]
#[test]
fn verifier_command_supervisor_returns_successful_direct_child_outcome() {
    let (receipt, child_pid) =
        run_direct_supervisor_probe("direct-child-success-probe", "/usr/bin/true", vec![], 5);
    assert!(receipt.passed, "successful child must pass: {receipt:?}");
    assert_eq!(receipt.execution_records.len(), 1);
    assert_eq!(receipt.execution_records[0].exit_code, Some(0));
    assert!(!receipt.execution_records[0].timed_out);
    assert_ne!(child_pid, 0);
    assert!(!std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn verifier_command_supervisor_records_nonzero_direct_child_exit() {
    let (receipt, child_pid) =
        run_direct_supervisor_probe("direct-child-failure-probe", "/usr/bin/false", vec![], 5);
    assert!(!receipt.passed, "nonzero child must fail: {receipt:?}");
    assert_eq!(receipt.execution_records.len(), 1);
    assert_eq!(receipt.execution_records[0].exit_code, Some(1));
    assert!(!receipt.execution_records[0].timed_out);
    assert_ne!(child_pid, 0);
    assert!(!std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists());
}

#[cfg(target_os = "linux")]
#[test]
fn verifier_command_supervisor_cancels_and_reaps_timed_out_direct_child() {
    let (receipt, child_pid) = run_direct_supervisor_probe(
        "direct-child-timeout-probe",
        "/bin/sleep",
        vec!["30".into()],
        1,
    );

    assert!(!receipt.passed, "timed-out command must not pass");
    assert_eq!(receipt.execution_records.len(), 1);
    assert!(
        receipt.execution_records[0].timed_out,
        "expected the command timeout to be recorded: {:?}",
        receipt.execution_records[0]
    );
    assert_eq!(receipt.execution_records[0].exit_code, None);
    assert_ne!(child_pid, 0, "supervised command PID must be observed");
    assert!(
        !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
        "supervisor must terminate and reap the timed-out direct child"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_task_capture_survives_replacement_of_the_running_binary() {
    const REPLACEMENT_PROBE: &str = "AI_COCKPIT_TEST_REPLACEMENT_PROBE";
    if let Some(executable) = std::env::var_os(REPLACEMENT_PROBE) {
        let executable = std::path::PathBuf::from(executable);
        let replacement = executable.with_extension("replacement");
        std::fs::write(&replacement, b"replacement").expect("write replacement fixture");
        std::fs::rename(&replacement, &executable).expect("replace probe executable");
        let directory = executable.parent().expect("private capture directory");
        let supervisor = VerificationSupervisorLaunch::for_current_executable(vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ])
        .expect("resolve the running test executable")
        .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
        .with_task_output_capture(directory, 1024);
        let fixture = NativeSupervisorFixture::new();
        let command = fixture
            .command("after-replacement", "normal-output")
            .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute the supervised local command");
        let record = &receipt.execution_records[0];
        assert!(
            receipt.passed,
            "local command failed after executable replacement: {record:?}",
        );
        assert!(
            record
                .task_output_capture
                .as_ref()
                .is_some_and(|capture| capture.complete),
            "capture did not complete: {record:?}"
        );
        let (stdout, _) = task_output_capture_paths(directory, &record.node_id);
        assert_eq!(
            std::fs::read(stdout).expect("read capture"),
            b"normal local output"
        );
        return;
    }

    let directory = tempfile::Builder::new()
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir()
        .expect("create private probe directory");
    let executable = directory.path().join("replacement-probe");
    std::fs::copy(
        std::env::current_exe().expect("resolve test executable"),
        &executable,
    )
    .expect("copy test binary");
    let output = std::process::Command::new(&executable)
        .args([
            "--exact",
            "tests::supervisor_task_capture_survives_replacement_of_the_running_binary",
        ])
        .env(REPLACEMENT_PROBE, &executable)
        .output()
        .expect("run the isolated probe");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
fn create_capture_directory(path: &std::path::Path) {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .expect("create capture directory");
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_task_capture_retains_warning_after_inline_limit() {
    let directory = std::env::temp_dir().join(format!(
        "ai-cockpit-gate-capture-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    create_capture_directory(&directory);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
    .with_task_output_capture(directory.clone(), 1024 * 1024);
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("late-warning-capture", "late-warning")
        .with_timeout_seconds(5);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("execute captured warning fixture");
    let record = &receipt.execution_records[0];
    assert!(record.stdout_truncated);
    let capture = record
        .task_output_capture
        .as_ref()
        .expect("task output capture record");
    assert!(capture.complete, "capture incomplete: {capture:?}");
    let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
    let stdout = std::fs::read(stdout_path).expect("read full captured stdout");
    let stderr = std::fs::read(stderr_path).expect("read full captured stderr");
    assert!(stdout.ends_with(b"warning: late synthetic diagnostic\n"));
    assert_eq!(stderr, b"stderr marker\n");
    std::fs::remove_dir_all(directory).expect("remove capture directory");
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_task_capture_preserves_clean_large_output_and_nonzero_status() {
    let directory = std::env::temp_dir().join(format!(
        "ai-cockpit-gate-clean-capture-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    create_capture_directory(&directory);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
    .with_task_output_capture(directory.clone(), 1024 * 1024);
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("clean-large-capture", "large-error")
        .with_timeout_seconds(5);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("execute large output fixture");
    let record = &receipt.execution_records[0];
    assert!(!receipt.passed);
    assert!(!record.passed);
    assert_eq!(record.exit_code, Some(7));
    assert!(record.stdout_truncated);
    let capture = record
        .task_output_capture
        .as_ref()
        .expect("task output capture record");
    assert!(capture.complete, "capture incomplete: {capture:?}");
    assert_eq!(capture.stdout.bytes_written, 100_000);
    let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
    let stdout = std::fs::read(stdout_path).expect("read full captured stdout");
    let stderr = std::fs::read(stderr_path).expect("read full captured stderr");
    assert_eq!(stdout.len(), 100_000);
    assert_eq!(stderr, b"clean stderr fixture\n");
    std::fs::remove_dir_all(directory).expect("remove capture directory");
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_task_capture_budget_overflow_fails_closed_after_draining() {
    let directory = std::env::temp_dir().join(format!(
        "ai-cockpit-gate-overflow-capture-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    create_capture_directory(&directory);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
    .with_task_output_capture(directory.clone(), 4096);
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("overflow-capture", "overflow")
        .with_timeout_seconds(5);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("execute bounded overflow fixture");
    let record = &receipt.execution_records[0];
    assert!(record.spawned, "the command must be launched: {record:?}");
    assert!(!receipt.passed);
    assert!(!record.passed);
    let capture = record
        .task_output_capture
        .as_ref()
        .expect("task output capture record");
    assert!(!capture.complete);
    assert!(
        capture
            .stdout
            .bytes_written
            .saturating_add(capture.stderr.bytes_written)
            <= capture.max_bytes
    );
    assert!(capture.stdout.failure.is_some() || capture.stderr.failure.is_some());
    std::fs::remove_dir_all(directory).expect("remove capture directory");
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_task_capture_timeout_closes_files_and_fails() {
    let directory = std::env::temp_dir().join(format!(
        "ai-cockpit-gate-timeout-capture-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    create_capture_directory(&directory);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
        ],
    )
    .with_task_output_capture(directory.clone(), 1024 * 1024);
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("timeout-capture", "before-timeout")
        .with_timeout_seconds(1);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("execute captured timeout fixture");
    let record = &receipt.execution_records[0];
    assert!(!receipt.passed);
    assert!(record.timed_out);
    let capture = record
        .task_output_capture
        .as_ref()
        .expect("task output capture record");
    assert!(capture.complete, "capture was not drained: {capture:?}");
    assert_eq!(
        capture.stdout.bytes_written,
        b"before timeout\n".len() as u64
    );
    let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
    assert!(std::fs::metadata(stdout_path).is_ok());
    assert!(std::fs::metadata(stderr_path).is_ok());
    std::fs::remove_dir_all(directory).expect("remove capture directory");
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_started_channel_failure_still_reaps_detached_child() {
    let marker = std::env::temp_dir().join(format!(
        "ai-cockpit-supervisor-start-channel-{}-{}.pid",
        std::process::id(),
        unix_epoch_millis()
    ));
    let _ = std::fs::remove_file(&marker);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ],
    )
    .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_STARTED", "1")
    .with_test_environment(
        "AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_MARKER",
        marker.clone().into_os_string(),
    );
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("started-channel-failure-probe", "detached-marker-wait")
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("started-message failure must still produce a failed outcome");

    assert!(!receipt.passed);
    assert_eq!(receipt.execution_records.len(), 1);
    let stderr = decode_hex_bytes(&receipt.execution_records[0].stderr_hex)
        .expect("decode failed start-channel stderr");
    assert!(
        String::from_utf8_lossy(&stderr)
            .contains("injected verification supervisor Started channel failure")
    );
    let child_pid = std::fs::read_to_string(&marker)
        .expect("command wrote detached child PID before channel failure")
        .trim()
        .parse::<libc::pid_t>()
        .expect("parse detached PID");
    assert!(
        !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
        "Started channel failure must not bypass descendant cleanup"
    );
    let _ = std::fs::remove_file(marker);
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_outcome_channel_failure_is_uncertain_after_cleanup() {
    let marker = std::env::temp_dir().join(format!(
        "ai-cockpit-supervisor-outcome-channel-{}-{}.pid",
        std::process::id(),
        unix_epoch_millis()
    ));
    let _ = std::fs::remove_file(&marker);
    let executable = std::env::current_exe().expect("resolve test executable");
    let supervisor = VerificationSupervisorLaunch::test_harness(
        executable,
        vec![
            "--exact".into(),
            "tests::verifier_supervisor_worker_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ],
    )
    .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_OUTCOME", "1");
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("outcome-channel-failure-probe", "detached-marker-exit")
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
    let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_node_id, _process_id, _started| Ok(()),
        gate,
        supervisor,
    )
    .expect("a missing outcome remains a failed receipt");

    assert!(!receipt.passed);
    assert_eq!(receipt.execution_records.len(), 1);
    let stderr = decode_hex_bytes(&receipt.execution_records[0].stderr_hex)
        .expect("decode uncertain cleanup diagnostic");
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(stderr.contains("cleanup_uncertain"), "{stderr}");
    assert!(stderr.contains("supervisor_outcome_channel"), "{stderr}");
    let child_pid = std::fs::read_to_string(&marker)
        .expect("command wrote detached child PID")
        .trim()
        .parse::<libc::pid_t>()
        .expect("parse detached PID");
    assert!(
        !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
        "outcome-channel failure happens only after supervisor cleanup"
    );
    let _ = std::fs::remove_file(marker);
}

#[cfg(target_os = "linux")]
fn framed_fixture_pid(path: &std::path::Path) -> Option<libc::pid_t> {
    let contents = std::fs::read_to_string(path).ok()?;
    let digits = contents.strip_suffix('\n')?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<libc::pid_t>().ok().filter(|pid| *pid > 0)
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_parent_disconnect_cancels_and_reaps_detached_child() {
    use std::os::unix::process::CommandExt;

    let capture_directory = std::env::temp_dir().join(format!(
        "ai-cockpit-supervisor-parent-disconnect-capture-{}-{}",
        std::process::id(),
        unix_epoch_millis()
    ));
    create_capture_directory(&capture_directory);
    let marker = std::env::temp_dir().join(format!(
        "ai-cockpit-supervisor-parent-disconnect-{}-{}.pid",
        std::process::id(),
        unix_epoch_millis()
    ));
    std::fs::write(&marker, b"123").expect("write incomplete fixture PID");
    assert!(
        framed_fixture_pid(&marker).is_none(),
        "unframed PID prefix is not ready"
    );
    std::fs::remove_file(&marker).expect("clear incomplete fixture PID");
    let fixture = NativeSupervisorFixture::new();
    let command = fixture
        .command("parent-disconnect-probe", "detached-marker-wait")
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
    let request = VerificationSupervisorRequest::from_command(
        &command,
        None,
        Some(SupervisorTaskOutputCapture {
            directory: capture_directory.clone(),
            max_bytes: 1024 * 1024,
        }),
    );
    let mut request_bytes = serde_json::to_vec(&request).expect("encode supervisor request");
    request_bytes.push(b'\n');
    let executable = std::env::current_exe().expect("resolve test executable");
    let mut worker = Command::new(executable)
        .args([
            "--exact",
            "tests::verifier_supervisor_worker_entry",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .expect("spawn isolated supervisor test worker");
    let mut stdin = worker.stdin.take().expect("worker stdin");
    stdin
        .write_all(&request_bytes)
        .and_then(|()| stdin.flush())
        .expect("send command request");
    let stderr = worker.stderr.take().expect("worker stderr");
    let (sender, receiver) = mpsc::sync_channel(4);
    let reader = std::thread::Builder::new()
        .name("test-supervisor-disconnect-reader".into())
        .spawn(move || read_supervisor_messages(stderr, sender))
        .expect("start response reader");
    assert!(matches!(
        receiver.recv_timeout(SUPERVISOR_STARTUP_DEADLINE),
        Ok(Ok(VerificationSupervisorMessage::Started {
            process_id: Some(_),
            error: None
        }))
    ));
    let marker_deadline = Instant::now() + Duration::from_secs(5);
    let child_pid = loop {
        if let Some(pid) = framed_fixture_pid(&marker) {
            break pid;
        }
        assert!(
            Instant::now() < marker_deadline,
            "detached child did not publish its complete PID before parent disconnect"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(stdin);
    let outcome = loop {
        match receiver.recv_timeout(SUPERVISOR_PARENT_CLEANUP_GRACE) {
            Ok(Ok(VerificationSupervisorMessage::Outcome { outcome })) => break outcome,
            Ok(Ok(VerificationSupervisorMessage::Started { .. })) => continue,
            Ok(Ok(VerificationSupervisorMessage::Error { message })) => {
                panic!("supervisor errored after parent disconnect: {message}")
            }
            Ok(Err(error)) => panic!("read disconnect outcome: {error}"),
            Err(error) => panic!("await disconnect outcome: {error}"),
        }
    };
    let status = worker.wait().expect("reap supervisor worker");
    reader.join().expect("join response reader");
    let outcome = ExecutionOutcome::try_from(*outcome).expect("decode outcome");
    assert!(status.success());
    assert!(!outcome.passed);
    assert!(outcome.cleanup_uncertain.is_none());
    let capture = outcome
        .task_output_capture
        .as_ref()
        .expect("captured output after parent disconnect");
    assert!(capture.complete, "capture did not drain: {capture:?}");
    let (stdout_path, stderr_path) = task_output_capture_paths(&capture_directory, &command.id);
    assert_eq!(
        std::fs::metadata(stdout_path)
            .expect("captured stdout")
            .len(),
        0
    );
    assert_eq!(
        std::fs::metadata(stderr_path)
            .expect("captured stderr")
            .len(),
        0
    );
    assert!(
        !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
        "parent disconnect must cancel and reap the detached child"
    );
    let _ = std::fs::remove_file(marker);
    std::fs::remove_dir_all(capture_directory).expect("remove capture directory");
}

#[test]
fn cleanup_uncertainty_stops_scheduler_before_unstarted_work() {
    let commands = vec![
        VerificationCommand::new(
            "a-cleanup",
            "true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        ),
        VerificationCommand::new(
            "b-next",
            "true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        ),
        VerificationCommand::new(
            "c-retry",
            "true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        ),
    ];
    let mut state = SchedulerState::new(commands, 3);
    let current = state.take_ready().expect("first command starts");
    let pending = state.commands.keys().cloned().collect::<BTreeSet<_>>();
    assert_eq!(pending.len(), 2);
    let mut outcome = ExecutionOutcome {
        spawned: true,
        passed: true,
        exit_code: Some(0),
        termination_signal: None,
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: 1,
        timeout_seconds: current.timeout_seconds,
        deadline_ms: 0,
        cleanup_uncertain: None,
        task_output_capture: None,
    };
    let uncertainty = CleanupUncertainty {
        phase: "deadline".into(),
        reason: "injected bounded cleanup deadline".into(),
        remaining_pids: vec![424_242],
        remaining_pids_truncated: false,
    };
    let digest_before_metadata = execution_outcome_digest(&outcome);
    outcome.cleanup_uncertain = Some(uncertainty.clone());
    assert_eq!(
        execution_outcome_digest(&outcome),
        digest_before_metadata,
        "the cleanup metadata itself is outside the existing digest identity"
    );
    outcome.cleanup_uncertain = None;
    apply_cleanup_uncertainty(&mut outcome, uncertainty);
    let diagnostic = String::from_utf8_lossy(&outcome.stderr);
    assert!(diagnostic.contains("cleanup_uncertain"));
    assert!(diagnostic.contains("424242"));
    assert!(!outcome.passed);
    let completed_id = current.id.clone();
    state.complete(current, outcome);

    assert!(state.cleanup_uncertain);
    assert!(!state.metrics.passed);
    assert!(state.take_ready().is_none(), "no later command may start");
    assert_eq!(state.completed, state.total);
    assert!(pending.is_subset(&state.blocked));
    assert!(
        state.metrics.outcomes[&completed_id]
            .cleanup_uncertain
            .as_ref()
            .expect("retain cleanup uncertainty")
            .remaining_pids
            .contains(&424_242)
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn verifier_supervisor_worker_entry() {
    if std::env::var("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST").as_deref() != Ok("1") {
        return;
    }
    if let Err(error) = run_verification_supervisor_stdio() {
        eprintln!("verification supervisor worker failed: {error}");
        std::process::exit(1);
    }
}

#[test]
fn supervisor_message_reader_rejects_eof_after_start_without_outcome() {
    let (sender, receiver) = mpsc::sync_channel(2);
    let started = VerificationSupervisorMessage::Started {
        process_id: Some(123),
        error: None,
    };
    let mut bytes = serde_json::to_vec(&started).expect("encode start message");
    bytes.push(b'\n');

    read_supervisor_messages(std::io::Cursor::new(bytes), sender);

    assert!(matches!(
        receiver
            .recv()
            .expect("read start message")
            .expect("valid start"),
        VerificationSupervisorMessage::Started {
            process_id: Some(123),
            error: None,
        }
    ));
    assert_eq!(
        receiver
            .recv()
            .expect("read EOF error")
            .expect_err("missing outcome must fail closed"),
        "verification supervisor closed before its outcome"
    );
}

#[test]
fn supervisor_outcome_message_roundtrips_u128_boundaries() {
    let outcome = ExecutionOutcome {
        spawned: true,
        passed: false,
        exit_code: None,
        termination_signal: Some(9),
        stdout: vec![0, 255],
        stderr: vec![1, 128],
        stdout_truncated: false,
        stderr_truncated: true,
        output_digest: Some("sha256:probe".into()),
        output_truncated: true,
        timed_out: true,
        elapsed_ms: u128::MAX,
        timeout_seconds: 900,
        deadline_ms: u128::MAX - 1,
        cleanup_uncertain: None,
        task_output_capture: None,
    };
    let expected_digest = execution_outcome_digest(&outcome);
    let encoded = serde_json::to_vec(&VerificationSupervisorMessage::Outcome {
        outcome: Box::new(outcome.clone().into()),
    })
    .expect("encode supervisor outcome");
    let decoded = serde_json::from_slice::<VerificationSupervisorMessage>(&encoded)
        .expect("decode supervisor outcome with exact u128 values");

    let VerificationSupervisorMessage::Outcome { outcome: wire } = decoded else {
        panic!("expected an outcome message");
    };
    let outcome = ExecutionOutcome::try_from(*wire).expect("restore exact outcome values");
    assert_eq!(outcome.elapsed_ms, u128::MAX);
    assert_eq!(outcome.deadline_ms, u128::MAX - 1);
    assert_eq!(execution_outcome_digest(&outcome), expected_digest);
}

#[test]
fn supervisor_outcome_wire_rejects_invalid_u128_values() {
    let outcome = ExecutionOutcome {
        spawned: true,
        passed: true,
        exit_code: Some(0),
        termination_signal: None,
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: 0,
        timeout_seconds: 1,
        deadline_ms: 0,
        cleanup_uncertain: None,
        task_output_capture: None,
    };

    let mut negative = VerificationSupervisorOutcomeWire::from(outcome.clone());
    negative.elapsed_ms = "-1".into();
    let error = ExecutionOutcome::try_from(negative).expect_err("negative must be rejected");
    assert!(error.contains("canonical unsigned decimal"));

    let mut overflow = VerificationSupervisorOutcomeWire::from(outcome.clone());
    overflow.deadline_ms = "340282366920938463463374607431768211456".into();
    let error = ExecutionOutcome::try_from(overflow).expect_err("overflow must be rejected");
    assert!(error.contains("exceeds the supported u128 range"));

    let mut non_string_number = serde_json::to_value(VerificationSupervisorMessage::Outcome {
        outcome: Box::new(VerificationSupervisorOutcomeWire::from(outcome)),
    })
    .expect("encode valid outcome envelope");
    non_string_number["outcome"]["elapsed_ms"] = serde_json::json!(-1);
    assert!(serde_json::from_value::<VerificationSupervisorMessage>(non_string_number).is_err());
}

#[cfg(target_os = "linux")]
#[path = "tests/paired_native_subreapers.rs"]
mod paired_native_subreapers;

#[cfg(target_os = "linux")]
#[path = "tests/private_input_contract.rs"]
mod private_input_contract;
