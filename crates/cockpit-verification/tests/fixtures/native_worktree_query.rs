use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> io::Result<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    match args
        .next()
        .and_then(|mode| mode.into_string().ok())
        .as_deref()
    {
        Some("dual-exact") => write_both(32 * 1024),
        Some("dual-oversize") => write_both(40 * 1024),
        #[cfg(target_os = "linux")]
        Some("pipe-leader") => start_pipe_holder(args),
        _ => Err(io::Error::other("unknown native query fixture")),
    }
}

fn write_both(size: usize) -> io::Result<ExitCode> {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    stdout.write_all(&vec![b'x'; size])?;
    stdout.flush()?;
    stderr.write_all(&vec![b'y'; size])?;
    stderr.flush()?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(target_os = "linux")]
fn start_pipe_holder(mut args: impl Iterator<Item = std::ffi::OsString>) -> io::Result<ExitCode> {
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    unsafe extern "C" {
        fn dup2(old: std::ffi::c_int, new: std::ffi::c_int) -> std::ffi::c_int;
    }

    let harness = args
        .next()
        .ok_or_else(|| io::Error::other("missing test harness"))?;
    let root = PathBuf::from(
        args.next()
            .ok_or_else(|| io::Error::other("missing fixture root"))?,
    );
    if unsafe { dup2(1, 3) } != 3 || unsafe { dup2(2, 4) } != 4 {
        return Err(io::Error::last_os_error());
    }
    let mut holder = Command::new(harness)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let wait_for_ready = || {
        std::fs::write(root.join("holder.pid"), format!("{}\n", holder.id()))?;
        let deadline = Instant::now() + Duration::from_millis(350);
        while !root.join("ready.json").is_file() {
            if Instant::now() >= deadline {
                return Err(io::Error::other("fixture holder never became ready"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    };
    if let Err(error) = wait_for_ready() {
        let _ = holder.kill();
        let _ = holder.wait();
        return Err(error);
    }
    Ok(ExitCode::from(1))
}
