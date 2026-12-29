use cockpit_core::Digest;
use cockpit_knowledge::{
    KnowledgeIndex, KnowledgeRecord, Query, project_record, project_record_v2_with_context, query,
    query_refs_with_metrics, query_with_metrics,
};

fn assert_borrowed_query_matches_owned(
    index: &KnowledgeIndex,
    filter: &Query,
) -> (Vec<KnowledgeRecord>, usize) {
    let (owned, owned_count) = query_with_metrics(index, filter);
    let (borrowed, borrowed_count) = query_refs_with_metrics(index, filter);
    assert_eq!(borrowed_count, owned_count);
    assert_eq!(
        serde_json::to_vec(&borrowed).expect("borrowed results JSON"),
        serde_json::to_vec(&owned).expect("owned results JSON")
    );
    for record in borrowed {
        assert!(
            index
                .records
                .iter()
                .any(|stored| std::ptr::eq(stored, record))
        );
    }
    (owned, owned_count)
}

fn record(id: &str, topic: &str, state: &str) -> KnowledgeRecord {
    KnowledgeRecord {
        work_item_id: id.into(),
        topic: topic.into(),
        component: "OrderService".into(),
        state: state.into(),
        knowledge_path: format!(".ai/knowledge/{id}.json"),
        evidence_refs: vec![format!(".ai/work-items/archive/{id}.archive.json")],
    }
}

#[test]
fn deterministic_query_uses_conjunctive_exact_filters_and_stable_order() {
    let index = KnowledgeIndex::from_records(vec![
        record("WI-2", "orders", "verified"),
        record("WI-1", "orders", "verified"),
    ]);
    let results = query(
        &index,
        &Query {
            topic: Some("orders".into()),
            component: Some("OrderService".into()),
            state: Some("verified".into()),
            work_item_id: None,
        },
    );
    assert_eq!(
        results
            .iter()
            .map(|item| item.work_item_id.as_str())
            .collect::<Vec<_>>(),
        vec!["WI-1", "WI-2"]
    );
}

#[test]
fn empty_result_does_not_infer_historical_existence() {
    let index = KnowledgeIndex::from_records(vec![record("WI-1", "orders", "partial")]);
    let results = query(
        &index,
        &Query {
            topic: Some("payments".into()),
            component: None,
            state: None,
            work_item_id: None,
        },
    );
    assert!(results.is_empty());
}

#[test]
fn unrelated_query_avoids_historical_record_access() {
    let records = (0..10_000)
        .map(|index| record(&format!("WI-{index}"), "orders", "verified"))
        .collect();
    let index = KnowledgeIndex::from_records(records);
    let (results, accessed) = assert_borrowed_query_matches_owned(
        &index,
        &Query {
            topic: Some("payments".into()),
            component: None,
            state: None,
            work_item_id: None,
        },
    );
    assert!(results.is_empty());
    assert_eq!(accessed, 0);
}

#[test]
fn indexed_candidates_are_materialized_by_position() {
    let index = KnowledgeIndex::from_records(vec![
        record("WI-1", "orders", "verified"),
        record("WI-2", "payments", "verified"),
        record("WI-3", "orders", "partial"),
    ]);
    let (results, accessed) = assert_borrowed_query_matches_owned(
        &index,
        &Query {
            topic: Some("orders".into()),
            component: Some("OrderService".into()),
            state: Some("verified".into()),
            work_item_id: None,
        },
    );
    assert_eq!(accessed, 1);
    assert_eq!(results[0].work_item_id, "WI-1");
}

#[test]
fn any_missing_explicit_filter_short_circuits_before_other_candidates() {
    let records = (0..10_000)
        .map(|index| record(&format!("WI-{index}"), "orders", "verified"))
        .collect();
    let index = KnowledgeIndex::from_records(records);
    let (results, accessed) = assert_borrowed_query_matches_owned(
        &index,
        &Query {
            topic: Some("orders".into()),
            component: Some("MissingService".into()),
            state: None,
            work_item_id: None,
        },
    );
    assert!(results.is_empty());
    assert_eq!(accessed, 0);
}

#[test]
fn context_projection_derives_bounded_topic_and_component() {
    let v1 = project_record(
        "WI-KNOWLEDGE",
        "Repair knowledge cache correctness",
        "archived",
        ".ai/work-items/archive/WI-KNOWLEDGE.archive.json",
    );
    let contextual = cockpit_knowledge::project_record_with_context(
        "WI-KNOWLEDGE",
        "Repair knowledge cache correctness",
        &["crates/cockpit-knowledge/src/lib.rs".into()],
        "archived",
        ".ai/work-items/archive/WI-KNOWLEDGE.archive.json",
    );
    assert_eq!(v1.topic, "knowledge");
    assert_eq!(contextual.topic, "knowledge");
    assert_eq!(contextual.component, "cockpit-knowledge");

    let v2 = project_record_v2_with_context(
        "repo",
        "WI-KNOWLEDGE",
        "Repair knowledge cache correctness",
        &["crates/cockpit-knowledge/src/lib.rs".into()],
        "archived",
        ".ai/work-items/archive/WI-KNOWLEDGE.archive.json",
        Digest::sha256_bytes(b"snapshot"),
    );
    assert_eq!(v2.topic, contextual.topic);
    assert_eq!(v2.component, contextual.component);
    assert!(v2.unknowns.is_empty());
}

#[test]
fn missing_context_remains_explicitly_unknown() {
    let record = cockpit_knowledge::project_record_with_context(
        "WI-UNKNOWN",
        "Repair knowledge cache correctness",
        &[],
        "archived",
        "archive.json",
    );
    assert_eq!(record.topic, "knowledge");
    assert_eq!(record.component, "unknown");
}

#[test]
fn index_validates_derived_structures_and_record_digest() {
    let mut index = KnowledgeIndex::from_records(vec![record("WI-1", "orders", "verified")]);
    assert!(index.is_structurally_valid());
    index.records[0].topic = "tampered".into();
    assert!(!index.is_structurally_valid());
}

#[test]
fn archived_experience_is_bound_to_the_historical_artifacts() {
    use cockpit_knowledge::experience::{
        ArchiveDisposition, HistoricalCoverage, VerifiedArchiveFacts, VerifiedHistoricalRun,
        project,
    };
    let manifest = Digest::sha256_bytes(b"historical manifest");
    let receipt = Digest::sha256_bytes(b"verified receipt");
    let source_snapshot = Digest::sha256_bytes(b"historical source snapshot");
    let record = project(VerifiedArchiveFacts {
        work_item_id: "WI-EXPERIENCE".into(),
        disposition: ArchiveDisposition::Archived,
        manifest_digest: manifest.clone(),
        historical_run: Some(VerifiedHistoricalRun {
            coverage: HistoricalCoverage::RecordedExecutionOnly,
            receipt_digest: receipt.clone(),
            source_snapshot_digest: source_snapshot.clone(),
        }),
    });
    assert_eq!(
        serde_json::to_value(record).unwrap(),
        serde_json::json!({
            "workItemId": "WI-EXPERIENCE",
            "archiveDisposition": "archived",
            "archiveEvidence": {
                "path": ".ai/work-items/archive/WI-EXPERIENCE.archive.json",
                "digest": manifest
            },
            "historicalVerification": {
                "sourceSnapshotDigest": source_snapshot,
                "coverage": "recorded_execution_only",
                "evidence": {
                    "path": ".ai/evidence/WI-EXPERIENCE.verification.json",
                    "digest": receipt
                }
            }
        })
    );
}

#[test]
fn archive_without_positive_evidence_does_not_claim_historical_verification() {
    use cockpit_knowledge::experience::{ArchiveDisposition, VerifiedArchiveFacts, project};
    let record = project(VerifiedArchiveFacts {
        work_item_id: "WI-LEGACY".into(),
        disposition: ArchiveDisposition::Retired,
        manifest_digest: Digest::sha256_bytes(b"retired manifest"),
        historical_run: None,
    });
    let value = serde_json::to_value(record).unwrap();
    assert_eq!(value["archiveDisposition"], "retired");
    assert!(value.get("historicalVerification").is_none());
}

#[test]
fn legacy_postings_keep_query_membership_order_and_candidate_metrics() {
    let mut index = KnowledgeIndex::from_records(vec![
        record("WI-3", "orders", "verified"),
        record("WI-1", "orders", "verified"),
        record("WI-2", "payments", "verified"),
    ]);
    index.record_positions.clear();
    index.by_topic.insert(
        "orders".into(),
        ["WI-3", "WI-MISSING", "WI-1", "WI-3", "WI-2"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
    );
    let unfiltered = assert_borrowed_query_matches_owned(&index, &Query::default());
    assert_eq!(unfiltered, (index.records.clone(), 3));
    let (results, candidates) = assert_borrowed_query_matches_owned(
        &index,
        &Query {
            topic: Some("orders".into()),
            state: Some("verified".into()),
            ..Query::default()
        },
    );
    assert_eq!(candidates, 3);
    assert_eq!(
        results
            .iter()
            .map(|record| record.work_item_id.as_str())
            .collect::<Vec<_>>(),
        ["WI-1", "WI-3"]
    );
}

#[test]
fn knowledge_record_digest_matches_canonical_json_bytes() {
    let index = KnowledgeIndex::from_records(vec![
        record("WI-漢字", "引用 \"x\"\n", "verified"),
        record("WI-empty", "", "verified"),
    ]);
    for records in [&index.records[..], &[][..]] {
        let projected = KnowledgeIndex::from_records(records.to_vec());
        let bytes = serde_json::to_vec(&projected.records).unwrap();
        assert_eq!(
            projected.record_digest,
            Digest::sha256_bytes(&bytes).to_string()
        );
        assert!(projected.is_structurally_valid());
    }
}

#[test]
fn unfiltered_legacy_duplicate_id_keeps_records_and_reports_unique_accesses() {
    let mut index = KnowledgeIndex::from_records(vec![
        record("WI-3", "orders", "verified"),
        record("WI-1", "orders", "verified"),
    ]);
    index.records.push(record("WI-1", "payments", "verified"));
    index.records.swap(0, 1);
    assert_eq!(
        assert_borrowed_query_matches_owned(&index, &Query::default()),
        (index.records.clone(), 2)
    );
}

#[test]
fn skewed_postings_preserve_the_exact_query_result_and_access_count() {
    let id = "WI-07777";
    let index = KnowledgeIndex::from_records(
        (0..10_000)
            .map(|number| record(&format!("WI-{number:05}"), "orders", "verified"))
            .collect(),
    );
    let (results, accessed) = assert_borrowed_query_matches_owned(
        &index,
        &Query {
            topic: Some("orders".into()),
            component: Some("OrderService".into()),
            state: Some("verified".into()),
            work_item_id: Some(id.into()),
        },
    );
    assert_eq!(accessed, 1);
    assert_eq!(results, [record(id, "orders", "verified")]);
}
