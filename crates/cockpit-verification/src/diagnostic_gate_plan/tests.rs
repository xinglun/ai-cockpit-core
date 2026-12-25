use super::*;
use crate::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
use crate::incremental_impact::ChangeKind;

fn envelope() -> DiagnosticSource<'static> {
    DiagnosticSource {
        source_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        base_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        workflow_sha: "cccccccccccccccccccccccccccccccccccccccc",
        requested_target: "aarch64-unknown-linux-gnu",
        observed_target: "aarch64-unknown-linux-gnu",
    }
}

#[test]
fn release_keeps_all_registered_ids_and_the_same_order_on_five_hosts() {
    let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let (ids, order) = full_gate_inventory(&manifest).unwrap();
    assert!(
        manifest
            .gates
            .iter()
            .any(|gate| !gate.native_evidence.is_empty())
    );
    for target in [
        "aarch64-apple-darwin",
        "aarch64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "x86_64-pc-windows-msvc",
        "x86_64-unknown-linux-gnu",
    ] {
        let source = DiagnosticSource {
            requested_target: target,
            observed_target: target,
            ..envelope()
        };
        let plan = compile(
            REGISTERED_REPOSITORY_GATE_MANIFEST,
            source,
            DiagnosticScope::ReleaseTests,
        )
        .unwrap();
        assert_eq!(plan.gate_ids(), ids);
        assert_eq!(plan.execution_order(), order);
        assert_eq!(plan.selection(), SelectionMode::Full);
    }
}

#[test]
fn unknown_impact_is_full_and_known_impact_keeps_dependency_closure() {
    let mut manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let bytes = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let fallback = compile(
        bytes,
        envelope(),
        DiagnosticScope::Ordinary {
            verified_changes: None,
        },
    )
    .unwrap();
    assert_eq!(
        fallback.gate_ids(),
        full_gate_inventory(&manifest).unwrap().0
    );
    assert_eq!(fallback.selection(), SelectionMode::Full);

    let selected_id = "ci_core_release_file_size_green";
    let path = "src/diagnostic_fixture.txt";
    for gate in &mut manifest.gates {
        gate.impact_inputs = Some(vec![
            if gate.id == selected_id {
                path
            } else {
                "src/different.txt"
            }
            .into(),
        ]);
        gate.impact_always = false;
    }
    let changes = [ChangedPath {
        path: path.into(),
        kind: ChangeKind::Modified,
    }];
    let known = compile(
        &serde_json::to_vec(&manifest).unwrap(),
        envelope(),
        DiagnosticScope::Ordinary {
            verified_changes: Some(&changes),
        },
    )
    .unwrap();
    assert_eq!(known.selection(), SelectionMode::Incremental);
    assert_eq!(
        known.execution_order(),
        ["ci_repository_prechecks", selected_id]
    );
}

#[test]
fn release_rejects_duplicate_missing_unknown_and_reordered_entries() {
    let bytes = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let mut manifest = load_manifest(bytes).unwrap();
    manifest.gates.push(manifest.gates[0].clone());
    assert!(
        compile(
            &serde_json::to_vec(&manifest).unwrap(),
            envelope(),
            DiagnosticScope::ReleaseTests
        )
        .is_err()
    );
    let plan = compile(bytes, envelope(), DiagnosticScope::ReleaseTests).unwrap();
    for change in 0..4 {
        let mut invalid = plan.execution_order().to_vec();
        match change {
            0 => {
                invalid.pop();
            }
            1 => invalid[0] = invalid[1].clone(),
            2 => invalid[0] = "unknown_gate".into(),
            3 => invalid.swap(0, 1),
            _ => unreachable!(),
        }
        assert!(plan.verify_roster(plan.gate_ids(), &invalid).is_err());
    }
}

#[test]
fn source_envelope_refuses_non_native_unknown_and_unpinned_requests() {
    let bytes = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let plan = |source| compile(bytes, source, DiagnosticScope::ReleaseTests);
    let other = "x86_64-unknown-linux-gnu";
    assert!(matches!(
        plan(DiagnosticSource {
            requested_target: other,
            ..envelope()
        }),
        Err(DiagnosticPlanError::TargetMismatch)
    ));
    assert!(matches!(
        plan(DiagnosticSource {
            requested_target: "wasm32-wasip1",
            observed_target: "wasm32-wasip1",
            ..envelope()
        }),
        Err(DiagnosticPlanError::UnsupportedTarget)
    ));
    assert!(matches!(
        plan(DiagnosticSource {
            source_sha: "main",
            ..envelope()
        }),
        Err(DiagnosticPlanError::InvalidRevision)
    ));
}
