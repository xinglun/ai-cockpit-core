use cockpit_verification::{
    documentation_budget::{self, BudgetMode},
    documentation_reader::{ReaderMode, check, source_only_terminal_records_unavailable},
};
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
};

fn usage() -> ExitCode {
    eprintln!(
        "usage: cockpit-documentation-reader REPO [--source-only | --budget-only | --run-cold-onboarding | --emit-onboarding-result PATH]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let Some(root) = arguments.next() else {
        return usage();
    };
    let root = Path::new(&root);
    let budget_only = match (arguments.next(), arguments.next(), arguments.next()) {
        (Some(option), None, None) if option == "--source-only" => {
            return if source_only_terminal_records_unavailable(root) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        (Some(option), None, None) if option == "--run-cold-onboarding" => {
            return run_cold_onboarding(root);
        }
        (Some(option), Some(path), None) if option == "--emit-onboarding-result" => {
            return emit_onboarding_result(root, Path::new(&path));
        }
        (Some(option), None, None) if option == "--budget-only" => true,
        (None, None, None) => false,
        _ => return usage(),
    };
    match documentation_budget::check(root, BudgetMode::ColdCompatibility) {
        Ok(report) => println!("{report}"),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    }
    if budget_only {
        return ExitCode::SUCCESS;
    }
    match check(root, ReaderMode::ColdCompatibility) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run_cold_onboarding(root: &Path) -> ExitCode {
    let root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("resolve cold onboarding repository: {error}");
            return ExitCode::FAILURE;
        }
    };
    let parent = match env::var_os("TMPDIR") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        Some(_) if cfg!(unix) => PathBuf::from("/tmp"),
        _ => env::temp_dir(),
    };
    let directory = match tempfile::Builder::new()
        .prefix("cockpit-onboarding.")
        .tempdir_in(parent)
    {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("create cold onboarding directory: {error}");
            return ExitCode::FAILURE;
        }
    };
    let canonical = match directory.path().canonicalize() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("resolve cold onboarding directory: {error}");
            return ExitCode::FAILURE;
        }
    };
    let report = canonical.join("onboarding.result");
    let outcome = run_cold_onboarding_regression(&root, &canonical, &report);
    let directory = directory.keep();
    let cleanup = match fs::remove_file(&report) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => fs::remove_dir(directory),
    };
    if let Err(error) = cleanup {
        eprintln!("clean cold onboarding directory: {error}");
        return ExitCode::FAILURE;
    }
    outcome
}

fn run_cold_onboarding_regression(root: &Path, directory: &Path, report: &Path) -> ExitCode {
    let run = Command::new("cargo")
        .current_dir(root)
        .env("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY", directory)
        .env("AI_COCKPIT_COLD_ONBOARDING_REPO", root)
        .args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-verification",
            "--test",
            "reference_comparison_docs",
            "--",
            "--skip",
            "historical_parity::",
        ])
        .status();
    match run {
        Ok(status) if status.success() => emit_onboarding_result(root, report),
        Ok(status) => child_exit_code(status),
        Err(error) => {
            eprintln!("start cold onboarding regression Cargo: {error}");
            ExitCode::from(if error.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            })
        }
    }
}

fn child_exit_code(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return ExitCode::from((128 + signal) as u8);
        }
    }
    ExitCode::from(status.code().unwrap_or(1) as u8)
}

#[derive(Debug, PartialEq, Eq)]
enum ColdOnboardingResult {
    Passed,
    Rejected,
    NeedsRuntime,
}

fn read_line(report: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    report.read_until(b'\n', line)?;
    let complete = line.last() == Some(&b'\n');
    if complete {
        line.pop();
    }
    line.retain(|&byte| byte != 0);
    Ok(complete)
}

fn write_line(stream: &mut (impl Write + ?Sized), text: &[u8]) -> io::Result<()> {
    stream.write_all(text)?;
    stream.write_all(b"\n")
}

fn relay_onboarding_result(
    report: &mut impl BufRead,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> io::Result<ColdOnboardingResult> {
    use ColdOnboardingResult::{NeedsRuntime, Passed, Rejected};

    let mut status = Vec::new();
    let mut line = Vec::new();
    if !read_line(report, &mut status)? || !read_line(report, &mut line)? || line.is_empty() {
        write_line(stderr, b"missing cold onboarding result")?;
        return Ok(Rejected);
    }
    if status == b"3" {
        let mut tail = Vec::new();
        if read_line(report, &mut tail)? || !tail.is_empty() {
            write_line(stderr, b"invalid cold onboarding result")?;
            return Ok(Rejected);
        }
        write_line(stdout, &line)?;
        return Ok(NeedsRuntime);
    }

    let stream: &mut dyn Write = match status.as_slice() {
        b"0" | b"2" => {
            write_line(stdout, &line)?;
            if !read_line(report, &mut line)? || line.is_empty() {
                write_line(stderr, b"missing cold reference examples result")?;
                return Ok(Rejected);
            }
            if status == b"0" { stdout } else { stderr }
        }
        b"1" => stderr,
        _ => {
            write_line(stderr, b"invalid cold onboarding result")?;
            return Ok(Rejected);
        }
    };
    loop {
        write_line(stream, &line)?;
        if !read_line(report, &mut line)? {
            break;
        }
    }
    Ok(if status == b"0" { Passed } else { Rejected })
}

fn emit_onboarding_result(root: &Path, path: &Path) -> ExitCode {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        eprintln!("missing cold onboarding result");
        return ExitCode::FAILURE;
    }
    let result = (|| {
        let mut report = BufReader::new(File::open(path)?);
        let mut stdout = io::stdout().lock();
        let mut stderr = io::stderr().lock();
        let result = relay_onboarding_result(&mut report, &mut stdout, &mut stderr)?;
        stdout.flush()?;
        stderr.flush()?;
        Ok::<_, io::Error>(result)
    })();
    match result {
        Ok(ColdOnboardingResult::Passed) => ExitCode::SUCCESS,
        Ok(ColdOnboardingResult::Rejected) => ExitCode::FAILURE,
        Ok(ColdOnboardingResult::NeedsRuntime) => {
            let fallback = Command::new("cargo")
                .current_dir(root)
                .args([
                    "run",
                    "--quiet",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-cli",
                    "--bin",
                    "ai-cockpit",
                    "--",
                    "__reference-example-commands",
                    "--cold-runtime-fallback",
                    "--repo",
                ])
                .arg(root)
                .status();
            match fallback {
                Ok(status) if status.success() => ExitCode::SUCCESS,
                Ok(_) => ExitCode::FAILURE,
                Err(error) => {
                    eprintln!("start cold reference examples Runtime: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            eprintln!("read cold onboarding result {}: {error}", path.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ColdOnboardingResult, relay_onboarding_result};

    fn relay(mut text: &[u8]) -> (ColdOnboardingResult, Vec<u8>, Vec<u8>) {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let state = relay_onboarding_result(&mut text, &mut stdout, &mut stderr).unwrap();
        (state, stdout, stderr)
    }

    #[test]
    fn relay_uses_original_streams_and_runtime_fallback() {
        use ColdOnboardingResult::{NeedsRuntime, Passed, Rejected};
        for (input, state, stdout, stderr) in [
            ("0\nready\nexamples\n", Passed, "ready\nexamples\n", ""),
            ("1\nroute failed\n", Rejected, "", "route failed\n"),
            (
                "2\nready\nhelp failed\n",
                Rejected,
                "ready\n",
                "help failed\n",
            ),
            ("3\nready\n", NeedsRuntime, "ready\n", ""),
        ] {
            assert_eq!(
                relay(input.as_bytes()),
                (
                    state,
                    stdout.as_bytes().to_vec(),
                    stderr.as_bytes().to_vec()
                )
            );
        }
    }

    #[test]
    fn relay_preserves_empty_and_truncated_report_outcomes() {
        use ColdOnboardingResult::{Passed, Rejected};
        for (input, state, stdout, stderr) in [
            ("", Rejected, "", "missing cold onboarding result\n"),
            (
                "2\nready\nexample",
                Rejected,
                "ready\n",
                "missing cold reference examples result\n",
            ),
            (
                "3\nready\ntruncated",
                Rejected,
                "",
                "invalid cold onboarding result\n",
            ),
            (
                "0\nready\nexamples\ntruncated",
                Passed,
                "ready\nexamples\n",
                "",
            ),
        ] {
            assert_eq!(
                relay(input.as_bytes()),
                (
                    state,
                    stdout.as_bytes().to_vec(),
                    stderr.as_bytes().to_vec()
                )
            );
        }
    }
}
