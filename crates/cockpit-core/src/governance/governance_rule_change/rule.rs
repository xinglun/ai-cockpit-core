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

pub(crate) use {first_rule_write_block, same_rule_authority};
