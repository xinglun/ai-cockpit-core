use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

const VERSION: &str = "1.2.3";
const RUNTIME_DIGEST: &str =
    "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn receipt() -> Value {
    json!({
        "schemaVersion": 1,
        "migrationId": "schema-1-to-2-synthetic",
        "fromSchema": 1,
        "toSchema": 2,
        "runtimeVersion": VERSION,
        "runtimeDigest": RUNTIME_DIGEST,
        "beforeDigest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "afterDigest": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "changes": [".ai/cockpit.toml"],
        "result": "completed",
        "createdAt": "2026-11-30T12:00:00Z",
        "step": {"fromSchema": 1, "toSchema": 2},
        "chainLength": 1,
        "preservedEvidenceDigest": "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
        "preservedPaths": [".ai/evidence"]
    })
}

fn run_validator(path: &Path, version: &str, digest: &str) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .arg("validate-n-minus-one-migration-receipt")
        .arg("--receipt")
        .arg(path)
        .arg("--runtime-version")
        .arg(version)
        .arg("--runtime-digest")
        .arg(digest)
        .output()
        .unwrap()
}

#[test]
fn migration_receipt_validator_accepts_current_runtime_and_adjacent_schema() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("migration-receipt.json");
    fs::write(&path, serde_json::to_vec(&receipt()).unwrap()).unwrap();
    let output = run_validator(&path, VERSION, RUNTIME_DIGEST);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn migration_receipt_validator_rejects_missing_or_mismatched_result_fields() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("migration-receipt.json");

    for field in ["runtimeDigest", "chainLength"] {
        let mut missing = receipt();
        missing.as_object_mut().unwrap().remove(field);
        fs::write(&path, serde_json::to_vec(&missing).unwrap()).unwrap();
        let output = run_validator(&path, VERSION, RUNTIME_DIGEST);
        assert_eq!(output.status.code(), Some(1), "{field}: {output:?}");
        assert!(output.stdout.is_empty(), "{field}: {output:?}");
        assert!(output.stderr.is_empty(), "{field}: {output:?}");
    }

    for (field, value) in [
        ("fromSchema", json!(0)),
        ("toSchema", json!(3)),
        ("result", json!("failed")),
        ("runtimeVersion", json!("1.2.4")),
        (
            "runtimeDigest",
            json!("sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
        ),
        ("step", json!({"fromSchema": 1, "toSchema": 3})),
        ("chainLength", json!(0)),
    ] {
        let mut mismatch = receipt();
        mismatch[field] = value;
        fs::write(&path, serde_json::to_vec(&mismatch).unwrap()).unwrap();
        let output = run_validator(&path, VERSION, RUNTIME_DIGEST);
        assert_eq!(output.status.code(), Some(1), "{field}: {output:?}");
        assert!(output.stdout.is_empty(), "{field}: {output:?}");
        assert!(output.stderr.is_empty(), "{field}: {output:?}");
    }
}
