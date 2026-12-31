use super::{BTreeMap, GateDefinition, Value, json};

pub(super) fn observe_prerequisites(
    gates: &BTreeMap<&str, &GateDefinition>,
    previous: &BTreeMap<String, Value>,
    bound: std::result::Result<(), &str>,
) -> Value {
    json!(
        [
            "ci_hci_human_takeover_outcome",
            "ci_hci_published_predecessor_exit",
            "ci_hci_work_item_retry_summary",
            "ci_hci_workspace_timeout_cli",
            "ci_retired_feature_policy_regression",
            "release_adopter_receipt_schema",
        ]
        .map(|case| {
            let prerequisite = gates.get(case).and_then(|gate| gate.depends_on.first());
            let state = bound.and_then(|()| {
                prerequisite
                    .and_then(|id| previous.get(id))
                    .map(|result| result["state"].clone())
                    .ok_or("prerequisite_result_absent")
            });
            json!({
                "gateId": case,
                "prerequisite": prerequisite,
                "observation": if state.is_ok() { "observed" } else { "not_run" },
                "reason": state.as_ref().err(),
                "prerequisiteState": state.unwrap_or_else(|_| json!("unknown")),
            })
        })
    )
}
