use super::selection::{ChangedPath, GateInputs, unchanged_hosted_gates};
use serde_json::{Value, json};
use std::collections::BTreeSet;

use crate::gate_wire_schema::{
    IMPACT_GATE_MANIFEST_SCHEMA_VERSION, IMPACT_GATE_PLAN_SCHEMA_VERSION,
};

#[path = "skip_rule.rs"]
mod skip_rule;

use skip_rule::{
    matches_hosted_impact_route, may_accept_unchanged_native_gate, may_use_hosted_workspace_subset,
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
    let is_selected = impact.is_none_or(|impact| !impact.unchanged_gate_ids.contains(id));
    if may_accept_unchanged_native_gate!(quality_route, impact.is_some(), is_selected) {
        impact.map(|impact| &impact.witness)
    } else {
        None
    }
}

pub fn supports_hosted_impact_stage(stage: &str) -> bool {
    matches!(stage, "pull_request" | "merge")
}

pub fn admits_hosted_workspace_subset(
    stage: &str,
    exact_ordinary_gate: bool,
    same_tested_scope: bool,
) -> bool {
    may_use_hosted_workspace_subset!(
        supports_hosted_impact_stage(stage),
        exact_ordinary_gate,
        same_tested_scope
    )
}

pub fn hosted_hci_impact(
    manifest: &Value,
    route: &Value,
    verified: &Value,
) -> Option<HostedHciImpact> {
    let stage = route["stage"].as_str()?;
    let event = verified["eventName"].as_str()?;
    let matching_push = event == "push" && stage == "merge";
    if !matches_hosted_impact_route!(
        event == "pull_request",
        stage == "pull_request",
        event == "push",
        stage == "merge"
    ) || (matching_push
        && (route["baseRevision"].as_str().is_none()
            || verified["observation"]["baseRevision"] != route["baseRevision"]
            || verified["testedRevision"] != route["headRevision"]))
        || verified["schemaVersion"] != 1
        || verified["kind"] != "ci_tested_impact"
        || verified["sourceHeadRevision"] != route["headRevision"]
        || verified["testedManifestDigest"] != route["manifestDigest"]
        || verified["observation"]["state"] != "confirmed"
    {
        return None;
    }
    let changes: Vec<ChangedPath> =
        serde_json::from_value(verified["observation"]["changes"].clone()).ok()?;
    if !admits_hosted_workspace_subset(
        stage,
        route["contractPath"].is_null()
            && route["contractDigest"].is_null()
            && matches!(route["risk"].as_str(), Some("low" | "medium" | "normal")),
        true,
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
