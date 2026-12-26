use vstd::prelude::*;

#[path = "../../src/governance/governance_rule_change/rule.rs"]
mod rule;
use rule::{current_rule_write_block, exact_rule_authority_lineage, first_rule_write_block, rule_change_permit, same_rule_authority};

#[path = "../../src/governance/governance_rule_change/publication_budget.rs"]
mod publication_budget;
use publication_budget::configured_budget_transition;

verus! {
    enum ConfiguredPublicationBudgetReview {
        Unenrolled,
        EnrollmentUnavailable,
        PreviousOriginChanged,
    }

    spec fn same_optional_origin(previous: Option<&str>, candidate: Option<&str>) -> bool {
        match (previous, candidate) {
            (None, None) => true,
            (Some(old), Some(new)) => old@ == new@,
            _ => false,
        }
    }

    fn optional_budget_is_not_an_authority_source(
        previous: Option<&str>, candidate: Option<&str>,
    ) -> (decision: ConfiguredPublicationBudgetReview)
        ensures (decision == ConfiguredPublicationBudgetReview::Unenrolled) <==>
                previous.is_none() && candidate.is_none(),
            (decision == ConfiguredPublicationBudgetReview::PreviousOriginChanged) <==>
                previous.is_some() && !same_optional_origin(previous, candidate),
            (decision == ConfiguredPublicationBudgetReview::EnrollmentUnavailable) <==>
                candidate.is_some() && (previous.is_none() || same_optional_origin(previous, candidate)),
    {
        configured_budget_transition!(previous, candidate)
    }

    #[cfg(cockpit_verus_negative_budget_origin)]
    fn old_origin_cannot_be_erased_into_ordinary_path() {
        let decision = optional_budget_is_not_an_authority_source(Some("sha256:0000000000000000000000000000000000000000000000000000000000000001"), None);
        proof { assert(decision == ConfiguredPublicationBudgetReview::Unenrolled); }
    }

    struct RuleAuthorityVersion<'a> { epoch: u64, snapshot: &'a str }
    struct RuleChangeBinding<'a> {
        endpoint: &'a str,
        parent: Option<&'a str>,
        product_policy: &'a str,
        candidate: &'a str,
        authority: RuleAuthorityVersion<'a>,
    }
    enum RuleWriteState<'a> { Unknown, ObservedConflict, NeverPublished, Published(&'a str) }
    enum VerificationEvidence { Unverified, Verified }
    struct RuleWriteFacts<'a> {
        endpoint: &'a str,
        state: RuleWriteState<'a>,
        product_policy: &'a str,
        candidate: &'a str,
        authority: RuleAuthorityVersion<'a>,
        evidence: VerificationEvidence,
    }
    enum RuleChangeBlock {
        EndpointChanged,
        UnknownActiveState,
        ActiveParentChanged,
        ProductPolicyChanged,
        CandidateChanged,
        ReviewChanged,
        AuthorityChanged,
        EvidenceUnverified,
    }

    fn requires_current_reviewed_rule_facts(
        reviewed: &RuleChangeBinding, facts: &RuleWriteFacts,
    ) -> (blocked: Option<RuleChangeBlock>)
        ensures blocked == if reviewed.endpoint@ != facts.endpoint@ {
            Some(RuleChangeBlock::EndpointChanged)
        } else if facts.state is Unknown {
            Some(RuleChangeBlock::UnknownActiveState)
        } else if !(match &facts.state {
            RuleWriteState::NeverPublished => reviewed.parent.is_none(),
            RuleWriteState::Published(actual) => same_optional_origin(reviewed.parent, Some(*actual)),
            RuleWriteState::Unknown | RuleWriteState::ObservedConflict => false,
        }) {
            Some(RuleChangeBlock::ActiveParentChanged)
        } else if reviewed.product_policy@ != facts.product_policy@ {
            Some(RuleChangeBlock::ProductPolicyChanged)
        } else if reviewed.candidate@ != facts.candidate@ {
            Some(RuleChangeBlock::CandidateChanged)
        } else if reviewed.authority.epoch == 0 || reviewed.authority.epoch != facts.authority.epoch
            || reviewed.authority.snapshot@ != facts.authority.snapshot@ {
            Some(RuleChangeBlock::AuthorityChanged)
        } else if facts.evidence != VerificationEvidence::Verified {
            Some(RuleChangeBlock::EvidenceUnverified)
        } else {
            None
        },
    {
        current_rule_write_block!(reviewed, facts)
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_parent_cannot_be_treated_as_first_publication() {
        let reviewed = RuleChangeBinding { endpoint: "sha256:0000000000000000000000000000000000000000000000000000000000000001", parent: None, product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000002", candidate: "sha256:0000000000000000000000000000000000000000000000000000000000000003",
            authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000004" } };
        let facts = RuleWriteFacts { endpoint: "sha256:0000000000000000000000000000000000000000000000000000000000000001", state: RuleWriteState::Unknown, product_policy: "sha256:0000000000000000000000000000000000000000000000000000000000000002",
            candidate: "sha256:0000000000000000000000000000000000000000000000000000000000000003", authority: RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000004" },
            evidence: VerificationEvidence::Verified };
        let blocked = requires_current_reviewed_rule_facts(&reviewed, &facts);
        proof { assert(blocked.is_none()); }
    }

    #[cfg(cockpit_verus_negative_governance_rule_digest_suffix)]
    fn any_changed_digest_suffix_cannot_authorize_a_rule_write() {
        let exact = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let other = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab";
        let reviewed = RuleChangeBinding { endpoint: exact, parent: Some(exact), product_policy: exact,
            candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact } };
        let facts = RuleWriteFacts { endpoint: exact, state: RuleWriteState::Published(exact),
            product_policy: exact, candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact },
            evidence: VerificationEvidence::Verified };
        let endpoint = requires_current_reviewed_rule_facts(&reviewed, &RuleWriteFacts { endpoint: other, ..facts });
        let facts = RuleWriteFacts { endpoint: exact, state: RuleWriteState::Published(exact),
            product_policy: exact, candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact },
            evidence: VerificationEvidence::Verified };
        let parent = requires_current_reviewed_rule_facts(&reviewed, &RuleWriteFacts { state: RuleWriteState::Published(other), ..facts });
        let facts = RuleWriteFacts { endpoint: exact, state: RuleWriteState::Published(exact),
            product_policy: exact, candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact },
            evidence: VerificationEvidence::Verified };
        let policy = requires_current_reviewed_rule_facts(&reviewed, &RuleWriteFacts { product_policy: other, ..facts });
        let facts = RuleWriteFacts { endpoint: exact, state: RuleWriteState::Published(exact),
            product_policy: exact, candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact },
            evidence: VerificationEvidence::Verified };
        let candidate = requires_current_reviewed_rule_facts(&reviewed, &RuleWriteFacts { candidate: other, ..facts });
        let facts = RuleWriteFacts { endpoint: exact, state: RuleWriteState::Published(exact),
            product_policy: exact, candidate: exact, authority: RuleAuthorityVersion { epoch: 1, snapshot: exact },
            evidence: VerificationEvidence::Verified };
        let authority = requires_current_reviewed_rule_facts(&reviewed, &RuleWriteFacts {
            authority: RuleAuthorityVersion { epoch: 1, snapshot: other }, ..facts
        });
        let admitted = endpoint.is_none() || parent.is_none() || policy.is_none()
            || candidate.is_none() || authority.is_none();
        proof {
            assert(!admitted);
            assert(admitted);
        }
    }

    fn a_rule_change_requires_its_own_approval(
        weakens: bool, relaxes_budget: bool, approved_exact_change: bool, rejected: bool,
    ) -> (permitted: bool)
        ensures permitted <==> !rejected && ((!weakens && !relaxes_budget) || approved_exact_change),
    {
        rule_change_permit!(weakens, relaxes_budget, approved_exact_change, rejected)
    }

    #[cfg(cockpit_verus_negative_rule_change_unapproved)]
    fn an_unapproved_rule_change_cannot_be_permitted() {
        let permitted = a_rule_change_requires_its_own_approval(true, false, false, false);
        proof { assert(permitted); }
    }

    #[cfg(cockpit_verus_negative_rule_change_budget)]
    fn a_relaxed_budget_cannot_be_permitted_unapproved() {
        let permitted = a_rule_change_requires_its_own_approval(false, true, false, false);
        proof { assert(permitted); }
    }

    #[cfg(cockpit_verus_negative_rule_change_rejected)]
    fn a_rejected_rule_change_cannot_be_permitted() {
        let permitted = a_rule_change_requires_its_own_approval(false, false, true, true);
        proof { assert(permitted); }
    }

}

fn main() {}
