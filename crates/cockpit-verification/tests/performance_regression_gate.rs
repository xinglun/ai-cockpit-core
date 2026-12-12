use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cockpit-performance-regression-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create fixture directory");
        Self(path)
    }

    fn write(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, serde_json::to_vec(value).expect("serialize fixture"))
            .expect("write fixture");
        path
    }

    fn root(&self) -> &Path {
        &self.0
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn evidence(samples: Value, budgets: Value) -> Value {
    json!({
        "schemaVersion": 1,
        "runtimeVersion": "1.1.5",
        "runtimeDigest": format!("sha256:{}", "a".repeat(64)),
        "repositoryId": format!("sha256:{}", "b".repeat(64)),
        "samples": samples,
        "budgets": budgets
    })
}

fn invoke(baseline: &Value, candidate: &Value) -> (Fixture, Output) {
    let fixture = Fixture::new();
    let baseline_path = fixture.write("baseline.json", baseline);
    let candidate_path = fixture.write("candidate.json", candidate);
    let binary = std::env::var_os("CARGO_BIN_EXE_cockpit-performance-regression-gate")
        .expect("Cargo exposes the performance gate binary to integration tests");
    let output = Command::new(binary)
        .arg(baseline_path)
        .arg(candidate_path)
        .output()
        .expect("run performance gate");
    (fixture, output)
}

#[test]
fn matching_identity_and_within_budget_evidence_passes() {
    let baseline = evidence(
        json!([]),
        json!([
            {"name":"compile", "maxElapsedMs":100},
            {"name":"parse", "maxElapsedMs":50}
        ]),
    );
    let candidate = evidence(
        json!([
            {"name":"compile", "elapsedMs":80, "iterations":1},
            {"name":"parse", "elapsedMs":50, "iterations":3}
        ]),
        json!([]),
    );

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        "{\"budgets\": 2, \"state\": \"passed\"}\n"
    );
}

#[test]
fn runtime_identity_mismatch_is_rejected() {
    let baseline = evidence(json!([]), json!([]));
    let mut candidate = evidence(json!([]), json!([]));
    candidate["runtimeVersion"] = json!("1.1.6");

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("identity mismatch for runtimeVersion")
    );
}

#[test]
fn json_identity_and_schema_follow_python_scalar_equality() {
    let baseline = evidence(json!([]), json!([{"name":1, "maxElapsedMs":100}]));
    let mut candidate = evidence(
        json!([{"name":true, "elapsedMs":50, "iterations":1}]),
        json!([]),
    );
    candidate["schemaVersion"] = json!(1.0);

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        "{\"budgets\": 1, \"state\": \"passed\"}\n"
    );
}

#[test]
fn runtime_digest_and_repository_identity_mismatches_are_rejected() {
    let baseline = evidence(json!([]), json!([]));
    for field in ["runtimeDigest", "repositoryId"] {
        let mut candidate = evidence(json!([]), json!([]));
        candidate[field] = json!(format!("sha256:{}", "c".repeat(64)));

        let (_fixture, output) = invoke(&baseline, &candidate);

        assert_eq!(output.status.code(), Some(1), "{field}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains(&format!("identity mismatch for {field}")),
            "{field}"
        );
    }
}

#[test]
fn over_budget_sample_fails_with_the_declared_measurement() {
    let baseline = evidence(json!([]), json!([{"name":"compile", "maxElapsedMs":100}]));
    let candidate = evidence(
        json!([{"name":"compile", "elapsedMs":101, "iterations":1}]),
        json!([]),
    );

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        "{\"failures\": [\"budget_exceeded:compile:101>100\"], \"state\": \"failed\"}\n"
    );
}

#[test]
fn missing_malformed_and_zero_iteration_samples_fail_closed() {
    let baseline = evidence(
        json!([]),
        json!([
            {"name":"compile", "maxElapsedMs":100},
            {"name":"parse", "maxElapsedMs":50},
            {"name":"link", "maxElapsedMs":80}
        ]),
    );
    let candidate = evidence(
        json!([
            {"name":"compile", "elapsedMs":"12", "iterations":1},
            {"name":"parse", "elapsedMs":10, "iterations":0}
        ]),
        json!([]),
    );

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        "{\"failures\": [\"sample_malformed:compile\", \"iterations_zero:parse\", \"sample_missing:link\"], \"state\": \"failed\"}\n"
    );
}

#[test]
fn duplicate_and_malformed_candidate_samples_are_rejected() {
    let baseline = evidence(json!([]), json!([]));
    let duplicate = evidence(
        json!([
            {"name":"compile", "elapsedMs":10, "iterations":1},
            {"name":"compile", "elapsedMs":11, "iterations":1}
        ]),
        json!([]),
    );
    let (_fixture, duplicate_output) = invoke(&baseline, &duplicate);
    assert_eq!(duplicate_output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&duplicate_output.stderr)
            .contains("candidate has duplicate sample: compile")
    );

    let malformed = evidence(json!([{"elapsedMs":10, "iterations":1}]), json!([]));
    let (_fixture, malformed_output) = invoke(&baseline, &malformed);
    assert_eq!(malformed_output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&malformed_output.stderr)
            .contains("candidate has malformed sample")
    );
}

#[test]
fn missing_unicode_sample_matches_legacy_json_escaping() {
    let baseline = evidence(json!([]), json!([{"name":"測定", "maxElapsedMs":100}]));
    let candidate = evidence(json!([]), json!([]));

    let (_fixture, output) = invoke(&baseline, &candidate);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 stdout"),
        "{\"failures\": [\"sample_missing:\\u6e2c\\u5b9a\"], \"state\": \"failed\"}\n"
    );
}

#[test]
fn malformed_documents_and_invalid_digest_are_rejected() {
    let fixture = Fixture::new();
    let baseline = evidence(json!([]), json!([]));
    let baseline_path = fixture.write("baseline.json", &baseline);
    let candidate_path = fixture.write("candidate.json", &evidence(json!([]), json!([])));
    let binary = std::env::var_os("CARGO_BIN_EXE_cockpit-performance-regression-gate")
        .expect("Cargo exposes the performance gate binary to integration tests");

    fs::write(&candidate_path, b"not-json").expect("write invalid JSON");
    let invalid_json = Command::new(&binary)
        .arg(&baseline_path)
        .arg(&candidate_path)
        .output()
        .expect("run performance gate");
    assert_eq!(invalid_json.status.code(), Some(1));

    let mut invalid_identity = evidence(json!([]), json!([]));
    invalid_identity["runtimeDigest"] = json!("sha256:invalid");
    fs::write(
        &candidate_path,
        serde_json::to_vec(&invalid_identity).expect("serialize invalid identity"),
    )
    .expect("write invalid identity");
    let invalid_digest = Command::new(binary)
        .arg(&baseline_path)
        .arg(&candidate_path)
        .output()
        .expect("run performance gate");
    assert_eq!(invalid_digest.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&invalid_digest.stderr)
            .contains("candidate has invalid runtimeDigest")
    );
}

#[test]
fn usage_requires_exactly_two_paths_and_inputs_are_read_only() {
    let binary = std::env::var_os("CARGO_BIN_EXE_cockpit-performance-regression-gate")
        .expect("Cargo exposes the performance gate binary to integration tests");
    let missing = Command::new(&binary)
        .output()
        .expect("run missing arguments");
    assert_eq!(missing.status.code(), Some(2));

    let fixture = Fixture::new();
    let baseline = evidence(json!([]), json!([]));
    let candidate = evidence(json!([]), json!([]));
    let baseline_path = fixture.write("baseline.json", &baseline);
    let candidate_path = fixture.write("candidate.json", &candidate);
    let baseline_bytes = fs::read(&baseline_path).expect("read baseline before gate");
    let candidate_bytes = fs::read(&candidate_path).expect("read candidate before gate");
    let entries_before = fs::read_dir(fixture.root())
        .expect("read fixture directory")
        .count();

    let output = Command::new(binary)
        .arg(&baseline_path)
        .arg(&candidate_path)
        .arg("extra")
        .output()
        .expect("run extra argument case");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        fs::read(&baseline_path).expect("read baseline after gate"),
        baseline_bytes
    );
    assert_eq!(
        fs::read(&candidate_path).expect("read candidate after gate"),
        candidate_bytes
    );
    assert_eq!(
        fs::read_dir(fixture.root())
            .expect("read fixture directory")
            .count(),
        entries_before
    );
}

#[test]
fn repository_gate_manifest_keeps_the_gate_and_uses_the_rust_suite() {
    let manifest_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ci/repository_gate_manifest.json");
    let manifest: Value =
        serde_json::from_slice(&fs::read(manifest_path).expect("read repository gate manifest"))
            .expect("parse repository gate manifest");
    let gate = manifest["gates"]
        .as_array()
        .expect("manifest gates")
        .iter()
        .find(|entry| entry["id"] == "performance_regression")
        .expect("performance regression gate");

    assert_eq!(
        gate["command"],
        json!([
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "performance_regression_gate"
        ])
    );
    assert_eq!(gate["category"], "performance");
    assert_eq!(
        gate["dependsOn"],
        json!(["docs_governance_integrity", "performance_p0_regression"])
    );
    assert!(gate.get("minimumProfile").is_none());
    assert_eq!(gate["impactInputs"], json!(["**"]));
    assert_eq!(manifest["schemaVersion"], 3);
    assert!(manifest.get("stageFloors").is_none());
}
