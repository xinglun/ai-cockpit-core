use super::*;

mod terminal_pipe_deadline_rule;

#[cfg(target_os = "linux")]
mod reader_capacity_diagnostic;

#[cfg(unix)]
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[cfg(any(
    target_os = "android",
    target_os = "aix",
    target_os = "cygwin",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "ios",
    target_os = "macos",
    target_os = "netbsd",
    target_os = "nto",
    target_os = "openbsd",
    target_os = "vxworks"
))]
type PollNfds = std::os::raw::c_uint;

#[cfg(all(
    unix,
    not(any(
        target_os = "android",
        target_os = "aix",
        target_os = "cygwin",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "ios",
        target_os = "macos",
        target_os = "netbsd",
        target_os = "nto",
        target_os = "openbsd",
        target_os = "vxworks"
    ))
))]
type PollNfds = std::os::raw::c_ulong;

#[cfg(unix)]
unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: PollNfds, timeout: i32) -> i32;
}

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}
const GIT_OUTPUT_CHUNK_BYTES: usize = 8 * 1024;
const BOUNDED_PIPE_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
#[cfg(test)]
mod suspended_job_setup_tests {
    use super::{JobAssignmentStage, assign_job_before_resume};
    use std::cell::RefCell;

    #[test]
    fn suspended_process_is_assigned_before_resume() {
        let events = RefCell::new(Vec::new());
        let process = assign_job_before_resume(
            "git",
            |process| {
                assert_eq!(*process, "git");
                events.borrow_mut().push("assign");
                Ok(())
            },
            |process| {
                assert_eq!(*process, "git");
                events.borrow_mut().push("resume");
                Ok(())
            },
            |process, stage| {
                let _ = (process, stage);
                events.borrow_mut().push("fail_closed");
                Ok(())
            },
        )
        .expect("assigned and resumed process");

        assert_eq!(process, "git");
        assert_eq!(*events.borrow(), ["assign", "resume"]);
    }

    #[test]
    fn assignment_failure_terminates_and_waits_without_resume() {
        let events = RefCell::new(Vec::new());
        let result = assign_job_before_resume(
            "git",
            |_| {
                events.borrow_mut().push("assign");
                Err("assignment failed".to_owned())
            },
            |_| panic!("resume must not run after failed assignment"),
            |process, stage| {
                assert_eq!(process, "git");
                assert_eq!(stage, JobAssignmentStage::NotAssigned);
                events.borrow_mut().push("terminate_and_wait");
                Ok(())
            },
        );

        assert_eq!(result.unwrap_err(), "assignment failed");
        assert_eq!(*events.borrow(), ["assign", "terminate_and_wait"]);
    }

    #[test]
    fn resume_failure_terminates_and_waits_after_assignment() {
        let events = RefCell::new(Vec::new());
        let result = assign_job_before_resume(
            "git",
            |_| {
                events.borrow_mut().push("assign");
                Ok(())
            },
            |_| {
                events.borrow_mut().push("resume");
                Err("resume failed".to_owned())
            },
            |process, stage| {
                assert_eq!(process, "git");
                assert_eq!(stage, JobAssignmentStage::Assigned);
                events.borrow_mut().push("terminate_and_wait");
                Ok(())
            },
        );

        assert_eq!(result.unwrap_err(), "resume failed");
        assert_eq!(*events.borrow(), ["assign", "resume", "terminate_and_wait"]);
    }
}

#[cfg(all(test, unix))]
mod unix_bounded_process_tests {
    #[cfg(target_os = "linux")]
    use super::Path;
    use super::bounded_process_output;
    use std::{
        fs,
        os::unix::process::CommandExt,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    const MODE: &str = "COCKPIT_GIT_BOUNDED_PROCESS_TEST_MODE";
    const MARKER: &str = "COCKPIT_GIT_BOUNDED_PROCESS_TEST_MARKER";
    const ESCAPED_TEST_NAME: &str = "bounded_process::unix_bounded_process_tests::escaped_pipe_descendant_returns_explicit_timeout_without_claiming_cleanup";
    const STARTED: &str = "COCKPIT_GIT_ESCAPED_DESCENDANT_STARTED";
    const DONE: &str = "COCKPIT_GIT_ESCAPED_DESCENDANT_DONE";
    #[cfg(target_os = "linux")]
    const CHILD_PID: &str = "COCKPIT_GIT_ESCAPED_DESCENDANT_PID";
    const HOLD_MS: &str = "COCKPIT_GIT_ESCAPED_DESCENDANT_HOLD_MS";
    #[cfg(target_os = "linux")]
    const CLEANUP_RESULT: &str = "COCKPIT_GIT_ESCAPED_DESCENDANT_CLEANUP_RESULT";
    #[cfg(target_os = "linux")]
    const SUPERVISOR_MODE: &str = "supervisor";
    const BOUNDED_WORKER_MODE: &str = "bounded-worker";
    const PARENT_HELPER_MODE: &str = "parent-helper";
    const DETACHED_HELPER_MODE: &str = "detached-helper";
    #[cfg(target_os = "linux")]
    const WORKER_DEADLINE: Duration = Duration::from_secs(6);
    #[cfg(target_os = "linux")]
    const FIXTURE_REAP_DEADLINE: Duration = Duration::from_secs(5);
    #[cfg(target_os = "linux")]
    const FORCED_REAP_DEADLINE: Duration = Duration::from_secs(1);
    #[cfg(target_os = "linux")]
    const OUTER_WATCHDOG: Duration = Duration::from_secs(16);

    unsafe extern "C" {
        fn setsid() -> i32;
    }

    #[cfg(target_os = "linux")]
    unsafe extern "C" {
        fn prctl(option: i32, ...) -> i32;
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }

    #[cfg(target_os = "linux")]
    fn enable_and_verify_subreaper() -> Result<(), String> {
        const PR_SET_CHILD_SUBREAPER: i32 = 36;
        const PR_GET_CHILD_SUBREAPER: i32 = 37;
        let zero = 0 as std::ffi::c_ulong;
        let set_result = unsafe {
            prctl(
                PR_SET_CHILD_SUBREAPER,
                1 as std::ffi::c_ulong,
                zero,
                zero,
                zero,
            )
        };
        if set_result != 0 {
            return Err(format!(
                "PR_SET_CHILD_SUBREAPER failed: {}",
                std::io::Error::last_os_error()
            ));
        }

        let mut enabled = 0i32;
        let get_result = unsafe {
            prctl(
                PR_GET_CHILD_SUBREAPER,
                &mut enabled as *mut i32,
                zero,
                zero,
                zero,
            )
        };
        if get_result != 0 || enabled != 1 {
            return Err(format!(
                "PR_GET_CHILD_SUBREAPER verification failed: result={get_result}, enabled={enabled}, error={}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn poll_waitpid(pid: i32) -> Result<Option<i32>, String> {
        const WNOHANG: i32 = 1;
        loop {
            let mut status = 0i32;
            let result = unsafe { waitpid(pid, &mut status, WNOHANG) };
            if result == pid {
                return Ok(Some(status));
            }
            if result == 0 {
                return Ok(None);
            }
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("waitpid({pid}, WNOHANG) failed: {error}"));
        }
    }

    #[cfg(target_os = "linux")]
    fn wait_for_fixture_reap(pid: i32) -> Result<(i32, bool), String> {
        const SIGKILL: i32 = 9;
        const ESRCH: i32 = 3;
        let natural_deadline = Instant::now() + FIXTURE_REAP_DEADLINE;
        loop {
            if let Some(status) = poll_waitpid(pid)? {
                return Ok((status, false));
            }
            if Instant::now() >= natural_deadline {
                if let Some(status) = poll_waitpid(pid)? {
                    return Ok((status, false));
                }
                let result = unsafe { super::kill(pid, SIGKILL) };
                if result != 0 && std::io::Error::last_os_error().raw_os_error() != Some(ESRCH) {
                    return Err(format!(
                        "SIGKILL for adopted fixture child {pid} failed: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                let reap_deadline = Instant::now() + FORCED_REAP_DEADLINE;
                loop {
                    if let Some(status) = poll_waitpid(pid)? {
                        return Ok((status, true));
                    }
                    if Instant::now() >= reap_deadline {
                        return Err(format!(
                            "adopted fixture child {pid} was not reaped within the forced-reap deadline"
                        ));
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(target_os = "linux")]
    fn verify_supervisor_has_no_children() -> Result<(), String> {
        const WNOHANG: i32 = 1;
        const ECHILD: i32 = 10;
        let deadline = Instant::now() + FORCED_REAP_DEADLINE;
        loop {
            let mut status = 0i32;
            let result = unsafe { waitpid(-1, &mut status, WNOHANG) };
            if result == -1 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(ECHILD) {
                    return Ok(());
                }
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("waitpid(-1, WNOHANG) failed: {error}"));
            }
            if result > 0 {
                return Err(format!(
                    "unexpected adopted child {result} was still waitable after fixture cleanup"
                ));
            }
            if Instant::now() >= deadline {
                return Err("supervisor still has a live child after fixture cleanup".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(target_os = "linux")]
    fn exit_status_is_success(status: i32) -> bool {
        status & 0x7f == 0 && (status >> 8) & 0xff == 0
    }

    #[cfg(target_os = "linux")]
    fn exit_status_is_signal(status: i32, signal: i32) -> bool {
        status & 0x7f == signal
    }

    #[cfg(target_os = "linux")]
    fn linux_subreaper_supervisor() -> Result<(), String> {
        enable_and_verify_subreaper()?;
        let started = std::env::var(STARTED).map_err(|error| error.to_string())?;
        let done = std::env::var(DONE).map_err(|error| error.to_string())?;
        let child_pid_path = std::env::var(CHILD_PID).map_err(|error| error.to_string())?;
        let cleanup_result_path =
            std::env::var(CLEANUP_RESULT).map_err(|error| error.to_string())?;
        let hold_ms = std::env::var(HOLD_MS)
            .map_err(|error| error.to_string())?
            .parse::<u64>()
            .map_err(|error| error.to_string())?;
        let expects_forced_cleanup = hold_ms > 3_000;
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut worker = Command::new(executable);
        worker
            .args(["--exact", ESCAPED_TEST_NAME, "--nocapture"])
            .env(MODE, BOUNDED_WORKER_MODE)
            .env(STARTED, &started)
            .env(DONE, &done)
            .env(CHILD_PID, &child_pid_path)
            .env(HOLD_MS, hold_ms.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let mut worker = worker.spawn().map_err(|error| error.to_string())?;
        let worker_deadline = Instant::now() + WORKER_DEADLINE;
        let mut worker_timed_out = false;
        let mut worker_poll_error = None;
        let worker_status = loop {
            match worker.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < worker_deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                Ok(None) => {
                    let _ = unsafe { super::kill(-(worker.id() as i32), 9) };
                    worker_timed_out = true;
                    break loop {
                        match worker.try_wait() {
                            Ok(Some(status)) => break Some(status),
                            Ok(None) if Instant::now() < worker_deadline + FORCED_REAP_DEADLINE => {
                                thread::sleep(Duration::from_millis(20));
                            }
                            Ok(None) => break None,
                            Err(error) => {
                                worker_poll_error = Some(error.to_string());
                                break None;
                            }
                        }
                    };
                }
                Err(error) => {
                    let _ = unsafe { super::kill(-(worker.id() as i32), 9) };
                    worker_timed_out = true;
                    worker_poll_error = Some(error.to_string());
                    break loop {
                        match worker.try_wait() {
                            Ok(Some(status)) => break Some(status),
                            Ok(None) if Instant::now() < worker_deadline + FORCED_REAP_DEADLINE => {
                                thread::sleep(Duration::from_millis(20));
                            }
                            Ok(None) => break None,
                            Err(error) => {
                                worker_poll_error = Some(error.to_string());
                                break None;
                            }
                        }
                    };
                }
            }
        };

        let child_pid = std::fs::read_to_string(&child_pid_path)
            .map_err(|error| format!("fixture PID marker unavailable: {error}"))
            .and_then(|value| {
                value
                    .trim()
                    .parse::<i32>()
                    .map_err(|error| format!("fixture PID marker is invalid: {error}"))
            });
        let (reap_result, started_result) = match child_pid {
            Ok(pid) if pid > 0 => (
                wait_for_fixture_reap(pid),
                std::fs::read_to_string(&started)
                    .map(|started| {
                        if started.trim() == format!("pid={pid}") {
                            Ok(())
                        } else {
                            Err(format!(
                                "fixture started PID does not match spawn PID: started={started:?}, spawn={pid}"
                            ))
                        }
                    })
                    .map_err(|error| format!("fixture did not write its started marker: {error}"))
                    .and_then(|result| result),
            ),
            Ok(pid) => (
                Err(format!("fixture PID marker must be positive, got {pid}")),
                Ok(()),
            ),
            Err(error) => (Err(error), Ok(())),
        };
        let no_children_result = verify_supervisor_has_no_children();
        let (fixture_status, forced_cleanup) = reap_result?;
        no_children_result?;
        started_result?;
        if worker_timed_out
            || worker_poll_error.is_some()
            || !worker_status.is_some_and(|status| status.success())
        {
            return Err(format!(
                "bounded worker did not finish successfully: status={worker_status:?}, timed_out={worker_timed_out}, poll_error={worker_poll_error:?}"
            ));
        }

        let done_exists = std::path::Path::new(&done).exists();
        if expects_forced_cleanup {
            if !forced_cleanup || done_exists || !exit_status_is_signal(fixture_status, 9) {
                return Err(format!(
                    "injected cleanup timeout did not prove bounded kill/reap: forced={forced_cleanup}, done={done_exists}, wait_status={fixture_status}"
                ));
            }
            std::fs::write(cleanup_result_path, "killed_after_reap_deadline")
                .map_err(|error| error.to_string())?;
        } else {
            if forced_cleanup || !done_exists || !exit_status_is_success(fixture_status) {
                return Err(format!(
                    "natural fixture cleanup was not reaped successfully: forced={forced_cleanup}, done={done_exists}, wait_status={fixture_status}"
                ));
            }
            std::fs::write(cleanup_result_path, "natural_exit_reaped")
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn run_linux_supervisor_case(directory: &Path, hold_ms: u64, expected: &str) {
        let started = directory.join("escaped-started");
        let done = directory.join("escaped-done");
        let child_pid = directory.join("escaped-pid");
        let cleanup_result = directory.join("cleanup-result");
        let executable = std::env::current_exe().expect("test executable");
        let mut supervisor = Command::new(executable);
        supervisor
            .args(["--exact", ESCAPED_TEST_NAME, "--nocapture"])
            .env(MODE, SUPERVISOR_MODE)
            .env(STARTED, &started)
            .env(DONE, &done)
            .env(CHILD_PID, &child_pid)
            .env(HOLD_MS, hold_ms.to_string())
            .env(CLEANUP_RESULT, &cleanup_result)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .process_group(0);
        let mut supervisor = supervisor.spawn().expect("spawn isolated supervisor");
        let deadline = Instant::now() + OUTER_WATCHDOG;
        let mut supervisor_poll_error = None;
        let status = loop {
            match supervisor.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => supervisor_poll_error = Some(error.to_string()),
            }
            if Instant::now() >= deadline {
                let supervisor_pid = supervisor.id();
                let kill_result = match supervisor.kill() {
                    Ok(()) => "sent".to_owned(),
                    Err(error) => format!("error:{error}"),
                };
                let cleanup_deadline = Instant::now() + Duration::from_secs(1);
                let mut cleanup_polls = Vec::new();
                let mut cleanup_confirmed = false;
                let terminal_record = loop {
                    if Instant::now() >= cleanup_deadline {
                        break "deadline_elapsed_before_exit_confirmation".to_owned();
                    }
                    match supervisor.try_wait() {
                        Ok(Some(status)) => {
                            let record = format!("exit_confirmed:{status:?}");
                            cleanup_polls.push(record.clone());
                            cleanup_confirmed = true;
                            break record;
                        }
                        Ok(None) => {
                            cleanup_polls.push("still_running".to_owned());
                            let remaining =
                                cleanup_deadline.saturating_duration_since(Instant::now());
                            if remaining.is_zero() {
                                break "deadline_expired_while_running".to_owned();
                            }
                            thread::sleep(remaining.min(Duration::from_millis(20)));
                        }
                        Err(error) => {
                            let record = format!("poll_error:{error}");
                            cleanup_polls.push(record.clone());
                            break record;
                        }
                    }
                };
                panic!(
                    "isolated supervisor exceeded its worker plus cleanup watchdog; \
                     supervisor_pid={supervisor_pid}; watchdog_poll_error={supervisor_poll_error:?}; \
                     kill_result={kill_result}; cleanup_budget_ms=1000; cleanup_poll_interval_ms=20; \
                     cleanup_poll_count={}; cleanup_polls={cleanup_polls:?}; \
                     terminal={terminal_record}; \
                     cleanup_confirmed={cleanup_confirmed}; cleanup_unconfirmed={}; \
                     possible_residual_supervisor={}; blocking_wait_attempted=false",
                    cleanup_polls.len(),
                    !cleanup_confirmed,
                    !cleanup_confirmed
                );
            }
            thread::sleep(Duration::from_millis(20));
        };
        assert!(
            supervisor_poll_error.is_none(),
            "isolated supervisor polling failed: {supervisor_poll_error:?}"
        );
        assert!(status.success(), "isolated supervisor failed: {status}");
        let cleanup_result = std::fs::read_to_string(cleanup_result)
            .expect("supervisor must report its verified cleanup path");
        assert_eq!(cleanup_result, expected);
    }

    #[test]
    fn parent_exit_terminates_pipe_holding_descendant() {
        if std::env::var(MODE).ok().as_deref() == Some("worker") {
            let marker = std::env::var(MARKER).expect("marker path");
            let mut command = super::native_process_fixture::command("pipe-parent");
            command
                .env(super::native_process_fixture::PID_FILE, marker)
                .process_group(0);
            let output = bounded_process_output(command, 1024).expect("bounded output");
            assert!(output.success);
            assert_eq!(
                output.stdout.strip_prefix(b"\nrunning 1 test\n"),
                Some(b"bounded output\n".as_slice())
            );
            return;
        }

        let directory = tempfile::tempdir().expect("tempdir");
        let marker = directory.path().join("git-pid");
        let executable = std::env::current_exe().expect("test executable");
        let mut worker = Command::new(executable);
        worker
            .args([
                "--exact",
                "bounded_process::unix_bounded_process_tests::parent_exit_terminates_pipe_holding_descendant",
                "--nocapture",
            ])
            .env(MODE, "worker")
            .env(MARKER, &marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let mut worker = worker.spawn().expect("spawn bounded-output worker");
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(status) = worker.try_wait().expect("poll bounded-output worker") {
                assert!(status.success(), "worker exited unsuccessfully: {status}");
                assert!(marker.exists(), "bounded subprocess helper must run");
                break;
            }
            if Instant::now() >= deadline {
                if let Ok(pid) = fs::read_to_string(&marker)
                    && let Ok(pid) = pid.trim().parse::<i32>()
                {
                    let _ = unsafe { super::kill(-pid, 9) };
                }
                let _ = unsafe { super::kill(-(worker.id() as i32), 9) };
                let _ = worker.wait();
                panic!("bounded-output worker hung after its parent exited");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn escaped_pipe_descendant_returns_explicit_timeout_without_claiming_cleanup() {
        #[cfg(target_os = "linux")]
        if std::env::var(MODE).ok().as_deref() == Some(SUPERVISOR_MODE) {
            linux_subreaper_supervisor()
                .unwrap_or_else(|error| panic!("isolated supervisor failed: {error}"));
            return;
        }

        if std::env::var(MODE).ok().as_deref() == Some(DETACHED_HELPER_MODE) {
            let started = std::env::var(STARTED).expect("started marker path");
            let done = std::env::var(DONE).expect("done marker path");
            let hold_ms = std::env::var(HOLD_MS)
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(3_000);
            fs::write(&started, format!("pid={}", std::process::id()))
                .expect("write started marker");
            thread::sleep(Duration::from_millis(hold_ms));
            fs::write(&done, "done").expect("write done marker");
            return;
        }

        if std::env::var(MODE).ok().as_deref() == Some(PARENT_HELPER_MODE) {
            let started = std::env::var(STARTED).expect("started marker path");
            let done = std::env::var(DONE).expect("done marker path");
            let executable = std::env::current_exe().expect("test executable");
            let mut detached = Command::new(executable);
            detached
                .args(["--exact", ESCAPED_TEST_NAME, "--nocapture"])
                .env(MODE, DETACHED_HELPER_MODE)
                .env(STARTED, &started)
                .env(DONE, &done)
                .stdout(Stdio::null());
            #[cfg(target_os = "linux")]
            let child_pid_path = std::env::var(CHILD_PID).expect("fixture PID marker path");
            unsafe {
                detached.pre_exec(|| {
                    if setsid() == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            #[cfg(target_os = "linux")]
            {
                #[expect(
                    clippy::zombie_processes,
                    reason = "the isolated Linux supervisor adopts and waitpids this exact escaped fixture child"
                )]
                let mut detached_child = detached.spawn().expect("spawn escaped pipe holder");
                if let Err(error) = fs::write(&child_pid_path, detached_child.id().to_string()) {
                    let _ = detached_child.kill();
                    let _ = detached_child.wait();
                    panic!("write fixture PID marker failed: {error}");
                }
            }
            #[cfg(not(target_os = "linux"))]
            #[expect(
                clippy::zombie_processes,
                reason = "this non-Linux escaped-pipe fixture must outlive its parent; the outer test waits for its finite done marker"
            )]
            let _detached = detached.spawn().expect("spawn escaped pipe holder");
            let started_deadline = Instant::now() + Duration::from_secs(2);
            while !std::path::Path::new(&started).exists() && Instant::now() < started_deadline {
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                std::path::Path::new(&started).exists(),
                "escaped helper must start before its parent exits"
            );
            println!("bounded output");
            return;
        }

        if std::env::var(MODE).ok().as_deref() == Some(BOUNDED_WORKER_MODE) {
            let started = std::env::var(STARTED).expect("started marker path");
            let done = std::env::var(DONE).expect("done marker path");
            let executable = std::env::current_exe().expect("test executable");
            let mut command = Command::new(executable);
            command
                .args(["--exact", ESCAPED_TEST_NAME, "--nocapture"])
                .env(MODE, PARENT_HELPER_MODE)
                .env(STARTED, &started)
                .env(DONE, &done)
                .process_group(0);
            #[cfg(target_os = "linux")]
            command
                .env(
                    CHILD_PID,
                    std::env::var(CHILD_PID).expect("fixture PID marker path"),
                )
                .env(
                    HOLD_MS,
                    std::env::var(HOLD_MS).expect("fixture hold duration"),
                );
            #[cfg(target_os = "linux")]
            let open_fds_before = fs::read_dir("/proc/self/fd")
                .expect("enumerate caller file descriptors")
                .count();
            let error = bounded_process_output(command, 1024)
                .expect_err("escaped descendant must not hold bounded Git output forever");
            assert!(
                error
                    .to_string()
                    .contains("descendant cleanup could not be confirmed"),
                "timeout must report uncertain cleanup explicitly: {error}"
            );
            assert!(std::path::Path::new(&started).exists());
            assert!(
                !std::path::Path::new(&done).exists(),
                "the detached fixture should still be alive when the bounded read refuses"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                fs::read_dir("/proc/self/fd")
                    .expect("enumerate caller file descriptors after cancellation")
                    .count(),
                open_fds_before,
                "timed-out bounded output must cancel its pipe readers and close their descriptors"
            );
            return;
        }

        #[cfg(target_os = "linux")]
        {
            let normal_case = tempfile::tempdir().expect("normal cleanup tempdir");
            run_linux_supervisor_case(normal_case.path(), 3_000, "natural_exit_reaped");

            let cleanup_timeout_case = tempfile::tempdir().expect("cleanup-timeout tempdir");
            run_linux_supervisor_case(
                cleanup_timeout_case.path(),
                30_000,
                "killed_after_reap_deadline",
            );
        }

        #[cfg(not(target_os = "linux"))]
        {
            let directory = tempfile::tempdir().expect("tempdir");
            let started = directory.path().join("escaped-started");
            let done = directory.path().join("escaped-done");
            let executable = std::env::current_exe().expect("test executable");
            let mut worker = Command::new(executable);
            worker
                .args(["--exact", ESCAPED_TEST_NAME, "--nocapture"])
                .env(MODE, BOUNDED_WORKER_MODE)
                .env(STARTED, &started)
                .env(DONE, &done)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0);
            let mut worker = worker.spawn().expect("spawn bounded-output worker");
            let worker_deadline = Instant::now() + Duration::from_secs(6);
            let worker_status = loop {
                if let Some(status) = worker.try_wait().expect("poll bounded-output worker") {
                    break status;
                }
                if Instant::now() >= worker_deadline {
                    let _ = unsafe { super::kill(-(worker.id() as i32), 9) };
                    let _ = worker.wait();
                    panic!("bounded-output worker exceeded its deadline");
                }
                thread::sleep(Duration::from_millis(20));
            };

            let cleanup_deadline = Instant::now() + Duration::from_secs(5);
            while !done.exists() && Instant::now() < cleanup_deadline {
                thread::sleep(Duration::from_millis(20));
            }
            assert!(done.exists(), "detached test helper must self-terminate");
            assert!(
                worker_status.success(),
                "bounded-output worker failed: {worker_status}"
            );
            assert!(started.exists(), "escaped subprocess helper must run");
        }
    }
}

#[cfg(all(test, windows))]
mod windows_job_object_tests {
    use super::{GitError, bounded_process_output};
    use std::{
        io::Write,
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    const MODE: &str = "COCKPIT_GIT_WINDOWS_JOB_TEST_MODE";
    const OUTPUT_LIMIT: usize = 8 * 1024;

    #[test]
    fn overflow_parent_entry() {
        if std::env::var(MODE).ok().as_deref() != Some("parent") {
            return;
        }
        let descendant = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "bounded_process::windows_job_object_tests::pipe_descendant_entry",
                "--nocapture",
            ])
            .env(MODE, "descendant")
            .spawn()
            .expect("spawn pipe-holding descendant");

        let mut stderr = std::io::stderr().lock();
        stderr
            .write_all(&vec![b'x'; 32 * 1024])
            .expect("write overflow bytes");
        stderr.flush().expect("flush overflow bytes");
        drop(descendant);
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn pipe_descendant_entry() {
        if std::env::var(MODE).ok().as_deref() != Some("descendant") {
            return;
        }
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn bounded_runner_entry() {
        if std::env::var(MODE).ok().as_deref() != Some("runner") {
            return;
        }
        let mut command = Command::new(std::env::current_exe().expect("test executable"));
        command
            .args([
                "--exact",
                "bounded_process::windows_job_object_tests::overflow_parent_entry",
                "--nocapture",
            ])
            .env(MODE, "parent")
            .stdin(Stdio::null());
        assert!(matches!(
            bounded_process_output(command, OUTPUT_LIMIT),
            Err(GitError::OutputLimitExceeded {
                limit: OUTPUT_LIMIT
            })
        ));
    }

    #[test]
    fn output_overflow_kills_descendant_holding_inherited_pipe() {
        use std::os::windows::process::CommandExt;

        let supervisor_job = super::windows_job::Job::new().expect("create supervisor Job Object");
        let mut runner_command = Command::new(std::env::current_exe().expect("test executable"));
        runner_command
            .args([
                "--exact",
                "bounded_process::windows_job_object_tests::bounded_runner_entry",
                "--nocapture",
            ])
            .env(MODE, "runner");
        runner_command.creation_flags(super::windows_job::CREATE_SUSPENDED);
        let mut runner = runner_command
            .spawn()
            .expect("spawn suspended bounded runner process");
        let setup = supervisor_job
            .assign(&runner)
            .and_then(|()| super::windows_job::resume_primary_thread(runner.id()));
        if let Err(error) = setup {
            let runner_stopped = cleanup_test_processes(&mut runner, &supervisor_job);
            panic!("could not start supervised runner: {error}; runner_stopped={runner_stopped}");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            match runner.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Ok(None) => {
                    let runner_stopped = cleanup_test_processes(&mut runner, &supervisor_job);
                    panic!("bounded output timed out; runner_stopped={runner_stopped}");
                }
                Err(error) => {
                    let runner_stopped = cleanup_test_processes(&mut runner, &supervisor_job);
                    panic!(
                        "could not wait for bounded runner: {error}; runner_stopped={runner_stopped}"
                    );
                }
            }
        };
        if !status.success() {
            let runner_stopped = cleanup_test_processes(&mut runner, &supervisor_job);
            panic!("bounded runner subprocess failed: {status}; runner_stopped={runner_stopped}");
        }
        drop(runner);

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut active_processes = supervisor_job
            .active_processes()
            .expect("query supervised process count");
        while active_processes != 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
            active_processes = supervisor_job
                .active_processes()
                .expect("query supervised process count while waiting for descendants");
        }
        assert_eq!(
            active_processes, 0,
            "the bounded process Job Object must terminate its descendants"
        );
    }

    fn cleanup_test_processes(
        runner: &mut Child,
        supervisor_job: &super::windows_job::Job,
    ) -> bool {
        let _ = supervisor_job.terminate();
        let _ = runner.kill();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match runner.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Ok(None) | Err(_) => return false,
            }
        }
    }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobAssignmentStage {
    NotAssigned,
    Assigned,
}

#[cfg(any(windows, test))]
fn assign_job_before_resume<T>(
    process: T,
    assign: impl FnOnce(&T) -> Result<(), String>,
    resume: impl FnOnce(&T) -> Result<(), String>,
    fail_closed: impl FnOnce(T, JobAssignmentStage) -> Result<(), String>,
) -> Result<T, String> {
    if let Err(error) = assign(&process) {
        let cleanup = fail_closed(process, JobAssignmentStage::NotAssigned);
        return Err(append_cleanup_error(error, cleanup));
    }
    if let Err(error) = resume(&process) {
        let cleanup = fail_closed(process, JobAssignmentStage::Assigned);
        return Err(append_cleanup_error(error, cleanup));
    }
    Ok(process)
}

#[cfg(any(windows, test))]
fn append_cleanup_error(error: String, cleanup: Result<(), String>) -> String {
    match cleanup {
        Ok(()) => error,
        Err(cleanup) => format!("{error}; fail-closed cleanup failed: {cleanup}"),
    }
}

struct BoundedProcess {
    child: Child,
    reaped: bool,
    termination_requested_at: Option<Instant>,
    #[cfg(windows)]
    job: Option<windows_job::Job>,
}

impl BoundedProcess {
    fn spawn(mut command: Command) -> Result<Self, GitError> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_job::CREATE_SUSPENDED;

            let job =
                windows_job::Job::new().map_err(|error| GitError::Command(error.to_string()))?;
            command.creation_flags(CREATE_SUSPENDED);
            let child = command
                .spawn()
                .map_err(|error| GitError::Command(error.to_string()))?;
            let process = Self {
                child,
                reaped: false,
                termination_requested_at: None,
                job: Some(job),
            };
            assign_job_before_resume(
                process,
                |process| process.assign_to_job(),
                |process| process.resume_primary_thread(),
                |mut process, stage| process.fail_closed_start(stage),
            )
            .map_err(GitError::Command)
        }

        #[cfg(not(windows))]
        {
            let child = command
                .spawn()
                .map_err(|error| GitError::Command(error.to_string()))?;
            Ok(Self {
                child,
                reaped: false,
                termination_requested_at: None,
            })
        }
    }

    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.reaped = true;
        }
        Ok(status)
    }

    fn reap_after_termination(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let deadline = self
            .termination_requested_at
            .ok_or_else(|| std::io::Error::other("cleanup requested without termination"))?
            + BOUNDED_PIPE_CLOSE_TIMEOUT;
        poll_terminal_until(deadline, || self.try_wait())
    }

    fn terminate(&mut self) {
        self.termination_requested_at
            .get_or_insert_with(Instant::now);
        #[cfg(unix)]
        {
            const SIGKILL: i32 = 9;
            let process_group = -(self.child.id() as i32);
            let _ = unsafe { kill(process_group, SIGKILL) };
        }
        #[cfg(windows)]
        self.terminate_job();
        let _ = self.child.kill();
    }

    #[cfg(windows)]
    fn assign_to_job(&self) -> Result<(), String> {
        self.job
            .as_ref()
            .expect("job is present until setup completes")
            .assign(&self.child)
            .map_err(|error| {
                format!("could not assign suspended Git process to Job Object: {error}")
            })
    }

    #[cfg(windows)]
    fn resume_primary_thread(&self) -> Result<(), String> {
        windows_job::resume_primary_thread(self.child.id())
            .map_err(|error| format!("could not resume suspended Git process: {error}"))
    }

    #[cfg(windows)]
    fn fail_closed_start(&mut self, stage: JobAssignmentStage) -> Result<(), String> {
        if stage == JobAssignmentStage::Assigned {
            self.terminate_job();
        }
        self.job.take();
        let _ = self.child.kill();
        self.termination_requested_at
            .get_or_insert_with(Instant::now);
        match self.reap_after_termination() {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err("failed suspended Git process reap unconfirmed".into()),
            Err(error) => Err(format!(
                "failed suspended Git process reap unconfirmed: {error}"
            )),
        }
    }

    #[cfg(windows)]
    fn terminate_job(&mut self) {
        self.termination_requested_at
            .get_or_insert_with(Instant::now);
        if let Some(job) = self.job.take() {
            let _ = job.terminate();
            drop(job);
        }
    }

    #[cfg(windows)]
    fn terminate_descendants_after_parent_exit(&mut self) {
        self.terminate_job();
    }
}

impl Drop for BoundedProcess {
    fn drop(&mut self) {
        if !self.reaped && self.termination_requested_at.is_none() {
            self.terminate();
        }
        if !self.reaped {
            let _ = self.reap_after_termination();
        }
    }
}

fn poll_terminal_until<T>(
    deadline: Instant,
    mut observe: impl FnMut() -> std::io::Result<Option<T>>,
) -> std::io::Result<Option<T>> {
    loop {
        match observe() {
            terminal @ Ok(Some(_)) => return terminal,
            Ok(None) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(windows)]
mod windows_job {
    #[cfg(test)]
    use std::ptr::null_mut;
    use std::{io, mem::size_of, os::windows::io::AsRawHandle, process::Child, ptr::null};
    #[cfg(test)]
    use windows_sys::Win32::System::JobObjects::{
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
        QueryInformationJobObject,
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };

    pub(super) use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;

    pub(super) struct Job(Handle);

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            let handle = unsafe { CreateJobObjectW(null(), null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(Handle(handle));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = unsafe {
                SetInformationJobObject(
                    job.0.0,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if configured == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        pub(super) fn assign(&self, child: &Child) -> io::Result<()> {
            let process = child.as_raw_handle() as HANDLE;
            if unsafe { AssignProcessToJobObject(self.0.0, process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub(super) fn terminate(&self) -> io::Result<()> {
            if unsafe { TerminateJobObject(self.0.0, 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        #[cfg(test)]
        pub(super) fn active_processes(&self) -> io::Result<u32> {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let queried = unsafe {
                QueryInformationJobObject(
                    self.0.0,
                    JobObjectBasicAccountingInformation,
                    (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                )
            };
            if queried == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(accounting.ActiveProcesses)
        }
    }

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn suspended_thread_id(process_id: u32) -> io::Result<u32> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot.is_null() || snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let _snapshot = Handle(snapshot);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        if unsafe { Thread32First(snapshot, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut thread_id = None;
        loop {
            if entry.th32OwnerProcessID == process_id
                && thread_id.replace(entry.th32ThreadID).is_some()
            {
                return Err(io::Error::other(
                    "suspended Git process had more than one thread before resume",
                ));
            }
            if unsafe { Thread32Next(snapshot, &mut entry) } == 0 {
                break;
            }
        }
        thread_id
            .ok_or_else(|| io::Error::other("suspended Git process primary thread was not found"))
    }

    pub(super) fn resume_primary_thread(process_id: u32) -> io::Result<()> {
        let thread_id = suspended_thread_id(process_id)?;
        let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, thread_id) };
        if thread.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _thread = Handle(thread);
        let previous_suspend_count = unsafe { ResumeThread(thread) };
        if previous_suspend_count == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if previous_suspend_count != 1 {
            return Err(io::Error::other(format!(
                "expected one suspended primary thread, found suspend count {previous_suspend_count}"
            )));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoundedStream {
    Stdout,
    Stderr,
}

type BoundedReaderTask = Box<dyn FnOnce() + Send + 'static>;

enum BoundedReadMessage {
    Chunk(BoundedStream, Vec<u8>),
    Error(String),
}

#[cfg(unix)]
trait BoundedPipeReader: Read + AsRawFd {}

#[cfg(unix)]
impl<T: Read + AsRawFd> BoundedPipeReader for T {}

#[cfg(windows)]
trait BoundedPipeReader: Read + std::os::windows::io::AsRawHandle {}

#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle> BoundedPipeReader for T {}

#[cfg(not(any(unix, windows)))]
trait BoundedPipeReader: Read {}

#[cfg(not(any(unix, windows)))]
impl<T: Read> BoundedPipeReader for T {}

fn forward_pipe<R: BoundedPipeReader>(
    mut reader: R,
    stream: BoundedStream,
    sender: SyncSender<BoundedReadMessage>,
    cancelled: Arc<AtomicBool>,
    eof: Arc<std::sync::OnceLock<Instant>>,
) {
    #[cfg(unix)]
    let mut poll_fd = {
        PollFd {
            fd: reader.as_raw_fd(),
            events: 0x001,
            revents: 0,
        }
    };
    let mut buffer = [0_u8; GIT_OUTPUT_CHUNK_BYTES];
    loop {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        #[cfg(unix)]
        {
            let ready = unsafe { poll(&mut poll_fd, 1, 50) };
            if ready == 0 {
                continue;
            }
            if ready < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                let _ = sender.send(BoundedReadMessage::Error(error.to_string()));
                break;
            }
            if poll_fd.revents & 0x020 != 0 {
                let _ = sender.send(BoundedReadMessage::Error(
                    "output pipe became invalid while polling".into(),
                ));
                break;
            }
        }
        #[cfg(windows)]
        let read_len = {
            use windows_sys::Win32::System::Pipes::PeekNamedPipe;
            let mut available = 0_u32;
            let peeked = unsafe {
                PeekNamedPipe(
                    reader.as_raw_handle().cast(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &raw mut available,
                    std::ptr::null_mut(),
                )
            };
            if peeked == 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(109 | 232)) {
                    let _ = eof.set(Instant::now());
                } else {
                    let _ = sender.send(BoundedReadMessage::Error(error.to_string()));
                }
                break;
            }
            if available == 0 {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            buffer.len().min(available as usize)
        };
        #[cfg(not(windows))]
        let read_len = buffer.len();
        match reader.read(&mut buffer[..read_len]) {
            Ok(0) => {
                let _ = eof.set(Instant::now());
                break;
            }
            Ok(count) => {
                if sender
                    .send(BoundedReadMessage::Chunk(stream, buffer[..count].to_vec()))
                    .is_err()
                {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = sender.send(BoundedReadMessage::Error(error.to_string()));
                break;
            }
        }
    }
}

pub(super) fn bounded_process_output(
    command: Command,
    max_output_bytes: usize,
) -> Result<BoundedGitOutput, GitError> {
    bounded_process_output_inner(command, max_output_bytes, None)
}

pub(super) fn bounded_process_output_with_timeout(
    command: Command,
    max_output_bytes: usize,
    timeout: Duration,
) -> Result<BoundedGitOutput, GitError> {
    bounded_process_output_inner(command, max_output_bytes, Some(timeout))
}

pub(super) fn bounded_process_output_with_input_file(
    command: Command,
    input: std::fs::File,
    max_output_bytes: usize,
    timeout: Duration,
) -> Result<BoundedGitOutput, GitError> {
    bounded_process_output_inner_with_reader_spawner(
        command,
        max_output_bytes,
        Some(timeout),
        Some(input),
        true,
        spawn_bounded_reader,
    )
    .map(bounded_git_output)
}

fn bounded_process_output_inner(
    command: Command,
    max_output_bytes: usize,
    timeout: Option<Duration>,
) -> Result<BoundedGitOutput, GitError> {
    bounded_process_output_inner_with_reader_spawner(
        command,
        max_output_bytes,
        timeout,
        None,
        true,
        spawn_bounded_reader,
    )
    .map(bounded_git_output)
}

pub(super) fn bounded_command_output_with_timeout(
    command: Command,
    max_output_bytes: usize,
    timeout: Duration,
) -> Result<std::process::Output, GitError> {
    bounded_process_output_inner_with_reader_spawner(
        command,
        max_output_bytes,
        Some(timeout),
        None,
        false,
        spawn_bounded_reader,
    )
}

pub(super) fn bounded_command_status_with_timeout(
    command: Command,
    timeout: Duration,
) -> Result<std::process::ExitStatus, GitError> {
    let deadline = Instant::now() + timeout;
    let mut child = BoundedProcess::spawn(command)?;
    let observed = poll_terminal_until(deadline, || child.try_wait());
    if let Ok(Some(status)) = &observed {
        child.terminate();
        return Ok(*status);
    }
    child.terminate();
    let reason = match observed {
        Ok(None) => None,
        Err(error) => Some(error.to_string()),
        Ok(Some(_)) => unreachable!(),
    };
    match child.reap_after_termination() {
        Ok(Some(_)) => match reason {
            Some(error) => Err(GitError::Command(format!(
                "command terminal observation failed: {error}"
            ))),
            None => Err(GitError::CommandTimeout {
                timeout_ms: timeout.as_millis().min(u64::MAX as u128) as u64,
            }),
        },
        Ok(None) => Err(GitError::Command(
            "command direct child reap unconfirmed; descendant cleanup could not be confirmed"
                .into(),
        )),
        Err(error) => Err(GitError::Command(format!(
            "command direct child reap unconfirmed: {error}; descendant cleanup could not be confirmed"
        ))),
    }
}

fn bounded_git_output(output: std::process::Output) -> BoundedGitOutput {
    BoundedGitOutput {
        success: output.status.success(),
        stdout: output.stdout,
        stderr: output.stderr,
        exit_code: output.status.code(),
    }
}

fn spawn_bounded_reader(
    stream: BoundedStream,
    task: BoundedReaderTask,
) -> std::io::Result<thread::JoinHandle<()>> {
    let name = bounded_stream_name(stream);
    thread::Builder::new().name(name.to_owned()).spawn(task)
}

fn bounded_stream_name(stream: BoundedStream) -> &'static str {
    match stream {
        BoundedStream::Stdout => "stdout",
        BoundedStream::Stderr => "stderr",
    }
}

#[cfg(unix)]
fn diagnostic_pipe_duplicate(pipe: &impl std::os::fd::AsFd) -> Option<std::os::fd::OwnedFd> {
    pipe.as_fd().try_clone_to_owned().ok()
}

#[cfg(unix)]
fn diagnostic_pipe_state(pipe: Option<&std::os::fd::OwnedFd>) -> &'static str {
    let Some(pipe) = pipe else {
        return "unavailable";
    };
    let mut fd = PollFd {
        fd: pipe.as_raw_fd(),
        events: 0x001,
        revents: 0,
    };
    match unsafe { poll(&mut fd, 1, 0) } {
        0 => "no_data_writer_open",
        1 if fd.revents & 0x020 != 0 => "invalid",
        1 if fd.revents & 0x008 != 0 => "error",
        1 if fd.revents & 0x011 == 0x011 => "writer_closed_data_ready",
        1 if fd.revents & 0x010 != 0 => "writer_closed",
        1 if fd.revents & 0x001 != 0 => "data_ready",
        _ => "unavailable",
    }
}

fn bounded_process_output_inner_with_reader_spawner<F>(
    mut command: Command,
    max_output_bytes: usize,
    timeout: Option<Duration>,
    input: Option<std::fs::File>,
    disable_lazy_git_fetch: bool,
    mut spawn_reader: F,
) -> Result<std::process::Output, GitError>
where
    F: FnMut(BoundedStream, BoundedReaderTask) -> std::io::Result<thread::JoinHandle<()>>,
{
    let started = Instant::now();
    let trace = command.get_envs().any(|(key, value)| {
        key == "COCKPIT_TEST_BOUNDED_PIPE_TRACE" && value.is_some_and(|v| v == "1")
    });
    if trace {
        command.env_remove("COCKPIT_TEST_BOUNDED_PIPE_TRACE");
    }
    if disable_lazy_git_fetch {
        command.env("GIT_NO_LAZY_FETCH", "1");
    }
    command.stdin(input.map_or_else(Stdio::null, Stdio::from));
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = BoundedProcess::spawn(command)?;
    let stdout = child
        .child
        .stdout
        .take()
        .ok_or_else(|| GitError::Command("git stdout pipe was unavailable".into()))?;
    let stderr = child
        .child
        .stderr
        .take()
        .ok_or_else(|| GitError::Command("git stderr pipe was unavailable".into()))?;
    #[cfg(unix)]
    let trace_pipes = if trace {
        (
            diagnostic_pipe_duplicate(&stdout),
            diagnostic_pipe_duplicate(&stderr),
        )
    } else {
        (None, None)
    };
    let (sender, receiver) = mpsc::sync_channel(4);
    let reader_cancelled = Arc::new(AtomicBool::new(false));
    let stdout_eof = Arc::new(std::sync::OnceLock::new());
    let stderr_eof = Arc::new(std::sync::OnceLock::new());
    let stdout_reader_eof = Arc::clone(&stdout_eof);
    let stderr_reader_eof = Arc::clone(&stderr_eof);
    let stdout_sender = sender.clone();
    let stdout_cancelled = Arc::clone(&reader_cancelled);
    let stderr_cancelled = Arc::clone(&reader_cancelled);
    let stdout_reader = match spawn_reader(
        BoundedStream::Stdout,
        Box::new(move || {
            forward_pipe(
                stdout,
                BoundedStream::Stdout,
                stdout_sender,
                stdout_cancelled,
                stdout_reader_eof,
            )
        }),
    ) {
        Ok(reader) => reader,
        Err(error) => {
            return Err(fail_bounded_reader_start(
                &mut child,
                BoundedStream::Stdout,
                error,
                &reader_cancelled,
                receiver,
                Vec::new(),
            ));
        }
    };
    let stderr_reader = match spawn_reader(
        BoundedStream::Stderr,
        Box::new(move || {
            forward_pipe(
                stderr,
                BoundedStream::Stderr,
                sender,
                stderr_cancelled,
                stderr_reader_eof,
            )
        }),
    ) {
        Ok(reader) => reader,
        Err(error) => {
            return Err(fail_bounded_reader_start(
                &mut child,
                BoundedStream::Stderr,
                error,
                &reader_cancelled,
                receiver,
                vec![stdout_reader],
            ));
        }
    };

    let mut stdout_bytes = Vec::new();
    let mut stderr_bytes = Vec::new();
    let mut overflow = false;
    let mut timed_out = false;
    let mut read_error = None;
    let mut observed_status = None;
    let mut observed_exit_code = None;
    let mut root_exit_ms = None;
    let mut stdout_activity = None;
    let mut stderr_activity = None;
    let mut pipes_disconnected = false;
    let mut termination_requested_at = None;
    loop {
        if let Some(deadline) = termination_requested_at
            .map(|requested_at: Instant| requested_at + BOUNDED_PIPE_CLOSE_TIMEOUT)
            .filter(|deadline| Instant::now() >= *deadline)
        {
            if completed_at_pipe_deadline(
                observed_status.is_some(),
                timed_out || overflow || read_error.is_some(),
                || (stdout_eof.get().copied(), stderr_eof.get().copied()),
                deadline,
                &receiver,
            ) {
                break;
            }
            if trace {
                use std::io::Write as _;
                let reason = if overflow {
                    "output_overflow"
                } else if timed_out {
                    "process_deadline"
                } else if read_error.is_some() {
                    "read_or_wait_error"
                } else if observed_status.is_some() {
                    "root_exit"
                } else {
                    "unknown"
                };
                #[cfg(unix)]
                let (stdout_state, stderr_state) = (
                    diagnostic_pipe_state(trace_pipes.0.as_ref()),
                    diagnostic_pipe_state(trace_pipes.1.as_ref()),
                );
                #[cfg(not(unix))]
                let (stdout_state, stderr_state) = ("unavailable", "unavailable");
                let _ = writeln!(
                    std::io::stderr(),
                    "bounded-pipe-trace pid={} reason={reason} elapsed_ms={} root_exit_ms={root_exit_ms:?} root_exit_observed={} root_exit_code={observed_exit_code:?} stdout_last_chunk_ms={stdout_activity:?} stderr_last_chunk_ms={stderr_activity:?} stdout_state={stdout_state} stderr_state={stderr_state} readers_disconnected={pipes_disconnected}",
                    child.child.id(),
                    started.elapsed().as_millis(),
                    observed_status.is_some()
                );
            }
            reader_cancelled.store(true, Ordering::Release);
            drop(receiver);
            #[cfg(any(unix, windows))]
            {
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
            }
            #[cfg(not(any(unix, windows)))]
            {
                drop(stdout_reader);
                drop(stderr_reader);
            }
            if observed_status.is_none() {
                return Err(GitError::Command(format!(
                    "Git direct child reap unconfirmed after {}ms; descendant cleanup could not be confirmed{}",
                    BOUNDED_PIPE_CLOSE_TIMEOUT.as_millis(),
                    read_error
                        .as_ref()
                        .map_or_else(String::new, |error| format!(": {error}"))
                )));
            }
            return Err(GitError::OutputPipeCloseTimeout {
                timeout_ms: BOUNDED_PIPE_CLOSE_TIMEOUT.as_millis() as u64,
            });
        }

        let poll_interval = if timeout.is_some() {
            Duration::from_millis(10)
        } else {
            Duration::from_millis(50)
        };
        let poll_timeout = timeout.map_or(poll_interval, |limit| {
            limit.saturating_sub(started.elapsed()).min(poll_interval)
        });
        match receiver.recv_timeout(poll_timeout) {
            Ok(BoundedReadMessage::Chunk(stream, bytes)) => {
                if trace {
                    let activity = match stream {
                        BoundedStream::Stdout => &mut stdout_activity,
                        BoundedStream::Stderr => &mut stderr_activity,
                    };
                    *activity = Some(started.elapsed().as_millis());
                }
                let target = match stream {
                    BoundedStream::Stdout => &mut stdout_bytes,
                    BoundedStream::Stderr => &mut stderr_bytes,
                };
                if target.len().saturating_add(bytes.len()) > max_output_bytes {
                    if !overflow {
                        overflow = true;
                        request_bounded_termination(&mut child, &mut termination_requested_at);
                    }
                } else if !overflow {
                    target.extend_from_slice(&bytes);
                }
            }
            Ok(BoundedReadMessage::Error(error)) => {
                if read_error.is_none() {
                    read_error = Some(error);
                    request_bounded_termination(&mut child, &mut termination_requested_at);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                pipes_disconnected = true;
            }
        }

        if timeout.is_some_and(|limit| started.elapsed() >= limit)
            && termination_requested_at.is_none()
        {
            timed_out = true;
            request_bounded_termination(&mut child, &mut termination_requested_at);
        }

        if observed_status.is_none() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if trace {
                        observed_exit_code = status.code();
                        root_exit_ms = Some(started.elapsed().as_millis());
                    }
                    observed_status = Some(status);
                    if !pipes_disconnected
                        || timeout.is_some()
                        || termination_requested_at.is_some()
                    {
                        #[cfg(windows)]
                        {
                            child.terminate_descendants_after_parent_exit();
                            termination_requested_at = child.termination_requested_at;
                        }
                        #[cfg(not(windows))]
                        request_bounded_termination(&mut child, &mut termination_requested_at);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    if read_error.is_none() {
                        read_error = Some(format!("failed waiting for git process: {error}"));
                    }
                    request_bounded_termination(&mut child, &mut termination_requested_at);
                }
            }
        }
        if pipes_disconnected && observed_status.is_some() {
            if trace {
                use std::io::Write as _;
                let _ = writeln!(
                    std::io::stderr(),
                    "bounded-pipe-trace pid={} reason=settled elapsed_ms={} root_exit_ms={root_exit_ms:?} root_exit_code={observed_exit_code:?} stdout_last_chunk_ms={stdout_activity:?} stderr_last_chunk_ms={stderr_activity:?} process_timed_out={timed_out} overflow={overflow} read_error={}",
                    child.child.id(),
                    started.elapsed().as_millis(),
                    read_error.is_some(),
                );
            }
            break;
        }
        if pipes_disconnected {
            thread::sleep(Duration::from_millis(10));
        }
    }
    let status = observed_status.ok_or_else(|| {
        GitError::Command(
            "Git direct child exit was not observed; cleanup could not be confirmed".into(),
        )
    })?;
    let stdout_panicked = stdout_reader.join().is_err();
    let stderr_panicked = stderr_reader.join().is_err();
    if overflow {
        return Err(GitError::OutputLimitExceeded {
            limit: max_output_bytes,
        });
    }
    if timed_out {
        return Err(GitError::CommandTimeout {
            timeout_ms: timeout
                .unwrap_or_default()
                .as_millis()
                .min(u64::MAX as u128) as u64,
        });
    }
    if let Some(error) = read_error {
        return Err(GitError::Command(format!(
            "failed reading git output: {error}"
        )));
    }
    if stdout_panicked || stderr_panicked {
        return Err(GitError::Command("git output reader failed".into()));
    }
    if termination_requested_at.is_some_and(|requested_at| {
        !streams_completed_by_deadline(
            stdout_eof.get().copied(),
            stderr_eof.get().copied(),
            requested_at + BOUNDED_PIPE_CLOSE_TIMEOUT,
        )
    }) {
        return Err(GitError::OutputPipeCloseTimeout {
            timeout_ms: BOUNDED_PIPE_CLOSE_TIMEOUT.as_millis() as u64,
        });
    }
    Ok(std::process::Output {
        status,
        stdout: stdout_bytes,
        stderr: stderr_bytes,
    })
}

fn streams_completed_by_deadline(
    stdout_eof: Option<Instant>,
    stderr_eof: Option<Instant>,
    deadline: Instant,
) -> bool {
    terminal_pipe_deadline_rule::both_stream_eofs_by_deadline!(stdout_eof, stderr_eof, deadline)
}

fn completed_at_pipe_deadline(
    root_exit_observed: bool,
    earlier_failure: bool,
    observe_stream_eofs: impl FnOnce() -> (Option<Instant>, Option<Instant>),
    deadline: Instant,
    receiver: &mpsc::Receiver<BoundedReadMessage>,
) -> bool {
    terminal_pipe_deadline_rule::pipe_deadline_allows_completion!(
        root_exit_observed,
        earlier_failure,
        matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Disconnected)),
        {
            let (stdout, stderr) = observe_stream_eofs();
            streams_completed_by_deadline(stdout, stderr, deadline)
        }
    )
}

#[cfg(test)]
mod terminal_pipe_deadline_tests;

fn terminate_bounded_process_group(child: &mut BoundedProcess) {
    child.terminate();
}

fn request_bounded_termination(child: &mut BoundedProcess, requested_at: &mut Option<Instant>) {
    if requested_at.is_none() {
        terminate_bounded_process_group(child);
        *requested_at = child.termination_requested_at;
    }
}

fn fail_bounded_reader_start(
    child: &mut BoundedProcess,
    stream: BoundedStream,
    error: std::io::Error,
    reader_cancelled: &AtomicBool,
    receiver: mpsc::Receiver<BoundedReadMessage>,
    readers: Vec<thread::JoinHandle<()>>,
) -> GitError {
    #[cfg(target_os = "linux")]
    let capacity =
        (error.kind() == std::io::ErrorKind::WouldBlock).then(reader_capacity_diagnostic::capture);
    reader_cancelled.store(true, Ordering::Release);
    drop(receiver);
    child.terminate();

    let wait_error = match child.reap_after_termination() {
        Ok(Some(_)) => None,
        Ok(None) => Some("direct child reap unconfirmed".to_owned()),
        Err(error) => Some(format!("direct child reap unconfirmed: {error}")),
    };
    let mut reader_panicked = false;
    #[cfg(not(any(unix, windows)))]
    let mut reader_cleanup_unconfirmed = false;
    #[cfg(any(unix, windows))]
    let reader_cleanup_unconfirmed = false;
    for reader in readers {
        #[cfg(any(unix, windows))]
        {
            reader_panicked |= reader.join().is_err();
        }
        #[cfg(not(any(unix, windows)))]
        {
            if reader.is_finished() {
                reader_panicked |= reader.join().is_err();
            } else {
                reader_cleanup_unconfirmed = true;
            }
        }
    }
    let mut message = format!(
        "failed to spawn Git {} output reader thread: {error}",
        bounded_stream_name(stream)
    );
    #[cfg(target_os = "linux")]
    if let Some(capacity) = capacity {
        message.push_str(&format!(
            "; reader_capacity_snapshot errno={:?} {capacity}",
            error.raw_os_error()
        ));
    }
    if let Some(wait_error) = wait_error {
        message.push_str(&format!("; failed to reap Git child: {wait_error}"));
    }
    if reader_panicked {
        message.push_str("; an output reader panicked during cleanup");
    }
    if reader_cleanup_unconfirmed {
        message.push_str("; output reader cleanup could not be confirmed");
    }
    GitError::Command(message)
}
#[cfg(all(test, target_os = "linux"))]
mod bounded_reader_spawn_failure_tests {
    use super::{
        BoundedProcess, BoundedReaderTask, BoundedStream, GitError,
        bounded_process_output_inner_with_reader_spawner, kill, spawn_bounded_reader,
    };
    use std::{
        fs, io,
        os::unix::process::CommandExt,
        path::Path,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    const WNOHANG: i32 = 1;
    const ECHILD: i32 = 10;

    unsafe extern "C" {
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }

    fn child_command(pid_path: &Path) -> Command {
        let mut command = super::native_process_fixture::command("marker");
        command
            .env(super::native_process_fixture::PID_FILE, pid_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        command
    }

    fn test_directory() -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "cockpit-git-reader-spawn-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("create isolated test directory");
        path
    }

    fn wait_for_pid(path: &Path, timeout: Duration) -> Option<i32> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(value) = fs::read_to_string(path)
                && let Ok(pid) = value.parse::<i32>()
            {
                return Some(pid);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn assert_child_was_reaped(pid: i32) {
        let mut status = 0;
        let result = unsafe { waitpid(pid, &mut status, WNOHANG) };
        if result == pid || result == 0 {
            let _ = unsafe { kill(-pid, 9) };
            let _ = unsafe { waitpid(pid, &mut status, 0) };
            panic!("bounded Git child {pid} was not reaped by its owner");
        }
        assert_eq!(result, -1, "waitpid should report ECHILD for child {pid}");
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(ECHILD),
            "bounded Git child {pid} must not remain waitable"
        );
    }

    fn assert_reader_spawn_failure_reaps_child(failing_stream: BoundedStream) {
        let directory = test_directory();
        let pid_path = directory.join("child.pid");
        let mut child_started = false;
        let result = bounded_process_output_inner_with_reader_spawner(
            child_command(&pid_path),
            1024,
            Some(Duration::from_secs(5)),
            None,
            true,
            |stream, task: BoundedReaderTask| {
                if stream == failing_stream {
                    child_started = wait_for_pid(&pid_path, Duration::from_secs(5)).is_some();
                    Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "injected reader thread creation failure",
                    ))
                } else {
                    spawn_bounded_reader(stream, task)
                }
            },
        );

        assert!(child_started, "test child must be alive before injection");
        assert!(matches!(
            result,
            Err(GitError::Command(message))
                if message.contains("reader thread")
                    && message.contains("injected reader thread creation failure")
                    && message.contains("reader_capacity_snapshot")
        ));
        let pid = fs::read_to_string(&pid_path)
            .expect("test child wrote its pid")
            .parse::<i32>()
            .expect("test child pid is numeric");
        assert_child_was_reaped(pid);
        fs::remove_dir_all(directory).expect("remove isolated test directory");
    }

    #[test]
    fn stdout_reader_creation_failure_terminates_and_reaps_git_child() {
        assert_reader_spawn_failure_reaps_child(BoundedStream::Stdout);
    }

    #[test]
    fn stderr_reader_creation_failure_joins_stdout_and_reaps_git_child() {
        assert_reader_spawn_failure_reaps_child(BoundedStream::Stderr);
    }

    #[test]
    fn dropping_bounded_process_terminates_and_reaps_child() {
        let directory = test_directory();
        let pid_path = directory.join("child.pid");
        let child = BoundedProcess::spawn(child_command(&pid_path)).expect("spawn bounded child");
        let pid = wait_for_pid(&pid_path, Duration::from_secs(5)).expect("test child started");
        drop(child);
        assert_child_was_reaped(pid);
        fs::remove_dir_all(directory).expect("remove isolated test directory");
    }
}

#[cfg(all(test, unix))]
mod native_process_fixture {
    use std::{
        io::Write,
        process::{Command, Stdio},
        thread,
        time::Duration,
    };

    const MODE: &str = "COCKPIT_GIT_NATIVE_PROCESS_FIXTURE";
    pub(super) const PID_FILE: &str = "COCKPIT_GIT_NATIVE_PROCESS_PID_FILE";
    const TEST: &str = "bounded_process::native_process_fixture::child_entry";

    pub(super) fn command(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().expect("test executable"));
        command
            .args(["--exact", TEST, "--nocapture", "--quiet"])
            .env(MODE, mode)
            .stdin(Stdio::null());
        command
    }

    #[test]
    fn child_entry() {
        match std::env::var(MODE).as_deref() {
            Ok("pipe-parent") => {
                let marker = std::env::var_os(PID_FILE).expect("fixture PID file");
                std::fs::write(marker, std::process::id().to_string()).expect("write fixture PID");
                let _holder = command("hold")
                    .stdout(Stdio::null())
                    .spawn()
                    .expect("spawn pipe-holding descendant");
                let mut output = std::io::stdout().lock();
                output.write_all(b"bounded output\n").expect("write output");
                output.flush().expect("flush output");
                std::process::exit(0);
            }
            Ok("marker") => {
                let marker = std::env::var_os(PID_FILE).expect("fixture PID file");
                std::fs::write(marker, std::process::id().to_string()).expect("write fixture PID");
                thread::sleep(Duration::from_secs(30));
            }
            Ok("hold") => thread::sleep(Duration::from_secs(30)),
            Ok("deadline") => thread::sleep(Duration::from_secs(5)),
            Ok(mode) => panic!("unknown native process fixture: {mode}"),
            Err(_) => {}
        }
    }
}

#[cfg(all(test, unix))]
mod bounded_deadline_tests {
    use super::{GitError, bounded_process_output_with_timeout};
    use std::{
        os::unix::process::CommandExt,
        time::{Duration, Instant},
    };

    #[test]
    fn command_deadline_kills_and_reaps_its_process_group() {
        let mut command = super::native_process_fixture::command("deadline");
        command.process_group(0);
        let started = Instant::now();
        let error = bounded_process_output_with_timeout(command, 1024, Duration::from_millis(50))
            .expect_err("sleep must exceed the small deadline");
        assert!(matches!(error, GitError::CommandTimeout { timeout_ms: 50 }));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
