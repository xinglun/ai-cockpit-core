use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::{
    DOCUMENTATION_STATUS_REGRESSION_ID, GateDefinition, GateManifest, GatePlan,
    MANIFEST_REGRESSION_ID, PENDING_PARITY_REGRESSION_ID, PROMOTION_REGRESSION_ID,
    QUALITY_ROUTE_REGRESSION_ID, REPOSITORY_PRECHECKS_REGRESSION_ID,
    WORK_ITEM_RESOLUTION_REGRESSION_ID,
};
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
    route
        .execution_order
        .iter()
        .map(|id| {
            let gate = gates
                .get(id.as_str())
                .context("candidate route gate missing from manifest")?;
            let deferral = gate.candidate_deferral();
            let mut checked = (**gate).clone();
            if deferral.is_none()
                || matches!(
                    gate.id.as_str(),
                    MANIFEST_REGRESSION_ID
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
                checked.command.clone_from(&registered.command);
            }
            Ok(PlannedGate {
                gate: checked,
                deferral,
            })
        })
        .collect()
}
