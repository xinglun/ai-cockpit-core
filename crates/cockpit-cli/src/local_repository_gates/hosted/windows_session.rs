use anyhow::{Context, Result, ensure};
use cockpit_verification::{WindowsProcessTree, spawn_owned_windows_command};
use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

pub(super) enum Stop {
    Interrupted,
    TimedOut,
}

pub(super) struct OwnerInterruption;

pub(super) fn enter() -> Result<OwnerInterruption> {
    super::super::install_interrupt_handler()
        .context("install hosted gate interruption handler")?;
    Ok(OwnerInterruption)
}

pub(super) fn interrupted() -> bool {
    super::super::INTERRUPTED.load(Ordering::SeqCst)
}

struct OwnedGate {
    child: Child,
    job: Option<WindowsProcessTree>,
    reaped: bool,
}

impl OwnedGate {
    fn terminate_and_wait(&mut self) -> io::Result<ExitStatus> {
        drop(self.job.take());
        let _ = self.child.kill();
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status)
    }
}

impl Drop for OwnedGate {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.terminate_and_wait();
        }
    }
}

pub(super) fn capture(
    command: &mut Command,
    timeout: Option<Duration>,
) -> Result<(Output, Option<Stop>)> {
    ensure!(!interrupted(), "hosted gate interrupted before launch");
    let (child, job) =
        spawn_owned_windows_command(command.stdout(Stdio::piped()).stderr(Stdio::piped()))
            .context("start owned hosted gate")?;
    let started = Instant::now();
    let mut owned = OwnedGate {
        child,
        job: Some(job),
        reaped: false,
    };
    let stdout = drain(
        owned
            .child
            .stdout
            .take()
            .context("hosted gate stdout pipe is missing")?,
    )?;
    let stderr = drain(
        owned
            .child
            .stderr
            .take()
            .context("hosted gate stderr pipe is missing")?,
    )?;
    let mut captured_stdout = None;
    let mut captured_stderr = None;
    let mut stop = None;
    let mut status = None;
    loop {
        if stop.is_none() {
            stop = if interrupted() {
                Some(Stop::Interrupted)
            } else if timeout.is_some_and(|limit| started.elapsed() >= limit) {
                Some(Stop::TimedOut)
            } else {
                None
            };
            if stop.is_some() && status.is_none() {
                status = Some(
                    owned
                        .terminate_and_wait()
                        .context("reap stopped hosted gate")?,
                );
            }
        }
        if status.is_none()
            && let Some(completed) = owned.child.try_wait().context("reap hosted gate")?
        {
            owned.reaped = true;
            drop(owned.job.take());
            status = Some(completed);
        }
        collect(&stdout, &mut captured_stdout).context("capture hosted gate stdout")?;
        collect(&stderr, &mut captured_stderr).context("capture hosted gate stderr")?;
        if let (Some(status), Some(stdout), Some(stderr)) =
            (status, &mut captured_stdout, &mut captured_stderr)
        {
            return Ok((
                Output {
                    status,
                    stdout: std::mem::take(stdout),
                    stderr: std::mem::take(stderr),
                },
                stop,
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> io::Result<Receiver<io::Result<Vec<u8>>>> {
    let (send, receive) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let _ = send.send(pipe.read_to_end(&mut bytes).map(|_| bytes));
    })?;
    Ok(receive)
}

fn collect(
    receiver: &Receiver<io::Result<Vec<u8>>>,
    output: &mut Option<Vec<u8>>,
) -> io::Result<()> {
    if output.is_none() {
        match receiver.try_recv() {
            Ok(bytes) => *output = Some(bytes?),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
    Ok(())
}
