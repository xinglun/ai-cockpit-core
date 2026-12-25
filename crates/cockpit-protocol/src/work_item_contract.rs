use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContractIntent {
    Text(String),
    Structured(ContractIntentDetails),
}

impl Default for ContractIntent {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl From<String> for ContractIntent {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for ContractIntent {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

impl ContractIntent {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(value) => value.trim().is_empty(),
            Self::Structured(value) => value.is_empty(),
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            Self::Structured(_) => None,
        }
    }

    pub fn structured(&self) -> Option<&ContractIntentDetails> {
        match self {
            Self::Text(_) => None,
            Self::Structured(value) => Some(value),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractIntentDetails {
    #[serde(default)]
    pub business_goal: Option<String>,
    #[serde(default)]
    pub user_goal: Option<String>,
    #[serde(default)]
    pub problem: Option<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub non_goals: Vec<String>,
    #[serde(default)]
    pub rationale: Option<String>,
}

impl ContractIntentDetails {
    fn is_empty(&self) -> bool {
        self.business_goal
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
            && self
                .user_goal
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            && self
                .problem
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            && self.constraints.is_empty()
            && self.non_goals.is_empty()
            && self
                .rationale
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioCoverageEntry {
    pub scenario: String,
    pub required: bool,
    pub status: String,
    pub evidence: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub expected: Option<String>,
    #[serde(default)]
    pub expected_result: Option<String>,
    #[serde(default)]
    pub expected_outcome: Option<String>,
    #[serde(default)]
    pub verification_plan: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl ScenarioCoverageEntry {
    pub fn expected_text(&self) -> Option<&str> {
        self.expected
            .as_deref()
            .or(self.expected_result.as_deref())
            .or(self.expected_outcome.as_deref())
    }

    pub fn validate_initial_plan(&self, index: usize, errors: &mut Vec<String>) {
        self.validate(index, errors);
        if self.status != "unverified" || !self.evidence.is_empty() {
            errors.push(format!(
                "scenarioCoverage[{index}] initial plan must be unverified with empty evidence"
            ));
        }
    }

    fn validate(&self, index: usize, errors: &mut Vec<String>) {
        let prefix = format!("scenarioCoverage[{index}]");
        if self.scenario.trim().is_empty() {
            errors.push(format!("{prefix}.scenario is required"));
        }
        if !matches!(
            self.status.as_str(),
            "verified" | "unverified" | "not_applicable"
        ) {
            errors.push(format!(
                "{prefix}.status must be verified, unverified, or not_applicable"
            ));
        }
        if self.evidence.iter().any(|item| item.trim().is_empty()) {
            errors.push(format!(
                "{prefix}.evidence must contain only non-empty strings"
            ));
        }
        if self.status == "verified" && self.evidence.is_empty() {
            errors.push(format!(
                "{prefix}.evidence must contain at least one item when status is verified"
            ));
        }
        if self.status == "not_applicable"
            && self
                .reason
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
        {
            errors.push(format!(
                "{prefix}.reason is required when status is not_applicable"
            ));
        }
        for (name, value) in [
            ("reason", self.reason.as_deref()),
            ("expected", self.expected.as_deref()),
            ("expectedResult", self.expected_result.as_deref()),
            ("expectedOutcome", self.expected_outcome.as_deref()),
            ("verificationPlan", self.verification_plan.as_deref()),
            ("description", self.description.as_deref()),
        ] {
            if value.is_some_and(|value| value.trim().is_empty()) {
                errors.push(format!("{prefix}.{name} must be non-empty when provided"));
            }
        }
    }
}

pub fn validate_scenario_coverage_projection(
    value: &serde_json::Value,
) -> Result<Vec<ScenarioCoverageEntry>, Vec<String>> {
    let entries: Vec<ScenarioCoverageEntry> = serde_json::from_value(value.clone())
        .map_err(|error| vec![format!("scenarioCoverage has invalid shape: {error}")])?;
    let mut errors = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        entry.validate(index, &mut errors);
        if !names.insert(entry.scenario.clone()) {
            errors.push(format!(
                "scenarioCoverage contains duplicate scenario {}",
                entry.scenario
            ));
        }
    }
    if errors.is_empty() {
        Ok(entries)
    } else {
        Err(errors)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContractSource {
    Legacy(String),
    Structured(ContractSourceDetails),
}

impl From<String> for ContractSource {
    fn from(value: String) -> Self {
        Self::Legacy(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractSourceDetails {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VerificationDeclaration {
    Legacy(String),
    Check(VerificationCheck),
}

impl From<String> for VerificationDeclaration {
    fn from(value: String) -> Self {
        Self::Legacy(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCheck {
    pub check: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers_scenarios: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub covers_constraints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractRiskAssessment {
    pub level: String,
    #[serde(default)]
    pub risk_types: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractAgentCapability {
    pub can_implement: bool,
    pub can_verify: bool,
    pub needs_human_decision: bool,
    #[serde(default)]
    pub blocked_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractExecutionDecision {
    pub status: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckpointPolicy {
    #[serde(default = "default_checkpoint_policy_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_checkpoint_policy_profile")]
    pub profile: String,
    #[serde(default)]
    pub required_before_finish: bool,
    #[serde(default)]
    pub required_stages: Vec<String>,
    #[serde(default)]
    pub required_checks: Vec<String>,
}

fn default_checkpoint_policy_schema_version() -> u32 {
    1
}

fn default_checkpoint_policy_profile() -> String {
    "standard".into()
}

impl CheckpointPolicy {
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push("checkpointPolicy.schemaVersion must be 1".into());
        }
        if !matches!(
            self.profile.as_str(),
            "light" | "standard" | "strict" | "release"
        ) {
            errors.push(
                "checkpointPolicy.profile must be light, standard, strict, or release".into(),
            );
        }
        let allowed_stages = ["before_edit", "before_finish"];
        for stage in &self.required_stages {
            if !allowed_stages.contains(&stage.as_str()) {
                errors.push(format!(
                    "checkpointPolicy.requiredStages contains unsupported stage {stage}"
                ));
            }
        }
        if self
            .required_stages
            .windows(2)
            .any(|pair| pair[0] == pair[1])
        {
            errors.push("checkpointPolicy.requiredStages must not contain duplicates".into());
        }
        if self.required_before_finish && self.required_stages.is_empty() {
            errors.push(
                "checkpointPolicy.requiredStages is required when requiredBeforeFinish is true"
                    .into(),
            );
        }
        if self
            .required_checks
            .iter()
            .any(|check| check.trim().is_empty())
        {
            errors.push("checkpointPolicy.requiredChecks must contain non-empty names".into());
        }
        let mut checks = self.required_checks.clone();
        checks.sort();
        checks.dedup();
        if checks.len() != self.required_checks.len() {
            errors.push("checkpointPolicy.requiredChecks must not contain duplicates".into());
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckpointEvidence {
    #[serde(default = "default_checkpoint_evidence_schema_version")]
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub stage: String,
    pub recorded: bool,
    pub contract_hash: String,
    pub repository_snapshot_digest: Digest,
    pub acceptance_count: u64,
    pub unknown_count: u64,
    pub required_checks: u64,
    pub required_checks_passed: u64,
    #[serde(default)]
    pub original_before_edit_contract_hash: Option<String>,
    #[serde(default)]
    pub previous_contract_hash: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub verification_started: bool,
    #[serde(default)]
    pub invalidated_required_checks: Vec<String>,
    #[serde(default)]
    pub required_checks_passed_at_amendment: Option<u64>,
    pub recorded_at: String,
}

fn default_checkpoint_evidence_schema_version() -> u32 {
    1
}

impl CheckpointEvidence {
    pub fn validate_shape(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        if self.schema_version != 1 {
            errors.push("checkpointEvidence.schemaVersion must be 1".into());
        }
        if self.repository_id.trim().is_empty() {
            errors.push("checkpointEvidence.repositoryId is required".into());
        }
        if self.work_item_id.trim().is_empty() {
            errors.push("checkpointEvidence.workItemId is required".into());
        }
        if !matches!(
            self.stage.as_str(),
            "before_edit" | "before_finish" | "contract_amendment_revalidation"
        ) {
            errors.push("checkpointEvidence.stage is unsupported".into());
        }
        if !self.recorded {
            errors.push("checkpointEvidence.recorded must be true".into());
        }
        if self.contract_hash.trim().is_empty() {
            errors.push("checkpointEvidence.contractHash is required".into());
        }
        if self.recorded_at.trim().is_empty() {
            errors.push("checkpointEvidence.recordedAt is required".into());
        }
        if self.stage == "before_edit" && self.required_checks_passed != 0 {
            errors.push("before_edit checkpointEvidence must have zero passed checks".into());
        }
        if self.stage == "contract_amendment_revalidation" {
            if self
                .original_before_edit_contract_hash
                .as_deref()
                .is_none_or(str::is_empty)
            {
                errors.push(
                    "contract amendment checkpoint requires originalBeforeEditContractHash".into(),
                );
            }
            if self
                .previous_contract_hash
                .as_deref()
                .is_none_or(str::is_empty)
            {
                errors.push("contract amendment checkpoint requires previousContractHash".into());
            }
            if self.reason.as_deref().is_none_or(str::is_empty) {
                errors.push("contract amendment checkpoint requires reason".into());
            }
            if self.required_checks_passed != 0 {
                errors.push(
                    "contract amendment checkpoint must reset requiredChecksPassed to zero".into(),
                );
            }
            if self.verification_started && self.invalidated_required_checks.is_empty() {
                errors.push("post-verification amendment must invalidate required checks".into());
            }
        }
        if self.required_checks_passed > self.required_checks {
            errors.push(
                "checkpointEvidence.requiredChecksPassed cannot exceed requiredChecks".into(),
            );
        }
        if self.verification_started && self.required_checks_passed_at_amendment.is_none() {
            errors.push(
                "verification-started checkpoint amendment requires requiredChecksPassedAtAmendment"
                    .into(),
            );
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightDecisionEvidence {
    pub schema_version: u32,
    pub decision_id: String,
    pub decision: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub contract_digest: Digest,
    pub preflight_decision_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub recorded_at: String,
    pub recorded_by: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BaselineDirtyPath {
    pub path: String,
    pub status: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumePredecessorClosure {
    pub status_closed: bool,
    pub pr_merged: bool,
    pub closure_succeeded: bool,
    pub local_branch_deleted: bool,
    pub remote_branch_deleted: bool,
    pub base_synchronized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeHistoryEntry {
    pub resume_version: u32,
    pub from_base_commit: String,
    pub to_base_commit: String,
    pub base_remote: String,
    pub base_branch: String,
    pub work_branch: String,
    pub recorded_at: String,
    pub prior_contract_digest: Digest,
    pub predecessor_work_item_id: String,
    pub predecessor_merge_commit: String,
    pub predecessor_manifest_path: String,
    pub predecessor_closure: ResumePredecessorClosure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynchronizationCheckpoint {
    pub authorized: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynchronizationHistoryEntry {
    pub synchronization_version: u32,
    pub from_base_commit: String,
    pub to_base_commit: String,
    pub base_remote: String,
    pub base_branch: String,
    pub work_branch: String,
    pub recorded_at: String,
    pub prior_contract_digest: Digest,
    pub prior_summary_digest: Digest,
    pub rebase_head_before: String,
    pub rebase_head_after: String,
    #[serde(default)]
    pub checkpoint_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalIdentityEvidencePayload {
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub pull_request: Option<u64>,
    #[serde(default)]
    pub review_id: Option<u64>,
    #[serde(default)]
    pub commit_sha: Option<String>,
    #[serde(default)]
    pub direct_user_instruction_ref: Option<String>,
    #[serde(default)]
    pub direct_user_instruction_digest: Option<Digest>,
    #[serde(default)]
    pub authorized_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalIdentityEvidence {
    pub schema_version: u32,
    pub approval_type: String,
    pub identity_level: String,
    pub actor: String,
    #[serde(default)]
    pub provider: Option<String>,
    pub evidence: ApprovalIdentityEvidencePayload,
    pub scope: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApprovalEvidence {
    pub approved: bool,
    pub approved_by: String,
    pub reason: String,
    #[serde(default)]
    pub identity_evidence: Option<ApprovalIdentityEvidence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestrictedWriteApproval {
    pub approved: bool,
    pub approved_by: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DestructiveChangePolicy {
    pub allowed: bool,
    pub requires_human_approval: bool,
    #[serde(default)]
    pub allow_patterns: Vec<String>,
    #[serde(default)]
    pub approval_evidence: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewProfile {
    pub schema_version: u32,
    pub permitted_unknown: String,
    pub permitted_cause: String,
    pub assurance: String,
    pub reviewer_actor: String,
    pub authority_source: String,
    pub accept_residual_risk: bool,
}

impl MaterialInspectionReviewProfile {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("materialInspectionReview schemaVersion must be 1".into());
        }
        if self.permitted_unknown != "repository_material_inspection_unavailable" {
            return Err("materialInspectionReview permittedUnknown is unsupported".into());
        }
        if self.permitted_cause != "readable_committed_rust_syntax_unknown" {
            return Err("materialInspectionReview permittedCause is unsupported".into());
        }
        if self.assurance != "self_declared" {
            return Err("materialInspectionReview assurance must be self_declared".into());
        }
        let actor = self.reviewer_actor.strip_prefix("agent:");
        if !actor.is_some_and(|actor| {
            actor.len() <= 128
                && actor
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && actor.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/')
                })
        }) {
            return Err(
                "materialInspectionReview reviewerActor must be a concrete agent actor".into(),
            );
        }
        if self.authority_source.trim().is_empty()
            || self.authority_source.trim() != self.authority_source
        {
            return Err("materialInspectionReview authoritySource must be concrete".into());
        }
        if !self.accept_residual_risk {
            return Err("materialInspectionReview acceptResidualRisk must be true".into());
        }
        Ok(())
    }
}

pub const MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialInspectionReviewDecision {
    AcceptPermittedUnknowns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialInspectionReviewAssurance {
    SelfDeclared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewEvidenceRef {
    pub path: String,
    pub digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewDecisionInput {
    pub schema_version: u32,
    pub decision: MaterialInspectionReviewDecision,
    pub request_digest: Digest,
    pub reviewer_actor: String,
    pub authority_source: String,
    pub assurance: MaterialInspectionReviewAssurance,
    pub evidence_refs: Vec<MaterialInspectionReviewEvidenceRef>,
    pub rationale: String,
    pub residual_risk: String,
}

pub fn material_inspection_review_decision_input_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "description": "Self-declared decision bound to one canonical material-review request. It records no authenticated identity or release approval.",
        "required": [
            "schemaVersion", "decision", "requestDigest", "reviewerActor",
            "authoritySource", "assurance", "evidenceRefs", "rationale", "residualRisk"
        ],
        "properties": {
            "schemaVersion": {"type": "integer", "const": MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION},
            "decision": {"type": "string", "enum": ["accept_permitted_unknowns"]},
            "requestDigest": {"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"},
            "reviewerActor": {"type": "string", "minLength": 1},
            "authoritySource": {"type": "string", "minLength": 1},
            "assurance": {"type": "string", "enum": ["self_declared"]},
            "evidenceRefs": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["path", "digest"],
                    "properties": {
                        "path": {"type": "string", "minLength": 1},
                        "digest": {"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"}
                    }
                }
            },
            "rationale": {"type": "string", "minLength": 1},
            "residualRisk": {"type": "string", "minLength": 1}
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialInspectionReviewDecisionReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub material_manifest_digest: Digest,
    pub profile_digest: Digest,
    pub request_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_source_head: Option<String>,
    pub decision: MaterialInspectionReviewDecision,
    pub reviewer_actor: String,
    pub recorded_by: String,
    pub authority_source: String,
    pub assurance: MaterialInspectionReviewAssurance,
    pub evidence_refs: Vec<MaterialInspectionReviewEvidenceRef>,
    pub rationale: String,
    pub residual_risk: String,
    pub recorded_at: String,
    pub receipt_digest: Digest,
}

impl MaterialInspectionReviewDecisionReceipt {
    pub fn canonical_digest(&self) -> Result<Digest, String> {
        let mut value = serde_json::to_value(self)
            .map_err(|error| format!("cannot encode material review receipt: {error}"))?;
        let fields = value
            .as_object_mut()
            .ok_or_else(|| "material review receipt did not encode as a JSON object".to_owned())?;
        if fields.remove("receiptDigest").is_none() {
            return Err("material review receipt digest field is missing".into());
        }
        digest_json(&("ai-cockpit:material-inspection-review-decision:v1", value))
            .map_err(|error| format!("cannot digest material review receipt: {error}"))
    }

    pub fn validate_integrity(&self) -> Result<(), String> {
        for digest in [
            &self.contract_digest,
            &self.material_manifest_digest,
            &self.profile_digest,
            &self.request_digest,
            &self.receipt_digest,
        ]
        .into_iter()
        .chain(self.evidence_refs.iter().map(|reference| &reference.digest))
        {
            digest
                .as_str()
                .parse::<Digest>()
                .map_err(|_| "material review receipt contains an invalid digest".to_owned())?;
        }
        if self.schema_version != MATERIAL_INSPECTION_REVIEW_DECISION_SCHEMA_VERSION {
            return Err("unsupported material review receipt schema version".into());
        }
        if self.canonical_digest()? != self.receipt_digest {
            return Err("material review receipt digest does not match canonical content".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClassStage {
    Verification,
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceClassStageRequirement {
    pub class: String,
    pub required_from: EvidenceClassStage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceClassStages {
    pub schema_version: u32,
    pub classes: Vec<EvidenceClassStageRequirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FormalVerificationDecision {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemFormalVerification {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommendation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<FormalVerificationDecision>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contract {
    pub protocol_version: u32,
    #[serde(default)]
    pub contract_version: Option<u32>,
    pub repository_id: String,
    #[serde(default)]
    pub work_item_id: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    pub intent: ContractIntent,
    pub goal: String,
    pub scope: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub risk: String,
    pub authority: String,
    pub acceptance_criteria: Vec<String>,
    pub required_evidence_classes: Vec<String>,
    #[serde(default)]
    pub sources: Vec<ContractSource>,
    #[serde(default)]
    pub verification: Vec<VerificationDeclaration>,
    pub base_revision: String,
    pub project_profile_digest: Digest,
    pub repository_snapshot_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_context: Option<ResourceFinalizationContext>,
    #[serde(default)]
    pub base_commit: Option<String>,
    #[serde(default)]
    pub baseline_dirty_paths: Vec<BaselineDirtyPath>,
    #[serde(default)]
    pub archive_sequence: Option<u64>,
    #[serde(default)]
    pub resume_history: Vec<ResumeHistoryEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_decision_path: Option<String>,
    #[serde(default)]
    pub synchronization_checkpoint: Option<SynchronizationCheckpoint>,
    #[serde(default)]
    pub synchronization_history: Vec<SynchronizationHistoryEntry>,
    #[serde(default)]
    pub guidelines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formal_verification: Option<WorkItemFormalVerification>,
    #[serde(default)]
    pub acceptance: Option<Vec<String>>,
    #[serde(default)]
    pub pre_review_warnings: Vec<String>,
    #[serde(default)]
    pub authority_evidence: Option<AuthorityEvidence>,
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default)]
    pub governance_policy: Option<GovernancePolicy>,
    #[serde(default)]
    pub problem_statement: Option<String>,
    #[serde(default)]
    pub risk_assessment: Option<ContractRiskAssessment>,
    #[serde(default)]
    pub agent_capability: Option<ContractAgentCapability>,
    #[serde(default)]
    pub execution_decision: Option<ContractExecutionDecision>,
    #[serde(default)]
    pub destructive_change_policy: Option<DestructiveChangePolicy>,
    #[serde(default)]
    pub rollback_note: Option<String>,
    #[serde(default)]
    pub rollback_plan: Option<serde_json::Value>,
    #[serde(default)]
    pub unknowns: Vec<String>,
    #[serde(default)]
    pub not_codable: Option<bool>,
    #[serde(default)]
    pub scenario_coverage: Option<serde_json::Value>,
    #[serde(default)]
    pub concurrency_boundary: Option<ConcurrencyBoundary>,
    #[serde(default)]
    pub checkpoint_policy: Option<CheckpointPolicy>,
    #[serde(default)]
    pub human_decision_points: Option<serde_json::Value>,
    #[serde(default)]
    pub documentation_impact: Option<serde_json::Value>,
    #[serde(default)]
    pub performance_impact: Option<serde_json::Value>,
    #[serde(default)]
    pub residual_risk_expectation: Option<String>,
    #[serde(default)]
    pub governance_profile: Option<serde_json::Value>,
    #[serde(default)]
    pub requested_operation: Option<String>,
    #[serde(default)]
    pub implementation_surface: Option<serde_json::Value>,
    #[serde(default)]
    pub restricted_write_approval: Option<serde_json::Value>,
    #[serde(default)]
    pub adoption_bootstrap_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_runtime_capabilities: Vec<String>,
}

impl Contract {
    pub fn custom_required_evidence_classes(&self) -> Vec<String> {
        self.required_evidence_classes
            .iter()
            .filter(|class| {
                let normalized = class.to_ascii_lowercase();
                !matches!(
                    normalized.as_str(),
                    "verification"
                        | "verification_receipt"
                        | "verification-receipt"
                        | "delegated_evidence"
                        | "external_evidence"
                ) && !normalized.starts_with("delegated:")
            })
            .cloned()
            .collect()
    }

    pub fn evidence_class_stages(&self) -> Result<Option<EvidenceClassStages>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|profile| profile.get("evidenceClassStages"))
        else {
            return Ok(None);
        };
        let stages: EvidenceClassStages = serde_json::from_value(value.clone())
            .map_err(|error| format!("invalid evidenceClassStages: {error}"))?;
        if stages.schema_version != 1 || stages.classes.is_empty() {
            return Err("evidenceClassStages requires schemaVersion1 and non-empty classes".into());
        }
        let custom = self.custom_required_evidence_classes();
        let mut seen = std::collections::BTreeSet::new();
        for entry in &stages.classes {
            if entry.class.trim().is_empty()
                || entry.class.trim() != entry.class
                || entry.class.chars().any(char::is_control)
                || !custom.contains(&entry.class)
                || custom.iter().filter(|class| *class == &entry.class).count() != 1
                || !seen.insert(entry.class.as_str())
            {
                return Err(format!(
                    "evidenceClassStages class {:?} must name one unique declared custom evidence class",
                    entry.class
                ));
            }
        }
        Ok(Some(stages))
    }

    pub fn custom_evidence_classes_required_at(
        &self,
        boundary: EvidenceClassStage,
    ) -> Result<Vec<String>, String> {
        let stages = self.evidence_class_stages()?;
        let guarded = self
            .required_runtime_capabilities
            .iter()
            .any(|capability| capability == EVIDENCE_CLASS_STAGES_CAPABILITY);
        if stages.is_some() != guarded {
            return Err("evidenceClassStages and evidence-class-stages capability must be declared together".into());
        }
        Ok(self
            .custom_required_evidence_classes()
            .into_iter()
            .filter(|class| {
                boundary == EvidenceClassStage::Finish
                    || !stages.as_ref().is_some_and(|stages| {
                        stages.classes.iter().any(|entry| {
                            &entry.class == class
                                && entry.required_from == EvidenceClassStage::Finish
                        })
                    })
            })
            .collect())
    }

    pub fn task_authorization_policy(&self) -> Result<Option<TaskAuthorizationPolicy>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|p| p.get("taskAuthorization"))
        else {
            return Ok(None);
        };
        let policy: TaskAuthorizationPolicy = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid taskAuthorization: {e}"))?;
        policy.validate()?;
        Ok(Some(policy))
    }

    pub fn development_review_policy(&self) -> Result<Option<DevelopmentReviewPolicy>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(|p| p.get("developmentReview"))
        else {
            return Ok(None);
        };
        let policy: DevelopmentReviewPolicy = serde_json::from_value(value.clone())
            .map_err(|e| format!("invalid developmentReview: {e}"))?;
        policy.validate()?;
        Ok(Some(policy))
    }

    pub fn material_inspection_review_profile(
        &self,
    ) -> Result<Option<MaterialInspectionReviewProfile>, String> {
        let Some(value) = self
            .governance_profile
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .and_then(|profile| profile.get("materialInspectionReview"))
        else {
            return Ok(None);
        };
        let profile: MaterialInspectionReviewProfile = serde_json::from_value(value.clone())
            .map_err(|error| format!("materialInspectionReview is invalid: {error}"))?;
        profile.validate()?;
        Ok(Some(profile))
    }

    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let is_v2 = self.contract_version == Some(2);

        if let Some(plan) = &self.formal_verification {
            match &plan.recommendation {
                Some(reason) if reason.trim().is_empty() => {
                    errors.push("formalVerification.recommendation must not be blank".into());
                }
                None if plan.decision.is_none() => {
                    errors.push(
                        "formalVerification needs a recommendation or an explicit decision".into(),
                    );
                }
                _ => {}
            }
        }

        if let Err(error) = self.custom_evidence_classes_required_at(EvidenceClassStage::Finish) {
            errors.push(error);
        }

        let mut previous_capability: Option<&str> = None;
        for capability in &self.required_runtime_capabilities {
            if capability.trim().is_empty()
                || capability.trim() != capability
                || !capability
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            {
                errors.push(
                    "requiredRuntimeCapabilities entries must be lowercase capability identifiers"
                        .into(),
                );
            }
            if !AGENT_INTERFACE_CAPABILITIES.contains(&capability.as_str()) {
                errors.push(format!(
                    "requiredRuntimeCapabilities contains unsupported capability {capability:?}"
                ));
            }
            if previous_capability.is_some_and(|previous| previous >= capability.as_str()) {
                errors.push("requiredRuntimeCapabilities must be unique and sorted".into());
            }
            previous_capability = Some(capability);
        }

        let delegated_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|c| c == DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY);
        match self.development_review_policy() {
            Ok(Some(_)) if !delegated_guard => errors
                .push("developmentReview requires delegated-development-review capability".into()),
            Ok(None) if delegated_guard => errors.push(
                "delegated-development-review capability requires explicit developmentReview"
                    .into(),
            ),
            Err(e) => errors.push(e),
            _ => {}
        }

        let task_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|c| c == TASK_AUTHORIZATION_CAPABILITY);
        match self.task_authorization_policy() {
            Ok(Some(_)) if !task_guard => errors
                .push("taskAuthorization requires bounded-task-authorization capability".into()),
            Ok(None) if task_guard => errors.push(
                "bounded-task-authorization capability requires explicit taskAuthorization".into(),
            ),
            Err(e) => errors.push(e),
            _ => {}
        }

        let has_material_review_guard = self
            .required_runtime_capabilities
            .iter()
            .any(|capability| capability == MATERIAL_INSPECTION_REVIEW_CAPABILITY);
        match self.material_inspection_review_profile() {
            Ok(Some(_)) if !has_material_review_guard => errors.push(format!(
                "materialInspectionReview requires protected requiredRuntimeCapabilities {MATERIAL_INSPECTION_REVIEW_CAPABILITY}"
            )),
            Ok(None) if has_material_review_guard => errors.push(format!(
                "requiredRuntimeCapabilities {MATERIAL_INSPECTION_REVIEW_CAPABILITY} requires materialInspectionReview opt-in"
            )),
            Err(error) => errors.push(error),
            _ => {}
        }

        if let Some(resource_context) = &self.resource_context
            && let Err(error) = validate_resource_finalization_context(resource_context)
        {
            errors.push(error.to_string());
        }

        if let Some(version) = self.contract_version
            && version != 2
        {
            errors.push(format!("unsupported contractVersion {version}"));
        }

        if is_v2 {
            match self.mode.as_deref() {
                Some("investigate" | "author_todo" | "code" | "review" | "cleanup") => {}
                Some(other) => {
                    errors.push(format!("mode {other} is not a supported Contract V2 mode"))
                }
                None => errors.push("mode is required for Contract V2".into()),
            }
            if self
                .title
                .as_deref()
                .is_none_or(|value| value.trim().is_empty())
            {
                errors.push("title is required for Contract V2".into());
            }
            if self.not_codable.is_none() {
                errors.push("notCodable is required for Contract V2".into());
            }
        }

        if let Some(base_commit) = &self.base_commit
            && base_commit != &self.base_revision
        {
            errors.push("baseCommit must match baseRevision when both are present".into());
        }
        if let Some(base_commit) = &self.base_commit
            && base_commit.trim().is_empty()
        {
            errors.push("baseCommit must be non-empty when present".into());
        }
        if let Some(acceptance) = &self.acceptance
            && acceptance != &self.acceptance_criteria
        {
            errors.push("acceptance must match acceptanceCriteria when both are present".into());
        }

        for (index, criterion) in self.acceptance_criteria.iter().enumerate() {
            if criterion.trim().is_empty() {
                errors.push(format!("acceptanceCriteria[{index}] must be non-empty"));
            }
        }

        if let Some(value) = &self.scenario_coverage
            && let Err(scenario_errors) = validate_scenario_coverage_projection(value)
        {
            errors.extend(scenario_errors);
        }

        if let Some(boundary) = &self.concurrency_boundary
            && let Err(error) = boundary.validate()
        {
            errors.push(error);
        }

        if let Some(policy) = &self.checkpoint_policy
            && let Err(policy_errors) = policy.validate()
        {
            errors.extend(policy_errors);
        }

        if self.mode.as_deref() == Some("code") {
            if !self.unknowns.is_empty() {
                errors.push("code mode requires unknowns to be empty".into());
            }
            if self.not_codable == Some(true) {
                errors.push("code mode requires notCodable to be false".into());
            }
        }

        for (index, item) in self.baseline_dirty_paths.iter().enumerate() {
            if item.path.trim().is_empty() || item.path.starts_with('/') || item.path.contains("..")
            {
                errors.push(format!(
                    "baselineDirtyPaths[{index}].path must be repository-relative"
                ));
            }
            if item.status.trim().is_empty() {
                errors.push(format!("baselineDirtyPaths[{index}].status is required"));
            }
            if item.fingerprint.trim().is_empty() {
                errors.push(format!(
                    "baselineDirtyPaths[{index}].fingerprint is required"
                ));
            }
        }

        if self.archive_sequence == Some(0) {
            errors.push("archiveSequence must be a positive integer".into());
        }

        if self.predecessor_work_item_id.is_some() {
            if self
                .predecessor_work_item_id
                .as_deref()
                .is_none_or(|value| value.is_empty())
                || self.predecessor_contract_digest.is_none()
                || self
                    .recovery_decision_path
                    .as_deref()
                    .is_none_or(|value| value.is_empty())
            {
                errors.push(
                    "successor Contract requires predecessorWorkItemId, predecessorContractDigest, and recoveryDecisionPath".into(),
                );
            }
            if self.predecessor_work_item_id.as_deref() == Some(self.work_item_id.as_str()) {
                errors.push(
                    "successor Contract predecessorWorkItemId must differ from workItemId".into(),
                );
            }
        } else if self.predecessor_contract_digest.is_some()
            || self.recovery_decision_path.is_some()
        {
            errors.push(
                "predecessorContractDigest and recoveryDecisionPath require predecessorWorkItemId"
                    .into(),
            );
        }

        for (index, item) in self.resume_history.iter().enumerate() {
            if item.resume_version != (index as u32 + 1) {
                errors.push(format!(
                    "resumeHistory[{index}].resumeVersion must be contiguous"
                ));
            }
            if item.from_base_commit.trim().is_empty()
                || item.to_base_commit.trim().is_empty()
                || item.base_remote.trim().is_empty()
                || item.base_branch.trim().is_empty()
                || item.work_branch.trim().is_empty()
                || item.recorded_at.trim().is_empty()
                || item.predecessor_work_item_id.trim().is_empty()
                || item.predecessor_merge_commit.trim().is_empty()
                || item.predecessor_manifest_path.trim().is_empty()
            {
                errors.push(format!("resumeHistory[{index}] has an empty lineage field"));
            }
            let closure = &item.predecessor_closure;
            if !(closure.status_closed
                && closure.pr_merged
                && closure.closure_succeeded
                && closure.local_branch_deleted
                && closure.remote_branch_deleted
                && closure.base_synchronized)
            {
                errors.push(format!(
                    "resumeHistory[{index}].predecessorClosure must prove closed predecessor"
                ));
            }
            if let Some(base_commit) = &self.base_commit
                && index + 1 == self.resume_history.len()
                && &item.to_base_commit != base_commit
            {
                errors.push("resumeHistory final toBaseCommit must match baseCommit".into());
            }
        }

        if let Some(checkpoint) = &self.synchronization_checkpoint {
            if !checkpoint.authorized {
                errors
                    .push("synchronizationCheckpoint.authorized must be true when present".into());
            }
            if checkpoint.reason.trim().is_empty() {
                errors.push("synchronizationCheckpoint.reason is required".into());
            }
        }
        if !self.synchronization_history.is_empty() && self.synchronization_checkpoint.is_none() {
            errors.push("synchronizationHistory requires synchronizationCheckpoint".into());
        }
        for (index, item) in self.synchronization_history.iter().enumerate() {
            if item.synchronization_version != (index as u32 + 1) {
                errors.push(format!(
                    "synchronizationHistory[{index}].synchronizationVersion must be contiguous"
                ));
            }
            if item.from_base_commit.trim().is_empty()
                || item.to_base_commit.trim().is_empty()
                || item.base_remote.trim().is_empty()
                || item.base_branch.trim().is_empty()
                || item.work_branch.trim().is_empty()
                || item.recorded_at.trim().is_empty()
                || item.rebase_head_before.trim().is_empty()
                || item.rebase_head_after.trim().is_empty()
            {
                errors.push(format!(
                    "synchronizationHistory[{index}] has an empty lineage field"
                ));
            }
            if item
                .checkpoint_paths
                .iter()
                .any(|path| path.trim().is_empty())
            {
                errors.push(format!(
                    "synchronizationHistory[{index}].checkpointPaths contains an empty path"
                ));
            }
            if is_v2 && item.checkpoint_paths.is_empty() {
                errors.push(format!(
                    "synchronizationHistory[{index}].checkpointPaths must be non-empty for Contract V2"
                ));
            }
        }

        if self.guidelines.iter().any(|value| value.trim().is_empty()) {
            errors.push("guidelines must contain only non-empty strings".into());
        }
        if let Some(acceptance) = &self.acceptance {
            for (index, criterion) in acceptance.iter().enumerate() {
                if criterion.trim().is_empty() {
                    errors.push(format!("acceptance[{index}] must be non-empty"));
                }
                if is_v2 {
                    let Some((prefix, _)) = criterion.split_once(':') else {
                        errors.push(format!(
                            "acceptance[{index}] must use a stable A<n>: prefix"
                        ));
                        continue;
                    };
                    if !prefix.strip_prefix('A').is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
                    }) {
                        errors.push(format!(
                            "acceptance[{index}] has an invalid stable identifier"
                        ));
                    }
                }
            }
        }
        if let Some(policy) = &self.destructive_change_policy
            && policy.allowed
            && policy.requires_human_approval
        {
            match policy.approval_evidence.as_ref() {
                Some(value) if is_v2 => match serde_json::from_value::<ApprovalEvidence>(value.clone()) {
                    Ok(evidence) => validate_approval_evidence(&evidence, &policy.allow_patterns, &mut errors),
                    Err(error) => errors.push(format!("invalid destructiveChangePolicy.approvalEvidence: {error}")),
                },
                Some(_) => {}
                None => errors.push("destructiveChangePolicy.approvalEvidence is required for approved destructive changes".into()),
            }
        }
        if let Some(value) = &self.restricted_write_approval
            && is_v2
        {
            match serde_json::from_value::<RestrictedWriteApproval>(value.clone()) {
                Ok(approval)
                    if approval.approved
                        && (approval.approved_by.trim().is_empty()
                            || approval.reason.trim().is_empty()) =>
                {
                    errors.push(
                        "restrictedWriteApproval approved records require approvedBy and reason"
                            .into(),
                    );
                }
                Ok(_) => {}
                Err(error) => errors.push(format!("invalid restrictedWriteApproval: {error}")),
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn validate_approval_evidence(
    evidence: &ApprovalEvidence,
    allow_patterns: &[String],
    errors: &mut Vec<String>,
) {
    if !evidence.approved
        || evidence.approved_by.trim().is_empty()
        || evidence.reason.trim().is_empty()
    {
        errors.push("approvalEvidence requires approved=true, approvedBy, and reason".into());
    }
    let Some(identity) = evidence.identity_evidence.as_ref() else {
        errors.push("approvalEvidence.identityEvidence is required".into());
        return;
    };
    if identity.schema_version != 1 {
        errors.push("approvalEvidence.identityEvidence.schemaVersion must be 1".into());
    }
    if !matches!(
        identity.identity_level.as_str(),
        "provider_verified" | "enterprise_verified" | "direct_user_authorized"
    ) {
        errors.push(
            "approvalEvidence.identityEvidence.identityLevel is not sufficiently assured".into(),
        );
    }
    if identity.actor.trim().is_empty() || identity.approval_type.trim().is_empty() {
        errors.push("approvalEvidence.identityEvidence requires approvalType and actor".into());
    }
    if identity.scope != allow_patterns {
        errors.push(
            "approvalEvidence.identityEvidence.scope must exactly match allowPatterns".into(),
        );
    }
    if identity.identity_level == "direct_user_authorized" {
        if identity.provider.is_some() {
            errors.push("direct_user_authorized identity must not name a provider".into());
        }
        let payload = &identity.evidence;
        if payload
            .direct_user_instruction_ref
            .as_deref()
            .is_none_or(str::is_empty)
            || payload.direct_user_instruction_digest.is_none()
            || payload.authorized_at.as_deref().is_none_or(str::is_empty)
        {
            errors.push("direct_user_authorized evidence requires direct instruction reference, digest, and time".into());
        }
    } else if identity.provider.as_deref().is_none_or(str::is_empty) {
        errors.push("provider or enterprise identity requires provider".into());
    }
}

pub const CONCURRENCY_BOUNDARY_SCHEMA_VERSION: u32 = 1;
pub const PARALLEL_SLOT_LEASE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConcurrencyBoundary {
    #[serde(default = "default_concurrency_boundary_schema_version")]
    pub schema_version: u32,
    pub implementation_paths: Vec<String>,
    pub generated_evidence_paths: Vec<String>,
    pub verification_output_paths: Vec<String>,
    pub serialized_projection_paths: Vec<String>,
    #[serde(default = "default_parallel_max_workers")]
    pub max_workers: u32,
    pub reason: String,
}

fn default_concurrency_boundary_schema_version() -> u32 {
    CONCURRENCY_BOUNDARY_SCHEMA_VERSION
}

fn default_parallel_max_workers() -> u32 {
    1
}

impl ConcurrencyBoundary {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != CONCURRENCY_BOUNDARY_SCHEMA_VERSION {
            return Err(format!(
                "unsupported concurrency boundary schema {}",
                self.schema_version
            ));
        }
        if self.max_workers == 0 {
            return Err("concurrency boundary maxWorkers must be positive".into());
        }
        if self.reason.trim().is_empty() {
            return Err("concurrency boundary reason must not be empty".into());
        }
        if self.all_paths().is_empty() {
            return Err("concurrency boundary must declare at least one path".into());
        }
        Ok(())
    }

    pub fn all_paths(&self) -> Vec<(&'static str, &str)> {
        self.implementation_paths
            .iter()
            .map(|path| ("implementationPaths", path.as_str()))
            .chain(
                self.generated_evidence_paths
                    .iter()
                    .map(|path| ("generatedEvidencePaths", path.as_str())),
            )
            .chain(
                self.verification_output_paths
                    .iter()
                    .map(|path| ("verificationOutputPaths", path.as_str())),
            )
            .chain(
                self.serialized_projection_paths
                    .iter()
                    .map(|path| ("serializedProjectionPaths", path.as_str())),
            )
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParallelSlotLease {
    #[serde(default = "default_parallel_slot_lease_schema_version")]
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub slot_id: u32,
    pub lease_id: String,
    pub max_workers: u32,
    pub acquired_at: String,
}

fn default_parallel_slot_lease_schema_version() -> u32 {
    PARALLEL_SLOT_LEASE_SCHEMA_VERSION
}
