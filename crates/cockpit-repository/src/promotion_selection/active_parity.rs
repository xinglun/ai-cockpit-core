use cockpit_verification::parity_inputs::{PARITY_PAGES, governance_status_cell};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum LifecycleState {
    ActiveNonParity,
    PrearchiveParityRegistered,
    PrearchiveParityIncomplete,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Finding<'a> {
    work_item_id: &'a str,
    code: &'static str,
    path: &'static str,
    severity: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActiveParity<'a> {
    lifecycle_state: LifecycleState,
    findings: Vec<Finding<'a>>,
}

pub(super) fn prearchive_statuses(path: &str) -> &'static [&'static str] {
    if path.ends_with(".zh-CN.md") {
        &["进行中 → 验证关闭后已实现"]
    } else if path.ends_with(".ja.md") {
        &[
            "In progress → verified close 後 Implemented",
            "進行中 → 検証済みクローズ後に実装済み",
        ]
    } else {
        &["In progress → Implemented after verified close"]
    }
}

pub(super) fn has_prearchive_record_links(work_item_id: &str, line: &str) -> bool {
    [
        format!("`.ai/work-items/archive/{work_item_id}.contract.json`"),
        format!("`.ai/evidence/{work_item_id}.verification.json`"),
        format!("`.ai/decisions/{work_item_id}.finalize.json`"),
        format!("`.ai/decisions/{work_item_id}.close.json`"),
    ]
    .iter()
    .all(|reference| line.contains(reference.as_str()))
}

pub(super) fn evaluate<'a>(
    work_item_id: &'a str,
    projection_required: bool,
    rows: Option<&BTreeMap<&'static str, String>>,
) -> ActiveParity<'a> {
    if !projection_required {
        return ActiveParity {
            lifecycle_state: LifecycleState::ActiveNonParity,
            findings: Vec::new(),
        };
    }
    let findings: Vec<_> = PARITY_PAGES
        .into_iter()
        .filter_map(|path| {
            let expected_statuses = prearchive_statuses(path);
            let code = match rows.and_then(|rows| rows.get(path)) {
                None => "missing_prearchive_parity_entry",
                Some(line)
                    if governance_status_cell(line)
                        .is_some_and(|status| expected_statuses.contains(&status))
                        && has_prearchive_record_links(work_item_id, line) =>
                {
                    return None;
                }
                Some(_) => "invalid_prearchive_parity_registration",
            };
            Some(Finding {
                work_item_id,
                code,
                path,
                severity: "error",
            })
        })
        .collect();
    let lifecycle_state = if findings.is_empty() {
        LifecycleState::PrearchiveParityRegistered
    } else {
        LifecycleState::PrearchiveParityIncomplete
    };
    ActiveParity {
        lifecycle_state,
        findings,
    }
}
