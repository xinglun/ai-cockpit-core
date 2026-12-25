use super::*;

pub fn preflight_work_item(
    root: &Path,
    contract_path: &Path,
) -> Result<GovernanceDecision, ObserverError> {
    Ok(preflight_work_item_report(root, contract_path)?.decision)
}

pub fn preflight_work_item_report(
    root: &Path,
    contract_path: &Path,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_internal(root, contract_path, None, None, None, None)
}

pub fn preflight_work_item_with_runtime(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<GovernanceDecision, ObserverError> {
    Ok(preflight_work_item_with_runtime_report(root, contract_path, runtime)?.decision)
}

pub fn preflight_work_item_with_runtime_report(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_with_caller(root, contract_path, runtime, None)
}

pub fn preflight_work_item_with_task_authorization(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_with_caller(root, contract_path, runtime, Some(caller))
}

pub fn preflight_work_item_with_caller(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_internal(root, contract_path, Some(runtime), caller, None, None)
}

pub fn preflight_work_item_with_synced_scope(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    policy: &crate::governance::managed_project_effect::ConfiguredObjectPolicySession,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_internal(root, contract_path, Some(runtime), None, None, Some(policy))
}

pub(super) fn preflight_prepared_start(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(PreflightResult, Option<serde_json::Value>), ObserverError> {
    let mut idle = None;
    let result = preflight_work_item_internal(
        root,
        contract_path,
        Some(runtime),
        caller,
        Some(&mut idle),
        None,
    )?;
    Ok((result, idle))
}

pub fn preflight_activation_recovery_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let unavailable = || {
        ObserverError::State {
        path: contract_path.clone(),
        message: "Work Item ID preflight requires a current, exact activation recovery awaiting Contract review".into(),
    }
    };
    let paths_available = || -> Result<bool, ObserverError> {
        Ok(is_regular_non_symlink(&contract_path)?
            && is_regular_non_symlink(&summary_path)?
            && fs::canonicalize(&contract_path)
                .as_ref()
                .is_ok_and(|path| path == &contract_path)
            && fs::canonicalize(&summary_path)
                .as_ref()
                .is_ok_and(|path| path == &summary_path))
    };
    if !paths_available()? {
        return Err(unavailable());
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    if !paths_available()? {
        return Err(unavailable());
    }
    let contract = read_json(&contract_path)?;
    let digest =
        cockpit_protocol::digest_json(&contract).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    let summary = read_json(&summary_path)?;
    let Some((request, _)) =
        super::super::contract_amendment::activation_recovery_needs_fresh_review(
            &root,
            work_item_id,
            &digest,
            &summary,
        )?
    else {
        return Err(unavailable());
    };
    if request.work_item_id != work_item_id
        || request.contract_digest != digest
        || request.repository_id != repository_id(&root).to_string()
        || request.runtime != *runtime
        || request.owner != super::super::contract_amendment::observed_activation_owner(&root)?
    {
        return Err(unavailable());
    }
    preflight_work_item_internal_unlocked(
        &root,
        &contract_path,
        work_item_id,
        Some(runtime),
        caller,
        None,
    )
}

fn preflight_work_item_internal(
    root: &Path,
    contract_path: &Path,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    prepared_idle: Option<&mut Option<serde_json::Value>>,
    scope_policy: Option<&crate::governance::managed_project_effect::ConfiguredObjectPolicySession>,
) -> Result<PreflightResult, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = if contract_path.is_absolute() {
        contract_path.to_path_buf()
    } else {
        root.join(contract_path)
    };
    let requested_contract = read_contract(&contract_path)?;
    let work_item_id = requested_contract.work_item_id.clone();
    let active = root.join(".ai/work-items/active");
    let active_contract = active.join(format!("{work_item_id}.contract.json"));
    let active_summary = active.join(format!("{work_item_id}.summary.json"));
    let _lifecycle_lock = if active_contract.is_file() && active_summary.is_file() {
        Some(acquire_lifecycle_lock(&root, &work_item_id)?)
    } else {
        None
    };
    if current_runtime.is_none() {
        super::super::task_authorization::reject_legacy_task_write(&root, &work_item_id)?;
    }
    let result = preflight_work_item_internal_unlocked(
        &root,
        &contract_path,
        &work_item_id,
        current_runtime,
        caller,
        scope_policy,
    )?;
    if let Some(idle) = prepared_idle
        && result.decision.prepared_start_transition().action
            == cockpit_core::governance_reachability::PreparedStartRoute::Blocked
    {
        use super::checkpoint::prepared_idle;
        let step = prepared_idle::PreparedRetryStep::Preflight;
        let observation = _lifecycle_lock.as_ref().and_then(|guard| {
            let summary = read_json(&active_summary).ok()?;
            prepared_idle::observe_blocker(guard, &root, &work_item_id, step, &summary).ok()
        });
        *idle = Some(observation.unwrap_or_else(|| step.unavailable(&work_item_id)));
    }
    Ok(result)
}

fn preflight_work_item_internal_unlocked(
    root: &Path,
    contract_path: &Path,
    expected_work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    scope_policy: Option<&crate::governance::managed_project_effect::ConfiguredObjectPolicySession>,
) -> Result<PreflightResult, ObserverError> {
    let contract = read_contract(contract_path)?;
    if contract.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: "preflight Contract identity changed while waiting for the lifecycle lock"
                .into(),
        });
    }
    let scope_rule =
        crate::governance::managed_project_effect::contract_scope_policy::check_contract_scope(
            root,
            &contract,
            scope_policy,
            true,
        )?;
    let scope_identity = scope_rule.as_ref().map(crate::governance::managed_project_effect::contract_scope_policy::ScopeRuleObservation::identity);
    validate_required_evidence_classes(&contract.required_evidence_classes).map_err(|message| {
        ObserverError::State {
            path: contract_path.to_path_buf(),
            message,
        }
    })?;
    let repository_context = RepositoryExecutionContext::capture(root)?;
    let observation_context = repository_context.observe_phase_with_contract_uncached(
        ObservationPhase::BeforeGovernance,
        current_runtime,
        contract_path,
    )?;
    let snapshot = observation_context.snapshot().clone();
    let raw_decision =
        raw_preflight_decision(root, &contract, current_runtime, &observation_context)?;
    let decision = super::super::apply_current_preflight_review_evidence(
        root,
        &contract,
        raw_decision.clone(),
        false,
        current_runtime,
    )?;
    let mut execution_checklist = super::super::execution_checklist::observed_execution_checklist(
        root,
        &contract,
        &snapshot,
        current_runtime,
    );
    observation_context.validate_current()?;

    let mut changed_paths = Vec::new();
    let active = root.join(".ai/work-items/active");
    let active_contract = active.join(format!("{}.contract.json", contract.work_item_id));
    let summary_path = active.join(format!("{}.summary.json", contract.work_item_id));
    if active_contract.is_file() && summary_path.is_file() {
        let active_contract =
            fs::canonicalize(&active_contract).map_err(|source| ObserverError::Read {
                path: active_contract.clone(),
                source,
            })?;
        let requested_contract =
            fs::canonicalize(contract_path).map_err(|source| ObserverError::Read {
                path: contract_path.to_path_buf(),
                source,
            })?;
        if active_contract != requested_contract {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: "preflight contract is not the active Work Item contract".into(),
            });
        }
        let mut summary: serde_json::Value = read_json(&summary_path)?;
        if let Some(runtime) = current_runtime {
            super::super::require_current_action_admission_with_caller(
                root,
                &contract.work_item_id,
                "run_preflight",
                runtime,
                caller,
            )?;
        }
        require_current_retry_recovery_binding(
            root,
            &contract.work_item_id,
            &summary,
            current_runtime,
        )?;
        let current_state = summary["state"].as_str().unwrap_or("");
        let active_state = ActiveWorkItemSummaryState::from_wire(current_state);
        let mut knowledge_scope = None;
        if active_state == Some(ActiveWorkItemSummaryState::NotReady) {
            if update_preflight_summary_scoped(
                &summary_path,
                &active_contract,
                &mut summary,
                PreflightSummaryDecisions {
                    effective: &decision,
                    raw: &raw_decision,
                },
                &snapshot,
                &mut knowledge_scope,
                scope_identity,
            )? {
                changed_paths.push(format!(
                    ".ai/work-items/active/{}.summary.json",
                    contract.work_item_id
                ));
            }
            execution_checklist.show_admitted_knowledge_scope(knowledge_scope);
            return Ok(PreflightResult {
                decision,
                changed_paths,
                execution_checklist,
                action_admission: current_runtime
                    .map(|runtime| {
                        super::super::work_item_status_snapshot_with_runtime(
                            root,
                            &contract.work_item_id,
                            runtime,
                        )
                    })
                    .transpose()?,
            });
        }
        if !matches!(
            active_state,
            Some(
                ActiveWorkItemSummaryState::ImplementationActive
                    | ActiveWorkItemSummaryState::Checkpointed
                    | ActiveWorkItemSummaryState::FinishReady
            )
        ) {
            return Err(ObserverError::State {
                path: summary_path,
                message: format!(
                    "preflight is invalid from state {current_state:?}; expected implementation_active, checkpointed, or finish_ready"
                ),
            });
        }
        if update_preflight_summary_scoped(
            &summary_path,
            &active_contract,
            &mut summary,
            PreflightSummaryDecisions {
                effective: &decision,
                raw: &raw_decision,
            },
            &snapshot,
            &mut knowledge_scope,
            scope_identity,
        )? {
            changed_paths.push(format!(
                ".ai/work-items/active/{}.summary.json",
                contract.work_item_id
            ));
        }
        execution_checklist.show_admitted_knowledge_scope(knowledge_scope);
    }
    Ok(PreflightResult {
        decision,
        changed_paths,
        execution_checklist,
        action_admission: if active_contract.is_file() && summary_path.is_file() {
            current_runtime
                .map(|runtime| {
                    super::super::work_item_status_snapshot_with_runtime(
                        root,
                        &contract.work_item_id,
                        runtime,
                    )
                })
                .transpose()?
        } else {
            None
        },
    })
}

pub(super) fn raw_preflight_decision(
    root: &Path,
    contract: &Contract,
    runtime: Option<&RuntimeContext>,
    observation: &super::super::execution_context::ObservationContext,
) -> Result<GovernanceDecision, ObserverError> {
    let mut decision = governance_decision_for_pre_execution_boundary(
        root,
        contract,
        observation.snapshot(),
        runtime,
        Some(observation),
    )?;
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    super::super::material_review::apply_material_review_gate_to_decision(
        root,
        contract,
        &summary_path,
        &mut decision,
    );
    Ok(decision)
}

fn preflight_decision_binding_value(
    root: &Path,
    contract_path: &Path,
    work_item_id: &str,
    digest: &Digest,
    summary: &serde_json::Value,
    raw: &GovernanceDecision,
    scope_identity: Option<&Digest>,
) -> Result<(serde_json::Value, bool), ObserverError> {
    let mut value = serde_json::to_value(raw).map_err(|error| ObserverError::State {
        path: contract_path.into(),
        message: error.to_string(),
    })?;
    if let Some(request) = summary["activationRecovery"]["requestDigest"].as_str() {
        value = serde_json::json!({
            "governanceDecision": value,
            "activationRecoveryRequestDigest": request,
        });
    }
    let resource =
        super::super::contract_amendment::resource_transition_resource_preflight_binding(
            root,
            work_item_id,
            digest,
        )?;
    let bound_to_resource = resource.is_some();
    if let Some(resource) = resource {
        value = serde_json::json!({"governanceDecision":value,"resourceTransition":resource});
    }
    if let Some(scope_identity) = scope_identity {
        value =
            serde_json::json!({"governanceDecision":value,"synchronizedScopeRule":scope_identity});
    }
    Ok((value, bound_to_resource))
}

pub(crate) fn current_preflight_supports_knowledge_advice(
    root: &Path,
    contract_path: &Path,
    summary: &serde_json::Value,
    evidence: &cockpit_protocol::PreflightDecisionEvidence,
    runtime: Option<&RuntimeContext>,
) -> bool {
    let current = || -> Result<bool, ObserverError> {
        let contract = read_contract(contract_path)?;
        if contract.work_item_id != evidence.work_item_id
            || contract_digest(contract_path)? != evidence.contract_digest
        {
            return Ok(false);
        }
        let context = RepositoryExecutionContext::capture(root)?;
        let observation = context.observe_phase_with_contract_uncached(
            ObservationPhase::BeforeGovernance,
            runtime,
            contract_path,
        )?;
        if snapshot_digest(observation.snapshot())? != evidence.repository_snapshot_digest {
            return Ok(false);
        }
        let raw = raw_preflight_decision(root, &contract, runtime, &observation)?;
        if raw.state == DecisionState::Red || !raw.blockers.is_empty() {
            return Ok(false);
        }
        let (value, _) = preflight_decision_binding_value(
            root,
            contract_path,
            &contract.work_item_id,
            &evidence.contract_digest,
            summary,
            &raw,
            None,
        )?;
        observation.validate_current()?;
        Ok(cockpit_protocol::digest_json(&value).ok().as_ref()
            == Some(&evidence.preflight_decision_digest))
    };
    current().unwrap_or(false)
}

#[cfg(test)]
pub(super) fn update_preflight_summary(
    summary_path: &Path,
    active_contract: &Path,
    summary: &mut serde_json::Value,
    decision: &GovernanceDecision,
    raw_decision: &GovernanceDecision,
    snapshot: &RepositorySnapshot,
    knowledge_scope: &mut Option<serde_json::Value>,
) -> Result<bool, ObserverError> {
    update_preflight_summary_scoped(
        summary_path,
        active_contract,
        summary,
        PreflightSummaryDecisions {
            effective: decision,
            raw: raw_decision,
        },
        snapshot,
        knowledge_scope,
        None,
    )
}

struct PreflightSummaryDecisions<'a> {
    effective: &'a GovernanceDecision,
    raw: &'a GovernanceDecision,
}

fn update_preflight_summary_scoped(
    summary_path: &Path,
    active_contract: &Path,
    summary: &mut serde_json::Value,
    decisions: PreflightSummaryDecisions<'_>,
    snapshot: &RepositorySnapshot,
    knowledge_scope: &mut Option<serde_json::Value>,
    scope_identity: Option<&Digest>,
) -> Result<bool, ObserverError> {
    let PreflightSummaryDecisions {
        effective: decision,
        raw: raw_decision,
    } = decisions;
    let root = active_contract
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| ObserverError::State {
            path: active_contract.into(),
            message: "invalid active Contract path".into(),
        })?;
    let contract = read_contract(active_contract)?;
    let digest = contract_digest(active_contract)?;
    let (decision_value, bound_to_resource) = preflight_decision_binding_value(
        root,
        active_contract,
        &contract.work_item_id,
        &digest,
        summary,
        raw_decision,
        scope_identity,
    )?;
    if bound_to_resource {
        super::super::contract_amendment::resource_transition_record_preflight_proof(
            root,
            &contract.work_item_id,
            &digest,
            &snapshot_digest(snapshot)?,
            &decision_value,
        )?;
    }
    let next_fields = [
        (
            "preflightState",
            serde_json::Value::String(decision_state_name(decision.state.clone()).into()),
        ),
        (
            "preflightDecisionDigest",
            serde_json::Value::String(
                cockpit_protocol::digest_json(&decision_value)
                    .map_err(|error| ObserverError::State {
                        path: active_contract.to_path_buf(),
                        message: error.to_string(),
                    })?
                    .to_string(),
            ),
        ),
        (
            "preflightRepositorySnapshotDigest",
            serde_json::Value::String(snapshot_digest(snapshot)?.to_string()),
        ),
        (
            "preflightContractDigest",
            serde_json::Value::String(contract_digest(active_contract)?.to_string()),
        ),
    ];
    let mut required_changed = next_fields
        .iter()
        .any(|(key, value)| summary.get(*key) != Some(value));
    let mut projection_changed = false;
    if decision.state != DecisionState::Red
        && decision.blockers.is_empty()
        && decision.outcome_state != "blocked"
        && decision.human_decision_request.is_none()
        && decision.review_state.as_deref() != Some("needs_human_confirmation")
    {
        *knowledge_scope = super::super::execution_checklist::admit_knowledge_scope_recommendation(
            root,
            &contract.work_item_id,
            summary,
            &digest,
        );
        projection_changed |= knowledge_scope.is_some();
        if let Ok(value) = read_json(active_contract) {
            projection_changed |=
                super::super::execution_checklist::record_admitted_knowledge_scope_baseline(
                    summary, &value,
                );
        }
    }
    if summary["activationRecovery"]["requestDigest"].is_string()
        && decision.review_state.as_deref() == Some("needs_human_confirmation")
    {
        let binding = serde_json::json!({
            "contractDigest":contract_digest(active_contract)?,
            "preflightDecisionDigest":cockpit_protocol::digest_json(&decision_value)
                .map_err(|error| ObserverError::State { path: summary_path.into(), message: error.to_string() })?,
            "repositorySnapshotDigest":snapshot_digest(snapshot)?,
        });
        required_changed |= summary["activationRecovery"]["reviewRequest"] != binding;
        summary["activationRecovery"]["reviewRequest"] = binding;
    }
    if required_changed {
        for (key, value) in next_fields {
            summary[key] = value;
        }
        summary["preflightAt"] = now().into();
        atomic_json(summary_path, summary)?;
        return Ok(true);
    }
    if projection_changed
        && super::super::contract_amendment::durable_replace_json(summary_path, summary).is_ok()
    {
        return Ok(true);
    }
    *knowledge_scope = None;
    Ok(false)
}
