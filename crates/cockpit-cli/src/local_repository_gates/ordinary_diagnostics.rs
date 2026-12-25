#[path = "ordinary_prefix_failure_rule.rs"]
#[macro_use]
mod ordinary_prefix_failure_rule;

use serde_json::Value;

struct GateObservation<'a> {
    id: Option<&'a [u8]>,
    state: Option<&'a [u8]>,
    failure_code: Option<&'a [u8]>,
}

#[derive(Clone, Copy)]
enum FailureSearchMode {
    Prefix,
    Main,
}

enum GateSelection {
    Select(usize),
    StopUnknown,
    Continue,
}

fn gate_observations(value: &Value) -> Option<Vec<GateObservation<'_>>> {
    Some(
        value["gates"]
            .as_array()?
            .iter()
            .map(|gate| GateObservation {
                id: gate["id"].as_str().map(str::as_bytes),
                state: gate["state"].as_str().map(str::as_bytes),
                failure_code: gate["failureCode"].as_str().map(str::as_bytes),
            })
            .collect(),
    )
}

fn ordinary_bytes_equal(left: &[u8], right: &[u8]) -> bool {
    left == right
}

fn safe_gate_id(id: &str) -> bool {
    ordinary_safe_gate_id_width!(id.len())
        && id.bytes().all(|byte| ordinary_safe_gate_id_byte!(byte))
}

fn scan_gate(id: &[u8], rows: &[GateObservation<'_>]) -> (Option<usize>, bool, bool) {
    let mut first = None;
    let mut ambiguous = false;
    let mut failed = false;
    for (index, gate) in rows.iter().enumerate() {
        (first, ambiguous, failed) = ordinary_gate_scan_step!(
            first,
            ambiguous,
            failed,
            index,
            gate,
            id,
            ordinary_bytes_equal
        );
    }
    (first, ambiguous, failed)
}

fn select_failed_gate<'a, 'b, 'c>(
    order: &[&'a str],
    rows: &'b [GateObservation<'c>],
    mode: FailureSearchMode,
) -> Option<(&'a str, &'b GateObservation<'c>)> {
    for &id in order {
        if !safe_gate_id(id) {
            continue;
        }
        let (first, ambiguous, failed) = scan_gate(id.as_bytes(), rows);
        match ordinary_gate_selection!(first, ambiguous, failed, mode) {
            GateSelection::Select(index) => return Some((id, &rows[index])),
            GateSelection::StopUnknown => return None,
            GateSelection::Continue => {}
        }
    }
    None
}

fn exact_failure_code_matches(code: &[u8], prefix: &[u8], id: &[u8]) -> bool {
    ordinary_code_length_matches!(code.len(), prefix.len(), id.len())
        && code
            .iter()
            .enumerate()
            .all(|(index, byte)| *byte == ordinary_code_expected_byte!(prefix, id, index))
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
    let observations = gate_observations(observation).unwrap_or_default();
    let selected = select_failed_gate(order, &observations, FailureSearchMode::Prefix);
    let failed = selected.map(|(id, _)| id);
    let code = selected.and_then(|(_, gate)| gate.failure_code);
    let classification =
        ordinary_prefix_failure_class!(failed.map(str::as_bytes), code, exact_failure_code_matches);
    let (cause, next) = match (classification, failed) {
        (1, Some(id)) => (
            format!("{id}: gate failed"),
            format!("rerun {id} for this candidate and repair the failing check"),
        ),
        (2, Some(id)) => (
            format!("{id}: could not launch the registered command"),
            format!("restore the registered command for {id} on this platform, then rerun"),
        ),
        (_, Some(id)) if code == Some(b"gate_test_execution_unconfirmed".as_slice()) => (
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
        terminal["schemaVersion"].as_u64(),
        terminal["nonce"].as_str().map(str::as_bytes),
        nonce.as_bytes(),
        terminal["challengeDigest"].as_str().map(str::as_bytes),
        challenge_digest.as_bytes(),
        terminal["phase"]["complete"].as_bool(),
        ordinary_bytes_equal
    ) {
        return None;
    }
    let observations = gate_observations(&terminal["phase"])?;
    let (id, gate) = select_failed_gate(order, &observations, FailureSearchMode::Main)?;
    let classification = ordinary_prefix_failure_class!(
        Some(id.as_bytes()),
        gate.failure_code,
        exact_failure_code_matches
    );
    let code = match (classification, gate.failure_code) {
        (1, _) => "quality_gate_failed",
        (2, _) => "gate_launch_failed",
        (_, Some(b"gate_timeout")) => "gate_timeout",
        (_, Some(b"gate_test_execution_unconfirmed")) => "gate_test_execution_unconfirmed",
        (_, Some(b"gate_interrupted")) => "gate_interrupted",
        (_, Some(b"gate_cleanup_unconfirmed")) => "gate_cleanup_unconfirmed",
        (_, Some(b"gate_runner_preflight_failed")) => "gate_runner_preflight_failed",
        (_, Some(b"impact_snapshot_stale")) => "impact_snapshot_stale",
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
            select_failed_gate(
                &order,
                &gate_observations(&observation).unwrap(),
                FailureSearchMode::Prefix
            )
            .map(|(id, _)| id),
            Some("ci_repository_prechecks")
        );
        assert!(
            select_failed_gate(
                &order[1..],
                &gate_observations(&observation).unwrap(),
                FailureSearchMode::Prefix
            )
            .is_none()
        );
        assert!(select_failed_gate(&order, &[], FailureSearchMode::Prefix).is_none());
    }
    #[test]
    fn typed_gate_selection_matches_independent_native_uniqueness_and_order_oracle() {
        for byte in 0u8..=u8::MAX {
            let expected = (48..=57).contains(&byte)
                || (65..=90).contains(&byte)
                || (97..=122).contains(&byte)
                || byte == 45
                || byte == 95;
            assert_eq!(
                ordinary_safe_gate_id_byte!(byte),
                expected,
                "raw byte {byte}"
            );
            if let Ok(text) = std::str::from_utf8(&[byte]) {
                assert_eq!(safe_gate_id(text), expected, "native ASCII byte {byte}");
            } else {
                assert!(!expected, "non-ASCII byte {byte} cannot be allowed");
            }
        }
        for length in [0, 1, 127, 128, 129] {
            let expected = (1..=128).contains(&length);
            assert_eq!(
                ordinary_safe_gate_id_width!(length),
                expected,
                "width {length}"
            );
            assert_eq!(
                safe_gate_id(&"A".repeat(length)),
                expected,
                "native width {length}"
            );
        }
        for invalid in [
            "gate:foreign",
            "gate/path",
            "gate name",
            "gate\nline",
            "日",
            "é",
            "gate.",
        ] {
            assert!(
                !safe_gate_id(invalid),
                "unexpected safe identifier: {invalid:?}"
            );
        }
        let order = ["alpha", "beta"];
        let variants = [
            json!({"id":"alpha","state":"failed","failureCode":"quality_gate_failed:alpha"}),
            json!({"id":"alpha","state":"passed"}),
            json!({"id":"beta","state":"failed","failureCode":"gate_launch_failed:beta"}),
            json!({"id":"beta","state":"passed"}),
            json!({"id":"unknown","state":"failed"}),
            json!({"state":"failed"}),
            json!({"id":"alpha","state":null}),
            json!({"id":7,"state":"failed"}),
        ];
        for length in 0..=4 {
            for mut pattern in 0..variants.len().pow(length) {
                let mut records = Vec::new();
                for _ in 0..length {
                    records.push(variants[pattern % variants.len()].clone());
                    pattern /= variants.len();
                }
                let observation = json!({"gates":records});
                let rows = gate_observations(&observation).unwrap();
                let expected_prefix = order.iter().copied().find(|id| {
                    let matched: Vec<_> = records.iter().filter(|row| row["id"] == *id).collect();
                    matched.len() == 1 && matched[0]["state"] == "failed"
                });
                let expected_main = order
                    .iter()
                    .copied()
                    .find(|id| {
                        records
                            .iter()
                            .any(|row| row["id"] == *id && row["state"] == "failed")
                    })
                    .filter(|id| records.iter().filter(|row| row["id"] == *id).count() == 1);
                assert_eq!(
                    select_failed_gate(&order, &rows, FailureSearchMode::Prefix).map(|(id, _)| id),
                    expected_prefix
                );
                assert_eq!(
                    select_failed_gate(&order, &rows, FailureSearchMode::Main).map(|(id, _)| id),
                    expected_main
                );
            }
        }
        for id in ["alpha", "alpha_2", "a-b"] {
            for code in [
                "quality_gate_failed:alpha",
                "quality_gate_failed:alpha_2",
                "gate_launch_failed:a-b",
                "gate_launch_failed:alpha",
                "quality_gate_failed:alpha-extra",
                "quality_gate_failed:",
                "gate_timeout",
                "gate_launch_failed:日",
                "quality_gate_failed:Alpha",
                "",
            ] {
                for prefix in ["quality_gate_failed:", "gate_launch_failed:"] {
                    assert_eq!(
                        exact_failure_code_matches(
                            code.as_bytes(),
                            prefix.as_bytes(),
                            id.as_bytes()
                        ),
                        code.strip_prefix(prefix) == Some(id)
                    );
                }
            }
        }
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

        let overlong = "x".repeat(129);
        let invalid_ids = [
            "gate:foreign",
            "gate/path",
            "gate name",
            "gate\nline",
            "日",
            overlong.as_str(),
        ];
        let mut guarded_order = invalid_ids.to_vec();
        guarded_order.push("workspace_clippy");
        let mut guarded_rows = invalid_ids.iter().map(|id| {
            json!({"id":id,"state":"failed","failureCode":format!("quality_gate_failed:{id}")})
        }).collect::<Vec<_>>();
        guarded_rows.push(json!({"id":"workspace_clippy","state":"failed","failureCode":"quality_gate_failed:workspace_clippy"}));
        let guarded_observation = json!({"gates":guarded_rows,"launchedGateIds":[]});
        let guarded = prefix_failure_diagnostic(
            &guarded_order,
            &guarded_observation,
            revision,
            "platform:foreign",
        );
        assert!(guarded.contains("[unconfirmed]"), "{guarded}");
        assert!(
            guarded.contains("workspace_clippy: gate failed"),
            "{guarded}"
        );
        assert!(
            guarded.contains("not started: workspace_clippy"),
            "{guarded}"
        );
        for id in invalid_ids {
            assert!(
                !guarded.contains(id),
                "unsafe ID rendered: {id:?} in {guarded}"
            );
        }
        let guarded_terminal = json!({"schemaVersion":1,"nonce":"expected","challengeDigest":"challenge",
            "phase":{"complete":false,"gates":guarded_rows}});
        assert_eq!(
            main_gate_failure(&guarded_order, "expected", "challenge", &guarded_terminal),
            Some(json!({"gateId":"workspace_clippy","failureCode":"quality_gate_failed"}))
        );
        assert_eq!(
            main_gate_failure(&invalid_ids, "expected", "challenge", &guarded_terminal),
            None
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
