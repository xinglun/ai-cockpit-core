//! Admission of one Work Item branch publication through a managed entry.
//!
//! This governs operations that pass through the entry. It makes no claim
//! about pushes made around it.

use crate::Digest;

use super::object_execution::ScopeRuleDecision;

mod rule;
use rule::branch_publication_admission;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchPublicationRefusal {
    Unauthorized,
    SubjectUnverified,
    RulesRemoved,
    Rejected,
    RuleDenied,
    BuiltInConflict,
    RulesUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BranchPublicationStep {
    Admit,
    AwaitApproval,
    Refuse(BranchPublicationRefusal),
}

/// The facts observed for one exact publication subject.
pub struct BranchPublicationFacts {
    /// Identifies the repository, Work Item, destination, branch, commit,
    /// previous remote tip and rules that were observed.
    pub subject: Digest,
    pub work_item_authorized: bool,
    pub subject_verified: bool,
    /// False when the rules file is missing although the development base
    /// carried it before.
    pub rules_retained: bool,
    pub rule: ScopeRuleDecision,
    pub approved_exact_subject: bool,
    pub rejected_exact_subject: bool,
}

/// Only [`decide_branch_publication`] creates this value.
#[derive(Debug, Eq, PartialEq)]
pub struct BranchPublicationPermit {
    subject: Digest,
}

impl BranchPublicationPermit {
    pub fn subject(&self) -> &Digest {
        &self.subject
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum BranchPublicationDecision {
    Permit(BranchPublicationPermit),
    AwaitApproval,
    Refused(BranchPublicationRefusal),
}

pub fn decide_branch_publication(facts: BranchPublicationFacts) -> BranchPublicationDecision {
    let step = branch_publication_admission!(
        facts.work_item_authorized,
        facts.subject_verified,
        facts.rules_retained,
        facts.rule,
        facts.approved_exact_subject,
        facts.rejected_exact_subject
    );
    match step {
        BranchPublicationStep::Admit => {
            BranchPublicationDecision::Permit(BranchPublicationPermit {
                subject: facts.subject,
            })
        }
        BranchPublicationStep::AwaitApproval => BranchPublicationDecision::AwaitApproval,
        BranchPublicationStep::Refuse(reason) => BranchPublicationDecision::Refused(reason),
    }
}
