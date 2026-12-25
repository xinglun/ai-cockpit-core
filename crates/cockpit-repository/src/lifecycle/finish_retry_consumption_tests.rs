use super::exact_retry_consumption_evidence_matches;
use serde_json::json;
#[test]
fn matching_null_or_nonstring_fields_cannot_bind_retry_evidence() {
    let evidence_digest = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    let contract_digest = "sha256:2222222222222222222222222222222222222222222222222222222222222222";
    let runtime_digest = "sha256:3333333333333333333333333333333333333333333333333333333333333333";
    let snapshot_digest = "sha256:4444444444444444444444444444444444444444444444444444444444444444";
    let consumed = json!({"verificationEvidenceDigest":evidence_digest,"contractDigest":contract_digest,
        "runtimeVersion":"test-runtime","runtimeDigest":runtime_digest,"repositorySnapshotDigest":snapshot_digest});
    let evidence = json!({"workItemId":"WI-RETRY","repositoryId":"repository","contractDigest":contract_digest,
        "passed":true,"runtimeVersion":"test-runtime","runtimeDigest":runtime_digest,"repositorySnapshotDigest":snapshot_digest});
    let check = |consumed: &serde_json::Value, evidence: &serde_json::Value| {
        exact_retry_consumption_evidence_matches(
            consumed,
            evidence,
            evidence_digest,
            contract_digest,
            "WI-RETRY",
            "repository",
        )
    };
    assert!(check(&consumed, &evidence));
    for field in [
        "repositorySnapshotDigest",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        for invalid in [
            json!(null),
            json!(7),
            json!({"malformed":true}),
            json!(""),
            json!(" "),
        ] {
            let mut consumed = consumed.clone();
            let mut evidence = evidence.clone();
            consumed[field] = invalid.clone();
            evidence[field] = invalid.clone();
            assert!(
                !check(&consumed, &evidence),
                "matching invalid {field}: {invalid}"
            );
        }
        let mut missing = evidence.clone();
        missing.as_object_mut().unwrap().remove(field);
        let mut null_consumed = consumed.clone();
        null_consumed[field] = json!(null);
        assert!(!check(&null_consumed, &missing), "missing {field}");
        if field != "runtimeVersion" {
            let mut invalid_consumed = consumed.clone();
            let mut invalid_evidence = evidence.clone();
            invalid_consumed[field] = json!("not-a-digest");
            invalid_evidence[field] = json!("not-a-digest");
            assert!(
                !check(&invalid_consumed, &invalid_evidence),
                "malformed digest {field}"
            );
        }
    }
}
