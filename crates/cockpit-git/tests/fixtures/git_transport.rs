use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
    time::Duration,
};

const DELAY: Duration = Duration::from_secs(2);
const HOLD: &str = "--hold-filter-group";

fn marker(executable: &Path) -> PathBuf {
    let mut path = executable.as_os_str().to_os_string();
    path.push(".called");
    path.into()
}

fn clean_filter(executable: &Path) -> io::Result<ExitCode> {
    let mut hold = Command::new(executable).arg(HOLD).spawn()?;
    let result = (|| {
        if hold.try_wait()?.is_some() {
            return Err(io::Error::other(
                "filter descendant exited before the overflow",
            ));
        }
        fs::write(marker(executable), b"called")?;
        use io::Write;
        io::stderr().lock().write_all(b"filter overflow\n")?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = hold.kill();
        let _ = hold.wait();
        return Err(error);
    }
    let _ = hold.wait()?;
    io::copy(&mut io::stdin().lock(), &mut io::stdout().lock())?;
    Ok(ExitCode::SUCCESS)
}

fn run() -> io::Result<ExitCode> {
    let executable = env::current_exe()?;
    match executable.file_name().and_then(|name| name.to_str()) {
        Some("clean") if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(HOLD)) => {
            thread::sleep(DELAY);
            Ok(ExitCode::SUCCESS)
        }
        Some("clean") => clean_filter(&executable),
        Some(name) if name.ends_with(".upload-pack") => {
            fs::write(marker(&executable), b"called")?;
            thread::sleep(DELAY);
            let error = Command::new("git-upload-pack")
                .args(env::args_os().skip(1))
                .exec();
            eprintln!("git-upload-pack: {error}");
            Ok(match error.kind() {
                io::ErrorKind::NotFound => ExitCode::from(127),
                io::ErrorKind::PermissionDenied => ExitCode::from(126),
                _ => ExitCode::FAILURE,
            })
        }
        _ => Err(io::Error::other("unknown Git fixture executable")),
    }
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
