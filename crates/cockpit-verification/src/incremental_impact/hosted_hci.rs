use super::{
    selection::{ChangedPath, GateInputs, unchanged_hosted_gates},
    skip_rule::{
        exact_hosted_identity, hosted_impact_quality_stage, hosted_impact_revision_binding,
        matches_hosted_impact_route, may_accept_unchanged_native_gate,
        may_use_hosted_workspace_subset, present_hosted_identity, unchanged_native_witness,
    },
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

use crate::gate_wire_schema::{
    IMPACT_GATE_MANIFEST_SCHEMA_VERSION, IMPACT_GATE_PLAN_SCHEMA_VERSION,
};

#[derive(Debug, PartialEq, Eq)]
pub struct HostedHciImpact {
    pub unchanged_gate_ids: BTreeSet<String>,
    pub witness: Value,
}

pub fn unchanged_hci_witness<'a>(
    impact: Option<&'a HostedHciImpact>,
    id: &str,
    quality_route: bool,
) -> Option<&'a Value> {
    unchanged_native_witness!(
        quality_route,
        impact.map(|impact| (&impact.unchanged_gate_ids, &impact.witness)),
        id,
        |ids: &BTreeSet<String>, id: &str| ids.contains(id)
    )
}

pub fn supports_hosted_impact_stage(stage: &str) -> bool {
    hosted_impact_quality_stage!(stage, |left: &str, right: &str| left == right)
}

pub fn hosted_hci_impact(
    manifest: &Value,
    route: &Value,
    verified: &Value,
) -> Option<HostedHciImpact> {
    let stage = route["stage"].as_str()?;
    let event = verified["eventName"].as_str()?;
    if !hosted_impact_revision_binding!(
        event,
        stage,
        verified["observation"]["baseRevision"].as_str(),
        route["baseRevision"].as_str(),
        verified["testedRevision"].as_str(),
        route["headRevision"].as_str(),
        verified["sourceHeadRevision"].as_str(),
        verified["testedManifestDigest"].as_str(),
        route["manifestDigest"].as_str(),
        verified["testedTree"].as_str(),
        verified["receiptDigest"].as_str(),
        |left: &str, right: &str| left == right,
        |value: &str| !value.is_empty(),
        |left: &str, right: &str| left == right,
        route
    ) || verified["schemaVersion"] != 1
        || verified["kind"] != "ci_tested_impact"
        || verified["observation"]["state"] != "confirmed"
    {
        return None;
    }
    let changes: Vec<ChangedPath> =
        serde_json::from_value(verified["observation"]["changes"].clone()).ok()?;
    if !may_use_hosted_workspace_subset!(
        stage,
        route.get("contractPath").filter(|value| !value.is_null()),
        route.get("contractDigest").filter(|value| !value.is_null()),
        route["risk"].as_str(),
        |left: &str, right: &str| left == right,
        source
    ) {
        return None;
    }
    let whole_registry = manifest["schemaVersion"] == IMPACT_GATE_MANIFEST_SCHEMA_VERSION;
    if whole_registry
        && (route["schemaVersion"] != IMPACT_GATE_PLAN_SCHEMA_VERSION
            || [
                "requestedProfile",
                "automaticProfile",
                "selectedProfile",
                "pathDecisions",
            ]
            .iter()
            .any(|field| route.get(*field).is_some()))
    {
        return None;
    }
    let manifest_gates = manifest["gates"].as_array()?;
    let required = route["requiredGateIds"].as_array()?;
    if whole_registry && manifest_gates.len() != required.len() {
        return None;
    }
    let ids = required
        .iter()
        .map(Value::as_str)
        .collect::<Option<BTreeSet<_>>>()?;
    if ids.len() != required.len() || ids.is_empty() {
        return None;
    }
    let mut gates = Vec::new();
    for gate in manifest_gates {
        let id = gate["id"].as_str()?;
        if !ids.contains(id) {
            continue;
        }
        let paths = match gate.get("impactInputs") {
            None | Some(Value::Null) => Vec::new(),
            Some(paths) => serde_json::from_value(paths.clone()).ok()?,
        };
        let dependencies = match gate.get("dependsOn") {
            None => Vec::new(),
            Some(values) => serde_json::from_value(values.clone()).ok()?,
        };
        gates.push(GateInputs {
            id: id.to_owned(),
            input_patterns: paths,
            depends_on: dependencies,
            always_run: gate["impactAlways"].as_bool().unwrap_or(false),
        });
    }
    if gates.len() != ids.len() {
        return None;
    }
    let unchanged_gate_ids = unchanged_hosted_gates(
        &gates,
        &changes,
        stage,
        route["risk"].as_str()?,
        !route["contractPath"].is_null() || !route["contractDigest"].is_null(),
        whole_registry,
    );
    Some(HostedHciImpact {
        unchanged_gate_ids,
        witness: json!({
            "state":"confirmed_unaffected",
            "receiptDigest":verified["receiptDigest"].as_str()?,
            "testedRevision":verified["testedRevision"].as_str()?,
            "testedTree":verified["testedTree"].as_str()?,
        }),
    })
}
