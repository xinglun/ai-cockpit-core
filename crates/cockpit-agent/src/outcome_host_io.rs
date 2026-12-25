use super::outcome_host_io_rule::{
    outcome_capture_increment, outcome_host_io_step, outcome_pipe_completion_after_read,
};
use std::io::{self, Read, Seek, Write};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(2);
const CLEANUP_GRACE: Duration = Duration::from_millis(250);

enum OutcomeHostIoStep {
    Expired,
    Complete(ExitStatus),
    Continue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PipeCompletion {
    Reading,
    Eof,
}

#[derive(Clone, Copy)]
enum CaptureLimitPolicy {
    Reject,
    Truncate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundedProbeFailureKind {
    Deadline,
    OutputLimit,
    Io,
}

impl BoundedProbeFailureKind {
    fn code(self) -> &'static str {
        match self {
            Self::Deadline => "deadline",
            Self::OutputLimit => "output_limit",
            Self::Io => "io",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectProbeChild {
    NotSpawned,
    Reaped,
    Unknown,
}

impl DirectProbeChild {
    fn code(self) -> &'static str {
        match self {
            Self::NotSpawned => "not_spawned",
            Self::Reaped => "reaped",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug)]
pub struct BoundedProbeError {
    pub kind: BoundedProbeFailureKind,
    pub direct_child: DirectProbeChild,
    message: String,
}

impl std::fmt::Display for BoundedProbeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}: direct_child={}; {}",
            self.kind.code(),
            self.direct_child.code(),
            self.message
        )
    }
}

impl std::error::Error for BoundedProbeError {}

pub fn run_bounded_probe(
    command: Command,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    run_bounded_process(command, Stdio::null(), timeout, stdout_limit, stderr_limit)
}

pub fn run_bounded_probe_until(
    command: Command,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    run_bounded_process_until(
        command,
        Stdio::null(),
        ProbeBudget::Absolute(deadline),
        stdout_limit,
        stderr_limit,
    )
}

pub fn run_bounded_prepared_input(
    command: Command,
    input: std::fs::File,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    run_bounded_process(
        command,
        Stdio::from(input),
        timeout,
        stdout_limit,
        stderr_limit,
    )
}

pub fn run_bounded_prepared_input_until(
    command: Command,
    input: std::fs::File,
    deadline: Instant,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    run_bounded_process_until(
        command,
        Stdio::from(input),
        ProbeBudget::Absolute(deadline),
        stdout_limit,
        stderr_limit,
    )
}

fn run_bounded_process(
    command: Command,
    input: Stdio,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    run_bounded_process_until(
        command,
        input,
        ProbeBudget::Relative(timeout),
        stdout_limit,
        stderr_limit,
    )
}

enum ProbeBudget {
    Relative(Duration),
    Absolute(Instant),
}

fn run_bounded_process_until(
    mut command: Command,
    input: Stdio,
    budget: ProbeBudget,
    stdout_limit: usize,
    stderr_limit: usize,
) -> Result<Output, BoundedProbeError> {
    use BoundedProbeFailureKind::{Deadline, Io};
    let not_spawned = |kind, message| BoundedProbeError {
        kind,
        direct_child: DirectProbeChild::NotSpawned,
        message,
    };
    let start = Instant::now();
    let (deadline, timeout) = match budget {
        ProbeBudget::Relative(timeout) => (start.checked_add(timeout), timeout),
        ProbeBudget::Absolute(deadline) => {
            (Some(deadline), deadline.saturating_duration_since(start))
        }
    };
    let deadline = deadline
        .filter(|deadline| *deadline > start)
        .ok_or_else(|| {
            not_spawned(
                Deadline,
                "no representable probe execution time remains".into(),
            )
        })?;
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| not_spawned(Io, format!("spawn probe: {error}")))?;
    drop(command);
    capture(
        &mut child,
        deadline,
        timeout,
        stdout_limit,
        stderr_limit,
        true,
    )
    .map_err(|error| {
        let (direct_child, message) = match reap_direct_child(&mut child) {
            Ok(()) => (DirectProbeChild::Reaped, error.message),
            Err(cleanup) => (
                DirectProbeChild::Unknown,
                format!(
                    "{}; direct probe cleanup not confirmed: {cleanup}",
                    error.message
                ),
            ),
        };
        BoundedProbeError {
            kind: error.kind,
            direct_child,
            message,
        }
    })
}

struct CaptureFailure {
    kind: BoundedProbeFailureKind,
    message: String,
}

impl CaptureFailure {
    fn io(message: String) -> Self {
        Self {
            kind: BoundedProbeFailureKind::Io,
            message,
        }
    }
}

pub(super) fn exchange(
    mut command: Command,
    request: &[u8],
    timeout: Duration,
    receipt_limit: usize,
    diagnostic_limit: usize,
) -> Result<Output, String> {
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or("host adapter deadline cannot be represented")?;
    let mut input = tempfile::tempfile()
        .map_err(|error| format!("prepare host adapter input file: {error}"))?;
    input
        .write_all(request)
        .and_then(|()| input.rewind())
        .map_err(|error| format!("prepare host adapter request: {error}"))?;
    if Instant::now() >= deadline {
        return Err(deadline_error(timeout));
    }
    let mut child = command
        .stdin(Stdio::from(input))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("spawn host adapter: {error}"))?;
    drop(command);

    capture(
        &mut child,
        deadline,
        timeout,
        receipt_limit,
        diagnostic_limit,
        false,
    )
    .map_err(|error| match reap_direct_child(&mut child) {
        Ok(()) => error.message,
        Err(cleanup) => format!(
            "{}; direct host process cleanup not confirmed: {cleanup}",
            error.message
        ),
    })
}

fn deadline_error(timeout: Duration) -> String {
    format!("host adapter timed out after {} ms", timeout.as_millis())
}

fn capture(
    child: &mut Child,
    deadline: Instant,
    timeout: Duration,
    receipt_limit: usize,
    diagnostic_limit: usize,
    strict_diagnostics: bool,
) -> Result<Output, CaptureFailure> {
    let subject = if strict_diagnostics {
        "probe"
    } else {
        "host adapter"
    };
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| CaptureFailure::io(format!("{subject} stdout is missing")))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| CaptureFailure::io(format!("{subject} stderr is missing")))?;
    prepare_pipe(&stdout)
        .map_err(|error| CaptureFailure::io(format!("prepare {subject} stdout: {error}")))?;
    prepare_pipe(&stderr)
        .map_err(|error| CaptureFailure::io(format!("prepare {subject} stderr: {error}")))?;

    let mut receipt = Capture::new(receipt_limit);
    let mut diagnostic = Capture::new(diagnostic_limit);
    let mut status: Option<ExitStatus> = None;
    let mut chunk = [0_u8; 8192];
    loop {
        match outcome_host_io_step!(
            Instant::now(),
            deadline,
            status,
            receipt.completion,
            diagnostic.completion
        ) {
            OutcomeHostIoStep::Expired => {
                return Err(CaptureFailure {
                    kind: BoundedProbeFailureKind::Deadline,
                    message: format!("{subject} timed out after {} ms", timeout.as_millis()),
                });
            }
            OutcomeHostIoStep::Complete(status) => {
                return Ok(Output {
                    status,
                    stdout: receipt.bytes,
                    stderr: diagnostic.bytes,
                });
            }
            OutcomeHostIoStep::Continue => {}
        }

        let received = receipt
            .read(&mut stdout, &mut chunk, CaptureLimitPolicy::Reject)
            .map_err(|error| {
                error.failure(
                    subject,
                    if strict_diagnostics {
                        "stdout"
                    } else {
                        "receipt"
                    },
                )
            })?;
        let diagnosed = diagnostic
            .read(
                &mut stderr,
                &mut chunk,
                if strict_diagnostics {
                    CaptureLimitPolicy::Reject
                } else {
                    CaptureLimitPolicy::Truncate
                },
            )
            .map_err(|error| {
                error.failure(
                    subject,
                    if strict_diagnostics {
                        "stderr"
                    } else {
                        "diagnostics"
                    },
                )
            })?;
        if status.is_none() {
            status = child
                .try_wait()
                .map_err(|error| CaptureFailure::io(format!("observe {subject} exit: {error}")))?;
        }
        if !received && !diagnosed {
            pause_until(deadline);
        }
    }
}

fn pause_until(deadline: Instant) {
    let sleep = POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now()));
    if !sleep.is_zero() {
        std::thread::sleep(sleep);
    }
}

fn reap_direct_child(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    if let Err(error) = child.kill()
        && child.try_wait()?.is_none()
    {
        return Err(error);
    }
    let deadline = Instant::now() + CLEANUP_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no child exit observation",
            ));
        }
        pause_until(deadline);
    }
}

enum PipeReadError {
    Limit(usize),
    Io(io::Error),
}

impl PipeReadError {
    fn failure(self, subject: &str, stream: &str) -> CaptureFailure {
        match self {
            Self::Limit(limit) => CaptureFailure {
                kind: BoundedProbeFailureKind::OutputLimit,
                message: format!("capture {subject} {stream}: {stream} exceeds {limit} bytes"),
            },
            Self::Io(error) => CaptureFailure::io(format!("capture {subject} {stream}: {error}")),
        }
    }
}

struct Capture {
    bytes: Vec<u8>,
    limit: usize,
    completion: PipeCompletion,
}

impl Capture {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            completion: PipeCompletion::Reading,
        }
    }

    fn read(
        &mut self,
        pipe: &mut impl HostPipe,
        chunk: &mut [u8],
        policy: CaptureLimitPolicy,
    ) -> Result<bool, PipeReadError> {
        if self.completion == PipeCompletion::Eof {
            return Ok(false);
        }
        match read_pipe(pipe, chunk) {
            Ok(count) => {
                self.completion = outcome_pipe_completion_after_read!(self.completion, Some(count));
                if count != 0 {
                    let accepted =
                        outcome_capture_increment!(self.bytes.len(), self.limit, count, policy)
                            .ok_or(PipeReadError::Limit(self.limit))?;
                    self.bytes.extend_from_slice(&chunk[..accepted]);
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(false);
            }
            Err(error) => return Err(PipeReadError::Io(error)),
        }
        Ok(true)
    }
}

#[cfg(unix)]
trait HostPipe: Read + std::os::fd::AsFd {}

#[cfg(unix)]
impl<T: Read + std::os::fd::AsFd> HostPipe for T {}

#[cfg(unix)]
fn prepare_pipe(pipe: &impl HostPipe) -> io::Result<()> {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    let flags = fcntl_getfl(pipe)?;
    fcntl_setfl(pipe, flags | OFlags::NONBLOCK)?;
    Ok(())
}

#[cfg(unix)]
fn read_pipe(pipe: &mut impl HostPipe, chunk: &mut [u8]) -> io::Result<usize> {
    pipe.read(chunk)
}

#[cfg(windows)]
trait HostPipe: Read + std::os::windows::io::AsRawHandle {}

#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle> HostPipe for T {}

#[cfg(windows)]
fn prepare_pipe(_pipe: &impl HostPipe) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn read_pipe(pipe: &mut impl HostPipe, chunk: &mut [u8]) -> io::Result<usize> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED},
        System::Pipes::PeekNamedPipe,
    };

    let mut available = 0;
    let observed = unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &raw mut available,
            null_mut(),
        )
    };
    if observed == 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error().map(|value| value as u32) {
            Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED) => Ok(0),
            _ => Err(error),
        };
    }
    if available == 0 {
        return Err(io::Error::from(io::ErrorKind::WouldBlock));
    }
    let length = chunk.len().min(available as usize);
    pipe.read(&mut chunk[..length])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_capture_route_preserves_terminal_status_and_strict_deadline_priority() {
        #[cfg(unix)]
        let exits = {
            use std::os::unix::process::ExitStatusExt;
            [
                ExitStatus::from_raw(0),
                ExitStatus::from_raw(7 << 8),
                ExitStatus::from_raw(15),
            ]
        };
        #[cfg(windows)]
        let exits = {
            use std::os::windows::process::ExitStatusExt;
            [
                ExitStatus::from_raw(0),
                ExitStatus::from_raw(7),
                ExitStatus::from_raw(15),
            ]
        };
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        for status in exits {
            assert!(
                matches!(outcome_host_io_step!(now, deadline, Some(status), PipeCompletion::Eof, PipeCompletion::Eof), OutcomeHostIoStep::Complete(found) if found == status)
            );
            assert!(matches!(
                outcome_host_io_step!(
                    deadline,
                    deadline,
                    Some(status),
                    PipeCompletion::Eof,
                    PipeCompletion::Eof
                ),
                OutcomeHostIoStep::Expired
            ));
            assert!(matches!(
                outcome_host_io_step!(
                    now,
                    deadline,
                    Some(status),
                    PipeCompletion::Reading,
                    PipeCompletion::Eof
                ),
                OutcomeHostIoStep::Continue
            ));
            assert!(matches!(
                outcome_host_io_step!(
                    now,
                    deadline,
                    Some(status),
                    PipeCompletion::Eof,
                    PipeCompletion::Reading
                ),
                OutcomeHostIoStep::Continue
            ));
        }
        assert!(matches!(
            outcome_host_io_step!(
                now,
                deadline,
                None::<ExitStatus>,
                PipeCompletion::Eof,
                PipeCompletion::Eof
            ),
            OutcomeHostIoStep::Continue
        ));
        assert_eq!(
            outcome_pipe_completion_after_read!(PipeCompletion::Reading, Some(1usize)),
            PipeCompletion::Reading
        );
        assert_eq!(
            outcome_pipe_completion_after_read!(PipeCompletion::Reading, Some(0usize)),
            PipeCompletion::Eof
        );
        assert_eq!(
            outcome_pipe_completion_after_read!(PipeCompletion::Reading, None::<usize>),
            PipeCompletion::Reading
        );
        assert_eq!(
            outcome_pipe_completion_after_read!(PipeCompletion::Eof, None::<usize>),
            PipeCompletion::Eof
        );
    }

    #[test]
    fn capture_budget_never_overflows_and_truncation_does_not_confirm_eof() {
        for limit in 0..8usize {
            for captured in 0..=limit {
                for count in 0..16usize {
                    let remaining = limit - captured;
                    assert_eq!(
                        outcome_capture_increment!(
                            captured,
                            limit,
                            count,
                            CaptureLimitPolicy::Reject
                        ),
                        (count <= remaining).then_some(count)
                    );
                    assert_eq!(
                        outcome_capture_increment!(
                            captured,
                            limit,
                            count,
                            CaptureLimitPolicy::Truncate
                        ),
                        Some(count.min(remaining))
                    );
                }
            }
        }
        assert_eq!(
            outcome_capture_increment!(usize::MAX, 0usize, 1usize, CaptureLimitPolicy::Reject),
            None
        );
        assert_eq!(
            outcome_capture_increment!(
                usize::MAX,
                usize::MAX,
                usize::MAX,
                CaptureLimitPolicy::Truncate
            ),
            Some(0)
        );
        assert_eq!(
            outcome_pipe_completion_after_read!(PipeCompletion::Reading, Some(usize::MAX)),
            PipeCompletion::Reading
        );
    }
}
