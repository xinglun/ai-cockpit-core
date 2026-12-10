use super::manifest_native_retry::{Fixture, run};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    process,
};

const PRIMARY: &str = "fixture_a_primary";
const DEPENDENT: &str = "fixture_b_dependent";
const SECONDARY: &str = "fixture_c_secondary";
const FAILURE: &str = "lifecycle_transition_stale";

#[test]
#[ignore = "subprocess fixture"]
fn write_large_failure() {
    let mut output = io::stdout().lock();
    writeln!(output).unwrap();
    writeln!(
        output,
        "{}",
        json!({"diagnostic":{"field":"state","expected":"current"},"state":"failed"})
    )
    .unwrap();
    writeln!(output, "{FAILURE} alpha").unwrap();
    output.write_all(&[b' '; 40_000]).unwrap();
    writeln!(output, "outside-the-diagnostic-limit").unwrap();
    output.flush().unwrap();
    process::exit(7);
}

#[test]
#[ignore = "subprocess fixture"]
fn write_small_failure() {
    let mut output = io::stdout().lock();
    writeln!(output, "{FAILURE} beta").unwrap();
    output.flush().unwrap();
    process::exit(9);
}

#[test]
#[ignore = "subprocess fixture"]
fn mark_dependent_started() {
    fs::write("target/dependent-started", []).unwrap();
}

fn command(test: &str) -> Value {
    json!([
        std::env::current_exe().unwrap(),
        "--exact",
        format!("manifest_native_diagnostics::{test}"),
        "--ignored",
        "--nocapture",
    ])
}

fn gate(id: &str, command: Value, dependencies: &[&str]) -> Value {
    json!({
        "category": "fixture",
        "id": id,
        "minimumProfile": "light",
        "impactInputs": ["**"],
        "dependsOn": dependencies,
        "command": command,
    })
}

fn assert_blocked(fixture: &Fixture, report: &Value) {
    let dependent = &report["gates"][1];
    assert_eq!(dependent["id"], DEPENDENT);
    assert_eq!(dependent["state"], "blocked");
    assert_eq!(dependent["blockedBy"], json!([PRIMARY]));
    assert!(!fixture.path().join("target/dependent-started").exists());
}

#[test]
fn portable_native_manifest_bounds_diagnostics_and_deduplicates_failure_roots() {
    let fixture = Fixture::new(json!([
        gate(PRIMARY, command("write_large_failure"), &[]),
        gate(DEPENDENT, command("mark_dependent_started"), &[PRIMARY]),
        gate(SECONDARY, command("write_small_failure"), &[]),
    ]));
    let (output, report) = run(fixture.path(), "diagnostic-failure");
    assert_eq!(output.status.code(), Some(1), "{output:?}\n{report}");
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!([PRIMARY, SECONDARY]));
    assert_eq!(report["gates"].as_array().unwrap().len(), 3);
    assert_blocked(&fixture, &report);

    let primary = &report["gates"][0];
    let secondary = &report["gates"][2];
    assert_eq!(
        primary["diagnostic"],
        json!({"field":"state","expected":"current"})
    );
    for (gate, id, status, marker, truncated) in [
        (primary, PRIMARY, 7, "alpha", true),
        (secondary, SECONDARY, 9, "beta", false),
    ] {
        assert_eq!(gate["id"], id);
        assert_eq!(gate["state"], "failed");
        assert_eq!(gate["exitCode"], status);
        assert_eq!(gate["failureCode"], FAILURE);
        assert_eq!(gate["diagnosticTruncated"], truncated);
        let path = gate["diagnosticPath"].as_str().unwrap();
        let log = fs::read_to_string(fixture.path().join(path)).unwrap();
        assert!(log.contains(marker));
        assert_eq!(
            gate["diagnosticDigest"],
            cockpit_core::Digest::sha256_bytes(log.as_bytes()).to_string()
        );
        assert_eq!(log.ends_with("\n[diagnostic truncated]\n"), truncated);
        assert!(!log.contains("outside-the-diagnostic-limit"));
    }
    assert_ne!(primary["diagnosticPath"], secondary["diagnosticPath"]);
    assert_ne!(primary["diagnosticDigest"], secondary["diagnosticDigest"]);
    let roots = report["failureRoots"].as_array().unwrap();
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], FAILURE);
    assert_eq!(roots[0]["gateId"], PRIMARY);
    assert_eq!(roots[0]["diagnosticPath"], primary["diagnosticPath"]);
}

#[test]
fn portable_native_manifest_attributes_launch_failure_without_running_dependent() {
    let fixture = Fixture::new(json!([
        gate(PRIMARY, json!(["./missing-fixture-executable"]), &[]),
        gate(DEPENDENT, command("mark_dependent_started"), &[PRIMARY]),
    ]));
    let (output, report) = run(fixture.path(), "launch-failure");
    assert_eq!(output.status.code(), Some(1), "{output:?}\n{report}");
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!([PRIMARY]));
    assert_eq!(report["gates"].as_array().unwrap().len(), 2);
    assert_blocked(&fixture, &report);
    let gate = &report["gates"][0];
    assert_eq!(gate["id"], PRIMARY);
    assert_eq!(gate["state"], "failed");
    assert_eq!(gate["failureCode"], format!("gate_launch_failed:{PRIMARY}"));
    assert_eq!(gate["launchError"], "gate command could not be started");
    assert_eq!(gate["exitCode"], Value::Null);
    let roots = report["failureRoots"].as_array().unwrap();
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], gate["failureCode"]);
    assert_eq!(roots[0]["gateId"], PRIMARY);
}
