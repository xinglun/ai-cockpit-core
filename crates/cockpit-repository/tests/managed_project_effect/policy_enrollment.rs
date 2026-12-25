use super::*;

#[test]
fn trusted_live_project_digest_cannot_be_replaced_by_stale_synchronized_policy() {
    use cockpit_core::governance::{
        object_execution::ObjectExecutionRefusal as Refusal,
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    };
    const ACTIVE: &[u8] = b"schema_version = 1\n[[rules]]\nid = 'protect-one'\neffect = 'write'\ntarget = 'fixture-protected'\nrestriction = 'deny'\n";
    for currently_configured in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let remote = prepare_configured_object_rule_checkout(root.path());
        if currently_configured {
            publish_synthetic_policy(root.path(), &remote, ACTIVE);
        }
        let directory =
            cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
        let journal = ManagedGitEffectAudit::new(&directory, root.path());
        let mut bind = binding();
        bind.repository = cockpit_repository::repository_id(root.path());
        let policy =
            ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
        let mut expected = rules();
        if currently_configured {
            expected.effective_project_rule = Some(Digest::sha256_bytes(ACTIVE));
        }
        let mut changed = expected.clone();
        changed.effective_project_rule = Some(digest("new independently observed project rule"));
        let build = |reviewed: &ObjectExecutionRuleBinding, live: &ObjectExecutionRuleBinding| {
            let mut current = authority(bind.clone(), &policy);
            current.enrollment.as_mut().unwrap().state = match &live.effective_project_rule {
                Some(digest) => ObjectRuleEnrollmentState::Current(digest.clone()),
                None => ObjectRuleEnrollmentState::NeverEnrolled,
            };
            if let ObjectEffectAuthorization::Current {
                reviewed_rules,
                live_rules,
                host,
                ..
            } = &mut current.facts
            {
                *reviewed_rules = reviewed.clone();
                *live_rules = live.clone();
                *host = HostEvidence::Current {
                    execution: ExecutionPath::Enforced,
                    rule_authority: RuleAuthority::Enforced,
                };
            }
            current
        };
        let selector = ProjectRuleSelector::new(
            ProjectRuleEffect::Write,
            "fixture-ordinary".parse().unwrap(),
            None,
        )
        .unwrap();
        let path = root.path().join("receiver-only");
        let mut sink = Sink {
            path: path.clone(),
            rules_at_commit: expected.clone(),
            receipt: None,
            acknowledge: true,
            invocations: 0,
            local_rule_consistency: None,
        };
        for reviewed in [&expected, &changed] {
            let stale = build(reviewed, &changed);
            let mut engine = RegisteredObjectEffect::new(
                bind.operation.clone(),
                bind.effect,
                &stale,
                &mut sink,
                &journal,
            )
            .with_synced_policy(&policy)
            .with_policy_selector(bind.clone(), selector.clone())
            .unwrap();
            let result =
                engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind);
            assert_eq!(
                result,
                ManagedObjectEffectResult::Blocked(Refusal::RuleVersionChanged),
                "a known live digest mismatch must stop before claim or receiver; configured={currently_configured}"
            );
            let independent = ObjectExecutionBinding {
                work_item: digest("unrelated WI"),
                effect: Effect::Independent,
                ..bind.clone()
            };
            assert_eq!(
                engine.execute(
                    root.path(),
                    ObjectExecutionOrigin::AuthenticatedTask,
                    &independent
                ),
                ManagedObjectEffectResult::ContinueIndependent,
            );
            assert_eq!(stale.reads.get(), 1);
        }
        assert!(!root.path().join("managed-git-effect-attempts").exists());
        assert!(!path.exists());
        assert_eq!(sink.invocations, 0);

        let exact = build(&expected, &expected);
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &exact,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(bind.clone(), selector)
        .unwrap();
        assert!(matches!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::Recorded { .. },
        ));
        assert_eq!(fs::read(&path).unwrap(), b"inert\n");
        assert_eq!(sink.invocations, 1);
    }
}

#[test]
fn observed_missing_enrolled_rule_cannot_silently_downgrade_the_live_session() {
    use cockpit_core::governance::{
        object_execution::ObjectExecutionRefusal as Refusal,
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    };
    const ACTIVE: &[u8] = b"schema_version = 1\n[[rules]]\nid = 'protect-one'\neffect = 'write'\ntarget = 'fixture-protected'\nrestriction = 'deny'\n";
    let root = tempfile::tempdir().unwrap();
    let remote = prepare_configured_object_rule_checkout(root.path());
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    let mut bind = binding();
    bind.repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    assert!(
        policy.refresh().is_ok(),
        "genuinely absent initial rule remains usable"
    );
    assert!(policy.configured_publication_target().is_some());
    publish_synthetic_policy(root.path(), &remote, ACTIVE);
    assert!(
        policy.refresh().is_ok(),
        "first actual rule activation must remain available"
    );
    let mut expected = rules();
    expected.effective_project_rule = Some(Digest::sha256_bytes(ACTIVE));
    let mut current = authority(bind.clone(), &policy);
    current.enrollment.as_mut().unwrap().state =
        ObjectRuleEnrollmentState::Current(expected.effective_project_rule.clone().unwrap());
    if let ObjectEffectAuthorization::Current {
        reviewed_rules,
        live_rules,
        host,
        ..
    } = &mut current.facts
    {
        *reviewed_rules = expected.clone();
        *live_rules = expected.clone();
        *host = HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced,
        };
    }
    fs::remove_file(root.path().join(".ai/governance/rules.toml")).unwrap();
    configured_checkout::git_in_bound_receiver(root.path(), &remote, &["read-tree", "HEAD"]);
    configured_checkout::git_in_bound_receiver(
        root.path(),
        &remote,
        &["rm", "--cached", "--", ".ai/governance/rules.toml"],
    );
    configured_checkout::git_in_bound_receiver(
        root.path(),
        &remote,
        &["commit", "-qm", "synthetic unapproved deletion"],
    );
    use cockpit_repository::governance::managed_project_effect::ConfiguredObjectPolicySyncError;
    assert_eq!(
        policy.refresh(),
        Err(ConfiguredObjectPolicySyncError::PreviouslyEnrolledRuleMissing),
        "remote file deletion cannot become never enrolled"
    );
    assert_eq!(
        policy.refresh(),
        Err(ConfiguredObjectPolicySyncError::PreviouslyEnrolledRuleMissing)
    );
    assert!(policy.configured_publication_target().is_none());

    let selector = ProjectRuleSelector::new(
        ProjectRuleEffect::Write,
        "fixture-ordinary".parse().unwrap(),
        None,
    )
    .unwrap();
    let path = root.path().join("receiver-only");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: expected,
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    {
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &current,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(bind.clone(), selector.clone())
        .unwrap();
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::Blocked(Refusal::PolicyUnverified),
        );
        let independent = ObjectExecutionBinding {
            work_item: digest("unrelated WI"),
            effect: Effect::Independent,
            ..bind.clone()
        };
        assert_eq!(
            engine.execute(
                root.path(),
                ObjectExecutionOrigin::AuthenticatedTask,
                &independent
            ),
            ManagedObjectEffectResult::ContinueIndependent,
        );
    }
    assert!(!root.path().join("managed-git-effect-attempts").exists());
    assert!(!path.exists());
    assert_eq!(sink.invocations, 0);

    publish_synthetic_policy(root.path(), &remote, ACTIVE);
    assert!(
        policy.refresh().is_ok(),
        "a verified current rule restores the session"
    );
    assert!(policy.configured_publication_target().is_some());
    let mut engine = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &current,
        &mut sink,
        &journal,
    )
    .with_synced_policy(&policy)
    .with_policy_selector(bind.clone(), selector)
    .unwrap();
    assert!(matches!(
        engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::Recorded { .. },
    ));
    assert_eq!(fs::read(&path).unwrap(), b"inert\n");
    assert_eq!(sink.invocations, 1);
}

#[test]
fn zero_config_all_five_protected_effects_use_exact_managed_authority() {
    use cockpit_core::governance::object_execution::{
        ObjectExecutionDestination, ObjectExecutionRefusal as Refusal,
    };
    let root = tempfile::tempdir().unwrap();
    prepare_configured_object_rule_checkout(root.path());
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    let repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &repository).unwrap();
    for (index, effect) in [
        Effect::ReadProtected,
        Effect::Write,
        Effect::Export,
        Effect::Publish,
        Effect::Delete,
    ]
    .into_iter()
    .enumerate()
    {
        let mut bind = binding();
        bind.repository = repository.clone();
        bind.effect = effect;
        bind.operation = digest(&format!("synthetic managed operation {effect:?}"));
        bind.attempt = (300u128 + index as u128).try_into().unwrap();
        bind.destination = match effect {
            Effect::Export => Some(ObjectExecutionDestination::Endpoint(digest(
                "inert endpoint",
            ))),
            Effect::Publish => Some(ObjectExecutionDestination::Repository(digest("inert repo"))),
            _ => None,
        };
        let current = authority(bind.clone(), &policy);
        let mut downgraded = authority(bind.clone(), &policy);
        if let ObjectEffectAuthorization::Current { host, .. } = &mut downgraded.facts {
            *host = HostEvidence::Current {
                execution: ExecutionPath::Audited,
                rule_authority: RuleAuthority::BuiltIn,
            };
        }
        let mut withdrawn = authority(bind.clone(), &policy);
        withdrawn.facts = ObjectEffectAuthorization::Withdrawn;
        let path = root.path().join(format!("receiver-{index}"));
        let mut sink = Sink {
            path: path.clone(),
            rules_at_commit: rules(),
            receipt: None,
            acknowledge: true,
            invocations: 0,
            local_rule_consistency: None,
        };
        let mut wrong = bind.clone();
        wrong.object = digest("wrong protected object");
        for (auth, origin, actual, refusal) in [
            (
                &current,
                ObjectExecutionOrigin::UntrustedReference,
                &bind,
                Refusal::ReferenceDoesNotAuthorize,
            ),
            (
                &downgraded,
                ObjectExecutionOrigin::AuthenticatedTask,
                &bind,
                Refusal::EnforcementUnavailable,
            ),
            (
                &withdrawn,
                ObjectExecutionOrigin::AuthenticatedTask,
                &bind,
                Refusal::AuthorityWithdrawn,
            ),
            (
                &current,
                ObjectExecutionOrigin::AuthenticatedTask,
                &wrong,
                Refusal::BindingMismatch,
            ),
        ] {
            let mut engine = RegisteredObjectEffect::new(
                bind.operation.clone(),
                effect,
                auth,
                &mut sink,
                &journal,
            )
            .with_synced_policy(&policy);
            assert_eq!(
                engine.execute(root.path(), origin, actual),
                ManagedObjectEffectResult::Blocked(refusal),
                "{effect:?}",
            );
        }
        if bind.destination.is_some() {
            let mut wrong_target = bind.clone();
            wrong_target.destination = Some(ObjectExecutionDestination::Endpoint(digest(
                "wrong destination",
            )));
            let mut engine = RegisteredObjectEffect::new(
                bind.operation.clone(),
                effect,
                &current,
                &mut sink,
                &journal,
            )
            .with_synced_policy(&policy);
            assert_eq!(
                engine.execute(
                    root.path(),
                    ObjectExecutionOrigin::AuthenticatedTask,
                    &wrong_target
                ),
                ManagedObjectEffectResult::Blocked(Refusal::BindingMismatch),
            );
            wrong_target.destination = None;
            assert_eq!(
                engine.execute(
                    root.path(),
                    ObjectExecutionOrigin::AuthenticatedTask,
                    &wrong_target
                ),
                ManagedObjectEffectResult::Blocked(Refusal::DestinationRequired),
            );
        }
        assert!(
            !root
                .path()
                .join("managed-git-effect-attempts")
                .join(format!("{:032x}.receipt", bind.attempt.get()))
                .exists()
        );
        assert!(!path.exists());
        assert_eq!(sink.invocations, 0);
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            effect,
            &current,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        let outcome = engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind);
        assert!(
            matches!(outcome, ManagedObjectEffectResult::Recorded { .. }),
            "{effect:?}"
        );
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            outcome
        );
        assert_eq!(fs::read(&path).unwrap(), b"inert\n");
        assert_eq!(sink.invocations, 1);
    }
}

#[test]
fn reconstructed_policy_session_requires_independent_exact_enrollment_evidence() {
    use cockpit_core::governance::{
        object_execution::ObjectExecutionRefusal as Refusal,
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    };
    const ACTIVE: &[u8] = b"schema_version = 1\n[[rules]]\nid = 'protect-one'\neffect = 'write'\ntarget = 'fixture-protected'\nrestriction = 'deny'\n";
    let root = tempfile::tempdir().unwrap();
    let remote = prepare_configured_object_rule_checkout(root.path());
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    let mut bind = binding();
    bind.repository = cockpit_repository::repository_id(root.path());
    let initial =
        ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    let mut host_enrollment = fixture_rule_enrollment(
        &initial,
        &bind.repository,
        rules().authority,
        ObjectRuleEnrollmentState::NeverEnrolled,
    );
    publish_synthetic_policy(root.path(), &remote, ACTIVE);
    host_enrollment.state = ObjectRuleEnrollmentState::Current(Digest::sha256_bytes(ACTIVE));
    initial.refresh().unwrap();
    drop(initial);
    fs::remove_file(root.path().join(".ai/governance/rules.toml")).unwrap();
    configured_checkout::git_in_bound_receiver(root.path(), &remote, &["read-tree", "HEAD"]);
    configured_checkout::git_in_bound_receiver(
        root.path(),
        &remote,
        &["rm", "--cached", "--", ".ai/governance/rules.toml"],
    );
    configured_checkout::git_in_bound_receiver(
        root.path(),
        &remote,
        &["commit", "-qm", "synthetic unapproved removal"],
    );
    host_enrollment.state = ObjectRuleEnrollmentState::PreviouslyEnrolledMissing;
    let restarted =
        ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();

    let path = root.path().join("receiver-after-restart");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: rules(),
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    let mut wrong_repository = host_enrollment.clone();
    wrong_repository.repository = digest("foreign repository");
    wrong_repository.state = ObjectRuleEnrollmentState::NeverEnrolled;
    let mut wrong_endpoint = host_enrollment.clone();
    wrong_endpoint.endpoint = digest("foreign endpoint");
    wrong_endpoint.state = ObjectRuleEnrollmentState::NeverEnrolled;
    let mut wrong_reference = host_enrollment.clone();
    wrong_reference.reference = "refs/heads/foreign".into();
    wrong_reference.state = ObjectRuleEnrollmentState::NeverEnrolled;
    let mut wrong_authority = host_enrollment.clone();
    wrong_authority.authority.epoch += 1;
    wrong_authority.state = ObjectRuleEnrollmentState::NeverEnrolled;
    let mut unknown = host_enrollment.clone();
    unknown.state = ObjectRuleEnrollmentState::Unknown;
    let mut inconsistent_current = host_enrollment.clone();
    inconsistent_current.state = ObjectRuleEnrollmentState::Current(Digest::sha256_bytes(ACTIVE));
    for enrollment in [
        Some(host_enrollment.clone()),
        None,
        Some(unknown),
        Some(inconsistent_current),
        Some(wrong_repository),
        Some(wrong_endpoint),
        Some(wrong_reference),
        Some(wrong_authority),
    ] {
        let mut current = authority(bind.clone(), &restarted);
        current.enrollment = enrollment;
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &current,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&restarted);
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::Blocked(Refusal::PolicyUnverified),
        );
        let independent = ObjectExecutionBinding {
            work_item: digest("unrelated WI"),
            effect: Effect::Independent,
            ..bind.clone()
        };
        assert_eq!(
            engine.execute(
                root.path(),
                ObjectExecutionOrigin::AuthenticatedTask,
                &independent
            ),
            ManagedObjectEffectResult::ContinueIndependent,
        );
    }
    assert!(!root.path().join("managed-git-effect-attempts").exists());
    assert!(!path.exists());
    assert_eq!(sink.invocations, 0);

    publish_synthetic_policy(root.path(), &remote, ACTIVE);
    host_enrollment.state = ObjectRuleEnrollmentState::Current(Digest::sha256_bytes(ACTIVE));
    let restored =
        ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    let mut expected = rules();
    expected.effective_project_rule = Some(Digest::sha256_bytes(ACTIVE));
    sink.rules_at_commit = expected.clone();
    let selector = ProjectRuleSelector::new(
        ProjectRuleEffect::Write,
        "fixture-ordinary".parse().unwrap(),
        None,
    )
    .unwrap();
    let mut current = authority(bind.clone(), &restored);
    if let ObjectEffectAuthorization::Current {
        reviewed_rules,
        live_rules,
        host,
        ..
    } = &mut current.facts
    {
        *reviewed_rules = expected.clone();
        *live_rules = expected.clone();
        *host = HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Enforced,
        };
    }
    let mut zero = authority(bind.clone(), &restored);
    zero.facts = current.facts.clone();
    zero.enrollment = Some(host_enrollment.clone());
    zero.enrollment.as_mut().unwrap().authority.epoch = 0;
    if let ObjectEffectAuthorization::Current {
        reviewed_rules,
        live_rules,
        ..
    } = &mut zero.facts
    {
        reviewed_rules.authority.epoch = 0;
        live_rules.authority.epoch = 0;
    }
    {
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &zero,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&restored)
        .with_policy_selector(bind.clone(), selector.clone())
        .unwrap();
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::Blocked(Refusal::RuleVersionChanged),
        );
    }
    assert_eq!(sink.invocations, 0);
    let mut wrong_digest = host_enrollment.clone();
    wrong_digest.state = ObjectRuleEnrollmentState::Current(digest("foreign rule bytes"));
    current.enrollment = Some(wrong_digest);
    {
        let mut engine = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &current,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&restored)
        .with_policy_selector(bind.clone(), selector.clone())
        .unwrap();
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::Blocked(Refusal::PolicyUnverified),
        );
    }
    assert_eq!(sink.invocations, 0);
    current.enrollment = Some(host_enrollment);
    let mut engine = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &current,
        &mut sink,
        &journal,
    )
    .with_synced_policy(&restored)
    .with_policy_selector(bind.clone(), selector)
    .unwrap();
    assert!(matches!(
        engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::Recorded { .. },
    ));
    assert_eq!(fs::read(&path).unwrap(), b"inert\n");
    assert_eq!(sink.invocations, 1);
}
