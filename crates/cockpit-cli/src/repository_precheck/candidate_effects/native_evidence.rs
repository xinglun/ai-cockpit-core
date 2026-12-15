use crate::local_repository_gates::impact_handoff_rule::{
    must_report_native_evidence_gap, selected_preflight_gate_is_pending,
};
use cockpit_verification::{
    gate_plan::{GateManifest, NativeEvidenceRequirement},
    incremental_impact::{ChangedPath, SelectionMode, select_manifest_development_gates},
};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Gap<'a> {
    gate_id: &'a str,
    platform: cockpit_verification::gate_plan::NativeEvidencePlatform,
    reason: &'a str,
    state: &'static str,
}

pub(super) struct Discovery<'a> {
    pub(super) required: Vec<Gap<'a>>,
    selected: Vec<&'a str>,
    mode: SelectionMode,
    reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BoundDiscovery<'a, 'source> {
    base_revision: &'source str,
    head_revision: &'source str,
    impact_mode: SelectionMode,
    impact_reason: &'a str,
    required_native_evidence: &'a [Gap<'a>],
    pending_gate_ids: Vec<&'a str>,
    locally_verified_gate_ids: Vec<&'a str>,
}

impl<'a> Discovery<'a> {
    pub(super) fn is_full(&self) -> bool {
        self.mode == SelectionMode::Full
    }

    pub(super) fn bind<'source>(
        &'a self,
        base: &'source str,
        head: &'source str,
    ) -> BoundDiscovery<'a, 'source> {
        self.bind_local(base, head, &[])
    }

    pub(super) fn bind_local<'source>(
        &'a self,
        base: &'source str,
        head: &'source str,
        locally_verified: &[&str],
    ) -> BoundDiscovery<'a, 'source> {
        let requires_native = self
            .required
            .iter()
            .map(|gap| gap.gate_id)
            .collect::<std::collections::BTreeSet<_>>();
        let pending_gate_ids = self
            .selected
            .iter()
            .copied()
            .filter(|id| {
                selected_preflight_gate_is_pending!(
                    true,
                    locally_verified.contains(id),
                    requires_native.contains(id)
                )
            })
            .collect();
        let locally_verified_gate_ids = self
            .selected
            .iter()
            .copied()
            .filter(|id| locally_verified.contains(id))
            .collect();
        BoundDiscovery {
            base_revision: base,
            head_revision: head,
            impact_mode: self.mode,
            impact_reason: &self.reason,
            required_native_evidence: &self.required,
            pending_gate_ids,
            locally_verified_gate_ids,
        }
    }
}

pub(super) fn discover<'a>(
    manifest: &'a GateManifest,
    changes: &[ChangedPath],
    same_revision: bool,
) -> Discovery<'a> {
    if changes.is_empty() && same_revision {
        return Discovery {
            required: Vec::new(),
            selected: Vec::new(),
            mode: SelectionMode::Incremental,
            reason: "exact candidate has no changed paths".into(),
        };
    }
    let ids = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let plan = select_manifest_development_gates(manifest, &ids, changes, false);
    let selected = manifest
        .gates
        .iter()
        .filter(|gate| plan.gate_ids.contains(&gate.id))
        .collect::<Vec<_>>();
    let required = selected
        .iter()
        .filter(|gate| {
            changes.is_empty()
                || changes.iter().any(|change| {
                    !super::behavior_evidence::confirmed_documentation(&change.path)
                        || gate.matches_impact_input(&change.path)
                })
        })
        .filter(|gate| {
            must_report_native_evidence_gap!(true, !gate.native_evidence.is_empty(), false)
        })
        .flat_map(|gate| {
            gate.native_evidence
                .iter()
                .map(|NativeEvidenceRequirement { platform, reason }| Gap {
                    gate_id: &gate.id,
                    platform: *platform,
                    reason,
                    state: "not_attested_by_local_preflight",
                })
        })
        .collect();
    Discovery {
        required,
        selected: selected.iter().map(|gate| gate.id.as_str()).collect(),
        mode: plan.mode,
        reason: plan.reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::{
        gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest},
        incremental_impact::ChangeKind,
    };

    #[test]
    fn shared_rust_build_requires_missing_native_compile_evidence_without_new_gate_ids() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let changed = ChangedPath {
            path: "crates/cockpit-cli/src/workspace_package_runner/owned_failure.rs".into(),
            kind: ChangeKind::Modified,
        };
        let report = discover(&manifest, &[changed], false);
        let evidence = serde_json::to_value(report.bind_local(
            "base",
            "exact-candidate",
            &["workspace_clippy"],
        ))
        .unwrap();
        let platforms = evidence["requiredNativeEvidence"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["gateId"] == "workspace_clippy")
            .map(|row| {
                assert_eq!(row["state"], "not_attested_by_local_preflight");
                row["platform"].as_str().unwrap()
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            platforms,
            ["linux", "macos", "windows"].into_iter().collect()
        );
        assert_eq!(evidence["headRevision"], "exact-candidate");
        assert!(
            evidence["pendingGateIds"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("workspace_clippy"))
        );
    }

    #[test]
    fn affected_plan_cannot_hide_checks_without_native_metadata() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let changed = ChangedPath {
            path: ".github/workflows/ci.yml".into(),
            kind: ChangeKind::Modified,
        };
        let plan = discover(&manifest, &[changed], false);
        let report = serde_json::to_value(plan.bind("base", "current")).unwrap();
        let expected = manifest
            .gates
            .iter()
            .map(|gate| gate.id.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        let pending = report["pendingGateIds"]
            .as_array()
            .expect("preflight discarded selected gates without native metadata");
        let reported = pending
            .iter()
            .map(|gate| gate.as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(reported, expected);
        assert_eq!(pending.len(), expected.len());
        assert!(reported.contains("conformance_cross_wi_coordination_processes"));

        let local = "ci_dependency_direction";
        let linux = "ci_hci_composition_scope_handoff";
        let checked = [local, linux, "not_in_current_plan"];
        let report = serde_json::to_value(plan.bind_local("base", "current", &checked)).unwrap();
        let pending = report["pendingGateIds"].as_array().unwrap();
        assert!(!pending.contains(&serde_json::json!(local)));
        assert!(pending.contains(&serde_json::json!(linux)));
        assert_eq!(
            report["locallyVerifiedGateIds"],
            serde_json::json!([local, linux])
        );

        let same = discover(&manifest, &[], true);
        let distinct = discover(&manifest, &[], false);
        assert!(
            serde_json::to_value(same.bind("a", "a")).unwrap()["pendingGateIds"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            serde_json::to_value(distinct.bind("a", "b")).unwrap()["pendingGateIds"]
                .as_array()
                .unwrap()
                .len(),
            expected.len()
        );
    }

    #[test]
    fn existing_impact_map_exposes_platform_gap_without_starting_another_gate() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        for (path, id, platform) in [
            (
                "crates/cockpit-repository/src/governance/runtime/qualified_local/capacity_native_tests.rs",
                "ci_hci_batch_authority_inheritance",
                "windows",
            ),
            (
                "crates/cockpit-cli/tests/collaboration_scenario_matrix/parallel_handoff.rs",
                "ci_hci_composition_scope_handoff",
                "linux",
            ),
        ] {
            let plan = discover(
                &manifest,
                &[ChangedPath {
                    path: path.into(),
                    kind: ChangeKind::Modified,
                }],
                false,
            );
            let report = serde_json::to_value(plan.bind("base", "current")).unwrap();
            assert_eq!(report["headRevision"], "current");
            let required = report["requiredNativeEvidence"].as_array().unwrap();
            assert!(
                required.iter().any(|item| item["gateId"] == id
                    && item["platform"] == platform
                    && item["state"] == "not_attested_by_local_preflight"),
                "{path} should identify {id}/{platform}: {report}"
            );
        }
        let docs = ChangedPath {
            path: "docs/reference/getting-started.md".into(),
            kind: ChangeKind::Modified,
        };
        let plan = discover(&manifest, &[docs], false);
        let ids = plan
            .required
            .iter()
            .map(|gap| gap.gate_id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids, ["workspace_package_tests"].into_iter().collect());

        let unregistered_doc = ChangedPath {
            path: "unregistered-notes/example.md".into(),
            kind: ChangeKind::Modified,
        };
        assert!(
            discover(&manifest, &[unregistered_doc], false)
                .required
                .is_empty()
        );
        assert!(discover(&manifest, &[], true).required.is_empty());
    }
}
