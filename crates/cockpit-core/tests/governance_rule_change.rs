use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::{
    RuleAuthorityVersion, RuleChangeBinding, RuleChangeBlock, RuleWriteFacts, RuleWriteState,
    VerificationEvidence,
};

fn sha(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

fn approved_binding() -> RuleChangeBinding {
    RuleChangeBinding {
        endpoint: sha("fixture-host/repo-42/managed-rule-ref"),
        parent: Some(sha("current committed version")),
        product_policy: sha("current product policy"),
        candidate: sha("exact reviewed candidate"),
        authority: RuleAuthorityVersion {
            epoch: 7,
            snapshot: sha("reviewed lineage"),
        },
    }
}

fn observed_facts(mark: &RuleChangeBinding) -> RuleWriteFacts {
    RuleWriteFacts {
        endpoint: mark.endpoint.clone(),
        state: RuleWriteState::Published(mark.parent.clone().unwrap()),
        product_policy: mark.product_policy.clone(),
        candidate: mark.candidate.clone(),
        authority: mark.authority.clone(),
        evidence: VerificationEvidence::Verified,
    }
}

#[test]
fn candidate_must_match_the_exact_reviewed_source() {
    let reviewed = approved_binding();
    let mut observed = observed_facts(&reviewed);
    assert!(reviewed.check_current_write_facts(&observed).is_ok());
    observed.candidate = sha("different bytes at the same path");
    assert_eq!(
        reviewed.check_current_write_facts(&observed),
        Err(RuleChangeBlock::CandidateChanged)
    );
}

#[test]
fn cannot_use_same_bytes_on_another_hosted_endpoint() {
    let reviewed = approved_binding();
    let mut observed = observed_facts(&reviewed);
    observed.endpoint = sha("other repo/protected ref");
    assert_eq!(
        reviewed.check_current_write_facts(&observed),
        Err(RuleChangeBlock::EndpointChanged)
    );
}

#[test]
fn stale_parent_and_revoked_authority_do_not_prepare_write() {
    let reviewed = approved_binding();
    let mut replaced = observed_facts(&reviewed);
    replaced.state = RuleWriteState::Published(sha("a different revision won"));
    assert_eq!(
        reviewed.check_current_write_facts(&replaced),
        Err(RuleChangeBlock::ActiveParentChanged)
    );
    let mut revoked = observed_facts(&reviewed);
    revoked.authority.epoch += 1;
    assert_eq!(
        reviewed.check_current_write_facts(&revoked),
        Err(RuleChangeBlock::AuthorityChanged)
    );
    let mut changed_lineage = observed_facts(&reviewed);
    changed_lineage.authority.snapshot = sha("different lineage with the same epoch");
    assert_eq!(
        reviewed.check_current_write_facts(&changed_lineage),
        Err(RuleChangeBlock::AuthorityChanged)
    );
    let mut tightened = observed_facts(&reviewed);
    tightened.product_policy = sha("new product policy");
    assert_eq!(
        reviewed.check_current_write_facts(&tightened),
        Err(RuleChangeBlock::ProductPolicyChanged)
    );
}

#[test]
fn unknown_is_not_an_empty_rule_history_and_missing_proof_is_not_green() {
    let mut reviewed = approved_binding();
    let mut observed = observed_facts(&reviewed);
    reviewed.parent = None;
    observed.state = RuleWriteState::Unknown;
    assert_eq!(
        reviewed.check_current_write_facts(&observed),
        Err(RuleChangeBlock::UnknownActiveState)
    );
    observed.state = RuleWriteState::NeverPublished;
    observed.evidence = VerificationEvidence::Unverified;
    assert_eq!(
        reviewed.check_current_write_facts(&observed),
        Err(RuleChangeBlock::EvidenceUnverified)
    );
    observed.evidence = VerificationEvidence::Verified;
    assert!(reviewed.check_current_write_facts(&observed).is_ok());
}
