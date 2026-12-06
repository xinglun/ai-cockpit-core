use std::collections::BTreeSet;

use cockpit_verification::incremental_impact::{
    ChangeKind, ChangedPath, GateInputs, SelectionMode, select_development_gates,
    select_manifest_development_gates,
};

fn gates() -> Vec<GateInputs> {
    vec![
        GateInputs {
            id: "policy".into(),
            input_patterns: vec![],
            depends_on: vec![],
            always_run: true,
        },
        GateInputs {
            id: "cli_tests".into(),
            input_patterns: vec!["crates/cockpit-cli/**".into()],
            depends_on: vec!["policy".into()],
            always_run: false,
        },
        GateInputs {
            id: "docs_tests".into(),
            input_patterns: vec!["docs/**".into()],
            depends_on: vec!["policy".into()],
            always_run: false,
        },
    ]
}

fn modified(path: &str) -> ChangedPath {
    ChangedPath {
        path: path.into(),
        kind: ChangeKind::Modified,
    }
}

#[test]
fn known_change_selects_owning_gate_and_dependency() {
    let selected = select_development_gates(
        &gates(),
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Incremental);
    assert_eq!(selected.gate_ids, vec!["policy", "cli_tests"]);
}

#[test]
fn unknown_change_falls_back_to_every_gate() {
    let selected = select_development_gates(&gates(), &[modified("assets/icon.svg")], false);
    assert_eq!(selected.mode, SelectionMode::Full);
    assert_eq!(selected.gate_ids.len(), 3);
}

#[test]
fn missing_mapping_falls_back_to_every_gate() {
    let mut incomplete = gates();
    incomplete[1].input_patterns.clear();
    let selected = select_development_gates(
        &incomplete,
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Full);
}

#[test]
fn deleted_or_renamed_path_falls_back_to_every_gate() {
    for kind in [ChangeKind::Deleted, ChangeKind::Renamed] {
        let selected = select_development_gates(
            &gates(),
            &[ChangedPath {
                path: "crates/cockpit-cli/src/main.rs".into(),
                kind,
            }],
            false,
        );
        assert_eq!(selected.mode, SelectionMode::Full);
    }
}

#[test]
fn final_candidate_always_selects_every_gate() {
    let selected = select_development_gates(
        &gates(),
        &[modified("crates/cockpit-cli/src/main.rs")],
        true,
    );
    assert_eq!(selected.mode, SelectionMode::Full);
    assert_eq!(selected.gate_ids.len(), 3);
}

#[test]
fn cyclic_dependencies_fall_back_to_full() {
    let mut cyclic = gates();
    cyclic[0].depends_on.push("cli_tests".into());
    let selected = select_development_gates(
        &cyclic,
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Full);
}

#[test]
fn control_plane_change_falls_back_to_full() {
    let mut mapped = gates();
    mapped[1].input_patterns.extend([
        "Cargo.toml".into(),
        "tests/ci/**".into(),
        "crates/cockpit-verification/src/**".into(),
    ]);
    for path in [
        "Cargo.toml",
        "crates/cockpit-cli/Cargo.toml",
        "tests/ci/repository_gate_manifest.json",
        "crates/cockpit-verification/src/lib.rs",
    ] {
        let selected = select_development_gates(&mapped, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Full, "{path}");
    }
}

#[test]
fn production_manifest_conservatively_omits_only_independent_gates() {
    let manifest: cockpit_verification::gate_plan::GateManifest = serde_json::from_str(
        include_str!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .expect("released gate manifest");
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let selected = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Incremental);
    let expected_omitted = BTreeSet::from([
        "ci_dependency_direction".to_owned(),
        "ci_process_observer_test_runner".to_owned(),
        "evaluation_cognitive_benefit".to_owned(),
    ]);
    let expected_selected = required
        .iter()
        .filter(|id| !expected_omitted.contains(*id))
        .cloned()
        .collect::<BTreeSet<_>>();
    let actual_selected = selected.gate_ids.iter().cloned().collect::<BTreeSet<_>>();
    assert_eq!(selected.gate_ids.len(), actual_selected.len());
    assert_eq!(actual_selected, expected_selected);
    assert!(
        selected
            .gate_ids
            .iter()
            .any(|id| id == "ci_no_warnings_quality")
    );
    let warning_gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "ci_no_warnings_quality")
        .expect("warning quality gate");
    assert!(warning_gate.impact_inputs.as_ref().is_some_and(|inputs| {
        inputs
            .iter()
            .any(|path| path == "crates/cockpit-cli/src/main.rs")
    }));
    let unknown = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("unmapped/new-input.bin")],
        false,
    );
    assert_eq!(unknown.mode, SelectionMode::Full);
    assert_eq!(unknown.gate_ids, required);
    let dependency_change = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-cli/src/repository_gate_report.rs")],
        false,
    );
    assert_eq!(dependency_change.mode, SelectionMode::Incremental);
    assert!(
        dependency_change
            .gate_ids
            .iter()
            .any(|id| id == "ci_dependency_direction")
    );
    let evaluation_change = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified(
            "tests/evaluation/cognitive-benefit-case-fixture.json",
        )],
        false,
    );
    assert_eq!(evaluation_change.mode, SelectionMode::Incremental);
    assert!(
        evaluation_change
            .gate_ids
            .iter()
            .any(|id| id == "evaluation_cognitive_benefit")
    );
}

#[test]
fn declared_manifest_inputs_can_select_a_subset() {
    let mut manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .expect("manifest JSON");
    manifest["gates"] = serde_json::json!([
        {"category":"ci","command":["true"],"dependsOn":[],"id":"policy","minimumProfile":"light","impactAlways":true},
        {"category":"ci","command":["true"],"dependsOn":["policy"],"id":"cli_tests","minimumProfile":"light","impactInputs":["crates/cockpit-cli/**"]},
        {"category":"docs","command":["true"],"dependsOn":["policy"],"id":"docs_tests","minimumProfile":"light","impactInputs":["docs/**"]}
    ]);
    let manifest: cockpit_verification::gate_plan::GateManifest =
        serde_json::from_value(manifest).expect("declared manifest");
    let required = ["policy".into(), "cli_tests".into(), "docs_tests".into()];
    let selected = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Incremental);
    assert_eq!(selected.gate_ids, vec!["policy", "cli_tests"]);
}

#[test]
fn one_protected_source_change_selects_its_architecture_or_help_gate() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    for (path, expected) in [
        (
            "crates/cockpit-repository/src/coordination_store.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/collaboration.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/superseded_review.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-protocol/src/superseded_review.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-agent/src/superseded_review.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-cli/src/superseded_review.rs",
            "ci_public_help",
        ),
        ("crates/cockpit-cli/src/main.rs", "ci_public_help"),
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Incremental, "{path}");
        assert!(
            selected.gate_ids.iter().any(|id| id == expected),
            "{path}: missing {expected}"
        );
    }
}
