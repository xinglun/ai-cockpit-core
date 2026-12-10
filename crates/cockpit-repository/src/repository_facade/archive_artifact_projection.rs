use super::*;

pub fn outcome_v2(root: &Path, work_item_id: &str) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal(root, work_item_id, None)
}

pub fn outcome_v2_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal(root, work_item_id, Some(runtime))
}

pub(crate) fn outcome_state_name(state: &OutcomeState) -> &'static str {
    match state {
        OutcomeState::Verified => "verified",
        OutcomeState::Partial => "partial",
        OutcomeState::NotReady => "not_ready",
        OutcomeState::Unknown => "unknown",
    }
}

pub(crate) fn report_claim(text: impl Into<String>, evidence_refs: &[String]) -> OutcomeClaim {
    let evidence_refs = evidence_refs.to_vec();
    OutcomeClaim {
        text: text.into(),
        inference: evidence_refs.is_empty(),
        evidence_refs,
    }
}

pub(crate) fn release_projection_from_summary(
    root: &Path,
    summary: Option<&serde_json::Value>,
) -> Option<OutcomeReleaseProjection> {
    let summary = summary?;
    let value = summary
        .get("release")
        .or_else(|| summary.get("releaseProjection"))
        .or_else(|| summary.get("releaseEvidence"))?;
    let object = value.as_object()?;
    let text = |key: &str| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let evidence_refs = object
        .get("evidenceRefs")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let evidence_bound = evidence_refs.iter().any(|reference| {
        (reference.starts_with(".ai/") && root.join(reference).is_file())
            || reference.starts_with("https://")
    });
    let projection = OutcomeReleaseProjection {
        version: text("version").or_else(|| text("releaseVersion")),
        release_link: text("releaseLink").or_else(|| text("releaseUrl")),
        install_acceptance: text("installAcceptance"),
        upgrade_acceptance: text("upgradeAcceptance"),
        cleanup_status: text("cleanupStatus"),
        evidence_refs,
    };
    if !evidence_bound
        || (projection.version.is_none()
            && projection.release_link.is_none()
            && projection.install_acceptance.is_none()
            && projection.upgrade_acceptance.is_none()
            && projection.cleanup_status.is_none())
    {
        None
    } else {
        Some(projection)
    }
}

pub(crate) fn repository_relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn archived_work_item_reference(work_item_id: &str, value: &str) -> String {
    value.replace(
        &format!(".ai/work-items/active/{work_item_id}"),
        &format!(".ai/work-items/archive/{work_item_id}"),
    )
}

pub(crate) fn normalize_archived_task_report_value(
    value: &mut serde_json::Value,
    work_item_id: &str,
) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object.iter_mut() {
                match key.as_str() {
                    "evidenceRefs" => {
                        if let serde_json::Value::Array(items) = child {
                            for item in items {
                                if let serde_json::Value::String(reference) = item {
                                    *reference =
                                        archived_work_item_reference(work_item_id, reference);
                                }
                            }
                        }
                    }
                    "text" => {
                        if let serde_json::Value::String(text) = child {
                            *text = archived_work_item_reference(work_item_id, text);
                        }
                    }
                    _ => normalize_archived_task_report_value(child, work_item_id),
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                normalize_archived_task_report_value(item, work_item_id);
            }
        }
        _ => {}
    }
}

pub(crate) fn normalize_archived_summary_value(value: &mut serde_json::Value, work_item_id: &str) {
    let Some(changed_paths) = value
        .get_mut("changedPaths")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for path in changed_paths {
        if let serde_json::Value::String(path) = path {
            *path = archived_work_item_reference(work_item_id, path);
        }
    }
}

pub(crate) fn normalize_archived_events_bytes(
    bytes: &[u8],
    work_item_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let mut normalized = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let (content, newline) = if line.last().is_some_and(|byte| *byte == b'\n') {
            (&line[..line.len() - 1], b'\n')
        } else {
            (line, 0)
        };
        if content.is_empty() {
            normalized.extend_from_slice(line);
            continue;
        }
        let mut value: serde_json::Value =
            serde_json::from_slice(content).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/active"),
                message: format!("invalid Task Outcome event while archiving: {error}"),
            })?;
        normalize_archived_task_report_value(&mut value, work_item_id);
        let encoded = serde_json::to_vec(&value).map_err(|error| ObserverError::State {
            path: PathBuf::from(".ai/work-items/archive"),
            message: format!("serialize Task Outcome event while archiving: {error}"),
        })?;
        normalized.extend_from_slice(&encoded);
        if newline != 0 {
            normalized.push(newline);
        }
    }
    Ok(normalized)
}

pub(crate) fn normalized_archive_artifact_bytes(
    suffix: &str,
    bytes: &[u8],
    work_item_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let active_reference = format!(".ai/work-items/active/{work_item_id}");
    if !String::from_utf8_lossy(bytes).contains(&active_reference) {
        return Ok(bytes.to_vec());
    }
    match suffix {
        "outcome.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Outcome while archiving: {error}"),
                })?;
            if let Some(report) = value.get_mut("taskOutcomeReport") {
                normalize_archived_task_report_value(report, work_item_id);
            }
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Outcome while archiving: {error}"),
            })
        }
        "task-report.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Task Outcome report while archiving: {error}"),
                })?;
            normalize_archived_task_report_value(&mut value, work_item_id);
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Task Outcome report while archiving: {error}"),
            })
        }
        "summary.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Summary while archiving: {error}"),
                })?;
            normalize_archived_summary_value(&mut value, work_item_id);
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Summary while archiving: {error}"),
            })
        }
        "events.jsonl" => normalize_archived_events_bytes(bytes, work_item_id),
        "task-report.md" => String::from_utf8(bytes.to_vec())
            .map(|text| archived_work_item_reference(work_item_id, &text).into_bytes())
            .map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/active"),
                message: format!("invalid Task Outcome Markdown while archiving: {error}"),
            }),
        _ => Ok(bytes.to_vec()),
    }
}

pub(crate) fn resolve_archived_task_report_references(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    require_existing_file: bool,
    report: &mut TaskOutcomeReport,
) -> Result<(), ObserverError> {
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let archived_paths = manifest["files"]
        .as_object()
        .into_iter()
        .flat_map(|files| files.values())
        .filter_map(serde_json::Value::as_str)
        .filter(|value| value.starts_with(".ai/work-items/archive/"))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let active_prefix = format!(".ai/work-items/active/{work_item_id}.");
    let archive_prefix = format!(".ai/work-items/archive/{work_item_id}.");

    fn resolve_path(
        path: &str,
        root: &Path,
        manifest_path: &Path,
        active_prefix: &str,
        archive_prefix: &str,
        archived_paths: &BTreeSet<String>,
        require_existing_file: bool,
    ) -> Result<String, ObserverError> {
        let Some(suffix) = path.strip_prefix(active_prefix) else {
            return Ok(path.to_owned());
        };
        let resolved = format!("{archive_prefix}{suffix}");
        if suffix.is_empty()
            || suffix.contains('/')
            || !archived_paths.contains(&resolved)
            || (require_existing_file && !root.join(&resolved).is_file())
        {
            return Err(ObserverError::State {
                path: manifest_path.into(),
                message: "archived Task Outcome reference does not resolve through the bound archive manifest".into(),
            });
        }
        Ok(resolved)
    }

    fn visit(
        value: &mut serde_json::Value,
        root: &Path,
        manifest_path: &Path,
        active_prefix: &str,
        archive_prefix: &str,
        archived_paths: &BTreeSet<String>,
        require_existing_file: bool,
    ) -> Result<(), ObserverError> {
        match value {
            serde_json::Value::Object(object) => {
                for (key, child) in object.iter_mut() {
                    if key == "evidenceRefs" {
                        if let Some(references) = child.as_array_mut() {
                            for reference in references {
                                if let Some(path) = reference.as_str() {
                                    *reference = serde_json::Value::String(resolve_path(
                                        path,
                                        root,
                                        manifest_path,
                                        active_prefix,
                                        archive_prefix,
                                        archived_paths,
                                        require_existing_file,
                                    )?);
                                }
                            }
                        }
                    } else if key == "text"
                        && let Some(text) = child.as_str()
                        && let Some(path) = text.strip_prefix("Changed path: ")
                    {
                        let resolved = resolve_path(
                            path,
                            root,
                            manifest_path,
                            active_prefix,
                            archive_prefix,
                            archived_paths,
                            require_existing_file,
                        )?;
                        *child = serde_json::Value::String(format!("Changed path: {resolved}"));
                    } else {
                        visit(
                            child,
                            root,
                            manifest_path,
                            active_prefix,
                            archive_prefix,
                            archived_paths,
                            require_existing_file,
                        )?;
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    visit(
                        item,
                        root,
                        manifest_path,
                        active_prefix,
                        archive_prefix,
                        archived_paths,
                        require_existing_file,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    let mut value = serde_json::to_value(&*report).map_err(|error| ObserverError::State {
        path: manifest_path.clone(),
        message: format!("archived Task Outcome report cannot be resolved: {error}"),
    })?;
    visit(
        &mut value,
        root,
        &manifest_path,
        &active_prefix,
        &archive_prefix,
        &archived_paths,
        require_existing_file,
    )?;
    *report = serde_json::from_value(value).map_err(|error| ObserverError::State {
        path: manifest_path,
        message: format!("resolved archived Task Outcome report is invalid: {error}"),
    })?;
    Ok(())
}
