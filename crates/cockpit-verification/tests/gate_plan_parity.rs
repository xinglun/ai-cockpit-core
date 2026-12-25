use cockpit_verification::gate_plan::{
    GateManifest, GatePlanError, GatePlanInput, failure_metadata, load_manifest, plan_gate_route,
};

#[test]
fn manifest_rejects_an_explicitly_empty_covers_list_like_python() {
    let manifest = br#"{
      "gates": [{
        "category": "ci",
        "command": ["true"],
        "covers": [],
        "id": "ci_light",
        "minimumProfile": "light"
      }],
      "pathProfiles": {
        "light": ["docs/**"],
        "standard": ["src/**"],
        "strict": [".github/**"]
      },
      "profileOrder": ["light", "standard", "strict"],
      "releaseOwnedPatterns": ["release/**"],
      "schemaVersion": 2,
      "stageFloors": {
        "task": "light",
        "pre_ci": "light",
        "pull_request": "light",
        "merge": "strict",
        "release": "strict"
      },
      "unknownProfile": "strict"
    }"#;

    let error = load_manifest(manifest).expect_err("covers: [] must fail closed");
    assert!(matches!(error, GatePlanError::Manifest(detail) if detail.contains("covers")));
}

#[test]
fn failure_metadata_keeps_the_python_route_codes_and_remediations() {
    let cases = [
        (
            "lifecycle_transition_stale: stale",
            "lifecycle_transition_stale",
            "use the Runtime recovery path, refresh evidence, and push only the repaired state",
        ),
        (
            "lifecycle_transition_invalid: invalid",
            "lifecycle_transition_invalid",
            "restore the declared lifecycle order and checkpoint/preflight bindings before pushing",
        ),
        (
            "required_evidence_missing",
            "required_evidence_missing",
            "collect the Contract-required evidence and rerun the declared verification",
        ),
        (
            "route receipt does not match current repository facts",
            "quality_route_failed",
            "inspect the bound route receipt and rerun the declared repository gate locally",
        ),
    ];

    for (detail, code, remediation) in cases {
        let failure = failure_metadata(detail);
        assert_eq!(failure.state, "failed");
        assert_eq!(failure.failure_code, code);
        assert_eq!(failure.remediation, remediation);
    }
}

fn repository_manifest() -> GateManifest {
    load_manifest(include_bytes!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .expect("repository gate manifest")
}

#[test]
fn repository_route_binds_impact_inputs_without_a_tier() {
    let manifest = repository_manifest();
    assert_eq!(manifest.schema_version, 3);
    assert!(manifest.profile_order.is_empty());
    let candidates = [
        ("docs/release/distribution.md", "normal", "pull_request"),
        ("crates/cockpit-cli/src/main.rs", "normal", "pull_request"),
        (".github/workflows/release.yml", "high", "pull_request"),
        ("unclassified/new-surface.xyz", "normal", "pull_request"),
        ("docs/release/distribution.md", "normal", "release"),
    ];
    for (path, risk, stage) in candidates {
        let input = GatePlanInput {
            changed_paths: vec![path.into()],
            risk: risk.into(),
            stage: stage.into(),
            ..GatePlanInput::default()
        };
        let plan = plan_gate_route(&manifest, &input).expect("bind impact inputs");
        assert_eq!(plan.changed_paths, [path]);
        assert_eq!(plan.risk, risk);
        assert_eq!(plan.stage, stage);
        assert!(plan.automatic_profile.is_empty());
        assert!(plan.selected_profile.is_empty());
        assert!(plan.path_decisions.is_empty());
    }
}

#[test]
fn repository_gate_ids_are_sorted_unique_and_acyclic() {
    let mut out_of_order = repository_manifest();
    out_of_order.gates.swap(0, 1);

    let mut duplicate = repository_manifest();
    let duplicate_gate = duplicate.gates[0].clone();
    duplicate.gates.insert(1, duplicate_gate);

    for fixture in [out_of_order, duplicate] {
        let bytes = serde_json::to_vec(&fixture).expect("serialize invalid manifest");
        assert!(matches!(
            load_manifest(&bytes),
            Err(GatePlanError::Manifest(detail)) if detail == "gate IDs must be sorted and unique"
        ));
    }

    let mut cyclic = repository_manifest();
    cyclic.gates[0].depends_on = vec![cyclic.gates[1].id.clone()];
    cyclic.gates[1].depends_on = vec![cyclic.gates[0].id.clone()];
    let bytes = serde_json::to_vec(&cyclic).expect("serialize cyclic manifest");
    assert!(matches!(
        load_manifest(&bytes),
        Err(GatePlanError::Manifest(detail)) if detail.contains("acyclic")
    ));
}

#[test]
fn current_repository_route_binds_inventory_and_rejects_retired_tiers() {
    let manifest = repository_manifest();
    let mut input = GatePlanInput {
        changed_paths: vec!["Cargo.lock".into()],
        risk: "normal".into(),
        stage: "pull_request".into(),
        ..GatePlanInput::default()
    };
    let automatic = plan_gate_route(&manifest, &input).expect("current route");
    let expected_ids = manifest
        .gates
        .iter()
        .map(|gate| gate.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(automatic.required_gate_ids, expected_ids);
    for id in ["workspace_package_tests", "release_adopter"] {
        assert!(automatic.required_gate_ids.iter().any(|gate| gate == id));
    }
    let position = |id| {
        automatic
            .execution_order
            .iter()
            .position(|gate| gate == id)
            .expect("registered gate must appear in execution order")
    };
    assert!(position("release_action_runtime") < position("performance_p0_regression"));
    assert!(position("performance_p0_regression") < position("workspace_clippy"));
    assert!(
        automatic
            .required_gate_ids
            .iter()
            .any(|id| id == "docs_pending_parity_registry_regression")
    );
    for retired_tier in ["light", "standard", "strict"] {
        input.requested_profile = Some(retired_tier.into());
        assert!(matches!(
            plan_gate_route(&manifest, &input),
            Err(GatePlanError::Profile(detail)) if detail.contains("no longer supported")
        ));
    }
}

#[test]
fn release_keeps_every_registered_gate_for_empty_and_docs_only_changes() {
    let manifest = repository_manifest();
    let all_ids = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    for changed_paths in [vec![], vec!["docs/release/distribution.md".to_owned()]] {
        let mut input = GatePlanInput {
            stage: "release".into(),
            risk: "normal".into(),
            changed_paths,
            ..GatePlanInput::default()
        };
        let route = plan_gate_route(&manifest, &input).expect("release route");
        assert!(route.selected_profile.is_empty());
        assert!(
            route
                .reasons
                .iter()
                .any(|reason| reason.contains("fresh full verification"))
        );
        assert_eq!(route.required_gate_ids, all_ids);
        assert_eq!(route.execution_order.len(), all_ids.len());

        input.requested_profile = Some("light".into());
        assert!(matches!(
            plan_gate_route(&manifest, &input),
            Err(GatePlanError::Profile(_))
        ));
    }
}

#[test]
fn current_prepush_registry_executes_exact_binary_and_integration_targets() {
    let manifest = repository_manifest();
    let lookup = |id| {
        manifest
            .pre_push_regressions
            .iter()
            .find(|entry| entry.id == id)
            .expect("registered pre-push regression")
    };
    let impact = lookup("workspace_impact_manifest_pre_push");
    assert_eq!(
        impact.arguments(),
        [
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "incremental_impact",
            "--",
            "--exact",
            "managed_object_effect_witness_is_selected_for_bound_rule_and_proof_inputs",
            "ordinary_verification_witness_is_selected_for_bound_sources",
            "production_manifest_conservatively_omits_only_independent_gates",
            "production_readme_only_does_not_schedule_unrelated_workspace_checks"
        ]
    );
    assert!(
        impact
            .impact_inputs
            .iter()
            .any(|path| path == "tests/ci/repository_gate_manifest.json")
    );
    let attachment = lookup("linked_attachment_storage");
    assert_eq!(
        attachment.arguments(),
        [
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "work_item_scaffold",
            "--",
            "--exact",
            "fresh_linked_attach_inherits_the_primary_and_starts_without_base_reselection",
        ]
    );
    assert!(!manifest.gates.iter().any(|gate| {
        gate.command
            .iter()
            .any(|arg| arg == &attachment.exact_tests[0])
    }));
    let binary = lookup("cli_profile_retirement").arguments();
    assert_eq!(
        &binary[..8],
        [
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "--exact"
        ]
    );
    assert_eq!(binary.len(), 11);
    let named = lookup("ci_native_task_parity").arguments();
    assert_eq!(
        &named[..8],
        [
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "contract_amendment_processes",
            "--",
            "--exact"
        ]
    );
    let hosted = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "ci_hci_mcp_single_grant_termination")
        .unwrap();
    assert!(hosted.command.iter().any(|arg| arg == &named[8]));
    assert_eq!(
        lookup("ci_gate_plan_parity").arguments(),
        [
            "test",
            "--locked",
            "-p",
            "cockpit-verification",
            "--test",
            "gate_plan_parity"
        ]
    );
}
