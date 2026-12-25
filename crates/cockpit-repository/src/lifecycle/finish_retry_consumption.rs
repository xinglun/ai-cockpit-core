use cockpit_core::Digest;

struct RetryConsumedFields<'a> {
    verification_evidence_digest: Option<&'a str>,
    contract_digest: Option<&'a str>,
    repository_snapshot_digest: Option<&'a str>,
    runtime_version: Option<&'a str>,
    runtime_digest: Option<&'a str>,
}

struct RetryEvidenceFields<'a> {
    work_item_id: Option<&'a str>,
    repository_id: Option<&'a str>,
    contract_digest: Option<&'a str>,
    repository_snapshot_digest: Option<&'a str>,
    runtime_version: Option<&'a str>,
    runtime_digest: Option<&'a str>,
    passed: Option<bool>,
}

pub(super) fn exact_retry_consumption_evidence_matches(
    consumed: &serde_json::Value,
    evidence: &serde_json::Value,
    evidence_digest: &str,
    contract_digest: &str,
    work_item_id: &str,
    repository_id: &str,
) -> bool {
    use super::super::finish::{
        exact_finish_string, exact_retry_consumption_identity, exact_retry_string_pair,
    };
    fn digest(value: &serde_json::Value) -> Option<&str> {
        value.as_str().filter(|value| Digest::is_valid(value))
    }
    fn version(value: &serde_json::Value) -> Option<&str> {
        value.as_str().filter(|value| !value.trim().is_empty())
    }
    let consumed = RetryConsumedFields {
        verification_evidence_digest: digest(&consumed["verificationEvidenceDigest"]),
        contract_digest: digest(&consumed["contractDigest"]),
        repository_snapshot_digest: digest(&consumed["repositorySnapshotDigest"]),
        runtime_version: version(&consumed["runtimeVersion"]),
        runtime_digest: digest(&consumed["runtimeDigest"]),
    };
    let evidence = RetryEvidenceFields {
        work_item_id: evidence["workItemId"].as_str(),
        repository_id: evidence["repositoryId"].as_str(),
        contract_digest: digest(&evidence["contractDigest"]),
        repository_snapshot_digest: digest(&evidence["repositorySnapshotDigest"]),
        runtime_version: version(&evidence["runtimeVersion"]),
        runtime_digest: digest(&evidence["runtimeDigest"]),
        passed: evidence["passed"].as_bool(),
    };
    exact_retry_consumption_identity!(
        consumed,
        evidence,
        evidence_digest,
        contract_digest,
        work_item_id,
        repository_id
    )
}
