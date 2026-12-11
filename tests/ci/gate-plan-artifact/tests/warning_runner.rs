use std::{env, fs, process::Command};

#[test]
fn standalone_runner_preserves_output_warning_failure_and_child_status() {
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("command.rs");
    let executable = scratch
        .path()
        .join(format!("command{}", env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        r#"fn main() {
    println!("captured stdout");
    match std::env::args().nth(1).as_deref() {
        Some("warning") => eprintln!("warning: captured diagnostic"),
        Some("failure") => std::process::exit(17),
        _ => eprintln!("captured stderr"),
    }
}"#,
    )
    .unwrap();
    let result = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let runner = env!("CARGO_BIN_EXE_cockpit-ci-build-warning-runner");
    for (argument, expected, stderr) in [
        ("clean", 0, "captured stderr"),
        ("warning", 1, "warning: captured diagnostic"),
        ("failure", 17, ""),
    ] {
        let result = Command::new(runner)
            .args(["check-command", "--"])
            .arg(&executable)
            .arg(argument)
            .env_remove("GITHUB_WORKSPACE")
            .env_remove("RUNNER_TEMP")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected), "{result:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            "captured stdout"
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(stderr),
            "{result:?}"
        );
    }
}

#[test]
fn standalone_runner_requires_real_nonempty_outer_libtest_completion() {
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("suite.rs");
    let executable = scratch
        .path()
        .join(format!("suite{}", env::consts::EXE_SUFFIX));
    fs::write(
        &source,
        r#"#[test]
fn leaf() {}

#[test]
fn outer() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "leaf"])
        .status()
        .unwrap();
    assert!(child.success());
}

#[test]
fn outer_aborted() {
    outer();
    std::process::exit(23);
}"#,
    )
    .unwrap();
    let build = Command::new("rustc")
        .args(["--test"])
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let runner = env!("CARGO_BIN_EXE_cockpit-ci-build-warning-runner");
    for (filter, expected) in [("outer", 0), ("empty", 1), ("outer_aborted", 23)] {
        let result = Command::new(runner)
            .args(["check-command", "--require-test-result", "--"])
            .arg(&executable)
            .args(["--exact", "--nocapture", filter])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(expected), "{result:?}");
        let stdout = String::from_utf8(result.stdout).unwrap();
        match filter {
            "outer" => assert_eq!(stdout.matches("test result: ok. 1 passed").count(), 2),
            "empty" => {
                assert!(stdout.contains("test result: ok. 0 passed"));
                assert!(
                    String::from_utf8(result.stderr)
                        .unwrap()
                        .contains("nonempty")
                );
            }
            _ => assert_eq!(stdout.matches("test result: ok. 1 passed").count(), 1),
        }
    }
}
