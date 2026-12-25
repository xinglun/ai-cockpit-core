use crate::workspace_package_runner::{WORKSPACE_PACKAGE_GATE_COMMAND, WORKSPACE_PACKAGE_GATE_ID};
use cockpit_verification::gate_plan::{GateDefinition, GatePlan};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkspaceFallbackPartition<'a> {
    tested_revision: &'a str,
    manifest_digest: &'a str,
    route_receipt_digest: &'a str,
    pub(super) prerequisite_order: Vec<&'a str>,
    #[cfg(test)]
    stage: &'a str,
    #[cfg(test)]
    canonical_order: Vec<&'a str>,
    workspace_gate: &'static str,
    pub(super) remaining_order: Vec<&'a str>,
}

impl WorkspaceFallbackPartition<'_> {
    pub(super) fn admits_order_and_prefix(
        &self,
        order: &[String],
        prefix: &BTreeMap<String, serde_json::Value>,
    ) -> bool {
        if order == self.prerequisite_order {
            return prefix.is_empty();
        }
        (order == self.remaining_order || order == [self.workspace_gate])
            && prefix.len() == self.prerequisite_order.len()
            && self.prerequisite_order.iter().all(|id| {
                prefix.get(*id).is_some_and(|terminal| {
                    terminal["id"] == *id
                        && terminal["state"] == "passed"
                        && terminal["exitCode"] == 0
                        && terminal["cleanupUncertain"] != true
                        && terminal["timedOut"] != true
                })
            })
    }
}

pub(super) fn plan<'a>(
    route: &'a GatePlan,
    gates: &[GateDefinition],
    tested_revision: &'a str,
    fallback: bool,
) -> Option<WorkspaceFallbackPartition<'a>> {
    if !fallback
        || !matches!(route.stage.as_str(), "pull_request" | "merge")
        || route.contract_path.is_some()
        || route.contract_digest.is_some()
        || !matches!(tested_revision.len(), 40 | 64)
        || !tested_revision.bytes().all(|b| b.is_ascii_hexdigit())
        || ![&route.manifest_digest, &route.receipt_digest]
            .iter()
            .all(|digest| {
                digest.strip_prefix("sha256:").is_some_and(|hex| {
                    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
                })
            })
    {
        return None;
    }
    let by_id: BTreeMap<_, _> = gates.iter().map(|gate| (gate.id.as_str(), gate)).collect();
    let required: BTreeSet<_> = route.required_gate_ids.iter().map(String::as_str).collect();
    let order: Vec<_> = route.execution_order.iter().map(String::as_str).collect();
    let workspace = by_id.get(WORKSPACE_PACKAGE_GATE_ID)?;
    if by_id.len() != gates.len()
        || !required.contains(WORKSPACE_PACKAGE_GATE_ID)
        || required.len() != route.required_gate_ids.len()
        || workspace.command != WORKSPACE_PACKAGE_GATE_COMMAND
        || workspace.depends_on.len() != 2
        || !workspace
            .depends_on
            .iter()
            .any(|id| id == "workspace_clippy")
        || !workspace
            .depends_on
            .iter()
            .any(|id| id == "workspace_format")
        || ["workspace_clippy", "workspace_format"].iter().any(|id| {
            by_id
                .get(id)
                .is_none_or(|gate| gate.depends_on != ["docs_governance_integrity"])
        })
        || gates.iter().any(|gate| {
            gate.depends_on
                .iter()
                .any(|id| id == WORKSPACE_PACKAGE_GATE_ID)
        })
    {
        return None;
    }
    let mut visited = BTreeSet::new();
    for id in order.iter().copied() {
        let gate = by_id.get(id)?;
        if !required.contains(id)
            || gate
                .depends_on
                .iter()
                .any(|dependency| !visited.contains(dependency.as_str()))
            || !visited.insert(id)
        {
            return None;
        }
    }
    if visited != required {
        return None;
    }
    let mut prerequisites = BTreeSet::new();
    let mut remaining = vec![WORKSPACE_PACKAGE_GATE_ID];
    while let Some(id) = remaining.pop() {
        for dependency in &by_id.get(id)?.depends_on {
            if prerequisites.insert(dependency.as_str()) {
                remaining.push(dependency);
            }
        }
    }
    Some(WorkspaceFallbackPartition {
        tested_revision,
        manifest_digest: &route.manifest_digest,
        route_receipt_digest: &route.receipt_digest,
        prerequisite_order: order
            .iter()
            .copied()
            .filter(|id| prerequisites.contains(id))
            .collect(),
        workspace_gate: WORKSPACE_PACKAGE_GATE_ID,
        #[cfg(test)]
        stage: &route.stage,
        #[cfg(test)]
        canonical_order: order.clone(),
        remaining_order: order
            .into_iter()
            .filter(|id| *id != WORKSPACE_PACKAGE_GATE_ID && !prerequisites.contains(id))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVISION: &str = "0123456789012345678901234567890123456789";

    fn gate(id: &str, dependencies: &[&str]) -> GateDefinition {
        serde_json::from_value(serde_json::json!({
            "category": "workspace", "command": ["internal"], "dependsOn": dependencies, "id": id
        }))
        .unwrap()
    }

    fn fixture() -> (GatePlan, Vec<GateDefinition>) {
        let order = [
            "prechecks",
            "unrelated",
            "docs_governance_integrity",
            "workspace_format",
            "depends_on_format",
            "workspace_clippy",
            WORKSPACE_PACKAGE_GATE_ID,
            "terminal",
        ];
        let route = GatePlan {
            schema_version: 1,
            kind: "gate-plan".into(),
            base_revision: String::new(),
            head_revision: REVISION.into(),
            stage: "pull_request".into(),
            risk: String::new(),
            requested_risk: String::new(),
            requested_profile: None,
            manifest_digest: format!("sha256:{}", "a".repeat(64)),
            changed_paths: vec![],
            contract_path: None,
            contract_digest: None,
            automatic_profile: String::new(),
            path_decisions: vec![],
            reasons: vec![],
            required_gate_ids: order.map(str::to_owned).to_vec(),
            execution_order: order.map(str::to_owned).to_vec(),
            selected_profile: String::new(),
            receipt_digest: format!("sha256:{}", "b".repeat(64)),
        };
        let mut workspace = gate(
            WORKSPACE_PACKAGE_GATE_ID,
            &["workspace_clippy", "workspace_format"],
        );
        workspace.command = WORKSPACE_PACKAGE_GATE_COMMAND.map(str::to_owned).to_vec();
        (
            route,
            vec![
                gate("prechecks", &[]),
                gate("unrelated", &[]),
                gate("docs_governance_integrity", &["prechecks"]),
                gate("workspace_format", &["docs_governance_integrity"]),
                gate("depends_on_format", &["workspace_format"]),
                gate("workspace_clippy", &["docs_governance_integrity"]),
                workspace,
                gate("terminal", &["unrelated"]),
            ],
        )
    }

    #[test]
    fn closure_and_remaining_branch_keep_original_relative_order() {
        let (route, gates) = fixture();
        let plan = plan(&route, &gates, REVISION, true).unwrap();
        assert_eq!(
            plan.prerequisite_order,
            [
                "prechecks",
                "docs_governance_integrity",
                "workspace_format",
                "workspace_clippy"
            ]
        );
        assert_eq!(
            plan.remaining_order,
            ["unrelated", "depends_on_format", "terminal"]
        );
        assert_eq!(plan.tested_revision, REVISION);
        assert_eq!(plan.workspace_gate, WORKSPACE_PACKAGE_GATE_ID);
    }

    #[test]
    fn registered_full_fallback_has_the_reviewed_transfer_boundary() {
        use cockpit_verification::gate_plan::{
            GateManifest, REGISTERED_REPOSITORY_GATE_MANIFEST, full_gate_inventory,
        };

        let manifest: GateManifest = serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST)
            .expect("registered gate manifest");
        let (required, order) = full_gate_inventory(&manifest).expect("registered gate order");
        let (mut route, _) = fixture();
        route.required_gate_ids = required;
        route.execution_order = order;
        let partition =
            plan(&route, &manifest.gates, REVISION, true).expect("reviewed fallback DAG");
        assert_eq!(
            partition.prerequisite_order,
            [
                "ci_repository_prechecks",
                "docs_governance_integrity",
                "workspace_clippy",
                "workspace_format"
            ],
        );
        assert_eq!(
            partition.prerequisite_order.len() + 1 + partition.remaining_order.len(),
            route.required_gate_ids.len()
        );

        let mut drifted = manifest.gates.clone();
        drifted
            .iter_mut()
            .find(|gate| gate.id == "workspace_clippy")
            .unwrap()
            .depends_on
            .push("ci_workflow_convergence".into());
        assert!(
            plan(&route, &drifted, REVISION, true).is_none(),
            "new side edge requires explicit architecture review"
        );
    }

    #[test]
    fn refuses_route_shapes_that_cannot_prove_independence() {
        let (route, gates) = fixture();
        assert!(plan(&route, &gates, REVISION, false).is_none());
        assert!(plan(&route, &gates, "not-a-revision", true).is_none());
        for stage in ["release", "task"] {
            let mut route = route.clone();
            route.stage = stage.into();
            assert!(plan(&route, &gates, REVISION, true).is_none());
        }
        let mut changed = route.clone();
        changed.contract_digest = Some("contract".into());
        assert!(plan(&changed, &gates, REVISION, true).is_none());
        let mut changed = route.clone();
        changed.execution_order.swap(5, 6);
        assert!(plan(&changed, &gates, REVISION, true).is_none());
        let mut changed = route.clone();
        changed.required_gate_ids.pop();
        assert!(plan(&changed, &gates, REVISION, true).is_none());
        let mut changed = route.clone();
        changed.execution_order.push("terminal".into());
        assert!(plan(&changed, &gates, REVISION, true).is_none());
        let mut changed = gates.clone();
        changed[6].command.push("--extra".into());
        assert!(plan(&route, &changed, REVISION, true).is_none());
        let mut changed = gates.clone();
        changed[7].depends_on.push(WORKSPACE_PACKAGE_GATE_ID.into());
        assert!(plan(&route, &changed, REVISION, true).is_none());
        let mut cyclic = gates.clone();
        cyclic[0]
            .depends_on
            .push("docs_governance_integrity".into());
        assert!(plan(&route, &cyclic, REVISION, true).is_none());
    }
}

#[cfg(test)]
#[path = "workspace_fallback_partition/join.rs"]
mod join;

#[cfg(test)]
#[path = "workspace_fallback_partition/hosted_phase_receipt.rs"]
mod hosted_phase_receipt;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "workspace_fallback_partition/same_job.rs"]
pub(super) mod same_job;
