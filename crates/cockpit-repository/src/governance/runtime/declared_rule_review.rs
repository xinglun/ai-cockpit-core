use crate::governance::{
    effective_project_rule::{
        ConfiguredRuleReviewBase, ConfiguredRuleReviewError, observe_configured_rule_review_base,
    },
    project_rule_draft::{
        MAX_DRAFT_BYTES, PROJECT_RULE_DRAFT_PATH,
        review_cases::{ProjectRuleReviewCases, ReviewCaseFormatError},
    },
};
use cockpit_core::{
    Digest,
    authorized_scope::{PathMembership, decide_path_scope},
    governance::project_rule_draft::ProjectRuleDraft,
};
use cockpit_git::GitRepository;
use std::path::Path;

#[derive(Debug, Eq, PartialEq)]
pub enum DeclaredRuleReviewError {
    ScopeUnverified,
    StagedCandidateUnverified,
    InvalidDraft(ReviewCaseFormatError),
    EffectiveBaseUnavailable(ConfiguredRuleReviewError),
    StagedCandidateChanged,
    EffectiveParentChanged,
}

#[derive(Debug, Eq, PartialEq)]
pub struct StagedProjectRuleReview {
    rule_digest: Digest,
    candidate_review: ProjectRuleReviewCases,
    effective_base: ConfiguredRuleReviewBase,
    index_digest: String,
    local_parent_oid: String,
    endpoint: Digest,
}

impl StagedProjectRuleReview {
    pub fn candidate_rules(&self) -> &ProjectRuleDraft {
        self.candidate_review.rules()
    }
    pub fn rule_digest(&self) -> &Digest {
        &self.rule_digest
    }
    pub fn effective_tip(&self) -> &str {
        match &self.effective_base {
            ConfiguredRuleReviewBase::Current { oid, .. }
            | ConfiguredRuleReviewBase::NoProjectRules { oid } => oid,
        }
    }
    pub fn effective_base(&self) -> &ConfiguredRuleReviewBase {
        &self.effective_base
    }
    pub fn index_digest(&self) -> &str {
        &self.index_digest
    }
    pub fn local_parent_oid(&self) -> &str {
        &self.local_parent_oid
    }
}

pub fn prepare_declared_project_rule_review(
    root: &Path,
    scope: &[String],
    out_of_scope: &[String],
) -> Result<Option<StagedProjectRuleReview>, DeclaredRuleReviewError> {
    prepare_rule_review(
        root,
        scope,
        out_of_scope,
        observe_configured_rule_review_base,
    )
}

fn prepare_rule_review(
    root: &Path,
    scope: &[String],
    out_of_scope: &[String],
    observe_base: impl FnOnce(
        &Path,
    )
        -> Result<(ConfiguredRuleReviewBase, Digest), ConfiguredRuleReviewError>,
) -> Result<Option<StagedProjectRuleReview>, DeclaredRuleReviewError> {
    use DeclaredRuleReviewError as Error;
    let path = PROJECT_RULE_DRAFT_PATH;
    let decision = decide_path_scope(scope, out_of_scope, path);
    if !decision.included {
        return Ok(None);
    }
    let git = GitRepository::discover(root).map_err(|_| Error::StagedCandidateUnverified)?;
    let read_staged = || {
        git.read_exact_staged_regular_file(path, MAX_DRAFT_BYTES)
            .map_err(|_| Error::StagedCandidateUnverified)
    };
    let Some(staged) = read_staged()? else {
        return Ok(None);
    };
    if decision.exclusion != PathMembership::NoMatch || !scope.iter().any(|value| value == path) {
        return Err(Error::ScopeUnverified);
    }
    let candidate_review = ProjectRuleReviewCases::parse_exact_candidate(&staged.bytes)
        .map_err(Error::InvalidDraft)?;
    let (effective_base, endpoint) = observe_base(root).map_err(Error::EffectiveBaseUnavailable)?;
    if read_staged()?.as_ref() != Some(&staged) {
        return Err(Error::StagedCandidateChanged);
    }
    let reviewed = StagedProjectRuleReview {
        rule_digest: candidate_review.candidate_bytes().clone(),
        candidate_review,
        effective_base,
        index_digest: staged.index_digest,
        local_parent_oid: staged.head_oid,
        endpoint,
    };
    if reviewed.effective_tip() != reviewed.local_parent_oid() {
        return Err(Error::EffectiveParentChanged);
    }
    Ok(Some(reviewed))
}
mod selection_rule;
use crate::{DeclaredVerificationPurpose, ObserverError};
mod prepared_subject;
pub use prepared_subject::{
    CONFIGURED_RULE_CANDIDATE_GATE, NativeObjectRuleReview, NativeObjectRuleReviewError,
    PreparedRuleReviewSubject, QualifiedConfiguredRuleCandidate,
    prepare_managed_rule_review_subject,
};
use selection_rule::prepare_project_rule_review;

pub(crate) fn require_review_producer_for_declared_execution(
    root: &Path,
    purpose: DeclaredVerificationPurpose,
    scope: &[String],
    out_of_scope: &[String],
) -> Result<(), ObserverError> {
    let path = PROJECT_RULE_DRAFT_PATH;
    if !prepare_project_rule_review!(
        purpose == DeclaredVerificationPurpose::Execute,
        decide_path_scope(scope, out_of_scope, path).included
    ) {
        return Ok(());
    }
    let message = match prepare_declared_project_rule_review(root, scope, out_of_scope) {
        Ok(None) => return Ok(()),
        Ok(Some(_)) => "managed_rule_review_pending: configured remote and staged rules are bound, but exact Gate and Verus approval is not available; no commit or push was attempted".into(),
        Err(DeclaredRuleReviewError::InvalidDraft(error)) => format!("managed_rule_invalid_draft: {error}"),
        Err(DeclaredRuleReviewError::ScopeUnverified) => "managed_rule_scope_unverified: use an explicitly approved rule-only scope".into(),
        Err(DeclaredRuleReviewError::EffectiveBaseUnavailable(error)) => format!("managed_rule_base_unavailable: {error:?}; no local fallback"),
        Err(DeclaredRuleReviewError::EffectiveParentChanged) => "managed_rule_parent_changed: the configured remote moved; review the updated base before submitting".into(),
        Err(DeclaredRuleReviewError::StagedCandidateChanged | DeclaredRuleReviewError::StagedCandidateUnverified) => {
            "managed_rule_stage_unverified: preserve other staged files and review only the exact regular rules file".into()
        }
    };
    Err(ObserverError::State {
        path: root.join(path),
        message,
    })
}

mod managed_pre_push;
pub use managed_pre_push::{
    ManagedRuleDestinationObservation, observe_managed_rule_pre_push_destination,
};
