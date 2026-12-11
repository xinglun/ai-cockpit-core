use super::{Effect, Obligation, ToolName, obligations};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

fn authoritative_entries() -> Vec<(ToolName, Obligation)> {
    ToolName::ALL
        .iter()
        .copied()
        .flat_map(|tool| {
            obligations(tool, tool.workflow_boundary())
                .into_iter()
                .map(move |obligation| (tool, obligation))
        })
        .collect()
}

fn strings(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

fn exact_behavior(gate: &Value) -> bool {
    let Some(command) = strings(&gate["command"]) else {
        return false;
    };
    let Some((cargo, filter)) = command.split_at_checked(
        command
            .iter()
            .position(|argument| *argument == "--")
            .unwrap_or(command.len()),
    ) else {
        return false;
    };
    let Some(filter) = filter.strip_prefix(&["--"]) else {
        return false;
    };
    let selectors = filter
        .iter()
        .copied()
        .filter(|arg| *arg != "--exact")
        .collect::<BTreeSet<_>>();
    cargo.starts_with(&["cargo", "test"])
        && cargo.contains(&"--locked")
        && filter.len() == selectors.len() + 1
        && filter.contains(&"--exact")
        && !selectors.is_empty()
        && selectors.iter().all(|selector| {
            !selector.is_empty()
                && selector
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':'))
        })
}

fn formal_root(path: &str) -> bool {
    let components = Path::new(path).components().collect::<Vec<_>>();
    matches!(
        components.as_slice(),
        [
            Component::Normal(crates),
            Component::Normal(_),
            Component::Normal(tests),
            Component::Normal(formal),
            Component::Normal(file),
        ] if *crates == "crates" && *tests == "tests" && *formal == "formal"
            && Path::new(file).extension().is_some_and(|extension| extension == "rs")
    )
}

fn issues(entries: &[(ToolName, Obligation)], manifest: &Value, root: &Path) -> Vec<String> {
    let Some(rows) = manifest["gates"].as_array() else {
        return vec!["missing canonical native gate inventory".into()];
    };
    let mut gates = BTreeMap::new();
    let mut owners = BTreeMap::new();
    let mut errors = Vec::new();
    for row in rows {
        let Some(gate) = row["id"].as_str() else {
            return vec!["invalid native gate identity".into()];
        };
        if gates.insert(gate, row).is_some() {
            return vec![format!("duplicate native gate identity: {gate}")];
        }
    }
    for (tool, obligation) in entries {
        let decision = (tool.name(), obligation.action);
        if let Some(existing) = owners.insert(decision, (obligation.gate, obligation.proof)) {
            errors.push(format!(
                "{}/{}: duplicate authority {:?} and {:?}",
                decision.0,
                decision.1,
                existing,
                (obligation.gate, obligation.proof)
            ));
            continue;
        }
        if !matches!(obligation.effect, Effect::Governance | Effect::Execution) {
            continue;
        }
        let fail = |reason: &str| format!("{}/{}: {reason}", decision.0, decision.1);
        let Some(gate) = obligation.gate.filter(|id| id.starts_with("ci_hci_")) else {
            errors.push(fail("missing governed native behavior gate"));
            continue;
        };
        let Some(gate) = gates.get(gate).filter(|row| exact_behavior(row)) else {
            errors.push(fail("missing exact nonempty native behavior gate"));
            continue;
        };
        let Some(proof) = obligation
            .proof
            .filter(|path| formal_root(path) && root.join(path).is_file())
        else {
            errors.push(fail("missing registered formal root"));
            continue;
        };
        if !strings(&gate["impactInputs"]).is_some_and(|inputs| inputs.contains(&proof)) {
            errors.push(fail(
                "native authority does not explicitly bind its formal root",
            ));
        }
    }
    errors
}

pub(super) fn check_current(root: &Path) -> Vec<String> {
    let manifest = read_manifest(root);
    issues(&authoritative_entries(), &manifest, root)
}

fn read_manifest(root: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(root.join(MANIFEST)).unwrap()).unwrap()
}

#[test]
fn actual_authority_rejects_missing_evidence_and_conflicting_owners() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = read_manifest(&root);
    let entries = authoritative_entries();
    assert!(
        issues(&entries, &manifest, &root).is_empty(),
        "{:?}",
        issues(&entries, &manifest, &root)
    );

    let tool = ToolName::parse("work_item_environment_drift").unwrap();
    let arguments = serde_json::json!({"workItemId":"WI-X","generation":1,"action":"record"});
    let decoded = super::decode_tool_arguments(tool, &arguments).unwrap();
    assert_eq!(super::decoded_action(&decoded.call), Some("record"));
    let mut mutated = manifest.clone();
    let row = mutated["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["id"] == "ci_hci_mcp_environment_drift_enrollment")
        .unwrap();
    row["impactInputs"] = serde_json::json!(["**"]);
    assert!(
        issues(&entries, &mutated, &root)
            .iter()
            .any(|error| error.contains("record: native authority does not explicitly bind"))
    );

    let mut missing_native = manifest.clone();
    let row = missing_native["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["id"] == "ci_hci_mcp_environment_drift_enrollment")
        .unwrap();
    row["command"] = serde_json::json!([
        "cargo",
        "test",
        "--locked",
        "-p",
        "cockpit-mcp",
        "--lib",
        "--",
        "--exact"
    ]);
    assert!(
        issues(&entries, &missing_native, &root)
            .iter()
            .any(|error| error.contains("record: missing exact nonempty native behavior gate"))
    );

    let mut wrongly_bound = entries.clone();
    let environment = wrongly_bound
        .iter_mut()
        .find(|(candidate, obligation)| *candidate == tool && obligation.action == "record")
        .unwrap();
    environment.1.proof = Some("crates/cockpit-repository/tests/formal/material_review_record.rs");
    assert!(root.join(environment.1.proof.unwrap()).is_file());
    assert!(
        issues(&wrongly_bound, &manifest, &root)
            .iter()
            .any(|error| error.contains("record: native authority does not explicitly bind"))
    );

    let mut duplicated = entries.clone();
    let mut fork = entries
        .iter()
        .find(|(candidate, obligation)| *candidate == tool && obligation.action == "record")
        .unwrap()
        .1;
    fork.gate = Some("ci_hci_mcp_material_review_record");
    fork.proof = Some("crates/cockpit-repository/tests/formal/material_review_record.rs");
    assert!(issues(&[(tool, fork)], &manifest, &root).is_empty());
    duplicated.push((tool, fork));
    assert!(
        issues(&duplicated, &manifest, &root)
            .iter()
            .any(|error| error.contains("record: duplicate authority"))
    );
}

#[test]
fn thin_adapters_and_multiple_real_entries_may_share_the_same_authority_evidence() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = read_manifest(&root);
    let entries = authoritative_entries();
    let matched = entries
        .iter()
        .filter(|(_, obligation)| obligation.gate == Some("ci_hci_material_review_intent_resume"))
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(matched.len(), 2);
    assert_ne!(matched[0].1.action, matched[1].1.action);
    assert_eq!(matched[0].1.proof, matched[1].1.proof);
    assert!(issues(&matched, &manifest, &root).is_empty());
}
