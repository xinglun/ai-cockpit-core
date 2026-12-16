use super::project_rule_draft::candidate_certificate::RuleFloor;
use crate::Digest;

mod rule;
use rule::{configured_publication_matches, select_git_effect_verdict};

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
    let scope_matches = authorization.is_some_and(|grant| {
        grant.repository == request.repository && grant.effect == request.effect
    });
    let authority_matches = match (authorization, live) {
        (Some(grant), LiveGitAuthority::Current { policy, authority }) => {
            Some(grant.policy == *policy && grant.authority == *authority)
        }
        _ => None,
    };
    select_git_effect_verdict!(
        matches!(request.source, GitIntentSource::Authority),
        authorization.is_some(),
        scope_matches,
        authority_matches
    )
}

pub fn resolve_configured_publication_floor(
    observed_repository: &Digest,
    observed_destination: &Digest,
    observed_ref: &Digest,
    request: &GitEffectRequest,
    authorization: Option<&AuthorizedGitIntent>,
    live: &LiveGitAuthority,
) -> Option<RuleFloor> {
    let GitEffect::PublishOneRevision {
        destination_repository,
        destination_ref,
        ..
    } = &request.effect
    else {
        return None;
    };
    configured_publication_matches!(
        observed_repository == &request.repository,
        observed_destination == destination_repository,
        observed_ref == destination_ref,
        evaluate_git_effect(request, authorization, live)
            == GitEffectVerdict::CheckAtProtectedBoundary
    )
    .then_some(RuleFloor::RequireReview)
}
