#[path = "support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

use std::path::Path;
use std::process::Command;

fn runner() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"))
}

#[test]
fn observer_preserves_arguments_threads_and_child_status() {
    let temp = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let probe = temp
        .path()
        .join("observer-probe")
        .with_extension(std::env::consts::EXE_EXTENSION);
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let build = Command::new(compiler)
        .arg(root.join("tests/common/coverage/observer_probe.rs"))
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    for (name, args, expected, code) in [
        (
            "composition",
            &["--nocapture", "--test-threads=4", "scenario_filter"][..],
            "threads=1\n--test-threads=1\n--nocapture\nscenario_filter\n",
            0,
        ),
        (
            "collaboration_admission",
            &["--test-threads", "4", "--exact", "target_test"],
            "threads=1\n--test-threads=1\n--exact\ntarget_test\n",
            0,
        ),
        (
            "cockpit_verification",
            &["--nocapture", "--test-threads=4", "observer_scenario"],
            "threads=1\n--test-threads=1\n--nocapture\nobserver_scenario\n",
            0,
        ),
        (
            "collaboration_scenario_matrix",
            &["--test-threads", "4", "--exact", "composition_scenario"],
            "threads=1\n--test-threads=1\n--exact\ncomposition_scenario\n",
            0,
        ),
        (
            "ordinary_test",
            &["--test-threads=4", "ordinary_filter"],
            "threads=8\n--test-threads=4\nordinary_filter\n",
            0,
        ),
        ("ordinary_no_args", &[], "threads=8\n", 0),
        ("composition", &[], "threads=1\n--test-threads=1\n", 0),
        (
            "ordinary_failure",
            &["--exact", "ordinary_filter"],
            "threads=8\n--exact\nordinary_filter\n",
            17,
        ),
    ] {
        let target = temp
            .path()
            .join(format!("{name}-0123456789abcdef"))
            .with_extension(std::env::consts::EXE_EXTENSION);
        isolated_executable_copy::copy(&probe, &target, std::time::Duration::from_secs(120))
            .unwrap();
        let mut native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        native.arg("__process-observer-test-runner");
        let invoke = |mut runner: Command| {
            let output = runner
                .arg(&target)
                .args(args)
                .env(
                    "AI_COCKPIT_PROCESS_OBSERVER_LOCK",
                    temp.path().join("observer.lock"),
                )
                .env("OBSERVER_PROBE_EXIT", code.to_string())
                .env("RUST_TEST_THREADS", "8")
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(code), "{name}: {output:?}");
            assert_eq!(output.stdout, expected.as_bytes(), "{name}");
            output.stderr
        };
        assert_eq!(invoke(native), invoke(runner()), "{name}");
    }
}

#[test]
fn cargo_coordinators_leave_the_observer_lock_available_for_nested_tests() {
    let temp = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let probe = temp
        .path()
        .join("observer-probe")
        .with_extension(std::env::consts::EXE_EXTENSION);
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let build = Command::new(compiler)
        .arg(root.join("tests/common/coverage/observer_probe.rs"))
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let lock = temp.path().join("nested-observer.lock");
    let registered_command = &cockpit_verification::gate_plan::REPOSITORY_PRECHECK_COMMAND;
    let [mode] = registered_command
        .split(|argument| *argument == "--")
        .nth(1)
        .unwrap()
    else {
        panic!("registered repository precheck must have one bounded mode");
    };
    let documentation_args = cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND
        .split(|argument| *argument == "--")
        .nth(1)
        .unwrap();
    let mut altered_documentation = documentation_args.to_vec();
    altered_documentation[2] = "another-receipt.json";
    for (program, arguments, exit_code) in [
        ("ai-cockpit", documentation_args, 0),
        ("ai-cockpit", &altered_documentation, 23),
        ("cockpit-repository-prechecks", &[][..], 0),
        ("cockpit-repository-prechecks", &["--repo", "."], 0),
        ("cockpit-repository-prechecks", &[*mode], 0),
        ("cockpit-repository-prechecks", &[*mode, "unexpected"], 23),
        (
            "cockpit-resource-finalization-markers",
            &["--regression"],
            23,
        ),
        ("cockpit-resource-finalization-markers", &["."], 23),
        (
            "repository_prechecks_regression-0123456789abcdef",
            &["--test-threads=1"],
            0,
        ),
        ("repository_prechecks_regression-other", &[], 23),
        (
            "ai-cockpit",
            &["__source-repository-prechecks", "--repo", "."],
            0,
        ),
        (
            "ai-cockpit",
            &[
                "__workflow-source-facts",
                "--repo",
                ".",
                "full-shared-convergence",
            ],
            0,
        ),
        (
            "ai-cockpit",
            &["__workflow-source-facts", "--repo", ".", "head"],
            23,
        ),
        (
            "ai-cockpit",
            &[
                "__workflow-source-facts",
                "--repo",
                ".",
                "quality-route-regression",
            ],
            0,
        ),
        ("ordinary_test-0123456789abcdef", &[], 23),
    ] {
        let executable = temp
            .path()
            .join(program)
            .with_extension(std::env::consts::EXE_EXTENSION);
        isolated_executable_copy::copy(&probe, &executable, std::time::Duration::from_secs(120))
            .unwrap();
        let output = runner()
            .arg(executable)
            .args(arguments)
            .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
            .env("OBSERVER_PROBE_REQUIRE_UNLOCKED", &lock)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(exit_code),
            "{program} {arguments:?}: {output:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn observer_reports_lock_open_failure_before_running_the_test() {
    let temp = tempfile::tempdir().unwrap();
    let lock = temp.path().join("missing").join("observer.lock");
    let output = runner()
        .args(["/bin/echo", "test executed"])
        .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(66), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("open process observer lock"));
}

#[cfg(unix)]
#[test]
fn observer_holds_exclusion_until_a_live_descendant_exits() {
    use std::fs::{OpenOptions, TryLockError};
    use std::process::Stdio;
    use std::thread;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let probe = temp.path().join("ordinary-probe");
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let build = Command::new(compiler)
        .arg(root.join("tests/common/coverage/observer_probe.rs"))
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let mut native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    native.arg("__process-observer-test-runner");
    for (mode, mut observer) in [("standalone", runner()), ("internal", native)] {
        let lock = temp.path().join(format!("{mode}.lock"));
        let alive = temp.path().join(format!("{mode}.alive"));
        let release = temp.path().join(format!("{mode}.release"));
        let status = observer
            .arg(&probe)
            .env("AI_COCKPIT_PROCESS_OBSERVER_LOCK", &lock)
            .env("OBSERVER_PROBE_ALIVE", &alive)
            .env("OBSERVER_PROBE_RELEASE", &release)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(17), "{mode}");

        let deadline = Instant::now() + Duration::from_secs(3);
        while !alive.is_file() {
            assert!(
                Instant::now() < deadline,
                "{mode}: descendant did not start"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let peer = OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock)
            .unwrap();
        let excluded_while_descendant_alive =
            matches!(peer.try_lock(), Err(TryLockError::WouldBlock));
        std::fs::write(&release, []).unwrap();
        assert!(
            excluded_while_descendant_alive,
            "{mode}: peer acquired the lock before the descendant exited"
        );

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match peer.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {
                    assert!(
                        Instant::now() < deadline,
                        "{mode}: descendant did not release the lock"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("{mode}: unexpected lock error: {error}"),
            }
        }
    }
}

#[test]
fn observer_without_an_executable_returns_usage_failure() {
    let output = runner().output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        output.stderr,
        b"Cargo test runner received no test executable\n",
    );
}

#[cfg(windows)]
#[test]
fn observer_default_lock_respects_windows_temp_directory() {
    let temp = tempfile::tempdir().unwrap();
    let output = runner()
        .arg(temp.path().join("nonexistent-probe.exe"))
        .env("TMP", temp.path())
        .env("TEMP", temp.path())
        .env("UID", "test-observer")
        .env_remove("TMPDIR")
        .env_remove("AI_COCKPIT_PROCESS_OBSERVER_LOCK")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(69), "{output:?}");
    assert!(
        temp.path()
            .join("ai-cockpit-process-observer-test-observer.lock")
            .is_file()
    );
}
