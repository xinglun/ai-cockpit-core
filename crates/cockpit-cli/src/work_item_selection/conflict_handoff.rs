use serde_json::Value;

#[path = "conflict_rule.rs"]
mod conflict_rule;
use conflict_rule::explain_parallel_pr_conflict;

pub(crate) const CODE: &str = "work_item_contract_ambiguous";
pub(crate) const ACTION: &str = "prepare_separately_authorized_candidates";
pub(crate) const REMEDIATION: &str = "Human decision required: keep each Work Item's existing authorization and use separate branch/PR candidates consistent with each Contract. Confirm any binding change through the authorized workflow. Then generate current CI plans for those candidates. Do not retry this unchanged PR, choose a Contract automatically, or reuse a previous green receipt.";

pub(crate) fn matches(report: &Value, event: &str, head: &str) -> bool {
    let ids = report["conflictingWorkItemIds"].as_array();
    let valid_ids = ids.is_some_and(|ids| {
        ids.iter().all(|id| {
            id.as_str()
                .and_then(|id| id.strip_prefix("WI-"))
                .is_some_and(|tail| {
                    tail.as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                        && tail.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                        })
                })
        }) && ids
            .windows(2)
            .all(|pair| pair[0].as_str() < pair[1].as_str())
    });
    let current = report["schemaVersion"] == 1
        && report["kind"] == "work_item_selection"
        && report["state"] == "failed"
        && event == "pull_request"
        && report["event"] == event
        && report["headRevision"] == head
        && report["failureCode"] == CODE
        && report["humanDecisionRequired"] == true
        && report["nextAction"] == ACTION
        && report["remediation"] == REMEDIATION
        && report["automaticRetry"] == false
        && report["automaticRebind"] == false
        && valid_ids;
    explain_parallel_pr_conflict!(current, ids.map_or(0, Vec::len))
}
