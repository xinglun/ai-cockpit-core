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

pub struct BranchPublicationFacts {
    pub subject: Digest,
    pub work_item_authorized: bool,
    pub subject_verified: bool,
    pub rules_retained: bool,
    pub rule: ScopeRuleDecision,
    pub approved_exact_subject: bool,
    pub rejected_exact_subject: bool,
}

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
