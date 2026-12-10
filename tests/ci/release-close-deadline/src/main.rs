#[cfg(not(unix))]
compile_error!("the release close deadline runner requires POSIX process groups");

use nix::{
    errno::Errno,
    spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawn},
    sys::{
        resource::{Resource, setrlimit},
        signal::{SigSet, SigmaskHow, Signal, kill, killpg, raise},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::{Pid, getpgrp, getpid, setpgid},
};
use std::{
    env,
    ffi::{CString, OsStr, OsString},
    os::unix::{ffi::OsStrExt, process::CommandExt},
    process::{Command, ExitCode},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const MAX_SECONDS: u64 = 900;
const OWNED_EXEC: &str = "--owned-release-close-exec";

const SIGNALS: [Signal; 6] = [
    Signal::SIGINT,
    Signal::SIGTERM,
    Signal::SIGHUP,
    Signal::SIGQUIT,
    Signal::SIGALRM,
    Signal::SIGCHLD,
];

enum Completion {
    Code(u8),
    Signal(Signal),
}

struct Failure {
    status: u8,
    diagnostic: String,
}

fn internal(context: &str, error: impl std::fmt::Display) -> Failure {
    Failure {
        status: 125,
        diagnostic: format!("{context}: {error}"),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let completed = match arguments.as_slice() {
        [mode, program, tail @ ..] if mode == OWNED_EXEC => Err(exec_owned(program, tail)),
        _ => run(arguments),
    };
    match completed {
        Err(failure) => {
            eprintln!("release close deadline: {}", failure.diagnostic);
            ExitCode::from(failure.status)
        }
        Ok(Completion::Code(code)) => ExitCode::from(code),
        Ok(Completion::Signal(signal)) => {
            let mut unblocked = SigSet::empty();
            unblocked.add(signal);
            if setrlimit(Resource::RLIMIT_CORE, 0, 0).is_ok() && unblocked.thread_unblock().is_ok()
            {
                let _ = raise(signal);
            }
            ExitCode::from(128 + signal as u8)
        }
    }
}

fn exec_owned(program: &OsStr, tail: &[OsString]) -> Failure {
    let error = Command::new(program).args(tail).exec();
    Failure {
        status: if error.kind() == std::io::ErrorKind::NotFound {
            127
        } else {
            126
        },
        diagnostic: format!("failed to run command {program:?}: {error}"),
    }
}

fn run(arguments: Vec<OsString>) -> Result<Completion, Failure> {
    let [duration, separator, program, tail @ ..] = arguments.as_slice() else {
        return Err(usage());
    };
    let seconds = duration
        .to_str()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|seconds| (1..=MAX_SECONDS).contains(seconds))
        .ok_or_else(usage)?;
    if separator != "--" {
        return Err(usage());
    }
    let mut monitor_set = SigSet::empty();
    for signal in SIGNALS {
        monitor_set.add(signal);
    }
    let original_mask = monitor_set
        .thread_swap_mask(SigmaskHow::SIG_BLOCK)
        .map_err(|error| internal("block deadline and cancellation signals", error))?;
    let group = getpid();
    if getpgrp() != group {
        setpgid(group, group)
            .map_err(|error| internal("establish owned deadline process group", error))?;
    }
    let events = cancellation_events(monitor_set)?;
    let mut child_mask = original_mask;
    child_mask.remove(Signal::SIGCHLD);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let child = spawn(program, tail, &child_mask, &monitor_set)?;
    observe(child, group, deadline, &events)
}

fn usage() -> Failure {
    internal(
        "invalid invocation",
        "expected <1..=900 seconds> -- command [args...]",
    )
}

fn cancellation_events(set: SigSet) -> Result<mpsc::Receiver<nix::Result<Signal>>, Failure> {
    let (send, receive) = mpsc::channel();
    thread::Builder::new()
        .name("release-close-deadline-signals".into())
        .spawn(move || {
            loop {
                let event = set.wait();
                let failed = event.is_err();
                if send.send(event).is_err() || failed {
                    break;
                }
            }
        })
        .map_err(|error| internal("start cancellation observer", error))?;
    Ok(receive)
}

fn spawn(
    program: &OsStr,
    tail: &[OsString],
    original_mask: &SigSet,
    child_default_signals: &SigSet,
) -> Result<Pid, Failure> {
    let mut attributes = PosixSpawnAttr::init()
        .map_err(|error| internal("initialize command process attributes", error))?;
    attributes
        .set_flags(PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK | PosixSpawnFlags::POSIX_SPAWN_SETSIGDEF)
        .and_then(|()| attributes.set_sigmask(original_mask))
        .and_then(|()| attributes.set_sigdefault(child_default_signals))
        .map_err(|error| internal("prepare command group and signal state", error))?;
    let file_actions = PosixSpawnFileActions::init()
        .map_err(|error| internal("initialize inherited streams", error))?;
    let runner = env::current_exe()
        .map_err(|error| internal("locate the current deadline runner", error))?;
    let argv = [runner.as_os_str(), OsStr::new(OWNED_EXEC), program]
        .into_iter()
        .chain(tail.iter().map(OsString::as_os_str))
        .map(|arg| CString::new(arg.as_bytes()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| internal("encode command arguments", error))?;
    let environment = env::vars_os()
        .map(|(mut key, value)| {
            key.push("=");
            key.push(value);
            CString::new(key.into_encoded_bytes())
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| internal("encode inherited Cargo environment", error))?;
    posix_spawn(
        runner.as_path(),
        &file_actions,
        &attributes,
        &argv,
        &environment,
    )
    .map_err(|error| internal("start the locally owned command process", error))
}

fn observe(
    child: Pid,
    group: Pid,
    deadline: Instant,
    events: &mpsc::Receiver<nix::Result<Signal>>,
) -> Result<Completion, Failure> {
    const RECHECK: Duration = Duration::from_millis(10);
    let mut timed_out = false;
    let mut forwarded = SigSet::empty();
    loop {
        match waitpid(child, Some(WaitPidFlag::WNOHANG)) {
            Ok(status @ (WaitStatus::Exited(_, _) | WaitStatus::Signaled(_, _, _))) => {
                return Ok(completion(status, timed_out));
            }
            Ok(WaitStatus::StillAlive) => {}
            Err(Errno::EINTR) => continue,
            Ok(status) => {
                return Err(internal(
                    "unexpected command wait status",
                    format_args!("{status:?}"),
                ));
            }
            Err(error) => return Err(internal("wait for command", error)),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !timed_out && remaining.is_zero() {
            timed_out = true;
            forwarded.add(Signal::SIGTERM);
            forward(child, group, Signal::SIGTERM)?;
            continue;
        }
        let recheck = if timed_out {
            RECHECK
        } else {
            RECHECK.min(remaining)
        };
        match events.recv_timeout(recheck) {
            Ok(Ok(Signal::SIGCHLD)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Ok(Ok(Signal::SIGALRM)) => {
                timed_out = true;
                forwarded.add(Signal::SIGTERM);
                forward(child, group, Signal::SIGTERM)?;
            }
            Ok(Ok(signal)) => {
                if !forwarded.contains(signal) {
                    forwarded.add(signal);
                    forward(child, group, signal)?;
                }
            }
            Ok(Err(error)) => {
                stop_after_observer_error(child, group);
                return Err(internal("read command cancellation signals", error));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                stop_after_observer_error(child, group);
                return Err(internal(
                    "read command cancellation signals",
                    "observer disconnected",
                ));
            }
        }
    }
}

fn forward(child: Pid, group: Pid, signal: Signal) -> Result<(), Failure> {
    for signal in [signal, Signal::SIGCONT] {
        match kill(child, signal) {
            Ok(()) | Err(Errno::ESRCH) => {}
            Err(error) => return Err(internal("signal the owned command", error)),
        }
        match killpg(group, signal) {
            Ok(()) | Err(Errno::ESRCH) => {}
            Err(error) => return Err(internal("signal the owned command group", error)),
        }
    }
    Ok(())
}

fn stop_after_observer_error(child: Pid, group: Pid) {
    let _ = forward(child, group, Signal::SIGTERM);
    let _ = waitpid(child, None);
}

fn completion(status: WaitStatus, timed_out: bool) -> Completion {
    match status {
        WaitStatus::Signaled(_, Signal::SIGKILL, _) if timed_out => Completion::Code(137),
        WaitStatus::Exited(_, _) | WaitStatus::Signaled(_, _, _) if timed_out => {
            Completion::Code(124)
        }
        WaitStatus::Exited(_, code) => Completion::Code(code as u8),
        WaitStatus::Signaled(_, signal, dumped_core) => {
            if dumped_core {
                eprintln!("release close deadline: the monitored command dumped core");
            }
            Completion::Signal(signal)
        }
        _ => Completion::Code(125),
    }
}
