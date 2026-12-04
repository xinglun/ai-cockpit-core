#[path = "../../../../crates/cockpit-cli/src/no_warnings.rs"]
mod no_warnings;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let mut args = env::args_os().skip(1).peekable();
    if args
        .peek()
        .is_some_and(|argument| argument == "check-command")
    {
        args.next();
        std::process::exit(no_warnings::run(args));
    }
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32> {
    let repo = PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?);
    let logs = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let mode = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => BuildMode::Cli,
        [mode] if mode == "route" => BuildMode::Route,
        _ => bail!("CI warning runner build requires no argument or the route mode"),
    };
    if matches!(mode, BuildMode::Route) {
        let revision = Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()?;
        ensure!(
            revision.status.success()
                && String::from_utf8(revision.stdout)?.trim() == env::var("GITHUB_SHA")?,
            "checked-out commit does not match GITHUB_SHA"
        );
    }
    let status = build(&repo, &logs, OsString::from("cargo"), mode)?;
    if status == 0 && matches!(mode, BuildMode::Route) {
        let runtime = repo
            .join("target/release")
            .join(format!("ai-cockpit{}", env::consts::EXE_SUFFIX));
        let metadata = fs::symlink_metadata(&runtime)?;
        ensure!(
            metadata.is_file(),
            "shared Rust gate-plan tool must be a regular file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "shared Rust gate-plan tool is not executable"
            );
        }
        let mut hash = Sha256::new();
        io::copy(&mut File::open(runtime)?, &mut hash)?;
        let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
        writeln!(
            OpenOptions::new().append(true).open(output)?,
            "sha256={}",
            hex::encode(hash.finalize())
        )?;
    }
    Ok(status)
}

#[derive(Clone, Copy)]
enum BuildMode {
    Cli,
    Route,
}

fn build(repo: &Path, logs: &Path, cargo: OsString, mode: BuildMode) -> Result<i32> {
    let stdout_path = logs.join("ai-cockpit-warning-runner-build.stdout");
    let stderr_path = logs.join("ai-cockpit-warning-runner-build.stderr");
    let combined_path = logs.join("ai-cockpit-warning-runner-build.log");
    let arguments = match mode {
        BuildMode::Cli => &[
            "build",
            "--locked",
            "--release",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
        ],
        BuildMode::Route => &[
            "build",
            "--locked",
            "--package",
            "cockpit-cli",
            "--package",
            "cockpit-verification",
            "--release",
        ],
    };
    let status = Command::new(cargo)
        .current_dir(repo)
        .args(arguments)
        .stdout(File::create_new(&stdout_path)?)
        .stderr(File::create_new(&stderr_path)?)
        .status()
        .context("start locked Rust warning runner build")?;
    io::copy(&mut File::open(&stdout_path)?, &mut io::stdout().lock())?;
    io::copy(&mut File::open(&stderr_path)?, &mut io::stderr().lock())?;
    if !status.success() {
        return Ok(status.code().unwrap_or(1));
    }
    let mut combined = File::create_new(&combined_path)?;
    io::copy(&mut File::open(&stdout_path)?, &mut combined)?;
    combined.write_all(b"\n")?;
    io::copy(&mut File::open(&stderr_path)?, &mut combined)?;
    combined.flush()?;
    Ok(no_warnings::run([
        OsString::from("--check-log"),
        combined_path.into_os_string(),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_logs_and_exit_status_follow_the_fixed_build() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("build_fixture.rs");
        fs::write(
            &source,
            r#"fn main() {
    assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(),
        ["build", "--locked", "--release", "-p", "cockpit-cli", "--bin", "ai-cockpit"]);
    println!("first-party test build");
    match std::env::current_dir().unwrap().file_name().unwrap().to_str().unwrap() {
        "warning" => eprintln!("warning: synthetic compiler diagnostic"),
        "failure" => std::process::exit(17),
        _ => {}
    }
}"#,
        )
        .unwrap();
        let cargo = scratch
            .path()
            .join(format!("build_fixture{}", env::consts::EXE_SUFFIX));
        let compiler = Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&cargo)
            .output()
            .unwrap();
        assert!(compiler.status.success(), "{compiler:?}");
        for (mode, expected) in [("clean", 0), ("warning", 1), ("failure", 17)] {
            let repo = scratch.path().join(mode);
            let logs = tempfile::tempdir().unwrap();
            fs::create_dir(&repo).unwrap();
            assert_eq!(
                build(
                    &repo,
                    logs.path(),
                    cargo.clone().into_os_string(),
                    BuildMode::Cli
                )
                .unwrap(),
                expected
            );
            assert!(
                logs.path()
                    .join("ai-cockpit-warning-runner-build.stdout")
                    .is_file()
            );
            assert!(
                logs.path()
                    .join("ai-cockpit-warning-runner-build.stderr")
                    .is_file()
            );
            assert_eq!(
                logs.path()
                    .join("ai-cockpit-warning-runner-build.log")
                    .is_file(),
                mode != "failure"
            );
        }
    }
}
