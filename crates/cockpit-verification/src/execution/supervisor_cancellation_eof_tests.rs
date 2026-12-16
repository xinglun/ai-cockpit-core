use super::*;
use std::os::unix::process::CommandExt;

const CHILD: &str = "COCKPIT_CANCEL_EOF_ORDER_TEST_CHILD";
const WATCHDOG: Duration = Duration::from_secs(3);

#[test]
#[ignore = "private cancellation fixture subprocess"]
fn supervisor_cancel_eof_child() {
    let Some(mode) = std::env::var_os(CHILD) else {
        return;
    };
    let mut byte = [0];
    assert_eq!(std::io::stdin().read(&mut byte).unwrap(), 0);
    write_supervisor_start_message(Some(std::process::id()), None).unwrap();
    if mode == "terminal" {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: Some(libc::SIGKILL),
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: 1,
            timeout_seconds: 1,
            deadline_ms: 1,
            cleanup_uncertain: None,
            task_output_capture: None,
        };
        let response = VerificationSupervisorMessage::Outcome {
            outcome: Box::new(outcome.into()),
        };
        let mut stderr = std::io::stderr().lock();
        write_supervisor_outcome_message(&serde_json::to_vec(&response).unwrap(), &mut stderr)
            .unwrap();
    }
}

fn observe_after_making_terminal_available(child: &mut Child) -> std::io::Result<bool> {
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if observe_owned_supervisor_exit(child)? {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(std::io::Error::other("fixture did not exit"))
}

#[test]
fn supervisor_rechecks_terminal_and_natural_eof_after_observing_child_exit() {
    for (mode, expected_natural) in [("terminal", true), ("missing", false)] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "supervisor_owner::supervisor_cancellation_eof_tests::supervisor_cancel_eof_child",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        #[cfg(target_os = "macos")]
        mac_register_spawned_child(&child);
        let process_id = child.id();
        let (messages, mut reader) =
            supervisor_message_transport(child.stderr.take().unwrap()).unwrap();
        let mut forced = false;
        let status = wait_supervisor_cleanup_with_operations(
            &mut child,
            process_id,
            WATCHDOG,
            &mut forced,
            Some(&messages),
            observe_after_making_terminal_available,
            Child::try_wait,
        );
        join_startup_reader(&mut reader);
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(messages.completed_naturally(), expected_natural, "{mode}");
        assert_eq!(forced, !expected_natural, "{mode}");
        if expected_natural {
            assert!(status.is_some_and(|observed| observed.success()), "{mode}");
        }
    }
}
