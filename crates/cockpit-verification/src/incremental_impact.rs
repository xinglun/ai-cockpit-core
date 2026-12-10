use std::collections::BTreeSet;

use cockpit_core::Digest;
use serde::{Deserialize, Serialize};

use crate::gate_plan::{GateManifest, GatePlan, canonical_execution_order};

#[path = "incremental_impact/selection.rs"]
mod selection;

#[path = "incremental_impact/hosted_hci.rs"]
mod hosted_hci;
pub use hosted_hci::{HostedHciImpact, hosted_hci_impact, unchanged_hci_witness};
pub use selection::{
    ChangeKind, ChangedPath, GateInputs, GateSelection, SelectionMode, select_development_gates,
};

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
        return selection::full(&all, "required gate set is incomplete");
    }
    select_development_gates(&all, changes, final_candidate)
}
