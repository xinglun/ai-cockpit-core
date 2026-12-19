mod composition_registered_scope;
pub(crate) mod composition_scope_rule;
mod composition_supervision;
mod composition_target_observation;
mod coordination_confirmed_pause_rule;
mod coordination_resume_rule;
mod coordination_tracking_rule;
mod dependency_cycle;
mod registration_head_scope;
use crate::coordination_store::{
    COMPOSITION_RECONCILIATION_PAUSE_PREFIX, COMPOSITION_TRACKING_PREFIX, LockedCoordination,
};
#[cfg(test)]
use crate::registered_worktree_evidence::{
    DIRECTORY_CHANGE_TOKEN_OVERRIDE, DirectoryChangeToken,
    open_registered_worktree_file_with_opener,
};
use crate::registered_worktree_evidence::{directory_change_token, read_registered_worktree_file};
use crate::resource_claim_rule::resource_claims_conflict;
use crate::{CoordinationError, CoordinationStore};
#[cfg(test)]
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::Dir;
#[cfg(test)]
use cap_std::fs::OpenOptions as CapOpenOptions;
use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    ConsumedOutcome, CoordinationEvent, CoordinationIntent, CoordinationRecovery,
    CoordinationRequest, CoordinationRequestState, EnvironmentDriftRequest, ProviderOutcomeKey,
    ResourceClaimMode, ResourceReservation, RuntimeCapabilityBinding, RuntimeContext,
    WorktreeRegistration,
};
use cockpit_verification::{
    CompositionAttempt, CompositionCleanupDisposition, CompositionError,
    CompositionExecutionOutcome, CompositionInput, CompositionPrecondition,
    CompositionRegisteredScope, CompositionSupervisorBackend, CompositionSupervisorControl,
    CompositionSupervisorLaunch, CompositionSupervisorReady, CompositionSupervisorReceipt,
    CompositionSupervisorReply, ProcessAdmissionCheck, ProcessStartGate, composition_linux_boot_id,
    current_composition_process_identity, execution_records_digest, new_composition_run_nonce,
    new_supervised_composition_attempt_id,
};
pub use composition_supervision::*;
use composition_target_observation::{
    COMPOSITION_GIT_BUDGET, local_target, target_allows_start, with_composition_git_budget,
};
use dependency_cycle::{dependency_cycle_reaches_consumer, find_cycles};
use registration_head_scope::{registration_head_drift_blockers, registration_scope_allows_action};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
#[cfg(not(unix))]
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
use thiserror::Error;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationProjection {
    pub registrations: Vec<WorktreeRegistration>,
    pub events: Vec<CoordinationEvent>,
    pub recoveries: Vec<CoordinationRecovery>,
    pub requests: Vec<CoordinationRequest>,
    pub affected_work_items: Vec<String>,
    pub blockers: BTreeMap<String, Vec<String>>,
    pub cycles: Vec<Vec<String>>,
    pub unknowns: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub stale_head_registrations: BTreeMap<String, WorktreeRegistration>,
    #[serde(skip)]
    live_reservations: Vec<ResourceReservation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unresolved_resource_reservations: Vec<UnresolvedResourceReservation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedResourceDisposition {
    Quarantined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedResourceIdentity {
    OpaqueLegacy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedResourceStopEvidenceAvailability {
    UnavailableForLegacyReservation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedResourceHumanChoice {
    KeepIsolated,
    RetireLogicalIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedResourceDecisionChoice {
    pub action: UnresolvedResourceHumanChoice,
    pub consequence: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedResourceDecisionSubject {
    pub repository_id: Digest,
    pub work_item_id: String,
    pub reservation_id: String,
    pub held_reservation_digest: Digest,
    pub held_generation: u64,
    pub current_generation: Option<u64>,
    pub resource_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedResourceHumanDecision {
    pub subject: UnresolvedResourceDecisionSubject,
    pub confirmation_unavailable: bool,
    pub choices: [UnresolvedResourceDecisionChoice; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedResourceReservation {
    pub disposition: UnresolvedResourceDisposition,
    pub resource_identity: UnresolvedResourceIdentity,
    pub stop_evidence_availability: UnresolvedResourceStopEvidenceAvailability,
    pub requires_human_decision: UnresolvedResourceHumanDecision,
    pub work_item_id: String,
    pub reservation_id: String,
    pub held_generation: u64,
    pub current_generation: Option<u64>,
    pub resource_ids: Vec<String>,
    pub code: &'static str,
    pub liveness: &'static str,
    pub next_options: [&'static str; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationAdmission {
    pub work_item_id: String,
    pub generation: u64,
    pub allowed: bool,
    pub affected: bool,
    pub blockers: Vec<String>,
    pub unknowns: Vec<String>,
    pub refreshed_events: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CollaborationActionKind {
    Composition,
    Verification,
    ResourceReservation,
    ResourceRelease,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationAction {
    pub kind: CollaborationActionKind,
    pub consumer_work_item_id: String,
    #[serde(default)]
    pub outcomes: Vec<ProviderOutcomeKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationOutcomeProjection {
    pub schema_version: u32,
    pub work_item_id: String,
    pub state: String,
    pub providers: Vec<String>,
    pub consumers: Vec<String>,
    pub waiting_edges: Vec<String>,
    pub invalidated_event_ids: Vec<String>,
    pub unhandled_requests: Vec<CoordinationRequest>,
    pub integration_owner: Option<String>,
    pub composition_order: Vec<String>,
    pub implementation_state: String,
    pub composition_state: String,
    pub execution_outcome: CompositionExecutionOutcome,
    pub execution_evidence_complete: bool,
    pub composition_applicability: String,
    pub target_merge_state: String,
    pub cleanup_state: String,
    pub cleanup_disposition: CompositionCleanupDisposition,
    pub revalidation: String,
    pub reusable_checks: Vec<String>,
    pub blockers: Vec<String>,
    pub unknowns: Vec<String>,
    pub human_decision_required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custody_handoff: Option<crate::composition_egress::CompositionCustodyHandoff>,
    pub next_action: String,
}

#[derive(Debug, Error)]
pub enum CollaborationExecutionError {
    #[error(transparent)]
    Coordination(#[from] CoordinationError),
    #[error("collaboration action is blocked for {work_item_id}: {blockers:?}")]
    Blocked {
        work_item_id: String,
        blockers: Vec<String>,
        unknowns: Vec<String>,
    },
    #[error(transparent)]
    Composition(#[from] CompositionError),
    #[error("composition parent observation publication failed: {message}")]
    ParentObservationPublication {
        message: String,
        observations: Vec<cockpit_verification::CompositionParentObservation>,
    },
}

impl UnresolvedResourceReservation {
    fn from_legacy_occupation(
        reservation: &ResourceReservation,
        current_generation: Option<u64>,
    ) -> Result<Self, CoordinationError> {
        let held_reservation_digest =
            cockpit_protocol::digest_json(reservation).map_err(|source| {
                CoordinationError::RecoveryRequired(format!(
                    "could not encode legacy occupation subject for human review: {source}"
                ))
            })?;
        let resource_ids: Vec<_> = reservation
            .resources
            .iter()
            .map(|claim| claim.resource_id.clone())
            .collect();
        Ok(Self {
            disposition: UnresolvedResourceDisposition::Quarantined,
            resource_identity: UnresolvedResourceIdentity::OpaqueLegacy,
            stop_evidence_availability:
                UnresolvedResourceStopEvidenceAvailability::UnavailableForLegacyReservation,
            requires_human_decision: UnresolvedResourceHumanDecision {
                subject: UnresolvedResourceDecisionSubject {
                    repository_id: reservation.repository_id.clone(),
                    work_item_id: reservation.work_item_id.clone(),
                    reservation_id: reservation.reservation_id.clone(),
                    held_reservation_digest,
                    held_generation: reservation.generation,
                    current_generation,
                    resource_ids: resource_ids.clone(),
                },
                confirmation_unavailable: true,
                choices: [
                    UnresolvedResourceDecisionChoice {
                        action: UnresolvedResourceHumanChoice::KeepIsolated,
                        consequence: "Keep the held resources unavailable for reuse and preserve their occupation and evidence.",
                    },
                    UnresolvedResourceDecisionChoice {
                        action: UnresolvedResourceHumanChoice::RetireLogicalIdentity,
                        consequence: "Only with verified human confirmation, exclude one exact selected opaque logical identity from future assignment; do not release its physical occupation, delete evidence, or affect other resources.",
                    },
                ],
            },
            work_item_id: reservation.work_item_id.clone(),
            reservation_id: reservation.reservation_id.clone(),
            held_generation: reservation.generation,
            current_generation,
            resource_ids,
            code: crate::coordination_store::RESOURCE_STOP_EVIDENCE_REQUIRED,
            liveness: "unknown",
            next_options: [
                "Do not reuse the held resources. Continue only in an independently authorized scope whose disjointness can be verified.",
                "Stop only the affected scope when no verified disjoint scope is available.",
                "Keep this reservation and its evidence. This legacy route cannot verify cessation or automatically replace, retire, or release the occupation. Evidence from another resource or platform does not establish this occupation has stopped.",
            ],
        })
    }
}

pub fn collaboration_projection(
    store: &CoordinationStore,
) -> Result<CollaborationProjection, CoordinationError> {
    let inspection = store.inspect_collaboration()?;
    let unresolved_resource_reservations = inspection
        .unresolved_resource_reservations()
        .map(|(reservation, current_generation)| {
            UnresolvedResourceReservation::from_legacy_occupation(reservation, current_generation)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let registrations = inspection.registrations;
    let events = inspection.events;
    let recoveries = inspection.recoveries;
    let requests = inspection.requests;
    let mut projection = CollaborationProjection {
        registrations,
        events,
        recoveries,
        requests,
        unknowns: inspection.unknowns,
        stale_head_registrations: inspection.stale_head_registrations,
        live_reservations: inspection.reservations,
        unresolved_resource_reservations,
        ..CollaborationProjection::default()
    };

    let invalidated_outcomes = transitive_invalidated_outcomes(&projection);
    let mut affected = BTreeSet::new();
    for registration in &projection.registrations {
        let mut blockers = dependency_blockers_for_registration(
            &projection,
            registration,
            None,
            &invalidated_outcomes,
        );
        if blockers
            .iter()
            .any(|blocker| blocker.starts_with("dependency_impact:"))
        {
            affected.insert(registration.work_item_id.clone());
        }
        if !blockers.is_empty() {
            blockers.sort();
            blockers.dedup();
            projection
                .blockers
                .insert(registration.work_item_id.clone(), blockers);
        }
    }
    projection.affected_work_items = affected.into_iter().collect();
    project_dependency_cycles(&mut projection);
    for blockers in projection.blockers.values_mut() {
        blockers.sort();
        blockers.dedup();
    }
    Ok(projection)
}

fn dependency_blockers_for_registration(
    projection: &CollaborationProjection,
    registration: &WorktreeRegistration,
    selected_outcomes: Option<&BTreeSet<ProviderOutcomeKey>>,
    invalidated_outcomes: &BTreeMap<ProviderOutcomeKey, Vec<CoordinationEvent>>,
) -> Vec<String> {
    let mut blockers = Vec::new();
    for dependency in &registration.declaration.consumed_outcomes {
        let key = provider_outcome_key(dependency);
        if selected_outcomes.is_some_and(|selected| !selected.contains(&key)) {
            continue;
        }
        let Some(provider) = projection
            .registrations
            .iter()
            .find(|provider| provider.work_item_id == dependency.provider_work_item_id)
        else {
            blockers.push(format!(
                "dependency_missing:{}:{}",
                dependency.provider_work_item_id, dependency.outcome_id
            ));
            continue;
        };
        let Some(outcome) = provider
            .declaration
            .provided_outcomes
            .iter()
            .find(|outcome| outcome.outcome_id == dependency.outcome_id)
        else {
            blockers.push(format!(
                "outcome_missing:{}:{}",
                dependency.provider_work_item_id, dependency.outcome_id
            ));
            continue;
        };
        if outcome.published_head != provider.head {
            blockers.push(format!(
                "outcome_head_mismatch:{}:{}",
                dependency.provider_work_item_id, dependency.outcome_id
            ));
        }
        if !outcome.stage.satisfies(dependency.minimum_stage) {
            blockers.push(format!(
                "dependency_stage:{}:{}:{:?}",
                dependency.provider_work_item_id, dependency.outcome_id, outcome.stage
            ));
        }
        if outcome.stage == cockpit_protocol::OutcomeStage::MergedTarget {
            match commit_is_ancestor(
                Path::new(&provider.worktree_path),
                &provider
                    .declaration
                    .integration_responsibility
                    .target_branch,
                &outcome.published_head,
            ) {
                Some(true) => {}
                Some(false) => blockers.push(format!(
                    "outcome_merge_fact_missing:{}:{}",
                    dependency.provider_work_item_id, dependency.outcome_id
                )),
                None => blockers.push(format!(
                    "outcome_merge_fact_unknown:{}:{}",
                    dependency.provider_work_item_id, dependency.outcome_id
                )),
            }
        }
        if invalidated_outcomes.get(&key).is_some_and(|events| {
            events
                .iter()
                .any(|event| !recovery_consumed(projection, event, registration))
        }) {
            blockers.push(format!(
                "dependency_impact:{}:{}",
                dependency.provider_work_item_id, dependency.outcome_id
            ));
        }
        if dependency.verification_required {
            match verification_evidence_is_complete(projection, provider, outcome) {
                Ok(true) => {}
                Err(crate::ObserverError::State { message, .. })
                    if matches!(
                        message.as_str(),
                        "verification_publication_incomplete" | "verification_publication_busy"
                    ) =>
                {
                    blockers.push(format!(
                        "dependency_evidence_unavailable:{}:{}:{message}",
                        dependency.provider_work_item_id, dependency.outcome_id
                    ))
                }
                Ok(false) | Err(_) => blockers.push(format!(
                    "dependency_evidence_missing:{}:{}",
                    dependency.provider_work_item_id, dependency.outcome_id
                )),
            }
        }
    }
    blockers
}

pub(crate) fn provider_outcome_key(dependency: &ConsumedOutcome) -> ProviderOutcomeKey {
    ProviderOutcomeKey {
        provider_work_item_id: dependency.provider_work_item_id.clone(),
        outcome_id: dependency.outcome_id.clone(),
    }
}

fn verification_evidence_is_complete(
    projection: &CollaborationProjection,
    provider: &WorktreeRegistration,
    outcome: &cockpit_protocol::ProvidedOutcome,
) -> Result<bool, crate::ObserverError> {
    crate::lifecycle_lock_guard::read_provider(
        Path::new(&provider.worktree_path),
        &provider.work_item_id,
        |_| {
            Ok(verification_evidence_is_complete_with_reader(
                projection,
                provider,
                outcome,
                read_registered_worktree_file,
            ))
        },
    )
}

fn verification_evidence_is_complete_with_reader<F>(
    projection: &CollaborationProjection,
    provider: &WorktreeRegistration,
    outcome: &cockpit_protocol::ProvidedOutcome,
    mut read_file: F,
) -> bool
where
    F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
{
    projection.events.iter().any(|publication| {
        verification_evidence_matches_publication(publication, provider, outcome, &mut read_file)
    })
}

fn verification_evidence_matches_publication<F>(
    publication: &CoordinationEvent,
    provider: &WorktreeRegistration,
    outcome: &cockpit_protocol::ProvidedOutcome,
    read_file: &mut F,
) -> bool
where
    F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
{
    let root = Path::new(&provider.worktree_path);
    let mut observed_evidence = BTreeMap::new();
    for reference in &outcome.evidence_refs {
        let Ok(bytes) = read_file(root, reference) else {
            return false;
        };
        observed_evidence.insert(reference.clone(), bytes);
    }
    verification_evidence_matches_publication_with_bytes(
        publication,
        provider,
        outcome,
        &observed_evidence,
        read_file,
    )
}

fn verification_evidence_matches_publication_with_bytes<F>(
    publication: &CoordinationEvent,
    provider: &WorktreeRegistration,
    outcome: &cockpit_protocol::ProvidedOutcome,
    observed_evidence: &BTreeMap<String, Vec<u8>>,
    read_file: &mut F,
) -> bool
where
    F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
{
    let root = Path::new(&provider.worktree_path);
    let expected_reference = format!(".ai/evidence/{}.verification.json", provider.work_item_id);
    let declared_references = outcome.evidence_refs.iter().collect::<BTreeSet<_>>();
    if publication.kind != cockpit_protocol::CoordinationEventKind::OutcomePublished
        || publication.repository_id != provider.repository_id
        || publication.work_item_id != provider.work_item_id
        || publication.generation != provider.generation
        || !publication
            .outcome_ids
            .iter()
            .any(|outcome_id| outcome_id == &outcome.outcome_id)
        || outcome.published_head != provider.head
        || !declared_references.contains(&&expected_reference)
        || declared_references.len() != outcome.evidence_refs.len()
        || publication.evidence_refs != outcome.evidence_refs
        || publication.evidence_digests.len() != declared_references.len()
        || observed_evidence.len() != declared_references.len()
        || publication
            .evidence_digests
            .keys()
            .any(|reference| !declared_references.contains(reference))
    {
        return false;
    }
    for reference in &outcome.evidence_refs {
        let Some(bytes) = observed_evidence.get(reference) else {
            return false;
        };
        if publication.evidence_digests.get(reference)
            != Some(&cockpit_core::Digest::sha256_bytes(bytes))
        {
            return false;
        }
    }
    let Some(bytes) = observed_evidence.get(&expected_reference) else {
        return false;
    };
    let Ok(envelope) = serde_json::from_slice::<crate::VerificationEvidenceV2>(bytes) else {
        return false;
    };
    if envelope.work_item_id != provider.work_item_id
        || envelope.repository_id != provider.repository_id.to_string()
        || envelope.contract_digest.as_ref() != Some(&provider.contract_digest)
        || envelope.runtime_version != provider.runtime.runtime_version
        || envelope.runtime_digest != provider.runtime.runtime_digest
        || !envelope.passed
        || !matches!(
            envelope.capture_mode,
            crate::VerificationCaptureMode::FullCapture
                | crate::VerificationCaptureMode::RedactedCapture
        )
        || envelope.receipt.is_none()
        || outcome.published_head != provider.head
    {
        return false;
    }
    let Ok(contract) = read_registered_contract_with_reader(provider, read_file) else {
        return false;
    };
    let Ok(git) = GitRepository::discover(root) else {
        return false;
    };
    let Ok(snapshot) = git.snapshot() else {
        return false;
    };
    if snapshot.head.as_deref() != Some(provider.head.as_str()) {
        return false;
    }
    let runtime = RuntimeContext {
        runtime_version: provider.runtime.runtime_version.clone(),
        protocol_version: 1,
        runtime_digest: provider.runtime.runtime_digest.clone(),
    };
    crate::verification_evidence_state_from_bytes(
        root,
        &contract,
        &snapshot,
        false,
        Some(&runtime),
        bytes,
    )
    .is_ok_and(|state| state == cockpit_core::EvidenceState::Complete)
}

fn transitive_invalidated_outcomes(
    projection: &CollaborationProjection,
) -> BTreeMap<ProviderOutcomeKey, Vec<CoordinationEvent>> {
    let mut pending = VecDeque::new();
    for event in projection
        .events
        .iter()
        .filter(|event| event_invalidates(event))
    {
        let Some(provider) = projection
            .registrations
            .iter()
            .find(|registration| registration.work_item_id == event.work_item_id)
        else {
            continue;
        };
        if event.outcome_ids.is_empty() {
            for consumer in &projection.registrations {
                for dependency in &consumer.declaration.consumed_outcomes {
                    let key = provider_outcome_key(dependency);
                    if key.provider_work_item_id == provider.work_item_id {
                        pending.push_back((event.clone(), key));
                    }
                }
            }
        } else {
            for outcome_id in &event.outcome_ids {
                pending.push_back((
                    event.clone(),
                    ProviderOutcomeKey {
                        provider_work_item_id: provider.work_item_id.clone(),
                        outcome_id: outcome_id.clone(),
                    },
                ));
            }
        }
    }

    let mut invalidated = BTreeMap::<ProviderOutcomeKey, Vec<CoordinationEvent>>::new();
    let mut visited = BTreeSet::new();
    while let Some((root_event, key)) = pending.pop_front() {
        if !visited.insert((root_event.event_id.clone(), key.clone())) {
            continue;
        }
        let events = invalidated.entry(key.clone()).or_default();
        if !events
            .iter()
            .any(|existing| existing.event_id == root_event.event_id)
        {
            events.push(root_event.clone());
        }
        for consumer in &projection.registrations {
            let consumes_invalidated_outcome = consumer
                .declaration
                .consumed_outcomes
                .iter()
                .any(|dependency| provider_outcome_key(dependency) == key);
            if !consumes_invalidated_outcome || recovery_consumed(projection, &root_event, consumer)
            {
                continue;
            }
            for output in &consumer.declaration.provided_outcomes {
                pending.push_back((
                    root_event.clone(),
                    ProviderOutcomeKey {
                        provider_work_item_id: consumer.work_item_id.clone(),
                        outcome_id: output.outcome_id.clone(),
                    },
                ));
            }
        }
    }
    invalidated
}

fn is_outcome_dependency_blocker(blocker: &str) -> bool {
    [
        "dependency_missing:",
        "outcome_missing:",
        "outcome_head_mismatch:",
        "dependency_stage:",
        "outcome_merge_fact_missing:",
        "outcome_merge_fact_unknown:",
        "dependency_impact:",
        "dependency_evidence_missing:",
        "dependency_evidence_unavailable:",
    ]
    .iter()
    .any(|prefix| blocker.starts_with(prefix))
}

pub fn collaboration_outcome_projection(
    root: &std::path::Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> CollaborationOutcomeProjection {
    with_composition_git_budget(|| {
        collaboration_outcome_projection_under_budget(root, work_item_id, runtime)
    })
}

fn collaboration_outcome_projection_under_budget(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> CollaborationOutcomeProjection {
    let fallback = |state: &str, reason: String| CollaborationOutcomeProjection {
        schema_version: 2,
        work_item_id: work_item_id.into(),
        state: state.into(),
        providers: Vec::new(),
        consumers: Vec::new(),
        waiting_edges: Vec::new(),
        invalidated_event_ids: Vec::new(),
        unhandled_requests: Vec::new(),
        integration_owner: None,
        composition_order: Vec::new(),
        implementation_state: "separate_lifecycle_outcome".into(),
        composition_state: "not_observed".into(),
        execution_outcome: CompositionExecutionOutcome::Unknown,
        execution_evidence_complete: false,
        composition_applicability: "not_observed".into(),
        target_merge_state: "not_observed".into(),
        cleanup_state: "not_observed".into(),
        cleanup_disposition: CompositionCleanupDisposition::Unknown,
        revalidation: "unknown".into(),
        reusable_checks: Vec::new(),
        blockers: Vec::new(),
        unknowns: vec![reason],
        human_decision_required: false,
        custody_handoff: None,
        next_action: "resolve collaboration capability or recovery unknowns".into(),
    };
    let binding = RuntimeCapabilityBinding {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
    };
    let git = match GitRepository::discover(root) {
        Ok(git) => git,
        Err(error) => return fallback("unknown", format!("repository_topology:{error}")),
    };
    let store = match CoordinationStore::open_read_only(&git, binding) {
        Ok(store) => store,
        Err(error @ CoordinationError::Runtime(_)) => {
            return fallback("unsupported", format!("collaboration_store:{error}"));
        }
        Err(error) => return fallback("unknown", format!("collaboration_store:{error}")),
    };
    let projection = match collaboration_projection(&store) {
        Ok(projection) => projection,
        Err(error) => return fallback("unknown", format!("collaboration_projection:{error}")),
    };
    let current = projection
        .registrations
        .iter()
        .find(|registration| registration.work_item_id == work_item_id);
    let providers = current
        .map(|registration| {
            registration
                .declaration
                .consumed_outcomes
                .iter()
                .map(|dependency| dependency.provider_work_item_id.clone())
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default()
        .into_iter()
        .collect::<Vec<_>>();
    let consumers = projection
        .registrations
        .iter()
        .filter(|registration| {
            registration
                .declaration
                .consumed_outcomes
                .iter()
                .any(|dependency| dependency.provider_work_item_id == work_item_id)
        })
        .map(|registration| registration.work_item_id.clone())
        .collect::<Vec<_>>();
    let waiting_edges = current
        .map(|registration| {
            registration
                .declaration
                .consumed_outcomes
                .iter()
                .map(|dependency| format!("{}->{}", work_item_id, dependency.provider_work_item_id))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let invalidated_outcomes = transitive_invalidated_outcomes(&projection);
    let mut invalidated_ids = BTreeSet::new();
    if let Some(consumer) = current {
        for dependency in &consumer.declaration.consumed_outcomes {
            if let Some(events) = invalidated_outcomes.get(&provider_outcome_key(dependency)) {
                for event in events {
                    if !recovery_consumed(&projection, event, consumer) {
                        invalidated_ids.insert(event.event_id.clone());
                    }
                }
            }
        }
    }
    let invalidated_event_ids = invalidated_ids.into_iter().collect::<Vec<_>>();
    let unhandled_requests = projection
        .requests
        .iter()
        .filter(|request| {
            request.target_work_item_id == work_item_id
                && current.is_some_and(|registration| {
                    registration.generation == request.target_generation
                })
                && !request.request_id.starts_with(COMPOSITION_TRACKING_PREFIX)
                && matches!(
                    request.state,
                    CoordinationRequestState::Requested | CoordinationRequestState::Acknowledged
                )
        })
        .cloned()
        .collect::<Vec<_>>();
    let admission = current.map(|registration| {
        let action = CollaborationAction {
            kind: CollaborationActionKind::Composition,
            consumer_work_item_id: work_item_id.into(),
            outcomes: registration
                .declaration
                .consumed_outcomes
                .iter()
                .map(provider_outcome_key)
                .collect(),
        };
        evaluate_collaboration_action_from_projection(
            &projection,
            work_item_id,
            registration.generation,
            action,
            Vec::new(),
        )
    });
    let mut admission_unknowns = Vec::new();
    let blockers = match admission {
        Some(admission) => {
            admission_unknowns = admission.unknowns;
            admission.blockers
        }
        None => registration_head_drift_blockers(
            &projection.registrations,
            &projection.stale_head_registrations,
            &projection.live_reservations,
            work_item_id,
        ),
    };
    let mut unknowns = projection.unknowns.clone();
    unknowns.extend(admission_unknowns);
    let mut recovery_next_action = None;
    let mut custody_handoff = None;
    let composition_attempt = if projection.registrations.is_empty()
        && projection.events.is_empty()
        && projection.recoveries.is_empty()
        && projection.requests.is_empty()
        && unknowns.is_empty()
        && coordination_namespace_is_absent(&store)
    {
        Ok(None)
    } else {
        latest_composition_attempt(store.root(), work_item_id)
    };
    let (composition, composition_applicability) = match composition_attempt {
        Ok(Some(view)) => {
            match crate::composition_scope_store::observe_custody_handoff(
                &store,
                work_item_id,
                &view.attempt_id,
                |occupied| scope_observed_stop_verified(&view, occupied),
            ) {
                Ok(observed) => custody_handoff = observed,
                Err(error) => unknowns.push(format!("composition_custody_observation:{error}")),
            }
            let tracker_id = composition_tracking_id(&view.attempt_id);
            let tracked = current.is_some_and(|registration| {
                projection.requests.iter().any(|request| {
                    request.request_id == tracker_id
                        && request.target_work_item_id == work_item_id
                        && request.target_generation == registration.generation
                        && request.state == CoordinationRequestState::Requested
                })
            });
            if view
                .child_attempt
                .as_ref()
                .is_none_or(composition_needs_tracking)
            {
                let pause_id = composition_reconciliation_pause_id(&view.attempt_id);
                let paused = current.is_some_and(|registration| {
                    projection.requests.iter().any(|request| {
                        request.request_id == pause_id
                            && request.target_work_item_id == work_item_id
                            && request.target_generation == registration.generation
                            && request.state == CoordinationRequestState::SafelyPaused
                    })
                });
                use cockpit_verification::composition::{
                    CompositionRecoveryState, composition_recovery_state,
                };
                let retained_failure = view
                    .child_attempt
                    .as_ref()
                    .is_some_and(composition_has_retained_failed_cleanup);
                let tracked_status = if tracked && !paused {
                    match composition_recovery_state(&view) {
                        CompositionRecoveryState::Running => Some("The process is still running."),
                        CompositionRecoveryState::Unconfirmed if retained_failure => {
                            Some("Worktree cleanup is unconfirmed.")
                        }
                        CompositionRecoveryState::Unconfirmed => {
                            Some("Its termination is unconfirmed.")
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                recovery_next_action = Some(if paused {
                    let result = if retained_failure {
                        "has a recorded execution result, but cleanup is unconfirmed."
                    } else {
                        "remains unknown."
                    };
                    (
                        format!(
                            "Composition attempt {} {result} Coordination is safely paused under request {pause_id}. Recheck through work-item outcome --json or MCP work_item_outcome. Independent Work Items can continue.",
                            view.attempt_id,
                        ),
                        true,
                    )
                } else if let Some(status) = tracked_status {
                    let pending = if retained_failure {
                        "The execution result is recorded."
                    } else if view
                        .child_attempt
                        .as_ref()
                        .is_some_and(composition_has_pending_cleanup)
                    {
                        "The execution result is recorded and cleanup is not confirmed."
                    } else {
                        "The result remains unknown."
                    };
                    (
                        format!(
                            "Cockpit is tracking composition attempt {} under request {tracker_id}. {status} {pending} Protection stays in place. You can leave this interaction. Cockpit will recheck automatically on the next normal Outcome read. Independent Work Items can continue.",
                            view.attempt_id,
                        ),
                        false,
                    )
                } else {
                    let retry_scope_current = view.parent_context_valid
                        && view.child_attempt.as_ref().is_some_and(|attempt| {
                            attempt_registered_scope_current(attempt, &projection) == Some(true)
                        });
                    composition_recovery_guidance(&view, None, current, retry_scope_current)
                });
            } else if tracked {
                recovery_next_action = Some((
                    format!(
                        "Tracking request {tracker_id}: composition attempt {} has a recorded result. Review this Outcome for execution evidence and applicability.",
                        view.attempt_id,
                    ),
                    false,
                ));
            }
            match &view.child_attempt {
                Some(attempt) => {
                    let (merge_state, applicability) = if view.parent_context_valid {
                        with_composition_git_budget(|| {
                            let target = local_target(&git, &attempt.binding.target_branch).ok();
                            (
                                target_merge_state(&git, attempt, target.as_deref()),
                                composition_applicability(attempt, &projection, target.as_deref()),
                            )
                        })
                    } else {
                        ("unknown".into(), "unknown".into())
                    };
                    if view.parent_context_valid && merge_state == "unknown" {
                        unknowns.push(format!(
                            "composition_target_observation:{}",
                            view.attempt_id
                        ));
                    }
                    let mut facts = composition_facts(attempt, merge_state);
                    if !view.parent_context_valid {
                        facts.composition_state = "unknown".into();
                        facts.reusable_checks.clear();
                        unknowns.push(format!(
                            "composition_parent_observation:{}",
                            view.attempt_id
                        ));
                    }
                    (facts, applicability)
                }
                None => {
                    unknowns.push(format!(
                        "composition_parent_observation_without_child:{}",
                        view.attempt_id
                    ));
                    (CompositionProjectionFacts::unknown(), "unknown".into())
                }
            }
        }
        Ok(None) => (
            CompositionProjectionFacts::not_observed(),
            "not_observed".into(),
        ),
        Err(CompositionCatalogReadError::Changed(reason)) => {
            unknowns.push(format!("composition_projection:{reason}"));
            recovery_next_action = Some((COMPOSITION_CATALOG_RECHECK.into(), false));
            (CompositionProjectionFacts::unknown(), "unknown".into())
        }
        Err(error) => {
            unknowns.push(format!("composition_projection:{error}"));
            (CompositionProjectionFacts::unknown(), "unknown".into())
        }
    };
    let state = if !unknowns.is_empty() {
        "unknown"
    } else if !blockers.is_empty() {
        "blocked"
    } else {
        "allowed"
    };
    if recovery_next_action.is_none()
        && unknowns.is_empty()
        && blockers.iter().any(|reason| is_cycle_blocker(reason))
    {
        recovery_next_action = Some((
            "The owners of the affected dependency cycle must agree which declared dependency should change. Apply only an authorized correction, register the corrected generation, and revalidate its current Outcomes before resuming this dependent action. Do not retry the unchanged graph or reuse the prior Outcome.".into(),
            true,
        ));
    }
    let next_action = if !unknowns.is_empty() {
        "resolve collaboration recovery unknowns before dependent action"
    } else if blockers
        .iter()
        .any(|blocker| blocker.starts_with(registration_head_scope::HEAD_DRIFT_BLOCKER))
    {
        "refresh the named Work Item registration to its current HEAD and generation before retrying this action"
    } else if !blockers.is_empty() {
        "refresh affected dependency and composition evidence"
    } else if composition_applicability == "stale" {
        "preserve the previous composition evidence and run composition for the current target and participant generations"
    } else if !unhandled_requests.is_empty() {
        "acknowledge or safely pause at the next boundary"
    } else {
        "refresh dependency state before the next dependent action"
    };
    CollaborationOutcomeProjection {
        schema_version: 2,
        work_item_id: work_item_id.into(),
        state: state.into(),
        providers,
        consumers,
        waiting_edges,
        invalidated_event_ids: invalidated_event_ids.clone(),
        unhandled_requests: unhandled_requests.clone(),
        integration_owner: current.map(|registration| {
            registration
                .declaration
                .integration_responsibility
                .responsible_work_item_id
                .clone()
        }),
        composition_order: current
            .map(|registration| {
                registration
                    .declaration
                    .integration_responsibility
                    .composition_order
                    .clone()
            })
            .unwrap_or_default(),
        implementation_state: "separate_lifecycle_outcome".into(),
        composition_state: composition.composition_state,
        execution_outcome: composition.execution_outcome,
        execution_evidence_complete: composition.execution_evidence_complete,
        composition_applicability,
        target_merge_state: composition.target_merge_state,
        cleanup_state: composition.cleanup_state,
        cleanup_disposition: composition.cleanup_disposition,
        revalidation: if invalidated_event_ids.is_empty() {
            "not_required"
        } else {
            "required"
        }
        .into(),
        reusable_checks: composition.reusable_checks,
        blockers,
        unknowns,
        human_decision_required: recovery_next_action
            .as_ref()
            .is_some_and(|(_, manual)| *manual),
        custody_handoff,
        next_action: recovery_next_action.map_or_else(|| next_action.into(), |(action, _)| action),
    }
}

fn coordination_namespace_is_absent(store: &CoordinationStore) -> bool {
    let common = store.git_common_dir();
    let Ok(anchor) = crate::legacy_closeout_source::PinnedRoot::open(common) else {
        return false;
    };
    let Ok(mut directory) = anchor.directory() else {
        return false;
    };
    let mut path = common.to_path_buf();
    for name in [".ai-cockpit", "coordination", "v1"] {
        path.push(name);
        match directory.symlink_metadata(name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(parent_path) = path.parent() else {
                    return false;
                };
                let Ok(parent_anchor) =
                    crate::legacy_closeout_source::PinnedRoot::open(parent_path)
                else {
                    return false;
                };
                let Ok(current_parent) = parent_anchor.directory() else {
                    return false;
                };
                let observed_identity =
                    crate::legacy_closeout_source::directory_identity(parent_path, &directory);
                let current_identity =
                    crate::legacy_closeout_source::directory_identity(parent_path, &current_parent);
                return observed_identity
                    .ok()
                    .is_some_and(|identity| current_identity.ok() == Some(identity))
                    && matches!(
                        current_parent.symlink_metadata(name),
                        Err(error) if error.kind() == io::ErrorKind::NotFound
                    )
                    && parent_anchor.require_current().is_ok()
                    && anchor.require_current().is_ok();
            }
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                let Ok(child) = crate::evidence_store::open_cap_directory_nofollow_strict(
                    &directory, name, &path,
                ) else {
                    return false;
                };
                directory = child;
            }
            _ => return false,
        }
    }
    false
}

fn composition_has_retained_failed_cleanup(attempt: &CompositionAttempt) -> bool {
    attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
        && attempt.execution_outcome == CompositionExecutionOutcome::Failed
        && attempt.execution_evidence_complete
}

fn composition_has_pending_cleanup(attempt: &CompositionAttempt) -> bool {
    (attempt.cleanup_disposition == CompositionCleanupDisposition::Deferred
        && attempt.execution_outcome != CompositionExecutionOutcome::Unknown)
        || composition_has_retained_failed_cleanup(attempt)
}

fn composition_needs_tracking(attempt: &CompositionAttempt) -> bool {
    attempt.execution_outcome == CompositionExecutionOutcome::Unknown
        || composition_has_pending_cleanup(attempt)
}

const COMPOSITION_TRACKING_RECHECK: &str = "You can leave this interaction. Cockpit will recheck the original attempt on the next normal Outcome read.";

fn composition_tracking_admission<'a>(
    view: &'a cockpit_verification::CompositionParentView,
    registration: Option<&WorktreeRegistration>,
    state: cockpit_verification::composition::CompositionRecoveryState,
) -> Result<&'a CompositionSupervisorReceipt, &'static str> {
    use cockpit_verification::composition::CompositionRecoveryState;
    let attempt = view
        .child_attempt
        .as_ref()
        .ok_or("the attempt has no bound supervisor receipt yet")?;
    let receipt = attempt
        .supervisor_receipt
        .as_ref()
        .filter(|receipt| {
            receipt.schema_version == 1
                && receipt.attempt_id == view.attempt_id
                && !receipt.run_nonce.is_empty()
                && receipt.owner.process_id != 0
                && receipt.supervisor.process_id != 0
                && receipt.generation != 0
                && receipt.repository_id == view.binding.repository_id
                && receipt.target_sha == view.binding.target_sha
                && receipt.runtime_version == view.binding.verifier.runtime_version
                && receipt.runtime_digest == view.binding.verifier.runtime_digest
        })
        .ok_or("the attempt has no bound supervisor receipt yet")?;
    let current_registration = registration
        .is_some_and(|registration| composition_pause_matches_registration(view, registration));
    if coordination_tracking_rule::may_track_bound_composition!(
        current_registration,
        matches!(
            state,
            CompositionRecoveryState::Running | CompositionRecoveryState::Unconfirmed
        ),
        composition_needs_tracking(attempt)
    ) {
        Ok(receipt)
    } else if !current_registration {
        Err("the attempt does not bind the current integration owner registration")
    } else {
        Err("this attempt no longer needs pending process tracking")
    }
}

fn composition_recovery_guidance(
    view: &cockpit_verification::CompositionParentView,
    retry_denial: Option<&str>,
    registration: Option<&WorktreeRegistration>,
    retry_scope_current: bool,
) -> (String, bool) {
    use cockpit_verification::composition::{CompositionRecoveryState, composition_recovery_state};
    let state = composition_recovery_state(view);
    let (next, manual) = match state {
        CompositionRecoveryState::Completed => (
            "has verified completion evidence. Use the normal composition command to apply existing reuse checks.",
            false,
        ),
        CompositionRecoveryState::NeverDispatched => (
            "never released verifier execution, and the original supervisor was reaped. Cockpit can continue through the normal composition invocation for this Work Item and generation; no separate retry approval or new work item is needed.",
            false,
        ),
        CompositionRecoveryState::Running
            if view
                .child_attempt
                .as_ref()
                .is_some_and(composition_has_retained_failed_cleanup) =>
        {
            (
                "has a recorded execution result, but cleanup is unconfirmed. Cockpit is still observing the original attempt. No new execution or human decision is needed. Independent work can continue.",
                false,
            )
        }
        CompositionRecoveryState::Running => (
            "is still running. Cockpit retains the original attempt for observation; no new execution or human decision is needed. Independent work can continue.",
            false,
        ),
        CompositionRecoveryState::StoppedUnknown
            if retry_denial.is_none()
                && retry_scope_current
                && view.child_attempt.as_ref().is_some_and(
                    cockpit_verification::composition::composition_has_safe_retry_record,
                ) =>
        {
            (
                "has stopped with an unknown result. To request a checked retry, use work-item composition --repo <REPO> --id <ID> --generation <GENERATION> --input <INPUT> --retry-attempt <ATTEMPT>. Use the same repository and Work Item, the bound generation, the original input, and this attempt ID. In MCP work_item_composition, supply retryAttempt. Runtime checks the original effects and bindings before starting.",
                false,
            )
        }
        CompositionRecoveryState::StoppedUnknown => (
            "has stopped with an unknown result. Cockpit retains the recorded attempt and will not repeat it because the action is outside the safe retry rules. Independent work can continue.",
            false,
        ),
        CompositionRecoveryState::Unconfirmed
            if view
                .child_attempt
                .as_ref()
                .is_some_and(composition_has_pending_cleanup) =>
        {
            (
                "has a recorded execution result, but termination or cleanup is unconfirmed. The existing protections remain in place; independent work can continue.",
                false,
            )
        }
        CompositionRecoveryState::Unconfirmed => (
            "has an unknown result and termination is unconfirmed. Cockpit retains the original attempt and will not repeat it without verified evidence of termination. Independent work can continue.",
            false,
        ),
    };
    let mut action = format!("Composition attempt {} {next}", view.attempt_id);
    if matches!(
        state,
        CompositionRecoveryState::Running | CompositionRecoveryState::Unconfirmed
    ) {
        action.push(' ');
        action.push_str(COMPOSITION_TRACKING_RECHECK);
        if composition_tracking_admission(view, registration, state).is_ok() {
            action.push_str(" Explicit tracking is optional; the original attempt is already retained. The compatibility command is work-item coordination track-unknown-composition with the same --repo and --id plus --attempt ");
            action.push_str(&view.attempt_id);
            action.push_str(", or MCP work_item_coordination action track-unknown-composition with workItemId and attemptId.");
        }
    }
    if state == CompositionRecoveryState::StoppedUnknown
        && registration
            .is_some_and(|registration| composition_pause_matches_registration(view, registration))
    {
        action.push_str(" To preserve the unknown result and pause the affected Work Item, use work-item coordination pause-unknown-composition with the same --repo and --id plus --attempt ");
        action.push_str(&view.attempt_id);
        action.push_str(", or MCP work_item_coordination action pause-unknown-composition with workItemId and attemptId.");
    }
    if let Some(error) = retry_denial {
        action.push_str(&format!(" Request refused: {error}."));
    }
    (action, manual)
}

fn latest_composition_attempt(
    coordination_root: &Path,
    work_item_id: &str,
) -> Result<Option<cockpit_verification::CompositionParentView>, CompositionCatalogReadError> {
    Ok(read_stable_composition_parent_catalog(coordination_root)?
        .latest_for_work_item(work_item_id))
}

struct CompositionProjectionFacts {
    composition_state: String,
    target_merge_state: String,
    cleanup_state: String,
    execution_outcome: CompositionExecutionOutcome,
    execution_evidence_complete: bool,
    cleanup_disposition: CompositionCleanupDisposition,
    reusable_checks: Vec<String>,
}

impl CompositionProjectionFacts {
    fn not_observed() -> Self {
        Self {
            composition_state: "not_observed".into(),
            target_merge_state: "not_observed".into(),
            cleanup_state: "not_observed".into(),
            execution_outcome: CompositionExecutionOutcome::Unknown,
            execution_evidence_complete: false,
            cleanup_disposition: CompositionCleanupDisposition::Unknown,
            reusable_checks: Vec::new(),
        }
    }

    fn unknown() -> Self {
        Self {
            composition_state: "unknown".into(),
            target_merge_state: "unknown".into(),
            cleanup_state: "unknown".into(),
            execution_outcome: CompositionExecutionOutcome::Unknown,
            execution_evidence_complete: false,
            cleanup_disposition: CompositionCleanupDisposition::Unknown,
            reusable_checks: Vec::new(),
        }
    }
}

fn composition_facts(
    attempt: &CompositionAttempt,
    target_merge_state: String,
) -> CompositionProjectionFacts {
    let coherent_success = attempt.is_coherent_successful_terminal();
    let execution_outcome = if attempt.schema_version >= 3 {
        attempt.execution_outcome
    } else if attempt.passed {
        CompositionExecutionOutcome::Passed
    } else if attempt
        .failure
        .as_deref()
        .is_some_and(|failure| failure.starts_with("command_failed:"))
    {
        CompositionExecutionOutcome::Failed
    } else {
        CompositionExecutionOutcome::Unknown
    };
    let execution_evidence_complete =
        attempt.schema_version >= 3 && attempt.execution_evidence_complete;
    let cleanup_disposition = if attempt.schema_version >= 3 {
        attempt.cleanup_disposition
    } else {
        match &attempt.cleanup {
            Some(cleanup) if cleanup.removed => CompositionCleanupDisposition::Cleaned,
            Some(cleanup) if cleanup.attempted => CompositionCleanupDisposition::Failed,
            _ => CompositionCleanupDisposition::Unknown,
        }
    };
    let composition_state = if coherent_success
        || (!attempt.passed && attempt.has_verified_execution_success())
    {
        "passed"
    } else if attempt.failure.as_deref() == Some("in_progress") {
        "in_progress"
    } else {
        match execution_outcome {
            CompositionExecutionOutcome::Failed => "failed",
            CompositionExecutionOutcome::Passed | CompositionExecutionOutcome::Unknown => "unknown",
        }
    };
    let cleanup_state = match cleanup_disposition {
        CompositionCleanupDisposition::Cleaned => "cleaned",
        CompositionCleanupDisposition::Deferred => "deferred",
        CompositionCleanupDisposition::Retained => "retained",
        CompositionCleanupDisposition::Failed => "failed",
        CompositionCleanupDisposition::Unknown => "unknown",
    };
    let reusable_checks = if coherent_success {
        attempt
            .execution_records
            .iter()
            .filter(|record| record.reused)
            .map(|record| record.node_id.clone())
            .collect()
    } else {
        Vec::new()
    };
    CompositionProjectionFacts {
        composition_state: composition_state.into(),
        target_merge_state,
        cleanup_state: cleanup_state.into(),
        execution_outcome,
        execution_evidence_complete,
        cleanup_disposition,
        reusable_checks,
    }
}

fn target_merge_state(
    git: &GitRepository,
    attempt: &CompositionAttempt,
    target: Option<&str>,
) -> String {
    let Some(target) = target else {
        return "unknown".into();
    };
    if attempt.binding.participant_heads.is_empty() {
        return "unknown".into();
    }
    if !attempt.text_conflicts.is_empty() {
        return "not_merged".into();
    }
    for participant_head in &attempt.binding.participant_heads {
        match git.is_ancestor_bounded(participant_head, target, 1024) {
            Ok(true) => {}
            Ok(false) => return "not_merged".into(),
            Err(_) => return "unknown".into(),
        }
    }
    "merged".into()
}

fn composition_applicability(
    attempt: &CompositionAttempt,
    projection: &CollaborationProjection,
    target_head: Option<&str>,
) -> String {
    let Some(target_head) = target_head else {
        return "unknown".into();
    };
    if target_head != attempt.binding.target_sha {
        return "stale".into();
    }
    for (index, work_item_id) in attempt.binding.participant_work_items.iter().enumerate() {
        let Some(registration) = projection
            .registrations
            .iter()
            .find(|registration| &registration.work_item_id == work_item_id)
        else {
            return "unknown".into();
        };
        if attempt.binding.participant_heads.get(index) != Some(&registration.head)
            || attempt.binding.contract_digests.get(index) != Some(&registration.contract_digest)
        {
            return "stale".into();
        }
    }
    match attempt_registered_scope_current(attempt, projection) {
        Some(true) => "current",
        Some(false) => "stale",
        None => "unknown",
    }
    .into()
}

fn attempt_registered_scope_current(
    attempt: &CompositionAttempt,
    projection: &CollaborationProjection,
) -> Option<bool> {
    let receipt = attempt.supervisor_receipt.as_ref()?;
    let prior = receipt.registered_scope.as_ref()?;
    if !prior.matches_binding(&attempt.binding, receipt.generation) {
        return None;
    }
    let current = composition_registered_scope::observe_scope(
        &attempt.binding,
        &prior.owner_work_item_id,
        projection.registrations.iter(),
    )?;
    Some(composition_registered_scope::scope_evidence_matches(
        Some(prior),
        Some(&current),
    ))
}

fn recovery_consumed(
    projection: &CollaborationProjection,
    event: &CoordinationEvent,
    consumer: &WorktreeRegistration,
) -> bool {
    projection.recoveries.iter().any(|recovery| {
        recovery.event_id == event.event_id
            && recovery.provider_work_item_id == event.work_item_id
            && recovery.provider_generation == event.generation
            && recovery.consumer_work_item_id == consumer.work_item_id
            && recovery.consumer_generation == consumer.generation
    })
}

pub fn refresh_dependency_state(
    store: &CoordinationStore,
    _work_item_id: &str,
    _generation: u64,
) -> Result<CollaborationProjection, CoordinationError> {
    collaboration_projection(store)
}

pub fn admit_collaboration_action(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
) -> Result<CollaborationAdmission, CoordinationError> {
    let projection = refresh_dependency_state(store, work_item_id, generation)?;
    let unknowns =
        environment_refresh_unknowns(&projection, work_item_id, generation, &action, |request| {
            store.environment_drift_pending(request)
        });
    Ok(evaluate_collaboration_action_from_projection(
        &projection,
        work_item_id,
        generation,
        action,
        unknowns,
    ))
}

pub fn refresh_and_admit_collaboration_action(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
) -> Result<CollaborationAdmission, CoordinationError> {
    store.with_locked_coordination(|locked| {
        refresh_and_admit_collaboration_action_under_lock(locked, work_item_id, generation, action)
    })
}

fn conflicting_resource<'a>(
    request: &'a ResourceReservation,
    existing: &[ResourceReservation],
) -> Option<&'a str> {
    for previous in existing {
        for requested in &request.resources {
            if previous.resources.iter().any(|owned| {
                resource_claims_conflict!(
                    requested.resource_id == owned.resource_id,
                    requested.mode == ResourceClaimMode::Exclusive,
                    owned.mode == ResourceClaimMode::Exclusive,
                    requested.serial,
                    owned.serial
                )
            }) {
                return Some(requested.resource_id.as_str());
            }
        }
    }
    None
}

pub fn reserve_resources(
    store: &CoordinationStore,
    reservation: ResourceReservation,
) -> Result<ResourceReservation, CoordinationError> {
    store.reserve_resources_with_admission(
        reservation,
        |locked, registration, reservation, existing| {
            require_resource_admission(
                locked,
                &reservation.work_item_id,
                reservation.generation,
                CollaborationActionKind::ResourceReservation,
                registration
                    .declaration
                    .consumed_outcomes
                    .iter()
                    .map(provider_outcome_key)
                    .collect(),
                "reservation",
            )?;
            if let Some(resource) = conflicting_resource(reservation, existing) {
                return Err(CoordinationError::ResourceConflict(resource.into()));
            }
            Ok(())
        },
    )
}

pub fn release_resources(
    store: &CoordinationStore,
    reservation_id: &str,
    work_item_id: &str,
    generation: u64,
) -> Result<(), CoordinationError> {
    store.release_resources_with_admission(reservation_id, work_item_id, generation, |locked| {
        require_resource_admission(
            locked,
            work_item_id,
            generation,
            CollaborationActionKind::ResourceRelease,
            Vec::new(),
            "release",
        )
    })
}

fn require_resource_admission(
    locked: &LockedCoordination<'_>,
    work_item_id: &str,
    generation: u64,
    kind: CollaborationActionKind,
    outcomes: Vec<ProviderOutcomeKey>,
    action_name: &str,
) -> Result<(), CoordinationError> {
    let admission = refresh_and_admit_collaboration_action_under_lock(
        locked,
        work_item_id,
        generation,
        CollaborationAction {
            kind,
            consumer_work_item_id: work_item_id.into(),
            outcomes,
        },
    )?;
    if admission.allowed {
        return Ok(());
    }
    Err(CoordinationError::RecoveryRequired(format!(
        "resource {action_name} is not admitted: {}",
        admission
            .blockers
            .iter()
            .chain(admission.unknowns.iter())
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    )))
}

fn refresh_and_admit_collaboration_action_under_lock(
    locked: &LockedCoordination<'_>,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
) -> Result<CollaborationAdmission, CoordinationError> {
    let store = locked.store();
    let projection = refresh_dependency_state(store, work_item_id, generation)?;
    #[cfg(test)]
    composition_supervision::composition_operation_stage("fresh_projection", Instant::now());
    refresh_and_admit_collaboration_action_from_projection(
        locked,
        work_item_id,
        generation,
        action,
        projection,
        None,
    )
}

pub(crate) fn refresh_and_admit_composition_action_under_lock(
    locked: &LockedCoordination<'_>,
    work_item_id: &str,
    generation: u64,
) -> Result<CollaborationAdmission, CoordinationError> {
    let store = locked.store();
    let (action, registration, projection) =
        composition_admission_seed(work_item_id, generation, || {
            refresh_dependency_state(store, work_item_id, generation)
        })?;
    refresh_and_admit_collaboration_action_from_projection(
        locked,
        work_item_id,
        generation,
        action,
        projection,
        Some(registration),
    )
}

fn composition_admission_seed<F>(
    work_item_id: &str,
    generation: u64,
    load_projection: F,
) -> Result<
    (
        CollaborationAction,
        Option<WorktreeRegistration>,
        CollaborationProjection,
    ),
    CoordinationError,
>
where
    F: FnOnce() -> Result<CollaborationProjection, CoordinationError>,
{
    let projection = load_projection()?;
    let mut matching = projection
        .registrations
        .iter()
        .filter(|registration| registration.work_item_id == work_item_id);
    let registration = matching.next().cloned();
    if matching.next().is_some() {
        return Err(CoordinationError::RecoveryRequired(format!(
            "composition admission found duplicate registrations for {work_item_id}"
        )));
    }
    let selected = registration.as_ref().filter(|registration| {
        composition_registered_scope::composition_admission_snapshot_is_current!(
            true,
            true,
            registration.generation == generation,
            !projection
                .stale_head_registrations
                .contains_key(work_item_id),
            true
        )
    });
    let outcomes = selected
        .map(|registration| {
            registration
                .declaration
                .consumed_outcomes
                .iter()
                .map(provider_outcome_key)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        })
        .unwrap_or_default();
    let action = CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: work_item_id.into(),
        outcomes,
    };
    Ok((action, registration, projection))
}

fn composition_registration_matches(
    expected: Option<&WorktreeRegistration>,
    projection: &CollaborationProjection,
    work_item_id: &str,
    generation: u64,
) -> bool {
    let mut current = projection
        .registrations
        .iter()
        .filter(|registration| registration.work_item_id == work_item_id);
    let observed = current.next();
    composition_registered_scope::composition_admission_snapshot_is_current!(
        current.next().is_none(),
        observed.is_some(),
        observed.is_some_and(|registration| registration.generation == generation),
        !projection
            .stale_head_registrations
            .contains_key(work_item_id),
        observed == expected
    )
}

fn refresh_and_admit_collaboration_action_from_projection(
    locked: &LockedCoordination<'_>,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
    mut projection: CollaborationProjection,
    expected_composition_registration: Option<Option<WorktreeRegistration>>,
) -> Result<CollaborationAdmission, CoordinationError> {
    let store = locked.store();
    let mut environment_unknowns = Vec::new();
    if let Some(registration) = projection
        .registrations
        .iter()
        .find(|registration| registration.work_item_id == work_item_id)
        .filter(|registration| registration.generation == generation)
    {
        let selected_outcomes = action.outcomes.iter().cloned().collect::<BTreeSet<_>>();
        if !registration.declaration.consumed_outcomes.is_empty()
            && !registration.runtime.supports_environment_drift()
        {
            environment_unknowns.push(format!(
                "environment_drift_capability_unsupported:{work_item_id}"
            ));
        }
        let mut environment_refresh_attempted = false;
        for dependency in &registration.declaration.consumed_outcomes {
            let key = provider_outcome_key(dependency);
            if !selected_outcomes.is_empty() && !selected_outcomes.contains(&key) {
                continue;
            }
            let Some(provider) = projection
                .registrations
                .iter()
                .find(|provider| provider.work_item_id == dependency.provider_work_item_id)
            else {
                continue;
            };
            if !provider.runtime.supports_environment_drift() {
                environment_unknowns.push(format!(
                    "environment_drift_capability_unsupported:{}",
                    provider.work_item_id
                ));
                continue;
            }
            let request = cockpit_protocol::EnvironmentDriftRequest {
                schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
                work_item_id: provider.work_item_id.clone(),
                expected_generation: provider.generation,
            };
            environment_refresh_attempted = true;
            let drift = if action.kind == CollaborationActionKind::Composition {
                locked.record_composition_provider_drift(&request)
            } else {
                locked.record_environment_drift(&request)
            };
            if let Err(error) = drift {
                environment_unknowns.push(format!(
                    "environment_refresh:{}:{error}",
                    provider.work_item_id
                ));
            }
        }
        if environment_refresh_attempted {
            #[cfg(test)]
            composition_supervision::composition_operation_stage(
                "drift_recorded_or_checked",
                Instant::now(),
            );
            projection = refresh_dependency_state(store, work_item_id, generation)?;
            #[cfg(test)]
            composition_supervision::composition_operation_stage(
                "fresh_after_drift",
                Instant::now(),
            );
        }
    }
    if let Some(expected) = expected_composition_registration.as_ref()
        && !composition_registration_matches(
            expected.as_ref(),
            &projection,
            work_item_id,
            generation,
        )
    {
        environment_unknowns.push(format!(
            "composition_registration_changed_during_refresh:{work_item_id}"
        ));
    }
    environment_unknowns.extend(environment_refresh_unknowns(
        &projection,
        work_item_id,
        generation,
        &action,
        |request| {
            if action.kind == CollaborationActionKind::Composition {
                locked.composition_provider_drift_pending(request)
            } else {
                store.environment_drift_pending(request)
            }
        },
    ));
    #[cfg(test)]
    composition_supervision::composition_operation_stage("pending_drift_observed", Instant::now());
    Ok(evaluate_collaboration_action_from_projection(
        &projection,
        work_item_id,
        generation,
        action,
        environment_unknowns,
    ))
}

fn evaluate_collaboration_action_from_projection(
    projection: &CollaborationProjection,
    work_item_id: &str,
    generation: u64,
    action: CollaborationAction,
    mut extra_unknowns: Vec<String>,
) -> CollaborationAdmission {
    let registration = projection
        .registrations
        .iter()
        .find(|registration| registration.work_item_id == work_item_id);
    let mut blockers = projection
        .blockers
        .get(work_item_id)
        .cloned()
        .unwrap_or_default();
    if action.kind == CollaborationActionKind::ResourceRelease {
        blockers.retain(|blocker| {
            !is_outcome_dependency_blocker(blocker) && !is_cycle_blocker(blocker)
        });
    }
    blockers.extend(registration_head_drift_blockers(
        &projection.registrations,
        &projection.stale_head_registrations,
        &projection.live_reservations,
        work_item_id,
    ));
    let mut unknowns = projection.unknowns.clone();
    unknowns.append(&mut extra_unknowns);
    if registration.is_none() {
        unknowns.push(format!("registration_missing:{work_item_id}"));
    } else if registration.is_some_and(|registration| registration.generation != generation) {
        blockers.push(format!("generation_mismatch:{work_item_id}"));
    } else if action.consumer_work_item_id != work_item_id {
        blockers.push(format!(
            "action_consumer_mismatch:{}",
            action.consumer_work_item_id
        ));
    } else if let Some(registration) = registration {
        if action.kind == CollaborationActionKind::Composition
            && registration
                .declaration
                .integration_responsibility
                .responsible_work_item_id
                != work_item_id
        {
            blockers.push(format!(
                "composition_integration_owner_mismatch:caller={work_item_id}:owner={}",
                registration
                    .declaration
                    .integration_responsibility
                    .responsible_work_item_id
            ));
        }
        if !action.outcomes.is_empty() {
            for key in &action.outcomes {
                if !registration
                    .declaration
                    .consumed_outcomes
                    .iter()
                    .any(|dependency| provider_outcome_key(dependency) == *key)
                {
                    blockers.push(format!(
                        "action_outcome_not_declared:{}:{}",
                        key.provider_work_item_id, key.outcome_id
                    ));
                }
            }
            let selected = action.outcomes.iter().cloned().collect::<BTreeSet<_>>();
            let invalidated_outcomes = transitive_invalidated_outcomes(projection);
            let outcome_blockers = dependency_blockers_for_registration(
                projection,
                registration,
                Some(&selected),
                &invalidated_outcomes,
            );
            blockers.retain(|blocker| {
                if let Some(provider) = upstream_cycle_provider(blocker) {
                    dependency_cycle_reaches_consumer!(
                        selected
                            .iter()
                            .any(|key| key.provider_work_item_id == provider),
                        true
                    )
                } else {
                    !is_outcome_dependency_blocker(blocker)
                }
            });
            blockers.extend(outcome_blockers);
        }
        for request in &projection.requests {
            if request.target_work_item_id == work_item_id
                && request.target_generation == generation
                && request.state == CoordinationRequestState::SafelyPaused
                && action.kind != CollaborationActionKind::ResourceRelease
            {
                blockers.push(format!("coordination_safely_paused:{}", request.request_id));
            }
        }
    }
    let affected = blockers
        .iter()
        .any(|blocker| blocker.starts_with("dependency_impact:"));
    blockers.sort();
    blockers.dedup();
    unknowns.sort();
    unknowns.dedup();
    CollaborationAdmission {
        work_item_id: work_item_id.into(),
        generation,
        allowed: registration_scope_allows_action(!unknowns.is_empty(), !blockers.is_empty()),
        affected,
        blockers,
        unknowns,
        refreshed_events: projection.events.len(),
    }
}

fn recovery_error(detail: String) -> CollaborationExecutionError {
    CoordinationError::RecoveryRequired(detail).into()
}

#[cfg(test)]
std::thread_local! {
    static TEST_COMPOSITION_IDENTITY_BLOCKERS: std::cell::Cell<Option<fn(&[String])>> =
        const { std::cell::Cell::new(None) };
}

fn validate_composition_identity_for_process_start(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: &CompositionInput,
    expected_scope: &CompositionRegisteredScope,
) -> Result<(), String> {
    let mut current_input = input.clone();
    let blockers = with_composition_git_budget(|| {
        verify_composition_identity(
            store,
            work_item_id,
            generation,
            &mut current_input,
            Some(expected_scope),
        )
    })
    .map_err(|error| error.to_string())?;
    #[cfg(test)]
    if let Some(observe) = TEST_COMPOSITION_IDENTITY_BLOCKERS.get() {
        observe(&blockers);
    }
    if blockers.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "composition identity changed before process start: {}",
            blockers.join(", ")
        ))
    }
}

fn read_registered_contract(
    registration: &WorktreeRegistration,
) -> Result<cockpit_protocol::Contract, CoordinationError> {
    read_registered_contract_with_reader(registration, &mut |root, reference| {
        read_registered_worktree_file(root, reference)
    })
}

fn environment_refresh_unknowns(
    projection: &CollaborationProjection,
    work_item_id: &str,
    generation: u64,
    action: &CollaborationAction,
    pending: impl Fn(&EnvironmentDriftRequest) -> Result<bool, CoordinationError>,
) -> Vec<String> {
    let Some(consumer) = projection
        .registrations
        .iter()
        .find(|registration| registration.work_item_id == work_item_id)
        .filter(|registration| registration.generation == generation)
    else {
        return Vec::new();
    };
    if consumer.declaration.consumed_outcomes.is_empty() {
        return Vec::new();
    }
    let mut unknowns = Vec::new();
    if !consumer.runtime.supports_environment_drift() {
        unknowns.push(format!(
            "environment_drift_capability_unsupported:{work_item_id}"
        ));
    }
    let selected_outcomes = action.outcomes.iter().cloned().collect::<BTreeSet<_>>();
    for dependency in &consumer.declaration.consumed_outcomes {
        let key = provider_outcome_key(dependency);
        if !selected_outcomes.is_empty() && !selected_outcomes.contains(&key) {
            continue;
        }
        let Some(provider) = projection
            .registrations
            .iter()
            .find(|provider| provider.work_item_id == dependency.provider_work_item_id)
        else {
            continue;
        };
        if !provider.runtime.supports_environment_drift() {
            unknowns.push(format!(
                "environment_drift_capability_unsupported:{}",
                provider.work_item_id
            ));
            continue;
        }
        let request = cockpit_protocol::EnvironmentDriftRequest {
            schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
            work_item_id: provider.work_item_id.clone(),
            expected_generation: provider.generation,
        };
        match pending(&request) {
            Ok(true) => unknowns.push(format!(
                "environment_drift_unrecorded:{}",
                provider.work_item_id
            )),
            Ok(false) => {}
            Err(error) => unknowns.push(format!(
                "environment_refresh:{}:{error}",
                provider.work_item_id
            )),
        }
    }
    unknowns
}

fn read_registered_contract_with_reader<F>(
    registration: &WorktreeRegistration,
    read_file: &mut F,
) -> Result<cockpit_protocol::Contract, CoordinationError>
where
    F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
{
    let root = Path::new(&registration.worktree_path);
    let reference = format!(
        ".ai/work-items/active/{}.contract.json",
        registration.work_item_id
    );
    let bytes = read_file(root, &reference).map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "registered Contract is not safely readable for {}: {error}",
            registration.work_item_id
        ))
    })?;
    let path = root.join(&reference);
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "registered Contract digest is unavailable for {}: {error}",
            registration.work_item_id
        ))
    })?;
    let actual_digest = cockpit_protocol::digest_json(&value).map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "registered Contract digest cannot be calculated for {}: {error}",
            registration.work_item_id
        ))
    })?;
    if actual_digest != registration.contract_digest {
        return Err(CoordinationError::RecoveryRequired(format!(
            "registered Contract digest mismatch for {}",
            registration.work_item_id
        )));
    }
    let contract = crate::parse_contract_bytes(&bytes, &path).map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "registered Contract is invalid for {}: {error}",
            registration.work_item_id
        ))
    })?;
    crate::coordination_store::validate_contract_registration_identity(registration, &contract)?;
    Ok(contract)
}

fn parse_required_check_identity(check: &str) -> Option<(String, Vec<String>)> {
    if check
        .chars()
        .any(|character| character.is_control() || matches!(character, '\'' | '"' | '\\'))
    {
        return None;
    }
    let mut parts = check.split_whitespace();
    let program = parts.next()?.to_owned();
    let args = parts.map(str::to_owned).collect();
    Some((program, args))
}

#[cfg(test)]
#[derive(Clone, Copy)]
enum CompositionIdentityTestStep {
    InspectCollaboration,
    DiscoverWorktree,
    ObserveCommonDir,
    ReadContract,
}

#[cfg(test)]
std::thread_local! {
    static TEST_COMPOSITION_IDENTITY_STEP: std::cell::Cell<Option<fn(CompositionIdentityTestStep, &'static str)>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn observe_composition_identity_test_step<T, E>(
    step: CompositionIdentityTestStep,
    operation: impl FnOnce() -> Result<T, E>,
    classify_error: impl FnOnce(&E) -> &'static str,
) -> Result<T, E> {
    let observe = TEST_COMPOSITION_IDENTITY_STEP.get();
    if let Some(observe) = observe {
        observe(step, "entered");
    }
    let result = operation();
    if let Some(observe) = observe {
        observe(
            step,
            match &result {
                Ok(_) => "ok",
                Err(error) => classify_error(error),
            },
        );
    }
    result
}

#[cfg(test)]
fn classify_identity_test_git_error(error: &cockpit_git::GitError) -> &'static str {
    match error {
        cockpit_git::GitError::CommandTimeout { .. } => "git_timeout",
        _ => "git_other",
    }
}

fn verify_composition_identity(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: &mut CompositionInput,
    expected_scope: Option<&CompositionRegisteredScope>,
) -> Result<Vec<String>, CoordinationError> {
    macro_rules! observed {
        ($step:ident, $operation:expr, $classify:expr) => {{
            #[cfg(test)]
            {
                observe_composition_identity_test_step(
                    CompositionIdentityTestStep::$step,
                    || $operation,
                    $classify,
                )
            }
            #[cfg(not(test))]
            {
                $operation
            }
        }};
    }
    let inspection = observed!(
        InspectCollaboration,
        store.inspect_collaboration(),
        |_| "coord"
    )?;
    let mut blockers = inspection
        .unknowns
        .into_iter()
        .map(|unknown| format!("coordination_unknown:{unknown}"))
        .collect::<Vec<_>>();
    blockers.extend(registration_head_drift_blockers(
        &inspection.registrations,
        &inspection.stale_head_registrations,
        &inspection.reservations,
        work_item_id,
    ));
    let registrations = inspection
        .registrations
        .into_iter()
        .map(|registration| (registration.work_item_id.clone(), registration))
        .collect::<BTreeMap<_, _>>();
    if let Some(expected) = expected_scope {
        let actual = composition_registered_scope::observe_scope(
            &input.binding,
            work_item_id,
            registrations.values(),
        );
        if !composition_registered_scope::scope_evidence_matches(Some(expected), actual.as_ref()) {
            blockers.push("composition_registered_generation_changed: recheck Outcome and prepare a new exact composition".into());
        }
    }
    let Some(target) = registrations.get(work_item_id) else {
        blockers.push(format!("registration_missing:{work_item_id}"));
        return Ok(blockers);
    };
    if target.generation != generation {
        blockers.push(format!("generation_mismatch:{work_item_id}"));
    }
    let integration_owner = &target
        .declaration
        .integration_responsibility
        .responsible_work_item_id;
    if integration_owner != work_item_id {
        blockers.push(format!(
            "composition_integration_owner_mismatch:caller={work_item_id}:owner={integration_owner}"
        ));
    }
    match registrations.get(integration_owner) {
        None => blockers.push(format!(
            "composition_integration_owner_registration_missing:{integration_owner}"
        )),
        Some(owner_registration)
            if owner_registration
                .declaration
                .integration_responsibility
                .responsible_work_item_id
                != *integration_owner =>
        {
            blockers.push(format!(
                "composition_integration_owner_declaration_mismatch:{integration_owner}"
            ));
        }
        Some(_) => {}
    }
    let execution_git = observed!(
        DiscoverWorktree,
        GitRepository::discover(&input.repository_root),
        classify_identity_test_git_error
    )
    .map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "composition_repository_unknown: discover worktree: {error}"
        ))
    })?;
    let actual_common = observed!(
        ObserveCommonDir,
        GitRepository::observe_worktree_common_dir(execution_git.root()),
        classify_identity_test_git_error
    )
    .map_err(|error| {
        CoordinationError::RecoveryRequired(format!(
            "composition_repository_unknown: observe common directory: {error}"
        ))
    })?;
    if actual_common != store.git_common_dir() {
        blockers.push("composition_repository_common_directory_mismatch".into());
    }
    if input.binding.repository_id != target.repository_id {
        blockers.push("composition_repository_identity_mismatch".into());
    }
    if input.binding.target_branch != target.declaration.integration_responsibility.target_branch {
        blockers.push("composition_target_branch_mismatch".into());
    }
    if actual_common == store.git_common_dir() {
        let observed = local_target(&execution_git, &input.binding.target_branch);
        if !target_allows_start!(
            observed.is_ok(),
            observed
                .as_ref()
                .is_ok_and(|target| target == &input.binding.target_sha)
        ) {
            blockers.push(match observed {
                Ok(_) => "composition_target_head_mismatch".into(),
                Err(error) => format!(
                    "composition_target_head_unknown: {error}; recheck the target before retrying"
                ),
            });
        }
    }
    if input.binding.participant_work_items.is_empty()
        || input.binding.participant_work_items.len() != input.binding.participant_heads.len()
        || input.binding.participant_work_items.len() != input.binding.contract_digests.len()
    {
        blockers.push("composition_participant_coverage_incomplete".into());
    }
    let mut seen_participants = BTreeSet::new();
    for (index, participant_id) in input.binding.participant_work_items.iter().enumerate() {
        if !seen_participants.insert(participant_id) {
            blockers.push(format!(
                "composition_participant_duplicate:{participant_id}"
            ));
            continue;
        }
        let Some(registration) = registrations.get(participant_id) else {
            blockers.push(format!("composition_participant_missing:{participant_id}"));
            continue;
        };
        if input.binding.participant_heads.get(index) != Some(&registration.head) {
            blockers.push(format!(
                "composition_participant_head_mismatch:{participant_id}"
            ));
        }
        if input.binding.contract_digests.get(index) != Some(&registration.contract_digest) {
            blockers.push(format!(
                "composition_participant_contract_mismatch:{participant_id}"
            ));
        }
    }
    let required_participants = dependency_closure(&registrations, work_item_id);
    let declared_participants = input
        .binding
        .participant_work_items
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if declared_participants != required_participants {
        blockers.push("composition_dependency_closure_incomplete".into());
    }
    let composition_order = &target
        .declaration
        .integration_responsibility
        .composition_order;
    if !composition_order.is_empty() && composition_order != &input.binding.participant_work_items {
        blockers.push("composition_order_mismatch".into());
    }
    let mut required_check_identities = Vec::<(
        String,
        (String, Vec<String>),
        BTreeSet<String>,
        BTreeSet<String>,
    )>::new();
    let mut seen_required_check_identities = BTreeSet::new();
    for participant_id in &input.binding.participant_work_items {
        let Some(participant) = registrations.get(participant_id) else {
            continue;
        };
        let contract = observed!(
            ReadContract,
            read_registered_contract(participant),
            |_| "coord"
        )?;
        let explicit_required_checks = contract
            .verification
            .iter()
            .filter_map(|declaration| match declaration {
                cockpit_protocol::VerificationDeclaration::Check(check) if check.required => {
                    Some(check)
                }
                cockpit_protocol::VerificationDeclaration::Legacy(_)
                | cockpit_protocol::VerificationDeclaration::Check(_) => None,
            })
            .filter(|check| !check.check.trim().is_empty())
            .collect::<Vec<_>>();
        let complete_required_checks = crate::required_verification_checks(&contract);
        if complete_required_checks.is_empty() {
            blockers.push(format!(
                "required_check_declaration_missing:{participant_id}"
            ));
        }
        let explicit_check_set = explicit_required_checks
            .iter()
            .map(|check| check.check.trim().to_owned())
            .collect::<BTreeSet<_>>();
        for check in complete_required_checks {
            if !explicit_check_set.contains(&check) {
                blockers.push(format!(
                    "required_check_identity_unresolvable:{participant_id}:{check}"
                ));
            }
        }
        for check in explicit_required_checks {
            let check_name = check.check.trim().to_owned();
            let Some(identity) = parse_required_check_identity(&check_name) else {
                blockers.push(format!(
                    "required_check_identity_unresolvable:{participant_id}:{check_name}"
                ));
                continue;
            };
            if !seen_required_check_identities.insert(identity.clone()) {
                blockers.push(format!(
                    "required_check_identity_ambiguous:{participant_id}:{}",
                    check_name
                ));
                continue;
            }
            let scenarios = check
                .covers_scenarios
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>();
            let constraints = check
                .covers_constraints
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>();
            if scenarios.len() != check.covers_scenarios.len()
                || check
                    .covers_scenarios
                    .iter()
                    .any(|scenario| scenario.trim().is_empty())
                || constraints.len() != check.covers_constraints.len()
                || check
                    .covers_constraints
                    .iter()
                    .any(|constraint| constraint.trim().is_empty())
            {
                blockers.push(format!(
                    "required_check_coverage_invalid:{participant_id}:{check_name}"
                ));
                continue;
            }
            required_check_identities.push((
                participant_id.clone(),
                identity,
                scenarios,
                constraints,
            ));
        }
    }
    let mut node_ids = BTreeSet::new();
    let mut prior_node_ids = BTreeSet::new();
    if input.commands.is_empty() {
        blockers.push("required_checks_empty".into());
    }
    for command in &input.commands {
        if command.node_id.trim().is_empty() || !node_ids.insert(command.node_id.clone()) {
            blockers.push(format!(
                "required_check_identity_invalid:{}",
                command.node_id
            ));
        }
        if command.program.trim().is_empty() {
            blockers.push(format!(
                "required_check_program_missing:{}",
                command.node_id
            ));
        }
        let mut dependencies = BTreeSet::new();
        for dependency in &command.depends_on {
            if dependency.trim().is_empty()
                || !dependencies.insert(dependency)
                || !prior_node_ids.contains(dependency)
            {
                blockers.push(format!(
                    "composition_dependency_order_invalid:{}:{}",
                    command.node_id, dependency
                ));
            }
        }
        prior_node_ids.insert(command.node_id.clone());
    }
    let mut seen_command_identities = BTreeSet::new();
    for command in &input.commands {
        let identity = (command.program.clone(), command.args.clone());
        if !seen_command_identities.insert(identity.clone()) {
            blockers.push(format!(
                "composition_command_identity_ambiguous:{}",
                command.node_id
            ));
        }
    }
    if input.commands.len() != required_check_identities.len() {
        blockers.push(format!(
            "required_check_set_incomplete:expected={}:actual={}",
            required_check_identities.len(),
            input.commands.len()
        ));
    }
    let mut covered_scenarios_by_participant = BTreeMap::<String, BTreeSet<String>>::new();
    let mut covered_constraints_by_participant = BTreeMap::<String, BTreeSet<String>>::new();
    for (command, (participant_id, required_identity, declared_scenarios, declared_constraints)) in
        input.commands.iter().zip(&required_check_identities)
    {
        if (command.program.clone(), command.args.clone()) == *required_identity {
            if !command.environment.is_empty() {
                blockers.push(format!(
                    "required_check_environment_unbound:{}",
                    command.node_id
                ));
            }
            let scenario_labels = command
                .covered_scenarios
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>();
            let constraint_labels = command
                .covered_constraints
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>();
            if scenario_labels.len() != command.covered_scenarios.len()
                || scenario_labels
                    .iter()
                    .any(|scenario| !declared_scenarios.contains(scenario))
            {
                blockers.push(format!(
                    "composition_scenario_label_unbound:{}",
                    command.node_id
                ));
            }
            if constraint_labels.len() != command.covered_constraints.len()
                || constraint_labels
                    .iter()
                    .any(|constraint| !declared_constraints.contains(constraint))
            {
                blockers.push(format!(
                    "composition_constraint_label_unbound:{}",
                    command.node_id
                ));
            }
            covered_scenarios_by_participant
                .entry(participant_id.clone())
                .or_default()
                .extend(declared_scenarios.iter().cloned());
            covered_constraints_by_participant
                .entry(participant_id.clone())
                .or_default()
                .extend(declared_constraints.iter().cloned());
        } else {
            blockers.push(format!(
                "required_check_identity_mismatch:{}",
                command.node_id
            ));
        }
    }
    for participant_id in &input.binding.participant_work_items {
        let Some(participant) = registrations.get(participant_id) else {
            continue;
        };
        let covered_scenarios = covered_scenarios_by_participant
            .get(participant_id)
            .cloned()
            .unwrap_or_default();
        let covered_constraints = covered_constraints_by_participant
            .get(participant_id)
            .cloned()
            .unwrap_or_default();
        for scenario in &participant
            .declaration
            .composition_verification
            .required_scenarios
        {
            if !covered_scenarios.contains(scenario) {
                blockers.push(format!("required_scenario_uncovered:{scenario}"));
            }
        }
        for constraint in &participant
            .declaration
            .composition_verification
            .compatibility_constraints
        {
            if !covered_constraints.contains(constraint) {
                blockers.push(format!("compatibility_constraint_uncovered:{constraint}"));
            }
        }
    }
    let declared_reusable_nodes = target
        .declaration
        .composition_verification
        .reusable_nodes
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    for node_id in &declared_reusable_nodes {
        if !node_ids.contains(node_id) {
            blockers.push(format!("reusable_node_missing:{node_id}"));
        }
    }
    input.reusable_node_ids = input
        .commands
        .iter()
        .filter(|command| declared_reusable_nodes.contains(&command.node_id))
        .map(|command| command.node_id.clone())
        .collect();
    blockers.sort();
    blockers.dedup();
    if blockers.is_empty() {
        input.preconditions = vec![
            CompositionPrecondition::satisfied("registration-identity-observed"),
            CompositionPrecondition::satisfied("composition-target-observed"),
            CompositionPrecondition::satisfied("required-checks-covered"),
        ];
    }
    Ok(blockers)
}

fn commit_is_ancestor(root: &Path, branch: &str, commit: &str) -> Option<bool> {
    with_composition_git_budget(|| {
        let git = GitRepository::discover(root).ok()?;
        let target = local_target(&git, branch).ok()?;
        git.is_ancestor_bounded(commit, &target, 1024).ok()
    })
}

fn dependency_closure(
    registrations: &BTreeMap<String, WorktreeRegistration>,
    starting_work_item_id: &str,
) -> BTreeSet<String> {
    let mut required = BTreeSet::new();
    let mut pending = vec![starting_work_item_id.to_owned()];
    while let Some(work_item_id) = pending.pop() {
        if !required.insert(work_item_id.clone()) {
            continue;
        }
        if let Some(registration) = registrations.get(&work_item_id) {
            pending.extend(
                registration
                    .declaration
                    .consumed_outcomes
                    .iter()
                    .map(|dependency| dependency.provider_work_item_id.clone()),
            );
        }
    }
    required
}

pub fn report_impact(
    store: &CoordinationStore,
    event: CoordinationEvent,
) -> Result<CoordinationEvent, CoordinationError> {
    if event.kind != CoordinationEvent::REPORTED_IMPACT_KIND {
        return Err(CoordinationError::RecoveryRequired(
            "report_impact accepts only Impact events; use publish_outcome for OutcomePublished events"
                .into(),
        ));
    }
    store.publish_event(event)
}

pub fn publish_outcome(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    outcome_id: &str,
) -> Result<CoordinationEvent, CoordinationError> {
    publish_outcome_with_pre_append(store, work_item_id, generation, outcome_id, || {})
}

fn publish_outcome_with_pre_append<F>(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    outcome_id: &str,
    before_append: F,
) -> Result<CoordinationEvent, CoordinationError>
where
    F: FnOnce(),
{
    let projection = collaboration_projection(store)?;
    if !projection.unknowns.is_empty() {
        return Err(CoordinationError::RecoveryRequired(format!(
            "cannot publish an outcome while coordination facts are unknown: {}",
            projection.unknowns.join(", ")
        )));
    }
    if !projection.stale_head_registrations.is_empty() {
        return Err(CoordinationError::RecoveryRequired(format!(
            "refresh the current registrations before publishing an outcome: {}",
            projection
                .stale_head_registrations
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        )));
    }
    let provider = projection
        .registrations
        .iter()
        .find(|registration| registration.work_item_id == work_item_id)
        .cloned()
        .ok_or_else(|| {
            CoordinationError::RecoveryRequired(format!(
                "outcome publisher requires a current registration for {work_item_id}"
            ))
        })?;
    if provider.generation != generation {
        return Err(CoordinationError::StaleGeneration {
            work_item_id: work_item_id.into(),
            expected: provider.generation,
            actual: generation,
        });
    }
    let outcome = provider
        .declaration
        .provided_outcomes
        .iter()
        .find(|outcome| outcome.outcome_id == outcome_id)
        .ok_or_else(|| {
            CoordinationError::RecoveryRequired(format!(
                "outcome {outcome_id} is not declared by {work_item_id}"
            ))
        })?;
    if outcome.published_head != provider.head {
        return Err(CoordinationError::RecoveryRequired(format!(
            "outcome {outcome_id} head does not match the current registration for {work_item_id}"
        )));
    }

    let root = Path::new(&provider.worktree_path);
    let mut evidence_digests = BTreeMap::new();
    for reference in &outcome.evidence_refs {
        let bytes = read_registered_worktree_file(root, reference).map_err(|error| {
            CoordinationError::RecoveryRequired(format!(
                "outcome evidence is not safely contained: {reference}: {error}"
            ))
        })?;
        if evidence_digests
            .insert(
                reference.clone(),
                cockpit_core::Digest::sha256_bytes(&bytes),
            )
            .is_some()
        {
            return Err(CoordinationError::RecoveryRequired(format!(
                "outcome evidence reference is duplicated: {reference}"
            )));
        }
    }
    let identity_bytes = serde_json::to_vec(&(
        &provider.repository_id,
        work_item_id,
        generation,
        outcome_id,
        &provider.head,
        &provider.contract_digest,
        &evidence_digests,
    ))
    .map_err(|error| CoordinationError::RecoveryRequired(error.to_string()))?;
    let identity_digest = cockpit_core::Digest::sha256_bytes(&identity_bytes).to_string();
    let digest_suffix = identity_digest
        .strip_prefix("sha256:")
        .unwrap_or(&identity_digest);
    let event = CoordinationEvent {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        event_id: format!("outcome-{work_item_id}-{generation}-{outcome_id}-{digest_suffix}"),
        repository_id: provider.repository_id.clone(),
        work_item_id: work_item_id.into(),
        generation,
        kind: cockpit_protocol::CoordinationEventKind::OutcomePublished,
        source: "runtime-publish-outcome".into(),
        evidence_refs: outcome.evidence_refs.clone(),
        evidence_digests,
        outcome_ids: vec![outcome_id.into()],
        environment_change: None,
    };
    let published_key = ProviderOutcomeKey {
        provider_work_item_id: work_item_id.into(),
        outcome_id: outcome_id.into(),
    };
    before_append();
    store.publish_validated_outcome_event(
        event,
        |publication, inspection, current_provider, bound_evidence| {
            if current_provider != &provider {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "provider registration for {work_item_id} changed while preparing publication"
                )));
            }
            if !inspection.unknowns.is_empty() {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "cannot publish an outcome while coordination facts are unknown: {}",
                    inspection.unknowns.join(", ")
                )));
            }
            let verification_required = inspection.registrations.iter().any(|consumer| {
                consumer
                    .declaration
                    .consumed_outcomes
                    .iter()
                    .any(|dependency| {
                        provider_outcome_key(dependency) == published_key
                            && dependency.verification_required
                    })
            });
            if verification_required
                && !verification_evidence_matches_publication_with_bytes(
                    publication,
                    current_provider,
                    outcome,
                    bound_evidence,
                    &mut read_registered_worktree_file,
                )
            {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "outcome {outcome_id} requires a current successful verification receipt before publication"
                )));
            }
            Ok(())
        },
    )
}

pub fn recover_impact(
    store: &CoordinationStore,
    event_id: &str,
    consumer_work_item_id: &str,
    consumer_generation: u64,
) -> Result<CoordinationRecovery, CoordinationError> {
    store.recover_event(event_id, consumer_work_item_id, consumer_generation)
}

fn composition_reconciliation_pause_id(attempt_id: &str) -> String {
    let digest = Digest::sha256_bytes(attempt_id.as_bytes()).to_string();
    format!(
        "{COMPOSITION_RECONCILIATION_PAUSE_PREFIX}{}",
        digest.trim_start_matches("sha256:")
    )
}

fn composition_tracking_id(attempt_id: &str) -> String {
    let digest = Digest::sha256_bytes(attempt_id.as_bytes()).to_string();
    format!(
        "{COMPOSITION_TRACKING_PREFIX}{}",
        digest.trim_start_matches("sha256:")
    )
}

pub fn track_unknown_composition(
    store: &CoordinationStore,
    work_item_id: &str,
    attempt_id: &str,
) -> Result<CoordinationRequest, CoordinationError> {
    use cockpit_verification::composition::composition_recovery_state;
    let refuse_tracking = |reason| {
        CoordinationError::RecoveryRequired(format!("{reason}. {COMPOSITION_TRACKING_RECHECK}"))
    };
    let read_view = || {
        read_stable_composition_parent_catalog(store.root())
            .map_err(|error| {
                CoordinationError::RecoveryRequired(match error {
                    CompositionCatalogReadError::Changed(_) => COMPOSITION_CATALOG_RECHECK.into(),
                    CompositionCatalogReadError::Invalid(reason) => reason,
                })
            })?
            .latest_for_work_item(work_item_id)
            .filter(|view| view.attempt_id == attempt_id)
            .ok_or_else(|| refuse_tracking("the selected attempt is no longer current"))
    };
    let view = read_view()?;
    let registration = store
        .inspect()?
        .registrations
        .into_iter()
        .find(|registration| registration.work_item_id == work_item_id);
    let receipt = composition_tracking_admission(
        &view,
        registration.as_ref(),
        composition_recovery_state(&view),
    )
    .map_err(refuse_tracking)?;
    let request = CoordinationRequest {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        request_id: composition_tracking_id(attempt_id),
        repository_id: receipt.repository_id.clone(),
        target_work_item_id: work_item_id.into(),
        target_generation: receipt.generation,
        intent: CoordinationIntent::WaitForDependency,
        state: CoordinationRequestState::Requested,
        reason: format!(
            "Recheck composition attempt {attempt_id} without stopping it or releasing protection"
        ),
    };
    store.record_composition_tracking(request, |registration| {
        let current = read_view()?;
        composition_tracking_admission(
            &current,
            Some(registration),
            composition_recovery_state(&current),
        )
        .map(|_| ())
        .map_err(refuse_tracking)
    })
}

fn composition_pause_matches_registration(
    view: &cockpit_verification::CompositionParentView,
    registration: &WorktreeRegistration,
) -> bool {
    let Some(index) = view
        .binding
        .participant_work_items
        .iter()
        .position(|id| id == &registration.work_item_id)
    else {
        return false;
    };
    registration
        .declaration
        .integration_responsibility
        .responsible_work_item_id
        == registration.work_item_id
        && view.binding.participant_heads.get(index) == Some(&registration.head)
        && view.binding.contract_digests.get(index) == Some(&registration.contract_digest)
        && view.binding.verifier.same_identity(&registration.runtime)
        && view
            .child_attempt
            .as_ref()
            .and_then(|attempt| attempt.supervisor_receipt.as_ref())
            .is_some_and(|receipt| {
                receipt.generation == registration.generation
                    && receipt.repository_id == registration.repository_id
            })
}

pub fn pause_unknown_composition(
    store: &CoordinationStore,
    work_item_id: &str,
    attempt_id: &str,
) -> Result<CoordinationRequest, CoordinationError> {
    let catalog = read_stable_composition_parent_catalog(store.root())
        .map_err(|error| CoordinationError::RecoveryRequired(error.to_string()))?;
    let view = catalog
        .latest_for_work_item(work_item_id)
        .filter(|view| view.attempt_id == attempt_id)
        .ok_or_else(|| {
            CoordinationError::RecoveryRequired(
                "the selected attempt is no longer current for this Work Item; recheck Outcome"
                    .into(),
            )
        })?;
    let validated_receipt = cockpit_verification::composition::stopped_unknown_composition_receipt(
        &catalog,
        &view,
        &store.root().join("compositions"),
    )
    .map_err(|reason| {
        CoordinationError::RecoveryRequired(
            composition_recovery_guidance(&view, Some(&reason), None, false).0,
        )
    })?;
    let state_dir = store.root().join("compositions");
    let pause_nonce = cockpit_verification::new_composition_run_nonce();
    let pause_lease = crate::composition_scope_store::CompositionScopeLease::begin(
        store,
        work_item_id,
        validated_receipt.generation,
        format!("pause-{pause_nonce}"),
        pause_nonce,
        view.binding.clone(),
        |occupied| {
            composition_supervision::scope_stop_verified(
                &catalog,
                occupied,
                Some(attempt_id),
                &state_dir,
            )
        },
    )?;
    let result = (|| {
        let fresh = read_stable_composition_parent_catalog(store.root())
            .map_err(|error| CoordinationError::RecoveryRequired(error.to_string()))?;
        let fresh_view = fresh
            .latest_for_work_item(work_item_id)
            .filter(|current| current.attempt_id == attempt_id)
            .ok_or_else(|| {
                CoordinationError::RecoveryRequired(
                    "a newer composition exists; inspect the owning Work Item Outcome".into(),
                )
            })?;
        let validated_receipt =
            cockpit_verification::composition::stopped_unknown_composition_receipt(
                &fresh,
                &fresh_view,
                &state_dir,
            )
            .map_err(CoordinationError::RecoveryRequired);
        coordination_confirmed_pause_rule::pause_after_exact_stop_receipt!(validated_receipt, receipt => store.record_confirmed_composition_pause(
            CoordinationRequest {
                schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
                request_id: composition_reconciliation_pause_id(&fresh_view.attempt_id),
                repository_id: receipt.repository_id.clone(),
                target_work_item_id: work_item_id.into(),
                target_generation: receipt.generation,
                intent: CoordinationIntent::RequestSafePause,
                state: CoordinationRequestState::SafelyPaused,
                reason: format!("Preserve unknown result for stopped composition attempt {}", fresh_view.attempt_id),
            },
            |registration| {
                if !coordination_confirmed_pause_rule::may_record_pause_for_current_owner!(
                    receipt.attempt_id == fresh_view.attempt_id,
                    composition_pause_matches_registration(&fresh_view, registration)
                ) {
                    return Err(CoordinationError::RecoveryRequired(
                        "the stopped attempt does not bind the current integration owner registration; recheck Outcome".into(),
                    ));
                }
                Ok(())
            },
        ))
    })();
    if let Err(error) = pause_lease.finish() {
        eprintln!("composition pause scope retained: {error}");
    }
    result
}

pub fn request_safe_pause(
    store: &CoordinationStore,
    request: CoordinationRequest,
) -> Result<CoordinationRequest, CoordinationError> {
    use crate::coordination_store::coordination_pause_request_rule::pause_request_intent_matches;

    if !pause_request_intent_matches!(request.intent, CoordinationRequest::SAFE_PAUSE_INTENT) {
        return Err(CoordinationError::RecoveryRequired(
            "request_safe_pause requires request_safe_pause intent".into(),
        ));
    }
    store.request_coordination(request)
}

pub fn acknowledge_pause(
    store: &CoordinationStore,
    request_id: &str,
    state: CoordinationRequestState,
) -> Result<CoordinationRequest, CoordinationError> {
    if !matches!(
        state,
        CoordinationRequestState::Acknowledged
            | CoordinationRequestState::SafelyPaused
            | CoordinationRequestState::Unavailable
            | CoordinationRequestState::Expired
    ) {
        return Err(CoordinationError::RecoveryRequired(
            "pause acknowledgement must be an explicit safe-boundary state".into(),
        ));
    }
    store.transition_request(request_id, state)
}

pub fn resume_and_re_evaluate(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
) -> Result<CollaborationAdmission, CoordinationError> {
    let projection = refresh_dependency_state(store, work_item_id, generation)?;
    let request_ids = projection
        .requests
        .iter()
        .filter(|request| {
            coordination_resume_rule::selected_for_resume!(
                request.target_work_item_id == work_item_id,
                request.target_generation == generation,
                request.state == CoordinationRequestState::SafelyPaused
            )
        })
        .map(|request| request.request_id.clone())
        .collect::<Vec<_>>();
    for request_id in request_ids {
        store.transition_request(&request_id, CoordinationRequestState::Resumed)?;
    }
    refresh_and_admit_collaboration_action(
        store,
        work_item_id,
        generation,
        CollaborationAction {
            kind: CollaborationActionKind::Verification,
            consumer_work_item_id: work_item_id.into(),
            outcomes: Vec::new(),
        },
    )
}

fn event_invalidates(event: &CoordinationEvent) -> bool {
    !matches!(
        event.kind,
        cockpit_protocol::CoordinationEventKind::OutcomePublished
    )
}

const CYCLE_MEMBER_BLOCKER: &str = "dependency_cycle:";
const UPSTREAM_CYCLE_BLOCKER: &str = "dependency_cycle_upstream:";

fn upstream_cycle_provider(blocker: &str) -> Option<&str> {
    blocker
        .strip_prefix(UPSTREAM_CYCLE_BLOCKER)?
        .split_once(':')
        .map(|(provider, _)| provider)
}

fn is_cycle_blocker(blocker: &str) -> bool {
    blocker.starts_with(CYCLE_MEMBER_BLOCKER) || upstream_cycle_provider(blocker).is_some()
}

fn project_dependency_cycles(projection: &mut CollaborationProjection) {
    let graph = find_cycles(&projection.registrations);
    for cycle in graph.cycles {
        let diagnostic = format!("{CYCLE_MEMBER_BLOCKER}{}", cycle.witness[0]);
        for member in cycle.members {
            projection
                .blockers
                .entry(member)
                .or_default()
                .push(diagnostic.clone());
        }
        projection.cycles.push(cycle.witness);
    }
    for affected in graph.upstream {
        projection
            .blockers
            .entry(affected.consumer)
            .or_default()
            .push(format!(
                "{UPSTREAM_CYCLE_BLOCKER}{}:{}",
                affected.direct_provider, affected.cycle_anchor
            ));
    }
}

#[cfg(test)]
mod dependency_cycle_tests;

#[cfg(all(test, unix))]
mod registered_worktree_file_tests;

#[cfg(test)]
mod outcome_publication_tests;

#[cfg(all(test, windows))]
mod registered_worktree_file_windows_tests {
    use super::*;

    struct CoarseTimestampOverride;

    impl CoarseTimestampOverride {
        fn set() -> Self {
            DIRECTORY_CHANGE_TOKEN_OVERRIDE.with(|token| {
                token.set(Some(DirectoryChangeToken([0; 4])));
            });
            Self
        }
    }

    impl Drop for CoarseTimestampOverride {
        fn drop(&mut self) {
            DIRECTORY_CHANGE_TOKEN_OVERRIDE.with(|token| token.set(None));
        }
    }

    #[test]
    fn opened_directory_handles_prevent_swap_back_even_without_timestamp_resolution() {
        let _coarse_timestamps = CoarseTimestampOverride::set();
        let root = tempfile::tempdir().expect("repository root");
        let outside = tempfile::tempdir().expect("outside directory");
        let active_path = root.path().join(".ai/work-items/active");
        fs::create_dir_all(&active_path).expect("active directory");
        let leaf = "WI-test.contract.json";
        fs::write(active_path.join(leaf), b"registered contract bytes").expect("contract");
        let moved_active = outside.path().join("active");
        let reference = ".ai/work-items/active/WI-test.contract.json";
        let mut rename_was_blocked = false;

        let result =
            open_registered_worktree_file_with_opener(root.path(), reference, |parent, leaf| {
                match fs::rename(&active_path, &moved_active) {
                    Err(error) => {
                        rename_was_blocked = true;
                        Err(error)
                    }
                    Ok(()) => {
                        let mut options = CapOpenOptions::new();
                        options.read(true).follow(FollowSymlinks::No);
                        let file = parent
                            .open_with(leaf, &options)
                            .expect("open Contract through the held directory handle")
                            .into_std();
                        fs::rename(&moved_active, &active_path)
                            .expect("restore moved directory before post-checks");
                        Ok(file)
                    }
                }
            });

        assert!(
            rename_was_blocked,
            "held directory handles must deny rename"
        );
        assert!(
            result.is_err(),
            "a blocked move must not admit the open attempt"
        );
        assert!(active_path.join(leaf).is_file());
        assert!(!moved_active.exists());
    }
}
