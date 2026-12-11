use super::*;

pub(crate) fn read_work_item_intelligence(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<WorkItemIntelligence>, ObserverError> {
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.intelligence.json"));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path,
                message: "Work Item intelligence sidecar must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_file() => {
            return Err(ObserverError::State {
                path,
                message: "Work Item intelligence sidecar must be a regular file".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    let value = read_json(&path)?;
    let intelligence: WorkItemIntelligence =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if intelligence.repository_id != repository_id(root).to_string()
        || intelligence.work_item_id != work_item_id
    {
        return Err(ObserverError::State {
            path,
            message:
                "Work Item intelligence sidecar identity does not match repository or Work Item"
                    .into(),
        });
    }
    Ok(Some(intelligence))
}

pub fn set_work_item_intelligence(
    root: &Path,
    work_item_id: &str,
    depends_on: Vec<String>,
    conflicts_with: Vec<String>,
    parallelizable: bool,
) -> Result<WorkItemIntelligence, ObserverError> {
    validate_work_item_id(work_item_id)?;
    for id in depends_on.iter().chain(&conflicts_with) {
        validate_work_item_id(id)?;
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = crate::lifecycle_lock_guard::acquire_for(
        &root,
        work_item_id,
        crate::lifecycle_lock_guard::WriterPurpose::ParallelCoordination,
    )?;
    require_no_parallel_slot_for_scope_change(&root, work_item_id)?;
    let contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !contract.is_file() {
        return Err(ObserverError::State {
            path: contract,
            message: "active work item contract not found".into(),
        });
    }
    let intelligence = WorkItemIntelligence {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        depends_on: sorted_unique(depends_on),
        conflicts_with: sorted_unique(conflicts_with),
        parallelizable,
        unknowns: Vec::new(),
    };
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.intelligence.json"));
    atomic_json(
        &path,
        &serde_json::to_value(&intelligence).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?,
    )?;
    Ok(intelligence)
}

pub fn set_work_item_concurrency_boundary(
    root: &Path,
    work_item_id: &str,
    boundary: ConcurrencyBoundary,
) -> Result<ConcurrencyBoundary, ObserverError> {
    validate_work_item_id(work_item_id)?;
    validate_boundary_for_parallel_use(&boundary).map_err(|message| ObserverError::State {
        path: root.join(".ai/work-items/active"),
        message,
    })?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = crate::lifecycle_lock_guard::acquire_for(
        &root,
        work_item_id,
        crate::lifecycle_lock_guard::WriterPurpose::ParallelCoordination,
    )?;
    require_no_parallel_slot_for_scope_change(&root, work_item_id)?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(ObserverError::State {
            path,
            message: "active work item contract not found or is not a regular file".into(),
        });
    }
    let mut value = read_json(&path)?;
    let contract: Contract =
        serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if contract
        .task_authorization_policy()
        .map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?
        .is_some()
        || optional_regular_artifact(
            &root.join(format!(
                ".ai/decisions/{work_item_id}.preflight-review.json"
            )),
            "native owner review",
        )?
        || !crate::contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?
            .is_empty()
    {
        return Err(ObserverError::State {
            path,
            message: "parallel_boundary_requires_typed_amendment: use the original Work Item's Contract amendment with its current Contract digest; do not replace the binding".into(),
        });
    }
    let object = value.as_object_mut().ok_or_else(|| ObserverError::State {
        path: path.clone(),
        message: "work item contract must be a JSON object".into(),
    })?;
    let stored_repository_id = object
        .get("repositoryId")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if stored_repository_id != repository_id(&root).to_string() {
        return Err(ObserverError::State {
            path,
            message: "work item contract repository identity does not match repository".into(),
        });
    }
    object.insert(
        "concurrencyBoundary".into(),
        serde_json::to_value(&boundary).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?,
    );
    atomic_json(&path, &value)?;
    Ok(boundary)
}

pub(crate) fn read_contract_boundary(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<ConcurrencyBoundary>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(ObserverError::State {
            path,
            message: "active work item contract not found or is not a regular file".into(),
        });
    }
    let value = read_json(&path)?;
    contract_boundary_from_observed_value(&path, &value)
}

pub(crate) fn contract_boundary_from_observed_value(
    path: &Path,
    value: &serde_json::Value,
) -> Result<Option<ConcurrencyBoundary>, ObserverError> {
    let Some(boundary) = value
        .get("concurrencyBoundary")
        .filter(|boundary| !boundary.is_null())
    else {
        return Ok(None);
    };
    let boundary: ConcurrencyBoundary =
        serde_json::from_value(boundary.clone()).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: format!("invalid concurrencyBoundary: {error}"),
        })?;
    validate_boundary_for_parallel_use(&boundary).map_err(|message| ObserverError::State {
        path: path.to_path_buf(),
        message,
    })?;
    Ok(Some(boundary))
}

pub(crate) fn validate_boundary_for_parallel_use(
    boundary: &ConcurrencyBoundary,
) -> Result<(), String> {
    boundary.validate()?;
    for (kind, raw_path) in boundary.all_paths() {
        let normalized = normalized_scope_pattern(raw_path);
        if normalized.is_empty() || scope_pattern_is_unsafe(raw_path) {
            return Err(format!(
                "concurrency boundary {kind} contains an unsafe path"
            ));
        }
        if scope_pattern_has_glob(&normalized)
            && normalized != "*"
            && normalized != "**"
            && simple_scope_prefix(&normalized).is_none()
        {
            return Err(format!(
                "concurrency boundary {kind} contains an unsupported glob"
            ));
        }
    }
    Ok(())
}
