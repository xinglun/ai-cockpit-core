use crate::gate_scope_matching::{normalize_gate_paths, wildcard_match};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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

pub(super) fn full(gates: &[GateInputs], reason: impl Into<String>) -> GateSelection {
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

pub const MCP_INPUT_ROOT: &str = "crates/cockpit-interface/src/mcp_input.rs";

pub fn is_shared_mcp_adapter_input(path: &str) -> bool {
    matches!(
        path,
        "crates/cockpit-mcp/src/lib.rs"
            | "crates/cockpit-mcp/src/tool_schema.rs"
            | "crates/cockpit-mcp/src/wire.rs"
            | MCP_INPUT_ROOT
    )
}

fn mcp_adapter_input(path: &str) -> bool {
    path.starts_with("crates/cockpit-mcp/src/")
        || path == MCP_INPUT_ROOT
        || path.starts_with("crates/cockpit-interface/src/mcp_input/")
}

fn mcp_native_gate(gate: &GateInputs) -> bool {
    gate.id.starts_with("ci_hci_")
        && gate
            .input_patterns
            .iter()
            .any(|input| mcp_adapter_input(input))
}

pub fn select_development_gates(
    gates: &[GateInputs],
    changes: &[ChangedPath],
    final_candidate: bool,
) -> GateSelection {
    select(gates, changes, final_candidate, false)
}

fn select(
    gates: &[GateInputs],
    changes: &[ChangedPath],
    final_candidate: bool,
    proven_empty: bool,
) -> GateSelection {
    if final_candidate {
        return full(gates, "final candidate requires full verification");
    }
    if changes.is_empty() && !proven_empty {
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
                .any(|pattern| normalize_gate_paths(std::slice::from_ref(pattern)).is_err())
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
        if normalize_gate_paths(std::slice::from_ref(&change.path))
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
        let conservative_mcp_adapter = is_shared_mcp_adapter_input(&change.path)
            || (mcp_adapter_input(&change.path)
                && !gates.iter().any(|gate| {
                    mcp_native_gate(gate)
                        && gate
                            .input_patterns
                            .iter()
                            .any(|input| input == &change.path)
                }));
        let mut matched = false;
        for gate in gates {
            if (conservative_mcp_adapter && mcp_native_gate(gate))
                || gate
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

pub(super) fn unchanged_hosted_gates(
    gates: &[GateInputs],
    changes: &[ChangedPath],
    stage: &str,
    risk: &str,
    contract_bound: bool,
    whole_registry: bool,
) -> BTreeSet<String> {
    if !matches!(stage, "pull_request" | "merge")
        || !matches!(risk, "low" | "medium" | "normal")
        || contract_bound
    {
        return BTreeSet::new();
    }
    let selection = if changes.is_empty() {
        select(gates, changes, false, true)
    } else {
        select_development_gates(gates, changes, false)
    };
    if selection.mode != SelectionMode::Incremental {
        return BTreeSet::new();
    }
    gates
        .iter()
        .filter(|gate| {
            !selection.gate_ids.contains(&gate.id)
                && (whole_registry
                    || (gate.id.starts_with("ci_hci_")
                        && gates
                            .iter()
                            .all(|other| !other.depends_on.contains(&gate.id))))
        })
        .map(|gate| gate.id.clone())
        .collect()
}
