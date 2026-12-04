use serde_json::{Value, json};
use std::fs;

use super::manifest_native_retry::{Fixture, run};

const GATE: &str = "conformance_cross_wi_coordination_processes";
const ACCEPTANCE_EVIDENCE_LIMIT: usize = 32 * 1024;

const COMPLETE: &str = "{\"mcpToolNames\":[\"work_item_coordination\"],\"schema\":{}}\n";

fn compile_fixture(root: &std::path::Path) -> std::path::PathBuf {
    let source = root.join("target/acceptance-fixture.rs");
    let binary = root.join(format!(
        "target/acceptance-fixture{}",
        std::env::consts::EXE_SUFFIX
    ));
    fs::write(
        &source,
        r#"
use std::io::{self, Write};
fn main() {
    let payload = std::fs::read("target/acceptance-input").unwrap();
    io::stdout().lock().write_all(&payload).unwrap();
}
"#,
    )
    .unwrap();
    let output =
        std::process::Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
    assert!(output.status.success(), "{output:?}");
    binary
}

#[test]
fn rust_local_entry_preserves_manifest_acceptance_evidence_and_rejects_truncation() {
    let helper = tempfile::tempdir().unwrap();
    fs::create_dir(helper.path().join("target")).unwrap();
    let binary = compile_fixture(helper.path());
    let oversized = "x".repeat(33_000);
    for (label, payload, truncated) in [
        ("acceptance-complete", COMPLETE, false),
        ("acceptance-truncated", oversized.as_str(), true),
    ] {
        let root = Fixture::new(json!([{
            "category": "fixture",
            "id": GATE,
            "minimumProfile": "light",
            "impactInputs": ["**"],
            "command": [binary]
        }]));
        fs::create_dir(root.path().join("target")).unwrap();
        fs::write(root.path().join("target/acceptance-input"), payload).unwrap();
        let (output, report) = run(root.path(), label);
        assert_eq!(
            output.status.code(),
            Some(i32::from(truncated)),
            "report: {report}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(report["launchedGateIds"], json!([GATE]));
        assert_eq!(report["gates"].as_array().expect("gate results").len(), 1);
        let gate = &report["gates"][0];
        let state = if truncated { "failed" } else { "passed" };
        assert_eq!(report["state"], state);
        assert_eq!(gate["state"], state);
        if truncated {
            assert_eq!(gate["failureCode"], "acceptance_evidence_truncated");
        }
        assert_eq!(gate["acceptanceEvidenceTruncated"], truncated);

        let path = gate["acceptanceEvidencePath"]
            .as_str()
            .expect("persisted evidence path");
        let expected = &payload.as_bytes()[..payload.len().min(ACCEPTANCE_EVIDENCE_LIMIT)];
        assert_eq!(
            fs::read(root.path().join(path)).expect("persisted evidence bytes"),
            expected
        );
        assert_eq!(
            gate["acceptanceEvidenceDigest"],
            cockpit_core::Digest::sha256_bytes(expected).to_string()
        );

        let receipt_path = root
            .path()
            .join("target")
            .join(label)
            .join("repository-gate-receipts")
            .join(format!("{GATE}.json"));
        let receipt: Value = serde_json::from_slice(&fs::read(receipt_path).unwrap()).unwrap();
        assert_eq!(receipt["state"], state);
        assert_eq!(
            receipt["route"]["receiptDigest"],
            report["route"]["receiptDigest"]
        );
        for field in [
            "acceptanceEvidencePath",
            "acceptanceEvidenceDigest",
            "acceptanceEvidenceTruncated",
        ] {
            assert_eq!(receipt[field], gate[field]);
        }
    }
}
