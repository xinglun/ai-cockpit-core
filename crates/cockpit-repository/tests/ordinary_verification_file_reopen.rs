//! File readback only. The evidence reader returns bytes, not a recovery decision.
use cockpit_core::Digest;
use cockpit_protocol::digest_json;
use cockpit_repository::{
    VerificationCaptureMode, VerificationEvidenceV2,
    governance::evidence_observation::read_repository_evidence_record,
};
use cockpit_verification::VerificationReceipt;
use serde_json::{Value, json};
use std::{fs, path::Path};

const WI: &str = "WI-REOPEN";
const FILE: &str = ".ai/evidence/WI-REOPEN.verification.json";

fn synthetic_receipt(repository: &str) -> VerificationReceipt {
    serde_json::from_value(json!({
        "workItemId": WI, "repositoryId": repository,
        "runtimeVersion": "fixture", "runtimeDigest": Digest::sha256_bytes(b"runtime"),
        "results": [], "receiptCandidates": [],
        "nodesPlanned": 0, "nodesExecuted": 0, "nodesReused": 0,
        "rerunStale": 0, "rerunUnknown": 0,
        "protectedNodesExecuted": 0, "protectedNodesSkipped": 0,
        "planningElapsedMs": 0, "executionElapsedMs": 0,
        "processesSpawned": 0, "processSpawnFailures": 0,
        "gitCalls": 0, "filesRead": 0, "filesHashed": 0, "elapsedMs": 0,
        "passed": true
    }))
    .unwrap()
}

fn write_fixture(root: &Path, repository: &str, full: bool) -> (Vec<u8>, Digest) {
    let receipt = full.then(|| synthetic_receipt(repository));
    let reference = match &receipt {
        Some(payload) => digest_json(&serde_json::to_value(payload).unwrap()).unwrap(),
        None => Digest::sha256_bytes(b"opaque fixture reference"),
    };
    let evidence = VerificationEvidenceV2 {
        protocol_version: 1,
        evidence_schema_version: 2,
        work_item_id: WI.into(),
        repository_id: repository.into(),
        runtime_version: "fixture".into(),
        runtime_digest: Digest::sha256_bytes(b"runtime"),
        repository_snapshot_digest: Digest::sha256_bytes(b"snapshot"),
        contract_digest: Some(Digest::sha256_bytes(b"contract")),
        passed: true,
        receipt_digest: reference.clone(),
        capture_mode: if full {
            VerificationCaptureMode::FullCapture
        } else {
            VerificationCaptureMode::DigestOnly
        },
        created_at: "2026-12-30T00:00:00Z".into(),
        receipt,
        retention: None,
        verification_admission: None,
    };
    let mut wire = serde_json::to_value(evidence).unwrap();
    // Publication omits the receipt key when only a digest is retained.
    if !full {
        wire.as_object_mut().unwrap().remove("receipt");
    }
    let bytes = serde_json::to_vec_pretty(&wire).unwrap();
    fs::create_dir_all(root.join(".ai/evidence")).unwrap();
    fs::write(root.join(FILE), &bytes).unwrap();
    (bytes, reference)
}

fn check_inventory(root: &Path, original: &[u8]) {
    for directory in ["", ".ai", ".ai/evidence"] {
        assert_eq!(fs::read_dir(root.join(directory)).unwrap().count(), 1);
    }
    assert_eq!(fs::read(root.join(FILE)).unwrap(), original);
}

fn check_reopen(full: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    assert!(
        root.ancestors()
            .all(|p| !p.join(".git").try_exists().unwrap()),
        "fixture requires a temporary directory outside a checkout"
    );
    let repository = cockpit_repository::repository_id(&root).to_string();
    let (original, reference) = write_fixture(&root, &repository, full);
    check_inventory(&root, &original);
    for requested in [
        "WI-REOPEN.verification",
        "WI-REOPEN.verification.json",
        FILE,
    ] {
        let (relative, bytes) = read_repository_evidence_record(&root, requested).unwrap();
        check_inventory(&root, &original);
        assert_eq!(relative, FILE);
        assert_eq!(bytes, original);
        let observed: VerificationEvidenceV2 = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(observed.protocol_version, 1);
        assert_eq!(observed.evidence_schema_version, 2);
        assert_eq!(observed.repository_id, repository);
        assert_eq!(observed.work_item_id, WI);
        assert_eq!(observed.runtime_version, "fixture");
        assert_eq!(observed.runtime_digest, Digest::sha256_bytes(b"runtime"));
        assert_eq!(
            observed.repository_snapshot_digest,
            Digest::sha256_bytes(b"snapshot")
        );
        assert_eq!(
            observed.contract_digest,
            Some(Digest::sha256_bytes(b"contract"))
        );
        assert_eq!(observed.created_at, "2026-12-30T00:00:00Z");
        assert!(observed.passed);
        assert_eq!(observed.receipt_digest, reference);
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        if full {
            assert_eq!(observed.capture_mode, VerificationCaptureMode::FullCapture);
            assert_eq!(observed.receipt, Some(synthetic_receipt(&repository)));
            let stored = wire.get("receipt").expect("stored full receipt");
            assert_eq!(digest_json(stored).unwrap(), observed.receipt_digest);
        } else {
            assert_eq!(observed.capture_mode, VerificationCaptureMode::DigestOnly);
            assert!(observed.receipt.is_none());
            assert!(wire.get("receipt").is_none());
        }
    }
}

#[test]
fn full_capture_reopens_with_exact_file_and_stored_payload_digest() {
    check_reopen(true);
}

#[test]
fn digest_only_reopens_with_original_reference_and_no_payload() {
    check_reopen(false);
}
