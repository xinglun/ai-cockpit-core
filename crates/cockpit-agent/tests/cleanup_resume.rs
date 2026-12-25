mod model {
    use cockpit_core::cleanup_policy::{CleanupPresence, LocalCleanupStep, next_local_cleanup};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum CleanupKind {
        RemoteBranch,
        LocalBranch,
        Worktree,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct HostedBranch {
        pub remote: String,
        pub full_ref: String,
        pub reviewed_revision: String,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LocalBranch {
        pub full_ref: String,
        pub closed_revision: String,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Worktree {
        pub path: String,
        pub identity: String,
        pub closed_revision: String,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CleanupPlan {
        pub repository_id: String,
        pub work_item_id: String,
        pub review_identity: String,
        pub development_base_ref: String,
        pub remote_branch: HostedBranch,
        pub local_branch: LocalBranch,
        pub worktree: Worktree,
    }

    #[derive(Clone, Copy)]
    pub struct CleanupSubject<'a> {
        plan: &'a CleanupPlan,
        kind: CleanupKind,
    }

    impl<'a> CleanupSubject<'a> {
        pub fn plan(self) -> &'a CleanupPlan {
            self.plan
        }

        pub fn kind(self) -> CleanupKind {
            self.kind
        }

        pub fn expected_revision(self) -> &'a str {
            match self.kind {
                CleanupKind::RemoteBranch => &self.plan.remote_branch.reviewed_revision,
                CleanupKind::LocalBranch => &self.plan.local_branch.closed_revision,
                CleanupKind::Worktree => &self.plan.worktree.closed_revision,
            }
        }
    }

    pub struct CleanupPermit<'a>(CleanupSubject<'a>);

    impl<'a> CleanupPermit<'a> {
        pub fn subject(self) -> CleanupSubject<'a> {
            self.0
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum CleanupObservation {
        Present { revision: String },
        VerifiedAbsent,
        IdentityConflict,
        Offline,
        AccessUnconfirmed,
        Unknown,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CleanupAdmission {
        Apply,
        Retain,
        NotAuthorized,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CleanupClaim {
        Fresh,
        PendingObservation,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CleanupDeferral {
        Offline,
        Inaccessible,
        NoOutcome,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CleanupSettlement {
        Absent,
        Retained,
    }

    pub trait CleanupPort {
        type Error;

        fn observe(
            &mut self,
            subject: CleanupSubject<'_>,
        ) -> Result<CleanupObservation, Self::Error>;
        fn admit(&mut self, subject: CleanupSubject<'_>) -> Result<CleanupAdmission, Self::Error>;
        fn claim(&mut self, subject: CleanupSubject<'_>) -> Result<CleanupClaim, Self::Error>;
        fn dispatch(&mut self, permit: CleanupPermit<'_>);
        fn defer(
            &mut self,
            subject: CleanupSubject<'_>,
            reason: CleanupDeferral,
        ) -> Result<(), Self::Error>;
        fn is_deferred(&mut self, subject: CleanupSubject<'_>) -> Result<bool, Self::Error>;
        fn settle(
            &mut self,
            subject: CleanupSubject<'_>,
            settlement: CleanupSettlement,
        ) -> Result<(), Self::Error>;
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CleanupProgress {
        Removed,
        Retained,
        ObserveAgain,
        OfflineUnconfirmed,
        AccessUnconfirmed,
        NotPending,
        RecordAgain,
        NotAuthorized,
        IdentityConflict,
        WaitingForWorktree,
        WorktreeRetained,
        InvalidBinding,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CleanupResult {
        pub remote_branch: CleanupProgress,
        pub local_branch: CleanupProgress,
        pub worktree: CleanupProgress,
    }

    fn settle<P: CleanupPort>(
        port: &mut P,
        subject: CleanupSubject<'_>,
        settlement: CleanupSettlement,
    ) -> CleanupProgress {
        if port.settle(subject, settlement).is_err() {
            return CleanupProgress::RecordAgain;
        }
        match settlement {
            CleanupSettlement::Absent => CleanupProgress::Removed,
            CleanupSettlement::Retained => CleanupProgress::Retained,
        }
    }

    fn defer<P: CleanupPort>(
        port: &mut P,
        subject: CleanupSubject<'_>,
        reason: CleanupDeferral,
    ) -> CleanupProgress {
        if port.defer(subject, reason).is_err() {
            return CleanupProgress::RecordAgain;
        }
        match reason {
            CleanupDeferral::Offline => CleanupProgress::OfflineUnconfirmed,
            CleanupDeferral::Inaccessible => CleanupProgress::AccessUnconfirmed,
            CleanupDeferral::NoOutcome => CleanupProgress::ObserveAgain,
        }
    }

    fn observe_resource<P: CleanupPort>(
        port: &mut P,
        subject: CleanupSubject<'_>,
    ) -> Result<(), CleanupProgress> {
        match port.observe(subject) {
            Ok(CleanupObservation::Present { revision })
                if revision == subject.expected_revision() =>
            {
                Ok(())
            }
            Ok(CleanupObservation::Present { .. } | CleanupObservation::IdentityConflict) => {
                Err(CleanupProgress::IdentityConflict)
            }
            Ok(CleanupObservation::VerifiedAbsent) => {
                Err(settle(port, subject, CleanupSettlement::Absent))
            }
            Ok(CleanupObservation::Offline) => Err(defer(port, subject, CleanupDeferral::Offline)),
            Ok(CleanupObservation::AccessUnconfirmed) => {
                Err(defer(port, subject, CleanupDeferral::Inaccessible))
            }
            Ok(CleanupObservation::Unknown) | Err(_) => {
                Err(defer(port, subject, CleanupDeferral::NoOutcome))
            }
        }
    }

    fn reobserve_resource<P: CleanupPort>(
        port: &mut P,
        subject: CleanupSubject<'_>,
    ) -> CleanupProgress {
        match observe_resource(port, subject) {
            Ok(()) => defer(port, subject, CleanupDeferral::NoOutcome),
            Err(progress) => progress,
        }
    }

    pub fn recheck_pending_cleanup<P: CleanupPort>(
        port: &mut P,
        plan: &CleanupPlan,
        kind: CleanupKind,
    ) -> CleanupProgress {
        if !valid_binding(plan) {
            return CleanupProgress::InvalidBinding;
        }
        let subject = CleanupSubject { plan, kind };
        match port.is_deferred(subject) {
            Ok(true) => reobserve_resource(port, subject),
            Ok(false) => CleanupProgress::NotPending,
            Err(_) => CleanupProgress::RecordAgain,
        }
    }

    fn resume_resource<P: CleanupPort>(
        port: &mut P,
        subject: CleanupSubject<'_>,
        dependency: CleanupProgress,
    ) -> CleanupProgress {
        if let Err(progress) = observe_resource(port, subject) {
            return progress;
        }
        match port.admit(subject) {
            Ok(CleanupAdmission::Apply) => {}
            Ok(CleanupAdmission::Retain) => {
                return settle(port, subject, CleanupSettlement::Retained);
            }
            _ => return CleanupProgress::NotAuthorized,
        }
        match dependency {
            CleanupProgress::Removed => {}
            CleanupProgress::Retained => return CleanupProgress::WorktreeRetained,
            _ => return CleanupProgress::WaitingForWorktree,
        }
        match port.claim(subject) {
            Ok(CleanupClaim::Fresh) => port.dispatch(CleanupPermit(subject)),
            Ok(CleanupClaim::PendingObservation) => {
                return defer(port, subject, CleanupDeferral::NoOutcome);
            }
            Err(_) => return CleanupProgress::RecordAgain,
        }
        reobserve_resource(port, subject)
    }

    fn valid_binding(plan: &CleanupPlan) -> bool {
        let [remote_ref, local_ref, base_ref] = [
            plan.remote_branch.full_ref.as_str(),
            plan.local_branch.full_ref.as_str(),
            plan.development_base_ref.as_str(),
        ];
        let branch_ref = |value: &str| {
            value
                .strip_prefix("refs/heads/")
                .is_some_and(|name| !name.is_empty() && !name.chars().any(char::is_whitespace))
        };
        [remote_ref, local_ref, base_ref]
            .into_iter()
            .all(branch_ref)
            && remote_ref != base_ref
            && local_ref != base_ref
            && plan.local_branch.closed_revision == plan.worktree.closed_revision
            && [
                plan.repository_id.as_str(),
                plan.work_item_id.as_str(),
                plan.review_identity.as_str(),
                plan.remote_branch.remote.as_str(),
                plan.remote_branch.reviewed_revision.as_str(),
                plan.local_branch.closed_revision.as_str(),
                plan.worktree.path.as_str(),
                plan.worktree.identity.as_str(),
            ]
            .into_iter()
            .all(|value| !value.trim().is_empty())
    }

    pub fn resume_cleanup<P: CleanupPort>(port: &mut P, plan: &CleanupPlan) -> CleanupResult {
        if !valid_binding(plan) {
            return CleanupResult {
                remote_branch: CleanupProgress::InvalidBinding,
                local_branch: CleanupProgress::InvalidBinding,
                worktree: CleanupProgress::InvalidBinding,
            };
        }
        let subject = |kind| CleanupSubject { plan, kind };
        let remote_branch = resume_resource(
            port,
            subject(CleanupKind::RemoteBranch),
            CleanupProgress::Removed,
        );
        let worktree = resume_resource(
            port,
            subject(CleanupKind::Worktree),
            CleanupProgress::Removed,
        );
        let presence = match worktree {
            CleanupProgress::Removed => CleanupPresence::Removed,
            CleanupProgress::Retained => CleanupPresence::Retained,
            _ => CleanupPresence::Uncertain,
        };
        let dependency = match next_local_cleanup(CleanupPresence::Present, presence) {
            LocalCleanupStep::RemoveBranch => CleanupProgress::Removed,
            LocalCleanupStep::WorktreeRetained => CleanupProgress::Retained,
            _ => CleanupProgress::WaitingForWorktree,
        };
        let local_branch = resume_resource(port, subject(CleanupKind::LocalBranch), dependency);
        CleanupResult {
            remote_branch,
            local_branch,
            worktree,
        }
    }
}

use std::collections::{BTreeMap, BTreeSet};

use model::{
    CleanupAdmission, CleanupClaim, CleanupDeferral, CleanupKind, CleanupObservation,
    CleanupPermit, CleanupPlan, CleanupPort, CleanupProgress, CleanupSettlement, CleanupSubject,
    HostedBranch, LocalBranch, Worktree, recheck_pending_cleanup, resume_cleanup,
};

fn plan(review: &str) -> CleanupPlan {
    CleanupPlan {
        repository_id: "team/project".into(),
        work_item_id: "WI-CLEANUP".into(),
        review_identity: review.into(),
        development_base_ref: "refs/heads/team/develop".into(),
        remote_branch: HostedBranch {
            remote: "upstream-for-project".into(),
            full_ref: "refs/heads/hosted-feature".into(),
            reviewed_revision: "reviewed".into(),
        },
        local_branch: LocalBranch {
            full_ref: "refs/heads/local-implementation".into(),
            closed_revision: "closed".into(),
        },
        worktree: Worktree {
            path: "/fixture/task-checkout".into(),
            identity: "worktree-identity".into(),
            closed_revision: "closed".into(),
        },
    }
}

#[derive(Default)]
struct Port {
    observations: BTreeMap<CleanupKind, CleanupObservation>,
    admissions: BTreeMap<CleanupKind, CleanupAdmission>,
    claims: BTreeSet<CleanupKind>,
    delayed: BTreeSet<CleanupKind>,
    settlement_failure: BTreeSet<CleanupKind>,
    dispatched: Vec<CleanupKind>,
    settlements: BTreeMap<CleanupKind, CleanupSettlement>,
    deferred: BTreeMap<CleanupKind, CleanupDeferral>,
}

impl CleanupPort for Port {
    type Error = ();

    fn observe(&mut self, subject: CleanupSubject<'_>) -> Result<CleanupObservation, ()> {
        Ok(self
            .observations
            .get(&subject.kind())
            .cloned()
            .unwrap_or_else(|| CleanupObservation::Present {
                revision: subject.expected_revision().into(),
            }))
    }

    fn admit(&mut self, subject: CleanupSubject<'_>) -> Result<CleanupAdmission, ()> {
        Ok(self
            .admissions
            .get(&subject.kind())
            .copied()
            .unwrap_or(CleanupAdmission::Apply))
    }

    fn claim(&mut self, subject: CleanupSubject<'_>) -> Result<CleanupClaim, ()> {
        Ok(if self.claims.insert(subject.kind()) {
            CleanupClaim::Fresh
        } else {
            CleanupClaim::PendingObservation
        })
    }

    fn dispatch(&mut self, permit: CleanupPermit<'_>) {
        let subject = permit.subject();
        let kind = subject.kind();
        assert_ne!(
            subject.plan().remote_branch.full_ref,
            subject.plan().local_branch.full_ref
        );
        self.dispatched.push(kind);
        if !self.delayed.contains(&kind) {
            self.observations
                .insert(kind, CleanupObservation::VerifiedAbsent);
        }
    }

    fn defer(&mut self, subject: CleanupSubject<'_>, reason: CleanupDeferral) -> Result<(), ()> {
        self.deferred.insert(subject.kind(), reason);
        Ok(())
    }

    fn is_deferred(&mut self, subject: CleanupSubject<'_>) -> Result<bool, ()> {
        Ok(self.deferred.contains_key(&subject.kind()))
    }

    fn settle(
        &mut self,
        subject: CleanupSubject<'_>,
        settlement: CleanupSettlement,
    ) -> Result<(), ()> {
        if self.settlement_failure.contains(&subject.kind()) {
            return Err(());
        }
        self.settlements.insert(subject.kind(), settlement);
        self.deferred.remove(&subject.kind());
        Ok(())
    }
}

#[test]
fn observed_provider_completion_does_not_replay_after_restart() {
    for review in ["forge-one/review/3", "forge-two/changes/8"] {
        let plan = plan(review);
        let mut store = Port::default();
        store.delayed.insert(CleanupKind::RemoteBranch);
        assert_eq!(
            resume_cleanup(&mut store, &plan).remote_branch,
            CleanupProgress::ObserveAgain
        );
        assert_eq!(
            resume_cleanup(&mut store, &plan).remote_branch,
            CleanupProgress::ObserveAgain
        );
        assert_eq!(
            store.dispatched,
            [
                CleanupKind::RemoteBranch,
                CleanupKind::Worktree,
                CleanupKind::LocalBranch,
            ]
        );

        store.observations.insert(
            CleanupKind::RemoteBranch,
            CleanupObservation::VerifiedAbsent,
        );
        store.settlement_failure.insert(CleanupKind::RemoteBranch);
        assert_eq!(
            resume_cleanup(&mut store, &plan).remote_branch,
            CleanupProgress::RecordAgain
        );
        store.settlement_failure.clear();
        let result = resume_cleanup(&mut store, &plan);
        assert_eq!(result.remote_branch, CleanupProgress::Removed);
        assert_eq!(result.local_branch, CleanupProgress::Removed);
        assert_eq!(result.worktree, CleanupProgress::Removed);
        assert_eq!(store.dispatched.len(), 3);
        assert_eq!(store.settlements.len(), 3);
    }
}

#[test]
fn refuses_changed_targets_and_does_not_delete_a_branch_with_retained_worktree() {
    let mut store = Port::default();
    store.observations.insert(
        CleanupKind::RemoteBranch,
        CleanupObservation::Present {
            revision: "different-review".into(),
        },
    );
    store
        .admissions
        .insert(CleanupKind::Worktree, CleanupAdmission::Retain);
    let result = resume_cleanup(&mut store, &plan("review-identity"));
    assert_eq!(result.remote_branch, CleanupProgress::IdentityConflict);
    assert_eq!(result.worktree, CleanupProgress::Retained);
    assert_eq!(result.local_branch, CleanupProgress::WorktreeRetained);
    assert!(store.dispatched.is_empty());
}

#[test]
fn explicit_identity_conflict_never_claims_the_remote_operation() {
    let mut store = Port::default();
    store.observations.insert(
        CleanupKind::RemoteBranch,
        CleanupObservation::IdentityConflict,
    );
    let result = resume_cleanup(&mut store, &plan("review-identity"));
    assert_eq!(result.remote_branch, CleanupProgress::IdentityConflict);
    assert!(!store.claims.contains(&CleanupKind::RemoteBranch));
    assert!(!store.dispatched.contains(&CleanupKind::RemoteBranch));
}

#[test]
fn unknown_and_missing_authority_do_not_claim_an_operation() {
    let mut store = Port::default();
    store
        .observations
        .insert(CleanupKind::RemoteBranch, CleanupObservation::Unknown);
    store
        .admissions
        .insert(CleanupKind::Worktree, CleanupAdmission::NotAuthorized);
    let result = resume_cleanup(&mut store, &plan("review-identity"));
    assert_eq!(result.remote_branch, CleanupProgress::ObserveAgain);
    assert_eq!(result.worktree, CleanupProgress::NotAuthorized);
    assert_eq!(result.local_branch, CleanupProgress::WaitingForWorktree);
    assert!(store.claims.is_empty());
}

#[test]
fn configured_development_base_and_mismatched_worktree_are_never_removed() {
    let mut store = Port::default();
    let mut bound = plan("review-identity");
    bound.remote_branch.full_ref = bound.development_base_ref.clone();
    assert_eq!(
        resume_cleanup(&mut store, &bound).remote_branch,
        CleanupProgress::InvalidBinding
    );
    bound.remote_branch.full_ref = "refs/heads/another-branch".into();
    bound.worktree.closed_revision = "not-the-local-branch".into();
    assert_eq!(
        resume_cleanup(&mut store, &bound).worktree,
        CleanupProgress::InvalidBinding
    );
    assert!(store.claims.is_empty());
    assert!(store.dispatched.is_empty());
}

#[test]
fn offline_cleanup_is_deferred_and_startup_only_reobserves() {
    let plan = plan("workspace/review/4");
    let mut store = Port::default();
    let remote = CleanupKind::RemoteBranch;
    store
        .observations
        .insert(remote, CleanupObservation::Offline);
    let result = resume_cleanup(&mut store, &plan);
    assert_eq!(result.remote_branch, CleanupProgress::OfflineUnconfirmed);
    assert_eq!(result.local_branch, CleanupProgress::Removed);
    assert_eq!(store.deferred[&remote], CleanupDeferral::Offline);
    assert!(!store.dispatched.contains(&remote));

    let mut after_restart = Port {
        deferred: store.deferred,
        ..Port::default()
    };
    assert_eq!(
        recheck_pending_cleanup(&mut after_restart, &plan, remote),
        CleanupProgress::ObserveAgain,
    );
    assert!(after_restart.dispatched.is_empty());
    assert!(after_restart.claims.is_empty());
    after_restart
        .observations
        .insert(remote, CleanupObservation::AccessUnconfirmed);
    assert_eq!(
        recheck_pending_cleanup(&mut after_restart, &plan, remote),
        CleanupProgress::AccessUnconfirmed,
    );
    assert_eq!(
        after_restart.deferred[&remote],
        CleanupDeferral::Inaccessible
    );
    assert!(after_restart.dispatched.is_empty());
    after_restart
        .observations
        .insert(remote, CleanupObservation::VerifiedAbsent);
    assert_eq!(
        recheck_pending_cleanup(&mut after_restart, &plan, remote),
        CleanupProgress::Removed,
    );
    assert!(after_restart.deferred.is_empty());
    assert_eq!(
        recheck_pending_cleanup(&mut after_restart, &plan, remote),
        CleanupProgress::NotPending,
    );
    assert!(after_restart.dispatched.is_empty());
}
