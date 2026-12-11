use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::{
    DOCUMENTATION_STATUS_REGRESSION_ID, GateDefinition, GateManifest, GatePlan,
    MANIFEST_REGRESSION_ID, PENDING_PARITY_REGRESSION_ID, PROMOTION_REGRESSION_ID,
    QUALITY_ROUTE_REGRESSION_ID, REPOSITORY_PRECHECKS_REGRESSION_ID,
    WORK_ITEM_RESOLUTION_REGRESSION_ID, WORKSPACE_CLIPPY_ID,
};
use cockpit_verification::incremental_impact::has_declared_gate_input;
use std::collections::BTreeMap;

pub(in crate::repository_gate_inventory) struct PlannedGate {
    pub(super) gate: GateDefinition,
    pub(super) deferral: Option<&'static str>,
}

pub(super) fn registered_plan(
    registry: &GateManifest,
    manifest: &GateManifest,
    route: &GatePlan,
) -> Result<Vec<PlannedGate>> {
    let registry = registry
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let gates = manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let lint = registry.get(WORKSPACE_CLIPPY_ID).copied();
    let lint_affected = lint.is_some_and(|gate| {
        route
            .changed_paths
            .iter()
            .any(|path| has_declared_gate_input(gate, path))
    });
    if lint_affected && gates.contains_key("ci_repository_prechecks") {
        ensure!(
            route
                .execution_order
                .iter()
                .any(|id| id == WORKSPACE_CLIPPY_ID),
            "candidate changes lint inputs but workspace_clippy is absent; restore its local gate registration"
        );
    }
    route
        .execution_order
        .iter()
        .map(|id| {
            let gate = gates
                .get(id.as_str())
                .context("candidate route gate missing from manifest")?;
            let deferral = if gate.id == WORKSPACE_CLIPPY_ID && !lint_affected {
                Some("candidate does not change registered Rust lint inputs")
            } else {
                gate.candidate_deferral()
            };
            let mut checked = (**gate).clone();
            if deferral.is_none()
                || matches!(
                    gate.id.as_str(),
                    MANIFEST_REGRESSION_ID
                        | WORKSPACE_CLIPPY_ID
                        | REPOSITORY_PRECHECKS_REGRESSION_ID
                        | DOCUMENTATION_STATUS_REGRESSION_ID
                        | PROMOTION_REGRESSION_ID
                        | PENDING_PARITY_REGRESSION_ID
                        | QUALITY_ROUTE_REGRESSION_ID
                        | WORK_ITEM_RESOLUTION_REGRESSION_ID
                )
            {
                let registered = registry
                    .get(id.as_str())
                    .with_context(|| format!("candidate gate {id} is not registered"))?;
                ensure!(
                    registered.command == gate.command && registered.candidate_deferral().is_none(),
                    "candidate gate {id} differs from the trusted local gate registration"
                );
                ensure!(
                    gate.id != WORKSPACE_CLIPPY_ID || registered == gate,
                    "workspace_clippy inputs or prerequisites differ from the trusted local gate registration"
                );
                checked.command.clone_from(&registered.command);
            }
            Ok(PlannedGate {
                gate: checked,
                deferral,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{
        GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest, plan_gate_route,
    };

    #[test]
    fn candidate_precheck_runs_registered_clippy_for_rust_but_not_docs() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        for (path, should_run) in [
            (
                "crates/cockpit-verification/src/documentation_reader/rule_authority.rs",
                true,
            ),
            ("Cargo.lock", true),
            ("docs/reference/getting-started.md", false),
        ] {
            let input = GatePlanInput {
                stage: "release".into(),
                changed_paths: vec![path.into()],
                ..Default::default()
            };
            let route = plan_gate_route(&manifest, &input).unwrap();
            let planned = registered_plan(&manifest, &manifest, &route).unwrap();
            let clippy = planned
                .iter()
                .find(|gate| gate.gate.id == "workspace_clippy")
                .unwrap();
            assert_eq!(clippy.deferral.is_none(), should_run, "{path}");
            if should_run {
                let mut omitted = route.clone();
                omitted
                    .execution_order
                    .retain(|id| id != WORKSPACE_CLIPPY_ID);
                assert!(registered_plan(&manifest, &manifest, &omitted).is_err());

                let mut changed = manifest.clone();
                let registered = changed
                    .gates
                    .iter_mut()
                    .find(|gate| gate.id == WORKSPACE_CLIPPY_ID)
                    .unwrap();
                registered.impact_inputs = Some(vec!["docs/**".into()]);
                assert!(registered_plan(&manifest, &changed, &route).is_err());

                let mut changed = manifest.clone();
                changed
                    .gates
                    .iter_mut()
                    .find(|gate| gate.id == WORKSPACE_CLIPPY_ID)
                    .unwrap()
                    .command
                    .pop();
                assert!(registered_plan(&manifest, &changed, &route).is_err());
            }
        }
    }
}
