macro_rules! select_git_effect_verdict {
    ($trusted_intent:expr, $has_grant:expr, $scope_matches:expr, $authority_matches:expr) => {
        if !$trusted_intent {
            GitEffectVerdict::UntrustedIntent
        } else if !$has_grant {
            GitEffectVerdict::MissingAuthorization
        } else if !$scope_matches {
            GitEffectVerdict::ScopeMismatch
        } else {
            match $authority_matches {
                None => GitEffectVerdict::AuthorityUnverified,
                Some(false) => GitEffectVerdict::AuthorityChanged,
                Some(true) => GitEffectVerdict::CheckAtProtectedBoundary,
            }
        }
    };
}

pub(crate) use select_git_effect_verdict;

macro_rules! configured_publication_matches {
    ($repository:expr, $destination:expr, $reference:expr, $current:expr) => {
        $repository && $destination && $reference && $current
    };
}

pub(crate) use configured_publication_matches;

macro_rules! exact_git_effect_scope {
    ($recorded:expr, $requested:expr) => {
        match ($recorded, $requested) {
            (
                GitEffect::PublishOneRevision {
                    destination_repository: recorded_destination,
                    destination_ref: recorded_ref,
                    revision: recorded_revision,
                },
                GitEffect::PublishOneRevision {
                    destination_repository: requested_destination,
                    destination_ref: requested_ref,
                    revision: requested_revision,
                },
            ) => {
                recorded_destination == requested_destination
                    && recorded_ref == requested_ref
                    && recorded_revision == requested_revision
            }
            (
                GitEffect::ChangeDestinationConfiguration {
                    destination_repository: recorded_destination,
                    exact_change: recorded_change,
                },
                GitEffect::ChangeDestinationConfiguration {
                    destination_repository: requested_destination,
                    exact_change: requested_change,
                },
            ) => {
                recorded_destination == requested_destination && recorded_change == requested_change
            }
            (
                GitEffect::ExportRepositoryHistory {
                    destination_repository: recorded_destination,
                    exact_export_scope: recorded_scope,
                },
                GitEffect::ExportRepositoryHistory {
                    destination_repository: requested_destination,
                    exact_export_scope: requested_scope,
                },
            ) => recorded_destination == requested_destination && recorded_scope == requested_scope,
            _ => false,
        }
    };
}
pub(crate) use exact_git_effect_scope;

macro_rules! git_effect_reviewed_verdict {
    ($request:expr, $authorization:expr, $live:expr) => {{
        let request = $request;
        let authorization = $authorization;
        let scope_matches = match authorization {
            Some(grant) => {
                grant.repository == request.repository
                    && exact_git_effect_scope!(&grant.effect, &request.effect)
            }
            None => false,
        };
        let authority_matches = match (authorization, $live) {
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
    }};
}
pub(crate) use git_effect_reviewed_verdict;

macro_rules! configured_publication_floor {
    ($repository:expr, $destination:expr, $reference:expr, $request:expr, $verdict:expr) => {{
        let request = $request;
        match &request.effect {
            GitEffect::PublishOneRevision {
                destination_repository,
                destination_ref,
                ..
            } => {
                if configured_publication_matches!(
                    $repository == &request.repository,
                    $destination == destination_repository,
                    $reference == destination_ref,
                    matches!($verdict, GitEffectVerdict::CheckAtProtectedBoundary)
                ) {
                    Some(RuleFloor::RequireReview)
                } else {
                    None
                }
            }
            _ => None,
        }
    }};
}
pub(crate) use configured_publication_floor;
