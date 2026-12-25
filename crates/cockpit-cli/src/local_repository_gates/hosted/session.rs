use anyhow::{Context, Result};
use cockpit_verification::composition::{
    OwnerInterruptionGuard, initialize_composition_supervisor_backend,
    reap_composition_supervisor_descendants,
};
use rustix::io::ioctl_fionbio;
use rustix::process::{Pid, Signal, getpgrp, getpid, getsid, kill_process_group, setsid};
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

static HOSTED_CAPTURE_OWNER: Mutex<()> = Mutex::new(());

fn acquire_capture_owner() -> Result<MutexGuard<'static, ()>> {
    HOSTED_CAPTURE_OWNER.try_lock().map_err(|_| {
        anyhow::anyhow!("hosted capture requires a dedicated process owner; concurrent capture cannot share descendant cleanup")
    })
}

const STOP_CAPTURE_GRACE: Duration = Duration::from_secs(1);

pub(super) enum Stop {
    Interrupted,
    TimedOut,
}

struct OwnedGate {
    child: Child,
    group: Pid,
    reaped: bool,
}

impl OwnedGate {
    fn terminate(&self) -> io::Result<()> {
        match kill_process_group(self.group, Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for OwnedGate {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.terminate();
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = reap_composition_supervisor_descendants();
        }
    }
}

pub(super) fn enter() -> Result<OwnerInterruptionGuard> {
    let interruption =
        OwnerInterruptionGuard::install().context("install hosted gate interruption handler")?;
    if getsid(None)? != getpid() && getpgrp() != getpid() {
        setsid().context("create hosted gate session")?;
    }
    initialize_composition_supervisor_backend()
        .map_err(anyhow::Error::msg)
        .context("establish ownership of hosted gate descendants")?;
    Ok(interruption)
}

pub(super) fn capture(
    command: &mut Command,
    timeout: Option<Duration>,
) -> Result<(Output, Option<Stop>)> {
    capture_until(command, timeout, None)
}

pub(super) fn capture_until(
    command: &mut Command,
    timeout: Option<Duration>,
    deadline: Option<Instant>,
) -> Result<(Output, Option<Stop>)> {
    capture_owned(command, timeout, deadline, None, &mut |_| {})
        .map(|(output, stop, _)| (output, stop))
}

pub(super) fn capture_diagnostic(
    command: &mut Command,
    timeout: Option<Duration>,
    deadline: Instant,
) -> Result<(Output, Option<Stop>, bool)> {
    capture_owned(
        command,
        timeout,
        Some(deadline),
        Some(8 * 1024 * 1024),
        &mut |_| {},
    )
}

pub(super) fn capture_diagnostic_observed(
    command: &mut Command,
    deadline: Instant,
    observe: &mut dyn FnMut(&'static str),
) -> Result<(Output, Option<Stop>, bool)> {
    capture_owned(
        command,
        None,
        Some(deadline),
        Some(8 * 1024 * 1024),
        observe,
    )
}
fn capture_owned(
    command: &mut Command,
    timeout: Option<Duration>,
    deadline: Option<Instant>,
    stream_limit: Option<usize>,
    observe: &mut dyn FnMut(&'static str),
) -> Result<(Output, Option<Stop>, bool)> {
    let _capture_owner = acquire_capture_owner()?;
    anyhow::ensure!(
        OwnerInterruptionGuard::received_signal().is_none(),
        "hosted gate interrupted before launch"
    );
    anyhow::ensure!(
        deadline.is_none_or(|deadline| Instant::now() < deadline),
        "hosted phase deadline expired before launch"
    );
    let mut child = command
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("start hosted gate")?;
    let started = Instant::now();
    let mut next_sample = started + Duration::from_secs(30);
    let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) else {
        let _ = child.kill();
        let _ = child.wait();
        anyhow::bail!("hosted gate PID is invalid");
    };
    let mut owned = OwnedGate {
        child,
        group,
        reaped: false,
    };
    let mut stdout = Capture::new(
        owned
            .child
            .stdout
            .take()
            .context("hosted gate stdout pipe is missing")?,
    )?;
    let mut stderr = Capture::new(
        owned
            .child
            .stderr
            .take()
            .context("hosted gate stderr pipe is missing")?,
    )?;
    let mut status = None;
    let mut stop = None;
    observe("launched");
    loop {
        if stop.is_none() {
            let reason = OwnerInterruptionGuard::received_signal()
                .map(|_| Stop::Interrupted)
                .or_else(|| {
                    (deadline.is_some_and(|deadline| Instant::now() >= deadline)
                        || timeout.is_some_and(|limit| started.elapsed() >= limit))
                    .then_some(Stop::TimedOut)
                });
            if let Some(reason) = reason {
                if status.is_none() {
                    owned
                        .terminate()
                        .context("terminate hosted gate process group")?;
                    status = Some(owned.child.wait().context("reap stopped hosted gate")?);
                    owned.reaped = true;
                    reap_descendants()?;
                }
                stop = Some((reason, Instant::now()));
                observe("cutoff");
            }
        }
        if status.is_none()
            && let Some(completed) = owned.child.try_wait().context("reap hosted gate")?
        {
            owned.reaped = true;
            reap_descendants()?;
            status = Some(completed);
        }
        stdout
            .collect_until(stream_limit)
            .context("capture hosted gate stdout")?;
        stderr
            .collect_until(stream_limit)
            .context("capture hosted gate stderr")?;
        let draining_expired = stop
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() >= STOP_CAPTURE_GRACE);
        if let Some(status) = status
            && ((stdout.eof && stderr.eof) || draining_expired)
        {
            if draining_expired && !(stdout.eof && stderr.eof) {
                stderr.bytes.extend_from_slice(
                    b"\nhosted gate output did not close after cleanup; captured output is partial\n",
                );
            }
            return Ok((
                Output {
                    status,
                    stdout: stdout.bytes,
                    stderr: stderr.bytes,
                },
                stop.map(|(reason, _)| reason).or_else(|| {
                    deadline
                        .filter(|deadline| Instant::now() >= *deadline)
                        .map(|_| Stop::TimedOut)
                }),
                stdout.overflow || stderr.overflow,
            ));
        }
        if stop.is_none() && Instant::now() >= next_sample {
            observe("periodic");
            next_sample = Instant::now() + Duration::from_secs(30);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn reap_descendants() -> Result<()> {
    reap_composition_supervisor_descendants()
        .map_err(anyhow::Error::msg)
        .context("reap owned hosted gate descendants")
}

struct Capture<R> {
    pipe: R,
    bytes: Vec<u8>,
    eof: bool,
    overflow: bool,
}

impl<R: Read + AsFd> Capture<R> {
    fn new(pipe: R) -> io::Result<Self> {
        ioctl_fionbio(&pipe, true)?;
        Ok(Self {
            pipe,
            bytes: Vec::new(),
            eof: false,
            overflow: false,
        })
    }

    #[cfg(test)]
    fn collect(&mut self) -> io::Result<()> {
        self.collect_until(None)
    }

    fn collect_until(&mut self, limit: Option<usize>) -> io::Result<()> {
        if self.eof {
            return Ok(());
        }
        let mut chunk = [0; 8192];
        for _ in 0..16 {
            match self.pipe.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    break;
                }
                Ok(size) => {
                    let accepted = limit.map_or(size, |limit| {
                        size.min(limit.saturating_sub(self.bytes.len()))
                    });
                    self.overflow |= accepted != size;
                    self.bytes.extend_from_slice(&chunk[..accepted]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn enter_test_owner(module: &str, case: &str) -> Option<OwnerInterruptionGuard> {
    const ISOLATED: &str = "COCKPIT_TEST_HOSTED_OWNER_CASE";
    let (_, module) = module.split_once("::").expect("test module name");
    let exact = format!("{module}::{case}");
    if std::env::var_os(ISOLATED).as_deref() == Some(std::ffi::OsStr::new(&exact)) {
        return Some(enter().expect("establish isolated process ownership"));
    }
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", &exact, "--test-threads=1", "--nocapture"])
        .env(ISOLATED, &exact)
        .output()
        .expect("run isolated process ownership test");
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{exact}: {output:?}"
    );
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    fn check_admitted_capture_deadline() {
        let mut short = Command::new("/usr/bin/true");
        let (output, stop) = capture_until(
            &mut short,
            Some(Duration::from_secs(5)),
            Some(Instant::now() + Duration::from_secs(2)),
        )
        .expect("short registered process");
        assert!(output.status.success() && stop.is_none());

        let mut slow = Command::new("/bin/sleep");
        slow.arg("10");
        let started = Instant::now();
        let (output, stop) = capture_until(
            &mut slow,
            Some(Duration::from_secs(8)),
            Some(started + Duration::from_millis(200)),
        )
        .expect("stop and reap slow registered process");
        assert!(matches!(stop, Some(Stop::TimedOut)));
        assert!(!output.status.success());
        assert!(started.elapsed() < Duration::from_secs(4));

        let mut absent = Command::new("/not-a-real-registered-command");
        let error = capture_until(&mut absent, None, Some(Instant::now()))
            .err()
            .expect("expired before attempting spawn");
        assert!(error.to_string().contains("deadline expired before launch"));
    }

    #[test]
    fn hosted_capture_reads_progress_without_waiting_for_eof() {
        let (mut writer, reader) = UnixStream::pair().expect("create stream pair");
        let mut output = Capture::new(reader).expect("make capture nonblocking");
        output.collect().expect("empty stream must not block");
        assert!(!output.eof);
        writer
            .write_all(b"before timeout")
            .expect("emit diagnostic");
        output.collect().expect("capture without closing writer");
        assert_eq!(output.bytes, b"before timeout");
        assert!(!output.eof);
        drop(writer);
        output.collect().expect("capture end of stream");
        assert!(output.eof);
    }

    #[test]
    fn overlapping_capture_is_refused_before_any_child_launch() {
        let owner = acquire_capture_owner().expect("acquire test capture owner");
        let mut command = Command::new("invalid-unlaunchable-hosted-gate-fixture");
        let error = capture(&mut command, None)
            .err()
            .expect("refuse overlapping capture");
        assert!(
            error
                .to_string()
                .contains("concurrent capture cannot share descendant cleanup")
        );
        drop(owner);
        let error = capture(&mut command, None)
            .err()
            .expect("now attempt the invalid program");
        assert!(error.to_string().contains("start hosted gate"));
    }

    #[test]
    fn hosted_capture_times_out_and_reaps_running_gate() {
        let Some(_owner) = enter_test_owner(
            module_path!(),
            "hosted_capture_times_out_and_reaps_running_gate",
        ) else {
            return;
        };
        check_admitted_capture_deadline();
        let mut command = Command::new("/bin/sleep");
        command.arg("10");
        let (result, stop) = capture(&mut command, Some(Duration::from_millis(100)))
            .expect("stop and collect hosted gate");
        assert!(matches!(stop, Some(Stop::TimedOut)));
        assert!(!result.status.success());
    }
}
