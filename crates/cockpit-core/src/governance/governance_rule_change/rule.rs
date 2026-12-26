macro_rules! first_rule_write_block {
    ($endpoint:expr, $parent:expr, $policy:expr, $candidate:expr, $authority:expr, $evidence:expr) => {{
        if !$endpoint {
            Some(RuleChangeBlock::EndpointChanged)
        } else {
            match $parent {
                None => Some(RuleChangeBlock::UnknownActiveState),
                Some(false) => Some(RuleChangeBlock::ActiveParentChanged),
                Some(true) => {
                    if !$policy {
                        Some(RuleChangeBlock::ProductPolicyChanged)
                    } else if !$candidate {
                        Some(RuleChangeBlock::CandidateChanged)
                    } else if !$authority {
                        Some(RuleChangeBlock::AuthorityChanged)
                    } else if !$evidence {
                        Some(RuleChangeBlock::EvidenceUnverified)
                    } else {
                        None
                    }
                }
            }
        }
    }};
}

macro_rules! same_rule_authority {
    ($reviewed_epoch:expr, $current_epoch:expr, $snapshot_matches:expr) => {
        $reviewed_epoch != 0 && $reviewed_epoch == $current_epoch && $snapshot_matches
    };
}

macro_rules! rule_change_permit {
    ($removes_or_weakens:expr, $relaxes_budget:expr, $approved_exact_change:expr, $rejected:expr) => {
        !$rejected && ((!$removes_or_weakens && !$relaxes_budget) || $approved_exact_change)
    };
}

pub(crate) use {first_rule_write_block, rule_change_permit, same_rule_authority};

macro_rules! exact_rule_authority_lineage {
    ($reviewed:expr, $current:expr) => {
        same_rule_authority!(
            $reviewed.epoch,
            $current.epoch,
            $reviewed.snapshot == $current.snapshot
        )
    };
}

macro_rules! current_rule_write_block {
    ($reviewed:expr, $facts:expr) => {{
        let reviewed = $reviewed;
        let facts = $facts;
        let same_parent = match &facts.state {
            RuleWriteState::Unknown => None,
            RuleWriteState::ObservedConflict => Some(false),
            RuleWriteState::NeverPublished => Some(reviewed.parent.is_none()),
            RuleWriteState::Published(actual) => Some(reviewed.parent.as_ref() == Some(actual)),
        };
        first_rule_write_block!(
            reviewed.endpoint == facts.endpoint,
            same_parent,
            reviewed.product_policy == facts.product_policy,
            reviewed.candidate == facts.candidate,
            exact_rule_authority_lineage!(reviewed.authority, facts.authority),
            matches!(facts.evidence, VerificationEvidence::Verified)
        )
    }};
}
pub(crate) use {current_rule_write_block, exact_rule_authority_lineage};
