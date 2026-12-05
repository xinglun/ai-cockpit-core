use serde_json::Value;
use std::io::Write;
use std::process::{Command, Output};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
}

fn fixture(mode: &str) -> Output {
    let fixture_executable = std::env::current_exe().expect("resolve fixture executable");
    cli()
        .args(["__no-warnings", "--"])
        .arg(fixture_executable)
        .args(["--exact", "warning_wrapper_child_fixture", "--nocapture"])
        .env("COCKPIT_NO_WARNING_FIXTURE", mode)
        .output()
        .expect("run warning wrapper")
}

#[test]
fn warning_wrapper_child_fixture() {
    let Some(mode) = std::env::var_os("COCKPIT_NO_WARNING_FIXTURE") else {
        return;
    };
    match mode.to_string_lossy().as_ref() {
        "clean" => {
            println!("child stdout marker");
            println!("test warning_parser_rejects_error ... ok");
            println!("business error handled correctly");
            println!(r#"{{"fixture":"warning: unused"}}"#);
            println!("quoted fixture: 'warning: unused'");
            println!("0 warnings found");
            eprintln!("child stderr marker");
        }
        "warning" => eprintln!("warning: fixture diagnostic"),
        "large" => {
            print!("{}", "x".repeat(200_000));
            println!();
            println!("warning: emitted after large output");
        }
        "failure" => {
            eprintln!("warning: child failed");
            std::process::exit(7);
        }
        _ => std::process::exit(64),
    }
}

#[test]
fn clean_child_streams_are_forwarded_and_succeed() {
    let output = fixture("clean");
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("child stdout marker"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("child stderr marker"));
}

#[test]
fn warning_child_is_forwarded_and_fails_quality_gate() {
    let output = fixture("warning");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("warning: fixture diagnostic"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("zero warnings is required"));
}

#[test]
fn warning_after_large_stream_is_forwarded_and_fails() {
    let output = fixture("large");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.len() >= 200_000);
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("warning: emitted after large output")
    );
}

#[test]
fn child_failure_status_takes_priority_over_warning_failure() {
    let output = fixture("failure");
    assert_eq!(output.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&output.stderr).contains("warning: child failed"));
}

#[test]
fn unavailable_quality_command_is_reported_as_launch_failure() {
    let directory = tempfile::tempdir().unwrap();
    let unavailable = directory.path().join("unavailable-quality-command");
    let output = cli()
        .args(["__no-warnings", "--"])
        .arg(unavailable)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("start quality command:"), "{output:?}");
    assert!(
        !diagnostic.contains("zero warnings is required"),
        "{output:?}"
    );
}

#[test]
fn stdin_scan_returns_only_diagnostics_as_json() {
    let mut child = cli()
        .args(["__no-warnings", "--scan-stdin"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn scanner");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            b"ordinary warning word\n\x1b[31mwarning: colored diagnostic\x1b[0m\n[diagnostic truncated]\n[output truncated]\nWarning: truncated output was clipped\n",
        )
        .unwrap();
    let output = child.wait_with_output().expect("read scanner result");
    assert_eq!(output.status.code(), Some(0));
    let diagnostics: Vec<String> = serde_json::from_slice::<Value>(&output.stdout)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        diagnostics,
        [
            "warning: colored diagnostic",
            "[diagnostic truncated]",
            "[output truncated]",
            "Warning: truncated output was clipped"
        ]
    );
}

#[test]
fn stdin_scan_rejects_invalid_utf8() {
    let mut child = cli()
        .args(["__no-warnings", "--scan-stdin"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn scanner");
    child.stdin.take().unwrap().write_all(&[0xff]).unwrap();
    let output = child.wait_with_output().expect("read scanner result");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("must be UTF-8"));
}

#[test]
fn check_log_rejects_warnings_and_requires_regular_file() {
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("complete.log");
    std::fs::write(&log, "build completed\n").unwrap();
    let clean = cli()
        .args(["__no-warnings", "--check-log"])
        .arg(&log)
        .output()
        .unwrap();
    assert_eq!(clean.status.code(), Some(0));

    std::fs::write(&log, "build completed\nWARNING: fixture warning\n").unwrap();
    let output = cli()
        .args(["__no-warnings", "--check-log"])
        .arg(&log)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("WARNING: fixture warning"));

    let missing = cli()
        .args(["__no-warnings", "--check-log"])
        .arg(directory.path().join("missing.log"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));

    #[cfg(unix)]
    {
        let link = directory.path().join("link.log");
        std::os::unix::fs::symlink(&log, &link).unwrap();
        let output = cli()
            .args(["__no-warnings", "--check-log"])
            .arg(link)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("complete regular quality log"));
    }
}
