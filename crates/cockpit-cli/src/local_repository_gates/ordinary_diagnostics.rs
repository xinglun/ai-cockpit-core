#[path = "ordinary_prefix_failure_rule.rs"]
#[macro_use]
mod ordinary_prefix_failure_rule;

use serde_json::Value;

fn unique_gate_observation<'a>(id: &str, observation: &'a Value) -> Option<&'a Value> {
    let mut matching = observation["gates"]
        .as_array()?
        .iter()
        .filter(|gate| gate["id"] == id);
    let gate = matching.next()?;
    matching.next().is_none().then_some(gate)
}

fn safe_gate_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
}

fn first_failed_prerequisite<'a>(order: &[&'a str], observation: &Value) -> Option<&'a str> {
    order.iter().copied().find(|id| {
        safe_gate_id(id)
            && unique_gate_observation(id, observation)
                .is_some_and(|gate| gate["state"] == "failed")
    })
}

pub(super) fn prefix_failure_diagnostic(
    order: &[&str],
    observation: &Value,
    revision: &str,
    platform: &str,
) -> String {
    let revision =
        if matches!(revision.len(), 40 | 64) && revision.bytes().all(|ch| ch.is_ascii_hexdigit()) {
            revision
        } else {
            "unconfirmed"
        };
    let platform = if safe_gate_id(platform) {
        platform
    } else {
        "unconfirmed"
    };
    let failed = first_failed_prerequisite(order, observation);
    let (code, launched_error, check_error) = failed.map_or((None, false, false), |id| {
        let code =
            unique_gate_observation(id, observation).and_then(|gate| gate["failureCode"].as_str());
        (
            code,
            code.is_some_and(|code| code.strip_prefix("gate_launch_failed:") == Some(id)),
            code.is_some_and(|code| code.strip_prefix("quality_gate_failed:") == Some(id)),
        )
    });
    let classification =
        ordinary_prefix_failure_class!(failed.is_some(), launched_error, check_error);
    let (cause, next) = match (classification, failed) {
        (1, Some(id)) => (
            format!("{id}: gate failed"),
            format!("rerun {id} for this candidate and repair the failing check"),
        ),
        (2, Some(id)) => (
            format!("{id}: could not launch the registered command"),
            format!("restore the registered command for {id} on this platform, then rerun"),
        ),
        (_, Some(id)) if code == Some("gate_test_execution_unconfirmed") => (
            format!("{id}: execution unconfirmed"),
            format!(
                "inspect the gate execution evidence and exact test selection for {id}, then rerun"
            ),
        ),
        _ => (
            "execution unconfirmed".into(),
            "inspect the gate execution evidence for this candidate before retrying".into(),
        ),
    };
    let not_started = observation["launchedGateIds"]
        .as_array()
        .filter(|ids| ids.iter().all(Value::is_string))
        .map(|launched| {
            order
                .iter()
                .copied()
                .filter(|id| {
                    safe_gate_id(id) && !launched.iter().any(|value| value.as_str() == Some(id))
                })
                .collect::<Vec<_>>()
        });
    let not_started = match not_started {
        Some(ids) if ids.is_empty() => "none observed".into(),
        Some(ids) => ids.join(", "),
        None => "unconfirmed".into(),
    };
    format!(
        "ordinary CI {revision} [{platform}], prerequisites: {cause}; not started: {not_started}; neither parallel worker started; next: {next}"
    )
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(super) fn main_gate_failure(
    order: &[&str],
    nonce: &str,
    challenge_digest: &str,
    terminal: &Value,
) -> Option<Value> {
    if !ordinary_main_terminal_is_bound!(
        terminal["schemaVersion"] == 1,
        terminal["nonce"] == nonce,
        terminal["challengeDigest"] == challenge_digest,
        terminal["phase"]["complete"] == false
    ) {
        return None;
    }
    let phase = &terminal["phase"];
    let gates = phase["gates"].as_array()?;
    let id = order.iter().copied().find(|id| {
        safe_gate_id(id)
            && gates
                .iter()
                .any(|gate| gate["id"] == *id && gate["state"] == "failed")
    })?;
    let gate = unique_gate_observation(id, phase)?;
    let code = match gate["failureCode"].as_str().unwrap_or_default() {
        code if code.strip_prefix("quality_gate_failed:") == Some(id) => "quality_gate_failed",
        code if code.strip_prefix("gate_launch_failed:") == Some(id) => "gate_launch_failed",
        "gate_timeout" => "gate_timeout",
        "gate_test_execution_unconfirmed" => "gate_test_execution_unconfirmed",
        "gate_interrupted" => "gate_interrupted",
        "gate_cleanup_unconfirmed" => "gate_cleanup_unconfirmed",
        "gate_runner_preflight_failed" => "gate_runner_preflight_failed",
        "impact_snapshot_stale" => "impact_snapshot_stale",
        _ => "execution_unconfirmed",
    };
    Some(serde_json::json!({"gateId": id, "failureCode": code}))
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
    #[test]
    fn ordinary_prefix_fault_diagnostic_is_accountable() {
        let order = ["ci_repository_prechecks", "workspace_clippy", "postcheck"];
        let revision = "1234567890123456789012345678901234567890";
        let describe = |observation: Value| {
            prefix_failure_diagnostic(&order, &observation, revision, "linux-x86_64")
        };
        let failure = describe(json!({
            "gates":[
                {"id":"ci_repository_prechecks","state":"failed","failureCode":"quality_gate_failed:ci_repository_prechecks","detail":"private fixture trace"},
                {"id":"workspace_clippy","state":"blocked"},
                {"id":"not-registered","state":"failed"}
            ],
            "launchedGateIds":["ci_repository_prechecks"]
        }));
        assert!(failure.contains(revision), "{failure}");
        assert!(failure.contains("linux-x86_64"), "{failure}");
        assert!(
            failure.contains("ci_repository_prechecks: gate failed"),
            "{failure}"
        );
        assert!(
            failure.contains("not started: workspace_clippy, postcheck"),
            "{failure}"
        );
        assert!(failure.contains("repair the failing check"), "{failure}");
        assert!(!failure.contains("private fixture trace"));
        assert!(!failure.contains("not-registered"));
        assert!(failure.contains("neither parallel worker started"));
        let terminal = json!({
            "schemaVersion": 1,
            "nonce": "expected",
            "challengeDigest": "challenge",
            "phase": {
                "complete": false,
                "gates": [
                    {"id":"ci_repository_prechecks","state":"failed","failureCode":"quality_gate_failed:ci_repository_prechecks","detail":"private fixture trace"},
                    {"id":"workspace_clippy","state":"failed","failureCode":"gate_launch_failed:workspace_clippy"},
                    {"id":"unregistered","state":"failed","failureCode":"gate_timeout"}
                ]
            }
        });
        let project =
            |terminal: &Value| main_gate_failure(&order, "expected", "challenge", terminal);
        assert_eq!(
            project(&terminal),
            Some(json!({"gateId":"ci_repository_prechecks","failureCode":"quality_gate_failed"}))
        );
        for (key, value) in [
            ("nonce", json!("wrong")),
            ("challengeDigest", json!("wrong")),
            ("schemaVersion", json!(2)),
        ] {
            let mut foreign = terminal.clone();
            foreign[key] = value;
            assert_eq!(project(&foreign), None);
        }
        let mut ambiguous = terminal.clone();
        ambiguous["phase"]["gates"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"ci_repository_prechecks","state":"passed"}));
        assert_eq!(project(&ambiguous), None);
        let mut complete = terminal.clone();
        complete["phase"]["complete"] = json!(true);
        assert_eq!(project(&complete), None);
        let mut untrusted = terminal;
        untrusted["phase"]["gates"][0]["failureCode"] = json!("private fixture trace");
        assert_eq!(
            project(&untrusted),
            Some(json!({"gateId":"ci_repository_prechecks","failureCode":"execution_unconfirmed"}))
        );

        let environment = describe(json!({
            "gates":[{"id":"ci_repository_prechecks","state":"failed","failureCode":"gate_launch_failed:ci_repository_prechecks"}],
            "launchedGateIds":[]
        }));
        assert!(environment.contains("could not launch"), "{environment}");
        assert!(
            environment.contains("restore the registered command"),
            "{environment}"
        );
        assert!(!environment.contains("repair the failing check"));
        for incomplete in [
            json!({}),
            json!({"gates":[{"id":"not-registered","state":"failed"}]}),
            json!({"gates":[{"id":"ci_repository_prechecks","state":"failed"},{"id":"ci_repository_prechecks","state":"passed"}]}),
            json!({"gates":[{"id":"ci_repository_prechecks","state":"failed","failureCode":"gate_test_execution_unconfirmed"}]}),
        ] {
            let unknown = describe(incomplete);
            assert!(unknown.contains("execution unconfirmed"), "{unknown}");
            assert!(
                unknown.contains("inspect the gate execution evidence"),
                "{unknown}"
            );
            assert!(!unknown.contains("gate failed"), "{unknown}");
        }
    }
}
