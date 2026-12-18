#[cfg(unix)]
use anyhow::Context;
use anyhow::{Result, ensure};
use std::fmt;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

#[cfg(unix)]
#[path = "phase_completion_rule.rs"]
mod phase_completion_rule;
#[cfg(unix)]
use phase_completion_rule::{phase_has_complete_evidence, phase_has_open_pipe};

#[derive(Clone, Copy)]
pub(super) struct Deadline(Instant);

impl Deadline {
    pub(super) fn after(duration: Duration) -> Self {
        Self(Instant::now() + duration)
    }

    pub(super) fn limit(self, duration: Duration) -> Self {
        Self(self.0.min(Instant::now() + duration))
    }

    pub(super) fn reached(self) -> bool {
        Instant::now() >= self.0
    }

    #[cfg(unix)]
    fn remaining(self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }
}

#[derive(Debug)]
pub(super) struct ChildFailure {
    pub(super) operation: String,
    pub(super) reason: &'static str,
    pub(super) direct_reaped: Option<bool>,
}

impl fmt::Display for ChildFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.operation, self.reason)
    }
}

impl std::error::Error for ChildFailure {}

#[cfg(test)]
pub(super) fn check_output(command: &mut Command, operation: &str) -> Result<Output> {
    check_output_until(
        command,
        operation,
        Deadline::after(Duration::from_secs(600)),
    )
}

pub(super) fn check_output_until(
    command: &mut Command,
    operation: &str,
    deadline: Deadline,
) -> Result<Output> {
    let output = capture(command, operation, deadline)?;
    ensure!(
        output.status.success(),
        "{operation}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[cfg(not(unix))]
pub(super) fn capture(_: &mut Command, operation: &str, _: Deadline) -> Result<Output> {
    Err(ChildFailure {
        operation: operation.into(),
        reason: "bounded_child_unsupported",
        direct_reaped: None,
    }
    .into())
}

#[cfg(unix)]
pub(super) fn capture(
    command: &mut Command,
    operation: &str,
    deadline: Deadline,
) -> Result<Output> {
    capture_projected(command, operation, deadline, |_, _, _| {})
}

#[cfg(unix)]
pub(super) fn capture_projected(
    command: &mut Command,
    operation: &str,
    deadline: Deadline,
    mut project: impl FnMut(&[u8], bool, bool),
) -> Result<Output> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    if deadline.reached() {
        return Err(ChildFailure {
            operation: operation.into(),
            reason: "phase_deadline",
            direct_reaped: None,
        }
        .into());
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .with_context(|| format!("start {operation}"))?;
    let mut stdout = child.stdout.take().expect("configured stdout pipe");
    let mut stderr = child.stderr.take().expect("configured stderr pipe");
    let failure = |child: &mut std::process::Child, reason| ChildFailure {
        operation: operation.into(),
        reason,
        direct_reaped: Some(terminate_and_reap(child)),
    };
    if rustix::io::ioctl_fionbio(&stdout, true).is_err()
        || rustix::io::ioctl_fionbio(&stderr, true).is_err()
    {
        return Err(failure(&mut child, "phase_pipe_setup").into());
    }
    let mut out = Stream::default();
    let mut err = Stream::default();
    loop {
        if deadline.reached() {
            return Err(failure(&mut child, "phase_deadline").into());
        }
        if let Err(reason) = out.poll(&mut stdout).and_then(|()| err.poll(&mut stderr)) {
            return Err(failure(&mut child, reason).into());
        }
        project(&out.bytes, out.closed, err.closed);
        if out.closed && err.closed {
            if deadline.reached() {
                return Err(failure(&mut child, "phase_deadline").into());
            }
            let status = match child.try_wait() {
                Ok(status) => status,
                Err(_) => {
                    return Err(ChildFailure {
                        operation: operation.into(),
                        reason: "phase_child_status",
                        direct_reaped: None,
                    }
                    .into());
                }
            };
            if complete_observation(
                out.closed,
                err.closed,
                !deadline.reached(),
                status.is_some(),
            ) {
                return Ok(Output {
                    status: status.expect("terminal status checked"),
                    stdout: out.bytes,
                    stderr: err.bytes,
                });
            }
            if status.is_some() {
                return Err(ChildFailure {
                    operation: operation.into(),
                    reason: "phase_deadline",
                    direct_reaped: Some(true),
                }
                .into());
            }
        }
        if phase_has_open_pipe!(out.closed, err.closed) {
            if wait_for_output(&stdout, &stderr, out.closed, err.closed, deadline).is_err() {
                return Err(failure(&mut child, "phase_pipe_wait").into());
            }
        } else {
            std::thread::sleep(deadline.remaining().min(Duration::from_millis(5)));
        }
    }
}

#[cfg(unix)]
fn wait_for_output(
    stdout: &std::process::ChildStdout,
    stderr: &std::process::ChildStderr,
    stdout_closed: bool,
    stderr_closed: bool,
    deadline: Deadline,
) -> rustix::io::Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let remaining = deadline.remaining().min(Duration::from_secs(1));
    let timeout = Timespec::try_from(remaining).expect("at most one second");
    let out = PollFd::new(stdout, PollFlags::IN);
    let err = PollFd::new(stderr, PollFlags::IN);
    let result = match (stdout_closed, stderr_closed) {
        (false, false) => poll(&mut [out, err], Some(&timeout)),
        (false, true) => poll(&mut [out], Some(&timeout)),
        (true, false) => poll(&mut [err], Some(&timeout)),
        (true, true) => return Ok(()),
    };
    match result {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
pub(super) fn complete_observation(
    stdout_closed: bool,
    stderr_closed: bool,
    within_deadline: bool,
    terminal: bool,
) -> bool {
    phase_has_complete_evidence!(stdout_closed, stderr_closed, within_deadline, terminal)
}

#[cfg(unix)]
pub(super) fn terminate_and_reap(child: &mut std::process::Child) -> bool {
    use rustix::process::{Pid, Signal, kill_process_group};

    if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(group, Signal::KILL);
    }
    let _ = child.kill();
    let cleanup = Deadline::after(Duration::from_millis(300));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) if !cleanup.reached() => std::thread::sleep(Duration::from_millis(5)),
            _ => return false,
        }
    }
}

#[cfg(unix)]
#[derive(Default)]
struct Stream {
    bytes: Vec<u8>,
    closed: bool,
}

#[cfg(unix)]
impl Stream {
    fn poll(&mut self, pipe: &mut impl std::io::Read) -> std::result::Result<(), &'static str> {
        const LIMIT: usize = 8 * 1024 * 1024;
        if self.closed {
            return Ok(());
        }
        let mut chunk = [0u8; 8192];
        for _ in 0..8 {
            match pipe.read(&mut chunk) {
                Ok(0) => {
                    self.closed = true;
                    break;
                }
                Ok(size) if self.bytes.len() + size <= LIMIT => {
                    self.bytes.extend_from_slice(&chunk[..size]);
                }
                Ok(_) => return Err("phase_output_limit"),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err("phase_output_read"),
            }
        }
        Ok(())
    }
}
