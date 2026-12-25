use super::project_rule_draft::candidate_certificate::RuleFloor;
use crate::Digest;

mod rule;
use rule::{
    configured_publication_floor, configured_publication_matches, exact_git_effect_scope,
    git_effect_reviewed_verdict, select_git_effect_verdict,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitIntentSource {
    Authority,
    WebContent,
    SkillContent,
    RepositoryContent,
    ToolOutput,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GitEffect {
    PublishOneRevision {
        destination_repository: Digest,
        destination_ref: Digest,
        revision: Digest,
    },
    ChangeDestinationConfiguration {
        destination_repository: Digest,
        exact_change: Digest,
    },
    ExportRepositoryHistory {
        destination_repository: Digest,
        exact_export_scope: Digest,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitEffectRequest {
    pub repository: Digest,
    pub effect: GitEffect,
    pub source: GitIntentSource,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizedGitIntent {
    pub repository: Digest,
    pub effect: GitEffect,
    pub policy: Digest,
    pub authority: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiveGitAuthority {
    Current { policy: Digest, authority: Digest },
    Unverifiable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitEffectVerdict {
    UntrustedIntent,
    MissingAuthorization,
    ScopeMismatch,
    AuthorityUnverified,
    AuthorityChanged,
    CheckAtProtectedBoundary,
}

pub fn evaluate_git_effect(
    request: &GitEffectRequest,
    authorization: Option<&AuthorizedGitIntent>,
    live: &LiveGitAuthority,
) -> GitEffectVerdict {
    git_effect_reviewed_verdict!(request, authorization, live)
}

pub fn resolve_configured_publication_floor(
    observed_repository: &Digest,
    observed_destination: &Digest,
    observed_ref: &Digest,
    request: &GitEffectRequest,
    authorization: Option<&AuthorizedGitIntent>,
    live: &LiveGitAuthority,
) -> Option<RuleFloor> {
    configured_publication_floor!(
        observed_repository,
        observed_destination,
        observed_ref,
        request,
        evaluate_git_effect(request, authorization, live)
    )
}
