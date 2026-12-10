use super::*;

fn valid_receipt() -> RecoveryDecisionReceipt {
    RecoveryDecisionReceipt {
        schema_version: 1,
        decision_id: "work-item-recovery".into(),
        decision: "successor".into(),
        work_item_id: "WI-ARCHIVED".into(),
        repository_id: "repo-fixed".into(),
        predecessor_work_item_id: "WI-ARCHIVED".into(),
        predecessor_contract_digest: Digest::sha256_bytes(b"predecessor contract"),
        predecessor_summary_digest: Digest::sha256_bytes(b"summary"),
        predecessor_outcome_digest: Some(Digest::sha256_bytes(b"outcome")),
        predecessor_events_digest: Some(Digest::sha256_bytes(b"events")),
        predecessor_archive_manifest_digest: Some(Digest::sha256_bytes(b"manifest")),
        successor_work_item_id: Some("WI-ARCHIVED-REVALIDATION".into()),
        successor_binding_mode: Some("contract_amendment_revalidation".into()),
        current_contract_digest: Some(Digest::sha256_bytes(b"current contract")),
        predecessor_verification_evidence_digest: Some(Digest::sha256_bytes(b"receipt")),
        predecessor_finalization_contract_digest: None,
        runtime_version: "1.0.1".into(),
        runtime_digest: Digest::sha256_bytes(b"runtime"),
        actor: "human:reviewer".into(),
        authority_source: "reviewed amendment".into(),
        reason: "the archived Contract was reviewed and amended".into(),
        evidence_refs: Vec::new(),
        policy_refs: Vec::new(),
        decided_at: "2026-10-25T12:00:00Z".into(),
        resume_condition: "revalidate through the named successor".into(),
    }
}

#[test]
fn amended_archive_accepts_only_the_exact_predecessor_and_successor_chain() {
    let receipt = valid_receipt();
    let predecessor = Digest::sha256_bytes(b"predecessor contract");
    let current = Digest::sha256_bytes(b"current contract");
    let evidence = Digest::sha256_bytes(b"receipt");
    let matches = |candidate: &RecoveryDecisionReceipt| {
        archived_outcome_revalidation_receipt_matches(
            candidate,
            "WI-ARCHIVED",
            "repo-fixed",
            &predecessor,
            &current,
            &evidence,
        )
    };
    assert!(matches(&receipt));

    let mut wrong_predecessor = receipt.clone();
    wrong_predecessor.predecessor_contract_digest = Digest::sha256_bytes(b"other contract");
    assert!(!matches(&wrong_predecessor));

    let mut foreign_repository = receipt.clone();
    foreign_repository.repository_id = "repo-foreign".into();
    assert!(!matches(&foreign_repository));

    let mut foreign_work_item = receipt.clone();
    foreign_work_item.work_item_id = "WI-FOREIGN".into();
    assert!(!matches(&foreign_work_item));

    let mut wrong_predecessor_identity = receipt.clone();
    wrong_predecessor_identity.predecessor_work_item_id = "WI-FOREIGN".into();
    assert!(!matches(&wrong_predecessor_identity));

    let mut wrong_current_contract = receipt.clone();
    wrong_current_contract.current_contract_digest =
        Some(Digest::sha256_bytes(b"unrelated current contract"));
    assert!(!matches(&wrong_current_contract));

    let mut wrong_evidence = receipt.clone();
    wrong_evidence.predecessor_verification_evidence_digest =
        Some(Digest::sha256_bytes(b"other receipt"));
    assert!(!matches(&wrong_evidence));

    let mut foreign_successor = receipt.clone();
    foreign_successor.successor_work_item_id = Some("WI-ARCHIVED".into());
    assert!(!matches(&foreign_successor));
}
