use cockpit_cli::cross_wi_acceptance::parse_runtime_evidence;
use cockpit_core::Digest;

#[cfg(target_os = "linux")]
use cockpit_cli::cross_wi_acceptance::{COMMAND, GATE_ID, bind_registered_runtime};
#[cfg(target_os = "linux")]
use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
#[cfg(target_os = "linux")]
use std::{path::Path, process::Command, time::Duration};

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
#[test]
fn cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime() {
    let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == GATE_ID)
        .unwrap();
    assert!(gate.command.iter().map(String::as_str).eq(COMMAND));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let runtime = Path::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .canonicalize()
        .unwrap();
    let expected = runtime_digest(&runtime);
    let arguments = bind_registered_runtime(&gate.command, &runtime).unwrap();
    let mut unregistered = gate.command.clone();
    unregistered.pop();
    assert!(bind_registered_runtime(&unregistered, &runtime).is_err());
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
    let output =
        cockpit_agent::run_bounded_probe(command, Duration::from_secs(600), 512 * 1024, 512 * 1024)
            .unwrap_or_else(|error| {
                panic!("registered cross-WI conformance did not complete: {error:#}")
            });
    if !output.status.success() {
        use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{self, RefusalDiagnostic};
        let stderr = String::from_utf8_lossy(&output.stderr);
        if let Ok(complete) = std::str::from_utf8(&output.stderr)
            && let Some(observation) =
                RefusalDiagnostic::from_fixture(output.status.code(), complete)
        {
            eprintln!("{}", observation.test_frame());
        }
        panic!(
            "{}: {}",
            output.status,
            stderr
                .split_inclusive('\n')
                .filter(|line| !refusal_diagnostic::reserved_line(line))
                .collect::<String>(),
        );
    }
    let stdout = String::from_utf8(output.stdout).unwrap();
    let receipt = parse_runtime_evidence(&stdout, &expected).unwrap_or_else(|error| {
        panic!("registered cross-WI conformance evidence is invalid: {error:#}")
    });
    assert_eq!(receipt["currentRuntimeVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        runtime_digest(&runtime),
        expected,
        "Runtime changed during the verification"
    );
}
