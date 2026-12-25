use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceOrigin {
    DeclaredInput,
    DirectScriptArgument,
    ExplicitPathArgument,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
pub enum FileObservation {
    Observed {
        content_digest: cockpit_core::Digest,
        byte_count: usize,
    },
    Unavailable,
    OutsideObservationScope,
    ObservationBudgetExhausted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ObservedReference {
    pub reference: String,
    pub origins: std::collections::BTreeSet<ReferenceOrigin>,
    pub observation: FileObservation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputObservations {
    pub schema_version: u32,
    pub unsupported_cwd: bool,
    pub invalid_declared_reference: bool,
    pub truncated: bool,
    pub references: Vec<ObservedReference>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExplicitEffectObservation {
    pub reference: String,
    pub before: FileObservation,
    pub after: FileObservation,
    pub current_required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PartialExecutionObservation {
    pub schema_version: u32,
    pub inputs_before: InputObservations,
    pub inputs_after: InputObservations,
    pub executable_digest_before: Option<String>,
    pub executable_digest_after: Option<String>,
    pub effects: Vec<ExplicitEffectObservation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationExecutionRecord {
    pub node_id: String,
    pub command_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_execution_observation: Option<PartialExecutionObservation>,
    #[serde(default)]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub deadline_ms: u128,
    pub spawned: bool,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_result: Option<ObservedCommandResult>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unmanaged_descendants_unproved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_uncertainty: Option<CleanupUncertainty>,
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub termination_signal: Option<i32>,
    #[serde(rename = "stdout")]
    pub stdout_hex: String,
    #[serde(rename = "stderr")]
    pub stderr_hex: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub timed_out: bool,
    pub elapsed_ms: u128,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_output_capture: Option<TaskOutputCaptureRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedOutputStream {
    pub bytes_written: u64,
    pub sha256: String,
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutputCaptureRecord {
    pub max_bytes: u64,
    pub stdout: CapturedOutputStream,
    pub stderr: CapturedOutputStream,
    pub complete: bool,
}

pub fn task_output_capture_paths(directory: &Path, node_id: &str) -> (PathBuf, PathBuf) {
    let digest = Digest::sha256_bytes(node_id.as_bytes()).to_string();
    let name = digest.strip_prefix("sha256:").unwrap_or(&digest);
    (
        directory.join(format!("{name}.stdout")),
        directory.join(format!("{name}.stderr")),
    )
}

pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservedCommandResult {
    Succeeded,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticSummary {
    pub severity: String,
    pub code: Option<String>,
    pub message: String,
    pub occurrences: usize,
    pub node_ids: Vec<String>,
}

pub(super) type DiagnosticGroups =
    BTreeMap<(String, Option<String>, String), (usize, BTreeSet<String>)>;

pub fn summarize_diagnostics(records: &[VerificationExecutionRecord]) -> Vec<DiagnosticSummary> {
    let mut grouped = DiagnosticGroups::new();
    for record in records {
        let Some(bytes) = decode_hex_bytes(&record.stderr_hex) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let text = strip_ansi_sequences(&text);
        let mut current_diagnostic: Option<(String, Option<String>, String)> = None;
        for line in text.lines() {
            if let Some((severity, code, message)) = parse_diagnostic_root(line) {
                if let Some(previous) = current_diagnostic.take() {
                    record_diagnostic(&mut grouped, previous, &record.node_id);
                }
                current_diagnostic = Some((severity, code, message));
                continue;
            }
            if let Some((_, code, _)) = current_diagnostic.as_mut()
                && code.is_none()
                && (line.contains("#[warn(")
                    || line.contains("#[deny(")
                    || line.contains("#[forbid("))
                && let Some(lint) = clippy_code(line)
            {
                *code = Some(lint);
            }
        }
        if let Some(diagnostic) = current_diagnostic {
            record_diagnostic(&mut grouped, diagnostic, &record.node_id);
        }
    }
    grouped
        .into_iter()
        .map(
            |((severity, code, message), (occurrences, node_ids))| DiagnosticSummary {
                severity,
                code,
                message,
                occurrences,
                node_ids: node_ids.into_iter().collect(),
            },
        )
        .collect()
}

pub(super) fn record_diagnostic(
    grouped: &mut DiagnosticGroups,
    diagnostic: (String, Option<String>, String),
    node_id: &str,
) {
    let entry = grouped.entry(diagnostic).or_default();
    entry.0 += 1;
    entry.1.insert(node_id.to_owned());
}

pub(super) fn decode_hex_bytes(value: &str) -> Option<Vec<u8>> {
    value
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let [high, low] = pair else {
                return None;
            };
            let high = ascii_hex_digit(*high)?;
            let low = ascii_hex_digit(*low)?;
            Some((high << 4) | low)
        })
        .collect()
}

pub(super) fn ascii_hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(super) fn strip_ansi_sequences(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for character in chars.by_ref() {
                if ('@'..='~').contains(&character) {
                    break;
                }
            }
        } else {
            output.push(character);
        }
    }
    output
}

pub(super) fn parse_diagnostic_root(line: &str) -> Option<(String, Option<String>, String)> {
    let line = line.trim();
    let (severity, remainder) = ["warning", "error"]
        .into_iter()
        .find_map(|severity| line.strip_prefix(severity).map(|rest| (severity, rest)))?;
    let (code, message) = if let Some(rest) = remainder.strip_prefix('[') {
        let (code, message) = rest.split_once("]:")?;
        (Some(code.trim().to_owned()), message.trim())
    } else {
        (None, remainder.strip_prefix(':')?.trim())
    };
    if message.is_empty() || is_compiler_summary(message) {
        return None;
    }
    Some((severity.to_owned(), code, message.to_owned()))
}

pub(super) fn is_compiler_summary(message: &str) -> bool {
    message.starts_with("could not compile ")
        || message.starts_with("aborting due to ")
        || (message.starts_with('`')
            && message.contains(" generated ")
            && (message.contains(" warning") || message.contains(" error")))
}

pub(super) fn clippy_code(line: &str) -> Option<String> {
    let suffix = line.split_once("clippy::")?.1;
    let lint = suffix
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect::<String>();
    (!lint.is_empty()).then(|| format!("clippy::{lint}"))
}

pub const VERIFICATION_COVERAGE_MANIFEST_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCoverageManifest {
    pub schema_version: u32,
    pub source_program: String,
    pub source_args: Vec<String>,
    pub planning_program: String,
    pub planning_args: Vec<String>,
    pub planning_processes_spawned: usize,
    pub metadata_digest: String,
    pub workspace_members: Vec<String>,
    pub node_ids: Vec<String>,
    pub command_digests: Vec<String>,
}

impl VerificationCoverageManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != VERIFICATION_COVERAGE_MANIFEST_SCHEMA_VERSION {
            return Err(format!(
                "unsupported verification coverage manifest schema {}",
                self.schema_version
            ));
        }
        if self.source_program.trim().is_empty()
            || self.planning_program.trim().is_empty()
            || self.planning_processes_spawned != 1
            || !is_sha256_digest(&self.metadata_digest)
            || self.workspace_members.is_empty()
            || self.workspace_members.len() != self.node_ids.len()
            || self.workspace_members.len() != self.command_digests.len()
        {
            return Err("verification coverage manifest identity or cardinality is invalid".into());
        }
        if self
            .workspace_members
            .windows(2)
            .any(|pair| pair[0] >= pair[1])
            || self.node_ids.windows(2).any(|pair| pair[0] >= pair[1])
            || self
                .workspace_members
                .iter()
                .any(|member| member.trim().is_empty())
            || self.node_ids.iter().any(|node| node.trim().is_empty())
        {
            return Err("verification coverage manifest members must be sorted and unique".into());
        }
        if self
            .workspace_members
            .iter()
            .zip(&self.node_ids)
            .any(|(member, node)| !node.ends_with(&format!("-package-{member}")))
            || self
                .command_digests
                .iter()
                .any(|digest| !is_sha256_digest(digest))
        {
            return Err("verification coverage manifest node/member mapping is invalid".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationReceipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    pub results: Vec<VerificationResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub execution_records: Vec<VerificationExecutionRecord>,
    pub receipt_candidates: Vec<ReusableReceipt>,
    pub nodes_planned: usize,
    pub nodes_executed: usize,
    pub nodes_reused: usize,
    pub rerun_stale: usize,
    pub rerun_unknown: usize,
    pub protected_nodes_executed: usize,
    pub protected_nodes_skipped: usize,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub processes_spawned: usize,
    #[serde(default)]
    pub max_concurrent_processes: usize,
    pub process_spawn_failures: usize,
    pub git_calls: usize,
    pub files_read: usize,
    pub files_hashed: usize,
    pub elapsed_ms: u128,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_receipt: Option<VerificationPlanReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_observation: Option<VerificationCostObservation>,
}

pub const VERIFICATION_COST_SCHEMA_VERSION: u32 = 1;

pub(super) fn is_sha256_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    cockpit_core::lower_hex::has_width(hex, &[64])
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationCostConfidence {
    Complete,
    Partial,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCostEstimate {
    pub schema_version: u32,
    pub confidence: VerificationCostConfidence,
    pub nodes_planned: usize,
    pub nodes_to_execute: usize,
    pub nodes_reused: usize,
    pub resource_units: usize,
    pub estimated_parallelism: usize,
    pub planning_elapsed_ms: u128,
    pub advisory_only: bool,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCostObservation {
    pub schema_version: u32,
    pub confidence: VerificationCostConfidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_digest: Option<String>,
    pub nodes_planned: usize,
    pub nodes_executed: usize,
    pub nodes_reused: usize,
    pub protected_nodes_executed: usize,
    pub processes_spawned: usize,
    pub max_concurrent_processes: usize,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub elapsed_ms: u128,
    pub passed: bool,
    pub advisory_only: bool,
    pub unknowns: Vec<String>,
}

impl VerificationReceipt {
    pub fn cost_observation(&self) -> VerificationCostObservation {
        let mut observation = self.derive_cost_observation();
        if let Some(cached) = &self.cost_observation
            && self.validate_cost_observation(cached).is_err()
        {
            observation.confidence = VerificationCostConfidence::Unknown;
            observation.unknowns.push("cost_observation_invalid".into());
        }
        observation.unknowns.sort();
        observation.unknowns.dedup();
        observation
    }

    pub fn validate_cost_observation(
        &self,
        observation: &VerificationCostObservation,
    ) -> Result<(), CostObservationError> {
        if observation != &self.derive_cost_observation() {
            return Err(CostObservationError::Mismatch);
        }
        Ok(())
    }

    fn derive_cost_observation(&self) -> VerificationCostObservation {
        let mut unknowns = Vec::new();
        if self
            .repository_id
            .as_deref()
            .is_none_or(|value| !is_sha256_digest(value))
        {
            unknowns.push("repository_identity_unknown".into());
            if self.repository_id.is_some() {
                unknowns.push("repository_identity_invalid".into());
            }
        }
        if self.runtime_version.as_deref().is_none_or(str::is_empty)
            || self
                .runtime_digest
                .as_deref()
                .is_none_or(|value| !is_sha256_digest(value))
        {
            unknowns.push("runtime_identity_unknown".into());
            if self.runtime_version.as_deref().is_some_and(str::is_empty)
                || self
                    .runtime_digest
                    .as_deref()
                    .is_some_and(|value| !is_sha256_digest(value))
            {
                unknowns.push("runtime_identity_invalid".into());
            }
        }
        VerificationCostObservation {
            schema_version: VERIFICATION_COST_SCHEMA_VERSION,
            confidence: if unknowns.is_empty() {
                VerificationCostConfidence::Complete
            } else {
                VerificationCostConfidence::Unknown
            },
            repository_id: self.repository_id.clone(),
            runtime_version: self.runtime_version.clone(),
            runtime_digest: self.runtime_digest.clone(),
            nodes_planned: self.nodes_planned,
            nodes_executed: self.nodes_executed,
            nodes_reused: self.nodes_reused,
            protected_nodes_executed: self.protected_nodes_executed,
            processes_spawned: self.processes_spawned,
            max_concurrent_processes: self.max_concurrent_processes,
            planning_elapsed_ms: self.planning_elapsed_ms,
            execution_elapsed_ms: self.execution_elapsed_ms,
            elapsed_ms: self.elapsed_ms,
            passed: self.passed,
            advisory_only: true,
            unknowns,
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CostObservationError {
    #[error("persisted cost observation does not match its execution receipt")]
    Mismatch,
}

pub const VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationPlanReceipt {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    pub stage: cockpit_protocol::VerificationStage,
    pub initial_tier: cockpit_protocol::VerificationTier,
    pub final_tier: cockpit_protocol::VerificationTier,
    pub assurance: cockpit_protocol::EvidenceAssurance,
    #[serde(default)]
    pub required_tier: Option<cockpit_protocol::VerificationTier>,
    #[serde(default)]
    pub required_assurance: Option<cockpit_protocol::EvidenceAssurance>,
    #[serde(default)]
    pub policy_refs: Vec<String>,
    #[serde(default)]
    pub affected_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency_confidence: Option<DependencyConfidence>,
    pub selection_reasons: Vec<String>,
    pub executed_nodes: Vec<String>,
    pub reused_nodes: Vec<String>,
    pub shared_nodes: Vec<String>,
    pub escalations: Vec<String>,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub saved_executions: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_manifest: Option<VerificationCoverageManifest>,
}

impl VerificationPlanReceipt {
    pub fn new(
        stage: cockpit_protocol::VerificationStage,
        initial_tier: cockpit_protocol::VerificationTier,
        final_tier: cockpit_protocol::VerificationTier,
        assurance: cockpit_protocol::EvidenceAssurance,
        selection_reasons: Vec<String>,
        escalations: Vec<String>,
    ) -> Result<Self, String> {
        if final_tier.rank() < initial_tier.rank() {
            return Err("verification tier downgrade requires an explicit decision".into());
        }
        Ok(Self {
            schema_version: VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION,
            work_item_id: None,
            repository_id: None,
            repository_snapshot_digest: None,
            base_revision: None,
            timeout_seconds: None,
            stage,
            initial_tier,
            final_tier,
            assurance,
            required_tier: None,
            required_assurance: None,
            policy_refs: Vec::new(),
            affected_paths: Vec::new(),
            dependency_confidence: None,
            selection_reasons,
            executed_nodes: Vec::new(),
            reused_nodes: Vec::new(),
            shared_nodes: Vec::new(),
            escalations,
            planning_elapsed_ms: 0,
            execution_elapsed_ms: 0,
            saved_executions: 0,
            coverage_manifest: None,
        })
    }

    pub fn validate_monotonic(&self) -> Result<(), String> {
        if self.schema_version != VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION {
            return Err(format!(
                "unsupported verification plan receipt schema {}",
                self.schema_version
            ));
        }
        if self.final_tier.rank() < self.initial_tier.rank() {
            return Err("verification tier downgrade requires an explicit decision".into());
        }
        if let Some(timeout_seconds) = self.timeout_seconds {
            validate_timeout_seconds(timeout_seconds, "plan-receipt")
                .map_err(|error| error.to_string())?;
        }
        if let Some(required_tier) = self.required_tier
            && self.final_tier.rank() < required_tier.rank()
        {
            return Err("verification plan does not satisfy its required tier".into());
        }
        if let Some(required_assurance) = self.required_assurance
            && self.assurance.rank() < required_assurance.rank()
        {
            return Err("verification plan does not satisfy its required assurance".into());
        }
        Ok(())
    }
}
