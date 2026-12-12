use serde_json::Value;

pub(super) fn first_failed_prerequisite<'a>(
    order: &[&'a str],
    observation: &Value,
) -> Option<&'a str> {
    let gates = observation["gates"].as_array()?;
    order.iter().copied().find(|id| {
        gates
            .iter()
            .any(|gate| gate["id"] == *id && gate["state"] == "failed")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prerequisite_diagnostic_names_only_registered_actual_failures() {
        let order = ["ci_repository_prechecks", "workspace_clippy"];
        let observation = json!({"gates":[
            {"id":"forged remote message","state":"failed","detail":"never echoed"},
            {"id":"workspace_clippy","state":"blocked"},
            {"id":"ci_repository_prechecks","state":"failed"}
        ]});
        assert_eq!(
            first_failed_prerequisite(&order, &observation),
            Some("ci_repository_prechecks")
        );
        assert_eq!(first_failed_prerequisite(&order[1..], &observation), None);
        assert_eq!(first_failed_prerequisite(&order, &json!({})), None);
    }
}
