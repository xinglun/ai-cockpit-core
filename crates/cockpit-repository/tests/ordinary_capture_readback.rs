//! Wire observations only. No recording, publication or recovery is performed.
#[path = "../src/lifecycle/verification_retained_generation_rule.rs"]
mod retained;

use cockpit_core::Digest;
use cockpit_repository::{VerificationCaptureMode, VerificationEvidenceV2};
use cockpit_verification::{
    PlannedAction, PlannedSatisfaction, PlannedState, VerificationReceipt, VerificationResult,
};
use retained::durable_full_capture;

fn failed_receipt() -> VerificationReceipt {
    VerificationReceipt {
        work_item_id: Some("WI-OBSERVE".into()),
        repository_id: Some(Digest::sha256_bytes(b"repository").to_string()),
        runtime_version: Some("fixture".into()),
        runtime_digest: Some(Digest::sha256_bytes(b"runtime").to_string()),
        timeout_seconds: Some(60),
        results: vec![VerificationResult {
            node_id: "check".into(),
            passed: false,
            reused: false,
            protected: false,
            action: PlannedAction::Execute,
            state: PlannedState::Unknown,
            reason: "fixture".into(),
            receipt_id: None,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            satisfied_by: PlannedSatisfaction::Execution,
        }],
        execution_records: vec![],
        receipt_candidates: vec![],
        nodes_planned: 1,
        nodes_executed: 0,
        nodes_reused: 0,
        rerun_stale: 0,
        rerun_unknown: 1,
        protected_nodes_executed: 0,
        protected_nodes_skipped: 0,
        planning_elapsed_ms: 0,
        execution_elapsed_ms: 0,
        processes_spawned: 0,
        max_concurrent_processes: 0,
        process_spawn_failures: 1,
        git_calls: 0,
        files_read: 0,
        files_hashed: 0,
        elapsed_ms: 0,
        passed: false,
        plan_receipt: None,
        cost_observation: None,
    }
}

fn envelope(receipt_digest: Digest) -> VerificationEvidenceV2 {
    VerificationEvidenceV2 {
        protocol_version: 1,
        evidence_schema_version: 2,
        work_item_id: "WI-OBSERVE".into(),
        repository_id: Digest::sha256_bytes(b"repository").to_string(),
        runtime_version: "fixture".into(),
        runtime_digest: Digest::sha256_bytes(b"runtime"),
        repository_snapshot_digest: Digest::sha256_bytes(b"snapshot"),
        contract_digest: None,
        passed: true,
        receipt_digest,
        capture_mode: VerificationCaptureMode::DigestOnly,
        created_at: "2026-12-30T00:00:00Z".into(),
        receipt: None,
        retention: None,
        verification_admission: None,
    }
}

#[test]
fn digest_only_readback_preserves_reported_state_without_inventing_a_receipt() {
    let expected = envelope(Digest::sha256_bytes(b"prior observation"));
    let mut wire = serde_json::to_value(&expected).unwrap();
    let object = wire.as_object_mut().unwrap();
    for key in ["contractDigest", "receipt", "retention"] {
        object.remove(key);
    }
    let bytes = serde_json::to_vec(&wire).unwrap();
    for _ in 0..2 {
        let decoded: VerificationEvidenceV2 = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, expected);
        assert!(decoded.passed);
        assert!(decoded.receipt.is_none());
        assert!(decoded.contract_digest.is_none());
    }
}

#[test]
fn failed_capture_preserves_unknown_planning_state_and_receipt_identity() {
    let receipt = failed_receipt();
    let expected = VerificationEvidenceV2 {
        capture_mode: VerificationCaptureMode::FullCapture,
        contract_digest: Some(Digest::sha256_bytes(b"contract")),
        passed: false,
        receipt: Some(receipt.clone()),
        ..envelope(cockpit_protocol::digest_json(&receipt).unwrap())
    };
    let bytes = serde_json::to_vec(&expected).unwrap();
    for _ in 0..2 {
        let decoded: VerificationEvidenceV2 = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, expected);
        assert!(!decoded.passed);
        let payload = decoded.receipt.as_ref().unwrap();
        assert!(!payload.passed);
        assert_eq!(payload.results[0].state, PlannedState::Unknown);
        assert!(!payload.results[0].passed);
        assert_eq!(
            cockpit_protocol::digest_json(payload).unwrap(),
            decoded.receipt_digest
        );
        assert_eq!(serde_json::to_vec(&decoded).unwrap(), bytes);
    }
}

#[test]
fn only_current_ordinary_full_capture_matches_the_retention_predicate() {
    use VerificationCaptureMode::{DigestOnly, FullCapture, LegacyUntyped, RedactedCapture};

    let mut checked = 0;
    let mut matched = Vec::new();
    for mode in [FullCapture, RedactedCapture, DigestOnly, LegacyUntyped] {
        for current in [false, true] {
            for ordinary in [false, true] {
                checked += 1;
                if durable_full_capture!(current, ordinary, mode == FullCapture) {
                    matched.push((mode.clone(), current, ordinary));
                }
            }
        }
    }
    assert_eq!(checked, 16);
    assert_eq!(matched, [(FullCapture, true, true)]);
}
