use super::hosted_archive::{
    ArchiveTiming, HostedArchiveHistory, PendingSourceEvidence, PrearchiveParityHistory,
    RegistrationEvidence, ResourceClosureProof, proves_resource_closure,
};
use super::{
    POLICY, PROJECT,
    active_parity::{has_prearchive_record_links, prearchive_statuses},
    governance_record_json,
};
use crate::documentation_status::validate_retirement_projection;
use crate::pending_parity::{
    REGISTRY, local_observation_supported, proves_hosted_unmerged_finalization,
    proves_local_unfinalized_checkout, proves_local_unmerged_finalization,
    proves_plain_archived_close, proves_plain_archived_open,
};
use crate::resource_lifecycle::{archived_contract_digest, effective_resource_context};
use cockpit_core::Digest;
use cockpit_protocol::{ResourceFinalizationContext, validate_resource_finalization_context};
use cockpit_verification::parity_inputs::{
    PARITY_PAGES, governance_short_work_item_id, governance_status_cell,
};
use recovery::{
    ArchiveRecovery, ArchiveRevalidation, RecoveryState, RevalidationState, archive_revalidations,
    local_archive_recoveries,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::Path,
};

mod recovery;

pub(super) struct OrdinaryReport {
    pub(super) pending_archives: BTreeSet<String>,
    required_pending_registrations: BTreeSet<String>,
    incomplete_archives: BTreeMap<String, IncompleteArchive>,
    closed_archives: BTreeSet<String>,
    recoveries: BTreeMap<String, ArchiveRecovery>,
    revalidations: BTreeMap<String, ArchiveRevalidation>,
    retired_successors: BTreeSet<String>,
    integrated_retirements: BTreeSet<String>,
    unverified_successor_archives: BTreeSet<String>,
    open_archives: BTreeMap<String, ArchiveTiming>,
    archive_findings: Vec<Value>,
    historical_short_rows: BTreeSet<String>,
    proved_historical_archive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArchiveRoute {
    Ordinary,
    ReviewedOpen,
    ReviewedClosed,
    RevalidationSuccessorClosed,
    HistoricalResource,
    Release,
    Exempt,
}

impl ArchiveRoute {
    fn validates_resource_close(self) -> bool {
        match self {
            Self::ReviewedClosed
            | Self::RevalidationSuccessorClosed
            | Self::HistoricalResource
            | Self::Release => true,
            Self::Ordinary | Self::ReviewedOpen | Self::Exempt => false,
        }
    }
}

enum IncompleteArchive {
    Manifest,
    InvalidManifest,
    InvalidClose,
    Verification,
    ResourceFinalization,
    ResourceFinalizationUnconfirmed,
    HistoricalEvidence,
    InvalidRecoverySuccessor(String),
    UnverifiableLegacyRecovery(String),
    RecoveryIdentityMismatch(String),
    MissingRetirement,
    InvalidRetirement,
}

impl IncompleteArchive {
    fn code(&self) -> &'static str {
        match self {
            Self::Manifest => "missing_archive",
            Self::InvalidManifest => "invalid_archive",
            Self::InvalidClose => "invalid_terminal_decision",
            Self::Verification => "missing_evidence",
            Self::ResourceFinalization => "resource_finalization_unverified",
            Self::ResourceFinalizationUnconfirmed => "resource_finalization_unconfirmed",
            Self::HistoricalEvidence => "historical_archive_evidence_unavailable",
            Self::UnverifiableLegacyRecovery(_) => "invalid_terminal_decision",
            Self::InvalidRecoverySuccessor(_) => "invalid_recovery_successor_binding",
            Self::RecoveryIdentityMismatch(_) => "recovery_identity_mismatch",
            Self::MissingRetirement => "missing_retirement_receipt",
            Self::InvalidRetirement => "invalid_retirement_receipt",
        }
    }

    fn lifecycle_state(&self) -> &'static str {
        match self {
            Self::ResourceFinalizationUnconfirmed | Self::HistoricalEvidence => "unknown",
            Self::InvalidRecoverySuccessor(_)
            | Self::RecoveryIdentityMismatch(_)
            | Self::UnverifiableLegacyRecovery(_) => "closure_invalid",
            Self::MissingRetirement => "closure_missing",
            Self::InvalidRetirement => "retirement_invalid",
            Self::InvalidClose => "closure_invalid",
            Self::Manifest
            | Self::InvalidManifest
            | Self::Verification
            | Self::ResourceFinalization => "archive_incomplete",
        }
    }

    fn finding(&self, id: &str) -> Value {
        let (path, action) = match self {
            Self::Manifest | Self::InvalidManifest => (
                format!(".ai/work-items/archive/{id}.archive.json"),
                "Reconcile the archive manifest with the recorded Work Item artifacts using the Runtime before retrying.",
            ),
            Self::InvalidClose => (
                format!(".ai/decisions/{id}.close.json"),
                "The terminal decision is not a regular repository record. Recover it before retrying governance.",
            ),
            Self::Verification => (
                format!(".ai/evidence/{id}.verification.json"),
                "Verify this Work Item and reconcile its verification receipt using the Runtime before retrying.",
            ),
            Self::ResourceFinalization => (
                format!(".ai/decisions/{id}.finalize.json"),
                "Reconcile this Work Item's verification, finalization head and close decision in the selected source before rerunning governance.",
            ),
            Self::ResourceFinalizationUnconfirmed => (
                format!(".ai/decisions/{id}.finalize.json"),
                "Verify the retained resource from its original primary worktree; the selected Git source does not establish its state.",
            ),
            Self::HistoricalEvidence => (
                format!(".ai/work-items/archive/{id}.contract.json"),
                "Inspect the archive at its original Git revision with the Runtime version that created it. Preserve the original records.",
            ),
            Self::MissingRetirement | Self::InvalidRetirement => (
                format!(".ai/decisions/{id}.retirement.json"),
                "Reconcile this Work Item's retirement receipt and archive using the Runtime.",
            ),
            Self::UnverifiableLegacyRecovery(path) => (
                path.clone(),
                "This historical recovery receipt lacks verifiable predecessor bindings or belongs to a different repository. Use independently verified terminal evidence.",
            ),
            Self::InvalidRecoverySuccessor(path) => (
                path.clone(),
                "Reconcile the recovery decision with its bound successor in this repository using the Runtime.",
            ),
            Self::RecoveryIdentityMismatch(path) => (
                path.clone(),
                "The recovery decision does not bind to this repository and Work Item or has invalid authority identity.",
            ),
        };
        let mut record = finding(id, self.code(), &path);
        record["message"] = json!(action);
        record
    }
}

pub(super) struct ArchiveObservation<'a> {
    pub(super) root: &'a Path,
    pub(super) hosted: Option<&'a HostedArchiveHistory>,
    pub(super) local_cycle_start: Option<chrono::NaiveDateTime>,
    pub(super) unconfirmed_history: &'a BTreeSet<String>,
}

pub(super) fn unverifiable_local_recovery_findings(
    root: &Path,
    locations: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeMap<String, Value> {
    let Some(project) = local_attached_project(root) else {
        return BTreeMap::new();
    };
    let Some(repository_id) = project["repositoryId"].as_str() else {
        return BTreeMap::new();
    };
    locations
        .iter()
        .filter_map(|(id, places)| {
            if places.len() != 1 || !places.contains("archive") {
                return None;
            }
            let manifest =
                ordinary_record(root, &format!(".ai/work-items/archive/{id}.archive.json"))?;
            let missing_supersession_binding = manifest["state"] == "superseded"
                && manifest.get("supersessionDecisionPath").is_none();
            if (manifest["state"] != "archived" && !missing_supersession_binding)
                || crate::legacy_closeout_source::has_obligation(root, id)
                || [
                    "cross-checkout-closeout-origin",
                    "cross-checkout-closeout-recovery",
                ]
                .into_iter()
                .any(|kind| !decision_missing(root, id, kind))
            {
                return None;
            }
            let (paths, _) =
                crate::recovery_decision_candidate_paths(root, id, !missing_supersession_binding)
                    .ok()?;
            let path = recovery::unverifiable_legacy_recovery(root, id, repository_id, &paths)?;
            Some((
                id.clone(),
                IncompleteArchive::UnverifiableLegacyRecovery(path).finding(id),
            ))
        })
        .collect()
}

pub(super) fn rejected_recovered_parity_findings(
    root: &Path,
    locations: &BTreeMap<String, BTreeSet<String>>,
    classifications: &BTreeMap<String, String>,
    rows: &BTreeMap<String, BTreeMap<&'static str, String>>,
) -> BTreeMap<String, Vec<Value>> {
    let Some(project) = local_attached_project(root) else {
        return BTreeMap::new();
    };
    let Some(repository_id) = project["repositoryId"].as_str() else {
        return BTreeMap::new();
    };
    rows.iter()
        .filter_map(|(id, translations)| {
            if !locations
                .get(id)
                .is_some_and(|places| places.len() == 1 && places.contains("archive"))
                || classifications
                    .get(id)
                    .is_none_or(|classification| classification != "current_release_cycle")
            {
                return None;
            }
            let findings: Vec<_> = [
                (PARITY_PAGES[0], &["Recovered"][..]),
                (PARITY_PAGES[1], &["已恢复"][..]),
                (PARITY_PAGES[2], &["Recovered", "復旧済み"][..]),
            ]
            .into_iter()
            .filter_map(|(page, tokens)| {
                let row = translations.get(page)?;
                status_cell_matches(row, tokens.iter().copied())
                    .then(|| finding(id, "stale_parity_status", page))
            })
            .collect();
            if findings.is_empty()
                || !recovery::rejects_recovered_supersession(root, id, repository_id)
            {
                return None;
            }
            Some((id.clone(), findings))
        })
        .collect()
}

pub(super) fn local_attached_project(root: &Path) -> Option<Value> {
    if !local_observation_supported()
        || std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true")
    {
        return None;
    }
    ordinary_record(root, PROJECT).filter(|project| project["repositoryId"].is_string())
}

pub(super) fn prepare(
    observation: ArchiveObservation<'_>,
    policy: &str,
    locations: &BTreeMap<String, BTreeSet<String>>,
    classifications: &BTreeMap<String, String>,
    rows: &BTreeMap<String, BTreeMap<&'static str, String>>,
    projection_required: &BTreeMap<String, bool>,
) -> Option<OrdinaryReport> {
    let ArchiveObservation {
        root,
        hosted,
        local_cycle_start,
        unconfirmed_history,
    } = observation;
    let release = hosted.is_some_and(HostedArchiveHistory::is_release);
    let invalid_local_active_policy = policy == "invalid"
        && hosted.is_none()
        && locations
            .values()
            .all(|places| places.len() == 1 && places.contains("active"));
    if policy != "checked" && !invalid_local_active_policy {
        return None;
    }
    let project = if hosted.is_some() {
        if !locations.values().all(|places| places.len() == 1) {
            return None;
        }
        ordinary_record(root, PROJECT)?
    } else {
        local_attached_project(root)?
    };
    let repository_id = project["repositoryId"].as_str()?;
    let revalidations = archive_revalidations(root, repository_id, locations, hosted);
    let mut incomplete_archives = BTreeMap::new();
    let recoveries = if hosted.is_none() {
        local_archive_recoveries(
            root,
            repository_id,
            locations,
            &revalidations,
            &mut incomplete_archives,
        )?
    } else {
        BTreeMap::new()
    };
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for id in locations.keys() {
        let short = governance_short_work_item_id(id).unwrap_or_else(|| id.clone());
        groups.entry(short).or_default().push(id);
    }
    let mut archive_findings = if hosted.is_none() {
        rejected_recovered_parity_findings(root, locations, classifications, rows)
            .into_iter()
            .filter(|(id, _)| incomplete_archives.contains_key(id))
            .flat_map(|(_, findings)| findings)
            .collect()
    } else {
        Vec::new()
    };
    let mut historical_short_rows = BTreeSet::new();
    let mut historical_short_members = BTreeSet::new();
    for (short_id, members) in groups {
        if members.len() < 2 || members.iter().all(|id| rows.contains_key(*id)) {
            continue;
        }
        if hosted.is_some() {
            return None;
        }
        let verified_pair = if let [first, second] = members.as_slice() {
            let verified_edge = |predecessor: &String, successor: &String| {
                recoveries.get(predecessor).is_some_and(|recovery| {
                    &recovery.successor == successor
                        && matches!(
                            recovery.state,
                            RecoveryState::Recovered
                                | RecoveryState::RecoveredWithoutPredecessorClose
                        )
                })
            };
            (verified_edge(first, second) || verified_edge(second, first))
                && members.iter().all(|id| {
                    ordinary_record(root, &format!(".ai/work-items/archive/{id}.archive.json"))
                        .is_some_and(|manifest| {
                            crate::verify_archive_manifest(root, id, &manifest).is_ok()
                        })
                })
        } else {
            false
        };
        let historical_archives = members.iter().all(|id| {
            locations
                .get(*id)
                .is_some_and(|places| places.len() == 1 && places.contains("archive"))
                && (unconfirmed_history.contains(*id)
                    || (classifications
                        .get(*id)
                        .is_some_and(|kind| kind == "historical")
                        && local_cycle_start.is_some_and(|start| {
                            if verified_pair {
                                ordinary_archive_contract_created_at(root, id)
                                    .is_some_and(|created_at| created_at < start)
                            } else {
                                local_archive_predates_cycle(root, id, start)
                            }
                        })))
        });
        if !historical_archives {
            if members.iter().all(|id| {
                locations
                    .get(*id)
                    .is_some_and(|places| places.len() == 1 && places.contains("active"))
                    && crate::validate_work_item_id(id).is_ok()
                    && crate::recovery_decision_candidate_paths(root, id, false)
                        .is_ok_and(|(paths, _)| paths.is_empty())
            }) {
                historical_short_rows.insert(short_id);
                archive_findings.extend(
                    members
                        .iter()
                        .map(|id| finding(id, "ambiguous_short_id", "docs/reference")),
                );
                continue;
            }
            return None;
        }
        if rows.contains_key(&short_id) {
            if members.iter().any(|id| unconfirmed_history.contains(*id)) {
                return None;
            }
            if members.iter().any(|id| {
                revalidations.contains_key(*id)
                    || revalidations
                        .values()
                        .any(|record| record.successor.as_ref() == Some(*id))
                    || (!verified_pair
                        && (recoveries.contains_key(*id)
                            || recoveries.values().any(|record| &record.successor == *id)))
            }) {
                return None;
            }
            historical_short_rows.insert(short_id);
            historical_short_members.extend(members.iter().map(|id| (*id).clone()));
            if verified_pair {
                continue;
            }
        }
        archive_findings.extend(members.into_iter().map(|id| {
            json!({
                "workItemId": id,
                "code": "ambiguous_short_id",
                "path": "docs/reference",
                "severity": "historical",
            })
        }));
    }

    let mut retired_successors: BTreeSet<_> = recoveries
        .values()
        .filter(|recovery| matches!(recovery.state, RecoveryState::Retired))
        .map(|recovery| recovery.successor.clone())
        .collect();
    let hosted_review = hosted.and_then(HostedArchiveHistory::pending_review);
    if hosted_review.is_some_and(|review| {
        !locations
            .get(&review.work_item_id)
            .is_some_and(|places| places.len() == 1 && places.contains("archive"))
    }) {
        return None;
    }
    let mut pending_archives = BTreeSet::new();
    let mut required_pending_registrations = BTreeSet::new();
    let mut closed_archives = BTreeSet::new();
    let mut unverified_successor_archives = BTreeSet::new();
    let mut open_archives = BTreeMap::new();
    let mut integrated_retirements = BTreeSet::new();
    let mut proved_historical_archive = false;
    for (id, places) in locations {
        if incomplete_archives.contains_key(id) {
            continue;
        }
        if let Some(revalidation) = revalidations.get(id) {
            let close = format!(".ai/decisions/{id}.close.json");
            match revalidation.state {
                RevalidationState::Invalid => {
                    archive_findings.push(finding(
                        id,
                        "invalid_archived_revalidation",
                        &revalidation.path,
                    ));
                    continue;
                }
                RevalidationState::UnconfirmedFinalization => {
                    archive_findings
                        .push(IncompleteArchive::ResourceFinalizationUnconfirmed.finding(id));
                    continue;
                }
                RevalidationState::AwaitingPredecessorClose => {
                    archive_findings.push(finding(id, "missing_terminal_decision", &close));
                }
                RevalidationState::AwaitingSuccessor if release => {
                    archive_findings.push(finding(
                        id,
                        "revalidation_successor_close_required",
                        &revalidation.path,
                    ));
                }
                _ => {}
            }
            if projection_required.get(id).copied().unwrap_or(false) {
                let evidence = format!(".ai/evidence/{id}.verification.json");
                let history = if let Some(hosted) = hosted {
                    hosted.prearchive_parity_history(root, &evidence)
                } else {
                    PrearchiveParityHistory::at_checkout(root, &evidence)
                };
                let item_rows = rows.get(id).or_else(|| {
                    governance_short_work_item_id(id).and_then(|short| rows.get(&short))
                });
                let (decision, parity) = if revalidation.state == RevalidationState::Closed {
                    (
                        close.as_str(),
                        ArchiveParity::OrdinaryClosed {
                            history: history.as_ref(),
                            recovered: true,
                        },
                    )
                } else {
                    (
                        revalidation.path.as_str(),
                        ArchiveParity::Grace {
                            history: history.as_ref(),
                        },
                    )
                };
                archive_findings.extend(archive_parity(
                    id,
                    item_rows,
                    Some(decision),
                    &evidence,
                    parity,
                )?);
            }
            continue;
        }
        let reviewed = hosted_review.filter(|review| &review.work_item_id == id);
        let archived = places.contains("archive");
        let close_present = archived && !decision_missing(root, id, "close");
        let classification = classifications.get(id)?.as_str();
        if exempt_archive(classification)
            && release
            && hosted?.selected_release_work_item() == Some(id.as_str())
        {
            return None;
        }
        let route = match (classification, reviewed.is_some()) {
            ("historical", false) if historical_short_members.contains(id) => ArchiveRoute::Exempt,
            ("historical", false)
                if hosted.is_none()
                    && places.len() == 1
                    && archived
                    && !recoveries.contains_key(id)
                    && !recoveries.values().any(|record| &record.successor == id)
                    && !revalidations
                        .values()
                        .any(|record| record.successor.as_ref() == Some(id))
                    && local_cycle_start
                        .is_some_and(|start| local_archive_predates_cycle(root, id, start)) =>
            {
                ArchiveRoute::Exempt
            }
            ("historical", false)
                if hosted.is_some_and(|history| history.unchanged_historical_archive(root, id)) =>
            {
                ArchiveRoute::Exempt
            }
            ("legacy", false)
                if archived
                    && places.len() == 1
                    && !revalidations
                        .values()
                        .any(|record| record.successor.as_ref() == Some(id))
                    && hosted.is_some_and(|history| {
                        history.unchanged_undated_archive(root, id, repository_id)
                    })
                    && historical_archive_has_no_special_records(root, id, true) =>
            {
                ArchiveRoute::Exempt
            }
            ("historical" | "legacy", false) if unconfirmed_history.contains(id) => {
                incomplete_archives.insert(id.clone(), IncompleteArchive::HistoricalEvidence);
                continue;
            }
            ("historical", false)
                if hosted.is_none()
                    && !close_present
                    && matches!(
                        fs::symlink_metadata(root.join(format!(".ai/work-items/archive/{id}.archive.json"))),
                        Err(error) if error.kind() == ErrorKind::NotFound
                    )
                    && ordinary_record(
                        root,
                        &format!(".ai/work-items/archive/{id}.contract.json"),
                    )
                    .is_some_and(|contract| {
                        contract["workItemId"].as_str() == Some(id.as_str())
                            && contract["repositoryId"].as_str() == Some(repository_id)
                    }) =>
            {
                incomplete_archives.insert(id.clone(), IncompleteArchive::Manifest);
                continue;
            }
            ("historical" | "legacy", false) if release => ArchiveRoute::Exempt,
            ("historical", true) if close_present => ArchiveRoute::ReviewedClosed,
            ("historical", true)
                if hosted.is_some_and(|history| {
                    history.historical_open_archive_matches_source(root, id, repository_id)
                }) =>
            {
                ArchiveRoute::ReviewedOpen
            }
            ("historical" | "legacy", _) => return None,
            ("current_release_cycle", true) if close_present => ArchiveRoute::ReviewedClosed,
            ("current_release_cycle", true) => ArchiveRoute::ReviewedOpen,
            ("current_release_cycle", false)
                if close_present
                    && hosted_review.is_some()
                    && revalidations.values().any(|record| {
                        record.review_bound_successor
                            && record.successor.as_deref() == Some(id.as_str())
                    }) =>
            {
                ArchiveRoute::RevalidationSuccessorClosed
            }
            ("current_release_cycle", false)
                if !decision_missing(root, id, "finalize-recovery")
                    || ordinary_record(root, &format!(".ai/decisions/{id}.finalize.json"))
                        .is_some_and(|record| record.get("historical").is_some()) =>
            {
                ArchiveRoute::HistoricalResource
            }
            ("current_release_cycle", false) if release => ArchiveRoute::Release,
            ("current_active" | "current_release_cycle", false) => ArchiveRoute::Ordinary,
            _ => return None,
        };
        if route == ArchiveRoute::Exempt {
            proved_historical_archive |= archived && !release;
            continue;
        }
        if release && archived && !hosted?.release_archive_matches_checkout(root, id) {
            return None;
        }
        if route == ArchiveRoute::ReviewedClosed
            || (route == ArchiveRoute::ReviewedOpen
                && hosted.is_some_and(HostedArchiveHistory::requires_explicit_archive_source_proof))
        {
            let history = hosted?;
            if history
                .reviewed_archive_contract(root, repository_id)
                .is_none()
                || !history.review_record_matches(root, PROJECT, true)
                || !history.review_work_item_records_match(root, id, "archive")
            {
                return None;
            }
        }
        let mut closed_resource = None;
        let mut open_push_resource = None;

        if let Some(history) = hosted {
            let location = if places.contains("archive") {
                "archive"
            } else {
                "active"
            };
            let contract = ordinary_record(
                root,
                &format!(".ai/work-items/{location}/{id}.contract.json"),
            )?;
            if contract["workItemId"].as_str() != Some(id.as_str())
                || contract["repositoryId"].as_str() != Some(repository_id)
            {
                return None;
            }
            let separate_resource_binding = !decision_missing(root, id, "resource-context");
            let existing_resource_close = route == ArchiveRoute::Ordinary
                && close_present
                && reviewed.is_none()
                && (separate_resource_binding || !contract["resourceContext"].is_null())
                && history.unchanged_historical_archive(root, id);
            let validates_resource_close =
                route.validates_resource_close() || existing_resource_close;
            let resource: Option<ResourceFinalizationContext> = if !separate_resource_binding {
                serde_json::from_value(contract["resourceContext"].clone()).ok()?
            } else {
                if location != "archive"
                    || (!history.is_release()
                        && !history.pending_review_resource_context_is_committed(root, id)
                        && !history.is_default_push()
                        && !validates_resource_close)
                {
                    return None;
                }
                let context = archived_contract_digest(root, id)
                    .and_then(|(contract, _)| effective_resource_context(root, id, &contract));
                match context {
                    Ok(Some(context)) => Some(context),
                    _ if validates_resource_close => {
                        incomplete_archives
                            .insert(id.clone(), IncompleteArchive::ResourceFinalization);
                        continue;
                    }
                    _ => return None,
                }
            };
            if let Some(context) = resource.as_ref() {
                validate_resource_finalization_context(context).ok()?;
                if !archived {
                    if reviewed.is_some()
                        || places.len() != 1
                        || !history.active_work_item_matches_checkout(root, id)
                        || [
                            "close",
                            "finalize",
                            "finalize-recovery",
                            "retirement",
                            "cross-checkout-closeout-origin",
                            "cross-checkout-closeout-recovery",
                        ]
                        .into_iter()
                        .any(|kind| !decision_missing(root, id, kind))
                    {
                        return None;
                    }
                    continue;
                }
                if context.is_provisional() {
                    return None;
                }
            }
            if let Some(review) = reviewed {
                if let Some(resource) = resource.as_ref() {
                    if resource.provider != "github"
                        || resource.base_branch != review.base_branch
                        || resource.branch != review.head_branch
                        || resource.pull_request != review.pull_request.url
                    {
                        return None;
                    }
                    if route.validates_resource_close() {
                        closed_resource = Some(resource.clone());
                    }
                } else if route != ArchiveRoute::ReviewedClosed
                    || !decision_missing(root, id, "finalize")
                    || !decision_missing(root, id, "finalize-recovery")
                {
                    return None;
                }
            } else if validates_resource_close {
                if resource.is_none()
                    && (route == ArchiveRoute::HistoricalResource
                        || !decision_missing(root, id, "finalize"))
                {
                    incomplete_archives.insert(id.clone(), IncompleteArchive::ResourceFinalization);
                    continue;
                }
                closed_resource = resource;
            } else if let Some(context) = resource.as_ref().filter(|context| {
                archived && !close_present && history.default_push_matches_resource(context)
            }) {
                if !decision_missing(root, id, "finalize-recovery") {
                    return None;
                }
                open_push_resource = Some(context.clone());
            } else if archived && !close_present && resource.is_some() {
                incomplete_archives.insert(
                    id.clone(),
                    IncompleteArchive::ResourceFinalizationUnconfirmed,
                );
                continue;
            } else if resource.is_some() || !decision_missing(root, id, "finalize") {
                return None;
            }
        } else if route == ArchiveRoute::HistoricalResource {
            closed_resource = archived_contract_digest(root, id)
                .and_then(|(contract, _)| effective_resource_context(root, id, &contract))
                .ok()
                .flatten();
            if closed_resource.is_none() {
                incomplete_archives.insert(id.clone(), IncompleteArchive::ResourceFinalization);
                continue;
            }
        }
        if !places.contains("archive") {
            continue;
        }
        if places.len() != 1 {
            return None;
        }
        let archive = format!(".ai/work-items/archive/{id}");
        let contract_path = format!("{archive}.contract.json");
        let manifest = format!("{archive}.archive.json");
        let manifest = match ordinary_record(root, &manifest) {
            Some(value) => value,
            None if missing_manifest_is_ordinary(
                root,
                id,
                repository_id,
                &contract_path,
                &manifest,
            ) =>
            {
                incomplete_archives.insert(id.clone(), IncompleteArchive::Manifest);
                continue;
            }
            None if classification == "current_release_cycle"
                && matches!(
                    fs::symlink_metadata(root.join(&manifest)),
                    Ok(metadata) if metadata.is_file()
                ) =>
            {
                incomplete_archives.insert(id.clone(), IncompleteArchive::InvalidManifest);
                continue;
            }
            None => return None,
        };
        let evidence = format!(".ai/evidence/{id}.verification.json");
        let required = projection_required.get(id).copied().unwrap_or_else(|| {
            !classifications
                .get(id)
                .is_some_and(|kind| exempt_archive(kind))
        });
        let item_rows = rows
            .get(id)
            .or_else(|| governance_short_work_item_id(id).and_then(|short| rows.get(&short)));
        if retired_successors.contains(id) {
            if manifest["state"] != "replaced"
                || !decision_missing(root, id, "close")
                || !validate_retirement_projection(root, id, "", false).ok()?
            {
                return None;
            }
            let retirement = format!(".ai/decisions/{id}.retirement.json");
            if required {
                archive_findings.extend(retirement_parity(
                    id,
                    item_rows,
                    &retirement,
                    &evidence,
                    false,
                ));
            }
            continue;
        }
        let integrated =
            manifest["state"] == "retired" && manifest["retirementDisposition"] == "integrated";
        let replaced =
            manifest["state"] == "replaced" && manifest["retirementDisposition"] == "replaced";
        if (integrated || replaced)
            && hosted
                .is_none_or(|history| history.independent_retirement_matches_checkout(root, id))
            && ordinary_unbound_archive(root, id, repository_id, &contract_path)
            && (decision_missing(root, id, "close") || decision_missing(root, id, "retirement"))
            && [
                "cross-checkout-closeout-origin",
                "cross-checkout-closeout-recovery",
                "finalize-recovery",
            ]
            .into_iter()
            .all(|kind| decision_missing(root, id, kind))
            && !crate::legacy_closeout_source::has_obligation(root, id)
            && crate::recovery_decision_candidate_paths(root, id, true)
                .is_ok_and(|(paths, _)| paths.is_empty())
        {
            let retirement = format!(".ai/decisions/{id}.retirement.json");
            if decision_missing(root, id, "retirement") {
                incomplete_archives.insert(id.clone(), IncompleteArchive::MissingRetirement);
            } else {
                let receipt = ordinary_record(root, &retirement)?;
                let digest = cockpit_protocol::digest_json(&receipt).ok()?;
                let successor_is_bound = !replaced
                    || verified_replacement_successor(root, id, repository_id, &receipt, locations)
                        .is_some();
                let verified = successor_is_bound
                    && crate::documentation_status::retirement_receipt_projection(
                        root,
                        id,
                        Path::new(&retirement),
                        digest.as_str(),
                    )
                    .ok()?;
                if verified {
                    if integrated {
                        integrated_retirements.insert(id.clone());
                    } else {
                        retired_successors.insert(id.clone());
                    }
                    if required {
                        archive_findings.extend(retirement_parity(
                            id,
                            item_rows,
                            &retirement,
                            &evidence,
                            integrated,
                        ));
                    }
                } else {
                    incomplete_archives.insert(id.clone(), IncompleteArchive::InvalidRetirement);
                }
            }
            continue;
        }
        let recovery = recoveries.get(id);
        let open_recovery = recovery.filter(|recovery| match recovery.state {
            RecoveryState::AwaitingSuccessorClose { .. }
            | RecoveryState::RecoveredWithoutPredecessorClose => true,
            RecoveryState::Recovered | RecoveryState::Invalid => {
                decision_missing(root, id, "close")
            }
            RecoveryState::Pending | RecoveryState::Retired => false,
        });
        if (!manifest["state"].is_null()
            && manifest["state"] != "archived"
            && !(manifest["state"] == "superseded" && open_recovery.is_some()))
            || manifest.get("retirementDisposition").is_some()
            || manifest.get("retirementReceiptPath").is_some()
            || !matches!(
                fs::symlink_metadata(root.join(format!(".ai/decisions/{id}.retirement.json"))),
                Err(error) if error.kind() == ErrorKind::NotFound
            )
        {
            return None;
        }
        let outcome_path = format!(".ai/work-items/archive/{id}.outcome.json");
        if root.join(&outcome_path).is_file() {
            let outcome = ordinary_record(root, &outcome_path)?;
            if outcome["workItemId"].as_str() != Some(id.as_str())
                || (outcome["decisionState"] != "green" && recovery.is_none())
            {
                archive_findings.push(finding(id, "invalid_outcome", &outcome_path));
            }
        }
        let close = format!(".ai/decisions/{id}.close.json");
        if let Some(recovery) = open_recovery {
            let evidence_valid = valid_archive_evidence(root, id, repository_id, &evidence);
            if !evidence_valid {
                archive_findings.push(finding(
                    id,
                    archive_evidence_failure(root, &evidence),
                    &evidence,
                ));
            }
            let invalid = matches!(recovery.state, RecoveryState::Invalid);
            if invalid {
                archive_findings.push(finding(
                    id,
                    "invalid_ordinary_successor_lineage",
                    &recovery.decision,
                ));
            }
            if required {
                let findings = match recovery.state {
                    RecoveryState::AwaitingSuccessorClose { .. }
                        if let Some(owns_ledgers) = recovery.late_parity_owner =>
                    {
                        let history = if let Some(hosted) = hosted {
                            hosted.prearchive_parity_history(root, &evidence)
                        } else {
                            PrearchiveParityHistory::at_checkout(root, &evidence)
                        };
                        Some(pending_successor_parity(
                            id,
                            item_rows,
                            &recovery.decision,
                            &evidence,
                            history.as_ref().filter(|_| evidence_valid),
                            owns_ledgers,
                        ))
                    }
                    RecoveryState::AwaitingSuccessorClose { recovered_parity } => {
                        supersession_parity(
                            id,
                            item_rows,
                            &recovery.decision,
                            &evidence,
                            recovered_parity,
                            evidence_valid,
                        )
                    }
                    RecoveryState::Recovered | RecoveryState::RecoveredWithoutPredecessorClose
                        if evidence_valid =>
                    {
                        let history = if let Some(hosted) = hosted {
                            hosted.prearchive_parity_history(root, &evidence)
                        } else {
                            PrearchiveParityHistory::at_checkout(root, &evidence)
                        };
                        archive_parity(
                            id,
                            item_rows,
                            Some(&recovery.decision),
                            &evidence,
                            ArchiveParity::OrdinaryClosed {
                                history: history.as_ref(),
                                recovered: true,
                            },
                        )
                    }
                    _ => archive_parity(
                        id,
                        item_rows,
                        Some(&recovery.decision),
                        &evidence,
                        ArchiveParity::Closed {
                            recovered: !invalid,
                            evidence_valid: evidence_valid && !invalid,
                        },
                    ),
                }?;
                archive_findings.extend(findings);
            }
            continue;
        }
        if hosted.is_some() && (!manifest["files"].is_object() || manifest["state"] != "archived") {
            return None;
        }
        let evidence_valid = valid_archive_evidence(root, id, repository_id, &evidence);
        if !evidence_valid {
            archive_findings.push(finding(
                id,
                archive_evidence_failure(root, &evidence),
                &evidence,
            ));
        }
        match fs::symlink_metadata(root.join(&close)) {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if route == ArchiveRoute::ReviewedClosed {
                    return None;
                }
                let timing = if let Some(history) = hosted {
                    if !proves_plain_archived_open(root, id, repository_id) {
                        return None;
                    }
                    if let Some(context) = open_push_resource.as_ref() {
                        history.default_push_resource_timing(root, id, context, evidence_valid)?
                    } else if history.is_non_default_pull_request() {
                        ArchiveTiming::ClosureRequired
                    } else if let Some(review) = reviewed {
                        match history.pending_source_evidence(root, id)? {
                            PendingSourceEvidence::MissingVerification => {
                                incomplete_archives
                                    .insert(id.clone(), IncompleteArchive::Verification);
                                continue;
                            }
                            PendingSourceEvidence::Complete => {
                                if !evidence_valid
                                    || !proves_hosted_unmerged_finalization(root, review)
                                {
                                    open_archives.insert(
                                        id.clone(),
                                        ArchiveTiming::InvalidPremergeFinalization,
                                    );
                                    continue;
                                }
                                if required && item_rows.is_none() {
                                    required_pending_registrations.insert(id.clone());
                                    pending_archives.insert(id.clone());
                                    continue;
                                }
                                ArchiveTiming::FinalizedReview
                            }
                            PendingSourceEvidence::AwaitingFinalization
                                if evidence_valid
                                    && (!history.requires_explicit_archive_source_proof()
                                        || crate::verify_archive_manifest(root, id, &manifest)
                                            .is_ok()) =>
                            {
                                ArchiveTiming::Introduced
                            }
                            PendingSourceEvidence::AwaitingFinalization => {
                                ArchiveTiming::ClosureRequired
                            }
                        }
                    } else if let Some(context) =
                        closed_resource.as_ref().filter(|_| history.is_release())
                    {
                        history.selected_release_finalization_timing(
                            root,
                            id,
                            context,
                            evidence_valid,
                        )?
                    } else if history.is_release() || route == ArchiveRoute::HistoricalResource {
                        ArchiveTiming::ClosureRequired
                    } else {
                        history.timing(root, &contract_path)
                    }
                } else if route == ArchiveRoute::Ordinary
                    && !decision_missing(root, id, "finalize")
                    && decision_missing(root, id, "finalize-recovery")
                    && proves_plain_archived_open(root, id, repository_id)
                {
                    let verified = evidence_valid
                        && crate::verify_archive_manifest(root, id, &manifest).is_ok()
                        && proves_local_unmerged_finalization(root, id);
                    if (item_rows.is_none() && !verified)
                        || (required
                            && !item_rows.is_some_and(|rows| {
                                PARITY_PAGES.iter().all(|page| rows.contains_key(page))
                            }))
                    {
                        if verified && item_rows.is_none() {
                            required_pending_registrations.insert(id.clone());
                        }
                        pending_archives.insert(id.clone());
                        continue;
                    }
                    if !verified {
                        open_archives
                            .insert(id.clone(), ArchiveTiming::InvalidPremergeFinalization);
                        continue;
                    }
                    ArchiveTiming::FinalizedReview
                } else if route == ArchiveRoute::Ordinary
                    && decision_missing(root, id, "finalize")
                    && decision_missing(root, id, "finalize-recovery")
                    && evidence_valid
                    && proves_plain_archived_open(root, id, repository_id)
                    && proves_local_archive_source(root, id, repository_id, &manifest, &evidence)
                {
                    ArchiveTiming::Introduced
                } else if (route == ArchiveRoute::HistoricalResource
                    || ordinary_unbound_archive(root, id, repository_id, &contract_path))
                    && proves_plain_archived_open(root, id, repository_id)
                {
                    ArchiveTiming::ClosureRequired
                } else {
                    pending_archives.insert(id.clone());
                    continue;
                };
                if required {
                    let finalized = matches!(timing, ArchiveTiming::FinalizedReview);
                    let grace = finalized || matches!(timing, ArchiveTiming::Introduced);
                    let finalize = format!(".ai/decisions/{id}.finalize.json");
                    let findings = if grace && evidence_valid {
                        let history = if let Some(hosted) = hosted {
                            hosted.prearchive_parity_history(root, &evidence)
                        } else {
                            PrearchiveParityHistory::at_checkout(root, &evidence)
                        };
                        archive_parity(
                            id,
                            item_rows,
                            finalized.then_some(finalize.as_str()),
                            &evidence,
                            ArchiveParity::Grace {
                                history: history.as_ref(),
                            },
                        )
                    } else {
                        archive_parity(
                            id,
                            item_rows,
                            None,
                            &evidence,
                            ArchiveParity::FailedOpen { grace },
                        )
                    }?;
                    archive_findings.extend(findings);
                }
                open_archives.insert(id.clone(), timing);
            }
            Ok(metadata) if metadata.is_file() && route != ArchiveRoute::ReviewedOpen => {
                let closure = match ordinary_record(root, &close).filter(|closure| {
                    ordinary_close_shape(closure)
                        || (closure["humanDecision"] == "superseded"
                            && recovery.is_some_and(|record| {
                                matches!(record.state, RecoveryState::Recovered)
                            })
                            && crate::historical_compatibility::close_decision_is_valid_for_status(
                                root,
                                id,
                                repository_id,
                            ))
                }) {
                    Some(closure) => closure,
                    None if closed_resource.is_some()
                        || matches!(
                            route,
                            ArchiveRoute::ReviewedClosed
                                | ArchiveRoute::RevalidationSuccessorClosed
                        ) =>
                    {
                        incomplete_archives
                            .insert(id.clone(), IncompleteArchive::ResourceFinalization);
                        continue;
                    }
                    None => return None,
                };
                if route == ArchiveRoute::ReviewedClosed
                    && closed_resource.is_none()
                    && crate::verify_archive_manifest(root, id, &manifest).is_err()
                {
                    incomplete_archives.insert(id.clone(), IncompleteArchive::InvalidManifest);
                    continue;
                }
                if let Some(context) = closed_resource.as_ref() {
                    let closure_proof = if evidence_valid {
                        proves_resource_closure(
                            root,
                            id,
                            repository_id,
                            context,
                            &manifest,
                            &closure,
                            hosted,
                        )
                    } else {
                        ResourceClosureProof::Invalid
                    };
                    let incomplete = match closure_proof {
                        ResourceClosureProof::Proven => None,
                        ResourceClosureProof::Unconfirmed => {
                            Some(IncompleteArchive::ResourceFinalizationUnconfirmed)
                        }
                        ResourceClosureProof::Invalid => {
                            Some(IncompleteArchive::ResourceFinalization)
                        }
                    };
                    if let Some(incomplete) = incomplete {
                        incomplete_archives.insert(id.clone(), incomplete);
                        continue;
                    }
                }
                let invalid_recovery =
                    recovery.is_some_and(|record| matches!(record.state, RecoveryState::Invalid));
                let unverified_successor = !evidence_valid
                    && recoveries.values().any(|parent| {
                        parent.successor == *id && matches!(parent.state, RecoveryState::Invalid)
                    });
                if unverified_successor {
                    unverified_successor_archives.insert(id.clone());
                } else if hosted.is_none()
                    && recovery.is_none()
                    && !evidence_valid
                    && matches!(
                        fs::symlink_metadata(root.join(&evidence)),
                        Err(error) if error.kind() == ErrorKind::NotFound
                    )
                    && ordinary_unbound_archive(root, id, repository_id, &contract_path)
                    && closure["workItemId"].as_str() == Some(id)
                    && closure["repositoryId"].as_str() == Some(repository_id)
                {
                    incomplete_archives.insert(id.clone(), IncompleteArchive::Verification);
                    continue;
                } else {
                    if recovery.is_none() && !proves_plain_archived_close(root, id, repository_id) {
                        return None;
                    }
                    if hosted.is_none()
                        && !evidence_valid
                        && !ordinary_unbound_archive(root, id, repository_id, &contract_path)
                    {
                        return None;
                    }
                }
                if required {
                    let decision =
                        recovery.map_or(close.as_str(), |value| value.decision_path(&close));
                    let recovered = recovery
                        .is_some_and(|value| matches!(value.state, RecoveryState::Recovered));
                    let ordinary = evidence_valid
                        && recovery.is_none_or(|recovery| {
                            matches!(
                                recovery.state,
                                RecoveryState::Pending | RecoveryState::Recovered
                            )
                        });
                    let conditional = item_rows.is_some_and(|rows| {
                        rows.iter().any(|(page, row)| {
                            governance_status_cell(row)
                                .is_some_and(|status| prearchive_statuses(page).contains(&status))
                        })
                    });
                    let history = if ordinary && conditional {
                        if let Some(hosted) = hosted {
                            hosted.prearchive_parity_history(root, &evidence)
                        } else {
                            PrearchiveParityHistory::at_checkout(root, &evidence)
                        }
                    } else {
                        None
                    };
                    let parity = if ordinary {
                        ArchiveParity::OrdinaryClosed {
                            history: history.as_ref(),
                            recovered,
                        }
                    } else {
                        ArchiveParity::Closed {
                            recovered,
                            evidence_valid: evidence_valid && !invalid_recovery,
                        }
                    };
                    archive_findings.extend(archive_parity(
                        id,
                        item_rows,
                        Some(decision),
                        &evidence,
                        parity,
                    )?);
                }
                if let Some(recovery) = recovery
                    && matches!(recovery.state, RecoveryState::Invalid)
                {
                    archive_findings.push(finding(
                        id,
                        "invalid_ordinary_successor_lineage",
                        &recovery.decision,
                    ));
                } else if !unverified_successor {
                    closed_archives.insert(id.clone());
                }
            }
            Ok(metadata) if !metadata.is_file() && recovery.is_none() => {
                incomplete_archives.insert(id.clone(), IncompleteArchive::InvalidClose);
            }
            _ => return None,
        }
    }
    Some(OrdinaryReport {
        pending_archives,
        required_pending_registrations,
        incomplete_archives,
        closed_archives,
        recoveries,
        revalidations,
        retired_successors,
        integrated_retirements,
        unverified_successor_archives,
        open_archives,
        archive_findings,
        historical_short_rows,
        proved_historical_archive,
    })
}

impl OrdinaryReport {
    pub(super) fn has_archives(&self) -> bool {
        self.proved_historical_archive
            || !self.open_archives.is_empty()
            || !self.pending_archives.is_empty()
            || !self.closed_archives.is_empty()
            || !self.recoveries.is_empty()
            || !self.revalidations.is_empty()
            || !self.retired_successors.is_empty()
            || !self.integrated_retirements.is_empty()
            || !self.incomplete_archives.is_empty()
    }

    pub(super) fn pending_archives_are_classified(&self, pending: &Value) -> bool {
        if pending["state"] == "invalid" {
            return true;
        }
        let missing = self.missing_pending_registrations(pending);
        let remaining: BTreeSet<_> = self.pending_archives.difference(&missing).collect();
        if remaining.is_empty() || pending["ordinaryFinalizations"] == json!(remaining) {
            return true;
        }
        let verified = pending["ordinaryFinalizations"].as_array();
        remaining.into_iter().all(|id| {
            verified.is_some_and(|ids| ids.iter().any(|entry| entry.as_str() == Some(id.as_str())))
                || rejected_pending_registration(pending, id).is_some()
        })
    }

    fn missing_pending_registrations(&self, pending: &Value) -> BTreeSet<String> {
        let Some(entries) = pending["entries"]
            .as_array()
            .filter(|_| pending["state"] == "checked")
        else {
            return BTreeSet::new();
        };
        let Some(registered) = entries
            .iter()
            .map(|record| record["entry"]["workItemId"].as_str())
            .collect::<Option<BTreeSet<_>>>()
        else {
            return BTreeSet::new();
        };
        self.required_pending_registrations
            .iter()
            .filter(|id| !registered.contains(id.as_str()))
            .cloned()
            .collect()
    }

    pub(super) fn finish(self, projection: &Value) -> Option<Value> {
        let pending = &projection["pendingParity"];
        if !self.pending_archives_are_classified(pending) {
            return None;
        }
        let missing_registrations = self.missing_pending_registrations(pending);
        let mut findings = projection["ledgerFindings"].as_array()?.clone();
        findings.retain(|record| {
            record["code"] != "ambiguous_short_id"
                || record["workItemId"]
                    .as_str()
                    .is_none_or(|id| !self.historical_short_rows.contains(id))
        });
        if projection["documentationPolicyState"] == "invalid" {
            findings.push(finding(
                "repository",
                "invalid_documentation_policy",
                POLICY,
            ));
        }
        findings.extend(
            projection["workItemRecordFindings"]
                .as_array()?
                .iter()
                .cloned(),
        );
        findings.extend(self.archive_findings);
        findings.retain(|record| {
            record["workItemId"]
                .as_str()
                .and_then(|id| self.incomplete_archives.get(id))
                .is_none_or(|incomplete| record["code"] != incomplete.code())
        });
        findings.extend(
            self.incomplete_archives
                .iter()
                .map(|(id, incomplete)| incomplete.finding(id)),
        );
        for id in &missing_registrations {
            let mut record = finding(id, "missing_pending_parity_registration", REGISTRY);
            record["message"] = json!(
                "Use the Runtime to record the required parity evidence for this Work Item, then rerun governance."
            );
            findings.push(record);
        }
        let mut inventory = projection["inventory"].as_array()?.clone();
        let locations = projection["locations"].as_object()?;
        let published_rows = &projection["rows"];
        match pending["state"].as_str()? {
            "checked" => {
                for result in pending["entries"].as_array()? {
                    let id = result["entry"]["workItemId"].as_str()?;
                    if !locations.contains_key(id) {
                        findings.push(finding(id, "pending_parity_work_item_missing", REGISTRY));
                    } else if self.closed_archives.contains(id)
                        || self
                            .revalidations
                            .get(id)
                            .is_some_and(|record| record.state == RevalidationState::Closed)
                        || (self.open_archives.contains_key(id)
                            && (published_rows.get(id).is_some()
                                || governance_short_work_item_id(id)
                                    .is_some_and(|short| published_rows.get(&short).is_some())))
                    {
                        findings.push(finding(id, "stale_pending_parity_registration", REGISTRY));
                    } else if let Some(code) = rejected_pending_registration(pending, id) {
                        findings.push(finding(id, code, REGISTRY));
                    } else if !self.pending_archives.contains(id) {
                        findings.push(finding(id, "invalid_pending_parity_registration", REGISTRY));
                    }
                }
            }
            "invalid" => findings.push(finding(
                "repository",
                "invalid_pending_parity_registry",
                REGISTRY,
            )),
            _ => return None,
        }
        let invalid_policy: BTreeSet<_> = projection["invalidProjectionWorkItems"]
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect::<Option<_>>()?;
        for row in &mut inventory {
            let id = row["workItemId"].as_str()?.to_owned();
            let revalidation = self.revalidations.get(&id);
            let exempt = exempt_archive(row["classification"].as_str()?);
            if exempt
                && revalidation.is_none()
                && !self.open_archives.contains_key(&id)
                && !self.pending_archives.contains(&id)
            {
                if let Some(incomplete) = self.incomplete_archives.get(&id) {
                    row["lifecycleState"] = json!(incomplete.lifecycle_state());
                } else if self.closed_archives.contains(&id) {
                    row["decisionPath"] = json!(format!(".ai/decisions/{id}.close.json"));
                    row["lifecycleState"] = json!("closed");
                }
                continue;
            }
            let location = row["location"].as_str()?;
            let integrated = self.integrated_retirements.contains(&id);
            let retired = integrated || self.retired_successors.contains(&id);
            if invalid_policy.contains(id.as_str()) {
                findings.push(finding(
                    &id,
                    "invalid_documentation_policy",
                    &format!(".ai/work-items/{location}/{id}.contract.json"),
                ));
            }
            if !retired && let Some(issues) = projection["workItemDocumentIssues"].get(&id) {
                for issue in issues.as_array()? {
                    findings.push(finding(
                        &id,
                        issue["code"].as_str()?,
                        issue["path"].as_str()?,
                    ));
                }
            }
            if let Some(revalidation) = revalidation {
                row["decisionPath"] = json!(if revalidation.state == RevalidationState::Closed {
                    format!(".ai/decisions/{id}.close.json")
                } else {
                    revalidation.path.clone()
                });
                if let Some(successor) = revalidation.successor.as_ref() {
                    row["successorWorkItemId"] = json!(successor);
                }
                let successor_incomplete = revalidation
                    .successor
                    .as_ref()
                    .and_then(|successor| self.incomplete_archives.get(successor));
                let state = match (revalidation.state, successor_incomplete) {
                    (RevalidationState::AwaitingSuccessor, _) => "awaiting_successor_close",
                    (RevalidationState::AwaitingPredecessorClose, _) => "closure_missing",
                    (RevalidationState::Closed, None) => {
                        row["assurance"] = json!("historical_low");
                        "recovered"
                    }
                    (RevalidationState::UnconfirmedFinalization, _)
                    | (
                        RevalidationState::Closed,
                        Some(IncompleteArchive::ResourceFinalizationUnconfirmed),
                    ) => "unknown",
                    (RevalidationState::Invalid | RevalidationState::Closed, _) => {
                        "closure_invalid"
                    }
                };
                row["lifecycleState"] = json!(state);
                continue;
            }
            let closed = self.closed_archives.contains(&id);
            let hosted_timing = self.open_archives.get(&id);
            let recovery = self.recoveries.get(&id);
            let unverified = self.unverified_successor_archives.contains(&id);
            let incomplete = self.incomplete_archives.contains_key(&id);
            if closed
                || self.pending_archives.contains(&id)
                || hosted_timing.is_some()
                || recovery.is_some()
                || unverified
                || retired
                || incomplete
            {
                if let Some(digest) = projection["archiveDigestFindings"].get(&id) {
                    if !digest.is_null() {
                        findings.push(digest.clone());
                    }
                } else if !exempt {
                    return None;
                }
                if let Some(incomplete) = self.incomplete_archives.get(&id) {
                    row["lifecycleState"] = json!(incomplete.lifecycle_state());
                    if matches!(incomplete, IncompleteArchive::InvalidRetirement) {
                        row["decisionPath"] = json!(format!(".ai/decisions/{id}.retirement.json"));
                    }
                } else if missing_registrations.contains(&id) {
                    row["lifecycleState"] = json!("pending_parity_registration_missing");
                } else if let Some(recovery) = recovery {
                    row["decisionPath"] =
                        json!(recovery.decision_path(&format!(".ai/decisions/{id}.close.json")));
                    row["lifecycleState"] = match recovery.state {
                        RecoveryState::Pending => {
                            row["pendingSuccessorWorkItemId"] = json!(recovery.successor);
                            json!("closed")
                        }
                        RecoveryState::Retired => {
                            row["retiredSuccessorWorkItemId"] = json!(recovery.successor);
                            json!("closed")
                        }
                        RecoveryState::Recovered
                        | RecoveryState::RecoveredWithoutPredecessorClose => json!("recovered"),
                        RecoveryState::AwaitingSuccessorClose { recovered_parity } => {
                            if recovered_parity {
                                row["recoveredPredecessorProjection"] = json!(true);
                            }
                            json!("awaiting_successor_close")
                        }
                        RecoveryState::Invalid => json!("closure_invalid"),
                    };
                } else if retired {
                    row["decisionPath"] = json!(format!(".ai/decisions/{id}.retirement.json"));
                    row["lifecycleState"] = json!(if integrated { "retired" } else { "replaced" });
                } else if unverified {
                    row["lifecycleState"] = json!("closure_invalid");
                } else if closed {
                    row["decisionPath"] = json!(format!(".ai/decisions/{id}.close.json"));
                    row["lifecycleState"] = json!("closed");
                } else if let Some(timing) = hosted_timing {
                    let (state, failure) = match timing {
                        ArchiveTiming::FinalizedReview => {
                            row["decisionPath"] =
                                json!(format!(".ai/decisions/{id}.finalize.json"));
                            ("awaiting_merge_close", None)
                        }
                        ArchiveTiming::StaleFinalized => {
                            let finalize = format!(".ai/decisions/{id}.finalize.json");
                            row["decisionPath"] = json!(finalize);
                            findings.push(finding(&id, "stale_awaiting_merge_close", &finalize));
                            ("stale_awaiting_merge_close", None)
                        }
                        ArchiveTiming::InvalidPremergeFinalization => {
                            let finalize = format!(".ai/decisions/{id}.finalize.json");
                            findings.push(finding(&id, "invalid_premerge_finalize", &finalize));
                            ("closure_missing", Some("missing_terminal_decision"))
                        }
                        ArchiveTiming::Introduced => ("awaiting_merge_close", None),
                        ArchiveTiming::AlreadyPresent | ArchiveTiming::ClosureRequired => {
                            ("closure_missing", Some("missing_terminal_decision"))
                        }
                        ArchiveTiming::Unknown => ("unknown", Some("archive_timing_unverified")),
                    };
                    row["lifecycleState"] = json!(state);
                    if let Some(code) = failure {
                        findings.push(finding(
                            &id,
                            code,
                            &format!(".ai/decisions/{id}.close.json"),
                        ));
                    }
                } else if pending["state"] == "invalid"
                    || rejected_pending_registration(pending, &id).is_some()
                {
                    row["lifecycleState"] = json!("closure_missing");
                    findings.push(finding(
                        &id,
                        "missing_terminal_decision",
                        &format!(".ai/decisions/{id}.close.json"),
                    ));
                } else {
                    row["decisionPath"] = json!(format!(".ai/decisions/{id}.finalize.json"));
                    row["lifecycleState"] = json!("pending_parity_registration");
                    row["pendingParityRegistryPath"] = json!(REGISTRY);
                }
            } else {
                let active = projection["activeParity"].get(&id)?;
                row["lifecycleState"] = json!(active["lifecycleState"].as_str()?);
                findings.extend(active["findings"].as_array()?.iter().cloned());
            }
        }
        let problems = &projection["problemCatalog"];
        for issue in problems["findings"].as_array()? {
            findings.push(finding(
                issue["workItemId"].as_str()?,
                issue["code"].as_str()?,
                issue["path"].as_str()?,
            ));
        }
        Some(json!({
            "findings": findings,
            "inventory": inventory,
            "problems": problems["problems"].as_array()?,
        }))
    }
}

fn verified_replacement_successor(
    root: &Path,
    predecessor: &str,
    repository_id: &str,
    receipt: &Value,
    locations: &BTreeMap<String, BTreeSet<String>>,
) -> Option<()> {
    let successor = receipt["successorWorkItemId"].as_str()?;
    if successor == predecessor {
        return None;
    }
    crate::validate_work_item_id(successor).ok()?;
    let places = locations.get(successor)?;
    if places.len() != 1 {
        return None;
    }
    let place = places.first()?;
    let contract = ordinary_record(
        root,
        &format!(".ai/work-items/{place}/{successor}.contract.json"),
    )?;
    (contract["workItemId"] == successor && contract["repositoryId"] == repository_id).then_some(())
}

fn rejected_pending_registration(pending: &Value, id: &str) -> Option<&'static str> {
    let result = pending["entries"]
        .as_array()?
        .iter()
        .find(|result| result["entry"]["workItemId"].as_str() == Some(id))?;
    let local = &result["localLifecycle"];
    let outcome = local["byLifecycleState"]["awaiting_merge_close"]
        .as_str()
        .or_else(|| local["otherwise"].as_str());
    match outcome {
        Some("stale") => Some("stale_pending_parity_registration"),
        Some("invalid") => Some("invalid_pending_parity_registration"),
        _ if result["binding"]["state"] == "invalid" => Some("invalid_pending_parity_registration"),
        _ => None,
    }
}

fn exempt_archive(classification: &str) -> bool {
    matches!(classification, "historical" | "legacy")
}

fn retirement_parity(
    id: &str,
    rows: Option<&BTreeMap<&'static str, String>>,
    retirement: &str,
    evidence: &str,
    integrated: bool,
) -> Vec<Value> {
    let mut findings = Vec::new();
    let statuses = if integrated {
        ["Retired", "已退役", "Retired"]
    } else {
        ["Replaced", "已替代", "Replaced"]
    };
    for (page, status) in PARITY_PAGES.into_iter().zip(statuses) {
        let Some(line) = rows.and_then(|rows| rows.get(page)) else {
            findings.push(finding(id, "missing_parity_entry", page));
            continue;
        };
        if !line.contains(retirement) {
            findings.push(finding(id, "missing_parity_evidence", page));
        }
        if !line.contains("not_verified") {
            findings.push(finding(
                id,
                "missing_retirement_not_verified_projection",
                page,
            ));
        }
        if line.contains(evidence) {
            findings.push(finding(
                id,
                "retirement_projection_claims_verification_evidence",
                page,
            ));
        }
        if !governance_status_cell(line).is_some_and(|cell| {
            cell == status
                || (integrated
                    && cell
                        .strip_prefix(status)
                        .is_some_and(|tail| tail.starts_with(" →") || tail.starts_with(" ->")))
        }) {
            findings.push(finding(id, "stale_parity_status", page));
        }
    }
    findings
}

fn pending_successor_parity(
    id: &str,
    rows: Option<&BTreeMap<&'static str, String>>,
    decision: &str,
    evidence: &str,
    history: Option<&PrearchiveParityHistory<'_>>,
    owns_ledgers: bool,
) -> Vec<Value> {
    let decision_link = format!("`{decision}`");
    let complete_registration = PARITY_PAGES.iter().all(|page| {
        rows.and_then(|rows| rows.get(page)).is_some_and(|line| {
            governance_status_cell(line)
                .is_some_and(|status| prearchive_statuses(page).contains(&status))
                && has_prearchive_record_links(id, line)
                && line.contains(&decision_link)
        })
    });
    let mut findings = Vec::new();
    for (page, pending) in [
        (PARITY_PAGES[0], &["In progress"][..]),
        (PARITY_PAGES[1], &["进行中"][..]),
        (PARITY_PAGES[2], &["進行中", "In progress"][..]),
    ] {
        let Some(line) = rows.and_then(|rows| rows.get(page)) else {
            findings.push(finding(id, "missing_parity_entry", page));
            continue;
        };
        let has_evidence = line.contains(evidence);
        let has_decision = line.contains(decision);
        if !has_evidence {
            findings.push(finding(id, "missing_parity_evidence", page));
        }
        if !has_decision {
            findings.push(finding(id, "missing_parity_decision", page));
        }
        if governance_status_cell(line)
            .is_some_and(|status| prearchive_statuses(page).contains(&status))
        {
            if !has_prearchive_record_links(id, line) {
                findings.push(finding(id, "invalid_prearchive_parity_registration", page));
                continue;
            }
            let proof = history.map_or(RegistrationEvidence::Unverified, |history| {
                history.prove(id, page, line, true)
            });
            match proof {
                RegistrationEvidence::Confirmed => {}
                RegistrationEvidence::Late if owns_ledgers && complete_registration => {
                    let mut warning =
                        finding(id, "recovered_postarchive_parity_registration", page);
                    warning["severity"] = json!("historical");
                    findings.push(warning);
                }
                RegistrationEvidence::Late => {
                    findings.push(finding(id, "stale_prearchive_parity_registration", page));
                }
                RegistrationEvidence::Unverified => {
                    findings.push(finding(id, "prearchive_parity_timing_unverified", page));
                }
            }
        } else if !status_cell_matches(line, pending.iter().copied()) {
            findings.push(finding(id, "stale_parity_status", page));
        }
    }
    findings
}

fn supersession_parity(
    id: &str,
    rows: Option<&BTreeMap<&'static str, String>>,
    decision: &str,
    evidence: &str,
    recovered: bool,
    evidence_valid: bool,
) -> Option<Vec<Value>> {
    let mut findings = Vec::new();
    for (page, pending, recovery) in [
        (PARITY_PAGES[0], &["In progress"][..], &["Recovered"][..]),
        (PARITY_PAGES[1], &["进行中"][..], &["已恢复"][..]),
        (
            PARITY_PAGES[2],
            &["進行中", "In progress"][..],
            &["Recovered", "復旧済み"][..],
        ),
    ] {
        let Some(line) = rows.and_then(|rows| rows.get(page)) else {
            findings.push(finding(id, "missing_parity_entry", page));
            continue;
        };
        let conditional = prearchive_statuses(page)
            .iter()
            .any(|token| line.contains(&format!("| {token} |")));
        if conditional && evidence_valid {
            return None;
        }
        if conditional && !has_prearchive_record_links(id, line) {
            findings.push(finding(id, "invalid_prearchive_parity_registration", page));
        }
        if !line.contains(evidence) {
            findings.push(finding(id, "missing_parity_evidence", page));
        }
        if !line.contains(decision) {
            findings.push(finding(id, "missing_parity_decision", page));
        }
        if !status_cell_matches(
            line,
            pending
                .iter()
                .copied()
                .chain(recovery.iter().copied().filter(|_| recovered)),
        ) {
            findings.push(finding(id, "stale_parity_status", page));
        }
    }
    Some(findings)
}

fn status_cell_matches<'a>(line: &str, mut tokens: impl Iterator<Item = &'a str>) -> bool {
    governance_status_cell(line).is_some_and(|cell| {
        tokens.any(|token| {
            cell == token
                || cell
                    .strip_prefix(token)
                    .is_some_and(|tail| tail.starts_with(" →") || tail.starts_with(" ->"))
        })
    })
}

fn archive_evidence_failure(root: &Path, evidence: &str) -> &'static str {
    match fs::symlink_metadata(root.join(evidence)) {
        Ok(metadata) if !metadata.is_file() => "missing_evidence",
        Err(error) if error.kind() == ErrorKind::NotFound => "missing_evidence",
        _ => "invalid_evidence",
    }
}

fn valid_archive_evidence(root: &Path, id: &str, repository_id: &str, evidence: &str) -> bool {
    ordinary_record(root, evidence).is_some_and(|receipt| {
        receipt["workItemId"].as_str() == Some(id)
            && receipt["repositoryId"].as_str() == Some(repository_id)
            && receipt["passed"] == true
            && receipt["runtimeDigest"]
                .as_str()
                .is_some_and(|digest| digest.parse::<Digest>().is_ok())
            && receipt["runtimeVersion"]
                .as_str()
                .is_some_and(|version| !version.is_empty())
    })
}

fn proves_local_archive_source(
    root: &Path,
    id: &str,
    repository_id: &str,
    manifest: &Value,
    evidence_path: &str,
) -> bool {
    let proof = || -> Option<bool> {
        let path = format!(".ai/work-items/archive/{id}.contract.json");
        let raw = ordinary_record(root, &path)?;
        let canonical_digest = cockpit_protocol::digest_json(&raw).ok()?;
        let evidence = ordinary_record(root, evidence_path)?;
        if evidence["contractDigest"].as_str() != Some(canonical_digest.as_str()) {
            return Some(false);
        }
        crate::verify_archive_manifest(root, id, manifest).ok()?;
        let (contract, _) = archived_contract_digest(root, id).ok()?;
        let context = effective_resource_context(root, id, &contract).ok()??;
        validate_resource_finalization_context(&context).ok()?;
        Some(
            contract.work_item_id == id
                && contract.repository_id == repository_id
                && !context.is_provisional()
                && context.provider == "github"
                && proves_local_unfinalized_checkout(root, id, &context, &contract.base_revision),
        )
    };
    proof().unwrap_or(false)
}

fn ordinary_unbound_archive(root: &Path, id: &str, repository_id: &str, contract: &str) -> bool {
    decision_missing(root, id, "resource-context")
        && decision_missing(root, id, "finalize")
        && ordinary_record(root, contract).is_some_and(|record| {
            record["workItemId"].as_str() == Some(id)
                && record["repositoryId"].as_str() == Some(repository_id)
                && record["resourceContext"].is_null()
        })
}

fn missing_manifest_is_ordinary(
    root: &Path,
    id: &str,
    repository_id: &str,
    contract: &str,
    manifest: &str,
) -> bool {
    matches!(fs::symlink_metadata(root.join(manifest)), Err(error) if error.kind() == ErrorKind::NotFound)
        && crate::validate_work_item_id(id).is_ok()
        && ordinary_unbound_archive(root, id, repository_id, contract)
        && !crate::legacy_closeout_source::has_obligation(root, id)
        && [
            "retirement",
            "cross-checkout-closeout-origin",
            "cross-checkout-closeout-recovery",
        ]
        .into_iter()
        .all(|kind| decision_missing(root, id, kind))
        && crate::recovery_decision_candidate_paths(root, id, false)
            .is_ok_and(|(candidates, _)| candidates.is_empty())
}

pub(super) fn ordinary_archive_contract_created_at(
    root: &Path,
    id: &str,
) -> Option<chrono::NaiveDateTime> {
    crate::validate_work_item_id(id).ok()?;
    let project = ordinary_record(root, PROJECT)?;
    let contract = ordinary_record(root, &format!(".ai/work-items/archive/{id}.contract.json"))?;
    if contract["workItemId"].as_str() != Some(id)
        || project["repositoryId"].as_str()? != contract["repositoryId"].as_str()?
        || !contract["resourceContext"].is_null()
    {
        return None;
    }
    super::timestamp::parse(contract["createdAt"].as_str()?).ok()
}

fn local_archive_predates_cycle(root: &Path, id: &str, cycle_start: chrono::NaiveDateTime) -> bool {
    ordinary_archive_contract_created_at(root, id)
        .is_some_and(|created_at| created_at < cycle_start)
        && historical_archive_has_no_special_records(root, id, true)
}

fn optional_archive_manifest(root: &Path, id: &str) -> Option<Option<Value>> {
    let relative = format!(".ai/work-items/archive/{id}.archive.json");
    match fs::symlink_metadata(root.join(&relative)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Some(None),
        Ok(metadata) if metadata.is_file() => ordinary_record(root, &relative).map(Some),
        _ => None,
    }
}

pub(super) fn archive_events_error(root: &Path, id: &str) -> Option<String> {
    crate::validate_work_item_id(id).ok()?;
    let archive = format!(".ai/work-items/archive/{id}");
    let manifest = ordinary_record(root, &format!("{archive}.archive.json"))?;
    if !manifest["files"]["eventsDigest"].is_string() {
        return None;
    }
    let error = crate::verify_archive_manifest(root, id, &manifest).err()?;
    match &error {
        crate::ObserverError::State { path, .. } | crate::ObserverError::Read { path, .. }
            if path == &root.join(format!("{archive}.events.jsonl")) =>
        {
            Some(error.to_string())
        }
        _ => None,
    }
}

pub(super) fn archive_has_no_recorded_date(root: &Path, id: &str) -> bool {
    crate::validate_work_item_id(id).is_ok()
        && ordinary_record(root, &format!(".ai/work-items/archive/{id}.contract.json"))
            .is_some_and(|contract| contract["createdAt"].is_null())
        && optional_archive_manifest(root, id)
            .is_some_and(|manifest| manifest.is_none_or(|manifest| manifest["createdAt"].is_null()))
}

pub(super) fn unconfirmed_historical_archives(
    root: &Path,
    hosted: Option<&HostedArchiveHistory>,
    locations: &BTreeMap<String, BTreeSet<String>>,
    classifications: &BTreeMap<String, String>,
    release_cutoff_missing: bool,
) -> BTreeSet<String> {
    let project = if hosted.is_some() {
        ordinary_record(root, PROJECT)
    } else {
        local_attached_project(root)
    };
    let Some(repository_id) = project
        .as_ref()
        .and_then(|project| project["repositoryId"].as_str())
    else {
        return BTreeSet::new();
    };
    locations
        .iter()
        .filter_map(|(id, places)| {
            let classification = classifications.get(id)?.as_str();
            let requires_absent_dates = match classification {
                "historical" if release_cutoff_missing || hosted.is_none() => false,
                "legacy" => true,
                _ => return None,
            };
            if places.len() != 1
                || !places.contains("archive")
                || hosted.is_some_and(|history| {
                    history.selected_release_work_item() == Some(id.as_str())
                        || history
                            .pending_review()
                            .is_some_and(|review| review.work_item_id == *id)
                })
                || !decision_missing(root, id, "close")
                || !matches!(
                    fs::symlink_metadata(root.join(format!(".ai/evidence/{id}.verification.json"))),
                    Err(error) if error.kind() == ErrorKind::NotFound
                )
            {
                return None;
            }
            let contract =
                ordinary_record(root, &format!(".ai/work-items/archive/{id}.contract.json"))?;
            if contract["workItemId"] != id.as_str()
                || contract["repositoryId"] != repository_id
                || !contract["resourceContext"].is_null()
                || !contract["predecessorWorkItemId"].is_null()
                || !contract["recoveryDecisionPath"].is_null()
                || (requires_absent_dates && !contract["createdAt"].is_null())
            {
                return None;
            }
            let manifest = optional_archive_manifest(root, id)?;
            if (classification == "historical" && !release_cutoff_missing && manifest.is_some())
                || !historical_archive_has_no_special_records(root, id, manifest.is_some())
                || manifest.is_some_and(|manifest| {
                    manifest["state"] != "archived"
                        || manifest
                            .get("workItemId")
                            .is_some_and(|value| value != id.as_str())
                        || manifest
                            .get("repositoryId")
                            .is_some_and(|value| value != repository_id)
                        || !manifest["resourceContext"].is_null()
                        || !manifest["retirementReceiptPath"].is_null()
                        || (requires_absent_dates && !manifest["createdAt"].is_null())
                })
                || hosted.is_some_and(|history| {
                    if requires_absent_dates {
                        history.unchanged_undated_archive(root, id, repository_id)
                    } else {
                        history.unchanged_historical_archive(root, id)
                    }
                })
            {
                return None;
            }
            Some(id.clone())
        })
        .collect()
}

pub(super) fn unconfirmed_historical_archive_finding(id: &str) -> Value {
    IncompleteArchive::HistoricalEvidence.finding(id)
}

fn historical_archive_has_no_special_records(
    root: &Path,
    id: &str,
    manifest_present: bool,
) -> bool {
    crate::validate_work_item_id(id).is_ok()
        && !crate::legacy_closeout_source::has_obligation(root, id)
        && [
            "cross-checkout-closeout-origin",
            "cross-checkout-closeout-recovery",
            "finalize",
            "finalize-recovery",
            "resource-context",
            "retirement",
            "revalidation",
        ]
        .into_iter()
        .all(|kind| decision_missing(root, id, kind))
        && crate::historical_compatibility::recovery_decision_candidate_paths(
            root,
            id,
            manifest_present,
        )
        .is_ok_and(|(paths, _)| paths.is_empty())
}

fn decision_missing(root: &Path, id: &str, kind: &str) -> bool {
    matches!(
        fs::symlink_metadata(root.join(format!(".ai/decisions/{id}.{kind}.json"))),
        Err(error) if error.kind() == ErrorKind::NotFound
    )
}

pub(super) fn ordinary_record(root: &Path, relative: &str) -> Option<Value> {
    let path = root.join(relative);
    if !fs::symlink_metadata(&path).ok()?.is_file()
        || !path
            .canonicalize()
            .ok()?
            .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    governance_record_json(root, relative)
}

fn ordinary_close_shape(closure: &Value) -> bool {
    let decision = &closure["structuredDecision"];
    let nonempty = |value: &Value| {
        value.as_str().is_some_and(|text| {
            text.chars().any(|character| {
                !character.is_whitespace() && !matches!(character, '\u{1c}'..='\u{1f}')
            })
        })
    };
    matches!(
        closure["humanDecision"].as_str(),
        Some("approved" | "confirmed")
    ) && ["actor", "authoritySource", "reason", "decidedAt"]
        .into_iter()
        .all(|field| nonempty(&decision[field]))
        && decision["evidenceRefs"]
            .as_array()
            .is_some_and(|refs| !refs.is_empty())
        && (decision["resumeCondition"].is_null() || nonempty(&decision["resumeCondition"]))
}

#[derive(Clone, Copy)]
enum ArchiveParity<'a> {
    OrdinaryClosed {
        history: Option<&'a PrearchiveParityHistory<'a>>,
        recovered: bool,
    },
    Closed {
        recovered: bool,
        evidence_valid: bool,
    },
    FailedOpen {
        grace: bool,
    },
    Grace {
        history: Option<&'a PrearchiveParityHistory<'a>>,
    },
}

fn archive_parity(
    id: &str,
    rows: Option<&BTreeMap<&'static str, String>>,
    decision: Option<&str>,
    evidence: &str,
    projection: ArchiveParity<'_>,
) -> Option<Vec<Value>> {
    let statuses: &[&[&str]] = match projection {
        ArchiveParity::Closed {
            recovered: true, ..
        }
        | ArchiveParity::OrdinaryClosed {
            recovered: true, ..
        } => &[
            &["Implemented", "Recovered"],
            &["已实现", "已恢复"],
            &["Implemented", "実装済み", "Recovered", "復旧済み"],
        ],
        ArchiveParity::FailedOpen { grace: true } | ArchiveParity::Grace { .. } => &[
            &["Implemented", "In progress"],
            &["已实现", "进行中"],
            &["Implemented", "実装済み", "進行中", "In progress"],
        ],
        _ => &[&["Implemented"], &["已实现"], &["Implemented", "実装済み"]],
    };
    let mut findings = Vec::new();
    for (page, status) in PARITY_PAGES.into_iter().zip(statuses) {
        let Some(line) = rows.and_then(|rows| rows.get(page)) else {
            findings.push(finding(id, "missing_parity_entry", page));
            continue;
        };
        let conditional = if matches!(
            projection,
            ArchiveParity::Grace { .. } | ArchiveParity::OrdinaryClosed { .. }
        ) {
            governance_status_cell(line)
                .is_some_and(|status| prearchive_statuses(page).contains(&status))
        } else {
            prearchive_statuses(page)
                .iter()
                .any(|token| line.contains(&format!("| {token} |")))
        };
        if conditional
            && matches!(
                projection,
                ArchiveParity::Closed {
                    evidence_valid: true,
                    ..
                }
            )
        {
            return None;
        }
        if !line.contains(evidence) {
            findings.push(finding(id, "missing_parity_evidence", page));
        }
        if decision.is_some_and(|decision| !line.contains(decision)) {
            findings.push(finding(id, "missing_parity_decision", page));
        }
        let registration_history = match projection {
            ArchiveParity::Grace { history } => Some(history),
            ArchiveParity::OrdinaryClosed { history, .. } if conditional => Some(history),
            _ => None,
        };
        if conditional && !has_prearchive_record_links(id, line) {
            findings.push(finding(id, "invalid_prearchive_parity_registration", page));
        } else if let Some(history) = registration_history {
            let proof = history.map_or(RegistrationEvidence::Unverified, |history| {
                history.prove(id, page, line, conditional)
            });
            match proof {
                RegistrationEvidence::Confirmed => {}
                RegistrationEvidence::Late => {
                    findings.push(finding(id, "stale_prearchive_parity_registration", page))
                }
                RegistrationEvidence::Unverified => {
                    findings.push(finding(id, "prearchive_parity_timing_unverified", page))
                }
            }
        }
        let status_matches = if matches!(
            projection,
            ArchiveParity::Closed {
                recovered: true,
                ..
            } | ArchiveParity::OrdinaryClosed {
                recovered: true,
                ..
            } | ArchiveParity::Grace { .. }
        ) {
            status_cell_matches(line, status.iter().copied())
        } else {
            status.iter().any(|token| line.contains(*token))
        };
        if !status_matches
            && !(conditional && matches!(projection, ArchiveParity::OrdinaryClosed { .. }))
        {
            findings.push(finding(id, "stale_parity_status", page));
        }
    }
    Some(findings)
}

fn finding(id: &str, code: &str, path: &str) -> Value {
    json!({"workItemId": id, "code": code, "path": path, "severity": "error"})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn ordinary_record_accepts_root_alias_but_rejects_escaping_and_linked_records() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("real");
        let root = real.join("repo");
        let alias = temp.path().join("alias");
        let outside = temp.path().join("outside");
        fs::create_dir_all(root.join(".ai")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(root.join(PROJECT), br#"{"repositoryId":"synthetic"}"#).unwrap();
        fs::write(outside.join("record.json"), b"{}").unwrap();
        symlink(&real, &alias).unwrap();
        symlink(&outside, root.join("escape")).unwrap();
        symlink(root.join(PROJECT), root.join(".ai/link.json")).unwrap();

        let aliased_root = alias.join("repo");
        assert_eq!(
            ordinary_record(&aliased_root, PROJECT),
            Some(json!({"repositoryId": "synthetic"}))
        );
        assert!(ordinary_record(&aliased_root, "escape/record.json").is_none());
        assert!(ordinary_record(&aliased_root, ".ai/link.json").is_none());
    }

    #[test]
    fn missing_required_pending_registration_is_an_ordinary_failure() {
        let id = "WI-921-current-resource";
        let report = |registration_required: bool| OrdinaryReport {
            pending_archives: BTreeSet::from([id.to_owned()]),
            required_pending_registrations: if registration_required {
                BTreeSet::from([id.to_owned()])
            } else {
                BTreeSet::new()
            },
            incomplete_archives: BTreeMap::new(),
            closed_archives: BTreeSet::new(),
            recoveries: BTreeMap::new(),
            revalidations: BTreeMap::new(),
            retired_successors: BTreeSet::new(),
            integrated_retirements: BTreeSet::new(),
            unverified_successor_archives: BTreeSet::new(),
            open_archives: BTreeMap::new(),
            archive_findings: Vec::new(),
            historical_short_rows: BTreeSet::new(),
            proved_historical_archive: false,
        };
        let mut projection = json!({
            "pendingParity": {"state": "checked", "entries": []},
            "ledgerFindings": [],
            "workItemRecordFindings": [],
            "inventory": [{"workItemId": id, "classification": "current_release_cycle", "location": "archive"}],
            "locations": {(id): ["archive"]},
            "invalidProjectionWorkItems": [],
            "archiveDigestFindings": {(id): null},
            "problemCatalog": {"findings": [], "problems": []},
        });
        assert!(report(false).finish(&projection).is_none());
        let missing = report(true)
            .finish(&projection)
            .expect("native missing registration report");
        assert_eq!(
            missing["inventory"][0]["lifecycleState"],
            "pending_parity_registration_missing"
        );
        let finding = &missing["findings"][0];
        assert_eq!(finding["code"], "missing_pending_parity_registration");
        assert_eq!(finding["severity"], "error");
        assert!(
            finding["message"]
                .as_str()
                .is_some_and(|action| action.contains("Runtime"))
        );

        projection["pendingParity"] = json!({
            "state": "checked",
            "entries": [{"entry": {"workItemId": id}}],
            "ordinaryFinalizations": [id],
        });
        let registered = report(true)
            .finish(&projection)
            .expect("verified registration report");
        assert_eq!(
            registered["inventory"][0]["lifecycleState"],
            "pending_parity_registration"
        );
        assert_eq!(registered["findings"], json!([]));

        projection["pendingParity"] = json!({
            "state": "checked",
            "entries": [{
                "entry": {"workItemId": id},
                "binding": {"state": "bound"},
                "localLifecycle": {
                    "otherwise": "invalid",
                    "byLifecycleState": {"awaiting_merge_close": "invalid"},
                },
            }],
        });
        let drift = report(true)
            .finish(&projection)
            .expect("a rejected existing registration has a native report");
        assert_eq!(drift["inventory"][0]["lifecycleState"], "closure_missing");
        assert!(
            drift["inventory"][0]
                .get("pendingParityRegistryPath")
                .is_none()
        );
        assert_eq!(
            drift["findings"],
            json!([
                {"workItemId": id, "code": "invalid_pending_parity_registration", "path": REGISTRY, "severity": "error"},
                {"workItemId": id, "code": "missing_terminal_decision", "path": format!(".ai/decisions/{id}.close.json"), "severity": "error"},
            ]),
        );
    }
}
