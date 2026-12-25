use super::*;
#[test]
fn invalid_candidate_fallback_clears_all_reuse_claims() {
    let mut planned = vec![
        json!({"nodeId":"n","action":"reuse","state":"fresh","reason":"fresh_local_node_exact_binding","satisfiedBy":"reused_receipt","receiptId":"old","localNodeEvidence":{"nodeFactId":"old"},"localNodeCostCompleteness":"source_only","reuseAuthorization":"local"}),
    ];
    let result = cockpit_verification::VerificationResult {
        node_id: "n".into(),
        passed: true,
        reused: false,
        protected: false,
        action: cockpit_verification::PlannedAction::Execute,
        state: cockpit_verification::PlannedState::Unknown,
        reason: "candidate_invalidated_before_execution".into(),
        receipt_id: None,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        satisfied_by: cockpit_verification::PlannedSatisfaction::Execution,
    };
    reconcile_actual_local_node_projection(&mut planned, &[result]).unwrap();
    assert_eq!(planned[0]["action"], "execute");
    assert_eq!(planned[0]["state"], "unknown");
    assert_eq!(
        planned[0]["reason"],
        "candidate_invalidated_before_execution"
    );
    assert_eq!(planned[0]["reuseAuthorization"], "executed");
    assert!(planned[0]["receiptId"].is_null());
    assert!(planned[0].get("localNodeEvidence").is_none());
    assert!(planned[0].get("localNodeCostCompleteness").is_none());
    assert_ne!(planned[0]["satisfiedBy"], "reused_receipt");
}
