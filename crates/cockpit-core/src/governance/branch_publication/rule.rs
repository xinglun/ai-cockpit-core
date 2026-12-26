macro_rules! branch_publication_admission {
    ($authorized:expr, $subject:expr, $retained:expr, $rule:expr, $approved:expr, $rejected:expr) => {
        if !$authorized {
            BranchPublicationStep::Refuse(BranchPublicationRefusal::Unauthorized)
        } else if !$subject {
            BranchPublicationStep::Refuse(BranchPublicationRefusal::SubjectUnverified)
        } else if !$retained {
            BranchPublicationStep::Refuse(BranchPublicationRefusal::RulesRemoved)
        } else if $rejected {
            BranchPublicationStep::Refuse(BranchPublicationRefusal::Rejected)
        } else {
            match $rule {
                ScopeRuleDecision::Compatible => BranchPublicationStep::Admit,
                ScopeRuleDecision::ProjectReviewRequired => {
                    if $approved {
                        BranchPublicationStep::Admit
                    } else {
                        BranchPublicationStep::AwaitApproval
                    }
                }
                ScopeRuleDecision::ProjectDenied => {
                    BranchPublicationStep::Refuse(BranchPublicationRefusal::RuleDenied)
                }
                ScopeRuleDecision::BuiltInConflict => {
                    BranchPublicationStep::Refuse(BranchPublicationRefusal::BuiltInConflict)
                }
                ScopeRuleDecision::PolicyUnavailable => {
                    BranchPublicationStep::Refuse(BranchPublicationRefusal::RulesUnavailable)
                }
            }
        }
    };
}

pub(super) use branch_publication_admission;
