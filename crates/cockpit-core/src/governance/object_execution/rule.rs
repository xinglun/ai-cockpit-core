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
    ($binding_exact:expr, $rules_current:expr, $policy_permits:expr, $policy_denies:expr) => {
        if !$binding_exact {
            Blocked(BindingMismatch)
        } else if !$rules_current {
            Blocked(RuleVersionChanged)
        } else if $policy_denies {
            Blocked(PolicyDenied)
        } else if !$policy_permits {
            Blocked(PolicyUnverified)
        } else {
            PermitExact
        }
    };
}
pub(super) use object_execution_exact_decision;
