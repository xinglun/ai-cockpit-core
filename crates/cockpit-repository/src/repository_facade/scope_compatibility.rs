use super::*;

#[path = "scope_compatibility/observation_rule.rs"]
mod observation_rule;
use observation_rule::parallel_compatibility_proven;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScopeRelation {
    Overlap,
    Disjoint,
    Unknown,
}

pub(crate) fn scope_pattern_matches_path(pattern: &str, path: &str) -> Option<bool> {
    path_membership(pattern, path).proven()
}

pub(crate) fn declared_scope_allows_path(
    scope: &[String],
    out_of_scope: &[String],
    path: &str,
) -> bool {
    decide_path_scope(scope, out_of_scope, path).allows()
}

pub(crate) fn scope_pattern_relation(left: &str, right: &str) -> ScopeRelation {
    let left_raw = left.trim().replace('\\', "/");
    let right_raw = right.trim().replace('\\', "/");
    if scope_pattern_is_unsafe(&left_raw) || scope_pattern_is_unsafe(&right_raw) {
        return ScopeRelation::Unknown;
    }
    let left = normalized_scope_pattern(left);
    let right = normalized_scope_pattern(right);
    if left.is_empty() || right.is_empty() {
        return ScopeRelation::Unknown;
    }
    if left == right {
        return ScopeRelation::Overlap;
    }
    if left == "**" || right == "**" {
        return ScopeRelation::Overlap;
    }

    let left_exact = !scope_pattern_has_glob(&left);
    let right_exact = !scope_pattern_has_glob(&right);
    if left_exact && right_exact {
        return ScopeRelation::Disjoint;
    }
    if let (Some(left_prefix), Some(right_prefix)) =
        (static_scope_prefix(&left), static_scope_prefix(&right))
        && left_prefix != right_prefix
        && static_prefixes_are_disjoint(&left_prefix, &right_prefix)
    {
        return ScopeRelation::Disjoint;
    }

    let left_prefix = simple_scope_prefix(&left);
    let right_prefix = simple_scope_prefix(&right);
    match (left_prefix, right_prefix, left_exact, right_exact) {
        (Some(left), Some(right), _, _) => {
            if left.is_empty()
                || right.is_empty()
                || left == right
                || left.starts_with(&format!("{right}/"))
                || right.starts_with(&format!("{left}/"))
            {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        (Some(prefix), _, _, true) => {
            if exact_path_is_under_prefix(&right, prefix) {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        (_, Some(prefix), true, _) => {
            if exact_path_is_under_prefix(&left, prefix) {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        _ => ScopeRelation::Unknown,
    }
}

pub(crate) fn scope_pattern_relation_for_recovery(left: &str, right: &str) -> ScopeRelation {
    let relation = scope_pattern_relation(left, right);
    if relation != ScopeRelation::Unknown {
        return relation;
    }
    let left_pattern = normalized_scope_pattern(left);
    let left_name = left_pattern.rsplit('/').next().unwrap_or_default();
    let right_pattern = normalized_scope_pattern(right);
    let right_name = right_pattern.rsplit('/').next().unwrap_or_default();
    let literal_suffix = |name: &str| {
        let dot = name.rfind('.')?;
        let suffix = &name[dot..];
        (!suffix.is_empty() && !scope_pattern_has_glob(suffix)).then_some(suffix.to_owned())
    };
    match (literal_suffix(left_name), literal_suffix(right_name)) {
        (Some(left_suffix), Some(right_suffix)) if left_suffix != right_suffix => {
            ScopeRelation::Disjoint
        }
        _ => ScopeRelation::Unknown,
    }
}

pub(crate) fn scope_list_relation(left: &[String], right: &[String]) -> ScopeRelation {
    if left.is_empty() || right.is_empty() {
        return ScopeRelation::Unknown;
    }
    let mut unknown = false;
    for left_pattern in left {
        for right_pattern in right {
            match scope_pattern_relation(left_pattern, right_pattern) {
                ScopeRelation::Overlap => return ScopeRelation::Overlap,
                ScopeRelation::Unknown => unknown = true,
                ScopeRelation::Disjoint => {}
            }
        }
    }
    if unknown {
        ScopeRelation::Unknown
    } else {
        ScopeRelation::Disjoint
    }
}

fn scope_pattern_relation_for_parallel(root: &Path, left: &str, right: &str) -> ScopeRelation {
    let lexical = scope_pattern_relation(left, right);
    if lexical != ScopeRelation::Disjoint {
        return lexical;
    }
    let folded = scope_pattern_relation(&left.to_lowercase(), &right.to_lowercase());
    if folded == ScopeRelation::Disjoint {
        return lexical;
    }
    let left = normalized_scope_pattern(left);
    let right = normalized_scope_pattern(right);
    let mut parent = root.to_path_buf();
    for (left, right) in left.split('/').zip(right.split('/')) {
        if scope_pattern_has_glob(left) || scope_pattern_has_glob(right) {
            break;
        }
        if left == right {
            parent.push(left);
            if !fs::symlink_metadata(&parent)
                .is_ok_and(|metadata| metadata.is_dir() && !is_case_observation_redirect(&metadata))
            {
                break;
            }
            continue;
        }
        if left.to_lowercase() != right.to_lowercase() {
            break;
        }
        return match observed_case_relation(&parent, left, right) {
            ScopeRelation::Overlap => folded,
            relation => relation,
        };
    }
    ScopeRelation::Unknown
}

fn is_case_observation_redirect(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn observed_case_relation(parent: &Path, left: &str, right: &str) -> ScopeRelation {
    let lookup = |name| match fs::symlink_metadata(parent.join(name)) {
        Ok(metadata) if !is_case_observation_redirect(&metadata) => Some(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        _ => None,
    };
    match (lookup(left), lookup(right)) {
        (Some(true), Some(false)) | (Some(false), Some(true)) => ScopeRelation::Disjoint,
        (Some(true), Some(true)) => {
            let Ok(entries) = fs::read_dir(parent) else {
                return ScopeRelation::Unknown;
            };
            let (mut left_named, mut right_named) = (false, false);
            for entry in entries {
                let Ok(entry) = entry else {
                    return ScopeRelation::Unknown;
                };
                let name = entry.file_name();
                left_named |= name == left;
                right_named |= name == right;
                if left_named && right_named {
                    return ScopeRelation::Disjoint;
                }
            }
            if left_named ^ right_named {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Unknown
            }
        }
        _ => ScopeRelation::Unknown,
    }
}

pub(crate) fn concurrency_boundary_relation(
    root: &Path,
    left: &ConcurrencyBoundary,
    right: &ConcurrencyBoundary,
) -> (ScopeRelation, Option<String>) {
    let mut unknown = false;
    for (left_kind, left_path) in left.all_paths() {
        for (right_kind, right_path) in right.all_paths() {
            match scope_pattern_relation_for_parallel(root, left_path, right_path) {
                ScopeRelation::Overlap => {
                    return (
                        ScopeRelation::Overlap,
                        Some(format!("{left_kind}/{left_path}↔{right_kind}/{right_path}")),
                    );
                }
                ScopeRelation::Unknown => unknown = true,
                ScopeRelation::Disjoint => {}
            }
        }
    }
    if unknown {
        (ScopeRelation::Unknown, None)
    } else {
        (ScopeRelation::Disjoint, None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParallelDependencyState {
    Active,
    Completed,
    Unconfirmed,
}

pub(crate) fn parallel_dependency_state(root: &Path, id: &str) -> ParallelDependencyState {
    if validate_work_item_id(id).is_err() {
        return ParallelDependencyState::Unconfirmed;
    }
    let active = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    match fs::symlink_metadata(&active) {
        Ok(metadata) if metadata.is_file() && !is_case_observation_redirect(&metadata) => {
            return ParallelDependencyState::Active;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return ParallelDependencyState::Unconfirmed,
    }
    let close = format!(".ai/decisions/{id}.close.json");
    let decision = registered_worktree_evidence::read_registered_worktree_file_bounded(
        root,
        &close,
        MAX_EXTERNAL_EVIDENCE_BYTES,
    )
    .ok()
    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    .and_then(|value| {
        serde_json::from_value::<HumanDecision>(value["structuredDecision"].clone()).ok()
    });
    let complete = decision.as_ref().is_some_and(|decision| {
        matches!(decision.decision.as_str(), "approved" | "confirmed")
            && read_exact_close_replay(root, id, decision).is_ok_and(|receipt| receipt.is_some())
    });
    if complete {
        ParallelDependencyState::Completed
    } else {
        ParallelDependencyState::Unconfirmed
    }
}

pub fn work_item_compatibility(
    root: &Path,
    work_item_id: &str,
) -> Result<WorkItemCompatibility, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&contract_path)? {
        return Err(ObserverError::State {
            path: contract_path,
            message: "active work item contract not found".into(),
        });
    }
    let target: serde_json::Value = read_json(&contract_path)?;
    let target_scope = target["scope"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let target_boundary = read_contract_boundary(&root, work_item_id)?;
    let intelligence = read_work_item_intelligence(&root, work_item_id)?;
    let mut reasons = Vec::new();
    let mut conflicts = Vec::new();
    let mut dependencies_satisfied = true;
    let mut unknowns = Vec::new();
    if target_scope.is_empty() && target_boundary.is_none() {
        reasons.push("scope_overlap_unknown:empty_target_scope".into());
    }
    let Some(intelligence) = intelligence else {
        return Ok(WorkItemCompatibility {
            repository_id: repository_id(&root).to_string(),
            work_item_id: work_item_id.into(),
            compatible: false,
            dependencies_satisfied: false,
            conflicts,
            reasons: vec!["parallel_compatibility_not_declared".into()],
        });
    };
    for dependency in &intelligence.depends_on {
        if validate_work_item_id(dependency).is_err() {
            dependencies_satisfied = false;
            unknowns.push("dependency_identity_invalid".into());
            continue;
        }
        match parallel_dependency_state(&root, dependency) {
            ParallelDependencyState::Completed => {}
            ParallelDependencyState::Active => {
                dependencies_satisfied = false;
                reasons.push(format!("dependency_active:{dependency}"));
            }
            ParallelDependencyState::Unconfirmed => {
                dependencies_satisfied = false;
                unknowns.push(format!("dependency_not_observed:{dependency}"));
            }
        }
    }
    if intelligence
        .conflicts_with
        .iter()
        .any(|id| validate_work_item_id(id).is_err())
    {
        unknowns.push("parallel_compatibility_conflict_identity_invalid".into());
    }
    let entries = fs::read_dir(&active).map_err(|source| ObserverError::Read {
        path: active.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(other_id) = name.strip_suffix(".contract.json") else {
            continue;
        };
        if other_id == work_item_id {
            continue;
        }
        let sibling = (|| {
            validate_work_item_id(other_id).ok()?;
            let path = entry.path();
            if !fs::symlink_metadata(&path).is_ok_and(|metadata| {
                metadata.is_file() && !is_case_observation_redirect(&metadata)
            }) {
                return None;
            }
            let other = read_json(&path).ok()?;
            if other["repositoryId"].as_str() != target["repositoryId"].as_str()
                || other["workItemId"].as_str() != Some(other_id)
            {
                return None;
            }
            let other_scope = other["scope"]
                .as_array()?
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            let other_intelligence = read_work_item_intelligence(&root, other_id).ok()?;
            if other_intelligence.as_ref().is_some_and(|item| {
                item.depends_on
                    .iter()
                    .chain(&item.conflicts_with)
                    .any(|id| validate_work_item_id(id).is_err())
            }) {
                return None;
            }
            let other_boundary = contract_boundary_from_observed_value(&path, &other).ok()?;
            Some((other_scope, other_intelligence, other_boundary))
        })();
        let Some((other_scope, other_intelligence, other_boundary)) = sibling else {
            unknowns.push(format!("parallel_compatibility_unknown:{other_id}"));
            continue;
        };
        let declared_conflict = intelligence.conflicts_with.iter().any(|id| id == other_id);
        let reciprocal_conflict = other_intelligence
            .as_ref()
            .is_some_and(|item| item.conflicts_with.iter().any(|id| id == work_item_id));
        if declared_conflict {
            conflicts.push(other_id.to_string());
            reasons.push(format!("explicit_conflict:{other_id}"));
            continue;
        }
        if reciprocal_conflict {
            conflicts.push(other_id.to_string());
            reasons.push(format!("explicit_conflict:{other_id}"));
            continue;
        }
        match (&target_boundary, &other_boundary) {
            (Some(left), Some(right)) => match concurrency_boundary_relation(&root, left, right) {
                (ScopeRelation::Overlap, Some(detail)) => {
                    conflicts.push(other_id.to_string());
                    reasons.push(format!("concurrency_boundary_overlap:{other_id}:{detail}"));
                }
                (ScopeRelation::Unknown, _) => {
                    reasons.push(format!("concurrency_boundary_unknown:{other_id}"));
                }
                (ScopeRelation::Disjoint, _) | (ScopeRelation::Overlap, None) => {}
            },
            (Some(_), None) | (None, Some(_)) => {
                reasons.push(format!("concurrency_boundary_unknown:{other_id}"));
            }
            (None, None) => match scope_list_relation(&target_scope, &other_scope) {
                ScopeRelation::Overlap => {
                    conflicts.push(other_id.to_string());
                    reasons.push(format!("scope_overlap:{other_id}"));
                }
                ScopeRelation::Unknown => {
                    reasons.push(format!("scope_overlap_unknown:{other_id}"));
                }
                ScopeRelation::Disjoint => {}
            },
        }
        if (target_boundary.is_some() || other_boundary.is_some())
            && other_intelligence
                .as_ref()
                .is_none_or(|item| !item.parallelizable)
        {
            reasons.push(format!("parallel_compatibility_not_declared:{other_id}"));
        }
    }
    conflicts.sort();
    conflicts.dedup();
    unknowns.sort();
    unknowns.dedup();
    let observations_complete = unknowns.is_empty();
    reasons.extend(unknowns);
    let boundaries_proven = reasons.iter().all(|reason| {
        !reason.starts_with("scope_overlap_unknown")
            && !reason.starts_with("concurrency_boundary_unknown")
            && !reason.starts_with("parallel_compatibility_not_declared")
    });
    let compatible = parallel_compatibility_proven!(
        intelligence.parallelizable,
        observations_complete,
        dependencies_satisfied,
        conflicts.is_empty(),
        boundaries_proven
    );
    Ok(WorkItemCompatibility {
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        compatible,
        dependencies_satisfied,
        conflicts,
        reasons,
    })
}
