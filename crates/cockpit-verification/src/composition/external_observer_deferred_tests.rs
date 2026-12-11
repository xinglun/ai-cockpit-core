use super::*;
use cockpit_protocol::{COLLABORATION_CAPABILITY, RuntimeCapabilityBinding};
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

static NEXT_CASE: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let sequence = NEXT_CASE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cockpit-a12-{label}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create composition case directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OwnedWorktrees {
    repository: PathBuf,
    paths: Vec<PathBuf>,
}

struct InaccessibleObserverPeer(libc::pid_t);

impl Drop for InaccessibleObserverPeer {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.0, libc::SIGKILL);
            libc::waitpid(self.0, std::ptr::null_mut(), 0);
        }
    }
}

impl OwnedWorktrees {
    fn new(repository: &Path) -> Self {
        Self {
            repository: repository.to_path_buf(),
            paths: Vec::new(),
        }
    }

    fn retain_for_assertions(&mut self, path: &str) {
        if !path.is_empty() {
            self.paths.push(PathBuf::from(path));
        }
    }
}

impl Drop for OwnedWorktrees {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = Command::new("git")
                .args(["-C"])
                .arg(&self.repository)
                .args(["worktree", "remove", "--force"])
                .arg(path)
                .output();
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir_all(parent);
            }
        }
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("run fixture git command");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git fixture output is UTF-8")
        .trim()
        .into()
}

fn composition_case() -> (TestDir, TestDir, CompositionInput) {
    let repository = TestDir::new("repository");
    git(repository.path(), &["init", "-q"]);
    git(
        repository.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(repository.path(), &["config", "user.name", "Test"]);
    fs::write(repository.path().join("README.md"), "fixture\n").expect("write fixture");
    git(repository.path(), &["add", "."]);
    git(repository.path(), &["commit", "-qm", "fixture"]);
    git(repository.path(), &["branch", "-M", "main"]);
    let head = git(repository.path(), &["rev-parse", "HEAD"]);
    let state = TestDir::new("state");
    let command = CompositionCommand {
        node_id: "safe-noop".into(),
        program: "true".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let input = CompositionInput {
        repository_root: repository.path().to_path_buf(),
        state_dir: state.path().to_path_buf(),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: Digest::sha256_bytes(b"a12 repository"),
            binding_id: "a12-observer-unknown".into(),
            target_branch: "main".into(),
            target_sha: head.clone(),
            participant_work_items: vec!["WI-A12-PROVIDER".into(), "WI-A12-CONSUMER".into()],
            participant_heads: vec![head.clone(), head],
            contract_digests: vec![
                Digest::sha256_bytes(b"provider Contract"),
                Digest::sha256_bytes(b"consumer Contract"),
            ],
            verifier: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "0.2.113".into(),
                runtime_digest: Digest::sha256_bytes(b"a12 Runtime"),
                capability: COLLABORATION_CAPABILITY.into(),
            },
        },
        identity: CompositionIdentity::default(),
        reusable_node_ids: vec!["safe-noop".into()],
        commands: vec![command],
        preconditions: vec![CompositionPrecondition::satisfied("bound")],
        timeout_seconds: 30,
    };
    (repository, state, input)
}

fn real_parent_guard_predecessor(
    input: &CompositionInput,
    expected_verifier_spawns: usize,
) -> CompositionAttempt {
    let io = TestDir::new("parent-guard-io");
    let input_path = io.path().join("input.json");
    let output_path = io.path().join("output.json");
    fs::write(&input_path, serde_json::to_vec(input).expect("input")).expect("write input");
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args(["external_observer_test_child_entry", "--nocapture"])
        .env("AI_COCKPIT_A12_CHILD_INPUT", &input_path)
        .env("AI_COCKPIT_A12_CHILD_OUTPUT", &output_path)
        .env("AI_COCKPIT_A12_UNKNOWN_PATH", "")
        .env("AI_COCKPIT_A12_GENERATION", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn owned test supervisor");
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let kill = child.kill();
                let cleanup_deadline = Instant::now() + Duration::from_secs(2);
                let mut reaped = false;
                while Instant::now() < cleanup_deadline {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        reaped = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                panic!(
                    "parent guard fixture did not finish naturally: pid={pid} kill={kill:?} reaped={reaped}; rescue is not a pass"
                );
            }
            Err(error) => panic!(
                "parent guard fixture wait ownership unknown: pid={pid} error={error}; no signal authorized"
            ),
        }
    };
    assert!(status.success(), "owned supervisor exited {status}");
    let result: Result<CompositionAttempt, String> = serde_json::from_slice(
        &fs::read(&output_path)
            .expect("real child must publish its output; zero tests is not success"),
    )
    .expect("child result");
    let attempt = result.expect("completed predecessor");
    assert_eq!(attempt.owner_pid, Some(pid));
    assert_eq!(
        attempt
            .supervisor_receipt
            .as_ref()
            .expect("actual receipt")
            .supervisor
            .process_id,
        pid
    );
    assert_eq!(attempt.processes_spawned, expected_verifier_spawns);
    attempt
}

fn parent_guard_catalog(
    input: &CompositionInput,
    previous: &CompositionAttempt,
    release_may_have_been_delivered: bool,
    child_reaped: bool,
    include_child: bool,
) -> CompositionParentCatalog {
    let receipt = previous
        .supervisor_receipt
        .as_ref()
        .expect("real predecessor receipt");
    let identity = CompositionParentIdentity {
        attempt_id: receipt.attempt_id.clone(),
        run_nonce: receipt.run_nonce.clone(),
        binding: previous.binding.clone(),
        launch_input_identity: input.identity.clone(),
        generation: receipt.generation,
        owner: receipt.owner.clone(),
        child_pid: receipt.supervisor.process_id,
        observed_supervisor: Some(receipt.supervisor.clone()),
        registered_receipt: Some(receipt.clone()),
        command_plan_digest: receipt.command_plan_digest.clone(),
        input_environment_digest: receipt.input_environment_digest.clone(),
        attempt_started_at_unix_nanos: previous.recorded_at_unix_nanos,
    };
    let failure = CompositionParentObservation::new(
        identity.clone(),
        CompositionParentEvent::Failure {
            phase: "injected_parent_eof".into(),
            diagnostic: "test parent transport failure".into(),
            release_may_have_been_delivered,
        },
        previous.recorded_at_unix_nanos + 1,
    )
    .expect("failure fact");
    let cleanup = CompositionParentObservation::new(
        identity,
        CompositionParentEvent::Cleanup {
            failure_observation_id: failure.observation_id.clone(),
            facts: CompositionParentCleanup {
                child_reaped: Some(child_reaped),
                exit_code: child_reaped.then_some(0),
                termination_signal: None,
                actions: Vec::new(),
                diagnostic: None,
            },
        },
        previous.recorded_at_unix_nanos + 2,
    )
    .expect("cleanup fact");
    CompositionParentCatalog::from_native_observations(
        if include_child {
            vec![previous.clone()]
        } else {
            Vec::new()
        },
        vec![failure, cleanup],
    )
    .expect("typed guard catalog")
    .with_native_registrations(Vec::new())
    .expect("fixture native catalog")
}

fn next_parent_guard_receipt(
    input: &CompositionInput,
    previous: &CompositionAttempt,
) -> CompositionSupervisorReceipt {
    let mut next = previous.supervisor_receipt.clone().expect("receipt");
    next.run_nonce = new_composition_run_nonce();
    next.attempt_id = new_supervised_composition_attempt_id(input, &next.run_nonce);
    next
}

#[test]
fn parent_failure_pre_release_without_child_record_calls_the_safe_fresh_guard() {
    let (_repository, state, mut input) = composition_case();
    input.timeout_seconds = 1;
    input.preconditions.push(CompositionPrecondition {
        name: "parent_guard_zero_execution".into(),
        satisfied: false,
        reason: "injected_before_execute_node".into(),
    });
    let previous = real_parent_guard_predecessor(&input, 0);
    assert_eq!(
        previous.failure.as_deref(),
        Some("precondition_failed:parent_guard_zero_execution:injected_before_execute_node")
    );
    assert!(!previous.passed);
    assert!(
        previous.isolated_worktree.is_empty(),
        "must reject before worktree preparation"
    );
    assert!(previous.execution_records.is_empty());
    assert!(!state.path().join("a12-verifier-spawns").exists());
    let raw =
        fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("original raw");
    let catalog = parent_guard_catalog(&input, &previous, false, true, false);
    let view = catalog
        .latest_for_binding(&input.binding)
        .expect("failed parent");
    assert!(view.child_attempt.is_none());
    let next = next_parent_guard_receipt(&input, &previous);
    require_safe_new_attempt_after_parent_failure(&view, Some(&next))
        .expect("real guard permits zero-verifier, reaped, pre-Release boundary");
    assert_eq!(
        fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("unchanged raw"),
        raw
    );
}

#[test]
fn parent_failure_post_release_real_cleanup_calls_fresh_guard_and_rejects_unsafe_variants() {
    let (_repository, state, mut input) = composition_case();
    input.timeout_seconds = 1;
    let previous = real_parent_guard_predecessor(&input, 1);
    assert!(previous.passed);
    assert!(
        previous
            .supervisor_receipt
            .as_ref()
            .expect("receipt")
            .descendants_reaped_to_echild
    );
    let (worktree, parent) =
        validated_composition_paths(&previous, previous.owner_pid.expect("owner"))
            .expect("actual owned paths");
    assert!(!worktree.exists() && !parent.exists());
    assert!(child_resources_are_proven_clean(&previous));
    let raw = fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("raw");
    let catalog = parent_guard_catalog(&input, &previous, true, true, true);
    let view = catalog
        .latest_for_binding(&input.binding)
        .expect("failed parent");
    let next = next_parent_guard_receipt(&input, &previous);
    require_safe_new_attempt_after_parent_failure(&view, Some(&next))
        .expect("actual guard allows safe fresh identity");
    let mut same_nonce = next.clone();
    same_nonce.run_nonce = previous
        .supervisor_receipt
        .as_ref()
        .expect("receipt")
        .run_nonce
        .clone();
    let mut changed_identity = input.clone();
    changed_identity.identity.interface_digest =
        Digest::sha256_bytes(b"same nonce different attempt");
    same_nonce.attempt_id =
        new_supervised_composition_attempt_id(&changed_identity, &same_nonce.run_nonce);
    assert!(require_safe_new_attempt_after_parent_failure(&view, Some(&same_nonce)).is_err());
    let unreaped = parent_guard_catalog(&input, &previous, true, false, true);
    assert!(
        require_safe_new_attempt_after_parent_failure(
            &unreaped.latest_for_binding(&input.binding).expect("view"),
            Some(&next)
        )
        .is_err()
    );
    let mut retained = previous.clone();
    retained.cleanup_disposition = CompositionCleanupDisposition::Retained;
    let retained = parent_guard_catalog(&input, &retained, true, true, true);
    assert!(
        require_safe_new_attempt_after_parent_failure(
            &retained.latest_for_binding(&input.binding).expect("view"),
            Some(&next)
        )
        .is_err()
    );
    assert_eq!(
        fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("unchanged raw"),
        raw
    );
    assert_eq!(
        fs::read(state.path().join("a12-verifier-spawns")).expect("one actual verifier"),
        b"x"
    );
}

#[test]
fn parent_failure_between_reuse_acceptance_and_final_recheck_cannot_finish_green() {
    let (_repository, state, mut input) = composition_case();
    input.timeout_seconds = 1;
    let previous = real_parent_guard_predecessor(&input, 1);
    assert!(is_reusable_terminal_attempt(&previous));
    let original = fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("raw");
    let clean =
        CompositionParentCatalog::from_native_observations(vec![previous.clone()], Vec::new())
            .expect("clean catalog")
            .with_native_registrations(Vec::new())
            .expect("native fixture");
    let failed = parent_guard_catalog(&input, &previous, true, true, true);
    let loads = std::cell::Cell::new(0);
    let load = || {
        loads.set(loads.get() + 1);
        Ok(if loads.get() <= 2 {
            clean.clone()
        } else {
            failed.clone()
        })
    };
    let accepted = Arc::new(AtomicBool::new(false));
    let accepted_in_gate = Arc::clone(&accepted);
    let check: ProcessAdmissionCheck = Arc::new(move |_, accept| {
        accept()?;
        accepted_in_gate.store(true, Ordering::SeqCst);
        Ok(())
    });
    let gate: ProcessStartGate =
        Arc::new(|_, _| panic!("a reuse must never start a second verifier"));
    let observe = |_worktree: &Path| Ok(None);
    let result = run_composition_inner_with_observer(
        input,
        Some(check),
        Some(gate),
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: Some(&load),
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| panic!("no current supervisor receipt"),
            final_observation: FinalWorktreeObservation::Real,
        },
    );
    assert!(
        accepted.load(Ordering::SeqCst),
        "must exercise actual accept_reuse, not early rejection"
    );
    assert_eq!(loads.get(), 3, "initial, accept, and final catalog reads");
    assert!(
        matches!(result, Err(CompositionError::UnknownAttemptOwner { .. })),
        "late parent failure cannot produce a successful final attempt: {result:?}"
    );
    assert_eq!(
        fs::read(state.path().join("a12-verifier-spawns")).expect("one actual verifier"),
        b"x"
    );
    assert_eq!(
        fs::read(attempt_record_path(state.path(), &previous.attempt_id)).expect("unchanged raw"),
        original
    );
    let entries = fs::read_dir(state.path()).expect("native attempt state");
    let incomplete = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let attempt: CompositionAttempt =
                serde_json::from_slice(&fs::read(&path).expect("raw attempt"))
                    .expect("raw attempt JSON");
            (attempt.attempt_id != previous.attempt_id).then_some(attempt)
        })
        .collect::<Vec<_>>();
    assert_eq!(incomplete.len(), 1);
    assert!(
        !incomplete[0].passed,
        "late failure cannot persist a green terminal"
    );
}

fn real_eacces_is_testable_without_ptrace_capability() -> bool {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("skipping real EACCES observer case: root may bypass procfs ptrace checks");
        false
    } else {
        true
    }
}

fn observer_diagnostic_process_id(error: &str) -> Option<libc::pid_t> {
    let error = error
        .strip_prefix("verifier_process_state_unknown:")
        .unwrap_or(error);
    let rest = error.strip_prefix("cannot inspect process pid=")?;
    rest.split_ascii_whitespace().next()?.parse().ok()
}

fn require_controlled_eacces_observation(
    child_pid: libc::pid_t,
    observation: Result<Option<u32>, String>,
) -> Result<Option<u32>, String> {
    match observation {
        Err(error) if observer_diagnostic_process_id(&error) == Some(child_pid) => Err(error),
        Err(error) => panic!(
            "observer encountered another process instead of controlled child pid={child_pid}: {error}"
        ),
        Ok(Some(process_id)) => {
            panic!("expected unknown EACCES observation, found readable process {process_id}")
        }
        Ok(None) => panic!("expected EACCES observation, found no process"),
    }
}

fn observe_real_eacces_worktree_process(worktree: &Path) -> Result<Option<u32>, String> {
    let worktree = fs::canonicalize(worktree).map_err(|error| error.to_string())?;
    let worktree_c =
        CString::new(worktree.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
    let mut ready_pipe = [0; 2];
    if unsafe { libc::pipe(ready_pipe.as_mut_ptr()) } != 0 {
        return Err(format!(
            "cannot create EACCES child readiness pipe: {}",
            std::io::Error::last_os_error()
        ));
    }
    let child_pid = unsafe { libc::fork() };
    if child_pid < 0 {
        unsafe {
            libc::close(ready_pipe[0]);
            libc::close(ready_pipe[1]);
        }
        return Err(format!(
            "cannot fork EACCES child: {}",
            std::io::Error::last_os_error()
        ));
    }
    if child_pid == 0 {
        unsafe {
            libc::close(ready_pipe[0]);
            if libc::chdir(worktree_c.as_ptr()) != 0 {
                libc::_exit(111);
            }
            if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
                libc::_exit(112);
            }
            let ready = b'R';
            if libc::write(ready_pipe[1], (&ready as *const u8).cast(), 1) != 1 {
                libc::_exit(113);
            }
            libc::close(ready_pipe[1]);
            loop {
                libc::pause();
            }
        }
    }
    let peer = InaccessibleObserverPeer(child_pid);
    unsafe {
        libc::close(ready_pipe[1]);
    }
    let mut ready = 0_u8;
    let read_result = unsafe { libc::read(ready_pipe[0], (&mut ready as *mut u8).cast(), 1) };
    unsafe {
        libc::close(ready_pipe[0]);
    }
    if read_result != 1 || ready != b'R' {
        drop(peer);
        return Err("EACCES child failed to report its controlled state".into());
    }
    let process_stat = fs::read_to_string(format!("/proc/{child_pid}/stat"))
        .map_err(|error| format!("cannot read controlled process stat: {error}"))?;
    parse_linux_process_stat(child_pid as u32, &process_stat)
        .map_err(|error| format!("cannot parse controlled process identity: {error}"))?;
    let denied_cwd = match fs::read_link(format!("/proc/{child_pid}/cwd")) {
        Ok(path) => {
            drop(peer);
            return Err(format!(
                "controlled child cwd was unexpectedly readable: {}",
                path.display()
            ));
        }
        Err(error) => error,
    };
    if denied_cwd.raw_os_error() != Some(libc::EACCES) {
        drop(peer);
        return Err(format!(
            "controlled child did not produce EACCES for cwd: {denied_cwd}"
        ));
    }
    let observation = verifier_process_using_worktree_for_test_pid(&worktree, child_pid as u32);
    drop(peer);
    require_controlled_eacces_observation(child_pid, observation)
}

fn run_supervisor_case(input: &CompositionInput, unknown_path: &str) -> CompositionAttempt {
    run_supervisor_case_with_generation(input, unknown_path, 1)
}

fn run_supervisor_case_with_generation(
    input: &CompositionInput,
    unknown_path: &str,
    generation: u64,
) -> CompositionAttempt {
    run_supervisor_case_result(input, unknown_path, generation).expect("supervisor fixture attempt")
}

fn run_supervisor_case_result(
    input: &CompositionInput,
    unknown_path: &str,
    generation: u64,
) -> Result<CompositionAttempt, String> {
    let io = TestDir::new("supervisor-io");
    let input_path = io.path().join("input.json");
    let output_path = io.path().join("output.json");
    fs::write(
        &input_path,
        serde_json::to_vec(input).expect("serialize input"),
    )
    .expect("write input");
    let output = Command::new(std::env::current_exe().expect("unit test binary"))
        .args(["external_observer_test_child_entry", "--nocapture"])
        .env("AI_COCKPIT_A12_CHILD_INPUT", &input_path)
        .env("AI_COCKPIT_A12_CHILD_OUTPUT", &output_path)
        .env("AI_COCKPIT_A12_UNKNOWN_PATH", unknown_path)
        .env("AI_COCKPIT_A12_GENERATION", generation.to_string())
        .output()
        .expect("run isolated composition supervisor fixture");
    assert!(
        output.status.success(),
        "supervisor fixture: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Result<CompositionAttempt, String> =
        serde_json::from_slice(&fs::read(&output_path).expect("supervisor fixture output"))
            .expect("decode supervisor fixture result");
    result
}

#[derive(Clone, Copy)]
enum DeniedReuseFinalObservation {
    Clean,
    ProcfsCwdEacces,
    Active(u32),
}

fn injected_procfs_cwd_eacces(process_id: u32) -> String {
    let identity = format!(
        "observed(pid={process_id},starttime_ticks=7,pgid={process_id},sid={process_id},state=S)"
    );
    format!(
        "cannot inspect process pid={process_id} filter_uid=Some({}) phase=procfs.cwd error_kind=PermissionDenied errno={} identity_state=observed identity_before={identity} identity_after={identity} message=Permission denied (os error {}) working directory",
        unsafe { libc::geteuid() },
        libc::EACCES,
        libc::EACCES
    )
}

fn run_denied_reuse_with_final_observation(
    input: CompositionInput,
    previous_worktree: PathBuf,
    final_observation: DeniedReuseFinalObservation,
) -> CompositionAttempt {
    const DENIAL: &str =
        "composition_reuse_not_admitted:safe-noop:coordination_safely_paused:late-request";

    let admission_checked = Arc::new(AtomicBool::new(false));
    let admission_checked_in_gate = Arc::clone(&admission_checked);
    let admission_check: ProcessAdmissionCheck = Arc::new(move |node_id, _accept| {
        assert_eq!(node_id, "safe-noop");
        admission_checked_in_gate.store(true, Ordering::SeqCst);
        Err("coordination_safely_paused:late-request".into())
    });
    let start_gate_called = Arc::new(AtomicBool::new(false));
    let start_gate_called_in_gate = Arc::clone(&start_gate_called);
    let process_start_gate: ProcessStartGate = Arc::new(move |_, _spawn| {
        start_gate_called_in_gate.store(true, Ordering::SeqCst);
        Err("process start gate must not run for a denied reuse".into())
    });
    let state_dir = input.state_dir.clone();
    let observe = move |worktree: &Path| {
        if worktree == previous_worktree {
            return Ok(None);
        }

        assert!(worktree.is_dir(), "final observer sees the live worktree");
        let persisted = fs::read_dir(&state_dir)
            .expect("enumerate attempt state before final observation")
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if !path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                {
                    return None;
                }
                let bytes = fs::read(path).ok()?;
                let attempt: CompositionAttempt = serde_json::from_slice(&bytes).ok()?;
                (Path::new(&attempt.isolated_worktree) == worktree).then_some(attempt)
            })
            .next()
            .expect("durable attempt for final-observed worktree");
        assert_eq!(persisted.failure.as_deref(), Some(DENIAL));
        assert!(!persisted.passed);
        assert_eq!(persisted.processes_spawned, 0);
        assert!(persisted.execution_records.is_empty());
        assert!(persisted.supervisor_receipt.is_none());

        match final_observation {
            DeniedReuseFinalObservation::Clean => Ok(None),
            DeniedReuseFinalObservation::ProcfsCwdEacces => Err(injected_procfs_cwd_eacces(4242)),
            DeniedReuseFinalObservation::Active(process_id) => Ok(Some(process_id)),
        }
    };
    let attempt = run_composition_inner_with_observer(
        input,
        Some(admission_check),
        Some(process_start_gate),
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| {
                panic!("an attempt without a supervisor receipt must not reap descendants")
            },
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("denied reuse returns a durable fail-closed attempt");

    assert!(admission_checked.load(Ordering::SeqCst));
    assert!(!start_gate_called.load(Ordering::SeqCst));
    assert!(!attempt.passed);
    assert_ne!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    assert_eq!(attempt.processes_spawned, 0);
    assert!(attempt.execution_records.is_empty());
    attempt
}

fn save_attempt_json(state: &Path, attempt_id: &str, name: &str) -> serde_json::Value {
    let path = attempt_record_path(state, attempt_id);
    let bytes = fs::read(path).expect("durable attempt bytes");
    if let Ok(directory) = std::env::var("AI_COCKPIT_A12_EVIDENCE_DIR") {
        fs::create_dir_all(&directory).expect("create A12 diagnostic directory");
        fs::write(Path::new(&directory).join(name), &bytes)
            .expect("save exact A12 diagnostic attempt bytes");
    }
    serde_json::from_slice(&bytes).expect("durable attempt JSON")
}

#[test]
fn procfs_fd_directory_formatter_reports_removed_fixture_stat_as_enoent() {
    let proc_root = TestDir::new("fd-directory-enoent");
    let process_id = 248778;
    let process_dir = proc_root.path().join(process_id.to_string());
    fs::create_dir(&process_dir).expect("create fixture process");
    let stat_path = process_dir.join("stat");
    let mut fields = vec!["0"; 20];
    fields[0] = "R";
    fields[2] = "38553";
    fields[3] = "38553";
    fields[19] = "86173";
    fs::write(
        &stat_path,
        format!("{process_id} (fixture) {}", fields.join(" ")),
    )
    .expect("write fixture identity");
    let before = read_linux_process_identity(proc_root.path(), process_id);
    assert_eq!(
        before.as_ref().expect("observed before").start_time_ticks,
        86173
    );
    fs::remove_file(&stat_path).expect("remove only fixture stat");

    let error = std::io::Error::from_raw_os_error(libc::EACCES);
    let diagnostic = linux_process_observation_error(
        proc_root.path(),
        process_id,
        Some(1001),
        "procfs.fd-directory",
        &error,
        &before,
    );
    let missing = std::io::Error::from_raw_os_error(libc::ENOENT);
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(
        diagnostic,
        format!(
            "cannot inspect process pid=248778 filter_uid=Some(1001) phase=procfs.fd-directory error_kind=PermissionDenied errno=13 identity_state=unknown identity_before=observed(pid=248778,starttime_ticks=86173,pgid=38553,sid=38553,state=R) identity_after=unknown(identity stat read failed error_kind=NotFound errno=2: {missing}) message={error} file descriptors"
        )
    );
    assert!(process_dir.is_dir());
    assert!(!stat_path.exists());
}

#[test]
fn procfs_fd_directory_esrch_diagnostic_replay_retains_no_receipt_attempt() {
    const DIAGNOSTIC: &str = "cannot inspect process pid=248778 filter_uid=Some(1001) phase=procfs.fd-directory error_kind=PermissionDenied errno=13 identity_state=unknown identity_before=observed(pid=248778,starttime_ticks=86173,pgid=38553,sid=38553,state=R) identity_after=unknown(identity stat read failed error_kind=Uncategorized errno=3: No such process (os error 3)) message=Permission denied (os error 13) file descriptors";
    let (repository, state, input) = composition_case();
    let observe = |worktree: &Path| {
        assert!(worktree.is_dir());
        Err(DIAGNOSTIC.to_owned())
    };
    let mut worktrees = OwnedWorktrees::new(repository.path());
    let attempt = run_composition_inner_with_observer(
        input,
        None,
        None,
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| panic!("no supervisor receipt must not reap descendants"),
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("durable fail-closed replay attempt");
    worktrees.retain_for_assertions(&attempt.isolated_worktree);
    assert!(!attempt.passed);
    assert_eq!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!attempt.execution_evidence_complete);
    assert!(attempt.owned_tree_termination_unknown);
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    assert!(attempt.cleanup.is_none());
    assert!(attempt.supervisor_receipt.is_none());
    assert_eq!(
        attempt.failure.as_deref(),
        Some(format!("verifier_process_state_unknown:{DIAGNOSTIC}").as_str())
    );
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records.len(), 1);
    let execution = &attempt.execution_records[0];
    assert!(execution.spawned);
    assert!(!execution.reused);
    assert!(execution.passed);
    assert_eq!(execution.exit_code, Some(0));
    let worktree = Path::new(&attempt.isolated_worktree);
    assert!(worktree.is_dir());
    assert!(worktree_is_registered(repository.path(), worktree).expect("retained registration"));
    let persisted = save_attempt_json(
        state.path(),
        &attempt.attempt_id,
        "fd-directory-esrch-replay.json",
    );
    assert_eq!(
        persisted,
        serde_json::to_value(&attempt).expect("returned attempt JSON")
    );
}

#[test]
fn external_observer_test_child_entry() {
    let (Ok(input_path), Ok(output_path), Ok(unknown_path)) = (
        std::env::var("AI_COCKPIT_A12_CHILD_INPUT"),
        std::env::var("AI_COCKPIT_A12_CHILD_OUTPUT"),
        std::env::var("AI_COCKPIT_A12_UNKNOWN_PATH"),
    ) else {
        return;
    };
    let input: CompositionInput =
        serde_json::from_slice(&fs::read(input_path).expect("child input"))
            .expect("child input JSON");
    let backend = initialize_composition_supervisor_backend().expect("Linux subreaper");
    assert_eq!(backend, CompositionSupervisorBackend::LinuxSubreaper);
    let process = current_composition_process_identity().expect("supervisor identity");
    let run_nonce = new_composition_run_nonce();
    let attempt_id = new_supervised_composition_attempt_id(&input, &run_nonce);
    let generation = std::env::var("AI_COCKPIT_A12_GENERATION")
        .expect("child generation")
        .parse()
        .expect("numeric child generation");
    let receipt = CompositionSupervisorReceipt {
        schema_version: 1,
        backend,
        attempt_id: attempt_id.clone(),
        run_nonce,
        generation,
        registered_scope: None,
        owner: process.clone(),
        supervisor: process,
        linux_boot_id: composition_linux_boot_id().expect("Linux boot identity"),
        environment_digest: Digest::sha256_bytes(b"a12 supervisor environment"),
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: input.binding.verifier.runtime_digest.clone(),
        repository_id: input.binding.repository_id.clone(),
        target_sha: input.binding.target_sha.clone(),
        snapshot_digest: composition_target_snapshot_digest(&input).expect("bound target snapshot"),
        command_plan_digest: composition_commands_digest(&input.commands),
        input_environment_digest: composition_input_environment_digest(&input),
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    };
    let check: ProcessAdmissionCheck = Arc::new(|_, accept| accept());
    let spawn_marker = input.state_dir.join("a12-verifier-spawns");
    let gate: ProcessStartGate = if unknown_path.starts_with("deny:") {
        Arc::new(|_, _| Err("injected current admission denial".into()))
    } else {
        Arc::new(move |_, spawn| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&spawn_marker)
                .and_then(|mut marker| marker.write_all(b"x"))
                .map_err(|error| format!("cannot mark A12 verifier spawn: {error}"))?;
            spawn()
        })
    };
    let observe = |path: &Path| {
        if unknown_path == "real-eacces" {
            observe_real_eacces_worktree_process(path)
        } else if let Some(active_path) = unknown_path.strip_prefix("active:")
            && path.to_string_lossy() == active_path
        {
            Ok(Some(std::process::id()))
        } else if unknown_path == "*"
            || path.to_string_lossy() == unknown_path
            || unknown_path
                .strip_prefix("deny:")
                .is_some_and(|denied_path| path.to_string_lossy() == denied_path)
        {
            Err("injected external /proc cwd observation error".into())
        } else {
            Ok(None)
        }
    };
    let result = run_composition_inner_with_observer(
        input,
        Some(check),
        Some(gate),
        Some(receipt),
        Some(attempt_id),
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| {
                if unknown_path == "owned-proof-unknown" {
                    Err("injected owned descendant reap uncertainty".into())
                } else {
                    reap_composition_supervisor_descendants()
                }
            },
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .map_err(|error| error.to_string());
    fs::write(
        output_path,
        serde_json::to_vec(&result).expect("serialize child result"),
    )
    .expect("write child result");
}

#[test]
fn real_eacces_fixture_rejects_a_diagnostic_for_another_pid() {
    let mismatch = std::panic::catch_unwind(|| {
        require_controlled_eacces_observation(
            4242,
            Err("cannot inspect process pid=4343 phase=procfs.cwd errno=13".into()),
        )
    });

    assert!(
        mismatch.is_err(),
        "a sibling process diagnostic must fail the fixture, not become expected Unknown"
    );
}

#[test]
fn real_eacces_fixture_rejects_a_pid_prefix_collision() {
    let mismatch = std::panic::catch_unwind(|| {
        require_controlled_eacces_observation(
            4242,
            Err("cannot inspect process pid=42420 phase=procfs.cwd errno=13".into()),
        )
    });

    assert!(
        mismatch.is_err(),
        "a diagnostic PID with the controlled PID as a prefix must fail the fixture"
    );
}

#[test]
fn admission_change_blocks_reuse_with_controlled_clean_unknown_and_active_observations() {
    for observation in [
        DeniedReuseFinalObservation::Clean,
        DeniedReuseFinalObservation::ProcfsCwdEacces,
        DeniedReuseFinalObservation::Active(4242),
    ] {
        let (repository, _state, input) = composition_case();
        let first = run_supervisor_case(&input, "");
        assert!(first.passed);
        assert!(is_reusable_terminal_attempt(&first));
        assert_eq!(
            first.cleanup_disposition,
            CompositionCleanupDisposition::Cleaned
        );
        assert_eq!(first.processes_spawned, 1);
        assert_eq!(first.execution_records.len(), 1);
        let previous_worktree = PathBuf::from(&first.isolated_worktree);
        assert!(!previous_worktree.exists());

        let mut worktrees = OwnedWorktrees::new(repository.path());
        worktrees.retain_for_assertions(&first.isolated_worktree);
        let blocked =
            run_denied_reuse_with_final_observation(input, previous_worktree, observation);
        worktrees.retain_for_assertions(&blocked.isolated_worktree);
        assert!(blocked.supervisor_receipt.is_none());

        let worktree = Path::new(&blocked.isolated_worktree);
        match observation {
            DeniedReuseFinalObservation::Clean => {
                assert_eq!(
                    blocked.failure.as_deref(),
                    Some(
                        "composition_reuse_not_admitted:safe-noop:coordination_safely_paused:late-request"
                    )
                );
                assert_eq!(
                    blocked.cleanup_disposition,
                    CompositionCleanupDisposition::Cleaned
                );
                assert_eq!(
                    blocked.execution_outcome,
                    CompositionExecutionOutcome::Failed
                );
                assert!(blocked.execution_evidence_complete);
                assert!(
                    blocked
                        .cleanup
                        .as_ref()
                        .is_some_and(|cleanup| cleanup.removed && cleanup.error.is_none())
                );
                assert!(!worktree.exists());
                assert!(
                    !worktree_is_registered(repository.path(), worktree)
                        .expect("verify clean worktree registration")
                );
            }
            DeniedReuseFinalObservation::ProcfsCwdEacces => {
                assert_eq!(
                    blocked.failure.as_deref(),
                    Some(
                        format!(
                            "verifier_process_state_unknown:{}",
                            injected_procfs_cwd_eacces(4242)
                        )
                        .as_str()
                    )
                );
                assert_eq!(
                    blocked.cleanup_disposition,
                    CompositionCleanupDisposition::Retained
                );
                assert_eq!(
                    blocked.execution_outcome,
                    CompositionExecutionOutcome::Unknown
                );
                assert!(!blocked.execution_evidence_complete);
                assert!(blocked.owned_tree_termination_unknown);
                assert!(blocked.cleanup.is_none());
                assert!(worktree.is_dir());
                assert!(
                    worktree_is_registered(repository.path(), worktree)
                        .expect("verify unknown worktree registration")
                );
            }
            DeniedReuseFinalObservation::Active(process_id) => {
                assert_eq!(
                    blocked.failure.as_deref(),
                    Some(format!("verifier_descendant_active:{process_id}").as_str())
                );
                assert_eq!(
                    blocked.cleanup_disposition,
                    CompositionCleanupDisposition::Retained
                );
                assert_eq!(
                    blocked.execution_outcome,
                    CompositionExecutionOutcome::Failed
                );
                assert!(blocked.execution_evidence_complete);
                assert!(!blocked.owned_tree_termination_unknown);
                assert!(blocked.cleanup.is_none());
                assert!(worktree.is_dir());
                assert!(
                    worktree_is_registered(repository.path(), worktree)
                        .expect("verify active worktree registration")
                );
            }
        }
    }
}

#[test]
fn complete_owned_execution_survives_external_unknown_and_retries_fresh_noop() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("real EACCES observer tests are serialized");
    if !real_eacces_is_testable_without_ptrace_capability() {
        return;
    }
    let (repository, state, input) = composition_case();
    let mut worktrees = OwnedWorktrees::new(repository.path());
    let first = run_supervisor_case(&input, "real-eacces");
    worktrees.retain_for_assertions(&first.isolated_worktree);
    let first_raw = save_attempt_json(state.path(), &first.attempt_id, "first.raw.json");
    assert_eq!(first_raw["executionRecords"][0]["exitCode"], 0);
    assert_eq!(
        first_raw["supervisorReceipt"]["descendantsReapedToEchild"],
        true
    );
    assert_eq!(
        first_raw["supervisorReceipt"]["attemptId"],
        first.attempt_id
    );
    assert_eq!(first_raw["processesSpawned"], 1);
    assert!(Path::new(&first.isolated_worktree).is_dir());
    assert!(
        worktree_is_registered(repository.path(), Path::new(&first.isolated_worktree))
            .expect("old worktree registration")
    );

    let second = run_supervisor_case(&input, &first.isolated_worktree);
    worktrees.retain_for_assertions(&second.isolated_worktree);
    let second_raw = save_attempt_json(state.path(), &second.attempt_id, "second.raw.json");

    assert_eq!(first_raw["executionOutcome"], "passed");
    assert_eq!(first_raw["executionEvidenceComplete"], true);
    assert_eq!(first_raw["cleanupDisposition"], "deferred");
    assert_eq!(first_raw["cleanup"]["attempted"], false);
    assert_eq!(first_raw["cleanup"]["removed"], false);
    let diagnostic = first_raw["cleanup"]["error"]
        .as_str()
        .expect("durable process observation diagnostic");
    assert!(diagnostic.contains("phase=procfs.cwd"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("errno={}", libc::EACCES)),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("identity_state=observed"),
        "{diagnostic}"
    );
    assert_eq!(second_raw["processesSpawned"], 1);
    assert_eq!(second_raw["executionOutcome"], "passed");
    assert_ne!(second.attempt_id, first.attempt_id);
    assert_ne!(second.isolated_worktree, first.isolated_worktree);
    assert_ne!(
        second
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce),
        first
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce)
    );
    assert_eq!(second.execution_records.len(), 1);
    assert!(!second.execution_records[0].reused);
    assert!(Path::new(&first.isolated_worktree).is_dir());
    assert!(
        worktree_is_registered(repository.path(), Path::new(&first.isolated_worktree))
            .expect("old registration remains after fresh retry")
    );
}

#[test]
fn external_unknown_without_current_owned_proof_retains_unknown() {
    let (repository, state, input) = composition_case();
    let mut worktrees = OwnedWorktrees::new(repository.path());
    let first = run_supervisor_case(&input, "owned-proof-unknown");
    worktrees.retain_for_assertions(&first.isolated_worktree);
    let raw = save_attempt_json(state.path(), &first.attempt_id, "no-proof.raw.json");
    assert_eq!(raw["executionRecords"][0]["exitCode"], 0);
    assert_eq!(raw["supervisorReceipt"]["descendantsReapedToEchild"], false);
    assert_eq!(raw["ownedTreeTerminationUnknown"], true);
    assert_eq!(raw["executionOutcome"], "unknown");
    assert_eq!(raw["executionEvidenceComplete"], false);
    assert_eq!(raw["cleanupDisposition"], "retained");
    assert!(Path::new(&first.isolated_worktree).is_dir());
    let retry = run_supervisor_case_result(&input, "", 1)
        .expect_err("clean external observer cannot replace missing owned-tree proof");
    assert!(
        retry.contains("has no verifiable owner; preserving its worktree"),
        "unexpected recovery rejection: {retry}"
    );
    assert_eq!(
        fs::read(state.path().join("a12-verifier-spawns")).expect("spawn marker"),
        b"x",
        "retry must not start another verifier"
    );
    assert!(Path::new(&first.isolated_worktree).is_dir());
    assert!(
        worktree_is_registered(repository.path(), Path::new(&first.isolated_worktree))
            .expect("old worktree registration")
    );
}

#[test]
fn no_receipt_execution_record_survives_clean_and_procfs_eacces_observations() {
    let (repository, state, input) = composition_case();
    let observe_clean = |_worktree: &Path| Ok(None);
    let reap_without_receipt = || -> Result<(), String> {
        panic!("an attempt without a supervisor receipt must not reap descendants")
    };
    let clean = run_composition_inner_with_observer(
        input,
        None,
        None,
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe_clean,
            reap_owned_descendants: &reap_without_receipt,
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("clean observation attempt");
    let clean_raw = save_attempt_json(state.path(), &clean.attempt_id, "no-receipt-clean.json");
    assert_eq!(
        clean_raw,
        serde_json::to_value(&clean).expect("clean attempt JSON")
    );
    assert_eq!(clean_raw["executionRecords"][0]["nodeId"], "safe-noop");
    assert_eq!(clean_raw["executionRecords"][0]["exitCode"], 0);
    assert_eq!(clean_raw["executionRecords"][0]["spawned"], true);
    assert_eq!(clean_raw["executionRecords"][0]["reused"], false);
    assert_eq!(clean_raw["executionOutcome"], "passed");
    assert_eq!(clean_raw["cleanupDisposition"], "cleaned");
    assert!(clean.supervisor_receipt.is_none());
    assert!(!clean.is_coherent_successful_terminal());
    assert!(!Path::new(&clean.isolated_worktree).exists());
    assert!(
        !git(repository.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == format!("worktree {}", clean.isolated_worktree))
    );

    let (repository, state, input) = composition_case();
    let eacces = injected_procfs_cwd_eacces(4242);
    let observe_eacces = move |_worktree: &Path| Err(eacces.clone());
    let mut retained_worktrees = OwnedWorktrees::new(repository.path());
    let unknown = run_composition_inner_with_observer(
        input,
        None,
        None,
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe_eacces,
            reap_owned_descendants: &reap_without_receipt,
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("unknown observation attempt");
    retained_worktrees.retain_for_assertions(&unknown.isolated_worktree);
    let unknown_raw =
        save_attempt_json(state.path(), &unknown.attempt_id, "no-receipt-unknown.json");
    assert_eq!(
        unknown_raw,
        serde_json::to_value(&unknown).expect("unknown attempt JSON")
    );
    assert_eq!(unknown_raw["executionRecords"][0]["nodeId"], "safe-noop");
    assert_eq!(unknown_raw["executionRecords"][0]["exitCode"], 0);
    assert_eq!(unknown_raw["executionRecords"][0]["spawned"], true);
    assert_eq!(unknown_raw["executionRecords"][0]["reused"], false);
    assert_eq!(unknown_raw["executionRecords"][0]["passed"], true);
    assert_eq!(unknown_raw["executionOutcome"], "unknown");
    assert_eq!(unknown_raw["executionEvidenceComplete"], false);
    assert_eq!(unknown_raw["cleanupDisposition"], "retained");
    assert_eq!(unknown_raw["cleanup"], serde_json::Value::Null);
    assert!(unknown_raw.get("supervisorReceipt").is_none());
    assert!(
        unknown_raw["failure"]
            .as_str()
            .is_some_and(|failure| failure.starts_with("verifier_process_state_unknown:"))
    );
    assert!(!unknown.passed);
    assert!(unknown.supervisor_receipt.is_none());
    assert!(!unknown.is_coherent_successful_terminal());
    assert!(unknown.owned_tree_termination_unknown);
    assert!(unknown.cleanup.is_none());
    assert!(Path::new(&unknown.isolated_worktree).is_dir());
    assert!(
        git(repository.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == format!("worktree {}", unknown.isolated_worktree))
    );
}

#[test]
fn external_unknown_without_coherent_owned_binding_blocks_clean_reconcile() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("real EACCES observer tests are serialized");
    if !real_eacces_is_testable_without_ptrace_capability() {
        return;
    }
    let (repository, state, input) = composition_case();
    let mut worktrees = OwnedWorktrees::new(repository.path());
    let first = run_supervisor_case_with_generation(&input, "real-eacces", 0);
    worktrees.retain_for_assertions(&first.isolated_worktree);
    let raw = save_attempt_json(state.path(), &first.attempt_id, "unbound-proof.raw.json");
    assert_eq!(raw["supervisorReceipt"]["descendantsReapedToEchild"], true);
    assert_eq!(raw["ownedTreeTerminationUnknown"], true);
    assert_eq!(raw["cleanupDisposition"], "retained");
    let diagnostic = raw["failure"]
        .as_str()
        .expect("durable process observation diagnostic");
    assert!(diagnostic.contains("phase=procfs.cwd"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("errno={}", libc::EACCES)),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("identity_state=observed"),
        "{diagnostic}"
    );
    let mut legacy_json = raw.clone();
    legacy_json
        .as_object_mut()
        .expect("attempt JSON object")
        .remove("ownedTreeTerminationUnknown");
    let legacy: CompositionAttempt =
        serde_json::from_value(legacy_json).expect("pre-guard attempt format");
    let legacy_error = reconcile_abandoned_attempt_with_observer(
        repository.path(),
        state.path(),
        Some(legacy),
        &|_| Ok(None),
    )
    .expect_err("legacy retained unknown cannot be cleaned by external Ok(None)");
    assert!(matches!(
        legacy_error,
        CompositionError::UnknownAttemptOwner { .. }
    ));
    let retry = run_supervisor_case_result(&input, "", 1)
        .expect_err("external Ok(None) cannot repair incoherent owned proof");
    assert!(
        retry.contains("has no verifiable owner; preserving its worktree"),
        "unexpected recovery rejection: {retry}"
    );
    assert_eq!(
        fs::read(state.path().join("a12-verifier-spawns")).expect("spawn marker"),
        b"x"
    );
    assert!(Path::new(&first.isolated_worktree).is_dir());
    assert!(
        worktree_is_registered(repository.path(), Path::new(&first.isolated_worktree))
            .expect("old worktree registration")
    );
}

#[test]
fn failed_execution_result_survives_external_unknown_with_owned_proof() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("real EACCES observer tests are serialized");
    if !real_eacces_is_testable_without_ptrace_capability() {
        return;
    }
    let (repository, state, mut input) = composition_case();
    input.commands[0].program = "false".into();
    let mut worktrees = OwnedWorktrees::new(repository.path());
    let first = run_supervisor_case(&input, "real-eacces");
    worktrees.retain_for_assertions(&first.isolated_worktree);
    let raw = save_attempt_json(state.path(), &first.attempt_id, "failed-execution.raw.json");
    assert_eq!(raw["executionRecords"][0]["exitCode"], 1);
    assert_eq!(raw["executionOutcome"], "failed");
    assert_eq!(raw["executionEvidenceComplete"], true);
    assert_eq!(raw["cleanupDisposition"], "deferred");
    let diagnostic = raw["cleanup"]["error"]
        .as_str()
        .expect("durable process observation diagnostic");
    assert!(diagnostic.contains("phase=procfs.cwd"), "{diagnostic}");
    assert!(
        diagnostic.contains(&format!("errno={}", libc::EACCES)),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("identity_state=observed"),
        "{diagnostic}"
    );
    assert!(
        raw["failure"]
            .as_str()
            .is_some_and(|failure| failure.starts_with("command_failed:"))
    );
    assert!(Path::new(&first.isolated_worktree).is_dir());
}

#[test]
fn node_without_observable_inputs_executes_again_under_clean_observer() {
    let (repository, _state, mut input) = composition_case();
    let program = "./cockpit-composition-fixture";
    native_composition_fixtures::install(
        &repository.path().join(program),
        native_composition_fixtures::Action::Success,
    );
    git(repository.path(), &["add", "--", program]);
    git(
        repository.path(),
        &["commit", "-qm", "native composition fixture"],
    );
    let head = git(repository.path(), &["rev-parse", "HEAD"]);
    input.binding.target_sha = head.clone();
    input.binding.participant_heads = vec![head.clone(), head];
    input.commands[0].program = program.into();
    let first = run_supervisor_case(&input, "");
    assert!(first.passed, "first clean observation: {first:?}");
    let second = run_supervisor_case(&input, "");
    assert!(second.passed, "second clean observation: {second:?}");
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
    assert_eq!(second.reuse_decision.kind, ReuseDecisionKind::Unknown);
    assert_ne!(first.attempt_id, second.attempt_id);
    assert!(!Path::new(&first.isolated_worktree).exists());
    assert!(!Path::new(&second.isolated_worktree).exists());
}

#[test]
fn external_unknown_retry_rejects_known_active_process_and_unsafe_command() {
    for mode in ["active", "unsafe", "denied", "stale"] {
        let (repository, state, input) = composition_case();
        let mut worktrees = OwnedWorktrees::new(repository.path());
        let first = run_supervisor_case(&input, "*");
        worktrees.retain_for_assertions(&first.isolated_worktree);
        assert_eq!(
            first.cleanup_disposition,
            CompositionCleanupDisposition::Deferred
        );
        let mut retry_input = input.clone();
        let observation = if mode == "active" {
            format!("active:{}", first.isolated_worktree)
        } else if mode == "unsafe" {
            retry_input.commands[0].program = "sh".into();
            retry_input.commands[0].args = vec!["-c".into(), "true".into()];
            first.isolated_worktree.clone()
        } else if mode == "denied" {
            format!("deny:{}", first.isolated_worktree)
        } else {
            first.isolated_worktree.clone()
        };
        let second = run_supervisor_case_with_generation(
            &retry_input,
            &observation,
            if mode == "stale" { 0 } else { 1 },
        );
        let raw = save_attempt_json(
            state.path(),
            &second.attempt_id,
            &format!("{mode}-retry.raw.json"),
        );
        assert_eq!(raw["processesSpawned"], 0);
        let failure = raw["failure"].as_str().expect("failed retry reason");
        if mode == "denied" {
            assert_eq!(failure, "command_failed:exit=None");
            assert_eq!(
                raw["executionRecords"][0]["stderr"],
                "injected current admission denial"
            );
            assert!(!Path::new(&second.isolated_worktree).exists());
        } else {
            assert_eq!(raw["isolatedWorktree"], "");
            assert!(failure.starts_with("unsafe_deferred_cleanup_retry:"));
        }
        assert!(Path::new(&first.isolated_worktree).is_dir());
        assert!(
            worktree_is_registered(repository.path(), Path::new(&first.isolated_worktree))
                .expect("old worktree registration stays intact")
        );
    }
}
