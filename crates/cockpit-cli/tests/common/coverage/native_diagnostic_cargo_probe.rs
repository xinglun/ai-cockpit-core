use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::{Command, ExitCode, Stdio};

fn main() -> io::Result<ExitCode> {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    if env::args().nth(1).as_deref() == Some("metadata") {
        let path = env::var_os("PACKAGE_RUNNER_METADATA_PATH").expect("fixture metadata path");
        stdout.write_all(&fs::read(path)?)?;
        return Ok(ExitCode::SUCCESS);
    }
    match env::var("PACKAGE_RUNNER_FAKE_MODE").as_deref() {
        Ok("late-warning") => write!(
            stdout,
            "{}\nwarning: late synthetic diagnostic\n",
            " ".repeat(65_540)
        )?,
        Ok("late-stderr-warning") => write!(
            stderr,
            "{}\nwarning: late synthetic stderr diagnostic\n",
            " ".repeat(65_540)
        )?,
        Ok("chunk-warning") => {
            write!(stdout, "{}war", " ".repeat(8_189))?;
            stdout.flush()?;
            writeln!(stdout, "ning: chunk boundary synthetic diagnostic")?;
        }
        Ok("clean-large") => stdout.write_all(&vec![b' '; 100_000])?,
        Ok("ignore-term" | "ignore-term-descendant") => {
            unsafe extern "C" {
                fn signal(number: i32, handler: usize) -> usize;
            }
            const SIGTERM: i32 = 15;
            const SIG_IGN: usize = 1;
            assert_ne!(unsafe { signal(SIGTERM, SIG_IGN) }, usize::MAX);
            if env::var("PACKAGE_RUNNER_FAKE_MODE").as_deref() == Ok("ignore-term-descendant") {
                fs::write("ignore-term-descendant.pid", std::process::id().to_string())?;
                std::thread::sleep(std::time::Duration::from_secs(15));
            } else {
                let mut descendant = Command::new(env::current_exe()?)
                    .env("PACKAGE_RUNNER_FAKE_MODE", "ignore-term-descendant")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                fs::write("ignore-term.pid", std::process::id().to_string())?;
                let _ = descendant.wait()?;
            }
            return Ok(ExitCode::from(65));
        }
        Ok("nonzero") => {
            writeln!(stderr, "synthetic nonzero result")?;
            return Ok(ExitCode::from(7));
        }
        _ => return Ok(ExitCode::from(64)),
    }
    Ok(ExitCode::SUCCESS)
}
