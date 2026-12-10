use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) const SIGINT_ARGS: [&str; 4] = [
    "--exact",
    "macos_native_test_process::fixture_sigint",
    "--ignored",
    "--nocapture",
];
pub(super) const PROCESS_ARGS: [&str; 4] = [
    "--exact",
    "macos_native_test_process::fixture_process",
    "--ignored",
    "--nocapture",
];
pub(super) const MODE: &str = "COCKPIT_MAC_NATIVE_TEST_MODE";
pub(super) const MARKER: &str = "COCKPIT_MAC_NATIVE_TEST_MARKER";
pub(super) const DIRECTORY: &str = "COCKPIT_MAC_NATIVE_TEST_DIRECTORY";

#[test]
#[ignore = "Runs as an isolated fixture child and intentionally receives SIGINT"]
fn fixture_sigint() {
    if !std::env::args().skip(1).eq(SIGINT_ARGS) {
        return;
    }
    use rustix::process::{Signal, getpid, kill_process};
    kill_process(getpid(), Signal::INT).expect("signal the exact fixture process");
    panic!("fixture continued after SIGINT");
}

#[test]
#[ignore = "Runs as an isolated fixture child, not as a parent test"]
fn fixture_process() {
    if !std::env::args().skip(1).eq(PROCESS_ARGS) {
        return;
    }
    let mode = std::env::var(MODE).expect("fixture action");
    run(&mode).expect("execute the native fixture action");
}

fn path(key: &str) -> io::Result<std::path::PathBuf> {
    std::env::var_os(key)
        .map(Into::into)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, key))
}

fn run(mode: &str) -> io::Result<()> {
    match mode {
        "same-group-leader" => {
            let marker = path(MARKER)?;
            let child = start_child("same-group-member", &marker, None)?;
            observe_child_marker(child, &marker)?;
            thread::sleep(Duration::from_secs(30));
        }
        "same-group-member" => {
            let marker = path(MARKER)?;
            fs::write(&marker, rustix::process::getpgrp().as_raw_pid().to_string())?;
            thread::sleep(Duration::from_secs(4));
            fs::write(marker.with_extension("survived"), b"survived")?;
        }
        "new-session-leader" => {
            let fixture = tempfile::tempdir()?;
            let marker = fixture.path().join("session");
            let child = start_child("new-session-member", &marker, None)?;
            observe_child_marker(child, &marker)?;
        }
        "new-session-member" => {
            let session = rustix::process::setsid()?;
            fs::write(path(MARKER)?, session.as_raw_pid().to_string())?;
            thread::sleep(Duration::from_secs(1));
        }
        "double-child-leader" => {
            let marker = path(MARKER)?;
            let directory = path(DIRECTORY)?;
            let mut child = start_child("double-child-intermediate", &marker, Some(&directory))?;
            if !child.wait()?.success() {
                return Err(io::Error::other("intermediate session process failed"));
            }
            wait_for_marker(&marker)?;
        }
        "double-child-intermediate" => {
            rustix::process::setsid()?;
            let marker = path(MARKER)?;
            let directory = path(DIRECTORY)?;
            let child = start_child("double-child-member", &marker, Some(&directory))?;
            observe_child_marker(child, &marker)?;
        }
        "double-child-member" => {
            let marker = path(MARKER)?;
            std::env::set_current_dir(path(DIRECTORY)?)?;
            fs::write(
                marker,
                std::env::current_dir()?.to_string_lossy().as_bytes(),
            )?;
            thread::sleep(Duration::from_secs(2));
        }
        "saturate-output" => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&vec![b'x'; 2_000_000])?;
            stdout.flush()?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown native test action",
            ));
        }
    }
    Ok(())
}

fn start_child(mode: &str, marker: &Path, directory: Option<&Path>) -> io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(PROCESS_ARGS)
        .env(MODE, mode)
        .env(MARKER, marker)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(directory) = directory {
        command.env(DIRECTORY, directory);
    }
    command.spawn()
}

fn wait_for_marker(marker: &Path) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(1);
    while !fs::metadata(marker).is_ok_and(|metadata| metadata.len() > 0) {
        if Instant::now() >= deadline {
            return Err(io::Error::other(
                "fixture descendant never reported its marker",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[allow(
    clippy::zombie_processes,
    reason = "The Mac supervisor tests intentionally leave a finite descendant observable"
)]
fn observe_child_marker(mut child: Child, marker: &Path) -> io::Result<()> {
    if let Err(error) = wait_for_marker(marker) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(())
}
