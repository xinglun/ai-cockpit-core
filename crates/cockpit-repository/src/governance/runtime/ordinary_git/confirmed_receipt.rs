use super::{OrdinaryRulePush, OrdinaryRuleTarget, readback_rule::retain_confirmed_rule_readback};
use crate::{
    governance::declared_rule_review::QualifiedConfiguredRuleCandidate,
    rule_runtime_attempt_journal::RuntimeRuleAttemptJournal,
};
use cockpit_core::Digest;
use cockpit_git::{ImportedFinalCommit, LocalOrdinaryGitSend};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfirmedRuleReceipt<'a> {
    kind: &'static str,
    operation: &'a Digest,
    repository: &'a Digest,
    endpoint: &'a Digest,
    reference: &'a Digest,
    work_item: &'a str,
    previous: &'a str,
    current: &'a str,
    tree: &'a str,
    exact_rule: &'a Digest,
    gate: &'a Digest,
    runtime: &'a Digest,
}

impl ConfirmedRuleReceipt<'_> {
    pub(crate) fn operation(&self) -> &Digest {
        self.operation
    }
}

pub(crate) struct PendingOrdinaryRuleSend<'a, 'dir> {
    pub operation: &'a Digest,
    pub journal: &'a RuntimeRuleAttemptJournal<'dir>,
    pub work_item: &'a str,
}

impl OrdinaryRulePush<'_> {
    pub(crate) fn send_confirmed_ordinary_once(
        self,
        source: &Path,
        final_commit: ImportedFinalCommit<'_>,
        qualified: &QualifiedConfiguredRuleCandidate<'_>,
        original: PendingOrdinaryRuleSend<'_, '_>,
        scope_is_current: impl FnOnce() -> bool,
    ) -> LocalOrdinaryGitSend {
        let PendingOrdinaryRuleSend {
            operation,
            journal,
            work_item,
        } = original;
        let target: &OrdinaryRuleTarget = self.target;
        let previous = self.observed_prior_tip;
        let current = self.revision;
        let tree = qualified.private_revision().tree_oid();
        let exact_rule = qualified.candidate_bytes();
        if previous != qualified.prior_tip()
            || current == previous
            || final_commit.checkout().tree_oid() != tree
            || &target.endpoint != qualified.endpoint_digest()
            || &target.reference != qualified.reference_digest()
            || journal.is_exactly_claimed(operation) != Some(true)
        {
            return LocalOrdinaryGitSend::Refused;
        }
        let sent =
            self.send_configured_once(source, final_commit, Some(exact_rule), scope_is_current);
        let receipt = ConfirmedRuleReceipt {
            kind: "configured-project-rule-confirmed-v1",
            operation,
            repository: &target.repository,
            endpoint: &target.endpoint,
            reference: &target.reference,
            work_item,
            previous,
            current,
            tree,
            exact_rule,
            gate: qualified.gate_digest(),
            runtime: qualified.runtime_digest(),
        };
        retain_confirmed_rule_readback!(sent, journal.retain_confirmed(&receipt))
    }
}
