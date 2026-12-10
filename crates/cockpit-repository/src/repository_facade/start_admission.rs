use super::*;

pub(crate) fn validate_start_entry(
    root: &Path,
    candidate_work_item_id: &str,
    candidate_scope: &[String],
    recovery_continuation: bool,
    advisory_conflicts: &[String],
) -> Result<Option<tracked_development_base::TrackedDevelopmentBase>, ObserverError> {
    let (readiness, configured_base) = status_projection::repository_readiness_for_start(root)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut failures = Vec::new();
    failures.extend(
        advisory_conflicts
            .iter()
            .map(|conflict| format!("exact start resource conflict: {conflict}")),
    );
    let recovery_predecessors =
        recovery_predecessor_lineage_for_candidate(&root, candidate_work_item_id)?;
    let scope_conflicts =
        unclosed_archived_scope_conflicts(&root, candidate_scope, &recovery_predecessors)?;
    if !scope_conflicts.is_empty() {
        failures.push(format!(
            "archived Work Item scope conflict: {}",
            scope_conflicts.join(", ")
        ));
    }
    if !readiness.dirty_paths.is_empty() {
        failures.push(format!(
            "non-governance changes were present before start: {}",
            readiness.dirty_paths.join(", ")
        ));
    }
    if readiness.current_branch.is_none() {
        failures.push("start requires a named branch; HEAD is detached".into());
    }
    let configured_base_differs = configured_base
        .as_ref()
        .is_some_and(|base| readiness.current_revision.as_deref() != Some(base.revision.as_str()));
    if configured_base_differs
        || (!recovery_continuation
            && readiness
                .blockers
                .iter()
                .any(|blocker| blocker == "base_revision_not_synchronized"))
    {
        let default = match (&readiness.default_remote, &readiness.default_branch) {
            (Some(remote), Some(branch)) => format!("{remote}/{branch}"),
            (None, Some(branch)) => branch.clone(),
            _ => "the discovered default".into(),
        };
        failures.push(format!(
            "branch HEAD does not equal the discovered base {default}; create a fresh branch from that base before start"
        ));
    }

    let layout = discover_worktree_layout(&root)?;
    let is_primary = layout.primary == root;
    if is_primary
        && (configured_base.is_some() || readiness.reserves_primary_checkout(layout.paths.len()))
    {
        failures.push(format!(
            "work item must use a dedicated linked worktree; primary repository worktree is reserved for the synchronized default branch ({})",
            layout.primary.display()
        ));
    } else if !is_primary {
        if readiness.default_branch.is_none() || readiness.default_revision.is_none() {
            failures.push(
                "cannot authorize a linked worktree without an unambiguous discovered Git default base. Run ai-cockpit status --repo <REPO> to inspect readiness, then establish the intended base in the primary checkout before retrying"
                    .into(),
            );
        } else if configured_base
            .as_ref()
            .is_some_and(|base| readiness.current_branch.as_deref() == Some(base.branch.as_str()))
        {
            failures.push(
                "work item must use a branch other than the configured development base".into(),
            );
        } else if readiness.default_remote.is_none() {
            if readiness.current_revision.is_none() {
                failures.push("work item requires a linked worktree at a committed HEAD".into());
            }
            if readiness.current_branch_is_local_primary_base() {
                failures
                    .push("work item must use a branch other than the local primary base".into());
            }
        }
    }
    if failures.is_empty() {
        return Ok(configured_base);
    }
    failures.sort();
    Err(ObserverError::State {
        path: root.clone(),
        message: format!(
            "lifecycle entry rejected before start: {}",
            failures.join("; ")
        ),
    })
}

pub(crate) fn committed_archive_record(
    git: &cockpit_git::GitRepository,
    revision: &str,
    relative: &str,
) -> Option<Vec<u8>> {
    let tree = git.committed_path_bounded(revision, relative, 4096).ok()?;
    if !tree.success {
        return None;
    }
    let record = std::str::from_utf8(tree.stdout.strip_suffix(&[0])?).ok()?;
    let (metadata, path) = record.split_once('\t')?;
    let mut fields = metadata.split_ascii_whitespace();
    if path != relative
        || !matches!(fields.next()?, "100644" | "100755")
        || fields.next()? != "blob"
    {
        return None;
    }
    let object = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let output = git.blob_bounded(object, 8 * 1024 * 1024).ok()?;
    output.success.then_some(output.stdout)
}

pub(crate) fn archive_scope_record(
    root: &Path,
    work_item_id: &str,
    contract_bytes: &[u8],
    manifest_bytes: &[u8],
) -> Option<serde_json::Value> {
    let contract_digest = Digest::sha256_bytes(contract_bytes).to_string();
    let manifest = parse_governance_json(
        &root.join(format!("{work_item_id}.archive.json")),
        manifest_bytes,
    )
    .ok()?;
    if manifest["workItemId"] != work_item_id
        || !matches!(manifest["state"].as_str(), Some("archived" | "superseded"))
        || manifest.pointer("/files/contractDigest")?.as_str()? != contract_digest
    {
        return None;
    }
    let record = parse_governance_json(
        &root.join(format!("{work_item_id}.contract.json")),
        contract_bytes,
    )
    .ok()?;
    (record["workItemId"] == work_item_id).then_some(record)
}

pub(crate) fn committed_archive_scope_record(
    root: &Path,
    work_item_id: &str,
) -> Option<serde_json::Value> {
    validate_work_item_id(work_item_id).ok()?;
    let git = cockpit_git::GitRepository::discover(root).ok()?;
    let revision = status_projection::observed_development_base_revision(root)?;
    let prefix = format!(".ai/work-items/archive/{work_item_id}");
    let committed_contract =
        committed_archive_record(&git, &revision, &format!("{prefix}.contract.json"))?;
    let committed_manifest =
        committed_archive_record(&git, &revision, &format!("{prefix}.archive.json"))?;
    let record =
        archive_scope_record(root, work_item_id, &committed_contract, &committed_manifest)?;
    (record["repositoryId"] == repository_id(root).to_string()).then_some(record)
}

pub(crate) fn unclosed_archived_scope_conflicts(
    root: &Path,
    candidate_scope: &[String],
    recovery_predecessors: &BTreeSet<String>,
) -> Result<Vec<String>, ObserverError> {
    if candidate_scope.is_empty() {
        return Ok(Vec::new());
    }
    let expected_repository_id = repository_id(root).to_string();
    let archive = root.join(".ai/work-items/archive");
    let mut blockers = Vec::new();
    for work_item_id in unclosed_archived_work_items(root)? {
        if legacy_closeout_source::has_obligation(root, &work_item_id)
            && legacy_closeout_source::integrity_problem(
                root,
                &work_item_id,
                &expected_repository_id,
            )
            .is_some()
        {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        let contract_path = archive.join(format!("{work_item_id}.contract.json"));
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        let local = || {
            let read = |path: &Path| {
                let metadata = path.symlink_metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                read_governance_bytes(path).ok()
            };
            let contract = read(&contract_path)?;
            let manifest = read(&manifest_path)?;
            archive_scope_record(root, &work_item_id, &contract, &manifest)
        };
        let Some(value) = local().or_else(|| committed_archive_scope_record(root, &work_item_id))
        else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        let Some(archived_repository_id) = value
            .get("repositoryId")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())
        else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        if archived_repository_id.to_string() != expected_repository_id {
            if legacy_closeout_source::has_obligation(root, &work_item_id) {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            }
            continue;
        }
        if value.get("workItemId").and_then(serde_json::Value::as_str)
            != Some(work_item_id.as_str())
        {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        let Some(scope) = value.get("scope").and_then(serde_json::Value::as_array) else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        let Some(archived_scope) = scope
            .iter()
            .map(serde_json::Value::as_str)
            .collect::<Option<Vec<_>>>()
            .map(|items| items.into_iter().map(str::to_owned).collect::<Vec<_>>())
        else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        if archived_scope.is_empty() {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        match scope_list_relation(candidate_scope, &archived_scope) {
            ScopeRelation::Overlap => {
                if !recovery_predecessors.contains(&work_item_id) {
                    blockers.push(format!("archived_work_item_scope_conflict:{work_item_id}"));
                }
            }
            ScopeRelation::Unknown => {
                let authorized_predecessor = recovery_predecessors.contains(&work_item_id);
                let proven_disjoint = !recovery_predecessors.is_empty()
                    && recovery_scope_list_is_proven_disjoint(candidate_scope, &archived_scope);
                if !authorized_predecessor && !proven_disjoint {
                    blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                }
            }
            ScopeRelation::Disjoint => {}
        }
    }
    blockers.sort();
    blockers.dedup();
    Ok(blockers)
}

pub(crate) fn recovery_predecessor_lineage_for_candidate(
    root: &Path,
    candidate_work_item_id: &str,
) -> Result<BTreeSet<String>, ObserverError> {
    const MAX_RECOVERY_PREDECESSORS: usize = 64;
    let mut lineage = BTreeSet::new();
    let mut successor = candidate_work_item_id.to_owned();
    for _ in 0..MAX_RECOVERY_PREDECESSORS {
        let mut path = None;
        for phase in ["active", "archive"] {
            let candidate = root
                .join(".ai/work-items")
                .join(phase)
                .join(format!("{successor}.contract.json"));
            match fs::symlink_metadata(&candidate) {
                Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                    path = Some(candidate);
                    break;
                }
                Ok(_) => {
                    return Err(ObserverError::State {
                        path: candidate,
                        message: "recovery predecessor Contract must be a regular non-symlink file"
                            .into(),
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: candidate,
                        source,
                    });
                }
            }
        }
        let Some(path) = path else {
            break;
        };
        let contract = read_json(&path)?;
        let Some(predecessor) = contract
            .get("predecessorWorkItemId")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(ToOwned::to_owned)
        else {
            break;
        };
        let selected_recovery_path = contract
            .get("recoveryDecisionPath")
            .and_then(serde_json::Value::as_str);
        if !recovery_decision_authorizes_existing_predecessor(
            root,
            &predecessor,
            &successor,
            selected_recovery_path,
        )? {
            break;
        }
        if !lineage.insert(predecessor.clone()) {
            return Err(ObserverError::State {
                path,
                message: "recovery predecessor lineage contains a cycle".into(),
            });
        }
        successor = predecessor;
    }
    if lineage.len() == MAX_RECOVERY_PREDECESSORS {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "recovery predecessor lineage exceeds the bounded limit".into(),
        });
    }
    Ok(lineage)
}

pub(crate) fn recovery_scope_list_is_proven_disjoint(left: &[String], right: &[String]) -> bool {
    left.iter().all(|left_pattern| {
        right.iter().all(|right_pattern| {
            matches!(
                scope_pattern_relation_for_recovery(left_pattern, right_pattern),
                ScopeRelation::Disjoint
            )
        })
    })
}

pub(crate) fn recovery_decision_authorizes_existing_predecessor(
    root: &Path,
    predecessor_work_item_id: &str,
    successor_work_item_id: &str,
    selected_recovery_path: Option<&str>,
) -> Result<bool, ObserverError> {
    let predecessor_archive = root
        .join(".ai/work-items/archive")
        .join(format!("{predecessor_work_item_id}.archive.json"));
    if matches!(
        fs::symlink_metadata(&predecessor_archive),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    ) {
        return Ok(false);
    }
    recovery_decision_authorizes_successor(
        root,
        predecessor_work_item_id,
        successor_work_item_id,
        selected_recovery_path,
    )
}

pub(crate) fn recovery_decision_authorizes_successor(
    root: &Path,
    predecessor_work_item_id: &str,
    successor_work_item_id: &str,
    selected_recovery_path: Option<&str>,
) -> Result<bool, ObserverError> {
    if let Some(relative) = selected_recovery_path {
        let relative_path = Path::new(relative);
        let file_name = relative_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let canonical = format!("{predecessor_work_item_id}.recovery.json");
        let versioned_prefix = format!("{predecessor_work_item_id}.recovery.");
        if relative_path.parent() != Some(Path::new(".ai/decisions"))
            || (file_name != canonical
                && !(file_name.starts_with(&versioned_prefix) && file_name.ends_with(".json")))
        {
            return Err(recovery_decision_error(
                root.join(".ai/decisions"),
                "successor_binding_mismatch",
                "successor Contract references a foreign recovery decision path",
            ));
        }
        let contract_path =
            work_item_artifact_path(root, predecessor_work_item_id, "contract.json")?;
        let summary_path = work_item_artifact_path(root, predecessor_work_item_id, "summary.json")?;
        let decision = read_and_validate_recovery_decision(
            root,
            predecessor_work_item_id,
            &root.join(relative_path),
            None,
            &contract_path,
            &summary_path,
        )?;
        return Ok(decision.decision == "successor"
            && decision.successor_work_item_id.as_deref() == Some(successor_work_item_id));
    }
    let (candidates, _) = recovery_decision_candidate_paths(root, predecessor_work_item_id, true)?;
    if candidates.is_empty() {
        return Ok(false);
    }
    let Some(decision) = load_recovery_decision(root, predecessor_work_item_id, None)? else {
        return Ok(false);
    };
    Ok(decision.decision == "successor"
        && decision.successor_work_item_id.as_deref() == Some(successor_work_item_id))
}

pub(crate) fn pending_close_dependency_blockers(
    root: &Path,
    contract: &Contract,
) -> Result<Vec<String>, ObserverError> {
    let Some(intelligence) = read_work_item_intelligence(root, &contract.work_item_id)? else {
        return Ok(Vec::new());
    };
    let dependencies = intelligence.depends_on.into_iter().collect::<BTreeSet<_>>();
    let mut blockers = unclosed_archived_work_items(root)?
        .into_iter()
        .filter(|work_item_id| dependencies.contains(work_item_id))
        .map(|work_item_id| format!("archived_work_item_dependency_pending_close:{work_item_id}"))
        .collect::<Vec<_>>();
    blockers.sort();
    blockers.dedup();
    Ok(blockers)
}

pub(crate) fn recovery_scaffold_exists(root: &Path, work_item_id: &str) -> bool {
    let Some(root) = fs::canonicalize(root).ok() else {
        return false;
    };
    let active = root.join(".ai/work-items/active");
    let contract = read_json(&active.join(format!("{work_item_id}.contract.json"))).ok();
    let summary = read_json(&active.join(format!("{work_item_id}.summary.json"))).ok();
    contract
        .as_ref()
        .is_some_and(|value| value["state"] == serde_json::json!("not_ready"))
        && summary
            .as_ref()
            .is_some_and(|value| value["state"].as_str() == Some(SummaryState::NotReady.as_str()))
        && contract
            .as_ref()
            .is_some_and(|value| value["predecessorWorkItemId"].is_string())
}

pub(crate) fn count_suffix(path: &Path, suffix: &str) -> usize {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(suffix))
        .count()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveArtifactVariant {
    pub(crate) name: String,
}

pub(crate) fn active_artifact_variant_name(name: &str) -> Option<(&str, &'static str)> {
    for (marker, extension, kind) in [
        (".outcome.", ".json", "outcome"),
        (".events.", ".jsonl", "events"),
    ] {
        let Some(index) = name.find(marker) else {
            continue;
        };
        let work_item_id = &name[..index];
        let variant = &name[index + marker.len()..];
        if work_item_id.is_empty()
            || variant.is_empty()
            || !variant.ends_with(extension)
            || validate_work_item_id(work_item_id).is_err()
        {
            continue;
        }
        return Some((work_item_id, kind));
    }
    None
}

pub(crate) fn active_artifact_variants(
    active: &Path,
) -> Result<Vec<ActiveArtifactVariant>, ObserverError> {
    let mut variants = Vec::new();
    let entries = match fs::read_dir(active) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(variants),
        Err(source) => {
            return Err(ObserverError::Read {
                path: active.to_path_buf(),
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((_, _)) = active_artifact_variant_name(&name) else {
            continue;
        };
        variants.push(ActiveArtifactVariant { name });
    }
    variants.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(variants)
}

pub(crate) fn orphaned_active_artifact_names(root: &Path) -> Result<Vec<String>, ObserverError> {
    let active = root.join(".ai/work-items/active");
    let variants = active_artifact_variants(&active)?;
    let mut orphaned = variants
        .into_iter()
        .filter(|variant| {
            let Some((work_item_id, _)) = active_artifact_variant_name(&variant.name) else {
                return false;
            };
            !is_regular_non_symlink(&active.join(format!("{work_item_id}.contract.json")))
                .unwrap_or(false)
        })
        .map(|variant| variant.name)
        .collect::<Vec<_>>();
    orphaned.sort();
    orphaned.dedup();
    Ok(orphaned)
}
