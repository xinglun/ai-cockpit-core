use vstd::prelude::*;

#[path = "../../src/governance/branch_publication/rule.rs"]
mod rule;
use rule::branch_publication_admission;

verus! {
    enum ScopeRuleDecision {
        Compatible,
        BuiltInConflict,
        PolicyUnavailable,
        ProjectDenied,
        ProjectReviewRequired,
    }
    enum BranchPublicationRefusal {
        Unauthorized,
        SubjectUnverified,
        Rejected,
        RuleDenied,
        BuiltInConflict,
        RulesUnavailable,
    }
    enum BranchPublicationStep {
        Admit,
        AwaitApproval,
        Refuse(BranchPublicationRefusal),
    }

    fn a_branch_publication_needs_every_current_condition(
        authorized: bool, subject: bool, decision: ScopeRuleDecision, approved: bool, rejected: bool,
    ) -> (step: BranchPublicationStep)
        ensures
            (step is Admit) <==> authorized && subject && !rejected
                && (decision is Compatible || (decision is ProjectReviewRequired && approved)),
            (step is AwaitApproval) <==> authorized && subject && !rejected
                && decision is ProjectReviewRequired && !approved,
    {
        branch_publication_admission!(authorized, subject, decision, approved, rejected)
    }

    #[cfg(cockpit_verus_negative)]
    fn an_unauthorized_work_item_cannot_publish() {
        let step = a_branch_publication_needs_every_current_condition(
            false, true, ScopeRuleDecision::Compatible, true, false,
        );
        proof { assert(step is Admit); }
    }

    #[cfg(cockpit_verus_negative_branch_publication_review)]
    fn a_required_review_cannot_be_skipped() {
        let step = a_branch_publication_needs_every_current_condition(
            true, true, ScopeRuleDecision::ProjectReviewRequired, false, false,
        );
        proof { assert(step is Admit); }
    }

    #[cfg(cockpit_verus_negative_branch_publication_denied)]
    fn an_approval_cannot_override_a_denying_rule() {
        let step = a_branch_publication_needs_every_current_condition(
            true, true, ScopeRuleDecision::ProjectDenied, true, false,
        );
        proof { assert(step is Admit); }
    }

    fn main() {}
}
