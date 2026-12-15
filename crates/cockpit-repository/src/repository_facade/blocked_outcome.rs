use super::*;

pub(crate) fn persist_blocked_lifecycle_outcome(
    root: &Path,
    work_item_id: &str,
    error: &ObserverError,
) -> Result<(), ObserverError> {
    if validate_work_item_id(work_item_id).is_err() {
        return Ok(());
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&contract_path)? {
        return Ok(());
    }
    let contract = read_contract(&contract_path)?;
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let mut summary = if is_regular_non_symlink(&summary_path)? {
        Some(read_json(&summary_path)?)
    } else {
        None
    };
    if summary
        .as_ref()
        .and_then(|value| value["state"].as_str())
        .is_some_and(|state| {
            state == SummaryState::FinishReady.as_str() || matches!(state, "archived" | "closed")
        })
    {
        return Ok(());
    }
    let (failed_gate, recovery_condition) = lifecycle_failure_metadata(error);
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let snapshot = cockpit_git::GitRepository::discover(&root)
        .ok()
        .and_then(|git| git.snapshot().ok());
    let snapshot_digest = snapshot
        .as_ref()
        .and_then(|value| snapshot_digest(value).ok());
    let linked_submission_binding = match error {
        ObserverError::LinkedDeclarationStale {
            contract_digest,
            source_snapshot_digest,
            project_policy_digest,
            ..
        } => Some(crate::project_governance::LinkedSubmissionBinding {
            contract_digest: contract_digest.clone(),
            source_snapshot_digest: source_snapshot_digest.clone(),
            project_policy_digest: project_policy_digest.clone(),
        }),
        _ => None,
    };
    let unknowns = vec!["lifecycle_gate_failed".to_string()];
    let usage_cutoff = usage::now_nanos();
    let task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: summary.as_ref(),
        snapshot_digest,
        state: OutcomeState::Unknown,
        decision_state: DecisionState::Red,
        summary_text: "A lifecycle gate failed; completion is not claimed and the Work Item remains recoverable.",
        unknowns: &unknowns,
        evidence_ref: &evidence_ref,
        failed_gate_override: Some(&failed_gate),
        recovery_condition_override: Some(&recovery_condition),
        historical: false,
        usage_cutoff: Some(&usage_cutoff),
        closed_usage_validation: None,
    })?;
    append_task_outcome_recovery_event(
        &root,
        &contract,
        &failed_gate,
        &recovery_condition,
        if root.join(&evidence_ref).is_file() {
            vec![evidence_ref.clone()]
        } else {
            Vec::new()
        },
    )?;
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if !fs::symlink_metadata(&outcome_path).is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        let outcome_v2 = OutcomeV2 {
            schema_version: 2,
            source_coverage: None,
            worldline_effect: None,
            probe_summary: None,
            repository_id: contract.repository_id.clone(),
            work_item_id: work_item_id.into(),
            state: OutcomeState::Unknown,
            decision_state: Some(DecisionState::Red),
            summary: "A lifecycle gate failed; completion is not claimed and the Work Item remains recoverable.".into(),
            acceptance_results: contract.acceptance_criteria.clone(),
            unknowns,
            evidence_refs: if root.join(&evidence_ref).is_file() {
                vec![evidence_ref.clone()]
            } else {
                Vec::new()
            },
            human_benefit_report: HumanBenefitReport {
                state: OutcomeState::Unknown,
                user_visible_changes: Vec::new(),
                affected_users: Vec::new(),
                unknowns: vec!["user_visible_benefit_not_declared".into()],
                evidence_refs: Vec::new(),
            },
            task_outcome_report: Some(task_report),
            failed_gate: Some(failed_gate.clone()),
            historical_status: None,
            recovery_condition: Some(recovery_condition.clone()),
            recovery_decision: None,
            governance_reasons: Vec::new(),
            finalization: None,
        };
        let mut value =
            serde_json::to_value(outcome_v2).map_err(|serialization| ObserverError::State {
                path: outcome_path.clone(),
                message: serialization.to_string(),
            })?;
        if let Some(binding) = linked_submission_binding {
            value["linkedSubmissionBinding"] = serde_json::json!(binding);
        }
        value["protocolVersion"] = serde_json::json!(1);
        value["workItemId"] = serde_json::json!(work_item_id);
        value["state"] = serde_json::json!("blocked");
        value["verification"] = serde_json::json!({
            "status": "blocked",
            "required": true,
            "evidencePath": evidence_ref,
        });
        atomic_json(&outcome_path, &value)?;
    }
    if let Some(summary) = summary.as_mut() {
        summary["outcomeState"] = "blocked".into();
        summary["failedGate"] = failed_gate.into();
        summary["recoveryCondition"] = recovery_condition.into();
        summary["updatedAt"] = now().into();
        atomic_json(&summary_path, summary)?;
    }
    Ok(())
}

pub(crate) fn lifecycle_failure_metadata(error: &ObserverError) -> (String, String) {
    if let ObserverError::LinkedDeclarationStale {
        declaration,
        reference,
        ..
    } = error
    {
        return (
            "finish.linked_project_declaration".into(),
            format!(
                "Update the reference to {reference:?} in {declaration} within this Work Item, then retry finish."
            ),
        );
    }
    let message = match error {
        ObserverError::State { message, .. } => message.as_str(),
        _ => "",
    };
    if matches!(
        message,
        "finish requires a recorded verification receipt"
            | "verification receipt is not a passed receipt for this work item"
            | "verification receipt is stale for the current repository snapshot"
            | "verification evidence is not a valid current receipt"
            | "finish requires a green preflight result for the current repository snapshot"
    ) || message.starts_with("verification evidence")
    {
        (
            "finish.verification".into(),
            "Record valid current verification evidence, rerun preflight, and retry finish.".into(),
        )
    } else if matches!(
        message,
        "finish requires a green preflight result after verification"
    ) {
        (
            "finish.preflight".into(),
            "Record a fresh non-red preflight result, then retry finish.".into(),
        )
    } else if message.starts_with("Contract/Summary governance controls are blocked:") {
        (
            "finish.governance".into(),
            "Repair the Contract or governance projection, rerun preflight, and retry finish."
                .into(),
        )
    } else if message.starts_with("finish requires a") && message.contains("finalization plan") {
        (
            "finish.finalization".into(),
            "Inspect the finalization plan and resource facts, then retry finish only under the Runtime rules."
                .into(),
        )
    } else {
        (
            "finish.lifecycle".into(),
            "Restore the required lifecycle state and retry finish after fresh checks.".into(),
        )
    }
}

pub(crate) fn finish_bound_usage_requested(contract: &Contract) -> bool {
    contract
        .required_runtime_capabilities
        .iter()
        .any(|capability| capability == cockpit_protocol::FINISH_BOUND_USAGE_CAPABILITY)
}

pub(crate) fn task_outcome_policy_version(contract: &Contract) -> u32 {
    if finish_bound_usage_requested(contract) {
        cockpit_protocol::TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION
    } else {
        cockpit_protocol::TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION
    }
}

pub(crate) fn require_outcome_usage_policy(
    policy: &cockpit_protocol::TaskOutcomeProjectionPolicy,
    contract: &Contract,
    path: &Path,
) -> Result<(), ObserverError> {
    if policy.schema_version != task_outcome_policy_version(contract) {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome usage policy differs from the fixed Contract capability".into(),
        });
    }
    Ok(())
}

pub(crate) fn new_task_outcome_projection_policy(
    repository_id: &str,
    work_item_id: &str,
    contract_digest: Digest,
    source_snapshot_digest: Digest,
    producer_runtime_version: &str,
    producer_runtime_digest: Digest,
) -> cockpit_protocol::TaskOutcomeProjectionPolicy {
    cockpit_protocol::TaskOutcomeProjectionPolicy {
        schema_version: cockpit_protocol::TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION,
        repository_id: repository_id.into(),
        work_item_id: work_item_id.into(),
        contract_digest,
        source_snapshot_digest,
        producer_runtime_version: producer_runtime_version.into(),
        producer_runtime_digest,
        json_format: cockpit_protocol::TASK_OUTCOME_JSON_FORMAT.into(),
        json_schema_version: cockpit_protocol::TASK_OUTCOME_JSON_SCHEMA_VERSION,
        markdown_renderer: cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER.into(),
        markdown_renderer_version: cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION,
    }
}

pub(crate) fn validate_task_outcome_projection_policy(
    policy: &cockpit_protocol::TaskOutcomeProjectionPolicy,
    repository_id: &str,
    work_item_id: &str,
    contract_digest: &Digest,
    source_snapshot_digest: &Digest,
) -> Result<(), String> {
    if !matches!(
        policy.schema_version,
        cockpit_protocol::TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION
            | cockpit_protocol::TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION
    ) {
        return Err(format!(
            "unsupported Task Outcome projection policy schema version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.schema_version
        ));
    }
    if policy.markdown_renderer != cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER
        || policy.markdown_renderer_version
            != cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION
    {
        return Err(format!(
            "unsupported Task Outcome Markdown renderer (identifier redacted), version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.markdown_renderer_version
        ));
    }
    if policy.json_format != cockpit_protocol::TASK_OUTCOME_JSON_FORMAT
        || policy.json_schema_version != cockpit_protocol::TASK_OUTCOME_JSON_SCHEMA_VERSION
    {
        return Err(format!(
            "unsupported Task Outcome JSON projection (format identifier redacted), schema version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.json_schema_version
        ));
    }
    if policy.repository_id != repository_id
        || policy.work_item_id != work_item_id
        || policy.contract_digest != *contract_digest
        || policy.source_snapshot_digest != *source_snapshot_digest
        || policy.producer_runtime_version.trim().is_empty()
    {
        return Err("Task Outcome projection policy identity or source binding does not match the fixed predecessor facts".into());
    }
    Ok(())
}

pub(crate) fn task_outcome_projection_mismatch(
    path: &Path,
    material: &str,
    profile: &str,
    expected: &[u8],
    actual: &[u8],
) -> ObserverError {
    let expected_digest = Digest::sha256_bytes(expected);
    let actual_digest = Digest::sha256_bytes(actual);
    let location = if material == "JSON" {
        match (
            serde_json::from_slice::<serde_json::Value>(expected),
            serde_json::from_slice::<serde_json::Value>(actual),
        ) {
            (Ok(expected), Ok(actual)) => first_json_difference(&expected, &actual, ""),
            _ => None,
        }
        .map(|pointer| safe_json_difference_location(&pointer))
        .unwrap_or_else(|| {
            format!(
                "first differing byte {}",
                first_differing_byte(expected, actual)
            )
        })
    } else {
        let offset = first_differing_byte(expected, actual);
        let line = expected[..offset.min(expected.len())]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        format!("first differing Markdown line {line}, byte {offset}")
    };
    let safe_profile = match (material, profile) {
        ("JSON", "ai-cockpit.task-outcome/schema-v1") => profile,
        ("Markdown", "ai-cockpit.task-outcome-markdown/v1") => profile,
        ("Markdown", "ai-cockpit.task-outcome-markdown/v2") => profile,
        ("JSON", _) => "unrecognized JSON projection (identifier redacted)",
        ("Markdown", _) => "unrecognized Markdown projection (identifier redacted)",
        _ => "unrecognized projection (identifier redacted)",
    };
    ObserverError::State {
        path: path.to_path_buf(),
        message: format!(
            "Task Outcome {material} projection ({safe_profile}) differs from its canonical finish bytes; expected {expected_digest}, actual {actual_digest}; {location}. Preserve the original evidence and use a Runtime with an explicit compatible adapter."
        ),
    }
}

pub(crate) fn safe_json_difference_location(pointer: &str) -> String {
    let depth = pointer
        .split('/')
        .skip(1)
        .filter(|segment| !segment.is_empty())
        .count();
    format!("first differing JSON location at nesting depth {depth} (object keys redacted)")
}

pub(crate) fn first_differing_byte(left: &[u8], right: &[u8]) -> usize {
    left.iter()
        .zip(right)
        .position(|(left, right)| left != right)
        .unwrap_or(left.len().min(right.len()))
}

pub(crate) fn first_json_difference(
    expected: &serde_json::Value,
    actual: &serde_json::Value,
    pointer: &str,
) -> Option<String> {
    match (expected, actual) {
        (serde_json::Value::Object(expected), serde_json::Value::Object(actual)) => {
            let keys = expected
                .keys()
                .chain(actual.keys())
                .collect::<BTreeSet<_>>();
            for key in keys {
                let escaped = key.replace('~', "~0").replace('/', "~1");
                let child = format!("{pointer}/{escaped}");
                match (expected.get(key), actual.get(key)) {
                    (Some(left), Some(right)) => {
                        if let Some(pointer) = first_json_difference(left, right, &child) {
                            return Some(pointer);
                        }
                    }
                    _ => return Some(child),
                }
            }
            None
        }
        (serde_json::Value::Array(expected), serde_json::Value::Array(actual)) => {
            for index in 0..expected.len().max(actual.len()) {
                let child = format!("{pointer}/{index}");
                match (expected.get(index), actual.get(index)) {
                    (Some(left), Some(right)) => {
                        if let Some(pointer) = first_json_difference(left, right, &child) {
                            return Some(pointer);
                        }
                    }
                    _ => return Some(child),
                }
            }
            None
        }
        _ if expected == actual => None,
        _ => Some(if pointer.is_empty() {
            "/".into()
        } else {
            pointer.into()
        }),
    }
}
