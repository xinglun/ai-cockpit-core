use std::{
    env, fs,
    io::{self, Write},
    os::unix::process::CommandExt,
    process::{self, Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn setsid() -> i32;
    fn getppid() -> i32;
    fn getsid(pid: i32) -> i32;
    fn getpgid(pid: i32) -> i32;
}

fn spawn_sleep(detached: bool) -> io::Result<Child> {
    let mut command = Command::new(env::current_exe()?);
    command.arg("sleep");
    if detached {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        unsafe {
            command.pre_exec(|| {
                if setsid() < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    command.spawn()
}

fn emit(stdout: &[u8], stderr: &[u8]) -> io::Result<()> {
    let mut output = io::stdout().lock();
    output.write_all(stdout)?;
    output.flush()?;
    let mut errors = io::stderr().lock();
    errors.write_all(stderr)?;
    errors.flush()
}

fn run(mode: &str) -> io::Result<i32> {
    match mode {
        "sleep" => thread::sleep(Duration::from_secs(30)),
        "check-detached-topology" => {
            let mut child = spawn_sleep(true)?;
            let pid = child.id() as i32;
            let detached = unsafe { getsid(pid) == pid && getpgid(pid) == pid && getsid(0) != pid };
            let terminated = child.kill();
            let reaped = child.wait();
            terminated?;
            reaped?;
            if !detached {
                return Err(io::Error::other(
                    "fixture child did not enter its own session and process group",
                ));
            }
        }
        "paired-detached-timeout" => {
            let mut child = spawn_sleep(true)?;
            let identity = format!(
                "{} {} {}\n",
                unsafe { getppid() },
                process::id(),
                child.id()
            );
            emit(identity.as_bytes(), b"")?;
            return Ok(child.wait()?.code().unwrap_or(1));
        }
        "paired-surviving-marker" => {
            let release = env::var_os("PAIRED_RELEASE")
                .ok_or_else(|| io::Error::other("missing paired fixture marker"))?;
            let deadline = Instant::now() + Duration::from_secs(6);
            while !fs::exists(&release)? {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "paired fixture marker",
                    ));
                }
                thread::sleep(Duration::from_millis(10));
            }
            let identity = format!("{} {}\n", unsafe { getppid() }, process::id());
            emit(identity.as_bytes(), b"")?;
        }
        "normal-output" => emit(b"normal local output", b"")?,
        "late-warning" => {
            let mut bytes = vec![b' '; 65_540];
            bytes.extend_from_slice(b"\nwarning: late synthetic diagnostic\n");
            emit(&bytes, b"stderr marker\n")?;
        }
        "large-error" => {
            emit(&vec![b' '; 100_000], b"clean stderr fixture\n")?;
            return Ok(7);
        }
        "overflow" => emit(&vec![b' '; 10_000], b"drained\n")?,
        "before-timeout" => {
            emit(b"before timeout\n", b"")?;
            return Ok(spawn_sleep(false)?.wait()?.code().unwrap_or(1));
        }
        "detached-stdout-exit"
        | "detached-stdout-wait"
        | "detached-marker-exit"
        | "detached-marker-wait" => {
            let mut child = spawn_sleep(true)?;
            let pid = format!("{}\n", child.id());
            if matches!(mode, "detached-stdout-exit" | "detached-stdout-wait") {
                emit(pid.as_bytes(), b"")?;
            } else {
                let marker = env::var_os("MARKER")
                    .ok_or_else(|| io::Error::other("missing fixture PID marker"))?;
                let marker = std::path::PathBuf::from(marker);
                let temporary = marker.with_extension(format!("pid.{}.tmp", process::id()));
                fs::write(&temporary, pid)?;
                fs::rename(temporary, marker)?;
            }
            if matches!(mode, "detached-stdout-wait" | "detached-marker-wait") {
                return Ok(child.wait()?.code().unwrap_or(1));
            }
        }
        _ => return Err(io::Error::other("unknown native supervisor fixture action")),
    }
    Ok(0)
}

fn main() {
    let mode = env::args().nth(1).unwrap_or_default();
    match run(&mode) {
        Ok(code) => process::exit(code),
        Err(error) => {
            eprintln!("native supervisor fixture: {error}");
            process::exit(1);
        }
    }
}
