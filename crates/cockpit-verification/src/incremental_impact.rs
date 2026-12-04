use std::collections::{BTreeMap, BTreeSet};

use cockpit_core::Digest;
use serde::{Deserialize, Serialize};

use crate::gate_plan::{
    GateManifest, GatePlan, canonical_execution_order, normalize_paths, wildcard_match,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangedPath {
    pub path: String,
    pub kind: ChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateInputs {
    pub id: String,
    pub input_patterns: Vec<String>,
    pub depends_on: Vec<String>,
    pub always_run: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SelectionMode {
    Full,
    Incremental,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateSelection {
    pub mode: SelectionMode,
    pub gate_ids: Vec<String>,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevelopmentImpactReceipt {
    pub schema_version: u32,
    pub kind: String,
    pub route_receipt_digest: String,
    pub manifest_digest: String,
    pub base_revision: String,
    pub head_revision: String,
    pub changed_paths: Vec<ChangedPath>,
    pub final_candidate: bool,
    pub mode: SelectionMode,
    pub selected_gate_ids: Vec<String>,
    pub execution_order: Vec<String>,
    pub reason: String,
    pub receipt_digest: String,
}

impl DevelopmentImpactReceipt {
    pub fn derive(
        manifest: &GateManifest,
        route: &GatePlan,
        changed_paths: Vec<ChangedPath>,
        final_candidate: bool,
    ) -> Result<Self, serde_json::Error> {
        let policy_full = route.selected_profile == "strict"
            || ["high", "critical", "destructive"]
                .iter()
                .any(|risk| route.risk.trim().eq_ignore_ascii_case(risk));
        let mut selected = select_manifest_development_gates(
            manifest,
            &route.required_gate_ids,
            &changed_paths,
            final_candidate || policy_full,
        );
        if policy_full && !final_candidate {
            selected.reason = "strict profile or high risk requires full verification".into();
        }
        let execution_order = canonical_execution_order(manifest, &selected.gate_ids);
        let mut receipt = Self {
            schema_version: 2,
            kind: "development_impact_selection".into(),
            route_receipt_digest: route.receipt_digest.clone(),
            manifest_digest: route.manifest_digest.clone(),
            base_revision: route.base_revision.clone(),
            head_revision: route.head_revision.clone(),
            changed_paths,
            final_candidate,
            mode: selected.mode,
            selected_gate_ids: selected.gate_ids,
            execution_order,
            reason: selected.reason,
            receipt_digest: String::new(),
        };
        receipt.receipt_digest = Digest::sha256_bytes(&serde_json::to_vec(&receipt)?).to_string();
        Ok(receipt)
    }
}

fn full(gates: &[GateInputs], reason: impl Into<String>) -> GateSelection {
    GateSelection {
        mode: SelectionMode::Full,
        gate_ids: gates.iter().map(|gate| gate.id.clone()).collect(),
        reason: reason.into(),
    }
}

fn control_plane(path: &str) -> bool {
    path.starts_with(".ai/")
        || path.starts_with(".github/")
        || path.starts_with("tests/ci/")
        || path.starts_with("tests/release/")
        || path.starts_with("crates/cockpit-verification/src/")
        || path == "AGENTS.md"
        || path == ".gitattributes"
        || path == ".gitignore"
        || path == "Cargo.toml"
        || path.ends_with("/Cargo.toml")
        || path == "Cargo.lock"
        || path == "rust-toolchain.toml"
}

fn known_development_path(path: &str) -> bool {
    path.starts_with("crates/")
        || path.starts_with("src/")
        || path.starts_with("docs/")
        || path.starts_with("examples/")
        || path.starts_with("tests/")
        || path.starts_with("agents/")
        || path.starts_with("README")
        || path == "LICENSE"
}

pub fn select_development_gates(
    gates: &[GateInputs],
    changes: &[ChangedPath],
    final_candidate: bool,
) -> GateSelection {
    if final_candidate {
        return full(gates, "final candidate requires full verification");
    }
    if changes.is_empty() {
        return full(gates, "empty change set has unknown impact");
    }
    let mut by_id = BTreeMap::new();
    for gate in gates {
        if gate.id.is_empty()
            || by_id.insert(gate.id.as_str(), gate).is_some()
            || (!gate.always_run && gate.input_patterns.is_empty())
            || gate
                .input_patterns
                .iter()
                .any(|pattern| normalize_paths(std::slice::from_ref(pattern)).is_err())
        {
            return full(gates, "incomplete or invalid gate input map");
        }
    }
    if gates
        .iter()
        .flat_map(|gate| &gate.depends_on)
        .any(|dependency| !by_id.contains_key(dependency.as_str()))
    {
        return full(gates, "gate dependency is missing");
    }
    let mut visited = BTreeSet::new();
    let mut ready = gates
        .iter()
        .filter(|gate| gate.depends_on.is_empty())
        .map(|gate| gate.id.as_str())
        .collect::<Vec<_>>();
    while let Some(id) = ready.pop() {
        if visited.insert(id) {
            for gate in gates {
                if gate.depends_on.iter().any(|dependency| dependency == id)
                    && gate
                        .depends_on
                        .iter()
                        .all(|dependency| visited.contains(dependency.as_str()))
                {
                    ready.push(&gate.id);
                }
            }
        }
    }
    if visited.len() != gates.len() {
        return full(gates, "gate dependency cycle");
    }

    let mut selected = gates
        .iter()
        .filter(|gate| gate.always_run)
        .map(|gate| gate.id.as_str())
        .collect::<BTreeSet<_>>();
    for change in changes {
        if !matches!(change.kind, ChangeKind::Added | ChangeKind::Modified) {
            return full(gates, format!("ambiguous change kind: {}", change.path));
        }
        if normalize_paths(std::slice::from_ref(&change.path))
            .ok()
            .as_deref()
            != Some(std::slice::from_ref(&change.path))
        {
            return full(
                gates,
                format!("unsafe or noncanonical path: {}", change.path),
            );
        }
        if control_plane(&change.path) {
            return full(gates, format!("control-plane change: {}", change.path));
        }
        if !known_development_path(&change.path) {
            return full(gates, format!("unclassified changed path: {}", change.path));
        }
        let mut matched = false;
        for gate in gates {
            if gate
                .input_patterns
                .iter()
                .any(|pattern| wildcard_match(pattern, &change.path))
            {
                matched = true;
                selected.insert(&gate.id);
            }
        }
        if !matched {
            return full(gates, format!("unmapped change: {}", change.path));
        }
    }

    let mut pending = selected.iter().copied().collect::<Vec<_>>();
    while let Some(id) = pending.pop() {
        let gate = by_id[id];
        for dependency in &gate.depends_on {
            if selected.insert(dependency) {
                pending.push(dependency);
            }
        }
    }
    GateSelection {
        mode: SelectionMode::Incremental,
        gate_ids: gates
            .iter()
            .filter(|gate| selected.contains(gate.id.as_str()))
            .map(|gate| gate.id.clone())
            .collect(),
        reason: "all changed paths have explicit gate inputs".into(),
    }
}

pub fn select_manifest_development_gates(
    manifest: &GateManifest,
    required_gate_ids: &[String],
    changes: &[ChangedPath],
    final_candidate: bool,
) -> GateSelection {
    let required = required_gate_ids.iter().collect::<BTreeSet<_>>();
    let all = manifest
        .gates
        .iter()
        .filter(|gate| required.contains(&gate.id))
        .map(|gate| GateInputs {
            id: gate.id.clone(),
            input_patterns: gate.impact_inputs.clone().unwrap_or_default(),
            depends_on: gate.depends_on.clone(),
            always_run: gate.impact_always,
        })
        .collect::<Vec<_>>();
    if all.len() != required.len() || all.is_empty() {
        return full(&all, "required gate set is incomplete");
    }
    select_development_gates(&all, changes, final_candidate)
}
