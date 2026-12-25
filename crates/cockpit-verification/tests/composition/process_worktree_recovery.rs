#[cfg(unix)]
#[test]
fn persistence_error_after_worktree_creation_cleans_the_temporary_worktree() {
    let root = repository_with_native_process_fixture();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("composition-write-failure-state");
    let backup = state.path().with_file_name(format!(
        "{}-backup",
        state.path().file_name().unwrap().to_string_lossy()
    ));
    let worktrees_before = run(root.path(), &["worktree", "list", "--porcelain"]);
    let witness = tempdir("witness");
    let launched = witness.path().join("launched");
    let sabotage = native_process_command(
        "sabotage-state-store",
        &["write-started", launched.to_str().unwrap()],
    );
    let state_path = state.path().to_path_buf();
    let backup_path = backup.clone();
    let start_gate: ProcessStartGate = Arc::new(move |_node_id, spawn| {
        fs::rename(&state_path, &backup_path).map_err(|e| e.to_string())?;
        fs::write(&state_path, b"injected persistence failure").map_err(|e| e.to_string())?;
        spawn()
    });
    let admission_check: ProcessAdmissionCheck = Arc::new(|_node_id, accept| accept());

    let mut composition = input(
        root.path(),
        state.path(),
        binding(&base.clone(), vec![base.clone(), base]),
        vec![sabotage],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    composition.timeout_seconds = 10;
    let result = run_composition_with_process_gates(composition, admission_check, start_gate);
    assert!(
        backup.is_dir(),
        "start gate should move the state directory: {result:?}"
    );
    assert!(
        state.path().is_file(),
        "sabotage command should replace it with a file"
    );
    let worktrees_after = run(root.path(), &["worktree", "list", "--porcelain"]);
    let root_identity = fs::canonicalize(root.path()).expect("canonical test repository");
    let leaked_worktrees = worktrees_after
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .filter_map(|worktree| fs::canonicalize(worktree).ok())
        .filter(|worktree| worktree != &root_identity)
        .collect::<Vec<_>>();

    for worktree in &leaked_worktrees {
        assert_eq!(
            worktree.file_name().and_then(|name| name.to_str()),
            Some("composition"),
            "only the uniquely named test composition worktree may be cleaned"
        );
        let parent = worktree.parent().expect("composition parent");
        let temp_root = fs::canonicalize(std::env::temp_dir()).expect("canonical temp root");
        assert_eq!(
            parent.parent(),
            Some(temp_root.as_path()),
            "composition cleanup is limited to a direct child of the temp root"
        );
        assert!(
            parent
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("ai-cockpit-composition-")),
            "composition parent must use the Runtime's unique prefix"
        );
        let _ = Command::new("git")
            .args(["worktree", "remove", "--force"])
            .arg(worktree)
            .current_dir(root.path())
            .status();
        fs::remove_dir_all(parent).expect("remove only the isolated composition parent");
    }
    if state.path().is_file() {
        fs::remove_file(state.path()).expect("remove sabotaging state file");
    }
    if backup.exists() {
        fs::remove_dir_all(&backup).expect("remove isolated state backup");
    }

    assert!(
        result.is_err(),
        "persistence failure should be preserved: {result:?}"
    );
    assert!(
        leaked_worktrees.is_empty(),
        "temporary worktree leaked after a state persistence failure: {leaked_worktrees:?}"
    );
    assert!(
        !launched.exists(),
        "the verifier must never spawn after losing its custody record"
    );
    assert_eq!(worktrees_before, worktrees_after);
}

#[test]
fn retry_does_not_remove_a_worktree_owned_by_a_live_process() {
    #[allow(unused_mut)]
    let mut root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    #[allow(unused_mut)]
    let mut state = tempdir("live-owner-state");
    let mut composition = input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        vec![command("owner", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    composition.timeout_seconds = 30;
    let (spawned_tx, spawned_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let start_gate: ProcessStartGate = Arc::new(move |_node_id, spawn| {
        let child = spawn()?;
        spawned_tx
            .send(())
            .map_err(|error| format!("signal that the process was spawned: {error}"))?;
        release_rx
            .lock()
            .map_err(|error| format!("lock process release gate: {error}"))?
            .recv_timeout(Duration::from_secs(8))
            .map_err(|error| format!("wait for owner release: {error}"))?;
        Ok(child)
    });
    let admission_check: ProcessAdmissionCheck = Arc::new(|_node_id, accept| accept());
    let root_path = root.path().to_path_buf();
    let state_path = state.path().to_path_buf();
    let worker = std::thread::spawn(move || {
        run_composition_with_process_gates(composition, admission_check, start_gate)
    });
    spawned_rx
        .recv_timeout(Duration::from_secs(8))
        .expect("owner process should reach the deterministic start gate");

    let (attempt_path, worktree_path) = fs::read_dir(&state_path)
        .expect("state directory")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .find_map(|path| {
            let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            let worktree = value["isolatedWorktree"].as_str()?.to_owned();
            (!worktree.is_empty()).then_some((path, PathBuf::from(worktree)))
        })
        .expect("live owner attempt should record its isolated worktree");
    let registered = run(&root_path, &["worktree", "list", "--porcelain"])
        .lines()
        .any(|line| {
            line.strip_prefix("worktree ").is_some_and(|path| {
                fs::canonicalize(path).ok() == fs::canonicalize(&worktree_path).ok()
            })
        });
    assert!(registered, "live owner's worktree should be registered");

    let retry = input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        vec![command("retry", "true", &[])],
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let error = run_composition(retry).expect_err("a live owner must block recovery");
    assert!(matches!(
        error,
        CompositionError::ActiveAttempt { owner_pid, .. } if owner_pid == std::process::id()
    ));
    assert!(worktree_path.is_dir(), "live owner's worktree was removed");
    assert!(attempt_path.is_file(), "live owner's attempt was replaced");

    release_tx
        .send(())
        .expect("release owner process after retry assertions");
    let finished = worker
        .join()
        .expect("owner thread")
        .expect("composition result");
    #[cfg(target_os = "macos")]
    assert_reuse_execution_or_macos_observer_unknown(
        &finished,
        &mut root,
        &mut state,
        "retry_does_not_remove_a_worktree_owned_by_a_live_process",
    );
    #[cfg(not(target_os = "macos"))]
    assert!(finished.passed, "owner attempt failed: {finished:?}");
    if finished.passed {
        assert!(
            !worktree_path.exists(),
            "owner worktree should clean after completion"
        );
    }
}

#[cfg(unix)]
#[cfg(target_os = "linux")]
#[test]
fn retry_reconciles_an_interrupted_owner_after_process_exit() {
    if std::env::var_os("COMPOSITION_CRASH_CHILD").is_some() {
        let root = PathBuf::from(std::env::var_os("COMPOSITION_CRASH_ROOT").expect("root"));
        let state = PathBuf::from(std::env::var_os("COMPOSITION_CRASH_STATE").expect("state"));
        let _owner_interruption_guard = cockpit_verification::OwnerInterruptionGuard::install()
            .expect("install owner interruption handler");
        let base = run(&root, &["rev-parse", "refs/heads/main"]);
        let state_arg = state.to_string_lossy().into_owned();
        let attempt = run_composition(input(
            &root,
            &state,
            binding(&base, vec![base.clone(), base.clone()]),
            vec![command(
                "terminate-owner",
                NATIVE_PROCESS_FIXTURE,
                &[
                    "interrupt-composition-owner",
                    &state_arg,
                    &std::process::id().to_string(),
                ],
            )],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        ))
        .expect("owner-interrupted composition attempt");
        assert_eq!(attempt.owner_termination_signal, Some(2));
        assert!(!attempt.passed);
        assert_interrupted_fallback_receipt(&attempt);
        return;
    }

    #[cfg(target_os = "linux")]
    if std::env::var_os("COMPOSITION_CRASH_TEST_HELPER").is_none() {
        let mut original_subreaper_state = 0;
        assert_eq!(
            unsafe {
                libc::prctl(
                    libc::PR_GET_CHILD_SUBREAPER,
                    &mut original_subreaper_state as *mut libc::c_int,
                )
            },
            0,
            "read test harness child-subreaper state before isolated helper"
        );
        let mut helper = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "retry_reconciles_an_interrupted_owner_after_process_exit",
                "--nocapture",
            ])
            .env("COMPOSITION_CRASH_TEST_HELPER", "1")
            .spawn()
            .expect("spawn isolated interrupted-owner test helper");
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = helper.try_wait().expect("check isolated test helper") {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = helper.kill();
                let _ = helper.wait();
                panic!("isolated interrupted-owner test helper did not terminate");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(
            status.success(),
            "isolated interrupted-owner test helper failed: {status}"
        );
        let mut final_subreaper_state = 0;
        assert_eq!(
            unsafe {
                libc::prctl(
                    libc::PR_GET_CHILD_SUBREAPER,
                    &mut final_subreaper_state as *mut libc::c_int,
                )
            },
            0,
            "read test harness child-subreaper state after isolated helper"
        );
        assert_eq!(
            final_subreaper_state, original_subreaper_state,
            "isolated helper must not change the test harness subreaper state"
        );
        return;
    }

    let root = repository_with_native_process_fixture();
    #[cfg(target_os = "linux")]
    let _subreaper = ChildSubreaperGuard::enable();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let state = tempdir("crash-recovery-state");
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "retry_reconciles_an_interrupted_owner_after_process_exit",
        ])
        .env("COMPOSITION_CRASH_CHILD", "1")
        .env_remove("COMPOSITION_CRASH_TEST_HELPER")
        .env("COMPOSITION_CRASH_ROOT", root.path())
        .env("COMPOSITION_CRASH_STATE", state.path())
        .spawn()
        .expect("spawn killable composition owner");
    let owner_pid = child.id();

    let deadline = Instant::now() + Duration::from_secs(8);
    let status = loop {
        if let Some(status) = child.try_wait().expect("check owner process") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "composition owner did not terminate"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        status.success(),
        "the owner should persist its SIGINT attempt before exiting"
    );

    let attempt_path = fs::read_dir(state.path())
        .expect("state directory")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .expect("durable interrupted attempt");
    let bytes = fs::read(&attempt_path).expect("attempt bytes");
    let interrupted: CompositionAttempt = serde_json::from_slice(&bytes).expect("attempt JSON");
    assert_eq!(interrupted.owner_pid, Some(owner_pid));
    assert_interrupted_fallback_receipt(&interrupted);
    let worktree = PathBuf::from(&interrupted.isolated_worktree);
    let canonical = fs::canonicalize(&worktree).expect("retained worktree");
    let registration = format!("worktree {}", canonical.display());
    let retry = || {
        let result = run_composition(input(
            root.path(),
            state.path(),
            binding(&base, vec![base.clone(), base.clone()]),
            vec![command("recovered", "true", &[])],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        ));
        assert!(
            matches!(
                result,
                Err(CompositionError::UnknownAttemptOwner { ref attempt_id })
                    if attempt_id == &interrupted.attempt_id
            ),
            "unproven fallback must refuse a fresh retry: {result:?}"
        );
        assert_eq!(
            fs::read(&attempt_path).expect("retained attempt bytes"),
            bytes
        );
        assert!(worktree.is_dir());
        assert!(
            run(root.path(), &["worktree", "list", "--porcelain"])
                .lines()
                .any(|line| line == registration)
        );
    };

    let escaped_process_id = fs::read_to_string(state.path().join("escaped.pid"))
        .expect("detached verifier descendant pid")
        .trim()
        .parse::<u32>()
        .expect("detached verifier descendant process id");
    assert_eq!(
        fs::read_to_string(state.path().join("escaped.pid.error"))
            .expect("detached verifier setup result"),
        "none",
        "detached verifier must open a worktree file and leave its working directory"
    );
    struct DetachedProcessGuard {
        process_id: u32,
        reaped: bool,
    }
    impl Drop for DetachedProcessGuard {
        fn drop(&mut self) {
            if self.reaped {
                return;
            }
            unsafe {
                libc::kill(self.process_id as libc::pid_t, libc::SIGKILL);
            }
            #[cfg(target_os = "linux")]
            {
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let mut status = 0;
                    let waited = unsafe {
                        libc::waitpid(self.process_id as libc::pid_t, &mut status, libc::WNOHANG)
                    };
                    if waited == self.process_id as libc::pid_t
                        || (waited < 0
                            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD))
                    {
                        break;
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
    let mut escaped_process_guard = DetachedProcessGuard {
        process_id: escaped_process_id,
        reaped: false,
    };
    retry();
    unsafe {
        libc::kill(escaped_process_id as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(target_os = "linux")]
    let zombie_identity = {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let stat = fs::read_to_string(format!("/proc/{escaped_process_id}/stat"))
                .expect("detached verifier process stat");
            let close = stat.rfind(')').expect("proc stat command terminator");
            let fields = stat[close + 2..].split_whitespace().collect::<Vec<_>>();
            let state = fields[0].chars().next().expect("process state");
            let parent_pid = fields[1].parse::<u32>().expect("parent pid");
            let process_group_id = fields[2].parse::<u32>().expect("process group id");
            let session_id = fields[3].parse::<u32>().expect("session id");
            if state == 'Z' {
                break (state, parent_pid, process_group_id, session_id);
            }
            assert!(
                Instant::now() < deadline,
                "detached verifier did not become a zombie after SIGKILL"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    #[cfg(target_os = "linux")]
    {
        assert_eq!(zombie_identity.1, std::process::id());
        assert_eq!(zombie_identity.2, escaped_process_id);
        assert_eq!(zombie_identity.3, escaped_process_id);
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        assert_eq!(
            unsafe {
                libc::waitid(
                    libc::P_PID,
                    escaped_process_id as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            },
            0,
            "waitid WNOWAIT observes the detached verifier zombie without reaping it"
        );
        assert_eq!(
            unsafe { libc::kill(escaped_process_id as libc::pid_t, 0) },
            0,
            "kill(pid, 0) still sees the unreaped detached verifier zombie"
        );
        eprintln!(
            "observed detached verifier zombie: pid={} state={:?} ppid={} pgid={} sid={}; waitid(WNOWAIT)=0; kill(pid, 0)=0",
            escaped_process_id,
            zombie_identity.0,
            zombie_identity.1,
            zombie_identity.2,
            zombie_identity.3
        );
    }
    #[cfg(not(target_os = "linux"))]
    let escaped_process_details = "process state unavailable";
    #[cfg(target_os = "linux")]
    {
        let mut status = 0;
        let waited = unsafe { libc::waitpid(escaped_process_id as libc::pid_t, &mut status, 0) };
        assert_eq!(
            waited, escaped_process_id as libc::pid_t,
            "the isolated subreaper must explicitly reap its detached zombie"
        );
        escaped_process_guard.reaped = true;
        assert_eq!(
            unsafe { libc::kill(escaped_process_id as libc::pid_t, 0) },
            -1,
            "the detached verifier PID must be absent after waitpid reaps it"
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    }
    #[cfg(not(target_os = "linux"))]
    {
        let escaped_deadline = Instant::now() + Duration::from_secs(5);
        while unsafe { libc::kill(escaped_process_id as libc::pid_t, 0) } == 0 {
            assert!(
                Instant::now() < escaped_deadline,
                "detached verifier pid={escaped_process_id} {escaped_process_details} remained visible after SIGKILL"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        escaped_process_guard.reaped = true;
    }

    retry();
    let group = interrupted.active_process_group_id.expect("retained group");
    assert_eq!(unsafe { libc::kill(-(group as libc::pid_t), 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
    run(
        root.path(),
        &[
            "worktree",
            "remove",
            "--force",
            worktree.to_str().expect("UTF-8 fixture path"),
        ],
    );
}

#[cfg(target_os = "linux")]
fn assert_interrupted_fallback_receipt(attempt: &CompositionAttempt) {
    assert_eq!(attempt.owner_termination_signal, Some(2));
    assert!(!attempt.passed);
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    assert!(attempt.owned_tree_termination_unknown);
    assert!(attempt.supervisor_receipt.is_none());
    let cleanup = attempt.cleanup.as_ref().expect("explicit withheld cleanup");
    assert!(!cleanup.attempted && !cleanup.removed);
    assert_eq!(
        cleanup.error.as_deref(),
        Some(
            "fallback_descendant_cleanup_unconfirmed: The direct child was reaped but there is no independent managed descendant cleanup observation"
        )
    );
    assert_eq!(
        attempt.active_execution_node.as_deref(),
        Some("terminate-owner")
    );
    assert!(
        attempt
            .active_process_group_id
            .is_some_and(|group| group > 1)
    );
    let identity = attempt
        .active_process_group_identity
        .as_ref()
        .expect("retained group identity");
    assert_eq!(
        Some(identity.process_group_id),
        attempt.active_process_group_id
    );
    assert_eq!(identity.leader_pid, identity.process_group_id);
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records.len(), 1);
    let record = &attempt.execution_records[0];
    assert_eq!(record.node_id, "terminate-owner");
    assert!(record.spawned && !record.reused && !record.passed && !record.timed_out);
}

#[cfg(target_os = "linux")]
const ORPHAN_VERIFIER_SOURCE: &str = r#"
use std::{fs, io, thread, time::Duration};

unsafe extern "C" {
    fn getppid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [state, marker, owner] = args.as_slice() else {
        return Err(io::Error::other("expected state, marker and direct owner"));
    };
    let owner: i32 = owner.to_str()
        .and_then(|value| value.parse().ok())
        .filter(|owner| *owner > 1)
        .ok_or_else(|| io::Error::other("invalid direct owner PID"))?;
    let own_pid = std::process::id();
    fs::write(marker, format!("{own_pid}\n"))?;
    loop {
        if unsafe { getppid() } != owner {
            return Err(io::Error::other("verifier no longer belongs to the test owner"));
        }
        let active = fs::read_dir(state)?.flatten().any(|entry| {
            let path = entry.path();
            path.extension().is_some_and(|ext| ext == "json")
                && fs::read_to_string(&path).is_ok_and(|receipt| {
                    receipt.split("\"activeProcessGroupId\"").skip(1).any(|suffix| {
                        suffix.trim_start().strip_prefix(':').is_some_and(|suffix| {
                            let digits = suffix.trim_start().split(|c: char| !c.is_ascii_digit())
                                .next().unwrap_or_default();
                            digits.parse::<u32>().ok() == Some(own_pid)
                        })
                    })
                })
        });
        if active {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    const SIGKILL: i32 = 9;
    if unsafe { getppid() } != owner {
        return Err(io::Error::other("verifier direct owner changed"));
    }
    if unsafe { kill(owner, SIGKILL) } != 0 {
        return Err(io::Error::last_os_error());
    }
    thread::sleep(Duration::from_secs(60));
    Ok(())
}
"#;

#[cfg(target_os = "linux")]
#[test]
fn retry_preserves_worktree_while_orphan_verifier_process_group_is_alive() {
    if std::env::var_os("COMPOSITION_ORPHAN_CHILD").is_some() {
        let root = PathBuf::from(std::env::var_os("COMPOSITION_ORPHAN_ROOT").expect("root"));
        let state = PathBuf::from(std::env::var_os("COMPOSITION_ORPHAN_STATE").expect("state"));
        let pid_file =
            PathBuf::from(std::env::var_os("COMPOSITION_ORPHAN_PID_FILE").expect("pid file"));
        let base = run(&root, &["rev-parse", "refs/heads/main"]);
        let state_arg = state.to_string_lossy().into_owned();
        let pid_file_arg = pid_file.to_string_lossy().into_owned();
        let owner_pid = std::process::id().to_string();
        let _ = run_composition(input(
            &root,
            &state,
            binding(&base, vec![base.clone(), base.clone()]),
            vec![command(
                "orphan-verifier",
                "./orphan-verifier",
                &[&state_arg, &pid_file_arg, &owner_pid],
            )],
            vec![CompositionPrecondition::satisfied("identity-bound")],
        ));
        panic!("the verifier command should terminate its composition owner");
    }

    #[cfg(target_os = "linux")]
    if std::env::var_os("COMPOSITION_ORPHAN_TEST_HELPER").is_none() {
        let mut original_subreaper_state = 0;
        assert_eq!(
            unsafe {
                libc::prctl(
                    libc::PR_GET_CHILD_SUBREAPER,
                    &mut original_subreaper_state as *mut libc::c_int,
                )
            },
            0,
            "read test harness child-subreaper state before isolated helper"
        );
        let mut helper = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "retry_preserves_worktree_while_orphan_verifier_process_group_is_alive",
            ])
            .env("COMPOSITION_ORPHAN_TEST_HELPER", "1")
            .env("AI_COCKPIT_COMPOSITION_RECONCILE_TRACE", "1")
            .spawn()
            .expect("spawn isolated subreaper test helper");
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = helper.try_wait().expect("check isolated test helper") {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = helper.kill();
                let _ = helper.wait();
                panic!("isolated subreaper test helper did not terminate");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(
            status.success(),
            "isolated subreaper test helper failed: {status}"
        );
        let mut final_subreaper_state = 0;
        assert_eq!(
            unsafe {
                libc::prctl(
                    libc::PR_GET_CHILD_SUBREAPER,
                    &mut final_subreaper_state as *mut libc::c_int,
                )
            },
            0,
            "read test harness child-subreaper state after isolated helper"
        );
        assert_eq!(
            final_subreaper_state, original_subreaper_state,
            "isolated helper must not change the test harness subreaper state"
        );
        return;
    }

    let root = repository();
    compile_native_mock(&root.path().join("orphan-verifier"), ORPHAN_VERIFIER_SOURCE);
    run(root.path(), &["add", "-f", "--", "orphan-verifier"]);
    run(root.path(), &["commit", "-qm", "native orphan verifier"]);
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    #[cfg(target_os = "linux")]
    let _subreaper = ChildSubreaperGuard::enable();
    let state = tempdir("orphan-verifier-state");
    let pid_file = state.path().join("orphan-verifier.pid");
    let mut child = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "retry_preserves_worktree_while_orphan_verifier_process_group_is_alive",
        ])
        .env("COMPOSITION_ORPHAN_CHILD", "1")
        .env_remove("COMPOSITION_ORPHAN_TEST_HELPER")
        .env("COMPOSITION_ORPHAN_ROOT", root.path())
        .env("COMPOSITION_ORPHAN_STATE", state.path())
        .env("COMPOSITION_ORPHAN_PID_FILE", &pid_file)
        .spawn()
        .expect("spawn killable composition owner");
    let owner_pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().expect("check owner process") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "composition owner did not terminate"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        !status.success(),
        "verifier command should terminate its owner"
    );

    let attempt_path = fs::read_dir(state.path())
        .expect("state directory")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .expect("durable interrupted attempt");
    let interrupted: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("attempt bytes"))
            .expect("attempt JSON");
    assert_eq!(interrupted["ownerPid"], owner_pid);
    let process_group_id = interrupted["activeProcessGroupId"]
        .as_u64()
        .expect("durable active verifier process group") as u32;
    assert_eq!(
        fs::read_to_string(&pid_file)
            .expect("verifier pid file")
            .trim(),
        process_group_id.to_string()
    );
    let worktree = PathBuf::from(
        interrupted["isolatedWorktree"]
            .as_str()
            .expect("durable worktree path"),
    );
    let canonical_worktree = fs::canonicalize(&worktree).expect("canonical interrupted worktree");
    let worktree_registration = format!("worktree {}", canonical_worktree.display());
    assert!(
        worktree.is_dir(),
        "interrupted worktree must remain recoverable"
    );
    assert!(
        run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "live owner's original linked worktree must remain registered"
    );

    struct ProcessGroupGuard(Option<u32>);
    impl ProcessGroupGuard {
        fn disarm(&mut self) {
            self.0 = None;
        }
    }
    impl Drop for ProcessGroupGuard {
        fn drop(&mut self) {
            let Some(process_group_id) = self.0.take() else {
                return;
            };
            unsafe {
                libc::kill(-(process_group_id as libc::pid_t), libc::SIGKILL);
            }
            #[cfg(target_os = "linux")]
            {
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let mut status = 0;
                    let waited = unsafe {
                        libc::waitpid(
                            -(process_group_id as libc::pid_t),
                            &mut status,
                            libc::WNOHANG,
                        )
                    };
                    if waited > 0 {
                        continue;
                    }
                    if waited < 0
                        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD)
                    {
                        break;
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
    let mut process_group_guard = ProcessGroupGuard(Some(process_group_id));
    let retry_input = input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        Vec::new(),
        vec![CompositionPrecondition::satisfied("identity-bound")],
    );
    let blocked = run_composition(retry_input.clone());
    #[cfg(target_os = "linux")]
    let proc_observation = linux_process_group_proc_observation(process_group_id);
    assert!(
        matches!(
            &blocked,
            Err(CompositionError::ActiveVerifierProcessGroup {
                process_group_id: active_group,
                ..
            }) if *active_group == process_group_id
        ),
        "expected ActiveVerifierProcessGroup for {process_group_id}; actual result: {blocked:?}; \
        same-time /proc observation: {}",
        {
            #[cfg(target_os = "linux")]
            {
                proc_observation.as_str()
            }
            #[cfg(not(target_os = "linux"))]
            {
                "unavailable on this platform"
            }
        }
    );
    assert!(
        worktree.is_dir(),
        "live verifier group worktree must be preserved"
    );
    assert!(
        run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "live verifier group must preserve its worktree registration"
    );

    let mut unknown_attempt = interrupted.clone();
    unknown_attempt["activeProcessGroupIdentity"] = serde_json::Value::Null;
    fs::write(
        &attempt_path,
        serde_json::to_vec_pretty(&unknown_attempt).expect("serialize unknown attempt"),
    )
    .expect("persist missing-identity unknown fixture");
    let unknown = run_composition(retry_input.clone())
        .expect_err("missing leader identity must preserve the worktree as unknown");
    assert!(
        matches!(unknown, CompositionError::UnknownAttemptOwner { .. }),
        "missing leader identity must fail closed as unknown: {unknown:?}"
    );
    let still_unknown: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("unknown attempt remains durable"))
            .expect("unknown attempt JSON");
    assert!(still_unknown["cleanup"].is_null());
    assert!(
        worktree.is_dir(),
        "unknown verifier group must preserve worktree"
    );
    assert!(
        run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "unknown verifier group must preserve worktree registration"
    );
    fs::write(
        &attempt_path,
        serde_json::to_vec_pretty(&interrupted).expect("restore complete attempt identity"),
    )
    .expect("restore complete process-group identity");

    unsafe {
        libc::kill(-(process_group_id as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(target_os = "linux")]
    {
        let zombie_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let wait_result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    process_group_id as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            assert_eq!(wait_result, 0, "waitid WNOWAIT observes verifier exit");
            let stat = fs::read_to_string(format!("/proc/{process_group_id}/stat"))
                .expect("retained zombie process stat");
            let close = stat.rfind(')').expect("proc stat command terminator");
            if stat[close + 1..].split_whitespace().next() == Some("Z") {
                break;
            }
            assert!(
                Instant::now() < zombie_deadline,
                "verifier process group leader did not become a retained zombie"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        assert_eq!(
            unsafe {
                libc::waitid(
                    libc::P_PID,
                    process_group_id as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            },
            0,
            "waitid WNOWAIT observes the retained zombie without reaping it"
        );
    }
    #[cfg(not(target_os = "linux"))]
    {
        let group_deadline = Instant::now() + Duration::from_secs(5);
        while unsafe { libc::kill(-(process_group_id as libc::pid_t), 0) } == 0 {
            assert!(
                Instant::now() < group_deadline,
                "verifier process group did not exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let marker = state.path().join("holding-worktree.pid");
    struct StockWorktreeHolder(Child);
    impl Drop for StockWorktreeHolder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut holder = StockWorktreeHolder(
        Command::new(env!("CARGO_BIN_EXE_cockpit-verification-process-fixture"))
            .arg("hold-composition-input")
            .arg(&marker)
            .current_dir(&worktree)
            .spawn()
            .expect("start existing fixture in the linked worktree"),
    );
    let holder_pid = holder.0.id();
    let holder_deadline = Instant::now() + Duration::from_secs(5);
    let expected_pid = holder_pid.to_string();
    while fs::read_to_string(&marker).as_deref().ok() != Some(expected_pid.as_str()) {
        assert!(holder.0.try_wait().expect("inspect holder").is_none());
        assert!(
            Instant::now() < holder_deadline,
            "holder readiness was not observed"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fs::read_to_string(marker.with_extension("pid.error")).expect("holder setup"),
        "none"
    );
    let holder_proc = PathBuf::from(format!("/proc/{holder_pid}"));
    assert_eq!(
        fs::read_link(holder_proc.join("cwd")).expect("holder cwd"),
        Path::new("/")
    );
    assert!(
        fs::read_dir(holder_proc.join("fd"))
            .expect("holder descriptors")
            .filter_map(Result::ok)
            .filter_map(|entry| fs::read_link(entry.path()).ok())
            .any(|target| target == canonical_worktree.join("README.md")),
        "holder's live descriptor must resolve to the actual linked worktree"
    );
    let blocked = run_composition(retry_input.clone());
    assert!(
        matches!(
            blocked,
            Err(CompositionError::ActiveVerifierDescendant { process_id, .. }) if process_id == holder_pid
        ),
        "a live worktree descriptor outside the exited group must block cleanup: {blocked:?}"
    );
    assert!(worktree.is_dir());
    assert!(
        run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration)
    );
    holder.0.kill().expect("stop owned stock holder");
    holder.0.wait().expect("reap owned stock holder");
    assert!(!holder_proc.exists(), "holder must be absent before retry");

    let _ = run_composition(retry_input).expect("retry reconciles after verifier exit");
    let reconciled: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("reconciled attempt"))
            .expect("reconciled attempt JSON");
    assert_eq!(reconciled["cleanup"]["removed"], true);
    assert!(
        !worktree.exists(),
        "dead verifier worktree should be cleaned on retry"
    );
    assert!(
        !run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "dead verifier group cleanup removes the worktree registration"
    );
    #[cfg(target_os = "linux")]
    {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut status = 0;
            let waited = unsafe {
                libc::waitpid(
                    -(process_group_id as libc::pid_t),
                    &mut status,
                    libc::WNOHANG,
                )
            };
            if waited > 0 {
                continue;
            }
            if waited == 0 {
                assert!(
                    Instant::now() < deadline,
                    "verifier process group children were not fully reaped"
                );
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ECHILD) {
                break;
            }
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            panic!("failed to reap verifier process group children: {error}");
        }
    }
    process_group_guard.disarm();
}

#[cfg(target_os = "linux")]
struct ChildSubreaperGuard(libc::c_int);

#[cfg(target_os = "linux")]
impl ChildSubreaperGuard {
    fn enable() -> Self {
        let mut previous = 0;
        assert_eq!(
            unsafe {
                libc::prctl(
                    libc::PR_GET_CHILD_SUBREAPER,
                    &mut previous as *mut libc::c_int,
                )
            },
            0,
            "read prior child-subreaper state"
        );
        assert_eq!(
            unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) },
            0,
            "make the fixture its descendants' subreaper"
        );
        Self(previous)
    }
}

#[cfg(target_os = "linux")]
impl Drop for ChildSubreaperGuard {
    fn drop(&mut self) {
        unsafe {
            libc::prctl(libc::PR_SET_CHILD_SUBREAPER, self.0);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn retry_reconciles_zombie_only_verifier_process_group() {
    if std::env::var_os("COMPOSITION_ZOMBIE_GROUP_HELPER").is_some() {
        return;
    }

    fn proc_identity(pid: u32) -> (char, u64, u32, u32) {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).expect("process stat");
        let close = stat.rfind(')').expect("stat command terminator");
        let fields = stat[close + 2..].split_whitespace().collect::<Vec<_>>();
        (
            fields[0].chars().next().expect("process state"),
            fields[19].parse().expect("process starttime"),
            fields[2].parse().expect("process group id"),
            fields[3].parse().expect("session id"),
        )
    }

    struct ReapChild(Child);
    impl Drop for ReapChild {
        fn drop(&mut self) {
            let _ = self.0.wait();
        }
    }

    let mut helper = Command::new(std::env::current_exe().expect("test executable"));
    helper
        .args([
            "--exact",
            "retry_reconciles_zombie_only_verifier_process_group",
        ])
        .env("COMPOSITION_ZOMBIE_GROUP_HELPER", "1");
    use std::os::unix::process::CommandExt;
    helper.process_group(0);
    let child = ReapChild(helper.spawn().expect("spawn process-group leader"));
    let leader_pid = child.0.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    let leader_identity = loop {
        let (state, start_time_ticks, process_group_id, session_id) = proc_identity(leader_pid);
        if state == 'Z' {
            break (start_time_ticks, process_group_id, session_id);
        }
        assert!(
            Instant::now() < deadline,
            "helper process did not become a zombie"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(leader_identity.1, leader_pid);
    let mut zombie_info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe {
            libc::waitid(
                libc::P_PID,
                leader_pid as libc::id_t,
                &mut zombie_info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        },
        0,
        "waitid WNOWAIT observes the direct child zombie without reaping it"
    );
    assert_eq!(
        unsafe { libc::kill(-(leader_pid as libc::pid_t), 0) },
        0,
        "Linux reports a zombie-only process group as present"
    );

    let root = repository();
    let base = run(root.path(), &["rev-parse", "HEAD"]);
    let mut exited_owner = Command::new("true")
        .spawn()
        .expect("spawn owner PID fixture");
    let owner_pid = exited_owner.id();
    assert!(
        exited_owner
            .wait()
            .expect("reap owner PID fixture")
            .success()
    );
    let owner_proc = PathBuf::from(format!("/proc/{owner_pid}"));
    assert!(
        !owner_proc.exists(),
        "owner PID fixture must be reaped before retry"
    );

    let state = tempdir("zombie-only-verifier-state");
    let worktree_parent = std::env::temp_dir().join(format!(
        "ai-cockpit-composition-{owner_pid}-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after UNIX epoch")
            .as_nanos(),
        NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&worktree_parent).expect("create owned worktree parent");
    let _worktree_parent = TempDir {
        path: worktree_parent.clone(),
        preserve_on_drop: false,
    };
    let worktree = worktree_parent.join("composition");
    run(
        root.path(),
        &[
            "worktree",
            "add",
            "--detach",
            worktree.to_str().expect("UTF-8 worktree path"),
            &base,
        ],
    );
    let canonical_worktree = fs::canonicalize(&worktree).expect("canonical linked worktree");
    let worktree_registration = format!("worktree {}", canonical_worktree.display());
    assert!(
        run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "interrupted attempt fixture must start with an owned linked worktree"
    );

    let attempt_binding = binding(&base, vec![base.clone(), base.clone()]);
    let attempt_id = "interrupted-zombie-only-verifier";
    let preconditions = vec![CompositionPrecondition::satisfied("identity-bound")];
    let interrupted = ::serde_json::json!({
        "schemaVersion": 2,
        "attemptId": attempt_id,
        "binding": attempt_binding,
        "identity": identity("zombie-only-fixture"),
        "preconditions": preconditions,
        "isolatedWorktree": worktree.to_string_lossy(),
        "textConflicts": [],
        "executionRecords": [],
        "processesSpawned": 1,
        "reuseDecision": {
            "kind": "execute",
            "reason": "interrupted fixture",
            "predecessorAttemptId": null
        },
        "passed": false,
        "failure": "in_progress",
        "ownerTerminationSignal": null,
        "cleanup": null,
        "recordedAtUnixNanos": 1,
        "ownerPid": owner_pid,
        "processObservationSchemaVersion": 1,
        "activeExecutionNode": "orphan-verifier",
        "activeProcessGroupId": leader_pid,
        "activeProcessGroupIdentity": {
            "leaderPid": leader_pid,
            "leaderStartTimeTicks": leader_identity.0,
            "processGroupId": leader_identity.1,
            "sessionId": leader_identity.2
        }
    });
    fs::write(
        state.path().join(format!("{attempt_id}.json")),
        serde_json::to_vec_pretty(&interrupted).expect("serialize interrupted attempt"),
    )
    .expect("write interrupted attempt");

    let retry = input(
        root.path(),
        state.path(),
        binding(&base, vec![base.clone(), base.clone()]),
        vec![command("retry", "true", &[])],
        preconditions,
    );
    assert!(
        !owner_proc.exists(),
        "owner PID fixture remains absent immediately before reconciliation"
    );
    let recovered = run_composition_with_test_supervisor(retry).unwrap_or_else(|error| {
        panic!("zombie-only verifier group should be reconciled safely: {error}")
    });
    let target_tree = run(
        root.path(),
        &["rev-parse", "--verify", &format!("{base}^{{tree}}")],
    );
    let receipt = recovered
        .supervisor_receipt
        .as_ref()
        .expect("fresh retry needs a real supervisor receipt");

    let interrupted_path = attempt_record_path(state.path(), attempt_id);
    let reconciled: serde_json::Value = serde_json::from_slice(
        &fs::read(&interrupted_path).expect("reconciled interrupted attempt"),
    )
    .expect("reconciled attempt JSON");
    assert_eq!(reconciled["failure"], "interrupted_owner_terminated");
    assert_eq!(reconciled["schemaVersion"], 2);
    assert_eq!(reconciled["ownerPid"], owner_pid);
    assert_eq!(reconciled["cleanup"]["attempted"], true);
    assert_eq!(reconciled["cleanup"]["removed"], true);
    assert_eq!(
        reconciled["isolatedWorktree"],
        worktree.to_string_lossy().as_ref()
    );
    assert!(
        !worktree.exists(),
        "reconciliation removes the old worktree directory"
    );
    assert!(
        !run(root.path(), &["worktree", "list", "--porcelain"])
            .lines()
            .any(|line| line == worktree_registration),
        "reconciliation removes the old worktree registration"
    );
    assert_eq!(reconciled["activeProcessGroupId"], serde_json::Value::Null);
    assert_eq!(
        reconciled["activeProcessGroupIdentity"],
        serde_json::Value::Null
    );

    assert_eq!(
        receipt.snapshot_digest,
        Digest::sha256_bytes(target_tree.as_bytes()),
        "supervisor receipt must bind the observed target tree"
    );
    assert_eq!(
        recovered.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    assert!(recovered.execution_evidence_complete);
    assert_eq!(recovered.processes_spawned, 1);
    assert_eq!(recovered.execution_records.len(), 1);
    assert_eq!(recovered.execution_records[0].node_id, "retry");
    assert!(recovered.execution_records[0].spawned);
    assert!(!recovered.execution_records[0].reused);
    assert!(recovered.execution_records[0].passed);
    assert_eq!(recovered.execution_records[0].exit_code, Some(0));
    assert_eq!(recovered.binding.target_sha, base);
    assert!(recovered.text_conflicts.is_empty());
    assert!(recovered.preconditions.iter().all(|item| item.satisfied));
    assert_eq!(receipt.schema_version, 1);
    assert_eq!(
        receipt.backend,
        CompositionSupervisorBackend::LinuxSubreaper
    );
    assert_eq!(receipt.attempt_id, recovered.attempt_id);
    assert!(!receipt.run_nonce.is_empty());
    assert_eq!(receipt.generation, 1);
    assert_eq!(receipt.repository_id, recovered.binding.repository_id);
    assert_eq!(receipt.target_sha, recovered.binding.target_sha);
    assert_eq!(
        receipt.runtime_version,
        recovered.binding.verifier.runtime_version
    );
    assert_eq!(
        receipt.runtime_digest,
        recovered.binding.verifier.runtime_digest
    );
    assert_eq!(
        receipt.command_plan_digest,
        recovered.identity.command_digest
    );
    assert_eq!(receipt.owner, receipt.supervisor);
    assert!(receipt.owner.process_id > 0);
    assert!(receipt.owner.start_time_ticks.is_some());
    assert!(receipt.supervisor.process_group_id.is_some());
    assert!(receipt.supervisor.session_id.is_some());
    assert_eq!(recovered.owner_pid, Some(receipt.supervisor.process_id));
    assert!(receipt.descendants_reaped_to_echild);
    assert!(!recovered.owned_tree_termination_unknown);
    let durable: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(state.path(), &recovered.attempt_id))
            .expect("durable fresh retry attempt"),
    )
    .expect("decode fresh retry attempt");
    assert_eq!(durable.supervisor_receipt, recovered.supervisor_receipt);

    match recovered.cleanup_disposition {
        CompositionCleanupDisposition::Cleaned => {
            assert!(recovered.passed, "retry failed: {recovered:?}");
            assert!(recovered.is_coherent_successful_terminal());
            let cleanup = recovered.cleanup.as_ref().expect("cleaned retry evidence");
            assert!(cleanup.attempted);
            assert!(cleanup.removed);
            assert!(cleanup.error.is_none());
        }
        CompositionCleanupDisposition::Deferred => {
            assert!(!recovered.passed);
            assert!(!recovered.is_coherent_successful_terminal());
            assert_eq!(
                recovered.failure.as_deref(),
                Some("composition_cleanup_deferred")
            );
            let cleanup = recovered.cleanup.as_ref().expect("deferred retry evidence");
            assert!(!cleanup.attempted);
            assert!(!cleanup.removed);
            let error = cleanup.error.as_deref().expect("external observer error");
            assert!(
                error.starts_with("verifier_process_state_unknown:cannot inspect process ")
                    && [" working directory", " file descriptors", " open files"]
                        .iter()
                        .any(|suffix| error.ends_with(suffix)),
                "unexpected observer error: {error}"
            );
            let retry_worktree = Path::new(&recovered.isolated_worktree);
            assert!(retry_worktree.is_dir(), "deferred retry tree must remain");
            let retry_registration = format!("worktree {}", retry_worktree.display());
            assert!(
                run(root.path(), &["worktree", "list", "--porcelain"])
                    .lines()
                    .any(|line| line == retry_registration),
                "deferred retry worktree registration must remain"
            );
        }
        other => panic!("unexpected zombie-only retry cleanup disposition: {other:?}"),
    }
}
