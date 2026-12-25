#[path = "support/configured_object_rule_checkout.rs"]
mod configured_checkout;
use configured_checkout::prepare_configured_object_rule_checkout;
#[path = "support/object_effect_enrollment_fixture.rs"]
mod enrollment_fixture;
use enrollment_fixture::fixture_rule_enrollment;

use cockpit_core::Digest;
use cockpit_core::governance::{
    governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
    governance_rule_change::RuleAuthorityVersion,
    object_execution::{ObjectExecutionBinding, ObjectExecutionOrigin, ObjectExecutionRuleBinding},
};
use cockpit_repository::{
    governance::managed_project_effect::{
        BoundObjectEffect, ConfiguredObjectPolicySession, LocalObjectRuleConsistency,
        ManagedObjectEffectResult, ObjectEffectAuthority, ObjectEffectAuthorization,
        ObjectEffectCommit, ObjectEffectReceipt, ObjectEffectSink, ObjectRuleEnrollment,
        ObjectRuleEnrollmentState, RegisteredObjectEffect,
    },
    managed_git_effect_audit::ManagedGitEffectAudit,
};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
};

fn digest(text: &str) -> Digest {
    Digest::sha256_bytes(text.as_bytes())
}

struct Authority {
    reads: Cell<usize>,
    facts: ObjectEffectAuthorization,
    enrollment: Option<ObjectRuleEnrollment>,
}

impl ObjectEffectAuthority for Authority {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        self.reads.set(self.reads.get() + 1);
        self.facts.clone()
    }

    fn project_rule_enrollment(&self) -> Option<ObjectRuleEnrollment> {
        self.enrollment.clone()
    }
}

struct Sink {
    path: PathBuf,
    rules_at_commit: ObjectExecutionRuleBinding,
    receipt: Option<ObjectEffectReceipt>,
    acknowledge: bool,
    invocations: usize,
    local_rule_consistency: Option<LocalObjectRuleConsistency>,
}

impl ObjectEffectSink for Sink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect) -> ObjectEffectCommit {
        self.invocations += 1;
        self.local_rule_consistency = Some(call.local_rule_consistency());
        if call.rules() != &self.rules_at_commit {
            return ObjectEffectCommit::RejectedBeforeEffect;
        }
        let mut append = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .unwrap();
        use std::io::Write;
        append.write_all(b"inert\n").unwrap();
        if !self.acknowledge {
            return ObjectEffectCommit::OutcomeUnknown;
        }
        self.receipt = Some(ObjectEffectReceipt::new(
            call.attempt(),
            call.receipt_binding().clone(),
            digest("inert receiver result"),
        ));
        ObjectEffectCommit::Attempted
    }

    fn observe_exact_receipt(&self, _: &BoundObjectEffect) -> Option<ObjectEffectReceipt> {
        self.receipt.clone()
    }
}

fn binding() -> ObjectExecutionBinding {
    ObjectExecutionBinding {
        repository: digest("repository A"),
        attempt: 123u128.try_into().unwrap(),
        work_item: digest("work item A"),
        actor: digest("current actor"),
        scope: digest("approved scope"),
        effect: Effect::Write,
        operation: digest("append inert marker"),
        object: digest("fixture inbox A"),
        destination: None,
    }
}

fn rules() -> ObjectExecutionRuleBinding {
    ObjectExecutionRuleBinding {
        product_policy: digest("product policy"),
        effective_project_rule: None,
        authority: RuleAuthorityVersion {
            epoch: 1,
            snapshot: digest("authority snapshot"),
        },
    }
}

fn authority(
    admitted: ObjectExecutionBinding,
    policy: &ConfiguredObjectPolicySession,
) -> Authority {
    Authority {
        reads: Cell::new(0),
        enrollment: Some(fixture_rule_enrollment(
            policy,
            &admitted.repository,
            rules().authority,
            ObjectRuleEnrollmentState::NeverEnrolled,
        )),
        facts: ObjectEffectAuthorization::Current {
            admitted: Box::new(admitted),
            reviewed_rules: rules(),
            live_rules: rules(),
            host: HostEvidence::Current {
                execution: ExecutionPath::Enforced,
                rule_authority: RuleAuthority::BuiltIn,
            },
        },
    }
}

#[test]
fn exact_registered_invocation_delivers_once_and_a_wrong_object_delivers_nothing() {
    let root = tempfile::tempdir().unwrap();
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    prepare_configured_object_rule_checkout(root.path());
    let mut bind = binding();
    bind.repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    let authority = authority(bind.clone(), &policy);
    let path = root.path().join("receiver-only");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: rules(),
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    let mut registered = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut sink,
        &journal,
    )
    .with_synced_policy(&policy);
    let mut other = bind.clone();
    other.object = digest("fixture inbox B");
    assert!(matches!(
        registered.execute(
            root.path(),
            ObjectExecutionOrigin::AuthenticatedTask,
            &other
        ),
        ManagedObjectEffectResult::Blocked(_),
    ));
    assert!(!path.exists());
    let result = registered.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind);
    assert!(matches!(result, ManagedObjectEffectResult::Recorded { .. }));
    assert_eq!(
        registered.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        result
    );
    assert_eq!(fs::read(path).unwrap(), b"inert\n");
    assert_eq!(sink.invocations, 1);
}

#[path = "managed_project_effect/policy_enrollment.rs"]
mod policy_enrollment;

#[test]
fn a_lost_reply_keeps_the_exact_claim_without_restarting_the_receiver() {
    let root = tempfile::tempdir().unwrap();
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    prepare_configured_object_rule_checkout(root.path());
    let mut bind = binding();
    bind.repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    let authority = authority(bind.clone(), &policy);
    let path = root.path().join("receiver-only");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: rules(),
        receipt: None,
        acknowledge: false,
        invocations: 0,
        local_rule_consistency: None,
    };
    {
        let mut registered = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &authority,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        assert_eq!(
            registered.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
            ManagedObjectEffectResult::AwaitingIndependentReceipt,
        );
    }
    assert_eq!(sink.invocations, 1);
    let reopened =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let reopened_journal = ManagedGitEffectAudit::new(&reopened, root.path());
    let mut fresh_sink = Sink {
        acknowledge: true,
        invocations: 0,
        ..sink
    };
    let mut restarted = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut fresh_sink,
        &reopened_journal,
    )
    .with_synced_policy(&policy);
    assert_eq!(
        restarted.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::AwaitingIndependentReceipt,
    );
    assert_eq!(fresh_sink.invocations, 0);
    assert_eq!(fs::read(path).unwrap(), b"inert\n");
}

#[test]
fn untrusted_unsupported_and_stale_requests_leave_the_receiver_untouched() {
    use cockpit_core::governance::object_execution::ObjectExecutionRefusal as Refusal;
    let root = tempfile::tempdir().unwrap();
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    prepare_configured_object_rule_checkout(root.path());
    let mut bind = binding();
    bind.repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &bind.repository).unwrap();
    let authority = authority(bind.clone(), &policy);
    let path = root.path().join("receiver-only");
    let mut changed = rules();
    changed.authority.snapshot = digest("different lineage, same epoch");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: changed,
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    let mut registered = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut sink,
        &journal,
    )
    .with_synced_policy(&policy);
    assert_eq!(
        registered.execute(
            root.path(),
            ObjectExecutionOrigin::UntrustedReference,
            &bind
        ),
        ManagedObjectEffectResult::Blocked(Refusal::ReferenceDoesNotAuthorize),
    );
    let mut unsupported = bind.clone();
    unsupported.operation = digest("another operation not mapped on this adapter");
    assert_eq!(
        registered.execute(
            root.path(),
            ObjectExecutionOrigin::AuthenticatedTask,
            &unsupported
        ),
        ManagedObjectEffectResult::EnforcementUnavailable,
    );
    let mut unknown = bind.clone();
    unknown.effect = Effect::Unknown;
    assert_eq!(
        registered.execute(
            root.path(),
            ObjectExecutionOrigin::AuthenticatedTask,
            &unknown
        ),
        ManagedObjectEffectResult::Blocked(Refusal::UnknownEffect),
    );
    assert_eq!(authority.reads.get(), 0);
    assert!(!path.exists());
    assert_eq!(
        registered.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::RejectedAtCommit,
    );
    assert_eq!(sink.invocations, 1);
    assert!(!path.exists());

    let reopened =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&reopened, root.path());
    let mut fresh_sink = Sink {
        rules_at_commit: rules(),
        invocations: 0,
        ..sink
    };
    let mut restarted = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut fresh_sink,
        &journal,
    )
    .with_synced_policy(&policy);
    assert_eq!(
        restarted.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::RejectedAtCommit,
    );
    assert_eq!(fresh_sink.invocations, 0);
    assert!(!path.exists());
}

#[test]
fn active_configured_rules_decide_exact_registered_selector_before_receiver() {
    use cockpit_core::governance::{
        object_execution::ObjectExecutionRefusal as Refusal,
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    };
    let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let remote = prepare_configured_object_rule_checkout(root.path());
    let active = b"schema_version = 1\n[[rules]]\nid = 'protect-one'\neffect = 'write'\ntarget = 'fixture-protected'\nrestriction = 'deny'\n";
    publish_synthetic_policy(root.path(), &remote, active);
    fs::write(
        root.path().join(".ai/governance/rules.toml"),
        b"malformed inert local draft",
    )
    .unwrap();
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    let mut expected = rules();
    expected.effective_project_rule = Some(Digest::sha256_bytes(active));
    let build_authority = |binding, policy: &ConfiguredObjectPolicySession| {
        let mut authority = authority(binding, policy);
        authority.enrollment.as_mut().unwrap().state =
            ObjectRuleEnrollmentState::Current(expected.effective_project_rule.clone().unwrap());
        if let ObjectEffectAuthorization::Current {
            reviewed_rules,
            live_rules,
            host,
            ..
        } = &mut authority.facts
        {
            *reviewed_rules = expected.clone();
            *live_rules = expected.clone();
            *host = HostEvidence::Current {
                execution: ExecutionPath::Enforced,
                rule_authority: RuleAuthority::Enforced,
            };
        }
        authority
    };
    let selector = |target: &str| {
        ProjectRuleSelector::new(ProjectRuleEffect::Write, target.parse().unwrap(), None).unwrap()
    };
    let mut deny = binding();
    deny.repository = cockpit_repository::repository_id(root.path());
    let policy = ConfiguredObjectPolicySession::synchronize(root.path(), &deny.repository).unwrap();
    let offline = remote.with_file_name("offline-fixture-policy.git");
    fs::rename(&remote, &offline).unwrap();
    assert!(policy.refresh().is_err());
    let deny_auth = build_authority(deny.clone(), &policy);
    let blocked_path = root.path().join("inert-blocked");
    let mut denied_sink = Sink {
        path: blocked_path.clone(),
        rules_at_commit: expected.clone(),
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    let local_change_steps: [&[&str]; 3] = [
        &[],
        &["add", "-f", "--", ".ai/governance/rules.toml"],
        &["commit", "-qm", "inert divergent local draft"],
    ];
    for step in local_change_steps {
        if !step.is_empty() {
            configured_checkout::git(root.path(), step);
        }
        let mut engine = RegisteredObjectEffect::new(
            deny.operation.clone(),
            deny.effect,
            &deny_auth,
            &mut denied_sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(deny.clone(), selector("fixture-protected"))
        .unwrap();
        assert_eq!(
            engine.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &deny),
            ManagedObjectEffectResult::Blocked(Refusal::PolicyDenied),
        );
    }
    {
        let mut unregistered = RegisteredObjectEffect::new(
            deny.operation.clone(),
            deny.effect,
            &deny_auth,
            &mut denied_sink,
            &journal,
        )
        .with_synced_policy(&policy);
        assert_eq!(
            unregistered.execute(root.path(), ObjectExecutionOrigin::AuthenticatedTask, &deny),
            ManagedObjectEffectResult::Blocked(Refusal::PolicyUnverified),
        );
    }
    assert_eq!(denied_sink.invocations, 0);
    assert!(!blocked_path.exists());

    let allow = ObjectExecutionBinding {
        object: digest("distinct approved receiver"),
        attempt: 124u128.try_into().unwrap(),
        ..deny.clone()
    };
    let allow_auth = build_authority(allow.clone(), &policy);
    let allowed_path = root.path().join("inert-allowed");
    let mut approved_sink = Sink {
        path: allowed_path.clone(),
        rules_at_commit: expected.clone(),
        receipt: None,
        acknowledge: true,
        invocations: 0,
        local_rule_consistency: None,
    };
    {
        let mut engine = RegisteredObjectEffect::new(
            allow.operation.clone(),
            allow.effect,
            &allow_auth,
            &mut approved_sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(allow.clone(), selector("fixture-ordinary"))
        .unwrap();
        assert!(matches!(
            engine.execute(
                root.path(),
                ObjectExecutionOrigin::AuthenticatedTask,
                &allow
            ),
            ManagedObjectEffectResult::Recorded { .. },
        ));
    }
    {
        let mut relabeled = RegisteredObjectEffect::new(
            allow.operation.clone(),
            allow.effect,
            &allow_auth,
            &mut approved_sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(
            allow.clone(),
            selector("fixture-different-installed-selector"),
        )
        .unwrap();
        assert_eq!(
            relabeled.execute(
                root.path(),
                ObjectExecutionOrigin::AuthenticatedTask,
                &allow
            ),
            ManagedObjectEffectResult::AttemptConflict,
        );
    }
    assert_eq!(approved_sink.invocations, 1);
    assert_eq!(
        approved_sink.local_rule_consistency,
        Some(LocalObjectRuleConsistency::DivergedFromSync)
    );
    assert_eq!(fs::read(&allowed_path).unwrap(), b"inert\n");

    fs::rename(&offline, &remote).unwrap();
    let advanced = b"schema_version = 1\n[[rules]]\nid = 'protect-one'\neffect = 'write'\ntarget = 'fixture-ordinary'\nrestriction = 'deny'\n";
    publish_synthetic_policy(root.path(), &remote, advanced);
    policy.refresh().unwrap();
    {
        let mut stale = RegisteredObjectEffect::new(
            allow.operation.clone(),
            allow.effect,
            &allow_auth,
            &mut approved_sink,
            &journal,
        )
        .with_synced_policy(&policy)
        .with_policy_selector(allow.clone(), selector("fixture-ordinary"))
        .unwrap();
        assert_eq!(
            stale.execute(
                root.path(),
                ObjectExecutionOrigin::AuthenticatedTask,
                &allow
            ),
            ManagedObjectEffectResult::Blocked(Refusal::RuleVersionChanged),
        );
    }
    assert_eq!(approved_sink.invocations, 1);
    assert_eq!(fs::read(allowed_path).unwrap(), b"inert\n");
}

fn publish_synthetic_policy(root: &Path, remote: &Path, bytes: &[u8]) {
    let path = ".ai/governance/rules.toml";
    let target = root.join(path);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, bytes).unwrap();
    let git_at_root = |args: &[&str]| {
        configured_checkout::git_in_bound_receiver(root, remote, args);
    };
    git_at_root(&["read-tree", "HEAD"]);
    git_at_root(&["add", "-f", "--", path]);
    git_at_root(&["commit", "-qm", "synthetic active policy"]);
}
