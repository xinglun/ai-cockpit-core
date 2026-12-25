use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("verification process fixture: {error}");
            ExitCode::from(64)
        }
    }
}

fn run(args: &[String]) -> io::Result<u8> {
    let exit_code = match args {
        [action, code] if action == "exit" => code.parse().map_err(io::Error::other)?,
        [action, path] if action == "is-file" => u8::from(!Path::new(path).is_file()),
        [action, seconds] if action == "sleep" => {
            thread::sleep(Duration::from_secs(
                seconds.parse().map_err(io::Error::other)?,
            ));
            0
        }
        [action, seconds] if action == "announce-and-sleep" => {
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "ready before timeout")?;
            stdout.flush()?;
            drop(stdout);
            thread::sleep(Duration::from_secs(
                seconds.parse().map_err(io::Error::other)?,
            ));
            0
        }
        [action, key, expected] if action == "env-equals" => {
            u8::from(std::env::var(key).ok().as_deref() != Some(expected.as_str()))
        }
        [action, path] if action == "touch" => {
            OpenOptions::new().append(true).create(true).open(path)?;
            0
        }
        [action, path] if action == "write-started" => {
            fs::write(path, b"started")?;
            0
        }
        [action] if action == "print-env" => {
            let mut entries = std::env::vars_os().collect::<Vec<_>>();
            entries.sort();
            let mut stdout = io::stdout().lock();
            for (key, value) in entries {
                writeln!(
                    stdout,
                    "{}={}",
                    key.to_string_lossy(),
                    value.to_string_lossy()
                )?;
            }
            0
        }
        [action, path] if action == "read-file" => {
            let mut stdout = io::stdout().lock();
            io::copy(&mut File::open(path)?, &mut stdout)?;
            stdout.flush()?;
            0
        }
        [action, time] if action == "sleep-ms" => {
            thread::sleep(Duration::from_millis(
                time.parse().map_err(io::Error::other)?,
            ));
            0
        }
        [action, text] if action == "print-line" => {
            println!("{text}");
            0
        }
        [action, count] if action == "write-output" => {
            let count: usize = count.parse().map_err(io::Error::other)?;
            let mut stdout = io::stdout().lock();
            stdout.write_all(&vec![b'x'; count])?;
            stdout.flush()?;
            0
        }
        [action, millis, path, contents] if action == "write-marker-after" => {
            thread::sleep(Duration::from_millis(
                millis.parse().map_err(io::Error::other)?,
            ));
            fs::write(path, contents)?;
            0
        }
        [action, mine, other] if action == "peer-barrier" => {
            fs::write(mine, b"ready")?;
            u8::from(!wait_until(Duration::from_secs(2), || {
                Path::new(other).is_file()
            }))
        }
        #[cfg(unix)]
        [action] if action == "sigint-self" => {
            use rustix::process::{Signal, getpid, kill_process};
            kill_process(getpid(), Signal::INT)?;
            return Err(io::Error::other("fixture continued after SIGINT"));
        }
        #[cfg(unix)]
        [action, seconds, ready]
            if matches!(action.as_str(), "spawn-sleep" | "spawn-detached-sleep") =>
        {
            let child_mode = if action == "spawn-sleep" {
                "sleep-ready"
            } else {
                "detached-sleep-ready"
            };
            spawn_ready(child_mode, seconds, ready)?;
            0
        }
        #[cfg(unix)]
        [action, seconds, ready] if action == "wait-for-sleep" => {
            use std::os::unix::process::ExitStatusExt;
            let status = Command::new(std::env::current_exe()?)
                .args(["sleep-ready", seconds, ready])
                .spawn()?
                .wait()?;
            status
                .code()
                .or_else(|| status.signal().map(|signal| 128 + signal))
                .and_then(|code| u8::try_from(code).ok())
                .ok_or_else(|| io::Error::other("unrepresentable fixture child status"))?
        }
        #[cfg(unix)]
        [action, seconds, ready]
            if matches!(action.as_str(), "sleep-ready" | "detached-sleep-ready") =>
        {
            if action == "detached-sleep-ready" {
                rustix::process::setsid()?;
            }
            fs::write(ready, b"ready")?;
            thread::sleep(Duration::from_secs(
                seconds.parse().map_err(io::Error::other)?,
            ));
            0
        }
        #[cfg(target_os = "linux")]
        [action, state, owner] if action == "interrupt-composition-owner" => {
            interrupt_composition_owner(
                Path::new(state),
                owner.parse().map_err(io::Error::other)?,
            )?;
            0
        }
        #[cfg(target_os = "linux")]
        [action, marker] if action == "hold-composition-input" => {
            hold_composition_input(Path::new(marker))?;
            0
        }
        [action] if action == "diagnostic" => {
            println!("stdout diagnostic");
            eprintln!("stderr diagnostic");
            7
        }
        [action, ready, output] if action == "spawn-delayed-writer" => {
            spawn_delayed_writer(ready, output)?;
            0
        }
        [action, ready, output] if action == "delayed-writer" => {
            fs::write(ready, b"ready")?;
            thread::sleep(Duration::from_secs(2));
            fs::write(output, b"escaped")?;
            0
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown fixture action or arguments",
            ));
        }
    };
    Ok(exit_code)
}

#[allow(
    clippy::zombie_processes,
    reason = "This fixture deliberately exits while its supervised descendant is still running"
)]
fn spawn_delayed_writer(ready: &str, output: &str) -> io::Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .args(["delayed-writer", ready, output])
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if fs::read(ready).ok().as_deref() == Some(b"ready") {
            return Ok(());
        }
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!(
                "fixture descendant exited before ready: {status}"
            )));
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fixture descendant did not start",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until(timeout: Duration, ready: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while !ready() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

#[cfg(unix)]
#[allow(
    clippy::zombie_processes,
    reason = "A ready descendant must outlive the fixture leader to test real supervisor cleanup"
)]
fn spawn_ready(mode: &str, seconds: &str, ready: &str) -> io::Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .args([mode, seconds, ready])
        .spawn()?;
    if wait_until(Duration::from_secs(2), || {
        fs::read(ready).ok().as_deref() == Some(b"ready")
    }) {
        return Ok(());
    }
    let _ = child.kill();
    child.wait()?;
    Err(io::Error::other("fixture descendant never reported ready"))
}

#[cfg(target_os = "linux")]
#[allow(
    clippy::zombie_processes,
    reason = "The interrupted owner test reconciles and reaps the verified fixture descendant"
)]
fn interrupt_composition_owner(state: &Path, expected_owner: i32) -> io::Result<()> {
    use rustix::process::{Signal, getppid, kill_process};
    use std::process::Stdio;

    let has_active_group = || {
        fs::read_dir(state)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|entry| {
                let path = entry.path();
                path.extension()
                    .is_some_and(|extension| extension == "json")
                    && fs::read(path)
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                        .is_some_and(|attempt| attempt["activeProcessGroupId"].as_u64().is_some())
            })
    };
    if !wait_until(Duration::from_secs(5), has_active_group) {
        return Err(io::Error::other(
            "composition owner never persisted an active group",
        ));
    }
    let marker = state.join("escaped.pid");
    let mut child = Command::new(std::env::current_exe()?)
        .arg("hold-composition-input")
        .arg(&marker)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if !wait_until(Duration::from_secs(2), || {
        fs::read_to_string(&marker)
            .ok()
            .is_some_and(|pid| pid == child.id().to_string())
    }) {
        let _ = child.kill();
        child.wait()?;
        return Err(io::Error::other(
            "detached composition fixture never reported its PID",
        ));
    }
    let owner = getppid()
        .filter(|pid| expected_owner > 1 && pid.as_raw_pid() == expected_owner)
        .ok_or_else(|| io::Error::other("unexpected fixture owner PID"))?;
    kill_process(owner, Signal::INT)?;
    thread::sleep(Duration::from_secs(30));
    Err(io::Error::other(
        "interrupted owner did not stop its direct child",
    ))
}

#[cfg(target_os = "linux")]
fn hold_composition_input(marker: &Path) -> io::Result<()> {
    let held = File::open("README.md").and_then(|held| {
        rustix::process::setsid()?;
        std::env::set_current_dir("/")?;
        Ok(held)
    });
    fs::write(
        marker.with_extension("pid.error"),
        held.as_ref()
            .err()
            .map_or_else(|| "none".into(), ToString::to_string),
    )?;
    fs::write(marker, std::process::id().to_string())?;
    thread::sleep(Duration::from_secs(60));
    drop(held);
    Ok(())
}
