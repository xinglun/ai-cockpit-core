use serde_json::{Value, json};
use std::fs;

use super::{fixture, git, run_rust_local_gates_with_tools};

const GATE: &str = "fixture_structured_failure";

#[test]
fn rust_local_entry_preserves_manifest_structured_diagnostic() {
    let root = fixture(
        r#"printf '%s\n' '{"diagnostic":{"actual":"bad","expected":"ok","field":"state","file":"docs/index.md"},"state":"failed"}'
printf '%40000s\n' 'outside-the-diagnostic-limit'
exit 7"#,
        "exit 99",
        "docs/fixture.md",
    );
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("read fixture manifest"))
            .expect("parse fixture manifest");
    let gates = manifest["gates"].as_array_mut().expect("fixture gate list");
    gates.truncate(1);
    gates[0]["id"] = json!(GATE);
    gates[0]["impactInputs"] = json!(["**"]);
    fs::write(
        &manifest_path,
        serde_json::to_vec(&manifest).expect("serialize fixture manifest"),
    )
    .expect("write fixture manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "structured-report",
        "HEAD~1",
        &manifest_path,
        20,
        &[],
        None,
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "report: {report}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!([GATE]));
    assert_eq!(report["gates"].as_array().expect("gate results").len(), 1);
    let gate = &report["gates"][0];
    assert_eq!(gate["state"], "failed");
    assert_eq!(gate["exitCode"], 7);
    assert_eq!(gate["failureCode"], format!("quality_gate_failed:{GATE}"));
    assert_eq!(
        gate["diagnostic"],
        json!({"actual": "bad", "expected": "ok", "field": "state", "file": "docs/index.md"})
    );
    assert_eq!(gate["diagnosticTruncated"], true);
    let path = gate["diagnosticPath"]
        .as_str()
        .expect("persisted diagnostic path");
    let log = fs::read_to_string(root.path().join(path)).expect("persisted diagnostic text");
    assert!(log.ends_with("\n[diagnostic truncated]\n"));
    assert!(!log.contains("outside-the-diagnostic-limit"));
    assert_eq!(
        gate["diagnosticDigest"],
        cockpit_core::Digest::sha256_bytes(log.as_bytes()).to_string()
    );
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["code"], gate["failureCode"]);
    assert_eq!(roots[0]["diagnosticPath"], gate["diagnosticPath"]);
}
