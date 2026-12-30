use cockpit_core::Digest;
use cockpit_knowledge::experience::{
    ArchiveDisposition, ArchiveExperienceResult, CoverageState, ExperienceCoverage,
    HistoricalCoverage, VerifiedArchiveFacts, VerifiedHistoricalRun, project,
};

#[test]
fn contextual_result_keeps_distinct_identities_and_given_record_order() {
    let context_contract = Digest::sha256_bytes(b"invented context contract");
    let later_manifest = Digest::sha256_bytes(b"invented later archive manifest");
    let earlier_manifest = Digest::sha256_bytes(b"invented earlier archive manifest");
    let receipt = Digest::sha256_bytes(b"invented historical receipt");
    let source_snapshot = Digest::sha256_bytes(b"invented historical source snapshot");
    let result = ArchiveExperienceResult {
        schema_version: 1,
        repository_id: "invented-repository".into(),
        query_head: Some("invented-head".into()),
        context_work_item_id: Some("WI-CONTEXT".into()),
        context_contract_digest: Some(context_contract.clone()),
        coverage: ExperienceCoverage {
            state: CoverageState::Complete,
            examined_count: 2,
            unavailable_count: 0,
        },
        records: vec![
            project(VerifiedArchiveFacts {
                work_item_id: "WI-2".into(),
                disposition: ArchiveDisposition::Archived,
                manifest_digest: later_manifest.clone(),
                historical_run: Some(VerifiedHistoricalRun {
                    coverage: HistoricalCoverage::ValidatedCoverageManifest,
                    receipt_digest: receipt.clone(),
                    source_snapshot_digest: source_snapshot.clone(),
                }),
            }),
            project(VerifiedArchiveFacts {
                work_item_id: "WI-1".into(),
                disposition: ArchiveDisposition::Retired,
                manifest_digest: earlier_manifest.clone(),
                historical_run: None,
            }),
        ],
    };
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": "invented-repository",
            "queryHead": "invented-head",
            "contextWorkItemId": "WI-CONTEXT",
            "contextContractDigest": context_contract,
            "coverage": {
                "state": "complete",
                "examinedCount": 2,
                "unavailableCount": 0
            },
            "records": [
                {
                    "workItemId": "WI-2",
                    "archiveDisposition": "archived",
                    "archiveEvidence": {
                        "path": ".ai/work-items/archive/WI-2.archive.json",
                        "digest": later_manifest
                    },
                    "historicalVerification": {
                        "sourceSnapshotDigest": source_snapshot,
                        "coverage": "validated_coverage_manifest",
                        "evidence": {
                            "path": ".ai/evidence/WI-2.verification.json",
                            "digest": receipt
                        }
                    }
                },
                {
                    "workItemId": "WI-1",
                    "archiveDisposition": "retired",
                    "archiveEvidence": {
                        "path": ".ai/work-items/archive/WI-1.archive.json",
                        "digest": earlier_manifest
                    }
                }
            ]
        })
    );
}

#[test]
fn complete_empty_result_serializes_null_head_and_omits_absent_context() {
    let result = ArchiveExperienceResult {
        schema_version: 1,
        repository_id: "invented-repository".into(),
        query_head: None,
        context_work_item_id: None,
        context_contract_digest: None,
        coverage: ExperienceCoverage {
            state: CoverageState::Complete,
            examined_count: 0,
            unavailable_count: 0,
        },
        records: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": "invented-repository",
            "queryHead": null,
            "coverage": {
                "state": "complete",
                "examinedCount": 0,
                "unavailableCount": 0
            },
            "records": []
        })
    );
}

#[test]
fn partial_empty_results_are_not_reported_as_complete() {
    let unconfirmed_context = ArchiveExperienceResult {
        schema_version: 1,
        repository_id: "invented-repository".into(),
        query_head: None,
        context_work_item_id: Some("WI-CONTEXT".into()),
        context_contract_digest: None,
        coverage: ExperienceCoverage {
            state: CoverageState::Partial,
            examined_count: 0,
            unavailable_count: 1,
        },
        records: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(unconfirmed_context).unwrap(),
        serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": "invented-repository",
            "queryHead": null,
            "contextWorkItemId": "WI-CONTEXT",
            "coverage": {
                "state": "partial",
                "examinedCount": 0,
                "unavailableCount": 1
            },
            "records": []
        })
    );

    let unconfirmed_enumeration = ArchiveExperienceResult {
        schema_version: 1,
        repository_id: "invented-repository".into(),
        query_head: None,
        context_work_item_id: None,
        context_contract_digest: None,
        coverage: ExperienceCoverage {
            state: CoverageState::Partial,
            examined_count: 0,
            unavailable_count: 0,
        },
        records: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(unconfirmed_enumeration).unwrap(),
        serde_json::json!({
            "schemaVersion": 1,
            "repositoryId": "invented-repository",
            "queryHead": null,
            "coverage": {
                "state": "partial",
                "examinedCount": 0,
                "unavailableCount": 0
            },
            "records": []
        })
    );
}
