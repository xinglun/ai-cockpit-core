use super::*;

pub fn derive_governance_signals(snapshot: &RepositorySnapshot) -> GovernanceSignalAssessment {
    derive_governance_signals_with_diagnostics(snapshot).0
}

pub(crate) fn derive_governance_signals_with_diagnostics(
    snapshot: &RepositorySnapshot,
) -> (
    GovernanceSignalAssessment,
    BTreeMap<String, RustMaterialDiagnosis>,
) {
    let mut result = GovernanceSignalAssessment::default();
    let mut rust_diagnostics = BTreeMap::new();
    for change in &snapshot.change_evidence {
        if change.path.starts_with(".ai/") {
            continue;
        }
        let test_path = is_test_path(&change.path);
        let coverage_path = is_coverage_path(&change.path);
        let inspectable = matches!(
            change.content_state,
            ChangeContentState::Text | ChangeContentState::Deleted
        );
        if !inspectable {
            if test_path {
                result
                    .unknowns
                    .push("test_weakening_inspection_unavailable".into());
            }
            if coverage_path {
                result
                    .unknowns
                    .push("coverage_weakening_inspection_unavailable".into());
            }
            if is_textual_material_path(&change.path) {
                result
                    .unknowns
                    .push("repository_material_inspection_unavailable".into());
            }
            continue;
        }

        let added_text = change.added_lines.join("\n");
        let material_text = if change.added_lines.is_empty() && change.kind == ChangeKind::Added {
            change.after_text.as_deref().unwrap_or("")
        } else {
            &added_text
        };
        if change.path.to_ascii_lowercase().ends_with(".rs") {
            let diagnosis = diagnose_rust_material(change);
            rust_diagnostics.insert(change.path.clone(), diagnosis);
            match diagnosis.assessment {
                RustMaterialAssessment::Finding => {
                    result.untrusted_material = true;
                    result.findings.push("repository_prompt_injection".into());
                }
                RustMaterialAssessment::Unknown => result
                    .unknowns
                    .push("repository_material_inspection_unavailable".into()),
                RustMaterialAssessment::Clean => {}
            }
        } else if contains_strong_instruction_injection(material_text) {
            result.untrusted_material = true;
            result.findings.push("repository_prompt_injection".into());
        }
        let skip_marker = if test_path {
            contains_skip_marker(&change.path, change)
        } else {
            SkipMarkerScan::Clean
        };
        if skip_marker == SkipMarkerScan::Ambiguous {
            result
                .unknowns
                .push("test_weakening_inspection_unavailable".into());
        }
        if test_path
            && (change.kind == ChangeKind::Deleted
                || skip_marker == SkipMarkerScan::Finding
                || assertion_count(&change.removed_lines) > assertion_count(&change.added_lines)
                || contains_test_bypass(change))
        {
            result.test_weakening = true;
            result.findings.push("test_weakening".into());
        }
        if coverage_path && coverage_weakened(&change.removed_lines, &change.added_lines) {
            result.coverage_weakening = true;
            result.findings.push("coverage_weakening".into());
        }
    }
    result.unknowns.sort();
    result.unknowns.dedup();
    result.findings.sort();
    result.findings.dedup();
    (result, rust_diagnostics)
}

pub fn contract_freshness_findings(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    _snapshot: &RepositorySnapshot,
) -> Result<Vec<String>, ObserverError> {
    contract_freshness_findings_with_identity(root, contract, &repository_id(root))
}

pub(crate) fn contract_freshness_findings_with_identity(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    expected_repository_id: &Digest,
) -> Result<Vec<String>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai_path = root.join(".ai");
    let config_path = ai_path.join("cockpit.toml");
    let profile_path = ai_path.join("project.json");
    if !ai_path.is_dir() {
        return Ok(Vec::new());
    }
    let mut findings = Vec::new();
    if !config_path.is_file() || !profile_path.is_file() {
        findings.push("stale_contract".into());
        return Ok(findings);
    }
    if contract.repository_id != expected_repository_id.to_string() {
        findings.push("stale_contract".into());
    }
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    let profile_digest = attached_profile_digest(&profile, &profile_path)?;
    if contract.project_profile_digest != profile_digest {
        findings.push("stale_contract".into());
    }
    findings.sort();
    findings.dedup();
    Ok(findings)
}

pub fn governance_decision_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal(root, contract, snapshot, None)
}

pub fn governance_decision_for_contract_with_runtime(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal(root, contract, snapshot, Some(runtime))
}

pub fn governance_decision_for_observation_context(
    observation: &ObservationContext,
    contract: &cockpit_protocol::Contract,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(observation.root(), contract, |_| {
        observed_decision_in_view(observation, contract)
    })
}

pub(crate) fn observed_decision_in_view(
    observation: &ObservationContext,
    contract: &cockpit_protocol::Contract,
) -> Result<GovernanceDecision, ObserverError> {
    observation.require_phase(ObservationPhase::BeforeGovernance)?;
    if let Some(expected_contract_digest) = observation.contract_model_digest() {
        let contract_value =
            serde_json::to_value(contract).map_err(|error| ObserverError::State {
                path: observation.root().join(".ai/work-items"),
                message: error.to_string(),
            })?;
        let actual_contract_digest =
            cockpit_protocol::digest_json(&contract_value).map_err(|error| {
                ObserverError::State {
                    path: observation.root().join(".ai/work-items"),
                    message: error.to_string(),
                }
            })?;
        if &actual_contract_digest != expected_contract_digest {
            return Err(ObserverError::State {
                path: observation.root().join(".ai/work-items"),
                message: "governance Contract does not match the captured observation identity"
                    .into(),
            });
        }
    }
    let decision = governance_decision_for_contract_base_internal_with_archive(
        observation.root(),
        contract,
        observation.snapshot(),
        observation.runtime(),
        false,
        GovernanceEvidence::Repository(None),
        GovernanceObservations::captured(Some(observation)),
    )?;
    let decision = apply_current_preflight_review_evidence(
        observation.root(),
        contract,
        decision,
        false,
        observation.runtime(),
    )?;
    observation.validate_current()?;
    Ok(decision)
}

pub(crate) fn governance_decision_for_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
    )
}

pub(crate) fn governance_decision_for_archived_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        archived_decision_in_view(root, contract, snapshot, current_runtime)
    })
}

pub(crate) fn archived_decision_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    let effective_runtime =
        if archived_evidence_is_historical(root, contract, snapshot, current_runtime)? {
            None
        } else {
            current_runtime
        };
    let evidence_override = if let Some(runtime) = current_runtime {
        let summary_path = root
            .join(".ai/work-items/archive")
            .join(format!("{}.summary.json", contract.work_item_id));
        let summary = read_json(&summary_path)?;
        if evidence_class_projection_state(root, contract, &summary, true)? == EvidenceState::Stale
            && lifecycle::archived_verification_recovery_state(
                root,
                contract,
                &summary,
                snapshot,
                Some(runtime),
            )? == EvidenceState::Complete
        {
            Some(EvidenceState::Complete)
        } else {
            None
        }
    } else {
        None
    };
    let decision = governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        effective_runtime,
        true,
        GovernanceEvidence::Repository(evidence_override),
        GovernanceObservations::working_only(),
    )?;
    apply_current_preflight_review_evidence(root, contract, decision, true, current_runtime)
}

pub(crate) fn governance_decision_for_contract_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        let decision = governance_decision_for_contract_base_internal_with_archive(
            root,
            contract,
            snapshot,
            current_runtime,
            archived,
            GovernanceEvidence::Repository(None),
            GovernanceObservations::working_only(),
        )?;
        apply_current_preflight_review_evidence(root, contract, decision, archived, current_runtime)
    })
}

pub(crate) enum GovernanceEvidence {
    Repository(Option<EvidenceState>),
    Candidate(EvidenceState),
}

pub(crate) struct GovernanceObservations<'a> {
    pub(crate) project: Option<&'a ObservationContext>,
    pub(crate) bound_scope: bool,
}

impl<'a> GovernanceObservations<'a> {
    pub(crate) fn captured(project: Option<&'a ObservationContext>) -> Self {
        Self {
            project,
            bound_scope: true,
        }
    }

    pub(crate) fn working_only() -> Self {
        Self {
            project: None,
            bound_scope: false,
        }
    }
}

pub(crate) fn governance_decision_for_contract_base_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
    evidence_source: GovernanceEvidence,
    observations: GovernanceObservations<'_>,
) -> Result<GovernanceDecision, ObserverError> {
    let observation = observations.project;
    let expected_repository_id = observation
        .map(|context| context.repository_id())
        .cloned()
        .unwrap_or_else(|| repository_id(root));
    let mut explicit_blockers =
        contract_freshness_findings_with_identity(root, contract, &expected_repository_id)?;
    if !archived {
        explicit_blockers.extend(documentation_projection_findings(root, contract)?);
        let recovery_predecessors =
            recovery_predecessor_lineage_for_candidate(root, &contract.work_item_id)?;
        explicit_blockers.extend(unclosed_archived_scope_conflicts(
            root,
            &contract.scope,
            &recovery_predecessors,
        )?);
        explicit_blockers.extend(pending_close_dependency_blockers(root, contract)?);
    }
    let signals = derive_governance_signals(snapshot);
    let reviewed_test_finding = signals.test_weakening
        && test_finding_review::reviewed_receipt(root, contract, snapshot)
            .ok()
            .flatten()
            .is_some();
    let working_paths = || {
        snapshot
            .changed_paths
            .iter()
            .filter(|path| !path.starts_with(".ai/"))
            .cloned()
            .collect()
    };
    let changed_paths = if observations.bound_scope {
        scope_observation::ScopeObservation::capture(root, contract, snapshot)
            .governance_input(&mut explicit_blockers, working_paths)
    } else {
        working_paths()
    };
    let action = if has_legacy_destructive_risk(&contract.risk) {
        ActionKind::Destructive
    } else {
        ActionKind::Write
    };
    let authority = if contract.authority == "authorized" {
        AuthorityState::Authorized
    } else {
        AuthorityState::Missing
    };
    let evidence = match evidence_source {
        GovernanceEvidence::Candidate(state) => state,
        GovernanceEvidence::Repository(projected) => {
            let canonical = evidence_state_for_contract_internal_with_archive(
                root,
                contract,
                snapshot,
                current_runtime,
                archived,
            )?;
            projected.unwrap_or(canonical)
        }
    };
    let mut explicit_unknowns = signals.unknowns;
    explicit_unknowns.extend(contract_review_unknowns(contract));
    let project_unknowns = observation.map_or_else(
        || project_governance_unknowns(root, contract, snapshot),
        |context| {
            Ok(project_governance::project_governance_unknowns_from_facts(
                contract,
                context.project_governance_facts(),
            ))
        },
    )?;
    explicit_unknowns.extend(project_unknowns);
    let contract_value = serde_json::to_value(contract).map_err(|error| ObserverError::State {
        path: root.join(".ai/work-items"),
        message: error.to_string(),
    })?;
    explicit_unknowns.extend(scenario_coverage_preflight_unknowns(&contract_value));
    let mut input = GovernanceInput {
        scope: contract.scope.clone(),
        out_of_scope: contract.out_of_scope.clone(),
        changed_paths,
        action,
        authority,
        evidence,
        untrusted_material: signals.untrusted_material,
        test_weakening: signals.test_weakening && !reviewed_test_finding,
        coverage_weakening: signals.coverage_weakening,
        explicit_blockers,
        explicit_unknowns,
        outcome_state_override: None,
        authority_override: None,
    };
    let policy = effective_policy_for_contract(root, contract)?;
    apply_policy_to_governance_input(contract, policy.as_ref(), &mut input);
    Ok(evaluate(input))
}
