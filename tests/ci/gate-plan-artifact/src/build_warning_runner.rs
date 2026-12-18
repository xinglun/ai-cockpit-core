#[cfg(target_os = "macos")]
#[path = "../../../../crates/cockpit-cli/src/native_gate_execution/release_test_only/mac_observer_checkpoint.rs"]
mod mac_observer_checkpoint;
#[cfg(target_os = "macos")]
mod macos_child_receiver;
#[cfg(target_os = "macos")]
mod macos_comparison;
#[cfg(target_os = "macos")]
mod macos_lane_receipt;

#[path = "../../../../crates/cockpit-cli/src/no_warnings.rs"]
mod no_warnings;

#[cfg(target_os = "macos")]
use no_warnings::ci_failure_record;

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

mod mac_cleanup_cli;

fn main() {
    let mut args = env::args_os().skip(1).peekable();
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    if args
        .peek()
        .is_some_and(|arg| arg == "observe-c8-repository-package")
    {
        let _ = args.next();
        std::process::exit(match macos_child_receiver::c8_repository_package(args) {
            Ok(()) => 86,
            Err(_) => {
                eprintln!(
                    "mac_c8_package_owner outcome=owner_rejected formal=false complete=false"
                );
                87
            }
        });
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    if args
        .peek()
        .is_some_and(|arg| arg == "map-c8-library-position-only")
    {
        args.next();
        std::process::exit(macos_lane_receipt::c8_plan_position(args).unwrap_or(1));
    }
    #[cfg(target_os = "macos")]
    if args.peek().is_some_and(|arg| {
        arg == "observe-macos-cargo"
            || arg == "exec-macos-cargo-after-handshake"
            || arg == "aggregate-macos-receipts"
            || arg == "aggregate-test-only-macos-receipts"
            || arg == "observe-macos-cargo-plan"
            || arg == "observe-diagnostic-macos-libraries"
    }) {
        let mode = args.next().and_then(|mode| mode.into_string().ok());
        let result = match mode.as_deref() {
            Some("observe-macos-cargo") => macos_child_receiver::observe(args),
            Some("observe-macos-cargo-plan") => macos_child_receiver::observe_planned_role(args),
            Some("observe-diagnostic-macos-libraries") => {
                Ok(macos_child_receiver::observe_diagnostic_library(args))
            }
            Some("aggregate-macos-receipts") => macos_lane_receipt::aggregate(false, args),
            Some("aggregate-test-only-macos-receipts") => macos_lane_receipt::aggregate(true, args),
            _ => macos_child_receiver::exec_after_handshake(args),
        };
        match result {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
    }

    #[cfg(target_os = "windows")]
    if args
        .peek()
        .is_some_and(|arg| arg == no_warnings::windows_agent_adapter_failure_phase::WARNING_MODE)
    {
        std::process::exit(no_warnings::run_scoped(args, true));
    }

    if args
        .peek()
        .is_some_and(|argument| argument == "check-command")
    {
        args.next();
        std::process::exit(no_warnings::run(args));
    }
    #[cfg(target_os = "macos")]
    if args.peek().is_some_and(|arg| {
        arg == "seal-test-only-macos-cleanup-cli" || arg == "verify-test-only-macos-cleanup-cli"
    }) {
        let mode = args.next().expect("peeked Mac diagnostic cleanup mode");
        match mac_cleanup_cli::run_test_only(mode == "seal-test-only-macos-cleanup-cli", args) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
    }
    let result = if args.peek().is_some_and(|arg| arg == "check-macos-scanner") {
        args.next();
        verify_precompiled_macos_scanner(args)
    } else if args
        .peek()
        .is_some_and(|arg| arg == "seal-macos-cleanup-cli" || arg == "verify-macos-cleanup-cli")
    {
        let mode = args.next().expect("peeked Mac cleanup mode");
        mac_cleanup_cli::run(mode == "seal-macos-cleanup-cli", args)
    } else {
        run()
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    }
}

#[derive(serde::Deserialize)]
struct CargoArtifactTarget {
    name: String,
    kind: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "reason")]
enum CargoBuildMessage {
    #[serde(rename = "compiler-artifact")]
    Artifact {
        target: CargoArtifactTarget,
        manifest_path: PathBuf,
        executable: Option<PathBuf>,
    },
    #[serde(rename = "build-finished")]
    Finished { success: bool },
    #[serde(other)]
    Other,
}

fn macos_scanner_from_build(repo: &Path, records: impl io::BufRead) -> Result<PathBuf> {
    let manifest = repo.join("crates/cockpit-isolation/Cargo.toml");
    let target_root = fs::canonicalize(repo.join("target/debug"))?;
    let mut recorded = None;
    let mut finished = false;
    for line in records.lines() {
        let message: CargoBuildMessage =
            serde_json::from_str(&line?).context("decode Cargo workspace build message")?;
        ensure!(!finished, "unexpected message after Cargo build completion");
        match message {
            CargoBuildMessage::Artifact {
                target,
                manifest_path,
                executable: Some(executable),
            } if target.name == "scanner"
                && target.kind == ["test"]
                && manifest_path == manifest =>
            {
                ensure!(recorded.is_none(), "ambiguous Cargo scanner executable");
                let executable = fs::canonicalize(executable)?;
                ensure!(
                    executable.starts_with(&target_root) && fs::metadata(&executable)?.is_file(),
                    "scanner executable is not a regular workspace test artifact"
                );
                recorded = Some(executable);
            }
            CargoBuildMessage::Finished { success } => {
                ensure!(success, "Cargo workspace precompile failed");
                finished = true;
            }
            _ => {}
        }
    }
    ensure!(finished, "Cargo workspace precompile did not finish");
    recorded.context("Cargo workspace precompile did not produce the required scanner test")
}

fn verify_precompiled_macos_scanner(mut arguments: impl Iterator<Item = OsString>) -> Result<i32> {
    let messages = arguments
        .next()
        .context("Cargo build message file required")?;
    let extra = arguments.next();
    #[cfg(target_os = "macos")]
    let scanner_receipt = if extra.as_deref() == Some(std::ffi::OsStr::new("--receipt")) {
        let inventory = PathBuf::from(
            arguments
                .next()
                .context("missing scanner receipt inventory")?,
        );
        let template = PathBuf::from(arguments.next().context("missing scanner receipt plan")?);
        let output = PathBuf::from(arguments.next().context("missing scanner receipt output")?);
        ensure!(
            arguments.next().is_none(),
            "unexpected scanner receipt arguments"
        );
        Some((inventory, template, output))
    } else {
        ensure!(extra.is_none(), "unexpected scanner arguments");
        None
    };
    #[cfg(not(target_os = "macos"))]
    ensure!(extra.is_none(), "unexpected scanner arguments");
    let repo = PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?);
    let scanner = macos_scanner_from_build(
        &fs::canonicalize(repo)?,
        io::BufReader::new(File::open(messages)?),
    )?;
    #[cfg(target_os = "macos")]
    let pending = scanner_receipt
        .map(|(inventory, template, output)| -> Result<_> {
            let raw = macos_lane_receipt::read(&template)?;
            let plan: serde_json::Value = serde_json::from_slice(&raw)?;
            let entries = plan["entries"]
                .as_array()
                .context("missing reserved scanner inventory")?;
            ensure!(entries.len() == 1, "ambiguous reserved scanner inventory");
            let expected = &entries[0];
            let mut state = Sha256::new();
            io::copy(&mut File::open(&scanner)?, &mut state)?;
            let digest = format!("{:x}", state.finalize());
            ensure!(
                expected["identity"]["package"] == "cockpit-isolation"
                    && expected["identity"]["target"] == "scanner"
                    && expected["program"] == serde_json::json!(scanner)
                    && expected["sha256"] == digest,
                "reserved scanner differs from actual artifact"
            );
            macos_lane_receipt::Pending::new("scanner".to_owned(), &inventory, output, &plan, &raw)
        })
        .transpose()?;
    let result = no_warnings::run([
        OsString::from("--"),
        scanner.into_os_string(),
        OsString::from("--test-threads=1"),
    ]);
    #[cfg(target_os = "macos")]
    if result == 0
        && let Some(pending) = pending
    {
        pending.success()?;
    }
    Ok(result)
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
    let arguments: &[&str] = match mode {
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
            "--bin",
            "ai-cockpit",
            "--bin",
            "cockpit-process-observer-test-runner",
            "--bin",
            "cockpit-runtime-shadow-policy",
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
    fn macos_scanner_requires_one_completed_workspace_artifact() {
        let scratch = tempfile::tempdir().unwrap();
        let repo = scratch.path().canonicalize().unwrap();
        let target = repo.join("target/debug");
        fs::create_dir_all(&target).unwrap();
        let scanner = target.join("scanner");
        fs::write(&scanner, "").unwrap();
        let outsider = repo.join("outside");
        fs::write(&outsider, "").unwrap();
        let artifact = |source: &str, executable: &Path| {
            serde_json::json!({
                "reason": "compiler-artifact",
                "target": {"name": "scanner", "kind": ["test"]},
                "manifest_path": repo.join(source),
                "executable": executable,
            })
        };
        let correct = artifact("crates/cockpit-isolation/Cargo.toml", &scanner);
        let complete = serde_json::json!({"reason":"build-finished","success":true});
        let wrong = artifact("crates/other/Cargo.toml", &scanner);
        let outside = artifact("crates/cockpit-isolation/Cargo.toml", &outsider);
        let resolve = |messages: &[serde_json::Value]| {
            let input = messages
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            macos_scanner_from_build(&repo, io::Cursor::new(input))
        };
        assert_eq!(
            resolve(&[wrong.clone(), correct.clone(), complete.clone()]).unwrap(),
            scanner
        );
        for messages in [
            vec![wrong, complete.clone()],
            vec![correct.clone(), correct.clone(), complete.clone()],
            vec![correct.clone()],
            vec![outside, complete.clone()],
            vec![complete, correct.clone()],
            vec![
                correct,
                serde_json::json!({"reason":"build-finished","success":false}),
            ],
        ] {
            assert!(resolve(&messages).is_err(), "{messages:?}");
        }
    }

    const FIXTURE_MODE: &str = "COCKPIT_BUILD_WARNING_TEST_MODE";
    const FIXTURE_LOGS: &str = "COCKPIT_BUILD_WARNING_TEST_LOGS";
    const FIXTURE_CARGO: &str = "COCKPIT_BUILD_WARNING_TEST_CARGO";

    #[test]
    fn warning_fixture_child() {
        let Some(mode) = env::var_os(FIXTURE_MODE) else {
            return;
        };
        let mode = match mode.to_str() {
            Some("cli") => BuildMode::Cli,
            Some("route") => BuildMode::Route,
            _ => panic!("unexpected warning fixture build mode"),
        };
        let repo = env::current_dir().unwrap();
        let logs = PathBuf::from(env::var_os(FIXTURE_LOGS).unwrap());
        let cargo = env::var_os(FIXTURE_CARGO).unwrap();
        std::process::exit(build(&repo, &logs, cargo, mode).unwrap());
    }

    #[test]
    fn kept_logs_and_exit_status_follow_the_fixed_build() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("build_fixture.rs");
        fs::write(
            &source,
            r#"fn main() {
    let repo = std::env::current_dir().unwrap();
    let (mode, outcome) = repo.file_name().unwrap().to_str().unwrap().split_once('-').unwrap();
    let expected: &[&str] = match mode {
        "cli" => &["build", "--locked", "--release", "-p", "cockpit-cli", "--bin", "ai-cockpit"],
        "route" => &["build", "--locked", "--package", "cockpit-cli", "--package",
            "cockpit-verification", "--release", "--bin", "ai-cockpit", "--bin",
            "cockpit-process-observer-test-runner", "--bin", "cockpit-runtime-shadow-policy"],
        _ => panic!("unexpected test build mode"),
    };
    assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(), expected);
    println!("first-party test build");
    match outcome {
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
        for label in ["cli", "route"] {
            for (outcome, expected) in [("clean", 0), ("warning", 1), ("failure", 17)] {
                let repo = scratch.path().join(format!("{label}-{outcome}"));
                let logs = tempfile::tempdir().unwrap();
                fs::create_dir(&repo).unwrap();
                let output = Command::new(env::current_exe().unwrap())
                    .current_dir(&repo)
                    .args(["--exact", "tests::warning_fixture_child", "--nocapture"])
                    .env(FIXTURE_MODE, label)
                    .env(FIXTURE_LOGS, logs.path())
                    .env(FIXTURE_CARGO, &cargo)
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(expected), "{output:?}");
                let stdout =
                    fs::read_to_string(logs.path().join("ai-cockpit-warning-runner-build.stdout"))
                        .unwrap();
                assert_eq!(stdout.trim(), "first-party test build");
                let stderr =
                    fs::read_to_string(logs.path().join("ai-cockpit-warning-runner-build.stderr"))
                        .unwrap();
                let warning = "warning: synthetic compiler diagnostic";
                assert_eq!(stderr.contains(warning), outcome == "warning");
                assert_eq!(
                    String::from_utf8_lossy(&output.stderr).contains(warning),
                    outcome == "warning"
                );
                assert_eq!(
                    logs.path()
                        .join("ai-cockpit-warning-runner-build.log")
                        .is_file(),
                    outcome != "failure"
                );
            }
        }
    }
}
