use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, sync::Arc};

use anyhow::{Context, Result, ensure};
use cockpit_verification::{
    OwnerInterruptionGuard, VerificationCommand, VerificationReusePolicy,
    VerificationSupervisorLaunch, execute_bounded_with_process_observer_and_start_gate_supervised,
    task_output_capture_paths,
};
use sha2::{Digest, Sha256};

fn regular(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_file()
    );
    Ok(())
}

fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_dir()
    );
    Ok(())
}

fn read_stream(path: &Path, len: u64, digest: &str) -> Result<String> {
    regular(path)?;
    ensure!(len <= MAX);
    let mut file = fs::File::open(path)?;
    ensure!(file.metadata()?.len() == len && file.stream_position()? == 0);
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len);
    let actual = format!("{:x}", Sha256::digest(&bytes));
    ensure!(digest.strip_prefix("sha256:").unwrap_or(digest) == actual);
    Ok(String::from_utf8(bytes)?)
}

fn is_native_linux_x64_elf(header: &[u8; 20]) -> bool {
    header[..7] == *b"\x7fELF\x02\x01\x01"
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
        && u16::from_le_bytes([header[18], header[19]]) == 62
}

#[cfg(unix)]
fn top_level_observer_size(target: &Path) -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    const REVIEWED_NATIVE_OBSERVER_LIMIT: u64 = 64 * 1024 * 1024;
    let observer = target.join("debug/cockpit-process-observer-test-runner");
    regular(&observer).ok()?;
    let mut file = fs::File::open(observer).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
        return None;
    }
    let mut header = [0; 20];
    file.read_exact(&mut header).ok()?;
    if !is_native_linux_x64_elf(&header) {
        return None;
    }
    Some(if metadata.len() > REVIEWED_NATIVE_OBSERVER_LIMIT {
        "over_limit"
    } else {
        "within_limit"
    })
}

#[cfg(not(unix))]
fn top_level_observer_size(_: &Path) -> Option<&'static str> {
    None
}

const HEAD: &str = "cd5671518a24df6386a288797ac3d4f91da77b36";
const NATIVE: &str = "x86_64-unknown-linux-gnu";
const CASE: &str = "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution";
const MAX: u64 = 4 * 1024 * 1024;
const WORKSPACE: &[&str] = &[
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "gate_plan",
    CASE,
    "--",
    "--test-threads=1",
];
const OBSERVER: &[&str] = &[
    "test",
    "--locked",
    "-p",
    "cockpit-cli",
    "--test",
    "process_observer_arguments",
    "--test",
    "process_observer_compatibility",
    "--",
    "--test-threads=1",
];
const OBSERVER_CASES: &[&str] = &[
    "observer_preserves_arguments_threads_and_child_status",
    "cargo_coordinators_leave_the_observer_lock_available_for_nested_tests",
    "observer_reports_lock_open_failure_before_running_the_test",
    "observer_holds_exclusion_until_a_live_descendant_exits",
    "observer_without_an_executable_returns_usage_failure",
    "native_package_gate_retains_cold_runner_and_config_resolution",
    "native_observer_runs_ordinary_peers_together_and_blocks_each_sensitive_probe",
];

#[derive(Clone, Copy)]
enum Role {
    Workspace,
    Observer,
}

impl Role {
    fn gate(self) -> &'static str {
        match self {
            Self::Workspace => "ci_workspace_coverage_regression",
            Self::Observer => "ci_process_observer_test_runner",
        }
    }

    fn inputs(self, runtime: &Path) -> Result<Vec<String>> {
        Ok(match self {
            Self::Workspace => WORKSPACE.iter().map(|s| (*s).to_owned()).collect(),
            Self::Observer => {
                let mut args: Vec<String> = OBSERVER.iter().map(|s| (*s).to_owned()).collect();
                let runner = serde_json::to_string(&[
                    runtime.to_str().context("runtime path")?,
                    "__process-observer-test-runner",
                ])?;
                args.splice(
                    2..2,
                    [
                        "--config".into(),
                        format!("target.{NATIVE}.runner={runner}"),
                        "--target".into(),
                        NATIVE.into(),
                    ],
                );
                args
            }
        })
    }

    fn check(self, stdout: &str, stderr: &str) -> bool {
        if stdout.len() > 65536
            || stderr.len() > 65536
            || !stdout.ends_with('\n')
            || !stderr.ends_with('\n')
            || stdout
                .lines()
                .chain(stderr.lines())
                .any(|line| line.trim_start().starts_with("warning:"))
        {
            return false;
        }
        use cockpit_verification::cargo_suite_evidence::{
            cargo_test_suites, selector_has_unique_successful_verdict, single_exact_success,
            suite_has_consistent_successful_terminal,
        };
        let starts = stdout
            .lines()
            .filter(|line| line.starts_with("running "))
            .collect::<Vec<_>>();
        let last = stdout
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or_default();
        match self {
            Self::Workspace => {
                starts == ["running 1 test"] && single_exact_success(stdout, CASE).is_some()
            }
            Self::Observer => {
                let (suites, malformed) = cargo_test_suites(stdout);
                !malformed
                    && suites.len() == 2
                    && starts == ["running 5 tests", "running 2 tests"]
                    && last.starts_with("test result: ok. 2 passed; ")
                    && suites.iter().all(suite_has_consistent_successful_terminal)
                    && OBSERVER_CASES
                        .iter()
                        .all(|case| selector_has_unique_successful_verdict(&suites, case))
            }
        }
    }

    fn terminal(self, phase: &str, pass: bool) {
        let passed = if pass {
            match self {
                Self::Workspace => 1,
                Self::Observer => 7,
            }
        } else {
            0
        };
        let guard = match (self, pass) {
            (Self::Observer, true) => "observed",
            _ => "not_established",
        };
        println!(
            "x64_fix_terminal candidate={HEAD} gate={} phase={phase} passed={passed} guard={guard} formal=false cold=true",
            self.gate()
        );
    }
}

fn run_role(
    role: Role,
    source: &Path,
    cargo: &Path,
    runtime: &Path,
    target: &Path,
    scratch: &Path,
    environment: &[(std::ffi::OsString, std::ffi::OsString)],
    guard: &OwnerInterruptionGuard,
) -> Result<&'static str> {
    let gate = role.gate();
    for ancestor in source.ancestors() {
        let config = ancestor.join(".cargo");
        for name in ["config", "config.toml"] {
            let path = config.join(name);
            if ancestor == source && name == "config.toml" {
                regular(&path)?;
            } else {
                ensure!(
                    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                );
            }
        }
    }
    let capture = scratch.join(gate);
    fs::create_dir(&capture)?;
    let command = VerificationCommand::new(
        gate,
        cargo.to_str().context("cargo path")?,
        role.inputs(runtime)?,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(source)
    .with_cleared_environment()
    .with_environment(environment.to_vec())
    .with_timeout_seconds(900);
    let digest = command.command_digest();
    let deadline = Instant::now() + Duration::from_secs(900);
    let result = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_, _, _| Ok(()),
        Arc::new(|_, spawn| spawn()),
        VerificationSupervisorLaunch::new(runtime, vec!["__verification-supervisor".into()])
            .with_owner_deadline(deadline)
            .with_task_output_capture(capture.clone(), MAX),
    )?;
    let [record] = result.execution_records.as_slice() else {
        return Ok("unconfirmed");
    };
    if guard.signal().is_some()
        || record.node_id != gate
        || record.command_digest != digest
        || !record.spawned
        || record.unmanaged_descendants_unproved
        || record.cleanup_uncertainty.is_some()
    {
        return Ok("unconfirmed");
    }
    if record.timed_out {
        return Ok("timeout");
    }
    match (record.exit_code, record.termination_signal) {
        (Some(0), None) if record.passed => (),
        (Some(101), None) => return Ok("cargo101"),
        (Some(_), None) => return Ok("cargo_nonzero"),
        (None, Some(_)) => return Ok("signal"),
        _ => return Ok("unconfirmed"),
    }
    let Some(streams) = record.task_output_capture.as_ref() else {
        return Ok("capture");
    };
    if !streams.complete
        || streams.max_bytes > MAX
        || !streams.stdout.complete
        || !streams.stderr.complete
        || streams.stdout.failure.is_some()
        || streams.stderr.failure.is_some()
        || !streams
            .stdout
            .bytes_written
            .checked_add(streams.stderr.bytes_written)
            .is_some_and(|n| n <= MAX)
    {
        return Ok("capture");
    }
    let (out, err) = task_output_capture_paths(&capture, &record.node_id);
    let stdout = read_stream(&out, streams.stdout.bytes_written, &streams.stdout.sha256)?;
    let stderr = read_stream(&err, streams.stderr.bytes_written, &streams.stderr.sha256)?;
    if !role.check(&stdout, &stderr) {
        return Ok("coverage");
    }
    let target = match role {
        Role::Workspace => target.to_path_buf(),
        Role::Observer => target.join(NATIVE),
    };
    match top_level_observer_size(&target) {
        Some("within_limit") => Ok("bounded_observer"),
        Some("over_limit") => Ok("oversized_observer"),
        _ => Ok("artifact"),
    }
}

fn run() -> Result<bool> {
    ensure!(cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )));
    let mut paths = env::args_os().skip(1).map(PathBuf::from);
    let source = paths.next().context("source")?;
    let cargo = paths.next().context("cargo")?;
    let cargo_home = paths.next().context("cargo home")?;
    let rustup_home = paths.next().context("rustup home")?;
    ensure!(paths.next().is_none());
    for path in [&source, &cargo_home, &rustup_home] {
        directory(path)?;
    }
    ensure!(
        !cargo.starts_with(&source)
            && !cargo_home.starts_with(&source)
            && !source.starts_with(&cargo_home)
            && !rustup_home.starts_with(&source)
            && !source.starts_with(&rustup_home)
    );
    ensure!(cargo.file_name().is_some_and(|n| n == "cargo"));
    regular(&cargo)?;
    regular(&cargo.with_file_name("rustc"))?;
    for name in ["credentials", "credentials.toml", "config", "config.toml"] {
        ensure!(
            matches!(fs::symlink_metadata(cargo_home.join(name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        );
    }
    let guard = OwnerInterruptionGuard::install()?;
    let scratch = tempfile::tempdir_in("/tmp")?;
    let target = scratch.path().join("target");
    ensure!(
        matches!(fs::symlink_metadata(&target), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    );
    let runtime = env::current_exe()?.with_file_name("ai-cockpit");
    regular(&runtime)?;
    let path = env::join_paths([
        cargo.parent().context("pin")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let environment = vec![
        ("PATH".into(), path),
        ("HOME".into(), scratch.path().into()),
        ("TMPDIR".into(), scratch.path().into()),
        ("CARGO_HOME".into(), cargo_home.into()),
        ("RUSTUP_HOME".into(), rustup_home.into()),
        ("RUSTUP_AUTO_INSTALL".into(), "0".into()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
        ("CARGO_TARGET_DIR".into(), target.as_os_str().into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
    ];
    let mut all = true;
    for role in [Role::Workspace, Role::Observer] {
        let phase = if guard.signal().is_none() {
            run_role(
                role,
                &source,
                &cargo,
                &runtime,
                &target,
                scratch.path(),
                &environment,
                &guard,
            )
            .unwrap_or("withheld")
        } else {
            "withheld"
        };
        let passed = phase == "bounded_observer";
        all &= passed;
        role.terminal(phase, passed);
    }
    Ok(all)
}

fn main() {
    match run() {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(_) => {
            println!("x64_fix_withheld candidate={HEAD} stage=prepare formal=false cold=true");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn success(names: &[&str]) -> String {
        let n = names.len();
        format!(
            "running {n} {}\n{}\ntest result: ok. {n} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",
            if n == 1 { "test" } else { "tests" },
            names
                .iter()
                .map(|s| format!("test {s} ... ok"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    }

    #[test]
    fn original_argv_and_exact_roles_do_not_credit_partial_receipts() {
        let runtime = Path::new("/verified/ai-cockpit");
        let a = Role::Workspace.inputs(runtime).unwrap();
        let b = Role::Observer.inputs(runtime).unwrap();
        assert_eq!(a, WORKSPACE);
        assert_eq!(
            &b[2..6],
            [
                "--config",
                r#"target.x86_64-unknown-linux-gnu.runner=["/verified/ai-cockpit","__process-observer-test-runner"]"#,
                "--target",
                NATIVE
            ]
        );
        assert!(
            b[..2]
                .iter()
                .chain(&b[6..])
                .map(String::as_str)
                .eq(OBSERVER.iter().copied())
        );
        let workspace = success(&[CASE]);
        let observer = format!(
            "{}{}",
            success(&OBSERVER_CASES[..5]),
            success(&OBSERVER_CASES[5..])
        );
        assert!(Role::Workspace.check(&workspace, "done\n"));
        assert!(Role::Observer.check(&observer, "done\n"));
        assert!(!Role::Observer.check(&success(&OBSERVER_CASES[..5]), "done\n"));
        assert!(!Role::Observer.check(&observer.replace(OBSERVER_CASES[5], "foreign"), "done\n"));
        assert!(!Role::Observer.check(
            &observer.replace(OBSERVER_CASES[5], OBSERVER_CASES[0]),
            "done\n"
        ));
        assert!(!Role::Observer.check(&observer, "warning: actual warning\n"));
        assert!(!Role::Workspace.check(&workspace, "warning: actual warning\n"));
        assert!(!Role::Workspace.check(&workspace.replace(CASE, "foreign"), "done\n"));
    }
}
