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
fn production_readme_only_does_not_schedule_unrelated_workspace_checks() {
    use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};
    use cockpit_verification::incremental_impact::hosted_hci_impact;
    use serde_json::json;
    let manifest_bytes = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
    let manifest_json = serde_json::from_slice(manifest_bytes).unwrap();
    let manifest = load_manifest(manifest_bytes).unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let expensive = [
        "workspace_clippy",
        "workspace_format",
        "workspace_package_tests",
    ];
    for path in ["README.md", "README.ja.md", "README.zh-CN.md"] {
        let changes = [modified(path)];
        let ordinary = select_manifest_development_gates(&manifest, &required, &changes, false);
        assert_eq!(ordinary.mode, SelectionMode::Incremental, "{path}");
        assert!(
            ordinary
                .gate_ids
                .iter()
                .any(|id| id == "docs_governance_integrity")
        );
        assert!(ordinary.gate_ids.iter().any(|id| id == "docs_acceptance"));
        for id in expensive {
            assert!(
                !ordinary.gate_ids.iter().any(|gate| gate == id),
                "{path} schedules {id}"
            );
        }
        let route = serde_json::to_value(
            plan_gate_route(
                &manifest,
                &GatePlanInput {
                    base_revision: "a".repeat(40),
                    head_revision: "b".repeat(40),
                    stage: "pull_request".into(),
                    risk: "normal".into(),
                    manifest_digest: cockpit_core::Digest::sha256_bytes(manifest_bytes).to_string(),
                    changed_paths: vec![path.into()],
                    ..GatePlanInput::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
        let mut hosted = json!({
            "schemaVersion": 1,
            "kind": "ci_tested_impact",
            "eventName": "pull_request",
            "sourceHeadRevision": route["headRevision"],
            "testedManifestDigest": route["manifestDigest"],
            "testedRevision": "c".repeat(40),
            "testedTree": "d".repeat(40),
            "receiptDigest": "sha256:fixture",
            "observation": {"state": "confirmed", "changes": changes},
        });
        let impact = hosted_hci_impact(&manifest_json, &route, &hosted).unwrap();
        for id in expensive {
            assert!(
                impact.unchanged_gate_ids.contains(id),
                "hosted {path} schedules {id}"
            );
        }
        assert!(!impact.unchanged_gate_ids.contains("docs_acceptance"));
        hosted["observation"]["state"] = json!("unknown");
        assert!(hosted_hci_impact(&manifest_json, &route, &hosted).is_none());
        let release = select_manifest_development_gates(&manifest, &required, &changes, true);
        assert_eq!(release.gate_ids, required, "{path}");
    }
    let rust = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-core/src/lib.rs")],
        false,
    );
    for id in expensive {
        assert!(
            rust.gate_ids.iter().any(|gate| gate == id),
            "Rust omitted {id}"
        );
    }
    let doc_input = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("docs/reference/commands.md")],
        false,
    );
    assert!(
        doc_input
            .gate_ids
            .iter()
            .any(|gate| gate == "workspace_package_tests")
    );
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
        "ci_hci_activation_publication_prefix".to_owned(),
        "ci_hci_archive_publication_recovery".to_owned(),
        "ci_hci_batch_authority_inheritance".to_owned(),
        "ci_hci_composition_launch_custody".to_owned(),
        "ci_hci_optional_verification_cache".to_owned(),
        "ci_hci_ordinary_finish_terminal_restart".to_owned(),
        "ci_hci_ordinary_finish_withdrawal".to_owned(),
        "ci_hci_parallel_slot_identity".to_owned(),
        "ci_hci_prepared_start_kernel".to_owned(),
        "ci_hci_prepared_start_mcp".to_owned(),
        "ci_hci_published_predecessor_exit".to_owned(),
        "ci_hci_reservation_lifetime".to_owned(),
        "ci_hci_quarantined_close_usage".to_owned(),
        "ci_hci_scoped_resource_conflict".to_owned(),
        "ci_hci_verification_attempt_advisory".to_owned(),
        "ci_hci_verification_late_projection_rollback".to_owned(),
    ]);
    for id in [
        "ci_hci_archived_verification_derivative",
        "ci_hci_execution_checklist_preparation",
        "ci_hci_file_size_native_feedback",
        "ci_hci_mcp_detected_verification_native",
        "ci_hci_mcp_hosted_handoff_publication",
        "ci_hci_cli_initial_activation_source_selection",
        "ci_hci_hosted_worktree_prepare_identity",
        "ci_hci_hosted_worktree_removal_resume",
        "ci_hci_mcp_batch_ledger_committed_read",
        "ci_hci_mcp_batch_manifest_review",
        "ci_hci_mcp_batch_outcome_exact",
        "ci_hci_mcp_batch_start_check",
        "ci_hci_mcp_composition_backend_admission",
        "ci_hci_mcp_material_candidate_binding",
        "ci_hci_mcp_material_first_publication",
        "ci_hci_mcp_ordinary_cleanup_binding",
        "ci_hci_mcp_single_grant_termination",
        "ci_hci_resource_quarantine_projection",
        "ci_hci_unprepared_start_scaffold_recovery",
        "ci_hci_work_item_process_cleanup",
        "ci_hci_outcome_host_io",
        "ci_hci_outcome_host_entry",
        "ci_hci_start_cleanup_discovery",
        "ci_hci_start_cleanup_continuation",
        "ci_hci_start_cleanup_cli_checkpoint",
        "ci_hci_prepared_start_mcp_authority",
        "ci_process_observer_test_runner",
        "evaluation_cognitive_benefit",
    ] {
        let gate = manifest.gates.iter().find(|gate| gate.id == id).unwrap();
        assert!(
            selected.gate_ids.iter().any(|selected| selected == id),
            "native ai-cockpit consumer omitted: {id}"
        );
        assert!(
            gate.impact_inputs
                .as_ref()
                .unwrap()
                .iter()
                .any(|path| path == "crates/cockpit-cli/src/main.rs"),
            "missing CLI entry: {id}"
        );
    }
    let authority_gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "ci_hci_prepared_start_mcp_authority")
        .unwrap();
    assert!(
        authority_gate
            .command
            .windows(4)
            .any(|words| words == ["-p", "cockpit-cli", "--test", "lifecycle"])
    );
    let protocol_authorization = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified(
            "crates/cockpit-protocol/src/task_authorization.rs",
        )],
        false,
    );
    assert_eq!(protocol_authorization.mode, SelectionMode::Incremental);
    let missing: Vec<_> = [
        "ci_hci_archived_verification_derivative",
        "ci_hci_batch_authority_inheritance",
    ]
    .into_iter()
    .filter(|id| {
        !protocol_authorization
            .gate_ids
            .iter()
            .any(|selected| selected == id)
    })
    .collect();
    assert!(
        missing.is_empty(),
        "native Protocol consumers omitted: {missing:?}"
    );

    for (id, producer) in [
        (
            "ci_hci_optional_verification_cache",
            "crates/cockpit-repository/src/verification_cache_rule.rs",
        ),
        (
            "ci_hci_ordinary_finish_terminal_restart",
            "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish_rule.rs",
        ),
        (
            "ci_hci_ordinary_finish_withdrawal",
            "crates/cockpit-repository/src/task_authorization.rs",
        ),
        (
            "ci_hci_verification_attempt_advisory",
            "crates/cockpit-repository/src/verification_attempt_advisory_rule.rs",
        ),
    ] {
        let gate = manifest.gates.iter().find(|gate| gate.id == id).unwrap();
        assert!(
            gate.command
                .windows(2)
                .any(|words| words == ["-p", "cockpit-repository"]),
            "unexpected CLI dependency: {id}"
        );
        let native =
            select_manifest_development_gates(&manifest, &required, &[modified(producer)], false);
        assert_eq!(native.mode, SelectionMode::Incremental, "{producer}");
        assert!(
            native.gate_ids.iter().any(|selected| selected == id),
            "native producer omitted: {id}"
        );
    }
    let main_inputs = [
        "**",
        "*.rs",
        "crates/**",
        "crates/cockpit-cli/src/**",
        "crates/cockpit-cli/src/main.rs",
    ];
    let mut expected_selected = manifest
        .gates
        .iter()
        .filter(|gate| {
            gate.impact_always
                || gate.impact_inputs.as_ref().is_some_and(|inputs| {
                    inputs
                        .iter()
                        .any(|input| main_inputs.contains(&input.as_str()))
                })
        })
        .map(|gate| gate.id.clone())
        .collect::<BTreeSet<_>>();
    expected_selected.extend([
        "ci_hci_checkpoint_recovery_cli".to_owned(),
        "ci_hci_dependency_audit_cli".to_owned(),
    ]);
    loop {
        let prerequisites = manifest
            .gates
            .iter()
            .filter(|gate| expected_selected.contains(&gate.id))
            .flat_map(|gate| gate.depends_on.iter().cloned())
            .collect::<BTreeSet<_>>();
        let before = expected_selected.len();
        expected_selected.extend(prerequisites);
        if before == expected_selected.len() {
            break;
        }
    }
    let actual_selected = selected.gate_ids.iter().cloned().collect::<BTreeSet<_>>();
    assert_eq!(selected.gate_ids.len(), actual_selected.len());
    assert_eq!(actual_selected, expected_selected);
    assert!(expected_omitted.iter().all(|id| required.contains(id)));
    assert!(actual_selected.is_disjoint(&expected_omitted));
    let dependency = selected
        .gate_ids
        .iter()
        .position(|id| id == "ci_dependency_direction")
        .expect("SSOT dependency must be selected");
    let projection = selected
        .gate_ids
        .iter()
        .position(|id| id == "ci_projection_ssot")
        .expect("all source changes must select SSOT projection");
    let regression = selected
        .gate_ids
        .iter()
        .position(|id| id == "ci_projection_ssot_regression")
        .expect("all source changes must select SSOT regression");
    assert!(
        dependency < projection && projection < regression,
        "SSOT dependency closure must execute in order"
    );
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
    let definition = serde_json::json!({"schemaVersion": 3, "gates": [
        {"category":"ci","command":["true","policy"],"dependsOn":[],"id":"a_policy","impactAlways":true},
        {"category":"ci","command":["true","cli"],"dependsOn":["a_policy"],"id":"b_cli_tests","impactInputs":["crates/cockpit-cli/**"]},
        {"category":"docs","command":["true","docs"],"dependsOn":["a_policy"],"id":"c_docs_tests","impactInputs":["docs/**"]}
    ]});
    let manifest =
        cockpit_verification::gate_plan::load_manifest(&serde_json::to_vec(&definition).unwrap())
            .expect("declared manifest");
    let required = [
        "a_policy".into(),
        "b_cli_tests".into(),
        "c_docs_tests".into(),
    ];
    let selected = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-cli/src/main.rs")],
        false,
    );
    assert_eq!(selected.mode, SelectionMode::Incremental);
    assert_eq!(selected.gate_ids, vec!["a_policy", "b_cli_tests"]);
}

#[test]
fn native_human_takeover_gates_follow_owned_inputs_and_release_runs_all() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let outcome_gates = [
        "ci_hci_human_takeover_outcome",
        "ci_hci_human_takeover_outcome_parity",
        "ci_hci_human_takeover_outcome_trilingual",
    ];
    let unaffected = [
        "ci_hci_prepared_start_cli",
        "ci_hci_resource_quarantine_projection",
    ];
    let outcome = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified(
            "crates/cockpit-repository/src/outcome_render/presentation.rs",
        )],
        false,
    );
    assert_eq!(outcome.mode, SelectionMode::Incremental);
    for id in outcome_gates {
        assert!(outcome.gate_ids.iter().any(|gate| gate == id), "{id}");
    }
    for id in unaffected {
        assert!(!outcome.gate_ids.iter().any(|gate| gate == id), "{id}");
    }
    let unrelated = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-git/src/committed_file_sizes.rs")],
        false,
    );
    assert_eq!(unrelated.mode, SelectionMode::Incremental);
    assert!(
        unrelated
            .gate_ids
            .iter()
            .any(|gate| gate == "ci_hci_file_size_native_feedback")
    );
    for id in outcome_gates {
        assert!(!unrelated.gate_ids.iter().any(|gate| gate == id), "{id}");
    }
    let collaboration = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("crates/cockpit-repository/src/collaboration.rs")],
        false,
    );
    assert_eq!(collaboration.mode, SelectionMode::Incremental);
    assert!(
        collaboration
            .gate_ids
            .iter()
            .any(|gate| gate == "ci_hci_human_takeover_outcome_parity")
    );
    for (path, expected) in [
        (
            "crates/cockpit-release/src/resume/receipt_replacement.rs",
            true,
        ),
        ("crates/cockpit-release/src/recovery.rs", true),
        ("docs/philosophy.zh-CN.md", false),
    ] {
        let selection =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selection.mode, SelectionMode::Incremental, "{path}");
        for id in [
            "ci_hci_receipt_replacement_completed",
            "ci_hci_receipt_replacement_retry",
        ] {
            assert_eq!(
                selection.gate_ids.iter().any(|gate| gate == id),
                expected,
                "{path}: {id}"
            );
        }
    }
    let delivery_gate = "ci_hci_outcome_host_entry";
    let delivery_proof = "crates/cockpit-agent/tests/formal/outcome_host_io.rs";
    let delivery =
        select_manifest_development_gates(&manifest, &required, &[modified(delivery_proof)], false);
    assert_eq!(delivery.mode, SelectionMode::Incremental);
    assert!(delivery.gate_ids.iter().any(|gate| gate == delivery_gate));
    assert!(!unrelated.gate_ids.iter().any(|gate| gate == delivery_gate));
    let release = select_manifest_development_gates(&manifest, &required, &[], true);
    assert_eq!(release.mode, SelectionMode::Full);
    assert_eq!(release.gate_ids, required);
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
            "crates/cockpit-repository/src/coordination_pause_request_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/coordination_acknowledge_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/coordination_impact_binding_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/environment_drift_record_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/reservation_lifetime_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/resource_quarantine_projection_rule.rs",
            "ci_dependency_direction",
        ),
        (
            "crates/cockpit-repository/src/coordination_store_lock_tests.rs",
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

#[test]
fn direct_archive_rule_changes_select_affected_native_gates() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let ordinary = "ci_hci_ordinary_archive_manifest_origin";
    let protected = "ci_hci_protected_archive_historical_authority";
    let legacy = "ci_hci_historical_material_finalization_advisory";
    for (path, expected) in [
        (
            "crates/cockpit-protocol/src/work_item_contract.rs",
            &[ordinary, protected, legacy][..],
        ),
        (
            "crates/cockpit-repository/src/resource_lifecycle/git_history.rs",
            &[ordinary, protected, legacy][..],
        ),
        (
            "crates/cockpit-repository/src/lib.rs",
            &[ordinary, protected][..],
        ),
        (
            "crates/cockpit-repository/src/governance_controls.rs",
            &[protected][..],
        ),
        (
            "crates/cockpit-repository/src/contract_amendment.rs",
            &[protected][..],
        ),
        (
            "crates/cockpit-repository/src/contract_amendment/activation_custody.rs",
            &[protected][..],
        ),
        (
            "crates/cockpit-repository/src/contract_amendment/amendment_history.rs",
            &[protected][..],
        ),
        (
            "crates/cockpit-repository/src/material_review.rs",
            &[legacy][..],
        ),
        (
            "crates/cockpit-repository/src/material_source_inventory.rs",
            &[legacy][..],
        ),
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Incremental, "{path}");
        for gate in expected {
            assert!(
                selected.gate_ids.iter().any(|id| id == gate),
                "{path} omitted {gate}"
            );
        }
    }
    let docs = select_manifest_development_gates(
        &manifest,
        &required,
        &[modified("docs/reference/source-file-budget.md")],
        false,
    );
    assert_eq!(docs.mode, SelectionMode::Incremental);
    assert!(
        docs.gate_ids
            .iter()
            .all(|id| ![ordinary, protected, legacy].contains(&id.as_str()))
    );
}

#[test]
fn shared_hosted_hci_selection_rejects_missing_or_final_scope() {
    use cockpit_verification::incremental_impact::{hosted_hci_impact, unchanged_hci_witness};
    use serde_json::json;
    let manifest = json!({"gates":[
        {"id":"ci_hci_changed","impactInputs":["docs/changed.md"]},
        {"id":"ci_hci_unaffected","impactInputs":["docs/unaffected.md"]}
    ]});
    let route = json!({
        "stage":"pull_request","selectedProfile":"light","risk":"normal","headRevision":"fixture-head",
        "manifestDigest":"sha256:fixture","requiredGateIds":["ci_hci_changed","ci_hci_unaffected"]
    });
    let mut witnessed = json!({"schemaVersion":1,"kind":"ci_tested_impact",
        "eventName":"pull_request","sourceHeadRevision":"fixture-head","testedManifestDigest":"sha256:fixture",
        "testedRevision":"fixture-test-revision","testedTree":"fixture-tree","receiptDigest":"sha256:bound",
        "observation":{"state":"confirmed","changes":[{"path":"docs/changed.md","kind":"modified"}]}
    });
    let impact = hosted_hci_impact(&manifest, &route, &witnessed).unwrap();
    assert!(unchanged_hci_witness(Some(&impact), "ci_hci_changed", true).is_none());
    assert!(unchanged_hci_witness(Some(&impact), "ci_hci_unaffectee", true).is_none());
    let skipped = unchanged_hci_witness(Some(&impact), "ci_hci_unaffected", true).unwrap();
    assert_eq!(skipped["receiptDigest"], witnessed["receiptDigest"]);
    assert!(unchanged_hci_witness(Some(&impact), "ci_hci_unaffected", false).is_none());
    assert!(unchanged_hci_witness(None, "ci_hci_unaffected", true).is_none());
    for (route_field, witness_field) in [
        ("headRevision", "sourceHeadRevision"),
        ("manifestDigest", "testedManifestDigest"),
    ] {
        for invalid in [None, Some(json!("")), Some(json!(0)), Some(json!(null))] {
            let mut malformed_route = route.clone();
            let mut malformed_witness = witnessed.clone();
            match &invalid {
                Some(value) => {
                    malformed_route[route_field] = value.clone();
                    malformed_witness[witness_field] = value.clone();
                }
                None => {
                    malformed_route.as_object_mut().unwrap().remove(route_field);
                    malformed_witness
                        .as_object_mut()
                        .unwrap()
                        .remove(witness_field);
                }
            }
            assert!(
                hosted_hci_impact(&manifest, &malformed_route, &malformed_witness).is_none(),
                "equally invalid raw identities must not bind: {route_field}, {witness_field}, {invalid:?}"
            );
        }
    }
    for field in ["testedRevision", "testedTree", "receiptDigest"] {
        for invalid in [json!(""), json!(0), json!(null)] {
            let mut malformed = witnessed.clone();
            malformed[field] = invalid.clone();
            assert!(
                hosted_hci_impact(&manifest, &route, &malformed).is_none(),
                "missing or invalid required witness identity must not bind: {field}, {invalid:?}"
            );
        }
    }
    for (field, invalid) in [
        ("stage", json!("pull_requesu")),
        ("risk", json!("normam")),
        ("contractPath", json!(0)),
        ("contractDigest", json!(false)),
    ] {
        let mut malformed_route = route.clone();
        malformed_route[field] = invalid;
        assert!(hosted_hci_impact(&manifest, &malformed_route, &witnessed).is_none());
    }
    use cockpit_verification::incremental_impact::admits_observed_hosted_workspace_subset;
    let expected = json!({"testedRevision":"fixture-head-a", "manifestDigest":"sha256:fixture"});
    let changed = json!({"testedRevision":"fixture-head-b", "manifestDigest":"sha256:fixture"});
    assert!(admits_observed_hosted_workspace_subset(
        "merge",
        None,
        None,
        Ok::<_, ()>(expected.clone()),
        &expected
    ));
    assert!(!admits_observed_hosted_workspace_subset(
        "merge",
        None,
        None,
        Ok::<_, ()>(changed),
        &expected
    ));
    assert!(!admits_observed_hosted_workspace_subset(
        "merge",
        None,
        None,
        Err::<serde_json::Value, _>(()),
        &expected
    ));
    assert!(!admits_observed_hosted_workspace_subset(
        "merge",
        Some("contract"),
        None,
        Ok::<_, ()>(expected.clone()),
        &expected
    ));
    assert!(!admits_observed_hosted_workspace_subset(
        "release",
        None,
        None,
        Ok::<_, ()>(expected.clone()),
        &expected
    ));
    let mut push_route = route.clone();
    push_route["stage"] = json!("merge");
    push_route["baseRevision"] = json!("fixture-before");
    let mut push = witnessed.clone();
    push["eventName"] = json!("push");
    push["testedRevision"] = push_route["headRevision"].clone();
    push["observation"]["baseRevision"] = push_route["baseRevision"].clone();
    for invalid in [json!(""), json!(0), json!(null)] {
        let mut malformed_route = push_route.clone();
        let mut malformed = push.clone();
        malformed_route["baseRevision"] = invalid.clone();
        malformed["observation"]["baseRevision"] = invalid;
        assert!(hosted_hci_impact(&manifest, &malformed_route, &malformed).is_none());
    }
    let impact = hosted_hci_impact(&manifest, &push_route, &push)
        .expect("ordinary quality push has the same verified impact semantics");
    assert!(unchanged_hci_witness(Some(&impact), "ci_hci_changed", true).is_none());
    assert!(unchanged_hci_witness(Some(&impact), "ci_hci_unaffected", true).is_some());
    assert!(hosted_hci_impact(&manifest, &route, &push).is_none());
    let mut release = push_route.clone();
    release["stage"] = json!("release");
    assert!(hosted_hci_impact(&manifest, &release, &push).is_none());
    push["observation"]["baseRevision"] = json!("another-before");
    assert!(hosted_hci_impact(&manifest, &push_route, &push).is_none());
    push["observation"]["baseRevision"] = push_route["baseRevision"].clone();
    push["observation"]["changes"] = json!([]);
    let unchanged = hosted_hci_impact(&manifest, &push_route, &push).unwrap();
    assert_eq!(unchanged.unchanged_gate_ids.len(), 2);
    let production = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
    let manifest_json = serde_json::from_slice(production).unwrap();
    let production = cockpit_verification::gate_plan::load_manifest(production).unwrap();
    let input = cockpit_verification::gate_plan::GatePlanInput {
        base_revision: "fixture-before".into(),
        head_revision: "fixture-head".into(),
        stage: "merge".into(),
        risk: "normal".into(),
        requested_profile: None,
        changed_paths: vec!["docs/unrelated.md".into()],
        manifest_digest: "sha256:fixture".into(),
        contract_path: None,
        contract_digest: None,
        contract_risk: None,
    };
    let actual = cockpit_verification::gate_plan::plan_gate_route(&production, &input).unwrap();
    let actual = serde_json::to_value(actual).unwrap();
    assert!(actual.get("selectedProfile").is_none());
    push["observation"]["changes"] = json!([{"path":"docs/unrelated.md","kind":"modified"}]);
    let bound = hosted_hci_impact(&manifest_json, &actual, &push).unwrap();
    assert!(
        bound
            .unchanged_gate_ids
            .contains("ci_hci_receipt_replacement_retry")
    );
    for (field, value) in [
        ("requestedProfile", json!(null)),
        ("automaticProfile", json!("")),
        ("selectedProfile", json!("strict")),
        ("pathDecisions", json!([])),
        ("schemaVersion", json!(1)),
    ] {
        let mut injected = actual.clone();
        injected[field] = value;
        assert!(
            hosted_hci_impact(&manifest_json, &injected, &push).is_none(),
            "{field}"
        );
    }
    let mut security_path = push.clone();
    security_path["observation"]["changes"] =
        json!([{"path":"tests/ci/repository_gate_manifest.json","kind":"modified"}]);
    assert!(
        hosted_hci_impact(&manifest_json, &actual, &security_path)
            .unwrap()
            .unchanged_gate_ids
            .is_empty()
    );
    witnessed["observation"]["state"] = json!("unknown");
    assert!(hosted_hci_impact(&manifest, &route, &witnessed).is_none());
}

#[test]
fn work_item_process_cleanup_follows_the_receipt_producer_and_reap_rule() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    for (path, mode) in [
        (
            "crates/cockpit-repository/src/verification_restart_rule.rs",
            SelectionMode::Incremental,
        ),
        (
            "crates/cockpit-verification/src/execution/native_process.rs",
            SelectionMode::Full,
        ),
        (
            "crates/cockpit-verification/src/execution/receipt.rs",
            SelectionMode::Full,
        ),
        (
            "crates/cockpit-verification/src/execution/scheduler.rs",
            SelectionMode::Full,
        ),
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, mode, "{path}");
        assert!(
            selected
                .gate_ids
                .iter()
                .any(|id| id == "ci_hci_work_item_process_cleanup"),
            "direct process cleanup consumer omitted: {path}",
        );
    }
}

#[test]
fn parallel_boundary_registration_partitions_candidate_coverage_without_loss() {
    let manifest: cockpit_verification::gate_plan::GateManifest = serde_json::from_str(
        include_str!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .unwrap();
    let partition = [
        "ci_hci_parallel_slot_identity",
        "ci_hci_parallel_slot_quarantine_release",
        "ci_hci_shared_parallel_slot_store",
    ];
    let mut tests = BTreeSet::new();
    for (id, count) in partition.into_iter().zip([8, 1, 3]) {
        let gate = manifest.gates.iter().find(|gate| gate.id == id).unwrap();
        let args = gate
            .command
            .splitn(2, |arg| arg == "--")
            .nth(1)
            .expect("parallel boundary gate must not run unfiltered");
        assert!(args.iter().any(|arg| arg == "--exact"), "{id}");
        assert_eq!(args.len(), count + 1, "{id}");
        for name in args.iter().filter(|arg| *arg != "--exact") {
            assert!(tests.insert(name), "{name} is registered twice");
        }
    }

    let required = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let selected = |paths: &[ChangedPath], final_candidate| {
        let selection =
            select_manifest_development_gates(&manifest, &required, paths, final_candidate);
        let selected = partition.map(|id| selection.gate_ids.iter().any(|gate| gate == id));
        (selection.mode, selected)
    };
    let cases = [
        (
            "crates/cockpit-repository/src/parallel_slot_rule.rs",
            [true; 3],
        ),
        (
            "crates/cockpit-repository/tests/parallel_boundary.rs",
            [true; 3],
        ),
        (
            "crates/cockpit-repository/tests/formal/parallel_slot_quarantine.rs",
            [false, true, false],
        ),
        (
            "crates/cockpit-repository/tests/formal/shared_parallel_slot_store.rs",
            [false, false, true],
        ),
        ("crates/cockpit-cli/src/main.rs", [false; 3]),
    ];
    for (path, expected) in cases {
        assert_eq!(
            selected(&[modified(path)], false),
            (SelectionMode::Incremental, expected),
            "{path}"
        );
    }
    assert_eq!(selected(&[], false), (SelectionMode::Full, [true; 3]));
    assert_eq!(
        selected(&[modified("unknown/icon.svg")], false),
        (SelectionMode::Full, [true; 3])
    );
    assert_eq!(selected(&[], true), (SelectionMode::Full, [true; 3]));
}

#[test]
fn development_selection_uses_actual_diff_but_release_selects_every_gate() {
    use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};
    use cockpit_verification::incremental_impact::DevelopmentImpactReceipt;

    let manifest = load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let path = "docs/reference/source-file-budget.md";
    let mut input = GatePlanInput {
        base_revision: "base".into(),
        head_revision: "head".into(),
        stage: "merge".into(),
        risk: "normal".into(),
        changed_paths: vec![path.into()],
        manifest_digest: "sha256:manifest".into(),
        ..GatePlanInput::default()
    };
    let dev = plan_gate_route(&manifest, &input).unwrap();
    let dev = DevelopmentImpactReceipt::derive(&manifest, &dev, vec![modified(path)], false, false)
        .unwrap();
    assert_eq!(dev.mode, SelectionMode::Incremental);
    assert!(
        !dev.selected_gate_ids
            .iter()
            .any(|gate| gate == "ci_hci_ordinary_archive_manifest_origin")
    );

    input.stage = "release".into();
    let release = plan_gate_route(&manifest, &input).unwrap();
    let release =
        DevelopmentImpactReceipt::derive(&manifest, &release, vec![modified(path)], false, false)
            .unwrap();
    assert_eq!(release.mode, SelectionMode::Full);
    assert_eq!(release.selected_gate_ids.len(), manifest.gates.len());
}

#[test]
fn tier_free_hosted_plan_uses_the_complete_registry_and_bound_diff() {
    use cockpit_verification::{
        gate_plan::{GatePlanInput, load_manifest, plan_gate_route},
        incremental_impact::hosted_hci_impact,
    };
    use serde_json::json;
    let manifest = json!({"schemaVersion":3, "gates":[
        {"id":"base", "category":"ci", "command":["git","--version"], "impactInputs":["src/other.rs"]},
        {"id":"docs", "category":"docs", "command":["git","status"], "dependsOn":["base"], "impactInputs":["docs/changed.md"]},
        {"id":"unrelated", "category":"ci", "command":["git","diff"], "impactInputs":["src/unrelated.rs"]}
    ]});
    let typed = load_manifest(&serde_json::to_vec(&manifest).unwrap()).unwrap();
    for (event, stage) in [("pull_request", "pull_request"), ("push", "merge")] {
        let route = serde_json::to_value(
            plan_gate_route(
                &typed,
                &GatePlanInput {
                    base_revision: "base".into(),
                    head_revision: "head".into(),
                    stage: stage.into(),
                    risk: "normal".into(),
                    manifest_digest: "sha256:manifest".into(),
                    changed_paths: vec!["docs/changed.md".into()],
                    ..GatePlanInput::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
        let mut verified = json!({
            "schemaVersion":1, "kind":"ci_tested_impact", "eventName":event,
            "sourceHeadRevision":"head", "testedRevision":"head", "testedTree":"tree",
            "testedManifestDigest":"sha256:manifest", "receiptDigest":"sha256:receipt",
            "observation":{"state":"confirmed","baseRevision":"base","changes":[{"path":"docs/changed.md","kind":"modified"}]}
        });
        let impact = hosted_hci_impact(&manifest, &route, &verified).unwrap();
        assert_eq!(impact.unchanged_gate_ids, ["unrelated".to_owned()].into());

        let mut missing_gate = route.clone();
        missing_gate["requiredGateIds"] = json!(["base", "docs"]);
        assert!(hosted_hci_impact(&manifest, &missing_gate, &verified).is_none());

        verified["observation"]["changes"] = json!([{"path":"docs/unmapped.md","kind":"modified"}]);
        assert!(
            hosted_hci_impact(&manifest, &route, &verified)
                .unwrap()
                .unchanged_gate_ids
                .is_empty()
        );
        verified["observation"]["state"] = json!("unknown");
        assert!(hosted_hci_impact(&manifest, &route, &verified).is_none());
    }
}

#[test]
fn exact_no_change_requires_full_revision_and_every_path() {
    use cockpit_verification::gate_plan::{GatePlanInput, load_manifest, plan_gate_route};
    use cockpit_verification::incremental_impact::DevelopmentImpactReceipt;
    let manifest = load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let equal = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let different = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab";
    let path = "docs/reference/source-file-budget.md";
    for (head, changed, final_candidate, stage, expected) in [
        (equal, false, false, "task", true),
        (different, false, false, "task", false),
        (equal, true, false, "task", false),
        (equal, false, true, "task", false),
        (equal, false, false, "release", false),
    ] {
        let input = GatePlanInput {
            base_revision: equal.into(),
            head_revision: head.into(),
            stage: stage.into(),
            risk: "normal".into(),
            changed_paths: if changed { vec![path.into()] } else { vec![] },
            manifest_digest: "sha256:manifest".into(),
            ..GatePlanInput::default()
        };
        let route = plan_gate_route(&manifest, &input).unwrap();
        let paths = if changed {
            vec![modified(path)]
        } else {
            vec![]
        };
        let result =
            DevelopmentImpactReceipt::derive(&manifest, &route, paths, final_candidate, true)
                .unwrap();
        assert_eq!(
            result.is_verified_no_change(),
            expected,
            "{head} {changed} {final_candidate} {stage}"
        );
        if expected {
            assert!(result.selected_gate_ids.is_empty());
        } else {
            assert!(!result.selected_gate_ids.is_empty());
        }
    }
}

#[test]
fn managed_object_effect_witness_is_selected_for_bound_rule_and_proof_inputs() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    for path in [
        "crates/cockpit-core/src/governance.rs",
        "crates/cockpit-core/src/governance/governance_assurance.rs",
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "crates/cockpit-core/src/governance/governance_rule_change.rs",
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "crates/cockpit-core/src/governance/object_execution.rs",
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
        "crates/cockpit-core/src/governance/project_rule_draft.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "crates/cockpit-core/tests/formal/object_execution.rs",
        "crates/cockpit-core/tests/formal_support/object_selector_model.rs",
        "crates/cockpit-core/tests/object_execution.rs",
        "crates/cockpit-mcp/src/hosted_object_tool.rs",
        "crates/cockpit-mcp/tests/object_effect_batch_acceptance.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule.rs",
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session.rs",
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/object_effect_lifecycle_rule.rs",
        "crates/cockpit-repository/src/managed_git_effect_audit.rs",
        "crates/cockpit-repository/src/managed_git_effect_audit/object_terminal.rs",
        "crates/cockpit-repository/tests/formal/managed_object_effect_lifecycle.rs",
        "crates/cockpit-repository/tests/managed_project_effect.rs",
        "crates/cockpit-repository/tests/support/object_effect_enrollment_fixture.rs",
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Incremental, "{path}");
        assert!(
            selected
                .gate_ids
                .iter()
                .any(|id| id == "ci_hci_object_execution_batch"),
            "{path}"
        );
    }
    for (target, path) in [
        (
            "ci_hci_object_execution_decision",
            "crates/cockpit-core/src/governance/governance_rule_change.rs",
        ),
        (
            "ci_hci_object_execution_lifecycle",
            "crates/cockpit-core/src/governance/governance_rule_change.rs",
        ),
        (
            "ci_hci_object_execution_lifecycle",
            "crates/cockpit-core/src/governance/object_execution/rule.rs",
        ),
        (
            "ci_hci_object_execution_lifecycle",
            "crates/cockpit-repository/src/governance/runtime/managed_project_effect/contract_scope_policy.rs",
        ),
        (
            "ci_hci_object_execution_lifecycle",
            "crates/cockpit-repository/tests/contract_scope_policy.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-core/src/governance/governance_rule_change.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-core/src/governance/object_execution.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-core/src/governance/object_execution/rule.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-repository/src/governance/runtime/managed_project_effect/contract_scope_policy.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-repository/src/lib.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-repository/tests/contract_scope_policy.rs",
        ),
        (
            "ci_hci_object_execution_mcp",
            "crates/cockpit-repository/tests/managed_project_effect.rs",
        ),
        (
            "ci_hci_object_execution_batch",
            "crates/cockpit-repository/src/governance/runtime/managed_project_effect/contract_scope_policy.rs",
        ),
        (
            "ci_hci_object_execution_batch",
            "crates/cockpit-repository/tests/contract_scope_policy.rs",
        ),
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Incremental, "{path}");
        assert!(
            selected.gate_ids.iter().any(|id| id == target),
            "{target}: {path}"
        );
    }
}

#[test]
fn ordinary_verification_witness_is_selected_for_bound_sources() {
    let manifest = cockpit_verification::gate_plan::load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let required = manifest
        .gates
        .iter()
        .map(|row| row.id.clone())
        .collect::<Vec<_>>();
    for (target, path) in [
        (
            "ci_hci_mcp_detected_verification_native",
            "crates/cockpit-evidence/src/lib.rs",
        ),
        (
            "ci_hci_mcp_detected_verification_native",
            "crates/cockpit-repository/src/verification_use_case.rs",
        ),
        (
            "ci_hci_mcp_detected_verification_native",
            "crates/cockpit-verification/tests/execution.rs",
        ),
        (
            "ci_hci_mcp_explicit_verification_admission",
            "crates/cockpit-verification/tests/execution.rs",
        ),
        (
            "ci_hci_cli_mcp_verification_and_cleanup_parity",
            "crates/cockpit-repository/src/repository_facade/verification_route.rs",
        ),
    ] {
        let selected =
            select_manifest_development_gates(&manifest, &required, &[modified(path)], false);
        assert_eq!(selected.mode, SelectionMode::Incremental, "{path}");
        assert!(
            selected.gate_ids.iter().any(|id| id == target),
            "{target}: {path}"
        );
    }
}
