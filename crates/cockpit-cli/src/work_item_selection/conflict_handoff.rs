use serde_json::Value;

#[path = "conflict_rule.rs"]
mod conflict_rule;
use conflict_rule::{exact_conflict_field, explain_parallel_pr_conflict};

pub(crate) const CODE: &str = "work_item_contract_ambiguous";
pub(crate) const ACTION: &str = "prepare_separately_authorized_candidates";
pub(crate) const REMEDIATION: &str = "Human decision required: keep each Work Item's existing authorization and use separate branch/PR candidates consistent with each Contract. Confirm any binding change through the authorized workflow. Then generate current CI plans for those candidates. Do not retry this unchanged PR, choose a Contract automatically, or reuse a previous green receipt.";

pub(super) fn is_work_item(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("WI-") else {
        return false;
    };
    let mut bytes = rest.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub(crate) fn matches(report: &Value, event: &str, head: &str) -> bool {
    let ids = report["conflictingWorkItemIds"]
        .as_array()
        .and_then(|ids| ids.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
    explain_parallel_pr_conflict!(
        (
            report["schemaVersion"].as_u64(),
            report["kind"].as_str(),
            report["state"].as_str(),
            report["event"].as_str(),
            report["headRevision"].as_str(),
            report["failureCode"].as_str(),
            report["humanDecisionRequired"].as_bool(),
            report["nextAction"].as_str(),
            report["remediation"].as_str(),
            report["automaticRetry"].as_bool(),
            report["automaticRebind"].as_bool(),
        ),
        event,
        head,
        ids.as_deref(),
        CODE,
        ACTION,
        REMEDIATION,
        |left: &str, right: &str| left == right,
        |ids: &[&str]| {
            ids.iter().copied().all(is_work_item) && ids.windows(2).all(|pair| pair[0] < pair[1])
        },
        |ids: &[&str]| ids.len() >= 2
    )
}
