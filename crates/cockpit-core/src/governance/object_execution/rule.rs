macro_rules! object_execution_early_decision {
    ($untrusted:expr, $independent:expr, $unknown:expr, $enforced:expr, $task:expr, $destination:expr) => {
        if $untrusted {
            Some(Blocked(ReferenceDoesNotAuthorize))
        } else if $independent {
            Some(ContinueIndependent)
        } else if $unknown {
            Some(Blocked(UnknownEffect))
        } else if !$enforced {
            Some(Blocked(EnforcementUnavailable))
        } else if !$task {
            Some(Blocked(AuthenticatedTaskRequired))
        } else if !$destination {
            Some(Blocked(DestinationRequired))
        } else {
            None
        }
    };
}
pub(super) use object_execution_early_decision;

macro_rules! object_execution_exact_decision {
    ($binding_exact:expr, $rules_current:expr, $project_restriction:expr) => {
        if !$binding_exact {
            Blocked(BindingMismatch)
        } else if !$rules_current {
            Blocked(RuleVersionChanged)
        } else {
            match $project_restriction {
                Err(_) => Blocked(PolicyUnverified),
                Ok(Some(Deny)) => Blocked(PolicyDenied),
                Ok(Some(RequireReview)) => Blocked(PolicyReviewRequired),
                Ok(None) => PermitExact,
            }
        }
    };
}
pub(super) use object_execution_exact_decision;

macro_rules! project_rule_readback {
    (absent, $configured:expr, $unverified:expr) => {
        if $configured {
            Err($unverified)
        } else {
            Ok(None)
        }
    };
    (current, $host:expr, $digest:expr, $effect:expr, $restriction:expr, $unverified:expr) => {
        if $host && $digest && $effect {
            Ok($restriction)
        } else {
            Err($unverified)
        }
    };
}
pub(super) use project_rule_readback;
