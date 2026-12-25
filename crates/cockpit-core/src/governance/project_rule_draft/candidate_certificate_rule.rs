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

macro_rules! reviewed_rule_record {
    ($floor:expr, $declared:expr) => {{
        let floor = $floor;
        match review_project_selector!(floor, $declared) {
            Err(problem) => Err(problem),
            Ok(effective) => Ok(match floor {
                Some(product_floor) => Some(CheckedRule {
                    product_floor,
                    effective,
                }),
                None => None,
            }),
        }
    }};
}
pub(crate) use reviewed_rule_record;

macro_rules! checked_rule_selection {
    ($floor:expr, $selected:expr) => {
        match $selected {
            None => None,
            Some(record) => Some((
                matches!(
                    ($floor, record.product_floor),
                    (Some(RuleFloor::Allow), RuleFloor::Allow)
                        | (Some(RuleFloor::RequireReview), RuleFloor::RequireReview)
                        | (Some(RuleFloor::Deny), RuleFloor::Deny)
                ) && matches!(
                    (record.product_floor, record.effective),
                    (RuleFloor::Allow, _)
                        | (
                            RuleFloor::RequireReview,
                            RuleFloor::RequireReview | RuleFloor::Deny
                        )
                        | (RuleFloor::Deny, RuleFloor::Deny)
                ),
                record.effective,
            )),
        }
    };
}
pub(crate) use checked_rule_selection;

macro_rules! checked_product_authority_matches {
    ($current:expr, $reviewed:expr) => {
        match $current {
            Some(current) => {
                current.product_policy == $reviewed.product_policy
                    && $reviewed.principal.epoch != 0
                    && current.principal.epoch == $reviewed.principal.epoch
                    && current.principal.snapshot == $reviewed.principal.snapshot
            }
            None => false,
        }
    };
}
pub(crate) use checked_product_authority_matches;

macro_rules! checked_selector_effect_matches {
    ($expected:expr, $selector:expr) => {
        matches!(
            ($expected, $selector),
            (
                Some(ProjectRuleEffect::ReadProtected),
                ProjectRuleEffect::ReadProtected
            ) | (Some(ProjectRuleEffect::Write), ProjectRuleEffect::Write)
                | (Some(ProjectRuleEffect::Export), ProjectRuleEffect::Export)
                | (Some(ProjectRuleEffect::Publish), ProjectRuleEffect::Publish)
                | (Some(ProjectRuleEffect::Delete), ProjectRuleEffect::Delete)
        )
    };
}
pub(crate) use checked_selector_effect_matches;

macro_rules! checked_selector_observation {
    ($requested:expr, $observed:expr) => {
        match ($requested, $observed) {
            (_, None) => Ok(None),
            (Some(expected), Some((actual, record)))
                if exact_project_selector_matches!(actual, expected) =>
            {
                Ok(Some(record))
            }
            _ => Err(()),
        }
    };
}
pub(crate) use checked_selector_observation;
