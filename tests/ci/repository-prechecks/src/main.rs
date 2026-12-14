use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

mod release_input;

const WORKFLOW: &str = ".github/workflows/ci.yml";

enum PrecheckScope {
    Comprehensive,
    RegisteredPrerequisite,
}

fn repository(mut args: impl Iterator<Item = OsString>, source: &Path) -> Result<PathBuf, String> {
    let mut target = None;
    while let Some(argument) = args.next() {
        if argument != "--repo" {
            return Err(format!(
                "unsupported repository precheck argument: {}",
                argument.to_string_lossy()
            ));
        }
        target = match (target, args.next()) {
            (None, Some(path)) if !path.is_empty() => Some(PathBuf::from(path)),
            _ => return Err("exactly one nonempty --repo is allowed".into()),
        };
    }
    let target = target.unwrap_or_else(|| source.to_path_buf());
    target
        .canonicalize()
        .map_err(|error| format!("{}: {error}", target.display()))
}

fn inside_git_root(root: &Path) -> bool {
    let git = |argument| {
        Command::new("git")
            .current_dir(root)
            .args(["rev-parse", argument])
            .output()
    };
    git("--is-inside-work-tree").is_ok_and(|result| {
        result.status.success() && matches!(result.stdout.as_slice(), b"true\n" | b"true\r\n")
    }) && git("--show-prefix").is_ok_and(|result| {
        result.status.success() && matches!(result.stdout.as_slice(), b"\n" | b"\r\n")
    })
}

fn exit_code(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

fn run(root: &Path, arguments: impl IntoIterator<Item = OsString>) -> Result<(), i32> {
    let mut cargo = Command::new("cargo");
    cargo.current_dir(root).args(arguments);
    match cargo.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(exit_code(status)),
        Err(error) => {
            if error.kind() == io::ErrorKind::NotFound {
                eprintln!("documentation budget requires Cargo from the workspace Rust toolchain");
                Err(127)
            } else {
                eprintln!("could not start workspace Cargo: {error}");
                Err(126)
            }
        }
    }
}

fn crlf_regression(target: &Path) -> Result<(), i32> {
    const TEST: &str = "resource_finalization_documents::tests::bounded_current_registration_is_accepted_but_historical_claim_is_not";
    let output = Command::new("cargo")
        .current_dir(target)
        .args([
            "test",
            "--locked",
            "--quiet",
            "-p",
            "cockpit-verification",
            "--lib",
            TEST,
            "--",
            "--exact",
        ])
        .output()
        .map_err(|error| {
            eprintln!("could not start CRLF regression: {error}");
            if error.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        })?;
    io::Write::write_all(&mut io::stdout().lock(), &output.stdout).map_err(|_| 1)?;
    io::Write::write_all(&mut io::stderr().lock(), &output.stderr).map_err(|_| 1)?;
    if !output.status.success() {
        return Err(exit_code(output.status));
    }
    let report = String::from_utf8_lossy(&output.stdout);
    let mut results = report
        .lines()
        .filter(|line| line.starts_with("test result:"));
    if results
        .next()
        .is_some_and(|line| line.starts_with("test result: ok. 1 passed; 0 failed;"))
        && results.next().is_none()
    {
        Ok(())
    } else {
        eprintln!("CRLF regression must pass exactly one test");
        Err(1)
    }
}

fn candidate_registration_regression(target: &Path) -> Result<(), i32> {
    const TEST: &str = "gate_plan::tests::canonical_candidate_checks_keep_their_local_coverage";
    let output = Command::new("cargo")
        .current_dir(target)
        .args([
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--lib",
            TEST,
            "--",
            "--exact",
        ])
        .output()
        .map_err(|error| {
            eprintln!("could not start candidate registration regression: {error}");
            if error.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            }
        })?;
    io::Write::write_all(&mut io::stdout().lock(), &output.stdout).map_err(|_| 1)?;
    io::Write::write_all(&mut io::stderr().lock(), &output.stderr).map_err(|_| 1)?;
    if !output.status.success() {
        eprintln!(
            "The failing gate is named above. Fix its authoritative registration in tests/ci/repository_gate_manifest.json; restore the required coverage there instead of copying a second command list. From the repository root, rerun: cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml"
        );
        return Err(exit_code(output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let named = format!("test {TEST} ... ok");
    let mut results = stdout
        .lines()
        .filter(|line| line.starts_with("test result:"));
    if stdout.lines().filter(|line| *line == named).count() == 1
        && results
            .next()
            .is_some_and(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
        && results.next().is_none()
    {
        Ok(())
    } else {
        eprintln!("candidate registration regression must pass exactly one named test: {TEST}");
        Err(1)
    }
}

fn validate_source(target: &Path) -> Result<(), i32> {
    if !inside_git_root(target) {
        eprintln!("prechecks require the source Git worktree root");
        return Err(2);
    }
    if !fs::symlink_metadata(target.join(WORKFLOW)).is_ok_and(|file| file.is_file()) {
        eprintln!("missing or unsafe canonical precheck: {WORKFLOW}");
        return Err(2);
    }

    Ok(())
}

fn phase(name: &str, check: impl FnOnce() -> Result<(), i32>) -> Result<(), i32> {
    eprintln!("repository-precheck start phase={name}");
    let started = std::time::Instant::now();
    let result = check();
    let code = result.as_ref().err().copied().unwrap_or(0);
    eprintln!(
        "repository-precheck end phase={name} exit={code} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    result
}

fn prechecks(source: &Path, target: &Path, scope: PrecheckScope) -> Result<(), i32> {
    phase("source-validation", || validate_source(target))?;
    let cargo = |package: &str, binary: &str| {
        [
            "run", "--locked", "--quiet", "-p", package, "--bin", binary, "--",
        ]
        .map(OsString::from)
        .into_iter()
    };
    phase("documentation-budget", || {
        run(
            source,
            cargo("cockpit-verification", "cockpit-documentation-reader")
                .chain([target.as_os_str().into(), "--budget-only".into()]),
        )
    })?;
    phase("crlf-regression", || crlf_regression(target))?;
    phase("candidate-registration", || {
        candidate_registration_regression(target)
    })?;
    if matches!(scope, PrecheckScope::Comprehensive) {
        phase("workflow-convergence", || {
            run(
                target,
                cargo("cockpit-cli", "ai-cockpit").chain([
                    "__workflow-source-facts".into(),
                    "--repo".into(),
                    target.as_os_str().into(),
                    "full-shared-convergence".into(),
                ]),
            )
        })?;
    }
    phase("action-runtime-policy", || {
        run(
            source,
            cargo("cockpit-verification", "cockpit-action-runtime-policy")
                .chain([target.as_os_str().into()]),
        )
    })
}

fn main() {
    let source = match env::current_dir().and_then(|path| path.canonicalize()) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("resolve source tool directory: {error}");
            std::process::exit(2);
        }
    };
    let mut arguments = env::args_os().skip(1).peekable();
    if arguments
        .next_if(|argument| argument == "release-fresh-run")
        .is_some()
    {
        let result = if arguments.next().is_some() {
            Err("release-fresh-run does not accept additional arguments".into())
        } else {
            release_input::validate_fresh_attempt()
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments
        .peek()
        .is_some_and(|argument| argument == "release-input")
    {
        arguments.next();
        let result = if arguments.next().is_some() {
            Err("release-input does not accept additional arguments".into())
        } else {
            release_input::validate(&source)
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments
        .next_if(|argument| argument == "registered-repository-prechecks")
        .is_some()
    {
        if arguments.next().is_some() {
            eprintln!("registered-repository-prechecks does not accept additional arguments");
            std::process::exit(2);
        }
        if let Err(code) = prechecks(&source, &source, PrecheckScope::RegisteredPrerequisite) {
            std::process::exit(code);
        }
        return;
    }
    let source_only = arguments
        .next_if(|argument| argument == "source-only")
        .is_some();
    let target = match repository(arguments, &source) {
        Ok(target) => target,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let result = if source_only {
        validate_source(&target)
    } else {
        prechecks(&source, &target, PrecheckScope::Comprehensive)
    };
    if let Err(code) = result {
        std::process::exit(code);
    }
}
