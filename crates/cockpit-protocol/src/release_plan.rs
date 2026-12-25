use cockpit_core::Digest;
use serde::{Deserialize, Serialize, de::IntoDeserializer};
use std::{num::NonZeroU64, str::FromStr};
use thiserror::Error;

pub const RELEASE_PLAN_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseMode {
    NormalRelease,
    SourceOnlyRelease,
    SourceOnlyPreview,
    HistoricalTagRecovery,
    PostReleaseAcceptance,
    CloseOnly,
    IndependentPublicAcceptance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ReleasePublishTarget {
    #[serde(rename = "aarch64-apple-darwin")]
    Aarch64AppleDarwin,
    #[serde(rename = "aarch64-unknown-linux-gnu")]
    Aarch64UnknownLinuxGnu,
    #[serde(rename = "x86_64-apple-darwin")]
    X86_64AppleDarwin,
    #[serde(rename = "x86_64-pc-windows-msvc")]
    X86_64PcWindowsMsvc,
    #[serde(rename = "x86_64-unknown-linux-gnu")]
    X86_64UnknownLinuxGnu,
}

impl ReleasePublishTarget {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Aarch64AppleDarwin => "aarch64-apple-darwin",
            Self::Aarch64UnknownLinuxGnu => "aarch64-unknown-linux-gnu",
            Self::X86_64AppleDarwin => "x86_64-apple-darwin",
            Self::X86_64PcWindowsMsvc => "x86_64-pc-windows-msvc",
            Self::X86_64UnknownLinuxGnu => "x86_64-unknown-linux-gnu",
        }
    }
}

impl FromStr for ReleasePublishTarget {
    type Err = serde::de::value::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(value.into_deserializer())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStage {
    Resolve,
    Preflight,
    Build,
    CandidateAcceptance,
    Publish,
    PublicAcceptance,
    Close,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseEvidenceBinding {
    pub class: String,
    pub path: String,
    pub digest: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseRequest {
    pub schema_version: u32,
    pub repository_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_release_evidence: Option<crate::source_release::SourceReleaseEvidence>,
    pub mode: ReleaseMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_target: Option<ReleasePublishTarget>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub publish_selected_platform: bool,
    pub head_revision: String,
    pub source_revision: String,
    pub base_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse_acceptance_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_contract_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_contract_digest: Option<Digest>,
    #[serde(default)]
    pub recovery_evidence: Vec<ReleaseEvidenceBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_stage: Option<ReleaseStage>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseRequestInput {
    pub schema_version: u32,
    pub repository_id: String,
    pub event: String,
    pub head_revision: String,
    pub base_revision: String,
    pub source_revision: String,
    pub version: Option<String>,
    pub from_tag: Option<String>,
    pub to_tag: Option<String>,
    #[serde(default)]
    pub publish_existing_tag: bool,
    #[serde(default)]
    pub publish_candidate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_target: Option<ReleasePublishTarget>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub publish_selected_platform: bool,
    #[serde(default)]
    pub post_release_acceptance: bool,
    #[serde(default)]
    pub close_only: bool,
    pub work_item_id: Option<String>,
    pub source_work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_release_evidence: Option<crate::source_release::SourceReleaseEvidence>,
    pub contract_path: Option<String>,
    pub contract_digest: Option<Digest>,
    pub source_contract_path: Option<String>,
    pub source_contract_digest: Option<Digest>,
    #[serde(default)]
    pub recovery_evidence: Vec<ReleaseEvidenceBinding>,
    pub reuse_run_id: Option<String>,
    pub reuse_acceptance_run_id: Option<String>,
    pub handoff_run_id: Option<String>,
    #[serde(default)]
    pub requested_mode: Option<ReleaseMode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseStageTransition {
    pub from: ReleaseStage,
    pub to: ReleaseStage,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleasePlan {
    pub schema_version: u32,
    pub plan_id: String,
    pub request: ReleaseRequest,
    pub allowed_stages: Vec<ReleaseStage>,
    pub transitions: Vec<ReleaseStageTransition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleasePlanEnvelope {
    pub schema_version: u32,
    pub plan: ReleasePlan,
    pub plan_digest: Digest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScopedPublicationAttempt {
    pub run_id: NonZeroU64,
    pub run_attempt: NonZeroU64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScopedPublicationBinding<'a> {
    pub repository_id: &'a str,
    pub workflow_head: &'a str,
    pub source_revision: &'a str,
    pub target: ReleasePublishTarget,
    pub tag: &'a str,
    pub predecessor: &'a str,
    pub plan_digest: &'a Digest,
    pub attempt: ScopedPublicationAttempt,
}

pub trait ScopedPublicationAuthority {
    fn verified_publication(&self) -> Option<ScopedPublicationBinding<'_>>;
}

#[derive(Debug)]
pub struct BoundScopedPublicationAuthorization<'a> {
    binding: ScopedPublicationBinding<'a>,
}

impl<'a> BoundScopedPublicationAuthorization<'a> {
    pub fn binding(&self) -> ScopedPublicationBinding<'a> {
        self.binding
    }
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ScopedPublicationPreflightError {
    #[error("invalid scoped publication plan: {0}")]
    InvalidPlan(#[from] ReleasePlanError),
    #[error("scoped publication requires a macOS target and an earlier stable predecessor")]
    InvalidTargetOrTags,
    #[error("no independently verified scoped publication authorization")]
    AuthorizationUnavailable,
    #[error("scoped publication authorization does not match this plan and workflow attempt")]
    AuthorizationMismatch,
}

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum ReleasePlanError {
    #[error("unsupported ReleasePlan schema version {0}")]
    UnsupportedSchema(u32),
    #[error("ReleasePlan field is missing or empty: {0}")]
    MissingField(&'static str),
    #[error("historical tag recovery requires archived recovery evidence")]
    MissingRecoveryEvidence,
    #[error("ReleasePlan field conflicts with mode: {0}")]
    ConflictingField(String),
    #[error("requested stage is not allowed by the selected release mode")]
    RequestedStageNotAllowed,
    #[error("ReleasePlan stage transition list is invalid")]
    InvalidTransitions,
    #[error("ReleasePlan digest does not match its contents")]
    PlanDigestMismatch,
    #[error("could not serialize ReleasePlan: {0}")]
    Serialization(String),
}

impl ReleaseRequest {
    fn validate(&self) -> Result<(), ReleasePlanError> {
        if self.schema_version != RELEASE_PLAN_SCHEMA_VERSION {
            return Err(ReleasePlanError::UnsupportedSchema(self.schema_version));
        }
        for (value, field) in [
            (&self.repository_id, "repository_id"),
            (&self.head_revision, "head_revision"),
            (&self.source_revision, "source_revision"),
            (&self.base_revision, "base_revision"),
        ] {
            if value.trim().is_empty() {
                return Err(ReleasePlanError::MissingField(field));
            }
        }
        if matches!(
            self.mode,
            ReleaseMode::NormalRelease
                | ReleaseMode::HistoricalTagRecovery
                | ReleaseMode::PostReleaseAcceptance
                | ReleaseMode::CloseOnly
        ) && self.work_item_id.as_deref().is_none_or(str::is_empty)
        {
            return Err(ReleasePlanError::MissingField("work_item_id"));
        }
        if matches!(self.mode, ReleaseMode::IndependentPublicAcceptance)
            && self.work_item_id.as_deref().is_none_or(str::is_empty)
            && self.handoff_run_id.as_deref().is_none_or(str::is_empty)
        {
            return Err(ReleasePlanError::MissingField(
                "work_item_id_or_handoff_run_id",
            ));
        }
        if matches!(
            self.mode,
            ReleaseMode::SourceOnlyRelease | ReleaseMode::SourceOnlyPreview
        ) {
            let evidence = self
                .source_release_evidence
                .as_ref()
                .ok_or(ReleasePlanError::MissingField("source_release_evidence"))?;
            if !evidence.matches_plan(
                &self.repository_id,
                &self.source_revision,
                &self.base_revision,
                self.tag.as_deref(),
                self.mode == ReleaseMode::SourceOnlyRelease,
            ) || self.source_revision != self.head_revision
            {
                return Err(ReleasePlanError::ConflictingField(
                    "source-only release evidence must bind the workflow repository and exact source".into(),
                ));
            }
            if self.work_item_id.is_some()
                || self.source_work_item_id.is_some()
                || self.contract_path.is_some()
                || self.contract_digest.is_some()
                || self.source_contract_path.is_some()
                || self.source_contract_digest.is_some()
                || self.handoff_run_id.is_some()
                || self.reuse_run_id.is_some()
                || self.reuse_acceptance_run_id.is_some()
                || !self.recovery_evidence.is_empty()
            {
                return Err(ReleasePlanError::ConflictingField(
                    "source-only release cannot carry Work Item, recovery or reuse bindings".into(),
                ));
            }
        } else if self.source_release_evidence.is_some() {
            return Err(ReleasePlanError::ConflictingField(
                "source release evidence requires source_only_release".into(),
            ));
        }
        if self.source_contract_path.is_some() != self.source_contract_digest.is_some() {
            return Err(ReleasePlanError::ConflictingField(
                "source_contract_path and source_contract_digest must be supplied together".into(),
            ));
        }
        if self
            .source_work_item_id
            .as_deref()
            .is_some_and(str::is_empty)
        {
            return Err(ReleasePlanError::ConflictingField(
                "source_work_item_id must not be empty".into(),
            ));
        }
        if self.source_work_item_id.is_some() && self.source_contract_path.is_none() {
            return Err(ReleasePlanError::ConflictingField(
                "source_work_item_id requires source_contract_path".into(),
            ));
        }
        if self.contract_path.is_some() != self.contract_digest.is_some() {
            return Err(ReleasePlanError::ConflictingField(
                "contract_path and contract_digest must be supplied together".into(),
            ));
        }
        if self.reuse_run_id.as_deref().is_some_and(str::is_empty)
            || self
                .reuse_acceptance_run_id
                .as_deref()
                .is_some_and(str::is_empty)
        {
            return Err(ReleasePlanError::ConflictingField(
                "reuse run identities must not be empty".into(),
            ));
        }
        for evidence in &self.recovery_evidence {
            if evidence.class.trim().is_empty() {
                return Err(ReleasePlanError::MissingField("recovery_evidence.class"));
            }
            if evidence.path.trim().is_empty() {
                return Err(ReleasePlanError::MissingField("recovery_evidence.path"));
            }
        }

        if self.publish_target.is_some()
            && (self.mode != ReleaseMode::NormalRelease
                || self.handoff_run_id.is_some()
                || self.reuse_run_id.is_some()
                || self.reuse_acceptance_run_id.is_some())
        {
            return Err(ReleasePlanError::ConflictingField(
                "publishTarget requires normal_release without handoff or reuse".into(),
            ));
        }

        if self.publish_selected_platform
            && (self.publish_target != Some(ReleasePublishTarget::X86_64AppleDarwin)
                || selected_stable_tags(self).is_none())
        {
            return Err(ReleasePlanError::ConflictingField(
                "publishSelectedPlatform requires the Intel macOS target and an earlier stable fromTag".into(),
            ));
        }

        match self.mode {
            ReleaseMode::NormalRelease => {
                require_version_and_tag(self)?;
                if !self.recovery_evidence.is_empty() {
                    return Err(ReleasePlanError::ConflictingField(
                        "normal_release cannot carry recovery_evidence".into(),
                    ));
                }
            }
            ReleaseMode::SourceOnlyRelease | ReleaseMode::SourceOnlyPreview => {
                require_version_and_tag(self)?
            }
            ReleaseMode::HistoricalTagRecovery => {
                require_version_and_tag(self)?;
                if self.recovery_evidence.is_empty() {
                    return Err(ReleasePlanError::MissingRecoveryEvidence);
                }
            }
            ReleaseMode::PostReleaseAcceptance | ReleaseMode::IndependentPublicAcceptance => {
                require_version_and_tag(self)?;
                if self.mode == ReleaseMode::PostReleaseAcceptance && self.reuse_run_id.is_none() {
                    return Err(ReleasePlanError::MissingField("reuse_run_id"));
                }
                if !self.recovery_evidence.is_empty() {
                    return Err(ReleasePlanError::ConflictingField(
                        "public acceptance modes cannot carry recovery_evidence".into(),
                    ));
                }
            }
            ReleaseMode::CloseOnly => {
                if self.reuse_acceptance_run_id.is_none() {
                    return Err(ReleasePlanError::MissingField("reuse_acceptance_run_id"));
                }
                if !self.recovery_evidence.is_empty() {
                    return Err(ReleasePlanError::ConflictingField(
                        "close_only cannot carry recovery_evidence".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn require_version_and_tag(request: &ReleaseRequest) -> Result<(), ReleasePlanError> {
    if request.version.as_deref().is_none_or(str::is_empty) {
        return Err(ReleasePlanError::MissingField("version"));
    }
    if request.tag.as_deref().is_none_or(str::is_empty) {
        return Err(ReleasePlanError::MissingField("tag"));
    }
    Ok(())
}

impl ReleasePlan {
    pub fn resolve_input(input: ReleaseRequestInput) -> Result<Self, ReleasePlanError> {
        if input.schema_version != RELEASE_PLAN_SCHEMA_VERSION {
            return Err(ReleasePlanError::UnsupportedSchema(input.schema_version));
        }
        if input.event != "workflow_dispatch" {
            return Err(ReleasePlanError::ConflictingField(
                "ReleasePlan input requires workflow_dispatch".into(),
            ));
        }
        if input.close_only && !input.post_release_acceptance {
            return Err(ReleasePlanError::ConflictingField(
                "close_only requires post_release_acceptance".into(),
            ));
        }
        if input.publish_existing_tag && input.post_release_acceptance {
            return Err(ReleasePlanError::ConflictingField(
                "publish_existing_tag and post_release_acceptance cannot both be true".into(),
            ));
        }
        if input.publish_existing_tag && input.publish_candidate {
            return Err(ReleasePlanError::ConflictingField(
                "publish_existing_tag and publish_candidate cannot both be true".into(),
            ));
        }
        let mode = input.requested_mode.unwrap_or({
            if input.close_only {
                ReleaseMode::CloseOnly
            } else if input.post_release_acceptance {
                ReleaseMode::PostReleaseAcceptance
            } else if input.publish_existing_tag {
                ReleaseMode::HistoricalTagRecovery
            } else if input.publish_candidate {
                ReleaseMode::NormalRelease
            } else {
                ReleaseMode::IndependentPublicAcceptance
            }
        });
        if (input.close_only && mode != ReleaseMode::CloseOnly)
            || (input.post_release_acceptance
                && !input.close_only
                && mode != ReleaseMode::PostReleaseAcceptance)
            || (input.publish_existing_tag && mode != ReleaseMode::HistoricalTagRecovery)
            || (input.publish_candidate
                && !matches!(
                    mode,
                    ReleaseMode::NormalRelease | ReleaseMode::SourceOnlyRelease
                ))
            || (mode == ReleaseMode::SourceOnlyRelease && !input.publish_candidate)
        {
            return Err(ReleasePlanError::ConflictingField(
                "requested_mode conflicts with workflow mode flags".into(),
            ));
        }
        let request = ReleaseRequest {
            schema_version: input.schema_version,
            repository_id: input.repository_id,
            work_item_id: input.work_item_id,
            source_work_item_id: input.source_work_item_id,
            source_release_evidence: input.source_release_evidence,
            mode,
            publish_target: input.publish_target,
            publish_selected_platform: input.publish_selected_platform,
            head_revision: input.head_revision,
            source_revision: input.source_revision,
            base_revision: input.base_revision,
            contract_path: input.contract_path,
            contract_digest: input.contract_digest,
            from_tag: input.from_tag,
            version: input.version.or_else(|| {
                input
                    .to_tag
                    .as_deref()
                    .map(|tag| tag.trim_start_matches('v').to_owned())
            }),
            tag: input.to_tag,
            handoff_run_id: input.handoff_run_id,
            reuse_run_id: input.reuse_run_id,
            reuse_acceptance_run_id: input.reuse_acceptance_run_id,
            source_contract_path: input.source_contract_path,
            source_contract_digest: input.source_contract_digest,
            recovery_evidence: input.recovery_evidence,
            requested_stage: None,
        };
        Self::resolve(request)
    }

    pub fn resolve(request: ReleaseRequest) -> Result<Self, ReleasePlanError> {
        request.validate()?;
        let allowed_stages = stages_for_request(&request);
        if let Some(requested) = request.requested_stage
            && !allowed_stages.contains(&requested)
        {
            return Err(ReleasePlanError::RequestedStageNotAllowed);
        }
        let plan_id = digest_json(&request)?.to_string();
        let transitions = allowed_stages
            .windows(2)
            .map(|window| ReleaseStageTransition {
                from: window[0],
                to: window[1],
            })
            .collect();
        Ok(Self {
            schema_version: RELEASE_PLAN_SCHEMA_VERSION,
            plan_id,
            request,
            allowed_stages: allowed_stages.to_vec(),
            transitions,
        })
    }

    pub fn mode(&self) -> ReleaseMode {
        self.request.mode
    }

    pub fn allowed_stages(&self) -> &[ReleaseStage] {
        &self.allowed_stages
    }

    pub fn next_stage(&self, current: ReleaseStage) -> Option<ReleaseStage> {
        self.transitions
            .iter()
            .find(|transition| transition.from == current)
            .map(|transition| transition.to)
    }

    pub fn digest(&self) -> Result<Digest, ReleasePlanError> {
        digest_json(self)
    }

    fn validate_structure(&self) -> Result<(), ReleasePlanError> {
        if self.schema_version != RELEASE_PLAN_SCHEMA_VERSION {
            return Err(ReleasePlanError::UnsupportedSchema(self.schema_version));
        }
        self.request.validate()?;
        let expected = stages_for_request(&self.request);
        if self.allowed_stages != expected {
            return Err(ReleasePlanError::InvalidTransitions);
        }
        let expected_transitions: Vec<_> = expected
            .windows(2)
            .map(|window| ReleaseStageTransition {
                from: window[0],
                to: window[1],
            })
            .collect();
        if self.transitions != expected_transitions {
            return Err(ReleasePlanError::InvalidTransitions);
        }
        if self.plan_id != digest_json(&self.request)?.to_string() {
            return Err(ReleasePlanError::InvalidTransitions);
        }
        Ok(())
    }
}

impl ReleasePlanEnvelope {
    pub fn new(plan: ReleasePlan) -> Result<Self, ReleasePlanError> {
        plan.validate_structure()?;
        let plan_digest = plan.digest()?;
        Ok(Self {
            schema_version: RELEASE_PLAN_SCHEMA_VERSION,
            plan,
            plan_digest,
        })
    }

    pub fn bind_scoped_publication_authorization(
        &self,
        attempt: ScopedPublicationAttempt,
        authority: Option<&dyn ScopedPublicationAuthority>,
    ) -> Result<BoundScopedPublicationAuthorization<'_>, ScopedPublicationPreflightError> {
        use ScopedPublicationPreflightError::*;

        self.verify()?;
        let request = &self.plan.request;
        let Some(
            target @ (ReleasePublishTarget::Aarch64AppleDarwin
            | ReleasePublishTarget::X86_64AppleDarwin),
        ) = request.publish_target
        else {
            return Err(InvalidTargetOrTags);
        };
        let (predecessor, tag) = selected_stable_tags(request).ok_or(InvalidTargetOrTags)?;
        let binding = ScopedPublicationBinding {
            repository_id: &request.repository_id,
            workflow_head: &request.head_revision,
            source_revision: &request.source_revision,
            target,
            tag,
            predecessor,
            plan_digest: &self.plan_digest,
            attempt,
        };
        let verified = authority
            .and_then(|authority| authority.verified_publication())
            .ok_or(AuthorizationUnavailable)?;
        if verified != binding {
            return Err(AuthorizationMismatch);
        }
        Ok(BoundScopedPublicationAuthorization { binding })
    }

    pub fn verify(&self) -> Result<(), ReleasePlanError> {
        if self.schema_version != RELEASE_PLAN_SCHEMA_VERSION {
            return Err(ReleasePlanError::UnsupportedSchema(self.schema_version));
        }
        if self.plan_digest != self.plan.digest()? {
            return Err(ReleasePlanError::PlanDigestMismatch);
        }
        self.plan.validate_structure()?;
        Ok(())
    }
}

fn selected_stable_tags(request: &ReleaseRequest) -> Option<(&str, &str)> {
    let predecessor = request.from_tag.as_deref()?;
    let tag = request.tag.as_deref()?;
    (tag.strip_prefix('v') == request.version.as_deref()
        && stable_tag_version(predecessor)? < stable_tag_version(tag)?)
    .then_some((predecessor, tag))
}

fn stable_tag_version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v')?.split('.');
    let mut version = [0; 3];
    for component in &mut version {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        *component = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

fn stages_for_request(request: &ReleaseRequest) -> &'static [ReleaseStage] {
    if request.publish_target.is_some() && !request.publish_selected_platform {
        return &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance,
        ];
    }
    match request.mode {
        ReleaseMode::NormalRelease => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
            ReleaseStage::Close,
        ],
        ReleaseMode::SourceOnlyPreview => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
        ],
        ReleaseMode::SourceOnlyRelease => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
        ],
        ReleaseMode::HistoricalTagRecovery => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
            ReleaseStage::Close,
        ],
        ReleaseMode::PostReleaseAcceptance | ReleaseMode::IndependentPublicAcceptance => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::PublicAcceptance,
            ReleaseStage::Close,
        ],
        ReleaseMode::CloseOnly => &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Close,
        ],
    }
}

fn digest_json<T: Serialize>(value: &T) -> Result<Digest, ReleasePlanError> {
    serde_json::to_vec(value)
        .map(|bytes| Digest::sha256_bytes(&bytes))
        .map_err(|error| ReleasePlanError::Serialization(error.to_string()))
}
