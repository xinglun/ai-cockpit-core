use cockpit_core::governance::governance_assurance::{
    Assurance, Effect, ExecutionPath, GovernanceAction, HostEvidence, Protection, RuleAuthority,
};

fn strong() -> HostEvidence {
    HostEvidence::Current {
        execution: ExecutionPath::Enforced,
        rule_authority: RuleAuthority::BuiltIn,
    }
}

#[test]
fn protected_effects_require_strong_enforcement_without_project_rules() {
    for effect in [
        Effect::ReadProtected,
        Effect::Write,
        Effect::Export,
        Effect::Publish,
        Effect::Delete,
    ] {
        assert_eq!(
            effect.assess(strong()),
            Protection::new(Assurance::Enforced, GovernanceAction::CheckAtCommit)
        );
        assert_eq!(
            effect.assess(HostEvidence::Current {
                execution: ExecutionPath::Audited,
                rule_authority: RuleAuthority::Enforced,
            }),
            Protection::new(Assurance::Detection, GovernanceAction::PauseProtectedAction)
        );
    }
}

#[test]
fn unknown_or_stale_facts_never_grant_execution() {
    for effect in [Effect::Unknown, Effect::ReadProtected] {
        assert_eq!(
            effect.assess(HostEvidence::Unverified),
            Protection::new(
                Assurance::Unsupported,
                GovernanceAction::PauseProtectedAction
            )
        );
    }
    assert_eq!(
        Effect::Unknown.assess(strong()).action(),
        GovernanceAction::PauseProtectedAction
    );
}

#[test]
fn only_dependent_work_pauses_when_capability_is_unavailable() {
    assert_eq!(
        Effect::Independent
            .assess(HostEvidence::Unverified)
            .action(),
        GovernanceAction::ContinueIndependent
    );
    assert_eq!(
        Effect::Publish.assess(HostEvidence::Current {
            execution: ExecutionPath::Unmanaged,
            rule_authority: RuleAuthority::Enforced,
        }),
        Protection::new(
            Assurance::Unsupported,
            GovernanceAction::PauseProtectedAction
        )
    );
}

#[test]
fn audited_policy_source_does_not_make_enforced_execution_strong() {
    let evidence = HostEvidence::Current {
        execution: ExecutionPath::Enforced,
        rule_authority: RuleAuthority::Audited,
    };
    assert_eq!(
        Effect::Delete.assess(evidence).assurance(),
        Assurance::Detection
    );
    assert!(!evidence.can_enable_project_rules());
    assert!(!strong().can_enable_project_rules());
    assert!(
        HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced,
        }
        .can_enable_project_rules()
    );
    assert!(!HostEvidence::Unverified.can_enable_project_rules());
}

#[test]
fn enforced_rule_authority_cannot_outlive_the_enforced_execution_path() {
    for execution in [ExecutionPath::Audited, ExecutionPath::Unmanaged] {
        let current = HostEvidence::Current {
            execution,
            rule_authority: RuleAuthority::Enforced,
        };
        assert!(!current.can_enable_project_rules());
        assert_eq!(
            Effect::Publish.assess(current).action(),
            GovernanceAction::PauseProtectedAction
        );
        assert_eq!(
            Effect::Independent.assess(current).action(),
            GovernanceAction::ContinueIndependent
        );
    }
}

#[test]
fn assurance_and_enablement_project_every_actual_host_and_effect_variant() {
    use Assurance::*;
    use ExecutionPath as Path;
    use GovernanceAction::*;
    use RuleAuthority as Authority;

    let mut hosts = vec![(HostEvidence::Unverified, Unsupported, false)];
    for (execution, expectations) in [
        (Path::Enforced, [Enforced, Enforced, Detection, Unsupported]),
        (Path::Audited, [Detection, Detection, Detection, Detection]),
        (
            Path::Unmanaged,
            [Unsupported, Unsupported, Unsupported, Unsupported],
        ),
    ] {
        for (rule_authority, expected) in [
            Authority::BuiltIn,
            Authority::Enforced,
            Authority::Audited,
            Authority::Unverified,
        ]
        .into_iter()
        .zip(expectations)
        {
            hosts.push((
                HostEvidence::Current {
                    execution,
                    rule_authority,
                },
                expected,
                execution == Path::Enforced && rule_authority == Authority::Enforced,
            ));
        }
    }
    for (host, assurance, enablement) in hosts {
        assert_eq!(host.can_enable_project_rules(), enablement);
        for effect in [
            Effect::Independent,
            Effect::ReadProtected,
            Effect::Write,
            Effect::Export,
            Effect::Publish,
            Effect::Delete,
            Effect::Unknown,
        ] {
            let expected = match effect {
                Effect::Independent => Protection::new(assurance, ContinueIndependent),
                Effect::Unknown => Protection::new(Unsupported, PauseProtectedAction),
                _ if assurance == Enforced => Protection::new(Enforced, CheckAtCommit),
                _ => Protection::new(assurance, PauseProtectedAction),
            };
            assert_eq!(effect.assess(host), expected);
        }
    }
}
