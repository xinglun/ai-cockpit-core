#[path = "coordination_acknowledge_rule.rs"]
mod coordination_acknowledge_rule;
#[path = "coordination_impact_binding_rule.rs"]
mod coordination_impact_binding_rule;
#[path = "coordination_pause_request_rule.rs"]
pub(crate) mod coordination_pause_request_rule;
#[path = "outcome_publication_binding_rule.rs"]
mod outcome_publication_binding_rule;

mod environment_drift_inspection;
mod logical_resource_retirement;
use environment_drift_inspection::EnvironmentDriftInspectionScope;
pub use logical_resource_retirement::LogicalResourceRetirementReceipt;

use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    COLLABORATION_SCHEMA_VERSION, CoordinationEvent, CoordinationRecovery, CoordinationRequest,
    CoordinationRequestState, EnvironmentDriftBinding, EnvironmentDriftRequest,
    EnvironmentObservation, ResourceReservation, RuntimeCapabilityBinding, WorktreeRegistration,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[path = "coordination_registration_route_rule.rs"]
mod coordination_registration_route_rule;

use coordination_registration_route_rule::registration_update_route;

#[path = "coordination_recovery_binding_rule.rs"]
mod coordination_recovery_binding_rule;

use coordination_recovery_binding_rule::exact_impact_recovery_binding;

#[path = "environment_drift_record_rule.rs"]
mod environment_drift_record_rule;

use environment_drift_record_rule::{
    environment_drift_history_matches, environment_drift_record_route,
    environment_drift_scope_allows_record,
};

#[path = "reservation_lifetime_rule.rs"]
mod reservation_lifetime_rule;

use reservation_lifetime_rule::{reservation_claim_route, reservation_release_writes};

#[cfg(test)]
std::thread_local! {
    pub(crate) static TEST_REGISTRATION_TOPOLOGY_ERROR_OBSERVER: std::cell::Cell<Option<fn(&str, &cockpit_git::GitError)>> =
        const { std::cell::Cell::new(None) };
    pub(crate) static TEST_REGISTRATION_FACT_OBSERVER: std::cell::Cell<Option<fn(&str)>> =
        const { std::cell::Cell::new(None) };
}

const LOCK_WAIT: Duration = Duration::from_millis(5);
const LOCK_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum CoordinationError {
    #[error(transparent)]
    Runtime(#[from] cockpit_protocol::RuntimeCapabilityError),
    #[error("coordination store I/O failed at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("coordination record at {path} is malformed: {reason}")]
    InvalidRecord { path: PathBuf, reason: String },
    #[error("coordination record identity already exists with different content: {0}")]
    DuplicateIdentity(String),
    #[error(
        "coordination record is stale for {work_item_id}: expected generation {expected}, got {actual}"
    )]
    StaleGeneration {
        work_item_id: String,
        expected: u64,
        actual: u64,
    },
    #[error("coordination resource is already owned: {0}")]
    ResourceConflict(String),
    #[error("coordination resource identity is invalid: {0}")]
    InvalidResource(String),
    #[error(
        "registration HEAD changed for {work_item_id}: refresh that Work Item registration with its current HEAD"
    )]
    RegistrationHeadChanged { work_item_id: String },
    #[error(
        "composition_scope_conflict: {subject} is held by {owning_work_item_id} attempt {owning_attempt_id}; inspect the owning Work Item Outcome; do not retry automatically"
    )]
    CompositionScopeConflict {
        subject: String,
        owning_work_item_id: String,
        owning_attempt_id: String,
        owning_worktree: String,
        deferred_retry_refusal: Option<cockpit_verification::composition::DeferredRetryRefusal>,
        human_action_required: bool,
    },
    #[error("coordination record requires recovery: {0}")]
    RecoveryRequired(String),
    #[error("coordination request transition is invalid: {from:?} -> {to:?}")]
    InvalidRequestTransition {
        from: CoordinationRequestState,
        to: CoordinationRequestState,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinationInspection {
    pub registrations: Vec<WorktreeRegistration>,
    pub events: Vec<CoordinationEvent>,
    pub reservations: Vec<ResourceReservation>,
    pub requests: Vec<CoordinationRequest>,
    pub recoveries: Vec<CoordinationRecovery>,
    pub unknowns: Vec<String>,
    pub(crate) stale_head_registrations: BTreeMap<String, WorktreeRegistration>,
}

#[path = "resource_quarantine_projection_rule.rs"]
mod resource_quarantine_projection_rule;

use resource_quarantine_projection_rule::resource_reservation_quarantine_projection;

pub(crate) const RESOURCE_STOP_EVIDENCE_REQUIRED: &str = "resource_stop_evidence_required";

impl CoordinationInspection {
    pub(crate) fn unresolved_resource_reservations(
        &self,
    ) -> impl Iterator<Item = (&ResourceReservation, Option<u64>)> {
        let registrations: BTreeMap<_, _> = if self.reservations.is_empty() {
            BTreeMap::new()
        } else {
            self.registrations
                .iter()
                .map(|entry| (entry.work_item_id.as_str(), entry))
                .collect()
        };
        self.reservations.iter().filter_map(move |reservation| {
            let registration = registrations.get(reservation.work_item_id.as_str());
            let (current_generation, quarantined) = resource_reservation_quarantine_projection!(
                registration.is_some_and(|entry| entry.repository_id == reservation.repository_id),
                registration.map(|entry| entry.generation),
                reservation.generation
            );
            quarantined.then_some((reservation, current_generation))
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryReport {
    pub unknowns: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReservationTerminalState {
    Released,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReleasedReservation {
    state: ReservationTerminalState,
    reservation: ResourceReservation,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ReservationRecord {
    Live(ResourceReservation),
    Released(ReleasedReservation),
}

impl ReservationRecord {
    fn reservation(&self) -> &ResourceReservation {
        match self {
            Self::Live(reservation) => reservation,
            Self::Released(released) => &released.reservation,
        }
    }

    fn into_live(self) -> Option<ResourceReservation> {
        match self {
            Self::Live(reservation) => Some(reservation),
            Self::Released(_) => None,
        }
    }
}

struct ObservedEventEvidence {
    digests: BTreeMap<String, Digest>,
    bytes: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct CoordinationStore {
    root: PathBuf,
    common_dir: PathBuf,
    runtime: RuntimeCapabilityBinding,
}

pub(crate) struct LockedCoordination<'a> {
    store: &'a CoordinationStore,
}

pub(crate) const COMPOSITION_RECONCILIATION_PAUSE_PREFIX: &str = "composition-reconciliation-";
pub(crate) const COMPOSITION_TRACKING_PREFIX: &str = "composition-tracking-";

impl LockedCoordination<'_> {
    pub(crate) fn store(&self) -> &CoordinationStore {
        self.store
    }

    pub(crate) fn record_environment_drift(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<Option<CoordinationEvent>, CoordinationError> {
        self.store.record_environment_drift_under_lock(request)
    }

    pub(crate) fn record_composition_provider_drift(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<Option<CoordinationEvent>, CoordinationError> {
        self.store.record_environment_drift_with_scope(
            request,
            EnvironmentDriftInspectionScope::LockedCompositionProvider,
        )
    }

    pub(crate) fn composition_provider_drift_pending(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<bool, CoordinationError> {
        self.store.environment_drift_pending_with_scope(
            request,
            EnvironmentDriftInspectionScope::LockedCompositionProvider,
        )
    }
}

impl CoordinationStore {
    pub fn open(
        repository: &GitRepository,
        runtime: RuntimeCapabilityBinding,
    ) -> Result<Self, CoordinationError> {
        let store = Self::open_read_only(repository, runtime)?;
        for directory in [
            "registrations",
            "registration-history",
            "events",
            "reservations",
            "requests",
            "recoveries",
        ] {
            fs::create_dir_all(store.root.join(directory)).map_err(|source| {
                CoordinationError::Io {
                    path: store.root.join(directory),
                    source,
                }
            })?;
        }
        Ok(store)
    }

    pub fn open_read_only(
        repository: &GitRepository,
        runtime: RuntimeCapabilityBinding,
    ) -> Result<Self, CoordinationError> {
        runtime.validate_candidate()?;
        let topology = repository
            .topology()
            .map_err(|source| CoordinationError::Io {
                path: repository.root().to_path_buf(),
                source: std::io::Error::other(source.to_string()),
            })?;
        let root = topology.common_dir.join(".ai-cockpit/coordination/v1");
        Ok(Self {
            root,
            common_dir: topology.common_dir,
            runtime,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn git_common_dir(&self) -> &Path {
        &self.common_dir
    }

    pub fn registration_path(&self, work_item_id: &str) -> PathBuf {
        self.root
            .join("registrations")
            .join(format!("{work_item_id}.json"))
    }

    pub(crate) fn read_composition_scope_registration(
        &self,
        work_item_id: &str,
    ) -> Result<WorktreeRegistration, CoordinationError> {
        if !valid_component(work_item_id) {
            return Err(CoordinationError::RecoveryRequired(
                "invalid composition scope participant".into(),
            ));
        }
        let registration: WorktreeRegistration =
            self.read_json(&self.registration_path(work_item_id))?;
        validate_registration(&registration)?;
        Ok(registration)
    }

    pub(crate) fn read_validated_publication_registration(
        &self,
        work_item_id: &str,
    ) -> Result<WorktreeRegistration, CoordinationError> {
        let registration = self.read_composition_scope_registration(work_item_id)?;
        if registration.work_item_id != work_item_id
            || !registration.runtime.same_identity(&self.runtime)
        {
            return Err(CoordinationError::RecoveryRequired(
                "registered publication Work Item or Runtime identity changed".into(),
            ));
        }
        self.validate_registration_facts(&registration)?;
        Ok(registration)
    }

    pub fn register(
        &self,
        registration: WorktreeRegistration,
    ) -> Result<WorktreeRegistration, CoordinationError> {
        self.register_with_contract_reader(registration, |root, reference| {
            crate::registered_worktree_evidence::read_registered_worktree_file(root, reference)
        })
    }

    fn register_with_contract_reader<F>(
        &self,
        mut registration: WorktreeRegistration,
        mut read_contract: F,
    ) -> Result<WorktreeRegistration, CoordinationError>
    where
        F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
    {
        self.runtime.validate_candidate()?;
        validate_registration(&registration)?;
        if !registration.runtime.same_identity(&self.runtime) {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::IdentityMismatch,
            ));
        }
        self.validate_registration_facts_with_contract_reader(&registration, &mut read_contract)?;
        registration.environment = Some(self.observe_registration_environment(&registration)?);
        self.with_lock(|| {
            registration.environment = Some(self.observe_registration_environment(&registration)?);
            let path = self.registration_path(&registration.work_item_id);
            let mut identity_changed = false;
            let mut environment_drift_generation = None;
            let mut invalidated_outcome_ids = BTreeSet::new();
            if path.exists() {
                let existing: WorktreeRegistration = self.read_json(&path)?;
                let (replay, advance) = registration_update_route!(
                    existing == registration,
                    existing.generation,
                    registration.generation
                );
                if replay {
                    self.persist_registration_snapshot(&registration)?;
                    return Ok(existing);
                }
                if !advance {
                    return Err(CoordinationError::StaleGeneration {
                        work_item_id: registration.work_item_id.clone(),
                        expected: existing.generation,
                        actual: registration.generation,
                    });
                }
                identity_changed = existing.head != registration.head
                    || existing.branch != registration.branch
                    || existing.contract_digest != registration.contract_digest
                    || existing.declaration != registration.declaration;
                match (&existing.environment, &registration.environment) {
                    (Some(previous), Some(current))
                        if previous.environment_digest != current.environment_digest =>
                    {
                        environment_drift_generation = Some(existing.generation);
                    }
                    (None, Some(_)) | (Some(_), None) | (None, None) => {
                        identity_changed = true;
                    }
                    (Some(_), Some(_)) => {}
                }
                if identity_changed {
                    invalidated_outcome_ids.extend(
                        existing
                            .declaration
                            .provided_outcomes
                            .iter()
                            .map(|outcome| outcome.outcome_id.clone()),
                    );
                    invalidated_outcome_ids.extend(
                        registration
                            .declaration
                            .provided_outcomes
                            .iter()
                            .map(|outcome| outcome.outcome_id.clone()),
                    );
                }
            }
            if let Some(provider_generation) = environment_drift_generation {
                let request = EnvironmentDriftRequest {
                    schema_version: COLLABORATION_SCHEMA_VERSION,
                    work_item_id: registration.work_item_id.clone(),
                    expected_generation: provider_generation,
                };
                if let Some(event) = self.record_environment_drift_under_lock(&request)?
                    && let Some(binding) = event.environment_change
                {
                    registration.environment = Some(EnvironmentObservation {
                        schema_version: COLLABORATION_SCHEMA_VERSION,
                        environment_digest: binding.current_environment_digest,
                        observed_inputs: binding.observed_inputs,
                    });
                }
                registration.environment =
                    Some(self.observe_registration_environment(&registration)?);
            }
            if identity_changed {
                let event = CoordinationEvent {
                    schema_version: COLLABORATION_SCHEMA_VERSION,
                    event_id: format!(
                        "auto-impact-{}-{}",
                        registration.work_item_id, registration.generation
                    ),
                    repository_id: registration.repository_id.clone(),
                    work_item_id: registration.work_item_id.clone(),
                    generation: registration.generation,
                    kind: cockpit_protocol::CoordinationEventKind::Impact,
                    source: "registration-identity-changed".into(),
                    evidence_refs: Vec::new(),
                    evidence_digests: BTreeMap::new(),
                    outcome_ids: invalidated_outcome_ids.into_iter().collect(),
                    environment_change: None,
                };
                let event_path = self
                    .root
                    .join("events")
                    .join(format!("{}.json", event.event_id));
                if event_path.exists() {
                    let existing: CoordinationEvent = self.read_json(&event_path)?;
                    if existing != event {
                        return Err(CoordinationError::DuplicateIdentity(event.event_id));
                    }
                } else {
                    self.atomic_write(&event_path, &event)?;
                }
            }
            self.persist_registration_snapshot(&registration)?;
            self.atomic_write(&path, &registration)?;
            Ok(registration)
        })
    }

    pub fn publish_event(
        &self,
        event: CoordinationEvent,
    ) -> Result<CoordinationEvent, CoordinationError> {
        if event.environment_change.is_some() {
            return Err(CoordinationError::RecoveryRequired(
                "environment drift events must use the Runtime observation entry point".into(),
            ));
        }
        if event.kind == cockpit_protocol::CoordinationEventKind::OutcomePublished {
            return Err(CoordinationError::RecoveryRequired(
                "OutcomePublished events must use the typed publish_outcome entry point".into(),
            ));
        }
        self.publish_event_internal(event)
    }

    pub fn record_environment_drift(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<Option<CoordinationEvent>, CoordinationError> {
        self.runtime.validate_candidate()?;
        request.validate()?;
        if !self.runtime.supports_environment_drift() {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability,
            ));
        }
        self.with_lock(|| self.record_environment_drift_under_lock(request))
    }

    pub fn environment_drift_pending(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<bool, CoordinationError> {
        self.environment_drift_pending_with_scope(
            request,
            EnvironmentDriftInspectionScope::Complete,
        )
    }

    fn environment_drift_pending_with_scope(
        &self,
        request: &EnvironmentDriftRequest,
        scope: EnvironmentDriftInspectionScope,
    ) -> Result<bool, CoordinationError> {
        self.runtime.validate_candidate()?;
        request.validate()?;
        if !self.runtime.supports_environment_drift() {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability,
            ));
        }
        let inspection = self.inspect_environment_drift(request, scope)?;
        let registration = inspection.registration.as_ref().ok_or_else(|| {
            CoordinationError::RecoveryRequired(format!(
                "environment provider registration is missing for {}",
                request.work_item_id
            ))
        })?;
        if registration.generation != request.expected_generation {
            return Err(CoordinationError::StaleGeneration {
                work_item_id: request.work_item_id.clone(),
                expected: registration.generation,
                actual: request.expected_generation,
            });
        }
        if !registration.runtime.supports_environment_drift() {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability,
            ));
        }
        let observed = self.observe_registration_environment(registration)?;
        let previous = inspection
            .events
            .iter()
            .filter_map(|event| {
                event
                    .environment_change
                    .as_ref()
                    .map(|binding| (event, binding))
            })
            .filter(|(event, binding)| {
                environment_drift_history_matches!(
                    binding.repository_id == registration.repository_id,
                    binding.provider_generation == registration.generation,
                    event.work_item_id == registration.work_item_id
                )
            })
            .max_by_key(|(_, binding)| binding.sequence)
            .map(|(_, binding)| binding.current_environment_digest.clone())
            .or_else(|| {
                registration
                    .environment
                    .as_ref()
                    .map(|baseline| baseline.environment_digest.clone())
            })
            .ok_or_else(|| {
                CoordinationError::RecoveryRequired(format!(
                    "environment baseline is missing for {} generation {}",
                    registration.work_item_id, registration.generation
                ))
            })?;
        Ok(previous != observed.environment_digest)
    }

    fn record_environment_drift_under_lock(
        &self,
        request: &EnvironmentDriftRequest,
    ) -> Result<Option<CoordinationEvent>, CoordinationError> {
        self.record_environment_drift_with_scope(request, EnvironmentDriftInspectionScope::Complete)
    }

    fn record_environment_drift_with_scope(
        &self,
        request: &EnvironmentDriftRequest,
        scope: EnvironmentDriftInspectionScope,
    ) -> Result<Option<CoordinationEvent>, CoordinationError> {
        self.runtime.validate_candidate()?;
        request.validate()?;
        if !self.runtime.supports_environment_drift() {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability,
            ));
        }
        let registration_path = self.registration_path(&request.work_item_id);
        let exact_locked_registration = matches!(
            scope,
            EnvironmentDriftInspectionScope::LockedCompositionProvider
        );
        let registration: WorktreeRegistration = if exact_locked_registration {
            self.read_inspected_registration(&registration_path)?
        } else {
            self.read_json(&registration_path)?
        };
        self.validate_registration_facts(&registration)?;
        if registration.generation != request.expected_generation {
            return Err(CoordinationError::StaleGeneration {
                work_item_id: request.work_item_id.clone(),
                expected: registration.generation,
                actual: request.expected_generation,
            });
        }
        if !registration.runtime.supports_environment_drift() {
            return Err(CoordinationError::Runtime(
                cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability,
            ));
        }
        let observed = self.observe_registration_environment(&registration)?;
        let inspection = self.inspect_environment_drift(request, scope)?;
        if !environment_drift_scope_allows_record!(
            exact_locked_registration,
            inspection.registration.as_ref() == Some(&registration)
        ) {
            return Err(CoordinationError::RecoveryRequired(format!(
                "composition provider registration changed during drift inspection for {}",
                request.work_item_id
            )));
        }
        let previous = inspection
            .events
            .iter()
            .filter_map(|event| {
                event
                    .environment_change
                    .as_ref()
                    .map(|binding| (event, binding))
            })
            .filter(|(event, binding)| {
                environment_drift_history_matches!(
                    binding.repository_id == registration.repository_id,
                    binding.provider_generation == registration.generation,
                    event.work_item_id == registration.work_item_id
                )
            })
            .max_by_key(|(_, binding)| binding.sequence);
        let (previous_digest, previous_event_id, sequence) = match previous {
            Some((event, binding)) => (
                binding.current_environment_digest.clone(),
                Some(event.event_id.clone()),
                binding.sequence.checked_add(1).ok_or_else(|| {
                    CoordinationError::RecoveryRequired(
                        "environment drift sequence exhausted".into(),
                    )
                })?,
            ),
            None => {
                let baseline = registration.environment.as_ref().ok_or_else(|| {
                    CoordinationError::RecoveryRequired(format!(
                        "environment baseline is missing for {} generation {}",
                        registration.work_item_id, registration.generation
                    ))
                })?;
                (baseline.environment_digest.clone(), None, 1)
            }
        };
        let (append, replay) = environment_drift_record_route!(
            previous_digest == observed.environment_digest,
            previous.is_some()
        );
        if !append {
            return Ok(if replay {
                previous.map(|(event, _)| event.clone())
            } else {
                None
            });
        }
        let affected_outcome_ids = registration
            .declaration
            .provided_outcomes
            .iter()
            .map(|outcome| outcome.outcome_id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let event_id = format!(
            "environment-drift-{}-{}-{sequence}",
            registration.work_item_id, registration.generation
        );
        let binding = EnvironmentDriftBinding {
            schema_version: COLLABORATION_SCHEMA_VERSION,
            repository_id: registration.repository_id.clone(),
            common_directory_id: Digest::sha256_bytes(self.common_dir.to_string_lossy().as_bytes()),
            provider_generation: registration.generation,
            sequence,
            previous_event_id,
            previous_environment_digest: previous_digest,
            current_environment_digest: observed.environment_digest,
            observed_inputs: observed.observed_inputs,
            affected_outcome_ids: affected_outcome_ids.clone(),
            event_id: event_id.clone(),
        };
        let event = CoordinationEvent {
            schema_version: COLLABORATION_SCHEMA_VERSION,
            event_id,
            repository_id: registration.repository_id.clone(),
            work_item_id: registration.work_item_id.clone(),
            generation: registration.generation,
            kind: cockpit_protocol::CoordinationEventKind::ExecutionChanged,
            source: "runtime-observed-environment-drift".into(),
            evidence_refs: Vec::new(),
            evidence_digests: BTreeMap::new(),
            outcome_ids: affected_outcome_ids,
            environment_change: Some(binding),
        };
        validate_event(&event)?;
        self.append_event_under_lock(event).map(Some)
    }

    pub(crate) fn publish_validated_outcome_event<F>(
        &self,
        mut event: CoordinationEvent,
        validate_publication: F,
    ) -> Result<CoordinationEvent, CoordinationError>
    where
        F: FnOnce(
            &CoordinationEvent,
            &CoordinationInspection,
            &WorktreeRegistration,
            &BTreeMap<String, Vec<u8>>,
        ) -> Result<(), CoordinationError>,
    {
        if event.kind != cockpit_protocol::CoordinationEventKind::OutcomePublished {
            return Err(CoordinationError::RecoveryRequired(
                "typed Outcome publication accepts only OutcomePublished events".into(),
            ));
        }
        self.runtime.validate_candidate()?;
        validate_event(&event)?;
        self.with_lock(|| {
            let inspection = self.inspect()?;
            if !inspection.unknowns.is_empty() {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "cannot publish an outcome while coordination facts are unknown: {}",
                    inspection.unknowns.join(", ")
                )));
            }
            let registration = inspection
                .registrations
                .iter()
                .find(|registration| registration.work_item_id == event.work_item_id)
                .ok_or_else(|| {
                    CoordinationError::RecoveryRequired(format!(
                        "outcome publisher requires a current registration for {}",
                        event.work_item_id
                    ))
                })?;
            use outcome_publication_binding_rule::{OutcomeProviderBinding, outcome_provider_binding};
            match outcome_provider_binding!(
                registration.repository_id == event.repository_id,
                registration.generation == event.generation
            ) {
                OutcomeProviderBinding::Exact => {}
                OutcomeProviderBinding::ForeignRepository => {
                    return Err(CoordinationError::RecoveryRequired(
                        "event repository identity differs from registration".into(),
                    ));
                }
                OutcomeProviderBinding::StaleGeneration => {
                    return Err(CoordinationError::StaleGeneration {
                        work_item_id: event.work_item_id.clone(),
                        expected: registration.generation,
                        actual: event.generation,
                    });
                }
            }
            let receipt = format!(
                ".ai/evidence/{}.verification.json",
                registration.work_item_id
            );
            let read = event
                .evidence_refs
                .contains(&receipt)
                .then(|| {
                    crate::lifecycle_lock_guard::PublicationRead::hold(
                        Path::new(&registration.worktree_path),
                        &registration.work_item_id,
                    )
                })
                .transpose()
                .map_err(|error| {
                    let reason = match &error {
                        crate::ObserverError::State { message, .. }
                            if message == "verification_publication_busy" =>
                        {
                            format!(
                                "{error}. After the current operation releases the lock, retry Outcome publication with the same Work Item, generation, and Outcome ID."
                            )
                        }
                        _ => error.to_string(),
                    };
                    CoordinationError::RecoveryRequired(reason)
                })?;
            let observed = self.observed_event_evidence_bytes(&event, registration)?;
            if event.evidence_digests != observed.digests {
                return Err(CoordinationError::RecoveryRequired(
                    "event evidence digest does not match current file bytes".into(),
                ));
            }
            event.evidence_digests = observed.digests;
            validate_publication(&event, &inspection, registration, &observed.bytes)?;
            if let Some(view) = &read {
                view.require_current()
                    .map_err(|error| CoordinationError::RecoveryRequired(error.to_string()))?;
            }
            self.append_event_under_lock(event)
        })
    }

    fn publish_event_internal(
        &self,
        mut event: CoordinationEvent,
    ) -> Result<CoordinationEvent, CoordinationError> {
        self.runtime.validate_candidate()?;
        validate_event(&event)?;
        self.with_lock(|| {
            let registration_path = self.registration_path(&event.work_item_id);
            let registration: WorktreeRegistration = self.read_json(&registration_path)?;
            self.validate_registration_facts(&registration)?;
            let repository_matches = registration.repository_id == event.repository_id;
            if !repository_matches {
                return Err(CoordinationError::RecoveryRequired(
                    "event repository identity differs from registration".into(),
                ));
            }
            let current_generation = registration.generation == event.generation;
            if !current_generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: event.work_item_id.clone(),
                    expected: registration.generation,
                    actual: event.generation,
                });
            }
            let observed_digests = self.observed_event_evidence_digests(&event, &registration)?;
            let digest_not_supplied = event.evidence_digests.is_empty();
            let digests_match = || event.evidence_digests == observed_digests;
            let admitted = if event.kind == CoordinationEvent::REPORTED_IMPACT_KIND {
                use coordination_impact_binding_rule::may_record_bound_impact;
                may_record_bound_impact!(
                    repository_matches,
                    current_generation,
                    digest_not_supplied,
                    digests_match()
                )
            } else {
                digest_not_supplied || digests_match()
            };
            if !admitted {
                return Err(CoordinationError::RecoveryRequired(
                    "event evidence digest does not match current file bytes".into(),
                ));
            }
            event.evidence_digests = observed_digests;
            self.append_event_under_lock(event)
        })
    }

    fn append_event_under_lock(
        &self,
        event: CoordinationEvent,
    ) -> Result<CoordinationEvent, CoordinationError> {
        let path = self
            .root
            .join("events")
            .join(format!("{}.json", event.event_id));
        if path.exists() {
            let existing: CoordinationEvent = self.read_json(&path)?;
            if existing == event {
                return Ok(existing);
            }
            return Err(CoordinationError::DuplicateIdentity(event.event_id.clone()));
        }
        self.atomic_write(&path, &event)?;
        Ok(event)
    }

    pub(crate) fn reserve_resources_with_admission(
        &self,
        reservation: ResourceReservation,
        admit: impl FnOnce(
            &LockedCoordination<'_>,
            &WorktreeRegistration,
            &ResourceReservation,
            &[ResourceReservation],
        ) -> Result<(), CoordinationError>,
    ) -> Result<ResourceReservation, CoordinationError> {
        self.runtime.validate_candidate()?;
        validate_reservation(&reservation)?;
        self.with_locked_coordination(|locked| {
            let registration: WorktreeRegistration =
                self.read_json(&self.registration_path(&reservation.work_item_id))?;
            self.validate_registration_facts(&registration)?;
            if registration.repository_id != reservation.repository_id {
                return Err(CoordinationError::RecoveryRequired(
                    "reservation repository identity differs from registration".into(),
                ));
            }
            if registration.generation != reservation.generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: reservation.work_item_id.clone(),
                    expected: registration.generation,
                    actual: reservation.generation,
                });
            }
            let path = self
                .root
                .join("reservations")
                .join(format!("{}.json", reservation.reservation_id));
            let existing_record = match fs::symlink_metadata(&path) {
                Ok(_) => Some(self.read_reservation_record(&path)?),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(source) => return Err(CoordinationError::Io { path, source }),
            };
            let has_record = existing_record.is_some();
            let exact_live_replay = matches!(
                &existing_record,
                Some(ReservationRecord::Live(value)) if *value == reservation
            );
            let (can_create, can_replay) = reservation_claim_route!(has_record, exact_live_replay);
            if can_replay {
                return Ok(reservation);
            }
            if !can_create {
                return Err(CoordinationError::DuplicateIdentity(
                    reservation.reservation_id.clone(),
                ));
            }
            self.require_unmarked_logical_claims(&reservation)?;
            let existing = self.read_reservations()?;
            admit(locked, &registration, &reservation, &existing)?;
            self.atomic_write(&path, &reservation)?;
            Ok(reservation)
        })
    }

    pub(crate) fn release_resources_with_admission(
        &self,
        reservation_id: &str,
        work_item_id: &str,
        generation: u64,
        admit: impl FnOnce(&LockedCoordination<'_>) -> Result<(), CoordinationError>,
    ) -> Result<(), CoordinationError> {
        self.runtime.validate_candidate()?;
        if !valid_component(reservation_id) || !valid_component(work_item_id) || generation == 0 {
            return Err(CoordinationError::RecoveryRequired(
                "invalid resource release identity".into(),
            ));
        }
        self.with_locked_coordination(|locked| {
            let path = self
                .root
                .join("reservations")
                .join(format!("{reservation_id}.json"));
            let record = self.read_reservation_record(&path)?;
            let reservation = record.reservation();
            let registration: WorktreeRegistration =
                self.read_json(&self.registration_path(work_item_id))?;
            self.validate_registration_facts(&registration)?;
            let current_exact_binding = registration.generation == generation
                && reservation.repository_id == registration.repository_id
                && reservation.work_item_id == work_item_id
                && reservation.generation == generation;
            if !current_exact_binding {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: work_item_id.into(),
                    expected: registration.generation,
                    actual: generation,
                });
            }
            let authorization = admit(locked);
            let is_live = matches!(&record, ReservationRecord::Live(_));
            let record_release =
                reservation_release_writes!(current_exact_binding, authorization.is_ok(), is_live);
            authorization?;
            if record_release && let ReservationRecord::Live(reservation) = record {
                self.atomic_write(
                    &path,
                    &ReleasedReservation {
                        state: ReservationTerminalState::Released,
                        reservation,
                    },
                )?;
            }
            Ok(())
        })
    }

    pub fn request_coordination(
        &self,
        request: CoordinationRequest,
    ) -> Result<CoordinationRequest, CoordinationError> {
        use coordination_pause_request_rule::{PauseRequestEntry, pause_request_entry};
        match pause_request_entry!(
            request.state == CoordinationRequest::INITIAL_STATE,
            request
                .request_id
                .starts_with(COMPOSITION_RECONCILIATION_PAUSE_PREFIX),
            request.request_id.starts_with(COMPOSITION_TRACKING_PREFIX)
        ) {
            PauseRequestEntry::Ordinary => {}
            PauseRequestEntry::InvalidInitialState => {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination requests must start in Requested state".into(),
                ));
            }
            PauseRequestEntry::ReconciliationOnly => {
                return Err(CoordinationError::RecoveryRequired(
                    "composition reconciliation pauses require verified stop evidence".into(),
                ));
            }
            PauseRequestEntry::TrackingOnly => {
                return Err(CoordinationError::RecoveryRequired(
                    "composition tracking requires a bound pending attempt".into(),
                ));
            }
        }
        self.write_coordination_request(request, |_| Ok(()))
    }

    pub(crate) fn record_confirmed_composition_pause(
        &self,
        request: CoordinationRequest,
        validate: impl FnOnce(&WorktreeRegistration) -> Result<(), CoordinationError>,
    ) -> Result<CoordinationRequest, CoordinationError> {
        if request.state != CoordinationRequestState::SafelyPaused
            || request.intent != cockpit_protocol::CoordinationIntent::RequestSafePause
            || !request
                .request_id
                .starts_with(COMPOSITION_RECONCILIATION_PAUSE_PREFIX)
        {
            return Err(CoordinationError::RecoveryRequired(
                "invalid confirmed composition pause record".into(),
            ));
        }
        self.write_coordination_request(request, validate)
    }

    pub(crate) fn record_composition_tracking(
        &self,
        request: CoordinationRequest,
        validate: impl FnOnce(&WorktreeRegistration) -> Result<(), CoordinationError>,
    ) -> Result<CoordinationRequest, CoordinationError> {
        if request.state != CoordinationRequestState::Requested
            || request.intent != cockpit_protocol::CoordinationIntent::WaitForDependency
            || !request.request_id.starts_with(COMPOSITION_TRACKING_PREFIX)
        {
            return Err(CoordinationError::RecoveryRequired(
                "invalid composition tracking record".into(),
            ));
        }
        self.write_coordination_request(request, validate)
    }

    fn write_coordination_request(
        &self,
        request: CoordinationRequest,
        validate: impl FnOnce(&WorktreeRegistration) -> Result<(), CoordinationError>,
    ) -> Result<CoordinationRequest, CoordinationError> {
        self.runtime.validate_candidate()?;
        if request.schema_version != COLLABORATION_SCHEMA_VERSION {
            return Err(CoordinationError::RecoveryRequired(
                "unsupported coordination request schema".into(),
            ));
        }
        if !valid_component(&request.request_id)
            || !valid_component(&request.target_work_item_id)
            || request.target_generation == 0
        {
            return Err(CoordinationError::RecoveryRequired(
                "invalid coordination request identity".into(),
            ));
        }
        self.with_lock(|| {
            let registration_path = self.registration_path(&request.target_work_item_id);
            let registration: WorktreeRegistration = self.read_json(&registration_path)?;
            if registration.work_item_id != request.target_work_item_id {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination request target differs from registration identity".into(),
                ));
            }
            self.validate_registration_facts(&registration)?;
            if registration.repository_id != request.repository_id {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination request repository identity differs from registration".into(),
                ));
            }
            if registration.generation != request.target_generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: request.target_work_item_id.clone(),
                    expected: registration.generation,
                    actual: request.target_generation,
                });
            }
            validate(&registration)?;
            let path = self
                .root
                .join("requests")
                .join(format!("{}.json", request.request_id));
            if path.exists() {
                let existing: CoordinationRequest = self.read_json(&path)?;
                if existing == request {
                    return Ok(existing);
                }
                return Err(CoordinationError::DuplicateIdentity(
                    request.request_id.clone(),
                ));
            }
            self.atomic_write(&path, &request)?;
            Ok(request)
        })
    }

    pub fn transition_request(
        &self,
        request_id: &str,
        state: CoordinationRequestState,
    ) -> Result<CoordinationRequest, CoordinationError> {
        self.runtime.validate_candidate()?;
        if request_id.starts_with(COMPOSITION_TRACKING_PREFIX) {
            return Err(CoordinationError::RecoveryRequired(
                "composition tracking is observational; read Outcome for its current disposition"
                    .into(),
            ));
        }
        if !valid_component(request_id) {
            return Err(CoordinationError::RecoveryRequired(
                "invalid coordination request identity".into(),
            ));
        }
        self.with_lock(|| {
            let path = self
                .root
                .join("requests")
                .join(format!("{request_id}.json"));
            let mut request: CoordinationRequest = self.read_json(&path)?;
            let request_matches = request.request_id == request_id;
            if !request_matches {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination request ID differs from stored record identity".into(),
                ));
            }
            if !valid_component(&request.target_work_item_id) {
                return Err(CoordinationError::RecoveryRequired(
                    "invalid coordination request target identity".into(),
                ));
            }
            let registration: WorktreeRegistration =
                self.read_json(&self.registration_path(&request.target_work_item_id))?;
            let target_matches = registration.work_item_id == request.target_work_item_id;
            if !target_matches {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination request target differs from registration identity".into(),
                ));
            }
            self.validate_registration_facts(&registration)?;
            let repository_matches = registration.repository_id == request.repository_id;
            if !repository_matches {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination request repository identity differs from registration".into(),
                ));
            }
            let current_generation = registration.generation == request.target_generation;
            if !current_generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: request.target_work_item_id.clone(),
                    expected: registration.generation,
                    actual: request.target_generation,
                });
            }
            let allowed = if state == CoordinationRequestState::Acknowledged {
                use coordination_acknowledge_rule::may_acknowledge_current_request;
                may_acknowledge_current_request!(
                    request_matches,
                    target_matches,
                    repository_matches,
                    current_generation,
                    request.state == CoordinationRequestState::Requested
                )
            } else {
                valid_request_transition(request.state, state)
            };
            if !allowed {
                return Err(CoordinationError::InvalidRequestTransition {
                    from: request.state,
                    to: state,
                });
            }
            request.state = state;
            self.atomic_write(&path, &request)?;
            Ok(request)
        })
    }

    pub fn recover_event(
        &self,
        event_id: &str,
        consumer_work_item_id: &str,
        consumer_generation: u64,
    ) -> Result<CoordinationRecovery, CoordinationError> {
        self.runtime.validate_candidate()?;
        if !valid_component(event_id)
            || !valid_component(consumer_work_item_id)
            || consumer_generation == 0
        {
            return Err(CoordinationError::RecoveryRequired(
                "invalid recovery consumption identity".into(),
            ));
        }
        self.with_lock(|| {
            let event_path = self.root.join("events").join(format!("{event_id}.json"));
            let event: CoordinationEvent = self.read_json(&event_path)?;
            validate_event(&event)?;
            if event.event_id != event_id {
                return Err(CoordinationError::RecoveryRequired(
                    "recovery event filename does not match its stored identity".into(),
                ));
            }
            let provider_registration: WorktreeRegistration =
                self.read_json(&self.registration_path(&event.work_item_id))?;
            self.validate_registration_facts(&provider_registration)?;
            if provider_registration.generation < event.generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: event.work_item_id.clone(),
                    expected: provider_registration.generation,
                    actual: event.generation,
                });
            }
            if event.kind == cockpit_protocol::CoordinationEventKind::OutcomePublished {
                return Err(CoordinationError::RecoveryRequired(
                    "published outcomes do not require invalidation recovery".into(),
                ));
            }
            let consumer_registration: WorktreeRegistration =
                self.read_json(&self.registration_path(consumer_work_item_id))?;
            self.validate_registration_facts(&consumer_registration)?;
            if consumer_registration.generation != consumer_generation {
                return Err(CoordinationError::StaleGeneration {
                    work_item_id: consumer_work_item_id.into(),
                    expected: consumer_registration.generation,
                    actual: consumer_generation,
                });
            }
            if !exact_impact_recovery_binding!(
                event.event_id == event_id,
                provider_registration.work_item_id == event.work_item_id,
                consumer_registration.work_item_id == consumer_work_item_id,
                provider_registration.repository_id == event.repository_id,
                consumer_registration.repository_id == event.repository_id,
                provider_registration.generation >= event.generation,
                consumer_registration.generation == consumer_generation
            ) {
                return Err(CoordinationError::RecoveryRequired(
                    "recovery event does not bind the exact provider, consumer, and repository identities".into(),
                ));
            }
            self.validate_event_facts(&event, &provider_registration)?;
            if let Some(binding) = &event.environment_change {
                let current = self.observe_registration_environment(&provider_registration)?;
                if current.environment_digest != binding.current_environment_digest {
                    return Err(CoordinationError::RecoveryRequired(format!(
                        "provider environment changed after event {}: recovery requires a fresh matching observation",
                        event.event_id
                    )));
                }
            }
            let consumption_id =
                format!("recovery-{event_id}-{consumer_work_item_id}-{consumer_generation}");
            let recovery = CoordinationRecovery {
                schema_version: COLLABORATION_SCHEMA_VERSION,
                consumption_id: consumption_id.clone(),
                repository_id: event.repository_id,
                event_id: event.event_id,
                provider_work_item_id: event.work_item_id,
                provider_generation: event.generation,
                current_provider_generation: Some(provider_registration.generation),
                current_provider_head: Some(provider_registration.head),
                current_provider_contract_digest: Some(provider_registration.contract_digest),
                consumer_work_item_id: consumer_work_item_id.into(),
                consumer_generation,
            };
            let path = self
                .root
                .join("recoveries")
                .join(format!("{consumption_id}.json"));
            if path.exists() {
                let existing: CoordinationRecovery = self.read_json(&path)?;
                if existing == recovery {
                    return Ok(existing);
                }
                return Err(CoordinationError::DuplicateIdentity(consumption_id));
            }
            self.atomic_write(&path, &recovery)?;
            Ok(recovery)
        })
    }

    pub fn inspect(&self) -> Result<CoordinationInspection, CoordinationError> {
        self.inspect_registrations(false)
    }

    pub(crate) fn inspect_collaboration(
        &self,
    ) -> Result<CoordinationInspection, CoordinationError> {
        self.inspect_registrations(true)
    }

    fn inspect_registrations(
        &self,
        scope_head_drift: bool,
    ) -> Result<CoordinationInspection, CoordinationError> {
        self.runtime.validate_candidate()?;
        let mut inspection = CoordinationInspection {
            registrations: Vec::new(),
            events: Vec::new(),
            reservations: Vec::new(),
            requests: Vec::new(),
            recoveries: Vec::new(),
            unknowns: Vec::new(),
            stale_head_registrations: BTreeMap::new(),
        };
        self.read_directory("registrations", &mut inspection.unknowns, |path| {
            let registration = self.read_inspected_registration(path)?;
            match self.validate_registration_facts(&registration) {
                Ok(()) => inspection.registrations.push(registration),
                Err(CoordinationError::RegistrationHeadChanged { .. }) if scope_head_drift => {
                    if registration.runtime.schema_version != self.runtime.schema_version
                        || registration.runtime.runtime_version != self.runtime.runtime_version
                        || registration.runtime.runtime_digest != self.runtime.runtime_digest
                    {
                        return Err(CoordinationError::RecoveryRequired(
                            "HEAD drift is not bound to this observer Runtime identity".into(),
                        ));
                    }
                    let historical: WorktreeRegistration =
                        self.read_json(&self.registration_history_path(
                            &registration.work_item_id,
                            registration.generation,
                        ))?;
                    if historical != registration {
                        return Err(CoordinationError::RecoveryRequired(
                            "HEAD drift cannot be attributed to immutable registration history"
                                .into(),
                        ));
                    }
                    inspection
                        .stale_head_registrations
                        .insert(registration.work_item_id.clone(), registration);
                }
                Err(error) => return Err(error),
            }
            Ok(())
        })?;
        self.read_directory("events", &mut inspection.unknowns, |path| {
            let event: CoordinationEvent = self.read_json(path)?;
            self.validate_inspected_event(&event, &inspection.stale_head_registrations)?;
            inspection.events.push(event);
            Ok(())
        })?;
        self.read_directory("reservations", &mut inspection.unknowns, |path| {
            inspection
                .reservations
                .extend(self.read_reservation_record(path)?.into_live());
            Ok(())
        })?;
        self.read_directory("requests", &mut inspection.unknowns, |path| {
            inspection.requests.push(self.read_json(path)?);
            Ok(())
        })?;
        self.read_directory("recoveries", &mut inspection.unknowns, |path| {
            let recovery: CoordinationRecovery = self.read_json(path)?;
            self.validate_recovery_facts(path, &recovery, &inspection.stale_head_registrations)?;
            inspection.recoveries.push(recovery);
            Ok(())
        })?;
        inspection
            .registrations
            .sort_by(|a, b| a.work_item_id.cmp(&b.work_item_id));
        inspection
            .events
            .sort_by(|a, b| a.event_id.cmp(&b.event_id));
        inspection
            .reservations
            .sort_by(|a, b| a.reservation_id.cmp(&b.reservation_id));
        inspection
            .requests
            .sort_by(|a, b| a.request_id.cmp(&b.request_id));
        inspection
            .recoveries
            .sort_by(|a, b| a.consumption_id.cmp(&b.consumption_id));
        Ok(inspection)
    }

    pub fn recover(&self) -> Result<RecoveryReport, CoordinationError> {
        self.with_lock(|| {
            let inspection = self.inspect()?;
            let mut unresolved = Vec::new();
            for (reservation, current_generation) in inspection.unresolved_resource_reservations() {
                let resources: Vec<_> = reservation
                    .resources
                    .iter()
                    .map(|claim| claim.resource_id.as_str())
                    .collect();
                unresolved.push(format!(
                    "{RESOURCE_STOP_EVIDENCE_REQUIRED}: work item {:?}, reservation {:?}, held generation {}, current generation {:?}, resources {:?}; occupancy retained pending a bound stop observation",
                    reservation.work_item_id,
                    reservation.reservation_id,
                    reservation.generation,
                    current_generation,
                    resources,
                ));
            }
            let mut unknowns = inspection.unknowns;
            unknowns.extend(unresolved);
            Ok(RecoveryReport { unknowns })
        })
    }

    fn validate_registration_facts(
        &self,
        registration: &WorktreeRegistration,
    ) -> Result<(), CoordinationError> {
        self.validate_registration_facts_with_contract_reader(
            registration,
            &mut |root, reference| {
                crate::registered_worktree_evidence::read_registered_worktree_file(root, reference)
            },
        )
    }

    fn observe_registration_environment(
        &self,
        registration: &WorktreeRegistration,
    ) -> Result<EnvironmentObservation, CoordinationError> {
        let context =
            crate::RepositoryExecutionContext::capture(Path::new(&registration.worktree_path))
                .map_err(|error| {
                    CoordinationError::RecoveryRequired(format!(
                        "cannot observe Runtime environment for {}: {error}",
                        registration.work_item_id
                    ))
                })?;
        context.observe_environment_identity().map_err(|error| {
            CoordinationError::RecoveryRequired(format!(
                "cannot observe Runtime environment for {}: {error}",
                registration.work_item_id
            ))
        })
    }

    fn validate_registration_facts_with_contract_reader<F>(
        &self,
        registration: &WorktreeRegistration,
        read_contract: &mut F,
    ) -> Result<(), CoordinationError>
    where
        F: FnMut(&Path, &str) -> Result<Vec<u8>, String>,
    {
        #[cfg(test)]
        if let Some(observe) = TEST_REGISTRATION_FACT_OBSERVER.get() {
            observe(&registration.work_item_id);
        }
        validate_registration(registration)?;
        let worktree = Path::new(&registration.worktree_path);
        let canonical_worktree = fs::canonicalize(worktree).map_err(|source| {
            CoordinationError::RecoveryRequired(format!(
                "worktree moved or deleted: {} ({source})",
                registration.worktree_path
            ))
        })?;
        let topology_unavailable = |source| {
            #[cfg(test)]
            if let Some(observe) = TEST_REGISTRATION_TOPOLOGY_ERROR_OBSERVER.get() {
                observe(&registration.work_item_id, &source);
            }
            CoordinationError::RecoveryRequired(format!(
                "registered worktree topology is unavailable: {} ({source})",
                registration.worktree_path
            ))
        };
        let topology = match GitRepository::observe_registered_root_topology(&canonical_worktree)
            .map_err(topology_unavailable)?
        {
            Some(topology) => topology,
            None => {
                let git = GitRepository::discover(&canonical_worktree).map_err(|source| {
                    #[cfg(test)]
                    if let Some(observe) = TEST_REGISTRATION_TOPOLOGY_ERROR_OBSERVER.get() {
                        observe(&registration.work_item_id, &source);
                    }
                    CoordinationError::RecoveryRequired(format!(
                        "registered worktree is not a readable repository: {} ({source})",
                        registration.worktree_path
                    ))
                })?;
                git.topology_with_bounded_path_pair()
                    .map_err(topology_unavailable)?
            }
        };
        if topology.common_dir != self.common_dir {
            return Err(CoordinationError::RecoveryRequired(format!(
                "registered worktree is not in this Git common directory: {}",
                registration.worktree_path
            )));
        }
        if topology.repository_root != canonical_worktree {
            return Err(CoordinationError::RecoveryRequired(format!(
                "registered worktree path does not resolve to its repository root: {}",
                registration.worktree_path
            )));
        }
        if registration.repository_id != crate::repository_id(&topology.repository_root) {
            return Err(CoordinationError::RecoveryRequired(format!(
                "repository identity mismatch for {}",
                registration.work_item_id
            )));
        }
        if registration.worktree_path != canonical_worktree.to_string_lossy() {
            return Err(CoordinationError::RecoveryRequired(format!(
                "worktree path is not canonical for {}",
                registration.work_item_id
            )));
        }
        if topology.branch.as_deref() != Some(registration.branch.as_str()) {
            return Err(CoordinationError::RecoveryRequired(format!(
                "branch mismatch for {}: declared {}, observed {:?}",
                registration.work_item_id, registration.branch, topology.branch
            )));
        }
        let contract_path = topology
            .repository_root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", registration.work_item_id));
        let contract_reference = format!(
            ".ai/work-items/active/{}.contract.json",
            registration.work_item_id
        );
        let contract_bytes = read_contract(&topology.repository_root, &contract_reference)
            .map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "active Contract is not safely contained for {}: {error}",
                    registration.work_item_id
                ))
            })?;
        let contract_json: serde_json::Value =
            serde_json::from_slice(&contract_bytes).map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "active Contract digest is unavailable for {}: {error}",
                    registration.work_item_id
                ))
            })?;
        let actual_contract_digest =
            cockpit_protocol::digest_json(&contract_json).map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "active Contract digest is unavailable for {}: {error}",
                    registration.work_item_id
                ))
            })?;
        if actual_contract_digest != registration.contract_digest {
            return Err(CoordinationError::RecoveryRequired(format!(
                "Contract digest mismatch for {}",
                registration.work_item_id
            )));
        }
        let contract =
            crate::parse_contract_bytes(&contract_bytes, &contract_path).map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "active Contract is invalid for {}: {error}",
                    registration.work_item_id
                ))
            })?;
        validate_contract_registration_identity(registration, &contract)?;
        for outcome in &registration.declaration.provided_outcomes {
            if outcome.published_head != registration.head {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "provided outcome {} is not bound to the registered head",
                    outcome.outcome_id
                )));
            }
            for evidence_ref in &outcome.evidence_refs {
                crate::registered_worktree_evidence::open_registered_worktree_file(
                    &topology.repository_root,
                    evidence_ref,
                )
                .map_err(|error| {
                    CoordinationError::RecoveryRequired(format!(
                        "required outcome evidence is not safely readable at {}: {error}",
                        evidence_ref
                    ))
                })?;
            }
        }
        let observed_head = topology.head.as_deref().ok_or_else(|| {
            CoordinationError::RecoveryRequired(format!(
                "cannot observe HEAD for {}",
                registration.work_item_id
            ))
        })?;
        if observed_head != registration.head {
            return Err(CoordinationError::RegistrationHeadChanged {
                work_item_id: registration.work_item_id.clone(),
            });
        }
        Ok(())
    }

    fn validate_event_facts(
        &self,
        event: &CoordinationEvent,
        registration: &WorktreeRegistration,
    ) -> Result<(), CoordinationError> {
        if event.repository_id != registration.repository_id
            || event.generation > registration.generation
        {
            return Err(CoordinationError::RecoveryRequired(
                "event repository or generation does not match its provider registration".into(),
            ));
        }
        if let Some(binding) = &event.environment_change {
            let common_directory_id =
                Digest::sha256_bytes(self.common_dir.to_string_lossy().as_bytes());
            if binding.repository_id != event.repository_id
                || binding.common_directory_id != common_directory_id
                || binding.provider_generation != event.generation
                || binding.event_id != event.event_id
                || binding.affected_outcome_ids != event.outcome_ids
                || event.kind != cockpit_protocol::CoordinationEventKind::ExecutionChanged
                || event.source != "runtime-observed-environment-drift"
            {
                return Err(CoordinationError::RecoveryRequired(
                    "environment drift binding does not match its event identity".into(),
                ));
            }
        }
        if !event.evidence_digests.is_empty() {
            let references = event.evidence_refs.iter().collect::<BTreeSet<_>>();
            let digested_references = event.evidence_digests.keys().collect::<BTreeSet<_>>();
            if references != digested_references {
                return Err(CoordinationError::RecoveryRequired(
                    "event evidence digest references do not match evidenceRefs".into(),
                ));
            }
        }
        let automatic_identity_invalidation = event.kind
            == cockpit_protocol::CoordinationEventKind::Impact
            && event.source == "registration-identity-changed"
            && event.event_id == format!("auto-impact-{}-{}", event.work_item_id, event.generation);
        if event.generation == registration.generation
            && !automatic_identity_invalidation
            && event.outcome_ids.iter().any(|outcome_id| {
                !registration
                    .declaration
                    .provided_outcomes
                    .iter()
                    .any(|outcome| outcome.outcome_id == *outcome_id)
            })
        {
            return Err(CoordinationError::RecoveryRequired(
                "event outcome identity is not declared by the registered provider".into(),
            ));
        }
        for reference in &event.evidence_refs {
            let relative = Path::new(reference);
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| component == std::path::Component::ParentDir)
            {
                return Err(CoordinationError::RecoveryRequired(format!(
                    "event evidence reference escapes registered worktree: {reference}"
                )));
            }
            crate::registered_worktree_evidence::open_registered_worktree_file(
                Path::new(&registration.worktree_path),
                reference,
            )
            .map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "event evidence is not safely readable for {} at {}: {error}",
                    event.event_id, reference
                ))
            })?;
        }
        Ok(())
    }

    fn read_inspected_registration(
        &self,
        path: &Path,
    ) -> Result<WorktreeRegistration, CoordinationError> {
        let registration: WorktreeRegistration = self.read_json(path)?;
        if path != self.registration_path(&registration.work_item_id) {
            return Err(CoordinationError::RecoveryRequired(
                "registered Work Item does not match its file identity".into(),
            ));
        }
        Ok(registration)
    }

    fn validate_inspected_event(
        &self,
        event: &CoordinationEvent,
        known_head_drifts: &BTreeMap<String, WorktreeRegistration>,
    ) -> Result<(), CoordinationError> {
        let registration: WorktreeRegistration =
            self.read_json(&self.registration_path(&event.work_item_id))?;
        self.validate_inspected_registration(&registration, known_head_drifts)?;
        self.validate_event_facts(event, &registration)
    }

    fn validate_inspected_registration(
        &self,
        registration: &WorktreeRegistration,
        known_head_drifts: &BTreeMap<String, WorktreeRegistration>,
    ) -> Result<(), CoordinationError> {
        match self.validate_registration_facts(registration) {
            Err(CoordinationError::RegistrationHeadChanged { .. })
                if known_head_drifts.get(&registration.work_item_id) == Some(registration) =>
            {
                Ok(())
            }
            result => result,
        }
    }

    fn validate_recovery_facts(
        &self,
        path: &Path,
        recovery: &CoordinationRecovery,
        known_head_drifts: &BTreeMap<String, WorktreeRegistration>,
    ) -> Result<(), CoordinationError> {
        validate_recovery_identity(recovery)?;
        if path.file_stem().and_then(|stem| stem.to_str()) != Some(recovery.consumption_id.as_str())
        {
            return Err(CoordinationError::RecoveryRequired(
                "recovery filename does not match its consumption identity".into(),
            ));
        }
        let expected_consumption_id = format!(
            "recovery-{}-{}-{}",
            recovery.event_id, recovery.consumer_work_item_id, recovery.consumer_generation
        );
        if recovery.consumption_id != expected_consumption_id {
            return Err(CoordinationError::RecoveryRequired(
                "recovery consumption identity does not match its event and consumer".into(),
            ));
        }

        let event_path = self
            .root
            .join("events")
            .join(format!("{}.json", recovery.event_id));
        let event: CoordinationEvent = self.read_json(&event_path)?;
        validate_event(&event)?;
        let provider_path = self.registration_path(&recovery.provider_work_item_id);
        let provider: WorktreeRegistration = self.read_json(&provider_path)?;
        self.validate_inspected_registration(&provider, known_head_drifts)?;
        self.validate_event_facts(&event, &provider)?;
        if event.event_id != recovery.event_id
            || event.repository_id != recovery.repository_id
            || provider.repository_id != recovery.repository_id
            || event.work_item_id != recovery.provider_work_item_id
            || event.generation != recovery.provider_generation
            || event.kind == cockpit_protocol::CoordinationEventKind::OutcomePublished
        {
            return Err(CoordinationError::RecoveryRequired(
                "recovery does not match its invalidation event and provider".into(),
            ));
        }

        let consumer_path = self.registration_path(&recovery.consumer_work_item_id);
        let consumer: WorktreeRegistration = self.read_json(&consumer_path)?;
        self.validate_inspected_registration(&consumer, known_head_drifts)?;
        if consumer.repository_id != recovery.repository_id
            || recovery.consumer_generation > consumer.generation
        {
            return Err(CoordinationError::RecoveryRequired(
                "recovery consumer identity or generation is inconsistent".into(),
            ));
        }

        let Some(observed_provider_generation) = recovery.current_provider_generation else {
            return Err(CoordinationError::RecoveryRequired(
                "recovery is missing its observed provider generation".into(),
            ));
        };
        let Some(observed_provider_head) = recovery.current_provider_head.as_deref() else {
            return Err(CoordinationError::RecoveryRequired(
                "recovery is missing its observed provider head".into(),
            ));
        };
        let Some(observed_contract_digest) = recovery.current_provider_contract_digest.as_ref()
        else {
            return Err(CoordinationError::RecoveryRequired(
                "recovery is missing its observed provider Contract digest".into(),
            ));
        };
        if observed_provider_generation < event.generation
            || observed_provider_generation > provider.generation
            || !valid_component(observed_provider_head)
        {
            return Err(CoordinationError::RecoveryRequired(
                "recovery provider snapshot is inconsistent with current registration".into(),
            ));
        }
        let history_path = self.registration_history_path(
            &recovery.provider_work_item_id,
            observed_provider_generation,
        );
        let historical_provider: WorktreeRegistration = self
            .read_json(&history_path)
            .map_err(|error| {
                CoordinationError::RecoveryRequired(format!(
                    "recovery provider snapshot has no verifiable immutable registration history: {error}"
                ))
            })?;
        validate_registration(&historical_provider)?;
        if !historical_provider.runtime.same_identity(&self.runtime)
            || historical_provider.repository_id != recovery.repository_id
            || historical_provider.work_item_id != recovery.provider_work_item_id
            || historical_provider.generation != observed_provider_generation
            || historical_provider.head != observed_provider_head
            || historical_provider.contract_digest != *observed_contract_digest
        {
            return Err(CoordinationError::RecoveryRequired(
                "recovery provider snapshot does not match its immutable registration history"
                    .into(),
            ));
        }
        Ok(())
    }

    fn registration_history_path(&self, work_item_id: &str, generation: u64) -> PathBuf {
        self.root
            .join("registration-history")
            .join(work_item_id)
            .join(format!("{generation}.json"))
    }

    fn persist_registration_snapshot(
        &self,
        registration: &WorktreeRegistration,
    ) -> Result<(), CoordinationError> {
        let path =
            self.registration_history_path(&registration.work_item_id, registration.generation);
        let parent = path.parent().expect("registration history has parent");
        fs::create_dir_all(parent).map_err(|source| CoordinationError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                let existing: WorktreeRegistration = self.read_json(&path)?;
                if existing == *registration {
                    Ok(())
                } else {
                    Err(CoordinationError::RecoveryRequired(format!(
                        "immutable registration history already differs for {} generation {}",
                        registration.work_item_id, registration.generation
                    )))
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.atomic_write(&path, registration)
            }
            Err(source) => Err(CoordinationError::Io { path, source }),
        }
    }

    fn observed_event_evidence_digests(
        &self,
        event: &CoordinationEvent,
        registration: &WorktreeRegistration,
    ) -> Result<BTreeMap<String, Digest>, CoordinationError> {
        self.observed_event_evidence_bytes(event, registration)
            .map(|observed| observed.digests)
    }

    fn observed_event_evidence_bytes(
        &self,
        event: &CoordinationEvent,
        registration: &WorktreeRegistration,
    ) -> Result<ObservedEventEvidence, CoordinationError> {
        self.validate_event_facts(event, registration)?;
        let root = Path::new(&registration.worktree_path);
        let mut digests = BTreeMap::new();
        let mut evidence = BTreeMap::new();
        for reference in &event.evidence_refs {
            let bytes =
                crate::registered_worktree_evidence::read_registered_worktree_file(root, reference)
                    .map_err(|error| {
                        CoordinationError::RecoveryRequired(format!(
                            "event evidence is not safely readable for {} at {}: {error}",
                            event.event_id, reference
                        ))
                    })?;
            digests.insert(reference.clone(), Digest::sha256_bytes(&bytes));
            evidence.insert(reference.clone(), bytes);
        }
        Ok(ObservedEventEvidence {
            digests,
            bytes: evidence,
        })
    }

    fn read_reservation_record(&self, path: &Path) -> Result<ReservationRecord, CoordinationError> {
        let record: ReservationRecord = self.read_json(path)?;
        let reservation = record.reservation();
        validate_reservation(reservation)?;
        if path.file_stem() != Some(std::ffi::OsStr::new(&reservation.reservation_id)) {
            return Err(CoordinationError::InvalidRecord {
                path: path.to_path_buf(),
                reason: "reservation identity does not match its record".into(),
            });
        }
        Ok(record)
    }

    fn read_reservations(&self) -> Result<Vec<ResourceReservation>, CoordinationError> {
        let mut values = Vec::new();
        let path = self.root.join("reservations");
        for entry in fs::read_dir(&path).map_err(|source| CoordinationError::Io {
            path: path.clone(),
            source,
        })? {
            let entry = entry.map_err(|source| CoordinationError::Io {
                path: path.clone(),
                source,
            })?;
            let record_path = entry.path();
            if record_path.extension().and_then(|value| value.to_str()) == Some("json") {
                values.extend(self.read_reservation_record(&record_path)?.into_live());
            }
        }
        Ok(values)
    }

    fn read_directory<F>(
        &self,
        directory: &str,
        unknowns: &mut Vec<String>,
        mut consume: F,
    ) -> Result<(), CoordinationError>
    where
        F: FnMut(&Path) -> Result<(), CoordinationError>,
    {
        let path = self.root.join(directory);
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(source) if source.kind() == ErrorKind::NotFound => return Ok(()),
            Err(source) => {
                return Err(CoordinationError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };
        for entry in entries {
            let entry = entry.map_err(|source| CoordinationError::Io {
                path: path.clone(),
                source,
            })?;
            let record_path = entry.path();
            if record_path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            if let Err(error) = consume(&record_path) {
                unknowns.push(format!("{}: {error}", record_path.display()));
            }
        }
        Ok(())
    }

    fn read_json<T: DeserializeOwned>(&self, path: &Path) -> Result<T, CoordinationError> {
        let metadata = fs::symlink_metadata(path).map_err(|source| CoordinationError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(CoordinationError::InvalidRecord {
                path: path.to_path_buf(),
                reason: "record is not a regular file".into(),
            });
        }
        let bytes = fs::read(path).map_err(|source| CoordinationError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|source| CoordinationError::InvalidRecord {
            path: path.to_path_buf(),
            reason: source.to_string(),
        })
    }

    fn atomic_write<T: Serialize>(&self, path: &Path, value: &T) -> Result<(), CoordinationError> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|source| {
            CoordinationError::InvalidRecord {
                path: path.to_path_buf(),
                reason: source.to_string(),
            }
        })?;
        let sequence = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| CoordinationError::Io {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(&bytes)
            .map_err(|source| CoordinationError::Io {
                path: temporary.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| CoordinationError::Io {
            path: temporary.clone(),
            source,
        })?;
        fs::rename(&temporary, path).map_err(|source| CoordinationError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    pub(crate) fn try_begin_composition_compatibility(&self) -> Result<File, CoordinationError> {
        let path = self.root.join(".composition.lock");
        let lock = open_lock_file(&path)?;
        match lock.try_lock_shared() {
            Ok(()) => Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) => Err(CoordinationError::RecoveryRequired(
                "composition_legacy_runtime_busy: an exclusive legacy Runtime still owns this repository; this request has not started; wait for that Runtime and do not retry automatically".into(),
            )),
            Err(std::fs::TryLockError::Error(source)) => Err(CoordinationError::Io { path, source }),
        }
    }

    pub(crate) fn with_locked_coordination<T>(
        &self,
        operation: impl FnOnce(&LockedCoordination<'_>) -> Result<T, CoordinationError>,
    ) -> Result<T, CoordinationError> {
        self.with_lock(|| operation(&LockedCoordination { store: self }))
    }

    pub(crate) fn with_lock<T, F>(&self, operation: F) -> Result<T, CoordinationError>
    where
        F: FnOnce() -> Result<T, CoordinationError>,
    {
        let _lock = lock_state_file(&self.root.join(".lock"))?;
        operation()
    }
}

pub(crate) fn validate_contract_registration_identity(
    registration: &WorktreeRegistration,
    contract: &cockpit_protocol::Contract,
) -> Result<(), CoordinationError> {
    if contract.work_item_id != registration.work_item_id
        || contract.repository_id != registration.repository_id.to_string()
    {
        return Err(CoordinationError::RecoveryRequired(format!(
            "registered Contract identity mismatch for {}",
            registration.work_item_id
        )));
    }
    Ok(())
}

pub(crate) fn lock_state_file(path: &Path) -> Result<File, CoordinationError> {
    lock_state_file_handle(open_lock_file(path)?, path)
}

pub(crate) fn lock_state_file_handle(lock: File, path: &Path) -> Result<File, CoordinationError> {
    let started = Instant::now();
    loop {
        match try_lock_exclusive(&lock) {
            Ok(true) => break,
            Ok(false) if started.elapsed() < LOCK_TIMEOUT => {
                thread::sleep(LOCK_WAIT);
            }
            Ok(false) => {
                return Err(CoordinationError::RecoveryRequired(
                    "coordination lock did not become available".into(),
                ));
            }
            Err(source) => {
                return Err(CoordinationError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
    Ok(lock)
}

fn open_lock_file(path: &Path) -> Result<File, CoordinationError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|source| CoordinationError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let metadata = file.metadata().map_err(|source| CoordinationError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(CoordinationError::RecoveryRequired(format!(
            "coordination lock path is not a regular file: {}",
            path.display()
        )));
    }
    Ok(file)
}

fn try_lock_exclusive(file: &File) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            return Ok(true);
        }
        let error = std::io::Error::last_os_error();
        if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) {
            return Ok(false);
        }
        Err(error)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx,
        };
        use windows_sys::Win32::System::IO::OVERLAPPED;
        let mut overlapped = OVERLAPPED::default();
        let locked = unsafe {
            LockFileEx(
                file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE,
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut overlapped,
            )
        };
        if locked != 0 {
            return Ok(true);
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION as i32)
        {
            return Ok(false);
        }
        Err(error)
    }
}

fn validate_registration(registration: &WorktreeRegistration) -> Result<(), CoordinationError> {
    registration.runtime.validate_candidate()?;
    if registration.schema_version != COLLABORATION_SCHEMA_VERSION
        || !valid_component(&registration.work_item_id)
        || registration.worktree_path.trim().is_empty()
        || registration.generation == 0
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid worktree registration identity".into(),
        ));
    }
    if registration
        .environment
        .as_ref()
        .is_some_and(|environment| {
            environment.schema_version != COLLABORATION_SCHEMA_VERSION
                || environment.observed_inputs.is_empty()
                || environment
                    .observed_inputs
                    .iter()
                    .any(|input| input.trim().is_empty())
                || environment
                    .observed_inputs
                    .iter()
                    .collect::<BTreeSet<_>>()
                    .len()
                    != environment.observed_inputs.len()
        })
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid Runtime-observed environment baseline".into(),
        ));
    }
    Ok(())
}

fn validate_event(event: &CoordinationEvent) -> Result<(), CoordinationError> {
    if event.schema_version != COLLABORATION_SCHEMA_VERSION
        || !valid_component(&event.event_id)
        || !valid_component(&event.work_item_id)
        || event.generation == 0
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid event identity".into(),
        ));
    }
    if let Some(binding) = &event.environment_change
        && (binding.schema_version != COLLABORATION_SCHEMA_VERSION
            || binding.provider_generation != event.generation
            || binding.sequence == 0
            || binding.event_id != event.event_id
            || binding.affected_outcome_ids != event.outcome_ids
            || binding.observed_inputs.is_empty()
            || binding
                .observed_inputs
                .iter()
                .any(|input| input.trim().is_empty())
            || binding
                .affected_outcome_ids
                .iter()
                .any(|outcome_id| !valid_component(outcome_id))
            || binding
                .affected_outcome_ids
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                != binding.affected_outcome_ids.len())
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid Runtime-observed environment drift binding".into(),
        ));
    }
    let mut outcome_ids = std::collections::BTreeSet::new();
    if event
        .outcome_ids
        .iter()
        .any(|outcome_id| !valid_component(outcome_id) || !outcome_ids.insert(outcome_id))
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid or duplicate event outcome identity".into(),
        ));
    }
    Ok(())
}

fn validate_recovery_identity(recovery: &CoordinationRecovery) -> Result<(), CoordinationError> {
    if recovery.schema_version != COLLABORATION_SCHEMA_VERSION
        || !valid_component(&recovery.consumption_id)
        || !valid_component(&recovery.event_id)
        || !valid_component(&recovery.provider_work_item_id)
        || !valid_component(&recovery.consumer_work_item_id)
        || recovery.provider_generation == 0
        || recovery.consumer_generation == 0
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid coordination recovery identity".into(),
        ));
    }
    Ok(())
}

fn validate_reservation(reservation: &ResourceReservation) -> Result<(), CoordinationError> {
    if reservation.schema_version != COLLABORATION_SCHEMA_VERSION
        || !valid_component(&reservation.reservation_id)
        || !valid_component(&reservation.work_item_id)
        || reservation.generation == 0
        || reservation.resources.is_empty()
    {
        return Err(CoordinationError::RecoveryRequired(
            "invalid resource reservation identity".into(),
        ));
    }
    for resource in &reservation.resources {
        if resource.resource_id.trim().is_empty()
            || resource.resource_id.starts_with('/')
            || resource.resource_id.split('/').any(|part| part == "..")
        {
            return Err(CoordinationError::InvalidResource(
                resource.resource_id.clone(),
            ));
        }
    }
    Ok(())
}

fn valid_component(value: &str) -> bool {
    !value.trim().is_empty()
        && value != "."
        && value != ".."
        && !value.contains('/')
        && !value.contains('\\')
}

#[cfg(test)]
#[path = "coordination_store_lock_tests.rs"]
mod lock_recovery_tests;

fn valid_request_transition(from: CoordinationRequestState, to: CoordinationRequestState) -> bool {
    matches!(
        (from, to),
        (
            CoordinationRequestState::Requested,
            CoordinationRequestState::Unavailable
        ) | (
            CoordinationRequestState::Requested,
            CoordinationRequestState::Expired
        ) | (
            CoordinationRequestState::Acknowledged,
            CoordinationRequestState::SafelyPaused
        ) | (
            CoordinationRequestState::Acknowledged,
            CoordinationRequestState::Unavailable
        ) | (
            CoordinationRequestState::Acknowledged,
            CoordinationRequestState::Expired
        ) | (
            CoordinationRequestState::SafelyPaused,
            CoordinationRequestState::Resumed
        )
    )
}

#[cfg(all(test, unix))]
mod registered_worktree_file_tests {
    use super::*;
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
    use cockpit_protocol::{COLLABORATION_CAPABILITY, CollaborationDeclaration};
    use std::io::Read;

    fn run(root: &Path, args: &[&str]) {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .status()
                .expect("git command")
                .success()
        );
    }

    fn repository() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("repository root");
        run(root.path(), &["init", "-q"]);
        run(
            root.path(),
            &["config", "--local", "core.autocrlf", "false"],
        );
        run(
            root.path(),
            &["config", "user.email", "test@example.invalid"],
        );
        run(root.path(), &["config", "user.name", "Coordination test"]);
        fs::write(root.path().join("README.md"), "initial\n").expect("README");
        run(root.path(), &["add", "."]);
        run(root.path(), &["commit", "-qm", "initial"]);
        run(root.path(), &["branch", "-M", "main"]);
        crate::attach(root.path()).expect("attach repository");
        crate::start_work_item_with_options(
            root.path(),
            "WI-REGISTERED-SWAP-BACK",
            "coordination registration race test",
            "reject a moved Contract before durable publication",
            &[".ai/**".into(), "README.md".into()],
            &crate::WorkItemStartOptions {
                authority: "authorized".into(),
                out_of_scope: vec!["target/**".into()],
                acceptance_criteria: vec!["rejected Contract reads leave storage unchanged".into()],
                ..crate::WorkItemStartOptions::default()
            },
        )
        .expect("start test Work Item");
        root
    }

    fn runtime() -> RuntimeCapabilityBinding {
        RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "0.2.113".into(),
            runtime_digest: Digest::sha256_bytes(b"test-runtime"),
            capability: COLLABORATION_CAPABILITY.into(),
        }
    }

    fn registration(root: &Path, generation: u64) -> WorktreeRegistration {
        let work_item_id = "WI-REGISTERED-SWAP-BACK";
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let contract: serde_json::Value =
            serde_json::from_slice(&fs::read(contract_path).expect("Contract bytes"))
                .expect("Contract JSON");
        let topology = GitRepository::discover(root)
            .expect("discover repository")
            .topology()
            .expect("repository topology");
        WorktreeRegistration {
            schema_version: COLLABORATION_SCHEMA_VERSION,
            repository_id: crate::repository_id(root),
            work_item_id: work_item_id.into(),
            contract_digest: cockpit_protocol::digest_json(&contract).expect("Contract digest"),
            worktree_path: topology.repository_root.to_string_lossy().into_owned(),
            branch: topology.branch.expect("branch"),
            head: topology.head.expect("head"),
            generation,
            declaration: CollaborationDeclaration::default(),
            runtime: runtime(),
            environment: None,
        }
    }

    fn file_bytes(directory: &Path) -> BTreeMap<String, Vec<u8>> {
        fs::read_dir(directory)
            .expect("record directory")
            .map(|entry| {
                let entry = entry.expect("record entry");
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    fs::read(entry.path()).expect("record bytes"),
                )
            })
            .collect()
    }

    #[test]
    fn swap_back_during_registration_leaves_registration_and_event_bytes_unchanged() {
        let root = repository();
        let git = GitRepository::discover(root.path()).expect("discover");
        let store = CoordinationStore::open(&git, runtime()).expect("coordination store");
        let original = registration(root.path(), 1);
        store
            .register(original.clone())
            .expect("initial registration");
        let registration_path = store.registration_path(&original.work_item_id);
        let original_registration_bytes = fs::read(&registration_path).expect("registration");
        let events_path = store.root().join("events");
        let original_event_bytes = file_bytes(&events_path);

        let contract_path = root
            .path()
            .join(".ai/work-items/active/WI-REGISTERED-SWAP-BACK.contract.json");
        let mut contract: serde_json::Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
                .expect("Contract JSON");
        contract["verification"] = serde_json::json!([{
            "check": "cargo test --locked -p cockpit-repository",
            "required": true
        }]);
        fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&contract).expect("serialize updated Contract"),
        )
        .expect("update test Contract");
        let replacement_bytes = fs::read(&contract_path).expect("updated Contract bytes");
        let replacement = registration(root.path(), 2);
        assert_ne!(replacement.contract_digest, original.contract_digest);

        let outside = tempfile::tempdir().expect("outside directory");
        let active_path = root.path().join(".ai/work-items/active");
        let moved_active = outside.path().join("active");
        let mut opened_while_outside = Vec::new();
        let result =
            store.register_with_contract_reader(replacement, |repository_root, reference| {
                crate::registered_worktree_evidence::read_registered_worktree_file_with_opener(
                    repository_root,
                    reference,
                    |parent, leaf| {
                        fs::rename(&active_path, &moved_active)
                            .expect("move opened active directory");
                        let mut options = cap_std::fs::OpenOptions::new();
                        options.read(true).follow(FollowSymlinks::No);
                        let mut file = parent
                            .open_with(leaf, &options)
                            .expect("open Contract through moved directory handle")
                            .into_std();
                        file.read_to_end(&mut opened_while_outside)
                            .expect("read Contract while outside");
                        fs::rename(&moved_active, &active_path).expect("restore active directory");
                        Ok(file)
                    },
                )
            });

        assert_eq!(opened_while_outside, replacement_bytes);
        assert!(
            matches!(result, Err(CoordinationError::RecoveryRequired(_))),
            "the Contract read must be rejected before registration publication: {result:?}"
        );
        assert_eq!(
            fs::read(&registration_path).expect("registration after rejection"),
            original_registration_bytes,
            "rejected re-registration must preserve the old registration bytes"
        );
        assert_eq!(
            file_bytes(&events_path),
            original_event_bytes,
            "rejected re-registration must not publish an impact event"
        );
    }

    #[test]
    fn moved_open_contract_rejection_leaves_registration_and_event_bytes_unchanged() {
        let root = repository();
        let git = GitRepository::discover(root.path()).expect("discover");
        let store = CoordinationStore::open(&git, runtime()).expect("coordination store");
        let original = registration(root.path(), 1);
        store
            .register(original.clone())
            .expect("initial registration");
        let registration_path = store.registration_path(&original.work_item_id);
        let original_registration_bytes = fs::read(&registration_path).expect("registration");
        let events_path = store.root().join("events");
        let original_event_bytes = file_bytes(&events_path);

        let contract_path = root
            .path()
            .join(".ai/work-items/active/WI-REGISTERED-SWAP-BACK.contract.json");
        let mut contract: serde_json::Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
                .expect("Contract JSON");
        contract["verification"] = serde_json::json!([{
            "check": "cargo test --locked -p cockpit-repository",
            "required": true
        }]);
        fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&contract).expect("serialize updated Contract"),
        )
        .expect("update test Contract");
        let replacement_bytes = fs::read(&contract_path).expect("updated Contract bytes");
        let replacement = registration(root.path(), 2);
        assert_ne!(replacement.contract_digest, original.contract_digest);

        let outside = tempfile::tempdir().expect("outside directory");
        let active_path = root.path().join(".ai/work-items/active");
        let moved_active = outside.path().join("active");
        let contract_leaf = format!("{}.contract.json", original.work_item_id);
        let result =
            store.register_with_contract_reader(replacement, |repository_root, reference| {
                crate::registered_worktree_evidence::read_registered_worktree_file_with_opener(
                    repository_root,
                    reference,
                    |parent, leaf| {
                        fs::rename(&active_path, &moved_active)
                            .expect("move opened active directory outside repository");
                        fs::create_dir_all(&active_path)
                            .expect("install an in-repository replacement directory");
                        fs::write(active_path.join(&contract_leaf), &replacement_bytes)
                            .expect("write matching replacement Contract");
                        let mut options = cap_std::fs::OpenOptions::new();
                        options.read(true).follow(FollowSymlinks::No);
                        parent
                            .open_with(leaf, &options)
                            .map(cap_std::fs::File::into_std)
                    },
                )
            });

        assert_eq!(
            fs::read(moved_active.join(&contract_leaf)).expect("Contract opened outside root"),
            replacement_bytes,
            "the moved directory contains the exact matching Contract bytes"
        );
        assert!(
            matches!(result, Err(CoordinationError::RecoveryRequired(_))),
            "the moved open directory must be rejected before registration publication: {result:?}"
        );
        assert_eq!(
            fs::read(&registration_path).expect("registration after rejection"),
            original_registration_bytes,
            "rejected registration must preserve the old registration bytes"
        );
        assert_eq!(
            file_bytes(&events_path),
            original_event_bytes,
            "rejected registration must not publish an impact event"
        );
    }
}
