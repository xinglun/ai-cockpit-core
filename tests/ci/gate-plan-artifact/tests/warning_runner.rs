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
