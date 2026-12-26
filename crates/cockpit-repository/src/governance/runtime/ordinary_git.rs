use crate::governance::effective_project_rule::{
    ConfiguredRuleReviewBase, observe_configured_local_rule_transport,
    observe_configured_ordinary_rule_transport,
};
use crate::governance::rule_publication::{
    PublicationResult, RulePrecommitObservation, RulePublicationRequest, inspect_rule_publication,
    publish_project_rules,
    runtime_port::{
        RuleAttemptJournalPort, SupervisorAppend, SupervisorOriginalResult,
        SupervisorRulePublication, SupervisorRuleSink,
    },
    runtime_record::RuntimeRuleRecord,
};
use cockpit_git::{GitRepository, ImportedFinalCommit, LocalOrdinaryGitSend};
use std::path::Path;

pub(crate) mod confirmed_receipt;
mod readback_rule;
use readback_rule::managed_rule_confirmed_readback;
mod commit_rule;
use commit_rule::{
    confirmed_rule_push, exact_reviewed_git_commit, final_rule_send_is_authorized,
    reconcile_trusted_remote_rule_state, same_reviewed_remote_base, same_rule_push_target,
};

use cockpit_core::{
    Digest,
    governance::governance_rule_change::{RuleChangeBlock, RuleWriteState},
};

pub struct ObservedStagedRule {
    pub review: RulePrecommitObservation,
    pub approved_tree: Digest,
    pub approved_target: OrdinaryRuleTarget,
    pub approved_remote_tip: String,
    pub observed_tree: Digest,
    pub exact_rule_only: bool,
}

#[derive(Clone, Eq, PartialEq)]
pub struct OrdinaryRuleTarget {
    pub repository: Digest,
    pub endpoint: Digest,
    pub reference: Digest,
}

impl OrdinaryRuleTarget {
    fn same_observation(&self, observed: &Self) -> bool {
        same_rule_push_target!(
            self.repository == observed.repository,
            self.endpoint == observed.endpoint,
            self.reference == observed.reference
        )
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static PRE_RULE_TRANSPORT_TEST_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub struct OrdinaryRulePush<'a> {
    target: &'a OrdinaryRuleTarget,
    revision: &'a str,
    observed_prior_tip: &'a str,
}

impl<'a> OrdinaryRulePush<'a> {
    pub(crate) fn from_qualified_v2(
        qualified: &'a crate::governance::declared_rule_review::QualifiedConfiguredRuleCandidate<
            '_,
        >,
        target: &'a OrdinaryRuleTarget,
        final_commit: &'a str,
        permit: &crate::governance::rule_approval::RuleChangePermit,
    ) -> Option<Self> {
        (permit.covers(
            qualified.endpoint_digest(),
            qualified.reference_digest(),
            qualified.prior_tip(),
            qualified.candidate_bytes(),
        ) && qualified.endpoint_digest() == &target.endpoint
            && qualified.reference_digest() == &target.reference
            && valid_oid(final_commit))
        .then_some(Self {
            target,
            revision: final_commit,
            observed_prior_tip: qualified.prior_tip(),
        })
    }

    pub fn target(&self) -> &OrdinaryRuleTarget {
        self.target
    }

    pub fn revision(&self) -> &str {
        self.revision
    }

    pub fn observed_prior_tip(&self) -> &str {
        self.observed_prior_tip
    }

    pub fn send_configured_local_once(
        self,
        source: &Path,
        final_commit: ImportedFinalCommit<'_>,
    ) -> LocalOrdinaryGitSend {
        self.send_configured_once(source, final_commit, None, || true)
    }

    pub(super) fn send_configured_once(
        self,
        source: &Path,
        final_commit: ImportedFinalCommit<'_>,
        exact_rule: Option<&Digest>,
        scope_is_current: impl FnOnce() -> bool,
    ) -> LocalOrdinaryGitSend {
        use LocalOrdinaryGitSend::{Confirmed, Refused, Unconfirmed};
        if final_commit.revision() != self.revision {
            return Refused;
        }
        let observe = || {
            if exact_rule.is_some() {
                observe_configured_ordinary_rule_transport(source)
            } else {
                observe_configured_local_rule_transport(source)
            }
        };
        let Ok((base, locator)) = observe() else {
            return Refused;
        };
        let (ConfiguredRuleReviewBase::Current { oid, .. }
        | ConfiguredRuleReviewBase::NoProjectRules { oid }) = base;
        let Ok(git) = GitRepository::discover(source) else {
            return Refused;
        };
        let route_current = same_rule_push_target!(
            locator.repository_id == self.target.repository.as_str(),
            locator.endpoint == self.target.endpoint,
            Digest::sha256_bytes(locator.full_ref.as_bytes()) == self.target.reference
        );
        let tip_current = oid == self.observed_prior_tip;
        if !route_current || !tip_current {
            return Refused;
        }
        let scope_at_transport = || {
            #[cfg(test)]
            PRE_RULE_TRANSPORT_TEST_HOOK.with(|cell| {
                if let Some(hook) = cell.borrow_mut().take() {
                    hook();
                }
            });
            final_rule_send_is_authorized!(route_current, tip_current, scope_is_current())
        };
        let sent = if let Some(ssh) = cockpit_git::CanonicalSshTarget::parse(&locator.url) {
            final_commit.send_bound_configured_ssh_branch_once_if_current(
                &git,
                &locator.remote,
                &ssh,
                &locator.full_ref,
                scope_at_transport,
            )
        } else {
            final_commit.send_bound_local_branch_once_if_current(
                &git,
                &locator.remote,
                &locator.url,
                &locator.full_ref,
                scope_at_transport,
            )
        };
        if sent != Confirmed {
            return sent;
        }
        let Some(exact_rule) = exact_rule else {
            return Confirmed;
        };
        match observe() {
            Ok((
                ConfiguredRuleReviewBase::Current {
                    oid, rules_digest, ..
                },
                fresh,
            )) if managed_rule_confirmed_readback!(
                oid.as_str(),
                self.revision,
                &rules_digest,
                exact_rule,
                &fresh.endpoint,
                &self.target.endpoint,
                fresh.repository_id.as_str(),
                self.target.repository.as_str(),
                Digest::sha256_bytes(fresh.full_ref.as_bytes()),
                self.target.reference,
            ) =>
            {
                Confirmed
            }
            _ => Unconfirmed,
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct RemoteRuleBase {
    pub target: OrdinaryRuleTarget,
    pub tip: String,
    pub active_rule: Option<Digest>,
}

pub struct CommittedRuleCandidate {
    pub revision: String,
    pub parents: Vec<String>,
    pub tree: Digest,
    pub rules: Digest,
}

pub trait NormalGitRuleIo {
    fn current_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<ObservedStagedRule>;
    fn observe_remote_base(&mut self) -> Option<RemoteRuleBase>;
    fn commit_ordinary(&mut self, review_record: &[u8]) -> Option<CommittedRuleCandidate>;
    fn push_ordinary_once(&mut self, request: OrdinaryRulePush<'_>) -> bool;
    fn inspect_original(&self, operation: &Digest) -> SupervisorOriginalResult;
}

pub fn submit_normal_git_rule(
    journal: &impl RuleAttemptJournalPort,
    git: &mut impl NormalGitRuleIo,
    request: &RulePublicationRequest<'_>,
) -> PublicationResult {
    let mut sink = NormalGitRuleSink::new(git, journal);
    publish_project_rules(
        &mut SupervisorRulePublication::new(journal, &mut sink),
        request,
    )
}

pub fn inspect_normal_git_rule(
    journal: &impl RuleAttemptJournalPort,
    git: &mut impl NormalGitRuleIo,
    request: &RulePublicationRequest<'_>,
) -> PublicationResult {
    let mut sink = NormalGitRuleSink::new(git, journal);
    inspect_rule_publication(
        &mut SupervisorRulePublication::new(journal, &mut sink),
        request,
    )
}

struct StagedRuleScope {
    observed: RulePrecommitObservation,
    tree: Digest,
    approved_remote_tip: String,
    base: RemoteRuleBase,
}

struct NormalGitRuleSink<'a, I, J> {
    io: &'a mut I,
    journal: &'a J,
    pending: Option<StagedRuleScope>,
}

impl<'a, I, J> NormalGitRuleSink<'a, I, J> {
    fn new(io: &'a mut I, journal: &'a J) -> Self {
        Self {
            io,
            journal,
            pending: None,
        }
    }
}

impl<I: NormalGitRuleIo, J: RuleAttemptJournalPort> SupervisorRuleSink
    for NormalGitRuleSink<'_, I, J>
{
    fn observe_current_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        self.pending = None;
        let checked = self.io.current_review(request)?;
        let mut observed = checked.review;
        if !checked.exact_rule_only
            || checked.approved_tree != checked.observed_tree
            || checked.observed_tree.as_str().parse::<Digest>().is_err()
        {
            if observed.facts.candidate == request.reviewed.candidate {
                return None;
            }
            return Some(observed);
        }
        let base = self.io.observe_remote_base()?;
        if checked.approved_target.endpoint != request.reviewed.endpoint
            || !checked.approved_target.same_observation(&base.target)
            || !valid_oid(&base.tip)
            || !valid_oid(&checked.approved_remote_tip)
        {
            return None;
        }
        observed.facts.state = reconcile_trusted_remote_rule_state!(
            observed.facts.state,
            base.active_rule,
            |expected: &Digest, actual: &Digest| expected == actual
        );
        if matches!(
            observed.facts.state,
            RuleWriteState::Unknown | RuleWriteState::ObservedConflict
        ) {
            return Some(observed);
        }
        self.pending = Some(StagedRuleScope {
            observed: observed.clone(),
            tree: checked.observed_tree,
            approved_remote_tip: checked.approved_remote_tip,
            base,
        });
        Some(observed)
    }

    fn append_if_current(
        &mut self,
        expected: &RulePrecommitObservation,
        record: &RuntimeRuleRecord,
        rules: &[u8],
    ) -> SupervisorAppend {
        use SupervisorAppend as Outcome;
        let Some(checked) = self.pending.take() else {
            return Outcome::Refused(RuleChangeBlock::EvidenceUnverified);
        };
        if &checked.observed != expected {
            return Outcome::Refused(RuleChangeBlock::ReviewChanged);
        }
        if let Err(reason) = same_observed_base(self.io.observe_remote_base(), &checked) {
            return Outcome::Refused(reason);
        }
        let Ok(record) = record.encode() else {
            return Outcome::Unknown;
        };
        let Some(committed) = self.io.commit_ordinary(&record) else {
            return Outcome::Unknown;
        };
        let current_parent =
            matches!(committed.parents.as_slice(), [actual] if actual == &checked.base.tip);
        if !exact_reviewed_git_commit!(
            current_parent,
            &committed.tree,
            &checked.tree,
            committed.rules,
            Digest::sha256_bytes(rules),
            valid_oid(&committed.revision)
        ) {
            return Outcome::Refused(RuleChangeBlock::CandidateChanged);
        }
        if let Err(reason) = same_observed_base(self.io.observe_remote_base(), &checked) {
            return Outcome::Refused(reason);
        }
        let push = OrdinaryRulePush {
            target: &checked.base.target,
            revision: &committed.revision,
            observed_prior_tip: &checked.base.tip,
        };
        if !self.io.push_ordinary_once(push) {
            return Outcome::Unknown;
        }
        if self.io.observe_remote_base().is_some_and(|remote| {
            confirmed_rule_push!(
                checked.base.target.same_observation(&remote.target),
                remote.tip.as_str(),
                committed.revision.as_str(),
                remote.active_rule.as_ref(),
                &committed.rules
            )
        }) {
            Outcome::Acknowledged
        } else {
            Outcome::Unknown
        }
    }

    fn inspect_original(&self, operation: &Digest) -> SupervisorOriginalResult {
        match self.journal.is_claimed(operation) {
            Some(true) => self.io.inspect_original(operation),
            Some(false) => SupervisorOriginalResult::Absent,
            None => SupervisorOriginalResult::Unverified,
        }
    }
}

fn same_observed_base(
    actual: Option<RemoteRuleBase>,
    expected: &StagedRuleScope,
) -> Result<(), RuleChangeBlock> {
    let actual = actual
        .filter(|base| valid_oid(&base.tip))
        .ok_or(RuleChangeBlock::UnknownActiveState)?;
    if !expected.base.target.same_observation(&actual.target) {
        return Err(RuleChangeBlock::EndpointChanged);
    }
    if same_reviewed_remote_base!(
        actual.tip.as_str(),
        expected.approved_remote_tip.as_str(),
        expected.base.tip.as_str(),
        &actual.active_rule,
        &expected.base.active_rule
    ) {
        Ok(())
    } else {
        Err(RuleChangeBlock::ActiveParentChanged)
    }
}

fn valid_oid(value: &str) -> bool {
    cockpit_core::lower_hex::has_width(value, &[40, 64])
}
