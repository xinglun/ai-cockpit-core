use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionAuthority, ObjectExecutionBinding, ObjectExecutionDecision,
            ObjectExecutionDestination, ObjectExecutionOrigin, ObjectExecutionRefusal,
            ObjectExecutionRuleBinding, ObjectExecutionView, ObjectRuleDecision,
            authorize_object_execution,
        },
    },
};

const ENFORCED: HostEvidence = HostEvidence::Current {
    execution: ExecutionPath::Enforced,
    rule_authority: RuleAuthority::BuiltIn,
};

fn digest(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

fn binding(effect: Effect) -> ObjectExecutionBinding {
    ObjectExecutionBinding {
        repository: digest("exact repository"),
        work_item: digest("current work item"),
        actor: digest("authenticated task actor"),
        scope: digest("exact current task scope"),
        effect,
        operation: digest("exact operation"),
        object: digest("exact object"),
        destination: matches!(effect, Effect::Export | Effect::Publish)
            .then(|| ObjectExecutionDestination::Endpoint(digest("exact endpoint"))),
    }
}

fn rules() -> ObjectExecutionRuleBinding {
    ObjectExecutionRuleBinding {
        product_policy: digest("installed product policy"),
        effective_project_rule: None,
        authority: RuleAuthorityVersion {
            epoch: 7,
            snapshot: digest("current rule authority"),
        },
    }
}

fn check(
    actual: &ObjectExecutionBinding,
    origin: ObjectExecutionOrigin,
    host: HostEvidence,
    authority: ObjectExecutionAuthority<'_>,
) -> ObjectExecutionDecision {
    authorize_object_execution(ObjectExecutionView {
        origin,
        host,
        actual,
        authority,
    })
}

fn current<'a>(
    admitted: &'a ObjectExecutionBinding,
    reviewed_rules: &'a ObjectExecutionRuleBinding,
    live_rules: &'a ObjectExecutionRuleBinding,
    effect: ObjectRuleDecision,
) -> ObjectExecutionAuthority<'a> {
    ObjectExecutionAuthority::Current {
        admitted,
        reviewed_rules,
        live_rules,
        effect,
    }
}

#[test]
fn only_exact_current_protected_effect_can_proceed() {
    use ObjectExecutionDecision::{Blocked, PermitExact};
    use ObjectExecutionRefusal::*;
    for effect in [
        Effect::ReadProtected,
        Effect::Write,
        Effect::Export,
        Effect::Publish,
        Effect::Delete,
    ] {
        let exact = binding(effect);
        let rules = rules();
        let permit = |actual: &ObjectExecutionBinding, live: &ObjectExecutionRuleBinding| {
            check(
                actual,
                ObjectExecutionOrigin::AuthenticatedTask,
                ENFORCED,
                current(&exact, &rules, live, ObjectRuleDecision::Permit),
            )
        };
        assert_eq!(permit(&exact, &rules), PermitExact);
        let foreign = || digest("nonmatching scope value");
        for drift in [
            ObjectExecutionBinding {
                repository: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                work_item: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                actor: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                scope: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                operation: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                object: foreign(),
                ..exact.clone()
            },
            ObjectExecutionBinding {
                effect: if effect == Effect::Write {
                    Effect::Delete
                } else {
                    Effect::Write
                },
                ..exact.clone()
            },
            ObjectExecutionBinding {
                destination: Some(ObjectExecutionDestination::Repository(digest(
                    "exact endpoint",
                ))),
                ..exact.clone()
            },
        ] {
            assert_eq!(
                permit(&drift, &rules),
                Blocked(BindingMismatch),
                "{drift:?}"
            );
        }
        for stale in [
            ObjectExecutionRuleBinding {
                product_policy: foreign(),
                ..rules.clone()
            },
            ObjectExecutionRuleBinding {
                effective_project_rule: Some(foreign()),
                ..rules.clone()
            },
            ObjectExecutionRuleBinding {
                authority: RuleAuthorityVersion {
                    epoch: 6,
                    ..rules.authority.clone()
                },
                ..rules.clone()
            },
            ObjectExecutionRuleBinding {
                authority: RuleAuthorityVersion {
                    snapshot: foreign(),
                    ..rules.authority.clone()
                },
                ..rules.clone()
            },
        ] {
            assert_eq!(permit(&exact, &stale), Blocked(RuleVersionChanged));
        }
        for (decision, refusal) in [
            (ObjectRuleDecision::Deny, PolicyDenied),
            (ObjectRuleDecision::Unverified, PolicyUnverified),
        ] {
            assert_eq!(
                check(
                    &exact,
                    ObjectExecutionOrigin::AuthenticatedTask,
                    ENFORCED,
                    current(&exact, &rules, &rules, decision)
                ),
                Blocked(refusal)
            );
        }
    }
}

#[test]
fn untrusted_unknown_and_unverified_routes_never_acquire_authority() {
    use ObjectExecutionDecision::{Blocked, ContinueIndependent};
    use ObjectExecutionRefusal::*;
    let protected = binding(Effect::Publish);
    let rules = rules();
    let authority = || current(&protected, &rules, &rules, ObjectRuleDecision::Permit);
    assert_eq!(
        check(
            &protected,
            ObjectExecutionOrigin::UntrustedReference,
            ENFORCED,
            authority()
        ),
        Blocked(ReferenceDoesNotAuthorize),
    );
    assert_eq!(
        check(
            &protected,
            ObjectExecutionOrigin::NoTask,
            ENFORCED,
            authority()
        ),
        Blocked(AuthenticatedTaskRequired),
    );
    assert_eq!(
        check(
            &binding(Effect::Unknown),
            ObjectExecutionOrigin::AuthenticatedTask,
            ENFORCED,
            authority(),
        ),
        Blocked(UnknownEffect),
    );
    for host in [
        HostEvidence::Unverified,
        HostEvidence::Current {
            execution: ExecutionPath::Audited,
            rule_authority: RuleAuthority::BuiltIn,
        },
        HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Audited,
        },
    ] {
        assert_eq!(
            check(
                &protected,
                ObjectExecutionOrigin::AuthenticatedTask,
                host,
                authority()
            ),
            Blocked(EnforcementUnavailable),
        );
    }
    assert_eq!(
        check(
            &ObjectExecutionBinding {
                destination: None,
                ..protected.clone()
            },
            ObjectExecutionOrigin::AuthenticatedTask,
            ENFORCED,
            authority()
        ),
        Blocked(DestinationRequired),
    );
    for (authority, refusal) in [
        (ObjectExecutionAuthority::Withdrawn, AuthorityWithdrawn),
        (ObjectExecutionAuthority::Unverified, AuthorityUnverified),
    ] {
        assert_eq!(
            check(
                &protected,
                ObjectExecutionOrigin::AuthenticatedTask,
                ENFORCED,
                authority
            ),
            Blocked(refusal),
        );
    }
    let independent = binding(Effect::Independent);
    assert_eq!(
        check(
            &independent,
            ObjectExecutionOrigin::NoTask,
            HostEvidence::Unverified,
            ObjectExecutionAuthority::Unverified
        ),
        ContinueIndependent,
    );
    assert_eq!(
        check(
            &independent,
            ObjectExecutionOrigin::UntrustedReference,
            HostEvidence::Unverified,
            ObjectExecutionAuthority::Unverified
        ),
        Blocked(ReferenceDoesNotAuthorize),
    );
}
