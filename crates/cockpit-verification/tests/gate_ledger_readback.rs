//! Read the committed migration inputs without deciding admission or retirement.
use cockpit_verification::{
    gate_plan::GateManifest,
    guardrail::{Answer, LedgerClass, LedgerEntry},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MANIFEST: &str = include_str!("../../../tests/ci/repository_gate_manifest.json");
const LEDGER: &str = include_str!("../../../tests/ci/guardrail/ledger.json");

fn rows_by_id<'a>(source: &'a Value, key: &str) -> BTreeMap<&'a str, &'a Value> {
    let mut rows = BTreeMap::new();
    for row in source[key].as_array().expect("row array") {
        let id = row["id"].as_str().expect("row ID");
        assert!(!id.trim().is_empty());
        assert!(rows.insert(id, row).is_none(), "duplicate {key} ID {id}");
    }
    assert!(!rows.is_empty(), "empty {key}");
    rows
}

fn array_or_empty<'a>(row: &'a Value, key: &str) -> &'a [Value] {
    row.get(key).map_or(&[], |value| {
        value.as_array().expect("array field").as_slice()
    })
}

fn check_entry(id: &str, raw: &Value) {
    let entry: LedgerEntry = serde_json::from_value(raw.clone()).expect("ledger entry");
    assert_eq!(entry.id, id);
    assert_eq!(json!(entry.class), raw["class"], "{id}");
    for (key, text) in [
        ("rule", &entry.rule),
        ("replacement", &entry.replacement),
        ("retirementCondition", &entry.retirement_condition),
    ] {
        assert!(!text.trim().is_empty(), "{id} {key}");
        assert_eq!(raw[key], text.as_str(), "{id} {key}");
    }
    assert!(!entry.evidence.is_empty(), "{id}");
    assert!(entry.evidence.iter().all(|s| !s.trim().is_empty()), "{id}");
    assert_eq!(json!(entry.evidence), raw["evidence"], "{id}");
    assert!(
        entry
            .questions
            .keys()
            .map(String::as_str)
            .eq(["q1", "q2", "q3", "q4", "q5", "q6"]),
        "{id}"
    );
    assert_eq!(json!(entry.questions), raw["questions"], "{id}");
    assert_eq!(
        entry.replacement_accepted,
        raw.get("replacementAccepted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        "{id}"
    );
}

#[test]
fn frozen_duties_preserve_source_fields() {
    let source: Value = serde_json::from_str(MANIFEST).expect("manifest JSON");
    let ledger: Value = serde_json::from_str(LEDGER).expect("ledger JSON");
    let manifest: GateManifest = serde_json::from_str(MANIFEST).expect("typed manifest");
    let gates = rows_by_id(&source, "gates");
    let entries = rows_by_id(&ledger, "gates");
    let regressions = rows_by_id(&source, "prePushRegressions");

    let mut seen = BTreeSet::new();
    for gate in &manifest.gates {
        let id = gate.id.as_str();
        assert!(seen.insert(id), "duplicate typed gate {id}");
        let row = gates[id];
        assert_eq!(json!(gate.command), row["command"], "{id}");
        assert_eq!(
            json!(gate.depends_on),
            json!(array_or_empty(row, "dependsOn")),
            "{id}"
        );
        assert_eq!(json!(gate.impact_inputs), row["impactInputs"], "{id}");
        assert_eq!(
            json!(gate.native_evidence),
            json!(array_or_empty(row, "nativeEvidence")),
            "{id}"
        );
        assert_eq!(
            gate.responsibility.is_none(),
            row["responsibility"].is_null(),
            "{id}"
        );
        if gate.responsibility.is_none() {
            check_entry(id, entries[id]);
        }
    }
    assert_eq!(seen, gates.keys().copied().collect());

    assert_eq!(
        source["prePushRegressions"]
            .as_array()
            .expect("prePush rows")
            .iter()
            .map(|row| row["id"].as_str().expect("prePush ID"))
            .collect::<Vec<_>>(),
        manifest
            .pre_push_regressions
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        "prePush ID order"
    );
    let mut pre_push = BTreeSet::new();
    for regression in &manifest.pre_push_regressions {
        let id = regression.id.as_str();
        assert!(pre_push.insert(id), "duplicate typed regression {id}");
        let row = regressions[id];
        assert_eq!(
            json!(regression.exact_tests),
            json!(array_or_empty(row, "exactTests")),
            "{id}"
        );
    }
    assert_eq!(pre_push, regressions.keys().copied().collect());
}

#[test]
fn unknown_answers_and_unaccepted_replacements_remain_distinct() {
    let ledger: Value = serde_json::from_str(LEDGER).expect("ledger JSON");
    let original = ledger["gates"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|row| row["class"] == "mixed" && row.get("replacementAccepted").is_none())
        .expect("mixed duty without an acceptance flag");
    let mut sample = original.clone();
    for (answer, expected) in [("unknown", Answer::Unknown), ("no", Answer::No)] {
        sample["questions"]["q1"] = json!(answer);
        let entry: LedgerEntry = serde_json::from_value(sample.clone()).expect("mixed duty");
        assert_eq!(entry.class, LedgerClass::Mixed);
        assert_eq!(entry.questions["q1"], expected);
        assert_eq!(json!(entry.questions["q2"]), original["questions"]["q2"]);
        assert_eq!(json!(entry.evidence), original["evidence"]);
        assert!(!entry.replacement.trim().is_empty());
        assert!(!entry.replacement_accepted);
    }
    assert_eq!(
        ledger,
        serde_json::from_str::<Value>(LEDGER).expect("unchanged ledger")
    );
}
