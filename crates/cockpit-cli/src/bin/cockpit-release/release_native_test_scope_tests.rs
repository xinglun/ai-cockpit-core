use super::*;
use crate::release_native_test_observation::tests::Fixture;
use cockpit_verification::gate_plan::{
    GatePlanInput, NativeEvidencePlatform, NativeEvidenceRequirement,
    REGISTERED_REPOSITORY_GATE_MANIFEST, plan_gate_route,
};

fn make_plan(source: &str, base: &str, stage: &str) -> GatePlan {
    make_plan_from(REGISTERED_REPOSITORY_GATE_MANIFEST, source, base, stage)
}

fn make_plan_from(manifest_bytes: &[u8], source: &str, base: &str, stage: &str) -> GatePlan {
    let manifest = load_manifest(manifest_bytes).unwrap();
    plan_gate_route(
        &manifest,
        &GatePlanInput {
            base_revision: base.into(),
            head_revision: source.into(),
            stage: stage.into(),
            risk: "high".into(),
            manifest_digest: Digest::sha256_bytes(manifest_bytes).to_string(),
            ..GatePlanInput::default()
        },
    )
    .unwrap()
}

#[test]
fn actual_committed_manifest_and_full_release_route_bind_local_native_selection() {
    let fixture = Fixture::with_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST);
    let before = fixture.observe_committed().unwrap();
    let identity = before.identity();
    let plan = make_plan(
        identity.source_revision(),
        identity.common_base(),
        "release",
    );
    let scope = scope_from_local_git(&before, &plan).unwrap();
    assert_eq!(scope.full_release_gate_order, plan.execution_order);
    assert_eq!(scope.target, identity.lane().target());
    assert!(!scope.native_rows.is_empty());
    let after = fixture.observe_committed().unwrap();
    identity.require_unchanged(after.identity()).unwrap();
    assert_eq!(
        scope.digest().unwrap(),
        scope_from_local_git(&after, &plan)
            .unwrap()
            .digest()
            .unwrap()
    );

    let foreign = make_plan(
        identity.controller_revision(),
        identity.common_base(),
        "release",
    );
    let ordinary = make_plan(
        identity.source_revision(),
        identity.common_base(),
        "pull_request",
    );
    assert!(scope_from_local_git(&before, &foreign).is_err());
    assert!(scope_from_local_git(&before, &ordinary).is_err());
    let mut partial = plan.clone();
    partial.execution_order.pop();
    assert!(scope_from_local_git(&before, &partial).is_err());
}

#[test]
fn exact_native_roles_project_from_existing_manifest_without_false_cross_arch_credit() {
    let fixture = Fixture::with_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST);
    let observed = fixture.observe().unwrap();
    let plan = make_plan(
        observed.source_revision(),
        observed.common_base(),
        "release",
    );
    let expected = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let mut identity_digests = std::collections::BTreeSet::new();
    for lane in NativeReleaseTestLane::registered() {
        let bound = BoundCheckout {
            lane,
            controller: observed.controller_revision(),
            workflow_blob: observed.workflow_blob(),
            producer: RunnerAttempt::from(observed.run_attempt()),
            source: observed.source_revision(),
            tree: observed.source_tree(),
            base: observed.common_base(),
        };
        let scope =
            select_native_test_scope(bound, REGISTERED_REPOSITORY_GATE_MANIFEST, &plan).unwrap();
        assert!(identity_digests.insert(scope.digest().unwrap().to_string()));
        let observed_gate_count = scope
            .native_rows
            .iter()
            .filter(|row| matches!(row, RequiredNativeRow::FullReleaseGate { .. }))
            .count();
        let expected_gate_count = expected
            .gates
            .iter()
            .filter(|gate| {
                gate.native_evidence
                    .iter()
                    .any(|need| need.platform.as_os() == lane.os())
            })
            .count();
        assert_eq!(observed_gate_count, expected_gate_count);
        let expected_regression_count = expected
            .pre_push_regressions
            .iter()
            .filter(|row| {
                row.required_native_label()
                    .is_some_and(|label| label == lane.os() || label == lane.target())
            })
            .count();
        assert_eq!(
            scope.supplemental_prepush_rows.len(),
            expected_regression_count
        );
        let has_linux_x64_fixture = scope.supplemental_prepush_rows.iter().any(|row| matches!(row, RequiredNativeRow::RegisteredNativeRegression { registry_id, .. } if registry_id == "cli_selected_linux_release_smoke_pre_push"));
        assert_eq!(
            has_linux_x64_fixture,
            lane.target() == "x86_64-unknown-linux-gnu"
        );
    }
}

#[test]
fn added_changed_and_deleted_candidate_gate_transfers_only_its_registered_native_ownership() {
    const NEW: &str = "zz_synthetic_native_scope_owner";
    let mut manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let mut fixture = Fixture::with_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST);
    let original = fixture.observe_committed().unwrap();
    let linux = NativeReleaseTestLane::parse("x86_64-unknown-linux-gnu").unwrap();
    let mac = NativeReleaseTestLane::parse("aarch64-apple-darwin").unwrap();
    let native_requirement = |platform| NativeEvidenceRequirement {
        platform,
        reason: "synthetic registration case".into(),
    };
    let mut gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "ci_hci_ordinary_archive_manifest_origin")
        .unwrap()
        .clone();
    gate.id = NEW.into();
    gate.command = [
        "cargo",
        "test",
        "--locked",
        "-p",
        "cockpit-release",
        "--test",
        "sbom",
        "--",
        "--exact",
        "synthetic_manifest_selection_only",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    gate.native_evidence = vec![native_requirement(NativeEvidencePlatform::Linux)];
    manifest.gates.push(gate);
    manifest.gates.sort_by(|a, b| a.id.cmp(&b.id));
    let added_bytes = serde_json::to_vec(&manifest).unwrap();
    fixture.commit_manifest_change(&added_bytes);
    let added_observed = fixture.observe_committed().unwrap();
    assert_ne!(
        added_observed.identity().source_revision(),
        original.identity().source_revision()
    );
    let added_plan = make_plan_from(
        added_observed.manifest_bytes(),
        added_observed.identity().source_revision(),
        added_observed.identity().common_base(),
        "release",
    );
    let added = fixture_scope(&added_observed, linux, &added_plan).unwrap();
    assert!(added.full_release_gate_order.iter().any(|id| id == NEW));
    assert!(
        added
            .native_rows
            .iter()
            .any(|row| row.key() == NativeRowKey::FullReleaseGate(NEW))
    );

    let changed_row = manifest
        .gates
        .iter_mut()
        .find(|gate| gate.id == NEW)
        .unwrap();
    changed_row.native_evidence = vec![native_requirement(NativeEvidencePlatform::Macos)];
    *changed_row.command.last_mut().unwrap() = "synthetic_changed_native_selector".into();
    let changed_bytes = serde_json::to_vec(&manifest).unwrap();
    fixture.commit_manifest_change(&changed_bytes);
    let changed_observed = fixture.observe_committed().unwrap();
    assert_ne!(
        changed_observed.identity().source_revision(),
        added_observed.identity().source_revision()
    );
    let changed_plan = make_plan_from(
        changed_observed.manifest_bytes(),
        changed_observed.identity().source_revision(),
        changed_observed.identity().common_base(),
        "release",
    );
    assert!(fixture_scope(&changed_observed, linux, &added_plan).is_err());
    let changed_linux = fixture_scope(&changed_observed, linux, &changed_plan).unwrap();
    let changed_mac = fixture_scope(&changed_observed, mac, &changed_plan).unwrap();
    assert!(
        !changed_linux
            .native_rows
            .iter()
            .any(|row| row.key() == NativeRowKey::FullReleaseGate(NEW))
    );
    assert!(changed_mac.native_rows.iter().any(|row| matches!(row, RequiredNativeRow::FullReleaseGate { gate_id, registered_argv } if gate_id == NEW && registered_argv.last().is_some_and(|arg| arg == "synthetic_changed_native_selector"))));

    manifest.gates.retain(|gate| gate.id != NEW);
    let deleted_bytes = serde_json::to_vec(&manifest).unwrap();
    fixture.commit_manifest_change(&deleted_bytes);
    let deleted_observed = fixture.observe_committed().unwrap();
    assert_ne!(
        deleted_observed.identity().source_revision(),
        changed_observed.identity().source_revision()
    );
    let deleted_plan = make_plan_from(
        deleted_observed.manifest_bytes(),
        deleted_observed.identity().source_revision(),
        deleted_observed.identity().common_base(),
        "release",
    );
    let deleted = fixture_scope(&deleted_observed, mac, &deleted_plan).unwrap();
    assert!(!deleted.full_release_gate_order.iter().any(|id| id == NEW));
    let rows = deleted
        .native_rows
        .iter()
        .map(RequiredNativeRow::key)
        .collect::<Vec<_>>();
    let mut duplicate_rows = rows.clone();
    duplicate_rows.push(rows[0]);
    let mut deleted_gate_rows = rows.clone();
    deleted_gate_rows.push(NativeRowKey::FullReleaseGate(NEW));
    let digest = deleted.digest().unwrap();
    let attempt = deleted.producer;
    let check = |host_attempt, evidence| {
        require_exact_terminal_rows(
            &deleted,
            NativeTerminalRows {
                scope_digest: &digest,
                host_attempt,
                passed_with_registered_predicate: evidence,
            },
        )
    };
    assert!(check(attempt, &rows).is_ok());
    assert!(
        check(
            RunnerAttempt {
                attempt: 2,
                ..attempt
            },
            &rows
        )
        .is_err()
    );
    assert!(check(attempt, &rows[1..]).is_err());
    assert!(check(attempt, &duplicate_rows).is_err());
    assert!(check(attempt, &deleted_gate_rows).is_err());
}

fn fixture_scope<'a>(
    source: &'a CommittedNativeObservation,
    lane: NativeReleaseTestLane,
    plan: &'a GatePlan,
) -> Result<NativeTestScope<'a>> {
    let observed = source.identity();
    select_native_test_scope(
        BoundCheckout {
            lane,
            controller: observed.controller_revision(),
            workflow_blob: observed.workflow_blob(),
            producer: RunnerAttempt::from(observed.run_attempt()),
            source: observed.source_revision(),
            tree: observed.source_tree(),
            base: observed.common_base(),
        },
        source.manifest_bytes(),
        plan,
    )
}
