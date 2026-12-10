use super::*;

pub(crate) struct TaskOutcomeReportInput<'a> {
    pub(crate) root: &'a Path,
    pub(crate) contract_path: &'a Path,
    pub(crate) contract: &'a Contract,
    pub(crate) summary: Option<&'a serde_json::Value>,
    pub(crate) snapshot_digest: Option<Digest>,
    pub(crate) state: OutcomeState,
    pub(crate) decision_state: DecisionState,
    pub(crate) summary_text: &'a str,
    pub(crate) unknowns: &'a [String],
    pub(crate) evidence_ref: &'a str,
    pub(crate) failed_gate_override: Option<&'a str>,
    pub(crate) recovery_condition_override: Option<&'a str>,
    pub(crate) historical: bool,
    pub(crate) usage_cutoff: Option<&'a str>,
    pub(crate) closed_usage_validation:
        Option<&'a Result<usage::ValidatedFrozenUsage, ObserverError>>,
}

pub(crate) fn validated_close_task_report(
    validation: &Result<usage::ValidatedFrozenUsage, ObserverError>,
) -> Option<TaskOutcomeReport> {
    validation
        .as_ref()
        .ok()
        .and_then(|validated| validated.final_report.clone())
}

pub(crate) fn task_outcome_report(
    input: TaskOutcomeReportInput<'_>,
) -> Result<TaskOutcomeReport, ObserverError> {
    let TaskOutcomeReportInput {
        root,
        contract_path,
        contract,
        summary,
        snapshot_digest,
        state,
        decision_state,
        summary_text,
        unknowns,
        evidence_ref,
        failed_gate_override,
        recovery_condition_override,
        historical,
        usage_cutoff,
        closed_usage_validation,
    } = input;
    let contract_ref = repository_relative_path(root, contract_path);
    let summary_ref = contract_path
        .parent()
        .map(|parent| {
            repository_relative_path(
                root,
                &parent.join(format!("{}.summary.json", contract.work_item_id)),
            )
        })
        .unwrap_or_else(|| {
            format!(
                ".ai/work-items/active/{}.summary.json",
                contract.work_item_id
            )
        });
    let evidence_refs = if root.join(evidence_ref).is_file() {
        vec![evidence_ref.to_string()]
    } else {
        Vec::new()
    };
    let mut sections = OutcomeReportSections {
        outcome_summary: vec![report_claim(summary_text, &evidence_refs)],
        task_overview: vec![report_claim(
            if contract.goal.trim().is_empty() {
                "Work Item goal is not declared."
            } else {
                contract.goal.as_str()
            },
            std::slice::from_ref(&contract_ref),
        )],
        forbidden_claims: vec![
            "merge_authorized_without_human_decision".into(),
            "release_published_without_release_evidence".into(),
            "provider_or_enterprise_approval_inferred_from_local_records".into(),
            "user_visible_benefit_invented_from_implementation_facts".into(),
        ],
        evidence: vec![report_claim(evidence_ref, &evidence_refs)],
        ..OutcomeReportSections::default()
    };

    if let Some(summary) = summary {
        let source_paths = summary
            .get("verifiedSourceChangedPaths")
            .and_then(serde_json::Value::as_array);
        if let Some(paths) = source_paths.or_else(|| {
            summary
                .get("changedPaths")
                .and_then(serde_json::Value::as_array)
        }) {
            sections
                .delivered_changes
                .extend(paths.iter().filter_map(|path| {
                    path.as_str().map(|path| {
                        report_claim(
                            if source_paths.is_some() {
                                format!("Observed source path: {path}")
                            } else {
                                format!("Changed path: {path}")
                            },
                            std::slice::from_ref(&summary_ref),
                        )
                    })
                }));
        }
        if sections.delivered_changes.is_empty()
            && summary
                .get("changedPaths")
                .and_then(serde_json::Value::as_array)
                .is_some()
        {
            sections.non_risk_explanations.push(report_claim(
                "No repository paths were observed as changed by the current Summary.",
                std::slice::from_ref(&summary_ref),
            ));
        }
    }

    for unknown in unknowns {
        sections.residual_risks.push(report_claim(
            format!("Remaining unknown: {unknown}"),
            &evidence_refs,
        ));
    }
    sections.warnings.push(report_claim(
        "User-visible benefit is not declared by the Work Item owner.",
        std::slice::from_ref(&contract_ref),
    ));
    if historical {
    } else if matches!(decision_state, DecisionState::Red) {
        sections.forced_stops.push(report_claim(
            "A required evidence or identity control failed; remain stopped.",
            &evidence_refs,
        ));
    } else if matches!(decision_state, DecisionState::Yellow) {
        sections.interventions.push(report_claim(
            "Additional evidence or human input is required before progression.",
            &evidence_refs,
        ));
    }
    if matches!(state, OutcomeState::Verified) {
        sections.resolutions.push(report_claim(
            "The current verification evidence is valid for this repository and Work Item.",
            &evidence_refs,
        ));
    }
    let failed_gate = if historical {
        None
    } else {
        failed_gate_override
            .map(str::to_owned)
            .or_else(|| match decision_state {
                DecisionState::Red => Some("evidence_or_identity_control".into()),
                DecisionState::Yellow => Some("verification_or_human_input".into()),
                DecisionState::Green => None,
            })
    };
    let recovery_condition = if historical {
        None
    } else {
        recovery_condition_override
            .map(str::to_owned)
            .or_else(|| match decision_state {
                DecisionState::Red => Some(
                    "Repair the invalid evidence or identity binding, then rerun verification."
                        .into(),
                ),
                DecisionState::Yellow => Some(
                    "Collect the missing evidence or human input, then rerun preflight/verification."
                        .into(),
                ),
                DecisionState::Green => None,
            })
    };

    let release = release_projection_from_summary(root, summary);
    let cutoff = usage_cutoff
        .or_else(|| summary.and_then(|value| value["updatedAt"].as_str()))
        .or(contract.created_at.as_deref())
        .unwrap_or("1970-01-01T00:00:00Z");
    let closed_usage = if usage_cutoff.is_none() {
        let invalid = || {
            Some(cockpit_protocol::UsageSummary::unknown(
                &contract.work_item_id,
                cutoff.to_owned(),
                "frozen_usage_invalid",
            ))
        };
        match closed_usage_validation {
            Some(Ok(validated)) => validated.usage.clone(),
            Some(Err(_)) => invalid(),
            None => {
                match usage::validate_existing_frozen_usage_snapshots(root, &contract.work_item_id)
                {
                    Ok(usage) => usage,
                    Err(_) => invalid(),
                }
            }
        }
    } else {
        None
    };
    let usage = closed_usage.unwrap_or_else(|| {
        read_work_item_usage(root, &contract.work_item_id, Some(cutoff)).unwrap_or_else(|_| {
            cockpit_protocol::UsageSummary::unknown(
                &contract.work_item_id,
                cutoff.to_owned(),
                "usage_receipts_unavailable",
            )
        })
    });
    Ok(TaskOutcomeReport {
        file_size: summary
            .and_then(|summary| summary.pointer("/lifecycleFacts/finish/fileSize"))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .map(Box::new),
        format: "ai-cockpit.task-outcome".into(),
        schema_version: 1,
        work_item_id: contract.work_item_id.clone(),
        status: state,
        human_status_color: decision_state,
        bindings: OutcomeReportBindings {
            repository_id: contract.repository_id.clone(),
            work_item_id: contract.work_item_id.clone(),
            evidence_refs,
            repository_snapshot_digest: snapshot_digest,
        },
        sections,
        usage: Some(usage),
        release,
        failed_gate,
        recovery_condition,
    })
}
