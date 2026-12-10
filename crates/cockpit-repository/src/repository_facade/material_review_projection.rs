use super::*;

pub(crate) fn apply_current_preflight_review_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    decision: GovernanceDecision,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    if !archived && !contract.work_item_id.trim().is_empty() && contract_path.is_file() {
        let history =
            contract_amendment::read_work_item_contract_amendments(root, &contract.work_item_id)?;
        let digest = contract_digest(&contract_path)?;
        contract_amendment::validate_transition_chain(
            root,
            &contract.work_item_id,
            &history,
            Some(&digest),
        )?;
    }
    if !archived
        && !contract.work_item_id.trim().is_empty()
        && contract_path.is_file()
        && let Some(runtime) = current_runtime
        && contract_amendment::delegated_review_is_current(root, &contract.work_item_id, None)?
        && !contract_amendment::delegated_review_is_current(
            root,
            &contract.work_item_id,
            Some(runtime),
        )?
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "delegated development review Runtime binding changed".into(),
        });
    }
    apply_preflight_review_evidence(root, contract, decision, archived)
}

pub(crate) fn apply_preflight_review_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    mut decision: GovernanceDecision,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    if archived {
        return Ok(decision);
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    if contract.work_item_id.trim().is_empty() || !contract_path.is_file() {
        return Ok(decision);
    }
    let preserve_blocking_facts = decision.state == DecisionState::Red
        || decision.outcome_state == "blocked"
        || !decision.blockers.is_empty();
    let contract_digest = contract_digest(&contract_path)?;
    let summary = read_json(&root.join(format!(
        ".ai/work-items/active/{}.summary.json",
        contract.work_item_id
    )))?;
    let recovery_fresh_review = contract_amendment::activation_recovery_needs_fresh_review(
        root,
        &contract.work_item_id,
        &contract_digest,
        &summary,
    )?;
    let mut evidence_state =
        preflight_decision_evidence_state(root, &contract.work_item_id, &contract_digest);
    let corrected =
        evidence_state == governance_controls::PreflightDecisionEvidenceState::Corrected;
    if !corrected && recovery_fresh_review.is_some() {
        evidence_state = governance_controls::PreflightDecisionEvidenceState::Missing;
    }
    let delegated = recovery_fresh_review.is_none()
        && contract_amendment::delegated_review_is_current(root, &contract.work_item_id, None)?;
    if delegated && !corrected {
        evidence_state = governance_controls::PreflightDecisionEvidenceState::Missing;
    }
    let sensitive_amendment =
        contract_amendment::has_sensitive_amendment(root, &contract.work_item_id)?
            || recovery_fresh_review.is_some()
            || contract
                .task_authorization_policy()
                .map_err(|message| ObserverError::State {
                    path: contract_path.clone(),
                    message,
                })?
                .is_some();
    if sensitive_amendment {
        if evidence_state == governance_controls::PreflightDecisionEvidenceState::Valid {
            if !preserve_blocking_facts {
                decision.review_state = Some("needs_human_confirmation".into());
            } else {
                decision.review_state = Some("human_decision_recorded".into());
            }
        } else {
            decision
                .unknowns
                .push("contract_amendment_policy_review_required".into());
            decision.unknowns.sort();
            decision.unknowns.dedup();
            decision.required_checks.push("human_review".into());
            decision.required_checks.sort();
            decision.required_checks.dedup();
            decision
                .safe_actions
                .push("record_fresh_preflight_decision".into());
            decision.safe_actions.sort();
            decision.safe_actions.dedup();
            decision.review_state = Some("needs_human_confirmation".into());
            if !preserve_blocking_facts {
                decision.state = DecisionState::Yellow;
                decision.outcome_state = "needs_human_decision".into();
            }
            decision.human_decision_request = Some(cockpit_core::HumanDecisionRequest {
                decision_id: "contract-preflight-review".into(),
                status: "needs_human_confirmation".into(),
                what_happened: "A sensitive Contract amendment was recorded and still requires explicit human review.".into(),
                why_it_matters: "The amendment reason documents rationale but does not authorize a change to scope, authority, verification, or another sensitive plan decision.".into(),
                options: vec![
                    cockpit_core::HumanDecisionOption {
                        id: "confirm_review".into(),
                        label: "Confirm the amended plan".into(),
                        effect: "Record an identity-bound decision for this exact Contract and preflight snapshot.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "amend_contract".into(),
                        label: "Revise the amended plan".into(),
                        effect: "Record a further reasoned amendment and rerun preflight.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "stop_work".into(),
                        label: "Stop the Work Item".into(),
                        effect: "Leave the item recoverable without starting verification.".into(),
                    },
                ],
                recommended_option: "confirm_review".into(),
                recommendation_reason: "Only an identity-bound human decision can satisfy the review required by a sensitive plan change.".into(),
                question: "Do you confirm the current amended Contract for continued work?".into(),
                resume_condition: "A fresh preflight decision receipt matches the current Contract and repository snapshot.".into(),
            });
            if let Some((request, _)) = &recovery_fresh_review
                && let Some(human_request) = decision.human_decision_request.as_mut()
            {
                human_request.question = format!(
                    "Do you confirm the current Contract after present-baseline recovery {}? Historical activation authentication remains unknown. The recovery record did not approve this Contract.",
                    request.request_digest
                );
            }
        }
    }
    match evidence_state {
        governance_controls::PreflightDecisionEvidenceState::Missing => {}
        governance_controls::PreflightDecisionEvidenceState::Valid => {
            if decision.review_state.as_deref() == Some("needs_human_confirmation")
                && !preserve_blocking_facts
            {
                decision.review_state = Some("human_decision_recorded".into());
                decision.outcome_state = "verification_pending".into();
                decision.safe_actions.push("continue_to_checkpoint".into());
                decision.safe_actions.sort();
                decision.safe_actions.dedup();
                decision.human_decision_request = None;
            }
        }
        governance_controls::PreflightDecisionEvidenceState::Invalid
        | governance_controls::PreflightDecisionEvidenceState::Corrected => {
            decision.unknowns.push(if corrected {
                "preflight_decision_evidence_corrected".into()
            } else {
                "preflight_decision_evidence_invalid".into()
            });
            if corrected {
                decision
                    .safe_actions
                    .retain(|action| action != "continue_to_checkpoint");
            }
            decision.unknowns.sort();
            decision.unknowns.dedup();
            decision
                .safe_actions
                .push("record_fresh_preflight_decision".into());
            decision.safe_actions.sort();
            decision.safe_actions.dedup();
            decision.required_checks.push("human_review".into());
            decision.required_checks.sort();
            decision.required_checks.dedup();
            if !preserve_blocking_facts {
                decision.state = DecisionState::Yellow;
                decision.outcome_state = "needs_human_decision".into();
            }
            decision.review_state = Some("needs_human_confirmation".into());
            decision.human_decision_request = Some(cockpit_core::HumanDecisionRequest {
                decision_id: "contract-preflight-review".into(),
                status: "needs_human_confirmation".into(),
                what_happened: if corrected {
                    "A correction applies to the current preflight review receipt.".into()
                } else {
                    "The recorded preflight decision evidence is missing, stale, or invalid.".into()
                },
                why_it_matters: if corrected {
                    "This receipt can no longer satisfy preflight review. Record a fresh bound decision or stop this Work Item.".into()
                } else {
                    "A previous human review cannot authorize a changed or foreign Contract.".into()
                },
                options: vec![
                    cockpit_core::HumanDecisionOption {
                        id: "complete_contract".into(),
                        label: "Complete or amend the Contract".into(),
                        effect: "Provide current human-owned facts and rerun preflight.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "confirm_review".into(),
                        label: "Confirm a bounded human decision".into(),
                        effect: "Record a new identity-bound receipt for this exact Contract and snapshot.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "stop_work".into(),
                        label: "Stop the Work Item".into(),
                        effect: "Leave the item recoverable without entering implementation.".into(),
                    },
                ],
                recommended_option: "confirm_review".into(),
                recommendation_reason: if corrected {
                    "A fresh human decision is required before continuing with this receipt's scope.".into()
                } else {
                    "The previous receipt cannot be reused after its binding facts changed.".into()
                },
                question: "Which bounded decision should authorize the next step?".into(),
                resume_condition: "A fresh repository-bound preflight decision receipt matches the current Contract and snapshot.".into(),
            });
        }
    }
    Ok(decision)
}

pub(crate) fn contract_review_unknowns(contract: &cockpit_protocol::Contract) -> Vec<String> {
    let mut unknowns = Vec::new();
    if contract.state.as_deref() == Some("not_ready") {
        if contract.intent.is_empty() {
            unknowns.push("contract_intent_missing".into());
        }
        if contract.goal.trim().is_empty() {
            unknowns.push("contract_goal_missing".into());
        }
        if contract.scope.is_empty() {
            unknowns.push("contract_scope_missing".into());
        }
        if contract.out_of_scope.is_empty() {
            unknowns.push("contract_out_of_scope_missing".into());
        }
        if contract.acceptance_criteria.is_empty() {
            unknowns.push("contract_acceptance_missing".into());
        }
        if !matches!(contract.authority.as_str(), "authorized") {
            unknowns.push("human_authority_missing".into());
        }
    }
    if contract.contract_version == Some(2) {
        match contract.intent.structured() {
            Some(intent) => {
                if intent
                    .problem
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    unknowns.push("contract_intent_problem_missing".into());
                }
                if intent.constraints.is_empty() {
                    unknowns.push("contract_intent_constraints_missing".into());
                }
                if intent
                    .rationale
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    unknowns.push("contract_intent_rationale_missing".into());
                }
            }
            None => unknowns.push("contract_intent_structured_required".into()),
        }
        if contract
            .problem_statement
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
        {
            unknowns.push("contract_problem_statement_missing".into());
        }
    }
    if contract.not_codable == Some(true) {
        unknowns.push("contract_not_codable".into());
    }
    unknowns.extend(
        contract
            .unknowns
            .iter()
            .map(|unknown| format!("contract_declared_unknown:{unknown}")),
    );
    if let Some(capability) = &contract.agent_capability {
        if !capability.can_implement {
            unknowns.push("agent_cannot_implement".into());
        }
        if !capability.can_verify {
            unknowns.push("agent_cannot_verify".into());
        }
        if capability.needs_human_decision {
            unknowns.push("agent_needs_human_decision".into());
        }
    }
    if let Some(decision) = &contract.execution_decision {
        if !matches!(
            decision.status.as_str(),
            "continue" | "defer" | "needs_human_decision" | "block"
        ) {
            unknowns.push("execution_decision_invalid".into());
        } else if decision.status != "continue" {
            unknowns.push(format!("execution_decision:{}", decision.status));
        }
    }
    unknowns
}
