#[path = "support/governance_integrity_fixture.rs"]
mod fixture;

use serde_json::Value;
use std::{fs, process::Command};
use tempfile::tempdir;

fn run_fixture(spec_text: &str, output: &std::path::Path) -> Result<(), String> {
    let root = tempdir().map_err(|error| error.to_string())?;
    let spec = root.path().join("spec.json");
    let layout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/ci/fixtures/governance-integrity/parity_layout.json");
    fs::write(&spec, spec_text).map_err(|error| error.to_string())?;
    fixture::build_fixture(&spec, &layout, output)
}

#[test]
fn fixture_tool_rejects_missing_and_duplicate_arguments() {
    assert!(fixture::run_from_args(Vec::<std::ffi::OsString>::new()).is_err());
    assert!(
        fixture::run_from_args(
            [
                "--spec", "one", "--spec", "two", "--layout", "layout", "--output", "out"
            ]
            .into_iter()
            .map(std::ffi::OsString::from),
        )
        .is_err()
    );
}

#[test]
fn fixture_tool_rejects_external_fixture_inputs() {
    let root = tempdir().expect("temporary fixture input");
    let spec = root.path().join("spec.json");
    let layout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/ci/fixtures/governance-integrity/parity_layout.json");
    let output = root.path().join("output");
    fs::write(&spec, r#"{"workItems":[]}"#).expect("fixture spec");
    let result = fixture::run_from_args(
        [
            "--spec",
            spec.to_str().expect("spec path"),
            "--layout",
            layout.to_str().expect("layout path"),
            "--output",
            output.to_str().expect("output path"),
        ]
        .into_iter()
        .map(std::ffi::OsString::from),
    );
    assert!(result.is_err());
    assert!(!output.exists());
}

#[test]
fn fixture_tool_accepts_test_owned_generated_inputs() {
    let root = tempdir().expect("temporary fixture workspace");
    fs::write(
        root.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .expect("test workspace marker");
    let spec = root.path().join("spec.json");
    let layout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/ci/fixtures/governance-integrity/parity_layout.json");
    let output = root.path().join("output");
    fs::write(&spec, r#"{"workItems":[]}"#).expect("fixture spec");
    fixture::run_from_args(
        [
            "--spec",
            spec.to_str().expect("spec path"),
            "--layout",
            layout.to_str().expect("layout path"),
            "--output",
            output.to_str().expect("output path"),
        ]
        .into_iter()
        .map(std::ffi::OsString::from),
    )
    .expect("test-owned fixture input");
    assert!(output.join(".ai/project.json").is_file());
}

#[test]
fn fixture_tool_rejects_output_under_source_tree() {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("governance-fixture-output");
    let root = tempdir().expect("temporary fixture input");
    let spec = root.path().join("spec.json");
    let layout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/ci/fixtures/governance-integrity/parity_layout.json");
    fs::write(&spec, r#"{"workItems":[]}"#).expect("fixture spec");
    assert!(fixture::build_fixture(&spec, &layout, &output).is_err());
    assert!(!output.exists());
}

#[test]
fn native_builder_renders_fixture_and_preserves_existing_output() {
    let root = tempdir().expect("temporary fixture output");
    fs::write(
        root.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .expect("test workspace marker");
    let output = root.path().join("fresh");
    let spec = r#"{"currentRelease":"9.9.9","workItems":[{"id":"WI-901-fixture-current"},{"id":"WI-902-fixture-history","classification":"historical"}]}"#;
    run_fixture(spec, &output).expect("build synthetic fixture");
    let project: Value = serde_json::from_slice(
        &fs::read(output.join(".ai/project.json")).expect("project fixture"),
    )
    .expect("project JSON");
    assert_eq!(
        project["repositoryId"],
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    );
    let current_contract =
        output.join(".ai/work-items/archive/WI-901-fixture-current.contract.json");
    let historical_contract =
        output.join(".ai/work-items/archive/WI-902-fixture-history.contract.json");
    assert!(current_contract.is_file());
    assert!(historical_contract.is_file());
    let current_evidence = output.join(".ai/evidence/WI-901-fixture-current.verification.json");
    assert!(current_evidence.is_file());
    let current_document = fs::read_to_string(output.join("docs/reference/reference-parity.md"))
        .expect("parity document");
    assert!(current_document.contains("| WI-901 — fixture | Implemented |"));
    assert!(current_document.contains("historical evidence intentionally exempt"));
    assert_eq!(
        fs::read(output.join("docs/reference/pending-parity-registry.json")).unwrap(),
        b"{\n  \"entries\": [],\n  \"schemaVersion\": 1\n}\n"
    );

    let existing = root.path().join("existing");
    fs::create_dir(&existing).unwrap();
    let marker = existing.join("preserve.txt");
    fs::write(&marker, "preserve synthetic data\n").unwrap();
    let rejected = run_fixture(spec, &existing);
    assert!(rejected.is_err());
    assert_eq!(fs::read(&marker).unwrap(), b"preserve synthetic data\n");
}

#[test]
fn native_builder_creates_the_declared_feature_history() {
    let root = tempdir().expect("temporary fixture output");
    fs::write(
        root.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .expect("test workspace marker");
    let output = root.path().join("feature");
    let spec = r#"{"currentRelease":"9.9.9","repositoryPhase":"feature","workItems":[{"id":"WI-903-feature-current"}]}"#;
    run_fixture(spec, &output).expect("build synthetic feature fixture");
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&output)
        .output()
        .expect("fixture head");
    assert!(head.status.success());
    let branch = Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(&output)
        .output()
        .expect("fixture branch");
    assert!(branch.status.success());
    assert_eq!(branch.stdout, b"codex/fixture\n");
    let remote_head = Command::new("git")
        .args(["symbolic-ref", "refs/remotes/origin/HEAD"])
        .current_dir(&output)
        .output()
        .expect("fixture remote head");
    assert!(remote_head.status.success());
    assert_eq!(remote_head.stdout, b"refs/remotes/origin/main\n");
}
