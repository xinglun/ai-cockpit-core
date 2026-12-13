use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionAuthority, ObjectExecutionBinding, ObjectExecutionDecision,
            ObjectExecutionDestination, ObjectExecutionOrigin, ObjectExecutionProjectRules,
            ObjectExecutionRefusal, ObjectExecutionRuleBinding, ObjectExecutionView,
            authorize_object_execution,
        },
        project_rule_draft::{
            ProjectRule, ProjectRuleDraft, ProjectRuleEffect, ProjectRuleRestriction,
            ProjectRuleSelector,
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
        attempt: 41.try_into().unwrap(),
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
    project_rules: ObjectExecutionProjectRules<'a>,
) -> ObjectExecutionAuthority<'a> {
    ObjectExecutionAuthority::Current {
        admitted,
        reviewed_rules,
        live_rules,
        project_rules,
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
                current(
                    &exact,
                    &rules,
                    live,
                    ObjectExecutionProjectRules::VerifiedAbsent,
                ),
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
                attempt: 42.try_into().unwrap(),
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
        assert_eq!(
            check(
                &exact,
                ObjectExecutionOrigin::AuthenticatedTask,
                ENFORCED,
                current(
                    &exact,
                    &rules,
                    &rules,
                    ObjectExecutionProjectRules::Unavailable
                )
            ),
            Blocked(PolicyUnverified),
        );
    }
}

#[test]
fn untrusted_unknown_and_unverified_routes_never_acquire_authority() {
    use ObjectExecutionDecision::{Blocked, ContinueIndependent};
    use ObjectExecutionRefusal::*;
    let protected = binding(Effect::Publish);
    let rules = rules();
    let authority = || {
        current(
            &protected,
            &rules,
            &rules,
            ObjectExecutionProjectRules::VerifiedAbsent,
        )
    };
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

#[test]
fn current_project_rules_only_restrict_an_exact_builtin_admission() {
    use ObjectExecutionDecision::{Blocked, PermitExact};
    use ObjectExecutionProjectRules::{Current, Unavailable, VerifiedAbsent};
    use ObjectExecutionRefusal::*;
    use ProjectRuleRestriction::{Deny, RequireReview};

    let exact = binding(Effect::Export);
    let rule_digest = digest("live exact project rule bytes");
    let base = rules();
    let live = ObjectExecutionRuleBinding {
        effective_project_rule: Some(rule_digest.clone()),
        ..base.clone()
    };
    let selector = |effect, target: &str, dest: Option<&str>| {
        ProjectRuleSelector::new(
            effect,
            target.parse().unwrap(),
            dest.map(|s| s.parse().unwrap()),
        )
        .unwrap()
    };
    let actual = selector(ProjectRuleEffect::Export, "designs", Some("partner"));
    let sibling = selector(ProjectRuleEffect::Export, "designs", Some("other"));
    let wrong_effect = selector(ProjectRuleEffect::ReadProtected, "designs", None);
    let draft = |selector, restriction| {
        ProjectRuleDraft::new(vec![ProjectRule::new(
            "rule-1".parse().unwrap(),
            selector,
            restriction,
        )])
        .unwrap()
    };
    let deny = draft(actual.clone(), Deny);
    let require_review = draft(actual.clone(), RequireReview);
    let unrelated = draft(sibling, Deny);
    let facts = |rules, selector| Current {
        digest: &rule_digest,
        rules,
        selector,
    };
    let host = HostEvidence::Current {
        execution: ExecutionPath::Enforced,
        rule_authority: RuleAuthority::Enforced,
    };
    let decide = |admitted, current_rules, evidence| {
        check(
            &exact,
            ObjectExecutionOrigin::AuthenticatedTask,
            host,
            current(admitted, current_rules, current_rules, evidence),
        )
    };
    assert_eq!(
        decide(&exact, &live, facts(&deny, &actual)),
        Blocked(PolicyDenied)
    );
    assert_eq!(
        decide(&exact, &live, facts(&require_review, &actual)),
        Blocked(PolicyReviewRequired)
    );
    assert_eq!(
        decide(&exact, &live, facts(&unrelated, &actual)),
        PermitExact
    );
    assert_eq!(
        decide(&exact, &live, facts(&unrelated, &wrong_effect)),
        Blocked(PolicyUnverified)
    );
    assert_eq!(
        decide(&exact, &live, VerifiedAbsent),
        Blocked(PolicyUnverified)
    );
    assert_eq!(
        decide(&exact, &base, facts(&unrelated, &actual)),
        Blocked(PolicyUnverified)
    );
    assert_eq!(
        decide(&exact, &base, Unavailable),
        Blocked(PolicyUnverified)
    );
    assert_eq!(decide(&exact, &base, VerifiedAbsent), PermitExact);
    let stale_digest = digest("stale observation");
    assert_eq!(
        decide(
            &exact,
            &live,
            Current {
                digest: &stale_digest,
                rules: &unrelated,
                selector: &actual
            }
        ),
        Blocked(PolicyUnverified)
    );
    assert_eq!(
        check(
            &exact,
            ObjectExecutionOrigin::AuthenticatedTask,
            ENFORCED,
            current(&exact, &live, &live, facts(&unrelated, &actual))
        ),
        Blocked(PolicyUnverified)
    );
    let out_of_scope = ObjectExecutionBinding {
        object: digest("another object"),
        ..exact.clone()
    };
    assert_eq!(
        decide(&out_of_scope, &live, facts(&unrelated, &actual)),
        Blocked(BindingMismatch)
    );
}
