use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::{
    RuleAuthorityVersion, RuleChangeBinding, RuleChangeBlock, RuleWriteFacts, RuleWriteState,
    VerificationEvidence,
};
use cockpit_repository::governance::rule_publication::{
    AttemptClaim, AttemptObservation, CommitResult, PublicationResult, RulePrecommitObservation,
    RulePublicationPort, RulePublicationRequest, inspect_rule_publication, publish_project_rules,
};
use std::collections::HashSet;

const VALID_DRAFT: &[u8] = b"schema_version = 1\nrules = [{ id = 'fixture', effect = 'write', target = 'repo', restriction = 'deny' }]\n";

fn sha(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

struct Host {
    facts: RuleWriteFacts,
    trusted_review_digest: Digest,
    move_authority_after_observe: bool,
    claimed: HashSet<Digest>,
    commits: usize,
    move_parent_after_observe: bool,
    lose_reply: bool,
    unavailable_claim: bool,
    last_published: Option<(Digest, Digest)>,
}

impl RulePublicationPort for Host {
    fn observe_for_review(
        &mut self,
        _: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        let observed = RulePrecommitObservation {
            facts: self.facts.clone(),
            review_digest: self.trusted_review_digest.clone(),
        };
        if self.move_authority_after_observe {
            self.facts.authority.snapshot = sha("new authority commit with same epoch");
        }
        if self.move_parent_after_observe {
            self.facts.state = RuleWriteState::Published(sha("new active version"));
        }
        Some(observed)
    }

    fn claim_attempt(&mut self, operation: &Digest) -> AttemptClaim {
        if self.unavailable_claim {
            return AttemptClaim::Unverifiable;
        }
        if self.claimed.insert(operation.clone()) {
            AttemptClaim::NewlyRecorded
        } else {
            AttemptClaim::AlreadyRecorded
        }
    }

    fn commit_guarded(
        &mut self,
        operation: &Digest,
        request: &RulePublicationRequest<'_>,
        observed: &RulePrecommitObservation,
    ) -> CommitResult {
        self.commits += 1;
        if observed.facts.authority.snapshot != self.facts.authority.snapshot {
            return CommitResult::Refused(RuleChangeBlock::AuthorityChanged);
        }
        if let Err(reason) = request.reviewed.check_current_write_facts(&self.facts) {
            return CommitResult::Refused(reason);
        }
        let revision = sha("remote commit revision");
        self.facts.state = RuleWriteState::Published(revision.clone());
        self.last_published = Some((operation.clone(), revision.clone()));
        if self.lose_reply {
            CommitResult::Unknown
        } else {
            CommitResult::Published(revision)
        }
    }

    fn observe_original_result(&mut self, operation: &Digest) -> AttemptObservation {
        match &self.last_published {
            Some((id, revision)) if id == operation => {
                AttemptObservation::Observed(CommitResult::Published(revision.clone()))
            }
            _ if self.claimed.contains(operation) => {
                AttemptObservation::Observed(CommitResult::Unknown)
            }
            _ => AttemptObservation::Absent,
        }
    }
}

fn host() -> (Host, RuleChangeBinding, Digest) {
    let parent = sha("reviewed parent");
    let facts = RuleWriteFacts {
        endpoint: sha("verified endpoint"),
        state: RuleWriteState::Published(parent.clone()),
        product_policy: sha("active Core policy"),
        candidate: Digest::sha256_bytes(VALID_DRAFT),
        authority: RuleAuthorityVersion {
            epoch: 7,
            snapshot: sha("original authority commit"),
        },
        evidence: VerificationEvidence::Verified,
    };
    let binding = RuleChangeBinding {
        endpoint: facts.endpoint.clone(),
        parent: Some(parent),
        product_policy: facts.product_policy.clone(),
        candidate: facts.candidate.clone(),
        authority: facts.authority.clone(),
    };
    (
        Host {
            facts,
            trusted_review_digest: sha("review receipt"),
            move_authority_after_observe: false,
            claimed: HashSet::new(),
            commits: 0,
            move_parent_after_observe: false,
            lose_reply: false,
            unavailable_claim: false,
            last_published: None,
        },
        binding,
        sha("review receipt"),
    )
}

#[test]
fn unknown_commit_only_queries_the_original_and_never_replays() {
    let (mut host, reviewed, review_digest) = host();
    host.lose_reply = true;
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &request),
        PublicationResult::AwaitingObservation
    );
    assert_eq!(
        publish_project_rules(&mut host, &request),
        PublicationResult::Published(sha("remote commit revision"))
    );
    assert_eq!(host.commits, 1);
}

#[test]
fn parent_change_at_commit_point_cannot_be_overwritten() {
    let (mut host, reviewed, review_digest) = host();
    host.move_parent_after_observe = true;
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &request),
        PublicationResult::Blocked(RuleChangeBlock::ActiveParentChanged)
    );
    assert_eq!(
        host.facts.state,
        RuleWriteState::Published(sha("new active version"))
    );
    assert!(host.last_published.is_none());
}

#[test]
fn wrong_bytes_or_missing_verified_evidence_never_call_commit() {
    let (mut host, reviewed, review_digest) = host();
    let wrong = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: b"schema_version = 1\nrules = []\n",
    };
    assert_eq!(
        publish_project_rules(&mut host, &wrong),
        PublicationResult::Blocked(RuleChangeBlock::CandidateChanged)
    );
    let correct = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    host.facts.evidence = VerificationEvidence::Unverified;
    assert_eq!(
        publish_project_rules(&mut host, &correct),
        PublicationResult::Blocked(RuleChangeBlock::EvidenceUnverified)
    );
    assert_eq!(host.commits, 0);
}

#[test]
fn observing_alone_does_not_start_a_write() {
    let (mut host, reviewed, review_digest) = host();
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        inspect_rule_publication(&mut host, &request),
        PublicationResult::AwaitingObservation
    );
    assert_eq!(host.commits, 0);
    assert!(host.claimed.is_empty());
}

#[test]
fn journal_failure_never_attempts_an_unrecorded_write() {
    let (mut host, reviewed, review_digest) = host();
    host.unavailable_claim = true;
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &request),
        PublicationResult::AwaitingObservation
    );
    assert_eq!(host.commits, 0);
}

#[test]
fn review_receipt_is_exact_and_an_authority_snapshot_change_cannot_be_rebound() {
    let (mut host, reviewed, review_digest) = host();
    let unrelated = sha("unrelated receipt");
    let wrong = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &unrelated,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &wrong),
        PublicationResult::Blocked(RuleChangeBlock::ReviewChanged)
    );
    assert_eq!(host.commits, 0);
    assert!(host.claimed.is_empty());

    let correct = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    host.move_authority_after_observe = true;
    assert_eq!(
        publish_project_rules(&mut host, &correct),
        PublicationResult::Blocked(RuleChangeBlock::AuthorityChanged)
    );
    assert!(host.last_published.is_none());
}

#[test]
fn same_epoch_with_different_reviewed_lineage_cannot_claim_or_recover_another_attempt() {
    let (mut host, reviewed, review_digest) = host();
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    let new_lineage = sha("replacement authority commit with the same epoch");
    host.facts.authority.snapshot = new_lineage.clone();
    assert_eq!(
        publish_project_rules(&mut host, &request),
        PublicationResult::Blocked(RuleChangeBlock::AuthorityChanged)
    );
    assert!(host.claimed.is_empty());
    assert_eq!(host.commits, 0);
    let mut newly_reviewed = reviewed.clone();
    newly_reviewed.authority.snapshot = new_lineage;
    let renewed_receipt = sha("authorized new lineage review");
    host.trusted_review_digest = renewed_receipt.clone();
    let reused_receipt = RulePublicationRequest {
        reviewed: &newly_reviewed,
        review_digest: &review_digest,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &reused_receipt),
        PublicationResult::Blocked(RuleChangeBlock::ReviewChanged)
    );
    assert!(host.claimed.is_empty());
    let renewed = RulePublicationRequest {
        reviewed: &newly_reviewed,
        review_digest: &renewed_receipt,
        rules: VALID_DRAFT,
    };
    assert_eq!(
        publish_project_rules(&mut host, &renewed),
        PublicationResult::Published(sha("remote commit revision"))
    );
    assert_eq!(
        inspect_rule_publication(&mut host, &request),
        PublicationResult::AwaitingObservation
    );
    assert_eq!(
        inspect_rule_publication(&mut host, &renewed),
        PublicationResult::Published(sha("remote commit revision"))
    );
    assert_eq!(host.commits, 1);
}

#[test]
fn a_review_of_an_invalid_project_draft_cannot_open_a_publication_attempt() {
    let (mut host, mut reviewed, review_digest) = host();
    let invalid = b"schema_version = 1\nrules = [{ id = 'fixture', effect = 'write', target = 'repo', restriction = 'allow' }]\n";
    let exact = Digest::sha256_bytes(invalid);
    reviewed.candidate = exact.clone();
    host.facts.candidate = exact;
    let request = RulePublicationRequest {
        reviewed: &reviewed,
        review_digest: &review_digest,
        rules: invalid,
    };
    let result = publish_project_rules(&mut host, &request);
    assert!(
        matches!(&result, PublicationResult::InvalidProjectDraft(e) if e.code() == "invalid_rule"),
        "{result:?}"
    );
    assert!(host.claimed.is_empty());
    assert_eq!(host.commits, 0);
}

#[path = "rule_publication/local_git_custody.rs"]
mod local_git_custody;

#[path = "rule_publication/supervisor_entry.rs"]
mod supervisor_entry;
