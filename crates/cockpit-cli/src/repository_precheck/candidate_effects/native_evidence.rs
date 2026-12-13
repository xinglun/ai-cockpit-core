use crate::local_repository_gates::impact_handoff_rule::must_report_native_evidence_gap;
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
}

impl<'a> Discovery<'a> {
    pub(super) fn bind<'source>(
        &'a self,
        base: &'source str,
        head: &'source str,
    ) -> BoundDiscovery<'a, 'source> {
        BoundDiscovery {
            base_revision: base,
            head_revision: head,
            impact_mode: self.mode,
            impact_reason: &self.reason,
            required_native_evidence: &self.required,
        }
    }
}

pub(super) fn discover<'a>(manifest: &'a GateManifest, changes: &[ChangedPath]) -> Discovery<'a> {
    if changes.is_empty() {
        return Discovery {
            required: Vec::new(),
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
    let required = manifest
        .gates
        .iter()
        .filter(|gate| {
            must_report_native_evidence_gap!(
                plan.gate_ids.contains(&gate.id),
                !gate.native_evidence.is_empty(),
                false
            )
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
        assert!(discover(&manifest, &[docs]).required.is_empty());
        assert!(discover(&manifest, &[]).required.is_empty());
    }
}
