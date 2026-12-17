pub struct WindowsProcessTree(windows_sys::Win32::Foundation::HANDLE);

impl WindowsProcessTree {
    pub(crate) fn attach(child: &std::process::Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        let assigned = configured != 0
            && unsafe { AssignProcessToJobObject(job, child.as_raw_handle().cast()) } != 0;
        if assigned {
            Some(Self(job))
        } else {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job);
            }
            None
        }
    }
}

impl Drop for WindowsProcessTree {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

fn spawn_suspended_windows_process(
    command: &mut std::process::Command,
) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
    command.creation_flags(CREATE_SUSPENDED).spawn()
}

pub fn spawn_owned_windows_command(
    command: &mut std::process::Command,
) -> std::io::Result<(std::process::Child, WindowsProcessTree)> {
    let mut child = spawn_suspended_windows_process(command)?;
    let tree = WindowsProcessTree::attach(&child);
    match tree {
        Some(tree) if resume_suspended_process(&child) => Ok((child, tree)),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            Err(std::io::Error::other(
                "could not start an owned Windows command",
            ))
        }
    }
}

pub(crate) fn resume_suspended_process(child: &std::process::Child) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut found = false;
    let mut next = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
    while next {
        if entry.th32OwnerProcessID == child.id() {
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                let previous_suspend_count = unsafe { ResumeThread(thread) };
                unsafe { CloseHandle(thread) };
                if previous_suspend_count == 1 {
                    found = true;
                    break;
                }
                if previous_suspend_count != 0 && previous_suspend_count != u32::MAX {
                    break;
                }
            }
        }
        next = unsafe { Thread32Next(snapshot, &raw mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    found
}

use std::io::{self, Read};
use std::num::NonZeroUsize;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

fn remaining_until(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "owned Windows deadline expired"))
}

struct DeadlineChild {
    process: Child,
    job: Option<WindowsProcessTree>,
    reaped: bool,
}

impl DeadlineChild {
    fn spawn(command: &mut Command, deadline: Instant) -> io::Result<Self> {
        remaining_until(deadline)?;
        let mut owned = Self {
            process: spawn_suspended_windows_process(command)?,
            job: None,
            reaped: false,
        };
        owned.job = WindowsProcessTree::attach(&owned.process);
        if owned.job.is_none() {
            return Err(io::Error::other("failed to attach owned Windows child"));
        }
        remaining_until(deadline)?;
        if !resume_suspended_process(&owned.process) {
            return Err(io::Error::other("failed to resume owned Windows child"));
        }
        Ok(owned)
    }

    fn wait(mut self, deadline: Instant) -> io::Result<ExitStatus> {
        loop {
            let remaining = remaining_until(deadline)?;
            if let Some(status) = self.process.try_wait()? {
                self.reaped = true;
                drop(self.job.take());
                remaining_until(deadline)?;
                return Ok(status);
            }
            std::thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    }
}

impl Drop for DeadlineChild {
    fn drop(&mut self) {
        drop(self.job.take());
        if !self.reaped {
            let _ = self.process.kill();
            let _ = self.process.try_wait();
        }
    }
}

pub fn wait_windows_command_until(
    command: &mut Command,
    deadline: Instant,
) -> io::Result<ExitStatus> {
    DeadlineChild::spawn(command.stdin(Stdio::null()), deadline)?.wait(deadline)
}

fn bounded_drain(
    pipe: impl Read + Send + 'static,
    max_bytes: NonZeroUsize,
) -> io::Result<Receiver<io::Result<Vec<u8>>>> {
    let (send, receive) = sync_channel(1);
    std::thread::Builder::new().spawn(move || {
        let read = || {
            let limit = u64::try_from(max_bytes.get()).map_err(io::Error::other)?;
            let mut bytes = Vec::new();
            pipe.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
            if bytes.len() > max_bytes.get() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "owned Windows output exceeded its per-stream limit",
                ));
            }
            Ok(bytes)
        };
        let _ = send.send(read());
    })?;
    Ok(receive)
}

fn complete_capture(
    receiver: Receiver<io::Result<Vec<u8>>>,
    deadline: Instant,
) -> io::Result<Vec<u8>> {
    let remaining = remaining_until(deadline)?;
    let bytes = receiver
        .recv_timeout(remaining)
        .map_err(|error| match error {
            RecvTimeoutError::Timeout => io::Error::new(
                io::ErrorKind::TimedOut,
                "owned Windows stream did not close before the cutoff",
            ),
            RecvTimeoutError::Disconnected => io::Error::new(
                io::ErrorKind::BrokenPipe,
                "owned Windows stream reader stopped",
            ),
        })??;
    remaining_until(deadline)?;
    Ok(bytes)
}

pub fn output_windows_command_until(
    command: &mut Command,
    deadline: Instant,
    max_bytes_per_stream: NonZeroUsize,
) -> io::Result<Output> {
    output_windows_command_until_with_limits(
        command,
        deadline,
        max_bytes_per_stream,
        max_bytes_per_stream,
    )
}

pub fn output_windows_command_until_with_limits(
    command: &mut Command,
    deadline: Instant,
    stdout_limit: NonZeroUsize,
    stderr_limit: NonZeroUsize,
) -> io::Result<Output> {
    let mut child = DeadlineChild::spawn(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
        deadline,
    )?;
    let stdout = bounded_drain(
        child
            .process
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing owned Windows stdout"))?,
        stdout_limit,
    )?;
    let stderr = bounded_drain(
        child
            .process
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("missing owned Windows stderr"))?,
        stderr_limit,
    )?;
    let status = child.wait(deadline)?;
    Ok(Output {
        status,
        stdout: complete_capture(stdout, deadline)?,
        stderr: complete_capture(stderr, deadline)?,
    })
}
