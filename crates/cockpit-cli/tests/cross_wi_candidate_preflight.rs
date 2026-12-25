#[cfg(target_os = "linux")]
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;

#[cfg(target_os = "linux")]
#[path = "support/case_step_trace.rs"]
mod case_step_trace;

use cockpit_cli::cross_wi_acceptance::parse_runtime_evidence;
use cockpit_core::Digest;

#[cfg(target_os = "linux")]
use cockpit_cli::cross_wi_acceptance::{COMMAND, GATE_ID, bind_registered_runtime};
#[cfg(target_os = "linux")]
use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
#[cfg(target_os = "linux")]
use std::{
    io::Write,
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, Output},
    time::Duration,
};

#[path = "support/cross_wi_acceptance_fixture.rs"]
mod receipt_fixture;

#[test]
fn cross_wi_candidate_preflight_refuses_missing_or_foreign_evidence() {
    let expected = Digest::sha256_bytes(b"current fixture Runtime");
    assert!(parse_runtime_evidence("", &expected).is_err());
    assert!(parse_runtime_evidence("{}", &expected).is_err());
    let mut receipt = receipt_fixture::complete_report();
    let foreign = serde_json::to_string(&receipt).unwrap();
    let error = parse_runtime_evidence(&foreign, &expected).unwrap_err();
    assert!(
        error.to_string().contains("different Runtime digest"),
        "{error:#}"
    );
    receipt["currentRuntimeDigest"] = serde_json::json!(expected);
    let matching = serde_json::to_string(&receipt).unwrap();
    assert_eq!(
        parse_runtime_evidence(&matching, &expected).unwrap(),
        receipt
    );
    receipt["affectedProcessDeniedBeforeSpawn"] = serde_json::json!(false);
    assert!(parse_runtime_evidence(&serde_json::to_string(&receipt).unwrap(), &expected).is_err());
}

#[cfg(target_os = "linux")]
fn runtime_digest(binary: &Path) -> Digest {
    format!(
        "sha256:{}",
        cockpit_release::manifest::sha256_file(binary).unwrap()
    )
    .parse()
    .unwrap()
}

#[cfg(target_os = "linux")]
fn unique_cargo_detail(stderr: &str) -> Option<String> {
    let mut os_errors = stderr
        .split("(os error ")
        .skip(1)
        .filter_map(|row| row.split_once(')').map(|(code, _)| code))
        .filter_map(|code| code.parse::<u16>().ok())
        .filter(|code| (1..=4095).contains(code));
    if let Some(first) = os_errors.next()
        && os_errors.all(|code| code == first)
    {
        return Some(format!("os-{first}"));
    }
    let mut rustc_errors = stderr.lines().filter_map(|line| {
        let (code, _) = line
            .trim_start()
            .strip_prefix("error[E")?
            .split_once("]:")?;
        (code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit())).then_some(code)
    });
    let first = rustc_errors.next()?;
    rustc_errors
        .all(|code| code == first)
        .then(|| format!("rustc-{first}"))
}

#[cfg(target_os = "linux")]
fn forward_example_trace(stderr: &str) -> Option<String> {
    let mut active = None;
    for (index, line) in stderr
        .lines()
        .filter_map(|line| line.strip_prefix("COCKPIT_CROSS_WI_EXAMPLE:"))
        .enumerate()
    {
        if index >= 160 {
            return None;
        }
        let mut parts = line.split(':');
        let case = parts.next()?;
        let phase = parts.next()?;
        let edge = parts.next()?;
        let elapsed: u32 = parts.next()?.parse().ok()?;
        let detail = format!("example-{case}/{phase}");
        if parts.next().is_some()
            || elapsed > 900_000
            || !cockpit_cli::cross_wi_acceptance::valid_example_diagnostic(&detail)
        {
            return None;
        }
        match (edge, active) {
            ("in", None) if elapsed == 0 => active = Some((case, phase)),
            ("out", Some(previous)) if previous == (case, phase) => active = None,
            _ => return None,
        }
        let _ = writeln!(
            std::io::stderr().lock(),
            "COCKPIT_CROSS_WI_EXAMPLE:{case}:{phase}:{edge}:{elapsed}"
        );
    }
    let (case, phase) = active?;
    Some(format!("example-{case}/{phase}"))
}

#[cfg(target_os = "linux")]
fn report_inner_cargo_failure(output: &Output, example_location: Option<String>) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let lines = || stderr.lines().map(str::trim_start);
    let stage = if lines().any(|line| line.starts_with("error: could not compile ")) {
        "compile"
    } else if lines().any(|line| {
        line.starts_with("error: failed to get ")
            || line.starts_with("error: no matching package named ")
            || line.starts_with("error: failed to download ")
    }) {
        "resolve"
    } else if lines().any(|line| {
        line.starts_with("error: process didn't exit successfully: ")
            || line.starts_with("Error: ")
            || line.contains(" panicked at ")
    }) {
        "run"
    } else {
        "unknown"
    };
    let mut causes = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("COCKPIT_CROSS_WI_DETAIL:"));
    let cause = causes.next().filter(|cause| {
        cockpit_cli::cross_wi_acceptance::composition_failure_class(cause).is_some()
            && causes.next().is_none()
    });
    let example_location = example_location.map(|location| {
        if let Some(cause) = cause {
            let precise = format!("{location}+{cause}");
            if cockpit_cli::cross_wi_acceptance::valid_example_diagnostic(&precise) {
                return precise;
            }
        }
        location
    });
    let status = output.status;
    if let Some((kind, value)) = status
        .code()
        .filter(|value| (1..=255).contains(value))
        .map(|value| ("exit", value))
        .or_else(|| {
            status
                .signal()
                .filter(|value| (1..=127).contains(value))
                .map(|value| ("signal", value))
        })
    {
        let detail = example_location
            .filter(|_| stage == "run")
            .or_else(|| unique_cargo_detail(&stderr))
            .map(|detail| format!(":{detail}"))
            .unwrap_or_default();
        let _ = writeln!(
            std::io::stderr().lock(),
            "COCKPIT_CROSS_WI_CARGO_FAILURE:{kind}:{value}:{stage}{detail}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime() {
    const CASE: &str = "cross_wi";
    let command = case_step_trace::step(CASE, "registration", || {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == GATE_ID)
            .unwrap();
        assert!(gate.command.iter().map(String::as_str).eq(COMMAND));
        gate.command.clone()
    });
    let repo = case_step_trace::step(CASE, "checkout", || {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    });
    let (runtime_fixture, runtime) = case_step_trace::step(CASE, "pin_cli", || {
        let fixture = tempfile::tempdir().expect("fixture CLI directory");
        let binary = pinned_fixture_cli::pin_fixture_cli(fixture.path());
        (fixture, Path::new(&binary).canonicalize().unwrap())
    });
    let expected = case_step_trace::step(CASE, "hash_cli", || runtime_digest(&runtime));
    let arguments = case_step_trace::step(CASE, "bind_invocation", || {
        let arguments = bind_registered_runtime(&command, &runtime).unwrap();
        let mut unregistered = command;
        unregistered.pop();
        assert!(bind_registered_runtime(&unregistered, &runtime).is_err());
        arguments
    });
    let mut command = Command::new(env!("CARGO"));
    command
        .args(&arguments[1..])
        .current_dir(&repo)
        .env("CARGO_NET_OFFLINE", "true")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_TERMINAL_PROMPT", "0");
    let output = case_step_trace::step(CASE, "cargo_probe", || {
        cockpit_agent::run_bounded_probe(command, Duration::from_secs(600), 512 * 1024, 512 * 1024)
            .unwrap_or_else(|error| {
                panic!("registered cross-WI conformance did not complete: {error:#}")
            })
    });
    let example_location = forward_example_trace(&String::from_utf8_lossy(&output.stderr));
    case_step_trace::step(CASE, "cargo_status", || {
        if !output.status.success() {
            report_inner_cargo_failure(&output, example_location);
        }
        assert!(
            output.status.success(),
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    });
    let receipt = case_step_trace::step(CASE, "decode_receipt", || {
        let stdout = String::from_utf8(output.stdout).unwrap();
        parse_runtime_evidence(&stdout, &expected).unwrap_or_else(|error| {
            panic!("registered cross-WI conformance evidence is invalid: {error:#}")
        })
    });
    case_step_trace::step(CASE, "verify_receipt", || {
        assert_eq!(receipt["currentRuntimeVersion"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            runtime_digest(&runtime),
            expected,
            "Runtime changed during the verification"
        );
    });
    drop(runtime_fixture);
}
