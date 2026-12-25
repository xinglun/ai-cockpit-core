use super::super::hosted_archive::{
    HostedArchiveHistory, ResourceClosureProof, proves_resource_closure,
};
use super::{
    IncompleteArchive, decision_missing, ordinary_close_shape, ordinary_record,
    ordinary_unbound_archive, valid_archive_evidence,
};
use crate::resource_lifecycle::{
    archived_contract_digest, effective_resource_context, historical_revalidation_close_matches,
};
use crate::{
    documentation_status::{
        bound_pending_recovery_successor, file_is_present, pending_successor_from_supersession,
        verify_active_documentation_verification, verify_closed_documentation_successor,
    },
    historical_compatibility::{
        archive_has_only_retry_history, close_decision_is_valid_for_status,
        is_repository_retry_record, is_stale_recovery_binding_error,
        load_recovery_decision_with_path, read_and_validate_recovery_decision,
        recovery_decision_candidate_paths,
    },
    ordinary_successor_state::{
        OrdinarySuccessorState, read_direct_lineage_with_successor,
        read_unbound_resource_lineage_with_successor,
    },
};
use cockpit_protocol::RecoveryDecisionReceipt;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

fn recovery_reference(root: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|component| match component {
            Component::Normal(part) => part.to_str().filter(|part| !part.contains(['/', '\\'])),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[derive(Clone, Copy)]
pub(super) enum RecoveryState {
    Pending,
    Recovered,
    RecoveredWithoutPredecessorClose,
    Retired,
    AwaitingSuccessorClose { recovered_parity: bool },
    Invalid,
}

pub(super) struct ArchiveRecovery {
    pub(super) decision: String,
    pub(super) successor: String,
    pub(super) state: RecoveryState,
    pub(super) late_parity_owner: Option<bool>,
}

impl ArchiveRecovery {
    pub(super) fn decision_path<'a>(&'a self, close: &'a str) -> &'a str {
        match self.state {
            RecoveryState::Pending | RecoveryState::Retired => close,
            RecoveryState::Recovered
            | RecoveryState::RecoveredWithoutPredecessorClose
            | RecoveryState::AwaitingSuccessorClose { .. }
            | RecoveryState::Invalid => &self.decision,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RevalidationState {
    AwaitingSuccessor,
    AwaitingPredecessorClose,
    Closed,
    UnconfirmedFinalization,
    Invalid,
}

pub(super) struct ArchiveRevalidation {
    pub(super) path: String,
    pub(super) successor: Option<String>,
    pub(super) review_bound_successor: bool,
    pub(super) state: RevalidationState,
}

pub(super) fn archive_revalidations(
    root: &Path,
    repository_id: &str,
    locations: &BTreeMap<String, BTreeSet<String>>,
    hosted: Option<&HostedArchiveHistory>,
) -> BTreeMap<String, ArchiveRevalidation> {
    locations
        .iter()
        .filter(|(_, places)| places.len() == 1 && places.contains("archive"))
        .filter_map(|(id, _)| {
            let close_path = format!(".ai/decisions/{id}.close.json");
            let close = ordinary_record(root, &close_path);
            let marked_close = close
                .as_ref()
                .is_some_and(|close| close.get("historicalRevalidation").is_some());
            let paths = recovery_decision_candidate_paths(root, id, true)
                .ok()
                .map(|(paths, _)| paths);
            let marker = paths
                .as_deref()
                .unwrap_or_default()
                .iter()
                .find_map(|path| {
                    let relative = recovery_reference(root, path)?;
                    ordinary_record(root, &relative)
                        .filter(|receipt| {
                            receipt["successorBindingMode"] == "contract_amendment_revalidation"
                        })
                        .map(|_| relative)
                });
            if !marked_close && marker.is_none() {
                return None;
            }
            let mut review_bound_successor = None;
            let mut checked = || {
                if crate::validate_work_item_id(id).is_err()
                    || crate::legacy_closeout_source::has_obligation(root, id)
                    || !decision_missing(root, id, "cross-checkout-closeout-origin")
                    || !decision_missing(root, id, "cross-checkout-closeout-recovery")
                    || paths.as_ref()?.iter().any(|path| {
                        recovery_reference(root, path)
                            .and_then(|relative| ordinary_record(root, &relative))
                            .is_none()
                    })
                {
                    return None;
                }
                let (path, receipt) = load_recovery_decision_with_path(root, id, None).ok()??;
                if receipt.repository_id != repository_id
                    || receipt.decision != "successor"
                    || receipt.successor_binding_mode.as_deref()
                        != Some("contract_amendment_revalidation")
                    || crate::lifecycle::validate_recovery_successor_binding(root, id, &receipt)
                        .ok()?
                {
                    return None;
                }
                let successor = receipt.successor_work_item_id.as_deref()?;
                let successor_places = locations.get(successor)?;
                if successor_places.len() != 1 {
                    return None;
                }
                let selected_path = recovery_reference(root, &path)?;
                let successor_place = successor_places.first()?;
                let successor_path = format!(".ai/work-items/{successor_place}/{successor}");
                if let Some(history) = hosted
                    && let Some(review) = history.pending_review()
                    && (review.work_item_id == *id || review.work_item_id == successor)
                {
                    let related = [
                        (id.as_str(), "archive"),
                        (successor, successor_place.as_str()),
                    ];
                    if !history.reviewed_archive_matches_source(root, repository_id)
                        || !history.review_record_matches(root, ".ai/project.json", true)
                        || paths.as_ref()?.iter().any(|path| {
                            recovery_reference(root, path).is_none_or(|relative| {
                                !history.review_record_matches(root, &relative, true)
                            })
                        })
                        || !related.into_iter().all(|(item, location)| {
                            history.review_work_item_records_match(root, item, location)
                        })
                    {
                        return None;
                    }
                    review_bound_successor = Some(successor.to_owned());
                }
                let current_digest = receipt.current_contract_digest.as_ref()?.as_str();
                for artifact in ["contract", "summary"] {
                    let record =
                        ordinary_record(root, &format!("{successor_path}.{artifact}.json"))?;
                    if record["repositoryId"].as_str() != Some(repository_id)
                        || record["workItemId"].as_str() != Some(successor)
                        || record["predecessorWorkItemId"].as_str() != Some(id.as_str())
                        || record["predecessorContractDigest"].as_str() != Some(current_digest)
                        || record["recoveryDecisionPath"].as_str() != Some(selected_path.as_str())
                    {
                        return None;
                    }
                }
                let archive = format!(".ai/work-items/archive/{id}");
                let manifest = ordinary_record(root, &format!("{archive}.archive.json"))?;
                if manifest["state"] != "archived"
                    || manifest["closeRequired"] != true
                    || hosted.is_some_and(|history| {
                        history.is_release() && !history.release_archive_matches_checkout(root, id)
                    })
                {
                    return None;
                }
                crate::verify_archive_manifest(root, id, &manifest).ok()?;
                let (contract, _) = archived_contract_digest(root, id).ok()?;
                if contract.repository_id != repository_id || contract.work_item_id != *id {
                    return None;
                }
                let successor_close = !decision_missing(root, successor, "close");
                let successor_verified = successor_places.contains("archive")
                    && valid_archive_evidence(
                        root,
                        successor,
                        repository_id,
                        &format!(".ai/evidence/{successor}.verification.json"),
                    )
                    && crate::status_projection::recovery_successor_resolves_pending_close(
                        root,
                        id,
                        repository_id,
                    );
                let state = if let Some(close) = close.as_ref() {
                    if !successor_verified
                        || !ordinary_close_shape(close)
                        || !close_decision_is_valid_for_status(root, id, repository_id)
                        || !historical_revalidation_close_matches(
                            root,
                            id,
                            repository_id,
                            close,
                            &receipt,
                        )
                    {
                        return None;
                    }
                    let context = effective_resource_context(root, id, &contract).ok()?;
                    if let Some(context) = context {
                        match proves_resource_closure(
                            root,
                            id,
                            repository_id,
                            &context,
                            &manifest,
                            close,
                            hosted,
                        ) {
                            ResourceClosureProof::Proven => RevalidationState::Closed,
                            ResourceClosureProof::Unconfirmed => {
                                RevalidationState::UnconfirmedFinalization
                            }
                            ResourceClosureProof::Invalid => return None,
                        }
                    } else if !decision_missing(root, id, "finalize")
                        || !decision_missing(root, id, "finalize-recovery")
                        || close.get("resourceFinalizationHeadPath").is_some()
                    {
                        return None;
                    } else {
                        RevalidationState::Closed
                    }
                } else if !decision_missing(root, id, "close")
                    || (successor_close && !successor_verified)
                {
                    return None;
                } else if successor_verified {
                    RevalidationState::AwaitingPredecessorClose
                } else {
                    RevalidationState::AwaitingSuccessor
                };
                Some(ArchiveRevalidation {
                    path: selected_path,
                    successor: Some(successor.to_owned()),
                    review_bound_successor: review_bound_successor.is_some(),
                    state,
                })
            };
            let checked = checked();
            Some((
                id.clone(),
                checked.unwrap_or_else(|| ArchiveRevalidation {
                    path: marker.unwrap_or(close_path),
                    review_bound_successor: review_bound_successor.is_some(),
                    successor: review_bound_successor,
                    state: RevalidationState::Invalid,
                }),
            ))
        })
        .collect()
}

pub(super) fn unverifiable_legacy_recovery(
    root: &Path,
    id: &str,
    repository_id: &str,
    paths: &[std::path::PathBuf],
) -> Option<String> {
    let [path] = paths else { return None };
    let relative = recovery_reference(root, path)?;
    let record = ordinary_record(root, &relative)?;
    let repository_matches = record["repositoryId"].as_str()? == repository_id;
    let lacks_bindings = ["predecessorContractDigest", "predecessorSummaryDigest"]
        .iter()
        .any(|field| record.get(field).is_none());
    let rejects_legacy = match record["decision"].as_str()? {
        "retry" => repository_matches,
        "supersede" | "successor" => !repository_matches,
        _ => false,
    };
    (rejects_legacy
        && lacks_bindings
        && record["schemaVersion"] == 1
        && record["workItemId"] == id
        && record["predecessorWorkItemId"] == id
        && decision_missing(root, id, "close"))
    .then_some(relative)
}

pub(super) fn rejects_recovered_supersession(root: &Path, id: &str, repository_id: &str) -> bool {
    let rejected = || -> Option<bool> {
        let (paths, _) = recovery_decision_candidate_paths(root, id, true).ok()?;
        let mut has_supersession = false;
        for path in paths {
            let relative = recovery_reference(root, &path)?;
            has_supersession |= ordinary_record(root, &relative)?["decision"] == "supersede";
        }
        if !has_supersession {
            return None;
        }
        let (selected, receipt) = match load_recovery_decision_with_path(root, id, None) {
            Ok(Some(decision)) => decision,
            Err(error) => {
                return Some(matches!(
                    recovery_decision_error_code(&error),
                    Some(
                        "candidate_digest_mismatch"
                            | "identity_mismatch"
                            | "predecessor_contract_mismatch"
                            | "predecessor_summary_mismatch"
                            | "predecessor_outcome_mismatch"
                            | "predecessor_events_mismatch"
                            | "successor_identity_invalid"
                            | "successor_binding_missing"
                            | "successor_binding_invalid"
                            | "successor_binding_mismatch"
                    )
                ));
            }
            Ok(None) => return None,
        };
        let successor = receipt.successor_work_item_id.as_deref()?;
        if receipt.decision != "supersede"
            || receipt.repository_id != repository_id
            || !decision_missing(root, successor, "close")
            || !decision_missing(root, successor, "retirement")
        {
            return None;
        }
        let contract = ordinary_record(
            root,
            &format!(".ai/work-items/active/{successor}.contract.json"),
        )?;
        let summary = ordinary_record(
            root,
            &format!(".ai/work-items/active/{successor}.summary.json"),
        )?;
        let has_superseded_close = ordinary_record(root, &format!(".ai/decisions/{id}.close.json"))
            .is_some_and(|close| {
                close["humanDecision"] == "superseded"
                    && close["structuredDecision"]["decision"] == "superseded"
                    && close_decision_is_valid_for_status(root, id, repository_id)
            });
        if !has_superseded_close {
            return Some(true);
        }
        let relative = recovery_reference(root, &selected)?;
        proves_recovered_parity(root, id, &relative, &receipt, &contract, &summary)
            .map(|proven| !proven)
    };
    rejected().unwrap_or(false)
}

pub(super) fn local_archive_recoveries(
    root: &Path,
    repository_id: &str,
    locations: &BTreeMap<String, BTreeSet<String>>,
    revalidations: &BTreeMap<String, ArchiveRevalidation>,
    incomplete: &mut BTreeMap<String, IncompleteArchive>,
) -> Option<BTreeMap<String, ArchiveRecovery>> {
    let mut recoveries = BTreeMap::new();
    for (id, places) in locations {
        if places.len() != 1 || !places.contains("archive") || revalidations.contains_key(id) {
            continue;
        }
        let manifest = format!(".ai/work-items/archive/{id}.archive.json");
        let Some(manifest) = ordinary_record(root, &manifest) else {
            continue;
        };
        if !matches!(manifest["state"].as_str(), Some("archived" | "superseded"))
            || crate::legacy_closeout_source::has_obligation(root, id)
            || !decision_missing(root, id, "cross-checkout-closeout-origin")
            || !decision_missing(root, id, "cross-checkout-closeout-recovery")
        {
            continue;
        }
        let (paths, _) = recovery_decision_candidate_paths(root, id, true).ok()?;
        if paths.is_empty() || archive_has_only_retry_history(root, id, repository_id, &paths) {
            continue;
        }
        crate::validate_work_item_id(id).ok()?;
        let mut links_successor = false;
        for path in &paths {
            let record = ordinary_record(root, &recovery_reference(root, path)?)?;
            links_successor |=
                matches!(record["decision"].as_str(), Some("successor" | "supersede"));
        }
        if let Some(relative) = unverifiable_legacy_recovery(root, id, repository_id, &paths) {
            incomplete.insert(
                id.clone(),
                IncompleteArchive::UnverifiableLegacyRecovery(relative),
            );
            continue;
        }
        let (selected, receipt) = match load_recovery_decision_with_path(root, id, None) {
            Ok(Some(decision)) => decision,
            Err(error) if paths.len() == 1 && links_successor => {
                let decision = recovery_reference(root, &paths[0])?;
                let finding = match recovery_decision_error_code(&error) {
                    Some("identity_mismatch") => {
                        IncompleteArchive::RecoveryIdentityMismatch(decision)
                    }
                    Some(
                        "successor_identity_invalid"
                        | "successor_binding_missing"
                        | "successor_binding_invalid"
                        | "successor_binding_mismatch",
                    ) => IncompleteArchive::InvalidRecoverySuccessor(decision),
                    _ => return None,
                };
                incomplete.insert(id.clone(), finding);
                continue;
            }
            _ => return None,
        };
        let relative = recovery_reference(root, &selected)?;
        let successor = receipt.successor_work_item_id.as_deref()?;
        if receipt.repository_id != repository_id || successor == id {
            return None;
        }
        let successor_places = locations.get(successor)?;
        if successor_places.len() != 1 {
            return None;
        }
        let place = successor_places.first()?;
        let contract = ordinary_record(
            root,
            &format!(".ai/work-items/{place}/{successor}.contract.json"),
        )?;
        let summary = ordinary_record(
            root,
            &format!(".ai/work-items/{place}/{successor}.summary.json"),
        )?;
        let archive = root.join(".ai/work-items/archive");
        let original_contract = archive.join(format!("{id}.contract.json"));
        let original_summary = archive.join(format!("{id}.summary.json"));
        for path in paths.iter().filter(|path| *path != &selected) {
            let other = match read_and_validate_recovery_decision(
                root,
                id,
                path,
                None,
                &original_contract,
                &original_summary,
            ) {
                Ok(other) => other,
                Err(error)
                    if is_stale_recovery_binding_error(&error)
                        && is_repository_retry_record(root, id, repository_id, path) =>
                {
                    continue;
                }
                Err(_) => return None,
            };
            if other.decision != "retry"
                && !(receipt.decision == "supersede" && other.decision == "successor")
                && !earlier_duplicate_terminal_recovery(other, &receipt)
            {
                return None;
            }
        }
        let state = match receipt.decision.as_str() {
            "successor" if !has_predecessor_close_evidence(root, id) => open_predecessor_state(
                root,
                id,
                repository_id,
                &relative,
                &receipt,
                &contract,
                &summary,
            )?,
            "successor" => {
                let close = format!(".ai/decisions/{id}.close.json");
                let closure = ordinary_record(root, &close)?;
                if !ordinary_close_shape(&closure) || !receipt.evidence_refs.contains(&close) {
                    return None;
                }
                let edge = Path::new(&relative);
                let cleanup_bound = closure.get("ordinaryCleanupBinding").is_some()
                    || closure.get("ordinaryCleanupBindingDigest").is_some();
                let lineage = if cleanup_bound {
                    read_direct_lineage_with_successor(root, id, repository_id, edge)
                } else {
                    let selected = ordinary_record(root, &relative)?;
                    read_unbound_resource_lineage_with_successor(
                        root,
                        id,
                        repository_id,
                        edge,
                        &selected,
                    )
                };
                match lineage {
                    Ok(Some((state, bound))) if bound == successor => match state {
                        OrdinarySuccessorState::Pending => RecoveryState::Pending,
                        OrdinarySuccessorState::Closed => RecoveryState::Recovered,
                        OrdinarySuccessorState::Retired => RecoveryState::Retired,
                    },
                    Ok(None) | Err(_) if cleanup_bound => RecoveryState::Invalid,
                    _ => return None,
                }
            }
            "supersede" => {
                let successor_close = format!(".ai/decisions/{successor}.close.json");
                let close = ordinary_record(root, &format!(".ai/decisions/{id}.close.json"));
                let reciprocal =
                    pending_successor_from_supersession(root, id, repository_id, &receipt);
                if !decision_missing(root, successor, "close") {
                    let predecessor_closed = close.as_ref().is_some_and(|record| {
                        record["humanDecision"] == "superseded"
                            && record["structuredDecision"]["evidenceRefs"]
                                .as_array()
                                .is_some_and(|refs| {
                                    refs.iter().any(|reference| reference == &relative)
                                        && refs
                                            .iter()
                                            .any(|reference| reference == &successor_close)
                                })
                            && close_decision_is_valid_for_status(root, id, repository_id)
                    });
                    let predecessor_unclosed = decision_missing(root, id, "close")
                        || close.as_ref().is_some_and(|record| {
                            record.as_object().is_some_and(|fields| fields.len() == 5)
                                && record["workItemId"] == id.as_str()
                                && record["repositoryId"] == repository_id
                                && record["state"] == "closed"
                                && record["decisionState"] == "confirmed"
                                && record.get("structuredDecision").is_none()
                                && record["humanDecision"].as_str().is_some_and(|description| {
                                    !description.trim().is_empty()
                                        && !crate::historical_compatibility::is_canonical_close_decision(description)
                                })
                        });
                    if place != "archive"
                        || !decision_missing(root, successor, "retirement")
                        || !(predecessor_closed || predecessor_unclosed)
                        || !reciprocal
                            .as_ref()
                            .is_ok_and(|value| value.as_deref() == Some(successor))
                        || verify_closed_documentation_successor(root, successor, repository_id)
                            .is_err()
                    {
                        return None;
                    }
                    recoveries.insert(
                        id.clone(),
                        ArchiveRecovery {
                            decision: relative,
                            successor: successor.to_owned(),
                            state: if predecessor_closed {
                                RecoveryState::Recovered
                            } else {
                                RecoveryState::RecoveredWithoutPredecessorClose
                            },
                            late_parity_owner: None,
                        },
                    );
                    continue;
                }
                if !decision_missing(root, successor, "retirement")
                    || reciprocal.ok()?.as_deref() != Some(successor)
                {
                    return None;
                }
                let recovered_parity = if let Some(close) = close {
                    if !close_decision_is_valid_for_status(root, id, repository_id) {
                        return None;
                    }
                    close["humanDecision"] == "superseded"
                        && close["structuredDecision"]["decision"] == "superseded"
                        && close["structuredDecision"]["evidenceRefs"]
                            .as_array()
                            .is_some_and(|refs| !refs.is_empty())
                        && close["structuredDecision"]["policyRefs"].is_array()
                        && (close["structuredDecision"]["resumeCondition"].is_null()
                            || close["structuredDecision"]["resumeCondition"]
                                .as_str()
                                .is_some_and(|value| !value.trim().is_empty()))
                        && place == "active"
                        && proves_recovered_parity(
                            root, id, &relative, &receipt, &contract, &summary,
                        )?
                } else {
                    if !decision_missing(root, id, "close") {
                        return None;
                    }
                    false
                };
                RecoveryState::AwaitingSuccessorClose { recovered_parity }
            }
            _ => return None,
        };
        let late_parity_owner = (receipt.decision == "successor"
            && place == "active"
            && matches!(state, RecoveryState::AwaitingSuccessorClose { .. }))
        .then(|| owns_parity_ledgers(root, successor, repository_id, &contract, &summary));
        recoveries.insert(
            id.clone(),
            ArchiveRecovery {
                decision: relative,
                successor: successor.to_owned(),
                state,
                late_parity_owner,
            },
        );
    }
    Some(recoveries)
}

fn has_predecessor_close_evidence(root: &Path, id: &str) -> bool {
    if decision_missing(root, id, "close") {
        return false;
    }
    let path = format!(".ai/decisions/{id}.close.json");
    !ordinary_record(root, &path).is_some_and(|record| {
        record.as_object().is_some_and(|fields| fields.len() == 2)
            && record["workItemId"] == id
            && record["state"] == "closed"
    })
}

fn owns_parity_ledgers(
    root: &Path,
    successor: &str,
    repository_id: &str,
    contract: &Value,
    summary: &Value,
) -> bool {
    let contains_ledgers = |paths: &Value| {
        paths.as_array().is_some_and(|paths| {
            cockpit_verification::parity_inputs::PARITY_PAGES
                .iter()
                .all(|page| paths.iter().any(|path| path.as_str() == Some(*page)))
        })
    };
    if !contains_ledgers(&contract["scope"]) {
        return false;
    }
    cockpit_git::with_read_only_observation(|| {
        if !contains_ledgers(&summary["changedPaths"]) {
            let path = format!(".ai/evidence/{successor}.verification.json");
            if !valid_archive_evidence(root, successor, repository_id, &path) {
                return None;
            }
            let evidence = ordinary_record(root, &path)?;
            let digest = cockpit_protocol::digest_json(contract).ok()?;
            if evidence["contractDigest"].as_str() != Some(digest.as_str()) {
                return None;
            }
        }
        let base = contract["baseRevision"].as_str()?;
        if base.len() != 40 || !base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let git = cockpit_git::GitRepository::discover(root).ok()?;
        if !git.matches_worktree_root(root) {
            return None;
        }
        git.require_observation_without_project_helpers().ok()?;
        let snapshot = git
            .source_snapshot_against_bounded(base, 4 * 1024 * 1024)
            .ok()?;
        if !git
            .is_ancestor_bounded(base, snapshot.head.as_deref()?, 4096)
            .ok()?
        {
            return None;
        }
        Some(
            cockpit_verification::parity_inputs::PARITY_PAGES
                .iter()
                .all(|page| snapshot.changed_paths.iter().any(|path| path == *page)),
        )
    })
    .unwrap_or(false)
}

fn earlier_duplicate_terminal_recovery(
    mut previous: RecoveryDecisionReceipt,
    selected: &RecoveryDecisionReceipt,
) -> bool {
    if !matches!(selected.decision.as_str(), "successor" | "supersede")
        || previous.decision != selected.decision
        || !previous.decided_at.ends_with('Z')
        || !selected.decided_at.ends_with('Z')
        || previous.decided_at >= selected.decided_at
    {
        return false;
    }
    let (Ok(previous_time), Ok(selected_time)) = (
        chrono::DateTime::parse_from_rfc3339(&previous.decided_at),
        chrono::DateTime::parse_from_rfc3339(&selected.decided_at),
    ) else {
        return false;
    };
    if previous_time >= selected_time {
        return false;
    }
    previous.decided_at.clone_from(&selected.decided_at);
    previous == *selected
}

fn recovery_decision_error_code(error: &crate::ObserverError) -> Option<&str> {
    let crate::ObserverError::State { message, .. } = error else {
        return None;
    };
    let mut fields = message.splitn(3, ':');
    match fields.next()? {
        crate::RECOVERY_DECISION_INVALID => fields.next(),
        _ => None,
    }
}

fn open_predecessor_state(
    root: &Path,
    id: &str,
    repository_id: &str,
    selected: &str,
    receipt: &RecoveryDecisionReceipt,
    contract: &Value,
    summary: &Value,
) -> Option<RecoveryState> {
    let successor = receipt.successor_work_item_id.as_deref()?;
    if !ordinary_unbound_archive(
        root,
        id,
        repository_id,
        &format!(".ai/work-items/archive/{id}.contract.json"),
    ) || contract["recoveryDecisionPath"] != selected
        || summary["recoveryDecisionPath"] != selected
        || !contract["resourceContext"].is_null()
        || !decision_missing(root, successor, "resource-context")
        || !decision_missing(root, successor, "finalize")
        || !decision_missing(root, successor, "retirement")
        || bound_pending_recovery_successor(root, id, repository_id, receipt)
            .ok()?
            .as_deref()
            != Some(successor)
    {
        return None;
    }
    if decision_missing(root, successor, "close") {
        return Some(RecoveryState::AwaitingSuccessorClose {
            recovered_parity: false,
        });
    }
    if verify_closed_documentation_successor(root, successor, repository_id).is_ok() {
        return Some(RecoveryState::Recovered);
    }
    let evidence = root.join(format!(".ai/evidence/{successor}.verification.json"));
    if !file_is_present(&evidence).ok()?
        && close_decision_is_valid_for_status(root, successor, repository_id)
    {
        return Some(RecoveryState::Invalid);
    }
    None
}

fn proves_recovered_parity(
    root: &Path,
    id: &str,
    selected: &str,
    decision: &RecoveryDecisionReceipt,
    contract: &Value,
    summary: &Value,
) -> Option<bool> {
    let successor = decision.successor_work_item_id.as_deref()?;
    if summary["workItemId"] != successor || summary["repositoryId"] != decision.repository_id {
        return Some(false);
    }
    let edge = contract["recoveryDecisionPath"].as_str()?;
    for suffix in ["contract", "summary", "archive"] {
        if file_is_present(&root.join(format!(".ai/work-items/archive/{successor}.{suffix}.json")))
            .ok()?
        {
            return Some(false);
        }
    }
    let original = ordinary_record(root, edge)?;
    let current = ordinary_record(root, selected)?;
    let prefix = format!(".ai/decisions/{id}.recovery.");
    let source_path = |value: &Value| {
        let digest = cockpit_protocol::digest_json(value).ok()?;
        Some(format!(
            "{prefix}{}.json",
            digest.as_str().strip_prefix("sha256:")?
        ))
    };
    if source_path(&current)?.as_str() != selected
        || source_path(&original)?.as_str() != edge
        || summary["recoveryDecisionPath"] != edge
        || decision.successor_binding_mode.is_some()
        || decision.current_contract_digest.is_some()
        || decision.predecessor_verification_evidence_digest.is_some()
        || decision.runtime_version.trim().is_empty()
        || decision
            .evidence_refs
            .iter()
            .any(|reference| reference.trim().is_empty())
        || !current["policyRefs"].is_array()
        || !original["policyRefs"].is_array()
        || !original["evidenceRefs"].as_array().is_some_and(|refs| {
            !refs.is_empty()
                && refs
                    .iter()
                    .all(|value| value.as_str().is_some_and(|text| !text.trim().is_empty()))
        })
        || [
            edge.to_owned(),
            format!(".ai/work-items/active/{successor}.contract.json"),
            format!(".ai/work-items/active/{successor}.summary.json"),
        ]
        .iter()
        .any(|path| !decision.evidence_refs.contains(path))
        || [
            "predecessorContractDigest",
            "predecessorSummaryDigest",
            "predecessorOutcomeDigest",
            "predecessorEventsDigest",
            "predecessorFinalizationContractDigest",
        ]
        .iter()
        .any(|field| original[*field] != current[*field])
        || (!original["predecessorArchiveManifestDigest"].is_null()
            && original["predecessorArchiveManifestDigest"]
                != current["predecessorArchiveManifestDigest"])
    {
        return Some(false);
    }
    if [contract, summary].iter().any(|record| {
        [
            "state",
            "lifecycleState",
            "lifecyclePhase",
            "archiveState",
            "closeState",
        ]
        .into_iter()
        .filter_map(|field| record[field].as_str())
        .any(|value| {
            matches!(
                value.trim().to_ascii_lowercase().replace('-', "_").as_str(),
                "archived"
                    | "closed"
                    | "complete"
                    | "completed"
                    | "implemented"
                    | "recovered"
                    | "terminal"
                    | "verified_closed"
            )
        })
    }) {
        return Some(false);
    }
    match std::fs::symlink_metadata(
        root.join(format!(".ai/evidence/{successor}.verification.json")),
    ) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(true),
        Ok(metadata) if metadata.is_file() => {
            verify_active_documentation_verification(
                root,
                successor,
                &decision.repository_id,
                summary,
            )
            .ok()?;
            Some(true)
        }
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn recovery_reference_projects_native_path_without_changing_receipt_identity() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let child = root
        .join(".ai")
        .join("decisions")
        .join("WI-example.recovery.json");
    assert_eq!(
        recovery_reference(root, &child).as_deref(),
        Some(".ai/decisions/WI-example.recovery.json")
    );
    assert!(recovery_reference(root, &root.join("..").join("outside.json")).is_none());
    assert!(recovery_reference(root, root).is_none());
}
