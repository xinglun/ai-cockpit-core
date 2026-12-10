use super::*;

pub(crate) fn decision_state_name(state: DecisionState) -> &'static str {
    match state {
        DecisionState::Green => "green",
        DecisionState::Yellow => "yellow",
        DecisionState::Red => "red",
    }
}

pub(crate) fn contract_digest(path: &Path) -> Result<Digest, ObserverError> {
    let contract: serde_json::Value = read_json(path)?;
    super::super::canonical_contract_digest(&contract).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

pub(crate) fn contract_digest_for_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
) -> Result<Digest, ObserverError> {
    let active = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    let path = if active.is_file() {
        active
    } else {
        root.join(".ai/work-items/archive")
            .join(format!("{}.contract.json", contract.work_item_id))
    };
    contract_digest(&path)
}

pub(super) fn require_green_or_yellow_preflight_governance(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    preflight_state: &str,
) -> Result<(), ObserverError> {
    let decision =
        governance_decision_for_pre_execution_boundary(root, contract, snapshot, None, None)?;
    let decision = super::super::apply_current_preflight_review_evidence(
        root, contract, decision, false, None,
    )?;
    if decision
        .unknowns
        .iter()
        .any(|code| code == "preflight_decision_evidence_corrected")
    {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "preflight_decision_evidence_corrected: run preflight and record a fresh decision before checkpoint".into(),
        });
    }
    let current_state = decision_state_name(decision.state.clone());
    if current_state == "red" || preflight_state == "red" {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "checkpoint requires a non-red governance result (preflight={preflight_state}, current={})",
                current_state
            ),
        });
    }
    if preflight_state == "yellow"
        && matches!(
            decision.review_state.as_deref(),
            Some("needs_human_confirmation")
        )
    {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message:
                "checkpoint requires human confirmation for an incomplete or uncertain Contract"
                    .into(),
        });
    }
    Ok(())
}
