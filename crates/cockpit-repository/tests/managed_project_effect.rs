use cockpit_core::Digest;
use cockpit_core::governance::{
    governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
    governance_rule_change::RuleAuthorityVersion,
    object_execution::{
        ObjectExecutionBinding, ObjectExecutionOrigin, ObjectExecutionRuleBinding,
        ObjectRuleDecision,
    },
};
use cockpit_repository::{
    governance::{
        audit::OperationId,
        managed_project_effect::{
            BoundObjectEffect, ManagedObjectEffectResult, ObjectEffectAuthority,
            ObjectEffectAuthorization, ObjectEffectCommit, ObjectEffectReceipt, ObjectEffectSink,
            RegisteredObjectEffect,
        },
    },
    managed_git_effect_audit::ManagedGitEffectAudit,
};
use std::{cell::Cell, fs, path::PathBuf};

fn digest(text: &str) -> Digest {
    Digest::sha256_bytes(text.as_bytes())
}

struct Authority {
    reads: Cell<usize>,
    facts: ObjectEffectAuthorization,
}

impl ObjectEffectAuthority for Authority {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        self.reads.set(self.reads.get() + 1);
        self.facts.clone()
    }
}

struct Sink {
    path: PathBuf,
    rules_at_commit: ObjectExecutionRuleBinding,
    receipt: Option<ObjectEffectReceipt>,
    acknowledge: bool,
    invocations: usize,
}

impl ObjectEffectSink for Sink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect) -> ObjectEffectCommit {
        self.invocations += 1;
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

fn authority(admitted: ObjectExecutionBinding) -> Authority {
    Authority {
        reads: Cell::new(0),
        facts: ObjectEffectAuthorization::Current {
            attempt: OperationId::new(123u128.try_into().unwrap()),
            admitted: Box::new(admitted),
            reviewed_rules: rules(),
            live_rules: rules(),
            effect: ObjectRuleDecision::Permit,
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
    let bind = binding();
    let authority = authority(bind.clone());
    let path = root.path().join("receiver-only");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: rules(),
        receipt: None,
        acknowledge: true,
        invocations: 0,
    };
    let mut registered = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut sink,
        &journal,
    );
    let mut other = bind.clone();
    other.object = digest("fixture inbox B");
    assert!(matches!(
        registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &other),
        ManagedObjectEffectResult::Blocked(_),
    ));
    assert!(!path.exists());
    let result = registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind);
    assert!(matches!(result, ManagedObjectEffectResult::Recorded { .. }));
    assert_eq!(
        registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind),
        result
    );
    assert_eq!(fs::read(path).unwrap(), b"inert\n");
    assert_eq!(sink.invocations, 1);
}

#[test]
fn a_lost_reply_keeps_the_exact_claim_without_restarting_the_receiver() {
    let root = tempfile::tempdir().unwrap();
    let directory =
        cap_std::fs::Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, root.path());
    let bind = binding();
    let authority = authority(bind.clone());
    let path = root.path().join("receiver-only");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: rules(),
        receipt: None,
        acknowledge: false,
        invocations: 0,
    };
    {
        let mut registered = RegisteredObjectEffect::new(
            bind.operation.clone(),
            bind.effect,
            &authority,
            &mut sink,
            &journal,
        );
        assert_eq!(
            registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind),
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
    );
    assert_eq!(
        restarted.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind),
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
    let bind = binding();
    let authority = authority(bind.clone());
    let path = root.path().join("receiver-only");
    let mut changed = rules();
    changed.authority.snapshot = digest("different lineage, same epoch");
    let mut sink = Sink {
        path: path.clone(),
        rules_at_commit: changed,
        receipt: None,
        acknowledge: true,
        invocations: 0,
    };
    let mut registered = RegisteredObjectEffect::new(
        bind.operation.clone(),
        bind.effect,
        &authority,
        &mut sink,
        &journal,
    );
    assert_eq!(
        registered.execute(ObjectExecutionOrigin::UntrustedReference, &bind),
        ManagedObjectEffectResult::Blocked(Refusal::ReferenceDoesNotAuthorize),
    );
    let mut unsupported = bind.clone();
    unsupported.operation = digest("another operation not mapped on this adapter");
    assert_eq!(
        registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &unsupported),
        ManagedObjectEffectResult::EnforcementUnavailable,
    );
    let mut unknown = bind.clone();
    unknown.effect = Effect::Unknown;
    assert_eq!(
        registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &unknown),
        ManagedObjectEffectResult::Blocked(Refusal::UnknownEffect),
    );
    assert_eq!(authority.reads.get(), 0);
    assert!(!path.exists());
    assert_eq!(
        registered.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind),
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
    );
    assert_eq!(
        restarted.execute(ObjectExecutionOrigin::AuthenticatedTask, &bind),
        ManagedObjectEffectResult::RejectedAtCommit,
    );
    assert_eq!(fresh_sink.invocations, 0);
    assert!(!path.exists());
}
