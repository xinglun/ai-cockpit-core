use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReuseCandidate {
    pub receipt: Option<ReusableReceipt>,
    pub current_context: EvidenceContext,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedGateClass {
    Security,
    Scope,
    Governance,
    Coverage,
    SourceBound,
    ProjectCommand,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationReusePolicy {
    Protected(ProtectedGateClass),
    Reusable,
    NeverReuse,
}

pub(super) const MAX_PRIVATE_SUPERVISOR_INPUT_BYTES: usize = 32 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct PrivateSupervisorInput(Vec<u8>);

impl std::fmt::Debug for PrivateSupervisorInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PrivateSupervisorInput")
            .field("byte_count", &self.0.len())
            .finish()
    }
}

impl PrivateSupervisorInput {
    fn new(bytes: Vec<u8>) -> Result<Self, String> {
        if !cfg!(target_os = "linux")
            || bytes.is_empty()
            || bytes.len() > MAX_PRIVATE_SUPERVISOR_INPUT_BYTES
        {
            return Err("private supervisor input is unsupported, empty, or oversized".into());
        }
        Ok(Self(bytes))
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    #[cfg(target_os = "linux")]
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationCommand {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub current_dir: Option<PathBuf>,
    pub dependencies: Vec<String>,
    pub(super) reuse_policy: VerificationReusePolicy,
    pub(super) reuse_candidate: Option<ReuseCandidate>,
    pub(super) logical_identity: Option<(String, Vec<String>)>,
    pub(super) environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    pub(super) clear_environment: bool,
    pub(super) resource_weight: usize,
    pub(super) timeout_seconds: u64,
    pub(super) precise_timeout: Option<Duration>,
    pub(super) private_input: Option<PrivateSupervisorInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCommandInputIdentity {
    pub schema_version: u32,
    pub platform_os: String,
    pub platform_arch: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd_bytes: Option<Vec<u8>>,
    pub resource_weight: usize,
    pub clear_environment: bool,
    pub timeout_seconds: u64,
    pub dependencies: Vec<String>,
    pub environment_complete: bool,
    pub environment_digest: String,
    pub environment_keys_digest: String,
    pub command_digest: String,
}

impl VerificationCommand {
    pub fn new(
        id: &str,
        program: &str,
        args: Vec<String>,
        reuse_policy: VerificationReusePolicy,
    ) -> Self {
        Self {
            id: id.into(),
            program: program.into(),
            args,
            current_dir: None,
            dependencies: Vec::new(),
            reuse_policy,
            reuse_candidate: None,
            logical_identity: None,
            environment: Vec::new(),
            clear_environment: false,
            resource_weight: 1,
            timeout_seconds: DEFAULT_EXECUTION_SECONDS,
            precise_timeout: None,
            private_input: None,
        }
    }

    pub fn new_pinned(
        id: &str,
        execution_program: &str,
        execution_args: Vec<String>,
        logical_program: &str,
        logical_args: Vec<String>,
        reuse_policy: VerificationReusePolicy,
    ) -> Self {
        let mut command = Self::new(id, execution_program, execution_args, reuse_policy);
        command.logical_identity = Some((logical_program.into(), logical_args));
        command
    }

    pub fn with_reuse_candidate(
        mut self,
        receipt: Option<ReusableReceipt>,
        current_context: EvidenceContext,
    ) -> Self {
        self.reuse_candidate = Some(ReuseCandidate {
            receipt,
            current_context,
        });
        self
    }

    pub fn with_current_dir(mut self, current_dir: impl Into<PathBuf>) -> Self {
        self.current_dir = Some(current_dir.into());
        self
    }

    pub fn with_dependencies(mut self, dependencies: Vec<String>) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub fn with_environment(
        mut self,
        environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    ) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_cleared_environment(mut self) -> Self {
        self.clear_environment = true;
        self
    }

    pub fn with_resource_weight(mut self, weight: usize) -> Self {
        self.resource_weight = weight;
        self
    }

    pub fn resource_weight(&self) -> usize {
        self.resource_weight
    }

    pub fn with_timeout_seconds(mut self, timeout_seconds: u64) -> Self {
        self.timeout_seconds = timeout_seconds;
        self.precise_timeout = None;
        self
    }

    pub fn with_nonreusable_timeout(mut self, timeout: Duration) -> Result<Self, String> {
        if self.reuse_policy != VerificationReusePolicy::NeverReuse
            || timeout.is_zero()
            || timeout > Duration::from_secs(MAX_ALLOWED_EXECUTION_SECONDS)
        {
            return Err("precise local timeout requires a non-reusable command and a positive bounded duration".into());
        }
        self.timeout_seconds = timeout.as_secs() + u64::from(timeout.subsec_nanos() != 0);
        self.precise_timeout = (timeout.subsec_nanos() != 0).then_some(timeout);
        Ok(self)
    }

    pub(super) fn timeout(&self) -> Duration {
        self.precise_timeout
            .unwrap_or_else(|| Duration::from_secs(self.timeout_seconds))
    }

    pub fn timeout_seconds(&self) -> u64 {
        self.timeout_seconds
    }

    pub fn with_private_supervised_input(mut self, bytes: Vec<u8>) -> Result<Self, String> {
        if self.reuse_policy != VerificationReusePolicy::NeverReuse {
            return Err("private supervisor input requires a non-reusable command".into());
        }
        self.private_input = Some(PrivateSupervisorInput::new(bytes)?);
        Ok(self)
    }

    pub fn input_identity(&self) -> VerificationCommandInputIdentity {
        let (program, args) = self
            .logical_identity
            .as_ref()
            .map_or((&self.program, &self.args), |(p, a)| (p, a));
        let environment = self
            .environment
            .iter()
            .map(|(k, v)| (k.as_encoded_bytes(), v.as_encoded_bytes()))
            .collect::<Vec<_>>();
        let keys = self
            .environment
            .iter()
            .map(|(k, _)| k.as_encoded_bytes())
            .collect::<Vec<_>>();
        let environment_complete = cfg!(unix)
            && (self.clear_environment
                || std::env::vars_os()
                    .all(|(k, _)| self.environment.iter().any(|(name, _)| name == &k)));
        VerificationCommandInputIdentity {
            schema_version: 1,
            platform_os: std::env::consts::OS.into(),
            platform_arch: std::env::consts::ARCH.into(),
            program: program.clone(),
            args: args.clone(),
            cwd_bytes: self
                .current_dir
                .as_ref()
                .map(|p| p.as_os_str().as_encoded_bytes().to_vec()),
            resource_weight: self.resource_weight,
            clear_environment: self.clear_environment,
            timeout_seconds: self.timeout_seconds,
            dependencies: self.dependencies.clone(),
            environment_complete,
            environment_digest: Digest::sha256_bytes(
                &serde_json::to_vec(&environment).expect("OS environment serializable"),
            )
            .to_string(),
            environment_keys_digest: Digest::sha256_bytes(
                &serde_json::to_vec(&keys).expect("OS keys serializable"),
            )
            .to_string(),
            command_digest: self.command_digest(),
        }
    }

    pub fn full_effective_environment_digest(&self) -> Option<String> {
        if !cfg!(unix) {
            return None;
        }
        let mut environment = if self.clear_environment {
            BTreeMap::new()
        } else {
            std::env::vars_os().collect::<BTreeMap<_, _>>()
        };
        environment.extend(self.environment.iter().cloned());
        let identity = environment
            .iter()
            .map(|(name, value)| (name.as_encoded_bytes(), value.as_encoded_bytes()))
            .collect::<Vec<_>>();
        serde_json::to_vec(&identity)
            .ok()
            .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
    }

    pub fn command_digest(&self) -> String {
        let current_dir = self
            .current_dir
            .as_ref()
            .map(|path| path.as_os_str().as_encoded_bytes());
        let (program, args) = self
            .logical_identity
            .as_ref()
            .map_or((&self.program, &self.args), |(program, args)| {
                (program, args)
            });
        let environment = self
            .environment
            .iter()
            .map(|(key, value)| (key.as_encoded_bytes(), value.as_encoded_bytes()))
            .collect::<Vec<_>>();
        let identity = serde_json::to_vec(&(
            program,
            args,
            current_dir,
            self.resource_weight,
            self.timeout_seconds,
            self.clear_environment,
            environment,
        ))
        .expect("verification command identity is serializable");
        let base = Digest::sha256_bytes(&identity);
        self.private_input.as_ref().map_or_else(
            || base.to_string(),
            |input| {
                Digest::sha256_bytes(
                    &serde_json::to_vec(&(
                        "private-supervisor-input-v1",
                        base.to_string(),
                        Digest::sha256_bytes(&input.0).to_string(),
                    ))
                    .expect("private descriptor identity is serializable"),
                )
                .to_string()
            },
        )
    }

    pub fn reuse_policy(&self) -> &VerificationReusePolicy {
        &self.reuse_policy
    }

    pub(super) fn is_protected(&self) -> bool {
        matches!(&self.reuse_policy, VerificationReusePolicy::Protected(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedAction {
    Reuse,
    Execute,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedState {
    Fresh,
    Stale,
    Unknown,
    NotApplicable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedReason {
    Evidence(ReuseReason),
    ReuseNotConfigured,
    DependencyRerunRequired,
}

impl PlannedReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Evidence(ReuseReason::FreshExactBinding) => "fresh_exact_binding",
            Self::Evidence(ReuseReason::ProtectedNode) => "protected_node",
            Self::Evidence(ReuseReason::EvidenceMissing) => "evidence_missing",
            Self::Evidence(ReuseReason::ReceiptInvalid) => "receipt_invalid",
            Self::Evidence(ReuseReason::ReceiptFailed) => "receipt_failed",
            Self::Evidence(ReuseReason::ReceiptFromFuture) => "receipt_from_future",
            Self::Evidence(ReuseReason::EvidenceExpired) => "evidence_expired",
            Self::Evidence(ReuseReason::BindingMismatch) => "binding_mismatch",
            Self::ReuseNotConfigured => "reuse_not_configured",
            Self::DependencyRerunRequired => "dependency_rerun_required",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedSatisfaction {
    Execution,
    ReusedReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedVerificationCommand {
    pub command: VerificationCommand,
    pub action: PlannedAction,
    pub state: PlannedState,
    pub reason: PlannedReason,
    pub binding_mismatches: Vec<String>,
    pub receipt_id: Option<String>,
    pub satisfied_by: PlannedSatisfaction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationExecutionPlan {
    pub(super) commands: Vec<PlannedVerificationCommand>,
    pub(super) planning_elapsed_ms: u128,
}

impl VerificationExecutionPlan {
    pub fn commands(&self) -> &[PlannedVerificationCommand] {
        &self.commands
    }

    pub fn planning_elapsed_ms(&self) -> u128 {
        self.planning_elapsed_ms
    }

    pub fn cost_estimate(
        &self,
        max_workers: usize,
        max_resource_units: usize,
    ) -> VerificationCostEstimate {
        let nodes_planned = self.commands.len();
        let nodes_to_execute = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .count();
        let nodes_reused = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Reuse)
            .count();
        let resource_units = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .map(|entry| entry.command.resource_weight)
            .sum();
        let mut unknowns = Vec::new();
        if max_workers == 0 {
            unknowns.push("worker_budget_unknown".into());
        }
        if max_resource_units == 0 {
            unknowns.push("resource_budget_unknown".into());
        }
        if max_resource_units > 0 && resource_units > max_resource_units {
            unknowns.push("resource_budget_exceeded".into());
        }
        if self
            .commands
            .iter()
            .any(|entry| entry.state == PlannedState::Unknown)
        {
            unknowns.push("verification_state_unknown".into());
        }
        let confidence = if max_workers == 0 || max_resource_units == 0 {
            VerificationCostConfidence::Unknown
        } else if unknowns.is_empty() {
            VerificationCostConfidence::Complete
        } else {
            VerificationCostConfidence::Partial
        };
        let estimated_parallelism = if nodes_to_execute == 0 {
            0
        } else {
            max_workers.min(nodes_to_execute)
        };
        VerificationCostEstimate {
            schema_version: VERIFICATION_COST_SCHEMA_VERSION,
            confidence,
            nodes_planned,
            nodes_to_execute,
            nodes_reused,
            resource_units,
            estimated_parallelism,
            planning_elapsed_ms: self.planning_elapsed_ms,
            advisory_only: true,
            unknowns,
        }
    }
}

pub fn plan_verification_commands(
    commands: Vec<VerificationCommand>,
    now_epoch_seconds: i64,
) -> Result<VerificationExecutionPlan, ExecutionError> {
    let started = Instant::now();
    let mut graph = VerificationGraph::default();
    let mut by_id = BTreeMap::new();
    for command in commands {
        validate_timeout_seconds(command.timeout_seconds, &command.id)?;
        graph.add(VerificationNode::new(
            &command.id,
            if command.is_protected() {
                VerificationNodeKind::Protected
            } else if command.reuse_policy == VerificationReusePolicy::Reusable {
                VerificationNodeKind::Reusable
            } else {
                VerificationNodeKind::ProjectCommand
            },
            command.dependencies.clone(),
        ))?;
        by_id.insert(command.id.clone(), command);
    }

    let order = graph.plan()?;
    let mut actions = BTreeMap::new();
    let mut planned = Vec::with_capacity(order.len());
    for id in order {
        let command = by_id.remove(&id).expect("planned command exists");
        let (mut action, mut state, mut reason, receipt_id) =
            classify_command(&command, now_epoch_seconds);

        if action == PlannedAction::Reuse
            && command
                .dependencies
                .iter()
                .any(|dependency| actions.get(dependency) == Some(&PlannedAction::Execute))
        {
            action = PlannedAction::Execute;
            state = PlannedState::Stale;
            reason = PlannedReason::DependencyRerunRequired;
        }
        let binding_mismatches = if reason == PlannedReason::Evidence(ReuseReason::BindingMismatch)
        {
            binding_mismatch_fields(&command)
        } else {
            Vec::new()
        };
        actions.insert(id, action.clone());
        planned.push(PlannedVerificationCommand {
            command,
            satisfied_by: if action == PlannedAction::Reuse {
                PlannedSatisfaction::ReusedReceipt
            } else {
                PlannedSatisfaction::Execution
            },
            action,
            state,
            reason,
            binding_mismatches,
            receipt_id,
        });
    }
    Ok(VerificationExecutionPlan {
        commands: planned,
        planning_elapsed_ms: started.elapsed().as_millis(),
    })
}

pub(super) fn classify_command(
    command: &VerificationCommand,
    now_epoch_seconds: i64,
) -> (PlannedAction, PlannedState, PlannedReason, Option<String>) {
    if matches!(&command.reuse_policy, VerificationReusePolicy::Protected(_)) {
        return (
            PlannedAction::Execute,
            PlannedState::Unknown,
            PlannedReason::Evidence(ReuseReason::ProtectedNode),
            None,
        );
    }
    if command.reuse_policy == VerificationReusePolicy::NeverReuse {
        return (
            PlannedAction::Execute,
            PlannedState::NotApplicable,
            PlannedReason::ReuseNotConfigured,
            None,
        );
    }
    let Some(candidate) = &command.reuse_candidate else {
        return (
            PlannedAction::Execute,
            PlannedState::Unknown,
            PlannedReason::Evidence(ReuseReason::EvidenceMissing),
            None,
        );
    };
    let mut current_context = candidate.current_context.clone();
    current_context.command_digest = command.command_digest();
    let decision = decide_reuse(
        candidate.receipt.as_ref(),
        &current_context,
        &command.id,
        now_epoch_seconds,
        false,
    );
    let receipt_id = candidate
        .receipt
        .as_ref()
        .map(|receipt| receipt.receipt_id.clone());
    (
        match decision.action {
            ReuseAction::Reuse => PlannedAction::Reuse,
            ReuseAction::Execute => PlannedAction::Execute,
        },
        match decision.state {
            ReuseState::Fresh => PlannedState::Fresh,
            ReuseState::Stale => PlannedState::Stale,
            ReuseState::Unknown => PlannedState::Unknown,
        },
        PlannedReason::Evidence(decision.reason),
        receipt_id,
    )
}

pub(super) fn binding_mismatch_fields(command: &VerificationCommand) -> Vec<String> {
    let Some(candidate) = &command.reuse_candidate else {
        return Vec::new();
    };
    let Some(receipt) = &candidate.receipt else {
        return Vec::new();
    };
    let mut current = candidate.current_context.clone();
    current.command_digest = command.command_digest();
    let recorded = &receipt.context;
    [
        (
            "contentDigest",
            recorded.content_digest != current.content_digest,
        ),
        (
            "diff.baseCommit",
            recorded.diff.base_commit != current.diff.base_commit,
        ),
        (
            "diff.headCommit",
            recorded.diff.head_commit != current.diff.head_commit,
        ),
        (
            "diff.changedPathsDigest",
            recorded.diff.changed_paths_digest != current.diff.changed_paths_digest,
        ),
        (
            "environmentDigest",
            recorded.environment_digest != current.environment_digest,
        ),
        (
            "commandDigest",
            recorded.command_digest != current.command_digest,
        ),
        ("scopeDigest", recorded.scope_digest != current.scope_digest),
        (
            "governanceDigest",
            recorded.governance_digest != current.governance_digest,
        ),
        (
            "toolchainDigest",
            recorded.toolchain_digest != current.toolchain_digest,
        ),
        (
            "policyDigest",
            recorded.policy_digest != current.policy_digest,
        ),
        (
            "profileDigest",
            recorded.profile_digest != current.profile_digest,
        ),
        ("stage", recorded.stage != current.stage),
        ("runner", recorded.runner != current.runner),
    ]
    .into_iter()
    .filter_map(|(field, differs)| differs.then_some(field.to_owned()))
    .collect()
}

pub(super) fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}
