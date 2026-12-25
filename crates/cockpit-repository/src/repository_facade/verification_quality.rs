use super::*;

pub fn evaluate_contract_quality_gate(
    root: &Path,
    contract_path: &Path,
    stage: VerificationStage,
    runner: &str,
    expected_base_revision: Option<&str>,
    runtime: &RuntimeContext,
) -> Result<ContractQualityGateReport, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let candidate = if contract_path.is_absolute() {
        contract_path.to_path_buf()
    } else {
        root.join(contract_path)
    };
    let metadata = fs::symlink_metadata(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(ObserverError::State {
            path: candidate,
            message: "Contract path must be a regular non-symlink file".into(),
        });
    }
    let contract_path = fs::canonicalize(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    contract_path
        .strip_prefix(&root)
        .map_err(|_| ObserverError::State {
            path: contract_path.clone(),
            message: "Contract path escapes repository".into(),
        })?;
    let contract_document = read_contract_document(&contract_path)?;
    let contract = contract_document.contract;
    let effective_resource_context =
        effective_resource_context(&root, &contract.work_item_id, &contract)?;
    if contract.work_item_id.trim().is_empty() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "Contract workItemId is required for the CI gate".into(),
        });
    }
    let expected_repository_id = repository_id(&root);
    if contract.repository_id != expected_repository_id.to_string() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "Contract repositoryId does not match the repository context".into(),
        });
    }
    let archive_dir = root.join(".ai/work-items/archive");
    let archived_contract = contract_path.parent() == Some(archive_dir.as_path());
    if archived_contract {
        if stage != VerificationStage::PullRequest {
            return Err(ObserverError::State {
                path: contract_path.clone(),
                message: "archived Contract quality gate is restricted to pull-request stage"
                    .into(),
            });
        }
        if effective_resource_context.is_none() {
            return Err(ObserverError::State {
                path: contract_path.clone(),
                message: "archived Contract quality gate requires an external resource context"
                    .into(),
            });
        }
        let active_contract = root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", contract.work_item_id));
        if fs::symlink_metadata(&active_contract).is_ok() {
            return Err(ObserverError::State {
                path: active_contract,
                message: "active and archived Contract identities collide".into(),
            });
        }
        let archive_manifest = archive_dir.join(format!("{}.archive.json", contract.work_item_id));
        if !is_regular_non_symlink(&archive_manifest)? {
            return Err(ObserverError::State {
                path: archive_manifest,
                message: "archived Contract requires a regular archive manifest".into(),
            });
        }
        let manifest = read_json(&archive_manifest)?;
        verify_archive_manifest(&root, &contract.work_item_id, &manifest)?;
    }
    let comparison_base_revision = expected_base_revision
        .map(str::to_owned)
        .unwrap_or_else(|| contract.base_revision.clone());
    let comparison_selector = format!("{comparison_base_revision}^{{commit}}");
    if !valid_git_object_id(&comparison_base_revision)
        || git_text(
            &root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                comparison_selector.as_str(),
            ],
        )
        .is_none()
    {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "CI comparison baseRevision is not a valid repository commit".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git
        .snapshot_against(&comparison_base_revision)
        .map_err(|error| ObserverError::State {
            path: root.clone(),
            message: format!("capture CI comparison diff: {error}"),
        })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let current_snapshot_digest = snapshot_digest(&snapshot)?;
    let current_contract_digest = contract_document.digest;
    let contract_file_digest = contract_document.file_digest;
    let route = if archived_contract {
        resolve_verification_route_for_contract(
            &root,
            &contract_path,
            &contract,
            stage,
            runner,
            &snapshot,
        )?
    } else {
        resolve_verification_route(&root, &contract.work_item_id, stage, runner, &snapshot)?
    };
    let contract_blockers = contract_freshness_findings(&root, &contract, &snapshot)?;
    let mut decision = governance_decision_for_pre_execution_quality_gate(
        &root,
        &contract,
        &snapshot,
        stage,
        runtime,
        archived_contract,
    )?;
    decision.blockers.extend(contract_blockers);
    let summary_path = contract_path
        .parent()
        .unwrap_or(&root)
        .join(format!("{}.summary.json", contract.work_item_id));
    let mut projection = match material_review::material_review_gate_projection_with_contract_digest(
        &root,
        &contract,
        &current_contract_digest,
        &summary_path,
    ) {
        Ok(projection) => projection,
        Err(_) => material_review::MaterialReviewGateProjection {
            raw_scanner_unknowns: Vec::new(),
            material_manifest_digest: None,
            review_receipt_digest: None,
            review_assurance: None,
            effective_unknowns: vec!["material_review_projection_unavailable".into()],
            discharged_unknowns: Vec::new(),
            comparison_material: None,
            finding_codes: Vec::new(),
            blocked_by_finding: false,
            projection_unavailable: true,
            review_decision_available: false,
        },
    };
    material_review::preserve_unreviewed_comparison_material_unknowns(&snapshot, &mut projection);
    let projection =
        material_review::apply_material_review_projection_to_decision(projection, &mut decision);
    decision.recompute_state_from_effective_facts();
    let raw_scanner_unknowns = projection.raw_scanner_unknowns;
    let material_manifest_digest = projection.material_manifest_digest;
    let review_receipt_digest = projection.review_receipt_digest;
    let review_assurance = projection.review_assurance;
    let mut blockers = decision.blockers.clone();
    blockers.sort();
    blockers.dedup();
    let mut unknowns = decision.unknowns.clone();
    unknowns.sort();
    unknowns.dedup();
    let mut required_checks = decision.required_checks.clone();
    required_checks.sort();
    required_checks.dedup();
    let decision_state = decision_state_name(decision.state.clone()).to_string();
    let mut report = ContractQualityGateReport {
        schema_version: 1,
        kind: "repository_contract_quality_gate".into(),
        state: if decision.state == DecisionState::Green
            && blockers.is_empty()
            && unknowns.is_empty()
        {
            "passed".into()
        } else {
            "blocked".into()
        },
        repository_id: expected_repository_id,
        work_item_id: contract.work_item_id.clone(),
        contract_digest: current_contract_digest,
        contract_file_digest,
        repository_snapshot_digest: current_snapshot_digest,
        base_revision: contract.base_revision.clone(),
        comparison_base_revision,
        head_revision: snapshot.head.clone(),
        changed_paths: route.affected_paths.clone(),
        stage: stage.as_str().into(),
        runner: runner.into(),
        operation: route.operation.clone(),
        verification_tier: route.actual_tier,
        evidence_assurance: route.actual_assurance,
        dependency_confidence: route.dependency_confidence,
        decision_state,
        blockers,
        unknowns: unknowns.clone(),
        raw_scanner_unknowns,
        material_manifest_digest,
        review_receipt_digest,
        review_assurance,
        effective_unknowns: unknowns,
        required_checks,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        receipt_digest: Digest::sha256_bytes(b"pending"),
    };
    let mut payload = serde_json::to_value(&report).map_err(|error| ObserverError::State {
        path: root.join(".ai/work-items/active"),
        message: error.to_string(),
    })?;
    payload
        .as_object_mut()
        .expect("ContractQualityGateReport serializes as an object")
        .remove("receiptDigest");
    report.receipt_digest =
        cockpit_protocol::digest_json(&payload).map_err(|error| ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: error.to_string(),
        })?;
    Ok(report)
}

#[cfg(test)]
pub(crate) fn comparison_material_is_completely_inspected(
    comparison: &RepositorySnapshot,
    request: &material_review::MaterialReviewRequest,
) -> bool {
    material_review::clean_comparison_is_covered_for_test(comparison, request)
}

pub fn validate_contract_quality_gate_report(
    root: &Path,
    report_path: &Path,
    route_receipt_path: &Path,
) -> Result<ContractQualityGateReport, ObserverError> {
    validate_contract_quality_gate_report_with_digest(root, report_path, route_receipt_path)
        .map(|(report, _)| report)
}

pub fn validate_contract_quality_gate_report_with_digest(
    root: &Path,
    report_path: &Path,
    route_receipt_path: &Path,
) -> Result<(ContractQualityGateReport, Digest), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let report_path = quality_gate_bound_file(&root, report_path, "Contract gate report")?;
    let route_receipt_path =
        quality_gate_bound_file(&root, route_receipt_path, "Contract route receipt")?;
    let report_bytes =
        read_governance_bytes(&report_path).map_err(|source| ObserverError::Read {
            path: report_path.clone(),
            source,
        })?;
    let report_value = parse_governance_json(&report_path, &report_bytes)?;
    let report: ContractQualityGateReport =
        serde_json::from_value(report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("invalid Contract gate report: {error}"),
        })?;

    if report.schema_version != 1 {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report schemaVersion is invalid".into(),
        });
    }
    if report.kind != "repository_contract_quality_gate" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report kind is invalid".into(),
        });
    }
    if report.state != "passed" || report.decision_state != "green" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate did not produce a green passing decision".into(),
        });
    }
    for (label, digest) in [
        ("repositoryId", &report.repository_id),
        ("receiptDigest", &report.receipt_digest),
    ] {
        if digest.as_str().parse::<Digest>().is_err() {
            return Err(ObserverError::State {
                path: report_path.clone(),
                message: format!("Contract gate {label} is invalid"),
            });
        }
    }
    let expected_repository_id =
        stored_repository_id(&root).ok_or_else(|| ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "Contract gate repositoryId requires an attached repository config".into(),
        })?;
    if report.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "Contract gate repositoryId is not bound to repository config".into(),
        });
    }

    let route = read_json(&route_receipt_path)?;
    use cockpit_verification::gate_plan::{
        GATE_PLAN_SCHEMA_VERSION, GatePlan, IMPACT_GATE_PLAN_SCHEMA_VERSION,
    };
    let schema = route
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64);
    if !matches!(schema, Some(version) if version == u64::from(GATE_PLAN_SCHEMA_VERSION) || version == u64::from(IMPACT_GATE_PLAN_SCHEMA_VERSION))
        || route.get("kind") != Some(&serde_json::json!("repository_quality_route"))
    {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt schema or kind is invalid".into(),
        });
    }
    if schema == Some(u64::from(IMPACT_GATE_PLAN_SCHEMA_VERSION)) {
        let current: GatePlan =
            serde_json::from_value(route.clone()).map_err(|error| ObserverError::State {
                path: route_receipt_path.clone(),
                message: format!("invalid impact Contract route receipt: {error}"),
            })?;
        current
            .validate_receipt_digest()
            .map_err(|error| ObserverError::State {
                path: route_receipt_path.clone(),
                message: format!("impact Contract route receipt digest is invalid: {error:?}"),
            })?;
    }
    let contract_path_value = route
        .get("contractPath")
        .and_then(serde_json::Value::as_str);
    let Some(contract_path_value) = contract_path_value.filter(|value| !value.is_empty()) else {
        return Err(ObserverError::State {
            path: route_receipt_path,
            message: "Contract gate report requires the route Contract".into(),
        });
    };
    let contract_path =
        quality_gate_bound_file(&root, Path::new(contract_path_value), "route Contract")?;
    let contract = read_contract(&contract_path)?;
    let expected_work_item_id = contract_path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".contract.json"))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract filename must end with .contract.json".into(),
        })?;
    if contract.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract workItemId does not match its filename".into(),
        });
    }
    if contract.repository_id != expected_repository_id.to_string() {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract repositoryId does not match repository config".into(),
        });
    }
    if report.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate workItemId does not match route Contract".into(),
        });
    }
    let contract_file_digest =
        Digest::sha256_bytes(&read_governance_bytes(&contract_path).map_err(|source| {
            ObserverError::Read {
                path: contract_path.clone(),
                source,
            }
        })?);
    if report.contract_file_digest != contract_file_digest {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate file digest does not match route Contract".into(),
        });
    }
    let route_contract_digest = route
        .get("contractDigest")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt contractDigest is required".into(),
        })?;
    if route_contract_digest != report.contract_file_digest.as_str() {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt contractDigest does not match route Contract".into(),
        });
    }
    let expected_contract_digest = contract_digest(&contract_path)?;
    if report.contract_digest != expected_contract_digest {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate contractDigest does not match route Contract".into(),
        });
    }
    if report.base_revision != contract.base_revision {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate baseRevision does not match route Contract baseline".into(),
        });
    }
    let route_base_revision = route
        .get("baseRevision")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt baseRevision is required".into(),
        })?;
    if report.comparison_base_revision != route_base_revision {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract gate comparisonBaseRevision does not match route receipt".into(),
        });
    }
    let route_stage = route
        .get("stage")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt stage is required".into(),
        })?;
    let expected_stage = if route_stage == "pull_request" {
        "pr"
    } else {
        route_stage
    };
    if report.stage != expected_stage || report.runner != "hosted" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate stage or runner does not match CI route".into(),
        });
    }
    if !report.blockers.is_empty() || !report.unknowns.is_empty() {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "green Contract gate cannot contain blockers or unknowns".into(),
        });
    }
    let mut report_payload =
        serde_json::to_value(&report).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("cannot encode Contract gate report: {error}"),
        })?;
    report_payload
        .as_object_mut()
        .expect("typed Contract gate report serializes as an object")
        .remove("receiptDigest");
    let canonical_receipt_digest =
        cockpit_protocol::digest_json(&report_payload).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("cannot digest Contract gate report: {error}"),
        })?;
    if report.receipt_digest != canonical_receipt_digest {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report receiptDigest does not match canonical content".into(),
        });
    }
    let verification_stage =
        VerificationStage::parse(expected_stage).map_err(|error| ObserverError::State {
            path: route_receipt_path.clone(),
            message: error,
        })?;
    let validation_runtime = RuntimeContext {
        runtime_version: report.runtime_version.clone(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: report.runtime_digest.clone(),
    };
    let recomputed = evaluate_contract_quality_gate(
        &root,
        &contract_path,
        verification_stage,
        "hosted",
        Some(&report.comparison_base_revision),
        &validation_runtime,
    )?;
    if recomputed != report {
        return Err(ObserverError::State {
            path: report_path,
            message: "Contract gate report does not match freshly recomputed canonical material projection".into(),
        });
    }
    Ok((report, Digest::sha256_bytes(&report_bytes)))
}

pub(crate) fn quality_gate_bound_file(
    root: &Path,
    path: &Path,
    label: &str,
) -> Result<PathBuf, ObserverError> {
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let metadata = fs::symlink_metadata(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(ObserverError::State {
            path: candidate,
            message: format!("{label} must be a regular non-symlink file"),
        });
    }
    let canonical = fs::canonicalize(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if canonical.strip_prefix(root).is_err() {
        return Err(ObserverError::State {
            path: canonical,
            message: format!("{label} escapes repository"),
        });
    }
    Ok(canonical)
}

pub(crate) fn governance_decision_for_pre_execution_quality_gate(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    stage: VerificationStage,
    _runtime: &RuntimeContext,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        quality_gate_decision_in_view(root, contract, snapshot, stage, archived)
    })
}

pub(crate) fn quality_gate_decision_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    stage: VerificationStage,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    let pre_execution_evidence = match stage {
        VerificationStage::Task
        | VerificationStage::PreCi
        | VerificationStage::PullRequest
        | VerificationStage::Merge
        | VerificationStage::Release => {
            pre_execution_quality_state(root, contract, snapshot, None, archived)?
        }
    };
    let decision = governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        None,
        archived,
        GovernanceEvidence::Repository(Some(pre_execution_evidence)),
        if archived {
            GovernanceObservations::working_only()
        } else {
            GovernanceObservations::captured(None)
        },
    )?;
    apply_current_preflight_review_evidence(root, contract, decision, archived, None)
}

#[derive(Clone, Copy)]
pub(crate) enum VerificationEvidenceSource<'a> {
    Canonical,
    Candidate(&'a serde_json::Value),
}

pub(crate) fn pre_execution_quality_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    pre_execution_quality_state_with_source(
        root,
        contract,
        snapshot,
        current_runtime,
        archived,
        VerificationEvidenceSource::Canonical,
    )
}

pub(crate) fn is_verification_evidence_class(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "verification" | "verification_receipt" | "verification-receipt"
    )
}

pub(crate) fn pre_execution_quality_state_with_source(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
    source: VerificationEvidenceSource<'_>,
) -> Result<EvidenceState, ObserverError> {
    let requires_verification = contract
        .required_evidence_classes
        .iter()
        .any(|class| is_verification_evidence_class(class));
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let state = match source {
        VerificationEvidenceSource::Canonical
            if requires_verification || fs::symlink_metadata(&evidence_path).is_ok() =>
        {
            verification_evidence_state(root, contract, snapshot, archived, current_runtime)?
        }
        VerificationEvidenceSource::Canonical => EvidenceState::Complete,
        VerificationEvidenceSource::Candidate(value) => verification_evidence_state_from_value(
            root,
            contract,
            snapshot,
            archived,
            current_runtime,
            value.clone(),
        )?,
    };
    if state != EvidenceState::Complete {
        return Ok(state);
    }
    if contract
        .evidence_class_stages()
        .map_err(|message| ObserverError::State {
            path: root.into(),
            message,
        })?
        .is_some()
    {
        let summary_path = root
            .join(".ai/work-items")
            .join(if archived { "archive" } else { "active" })
            .join(format!("{}.summary.json", contract.work_item_id));
        return evidence_class_projection_state_at(
            root,
            contract,
            &read_json(&summary_path)?,
            archived,
            cockpit_protocol::EvidenceClassStage::Verification,
        );
    }
    Ok(EvidenceState::Complete)
}

pub(crate) fn governance_decision_for_pre_execution_boundary(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    observation: Option<&ObservationContext>,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        governance_decision_with_verification_source(
            root,
            contract,
            snapshot,
            current_runtime,
            observation,
            VerificationEvidenceSource::Canonical,
        )
    })
}

pub(crate) fn governance_decision_with_verification_source(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    observation: Option<&ObservationContext>,
    source: VerificationEvidenceSource<'_>,
) -> Result<GovernanceDecision, ObserverError> {
    let evidence = pre_execution_quality_state_with_source(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
        source,
    )?;
    governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
        match source {
            VerificationEvidenceSource::Canonical => GovernanceEvidence::Repository(Some(evidence)),
            VerificationEvidenceSource::Candidate(_) => GovernanceEvidence::Candidate(evidence),
        },
        GovernanceObservations::captured(observation),
    )
}

pub(crate) fn has_legacy_destructive_risk(risk: &str) -> bool {
    risk.to_ascii_lowercase().contains("destructive")
}

pub fn verification_operation_for_contract_fields<'a>(
    explicit_operation: Option<&'a str>,
    risk: &str,
) -> &'a str {
    explicit_operation.unwrap_or_else(|| {
        if has_legacy_destructive_risk(risk) {
            "production_destructive"
        } else {
            "modify_source"
        }
    })
}

pub fn verification_operation_for_contract(contract: &cockpit_protocol::Contract) -> &str {
    verification_operation_for_contract_fields(contract.operation.as_deref(), &contract.risk)
}

pub(crate) fn contract_policy_rule<'a>(
    contract: &Contract,
    policy: &'a GovernancePolicy,
) -> Option<&'a cockpit_protocol::PolicyRule> {
    let operation = verification_operation_for_contract(contract);
    policy.rules.iter().find(|rule| rule.operation == operation)
}

pub(crate) fn apply_policy_to_governance_input(
    contract: &Contract,
    policy: Option<&GovernancePolicy>,
    input: &mut GovernanceInput,
) {
    let Some(policy) = policy else {
        return;
    };
    let Some(rule) = contract_policy_rule(contract, policy) else {
        return;
    };
    if rule
        .required_evidence
        .iter()
        .any(|required| !contract.required_evidence_classes.contains(required))
    {
        input
            .explicit_unknowns
            .push("policy_required_evidence_missing".into());
    }
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => {}
        ApprovalMode::SingleAuthorizedHuman => {
            if input.authority != AuthorityState::Authorized {
                input
                    .explicit_unknowns
                    .push("human_authority_missing".into());
            }
        }
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            input
                .explicit_unknowns
                .push("policy_approval_receipt_missing".into());
        }
    }
}

pub fn require_policy_for_verification(
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let Some(policy) = effective_policy_for_contract(&root, &contract)? else {
        return Ok(());
    };
    let Some(rule) = contract_policy_rule(&contract, &policy) else {
        return Ok(());
    };
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => Ok(()),
        ApprovalMode::SingleAuthorizedHuman if contract.authority == "authorized" => Ok(()),
        ApprovalMode::SingleAuthorizedHuman => Err(ObserverError::State {
            path: contract_path,
            message: "policy requires an authorized human before verification".into(),
        }),
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            Err(ObserverError::State {
                path: contract_path,
                message: format!(
                    "policy approval mode {:?} requires an external approval receipt",
                    rule.approval_mode
                ),
            })
        }
    }
}

pub fn require_verification_preconditions(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<(), ObserverError> {
    require_verification_preconditions_with_caller(root, work_item_id, runtime, snapshot, None)
}

pub fn require_verification_preconditions_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let admission = action_admission::require_current_action_admission_with_caller(
        root,
        work_item_id,
        "run_verification",
        runtime,
        caller,
    );
    let preconditions = check_verification_preconditions(root, work_item_id, runtime, snapshot);
    match (admission, preconditions) {
        (Ok(_), Ok(())) => Ok(()),
        (Err(admission_error), Ok(())) => Err(admission_error),
        (Err(admission_error), Err(precondition_error)) => Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: format!(
                "{admission_error}; additional verification precondition: {precondition_error}"
            ),
        }),
        (Ok(admitted), Err(precondition_error)) => Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: format!(
                "current action admission allowed nextAction={:?} with admissionDigest={}, but verification precondition rejected: {precondition_error}",
                admitted.recommended_action, admitted.admission_digest,
            ),
        }),
    }
}

pub fn require_serial_work_item_verification(
    root: &Path,
    work_item_id: &str,
    workers: usize,
) -> Result<(), ObserverError> {
    if workers <= 1 {
        return Ok(());
    }
    validate_work_item_id(work_item_id)?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    Err(ObserverError::State {
        path: contract_path,
        message: "parallel Work Item verification is not admitted: the Runtime cannot bind per-node dependency readiness and isolated output paths; use --workers 1 or independent CI jobs with separate workspaces".into(),
    })
}

pub(crate) fn check_verification_preconditions(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<(), ObserverError> {
    check_verification_preconditions_with_projected_digest(
        root,
        work_item_id,
        runtime,
        snapshot,
        None,
    )
}

pub(crate) fn check_verification_preconditions_with_projected_digest(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    projected_snapshot_digest: Option<&Digest>,
) -> Result<(), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    require_policy_for_verification(&root, work_item_id)?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let contract_value = read_json(&contract_path)?;
    let contract = read_contract(&contract_path)?;
    let documentation_findings = documentation_projection_findings(&root, &contract)?;
    if !documentation_findings.is_empty() {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: format!(
                "verification preconditions are blocked: {}",
                documentation_findings.join(", ")
            ),
        });
    }
    let summary = read_json(&summary_path)?;
    if !matches!(
        summary["state"].as_str().and_then(SummaryState::from_wire),
        Some(SummaryState::Checkpointed | SummaryState::FinishReady)
    ) || summary["checkpointCount"] != serde_json::json!(1)
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "verification requires exactly one completed checkpoint and an active lifecycle state".into(),
        });
    }
    let recovery_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    if recovery_pending {
        lifecycle::require_current_retry_recovery_binding(
            &root,
            work_item_id,
            &summary,
            Some(runtime),
        )?;
    }
    let current_snapshot_digest = match projected_snapshot_digest {
        Some(digest) => digest.to_string(),
        None => snapshot_digest(snapshot)?.to_string(),
    };
    if summary["preflightRepositorySnapshotDigest"]
        .as_str()
        .is_none_or(|value| value != current_snapshot_digest)
        && !recovery_pending
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: "verification requires a preflight result for the current repository snapshot"
                .into(),
        });
    }
    let current_contract_digest = contract_digest(&contract_path)?.to_string();
    if summary["preflightContractDigest"]
        .as_str()
        .is_none_or(|value| value != current_contract_digest)
        && !recovery_pending
    {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "verification requires a preflight result for the current Contract".into(),
        });
    }
    let amendment_pending = summary
        .get("verificationInvalidatedByContractAmendment")
        .is_some();
    if !recovery_pending && !amendment_pending {
        let evidence_path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        if let Some(policy_value) = summary.get("taskOutcomeProjectionPolicy")
            && evidence_path.is_file()
            && let Ok(policy) = serde_json::from_value::<
                cockpit_protocol::TaskOutcomeProjectionPolicy,
            >(policy_value.clone())
            && let Ok(prior) = read_json(&evidence_path)
            && policy.repository_id == repository_id(&root).to_string()
            && policy.work_item_id == work_item_id
            && policy.contract_digest.to_string() == current_contract_digest
            && prior["repositorySnapshotDigest"] == policy.source_snapshot_digest.to_string()
            && prior["runtimeDigest"] == policy.producer_runtime_digest.to_string()
            && prior["runtimeVersion"] == policy.producer_runtime_version
            && policy.source_snapshot_digest.to_string() != current_snapshot_digest
            && policy.producer_runtime_digest != runtime.runtime_digest
            && policy.producer_runtime_version == runtime.runtime_version
        {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "source and Runtime identity both changed since the retained Task Outcome policy; use the native retry before verification execution".into(),
            });
        }
    }
    require_contract_amendment_policy_review(&root, work_item_id, &contract_path, runtime)?;
    let preflight_state = summary["preflightState"].as_str().unwrap_or_default();
    if !matches!(preflight_state, "green" | "yellow") && !recovery_pending && !amendment_pending {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "verification requires a recorded non-red preflight result".into(),
        });
    }
    scope_observation::ScopeObservation::capture(&root, &contract, snapshot)
        .require(&root, &contract)?;
    let controls = validate_contract_summary_controls_with_runtime(
        &contract,
        &contract_value,
        &summary,
        runtime,
    );
    let mut controls = controls;
    if !custom_required_evidence_classes(&contract).is_empty() {
        require_verification_custom_evidence(&root, &contract, &summary)?;
        controls
            .unknowns
            .retain(|unknown| unknown != "evidence_classes_repository_context_required");
        controls
            .findings
            .retain(|finding| finding.code != "evidence_classes_repository_context_required");
    }
    let planned_scenarios_are_ready = controls
        .findings
        .iter()
        .all(|finding| finding.code == "required_scenario_unverified")
        && !controls.findings.is_empty()
        && scenario_coverage_preflight_unknowns(&contract_value).is_empty();
    let required_typed_verification_is_ready = !controls.findings.is_empty()
        && controls
            .findings
            .iter()
            .all(|finding| match finding.code.as_str() {
                "required_verification_missing" | "required_scenario_unverified" => true,
                "required_verification_invalidated" => amendment_pending,
                _ => false,
            })
        && controls.unknowns.iter().all(|unknown| {
            unknown == "required_verification_missing"
                || unknown.starts_with("required_verification_missing:")
                || unknown.starts_with("required_scenario_unverified:")
        })
        && scenario_coverage_preflight_unknowns(&contract_value).is_empty();
    if controls.state == "blocked"
        && !planned_scenarios_are_ready
        && !required_typed_verification_is_ready
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: format!(
                "verification preconditions are blocked: {}",
                controls
                    .findings
                    .iter()
                    .map(|item| item.code.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    Ok(())
}

pub(crate) fn require_contract_amendment_policy_review(
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    if contract_amendment::delegated_review_is_current(root, work_item_id, None)?
        && !contract_amendment::delegated_review_is_current(root, work_item_id, Some(runtime))?
    {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "delegated development review Runtime binding changed".into(),
        });
    }
    let current_contract_digest = contract_digest(contract_path)?;
    let evidence = governance_controls::preflight_decision_evidence_state(
        root,
        work_item_id,
        &current_contract_digest,
    );
    if evidence == governance_controls::PreflightDecisionEvidenceState::Corrected {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "preflight_decision_evidence_corrected: run preflight and record a fresh decision before verification".into(),
        });
    }
    if !contract_amendment::has_sensitive_amendment(root, work_item_id)? {
        return Ok(());
    }
    if evidence != governance_controls::PreflightDecisionEvidenceState::Valid {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: "contract_amendment_policy_review_required: verification waits for identity-bound human review of the current amended Contract".into(),
        });
    }
    Ok(())
}
