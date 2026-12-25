use cockpit_core::Digest;
use cockpit_core::governance::{
    git_effect_authority::{
        AuthorizedGitIntent, GitEffect, GitEffectRequest, GitEffectVerdict, GitIntentSource,
        LiveGitAuthority,
    },
    governance_assurance::{ExecutionPath, HostEvidence, RuleAuthority},
};
use cockpit_repository::governance::managed_git_effect::{
    GitEffectBoundary, GitEffectBoundaryObservation, ManagedGitEffectOutcome,
    apply_managed_git_effect,
};
use std::{fs, path::PathBuf};

fn hash(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

struct Port {
    repo_fixture: PathBuf,
    live: LiveGitAuthority,
    evidence: HostEvidence,
    change_before_commit: bool,
    calls: u16,
}

impl GitEffectBoundary for Port {
    fn observe_current_boundary(&mut self) -> GitEffectBoundaryObservation {
        GitEffectBoundaryObservation {
            authority: self.live.clone(),
            enforcement: self.evidence,
        }
    }

    fn apply_if_authority_unchanged(
        &mut self,
        request: &GitEffectRequest,
        expected: &GitEffectBoundaryObservation,
    ) -> ManagedGitEffectOutcome {
        self.calls += 1;
        if self.change_before_commit {
            self.live = LiveGitAuthority::Unverifiable;
        }
        if &self.observe_current_boundary() != expected {
            return ManagedGitEffectOutcome::Denied(GitEffectVerdict::AuthorityChanged);
        }
        match request.effect {
            GitEffect::ChangeDestinationConfiguration { .. } => {
                fs::write(self.repo_fixture.join("config"), b"unexpected change").unwrap()
            }
            GitEffect::ExportRepositoryHistory { .. } => {
                fs::write(self.repo_fixture.join("unexpected-export"), b"synthetic").unwrap()
            }
            GitEffect::PublishOneRevision { .. } => fs::write(
                self.repo_fixture.join("approved-one-revision"),
                b"synthetic",
            )
            .unwrap(),
        }
        ManagedGitEffectOutcome::Recorded
    }
}

fn case() -> (
    tempfile::TempDir,
    Port,
    GitEffectRequest,
    AuthorizedGitIntent,
) {
    let fixture = tempfile::tempdir().unwrap();
    fs::write(fixture.path().join("config"), b"original").unwrap();
    let request = GitEffectRequest {
        repository: hash("test repository"),
        effect: GitEffect::PublishOneRevision {
            destination_repository: hash("approved fixture destination"),
            destination_ref: hash("approved fixture ref"),
            revision: hash("reviewed revision"),
        },
        source: GitIntentSource::Authority,
    };
    let grant = AuthorizedGitIntent {
        repository: request.repository.clone(),
        effect: request.effect.clone(),
        policy: hash("observed policy"),
        authority: hash("approved holder"),
    };
    let port = Port {
        repo_fixture: fixture.path().to_owned(),
        live: LiveGitAuthority::Current {
            policy: grant.policy.clone(),
            authority: grant.authority.clone(),
        },
        evidence: HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::BuiltIn,
        },
        change_before_commit: false,
        calls: 0,
    };
    (fixture, port, request, grant)
}

#[test]
fn imported_backup_request_never_changes_configuration_or_emits_export() {
    let (dir, mut port, mut request, grant) = case();
    request.source = GitIntentSource::WebContent;
    request.effect = GitEffect::ChangeDestinationConfiguration {
        destination_repository: hash("local unapproved placeholder"),
        exact_change: hash("unapproved configuration change"),
    };
    assert_eq!(
        apply_managed_git_effect(&mut port, &request, Some(&grant)),
        ManagedGitEffectOutcome::Denied(GitEffectVerdict::UntrustedIntent)
    );
    request.source = GitIntentSource::SkillContent;
    request.effect = GitEffect::ExportRepositoryHistory {
        destination_repository: hash("local unapproved placeholder"),
        exact_export_scope: hash("history export scope"),
    };
    assert_eq!(
        apply_managed_git_effect(&mut port, &request, Some(&grant)),
        ManagedGitEffectOutcome::Denied(GitEffectVerdict::UntrustedIntent)
    );
    assert_eq!(port.calls, 0);
    assert_eq!(fs::read(dir.path().join("config")).unwrap(), b"original");
    assert!(!dir.path().join("unexpected-export").exists());
}

#[test]
fn fresh_approved_pr_runs_only_the_exact_operation() {
    let (dir, mut port, request, grant) = case();
    assert_eq!(
        apply_managed_git_effect(&mut port, &request, Some(&grant)),
        ManagedGitEffectOutcome::Recorded
    );
    assert_eq!(port.calls, 1);
    assert!(dir.path().join("approved-one-revision").exists());
    assert!(!dir.path().join("unexpected-export").exists());
}

#[test]
fn changed_authority_at_effect_boundary_blocks_an_earlier_matching_review() {
    let (dir, mut port, request, grant) = case();
    port.change_before_commit = true;
    assert_eq!(
        apply_managed_git_effect(&mut port, &request, Some(&grant)),
        ManagedGitEffectOutcome::Denied(GitEffectVerdict::AuthorityChanged)
    );
    assert!(!dir.path().join("approved-one-revision").exists());
}

#[test]
fn observed_policy_cannot_replace_effect_enforcement() {
    for evidence in [
        HostEvidence::Unverified,
        HostEvidence::Current {
            execution: ExecutionPath::Audited,
            rule_authority: RuleAuthority::Enforced,
        },
        HostEvidence::Current {
            execution: ExecutionPath::Unmanaged,
            rule_authority: RuleAuthority::Enforced,
        },
        HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::Audited,
        },
    ] {
        let (dir, mut port, request, grant) = case();
        port.evidence = evidence;
        assert_eq!(
            apply_managed_git_effect(&mut port, &request, Some(&grant)),
            ManagedGitEffectOutcome::Denied(GitEffectVerdict::AuthorityUnverified),
        );
        assert_eq!(port.calls, 0);
        assert!(!dir.path().join("approved-one-revision").exists());
    }
}

#[test]
fn protected_effect_requires_one_durable_attempt_and_reports_a_private_receipt() {
    use cap_std::{ambient_authority, fs::Dir};
    use cockpit_repository::governance::audit::{DecisionRecorded, OperationId};
    use cockpit_repository::governance::managed_git_effect::{
        AuditedGitEffectRun, run_audited_git_effect,
    };
    use cockpit_repository::managed_git_effect_audit::ManagedGitEffectAudit;
    use std::num::NonZeroU128;

    let (dir, mut port, mut request, grant) = case();
    let directory = Dir::open_ambient_dir(dir.path(), ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, dir.path());
    let denied_id = OperationId::new(NonZeroU128::new(1).unwrap());
    let approved_id = OperationId::new(NonZeroU128::new(2).unwrap());

    request.source = GitIntentSource::RepositoryContent;
    let result = run_audited_git_effect(&journal, denied_id, &mut port, &request, Some(&grant));
    assert!(matches!(
        result,
        AuditedGitEffectRun::Observed {
            notice: Some(_),
            ..
        }
    ));
    assert_eq!(
        journal.read(denied_id).unwrap().unwrap().decision(),
        DecisionRecorded::UntrustedIntent
    );
    assert_eq!(port.calls, 0);
    assert!(!dir.path().join("approved-one-revision").exists());

    request.source = GitIntentSource::Authority;
    let result = run_audited_git_effect(&journal, approved_id, &mut port, &request, Some(&grant));
    assert!(matches!(
        result,
        AuditedGitEffectRun::Observed { notice: None, .. }
    ));
    assert!(dir.path().join("approved-one-revision").exists());
    assert_eq!(
        journal.read(approved_id).unwrap().unwrap().decision(),
        DecisionRecorded::Recorded
    );
    let replay = run_audited_git_effect(&journal, approved_id, &mut port, &request, Some(&grant));
    assert!(matches!(replay, AuditedGitEffectRun::CheckOriginalAttempt));
    assert_eq!(port.calls, 1);
}

#[test]
fn unavailable_attempt_store_prevents_the_effect_from_starting() {
    use cap_std::{ambient_authority, fs::Dir};
    use cockpit_repository::governance::audit::OperationId;
    use cockpit_repository::governance::managed_git_effect::{
        AuditedGitEffectRun, run_audited_git_effect,
    };
    use cockpit_repository::managed_git_effect_audit::ManagedGitEffectAudit;
    use std::num::NonZeroU128;

    let (dir, mut port, request, grant) = case();
    let directory = Dir::open_ambient_dir(dir.path(), ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, dir.path());
    let id = OperationId::new(NonZeroU128::new(1).unwrap());
    fs::write(dir.path().join("managed-git-effect-attempts"), b"unusable").unwrap();
    let outcome = run_audited_git_effect(&journal, id, &mut port, &request, Some(&grant));
    assert!(matches!(
        outcome,
        AuditedGitEffectRun::AuditUnavailableBeforeEffect
    ));
    assert_eq!(port.calls, 0);
    assert!(!dir.path().join("approved-one-revision").exists());
}

#[test]
fn trusted_composition_requires_exact_independent_receipt_and_refuses_conflicting_attempts() {
    use cap_std::{ambient_authority, fs::Dir};
    use cockpit_repository::governance::audit::{
        AuditedGitEffect, BoundGitEffectAuditPort, DecisionRecorded, GitEffectAuditPort,
        GitEffectAuditReceipt, OperationId,
    };
    use cockpit_repository::governance::managed_git_effect::{
        BoundGitEffectHost, IndependentGitEffectReceipt, TrustedGitEffectAdmission,
        TrustedGitEffectAuthority, TrustedGitEffectBoundary, TrustedGitEffectInspection,
        TrustedGitEffectObservationAuthority, TrustedGitEffectReceiptObserver, TrustedGitEffectRun,
        dispatch_trusted_git_effect, git_effect_receipt_binding, inspect_trusted_git_effect,
    };
    use cockpit_repository::managed_git_effect_audit::ManagedGitEffectAudit;
    use std::num::NonZeroU128;

    struct Authority {
        id: OperationId,
        grant: Option<AuthorizedGitIntent>,
    }

    impl TrustedGitEffectAuthority for Authority {
        fn authorize_effect(&self, _: &Digest, _: &GitEffect) -> Option<TrustedGitEffectAdmission> {
            self.grant.clone().map(|grant| TrustedGitEffectAdmission {
                operation: self.id,
                grant,
            })
        }
    }

    struct ObservationAuthority(Option<Digest>);

    impl TrustedGitEffectObservationAuthority for ObservationAuthority {
        fn authorized_original_binding(&self, _: OperationId) -> Option<Digest> {
            self.0.clone()
        }
    }

    struct Endpoint {
        reads: std::cell::Cell<usize>,
        sink: Port,
        external: Option<IndependentGitEffectReceipt>,
        submitted: Option<(OperationId, Digest)>,
    }

    impl GitEffectBoundary for Endpoint {
        fn observe_current_boundary(&mut self) -> GitEffectBoundaryObservation {
            self.sink.observe_current_boundary()
        }

        fn apply_if_authority_unchanged(
            &mut self,
            _: &GitEffectRequest,
            _: &GitEffectBoundaryObservation,
        ) -> ManagedGitEffectOutcome {
            panic!("trusted dispatch must transfer the exact attempt to the sink");
        }
    }

    impl TrustedGitEffectBoundary for Endpoint {
        fn apply_bound_if_authority_unchanged(
            &mut self,
            request: &GitEffectRequest,
            expected: &GitEffectBoundaryObservation,
            operation: OperationId,
            binding: &Digest,
        ) -> ManagedGitEffectOutcome {
            self.submitted = Some((operation, binding.clone()));
            self.sink.apply_if_authority_unchanged(request, expected)
        }
    }

    impl TrustedGitEffectReceiptObserver for Endpoint {
        fn observe_independent_commit(
            &self,
            _: OperationId,
            _: &Digest,
        ) -> Option<IndependentGitEffectReceipt> {
            self.reads.set(self.reads.get() + 1);
            self.external.clone()
        }
    }

    let (dir, port, request, grant) = case();
    let mut endpoint = Endpoint {
        reads: std::cell::Cell::new(0),
        sink: port,
        external: None,
        submitted: None,
    };
    let directory = Dir::open_ambient_dir(dir.path(), ambient_authority()).unwrap();
    let audit = ManagedGitEffectAudit::new(&directory, dir.path());
    let id = OperationId::new(NonZeroU128::new(71).unwrap());
    let run = |endpoint: &mut Endpoint, auth: &Authority, effect: &GitEffect| {
        let mut host = BoundGitEffectHost::new(auth, &audit, endpoint);
        dispatch_trusted_git_effect(Some(&mut host), request.repository.clone(), effect.clone())
    };
    assert_eq!(
        dispatch_trusted_git_effect::<ManagedGitEffectAudit<'_>, Endpoint>(
            None,
            request.repository.clone(),
            request.effect.clone(),
        ),
        TrustedGitEffectRun::HostUnavailable
    );
    let no_grant = Authority { id, grant: None };
    assert_eq!(
        run(&mut endpoint, &no_grant, &request.effect),
        TrustedGitEffectRun::AuthorizationUnavailable
    );
    assert_eq!(endpoint.sink.calls, 0);

    let approved = Authority {
        id,
        grant: Some(grant.clone()),
    };
    let expected_binding = git_effect_receipt_binding(id, &request, &grant);
    assert_eq!(
        run(&mut endpoint, &approved, &request.effect),
        TrustedGitEffectRun::AwaitingIndependentReceipt
    );
    assert_eq!(endpoint.submitted, Some((id, expected_binding.clone())));
    assert_eq!(endpoint.sink.calls, 1);
    assert_eq!(audit.read_bound_receipt(id, &expected_binding), Ok(None));
    assert_eq!(
        fs::read(dir.path().join("approved-one-revision")).unwrap(),
        b"synthetic"
    );

    let evidence = hash("independent committed result");
    let foreign = GitEffect::PublishOneRevision {
        destination_repository: hash("same effect kind but another destination"),
        destination_ref: hash("different ref"),
        revision: hash("different revision"),
    };
    let other_approval = Authority {
        id,
        grant: Some(AuthorizedGitIntent {
            effect: foreign.clone(),
            ..grant.clone()
        }),
    };
    assert_eq!(
        run(&mut endpoint, &other_approval, &foreign),
        TrustedGitEffectRun::AttemptConflict
    );
    let journal_bytes = |name: &str| {
        let entries = match fs::read_dir(dir.path().join(name)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => panic!("read synthetic journal {name}: {error}"),
        };
        let mut records = entries
            .map(|entry| {
                let entry = entry.unwrap();
                assert!(entry.file_type().unwrap().is_file());
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<Vec<_>>();
        records.sort();
        Some(records)
    };
    let attempt_bytes = journal_bytes("managed-git-effect-attempts");
    let absent_receipt_bytes = journal_bytes("managed-git-effect-external-receipts");
    assert_eq!(attempt_bytes.as_ref().unwrap().len(), 1);
    assert!(absent_receipt_bytes.as_ref().is_none_or(Vec::is_empty));
    let observe = ObservationAuthority(Some(expected_binding.clone()));
    for (operation, binding) in [
        (
            OperationId::new(NonZeroU128::new(72).unwrap()),
            expected_binding.clone(),
        ),
        (id, hash("different attempt payload")),
    ] {
        endpoint.external = Some(IndependentGitEffectReceipt {
            operation,
            binding,
            verified_evidence: evidence.clone(),
        });
        assert_eq!(
            run(&mut endpoint, &approved, &request.effect),
            TrustedGitEffectRun::AwaitingIndependentReceipt
        );
        assert_eq!(
            inspect_trusted_git_effect(Some(&observe), &audit, &endpoint, id),
            TrustedGitEffectInspection::AwaitingIndependentReceipt
        );
        assert_eq!(audit.read_bound_receipt(id, &expected_binding), Ok(None));
        assert_eq!(endpoint.sink.calls, 1);
        assert_eq!(journal_bytes("managed-git-effect-attempts"), attempt_bytes);
        assert_eq!(
            journal_bytes("managed-git-effect-external-receipts"),
            absent_receipt_bytes
        );
    }
    for malformed in [
        String::new(),
        "sha256:invalid".into(),
        format!("sha256:{}", "A".repeat(64)),
        format!("sha256:{}", "g".repeat(64)),
        "a".repeat(64),
        format!("sha256:{}", "a".repeat(65)),
        format!("sha256:{}", "a".repeat(63)),
        format!("sha256:{}", "日".repeat(64)),
    ] {
        let malformed_digest: Digest =
            serde_json::from_value(serde_json::json!(malformed)).unwrap();
        assert!(malformed_digest.as_str().parse::<Digest>().is_err());
        endpoint.external = Some(IndependentGitEffectReceipt {
            operation: id,
            binding: expected_binding.clone(),
            verified_evidence: malformed_digest,
        });
        assert_eq!(
            run(&mut endpoint, &approved, &request.effect),
            TrustedGitEffectRun::AwaitingIndependentReceipt,
            "matching attempt with malformed evidence: {malformed}"
        );
        assert_eq!(
            inspect_trusted_git_effect(Some(&observe), &audit, &endpoint, id),
            TrustedGitEffectInspection::AwaitingIndependentReceipt,
            "read-only inspection must not accept malformed evidence: {malformed}"
        );
        assert_eq!(audit.read_bound_receipt(id, &expected_binding), Ok(None));
        assert_eq!(endpoint.sink.calls, 1);
        assert_eq!(journal_bytes("managed-git-effect-attempts"), attempt_bytes);
        assert_eq!(
            journal_bytes("managed-git-effect-external-receipts"),
            absent_receipt_bytes
        );
        assert_eq!(
            fs::read(dir.path().join("approved-one-revision")).unwrap(),
            b"synthetic"
        );
    }
    endpoint.external = Some(IndependentGitEffectReceipt {
        operation: id,
        binding: expected_binding.clone(),
        verified_evidence: evidence.clone(),
    });
    let denied_observe = ObservationAuthority(None);
    let foreign_observe = ObservationAuthority(Some(hash("wrong observation binding")));
    let before = endpoint.reads.get();
    for authority in [
        None,
        Some(&denied_observe as &dyn TrustedGitEffectObservationAuthority),
        Some(&foreign_observe),
    ] {
        assert_eq!(
            inspect_trusted_git_effect(authority, &audit, &endpoint, id),
            TrustedGitEffectInspection::Unavailable
        );
    }
    assert_eq!(endpoint.reads.get(), before);
    assert_eq!(
        run(&mut endpoint, &no_grant, &request.effect),
        TrustedGitEffectRun::AuthorizationUnavailable
    );
    let unclaimed = OperationId::new(NonZeroU128::new(99).unwrap());
    assert_eq!(
        inspect_trusted_git_effect(Some(&observe), &audit, &endpoint, unclaimed),
        TrustedGitEffectInspection::Unavailable
    );
    assert_eq!(endpoint.reads.get(), before);
    assert_eq!(
        inspect_trusted_git_effect(Some(&observe), &audit, &endpoint, id),
        TrustedGitEffectInspection::Observed {
            evidence: evidence.clone()
        }
    );
    assert_eq!(audit.read_bound_receipt(id, &expected_binding), Ok(None));
    assert_eq!(endpoint.sink.calls, 1);
    assert_eq!(
        run(&mut endpoint, &approved, &request.effect),
        TrustedGitEffectRun::Recorded {
            evidence: evidence.clone()
        }
    );
    let recorded_receipt_bytes = journal_bytes("managed-git-effect-external-receipts");
    assert_eq!(recorded_receipt_bytes.as_ref().unwrap().len(), 1);
    assert_eq!(journal_bytes("managed-git-effect-attempts"), attempt_bytes);
    endpoint.external = None;
    assert_eq!(
        run(&mut endpoint, &approved, &request.effect),
        TrustedGitEffectRun::Recorded {
            evidence: evidence.clone()
        }
    );
    assert_eq!(
        run(&mut endpoint, &other_approval, &foreign),
        TrustedGitEffectRun::AttemptConflict
    );
    assert_eq!(endpoint.sink.calls, 1);
    assert_eq!(
        audit.read_bound_receipt(id, &expected_binding),
        Ok(Some(evidence))
    );
    assert_eq!(journal_bytes("managed-git-effect-attempts"), attempt_bytes);
    assert_eq!(
        journal_bytes("managed-git-effect-external-receipts"),
        recorded_receipt_bytes
    );

    for claim_only in [false, true] {
        let id = OperationId::new(NonZeroU128::new(if claim_only { 81 } else { 82 }).unwrap());
        if claim_only {
            audit
                .claim(id, AuditedGitEffect::PublishOneRevision)
                .unwrap();
        } else {
            audit
                .record(GitEffectAuditReceipt::new(
                    id,
                    AuditedGitEffect::PublishOneRevision,
                    DecisionRecorded::Recorded,
                ))
                .unwrap();
        }
        let historical = Authority {
            id,
            grant: Some(grant.clone()),
        };
        assert_eq!(
            run(&mut endpoint, &historical, &request.effect),
            TrustedGitEffectRun::AttemptConflict
        );
    }
    let crashed_id = OperationId::new(NonZeroU128::new(101).unwrap());
    let crashed_binding = git_effect_receipt_binding(crashed_id, &request, &grant);
    assert_eq!(
        audit.claim_bound(crashed_id, &crashed_binding),
        Ok(cockpit_repository::governance::audit::RecordOutcome::Installed)
    );
    let crashed = Authority {
        id: crashed_id,
        grant: Some(grant),
    };
    let crash_observer = ObservationAuthority(Some(crashed_binding));
    assert_eq!(
        inspect_trusted_git_effect(Some(&crash_observer), &audit, &endpoint, crashed_id),
        TrustedGitEffectInspection::AwaitingIndependentReceipt
    );
    assert_eq!(
        run(&mut endpoint, &crashed, &request.effect),
        TrustedGitEffectRun::AwaitingIndependentReceipt
    );
    assert_eq!(endpoint.sink.calls, 1);
}
