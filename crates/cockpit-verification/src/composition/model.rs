use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionIdentity {
    pub source_digest: Digest,
    pub dependency_digest: Digest,
    pub interface_digest: Digest,
    pub configuration_digest: Digest,
    pub toolchain_digest: Digest,
    pub lockfile_digest: Digest,
    pub generated_input_digest: Digest,
    pub environment_digest: Digest,
    pub verifier_digest: Digest,
    pub command_digest: Digest,
}

impl Default for CompositionIdentity {
    fn default() -> Self {
        let unobserved = || Digest::sha256_bytes(b"runtime-has-not-observed-composition-identity");
        Self {
            source_digest: unobserved(),
            dependency_digest: unobserved(),
            interface_digest: unobserved(),
            configuration_digest: unobserved(),
            toolchain_digest: unobserved(),
            lockfile_digest: unobserved(),
            generated_input_digest: unobserved(),
            environment_digest: unobserved(),
            verifier_digest: unobserved(),
            command_digest: unobserved(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionPrecondition {
    pub name: String,
    pub satisfied: bool,
    pub reason: String,
}

impl CompositionPrecondition {
    pub fn satisfied(name: &str) -> Self {
        Self {
            name: name.into(),
            satisfied: true,
            reason: "observed and bound".into(),
        }
    }

    pub fn unsatisfied(name: &str, reason: &str) -> Self {
        Self {
            name: name.into(),
            satisfied: false,
            reason: reason.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionCommand {
    pub node_id: String,
    pub program: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub environment: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub input_paths: Vec<String>,
    #[serde(default)]
    pub covered_scenarios: Vec<String>,
    #[serde(default)]
    pub covered_constraints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionInput {
    pub repository_root: PathBuf,
    pub state_dir: PathBuf,
    pub binding: CompositionBinding,
    #[serde(default)]
    pub identity: CompositionIdentity,
    pub commands: Vec<CompositionCommand>,
    #[serde(default)]
    pub reusable_node_ids: Vec<String>,
    pub preconditions: Vec<CompositionPrecondition>,
    #[serde(default = "default_composition_timeout")]
    pub timeout_seconds: u64,
}

impl CompositionInput {
    pub fn command_environment_digest(&self) -> Digest {
        let values = self
            .commands
            .iter()
            .map(|command| (&command.node_id, &command.environment))
            .collect::<Vec<_>>();
        Digest::sha256_bytes(&serde_json::to_vec(&values).expect("command environments serialize"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReuseDecisionKind {
    Reuse,
    Execute,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReuseDecision {
    pub kind: ReuseDecisionKind,
    pub reason: String,
    pub predecessor_attempt_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionExecutionRecord {
    pub node_id: String,
    pub program: String,
    pub args: Vec<String>,
    #[serde(default = "legacy_node_identity_digest")]
    pub identity_digest: Digest,
    pub spawned: bool,
    #[serde(default)]
    pub reused: bool,
    pub passed: bool,
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub termination_signal: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub output_digest: Digest,
    pub timed_out: bool,
    #[serde(default)]
    pub predecessor_attempt_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionCleanup {
    pub attempted: bool,
    pub removed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositionExecutionOutcome {
    Passed,
    Failed,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositionCleanupDisposition {
    Cleaned,
    Deferred,
    Retained,
    Failed,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositionSupervisorBackend {
    LinuxSubreaper,
    UnixProcessGroup,
    WindowsProcessGroup,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionProcessIdentity {
    pub process_id: u32,
    pub start_time_ticks: Option<u64>,
    pub process_group_id: Option<u32>,
    pub session_id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionRegisteredScope {
    pub owner_work_item_id: String,
    pub participant_generations: BTreeMap<String, u64>,
}

impl CompositionRegisteredScope {
    pub fn matches_binding(&self, binding: &CompositionBinding, owner_generation: u64) -> bool {
        owner_generation > 0
            && self.participant_generations.get(&self.owner_work_item_id) == Some(&owner_generation)
            && self.participant_generations.len() == binding.participant_work_items.len()
            && binding
                .participant_work_items
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                == binding.participant_work_items.len()
            && binding.participant_work_items.iter().all(|id| {
                self.participant_generations
                    .get(id)
                    .is_some_and(|generation| *generation > 0)
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionSupervisorReceipt {
    pub schema_version: u32,
    pub backend: CompositionSupervisorBackend,
    pub attempt_id: String,
    pub run_nonce: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registered_scope: Option<CompositionRegisteredScope>,
    pub owner: CompositionProcessIdentity,
    pub supervisor: CompositionProcessIdentity,
    pub linux_boot_id: Option<String>,
    pub environment_digest: Digest,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub repository_id: Digest,
    pub target_sha: String,
    pub snapshot_digest: Digest,
    pub command_plan_digest: Digest,
    pub input_environment_digest: Digest,
    pub execution_records_digest: Digest,
    pub descendants_reaped_to_echild: bool,
}

pub(super) fn completed_supervisor_receipt_matches_registration(
    attempt_id: &str,
    actual: &CompositionSupervisorReceipt,
    registered: &CompositionSupervisorReceipt,
) -> bool {
    let mut expected = registered.clone();
    expected.execution_records_digest = actual.execution_records_digest.clone();
    expected.descendants_reaped_to_echild = actual.descendants_reaped_to_echild;
    attempt_id == actual.attempt_id && &expected == actual
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionSupervisorLaunch {
    pub repository_root: PathBuf,
    pub work_item_id: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registered_scope: Option<CompositionRegisteredScope>,
    pub input: CompositionInput,
    pub attempt_id: String,
    pub run_nonce: String,
    pub owner: CompositionProcessIdentity,
    pub runtime_version: String,
    pub runtime_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionSupervisorReady {
    pub schema_version: u32,
    pub supervisor: CompositionProcessIdentity,
    pub runtime_version: String,
    pub runtime_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CompositionSupervisorControl {
    Release {
        receipt: CompositionSupervisorReceipt,
    },
    Abort {
        reason: String,
        receipt: CompositionSupervisorReceipt,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionSupervisorReply {
    pub attempt: Option<CompositionAttempt>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProcessGroupLeaderIdentity {
    pub leader_pid: u32,
    pub leader_start_time_ticks: u64,
    pub process_group_id: u32,
    pub session_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionAttempt {
    #[serde(default = "legacy_composition_schema_version")]
    pub schema_version: u32,
    pub attempt_id: String,
    pub binding: CompositionBinding,
    pub identity: CompositionIdentity,
    pub preconditions: Vec<CompositionPrecondition>,
    pub isolated_worktree: String,
    pub text_conflicts: Vec<String>,
    pub execution_records: Vec<CompositionExecutionRecord>,
    pub processes_spawned: usize,
    pub reuse_decision: ReuseDecision,
    pub passed: bool,
    pub failure: Option<String>,
    #[serde(default)]
    pub execution_outcome: CompositionExecutionOutcome,
    #[serde(default)]
    pub execution_evidence_complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor_receipt: Option<CompositionSupervisorReceipt>,
    #[serde(default)]
    pub cleanup_disposition: CompositionCleanupDisposition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_termination_signal: Option<i32>,
    #[serde(default)]
    pub cleanup: Option<CompositionCleanup>,
    #[serde(default)]
    pub recorded_at_unix_nanos: u128,
    #[serde(default)]
    pub owner_pid: Option<u32>,
    #[serde(default)]
    pub process_observation_schema_version: u32,
    #[serde(default)]
    pub active_execution_node: Option<String>,
    #[serde(default)]
    pub active_process_group_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_process_group_identity: Option<ProcessGroupLeaderIdentity>,
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub owned_tree_termination_unknown: bool,
}

pub(super) fn bool_is_false(value: &bool) -> bool {
    !*value
}

impl CompositionAttempt {
    pub fn is_coherent_successful_terminal(&self) -> bool {
        is_reusable_terminal_attempt(self)
    }

    pub fn has_verified_execution_success(&self) -> bool {
        if self.passed && self.failure.is_none() {
            return is_reusable_terminal_attempt(self);
        }
        if self.passed || !has_verified_execution_evidence(self) {
            return false;
        }
        match (
            self.cleanup_disposition,
            self.failure.as_deref(),
            self.cleanup.as_ref(),
        ) {
            (
                CompositionCleanupDisposition::Deferred,
                Some("composition_cleanup_deferred"),
                Some(cleanup),
            ) => {
                !cleanup.removed
                    && cleanup.error.is_some()
                    && self.supervisor_receipt.as_ref().is_some_and(|receipt| {
                        receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                            && receipt.descendants_reaped_to_echild
                    })
            }
            (
                CompositionCleanupDisposition::Failed,
                Some("composition_cleanup_failed"),
                Some(cleanup),
            ) => cleanup.attempted && !cleanup.removed && cleanup.error.is_some(),
            _ => false,
        }
    }
}

pub(super) fn legacy_composition_schema_version() -> u32 {
    1
}

pub(super) fn default_composition_timeout() -> u64 {
    crate::DEFAULT_EXECUTION_SECONDS
}

pub(super) fn legacy_node_identity_digest() -> Digest {
    Digest::sha256_bytes(b"legacy-composition-node-identity")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionParentIdentity {
    pub attempt_id: String,
    pub run_nonce: String,
    pub binding: CompositionBinding,
    pub launch_input_identity: CompositionIdentity,
    pub generation: u64,
    pub owner: CompositionProcessIdentity,
    pub child_pid: u32,
    pub observed_supervisor: Option<CompositionProcessIdentity>,
    pub registered_receipt: Option<CompositionSupervisorReceipt>,
    pub command_plan_digest: Digest,
    pub input_environment_digest: Digest,
    pub attempt_started_at_unix_nanos: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionParentCleanup {
    pub child_reaped: Option<bool>,
    pub exit_code: Option<i32>,
    pub termination_signal: Option<i32>,
    pub actions: Vec<String>,
    pub diagnostic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum CompositionParentEvent {
    Failure {
        phase: String,
        diagnostic: String,
        release_may_have_been_delivered: bool,
    },
    Cleanup {
        failure_observation_id: Digest,
        facts: CompositionParentCleanup,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionParentObservationFacts {
    pub schema_version: u32,
    pub kind: String,
    pub identity: CompositionParentIdentity,
    pub event: CompositionParentEvent,
    pub observed_at_unix_nanos: u128,
    pub passed: bool,
    pub post_execution_identity_validated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompositionParentObservation {
    pub observation_id: Digest,
    pub facts: CompositionParentObservationFacts,
}

impl CompositionParentObservation {
    pub fn new(
        identity: CompositionParentIdentity,
        event: CompositionParentEvent,
        observed_at_unix_nanos: u128,
    ) -> Result<Self, CompositionError> {
        let facts = CompositionParentObservationFacts {
            schema_version: 1,
            kind: "composition_parent_observation".into(),
            identity,
            event,
            observed_at_unix_nanos,
            passed: false,
            post_execution_identity_validated: false,
        };
        let observation_id = composition_parent_observation_digest(&facts)?;
        let observation = Self {
            observation_id,
            facts,
        };
        observation.validate()?;
        Ok(observation)
    }

    pub fn validate(&self) -> Result<(), CompositionError> {
        let identity = &self.facts.identity;
        validate_binding(&identity.binding)?;
        let id_bytes = serde_json::to_vec(&(
            &identity.binding,
            &identity.launch_input_identity,
            &identity.run_nonce,
        ))
        .map_err(|error| CompositionError::Serialization(error.to_string()))?;
        let expected_id = format!("composition-{}", Digest::sha256_bytes(&id_bytes));
        if self.facts.schema_version != 1
            || self.facts.kind != "composition_parent_observation"
            || self.facts.passed
            || self.facts.post_execution_identity_validated
            || self.observation_id != composition_parent_observation_digest(&self.facts)?
            || !(2..=i32::MAX as u32).contains(&identity.child_pid)
            || identity.attempt_started_at_unix_nanos == 0
            || self.facts.observed_at_unix_nanos == 0
            || identity.owner.process_id == 0
            || identity.run_nonce.is_empty()
            || identity.attempt_id != expected_id
            || identity
                .observed_supervisor
                .as_ref()
                .is_some_and(|process| process.process_id != identity.child_pid)
            || identity.registered_receipt.as_ref().is_some_and(|receipt| {
                receipt.attempt_id != identity.attempt_id
                    || receipt.run_nonce != identity.run_nonce
                    || receipt.generation != identity.generation
                    || receipt.owner != identity.owner
                    || receipt.supervisor.process_id != identity.child_pid
                    || identity.observed_supervisor.as_ref() != Some(&receipt.supervisor)
                    || receipt.runtime_version != identity.binding.verifier.runtime_version
                    || receipt.runtime_digest != identity.binding.verifier.runtime_digest
                    || receipt.repository_id != identity.binding.repository_id
                    || receipt.target_sha != identity.binding.target_sha
                    || receipt.command_plan_digest != identity.command_plan_digest
                    || receipt.input_environment_digest != identity.input_environment_digest
            })
        {
            return Err(CompositionError::Serialization(
                "composition parent observation identity/digest mismatch".into(),
            ));
        }
        if matches!(
            self.facts.event,
            CompositionParentEvent::Failure {
                release_may_have_been_delivered: true,
                ..
            }
        ) && identity.registered_receipt.is_none()
        {
            return Err(CompositionError::Serialization(
                "Release observation lacks the bound registered receipt".into(),
            ));
        }
        if let CompositionParentEvent::Cleanup { facts, .. } = &self.facts.event
            && (facts.child_reaped != Some(true)
                && (facts.exit_code.is_some() || facts.termination_signal.is_some())
                || facts.exit_code.is_some() && facts.termination_signal.is_some())
        {
            return Err(CompositionError::Serialization(
                "composition parent cleanup facts contradict exit/reap state".into(),
            ));
        }
        Ok(())
    }
}

pub(super) fn composition_parent_observation_digest(
    facts: &CompositionParentObservationFacts,
) -> Result<Digest, CompositionError> {
    let bytes = serde_json::to_vec(&("ai-cockpit:composition-parent-observation:v1", facts))
        .map_err(|error| CompositionError::Serialization(error.to_string()))?;
    Ok(Digest::sha256_bytes(&bytes))
}

#[derive(Clone, Debug)]
pub struct CompositionParentView {
    pub attempt_id: String,
    pub binding: CompositionBinding,
    pub recorded_at_unix_nanos: u128,
    pub child_attempt: Option<CompositionAttempt>,
    pub parent_failures: Vec<CompositionParentObservation>,
    pub parent_cleanup: Vec<CompositionParentObservation>,
    pub parent_context_valid: bool,
}

pub(super) fn later_catalog_view<'a>(
    current: &'a CompositionParentView,
    candidate: &'a CompositionParentView,
) -> &'a CompositionParentView {
    if predecessor_key_replaces(
        (
            candidate.recorded_at_unix_nanos,
            candidate.attempt_id.as_str(),
        ),
        Some((current.recorded_at_unix_nanos, current.attempt_id.as_str())),
        true,
    ) {
        candidate
    } else {
        current
    }
}

impl CompositionParentView {
    pub fn has_parent_failure(&self) -> bool {
        !self.parent_failures.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct CompositionParentCatalog {
    pub(super) views: Vec<CompositionParentView>,
    pub(super) registrations: Option<Vec<CompositionSupervisorReceipt>>,
}

impl CompositionParentCatalog {
    pub fn from_native_observations(
        attempts: Vec<CompositionAttempt>,
        observations: Vec<CompositionParentObservation>,
    ) -> Result<Self, CompositionError> {
        let mut views = BTreeMap::<String, CompositionParentView>::new();
        for attempt in attempts {
            validate_binding(&attempt.binding)?;
            attempt.binding.verifier.validate_candidate()?;
            if !(1..=COMPOSITION_SCHEMA_VERSION).contains(&attempt.schema_version) {
                return Err(CompositionError::Serialization(
                    "unsupported child attempt schema".into(),
                ));
            }
            let id = attempt.attempt_id.clone();
            if views.contains_key(&id) {
                return Err(CompositionError::Serialization(
                    "duplicate child attempt identity".into(),
                ));
            }
            views.insert(
                id.clone(),
                CompositionParentView {
                    attempt_id: id,
                    binding: attempt.binding.clone(),
                    recorded_at_unix_nanos: attempt.recorded_at_unix_nanos,
                    child_attempt: Some(attempt),
                    parent_failures: Vec::new(),
                    parent_cleanup: Vec::new(),
                    parent_context_valid: true,
                },
            );
        }
        let mut seen = BTreeMap::<String, CompositionParentObservation>::new();
        for observation in observations {
            observation.validate()?;
            let key = observation.observation_id.to_string();
            if let Some(previous) = seen.get(&key) {
                if previous != &observation {
                    return Err(CompositionError::Serialization(
                        "conflicting parent observation".into(),
                    ));
                }
                continue;
            }
            let identity = &observation.facts.identity;
            let id = identity.attempt_id.clone();
            let view = views
                .entry(id.clone())
                .or_insert_with(|| CompositionParentView {
                    attempt_id: id,
                    binding: identity.binding.clone(),
                    recorded_at_unix_nanos: identity.attempt_started_at_unix_nanos,
                    child_attempt: None,
                    parent_failures: Vec::new(),
                    parent_cleanup: Vec::new(),
                    parent_context_valid: true,
                });
            if view.binding != identity.binding {
                return Err(CompositionError::Serialization(
                    "parent/child composition binding conflict".into(),
                ));
            }
            if let Some(previous) = view.parent_failures.first().or(view.parent_cleanup.first())
                && previous.facts.identity != *identity
            {
                return Err(CompositionError::Serialization(
                    "parent observation nonce/owner/supervisor conflict".into(),
                ));
            }
            if let Some(child) = &view.child_attempt {
                if let Some(receipt) = &child.supervisor_receipt {
                    if let Some(registered) = &identity.registered_receipt {
                        let mut expected = registered.clone();
                        expected.execution_records_digest =
                            receipt.execution_records_digest.clone();
                        expected.descendants_reaped_to_echild =
                            receipt.descendants_reaped_to_echild;
                        if &expected != receipt {
                            return Err(CompositionError::Serialization(
                                "raw child receipt changed its parent binding".into(),
                            ));
                        }
                    }
                    if receipt.attempt_id != identity.attempt_id
                        || receipt.run_nonce != identity.run_nonce
                        || receipt.owner != identity.owner
                        || receipt.runtime_version != identity.binding.verifier.runtime_version
                        || receipt.runtime_digest != identity.binding.verifier.runtime_digest
                        || receipt.supervisor.process_id != identity.child_pid
                        || identity
                            .observed_supervisor
                            .as_ref()
                            .is_some_and(|supervisor| supervisor != &receipt.supervisor)
                        || receipt.command_plan_digest != identity.command_plan_digest
                    {
                        return Err(CompositionError::Serialization(
                            "parent observation does not bind the raw child receipt".into(),
                        ));
                    }
                } else if child.processes_spawned != 0
                    || !child.execution_records.is_empty()
                    || child.passed
                {
                    return Err(CompositionError::Serialization(
                        "unbound child execution cannot join a parent observation".into(),
                    ));
                }
            }
            view.recorded_at_unix_nanos = identity.attempt_started_at_unix_nanos;
            match &observation.facts.event {
                CompositionParentEvent::Failure { .. } => {
                    view.parent_failures.push(observation.clone())
                }
                CompositionParentEvent::Cleanup { .. } => {
                    view.parent_cleanup.push(observation.clone())
                }
            }
            seen.insert(key, observation);
        }
        for view in views.values() {
            for cleanup in &view.parent_cleanup {
                let CompositionParentEvent::Cleanup {
                    failure_observation_id,
                    facts,
                } = &cleanup.facts.event
                else {
                    unreachable!()
                };
                if !view
                    .parent_failures
                    .iter()
                    .any(|failure| &failure.observation_id == failure_observation_id)
                {
                    return Err(CompositionError::Serialization(
                        "cleanup does not reference its exact parent failure".into(),
                    ));
                }
                for other in &view.parent_cleanup {
                    let CompositionParentEvent::Cleanup { facts: other, .. } = &other.facts.event
                    else {
                        unreachable!()
                    };
                    if facts.child_reaped == Some(true)
                        && other.child_reaped == Some(true)
                        && (facts.exit_code != other.exit_code
                            || facts.termination_signal != other.termination_signal)
                    {
                        return Err(CompositionError::Serialization(
                            "conflicting cleanup exit observations".into(),
                        ));
                    }
                }
            }
        }
        Ok(Self {
            views: views.into_values().collect(),
            registrations: None,
        })
    }

    #[doc(hidden)]
    pub fn with_native_registrations(
        mut self,
        mut registrations: Vec<CompositionSupervisorReceipt>,
    ) -> Result<Self, CompositionError> {
        let mut ids = BTreeSet::new();
        for registration in &registrations {
            if registration.schema_version != 1
                || !ids.insert(registration.attempt_id.clone())
                || registration.run_nonce.is_empty()
                || registration.owner.process_id == 0
                || registration.supervisor.process_id == 0
            {
                return Err(CompositionError::Serialization(
                    "invalid or duplicate native supervisor registration".into(),
                ));
            }
        }
        registrations.sort_unstable_by(|left, right| left.attempt_id.cmp(&right.attempt_id));
        self.registrations = Some(registrations);
        Ok(self)
    }

    fn checked_view(&self, view: &CompositionParentView) -> CompositionParentView {
        let mut result = view.clone();
        result.parent_context_valid =
            self.parent_context_valid(&view.attempt_id, &mut BTreeSet::new());
        result
    }

    pub(super) fn parent_context_valid(&self, id: &str, visiting: &mut BTreeSet<String>) -> bool {
        if visiting.len() >= 128 || !visiting.insert(id.into()) {
            return false;
        }
        let valid =
            self.views
                .iter()
                .find(|view| view.attempt_id == id)
                .is_some_and(|view| {
                    view.parent_failures.is_empty()
                        && view.child_attempt.as_ref().is_some_and(|attempt| {
                            self.scoped_child_receipt_matches_registration(attempt)
                                && attempt
                                    .execution_records
                                    .iter()
                                    .filter(|record| record.reused)
                                    .all(|record| {
                                        record.predecessor_attempt_id.as_deref().is_some_and(
                                            |parent| self.parent_context_valid(parent, visiting),
                                        )
                                    })
                        })
                });
        visiting.remove(id);
        valid
    }

    fn scoped_child_receipt_matches_registration(&self, attempt: &CompositionAttempt) -> bool {
        let Some(actual) = attempt
            .supervisor_receipt
            .as_ref()
            .filter(|receipt| receipt.registered_scope.is_some())
        else {
            return true;
        };
        let Some(registrations) = self.registrations.as_ref() else {
            return false;
        };
        registrations
            .binary_search_by(|receipt| receipt.attempt_id.cmp(&attempt.attempt_id))
            .ok()
            .is_some_and(|index| {
                completed_supervisor_receipt_matches_registration(
                    &attempt.attempt_id,
                    actual,
                    &registrations[index],
                )
            })
    }

    pub fn view_for_attempt(&self, attempt_id: &str) -> Option<CompositionParentView> {
        self.views
            .iter()
            .find(|view| view.attempt_id == attempt_id)
            .map(|view| self.checked_view(view))
    }

    pub fn latest_for_work_item(&self, work_item_id: &str) -> Option<CompositionParentView> {
        self.views
            .iter()
            .filter(|view| {
                view.binding
                    .participant_work_items
                    .iter()
                    .any(|id| id == work_item_id)
            })
            .reduce(later_catalog_view)
            .map(|view| self.checked_view(self.effective_predecessor(view)))
    }

    fn effective_predecessor<'a>(
        &'a self,
        latest: &'a CompositionParentView,
    ) -> &'a CompositionParentView {
        let is_refusal = |view: &CompositionParentView| {
            view.parent_failures.is_empty()
                && view.parent_cleanup.is_empty()
                && view
                    .child_attempt
                    .as_ref()
                    .is_some_and(is_no_worktree_refusal)
        };
        if !is_refusal(latest) {
            return latest;
        }
        let previous = self
            .views
            .iter()
            .filter(|view| {
                same_composition_lineage(&view.binding, &latest.binding) && !is_refusal(view)
            })
            .reduce(later_catalog_view);
        if let Some(previous) = previous
            && prefer_retained_over_refusal(true, previous.child_attempt.as_ref())
        {
            return previous;
        }
        latest
    }

    pub fn latest_for_binding(
        &self,
        binding: &CompositionBinding,
    ) -> Option<CompositionParentView> {
        self.views
            .iter()
            .filter(|view| same_composition_lineage(&view.binding, binding))
            .reduce(later_catalog_view)
            .map(|view| self.checked_view(self.effective_predecessor(view)))
    }
}

#[derive(Debug, Error)]
pub enum CompositionError {
    #[error(transparent)]
    Runtime(#[from] RuntimeCapabilityError),
    #[error("composition binding is invalid: {0}")]
    InvalidBinding(String),
    #[error("composition state I/O failed at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("composition state serialization failed: {0}")]
    Serialization(String),
    #[error("composition interruption handler could not be installed: {0}")]
    InterruptionHandler(String),
    #[error("composition attempt {attempt_id} is still owned by live process {owner_pid}")]
    ActiveAttempt { attempt_id: String, owner_pid: u32 },
    #[error("composition attempt {attempt_id} has no verifiable owner; preserving its worktree")]
    UnknownAttemptOwner { attempt_id: String },
    #[error(
        "composition attempt {attempt_id} still has active verifier process group {process_group_id}; preserving its worktree"
    )]
    ActiveVerifierProcessGroup {
        attempt_id: String,
        process_group_id: u32,
    },
    #[error(
        "composition attempt {attempt_id} still has verifier process {process_id} using its worktree; preserving it"
    )]
    ActiveVerifierDescendant { attempt_id: String, process_id: u32 },
}
