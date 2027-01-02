#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

#[cfg(target_os = "linux")]
#[path = "support/native_fixture.rs"]
mod native_fixture;

#[path = "common/coverage/local_test_environment.rs"]
mod local_test_environment;

#[path = "common/coverage/two_packages.rs"]
mod two_packages;

use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Child, Stdio};
use std::process::{Command, Output};
#[cfg(target_os = "linux")]
use std::thread;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn fixture_runtime() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    local_test_environment::isolate(&mut command);
    command.env_remove("CARGO_TARGET_DIR");
    command
}

#[test]
fn process_observer_fixture_child() {
    let Some(output_path) = std::env::var_os("PACKAGE_OBSERVER_FIXTURE_OUTPUT") else {
        return;
    };
    assert!(std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_TIMING").is_none());
    let lock_probe = std::env::var_os("PACKAGE_OBSERVER_FIXTURE_LOCK_MODE");
    if let Some(mode) = lock_probe.as_deref() {
        let lock_path = std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_LOCK")
            .expect("fixture observer lock path");
        let probe = OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock_path)
            .expect("open independent lock probe");
        match mode.to_str() {
            Some("shared") => {
                probe
                    .try_lock_shared()
                    .expect("shared peer must be admitted");
                probe.unlock().expect("release shared probe");
            }
            Some("exclusive") => assert!(
                matches!(
                    probe.try_lock_shared(),
                    Err(std::fs::TryLockError::WouldBlock)
                ),
                "shared peer must be refused while the observer holds an exclusive lock"
            ),
            _ => panic!("invalid fixture lock mode"),
        }
        assert!(
            matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "an exclusive peer must be refused while the observer holds the lock"
        );
    }
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let threads = std::env::var("RUST_TEST_THREADS").unwrap_or_else(|_| "<unset>".into());
    fs::write(output_path, format!("threads={threads}\n{arguments}\n"))
        .expect("write observer fixture result");
    if std::env::var_os("PACKAGE_OBSERVER_FIXTURE_FAILURE").is_some() {
        panic!("observer fixture failure");
    }
}

fn run_process_observer(
    hidden_entry: bool,
    target: &Path,
    lock: &Path,
    result: &Path,
    failure: bool,
) -> Output {
    let mut command = if hidden_entry {
        let mut command = fixture_runtime();
        command.arg("__process-observer-test-runner");
        command
    } else {
        Command::new(env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"))
    };
    command
        .arg(target)
        .args([
            "--nocapture",
            "--test-threads=8",
            "--exact",
            "process_observer_fixture_child",
        ])
        .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", lock)
        .env("RUST_TEST_THREADS", "7")
        .env("PACKAGE_OBSERVER_FIXTURE_OUTPUT", result);
    if failure {
        command.env("PACKAGE_OBSERVER_FIXTURE_FAILURE", "1");
    }
    command.output().expect("run process observer")
}

fn native_observer_command(target: &Path, lock: &Path, result: &Path) -> Command {
    let mut command = fixture_runtime();
    command
        .arg("__process-observer-test-runner")
        .arg(target)
        .args([
            "--nocapture",
            "--test-threads=8",
            "--exact",
            "process_observer_fixture_child",
        ])
        .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", lock)
        .env("RUST_TEST_THREADS", "7")
        .env("PACKAGE_OBSERVER_FIXTURE_OUTPUT", result);
    command
}

fn normalize_fixture_test_duration(output: &[u8]) -> Vec<u8> {
    const RESULT: &[u8] = b"test result: ";
    const FINISHED: &[u8] = b"; finished in ";
    let mut normalized = Vec::with_capacity(output.len());
    for line in output.split_inclusive(|byte| *byte == b'\n') {
        if line.starts_with(RESULT)
            && let Some(start) = line
                .windows(FINISHED.len())
                .rposition(|part| part == FINISHED)
        {
            let end = start + FINISHED.len();
            let (duration, newline) = if let Some(duration) = line[end..].strip_suffix(b"\n") {
                (duration, &b"\n"[..])
            } else {
                (&line[end..], &b""[..])
            };
            if let Some(value) = duration.strip_suffix(b"s")
                && let Some(point) = value.iter().position(|byte| *byte == b'.')
                && point > 0
                && point + 1 < value.len()
                && value[..point].iter().all(u8::is_ascii_digit)
                && value[point + 1..].iter().all(u8::is_ascii_digit)
            {
                normalized.extend_from_slice(&line[..end]);
                normalized.extend_from_slice(b"<duration>s");
                normalized.extend_from_slice(newline);
                continue;
            }
        }
        normalized.extend_from_slice(line);
    }
    normalized
}

#[test]
fn observer_fixture_only_normalizes_the_libtest_summary_duration() {
    let baseline =
        b"diagnostic; finished in 1.23s\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
    let different_duration =
        b"diagnostic; finished in 1.23s\ntest result: ok. 1 passed; 0 failed; finished in 0.99s\n";
    let different_result = b"diagnostic; finished in 1.23s\ntest result: FAILED. 0 passed; 1 failed; finished in 0.00s\n";
    let different_diagnostic =
        b"diagnostic; finished in 0.42s\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
    assert_eq!(
        normalize_fixture_test_duration(baseline),
        normalize_fixture_test_duration(different_duration)
    );
    assert_ne!(
        normalize_fixture_test_duration(baseline),
        normalize_fixture_test_duration(different_result)
    );
    assert_ne!(
        normalize_fixture_test_duration(baseline),
        normalize_fixture_test_duration(different_diagnostic)
    );
    assert_eq!(
        normalize_fixture_test_duration(b"test result: ok; finished in 0.invalids\n"),
        b"test result: ok; finished in 0.invalids\n"
    );
}

fn normalize_fixture_process_id(output: &[u8]) -> Vec<u8> {
    let output = String::from_utf8_lossy(output);
    let marker = "thread 'process_observer_fixture_child' (";
    let Some(start) = output.find(marker) else {
        return output.into_owned().into_bytes();
    };
    let process_id_start = start + marker.len();
    let Some(relative_end) = output[process_id_start..].find(')') else {
        return output.into_owned().into_bytes();
    };
    let process_id_end = process_id_start + relative_end;
    if !output[process_id_start..process_id_end]
        .chars()
        .all(|character| character.is_ascii_digit())
    {
        return output.into_owned().into_bytes();
    }
    format!(
        "{}<pid>{}",
        &output[..process_id_start],
        &output[process_id_end..]
    )
    .into_bytes()
}

#[test]
fn native_process_observer_matches_standalone_arguments_and_failure_output() {
    let temporary = tempfile::tempdir().expect("observer fixture directory");
    let target = temporary.path().join("composition-fixture");
    isolated_executable_copy::copy(
        std::env::current_exe().expect("test executable"),
        &target,
        std::time::Duration::from_secs(120),
    )
    .expect("copy observer fixture executable");
    let lock = temporary.path().join("observer.lock");
    let standalone_result = temporary.path().join("standalone.result");
    let native_result = temporary.path().join("native.result");
    let standalone = run_process_observer(false, &target, &lock, &standalone_result, false);
    let native = run_process_observer(true, &target, &lock, &native_result, false);
    assert_eq!(native.status.code(), standalone.status.code());
    assert_eq!(
        normalize_fixture_test_duration(&native.stdout),
        normalize_fixture_test_duration(&standalone.stdout)
    );
    assert_eq!(
        normalize_fixture_process_id(&native.stderr),
        normalize_fixture_process_id(&standalone.stderr)
    );
    assert_eq!(
        fs::read(&native_result).expect("native observer result"),
        fs::read(&standalone_result).expect("standalone observer result")
    );
    let invocation = String::from_utf8(fs::read(&native_result).expect("native result bytes"))
        .expect("native result UTF-8");
    assert!(invocation.starts_with("threads=1\n--test-threads=1\n"));
    assert!(!invocation.contains("--test-threads=8"));
    let standalone = run_process_observer(false, &target, &lock, &standalone_result, true);
    let native = run_process_observer(true, &target, &lock, &native_result, true);
    assert_eq!(native.status.code(), standalone.status.code());
    assert_eq!(
        normalize_fixture_test_duration(&native.stdout),
        normalize_fixture_test_duration(&standalone.stdout)
    );
    assert_eq!(
        normalize_fixture_process_id(&native.stderr),
        normalize_fixture_process_id(&standalone.stderr)
    );
    assert_eq!(native.status.code(), Some(101));
}

#[test]
fn native_process_observer_matches_standalone_ordinary_target() {
    let temporary = tempfile::tempdir().expect("observer fixture directory");
    let target = temporary.path().join("ordinary-fixture");
    isolated_executable_copy::copy(
        std::env::current_exe().expect("test executable"),
        &target,
        std::time::Duration::from_secs(120),
    )
    .expect("copy observer fixture executable");
    let lock = temporary.path().join("observer.lock");
    let standalone_result = temporary.path().join("standalone.result");
    let native_result = temporary.path().join("native.result");
    let standalone = run_process_observer(false, &target, &lock, &standalone_result, false);
    let native = run_process_observer(true, &target, &lock, &native_result, false);
    assert_eq!(native.status.code(), standalone.status.code());
    assert_eq!(
        normalize_fixture_test_duration(&native.stdout),
        normalize_fixture_test_duration(&standalone.stdout)
    );
    assert_eq!(native.stderr, standalone.stderr);
    assert_eq!(
        fs::read(&native_result).expect("native observer result"),
        fs::read(&standalone_result).expect("standalone observer result")
    );
    let invocation = String::from_utf8(fs::read(&native_result).expect("native result bytes"))
        .expect("native result UTF-8");
    assert!(invocation.starts_with("threads=7\n--nocapture\n--test-threads=8\n"));
}

#[test]
fn native_process_observer_matches_standalone_missing_target_error() {
    let standalone = Command::new(env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"))
        .output()
        .expect("run standalone observer without a target");
    let native = fixture_runtime()
        .arg("__process-observer-test-runner")
        .output()
        .expect("run native observer without a target");
    assert_eq!(native.status.code(), standalone.status.code());
    assert_eq!(native.stdout, standalone.stdout);
    assert_eq!(native.stderr, standalone.stderr);
}

#[test]
fn native_process_observer_matches_standalone_spawn_error() {
    let temporary = tempfile::tempdir().expect("observer fixture directory");
    let target = temporary.path().join("missing-target");
    let lock = temporary.path().join("observer.lock");
    let result = temporary.path().join("result");
    let standalone = Command::new(env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"))
        .arg(&target)
        .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
        .output()
        .expect("run standalone observer with a missing target");
    let native = native_observer_command(&target, &lock, &result)
        .output()
        .expect("run native observer with a missing target");
    assert_eq!(native.status.code(), standalone.status.code());
    assert_eq!(native.stdout, standalone.stdout);
    assert_eq!(native.stderr, standalone.stderr);
    assert_eq!(native.status.code(), Some(69));
}

#[test]
fn native_process_observer_uses_shared_and_exclusive_file_locks() {
    let temporary = tempfile::tempdir().expect("observer fixture directory");
    let lock = temporary.path().join("observer.lock");
    for (executable, mode) in [
        ("ordinary-fixture", "shared"),
        ("composition-fixture", "exclusive"),
    ] {
        let target = temporary.path().join(executable);
        isolated_executable_copy::copy(
            std::env::current_exe().expect("test executable"),
            &target,
            std::time::Duration::from_secs(120),
        )
        .expect("copy observer fixture executable");
        let result = temporary.path().join(format!("{mode}.result"));
        let output = native_observer_command(&target, &lock, &result)
            .env("AI_COCKPIT_GATE_STAGE", "release")
            .env_remove("AI_COCKPIT_PROCESS_OBSERVER_TIMING")
            .env("PACKAGE_OBSERVER_FIXTURE_LOCK_MODE", mode)
            .output()
            .expect("run observer and probe the held file lock");
        assert!(output.status.success(), "{output:?}");
        assert!(result.exists(), "{mode} lock probe did not run");
        if mode == "exclusive" {
            assert_eq!(
                String::from_utf8_lossy(&output.stderr),
                "serializing process-observer test target: composition-fixture\n"
            );
        }
    }
}

#[test]
fn release_observer_timing_is_explicit_and_does_not_leak_to_test_children() {
    let temporary = tempfile::tempdir().expect("observer fixture directory");
    let target = temporary.path().join("composition-fixture");
    isolated_executable_copy::copy(
        std::env::current_exe().expect("test executable"),
        &target,
        std::time::Duration::from_secs(120),
    )
    .expect("copy observer fixture executable");
    let lock = temporary.path().join("observer.lock");
    let result = temporary.path().join("timed.result");
    let output = native_observer_command(&target, &lock, &result)
        .env("AI_COCKPIT_GATE_STAGE", "release")
        .env("AI_COCKPIT_PROCESS_OBSERVER_TIMING", "1")
        .env("PACKAGE_OBSERVER_FIXTURE_LOCK_MODE", "exclusive")
        .output()
        .expect("run explicitly timed observer");
    assert!(output.status.success(), "{output:?}");
    assert!(result.exists(), "timed child did not run");
    let stderr = std::str::from_utf8(&output.stderr).expect("observer stderr");
    let mut lines = stderr.lines();
    assert_eq!(
        lines.next(),
        Some("serializing process-observer test target: composition-fixture")
    );
    assert_eq!(lines.next(), Some("COCKPIT_OBSERVER_LOCK:begin"));
    let elapsed = lines
        .next()
        .expect("lock result")
        .strip_prefix("COCKPIT_OBSERVER_LOCK:acquired:")
        .expect("lock acquisition");
    assert!(elapsed.parse::<u128>().is_ok(), "{stderr}");
    assert_eq!(lines.next(), None, "{stderr}");
}

fn development_fixture() -> (TempDir, PathBuf, PathBuf) {
    let temporary = tempfile::tempdir().expect("temporary fixture");
    let repository = temporary.path().join("repository");
    fs::create_dir_all(&repository).expect("create workspace fixture");
    two_packages::create(&repository);
    let impact = repository.join("impact.json");
    fs::write(
        &impact,
        "{\"mode\":\"incremental\",\"changedPaths\":[{\"path\":\"alpha/src/lib.rs\",\"kind\":\"modified\"}],\"receiptDigest\":\"sha256:synthetic-impact-receipt\"}\n",
    )
    .expect("impact receipt");
    let plan = repository.join("plan.json");
    let planner = native_development_consumer(&repository, None, &plan);
    assert!(planner.status.success(), "{planner:?}");
    (temporary, repository, plan)
}

#[test]
fn development_consumer_runs_selected_packages_with_rust_runner() {
    let (_temporary, repository, plan) = development_fixture();
    let report = repository.join("development-report.json");
    let output = native_development_consumer(&repository, Some(&plan), &report);
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    let result: Value = serde_json::from_slice(&fs::read(report).expect("development report"))
        .expect("development JSON");
    assert_eq!(result["state"], "partial");
    assert_eq!(result["complete"], false);
    assert_eq!(result["planned"], serde_json::json!(["alpha"]));
    assert_eq!(result["executed"], serde_json::json!(["alpha"]));
    assert_eq!(result["omitted"], serde_json::json!(["beta"]));
    let canonical: Value = serde_json::from_slice(
        &fs::read(repository.join("development-report.canonical.json")).expect("canonical report"),
    )
    .expect("canonical JSON");
    assert_eq!(canonical["state"], "passed");
    assert_eq!(canonical["planned"], serde_json::json!(["alpha"]));
    assert_eq!(canonical["executed"], serde_json::json!(["alpha"]));
    assert_eq!(canonical["groups"][0]["id"], "alpha/lib/alpha");
    assert_eq!(canonical["groups"][0]["args"], serde_json::json!(["--lib"]));
    assert_eq!(canonical["groups"][0]["state"], "passed");
    assert!(
        canonical["metadataDigest"]
            .as_str()
            .unwrap_or_default()
            .starts_with("sha256:")
    );
}

fn cargo_workspace(test_body: &str, build_script: Option<&str>) -> (TempDir, PathBuf, PathBuf) {
    let temporary = tempfile::tempdir().expect("temporary Cargo fixture");
    let repository = temporary.path().join("cargo-repository");
    fs::create_dir_all(&repository).expect("create Cargo fixture repository");
    let repository = repository
        .canonicalize()
        .expect("canonical Cargo fixture repository");
    fs::write(
        repository.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"alpha\"]\n",
    )
    .expect("workspace manifest");
    let package = repository.join("alpha");
    fs::create_dir_all(package.join("src")).expect("package source directory");
    let build_key = if build_script.is_some() {
        "build = \"build.rs\"\n"
    } else {
        ""
    };
    fs::write(
        package.join("Cargo.toml"),
        format!(
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{build_key}"
        ),
    )
    .expect("package manifest");
    fs::write(package.join("src/lib.rs"), test_body).expect("package source");
    if let Some(build_script) = build_script {
        fs::write(package.join("build.rs"), build_script).expect("build script");
    }
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .env_remove("CARGO_TARGET_DIR")
        .current_dir(&repository)
        .output()
        .expect("generate fixture lockfile");
    assert!(
        lock.status.success(),
        "{}",
        String::from_utf8_lossy(&lock.stderr)
    );
    let metadata = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .env_remove("CARGO_TARGET_DIR")
        .current_dir(&repository)
        .output()
        .expect("read fixture metadata");
    assert!(
        metadata.status.success(),
        "{}",
        String::from_utf8_lossy(&metadata.stderr)
    );
    let metadata_path = repository.join("metadata.json");
    fs::write(&metadata_path, metadata.stdout).expect("save fixture metadata");
    (temporary, repository, metadata_path)
}

fn mixed_target_workspace() -> (TempDir, PathBuf) {
    let (temporary, repository, _) = cargo_workspace(
        "#![doc = \"```rust\\nassert_eq!(alpha::marker(), 7);\\n```\"]\npub fn marker() -> u8 { 7 }\n#[cfg(test)] mod tests { #[test] fn library_passes() { assert_eq!(super::marker(), 7); } }\n",
        None,
    );
    fs::write(
        repository.join("alpha/src/main.rs"),
        "fn main() { assert_eq!(alpha::marker(), 7); }\n",
    )
    .expect("binary source");
    fs::create_dir_all(repository.join("alpha/tests")).expect("integration test directory");
    fs::write(
        repository.join("alpha/tests/integration.rs"),
        "#[test] fn integration_passes() { assert_eq!(alpha::marker(), 7); }\n",
    )
    .expect("integration test source");
    (temporary, repository)
}

fn direct_runner(
    repository: &::std::path::Path,
    metadata: &Path,
    report: &Path,
    timeout: Option<&str>,
) -> Output {
    direct_runner_command(repository, metadata, report, timeout)
        .output()
        .expect("run Rust package runner")
}

fn direct_runner_command(
    repository: &::std::path::Path,
    metadata: &Path,
    report: &Path,
    timeout: Option<&str>,
) -> Command {
    let mut command = fixture_runtime();
    command.args([
        "__workspace-package-tests",
        "--repo",
        repository.to_str().expect("repository path"),
        "--metadata",
        metadata.to_str().expect("metadata path"),
        "--report",
        report.to_str().expect("report path"),
    ]);
    command.env("CARGO_TARGET_DIR", repository.join("target"));
    if let Some(timeout) = timeout {
        command.env("WORKSPACE_TEST_TIMEOUT_SECONDS", timeout);
    }
    command
}

#[cfg(target_os = "linux")]
fn direct_runner_with_cargo(
    repository: &Path,
    metadata: &Path,
    report: &Path,
    cargo: &Path,
    mode: &str,
) -> Output {
    let mut command = fixture_runtime();
    command.args([
        "__workspace-package-tests",
        "--repo",
        repository.to_str().expect("repository path"),
        "--metadata",
        metadata.to_str().expect("metadata path"),
        "--report",
        report.to_str().expect("report path"),
        "--cargo",
        cargo.to_str().expect("fake Cargo path"),
    ]);
    command
        .env("PACKAGE_RUNNER_METADATA_PATH", metadata)
        .env("PACKAGE_RUNNER_FAKE_MODE", mode);
    command
        .output()
        .expect("run Rust package runner with fake Cargo")
}

#[cfg(target_os = "linux")]
fn compile_diagnostic_cargo_probe(repository: &Path) -> PathBuf {
    let probe = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/common/coverage/native_diagnostic_cargo_probe.rs");
    let executable = repository.join("diagnostic-cargo-probe");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compilation = Command::new(rustc)
        .arg("--edition=2024")
        .arg(probe)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile diagnostic Cargo probe");
    assert!(compilation.status.success(), "{compilation:?}");
    executable
}

#[cfg(target_os = "linux")]
#[test]
fn native_package_runner_scans_complete_captured_output_and_preserves_exit_status() {
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        None,
    );
    let cargo = compile_diagnostic_cargo_probe(&repository);

    let late_report = repository.join("late-warning-report.json");
    let late =
        direct_runner_with_cargo(&repository, &metadata, &late_report, &cargo, "late-warning");
    assert_eq!(late.status.code(), Some(1));
    let late_result: Value =
        serde_json::from_slice(&fs::read(late_report).expect("late warning report"))
            .expect("late warning JSON");
    assert_eq!(late_result["state"], "failed");
    assert!(
        late_result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("late synthetic diagnostic")
    );

    let late_stderr_report = repository.join("late-stderr-warning-report.json");
    let late_stderr = direct_runner_with_cargo(
        &repository,
        &metadata,
        &late_stderr_report,
        &cargo,
        "late-stderr-warning",
    );
    assert_eq!(late_stderr.status.code(), Some(1));
    let late_stderr_result: Value =
        serde_json::from_slice(&fs::read(late_stderr_report).expect("late stderr warning report"))
            .expect("late stderr warning JSON");
    assert!(
        late_stderr_result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("late synthetic stderr diagnostic")
    );

    let chunk_report = repository.join("chunk-warning-report.json");
    let chunk = direct_runner_with_cargo(
        &repository,
        &metadata,
        &chunk_report,
        &cargo,
        "chunk-warning",
    );
    assert_eq!(chunk.status.code(), Some(1));
    let chunk_result: Value =
        serde_json::from_slice(&fs::read(chunk_report).expect("chunk warning report"))
            .expect("chunk warning JSON");
    assert!(
        chunk_result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("chunk boundary synthetic diagnostic")
    );

    let clean_report = repository.join("clean-large-report.json");
    let clean =
        direct_runner_with_cargo(&repository, &metadata, &clean_report, &cargo, "clean-large");
    assert_eq!(clean.status.code(), Some(0));
    let clean_result: Value =
        serde_json::from_slice(&fs::read(clean_report).expect("clean large report"))
            .expect("clean large JSON");
    assert_eq!(clean_result["state"], "passed");

    let nonzero_report = repository.join("nonzero-report.json");
    let nonzero =
        direct_runner_with_cargo(&repository, &metadata, &nonzero_report, &cargo, "nonzero");
    assert_eq!(nonzero.status.code(), Some(1));
    let nonzero_result: Value =
        serde_json::from_slice(&fs::read(nonzero_report).expect("nonzero report"))
            .expect("nonzero JSON");
    assert_eq!(nonzero_result["state"], "failed");
    assert_eq!(nonzero_result["failedExitCode"], 7);
}

fn full_runner(repository: &Path, report: &Path, cargo: Option<&Path>) -> Output {
    full_runner_command(repository, report, cargo)
        .output()
        .expect("run full Rust package runner")
}

fn full_runner_command(repository: &Path, report: &Path, cargo: Option<&Path>) -> Command {
    let mut command = fixture_runtime();
    command.args([
        "__workspace-package-tests",
        "--repo",
        repository.to_str().expect("repository path"),
        "--report",
        report.to_str().expect("report path"),
    ]);
    command.env("CARGO_TARGET_DIR", repository.join("target"));
    if let Some(cargo) = cargo {
        command.arg("--cargo").arg(cargo);
    }
    command
}

#[cfg(target_os = "linux")]
fn prepare_native_observer(repository: &Path) {
    let (_, runner) = host_runner_binding(repository);
    fs::create_dir_all(Path::new(&runner).parent().unwrap()).unwrap();
    isolated_executable_copy::copy(
        env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"),
        runner,
        std::time::Duration::from_secs(120),
    )
    .unwrap();
}

#[cfg(target_os = "linux")]
fn host_runner_binding(repository: &Path) -> (String, String) {
    let output = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("query host target for runner config");
    assert!(output.status.success());
    let host = String::from_utf8(output.stdout)
        .expect("host target output")
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .expect("host target");
    let variable = format!(
        "CARGO_TARGET_{}_RUNNER",
        host.replace('-', "_").to_ascii_uppercase()
    );
    let runner = repository
        .join("target/release/cockpit-process-observer-test-runner")
        .to_str()
        .expect("fixed process observer path")
        .to_string();
    (variable, runner)
}

#[cfg(target_os = "linux")]
fn trusted_observer_digest() -> String {
    cockpit_release::manifest::sha256_file(Path::new(env!(
        "CARGO_BIN_EXE_cockpit-process-observer-test-runner"
    )))
    .expect("digest of the independently built process observer")
}

#[cfg(target_os = "linux")]
fn run_native_package_runner(
    repository: &Path,
    report: &Path,
    cargo_home: &Path,
    marker: &Path,
    receipt: Option<&Path>,
    orchestration: Option<&Path>,
) -> Output {
    native_package_runner_command(
        repository,
        report,
        cargo_home,
        marker,
        receipt,
        orchestration,
    )
    .output()
    .expect("run Rust package coverage")
}

#[cfg(target_os = "linux")]
fn native_package_runner_command(
    repository: &Path,
    report: &Path,
    cargo_home: &Path,
    marker: &Path,
    receipt: Option<&Path>,
    orchestration: Option<&Path>,
) -> Command {
    let (runner_variable, runner) = host_runner_binding(repository);
    let mut command = fixture_runtime();
    command
        .args([
            "__workspace-package-tests",
            "--repo",
            repository.to_str().expect("repository path"),
            "--report",
            report.to_str().expect("native report path"),
        ])
        .env("CARGO_HOME", cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PACKAGE_RUNNER_BUILD_MARKER", marker)
        .env(runner_variable, runner)
        .env(
            "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
            trusted_observer_digest(),
        );
    if let Some(receipt) = receipt {
        command
            .env("AI_COCKPIT_VERIFICATION_RECEIPT", receipt)
            .env("AI_COCKPIT_RUNTIME_BIN", env!("CARGO_BIN_EXE_ai-cockpit"))
            .env("AI_COCKPIT_VERIFICATION_REPOSITORY", repository);
    }
    if let Some(orchestration) = orchestration {
        command.env("AI_COCKPIT_VERIFICATION_ORCHESTRATION", orchestration);
    }
    command
}

#[cfg(target_os = "linux")]
fn runner_parity_workspace() -> (TempDir, PathBuf, PathBuf) {
    let build_script = "fn main() { println!(\"cargo:rerun-if-env-changed=PACKAGE_RUNNER_BUILD_MARKER\"); if let Ok(path) = std::env::var(\"PACKAGE_RUNNER_BUILD_MARKER\") { std::fs::write(path, b\"started\").unwrap(); } }\n";
    let (temporary, repository, _) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        Some(build_script),
    );
    let marker = temporary.path().join("build-marker");
    (temporary, repository, marker)
}

#[cfg(target_os = "linux")]
fn write_cargo_home(repository: &Path) -> PathBuf {
    let cargo_home = repository.join("isolated-cargo-home");
    fs::create_dir_all(&cargo_home).expect("create isolated Cargo home");
    cargo_home
}

#[cfg(target_os = "linux")]
fn write_host_runner_config(repository: &Path, selector: &str, runner: &str) {
    let cargo_config = repository.join(".cargo/config.toml");
    fs::create_dir_all(cargo_config.parent().expect("Cargo config parent"))
        .expect("create Cargo config directory");
    fs::write(
        cargo_config,
        format!("[target.'{selector}']\nrunner = {runner:?}\n"),
    )
    .expect("write synthetic Cargo runner config");
}

#[cfg(target_os = "linux")]
fn assert_no_package_launch(output: &Output, report: &Path, marker: &Path) {
    assert!(!output.status.success());
    assert!(!marker.exists(), "Cargo build script ran before rejection");
    let result: Value = serde_json::from_slice(&fs::read(report).expect("runner report"))
        .expect("runner report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["executed"], serde_json::json!([]));
}

#[cfg(target_os = "linux")]
fn assert_failure_diagnostic(report: &Path, expected: &str) {
    let value: Value = serde_json::from_slice(&fs::read(report).expect("runner report"))
        .expect("runner report JSON");
    let diagnostic = value["failureDiagnosticTail"].as_str().unwrap_or_default();
    assert!(
        diagnostic.contains(expected),
        "expected {expected:?} in {diagnostic:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_requires_the_exact_cold_host_observer() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let (runner_variable, configured_runner) = host_runner_binding(&repository);
    let host_output = Command::new("rustc").arg("-vV").output().unwrap();
    let host_info = String::from_utf8(host_output.stdout).unwrap();
    let host = host_info
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    write_host_runner_config(&repository, host, &configured_runner);
    let native_report = repository.join("native.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_eq!(native.status.code(), Some(0));
    assert!(native.status.success(), "{runner_variable}: {native:?}");
    let native: Value = serde_json::from_slice(&fs::read(native_report).unwrap()).unwrap();
    assert_eq!(native["state"], "passed");
    assert_eq!(native["planned"], json!(["alpha"]));
    assert_eq!(native["executed"], json!(["alpha"]));
    assert_eq!(native["omitted"], json!([]));
    assert_eq!(native["complete"], true);
    assert_eq!(native["coverage"], "workspace_complete");
    fs::remove_file(&marker).unwrap();
    fs::remove_file(&configured_runner).unwrap();
    let stale_report = repository.join("stale-observer.json");
    let stale =
        run_native_package_runner(&repository, &stale_report, &cargo_home, &marker, None, None);
    assert_no_package_launch(&stale, &stale_report, &marker);
    assert_failure_diagnostic(&stale_report, "resolve pinned process observer");

    let rogue = repository.join("rogue-observer");
    isolated_executable_copy::copy(
        env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"),
        &rogue,
        std::time::Duration::from_secs(120),
    )
    .unwrap();
    std::os::unix::fs::symlink(&rogue, &configured_runner).unwrap();
    let symlink_report = repository.join("symlink-observer.json");
    let symlinked = run_native_package_runner(
        &repository,
        &symlink_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&symlinked, &symlink_report, &marker);
    assert_failure_diagnostic(
        &symlink_report,
        "pinned process observer path is not canonical",
    );

    fs::remove_file(&configured_runner).unwrap();
    fs::copy(&rogue, &configured_runner).unwrap();
    OpenOptions::new()
        .append(true)
        .open(&configured_runner)
        .and_then(|mut file| std::io::Write::write_all(&mut file, b"changed bytes"))
        .unwrap();
    let tampered_report = repository.join("tampered-observer.json");
    let tampered = run_native_package_runner(
        &repository,
        &tampered_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&tampered, &tampered_report, &marker);
    assert_failure_diagnostic(&tampered_report, "pinned process observer digest or size");
}

#[cfg(target_os = "linux")]
#[test]
fn native_coverage_rejects_foreign_host_runner_from_environment() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let (runner_variable, _) = host_runner_binding(&repository);

    for trusted_digest in [true, false] {
        let report = repository.join(format!("target/foreign-runner-{trusted_digest}.json"));
        let mut command =
            native_package_runner_command(&repository, &report, &cargo_home, &marker, None, None);
        command.env(&runner_variable, "/synthetic/foreign-runner");
        if !trusted_digest {
            command.env_remove("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256");
        }
        let output = command
            .output()
            .expect("run native package gate with foreign runner");
        assert_no_package_launch(&output, &report, &marker);
        assert_failure_diagnostic(&report, "safe process-observer isolation");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_rejects_host_runner_from_nested_cargo_include() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let include_root = repository.join(".cargo");
    fs::create_dir_all(&include_root).expect("create fixture Cargo config directory");
    fs::write(
        include_root.join("config.toml"),
        "include = [\"nested/runner.toml\"]\n",
    )
    .expect("write Cargo include config");
    fs::create_dir_all(include_root.join("nested")).expect("create nested config directory");
    fs::write(
        include_root.join("nested/runner.toml"),
        "[target.'cfg(target_os = \"linux\")']\nrunner = \"/synthetic/foreign-runner\"\n",
    )
    .expect("write included host runner config");
    let native_report = repository.join("target/native-include-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&native, &native_report, &marker);
    let value: Value = serde_json::from_slice(&fs::read(&native_report).expect("runner report"))
        .expect("runner report JSON");
    assert_eq!(value["failurePhase"], "runner_setup");
    assert_failure_diagnostic(&native_report, "configured Cargo target runner");
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_ignores_nonmatching_cfg_runner() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    write_host_runner_config(
        &repository,
        "cfg(target_os = \"windows\")",
        "/synthetic/foreign-runner",
    );
    let native_report = repository.join("target/native-nonmatching-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert!(
        native.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&native.stdout),
        String::from_utf8_lossy(&native.stderr)
    );
    assert!(
        marker.exists(),
        "the native runner must execute the fixture"
    );
    let native: Value = serde_json::from_slice(&fs::read(native_report).expect("native report"))
        .expect("native report JSON");
    assert_eq!(native["state"], "passed");
    assert_eq!(native["planned"], json!(["alpha"]));
    assert_eq!(native["executed"], json!(["alpha"]));
    assert_eq!(native["omitted"], json!([]));
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_checks_cargo_home_config_after_project_config() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let safe_runner = repository
        .join("target/release/cockpit-process-observer-test-runner")
        .to_str()
        .expect("fixed observer path")
        .to_string();
    write_host_runner_config(&repository, "cfg(target_os = \"linux\")", &safe_runner);
    fs::write(
        cargo_home.join("config.toml"),
        format!(
            "[target.'cfg(target_os = \"linux\")']\nrunner = {:?}\n",
            "/synthetic/foreign-runner"
        ),
    )
    .expect("write lower-priority Cargo home config");
    let native_report = repository.join("target/native-home-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&native, &native_report, &marker);
    assert_failure_diagnostic(&native_report, "configured Cargo target runner");
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_fails_closed_for_malformed_cargo_runner_config() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let cargo_config = repository.join(".cargo/config.toml");
    fs::create_dir_all(cargo_config.parent().expect("Cargo config parent"))
        .expect("create Cargo config directory");
    fs::write(
        &cargo_config,
        "[target.'cfg(not(target_os = \"linux\", target_arch = \"x86_64\"))']\nrunner = \"/synthetic/foreign-runner\"\n",
    )
    .expect("write malformed cfg selector");
    let native_report = repository.join("target/native-malformed-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&native, &native_report, &marker);
    assert_failure_diagnostic(&native_report, "cannot resolve Cargo runner selector");
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_rejects_missing_required_cargo_include() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let cargo_config = repository.join(".cargo/config.toml");
    fs::create_dir_all(cargo_config.parent().expect("Cargo config parent"))
        .expect("create Cargo config directory");
    fs::write(&cargo_config, "include = [\"missing/required.toml\"]\n")
        .expect("write missing required Cargo include");
    let native_report = repository.join("target/native-missing-include-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_no_package_launch(&native, &native_report, &marker);
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_allows_missing_optional_cargo_include() {
    let (_temporary, repository, marker) = runner_parity_workspace();
    let cargo_home = write_cargo_home(&repository);
    prepare_native_observer(&repository);
    let cargo_config = repository.join(".cargo/config.toml");
    fs::create_dir_all(cargo_config.parent().expect("Cargo config parent"))
        .expect("create Cargo config directory");
    fs::write(
        &cargo_config,
        "include = [{ path = \"missing/optional.toml\", optional = true }]\n",
    )
    .expect("write optional Cargo include");
    let native_report = repository.join("target/native-optional-include-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert!(
        native.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&native.stdout),
        String::from_utf8_lossy(&native.stderr)
    );
    let native: Value = serde_json::from_slice(&fs::read(native_report).expect("native report"))
        .expect("native report JSON");
    assert_eq!(native["state"], "passed");
    assert_eq!(native["planned"], json!(["alpha"]));
    assert_eq!(native["executed"], json!(["alpha"]));
    assert_eq!(native["omitted"], json!([]));
    assert!(marker.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn hosted_receipt_rejections_fail_closed_without_launching_package_tests() {
    let cases = ["missing", "malformed", "mismatched"];
    for case in cases {
        let (_temporary, repository, marker) = runner_parity_workspace();
        let cargo_home = write_cargo_home(&repository);
        let receipt = repository.join("synthetic-receipt.json");
        let orchestration = repository.join("synthetic-orchestration.json");
        fs::write(
            &orchestration,
            br#"{"schemaVersion":1,"workItemId":"WI-SYNTHETIC"}"#,
        )
        .expect("write synthetic orchestration evidence");
        if case == "malformed" {
            fs::write(&receipt, b"{broken").expect("write tampered receipt");
        }
        if case == "mismatched" {
            fs::write(
                &receipt,
                br#"{"schemaVersion":1,"workItemId":"WI-SYNTHETIC-OTHER","receipt":{}}"#,
            )
            .expect("write mismatched synthetic receipt");
        }
        let native_report = repository.join(format!("target/native-{case}-receipt-report.json"));
        let native = run_native_package_runner(
            &repository,
            &native_report,
            &cargo_home,
            &marker,
            Some(receipt.as_path()),
            Some(orchestration.as_path()),
        );
        assert_no_package_launch(&native, &native_report, &marker);
        let native: Value =
            serde_json::from_slice(&fs::read(native_report).expect("native report"))
                .expect("native report JSON");
        assert_eq!(native["failurePhase"], "hosted_verification_receipt");
        assert_eq!(native["executed"], json!([]));
    }
}

#[test]
fn runner_rejects_missing_arguments_without_creating_a_report() {
    let output = fixture_runtime()
        .args(["__workspace-package-tests", "--repo"])
        .output()
        .expect("run invalid package runner invocation");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("required"));
}

#[test]
fn full_runner_executes_current_mixed_target_inventory_without_external_metadata() {
    let (_temporary, repository) = mixed_target_workspace();
    let report = repository.join("target/full-report.json");
    let output = full_runner(&repository, &report, None);
    assert!(
        output.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("full report")).expect("full report JSON");
    assert_eq!(result["state"], "passed");
    assert_eq!(result["complete"], true);
    assert_eq!(result["coverage"], "workspace_complete");
    assert_eq!(result["planned"], serde_json::json!(["alpha"]));
    assert_eq!(result["executed"], serde_json::json!(["alpha"]));
    assert_eq!(
        result["groups"]
            .as_array()
            .expect("target groups")
            .iter()
            .map(|group| group["kind"].as_str().expect("group kind"))
            .collect::<Vec<_>>(),
        ["lib", "bin", "test"]
    );
}

#[test]
fn full_runner_reports_each_expected_group_and_exact_target_inventory() {
    let (_temporary, repository) = mixed_target_workspace();
    let report = repository.join("target/native-inventory.json");
    let output = full_runner_command(&repository, &report, None)
        .env("WORKSPACE_TEST_WORKERS", "3")
        .env("WORKSPACE_TEST_SCHEDULE", "independent")
        .env("WORKSPACE_TEST_THREADS", "1")
        .output()
        .expect("run full Rust package runner with three workers");
    assert!(output.status.success(), "{output:?}");
    let result: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(result["state"], "passed");
    assert_eq!(result["planned"], json!(["alpha"]));
    assert_eq!(result["executed"], json!(["alpha"]));
    assert_eq!(result["executedByHostedRuntime"], json!([]));
    assert_eq!(result["omitted"], json!([]));
    assert_eq!(result["workers"], 3);
    assert_eq!(result["testThreads"], 1);
    assert_eq!(result["processesSpawned"], 3);
    let expected = [
        ("alpha/lib/alpha", "lib", "alpha", json!(["--lib"])),
        ("alpha/bin/alpha", "bin", "alpha", json!(["--bin", "alpha"])),
        (
            "alpha/test/integration",
            "test",
            "integration",
            json!(["--test", "integration"]),
        ),
    ];
    let groups = result["groups"].as_array().unwrap();
    assert_eq!(groups.len(), expected.len());
    for (group, (id, kind, name, args)) in groups.iter().zip(expected) {
        assert_eq!(group["id"], id);
        assert_eq!(group["package"], "alpha");
        assert_eq!(group["kind"], kind);
        assert_eq!(group["name"], name);
        assert_eq!(group["args"], args);
        assert_eq!(group["state"], "passed");
        assert_eq!(group["exitCode"], 0);
    }
    let timing = &result["timing"];
    assert_eq!(timing["schedule"], "independent");
    assert!(timing["planningElapsedMs"].is_u64());
    assert!(timing["executionElapsedMs"].is_u64());
    let group_timings = timing["groups"].as_array().unwrap();
    assert_eq!(group_timings.len(), groups.len());
    for (measurement, group) in group_timings.iter().zip(groups) {
        assert_eq!(measurement["id"], group["id"]);
        assert!(measurement["elapsedMs"].is_u64());
    }
    let inventory = result["targetInventory"].as_array().unwrap();
    assert_eq!(inventory.len(), 3);
    for (entry, (kind, name)) in
        inventory
            .iter()
            .zip([("bin", "alpha"), ("lib", "alpha"), ("test", "integration")])
    {
        assert_eq!(
            entry,
            &json!({
                "package": "alpha", "kind": kind, "name": name,
                "test": true, "selected": true, "reason": "explicit_all_targets_selection",
            })
        );
    }
    let raw = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(&repository)
        .env("CARGO_TARGET_DIR", repository.join("target"))
        .output()
        .unwrap();
    assert!(raw.status.success(), "{raw:?}");
    use sha2::{Digest, Sha256};
    let expected_digest = format!("sha256:{:x}", Sha256::digest(raw.stdout));
    assert_eq!(result["metadataDigest"], expected_digest);
    assert_eq!(result["groupMetadataDigest"], expected_digest);
}

#[test]
fn independent_workspace_sets_fixed_batches_in_nested_cargo_tests() {
    let (temporary, repository, _) = cargo_workspace(
        r#"#[test]
fn nested_workspace_keeps_fixed_batches() {
    assert_eq!(std::env::var("WORKSPACE_TEST_SCHEDULE").as_deref(), Ok("fixed_batches"));
}
"#,
        None,
    );
    let report = temporary.path().join("scope.json");
    let output = full_runner_command(&repository, &report, None)
        .env("CARGO_TARGET_DIR", temporary.path().join("target"))
        .env("WORKSPACE_TEST_WORKERS", "3")
        .env("WORKSPACE_TEST_SCHEDULE", "independent")
        .output()
        .expect("run independent workspace with a nested Rust test");
    assert!(output.status.success(), "{output:?}");
    let coverage: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(coverage["timing"]["schedule"], "independent");
    assert_eq!(coverage["state"], "passed");
    assert_eq!(coverage["processesSpawned"], 1);
}

#[test]
fn independent_groups_record_later_passes_without_masking_failure() {
    let (_temporary, repository) = mixed_target_workspace();
    fs::write(
        repository.join("alpha/src/lib.rs"),
        "pub fn marker() -> u8 { 7 }\n#[test] fn intentionally_fails() { assert_eq!(marker(), 6); }\n",
    )
    .expect("make only the library test fail");
    for (schedule, integration_state, spawned) in [
        ("fixed_batches", "blocked", 2),
        ("independent", "passed", 3),
    ] {
        let report = repository.join(format!("target/{schedule}.json"));
        let output = full_runner_command(&repository, &report, None)
            .env("WORKSPACE_TEST_WORKERS", "2")
            .env("WORKSPACE_TEST_SCHEDULE", schedule)
            .output()
            .expect("run both schedules through the native package runner");
        assert!(!output.status.success(), "{schedule}: {output:?}");
        let result: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        assert_eq!(result["state"], "failed", "{schedule}: {result}");
        assert_eq!(result["timing"]["schedule"], schedule);
        assert_eq!(result["processesSpawned"], spawned);
        assert!(
            result["maxConcurrentProcesses"]
                .as_u64()
                .is_some_and(|n| n <= 2)
        );
        assert_eq!(result["groups"][0]["id"], "alpha/lib/alpha");
        assert_eq!(result["groups"][0]["state"], "failed");
        assert_eq!(result["groups"][2]["id"], "alpha/test/integration");
        assert_eq!(result["groups"][2]["state"], integration_state);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn full_runner_rejects_warning_with_fixed_failure_report() {
    let build_script =
        "fn main() { println!(\"cargo:warning=synthetic package warning parity\"); }\n";
    let (_temporary, repository, _) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        Some(build_script),
    );
    prepare_native_observer(&repository);
    let cargo_home = write_cargo_home(&repository);
    let marker = repository.join("target/build-marker");
    let native_report = repository.join("target/native-warning-report.json");
    let native = run_native_package_runner(
        &repository,
        &native_report,
        &cargo_home,
        &marker,
        None,
        None,
    );
    assert_eq!(native.status.code(), Some(1));
    let report: Value =
        serde_json::from_slice(&fs::read(native_report).expect("warning report")).unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["planned"], json!(["alpha"]));
    assert_eq!(report["executed"], json!([]));
    assert_eq!(report["omitted"], json!(["alpha"]));
    assert_eq!(report["failurePhase"], "package_test");
    assert!(
        report["failureDiagnosticTail"]
            .as_str()
            .unwrap()
            .contains("synthetic package warning parity")
    );
}

#[test]
fn runner_rejects_targets_with_unproven_required_features() {
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        None,
    );
    fs::create_dir_all(repository.join("alpha/src/bin")).expect("binary source directory");
    fs::write(
        repository.join("alpha/src/bin/feature_bin.rs"),
        "fn main() {}\n",
    )
    .expect("feature binary source");
    let manifest_path = repository.join("alpha/Cargo.toml");
    let mut manifest = fs::read_to_string(&manifest_path).expect("package manifest");
    manifest.push_str("\n[features]\noptional = []\n\n[[bin]]\nname = \"feature_bin\"\npath = \"src/bin/feature_bin.rs\"\nrequired-features = [\"optional\"]\n");
    fs::write(&manifest_path, manifest).expect("feature target manifest");
    let fresh = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(&repository)
        .output()
        .expect("read feature target metadata");
    assert!(fresh.status.success());
    fs::write(&metadata, fresh.stdout).expect("write feature target metadata");
    let report = repository.join("target/feature-report.json");
    let output = direct_runner(&repository, &metadata, &report, None);
    assert_eq!(output.status.code(), Some(1));
    let result: Value = serde_json::from_slice(&fs::read(report).expect("feature report"))
        .expect("feature report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["groups"], serde_json::json!([]));
    assert!(
        result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("required-feature target selection cannot be proven")
    );
}

#[test]
fn runner_rejects_invalid_workspace_manifest_before_project_commands() {
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        None,
    );
    fs::write(repository.join("Cargo.toml"), "[workspace\n")
        .expect("invalidate workspace manifest");
    let report = repository.join("target/invalid-manifest-report.json");
    let output = direct_runner(&repository, &metadata, &report, None);
    assert_eq!(output.status.code(), Some(1));
    let result: Value = serde_json::from_slice(&fs::read(report).expect("invalid manifest report"))
        .expect("invalid manifest report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["groups"], serde_json::json!([]));
    assert!(
        result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("current package inventory is unavailable")
    );
}

#[test]
fn full_runner_rejects_hosted_receipt_context_before_cargo_launch() {
    let (_temporary, repository, _) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        None,
    );
    let report = repository.join("target/hosted-report.json");
    let output = fixture_runtime()
        .args([
            "__workspace-package-tests",
            "--repo",
            repository.to_str().expect("repository path"),
            "--report",
            report.to_str().expect("report path"),
            "--cargo",
            "/not-an-installed-cargo-command",
        ])
        .env("AI_COCKPIT_VERIFICATION_RECEIPT", "/synthetic/receipt.json")
        .env(
            "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
            "/synthetic/orchestration.json",
        )
        .output()
        .expect("run hosted-context guard");
    assert_eq!(output.status.code(), Some(1));
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("hosted verification receipt"),
        "{diagnostic}"
    );
    assert!(!diagnostic.contains("current package inventory is unavailable"));
    let result: Value = serde_json::from_slice(&fs::read(report).expect("hosted report"))
        .expect("hosted report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["groups"], serde_json::json!([]));
}

#[test]
fn runner_rejects_stale_target_inventory_before_project_commands() {
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        None,
    );
    let mut value: Value =
        serde_json::from_slice(&fs::read(&metadata).expect("metadata")).expect("metadata JSON");
    value["packages"][0]["targets"][0]["name"] = serde_json::json!("stale-target");
    fs::write(
        &metadata,
        serde_json::to_vec(&value).expect("encode stale metadata"),
    )
    .expect("write stale metadata");
    let report = repository.join("target/stale-report.json");
    let output = direct_runner(&repository, &metadata, &report, None);
    assert_eq!(output.status.code(), Some(1));
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("runner report")).expect("report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["groups"], serde_json::json!([]));
    assert!(
        result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("stale")
    );
}

#[test]
fn runner_records_project_test_failure_without_claiming_package_coverage() {
    let (_temporary, repository, metadata) = cargo_workspace(
        "#[cfg(test)] mod tests { #[test] fn fails() { assert_eq!(1, 2); } }\n",
        None,
    );
    let report = repository.join("target/failure-report.json");
    let output = direct_runner(&repository, &metadata, &report, None);
    assert_eq!(output.status.code(), Some(1));
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("runner report")).expect("report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["failedPackage"], "alpha");
    assert_eq!(result["executed"], serde_json::json!([]));
    assert_eq!(result["groups"][0]["state"], "failed");
    assert!(
        result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("failed")
    );
}

#[test]
fn runner_rejects_successful_cargo_groups_with_warnings() {
    let build_script = "fn main() { println!(\"cargo:warning=synthetic warning\"); }\n";
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        Some(build_script),
    );
    let report = repository.join("warning-report.json");
    let output = direct_runner(&repository, &metadata, &report, None);
    assert_eq!(output.status.code(), Some(1));
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("runner report")).expect("report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["groups"][0]["state"], "failed");
    assert!(
        result["failureDiagnosticTail"]
            .as_str()
            .unwrap_or_default()
            .contains("synthetic warning")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn local_coverage_regression_timeout_keeps_incomplete_groups_out_of_coverage() {
    use sha2::{Digest, Sha256};

    let (_temporary, repository) = mixed_target_workspace();
    let metadata = Command::new("cargo")
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--format-version",
            "1",
            "--no-deps",
        ])
        .current_dir(&repository)
        .output()
        .expect("read actual workspace target inventory");
    assert!(metadata.status.success(), "{metadata:?}");
    let metadata_path = repository.join("timeout-metadata.json");
    let metadata_digest = format!("sha256:{:x}", Sha256::digest(&metadata.stdout));
    fs::write(&metadata_path, &metadata.stdout).expect("save exact target inventory bytes");
    let cargo = compile_diagnostic_cargo_probe(&repository);
    let report = repository.join("target/timeout-report.json");
    let output = fixture_runtime()
        .args(["__workspace-package-tests", "--repo"])
        .arg(&repository)
        .arg("--metadata")
        .arg(&metadata_path)
        .arg("--cargo")
        .arg(&cargo)
        .arg("--report")
        .arg(&report)
        .args(["--workers", "1", "--timeout-seconds", "1"])
        .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
        .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
        .env("PACKAGE_RUNNER_METADATA_PATH", &metadata_path)
        .env("PACKAGE_RUNNER_FAKE_MODE", "ignore-term")
        .output()
        .expect("run native coverage with a TERM-resistant test process");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let observed: Value =
        serde_json::from_slice(&fs::read(&report).expect("timeout coverage report")).unwrap();
    assert_eq!(observed["state"], "failed");
    assert_eq!(observed["failedExitCode"], 124, "{observed}");
    for name in ["ignore-term.pid", "ignore-term-descendant.pid"] {
        let pid = fs::read_to_string(repository.join(name))
            .unwrap_or_else(|error| panic!("missing TERM-resistant fixture PID {name}: {error}"))
            .parse()
            .expect("fixture process ID");
        wait_for_child_exit(pid);
    }
    assert_eq!(observed["verificationReceiptState"], "not_provided");
    assert!(!repository.join(".ai/evidence").exists());
    assert_eq!(observed["failurePhase"], "package_test");
    assert_eq!(observed["reportPath"], report.to_str().unwrap());
    assert_eq!(observed["metadataDigest"], metadata_digest);
    assert_eq!(observed["groupMetadataDigest"], metadata_digest);
    assert_eq!(observed["planned"], json!(["alpha"]));
    assert_eq!(observed["executed"], json!([]));
    assert_eq!(observed["executedByCoverageRunner"], json!([]));
    assert_eq!(observed["executedByHostedRuntime"], json!([]));
    assert_eq!(observed["omitted"], json!(["alpha"]));
    assert_eq!(observed["complete"], false);
    assert_eq!(observed["processesSpawned"], 1);
    let groups = observed["groups"]
        .as_array()
        .expect("planned target groups");
    assert!(groups.len() > 1);
    assert_eq!(groups[0]["state"], "failed");
    assert_eq!(groups[0]["timedOut"], true);
    assert!(
        groups[1..].iter().all(|group| {
            matches!(group["state"].as_str(), Some("blocked" | "not_run"))
                && group["exitCode"].is_null()
        }),
        "{observed}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn timed_out_runner_cleans_up_build_script_descendants() {
    let build_script = r#"
use std::process::{Command, Stdio};

fn main() {
    if std::env::var_os("PACKAGE_RUNNER_CHILD_MODE").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
        return;
    }
    println!("cargo:rerun-if-env-changed=PACKAGE_RUNNER_CHILD_PID");
    let Some(pid_file) = std::env::var_os("PACKAGE_RUNNER_CHILD_PID") else {
        return;
    };
    let mut child = Command::new(std::env::current_exe().unwrap())
        .env("PACKAGE_RUNNER_CHILD_MODE", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::fs::write(pid_file, child.id().to_string()).unwrap();
    let _ = child.wait();
}
"#;
    let (_temporary, repository, metadata) = cargo_workspace(
        "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
        Some(build_script),
    );
    fs::create_dir_all(repository.join("target")).expect("create fixture target directory");
    let pid_file = repository.join("target/build-script-child.pid");
    let report = repository.join("target/timeout-report.json");
    let runner = |report: &Path| {
        let mut command = fixture_runtime();
        command
            .arg("__workspace-package-tests")
            .arg("--repo")
            .arg(&repository)
            .arg("--metadata")
            .arg(&metadata)
            .arg("--report")
            .arg(report)
            .env("CARGO_TARGET_DIR", repository.join("target"));
        command
    };
    let primed = runner(&repository.join("target/primed-report.json"))
        .env_remove("PACKAGE_RUNNER_CHILD_PID")
        .env("WORKSPACE_TEST_TIMEOUT_SECONDS", "30")
        .output()
        .expect("compile the fixture with the package runner");
    assert!(
        primed.status.success(),
        "priming failed: {}",
        String::from_utf8_lossy(&primed.stderr)
    );
    assert!(!pid_file.exists(), "priming must not launch the child");
    let output = runner(&report)
        .env("WORKSPACE_TEST_TIMEOUT_SECONDS", "1")
        .env("PACKAGE_RUNNER_CHILD_PID", &pid_file)
        .output()
        .expect("run timed package runner");
    assert_eq!(output.status.code(), Some(1));
    let child_id: u32 = fs::read_to_string(&pid_file)
        .expect("build script launched child")
        .parse()
        .expect("child PID");
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("runner report")).expect("report JSON");
    assert_eq!(result["state"], "failed");
    assert_eq!(result["failedExitCode"], 124);
    assert_eq!(result["groups"][0]["timedOut"], true);
    wait_for_child_exit(child_id);
}

#[test]
fn non_owned_workspace_report_retains_committed_scope_child_result() {
    let fixture = tempfile::tempdir().expect("workspace fixture");
    let repo = fixture.path();
    let tests = repo.join("tests");
    fs::create_dir(&tests).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"cockpit-cli\"\nversion = \"0.0.1\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        tests.join("committed_scope_admission.rs"),
        r#"
#[test]
fn committed_scope_is_enforced_by_preflight_verification_and_pr_gate() {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "COCKPIT_CASE_STEP:committed_scope:cli_owned:in:0").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:committed_scope:verify_fresh:in:0").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:committed_scope:decode:in:0").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:committed_scope:decode:out:2").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:committed_scope:verify_status:in:0").unwrap();
    writeln!(stderr, "COCKPIT_COMMITTED_SCOPE_STATUS:cli_owned:verify_fresh:exit:1:preconditions").unwrap();
    drop(stderr);
    panic!("deliberate controlled scope failure");
}
"#,
    )
    .unwrap();
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let report = repo.join("target/workspace-package-coverage.json");
    let run = |report: &Path| {
        let observed = fixture_runtime()
            .args(["__workspace-package-tests", "--repo"])
            .arg(repo)
            .arg("--report")
            .arg(report)
            .args(["--workers", "1"])
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
            .env("CARGO_TARGET_DIR", repo.join("target"))
            .output()
            .unwrap();
        assert_eq!(observed.status.code(), Some(1), "{observed:?}");
        serde_json::from_slice::<Value>(&fs::read(report).unwrap()).unwrap()
    };
    let json = run(&report);
    assert_eq!(json["complete"], false);
    let group = json["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["id"] == "cockpit-cli/test/committed_scope_admission")
        .unwrap();
    assert_eq!(group["processExitCode"], 101);
    let step = &group["failedObservation"]["caseStep"];
    assert_eq!(step["pending"], "verify_status");
    assert_eq!(step["lastCompleted"], json!(["decode", 2]));
    assert_eq!(
        step["committedScopeStatus"],
        json!({"branch":"cli_owned","operation":"verify_fresh","termination":"exit","value":1,"outcome":"preconditions"})
    );
    fs::remove_file(tests.join("committed_scope_admission.rs")).unwrap();
    fs::write(
        tests.join("cross_wi_candidate_preflight.rs"),
        r#"
#[test]
fn cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime() {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    writeln!(stderr, "COCKPIT_CASE_STEP:cross_wi:cargo_probe:in:0").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:cross_wi:cargo_probe:out:20").unwrap();
    writeln!(stderr, "COCKPIT_CASE_STEP:cross_wi:cargo_status:in:0").unwrap();
    writeln!(stderr, "COCKPIT_CROSS_WI_CARGO_FAILURE:exit:1:run:example-reuse/first-composition-command+command_timed_out").unwrap();
    drop(stderr);
    panic!("deliberate controlled cross-WI failure");
}
"#,
    )
    .unwrap();
    let json = run(&repo.join("target/cross-wi-coverage.json"));
    assert_eq!(json["complete"], false);
    let cross_wi = json["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["id"] == "cockpit-cli/test/cross_wi_candidate_preflight")
        .unwrap();
    assert_eq!(cross_wi["processExitCode"], 101);
    assert_eq!(
        cross_wi["failedObservation"]["caseStep"]["innerCargoFailure"],
        json!({"termination":"exit","value":1,"stage":"run","detail":"example-reuse/first-composition-command+command_timed_out"})
    );
}

#[test]
fn workspace_runner_rejects_timeouts_outside_the_budget() {
    let (_temporary, repository, metadata) = cargo_workspace("#[test] fn passes() {}", None);
    let report = repository.join("budget-report.json");
    for timeout in ["0", "901"] {
        let output = direct_runner(&repository, &metadata, &report, Some(timeout));
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("must be an integer from 1 to 900"),
            "{output:?}"
        );
        let rejected: Value =
            serde_json::from_slice(&fs::read(&report).expect("failed setup report"))
                .expect("report JSON");
        assert_eq!(rejected["failurePhase"], "runner_setup");
        assert_eq!(rejected["state"], "failed");
        assert_eq!(rejected["executed"], json!([]));
    }
    let bound = direct_runner(&repository, &metadata, &report, Some("900"));
    assert!(bound.status.success(), "{bound:?}");
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("runner report")).expect("report JSON");
    assert_eq!(result["state"], "passed");
}

#[cfg(target_os = "linux")]
#[test]
fn cancelling_runner_releases_owned_build_script_descendants() {
    let build_script = "use std::process::{Command, Stdio};\nfn main() { if std::env::var_os(\"PACKAGE_RUNNER_CHILD_MODE\").is_some() { std::thread::sleep(std::time::Duration::from_secs(30)); return; } let mut child = Command::new(std::env::current_exe().unwrap()).env(\"PACKAGE_RUNNER_CHILD_MODE\", \"1\").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap(); std::fs::write(std::env::var(\"PACKAGE_RUNNER_CHILD_PID\").unwrap(), child.id().to_string()).unwrap(); let _ = child.wait(); }\n";
    for (signal_name, signal_number) in [("-INT", 2), ("-TERM", 15)] {
        let (_temporary, repository, metadata) = cargo_workspace(
            "pub fn marker() {}\n#[cfg(test)] mod tests { #[test] fn passes() {} }\n",
            Some(build_script),
        );
        fs::create_dir_all(repository.join("target")).expect("create fixture target directory");
        let pid_file = repository.join("target/cancel-build-script-child.pid");
        let report = repository.join("target/cancel-report.json");
        let mut child = fixture_runtime()
            .args([
                "__workspace-package-tests",
                "--repo",
                repository.to_str().expect("repository path"),
                "--metadata",
                metadata.to_str().expect("metadata path"),
                "--report",
                report.to_str().expect("report path"),
            ])
            .env("PACKAGE_RUNNER_CHILD_PID", &pid_file)
            .spawn()
            .expect("start package runner");
        let child_id = wait_for_pid(&pid_file);
        let signal = Command::new("/usr/bin/kill")
            .args([signal_name, &child.id().to_string()])
            .status()
            .expect("send cancellation signal");
        assert!(signal.success());
        let status = child.wait().expect("wait for cancelled package runner");
        assert_eq!(status.code(), Some(128 + signal_number));
        wait_for_child_exit(child_id);
        let observed: Value =
            serde_json::from_slice(&fs::read(&report).expect("cancellation report"))
                .expect("cancellation report JSON");
        assert_eq!(observed["state"], "failed", "{observed}");
        assert_eq!(
            observed["failedExitCode"],
            128 + signal_number,
            "{observed}"
        );
        assert_eq!(observed["processesSpawned"], 1, "{observed}");
        assert_eq!(observed["groups"][0]["state"], "failed", "{observed}");
    }
}

#[cfg(target_os = "linux")]
fn wait_for_pid(path: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(value) = fs::read_to_string(path)
            && let Ok(pid) = value.parse::<u32>()
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "fixture child did not start");
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn wait_for_child_exit(pid: u32) {
    let process = PathBuf::from(format!("/proc/{pid}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while process.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !process.exists(),
        "child process {pid} remains after runner cleanup"
    );
}

#[test]
fn development_consumer_rejects_a_stale_package_plan_before_runner_launch() {
    let (_temporary, repository, plan) = development_fixture();
    let mut saved: Value =
        serde_json::from_slice(&fs::read(&plan).expect("package plan")).expect("package plan JSON");
    saved["selectedPackages"] = serde_json::json!(["beta"]);
    fs::write(
        &plan,
        serde_json::to_vec(&saved).expect("encode stale plan"),
    )
    .expect("write stale plan");
    let report = repository.join("stale-development-report.json");
    let output = native_development_consumer(&repository, Some(&plan), &report);
    assert!(!output.status.success());
    let result: Value =
        serde_json::from_slice(&fs::read(report).expect("failure report")).expect("failure JSON");
    assert_eq!(result["state"], "failed");
    assert!(
        result["diagnostic"]
            .as_str()
            .unwrap_or_default()
            .contains("stale")
    );
    assert!(
        !repository
            .join("stale-development-report.canonical.json")
            .exists()
    );
}

fn native_development_consumer(repository: &Path, plan: Option<&Path>, report: &Path) -> Output {
    let mut command = fixture_runtime();
    command
        .arg("__workspace-package-tests")
        .arg("--repo")
        .arg(repository)
        .arg("--impact")
        .arg(repository.join("impact.json"))
        .arg("--report")
        .arg(report)
        .current_dir(repository);
    if let Some(plan) = plan {
        command.arg("--plan").arg(plan);
    }
    command.output().expect("run local native package route")
}

#[test]
fn development_planner_preserves_full_inventory_for_unknown_impact() {
    let (_temporary, repository, strict_plan) = development_fixture();
    let plan = repository.join("full-plan.json");
    let changed = repository.join("impact.json");
    let original: Value = serde_json::from_slice(&fs::read(&changed).unwrap()).unwrap();
    for (paths, reason) in [
        (json!([]), "empty workspace change set"),
        (
            json!([{"path":"README.md","kind":"modified"}]),
            "changed path has no unique workspace owner: README.md",
        ),
        (
            json!([{"path":"alpha/src/lib.rs","kind":"deleted"}]),
            "changed path kind is ambiguous",
        ),
        (
            json!([{"path":"alpha/../beta/src/lib.rs","kind":"modified"}]),
            "changed path is unsafe",
        ),
    ] {
        let mut impact = original.clone();
        impact["changedPaths"] = paths;
        fs::write(&changed, serde_json::to_vec(&impact).unwrap()).unwrap();
        let planned = native_development_consumer(&repository, None, &plan);
        assert!(planned.status.success(), "{planned:?}");
        let fallback: Value = serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
        assert_eq!(fallback["mode"], "full");
        assert_eq!(fallback["reason"], reason);
        assert_eq!(fallback["selectedPackages"], json!(["alpha", "beta"]));
        assert_eq!(fallback["allPackages"], fallback["selectedPackages"]);
    }
    let report = repository.join("native-rejection.json");
    let output = native_development_consumer(&repository, Some(&strict_plan), &report);
    assert_eq!(output.status.code(), Some(1));
    let receipt: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(receipt["state"], "failed");
    assert_eq!(receipt["executed"], json!([]));
    assert!(!repository.join("native-rejection.canonical.json").exists());
}

#[test]
fn development_artifacts_keep_compatible_encoding_and_canonical_binding() {
    use sha2::{Digest, Sha256};

    let (_temporary, repository, _) = development_fixture();
    let manifest = repository.join("alpha/Cargo.toml");
    let mut content = fs::read_to_string(&manifest).expect("package manifest");
    content.push_str("\n[package.metadata.fixture]\n\"😀\" = \"中文\"\nsmall = 1.2345678901234567e-7\nfixed = 0.0001\nlarge = 1e16\nsigned = -0.0\n");
    fs::write(&manifest, content).expect("write ordinary package metadata");
    let plan = repository.join("subset.json");
    let planned = native_development_consumer(&repository, None, &plan);
    assert!(planned.status.success(), "{planned:?}");
    let report = repository.join("报告.json");
    let output = native_development_consumer(&repository, Some(&plan), &report);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());

    let development_bytes = fs::read(&report).unwrap();
    let development: Value = serde_json::from_slice(&development_bytes).unwrap();
    let metadata_bytes = fs::read(report.with_extension("metadata.json")).unwrap();
    let metadata: Value = serde_json::from_slice(&metadata_bytes).unwrap();
    let canonical_path = report.with_extension("canonical.json");
    let canonical: Value = serde_json::from_slice(&fs::read(&canonical_path).unwrap()).unwrap();
    let expected_plan: Value = serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
    assert_eq!(
        development,
        json!({
            "schemaVersion": 1,
            "state": "partial",
            "complete": false,
            "coverage": "development_partial",
            "planned": ["alpha"],
            "executed": ["alpha"],
            "omitted": ["beta"],
            "metadataDigest": expected_plan["metadataDigest"],
            "impactReceiptDigest": expected_plan["impactReceiptDigest"],
            "canonicalReport": canonical_path.canonicalize().expect("canonical coverage report")
        })
    );
    assert!(development_bytes.is_ascii());
    assert!(metadata_bytes.is_ascii());
    let encoded_metadata = std::str::from_utf8(&metadata_bytes).unwrap();
    for expected in [
        r#""\ud83d\ude00": "\u4e2d\u6587""#,
        r#""small": 1.2345678901234566e-07"#,
        r#""fixed": 0.0001"#,
        r#""large": 1e+16"#,
        r#""signed": -0.0"#,
    ] {
        assert!(
            encoded_metadata.contains(expected),
            "{expected}: {encoded_metadata}"
        );
    }
    assert_eq!(metadata["packages"].as_array().unwrap().len(), 1);
    assert_eq!(metadata["packages"][0]["name"], "alpha");
    assert_eq!(canonical["state"], "passed");
    assert_eq!(canonical["planned"], json!(["alpha"]));
    assert_eq!(canonical["executed"], json!(["alpha"]));
    assert_eq!(canonical["complete"], false);
    assert_eq!(canonical["coverage"], "development_partial");
    assert_eq!(canonical["targetInventory"].as_array().unwrap().len(), 1);
    assert_eq!(canonical["targetInventory"][0]["package"], "alpha");
    assert_eq!(
        canonical["metadataDigest"],
        format!("sha256:{:x}", Sha256::digest(&metadata_bytes))
    );
}

#[test]
fn development_planner_chooses_full_for_reverse_dependents_and_subset_for_leaf() {
    let (_temporary, repository, _) = development_fixture();
    let manifest = repository.join("beta/Cargo.toml");
    let mut content = fs::read_to_string(&manifest).expect("beta manifest");
    content.push_str("\n[dependencies]\nalpha = { path = \"../alpha\" }\n");
    fs::write(manifest, content).expect("add local dependency");
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&repository)
        .output()
        .expect("regenerate fixture lock");
    assert!(lock.status.success(), "{lock:?}");
    for (path, choice) in [("alpha/src/lib.rs", "full"), ("beta/src/lib.rs", "subset")] {
        let impact = repository.join("impact.json");
        let input = json!({"mode":"incremental","changedPaths":[{"kind":"modified","path":path}],
            "receiptDigest":"synthetic-development-plan"});
        fs::write(&impact, serde_json::to_vec(&input).unwrap()).unwrap();
        let output = fixture_runtime()
            .args(["__workspace-package-selection", "--development-plan"])
            .stdin(fs::File::open(&impact).unwrap())
            .current_dir(&repository)
            .output()
            .expect("plan the development package choice");
        assert!(output.status.success(), "{output:?}");
        let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(actual["choice"], choice);
        if choice == "subset" {
            let plan = repository.join("consumer-plan.json");
            assert!(
                native_development_consumer(&repository, None, &plan)
                    .status
                    .success()
            );
            let expected: Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
            assert_eq!(actual["plan"], expected);
            assert_eq!(actual["plan"]["selectedPackages"], json!(["beta"]));
        }
    }
}

#[cfg(target_os = "linux")]
struct ChildGuard(Child);

#[cfg(target_os = "linux")]
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(target_os = "linux")]
fn wait_for_status(child: &mut Child, timeout: Duration) -> std::process::ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("poll child status") {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "child did not exit before deadline"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn wait_for_package_pid(path: &Path, runner: &mut Child, report: &Path, package_log: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value = fs::read_to_string(path);
        if let Ok(pid) = value.as_deref().unwrap_or_default().trim().parse::<u32>() {
            return pid;
        }
        if let Some(status) = runner.try_wait().expect("poll runner startup") {
            panic!(
                "native runner exited before package start: {status}; report={:?}; package_log={:?}",
                fs::read_to_string(report),
                fs::read_to_string(package_log)
            );
        }
        assert!(
            Instant::now() < deadline,
            "fixture package did not start: path={}; pid_file={:?}; runner={:?}; package_log={:?}; report={:?}",
            path.display(),
            value,
            runner.try_wait().expect("poll runner startup"),
            fs::read_to_string(package_log),
            fs::read_to_string(report)
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn owner_cancellation_reports_started_and_unscheduled_groups_and_preserves_unowned_processes() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;

    let temporary = tempfile::tempdir().expect("temporary cancellation fixture");
    let repository = temporary.path().join("repository");
    fs::create_dir_all(&repository).expect("create cancellation repository");
    two_packages::create(&repository);
    let metadata_output = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(&repository)
        .output()
        .expect("read synthetic workspace metadata");
    assert!(metadata_output.status.success(), "{metadata_output:?}");
    let metadata = repository.join("metadata.json");
    fs::write(&metadata, metadata_output.stdout).expect("save workspace metadata");

    let cargo = repository.join("signal-cargo");
    let compiled = native_fixture::compile(
        temporary.path(),
        "signal-cargo",
        r#"
        use std::{
            env, fs::{self, File, OpenOptions}, io::{self, Write},
            os::unix::{ffi::OsStrExt, process::ExitStatusExt},
            process::{self, Command, ExitCode}, thread, time::Duration,
        };

        fn main() -> io::Result<ExitCode> {
            let args: Vec<_> = env::args_os().skip(1).collect();
            if args == ["--cockpit-fixture-sleep"] {
                thread::sleep(Duration::from_secs(30));
                return Ok(ExitCode::SUCCESS);
            }
            if args.first().is_some_and(|arg| arg == "metadata") {
                io::copy(
                    &mut File::open(env::var_os("PACKAGE_METADATA").expect("fixture metadata path"))?,
                    &mut io::stdout().lock(),
                )?;
                return Ok(ExitCode::SUCCESS);
            }

            let joined = args.iter().map(|arg| arg.as_bytes()).collect::<Vec<_>>().join(&b' ');
            if !joined.windows(b" test ".len()).any(|window| window == b" test ") {
                let mut stderr = io::stderr().lock();
                stderr.write_all(b"unexpected synthetic Cargo invocation: ")?;
                stderr.write_all(&joined)?;
                stderr.write_all(b"\n")?;
                return Ok(ExitCode::from(2));
            }

            let mut package = b"".as_slice();
            let mut previous_package = false;
            for argument in &args {
                if previous_package {
                    package = argument.as_bytes();
                }
                previous_package = argument == "-p";
            }
            let mut log = OpenOptions::new().append(true).create(true)
                .open(env::var_os("PACKAGE_LOG").expect("fixture package log"))?;
            log.write_all(package)?;
            log.write_all(b"\n")?;
            fs::write(
                env::var_os("PACKAGE_PID").expect("fixture leader PID path"),
                process::id().to_string(),
            )?;
            let mut child = Command::new(env::current_exe()?)
                .arg("--cockpit-fixture-sleep")
                .spawn()?;
            fs::write(
                env::var_os("PACKAGE_CHILD_PID").expect("fixture descendant PID path"),
                child.id().to_string(),
            )?;
            let status = child.wait()?;
            Ok(ExitCode::from(status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1) as u8))
        }
        "#,
    );
    fs::rename(compiled, &cargo).expect("install native synthetic Cargo command");
    let mut permissions = fs::metadata(&cargo)
        .expect("inspect synthetic Cargo command")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&cargo, permissions).expect("make synthetic Cargo executable");

    let (runner_variable, runner_path) = host_runner_binding(&repository);
    prepare_native_observer(&repository);
    let cargo_home = write_cargo_home(&repository);
    let mut foreign = ChildGuard(
        Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start unrelated fixture process"),
    );

    for (signal, expected_code) in [("INT", 130), ("TERM", 143)] {
        let package_log = repository.join(format!("{signal}.package-log"));
        let package_pid = repository.join(format!("{signal}.package-pid"));
        let package_child_pid = repository.join(format!("{signal}.package-child-pid"));
        let report = repository.join(format!("target/{signal}.report.json"));
        let mut child = ChildGuard(
            fixture_runtime()
                .args([
                    "__workspace-package-tests",
                    "--repo",
                    repository.to_str().expect("repository path"),
                    "--report",
                    report.to_str().expect("report path"),
                    "--cargo",
                    cargo.to_str().expect("Cargo path"),
                    "--workers",
                    "1",
                    "--test-threads",
                    "1",
                    "--timeout-seconds",
                    "60",
                ])
                .current_dir(&repository)
                .env("CARGO_HOME", &cargo_home)
                .env("CARGO_NET_OFFLINE", "true")
                .env("PACKAGE_METADATA", &metadata)
                .env("PACKAGE_LOG", &package_log)
                .env("PACKAGE_PID", &package_pid)
                .env("PACKAGE_CHILD_PID", &package_child_pid)
                .env(&runner_variable, &runner_path)
                .env(
                    "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
                    trusted_observer_digest(),
                )
                .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
                .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
                .env_remove("AI_COCKPIT_RUNTIME_BIN")
                .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("start native workspace package runner"),
        );

        let active_pid = wait_for_package_pid(&package_pid, &mut child.0, &report, &package_log);
        let active_child_pid = wait_for_pid(&package_child_pid);
        assert_eq!(
            fs::read_to_string(&package_log).expect("package launch log"),
            "alpha\n"
        );
        let signal_status = Command::new("/usr/bin/kill")
            .args([format!("-{signal}"), child.0.id().to_string()])
            .status()
            .expect("send owner cancellation signal");
        assert!(signal_status.success(), "{signal_status:?}");

        let status = wait_for_status(&mut child.0, Duration::from_secs(15));
        wait_for_child_exit(active_pid);
        wait_for_child_exit(active_child_pid);
        assert_eq!(
            status.signal(),
            None,
            "owner should write a cancellation report"
        );
        assert_eq!(status.code(), Some(expected_code));
        let observed: Value =
            serde_json::from_slice(&fs::read(&report).expect("cancellation report"))
                .expect("cancellation report JSON");
        assert_eq!(observed["state"], "failed", "{observed}");
        assert_eq!(observed["failurePhase"], "package_test", "{observed}");
        assert_eq!(observed["failedExitCode"], expected_code, "{observed}");
        assert_eq!(observed["planned"], json!(["alpha", "beta"]));
        assert_eq!(observed["executed"], json!([]));
        assert_eq!(observed["omitted"], json!(["alpha", "beta"]));
        assert_eq!(observed["processesSpawned"], 1, "{observed}");
        assert_eq!(fs::read_to_string(&package_log).unwrap(), "alpha\n");
        let groups = observed["groups"].as_array().expect("reported groups");
        assert_eq!(groups.len(), 2, "{observed}");
        assert_eq!(groups[0]["package"], "alpha");
        assert_eq!(groups[0]["state"], "failed", "{observed}");
        assert_eq!(groups[1]["package"], "beta");
        assert!(
            matches!(groups[1]["state"].as_str(), Some("blocked" | "not_run"))
                && groups[1]["exitCode"].is_null(),
            "unscheduled package must not be reported as executed: {observed}"
        );
        assert!(
            foreign
                .0
                .try_wait()
                .expect("poll unrelated process")
                .is_none(),
            "cancellation must not signal an unrelated process"
        );
    }

    let _ = foreign.0.kill();
    let _ = foreign.0.wait();
}

#[test]
fn runner_records_the_process_fixture_as_build_only_and_runs_its_integration() {
    let (_temporary, repository, metadata) = cargo_workspace(
        r#"#[test] fn original_library_checks_still_run() {
    assert_eq!(2 + 2, 4);
    #[cfg(target_os = "linux")]
    {
        let path = std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_LOCK").expect("the fixture must bind its own observer lock");
        let peer = std::fs::OpenOptions::new().read(true).write(true).open(path).expect("inner observer lock is missing");
        assert!(matches!(peer.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)), "the inner observer must hold its exclusive lock");
    }
}"#,
        None,
    );
    let package = repository.join("crates/cockpit-verification");
    fs::create_dir_all(package.parent().unwrap()).unwrap();
    fs::rename(repository.join("alpha"), &package).unwrap();
    fs::write(
        repository.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/cockpit-verification\"]\n",
    )
    .unwrap();
    fs::write(
        package.join("Cargo.toml"),
        concat!(
            "[package]\nname = \"cockpit-verification\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            "[features]\ntest-support = []\n",
            "[dev-dependencies]\ncockpit-verification = { path = \".\", features = [\"test-support\"] }\n",
            "[[bin]]\nname = \"cockpit-verification-process-fixture\"\n",
            "path = \"tests/fixtures/verification_process.rs\"\n",
            "required-features = [\"test-support\"]\ntest = false\nbench = false\n",
        ),
    )
    .unwrap();
    fs::create_dir_all(package.join("tests/fixtures")).unwrap();
    fs::write(
        package.join("tests/fixtures/verification_process.rs"),
        r#"#[cfg(not(feature = "test-support"))] compile_error!("exact test-support feature required");
fn main() { println!("verified test helper"); }
"#,
    )
    .unwrap();
    fs::write(
        package.join("tests/execution.rs"),
        r#"#[test] fn executes_the_build_only_helper() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-verification-process-fixture")).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "verified test helper");
}
"#,
    )
    .unwrap();
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(lock.status.success(), "{lock:?}");
    let fresh = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(fresh.status.success(), "{fresh:?}");
    fs::write(&metadata, fresh.stdout).unwrap();
    let report = repository.join("target/reviewed-process-fixture.json");
    let fixture_lock = repository.join("nested-process-fixture-observer.lock");
    let run_fixture = |report: &Path| {
        direct_runner_command(&repository, &metadata, report, None)
            .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &fixture_lock)
            .output()
            .expect("run package tests with the fixture-local observer lock")
    };
    let outcome = run_fixture(&report);
    assert!(outcome.status.success(), "{outcome:?}");
    let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(report["state"], "passed", "{report}");
    let fixture = report["targetInventory"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["name"] == "cockpit-verification-process-fixture")
        .expect("reviewed helper stays in the target inventory");
    assert_eq!(fixture["selected"], false, "{fixture}");
    assert_eq!(
        fixture["reason"], "cargo_test_helper_dependency",
        "{fixture}"
    );
    assert_eq!(
        fixture["buildDependencyOf"], "cockpit-verification/test/execution",
        "{fixture}"
    );
    let groups = report["groups"].as_array().unwrap();
    assert!(!groups.iter().any(
        |group| group["id"] == "cockpit-verification/bin/cockpit-verification-process-fixture"
    ));
    let integration = groups
        .iter()
        .find(|group| group["id"] == "cockpit-verification/test/execution")
        .unwrap();
    assert_eq!(integration["state"], "passed", "{integration}");
    assert_eq!(
        report["processesSpawned"], 2,
        "only library and integration are test groups"
    );

    fs::remove_file(package.join("tests/execution.rs")).unwrap();
    let fresh = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(&repository)
        .output()
        .unwrap();
    assert!(fresh.status.success(), "{fresh:?}");
    fs::write(&metadata, fresh.stdout).unwrap();
    let blocked_report = repository.join("target/missing-verifying-integration.json");
    let blocked = run_fixture(&blocked_report);
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    let wire: Value = serde_json::from_slice(&fs::read(blocked_report).unwrap()).unwrap();
    assert_eq!(wire["groups"], json!([]));
    assert!(
        wire["failureDiagnosticTail"]
            .as_str()
            .unwrap()
            .contains("required-feature target selection cannot be proven")
    );
}

#[path = "../src/workspace_package_runner/required_tests_rule.rs"]
mod required_tests_rule;

use required_tests_rule::name_verdict;
name_verdict!();

mod required_test_name_rule {
    use super::NameVerdict;
    use super::required_tests_rule::{judge_name, obligation_met};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TargetState {
        Absent,
        NotStarted,
        Unlaunched,
        Started,
    }

    #[derive(Clone, Copy, Debug)]
    enum Attribution {
        Release,
        Formal,
        Unattributed,
    }

    #[derive(Clone, Copy, Debug)]
    enum Context {
        Release,
        Formal,
    }

    #[test]
    fn required_test_name_rule_passes_only_bound_complete_single_ok() {
        for obligated in [false, true] {
            for unique in [false, true] {
                for state in [
                    TargetState::Absent,
                    TargetState::NotStarted,
                    TargetState::Unlaunched,
                    TargetState::Started,
                ] {
                    for binding in [false, true] {
                        for complete in [false, true] {
                            for ok in 0_u64..3 {
                                for other in 0_u64..2 {
                                    let verdict = judge_name!(
                                        obligated, unique, state, binding, complete, ok, other
                                    );
                                    let passed = obligated
                                        && unique
                                        && state == TargetState::Started
                                        && binding
                                        && complete
                                        && ok == 1
                                        && other == 0;
                                    assert_eq!(verdict == NameVerdict::Passed, passed);
                                    if !unique || state == TargetState::Absent {
                                        assert_eq!(verdict, NameVerdict::Failed);
                                    } else if state == TargetState::NotStarted {
                                        let expected = if obligated {
                                            NameVerdict::NotRun
                                        } else {
                                            NameVerdict::NotApplicable
                                        };
                                        assert_eq!(verdict, expected);
                                    } else if state == TargetState::Unlaunched {
                                        assert_eq!(verdict, NameVerdict::Unproven);
                                    } else if ok != 1 || other != 0 {
                                        assert_eq!(verdict, NameVerdict::Failed);
                                    } else if !binding || !complete {
                                        assert_eq!(verdict, NameVerdict::Unproven);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn required_test_obligation_needs_the_same_attributed_context() {
        for verdict in [
            NameVerdict::Passed,
            NameVerdict::Failed,
            NameVerdict::NotRun,
            NameVerdict::Unproven,
            NameVerdict::NotApplicable,
        ] {
            for attribution in [
                Attribution::Release,
                Attribution::Formal,
                Attribution::Unattributed,
            ] {
                for required in [Context::Release, Context::Formal] {
                    let same = matches!(
                        (attribution, required),
                        (Attribution::Release, Context::Release)
                            | (Attribution::Formal, Context::Formal)
                    );
                    assert_eq!(
                        obligation_met!(verdict, attribution, required),
                        verdict == NameVerdict::Passed && same
                    );
                }
            }
        }
    }
}

fn fixture_git(repository: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(arguments)
        .current_dir(repository)
        .output()
        .expect("run fixture git");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn required_rows_fixture(rows: &[(&str, &str)]) -> (TempDir, PathBuf, PathBuf) {
    let source = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn present() {}\n    #[test]\n    #[ignore]\n    fn skipped() {}\n    #[cfg(any())]\n    #[test]\n    fn compiled_out() {}\n}\n";
    let (temporary, repository, metadata) = cargo_workspace(source, None);
    fs::create_dir_all(repository.join("alpha/tests")).expect("test directory");
    fs::write(repository.join("alpha/tests/empty.rs"), "").expect("empty test target");
    let version = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("observe host target");
    let version = String::from_utf8(version.stdout).expect("host target text");
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("host target line");
    let platforms = vec![json!({"context": "release", "target": host})];
    let rows = rows
        .iter()
        .map(|(target, name)| {
            json!({"gate": "fixture_gate", "target": target, "name": name, "platforms": platforms})
        })
        .collect::<Vec<_>>();
    fs::create_dir_all(repository.join("tests/ci")).expect("table directory");
    fs::write(
        repository.join("tests/ci/workspace_required_tests.json"),
        serde_json::to_vec(&json!({"rows": rows})).expect("encode table"),
    )
    .expect("write table");
    fixture_git(&repository, &["init", "--quiet"]);
    fixture_git(
        &repository,
        &["add", "Cargo.toml", "Cargo.lock", "alpha", "tests"],
    );
    fixture_git(&repository, &["commit", "--quiet", "-m", "fixture"]);
    (temporary, repository, metadata)
}

fn required_report(repository: &Path) -> (Output, Value) {
    let report = repository.join("target/required.json");
    let output = full_runner(repository, &report, None);
    let value =
        serde_json::from_slice(&fs::read(&report).expect("read report")).expect("decode report");
    (output, value)
}

#[test]
fn required_names_that_did_not_pass_fail_the_run() {
    let (_temporary, repository, _) = required_rows_fixture(&[
        ("alpha/lib", "tests::present"),
        ("alpha/lib", "tests::missing"),
        ("alpha/lib", "tests::skipped"),
        ("alpha/lib", "tests::compiled_out"),
        ("alpha/test/empty", "anything"),
        ("alpha/test/absent", "anything"),
        ("alpha/lib", "tests::repeated"),
        ("alpha/lib", "tests::repeated"),
    ]);
    let (output, report) = required_report(&repository);
    assert!(!output.status.success());
    assert_eq!(report["state"], "failed");
    let required = &report["requiredTests"];
    assert_eq!(
        required["counts"],
        json!({"passed": 1, "failed": 7, "notRun": 0, "unproven": 0, "notApplicable": 0})
    );
    let reasons = required["failed"]
        .as_array()
        .expect("failed names")
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().expect("name"),
                entry["reason"].as_str().expect("reason"),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        reasons,
        [
            ("tests::missing", "no passing result line"),
            ("tests::skipped", "no passing result line"),
            ("tests::compiled_out", "no passing result line"),
            ("anything", "no passing result line"),
            ("anything", "target is absent from the complete target plan"),
            ("tests::repeated", "name is listed more than once"),
            ("tests::repeated", "name is listed more than once"),
        ]
    );
    assert_eq!(required["passed"][0]["name"], "tests::present");
    assert_eq!(required["rowPreservationChecked"], false);
}

#[test]
fn required_names_bind_to_a_clean_source_and_complete_execution() {
    let (_temporary, repository, _) = required_rows_fixture(&[("alpha/lib", "tests::present")]);
    let (output, report) = required_report(&repository);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let required = &report["requiredTests"];
    assert_eq!(
        required["counts"],
        json!({"passed": 1, "failed": 0, "notRun": 0, "unproven": 0, "notApplicable": 0})
    );
    assert_eq!(required["sourceUnchanged"], true);
    assert_eq!(
        required["passed"][0]["unmetObligations"],
        json!(["release"])
    );
    let execution = &required["executions"]["alpha/lib/alpha"];
    assert_eq!(execution["truncated"], false);
    assert_eq!(execution["exitCode"], 0);
    assert!(
        execution["stdoutBytes"]
            .as_u64()
            .is_some_and(|bytes| bytes > 0)
    );
    fs::write(repository.join("alpha/tests/empty.rs"), "\n").expect("change tracked source");
    let (output, report) = required_report(&repository);
    assert!(!output.status.success());
    assert_eq!(
        report["requiredTests"]["unproven"][0]["reason"],
        "source is not the clean unchanged revision"
    );
}

#[test]
fn required_names_of_an_unstarted_target_are_not_run() {
    let (_temporary, repository, metadata_path) = required_rows_fixture(&[
        ("alpha/lib", "tests::present"),
        ("beta/lib", "tests::other"),
        ("gamma/lib", "tests::gone"),
    ]);
    fs::write(
        repository.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"alpha\", \"beta\"]\n",
    )
    .expect("workspace manifest");
    fs::create_dir_all(repository.join("beta/src")).expect("second package");
    fs::write(
        repository.join("beta/Cargo.toml"),
        "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("second manifest");
    fs::write(repository.join("beta/src/lib.rs"), "").expect("second source");
    for arguments in [
        ["generate-lockfile", "--offline"].as_slice(),
        &["metadata", "--locked", "--format-version", "1", "--no-deps"],
    ] {
        let output = Command::new("cargo")
            .args(arguments)
            .current_dir(&repository)
            .output()
            .expect("prepare second package");
        assert!(output.status.success());
        if arguments[0] == "metadata" {
            let mut metadata: Value =
                serde_json::from_slice(&output.stdout).expect("decode metadata");
            metadata["packages"]
                .as_array_mut()
                .expect("packages")
                .retain(|package| package["name"] == "alpha");
            fs::write(
                &metadata_path,
                serde_json::to_vec(&metadata).expect("encode"),
            )
            .expect("save subset metadata");
        }
    }
    fixture_git(&repository, &["add", "Cargo.toml", "Cargo.lock", "beta"]);
    fixture_git(&repository, &["commit", "--quiet", "-m", "second package"]);
    let report_path = repository.join("target/required.json");
    let mut command = full_runner_command(&repository, &report_path, None);
    let output = command
        .arg("--metadata")
        .arg(&metadata_path)
        .output()
        .expect("run selected package");
    assert!(!output.status.success());
    let report: Value =
        serde_json::from_slice(&fs::read(&report_path).expect("report")).expect("decode");
    assert_eq!(
        report["requiredTests"]["counts"],
        json!({"passed": 1, "failed": 1, "notRun": 1, "unproven": 0, "notApplicable": 0})
    );
    assert_eq!(
        report["requiredTests"]["failed"][0]["reason"],
        "target is absent from the complete target plan"
    );
    assert_eq!(
        report["requiredTests"]["notRun"][0]["reason"],
        "target was not started in this run"
    );
}

#[path = "../src/workspace_package_runner/owed_checks_rule.rs"]
mod owed_checks_rule;

mod owed_check_rule {
    use super::NameVerdict;
    use super::owed_checks_rule::{judge_check, plan_check};

    #[derive(Debug, Eq, PartialEq)]
    enum OwedPlan {
        NotOwed,
        LeftToPackageRun,
        RunExact,
        NotRun,
    }

    #[derive(Debug, Eq, PartialEq)]
    enum CheckVerdict {
        Covered,
        Failed,
        NotRun,
    }

    fn all_passed(names: &[NameVerdict]) -> bool {
        !names.is_empty() && names.iter().all(|name| *name == NameVerdict::Passed)
    }

    #[test]
    fn owed_check_rule_plans_and_covers_only_the_stated_cases() {
        let names: [&[NameVerdict]; 6] = [
            &[],
            &[NameVerdict::Passed],
            &[NameVerdict::Passed, NameVerdict::Failed],
            &[NameVerdict::NotRun],
            &[NameVerdict::Unproven],
            &[NameVerdict::NotApplicable],
        ];
        for bits in 0_u8..16 {
            let [first, second, third, fourth] =
                [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0];
            let plan = plan_check!(first, second, third, fourth);
            assert_eq!(plan == OwedPlan::NotOwed, !first);
            assert_eq!(
                plan == OwedPlan::LeftToPackageRun,
                first && fourth && second
            );
            assert_eq!(
                plan == OwedPlan::RunExact,
                first && fourth && !second && third
            );
            for set in names {
                let verdict = judge_check!(first, second, third, fourth, set, all_passed);
                assert_eq!(
                    verdict == CheckVerdict::Covered,
                    first && second && third && fourth && all_passed(set)
                );
                assert_eq!(verdict == CheckVerdict::NotRun, first && !third);
            }
        }
    }
}
