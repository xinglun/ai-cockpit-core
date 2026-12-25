use super::*;
use cockpit_verification::{
    gate_plan::{GatePlanInput, load_manifest, plan_gate_route},
    incremental_impact::{ChangeKind, ChangedPath},
};

#[test]
fn current_preflight_failure_does_not_publish_a_retired_tier() {
    let manifest = load_manifest(
        br#"{"schemaVersion":3,"gates":[{"id":"preflight","category":"ci","command":["git","--version"],"impactInputs":["docs/**"]}]}"#,
    )
    .unwrap();
    let route = plan_gate_route(
        &manifest,
        &GatePlanInput {
            stage: "pre_ci".into(),
            risk: "normal".into(),
            changed_paths: vec!["docs/readme.md".into()],
            ..GatePlanInput::default()
        },
    )
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let report_path = directory.path().join("report.json");
    write_preflight_report(
        directory.path(),
        &report_path,
        &anyhow::anyhow!("missing development impact").context(MissingLocalImpact(route.clone())),
        Duration::from_secs(1),
    )
    .unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert_eq!(report["route"]["receiptDigest"], route.receipt_digest);
    assert_eq!(report["route"]["requiredGateIds"], json!(["preflight"]));
    assert!(
        report["route"].get("selectedProfile").is_none(),
        "retired tier appeared in {report}"
    );
}

#[test]
fn dispatch_accepts_gates_selected_from_the_complete_registered_impact_map() {
    let manifest = load_manifest(&serde_json::to_vec(&json!({
        "schemaVersion": 2,
        "gates": [
            {"id": "base_gate", "minimumProfile": "light", "command": ["git","--version"], "category": "ci", "impactInputs": ["docs/**"]},
            {"id": "docs_gate", "minimumProfile": "strict", "command": ["git","status","--short"], "category": "docs", "impactInputs": ["docs/**"], "dependsOn": ["base_gate"]}
        ],
        "pathProfiles": {"light": ["docs/**"], "standard": ["src/**"], "strict": [".github/**"]},
        "releaseOwnedPatterns": ["release/**"],
        "profileOrder": ["light","standard","strict"],
        "stageFloors": {"task":"light","pre_ci":"light","pull_request":"light","merge":"light","release":"strict"},
        "unknownProfile":"strict"
    })).unwrap()).unwrap();
    let path = "docs/readme.md".to_owned();
    let route = plan_gate_route(
        &manifest,
        &GatePlanInput {
            stage: "pre_ci".into(),
            risk: "normal".into(),
            changed_paths: vec![path.clone()],
            ..GatePlanInput::default()
        },
    )
    .unwrap();
    assert_eq!(route.required_gate_ids, ["base_gate"]);
    assert_eq!(base_route_binding(&route)["selectedProfile"], "light");
    let impact = DevelopmentImpactReceipt::derive(
        &manifest,
        &route,
        vec![ChangedPath {
            path,
            kind: ChangeKind::Modified,
        }],
        false,
        false,
    )
    .unwrap();
    assert_eq!(impact.selected_gate_ids, ["base_gate", "docs_gate"]);
    validate_selection(&route, &impact, &manifest).unwrap();
    let mut reordered = impact.clone();
    reordered.execution_order.reverse();
    assert!(
        validate_selection(&route, &reordered, &manifest)
            .unwrap_err()
            .to_string()
            .contains("violates selected gate dependencies")
    );
    let mut missing_dependency = impact.clone();
    missing_dependency.selected_gate_ids.remove(0);
    missing_dependency.execution_order.remove(0);
    assert!(validate_selection(&route, &missing_dependency, &manifest).is_err());
}
