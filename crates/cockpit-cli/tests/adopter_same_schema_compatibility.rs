use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

const COMPATIBILITY_DIAGNOSTIC: &str = "same-schema N-1 Runtime was not compatible";

fn compatibility() -> Value {
    json!({
        "runtimeVersion": "1.1.4",
        "runtimeDigest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "protocolVersion": 1,
        "repositorySchemaVersion": 2,
        "requiredRepositorySchemaVersion": 2,
        "state": "COMPATIBLE",
        "safeActions": []
    })
}

fn run_recorder(compatibility: &Path, output: &Path) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("record-n-minus-one-same-schema-state")
        .arg("--compatibility")
        .arg(compatibility)
        .arg("--output")
        .arg(output)
        .output()
        .unwrap()
}

#[test]
fn same_schema_compatibility_writes_not_required_state_report() {
    let temporary = tempfile::tempdir().unwrap();
    let compatibility_path = temporary.path().join("compatibility.json");
    let output_path = temporary.path().join("migration-state.json");
    fs::write(
        &compatibility_path,
        serde_json::to_vec(&compatibility()).unwrap(),
    )
    .unwrap();

    let output = run_recorder(&compatibility_path, &output_path);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        fs::read_to_string(output_path).unwrap(),
        "{\n  \"schemaVersion\": 1,\n  \"state\": \"not_required\",\n  \"fromSchema\": 2,\n  \"toSchema\": 2\n}\n"
    );
}

#[test]
fn same_schema_compatibility_rejects_invalid_results_without_report() {
    let temporary = tempfile::tempdir().unwrap();
    let compatibility_path = temporary.path().join("compatibility.json");
    let output_path = temporary.path().join("migration-state.json");
    let invalid_results = [
        ("state", json!("MIGRATION_REQUIRED")),
        ("repositorySchemaVersion", json!(1)),
        ("requiredRepositorySchemaVersion", json!(3)),
    ];

    for (field, value) in invalid_results {
        let mut report = compatibility();
        report[field] = value;
        fs::write(&compatibility_path, serde_json::to_vec(&report).unwrap()).unwrap();
        let output = run_recorder(&compatibility_path, &output_path);
        assert_eq!(output.status.code(), Some(1), "{field}: {output:?}");
        assert!(output.stdout.is_empty(), "{field}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim(),
            COMPATIBILITY_DIAGNOSTIC,
            "{field}: {output:?}"
        );
        assert!(!output_path.exists(), "{field}: {output:?}");
    }

    let mut missing = compatibility();
    missing.as_object_mut().unwrap().remove("safeActions");
    fs::write(&compatibility_path, serde_json::to_vec(&missing).unwrap()).unwrap();
    let output = run_recorder(&compatibility_path, &output_path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        COMPATIBILITY_DIAGNOSTIC,
        "{output:?}"
    );
    assert!(!output_path.exists(), "{output:?}");
}
