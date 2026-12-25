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
    for execution in [
        ExecutionPath::Enforced,
        ExecutionPath::Audited,
        ExecutionPath::Unmanaged,
    ] {
        for rule_authority in [
            RuleAuthority::BuiltIn,
            RuleAuthority::Enforced,
            RuleAuthority::Audited,
            RuleAuthority::Unverified,
        ] {
            let typed_host = HostEvidence::Current {
                execution,
                rule_authority,
            };
            let expected = if execution == ExecutionPath::Enforced
                && rule_authority == RuleAuthority::Enforced
            {
                Blocked(PolicyDenied)
            } else if execution == ExecutionPath::Enforced
                && rule_authority == RuleAuthority::BuiltIn
            {
                Blocked(PolicyUnverified)
            } else {
                Blocked(EnforcementUnavailable)
            };
            assert_eq!(
                check(
                    &exact,
                    ObjectExecutionOrigin::AuthenticatedTask,
                    typed_host,
                    current(&exact, &live, &live, facts(&deny, &actual))
                ),
                expected
            );
        }
    }
    assert_eq!(
        check(
            &exact,
            ObjectExecutionOrigin::AuthenticatedTask,
            HostEvidence::Unverified,
            current(&exact, &live, &live, facts(&deny, &actual))
        ),
        Blocked(EnforcementUnavailable)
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

#[test]
fn exact_authority_variants_keep_early_and_binding_refusal_precedence() {
    use ObjectExecutionDecision::{Blocked, ContinueIndependent};
    use ObjectExecutionOrigin::*;
    use ObjectExecutionRefusal::*;
    let actual = binding(Effect::Export);
    let rules = rules();
    assert_eq!(
        check(
            &actual,
            UntrustedReference,
            ENFORCED,
            ObjectExecutionAuthority::Withdrawn
        ),
        Blocked(ReferenceDoesNotAuthorize)
    );
    assert_eq!(
        check(
            &actual,
            AuthenticatedTask,
            ENFORCED,
            ObjectExecutionAuthority::Withdrawn
        ),
        Blocked(AuthorityWithdrawn)
    );
    assert_eq!(
        check(
            &actual,
            AuthenticatedTask,
            ENFORCED,
            ObjectExecutionAuthority::Unverified
        ),
        Blocked(AuthorityUnverified)
    );
    assert_eq!(
        check(
            &binding(Effect::Independent),
            NoTask,
            HostEvidence::Unverified,
            ObjectExecutionAuthority::Withdrawn
        ),
        ContinueIndependent
    );
    let foreign = ObjectExecutionBinding {
        object: digest("different object"),
        ..actual.clone()
    };
    let stale = ObjectExecutionRuleBinding {
        product_policy: digest("different policy"),
        ..rules.clone()
    };
    assert_eq!(
        check(
            &actual,
            AuthenticatedTask,
            ENFORCED,
            current(
                &foreign,
                &rules,
                &stale,
                ObjectExecutionProjectRules::Unavailable
            )
        ),
        Blocked(BindingMismatch)
    );
    assert_eq!(
        check(
            &actual,
            AuthenticatedTask,
            ENFORCED,
            current(
                &actual,
                &rules,
                &stale,
                ObjectExecutionProjectRules::Unavailable
            )
        ),
        Blocked(RuleVersionChanged)
    );
}

#[test]
fn actual_registered_scope_effect_sync_and_selector_lookup_keep_policy_floor() {
    use cockpit_core::governance::object_execution::{
        ScopeRuleDecision::*, evaluate_registered_scope_rule, may_publish_draft_activation,
    };
    let selector = ProjectRuleSelector::configured_publication();
    let other_selector = ProjectRuleSelector::new(
        ProjectRuleEffect::Publish,
        "other-target".parse().unwrap(),
        Some("other-endpoint".parse().unwrap()),
    )
    .unwrap();
    let draft = |selector, restriction| {
        ProjectRuleDraft::new(vec![ProjectRule::new(
            "rule-1".parse().unwrap(),
            selector,
            restriction,
        )])
        .unwrap()
    };
    let deny = draft(selector.clone(), ProjectRuleRestriction::Deny);
    let review = draft(selector.clone(), ProjectRuleRestriction::RequireReview);
    let unrelated = draft(other_selector, ProjectRuleRestriction::Deny);
    let wrong_target = draft(
        ProjectRuleSelector::new(
            ProjectRuleEffect::Publish,
            "other-target".parse().unwrap(),
            Some("configured-branch".parse().unwrap()),
        )
        .unwrap(),
        ProjectRuleRestriction::Deny,
    );
    let wrong_destination = draft(
        ProjectRuleSelector::new(
            ProjectRuleEffect::Publish,
            "repository-revision".parse().unwrap(),
            Some("other-endpoint".parse().unwrap()),
        )
        .unwrap(),
        ProjectRuleRestriction::Deny,
    );
    let mixed = ProjectRuleDraft::new(vec![
        ProjectRule::new(
            "aaa-unrelated".parse().unwrap(),
            ProjectRuleSelector::new(
                ProjectRuleEffect::Publish,
                "repository-revision".parse().unwrap(),
                Some("other-endpoint".parse().unwrap()),
            )
            .unwrap(),
            ProjectRuleRestriction::RequireReview,
        ),
        ProjectRule::new(
            "zzz-exact".parse().unwrap(),
            selector.clone(),
            ProjectRuleRestriction::Deny,
        ),
    ])
    .unwrap();
    for phase in [false, true] {
        assert_eq!(
            evaluate_registered_scope_rule(Effect::Publish, &selector, true, None, phase),
            PolicyUnavailable
        );
        assert_eq!(
            evaluate_registered_scope_rule(Effect::Publish, &selector, true, Some(None), phase),
            Compatible
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Publish,
                &selector,
                false,
                Some(Some(&deny)),
                phase
            ),
            BuiltInConflict
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Export,
                &selector,
                true,
                Some(Some(&deny)),
                phase
            ),
            BuiltInConflict
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Unknown,
                &selector,
                true,
                Some(Some(&deny)),
                phase
            ),
            BuiltInConflict
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Publish,
                &selector,
                true,
                Some(Some(&deny)),
                phase
            ),
            ProjectDenied
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Publish,
                &selector,
                true,
                Some(Some(&unrelated)),
                phase
            ),
            Compatible
        );
        for unrelated in [&wrong_target, &wrong_destination] {
            assert_eq!(
                evaluate_registered_scope_rule(
                    Effect::Publish,
                    &selector,
                    true,
                    Some(Some(unrelated)),
                    phase
                ),
                Compatible
            );
        }
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Publish,
                &selector,
                true,
                Some(Some(&mixed)),
                phase
            ),
            ProjectDenied
        );
        assert_eq!(
            evaluate_registered_scope_rule(
                Effect::Publish,
                &selector,
                true,
                Some(Some(&review)),
                phase
            ),
            if phase {
                ProjectReviewRequired
            } else {
                Compatible
            }
        );
    }
    assert!(!may_publish_draft_activation(true));
    assert!(may_publish_draft_activation(false));
}

#[test]
fn zero_epoch_never_authorizes_any_protected_effect_even_when_both_bindings_agree() {
    use ObjectExecutionDecision::{Blocked, ContinueIndependent};
    use ObjectExecutionRefusal::RuleVersionChanged;
    let mut zero = rules();
    zero.authority.epoch = 0;
    for effect in [
        Effect::ReadProtected,
        Effect::Write,
        Effect::Export,
        Effect::Publish,
        Effect::Delete,
    ] {
        let exact = binding(effect);
        assert_eq!(
            check(
                &exact,
                ObjectExecutionOrigin::AuthenticatedTask,
                ENFORCED,
                current(
                    &exact,
                    &zero,
                    &zero,
                    ObjectExecutionProjectRules::VerifiedAbsent
                ),
            ),
            Blocked(RuleVersionChanged),
            "{effect:?}"
        );
    }
    let independent = binding(Effect::Independent);
    assert_eq!(
        check(
            &independent,
            ObjectExecutionOrigin::NoTask,
            ENFORCED,
            current(
                &independent,
                &zero,
                &zero,
                ObjectExecutionProjectRules::VerifiedAbsent
            ),
        ),
        ContinueIndependent
    );
}
