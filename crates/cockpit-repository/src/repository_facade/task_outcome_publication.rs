use super::*;

pub(crate) fn task_outcome_markdown(report: &TaskOutcomeReport) -> String {
    task_outcome_markdown_with_usage(report, true)
}

pub(crate) fn task_outcome_markdown_legacy_v1(report: &TaskOutcomeReport) -> String {
    task_outcome_markdown_with_usage(report, false)
}

pub(crate) fn task_outcome_markdown_legacy_for_runtime(
    report: &TaskOutcomeReport,
    fixed_runtime_version: &str,
) -> Result<String, String> {
    let mut markdown = task_outcome_markdown_legacy_v1(report);
    match fixed_runtime_version {
        "0.2.85" | "0.2.87" | "0.2.89" | "0.2.90" | "0.2.91" | "0.2.99" | "0.2.100" => {
            markdown.push('\n');
        }
        "1.0.0" | "1.0.1" => {}
        _ => {
            return Err(
                "legacy Task Outcome producer Runtime has no supported Markdown renderer".into(),
            );
        }
    }
    Ok(markdown)
}

pub(crate) fn task_outcome_markdown_with_usage(
    report: &TaskOutcomeReport,
    include_usage: bool,
) -> String {
    let mut output = format!(
        "# Task Outcome Report\n\n- Work Item: `{}`\n- Status: `{}`\n- Human status color: `{}`\n\n",
        report.work_item_id,
        outcome_state_name(&report.status),
        serde_json::to_string(&report.human_status_color)
            .unwrap_or_else(|_| "unknown".into())
            .trim_matches('"')
    );
    let sections = [
        ("Outcome summary", &report.sections.outcome_summary),
        ("Task overview", &report.sections.task_overview),
        ("Delivered changes", &report.sections.delivered_changes),
        ("Findings", &report.sections.findings),
        ("Risks", &report.sections.risks),
        ("Warnings", &report.sections.warnings),
        ("Limitations", &report.sections.limitations),
        ("Interventions", &report.sections.interventions),
        ("Forced stops", &report.sections.forced_stops),
        ("Resolutions", &report.sections.resolutions),
        (
            "Recurrence prevention",
            &report.sections.recurrence_prevention,
        ),
        ("Avoided impact", &report.sections.avoided_impact),
        ("Residual risks", &report.sections.residual_risks),
        ("Human decisions", &report.sections.human_decisions),
        ("Evidence", &report.sections.evidence),
    ];
    for (title, claims) in sections {
        output.push_str(&format!("## {title}\n\n"));
        if claims.is_empty() {
            output.push_str("- None\n\n");
            continue;
        }
        for claim in claims {
            let provenance = if claim.inference { " (inference)" } else { "" };
            output.push_str(&format!("- {}{}\n", claim.text, provenance));
        }
        output.push('\n');
    }
    if include_usage {
        output.push_str("## Usage\n\n");
        for item in outcome_render::localized_report_usage_items(Some(report), "en") {
            output.push_str(&format!("- {item}\n"));
        }
        output.push('\n');
    }
    if let Some(gate) = &report.failed_gate {
        output.push_str(&format!("## Failed gate\n\n- {gate}\n\n"));
    }
    if let Some(recovery) = &report.recovery_condition {
        output.push_str(&format!("## Recovery condition\n\n- {recovery}\n\n"));
    }
    while output.ends_with('\n') {
        output.pop();
    }
    output.push('\n');
    output
}

pub(crate) fn write_task_outcome_artifacts(
    root: &Path,
    work_item_id: &str,
    report: &TaskOutcomeReport,
    replace_existing: bool,
) -> Result<(Digest, Digest), ObserverError> {
    write_task_outcome_artifacts_with(root, work_item_id, report, replace_existing, None)
}

pub(crate) fn prepare_task_outcome_artifact_bytes(
    error_path: &Path,
    report: &TaskOutcomeReport,
) -> Result<(Vec<u8>, String), ObserverError> {
    let report_value = serde_json::to_value(report).map_err(|error| ObserverError::State {
        path: error_path.to_path_buf(),
        message: error.to_string(),
    })?;
    let report_bytes =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: error_path.to_path_buf(),
            message: error.to_string(),
        })?;
    let markdown = task_outcome_markdown(report);
    Ok((report_bytes, markdown))
}

pub(crate) fn write_task_outcome_artifacts_with(
    root: &Path,
    work_item_id: &str,
    report: &TaskOutcomeReport,
    replace_existing: bool,
    generation: Option<&LifecycleLockGuard>,
) -> Result<(Digest, Digest), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let (report_bytes, markdown) = prepare_task_outcome_artifact_bytes(&active, report)?;
    let json_digest = Digest::sha256_bytes(&report_bytes);
    let markdown_digest = Digest::sha256_bytes(markdown.as_bytes());
    let json_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    for path in [&json_path, &markdown_path] {
        if fs::symlink_metadata(path).is_ok()
            && (!replace_existing || !is_regular_non_symlink(path)?)
        {
            return Err(ObserverError::State {
                path: path.clone(),
                message: "Task Outcome report artifact already exists".into(),
            });
        }
    }
    if let Some(generation) = generation {
        generation.project_verification(&json_path, &report_bytes)?;
        generation.project_verification(&markdown_path, markdown.as_bytes())?;
        return Ok((json_digest, markdown_digest));
    }
    atomic_write(&json_path, &report_bytes)?;
    if let Err(error) = atomic_write(&markdown_path, markdown.as_bytes()) {
        let _ = fs::remove_file(&json_path);
        return Err(error);
    }
    Ok((json_digest, markdown_digest))
}
