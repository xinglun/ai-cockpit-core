use super::*;

pub(crate) fn task_outcome_event_path(root: &Path, work_item_id: &str, archived: bool) -> PathBuf {
    let phase = if archived { "archive" } else { "active" };
    root.join(".ai/work-items")
        .join(phase)
        .join(format!("{work_item_id}.events.jsonl"))
}

pub(crate) fn event_detail_is_safe(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    ![
        "api_key",
        "authorization:",
        "bearer ",
        "password=",
        "secret=",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

pub(crate) fn append_task_outcome_recovery_event(
    root: &Path,
    contract: &Contract,
    failed_gate: &str,
    recovery_condition: &str,
    evidence_refs: Vec<String>,
) -> Result<(), ObserverError> {
    let path = task_outcome_event_path(root, &contract.work_item_id, false);
    let mut events = if fs::symlink_metadata(&path).is_ok() {
        validate_task_outcome_events(root, &path, &contract.repository_id, &contract.work_item_id)?
    } else {
        Vec::new()
    };
    let original_len = events.len();
    let detail = format!("Lifecycle gate blocked: {failed_gate}. {recovery_condition}");
    if events
        .iter()
        .any(|event| event.event_type == "blocked" && event.detail == detail)
    {
        return Ok(());
    }
    let timestamp = now();
    let event_id = format!(
        "{}-{}",
        event_id("blocked", &detail, &timestamp),
        events.len()
    );
    events.push(TaskOutcomeEvent {
        schema_version: 1,
        event_id,
        repository_id: contract.repository_id.clone(),
        work_item_id: contract.work_item_id.clone(),
        event_type: "blocked".into(),
        timestamp,
        detail,
        evidence_refs,
        related_event_ids: events
            .last()
            .map(|event| vec![event.event_id.clone()])
            .unwrap_or_default(),
        correction_of: None,
        finding_fingerprint: None,
        projection_binding: None,
    });
    append_task_outcome_event_lines(&path, &events[original_len..])
}

pub(crate) fn validate_task_outcome_events(
    _root: &Path,
    path: &Path,
    expected_repository_id: &str,
    expected_work_item_id: &str,
) -> Result<Vec<TaskOutcomeEvent>, ObserverError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome event stream must be a regular non-symlink file".into(),
        });
    }
    let bytes = read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    validate_task_outcome_events_bytes(path, &bytes, expected_repository_id, expected_work_item_id)
}

pub(crate) fn validate_task_outcome_events_bytes(
    path: &Path,
    bytes: &[u8],
    expected_repository_id: &str,
    expected_work_item_id: &str,
) -> Result<Vec<TaskOutcomeEvent>, ObserverError> {
    let text = std::str::from_utf8(bytes).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: format!("Task Outcome event stream is not valid UTF-8: {error}"),
    })?;
    let mut events = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut finding_fingerprints = BTreeSet::new();
    for (line_number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event: TaskOutcomeEvent =
            serde_json::from_str(line).map_err(|error| ObserverError::State {
                path: path.to_path_buf(),
                message: format!(
                    "invalid Task Outcome event at line {}: {error}",
                    line_number + 1
                ),
            })?;
        let is_finding_or_risk = matches!(event.event_type.as_str(), "finding" | "risk");
        let is_explicit_correction = matches!(
            event.event_type.as_str(),
            "event_corrected" | "event_superseded"
        ) && event.correction_of.is_some();
        let correction_relationship_valid = !matches!(
            event.event_type.as_str(),
            "event_corrected" | "event_superseded"
        ) || event.correction_of.is_some();
        let fingerprint_valid = match event.finding_fingerprint.as_deref() {
            Some(fingerprint) => valid_sha256_digest(fingerprint),
            None => !is_finding_or_risk,
        };
        let fingerprint_is_new = event
            .finding_fingerprint
            .as_ref()
            .is_none_or(|fingerprint| {
                !finding_fingerprints.contains(fingerprint) || is_explicit_correction
            });
        let projection_binding_valid = event.projection_binding.as_ref().is_none_or(|binding| {
            event.event_type == "completed"
                && binding.schema_version == 1
                && valid_sha256_digest(&binding.projection_policy_digest.to_string())
                && valid_sha256_digest(&binding.task_report_json_digest.to_string())
                && valid_sha256_digest(&binding.task_report_markdown_digest.to_string())
        });
        if event.schema_version != 1
            || event.repository_id != expected_repository_id
            || event.work_item_id != expected_work_item_id
            || event.event_id.trim().is_empty()
            || event.event_type.trim().is_empty()
            || event.timestamp.trim().is_empty()
            || event.detail.trim().is_empty()
            || !event_detail_is_safe(&event.detail)
            || ids.contains(&event.event_id)
            || event.related_event_ids.iter().any(|id| !ids.contains(id))
            || event
                .correction_of
                .as_ref()
                .is_some_and(|id| !ids.contains(id))
            || !matches!(
                event.event_type.as_str(),
                "blocked"
                    | "finding"
                    | "risk"
                    | "warning"
                    | "confirmation"
                    | "stop"
                    | "resume"
                    | "resolution"
                    | "risk-accepted"
                    | "check-pass-after-fix"
                    | "prevention"
                    | "completed"
                    | "cancelled"
                    | "recovered"
                    | "event_corrected"
                    | "event_superseded"
            )
            || !fingerprint_valid
            || !fingerprint_is_new
            || !correction_relationship_valid
            || !projection_binding_valid
        {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: format!(
                    "Task Outcome event identity or relationship is invalid at line {}",
                    line_number + 1
                ),
            });
        }
        if event
            .evidence_refs
            .iter()
            .any(|reference| reference.starts_with('/') || reference.contains(".."))
        {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "Task Outcome event evidence reference must be repository-relative".into(),
            });
        }
        ids.insert(event.event_id.clone());
        if let Some(fingerprint) = &event.finding_fingerprint {
            finding_fingerprints.insert(fingerprint.clone());
        }
        events.push(event);
    }
    if events.is_empty() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome event stream must contain at least one event".into(),
        });
    }
    Ok(events)
}

pub(crate) fn event_id(event_type: &str, detail: &str, timestamp: &str) -> String {
    let input = format!("{event_type}\n{detail}\n{timestamp}");
    format!("event-{}", Digest::sha256_bytes(input.as_bytes()))
}

pub(crate) fn append_task_outcome_event_lines(
    path: &Path,
    events: &[TaskOutcomeEvent],
) -> Result<(), ObserverError> {
    if events.is_empty() {
        return Ok(());
    }
    let needs_separator = fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.len() > 0)
        .is_some_and(|_| {
            read_governance_bytes(path)
                .ok()
                .is_some_and(|bytes| !bytes.ends_with(b"\n"))
        });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    if needs_separator {
        file.write_all(b"\n")
            .map_err(|source| ObserverError::Read {
                path: path.to_path_buf(),
                source,
            })?;
    }
    for event in events {
        let encoded = serde_json::to_vec(event).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
        file.write_all(&encoded)
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|source| ObserverError::Read {
                path: path.to_path_buf(),
                source,
            })?;
    }
    file.flush().map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn finding_fingerprint(
    event_type: &str,
    detail: &str,
    evidence_refs: &[String],
) -> String {
    let normalized_detail = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut refs = evidence_refs.to_vec();
    refs.sort();
    let input = format!("{event_type}\n{normalized_detail}\n{}", refs.join("\n"));
    Digest::sha256_bytes(input.as_bytes()).to_string()
}

pub(crate) fn append_task_outcome_events_with_binding(
    root: &Path,
    contract: &Contract,
    report: &TaskOutcomeReport,
    allow_recovery_retry: bool,
    projection_binding: Option<cockpit_protocol::TaskOutcomeProjectionFinishBinding>,
) -> Result<(), ObserverError> {
    append_task_outcome_events_at_with_binding(
        root,
        contract,
        report,
        allow_recovery_retry,
        &now(),
        projection_binding,
    )
}

pub(crate) fn append_task_outcome_events_at_with_binding(
    root: &Path,
    contract: &Contract,
    report: &TaskOutcomeReport,
    allow_recovery_retry: bool,
    timestamp: &str,
    projection_binding: Option<cockpit_protocol::TaskOutcomeProjectionFinishBinding>,
) -> Result<(), ObserverError> {
    let path = task_outcome_event_path(root, &contract.work_item_id, false);
    let existing = if fs::symlink_metadata(&path).is_ok() {
        validate_task_outcome_events(root, &path, &contract.repository_id, &contract.work_item_id)?
    } else {
        Vec::new()
    };
    let rows = prepare_task_outcome_events(
        &path,
        existing,
        TaskOutcomeEventSubject {
            repository_id: &contract.repository_id,
            work_item_id: &contract.work_item_id,
        },
        report,
        allow_recovery_retry,
        timestamp,
        projection_binding,
    )?;
    append_task_outcome_event_lines(&path, &rows)
}

pub(crate) struct TaskOutcomeEventSubject<'a> {
    pub(crate) repository_id: &'a str,
    pub(crate) work_item_id: &'a str,
}

pub(crate) fn prepare_task_outcome_events(
    path: &Path,
    mut events: Vec<TaskOutcomeEvent>,
    subject: TaskOutcomeEventSubject<'_>,
    report: &TaskOutcomeReport,
    allow_recovery_retry: bool,
    timestamp: &str,
    projection_binding: Option<cockpit_protocol::TaskOutcomeProjectionFinishBinding>,
) -> Result<Vec<TaskOutcomeEvent>, ObserverError> {
    let TaskOutcomeEventSubject {
        repository_id,
        work_item_id,
    } = subject;
    let last_completed = events
        .iter()
        .rposition(|event| event.event_type == "completed");
    let completed_then_blocked = last_completed.is_some_and(|index| {
        events[index + 1..]
            .iter()
            .any(|event| event.event_type == "blocked")
    });
    if events.iter().any(|event| event.event_type == "completed")
        && !(allow_recovery_retry || completed_then_blocked)
    {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome event stream already contains a completion event".into(),
        });
    }
    let original_len = events.len();
    let timestamp = timestamp.to_owned();
    let mut append = |event_type: &str, detail: &str, evidence_refs: Vec<String>| {
        let fingerprint = matches!(event_type, "finding" | "risk")
            .then(|| finding_fingerprint(event_type, detail, &evidence_refs));
        if fingerprint.as_ref().is_some_and(|fingerprint| {
            events
                .iter()
                .any(|event| event.finding_fingerprint.as_ref() == Some(fingerprint))
        }) {
            return;
        }
        let id = format!(
            "{}-{}",
            event_id(event_type, detail, &timestamp),
            events.len()
        );
        events.push(TaskOutcomeEvent {
            schema_version: 1,
            event_id: id,
            repository_id: repository_id.into(),
            work_item_id: work_item_id.into(),
            event_type: event_type.into(),
            timestamp: timestamp.clone(),
            detail: detail.into(),
            evidence_refs,
            related_event_ids: events
                .last()
                .map(|event: &TaskOutcomeEvent| vec![event.event_id.clone()])
                .unwrap_or_default(),
            correction_of: None,
            finding_fingerprint: fingerprint,
            projection_binding: (event_type == "completed")
                .then(|| projection_binding.clone())
                .flatten(),
        });
    };
    append(
        "completed",
        report
            .sections
            .outcome_summary
            .first()
            .map(|claim| claim.text.as_str())
            .unwrap_or("Task Outcome report generated."),
        report.bindings.evidence_refs.clone(),
    );
    for claim in &report.sections.findings {
        append("finding", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.risks {
        append("risk", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.warnings {
        append("warning", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.forced_stops {
        append("stop", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.resolutions {
        append("resolution", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.recurrence_prevention {
        append("prevention", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.avoided_impact {
        if !claim.inference {
            append(
                "check-pass-after-fix",
                &claim.text,
                claim.evidence_refs.clone(),
            );
        }
    }
    for claim in &report.sections.residual_risks {
        append("risk", &claim.text, claim.evidence_refs.clone());
    }
    Ok(events.split_off(original_len))
}
