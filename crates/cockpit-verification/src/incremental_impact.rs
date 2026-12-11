use std::collections::BTreeSet;

use cockpit_core::Digest;
use serde::{Deserialize, Serialize};

use crate::gate_plan::{GateManifest, GatePlan, canonical_execution_order};

#[path = "incremental_impact/selection.rs"]
mod selection;

#[path = "incremental_impact/verified_no_change_rule.rs"]
mod verified_no_change_rule;

const VERIFIED_NO_CHANGE: &str = "verified_no_change";

#[path = "incremental_impact/hosted_hci.rs"]
mod hosted_hci;
pub use hosted_hci::{
    HostedHciImpact, admits_hosted_workspace_subset, hosted_hci_impact,
    supports_hosted_impact_stage, unchanged_hci_witness,
};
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
        clean_unchanged_checkout: bool,
    ) -> Result<Self, serde_json::Error> {
        let high_risk = ["high", "critical", "destructive"]
            .iter()
            .any(|risk| route.risk.trim().eq_ignore_ascii_case(risk));
        let policy_full = route.selected_profile == "strict" || high_risk;
        let verified_empty = verified_no_change_rule::skip_verified_no_change!(
            clean_unchanged_checkout
                && route.base_revision == route.head_revision
                && changed_paths.is_empty(),
            matches!(route.stage.as_str(), "task" | "pre_ci"),
            final_candidate,
            route.contract_path.is_some() || route.contract_digest.is_some(),
            high_risk || route.requested_profile.as_deref() == Some("strict")
        );
        let selected = if verified_empty {
            GateSelection {
                mode: SelectionMode::Incremental,
                gate_ids: Vec::new(),
                reason: VERIFIED_NO_CHANGE.into(),
            }
        } else {
            let mut selected = select_manifest_development_gates(
                manifest,
                &route.required_gate_ids,
                &changed_paths,
                final_candidate || policy_full,
            );
            if policy_full && !final_candidate {
                selected.reason = "strict profile or high risk requires full verification".into();
            }
            selected
        };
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

    pub fn is_verified_no_change(&self) -> bool {
        self.reason == VERIFIED_NO_CHANGE
            && !self.final_candidate
            && self.mode == SelectionMode::Incremental
            && self.base_revision == self.head_revision
            && self.changed_paths.is_empty()
            && self.selected_gate_ids.is_empty()
            && self.execution_order.is_empty()
    }
}

pub fn has_declared_gate_input(gate: &crate::gate_plan::GateDefinition, path: &str) -> bool {
    gate.impact_inputs.as_ref().is_some_and(|inputs| {
        inputs
            .iter()
            .any(|input| crate::gate_scope_matching::wildcard_match(input, path))
    })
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
