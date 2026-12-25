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

macro_rules! object_execution_early_typed {
    ($origin:expr, $effect:expr, $action:expr, $destination:expr) => {
        object_execution_early_decision!(
            matches!($origin, ObjectExecutionOrigin::UntrustedReference),
            matches!($effect, Effect::Independent),
            matches!($effect, Effect::Unknown),
            matches!($action, GovernanceAction::CheckAtCommit),
            matches!($origin, ObjectExecutionOrigin::AuthenticatedTask),
            !matches!($effect, Effect::Export | Effect::Publish) || $destination.is_some()
        )
    };
}
pub(super) use object_execution_early_typed;

macro_rules! exact_object_execution_binding {
    ($admitted:expr, $actual:expr) => {{
        let admitted = $admitted;
        let actual = $actual;
        admitted.repository == actual.repository
            && admitted.work_item == actual.work_item
            && admitted.actor == actual.actor
            && admitted.attempt == actual.attempt
            && admitted.scope == actual.scope
            && matches!(
                (&admitted.effect, &actual.effect),
                (Effect::Independent, Effect::Independent)
                    | (Effect::ReadProtected, Effect::ReadProtected)
                    | (Effect::Write, Effect::Write)
                    | (Effect::Export, Effect::Export)
                    | (Effect::Publish, Effect::Publish)
                    | (Effect::Delete, Effect::Delete)
                    | (Effect::Unknown, Effect::Unknown)
            )
            && admitted.operation == actual.operation
            && admitted.object == actual.object
            && match (&admitted.destination, &actual.destination) {
                (None, None) => true,
                (
                    Some(ObjectExecutionDestination::Repository(left)),
                    Some(ObjectExecutionDestination::Repository(right)),
                )
                | (
                    Some(ObjectExecutionDestination::Endpoint(left)),
                    Some(ObjectExecutionDestination::Endpoint(right)),
                ) => left == right,
                _ => false,
            }
    }};
}
pub(super) use exact_object_execution_binding;

macro_rules! exact_object_execution_rule_binding {
    ($reviewed:expr, $current:expr) => {{
        let reviewed = $reviewed;
        let current = $current;
        reviewed.product_policy == current.product_policy
            && reviewed.effective_project_rule == current.effective_project_rule
            && exact_rule_authority_lineage!(reviewed.authority, current.authority)
    }};
}
pub(super) use exact_object_execution_rule_binding;

macro_rules! object_execution_authority_decision {
    ($authority:expr, $actual:expr, $host:expr, $effect:expr) => {
        match $authority {
            ObjectExecutionAuthority::Current {
                admitted,
                reviewed_rules,
                live_rules: current,
                project_rules,
            } => object_execution_exact_decision!(
                exact_object_execution_binding!(admitted, $actual),
                exact_object_execution_rule_binding!(reviewed_rules, current),
                project_restriction($host, current, $effect, project_rules)
            ),
            ObjectExecutionAuthority::Withdrawn => Blocked(AuthorityWithdrawn),
            ObjectExecutionAuthority::Unverified => Blocked(AuthorityUnverified),
        }
    };
}
pub(super) use object_execution_authority_decision;

macro_rules! typed_project_rule_readback {
    (
        $evidence:expr, $configured:expr, $host:expr,
        $effect:expr, $unverified:expr
    ) => {
        match $evidence {
            ObjectExecutionProjectRules::VerifiedAbsent => {
                project_rule_readback!(absent, $configured.is_some(), $unverified)
            }
            ObjectExecutionProjectRules::Current {
                digest,
                rules,
                selector,
            } => project_rule_readback!(
                current,
                $host.can_enable_project_rules(),
                $configured == Some(digest),
                matches!(
                    ($effect, selector.effect()),
                    (
                        Some(ProjectRuleEffect::ReadProtected),
                        ProjectRuleEffect::ReadProtected
                    ) | (Some(ProjectRuleEffect::Write), ProjectRuleEffect::Write)
                        | (Some(ProjectRuleEffect::Export), ProjectRuleEffect::Export)
                        | (Some(ProjectRuleEffect::Publish), ProjectRuleEffect::Publish)
                        | (Some(ProjectRuleEffect::Delete), ProjectRuleEffect::Delete)
                ),
                exact_project_restriction(rules, selector),
                $unverified
            ),
            ObjectExecutionProjectRules::Unavailable => Err($unverified),
        }
    };
}
pub(super) use typed_project_rule_readback;
