use super::*;

pub(crate) fn policy_document(
    root: &Path,
) -> Result<Option<GovernancePolicyDocument>, ObserverError> {
    let path = root.join(".ai/policy.json");
    if !path.is_file() {
        return Ok(None);
    }
    let value = read_json(&path)?;
    let document: GovernancePolicyDocument =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid governance policy: {error}"),
        })?;
    if document.schema_version != 1 {
        return Err(ObserverError::State {
            path,
            message: format!(
                "unsupported governance policy schema {}",
                document.schema_version
            ),
        });
    }
    if document.organization.is_none() && document.project.is_none() {
        return Err(ObserverError::State {
            path,
            message: "governance policy must define organization or project policy".into(),
        });
    }
    if document
        .organization
        .as_ref()
        .is_some_and(|policy| !matches!(policy.layer, PolicyLayer::Organization))
        || document
            .project
            .as_ref()
            .is_some_and(|policy| !matches!(policy.layer, PolicyLayer::Project))
    {
        return Err(ObserverError::State {
            path,
            message: "governance policy layer does not match its document slot".into(),
        });
    }
    Ok(Some(document))
}

pub fn effective_policy_for_contract(
    root: &Path,
    contract: &Contract,
) -> Result<Option<GovernancePolicy>, ObserverError> {
    let document = policy_document(root)?;
    let mut layers = Vec::new();
    if let Some(document) = document.as_ref() {
        if let Some(organization) = document.organization.as_ref() {
            layers.push(organization);
        }
        if let Some(project) = document.project.as_ref() {
            layers.push(project);
        }
    }
    if let Some(work_item) = contract.governance_policy.as_ref() {
        if !matches!(work_item.layer, PolicyLayer::WorkItem) {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: "Work Item governance policy must use layer=work_item".into(),
            });
        }
        layers.push(work_item);
    }
    if layers.is_empty() {
        return Ok(None);
    }
    merge_policy_layers(&layers)
        .map(Some)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })
}

pub fn resolve_verification_route(
    root: &Path,
    work_item_id: &str,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    resolve_verification_route_for_contract(
        &root,
        &contract_path,
        &contract,
        stage,
        runner,
        snapshot,
    )
}

pub fn resolve_archived_verification_route(
    root: &Path,
    work_item_id: &str,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if stage != VerificationStage::PullRequest {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/archive"),
            message: "archived verification recovery is restricted to pull-request stage".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if fs::symlink_metadata(&active_contract).is_ok() {
        return Err(ObserverError::State {
            path: active_contract,
            message: "archived verification recovery cannot use an active Contract with the same identity".into(),
        });
    }
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(&root, work_item_id, &manifest)?;
    resolve_verification_route_for_contract(
        &root,
        &contract_path,
        &contract,
        stage,
        runner,
        snapshot,
    )
}

pub(crate) fn resolve_verification_route_for_contract(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    let operation = verification_operation_for_contract(contract).to_owned();
    let base_revision = if stage.requires_base_revision() {
        if !valid_git_object_id(&contract.base_revision) {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: format!(
                    "verification stage {} requires a valid Contract baseRevision",
                    stage.as_str()
                ),
            });
        }
        Some(contract.base_revision.clone())
    } else {
        valid_git_object_id(&contract.base_revision).then(|| contract.base_revision.clone())
    };
    let policy_plan = if let Some(policy) = effective_policy_for_contract(root, contract)? {
        let has_requirement = policy
            .rules
            .iter()
            .find(|rule| rule.operation == operation)
            .and_then(|rule| rule.verification_requirement.as_ref())
            .is_some();
        if has_requirement {
            Some(
                cockpit_verification::plan_policy_requirement(
                    &cockpit_verification::PolicyPlannerInput {
                        operation: operation.clone(),
                        stage: stage.as_str().into(),
                        protected_gate: None,
                        policies: vec![policy],
                    },
                )
                .map_err(|error| ObserverError::State {
                    path: root.join(".ai/policy.json"),
                    message: error.to_string(),
                })?,
            )
        } else {
            None
        }
    } else {
        None
    };
    if let Some(plan) = policy_plan.as_ref() {
        let coverage = contract
            .scenario_coverage
            .as_ref()
            .and_then(|value| cockpit_protocol::validate_scenario_coverage_projection(value).ok())
            .unwrap_or_default();
        let scenarios = coverage
            .iter()
            .map(|entry| entry.scenario.clone())
            .collect::<Vec<_>>();
        let required_scenarios = coverage
            .iter()
            .filter(|entry| entry.required)
            .map(|entry| entry.scenario.clone())
            .collect::<Vec<_>>();
        let intent = if contract.intent.is_empty() {
            String::new()
        } else {
            "contract-intent-present".into()
        };
        cockpit_verification::bind_intent_scenario_route(
            &cockpit_verification::IntentScenarioRouteInput {
                intent,
                scenarios,
                required_scenarios,
                operation: operation.clone(),
                stage: stage.as_str().into(),
                high_risk: contract.risk.to_ascii_lowercase().contains("high"),
                policy_plan: plan.clone(),
            },
        )
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!("intent/scenario verification route is not bound: {error}"),
        })?;
    }
    let actual_tier = match stage {
        VerificationStage::Task => VerificationTier::T0,
        VerificationStage::PreCi => VerificationTier::T1,
        VerificationStage::PullRequest | VerificationStage::Merge | VerificationStage::Release => {
            VerificationTier::T2
        }
    };
    let actual_assurance = if runner == "hosted" {
        EvidenceAssurance::ProviderVerified
    } else {
        EvidenceAssurance::RepositoryVerified
    };
    if let Some(plan) = &policy_plan
        && !plan
            .requirement
            .is_satisfied_by(actual_tier, actual_assurance)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!(
                "verification requirement is not satisfied: required tier {:?}/assurance {:?}, actual {:?}/{:?}",
                plan.requirement.required_tier,
                plan.requirement.required_assurance,
                actual_tier,
                actual_assurance
            ),
        });
    }
    let mut affected_paths = snapshot
        .changed_paths
        .iter()
        .map(|path| path.replace('\\', "/"))
        .filter(|path| path != ".ai" && !path.starts_with(".ai/"))
        .collect::<Vec<_>>();
    affected_paths.sort();
    affected_paths.dedup();
    Ok(VerificationRoute {
        work_item_id: contract.work_item_id.clone(),
        operation,
        stage,
        policy_plan,
        actual_tier,
        actual_assurance,
        base_revision,
        affected_paths,
        dependency_confidence: cockpit_verification::DependencyConfidence::Unknown,
    })
}
