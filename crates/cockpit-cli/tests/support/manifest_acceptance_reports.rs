use serde_json::{Value, json};
use std::fs;

use super::manifest_native_retry::{Fixture, run};

use cockpit_cli::cross_wi_acceptance::GATE_ID as GATE;
const ACCEPTANCE_EVIDENCE_LIMIT: usize = 32 * 1024;

fn complete_report() -> Value {
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "2.0.0".into(),
        protocol_version: 1,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"synthetic acceptance runtime"),
    };
    let response = cockpit_mcp::handle_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        &runtime,
    );
    let tools = response["result"]["tools"].as_array().unwrap();
    let schema = &tools
        .iter()
        .find(|tool| tool["name"] == "work_item_coordination")
        .unwrap()["inputSchema"];
    let schema_digest = cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(schema).unwrap());
    use cockpit_cli::cross_wi_acceptance::*;
    json!({
        "state": "passed", (CROSS_GENERATION_PROVENANCE): true, "linkedWorktrees": 3, "registrations": 3, "deduplicatedEvents": 2,
        "firstCompositionProcesses": 2, "secondCompositionProcesses": 0, "postRecoveryProcesses": 2,
        "serialProcesses": 1, "environmentDriftCheckPending": true, "mcpEnvironmentDriftReadOnly": true,
        "mcpEnvironmentDriftEventId": "synthetic-observed-drift-event",
        "affectedProcessDeniedBeforeSpawn": true, "unrelatedProcessContinued": true,
        "changedEnvironmentReexecutedUnrelatedCheck": true, "recoveryRecorded": true,
        "serialAllowedWithoutParallelDeclaration": true, "serialAdmissionObserved": true,
        "undeclaredParallelLeaseRejected": true, "ordinaryWorkItemGuideChecks": {
            "serialByDefault": true, "discoversCliAndMcp": true, "referencesCoordinationWorkflow": true,
            "requiresRuntimeSlotLease": true, "serialFallbackWhenUnsupported": true
        },
        "manifestCapabilities": REQUIRED_MANIFEST_CAPABILITIES,
        "mcpToolNames": tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(),
        "mcpCoordinationSchemaComplete": true, "mcpCoordinationSchema": schema,
        "mcpCoordinationSchemaDigest": schema_digest, "currentRuntimeVersion": runtime.runtime_version,
        "currentRuntimeDigest": runtime.runtime_digest, "candidateAgentDoctorState": "ATTACHED",
        "candidateAgentDoctorExitCode": 1, "candidateAgentDoctorManifestState": "valid",
        "coordinationCliCommands": REQUIRED_COORDINATION_COMMANDS,
        "slotCliCommands": REQUIRED_SLOT_COMMANDS,
        "compositionCliArgsDiscovered": REQUIRED_COMPOSITION_ARGUMENTS
    })
}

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
    let report = complete_report();
    let complete = serde_json::to_string(&report).unwrap() + "\n";
    let mut missing = report.clone();
    missing
        .as_object_mut()
        .unwrap()
        .remove("unrelatedProcessContinued");
    let mut missing_provenance = report.clone();
    missing_provenance
        .as_object_mut()
        .unwrap()
        .remove(cockpit_cli::cross_wi_acceptance::CROSS_GENERATION_PROVENANCE);
    let mut unproven_provenance = report.clone();
    unproven_provenance[cockpit_cli::cross_wi_acceptance::CROSS_GENERATION_PROVENANCE] =
        json!(false);
    let mut unproven = report.clone();
    unproven["affectedProcessDeniedBeforeSpawn"] = json!(false);
    let mut wrong_type = report.clone();
    wrong_type["secondCompositionProcesses"] = json!("0");
    let mut state = report.clone();
    state["state"] = json!("not_run");
    let mut duplicate_tool = report.clone();
    duplicate_tool["mcpToolNames"]
        .as_array_mut()
        .unwrap()
        .push(json!("work_item_coordination"));
    let mut wrong_schema = report.clone();
    wrong_schema["mcpCoordinationSchemaDigest"] =
        json!(cockpit_core::Digest::sha256_bytes(b"wrong schema"));
    let duplicate = format!("{{\"state\":\"passed\",{}", &complete[1..]);
    let duplicate_nested = complete.replace(
        "\"serialByDefault\":true",
        "\"serialByDefault\":false,\"serialByDefault\":true",
    );
    assert_ne!(complete, duplicate_nested);
    for (label, payload, failure) in [
        ("acceptance-complete", complete, None),
        (
            "acceptance-missing",
            serde_json::to_string(&missing).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-missing-cross-generation-provenance",
            serde_json::to_string(&missing_provenance).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-unproven-cross-generation-provenance",
            serde_json::to_string(&unproven_provenance).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-false",
            serde_json::to_string(&unproven).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-wrong-type",
            serde_json::to_string(&wrong_type).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-not-run",
            serde_json::to_string(&state).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-duplicated-tool",
            serde_json::to_string(&duplicate_tool).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-wrong-schema",
            serde_json::to_string(&wrong_schema).unwrap(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-duplicated-key",
            duplicate,
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-duplicated-nested-key",
            duplicate_nested,
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-garbage",
            "plain stdout is not evidence".into(),
            Some("acceptance_evidence_invalid"),
        ),
        (
            "acceptance-empty",
            String::new(),
            Some("acceptance_evidence_missing"),
        ),
        (
            "acceptance-truncated",
            "x".repeat(33_000),
            Some("acceptance_evidence_truncated"),
        ),
    ] {
        let root = Fixture::new(json!([{
            "category": "fixture", "id": GATE, "minimumProfile": "light",
            "impactInputs": ["**"], "command": [binary]
        }]));
        fs::create_dir(root.path().join("target")).unwrap();
        fs::write(root.path().join("target/acceptance-input"), &payload).unwrap();
        let (output, report) = run(root.path(), label);
        assert_eq!(
            output.status.code(),
            Some(i32::from(failure.is_some())),
            "{label}: {report} {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(report["launchedGateIds"], json!([GATE]));
        assert_eq!(report["gates"].as_array().unwrap().len(), 1);
        let gate = &report["gates"][0];
        let state = if failure.is_some() {
            "failed"
        } else {
            "passed"
        };
        assert_eq!(report["state"], state);
        assert_eq!(gate["state"], state);
        assert_eq!(gate["failureCode"].as_str(), failure);
        assert_eq!(
            gate["exitCode"].as_i64(),
            Some(i64::from(failure.is_some()))
        );
        if failure.is_some() {
            assert_eq!(gate["processExitCode"], 0);
        }
        if payload.is_empty() {
            assert!(gate.get("acceptanceEvidencePath").is_none());
        } else {
            let truncated = failure == Some("acceptance_evidence_truncated");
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
        }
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

#[test]
fn removing_any_current_evidence_field_does_not_satisfy_the_contract() {
    for key in complete_report().as_object().unwrap().keys() {
        let mut report = complete_report();
        report.as_object_mut().unwrap().remove(key);
        assert!(
            cockpit_cli::cross_wi_acceptance::validate_report(&report).is_err(),
            "accepted evidence without {key}"
        );
    }
}
