use vstd::prelude::*;

#[path = "../../src/governance/governance_rule_change/rule.rs"]
mod rule;
use rule::{first_rule_write_block, same_rule_authority};

#[path = "../../src/governance/governance_rule_change/publication_budget.rs"]
mod publication_budget;
use publication_budget::configured_budget_transition;

verus! {
    enum ConfiguredPublicationBudgetReview {
        Unenrolled,
        EnrollmentUnavailable,
        PreviousOriginChanged,
    }

    fn optional_budget_is_not_an_authority_source(
        previous: Option<u64>, candidate: Option<u64>,
    ) -> (decision: ConfiguredPublicationBudgetReview)
        ensures (decision == ConfiguredPublicationBudgetReview::Unenrolled) <==>
                previous.is_none() && candidate.is_none(),
            (decision == ConfiguredPublicationBudgetReview::PreviousOriginChanged) <==>
                previous.is_some() && previous != candidate,
    {
        configured_budget_transition!(previous, candidate)
    }

    #[cfg(cockpit_verus_negative_budget_origin)]
    fn old_origin_cannot_be_erased_into_ordinary_path() {
        let decision = optional_budget_is_not_an_authority_source(Some(1), None);
        proof { assert(decision == ConfiguredPublicationBudgetReview::Unenrolled); }
    }

    enum RuleChangeBlock {
        EndpointChanged,
        UnknownActiveState,
        ActiveParentChanged,
        ProductPolicyChanged,
        CandidateChanged,
        AuthorityChanged,
        EvidenceUnverified,
    }

    fn requires_current_reviewed_rule_facts(
        endpoint: bool, parent: Option<bool>, policy: bool,
        candidate: bool, reviewed_epoch: u64, current_epoch: u64, snapshot_matches: bool, evidence: bool,
    ) -> (blocked: Option<RuleChangeBlock>)
        ensures blocked.is_none() <==> endpoint && parent == Some(true) && policy
            && candidate && reviewed_epoch != 0 && reviewed_epoch == current_epoch
            && snapshot_matches && evidence,
    {
        first_rule_write_block!(endpoint, parent, policy, candidate,
            same_rule_authority!(reviewed_epoch, current_epoch, snapshot_matches), evidence)
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_parent_cannot_be_treated_as_first_publication() {
        let blocked = requires_current_reviewed_rule_facts(true, None, true, true, 1, 1, true, true);
        proof { assert(blocked.is_none()); }
    }

}

fn main() {}
