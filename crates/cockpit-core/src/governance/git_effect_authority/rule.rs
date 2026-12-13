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
