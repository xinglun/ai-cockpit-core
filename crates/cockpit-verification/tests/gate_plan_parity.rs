use cockpit_verification::gate_plan::{
    GateManifest, GatePlanError, GatePlanInput, failure_metadata, list_gate_profile, load_manifest,
    plan_gate_route,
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
fn repository_path_classification_preserves_risk_and_release_stage_floors() {
    let manifest = repository_manifest();
    assert_eq!(manifest.schema_version, 2);
    assert_eq!(manifest.profile_order, ["light", "standard", "strict"]);
    let cases: &[(&[&str], &str, &str, &str)] = &[
        (
            &["docs/release/distribution.md"],
            "normal",
            "pull_request",
            "light",
        ),
        (
            &["crates/cockpit-cli/src/main.rs"],
            "normal",
            "pull_request",
            "standard",
        ),
        (
            &[".github/workflows/release.yml"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["tests/release/fixtures/manifest-valid.json"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md", "Cargo.lock"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["unclassified/new-surface.xyz"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md"],
            "high",
            "pull_request",
            "strict",
        ),
        (
            &["docs/release/distribution.md"],
            "normal",
            "release",
            "strict",
        ),
        (
            &[
                "docs/work-items/WI-865.md",
                ".ai/project/profile-policy.json",
            ],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &["docs/work-items/WI-865.md", ".ai/evidence/reuse/index.json"],
            "normal",
            "pull_request",
            "strict",
        ),
        (
            &[".ai/work-items/active/WI-865.contract.json"],
            "normal",
            "pull_request",
            "strict",
        ),
    ];
    for &(paths, risk, stage, expected) in cases {
        let input = GatePlanInput {
            changed_paths: paths.iter().copied().map(str::to_owned).collect(),
            risk: risk.into(),
            stage: stage.into(),
            ..GatePlanInput::default()
        };
        let plan = plan_gate_route(&manifest, &input).expect("classify repository paths");
        assert_eq!(
            plan.selected_profile, expected,
            "{paths:?}, {risk}, {stage}"
        );
    }
}

#[test]
fn repository_gate_ids_are_sorted_unique_and_acyclic() {
    let mut out_of_order = repository_manifest();
    out_of_order.gates.swap(0, 1);

    let mut duplicate = repository_manifest();
    let mut duplicate_gate = duplicate.gates[0].clone();
    duplicate_gate.command = vec!["true".into()];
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
fn strict_repository_route_cannot_drop_gates_or_be_downgraded() {
    let manifest = repository_manifest();
    let mut input = GatePlanInput {
        changed_paths: vec!["Cargo.lock".into()],
        risk: "normal".into(),
        stage: "pull_request".into(),
        ..GatePlanInput::default()
    };
    let automatic = plan_gate_route(&manifest, &input).expect("strict route");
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
            .expect("strict gate must appear in execution order")
    };
    assert!(position("release_action_runtime") < position("performance_p0_regression"));
    assert!(position("performance_p0_regression") < position("workspace_clippy"));
    for profile in ["light", "standard", "strict"] {
        let (_, ids, _) = list_gate_profile(&manifest, profile).expect("profile");
        assert!(
            ids.iter()
                .any(|gate| gate == "docs_pending_parity_registry_regression")
        );
    }

    input.requested_profile = Some("light".into());
    assert!(matches!(
        plan_gate_route(&manifest, &input),
        Err(GatePlanError::Profile(detail)) if detail.contains("lower") || detail.contains("downgrade")
    ));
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
        assert_eq!(route.selected_profile, "strict");
        assert_eq!(route.required_gate_ids, all_ids);
        assert_eq!(route.execution_order.len(), all_ids.len());

        input.requested_profile = Some("light".into());
        assert!(matches!(
            plan_gate_route(&manifest, &input),
            Err(GatePlanError::Profile(_))
        ));
    }
}
