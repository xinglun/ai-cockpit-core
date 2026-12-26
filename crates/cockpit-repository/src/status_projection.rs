use super::resource_lifecycle::require_ordinary_archive_at_head;
use super::tracked_development_base::{TrackedDevelopmentBase, configured_development_base};
use super::{
    AttachedProfile, DecisionState, Digest, EvidenceState, HistoricalDebtItem,
    HistoricalFinalizationInventoryItem, ObserverError, OutcomeState, RepositoryConfig,
    RepositoryReadiness, RepositorySnapshot, RepositoryStatus, ResourceFinalizationReceipt,
    ResourceFinalizationTransitionReceipt, RuntimeContext, WorkItemActionExplanation,
    WorkItemActionIssue, WorkItemActionIssueKind, WorkItemAdmissionState,
    WorkItemEvidenceFreshness, WorkItemStatusIndex, WorkItemStatusIndexEntry,
    WorkItemStatusSnapshot, active_artifact_variants, archived_contract_digest,
    close_decision_is_valid_for_status, closed_finalization_projection_kind, count_suffix,
    effective_resource_context, git_text, git_worktree_records,
    infer_legacy_shared_worktree_retained, is_regular_non_symlink, legacy_verification_evidence,
    load_recovery_decision, orphaned_active_artifact_names, outcome_state_name,
    outcome_v2_internal_with_snapshot, read_contract, read_contract_document, read_json,
    read_resource_finalization_transition, repository_id, repository_relative_path,
    resolve_resource_finalization_head_with_index, resource_cleanup_completion_state,
    resource_finalization_decision_path, retry_recovery_pending_is_valid,
    selected_successor_lineage_recovery_resolves_pending_close, snapshot_digest,
    valid_git_object_id, validate_protocol_version, validate_work_item_id, verify_archive_manifest,
    verify_resource_finalization_internal,
};
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const TERMINAL_ARCHIVE_RESULT_VERIFIED: &str = "terminal_archive_result_verified: The saved archive result was verified without repeating archive or sending an Outcome. This is not confirmation of external resource cleanup or delivery.";

fn red_preflight_material_recheck_ready(
    summary: &serde_json::Value,
    contract_digest: &str,
    snapshot_digest: &str,
    admission_clear: bool,
    material_review_available: bool,
    human_review_valid: bool,
) -> bool {
    admission_clear
        && material_review_available
        && human_review_valid
        && summary["preflightState"] == "red"
        && summary["preflightContractDigest"].as_str() == Some(contract_digest)
        && summary["preflightRepositorySnapshotDigest"].as_str() == Some(snapshot_digest)
        && summary["testFindingReviewReceipt"].is_object()
}

#[cfg(test)]
mod red_preflight_material_recheck_tests {
    use super::red_preflight_material_recheck_ready;
    use serde_json::json;

    #[test]
    fn exact_reviewed_red_preflight_can_only_be_reevaluated() {
        let summary = json!({"preflightState":"red", "preflightContractDigest":"contract",
            "preflightRepositorySnapshotDigest":"snapshot", "testFindingReviewReceipt":{"digest":"review"}});
        assert!(red_preflight_material_recheck_ready(
            &summary, "contract", "snapshot", true, true, true
        ));
        for (contract, snapshot, admission, material, review) in [
            ("stale", "snapshot", true, true, true),
            ("contract", "stale", true, true, true),
            ("contract", "snapshot", false, true, true),
            ("contract", "snapshot", true, false, true),
            ("contract", "snapshot", true, true, false),
        ] {
            assert!(!red_preflight_material_recheck_ready(
                &summary, contract, snapshot, admission, material, review
            ));
        }
        let mut missing_receipt = summary.clone();
        missing_receipt["testFindingReviewReceipt"] = serde_json::Value::Null;
        assert!(!red_preflight_material_recheck_ready(
            &missing_receipt,
            "contract",
            "snapshot",
            true,
            true,
            true
        ));
        let mut green = summary;
        green["preflightState"] = json!("green");
        assert!(!red_preflight_material_recheck_ready(
            &green, "contract", "snapshot", true, true, true
        ));
    }
}

pub fn status(root: &Path) -> Result<RepositoryStatus, ObserverError> {
    status_with_runtime(root, None)
}

pub fn status_with_runtime(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<RepositoryStatus, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let config_text = fs::read_to_string(&config_path).map_err(|source| ObserverError::Read {
        path: config_path.clone(),
        source,
    })?;
    let config: RepositoryConfig =
        toml::from_str(&config_text).map_err(|error| ObserverError::State {
            path: config_path.clone(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| ObserverError::State {
        path: config_path.clone(),
        message: error.to_string(),
    })?;
    let profile_bytes =
        fs::read(ai.join("project.json")).map_err(|source| ObserverError::Read {
            path: ai.join("project.json"),
            source,
        })?;
    let profile: AttachedProfile =
        serde_json::from_slice(&profile_bytes).map_err(|error| ObserverError::State {
            path: ai.join("project.json"),
            message: error.to_string(),
        })?;
    if profile.repository_id != config.repository_id
        || config.repository_id.parse::<Digest>().is_err()
    {
        return Err(ObserverError::State {
            path: config_path,
            message: "repository identity does not match protocol state".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let finalization_transition_index = runtime
        .map(|_| FinalizationTransitionIndex::from_directory(&root))
        .transpose()?;
    let active_artifacts = active_artifact_variants(&ai.join("work-items/active"))?
        .into_iter()
        .map(|variant| variant.name)
        .collect::<Vec<_>>();
    let orphaned_active_artifacts = orphaned_active_artifact_names(&root)?;
    let readiness = repository_readiness_from_snapshot_with_runtime(
        &root,
        &snapshot,
        &config.repository_id,
        runtime,
        finalization_transition_index.as_ref(),
    )?;
    Ok(RepositoryStatus {
        protocol_version: config.protocol_version,
        repository_schema_version: config.repository_schema_version,
        repository_id: profile.repository_id,
        state: profile.state,
        profile_version: profile.profile_version,
        active_work_items: count_suffix(&ai.join("work-items/active"), ".contract.json"),
        archived_work_items: count_suffix(&ai.join("work-items/archive"), ".archive.json"),
        active_artifacts,
        orphaned_active_artifacts,
        readiness,
    })
}

fn preflight_can_recover_verification_precondition(
    error: &ObserverError,
    summary: &serde_json::Value,
) -> bool {
    if summary["recoveryRetryPending"] == true
        && summary["verificationInvalidatedByContractAmendment"].is_object()
        && summary["preflightState"] == "not_run"
        && matches!(
            error,
            ObserverError::State { message, .. }
                if message.starts_with("contract_amendment_policy_review_required:")
        )
    {
        return true;
    }
    matches!(
        error,
        ObserverError::State { message, .. }
            if matches!(
                message.as_str(),
                "verification requires a preflight result for the current repository snapshot"
                    | "verification requires a preflight result for the current Contract"
            ) || (message == "verification requires a recorded non-red preflight result"
                && summary["preflightState"] != "red")
    )
}

#[cfg(test)]
mod pending_retry_amendment_preflight_tests {
    use super::{ObserverError, preflight_can_recover_verification_precondition};
    use serde_json::json;
    use std::path::PathBuf;

    fn review_error() -> ObserverError {
        ObserverError::State {
            path: PathBuf::from("contract.json"),
            message: "contract_amendment_policy_review_required: verification waits for identity-bound human review of the current amended Contract".into(),
        }
    }

    #[test]
    fn only_unreviewed_amendment_with_pending_retry_recovers_preflight() {
        let pending = json!({
            "recoveryRetryPending": true,
            "verificationInvalidatedByContractAmendment": {"contractHash": "sha256:current"},
            "preflightState": "not_run"
        });
        assert!(preflight_can_recover_verification_precondition(
            &review_error(),
            &pending
        ));

        let ordinary_retry = json!({"recoveryRetryPending": true, "preflightState": "not_run"});
        assert!(!preflight_can_recover_verification_precondition(
            &review_error(),
            &ordinary_retry
        ));

        let rejected_preflight = json!({
            "recoveryRetryPending": true,
            "verificationInvalidatedByContractAmendment": {"contractHash": "sha256:current"},
            "preflightState": "red"
        });
        assert!(!preflight_can_recover_verification_precondition(
            &review_error(),
            &rejected_preflight
        ));

        let no_retry = json!({
            "verificationInvalidatedByContractAmendment": {"contractHash": "sha256:current"},
            "preflightState": "not_run"
        });
        assert!(!preflight_can_recover_verification_precondition(
            &review_error(),
            &no_retry
        ));
    }
}

fn human_decision_required(
    preflight_human_decision_required: bool,
    preflight_recovery_available: bool,
    amendment_review_required: bool,
    safe_actions: &[String],
) -> bool {
    (preflight_human_decision_required && !preflight_recovery_available)
        && !safe_actions
            .iter()
            .any(|action| action == "run_verification")
        || amendment_review_required
}

#[cfg(test)]
mod human_decision_tests {
    use super::human_decision_required;

    #[test]
    fn pending_amendment_review_stays_human_required_during_preflight_recovery() {
        let verification_is_admitted = vec!["run_verification".to_owned()];
        assert!(human_decision_required(
            true,
            true,
            true,
            &verification_is_admitted,
        ));
    }

    #[test]
    fn admitted_verification_does_not_reopen_an_ordinary_preflight_decision() {
        let verification_is_admitted = vec!["run_verification".to_owned()];
        assert!(!human_decision_required(
            true,
            false,
            false,
            &verification_is_admitted,
        ));
    }
}

pub(super) fn repository_readiness(root: &Path) -> Result<RepositoryReadiness, ObserverError> {
    Ok(observe_repository_readiness(root)?.readiness)
}

pub(super) fn repository_readiness_for_start(
    root: &Path,
) -> Result<(RepositoryReadiness, Option<TrackedDevelopmentBase>), ObserverError> {
    let observation = observe_repository_readiness(root)?;
    Ok((observation.readiness, observation.development_base?))
}

struct RepositoryReadinessObservation {
    readiness: RepositoryReadiness,
    development_base: Result<Option<TrackedDevelopmentBase>, ObserverError>,
}

fn observe_repository_readiness(
    root: &Path,
) -> Result<RepositoryReadinessObservation, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let expected_repository_id = repository_id(&root).to_string();
    repository_readiness_observation_from_snapshot(
        &root,
        &snapshot,
        &expected_repository_id,
        None,
        None,
    )
}

fn repository_readiness_from_snapshot_with_runtime(
    root: &Path,
    snapshot: &RepositorySnapshot,
    expected_repository_id: &str,
    runtime: Option<&RuntimeContext>,
    finalization_transition_index: Option<&FinalizationTransitionIndex>,
) -> Result<RepositoryReadiness, ObserverError> {
    Ok(repository_readiness_observation_from_snapshot(
        root,
        snapshot,
        expected_repository_id,
        runtime,
        finalization_transition_index,
    )?
    .readiness)
}

fn repository_readiness_observation_from_snapshot(
    root: &Path,
    snapshot: &RepositorySnapshot,
    expected_repository_id: &str,
    runtime: Option<&RuntimeContext>,
    finalization_transition_index: Option<&FinalizationTransitionIndex>,
) -> Result<RepositoryReadinessObservation, ObserverError> {
    let current_branch =
        git_text(root, &["symbolic-ref", "--quiet", "HEAD"]).and_then(|reference| {
            reference
                .strip_prefix("refs/heads/")
                .filter(|branch| !branch.is_empty())
                .map(str::to_owned)
        });
    let current_revision = snapshot.head.clone();
    let development_base = configured_development_base(root);
    let default_base = match development_base.as_ref() {
        Ok(Some(base)) => Some(DefaultBaseRef {
            remote: Some(base.remote.clone()),
            branch: base.branch.clone(),
            revision: base.revision.clone(),
        }),
        Ok(None) => discover_default_base(root),
        Err(_) => None,
    };
    let dirty_paths = non_governance_changed_paths(snapshot);
    let unclosed_archived_work_items =
        unclosed_archived_work_items_with_id(root, expected_repository_id)?;
    let historical_debt = classify_historical_debt(root, &unclosed_archived_work_items);
    let historical_finalization = match (runtime, finalization_transition_index) {
        (Some(runtime), Some(index)) => {
            historical_finalization_inventory_with_index(root, runtime, index)?
        }
        _ => historical_finalization_inventory(root, runtime)?,
    };
    let active_work_items = count_suffix(&root.join(".ai/work-items/active"), ".contract.json");
    let orphaned_active_artifacts = orphaned_active_artifact_names(root)?;

    let mut blockers = Vec::new();
    if active_work_items > 0 {
        blockers.push("active_work_items_present".into());
    }
    if !orphaned_active_artifacts.is_empty() {
        blockers.push("orphaned_active_artifacts_present".into());
    }
    if !dirty_paths.is_empty() {
        blockers.push("working_tree_dirty_before_start".into());
    }
    if current_branch.is_none() {
        blockers.push("detached_head".into());
    }
    if let (Some(current), Some(default)) = (&current_revision, &default_base)
        && current != &default.revision
    {
        blockers.push("base_revision_not_synchronized".into());
    }

    let mut unknowns = Vec::new();
    if default_base.is_none() {
        unknowns.push("default_base_unknown".into());
    }
    if development_base.is_err() {
        unknowns.push("configured_development_base_unavailable".into());
    }
    if current_revision.is_none() {
        unknowns.push("current_revision_unknown".into());
    }
    if blockers.is_empty()
        && current_branch.is_some()
        && default_base
            .as_ref()
            .is_some_and(|base| base.remote.is_some())
    {
        unknowns.clear();
    }
    blockers.sort();
    blockers.dedup();
    unknowns.sort();
    unknowns.dedup();
    let configured_base = matches!(&development_base, Ok(Some(_)));
    let on_another_branch_than_base = default_base.as_ref().is_some_and(|base| {
        (configured_base || base.remote.is_none())
            && current_branch.as_deref() != Some(base.branch.as_str())
    });
    let ready_on_base = blockers.is_empty() && unknowns.is_empty() && !on_another_branch_than_base;
    let state = if !blockers.is_empty() {
        "blocked"
    } else if !unknowns.is_empty() {
        "unknown"
    } else if ready_on_base {
        "ready_on_base"
    } else {
        "ready_for_work_item"
    };
    let readiness = RepositoryReadiness {
        state: state.into(),
        ready_on_base,
        blockers,
        unknowns,
        current_branch,
        default_remote: default_base.as_ref().and_then(|base| base.remote.clone()),
        default_branch: default_base.as_ref().map(|base| base.branch.clone()),
        current_revision,
        default_revision: default_base.map(|base| base.revision),
        dirty_paths,
        unclosed_archived_work_items,
        historical_debt,
        orphaned_active_artifacts,
        historical_finalization,
    };
    Ok(RepositoryReadinessObservation {
        readiness,
        development_base,
    })
}

#[derive(Clone, Debug)]
pub(super) enum IndexedFinalizationTransition {
    Valid {
        path: PathBuf,
        digest: Digest,
        value: Box<ResourceFinalizationTransitionReceipt>,
    },
    Invalid {
        path: PathBuf,
        message: String,
    },
}

#[derive(Clone, Debug, Default)]
pub(super) struct FinalizationTransitionIndex {
    pub(super) by_work_item: BTreeMap<String, Vec<IndexedFinalizationTransition>>,
    #[cfg(test)]
    parsed_transition_count: usize,
}

impl FinalizationTransitionIndex {
    fn from_directory(root: &Path) -> Result<Self, ObserverError> {
        let decisions = root.join(".ai/decisions");
        let entries = match fs::read_dir(&decisions) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: decisions,
                    source,
                });
            }
        };
        let mut index = Self::default();
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: decisions.clone(),
                source,
            })?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((work_item_id, suffix)) = name.split_once(".finalize.") else {
                continue;
            };
            if suffix == "json"
                || !suffix.ends_with(".json")
                || validate_work_item_id(work_item_id).is_err()
            {
                continue;
            }
            let path = entry.path();
            let indexed = match read_resource_finalization_transition(&path) {
                Ok(value) => match serde_json::to_value(&value)
                    .map_err(|error| error.to_string())
                    .and_then(|encoded| {
                        cockpit_protocol::digest_json(&encoded).map_err(|error| error.to_string())
                    }) {
                    Ok(digest) => {
                        let expected = format!(
                            "{work_item_id}.finalize.{}.json",
                            digest
                                .to_string()
                                .strip_prefix("sha256:")
                                .unwrap_or_default()
                        );
                        if name == expected {
                            #[cfg(test)]
                            {
                                index.parsed_transition_count += 1;
                            }
                            IndexedFinalizationTransition::Valid {
                                path,
                                digest,
                                value: Box::new(value),
                            }
                        } else {
                            IndexedFinalizationTransition::Invalid {
                                path,
                                message:
                                    "resource finalization transition filename digest mismatch"
                                        .into(),
                            }
                        }
                    }
                    Err(message) => IndexedFinalizationTransition::Invalid { path, message },
                },
                Err(error) => IndexedFinalizationTransition::Invalid {
                    path,
                    message: error.to_string(),
                },
            };
            index
                .by_work_item
                .entry(work_item_id.to_owned())
                .or_default()
                .push(indexed);
        }
        for candidates in index.by_work_item.values_mut() {
            candidates.sort_by(|left, right| {
                let left_path = match left {
                    IndexedFinalizationTransition::Valid { path, .. }
                    | IndexedFinalizationTransition::Invalid { path, .. } => path,
                };
                let right_path = match right {
                    IndexedFinalizationTransition::Valid { path, .. }
                    | IndexedFinalizationTransition::Invalid { path, .. } => path,
                };
                left_path.cmp(right_path)
            });
        }
        Ok(index)
    }

    pub(super) fn candidates(&self, work_item_id: &str) -> &[IndexedFinalizationTransition] {
        self.by_work_item
            .get(work_item_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    #[cfg(test)]
    fn parsed_transition_count(&self) -> usize {
        self.parsed_transition_count
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DefaultBaseRef {
    remote: Option<String>,
    branch: String,
    revision: String,
}

pub(super) fn observed_development_base_revision(root: &Path) -> Option<String> {
    match configured_development_base(root).ok()? {
        Some(configured) => Some(configured.revision),
        None => discover_default_base(root).map(|base| base.revision),
    }
}

fn discover_default_base(root: &Path) -> Option<DefaultBaseRef> {
    let mut candidates = Vec::new();
    let refs = git_text(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%00%(symref)%00%(objectname)",
            "refs/remotes/*/HEAD",
        ],
    )?;
    for line in refs.lines() {
        let mut fields = line.split('\0');
        let Some(refname) = fields
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(remote) = refname
            .strip_prefix("refs/remotes/")
            .and_then(|value| value.strip_suffix("/HEAD"))
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(symbolic) = fields
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(revision) = fields
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let prefix = format!("refs/remotes/{remote}/");
        let Some(branch) = symbolic.strip_prefix(&prefix).map(str::trim) else {
            continue;
        };
        if branch.is_empty() {
            continue;
        }
        candidates.push(DefaultBaseRef {
            remote: Some(remote.into()),
            branch: branch.into(),
            revision: revision.into(),
        });
    }
    match candidates.len() {
        1 => candidates.pop(),
        0 if refs.is_empty() => discover_local_primary_base(root),
        _ => None,
    }
}

fn discover_local_primary_base(root: &Path) -> Option<DefaultBaseRef> {
    if !git_text(root, &["remote"])?.is_empty()
        || !git_text(
            root,
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                "refs/remotes/",
            ],
        )?
        .is_empty()
    {
        return None;
    }
    let primary = git_worktree_records(root).ok()?.into_iter().next()?;
    let branch_ref = primary.branch_ref?;
    let branch = branch_ref.strip_prefix("refs/heads/")?;
    let revision = primary.head?;
    let commit = format!("{branch_ref}^{{commit}}");
    if branch.is_empty()
        || !valid_git_object_id(&revision)
        || git_text(root, &["rev-parse", "--verify", "--quiet", &commit]).as_deref()
            != Some(revision.as_str())
    {
        return None;
    }
    Some(DefaultBaseRef {
        remote: None,
        branch: branch.into(),
        revision,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WorktreeLayout {
    pub(super) primary: PathBuf,
    pub(super) paths: Vec<PathBuf>,
}

pub(super) fn discover_worktree_layout(root: &Path) -> Result<WorktreeLayout, ObserverError> {
    let raw = git_text(root, &["worktree", "list", "--porcelain"]).ok_or_else(|| {
        ObserverError::State {
            path: root.to_path_buf(),
            message: "cannot determine Git worktree topology".into(),
        }
    })?;
    let mut paths = Vec::new();
    for line in raw.lines() {
        let Some(path) = line.strip_prefix("worktree ") else {
            continue;
        };
        let path = fs::canonicalize(path).map_err(|source| ObserverError::Read {
            path: PathBuf::from(path),
            source,
        })?;
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let Some(primary) = paths.first().cloned() else {
        return Err(ObserverError::State {
            path: root.to_path_buf(),
            message: "Git returned no primary worktree".into(),
        });
    };
    Ok(WorktreeLayout { primary, paths })
}

fn non_governance_changed_paths(snapshot: &RepositorySnapshot) -> Vec<String> {
    let mut paths = snapshot
        .changed_paths
        .iter()
        .filter(|path| !path.starts_with(".ai/") && path.as_str() != ".ai")
        .cloned()
        .collect::<Vec<_>>();
    paths.sort();
    paths.dedup();
    paths
}

pub(super) fn unclosed_archived_work_items(root: &Path) -> Result<Vec<String>, ObserverError> {
    let expected_repository_id = repository_id(root).to_string();
    unclosed_archived_work_items_with_id(root, &expected_repository_id)
}

fn unclosed_archived_work_items_with_id(
    root: &Path,
    expected_repository_id: &str,
) -> Result<Vec<String>, ObserverError> {
    let required_ids = super::legacy_closeout_source::obligation_ids(root)?;
    let archive = root.join(".ai/work-items/archive");
    let entries = match fs::read_dir(&archive) {
        Ok(entries) => Some(entries),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(source) => {
            return Err(ObserverError::Read {
                path: archive,
                source,
            });
        }
    };
    let mut archived_ids = required_ids.clone();
    for entry in entries.into_iter().flatten() {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: archive.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(work_item_id) = name.strip_suffix(".archive.json") {
            archived_ids.insert(work_item_id.to_owned());
        } else if let Some(work_item_id) = name.strip_suffix(".contract.json") {
            archived_ids.insert(work_item_id.to_owned());
        }
    }
    let mut pending = archived_ids
        .into_iter()
        .filter(|work_item_id| {
            if required_ids.contains(work_item_id)
                && !super::legacy_closeout_source::integrity_allows_close(
                    root,
                    work_item_id,
                    expected_repository_id,
                )
            {
                return true;
            }
            archive_requires_close(root, work_item_id)
                && !close_decision_is_valid_for_status(root, work_item_id, expected_repository_id)
                && !recovery_successor_resolves_pending_close(
                    root,
                    work_item_id,
                    expected_repository_id,
                )
                && !selected_successor_lineage_recovery_resolves_pending_close(
                    root,
                    work_item_id,
                    expected_repository_id,
                )
        })
        .collect::<Vec<_>>();
    pending.sort();
    pending.dedup();
    Ok(pending)
}

pub(super) fn recovery_successor_resolves_pending_close(
    root: &Path,
    predecessor_id: &str,
    expected_repository_id: &str,
) -> bool {
    let Ok(Some(recovery)) = load_recovery_decision(root, predecessor_id, None) else {
        return false;
    };
    if !matches!(recovery.decision.as_str(), "successor" | "supersede")
        || recovery.repository_id != expected_repository_id
    {
        return false;
    }
    let Some(successor_id) = recovery.successor_work_item_id.as_deref() else {
        return false;
    };

    let archive_root = root.join(".ai/work-items/archive");
    let contract_path = archive_root.join(format!("{successor_id}.contract.json"));
    let manifest_path = archive_root.join(format!("{successor_id}.archive.json"));
    let summary_path = archive_root.join(format!("{successor_id}.summary.json"));
    let outcome_path = archive_root.join(format!("{successor_id}.outcome.json"));
    if !is_regular_non_symlink(&contract_path).unwrap_or(false)
        || !is_regular_non_symlink(&manifest_path).unwrap_or(false)
        || !is_regular_non_symlink(&summary_path).unwrap_or(false)
        || !is_regular_non_symlink(&outcome_path).unwrap_or(false)
    {
        return false;
    }
    let Ok(contract) = read_contract(&contract_path) else {
        return false;
    };
    if contract.work_item_id != successor_id || contract.repository_id != expected_repository_id {
        return false;
    }
    let Ok(manifest) = read_json(&manifest_path) else {
        return false;
    };
    if verify_archive_manifest(root, successor_id, &manifest).is_err() {
        return false;
    }
    let Ok(summary) = read_json(&summary_path) else {
        return false;
    };
    if summary["workItemId"] != serde_json::json!(successor_id)
        || summary["state"].as_str() != Some(SummaryState::FinishReady.as_str())
        || summary["checkpointCount"] != serde_json::json!(1)
        || summary["preflightState"] != serde_json::json!("green")
    {
        return false;
    }
    let Ok(outcome) = read_json(&outcome_path) else {
        return false;
    };
    if outcome["workItemId"] != serde_json::json!(successor_id)
        || outcome["verification"]["status"] != serde_json::json!("verified")
    {
        return false;
    }
    close_decision_is_valid_for_status(root, successor_id, expected_repository_id)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchivedDecisionProjection {
    Open,
    Closed,
    Recovered,
    UnresolvedRecovery,
    InvalidClose,
}

pub fn archived_decision_projection(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
) -> Result<ArchivedDecisionProjection, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let close = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let close_present = match fs::symlink_metadata(&close) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(ObserverError::Read {
                path: close,
                source,
            });
        }
    };
    if close_present
        && close_decision_is_valid_for_status(root, work_item_id, expected_repository_id)
    {
        return Ok(ArchivedDecisionProjection::Closed);
    }
    let recovery = load_recovery_decision(root, work_item_id, None)?;
    if recovery
        .as_ref()
        .is_some_and(|receipt| receipt.repository_id == expected_repository_id)
        && (recovery_successor_resolves_pending_close(root, work_item_id, expected_repository_id)
            || selected_successor_lineage_recovery_resolves_pending_close(
                root,
                work_item_id,
                expected_repository_id,
            ))
    {
        return Ok(ArchivedDecisionProjection::Recovered);
    }
    if recovery.is_some() {
        return Ok(ArchivedDecisionProjection::UnresolvedRecovery);
    }
    if close_present {
        return Ok(ArchivedDecisionProjection::InvalidClose);
    }
    Ok(ArchivedDecisionProjection::Open)
}

fn classify_historical_debt(root: &Path, work_items: &[String]) -> Vec<HistoricalDebtItem> {
    let mut result = Vec::new();
    for work_item_id in work_items {
        let finalize = root
            .join(".ai/decisions")
            .join(format!("{work_item_id}.finalize.json"));
        let value = read_json(&finalize).ok();
        let historical_kind = value
            .as_ref()
            .and_then(|item| item.get("historical"))
            .and_then(|item| item.get("kind"))
            .and_then(serde_json::Value::as_str);
        let recovery = root
            .join(".ai/decisions")
            .join(format!("{work_item_id}.finalize-recovery.json"));
        let recovery_kind = read_json(&recovery).ok().and_then(|item| {
            item.get("historicalKind")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
        let disposition = value
            .as_ref()
            .and_then(|item| item.get("result"))
            .and_then(|item| item.get("disposition"))
            .and_then(serde_json::Value::as_str);
        let (category, recovery_action) = match recovery_kind.as_deref().or(historical_kind) {
            Some("shared_worktree_retained") => (
                "historical_shared_worktree_retained",
                "verify the historical recovery binding, then close with explicit human decision",
            ),
            Some("direct_merge_no_pr") => (
                "historical_direct_merge_no_pr",
                "verify the direct-merge receipt against Git, then close with explicit human decision",
            ),
            _ if disposition == Some("retained") => (
                "legacy_retained_requires_classification",
                "inspect immutable receipt and append an explicit historical compatibility record; do not edit the predecessor",
            ),
            _ => (
                "legacy_missing_or_invalid_finalization",
                "create a recovery Work Item and attach a human-authorized historical recovery decision",
            ),
        };
        result.push(HistoricalDebtItem {
            work_item_id: work_item_id.clone(),
            category: category.into(),
            assurance: "historical_low".into(),
            recovery_action: recovery_action.into(),
        });
    }
    result
}

pub(super) fn historical_finalization_inventory(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<Vec<HistoricalFinalizationInventoryItem>, ObserverError> {
    let Some(runtime) = runtime else {
        return Ok(Vec::new());
    };
    let index = FinalizationTransitionIndex::from_directory(root)?;
    historical_finalization_inventory_with_index(root, runtime, &index)
}

fn historical_finalization_inventory_with_index(
    root: &Path,
    runtime: &RuntimeContext,
    index: &FinalizationTransitionIndex,
) -> Result<Vec<HistoricalFinalizationInventoryItem>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let entries = match fs::read_dir(&decisions) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: decisions,
                source,
            });
        }
    };
    let repository_id = repository_id(root).to_string();
    let mut inventory = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: decisions.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(work_item_id) = name.strip_suffix(".finalize.json") else {
            continue;
        };
        if validate_work_item_id(work_item_id).is_err() {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            continue;
        }
        let bytes = fs::read(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let raw_digest = Digest::sha256_bytes(&bytes);
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            inventory.push(HistoricalFinalizationInventoryItem {
                work_item_id: work_item_id.into(),
                state: "invalid".into(),
                assurance: "unknown".into(),
                predecessor_path: repository_relative_path(root, &path),
                predecessor_digest: Some(raw_digest),
                sequence: 0,
                runtime_version: None,
                runtime_digest: None,
                historical_kind: None,
                safe_actions: vec![format!(
                    "inspect malformed finalization receipt before recovery: {work_item_id}"
                )],
            });
            continue;
        };
        let Ok(receipt) = serde_json::from_value::<ResourceFinalizationReceipt>(value) else {
            inventory.push(HistoricalFinalizationInventoryItem {
                work_item_id: work_item_id.into(),
                state: "invalid".into(),
                assurance: "unknown".into(),
                predecessor_path: repository_relative_path(root, &path),
                predecessor_digest: Some(raw_digest),
                sequence: 0,
                runtime_version: None,
                runtime_digest: None,
                historical_kind: None,
                safe_actions: vec![format!(
                    "inspect legacy finalization receipt schema before recovery: {work_item_id}"
                )],
            });
            continue;
        };
        if receipt.runtime_version == runtime.runtime_version
            && receipt.runtime_digest == runtime.runtime_digest
        {
            continue;
        }
        let Ok((head, head_path, head_digest, sequence)) =
            resolve_resource_finalization_head_with_index(root, work_item_id, index)
        else {
            inventory.push(HistoricalFinalizationInventoryItem {
                work_item_id: work_item_id.into(),
                state: "recovery_required".into(),
                assurance: "unknown".into(),
                predecessor_path: repository_relative_path(root, &path),
                predecessor_digest: Some(raw_digest),
                sequence: 0,
                runtime_version: Some(receipt.runtime_version.clone()),
                runtime_digest: Some(receipt.runtime_digest.clone()),
                historical_kind: None,
                safe_actions: vec![format!(
                    "inspect finalization history before recovery: {work_item_id}"
                )],
            });
            continue;
        };
        let kind = closed_finalization_projection_kind(
            root,
            work_item_id,
            &head,
            &head_path,
            &head_digest,
            sequence,
            &repository_id,
        );
        let inferred_kind = kind.or_else(|| {
            archived_contract_digest(root, work_item_id)
                .ok()
                .and_then(|(contract, _)| {
                    infer_legacy_shared_worktree_retained(root, &head, &contract)
                        .then_some("shared_worktree_retained")
                })
        });
        let state = if kind.is_some() {
            "historical_verified"
        } else {
            "recovery_required"
        };
        let safe_actions = if kind.is_some() {
            vec!["read-only historical projection; no migration required".into()]
        } else if inferred_kind == Some("shared_worktree_retained") {
            vec![
                format!("review historical recovery plan: work-item {work_item_id}"),
                format!("record explicit historical recovery before close: {work_item_id}"),
            ]
        } else {
            vec![format!(
                "inspect immutable finalization facts before recovery: {work_item_id}"
            )]
        };
        inventory.push(HistoricalFinalizationInventoryItem {
            work_item_id: work_item_id.into(),
            state: state.into(),
            assurance: if kind.is_some() {
                "historical_low".into()
            } else {
                "unknown".into()
            },
            predecessor_path: repository_relative_path(root, &head_path),
            predecessor_digest: Some(head_digest),
            sequence,
            runtime_version: Some(head.runtime_version),
            runtime_digest: Some(head.runtime_digest),
            historical_kind: inferred_kind.map(str::to_owned),
            safe_actions,
        });
    }
    inventory.sort_by(|left, right| left.work_item_id.cmp(&right.work_item_id));
    Ok(inventory)
}

fn archive_requires_close(root: &Path, work_item_id: &str) -> bool {
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let Ok(manifest) = read_json(&path) else {
        return true;
    };
    manifest.get("state").and_then(serde_json::Value::as_str) == Some("archived")
        && manifest
            .get("closeRequired")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

fn action_issue_kind(code: &str) -> WorkItemActionIssueKind {
    let normalized = code.to_ascii_lowercase();
    if normalized.contains("malformed") || normalized.contains("invalid") {
        WorkItemActionIssueKind::Malformed
    } else if normalized.contains("unsupported") {
        WorkItemActionIssueKind::Unsupported
    } else if normalized.contains("contradict") {
        WorkItemActionIssueKind::Contradictory
    } else if normalized.contains("missing") || normalized.contains("required") {
        WorkItemActionIssueKind::Missing
    } else {
        WorkItemActionIssueKind::Unknown
    }
}

fn action_issue(code: &str, message: impl Into<String>) -> WorkItemActionIssue {
    WorkItemActionIssue {
        kind: action_issue_kind(code),
        code: code.to_owned(),
        message: message.into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn work_item_action_explanation(
    repository_id: &str,
    work_item_id: &str,
    contract_digest: &Digest,
    snapshot_digest: &Digest,
    runtime: &RuntimeContext,
    operation: Option<&str>,
    resource_bound: bool,
    lifecycle_phase: &str,
    verification: &str,
    blocking: bool,
    human_decision_required: bool,
    blockers: &[String],
    unknowns: &[String],
    missing_inputs: &[String],
    evidence_freshness: &WorkItemEvidenceFreshness,
    safe_actions: &[String],
    recommended_action: Option<String>,
    malformed_evidence: bool,
) -> Result<WorkItemActionExplanation, ObserverError> {
    let operation_lower = operation.unwrap_or_default().to_ascii_lowercase();
    let failed_verification = matches!(verification, "partial" | "unknown")
        || evidence_freshness.state == "stale_or_invalid"
        || unknowns.iter().any(|unknown| {
            let normalized = unknown.to_ascii_lowercase();
            normalized.contains("evidence_stale")
                || normalized.contains("evidence_contradictory")
                || normalized.contains("evidence_unknown")
                || normalized.contains("lifecycle_gate_failed")
        })
        || malformed_evidence;
    let guide_id = if failed_verification {
        "verification-failure-recovery"
    } else if operation_lower.contains("release") || operation_lower.contains("upgrade") {
        "release-upgrade-acceptance"
    } else if resource_bound {
        "provider-resource-finalization"
    } else {
        "ordinary-work-item"
    };
    let admission_state = if human_decision_required {
        WorkItemAdmissionState::NeedsHumanDecision
    } else if recommended_action.as_deref() == Some(super::material_candidate_freeze::FREEZE_ACTION)
    {
        WorkItemAdmissionState::Allowed
    } else if blocking {
        WorkItemAdmissionState::Blocked
    } else if recommended_action.is_some() {
        WorkItemAdmissionState::Allowed
    } else {
        WorkItemAdmissionState::Unknown
    };
    let recommendation_reason = match admission_state {
        WorkItemAdmissionState::Allowed => {
            format!("Runtime admits the next safe action for lifecycle phase {lifecycle_phase}")
        }
        WorkItemAdmissionState::NeedsHumanDecision => {
            "Runtime requires a current human decision before continuing".into()
        }
        WorkItemAdmissionState::Blocked
            if recommended_action.as_deref()
                == Some(super::material_candidate_freeze::PRESERVE_ACTION) =>
        {
            format!(
                "Continuation is held; status has not verified a current private preservation package. If this exact source was already preserved, do not repeat preservation for the same capture. Otherwise use the preserve-only CLI `ai-cockpit work-item material-review preserve --repo <path> --id {work_item_id}` or MCP `work_item_material_candidate_preserve`. Preservation does not grant review or resume; keep the original source intact and continue independent work."
            )
        }
        WorkItemAdmissionState::Blocked
            if recommended_action.as_deref() == Some("resolve_blockers")
                && blockers
                    .iter()
                    .any(|blocker| blocker == "material_review_projection_unavailable") =>
        {
            format!(
                "Runtime blocks continuation because current blockers are: {}. Diagnose the material prerequisite first with the read-only CLI `ai-cockpit work-item material-review plan --repo <path> --id {work_item_id}` or MCP `work_item_material_review_plan`. Preserve and isolate any unrelated source changes without discarding them. Retry preflight for this same Work Item only after the reported prerequisite changes.",
                blockers.join(", ")
            )
        }
        WorkItemAdmissionState::Blocked => format!(
            "Runtime blocks continuation because current blockers are: {}",
            blockers.join(", ")
        ),
        WorkItemAdmissionState::Unknown => {
            "Runtime cannot identify an admitted next action from current evidence".into()
        }
    };
    let mut issues = unknowns
        .iter()
        .map(|unknown| action_issue(unknown, format!("current projection reports {unknown}")))
        .collect::<Vec<_>>();
    if blockers
        .iter()
        .any(|blocker| blocker == "ordinary_close_archive_not_in_head")
    {
        issues.push(WorkItemActionIssue {
            code: "ordinary_close_archive_not_in_head".into(),
            kind: WorkItemActionIssueKind::Unknown,
            message: "The archived Contract and manifest must match the current Git commit before close. Check the archive in the original Work Item checkout, retain it in Git, then refresh status.".into(),
        });
    }
    if malformed_evidence
        && !issues
            .iter()
            .any(|issue| issue.code == "verification_evidence_malformed")
    {
        issues.push(action_issue(
            "verification_evidence_malformed",
            "verification evidence is not valid JSON",
        ));
    }
    issues.sort_by(|left, right| left.code.cmp(&right.code));
    issues.dedup_by(|left, right| left.code == right.code);
    let admission_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id,
        "workItemId": work_item_id,
        "contractDigest": contract_digest,
        "snapshotDigest": snapshot_digest,
        "runtimeDigest": runtime.runtime_digest,
        "safeActions": safe_actions,
        "blockers": blockers,
        "unknowns": unknowns,
        "evidenceFreshness": evidence_freshness,
    }))
    .map_err(|error| ObserverError::State {
        path: PathBuf::from(".ai/work-items"),
        message: format!("action admission digest failed: {error}"),
    })?;
    Ok(WorkItemActionExplanation {
        guide_id: guide_id.into(),
        recommended_action,
        recommendation_reason,
        admission_state,
        issues,
        human_decision_required,
        missing_inputs: missing_inputs.to_vec(),
        admission_digest,
    })
}

pub fn work_item_status_snapshot_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<WorkItemStatusSnapshot, ObserverError> {
    work_item_status_snapshot_with_snapshot(root, work_item_id, runtime, None)
}

fn blocked_legacy_source_status(
    root: &Path,
    work_item_id: &str,
    problem: String,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<WorkItemStatusSnapshot, ObserverError> {
    let snapshot_value = if let Some((_, digest)) = snapshot_override {
        digest.clone()
    } else {
        let git =
            cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
                path: root.into(),
                message: error.to_string(),
            })?;
        let snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.into(),
            message: error.to_string(),
        })?;
        snapshot_digest(&snapshot)?
    };
    let code = "legacy_closeout_source_integrity_invalid".to_string();
    let mut status = WorkItemStatusSnapshot {
        schema_version: 1,
        repository_id: repository_id(root).to_string(),
        work_item_id: work_item_id.into(),
        base_commit: String::new(),
        branch: None,
        lifecycle_phase: "not_ready".into(),
        governance_state: "red".into(),
        activity_health: "degraded".into(),
        blocking: true,
        human_decision_required: false,
        progress_facts: BTreeMap::new(),
        blockers: vec![code.clone()],
        missing_evidence: vec![code.clone()],
        dependencies: Vec::new(),
        human_decisions: Vec::new(),
        risks: Vec::new(),
        verification: "not_ready".into(),
        completion_domains: BTreeMap::from([
            ("closure".into(), "unknown".into()),
            ("verification".into(), "not_ready".into()),
        ]),
        governance_permissions: vec!["read_status".into(), "read_outcome".into()],
        source_digests: BTreeMap::new(),
        unknowns: vec![code.clone()],
        raw_scanner_unknowns: Vec::new(),
        material_manifest_digest: None,
        review_receipt_digest: None,
        review_assurance: None,
        effective_unknowns: vec![code],
        diagnostics: vec![problem],
        snapshot_digest: snapshot_value,
        evidence_freshness: WorkItemEvidenceFreshness {
            state: "stale_or_invalid".into(),
            reason: "explicit legacy source proof obligations are incomplete or invalid".into(),
        },
        last_verification_at: None,
        updated_at: None,
        safe_actions: vec![
            "refresh_status".into(),
            "resolve_blockers".into(),
            "stop".into(),
        ],
        action_explanation: None,
        task_authorization: None,
        status_digest: Digest::sha256_bytes(b"uninitialized"),
        historical: true,
    };
    let mut value = serde_json::to_value(&status).map_err(|error| ObserverError::State {
        path: root.into(),
        message: error.to_string(),
    })?;
    value
        .as_object_mut()
        .expect("typed status object")
        .remove("statusDigest");
    status.status_digest =
        cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
            path: root.into(),
            message: error.to_string(),
        })?;
    Ok(status)
}

fn work_item_status_snapshot_with_snapshot(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<WorkItemStatusSnapshot, ObserverError> {
    super::lifecycle_lock_guard::observe_committed_status(root, work_item_id, |root| {
        work_item_status_in_view(
            root,
            work_item_id,
            runtime,
            snapshot_override,
            #[cfg(test)]
            || {},
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchivedFinalizationAdvice {
    HumanClose,
    HumanCloseWithRetentionCitation,
    Retained,
    Missing,
    Invalid,
    HistoricalUnverifiable(cockpit_protocol::FinalizationErrorCode),
}

fn archived_finalization_advice(
    result: Result<serde_json::Value, ObserverError>,
) -> ArchivedFinalizationAdvice {
    match result {
        Ok(value) => {
            use crate::work_item_close::VerifiedResourceCloseRoute;
            match crate::work_item_close::verified_resource_close_route(&value) {
                VerifiedResourceCloseRoute::HumanDecision => ArchivedFinalizationAdvice::HumanClose,
                VerifiedResourceCloseRoute::HumanDecisionCitingRetainedReceipt => {
                    ArchivedFinalizationAdvice::HumanCloseWithRetentionCitation
                }
                VerifiedResourceCloseRoute::CleanupPending => ArchivedFinalizationAdvice::Retained,
            }
        }
        Err(ObserverError::FinalizationObservation {
            code: cockpit_protocol::FinalizationErrorCode::CleanupPending,
            ..
        }) => ArchivedFinalizationAdvice::Retained,
        Err(ObserverError::FinalizationObservation { code, .. })
            if code.historical_unverifiable_reason().is_some() =>
        {
            ArchivedFinalizationAdvice::HistoricalUnverifiable(code)
        }
        Err(_) => ArchivedFinalizationAdvice::Invalid,
    }
}

#[cfg(test)]
#[test]
fn archived_finalization_status_distinguishes_held_history_from_ordinary_closeout() {
    use cockpit_protocol::FinalizationErrorCode;
    let refusal = |code| ObserverError::FinalizationObservation {
        path: std::path::PathBuf::from("synthetic-finalization.json"),
        code,
        diagnostic: "synthetic finalization observation".into(),
    };
    assert_eq!(
        archived_finalization_advice(Err(refusal(
            FinalizationErrorCode::HistoricalMaterialRecipeUnsupported
        ))),
        ArchivedFinalizationAdvice::HistoricalUnverifiable(
            FinalizationErrorCode::HistoricalMaterialRecipeUnsupported
        )
    );
    assert_eq!(
        archived_finalization_advice(Err(refusal(
            FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable
        ))),
        ArchivedFinalizationAdvice::HistoricalUnverifiable(
            FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable
        )
    );
    assert_eq!(
        archived_finalization_advice(Err(refusal(FinalizationErrorCode::IdentityMismatch))),
        ArchivedFinalizationAdvice::Invalid
    );
    assert_eq!(
        archived_finalization_advice(Err(refusal(FinalizationErrorCode::CleanupPending))),
        ArchivedFinalizationAdvice::Retained
    );
    use serde_json::json;
    for verified in [
        json!({"disposition":"deleted"}),
        json!({"disposition":"abandoned"}),
        json!({"disposition":"retained","receipt":{"historical":{"kind":"shared_worktree_retained"}}}),
        json!({"disposition":"retained","receipt":{"historical":{"kind":"direct_merge_no_pr"}}}),
        json!({"disposition":"retained","historicalKind":"contract_amendment_revalidation"}),
    ] {
        assert_eq!(
            archived_finalization_advice(Ok(verified)),
            ArchivedFinalizationAdvice::HumanClose
        );
    }
    let retained = |merge: &str, include_digest: bool| {
        let mut result = json!({
            "disposition":"retained",
            "receipt":{"after":{"pullRequest":merge,"branch":"present"}}
        });
        if include_digest {
            result["headDigest"] = json!("synthetic_verified_digest");
        }
        result
    };
    assert_eq!(
        archived_finalization_advice(Ok(retained("merged", true))),
        ArchivedFinalizationAdvice::HumanCloseWithRetentionCitation
    );
    for not_ready in [retained("unmerged", true), retained("merged", false)] {
        assert_eq!(
            archived_finalization_advice(Ok(not_ready)),
            ArchivedFinalizationAdvice::Retained
        );
    }
}

fn work_item_status_in_view(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
    #[cfg(test)] after_snapshot: impl FnOnce(),
) -> Result<WorkItemStatusSnapshot, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if let Some(problem) = super::legacy_closeout_source::integrity_problem(
        &root,
        work_item_id,
        &repository_id(&root).to_string(),
    ) {
        return blocked_legacy_source_status(&root, work_item_id, problem, snapshot_override);
    }
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let (contract_path, archived) = [
        (active.join(format!("{work_item_id}.contract.json")), false),
        (archive.join(format!("{work_item_id}.contract.json")), true),
    ]
    .into_iter()
    .find(|(path, _)| path.is_file())
    .ok_or_else(|| ObserverError::State {
        path: active.join(format!("{work_item_id}.contract.json")),
        message: "work item contract not found".into(),
    })?;
    let terminal_archive = if archived {
        super::lifecycle_lock_guard::archive_transaction::observe_terminal_archive(
            &root,
            work_item_id,
        )?
    } else {
        None
    };
    let contract_document = read_contract_document(&contract_path)?;
    let contract = contract_document.contract;
    let contract_digest_value = contract_document.digest;
    let effective_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    let expected_repository_id = repository_id(&root).to_string();
    if contract.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: contract_path,
            message: format!(
                "contract repository identity mismatch: expected {expected_repository_id}, found {}",
                contract.repository_id
            ),
        });
    }
    let base_commit = contract
        .base_commit
        .clone()
        .unwrap_or_else(|| contract.base_revision.clone());
    let branch = contract
        .resource_context
        .as_ref()
        .or(effective_resource_context.as_ref())
        .map(|context| context.branch.clone());
    let owned_observation;
    let (snapshot, snapshot_digest_value) = if let Some(observation) = snapshot_override {
        observation
    } else {
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let captured_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        let captured_digest = snapshot_digest(&captured_snapshot)?;
        owned_observation = (captured_snapshot, captured_digest);
        (&owned_observation.0, &owned_observation.1)
    };
    #[cfg(test)]
    after_snapshot();
    let outcome = outcome_v2_internal_with_snapshot(
        &root,
        work_item_id,
        Some(runtime),
        Some((snapshot, snapshot_digest_value)),
    )?;
    let frozen_usage_invalid = outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.usage.as_ref())
        .is_some_and(|usage| {
            usage
                .unknown_reasons
                .iter()
                .any(|reason| reason == "frozen_usage_invalid")
        });
    let summary_path = contract_path
        .parent()
        .unwrap_or(&active)
        .join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path).unwrap_or_else(|_| serde_json::json!({}));
    let governance_controls =
        super::validate_work_item_governance_controls_with_runtime(&root, work_item_id, runtime)?;
    let governance_control_gaps = super::governance_controls_gaps_for_finish(&governance_controls);
    let close_decision_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let close_decision_present = fs::symlink_metadata(&close_decision_path).is_ok();
    let close_decision_valid = archived
        && !frozen_usage_invalid
        && close_decision_is_valid_for_status(&root, work_item_id, &contract.repository_id);
    let historical_recovery_resolved = archived
        && close_decision_present
        && !close_decision_valid
        && recovery_successor_resolves_pending_close(&root, work_item_id, &contract.repository_id);
    let mut lifecycle_phase = if close_decision_valid {
        "closed".to_string()
    } else if historical_recovery_resolved {
        "recovered".to_string()
    } else if archived {
        "archived".to_string()
    } else {
        summary["state"]
            .as_str()
            .or_else(|| Some(outcome_state_name(&outcome.state)))
            .unwrap_or(if archived { "archived" } else { "unknown" })
            .to_string()
    };
    let mut governance_state = match outcome.decision_state {
        Some(DecisionState::Green) => "green",
        Some(DecisionState::Yellow) => "yellow",
        Some(DecisionState::Red) => "red",
        None => "unknown",
    }
    .to_string();
    if governance_state == "green" && !governance_control_gaps.is_empty() {
        governance_state = "yellow".into();
    }
    let mut verification = match outcome.state {
        OutcomeState::Verified => "verified",
        OutcomeState::Partial => "partial",
        OutcomeState::NotReady => "not_ready",
        OutcomeState::Unknown => "unknown",
    }
    .to_string();
    let historical = legacy_verification_evidence(&root, work_item_id);
    let mut activity_health = if historical {
        "historical"
    } else if verification == "unknown" {
        "degraded"
    } else if verification == "not_ready" {
        "waiting"
    } else if archived {
        "inactive"
    } else {
        "active"
    }
    .to_string();

    let acceptance_total = contract.acceptance_criteria.len() as u64;
    let acceptance_evidence = summary["acceptanceEvidence"]
        .as_array()
        .map(|value| value.len() as u64)
        .or_else(|| {
            summary["acceptanceEvidence"]
                .as_object()
                .map(|value| value.len() as u64)
        })
        .unwrap_or_default();
    let mut progress_facts = BTreeMap::new();
    progress_facts.insert("acceptanceCriteriaDeclared".into(), acceptance_total);
    progress_facts.insert("acceptanceEvidenceEntries".into(), acceptance_evidence);
    progress_facts.insert(
        "checkpointCount".into(),
        summary["checkpointCount"].as_u64().unwrap_or_default(),
    );
    progress_facts.insert(
        "changedPathCount".into(),
        summary["changedPaths"]
            .as_array()
            .map(|value| value.len() as u64)
            .unwrap_or_default(),
    );

    let (attempt_advisories, mut unknowns): (Vec<_>, Vec<_>) =
        outcome.unknowns.iter().cloned().partition(|reason| {
            reason == super::lifecycle::VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE
        });
    if historical_recovery_resolved {
        unknowns.retain(|unknown| unknown != "close_decision_invalid");
    }
    if historical {
        unknowns.push("legacy_evidence_historical".into());
    }
    if frozen_usage_invalid {
        unknowns.push("frozen_usage_invalid".into());
    }
    unknowns.extend(governance_control_gaps.iter().cloned());
    let material_projection =
        super::material_review::material_review_gate_projection_with_contract_digest(
            &root,
            &contract,
            &contract_digest_value,
            &summary_path,
        );
    let (
        raw_scanner_unknowns,
        material_manifest_digest,
        review_receipt_digest,
        review_assurance,
        material_unknowns,
        material_discharged_unknowns,
        material_finding_codes,
        material_blocked_by_finding,
        material_projection_unavailable,
        material_review_decision_available,
    ) = match material_projection {
        Ok(projection) => (
            projection.raw_scanner_unknowns,
            projection.material_manifest_digest,
            projection.review_receipt_digest,
            projection.review_assurance,
            projection.effective_unknowns,
            projection.discharged_unknowns,
            projection.finding_codes,
            projection.blocked_by_finding,
            projection.projection_unavailable,
            projection.review_decision_available,
        ),
        Err(_) => (
            Vec::new(),
            None,
            None,
            None,
            vec!["material_review_projection_unavailable".into()],
            Vec::new(),
            Vec::new(),
            false,
            true,
            false,
        ),
    };
    unknowns.retain(|unknown| !material_discharged_unknowns.contains(unknown));
    unknowns.extend(material_unknowns.iter().cloned());
    if material_projection_unavailable && governance_state == "green" {
        governance_state = "yellow".into();
    }
    let amendment_history = if archived {
        Vec::new()
    } else {
        super::contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?
    };
    let amended_material_review_holds_verification = !archived
        && lifecycle_phase == "checkpointed"
        && verification != "verified"
        && amendment_history.last().is_some_and(|receipt| {
            receipt.checkpointed && receipt.new_contract_digest == contract_digest_value
        })
        && amendment_history
            .iter()
            .any(|receipt| receipt.policy_review_required)
        && (material_review_decision_available
            || raw_scanner_unknowns == ["repository_material_inspection_unavailable"]);
    if material_blocked_by_finding || amended_material_review_holds_verification {
        governance_state = "red".into();
    }
    if historical_recovery_resolved {
        unknowns.push("historical_close_decision_preserved".into());
    } else if archived && !close_decision_valid {
        if close_decision_present {
            unknowns.push("close_decision_invalid".into());
        } else {
            unknowns.push("close_decision_pending".into());
        }
    }
    unknowns.sort();
    unknowns.dedup();
    let mut blockers = Vec::new();
    if material_projection_unavailable {
        blockers.push("material_review_projection_unavailable".into());
    }
    if material_blocked_by_finding {
        blockers.extend(material_finding_codes);
    }
    if governance_state == "red" {
        blockers.push("governance_red".into());
    }
    if archived && !close_decision_valid && !historical_recovery_resolved {
        blockers.push("archived_work_item_pending_close".into());
    }
    let can_observe_current_scope = !archived
        && !historical
        && matches!(lifecycle_phase.as_str(), "checkpointed" | "finish_ready")
        && summary["preflightRepositorySnapshotDigest"]
            .as_str()
            .is_some();
    let scope_blockers = if can_observe_current_scope {
        super::scope_observation::ScopeObservation::capture(&root, &contract, snapshot)
            .blockers(&contract)
    } else {
        Vec::new()
    };
    let material_is_only_other_blocker = blockers == ["material_review_projection_unavailable"];
    let scope_blocked = !scope_blockers.is_empty();
    let scope_can_refresh_preflight = blockers.is_empty() && scope_blocked;
    if scope_blocked {
        governance_state = "red".into();
        blockers.extend(scope_blockers);
    }
    let ordinary_archive_uncommitted = archived
        && !close_decision_valid
        && !historical_recovery_resolved
        && effective_resource_context.is_none()
        && summary["state"].as_str() == Some(SummaryState::FinishReady.as_str())
        && require_ordinary_archive_at_head(&root, work_item_id).is_err();
    if ordinary_archive_uncommitted {
        blockers.push("ordinary_close_archive_not_in_head".into());
    }
    let mut blocking = !blockers.is_empty();
    let preflight_human_decision_required =
        summary["preflightState"] == "yellow" && summary["decisionEvidence"].is_null();
    let missing_evidence = unknowns
        .iter()
        .filter(|value| value.contains("evidence") || value.contains("verification"))
        .cloned()
        .collect::<Vec<_>>();
    let dependencies = summary["dependencies"]
        .as_array()
        .or_else(|| summary["dependsOn"].as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut risks = Vec::new();
    if !contract.risk.trim().is_empty() {
        risks.push(contract.risk.clone());
    }
    if let Some(items) = summary["risks"].as_array() {
        risks.extend(
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned)),
        );
    }
    risks.sort();
    risks.dedup();
    let mut completion_domains = BTreeMap::new();
    completion_domains.insert(
        "implementation".into(),
        if matches!(
            lifecycle_phase.as_str(),
            "implementation_active" | "checkpointed"
        ) {
            "active"
        } else if archived {
            "recorded"
        } else {
            "not_started"
        }
        .into(),
    );
    completion_domains.insert("verification".into(), verification.clone());
    completion_domains.insert("workResult".into(), verification.clone());
    completion_domains.insert(
        "resourceCleanup".into(),
        resource_cleanup_completion_state(
            &root,
            work_item_id,
            &contract,
            close_decision_valid,
            runtime,
        ),
    );
    if archived
        && completion_domains
            .get("resourceCleanup")
            .is_some_and(|value| matches!(value.as_str(), "pending" | "failed" | "unknown"))
        && let Some(previous) = super::cleanup_recheck::previously_recorded_remote_confirmation(
            &root,
            work_item_id,
            &contract.repository_id,
        )
    {
        completion_domains.insert("lastRemoteCleanupObservation".into(), previous);
    }
    completion_domains.insert(
        "review".into(),
        if governance_state == "green" {
            "available"
        } else {
            "required"
        }
        .into(),
    );
    completion_domains.insert(
        "integration".into(),
        if archived {
            "recorded"
        } else {
            "not_applicable"
        }
        .into(),
    );
    completion_domains.insert(
        "closure".into(),
        if close_decision_valid {
            "closed"
        } else if historical_recovery_resolved {
            "recovered"
        } else if archived {
            "archived"
        } else {
            "open"
        }
        .into(),
    );
    let mut governance_permissions: Vec<String> = vec!["read_status".into(), "read_outcome".into()];
    if governance_state == "green" && !historical {
        governance_permissions.push("review_evidence".into());
    }
    let activation_recovery_request = if !archived {
        super::contract_amendment::activation_recovery_request_if_needed(
            &root,
            work_item_id,
            runtime,
            &amendment_history,
            &contract_digest_value,
        )?
    } else {
        None
    };
    let recovery_fresh_review = if !archived && activation_recovery_request.is_none() {
        super::contract_amendment::activation_recovery_needs_fresh_review(
            &root,
            work_item_id,
            &contract_digest_value,
            &summary,
        )?
    } else {
        None
    };
    let amendment_checkpointed = amendment_history
        .last()
        .is_some_and(|receipt| receipt.checkpointed);
    let amendment_review_required = recovery_fresh_review.is_some()
        || (!archived
            && super::contract_amendment::has_sensitive_amendment(&root, work_item_id)?
            && super::governance_controls::preflight_decision_evidence_state(
                &root,
                work_item_id,
                &contract_digest_value,
            ) != super::governance_controls::PreflightDecisionEvidenceState::Valid);
    let amendment_review_request_available = activation_recovery_request.is_none()
        && amendment_review_required
        && super::contract_amendment::current_amendment_review_request_available(
            &root,
            work_item_id,
            &contract_digest_value,
            &summary,
            &lifecycle_phase,
        )?;
    let snapshot_digest_string = snapshot_digest_value.to_string();
    let contract_digest_string = contract_digest_value.to_string();
    let preflight_binding_current = summary["preflightRepositorySnapshotDigest"].as_str()
        == Some(snapshot_digest_string.as_str())
        && summary["preflightContractDigest"].as_str() == Some(contract_digest_string.as_str())
        && matches!(summary["preflightState"].as_str(), Some("green" | "yellow"));
    let preflight_green_current =
        preflight_binding_current && summary["preflightState"] == serde_json::json!("green");
    let mut source_digests = BTreeMap::new();
    source_digests.insert("contract".into(), contract_digest_value.clone());
    source_digests.insert("repositorySnapshot".into(), snapshot_digest_value.clone());
    if summary_path.is_file()
        && let Ok(digest) = cockpit_protocol::digest_json(&summary)
    {
        source_digests.insert("summary".into(), digest);
    }
    if let Some(digest) = &material_manifest_digest {
        source_digests.insert("materialManifest".into(), digest.clone());
    }
    if let Some(digest) = &review_receipt_digest {
        source_digests.insert("materialReviewReceipt".into(), digest.clone());
    }
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence = read_json(&evidence_path).ok();
    let malformed_evidence = evidence_path.is_file() && evidence.is_none();
    if let Some(evidence) = &evidence
        && let Ok(digest) = cockpit_protocol::digest_json(&evidence)
    {
        source_digests.insert("verificationEvidence".into(), digest);
    }
    let last_verification_at = evidence
        .as_ref()
        .and_then(|value| value["createdAt"].as_str())
        .map(str::to_owned);
    let evidence_freshness = if historical {
        WorkItemEvidenceFreshness {
            state: "historical".into(),
            reason: "verification evidence is immutable historical input and was not revalidated"
                .into(),
        }
    } else if evidence.is_none() {
        WorkItemEvidenceFreshness {
            state: "missing".into(),
            reason: "verification evidence is missing".into(),
        }
    } else if verification == "verified" {
        WorkItemEvidenceFreshness {
            state: "fresh".into(),
            reason: "verification evidence matches the current repository and Runtime bindings"
                .into(),
        }
    } else {
        WorkItemEvidenceFreshness {
            state: "stale_or_invalid".into(),
            reason: "verification evidence exists but does not authorize the current status".into(),
        }
    };
    let updated_at = summary["updatedAt"]
        .as_str()
        .or_else(|| summary["createdAt"].as_str())
        .or(contract.created_at.as_deref())
        .map(str::to_owned);
    let human_decisions = if close_decision_valid {
        vec!["close_decision_recorded".into()]
    } else {
        Vec::new()
    };
    let mut diagnostics = Vec::new();
    if historical {
        diagnostics.push("historical_evidence_not_revalidated".into());
    }
    if historical_recovery_resolved {
        diagnostics.push("historical_close_decision_preserved".into());
    } else if archived && !close_decision_valid {
        diagnostics.push(if close_decision_present {
            "close_decision_not_accepted".into()
        } else {
            "lifecycle_cleanup_required".into()
        });
    }
    let retry_recovery_pending =
        !archived && retry_recovery_pending_is_valid(&root, &contract, Some(runtime));
    let amendment_provenance_matches = amendment_history.last().is_some_and(|tail| {
        let before_edit = summary["checkpointEvidence"]
            .as_array()
            .and_then(|entries| entries.iter().find(|entry| entry["stage"] == "before_edit"));
        let revalidation = summary["checkpointEvidence"].as_array().and_then(|entries| {
            entries
                .iter()
                .rfind(|entry| entry["stage"] == "contract_amendment_revalidation")
        });
        let original = amendment_history
            .iter()
            .find(|receipt| receipt.checkpointed)
            .map(|receipt| &receipt.previous_contract_digest);
        match (before_edit, revalidation, original) {
            (Some(before_edit), Some(revalidation), Some(original)) => {
                tail.checkpointed
                    && tail.new_contract_digest == contract_digest_value
                    && [before_edit, revalidation].iter().all(|record| {
                        record["schemaVersion"] == 1
                            && record["recorded"] == true
                            && record["repositoryId"] == contract.repository_id
                            && record["workItemId"] == work_item_id
                    })
                    && super::contract_amendment::validate_transition_chain(
                        &root,
                        work_item_id,
                        &amendment_history,
                        Some(&contract_digest_value),
                    )
                    .is_ok()
                    && before_edit["contractHash"] == serde_json::json!(original)
                    && revalidation["contractHash"] == serde_json::json!(contract_digest_value)
                    && revalidation["previousContractHash"]
                        == serde_json::json!(tail.previous_contract_digest)
                    && revalidation["originalBeforeEditContractHash"]
                        == serde_json::json!(original)
                    && revalidation["repositorySnapshotDigest"]
                        == serde_json::json!(tail.repository_snapshot_digest)
                    && revalidation["verificationStarted"]
                        == serde_json::json!(tail.verification_started)
                    && revalidation["invalidatedRequiredChecks"]
                        == serde_json::json!(tail.invalidated_required_checks)
                    && summary["verificationInvalidatedByContractAmendment"]
                        ["invalidatedRequiredChecks"]
                        == serde_json::json!(tail.invalidated_required_checks)
            }
            _ => false,
        }
    });
    let material_recovery_diagnostic_scope = amended_material_review_holds_verification;
    macro_rules! recovery_guard {
        ($code:literal, $condition:expr) => {{
            let ready = $condition;
            if !ready && material_recovery_diagnostic_scope {
                diagnostics.push(concat!("material_recovery_guard:", $code).into());
            }
            ready
        }};
    }
    let first_material_review_pending = summary["materialReviewReceipt"].is_null()
        && summary["materialReviewReceiptHistory"].is_null()
        && fs::symlink_metadata(
            root.join(".ai/evidence/material-inspection-review")
                .join(work_item_id),
        )
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    let material_preflight_refresh_binding = !preflight_binding_current
        && summary["preflightContractDigest"].as_str() == Some(contract_digest_string.as_str())
        && matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
        && summary["preflightRepositorySnapshotDigest"]
            .as_str()
            .is_some_and(|digest| {
                digest.parse::<Digest>().is_ok() && digest != snapshot_digest_string
            })
        && material_review_decision_available
        && (first_material_review_pending
            || material_unknowns.contains(&"material_review_receipt_stale".into()));
    let retry_material_preflight_refresh_ready = retry_recovery_pending
        && material_preflight_refresh_binding
        && !archived
        && !historical
        && lifecycle_phase == "checkpointed"
        && !blocking
        && !material_projection_unavailable
        && !material_blocked_by_finding
        && !malformed_evidence
        && !amendment_review_required;
    let amendment_material_recovery_context = amended_material_review_holds_verification
        && !historical
        && recovery_guard!("exclusive_governance_red", blockers == ["governance_red"])
        && recovery_guard!("single_checkpoint", summary["checkpointCount"] == 1)
        && recovery_guard!(
            "sensitive_amendment",
            amendment_history
                .iter()
                .any(|receipt| receipt.policy_review_required)
        )
        && recovery_guard!("amendment_provenance", amendment_provenance_matches)
        && recovery_guard!(
            "current_amendment_binding",
            summary["verificationInvalidatedByContractAmendment"]["contractHash"].as_str()
                == Some(contract_digest_string.as_str())
        )
        && recovery_guard!(
            "current_preflight",
            preflight_binding_current || material_preflight_refresh_binding
        )
        && recovery_guard!(
            "current_human_review",
            super::governance_controls::preflight_decision_evidence_state(
                &root,
                work_item_id,
                &contract_digest_value,
            ) == super::governance_controls::PreflightDecisionEvidenceState::Valid
        )
        && recovery_guard!("material_projection", !material_projection_unavailable)
        && recovery_guard!("no_finding", !material_blocked_by_finding)
        && recovery_guard!("evidence_shape", !malformed_evidence)
        && recovery_guard!("historical_input_integrity", {
            super::verification_evidence_state_with_projected_digest(
                &root,
                &contract,
                snapshot,
                false,
                Some(runtime),
                Some(snapshot_digest_value),
            )
                .is_ok_and(|state| {
                    if state == EvidenceState::Missing {
                        return true;
                    }
                    match super::amendment_invalidated_verification_is_complete_history(
                        &root,
                        &contract,
                        &contract_digest_value,
                        snapshot,
                    ) {
                        Ok(ready) => ready,
                        Err(error) => match super::amendment_invalidated_verification_requires_fresh_execution(
                            &root,
                            &contract,
                            &contract_digest_value,
                            snapshot,
                            runtime,
                        ) {
                            Ok(true) => {
                                diagnostics.push("historical_execution_identity_unverifiable: FreshExecutionRequired; old command digests remain unequal and cannot prove Complete; collect current evidence without reconstructing historical cwd/environment or authenticating the unavailable old binary".into());
                                true
                            }
                            _ => {
                                diagnostics.push(format!(
                                    "historical verification recovery rejected: {error}"
                                ));
                                false
                            }
                        },
                    }
                })
        })
        && recovery_guard!(
            "no_conflicting_recovery",
            matches!(
                load_recovery_decision(&root, work_item_id, Some(runtime)),
                Ok(None)
            )
        )
        && recovery_guard!(
            "current_material_review",
            material_review_decision_available
                || (review_receipt_digest.is_some()
                    && material_unknowns.is_empty()
                    && raw_scanner_unknowns == ["repository_material_inspection_unavailable"])
        );
    let amendment_material_recovery_ready =
        amendment_material_recovery_context && preflight_binding_current;
    let amendment_material_preflight_refresh_ready =
        amendment_material_recovery_context && material_preflight_refresh_binding;
    if amendment_material_preflight_refresh_ready {
        diagnostics.push("material_recovery_guard:current_preflight".into());
    }
    let supersede_archive_ready = !archived
        && matches!(
            load_recovery_decision(&root, work_item_id, Some(runtime)),
            Ok(Some(decision)) if decision.decision == "supersede"
        );
    let mut historical_closeout_hold = None;
    let mut safe_actions = if historical_recovery_resolved {
        vec!["read_outcome".into()]
    } else if archived && !close_decision_valid {
        let mut actions = Vec::new();
        if effective_resource_context.is_some() {
            let finalization_path = resource_finalization_decision_path(&root, work_item_id);
            let finalization = if fs::symlink_metadata(&finalization_path).is_err() {
                ArchivedFinalizationAdvice::Missing
            } else {
                archived_finalization_advice(verify_resource_finalization_internal(
                    &root,
                    work_item_id,
                    Some(runtime),
                ))
            };
            match finalization {
                ArchivedFinalizationAdvice::HistoricalUnverifiable(code) => {
                    if crate::historical_material_finalization_rule::hold_historical_material_finalization!(
                        archived,
                        close_decision_valid,
                        true
                    ) {
                        historical_closeout_hold = code.historical_unverifiable_reason();
                    }
                }
                ArchivedFinalizationAdvice::HumanClose
                | ArchivedFinalizationAdvice::HumanCloseWithRetentionCitation => {
                    actions.extend(["finalize_verify", "close"].into_iter().map(str::to_owned))
                }
                ArchivedFinalizationAdvice::Retained => actions.extend(
                    [
                        "cleanup_resources",
                        "record_finalization",
                        "finalize_verify",
                        "close_after_cleanup",
                    ]
                    .into_iter()
                    .map(str::to_owned),
                ),
                ArchivedFinalizationAdvice::Missing => actions.extend(
                    [
                        "finalize_resources",
                        "record_finalization",
                        "finalize_verify",
                        "close_after_cleanup",
                    ]
                    .into_iter()
                    .map(str::to_owned),
                ),
                ArchivedFinalizationAdvice::Invalid => actions.extend(
                    [
                        "repair_finalization",
                        "finalize_verify",
                        "close_after_cleanup",
                    ]
                    .into_iter()
                    .map(str::to_owned),
                ),
            }
        } else if !ordinary_archive_uncommitted {
            actions.push("close_after_review".into());
        }
        actions
    } else if material_projection_unavailable
        && !archived
        && matches!(
            lifecycle_phase.as_str(),
            "not_ready" | "implementation_active" | "checkpointed" | "finish_ready"
        )
    {
        vec![
            "resolve_blockers".into(),
            "run_preflight".into(),
            "stop".into(),
        ]
    } else if supersede_archive_ready {
        vec!["archive_when_reviewed".into()]
    } else if retry_material_preflight_refresh_ready {
        vec!["run_preflight".into()]
    } else if retry_recovery_pending {
        vec!["run_verification".into()]
    } else if amendment_material_preflight_refresh_ready {
        vec!["run_preflight".into()]
    } else if amendment_material_recovery_ready {
        if material_review_decision_available {
            vec!["record_material_review_decision".into()]
        } else {
            vec!["run_verification".into()]
        }
    } else if blocking {
        vec!["resolve_blockers".into(), "stop".into()]
    } else {
        match lifecycle_phase.as_str() {
            "implementation_active" => vec!["run_preflight".into()],
            "checkpointed" if verification != "verified" => vec!["run_verification".into()],
            "checkpointed" if !governance_control_gaps.is_empty() => {
                vec![
                    "record_governance_controls".into(),
                    "run_verification".into(),
                ]
            }
            "checkpointed" if !preflight_green_current => vec!["run_preflight".into()],
            "checkpointed" => vec!["finish".into(), "run_verification".into()],
            "finish_ready" if verification != "verified" && !preflight_binding_current => {
                vec!["run_preflight".into()]
            }
            "finish_ready" if verification != "verified" => {
                vec!["run_verification".into(), "run_preflight".into()]
            }
            "finish_ready" => vec!["archive_when_reviewed".into(), "run_preflight".into()],
            "archived" => vec!["read_outcome".into()],
            "closed"
                if effective_resource_context.is_none()
                    && matches!(
                        completion_domains
                            .get("resourceCleanup")
                            .map(String::as_str),
                        Some("pending" | "failed")
                    ) =>
            {
                vec!["cleanup_auxiliary_resources".into()]
            }
            "closed" => Vec::new(),
            _ if verification != "verified" => vec!["run_verification".into()],
            _ => vec!["read_outcome".into()],
        }
    };
    if scope_can_refresh_preflight
        && !retry_recovery_pending
        && !amendment_review_required
        && activation_recovery_request.is_none()
    {
        safe_actions.push("run_preflight".into());
    }
    if amendment_review_request_available {
        safe_actions.insert(0, "run_preflight".into());
    }
    let verification_precondition_error = if safe_actions
        .iter()
        .any(|action| action == "run_verification")
        && !archived
    {
        super::check_verification_preconditions_with_projected_digest(
            root.as_path(),
            work_item_id,
            runtime,
            snapshot,
            Some(snapshot_digest_value),
        )
        .err()
    } else {
        None
    };
    let preflight_recovery_available = amendment_review_request_available
        || (!amendment_review_required
            && verification_precondition_error
                .as_ref()
                .is_some_and(|error| {
                    matches!(lifecycle_phase.as_str(), "checkpointed" | "finish_ready")
                        && preflight_can_recover_verification_precondition(error, &summary)
                }));
    if verification_precondition_error.is_some() {
        safe_actions.retain(|action| action != "run_verification");
        if preflight_recovery_available {
            safe_actions.insert(0, "run_preflight".into());
        }
    }
    if amendment_review_required && amendment_checkpointed && !amendment_review_request_available {
        safe_actions.retain(|action| action != "run_preflight");
    }
    if !archived && !matches!(lifecycle_phase.as_str(), "closed" | "recovered") {
        safe_actions.push("record_governance_controls".into());
    }
    if !historical && !close_decision_present {
        safe_actions.push("record_usage".into());
    }
    if !preflight_binding_current
        && red_preflight_material_recheck_ready(
            &summary,
            &contract_digest_string,
            &snapshot_digest_string,
            !archived && !blocking && !amendment_review_required,
            material_review_decision_available
                && !material_projection_unavailable
                && !material_blocked_by_finding,
            super::governance_controls::preflight_decision_evidence_state(
                &root,
                work_item_id,
                &contract_digest_value,
            ) == super::governance_controls::PreflightDecisionEvidenceState::Valid,
        )
    {
        safe_actions.push("run_preflight".into());
    }
    if !archived && !blocking && preflight_binding_current && material_review_decision_available {
        safe_actions.push("record_material_review_decision".into());
    }
    if let Some(error) = &verification_precondition_error {
        unknowns.push("verification_action_preconditions_blocked".into());
        diagnostics.push(error.to_string());
    }
    let recovery_material_diagnosis_required =
        recovery_fresh_review.is_some() && material_projection_unavailable;
    if activation_recovery_request.is_some() {
        safe_actions = vec![
            "plan_activation_recovery".into(),
            "record_activation_recovery".into(),
        ];
        blockers.push("activation_present_baseline_review_required".into());
    } else if let Some((_, preflight_generated)) = &recovery_fresh_review {
        safe_actions = if recovery_material_diagnosis_required {
            vec!["resolve_blockers".into()]
        } else {
            let mut actions = vec!["run_preflight".into()];
            if *preflight_generated {
                actions.push("record_governance_controls".into());
            }
            actions
        };
        blockers.push("activation_recovery_fresh_contract_review_required".into());
    }
    if activation_recovery_request.is_some() || recovery_fresh_review.is_some() {
        blocking = true;
        governance_state = "yellow".into();
        activity_health = "waiting".into();
        unknowns.push("historical_transition_authentication_unknown".into());
        completion_domains.insert("review".into(), "required".into());
    }
    let may_serve_staged_candidate = !archived
        && !retry_recovery_pending
        && !historical
        && activation_recovery_request.is_none()
        && recovery_fresh_review.is_none()
        && !amendment_review_required
        && !preflight_human_decision_required
        && !matches!(
            super::governance_controls::preflight_decision_evidence_state(
                &root,
                work_item_id,
                &contract_digest_value,
            ),
            super::governance_controls::PreflightDecisionEvidenceState::Invalid
                | super::governance_controls::PreflightDecisionEvidenceState::Corrected
        )
        && material_is_only_other_blocker
        && material_unknowns == [super::material_candidate_freeze::MATERIAL_DIRTY_PREREQUISITE];
    let mut staged_freeze_ready = false;
    if may_serve_staged_candidate {
        match super::material_candidate_freeze::staged_candidate_ready(
            &root,
            &contract,
            &contract_digest_value,
            &summary,
            runtime,
        ) {
            Ok(_) if scope_blocked => {}
            Ok(staged) => match super::task_authorization::require_local_candidate_eligibility(
                &root,
                &contract,
                runtime,
                &staged.staged_paths,
            ) {
                Ok(()) => staged_freeze_ready = true,
                Err(error) => diagnostics.push(error.to_string()),
            },
            Err(error) => {
                diagnostics.push(error.to_string());
                safe_actions
                    .retain(|action| action != "run_preflight" && action != "run_verification");
            }
        }
    }
    if staged_freeze_ready {
        safe_actions.retain(|action| {
            !matches!(
                action.as_str(),
                "run_preflight" | "run_verification" | "resolve_blockers"
            )
        });
        safe_actions.insert(0, super::material_candidate_freeze::FREEZE_ACTION.into());
    }
    if may_serve_staged_candidate
        && !scope_blocked
        && !staged_freeze_ready
        && summary["state"].as_str() == Some(SummaryState::Checkpointed.as_str())
        && summary.get("localCandidateCheckpoint").is_none()
        && !super::task_authorization::task_policy_configured(&root, work_item_id)?
        && super::effective_resource_context(&root, work_item_id, &contract)?.is_none()
    {
        safe_actions.retain(|action| action != "resolve_blockers" && action != "run_preflight");
        safe_actions.insert(0, super::material_candidate_freeze::PRESERVE_ACTION.into());
    }
    let task_authorization = super::task_authorization::task_authorization_projection(
        &root,
        work_item_id,
        &contract,
        runtime,
    )?;
    let withdrawn_archive = if task_authorization
        .as_ref()
        .is_some_and(|authority| authority.state == "withdrawn")
    {
        super::lifecycle_lock_guard::archive_transaction::observe_withdrawn_committed_cleanup(
            &root,
            work_item_id,
        )?
    } else {
        None
    };
    let withdrawn_archive_cleanup_held = withdrawn_archive.is_some();
    if let Some(archive) = withdrawn_archive {
        let preserves_close = archive.preserves_close(
            close_decision_valid
                || (!archived
                    && close_decision_is_valid_for_status(
                        &root,
                        work_item_id,
                        &contract.repository_id,
                    )),
            frozen_usage_invalid,
        );
        lifecycle_phase = if preserves_close {
            "closed".into()
        } else {
            archive.phase
        };
        governance_state = "yellow".into();
        activity_health = if preserves_close {
            "inactive"
        } else {
            "waiting"
        }
        .into();
        blocking = !preserves_close;
        completion_domains.insert(
            "closure".into(),
            if preserves_close { "closed" } else { "open" }.into(),
        );
        completion_domains.insert("archiveJournalCleanup".into(), "held".into());
        completion_domains.insert("resourceCleanup".into(), "held".into());
        governance_permissions = vec!["read_status".into(), "read_outcome".into()];
        source_digests.insert("archiveManifest".into(), archive.manifest_digest);
        progress_facts.insert(
            "archiveCleanupDuplicatesRetained".into(),
            archive.active_duplicates,
        );
        let code = "archive_committed_cleanup_authority_withdrawn";
        if !preserves_close {
            blockers.push(code.into());
        }
        diagnostics.push(format!(
            "{code}: the exact archive manifest and records verified; the journal and any active copies were left untouched. Do not resend archive or run settlement under withdrawn authority. Read the preserved Outcome with `ai-cockpit work-item outcome --repo <repo> --id {work_item_id} --json` (MCP `work_item_outcome`). Only separately authorized cleanup may be considered. Independent Work Items can continue."
        ));
        safe_actions = vec!["read_outcome".into()];
    } else if !archived {
        use super::lifecycle_lock_guard::ordinary_finish::{self, Observation};
        match ordinary_finish::observe_for_status(&root, work_item_id, Some(runtime)) {
            Ok(Observation::Absent | Observation::Complete) => {}
            Ok(Observation::Pending) => {
                completion_domains.insert("workResult".into(), "pending".into());
                if governance_state != "red" {
                    governance_state = "yellow".into();
                }
                activity_health = "waiting".into();
                governance_permissions.retain(|permission| permission != "review_evidence");
                completion_domains.insert("review".into(), "required".into());
                let finish_still_authorized = match &task_authorization {
                    None => true,
                    Some(task) => {
                        task.state == "active"
                            && contract
                                .task_authorization_policy()
                                .ok()
                                .flatten()
                                .is_some_and(|policy| {
                                    policy
                                        .allowed_actions
                                        .iter()
                                        .any(|action| action == "finish")
                                })
                    }
                };
                safe_actions.retain(|action| finish_still_authorized && action == "finish");
                if safe_actions.is_empty() {
                    blocking = true;
                    safe_actions.push("stop".into());
                    diagnostics.push("ordinary_finish_publication_pending: finish is not currently admitted; preserve the existing evidence".into());
                } else {
                    diagnostics.push(
                        "ordinary_finish_publication_pending: resume the exact native finish"
                            .into(),
                    );
                }
            }
            Ok(Observation::Invalidated) => {
                lifecycle_phase = "invalidated".into();
                governance_state = "red".into();
                activity_health = "inactive".into();
                blocking = true;
                governance_permissions.retain(|permission| permission != "review_evidence");
                completion_domains.insert("workResult".into(), "invalidated".into());
                completion_domains.insert("review".into(), "required".into());
                safe_actions = vec!["stop".into()];
                diagnostics.push(ordinary_finish::INVALIDATED.into());
            }
            Err(ObserverError::State { message, .. })
                if message == "verification_publication_busy" =>
            {
                governance_state = if governance_state == "red" {
                    "red"
                } else {
                    "yellow"
                }
                .into();
                activity_health = "waiting".into();
                blocking = true;
                governance_permissions.retain(|permission| permission != "review_evidence");
                completion_domains.insert("workResult".into(), "pending".into());
                completion_domains.insert("review".into(), "required".into());
                safe_actions = vec!["stop".into()];
                diagnostics.push("ordinary_finish_publication_busy: a current writer holds this Work Item; recheck after it releases the lock. Do not resend the operation. Independent Work Items can continue.".into());
            }
            Err(error) => {
                lifecycle_phase = "unknown".into();
                governance_state = "red".into();
                activity_health = "degraded".into();
                blocking = true;
                governance_permissions.retain(|permission| permission != "review_evidence");
                completion_domains.insert("workResult".into(), "unknown".into());
                completion_domains.insert("review".into(), "required".into());
                safe_actions = vec!["stop".into()];
                diagnostics.push(format!("ordinary_finish_publication_unconfirmed: {error}"));
            }
        }
    }
    if !withdrawn_archive_cleanup_held && let Some(terminal) = terminal_archive {
        if lifecycle_phase == "archived" || terminal.retirement_receipt_digest.is_some() {
            lifecycle_phase = terminal.phase;
        }
        source_digests.insert("archiveManifest".into(), terminal.manifest_digest);
        diagnostics.push(TERMINAL_ARCHIVE_RESULT_VERIFIED.into());
        if let Some(receipt_digest) = terminal.retirement_receipt_digest {
            source_digests.insert("retirementReceipt".into(), receipt_digest);
            verification = "not_ready".into();
            if governance_state == "green" {
                governance_state = "yellow".into();
            }
            completion_domains.insert("verification".into(), "not_verified".into());
            diagnostics.push(
                "terminal_retirement_receipt_verified: The exact saved retirement receipt does not attest verification or an ordinary close."
                    .into(),
            );
            governance_permissions = vec!["read_status".into(), "read_outcome".into()];
            safe_actions = vec!["stop".into()];
        }
    }
    if let Some(code) = historical_closeout_hold {
        governance_state = "red".into();
        activity_health = "waiting".into();
        blocking = true;
        blockers.push(code.into());
        completion_domains.insert("resourceCleanup".into(), "held".into());
        governance_permissions = vec!["read_status".into(), "read_outcome".into()];
        safe_actions = vec!["read_outcome".into()];
        diagnostics.push(format!("{code}: preserve the original evidence; no same-Work-Item retry, cleanup, or close is available. Independent work requires a fresh Work Item and normal authorization."));
    }
    if !archived
        && !historical
        && lifecycle_phase == "implementation_active"
        && safe_actions.iter().any(|action| action == "run_preflight")
    {
        match super::lifecycle::prepared_retry_hold(&root, work_item_id, &contract.repository_id) {
            Ok(None) => {}
            hold => {
                let cause = match hold {
                    Ok(Some(cause)) => cause,
                    _ => "prepared_start_retry_observation_unavailable",
                };
                governance_state = "red".into();
                activity_health = "waiting".into();
                blocking = true;
                blockers.push(cockpit_protocol::PREPARED_START_RETRY_HOLD_BLOCKER.into());
                blockers.push(cause.into());
                diagnostics.push(format!("{cause}: prepared start is paused. Resolve the original blocker before explicitly retrying this Work Item; independent work may continue."));
                safe_actions.insert(0, "resolve_blockers".into());
            }
        }
    }
    let waiting = [
        (
            crate::governance::rule_approval::rule_change_awaiting(&root, work_item_id),
            crate::governance::rule_approval::AWAITING_BLOCKER,
            "A project rule change is waiting for the responsible person's decision. Stop this Work Item's publication and wait for their instruction; independent work may continue.",
        ),
        (
            crate::governance::branch_publication::branch_publication_awaiting(&root, work_item_id),
            "branch_publication_awaits_approval",
            "A branch publication is waiting for the responsible person's decision. Stop this Work Item's publication and wait for their instruction; independent work may continue.",
        ),
    ];
    let approval_waiting = waiting.iter().any(|(pending, ..)| *pending);
    for (_, blocker, diagnostic) in waiting.iter().filter(|(pending, ..)| *pending) {
        if governance_state != "red" {
            governance_state = "yellow".into();
        }
        activity_health = "waiting".into();
        blocking = true;
        blockers.push((*blocker).into());
        diagnostics.push((*diagnostic).into());
        safe_actions.insert(0, "resolve_blockers".into());
    }
    if summary["activationRecovery"]["historicalTransitionAuthentication"] == "unknown" {
        unknowns.push("historical_transition_authentication_unknown".into());
    }
    unknowns.sort();
    unknowns.dedup();
    let effective_unknowns = unknowns.clone();
    let recommended_action = safe_actions
        .iter()
        .find(|action| action.as_str() != "refresh_status")
        .cloned()
        .or_else(|| safe_actions.first().cloned());
    safe_actions.push("refresh_status".into());
    safe_actions.sort();
    safe_actions.dedup();
    let human_decision_required = approval_waiting
        || !withdrawn_archive_cleanup_held
            && (activation_recovery_request.is_some()
                || (!recovery_material_diagnosis_required
                    && (recovery_fresh_review.is_some()
                        || human_decision_required(
                            preflight_human_decision_required,
                            preflight_recovery_available,
                            amendment_review_required,
                            &safe_actions,
                        ))));
    let mut action_explanation = work_item_action_explanation(
        &contract.repository_id,
        work_item_id,
        &contract_digest_value,
        snapshot_digest_value,
        runtime,
        contract.operation.as_deref(),
        effective_resource_context.is_some(),
        &lifecycle_phase,
        &verification,
        blocking,
        human_decision_required,
        &blockers,
        &unknowns,
        &missing_evidence,
        &evidence_freshness,
        &safe_actions,
        recommended_action,
        malformed_evidence,
    )?;
    if !attempt_advisories.is_empty() {
        action_explanation.issues.push(action_issue(
            super::lifecycle::VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE,
            "Supplementary verification history could not be read; this does not determine cleanup or change the formal result.",
        ));
    }
    unknowns.extend(attempt_advisories);
    unknowns.sort();
    unknowns.dedup();
    let mut status_value = serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": contract.repository_id,
        "workItemId": work_item_id,
        "baseCommit": base_commit,
        "branch": branch,
        "lifecyclePhase": lifecycle_phase,
        "governanceState": governance_state,
        "activityHealth": activity_health,
        "blocking": blocking,
        "humanDecisionRequired": human_decision_required,
        "progressFacts": progress_facts,
        "blockers": blockers,
        "missingEvidence": missing_evidence,
        "dependencies": dependencies,
        "humanDecisions": human_decisions,
        "risks": risks,
        "verification": verification,
        "completionDomains": completion_domains,
        "governancePermissions": governance_permissions,
        "sourceDigests": source_digests,
        "unknowns": unknowns,
        "rawScannerUnknowns": raw_scanner_unknowns,
        "materialManifestDigest": material_manifest_digest,
        "reviewReceiptDigest": review_receipt_digest,
        "reviewAssurance": review_assurance,
        "effectiveUnknowns": effective_unknowns,
        "diagnostics": diagnostics,
        "snapshotDigest": snapshot_digest_value,
        "evidenceFreshness": evidence_freshness,
        "lastVerificationAt": last_verification_at,
        "updatedAt": updated_at,
        "safeActions": safe_actions,
        "actionExplanation": action_explanation,
        "historical": historical,
    });
    if let Some(task) = &task_authorization {
        status_value["taskAuthorization"] =
            serde_json::to_value(task).map_err(|error| ObserverError::State {
                path: contract_path.clone(),
                message: error.to_string(),
            })?;
    }
    let status_digest =
        cockpit_protocol::digest_json(&status_value).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    Ok(WorkItemStatusSnapshot {
        schema_version: 1,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        base_commit,
        branch,
        lifecycle_phase,
        governance_state,
        activity_health,
        blocking,
        human_decision_required,
        progress_facts,
        blockers,
        missing_evidence,
        dependencies,
        human_decisions,
        risks,
        verification,
        completion_domains,
        governance_permissions,
        source_digests,
        unknowns,
        raw_scanner_unknowns,
        material_manifest_digest,
        review_receipt_digest,
        review_assurance,
        effective_unknowns,
        diagnostics,
        snapshot_digest: snapshot_digest_value.clone(),
        evidence_freshness,
        last_verification_at,
        updated_at,
        safe_actions,
        action_explanation: Some(action_explanation),
        task_authorization,
        status_digest,
        historical,
    })
}

pub fn work_item_status_index_with_runtime(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<WorkItemStatusIndex, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let repository_snapshot_digest = snapshot_digest(&snapshot)?;
    let expected_repository_id = repository_id(&root).to_string();

    let mut work_item_ids = BTreeMap::<String, ()>::new();
    for id in super::legacy_closeout_source::obligation_ids(&root)? {
        work_item_ids.insert(id, ());
    }
    let mut index_unknowns = Vec::new();
    let mut index_diagnostics = Vec::new();
    for relative in [".ai/work-items/active", ".ai/work-items/archive"] {
        let directory = root.join(relative);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                index_unknowns.push(format!("work_item_directory_unreadable:{relative}"));
                index_diagnostics
                    .push(format!("work_item_directory_unreadable:{relative}:{error}"));
                continue;
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(work_item_id) = name.strip_suffix(".contract.json") else {
                continue;
            };
            let is_regular = fs::symlink_metadata(entry.path())
                .ok()
                .is_some_and(|metadata| metadata.file_type().is_file());
            if is_regular {
                work_item_ids.insert(work_item_id.to_string(), ());
            } else {
                index_unknowns.push(format!("contract_not_regular:{work_item_id}"));
            }
        }
    }

    let mut counts = BTreeMap::from([
        ("green".into(), 0_u64),
        ("red".into(), 0_u64),
        ("unknown".into(), 0_u64),
        ("yellow".into(), 0_u64),
    ]);
    let mut items = Vec::with_capacity(work_item_ids.len());
    for work_item_id in work_item_ids.keys() {
        let entry = match work_item_status_snapshot_with_snapshot(
            &root,
            work_item_id,
            runtime,
            Some((&snapshot, &repository_snapshot_digest)),
        ) {
            Ok(status) => {
                let status_digest = status.status_digest.clone();
                WorkItemStatusIndexEntry {
                    work_item_id: work_item_id.clone(),
                    governance_state: status.governance_state.clone(),
                    status_digest,
                    unknowns: status.unknowns.clone(),
                    diagnostics: status.diagnostics.clone(),
                    status: Some(status),
                }
            }
            Err(error) => {
                let unknowns = vec!["status_projection_failed".into()];
                let diagnostics = vec![format!("status_projection_failed:{error}")];
                let stable = serde_json::json!({
                    "workItemId": work_item_id,
                    "governanceState": "unknown",
                    "unknowns": unknowns,
                    "diagnostics": diagnostics,
                });
                let status_digest = cockpit_protocol::digest_json(&stable).map_err(|error| {
                    ObserverError::State {
                        path: root.clone(),
                        message: error.to_string(),
                    }
                })?;
                WorkItemStatusIndexEntry {
                    work_item_id: work_item_id.clone(),
                    governance_state: "unknown".into(),
                    status_digest,
                    status: None,
                    unknowns,
                    diagnostics,
                }
            }
        };
        *counts.entry(entry.governance_state.clone()).or_default() += 1;
        items.push(entry);
    }
    index_unknowns.sort();
    index_unknowns.dedup();
    index_diagnostics.sort();
    index_diagnostics.dedup();
    index_diagnostics.push(format!("work_items_aggregated:{}", items.len()));
    let stable = serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": expected_repository_id,
        "snapshotDigest": repository_snapshot_digest,
        "counts": counts,
        "items": items,
        "unknowns": index_unknowns,
        "diagnostics": index_diagnostics,
    });
    let index_digest =
        cockpit_protocol::digest_json(&stable).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;

    Ok(WorkItemStatusIndex {
        schema_version: 1,
        repository_id: expected_repository_id,
        snapshot_digest: repository_snapshot_digest,
        counts,
        items,
        unknowns: index_unknowns,
        diagnostics: index_diagnostics,
        index_digest,
    })
}

#[cfg(test)]
mod transition_index_tests {
    use super::*;
    use serde_json::json;

    fn legacy_receipt(work_item_id: &str, repository_id: &str) -> serde_json::Value {
        json!({
            "schemaVersion": 1,
            "receiptId": format!("{work_item_id}-receipt"),
            "operationId": format!("{work_item_id}-operation"),
            "repositoryId": repository_id,
            "workItemId": work_item_id,
            "runtimeVersion": "legacy-runtime",
            "runtimeDigest": Digest::sha256_bytes(b"legacy-runtime"),
            "provider": "github",
            "pullRequest": {
                "number": 1,
                "url": format!("https://example.invalid/{work_item_id}"),
                "headRevision": "head",
                "baseBranch": "main",
                "baseRemote": "origin",
                "baseRevision": "base"
            },
            "branch": {
                "name": format!("feature/{work_item_id}"),
                "remote": "origin",
                "headRevision": "head"
            },
            "worktree": {
                "worktreeId": format!("worktree-{work_item_id}"),
                "path": format!("/tmp/{work_item_id}"),
                "branch": format!("feature/{work_item_id}"),
                "headRevision": "head"
            },
            "before": {
                "pullRequest": "unmerged",
                "branch": "present",
                "worktree": "clean"
            },
            "after": {
                "pullRequest": "unmerged",
                "branch": "present",
                "worktree": "clean"
            },
            "result": {
                "disposition": "blocked",
                "failureCodes": ["unmerged_pull_request"],
                "unknownCodes": []
            },
            "actor": "human:test",
            "authoritySource": "test",
            "reason": "transition index counter fixture",
            "timestamp": "2026-09-08T00:00:00Z"
        })
    }

    #[test]
    fn historical_finalization_transition_is_parsed_once_per_observation() {
        let root = tempfile::tempdir().expect("tempdir");
        let decisions = root.path().join(".ai/decisions");
        fs::create_dir_all(&decisions).expect("decisions");
        let repository_id = repository_id(root.path()).to_string();
        let predecessor = legacy_receipt("WI-INDEX-ALPHA", &repository_id);
        let mut head = predecessor.clone();
        head["receiptId"] = "WI-INDEX-ALPHA-head".into();
        head["operationId"] = "WI-INDEX-ALPHA-head-operation".into();
        head["before"] = predecessor["after"].clone();
        head["after"]["pullRequest"] = "merged".into();
        head["result"] = json!({
            "disposition": "retained",
            "failureCodes": [],
            "unknownCodes": []
        });
        let transition = json!({
            "schemaVersion": 1,
            "transitionId": "WI-INDEX-ALPHA-transition-1",
            "sequence": 1,
            "predecessorReceiptDigest": cockpit_protocol::digest_json(&predecessor).expect("digest"),
            "receipt": head
        });
        let transition_digest = cockpit_protocol::digest_json(&transition).expect("digest");
        fs::write(
            decisions.join(format!(
                "WI-INDEX-ALPHA.finalize.{}.json",
                transition_digest
                    .to_string()
                    .strip_prefix("sha256:")
                    .expect("sha256 prefix")
            )),
            serde_json::to_vec_pretty(&transition).expect("encode"),
        )
        .expect("transition");

        let first =
            FinalizationTransitionIndex::from_directory(root.path()).expect("first observation");
        assert_eq!(first.parsed_transition_count(), 1);

        let second =
            FinalizationTransitionIndex::from_directory(root.path()).expect("second observation");
        assert_eq!(second.parsed_transition_count(), 1);
    }

    #[test]
    fn indexed_resolution_preserves_canonical_error_precedence() {
        let root = tempfile::tempdir().expect("tempdir");
        let decisions = root.path().join(".ai/decisions");
        fs::create_dir_all(&decisions).expect("decisions");
        fs::write(
            decisions.join("WI-INDEX-ALPHA.finalize.malformed.json"),
            b"{malformed",
        )
        .expect("malformed transition");

        let index = FinalizationTransitionIndex::from_directory(root.path()).expect("index");
        let error = crate::resolve_resource_finalization_head_with_index(
            root.path(),
            "WI-INDEX-ALPHA",
            &index,
        )
        .expect_err("missing canonical receipt must fail");
        assert!(
            matches!(error, ObserverError::State { path, .. } if path.ends_with("WI-INDEX-ALPHA.finalize.json"))
        );
    }
}

#[cfg(test)]
mod status_snapshot_observation_tests {
    use super::*;
    use crate::unbound_verification_fixture::run_unbound_verification;
    use crate::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest, WorkItemStartOptions, attach,
        checkpoint_work_item, preflight_work_item, record_verification_with_runtime,
        require_current_action_admission, start_work_item_with_options,
    };

    #[test]
    fn per_item_status_keeps_outcome_on_the_same_observation() {
        assert_status_keeps_outcome_on_the_same_observation(false);
    }

    #[test]
    fn per_item_status_keeps_outcome_on_the_same_dirty_observation() {
        assert_status_keeps_outcome_on_the_same_observation(true);
    }

    fn assert_status_keeps_outcome_on_the_same_observation(initially_dirty: bool) {
        let checkout = crate::tests::initialized_git_fixture();
        let root = checkout.path();
        let tracked_source = root.join("README.md");
        fs::write(&tracked_source, "original source\n").expect("original source");
        git_text(root, &["add", "README.md"]).expect("stage source");
        git_text(
            root,
            &[
                "-c",
                "user.name=status fixture",
                "-c",
                "user.email=status@example.invalid",
                "commit",
                "-qm",
                "capture source baseline",
            ],
        )
        .expect("commit source");
        attach(root).expect("attach checkout");
        let id = "WI-STATUS-SNAPSHOT";
        let runtime = RuntimeContext {
            runtime_version: "0.1.0".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"status-snapshot-runtime"),
        };
        let scope = vec!["README.md".into()];
        start_work_item_with_options(
            root,
            id,
            "inspect one status observation",
            "report one coherent verification and source result",
            &scope,
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["status reports the observed verification".into()],
                required_evidence_classes: vec!["verification".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start Work Item");
        if initially_dirty {
            fs::write(&tracked_source, "first worktree version\n").expect("initial dirty source");
        }
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{id}.contract.json"));
        preflight_work_item(root, &contract_path).expect("preflight");
        checkpoint_work_item(root, id).expect("checkpoint");
        let run = run_unbound_verification(
            root,
            &RepositoryVerificationRequest {
                node_id: "status-snapshot".into(),
                program: "git".into(),
                args: vec!["--version".into()],
                scope,
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("native verification");
        record_verification_with_runtime(
            root,
            id,
            &serde_json::to_value(&run.receipt).expect("encode native receipt"),
            &runtime,
            &run.final_snapshot,
        )
        .expect("record verification");
        let before = work_item_status_snapshot_with_runtime(root, id, &runtime)
            .expect("status before source change");
        assert_eq!(before.verification, "verified");
        assert_eq!(
            cockpit_git::GitRepository::discover(root)
                .expect("locate fixture repository")
                .snapshot()
                .expect("observe fixture source")
                .changed_paths
                .iter()
                .any(|path| path == "README.md"),
            initially_dirty
        );

        let in_flight = crate::lifecycle_lock_guard::read_committed(root, id, |root| {
            work_item_status_in_view(root, id, &runtime, None, || {
                fs::write(&tracked_source, "updated source\n").expect("change after capture");
            })
        })
        .expect("status spanning a source change");
        assert_eq!(in_flight.snapshot_digest, before.snapshot_digest);
        assert_eq!(
            in_flight.verification, "verified",
            "Outcome must not observe newer source than the status snapshot digest"
        );

        let after = work_item_status_snapshot_with_runtime(root, id, &runtime)
            .expect("independent status after source change");
        assert_ne!(after.snapshot_digest, in_flight.snapshot_digest);
        assert_eq!(after.verification, "not_ready");
        assert!(
            after
                .unknowns
                .iter()
                .any(|unknown| unknown == "evidence_stale")
        );
        assert!(require_current_action_admission(root, id, "finish", &runtime).is_err());
    }
}
