macro_rules! protected_rule_effect {
    ($effect:expr) => {
        match $effect {
            Effect::ReadProtected => Some(ProjectRuleEffect::ReadProtected),
            Effect::Write => Some(ProjectRuleEffect::Write),
            Effect::Export => Some(ProjectRuleEffect::Export),
            Effect::Publish => Some(ProjectRuleEffect::Publish),
            Effect::Delete => Some(ProjectRuleEffect::Delete),
            Effect::Independent | Effect::Unknown => None,
        }
    };
}

pub(crate) use protected_rule_effect;

macro_rules! restriction_floor {
    ($product:expr, $project:expr) => {
        match ($product, $project) {
            (RuleFloor::Deny, _) | (_, Some(ProjectRuleRestriction::Deny)) => RuleFloor::Deny,
            (RuleFloor::RequireReview, _) | (_, Some(ProjectRuleRestriction::RequireReview)) => {
                RuleFloor::RequireReview
            }
            (RuleFloor::Allow, None) => RuleFloor::Allow,
        }
    };
}

pub(crate) use restriction_floor;

macro_rules! review_project_selector {
    ($current:expr, $project:expr) => {
        match ($current, $project) {
            (None, _) => Err(CandidateSelectorProblem::Unknown),
            (Some(RuleFloor::Deny), ProjectRuleRestriction::RequireReview) => {
                Err(CandidateSelectorProblem::ConflictsWithProduct)
            }
            (Some(floor), project) => Ok(restriction_floor!(floor, Some(project))),
        }
    };
}

pub(crate) use review_project_selector;

macro_rules! checked_effect_decision {
    ($effect:expr, $exact_selector:expr, $policy_current:expr, $floor:expr, $checked:expr) => {
        if matches!($effect, Effect::Independent) {
            CandidateRuleDecision::Independent
        } else if protected_rule_effect!($effect).is_none() || !$exact_selector || !$policy_current
        {
            CandidateRuleDecision::Unavailable
        } else {
            match ($floor, $checked) {
                (Some(floor), None) => CandidateRuleDecision::Protected(floor),
                (Some(_), Some((true, decision))) => CandidateRuleDecision::Protected(decision),
                _ => CandidateRuleDecision::Unavailable,
            }
        }
    };
}

pub(crate) use checked_effect_decision;
