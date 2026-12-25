use super::{read_capture, run_supervised_command_until};
use anyhow::{Context, Result, bail, ensure};
use cockpit_verification::{
    VerificationCommand, VerificationReceipt, VerificationReusePolicy, task_output_capture_paths,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[path = "mixed_governance_paired_contract.rs"]
mod contract;
pub(crate) use contract::Profile;
use contract::TARGET;

const WORKER_ENV: &str = "COCKPIT_MIXED_PUBLICATION_TEST_WORKER";
const CLI_ENV: &str = "COCKPIT_MIXED_PUBLICATION_TEST_CLI";
const ARCHIVE_CLI_ENV: &str = "COCKPIT_TEST_PROTECTED_ARCHIVE_SETTLEMENT_BINARY";
const COMPILE_NODE: &str = "mixed-governance-paired-compile";
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct PhaseStop {
    pub(crate) timed_out: bool,
    pub(crate) cleanup_uncertain: bool,
    pub(crate) interrupted: bool,
    phase: &'static str,
}

impl std::fmt::Display for PhaseStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "paired mixed governance phase {} stopped (timedOut={}, cleanupUncertain={}, interrupted={})",
            self.phase, self.timed_out, self.cleanup_uncertain, self.interrupted
        )
    }
}

impl std::error::Error for PhaseStop {}

#[derive(Debug)]
pub(crate) struct ConfirmedValidationFailure {
    pub(crate) phase: &'static str,
    source: anyhow::Error,
}

impl std::fmt::Display for ConfirmedValidationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "paired gate {} failed after confirmed process completion: {:#}",
            self.phase, self.source
        )
    }
}

impl std::error::Error for ConfirmedValidationFailure {}

fn confirmed_failure(phase: &'static str, source: anyhow::Error) -> anyhow::Error {
    ConfirmedValidationFailure { phase, source }.into()
}

fn stopped(receipt: &VerificationReceipt, phase: &'static str) -> Option<PhaseStop> {
    let timed_out = receipt
        .execution_records
        .iter()
        .any(|record| record.timed_out);
    let cleanup_uncertain = receipt
        .execution_records
        .iter()
        .any(|record| record.cleanup_uncertainty.is_some());
    let interrupted =
        cockpit_verification::composition::OwnerInterruptionGuard::received_signal().is_some();
    (timed_out || cleanup_uncertain || interrupted).then_some(PhaseStop {
        timed_out,
        cleanup_uncertain,
        interrupted,
        phase,
    })
}

pub(crate) fn selected(id: &str, argv: &[String]) -> Result<Option<Profile>> {
    Ok(contract::registration(id, argv)?)
}

pub(crate) fn run(
    profile: Profile,
    repository: &Path,
    capture: &Path,
    timeout: Duration,
) -> Result<VerificationReceipt> {
    run_until(profile, repository, capture, timeout, None)
}

pub(crate) fn run_until(
    profile: Profile,
    repository: &Path,
    capture: &Path,
    timeout: Duration,
    deadline: Option<Instant>,
) -> Result<VerificationReceipt> {
    run_until_with_cargo(profile, repository, capture, timeout, deadline, "cargo")
}

pub(crate) fn run_until_with_cargo(
    profile: Profile,
    repository: &Path,
    capture: &Path,
    timeout: Duration,
    deadline: Option<Instant>,
    cargo: &str,
) -> Result<VerificationReceipt> {
    let started = Instant::now();
    let timeout = deadline.map_or(timeout, |deadline| {
        timeout.min(deadline.saturating_duration_since(started))
    });
    remaining(started, timeout)?;
    let target = crate::local_repository_gates::resolve_target_output(
        repository,
        &repository.join("target/.cockpit-native-paired"),
    )?;
    fs::create_dir_all(&target)?;
    ensure!(
        target.canonicalize()? == target,
        "paired build target must be source-local"
    );
    let build_lock = target.join(".build-and-pin.lock");
    let lock = lock_build_and_pin(&build_lock, started, timeout)?;
    let pin = tempfile::Builder::new()
        .prefix(".native-gate-pair-")
        .tempdir_in(capture)?;
    let compile = VerificationCommand::new(
        COMPILE_NODE,
        cargo,
        [
            "test",
            "--locked",
            "--offline",
            "--no-run",
            "--message-format=json",
            "-p",
            "cockpit-repository",
            "--lib",
            "-p",
            "cockpit-cli",
            "--test",
            TARGET,
            "--target-dir",
            path_text(&target)?,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(repository)
    .with_nonreusable_timeout(remaining(started, timeout)?)
    .map_err(anyhow::Error::msg)?;
    let test_environment = super::registered_test_environment::for_cargo_tests_with_executable(
        &profile.command().map(str::to_owned).collect::<Vec<_>>(),
        Path::new(cargo),
    )?;
    let compile_capture = run_supervised_command_until(
        compile.with_environment(test_environment.clone()),
        pin.path(),
        deadline,
    )?;
    if let Some(stop) = stopped(&compile_capture, COMPILE_NODE) {
        if stop.cleanup_uncertain {
            let _retained_capture = pin.keep();
        }
        return Err(stop.into());
    }
    let (messages, _) = checked_output(&compile_capture, pin.path(), COMPILE_NODE)?;
    let files = artifacts(repository, &target, &messages)
        .map_err(|error| confirmed_failure("artifact_binding", error))?;
    let worker = pin_binary(&files[0], pin.path(), "cockpit-repository-worker")?;
    let cli = pin_binary(&files[2], pin.path(), "ai-cockpit")?;
    let (program, environment) = match profile {
        Profile::Mixed => {
            let adapter = pin_binary(&files[1], pin.path(), "mixed-governance-adapter")?;
            (
                adapter,
                vec![
                    (OsString::from(WORKER_ENV), worker.into_os_string()),
                    (OsString::from(CLI_ENV), cli.into_os_string()),
                ],
            )
        }
        Profile::ArchiveOutput => (
            worker,
            vec![(OsString::from(ARCHIVE_CLI_ENV), cli.into_os_string())],
        ),
    };
    lock.unlock()
        .context("release paired build and pin custody")?;
    drop(lock);
    let run = VerificationCommand::new(
        profile.id(),
        path_text(&program)?,
        profile.test_arguments().map(str::to_owned).collect(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(repository)
    .with_nonreusable_timeout(remaining(started, timeout)?)
    .map_err(anyhow::Error::msg)?
    .with_environment(test_environment.into_iter().chain(environment).collect());
    let receipt = run_supervised_command_until(run, capture, deadline)?;
    if let Some(stop) = stopped(&receipt, profile.id()) {
        if stop.cleanup_uncertain {
            let _retained_capture = pin.keep();
        }
        return Err(stop.into());
    }
    let (stdout, _) = checked_output(&receipt, capture, profile.id())?;
    remaining(started, timeout)?;
    check_exact_tests(profile, &stdout).map_err(|error| confirmed_failure("test_count", error))?;
    Ok(receipt)
}

fn lock_build_and_pin(path: &Path, started: Instant, timeout: Duration) -> Result<fs::File> {
    let exact_regular_path = || -> Result<()> {
        ensure!(
            fs::symlink_metadata(path)?.is_file() && path.canonicalize()? == path,
            "paired build lock must be a regular file in the exact target directory"
        );
        Ok(())
    };
    let options = || {
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true);
        options
    };
    let lock = match options().create_new(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            exact_regular_path()?;
            options().open(path)?
        }
        Err(error) => return Err(error.into()),
    };
    exact_regular_path()?;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) => {
                let delay = remaining(started, timeout)?.min(Duration::from_millis(25));
                if cockpit_verification::composition::OwnerInterruptionGuard::received_signal()
                    .is_some()
                {
                    return Err(PhaseStop {
                        timed_out: false,
                        cleanup_uncertain: false,
                        interrupted: true,
                        phase: "paired build custody",
                    }
                    .into());
                }
                std::thread::sleep(delay);
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

pub(crate) fn checked_output(
    receipt: &VerificationReceipt,
    directory: &Path,
    node: &str,
) -> Result<(String, String)> {
    let [record] = receipt.execution_records.as_slice() else {
        bail!("paired gate phase {node} lacks exactly one execution record");
    };
    ensure!(
        record.node_id == node
            && record.spawned
            && !record.timed_out
            && record.cleanup_uncertainty.is_none(),
        "paired gate phase {node} did not finish under confirmed supervision"
    );
    let capture = record
        .task_output_capture
        .as_ref()
        .context("paired gate phase capture missing")?;
    ensure!(
        capture.complete
            && capture.stdout.complete
            && capture.stderr.complete
            && capture.stdout.failure.is_none()
            && capture.stderr.failure.is_none()
            && capture.stdout.bytes_written <= CAPTURE_LIMIT
            && capture.stderr.bytes_written <= CAPTURE_LIMIT,
        "paired gate phase {node} lacks complete bounded output"
    );
    let (stdout, stderr) = task_output_capture_paths(directory, node);
    let stdout = String::from_utf8(read_capture(&stdout, &capture.stdout, CAPTURE_LIMIT)?)?;
    let stderr = String::from_utf8(read_capture(&stderr, &capture.stderr, CAPTURE_LIMIT)?)?;
    ensure!(
        record.passed && record.exit_code == Some(0),
        "paired gate phase {node} failed: {stderr}\n{stdout}"
    );
    ensure!(
        crate::no_warnings::warning_diagnostics(&format!("{stdout}\n{stderr}")).is_empty(),
        "paired gate phase {node} produced warning diagnostics"
    );
    Ok((stdout, stderr))
}

#[cfg(windows)]
fn cargo_reported_path_matches(reported: &Path, canonical: &Path) -> bool {
    reported == canonical
        || cockpit_git::canonical_windows_git_operand(canonical)
            .is_some_and(|native| Path::new(native.as_ref()) == reported)
}

#[cfg(not(windows))]
fn cargo_reported_path_matches(reported: &Path, canonical: &Path) -> bool {
    reported == canonical
}

fn artifacts(repository: &Path, target_root: &Path, messages: &str) -> Result<[PathBuf; 3]> {
    let expected = [
        (
            "cockpit_repository",
            "lib",
            true,
            "crates/cockpit-repository/src/lib.rs",
        ),
        (
            TARGET,
            "test",
            true,
            "crates/cockpit-cli/tests/mixed_governance_dispatch_fault.rs",
        ),
        ("ai-cockpit", "bin", false, "crates/cockpit-cli/src/main.rs"),
    ];
    let mut found = [None, None, None];
    let mut completed = false;
    for line in messages.lines().filter(|line| !line.is_empty()) {
        let event: Value =
            serde_json::from_str(line).context("decode paired Cargo artifact stream")?;
        match event["reason"].as_str() {
            Some("build-finished") => {
                ensure!(
                    !completed && event["success"] == true,
                    "paired build did not report a unique successful finish"
                );
                completed = true;
            }
            Some("compiler-message") => {
                ensure!(
                    event["message"]["level"] != "warning",
                    "paired compilation warning: {}",
                    event["message"]["rendered"]
                );
            }
            Some("compiler-artifact") => {
                ensure!(
                    !completed,
                    "paired Cargo artifacts appeared after build completion"
                );
                let Some(executable) = event["executable"].as_str() else {
                    continue;
                };
                for (index, (name, kind, test_profile, source)) in expected.iter().enumerate() {
                    if event["target"]["name"] == *name && event["profile"]["test"] == *test_profile
                    {
                        ensure!(
                            event["target"]["kind"] == serde_json::json!([kind]),
                            "unexpected target kind for {name}"
                        );
                        let source_path = source
                            .split('/')
                            .fold(repository.to_path_buf(), |path, component| {
                                path.join(component)
                            });
                        ensure!(
                            event["target"]["src_path"]
                                .as_str()
                                .map(Path::new)
                                .is_some_and(|reported| cargo_reported_path_matches(
                                    reported,
                                    &source_path
                                )),
                            "paired target {name} did not originate in this checkout"
                        );
                        ensure!(
                            found[index].is_none(),
                            "ambiguous paired Cargo artifact: {name}"
                        );
                        let executable = PathBuf::from(executable);
                        let canonical = executable.canonicalize()?;
                        ensure!(
                            canonical.starts_with(target_root)
                                && cargo_reported_path_matches(&executable, &canonical)
                                && fs::symlink_metadata(&executable)?.is_file(),
                            "paired artifact escaped the regular checkout target tree: {name}"
                        );
                        found[index] = Some(canonical);
                    }
                }
            }
            _ => {}
        }
    }
    ensure!(completed, "paired Cargo build completion is missing");
    let [Some(worker), Some(adapter), Some(cli)] = found else {
        bail!("paired Cargo build did not produce the exact worker, adapter and CLI");
    };
    ensure!(
        BTreeSet::from([&worker, &adapter, &cli]).len() == 3,
        "paired artifact identities are not distinct"
    );
    Ok([worker, adapter, cli])
}

fn pin_binary(source: &Path, private: &Path, name: &str) -> Result<PathBuf> {
    let destination = private.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        fs::copy(source, &destination)? > 0,
        "empty paired executable {name}"
    );
    Ok(destination)
}

fn check_exact_tests(profile: Profile, stdout: &str) -> Result<()> {
    for name in profile.tests() {
        let expected = format!("test {name} ... ok");
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "paired native gate did not report exact passing test {name}"
        );
    }
    let expected_count = profile.tests().len();
    let summary = format!("test result: ok. {expected_count} passed; 0 failed; 0 ignored;");
    ensure!(
        stdout
            .lines()
            .filter(|line| line.starts_with(&summary))
            .count()
            == 1,
        "paired native gate did not execute exactly {expected_count} successful tests"
    );
    Ok(())
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .context("paired gate requires a UTF-8 executable path")
}

fn remaining(started: Instant, timeout: Duration) -> Result<Duration> {
    timeout
        .checked_sub(started.elapsed())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| {
            PhaseStop {
                timed_out: true,
                cleanup_uncertain: false,
                interrupted: false,
                phase: "paired deadline",
            }
            .into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract::{ID, TESTS};
    use serde_json::json;

    #[test]
    fn paired_native_gate_rejects_wrong_gate_tuple_and_zero_execution() {
        let legacy = Profile::Mixed;
        let exact = legacy.command().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(selected(ID, &exact).unwrap(), Some(legacy));
        assert!(selected("foreign_gate", &exact).is_err());
        let mut ordinary = exact.clone();
        ordinary.pop();
        assert!(selected(ID, &ordinary).is_err());
        assert_eq!(selected("another_gate", &ordinary).unwrap(), None);
        assert!(
            check_exact_tests(legacy, "test result: ok. 0 passed; 0 failed; 0 ignored;").is_err()
        );
        let actual = format!(
            "test {} ... ok
test {} ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 1 filtered out; finished in 1.00s",
            TESTS[0], TESTS[1]
        );
        assert!(check_exact_tests(legacy, &actual).is_ok());
        assert!(check_exact_tests(legacy, &actual.replace(TESTS[1], TESTS[0])).is_err());
        let archive = Profile::ArchiveOutput;
        let archive_command = archive.command().map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(
            selected(archive.id(), &archive_command).unwrap(),
            Some(archive)
        );
        assert!(selected(archive.id(), &exact).is_err());
        assert!(selected(ID, &archive_command).is_err());
        assert!(selected("unknown", &archive_command).is_err());
        assert!(check_exact_tests(archive, &actual).is_err());
        let name = contract::ARCHIVE_TEST;
        let archive_success = format!(
            "test {name} ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 300 filtered out;"
        );
        assert!(check_exact_tests(archive, &archive_success).is_ok());
        assert!(
            check_exact_tests(archive, &archive_success.replace("1 passed", "0 passed")).is_err()
        );
    }

    #[test]
    fn shared_paired_build_lock_wait_is_bounded_before_artifact_access() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("paired.lock");
        let first = lock_build_and_pin(&path, Instant::now(), Duration::from_secs(1)).unwrap();
        let error =
            lock_build_and_pin(&path, Instant::now(), Duration::from_millis(10)).unwrap_err();
        let stop = error.downcast_ref::<PhaseStop>().unwrap();
        assert!(stop.timed_out);
        assert!(!stop.cleanup_uncertain);
        first.unlock().unwrap();
        let retry = lock_build_and_pin(&path, Instant::now(), Duration::from_secs(1)).unwrap();
        retry.unlock().unwrap();
    }

    #[test]
    fn paired_native_gate_rejects_ambiguous_and_foreign_artifact_messages() {
        let source = tempfile::tempdir().unwrap();
        let source = source.path().canonicalize().unwrap();
        let target = source.join("target");
        fs::create_dir(&target).unwrap();
        let mut messages = vec![];
        for (name, kind, profile, input) in [
            (
                "cockpit_repository",
                "lib",
                true,
                "crates/cockpit-repository/src/lib.rs",
            ),
            (
                TARGET,
                "test",
                true,
                "crates/cockpit-cli/tests/mixed_governance_dispatch_fault.rs",
            ),
            ("ai-cockpit", "bin", false, "crates/cockpit-cli/src/main.rs"),
        ] {
            let executable = target.join(name);
            fs::write(&executable, b"test-only synthetic artifact metadata").unwrap();
            let input = input
                .split('/')
                .fold(source.clone(), |path, component| path.join(component));
            fs::create_dir_all(input.parent().unwrap()).unwrap();
            fs::write(&input, b"test-only source").unwrap();
            #[cfg(windows)]
            let (executable, input) = (
                PathBuf::from(
                    cockpit_git::canonical_windows_git_operand(&executable)
                        .unwrap()
                        .as_ref(),
                ),
                PathBuf::from(
                    cockpit_git::canonical_windows_git_operand(&input)
                        .unwrap()
                        .as_ref(),
                ),
            );
            messages.push(json!({"reason":"compiler-artifact","executable":executable,
                "profile":{"test":profile},"target":{"name":name,"kind":[kind],"src_path":input}}));
        }
        let serialized = |events: &[Value]| {
            events
                .iter()
                .map(Value::to_string)
                .chain([json!({"reason":"build-finished","success":true}).to_string()])
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(artifacts(&source, &target, &serialized(&messages)).is_ok());
        let mut duplicate = messages.clone();
        duplicate.push(messages[0].clone());
        assert!(artifacts(&source, &target, &serialized(&duplicate)).is_err());
        let mut wrong_target = messages.clone();
        wrong_target[0]["target"]["kind"] = json!(["test"]);
        assert!(artifacts(&source, &target, &serialized(&wrong_target)).is_err());
        messages[1]["target"]["src_path"] = json!(
            "/synthetic-unrelated/crates/cockpit-cli/tests/mixed_governance_dispatch_fault.rs"
        );
        assert!(artifacts(&source, &target, &serialized(&messages)).is_err());
    }
}
