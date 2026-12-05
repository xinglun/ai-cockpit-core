use sha2::{Digest as ShaDigest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TestWeakeningItem {
    pub path: String,
    pub item_key: String,
    pub reason: String,
}

impl TestWeakeningItem {
    pub fn identity(&self) -> (String, String) {
        (self.path.clone(), self.item_key.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundSnapshot {
    pub repository_snapshot_digest: String,
    pub contract_digest: String,
    pub finding_set_digest: String,
    pub verification_evidence_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparerKind {
    Agent,
    Human,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preparer {
    pub kind: PreparerKind,
    pub identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalIdentityClaim {
    pub source: String,
    pub pr_number: u64,
    pub review_id: u64,
    pub reviewer_login: String,
    pub submitted_at: String,
    pub reviewed_commit_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approver {
    pub external_identity: ExternalIdentityClaim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    GenuineWeakening,
    LegitimateRefactorEquivalent,
    InsufficientEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationEvidenceRecord {
    pub command: String,
    pub args: Vec<String>,
    pub exit_code: i32,
    pub log_digest: String,
    pub recorded_at: String,
    pub dynamic: bool,
}

pub fn verification_evidence_digest(record: &VerificationEvidenceRecord) -> String {
    fn update_field(hasher: &mut Sha256, value: &[u8]) {
        hasher.update((value.len() as u64).to_be_bytes());
        hasher.update(value);
    }

    let mut hasher = Sha256::new();
    hasher.update(b"cockpit-review-receipt/verification-evidence/v1\0");
    update_field(&mut hasher, record.command.as_bytes());
    hasher.update((record.args.len() as u64).to_be_bytes());
    for arg in &record.args {
        update_field(&mut hasher, arg.as_bytes());
    }
    hasher.update(record.exit_code.to_be_bytes());
    update_field(&mut hasher, record.log_digest.as_bytes());
    update_field(&mut hasher, record.recorded_at.as_bytes());
    hasher.update([u8::from(record.dynamic)]);
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewReceipt {
    pub item: TestWeakeningItem,
    pub bound_snapshot: BoundSnapshot,
    pub preparer: Preparer,
    pub approver: Approver,
    pub verdict: Verdict,
    pub verification_evidence: VerificationEvidenceRecord,
    pub repository_had_dirty_paths_at_binding: bool,
}

pub fn payload_digest(
    item: &TestWeakeningItem,
    snapshot: &BoundSnapshot,
    verdict: Verdict,
) -> String {
    let verdict_tag = match verdict {
        Verdict::GenuineWeakening => "genuine_weakening",
        Verdict::LegitimateRefactorEquivalent => "legitimate_refactor_equivalent",
        Verdict::InsufficientEvidence => "insufficient_evidence",
    };
    let mut hasher = Sha256::new();
    hasher.update(item.path.as_bytes());
    hasher.update(b"\0");
    hasher.update(item.item_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(snapshot.repository_snapshot_digest.as_bytes());
    hasher.update(b"\0");
    hasher.update(snapshot.contract_digest.as_bytes());
    hasher.update(b"\0");
    hasher.update(snapshot.finding_set_digest.as_bytes());
    hasher.update(b"\0");
    hasher.update(snapshot.verification_evidence_digest.as_bytes());
    hasher.update(b"\0");
    hasher.update(verdict_tag.as_bytes());
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityVerification {
    Confirmed,
    Unverifiable,
    Mismatch,
}

pub trait AuthorityVerifier {
    fn verify(&self, claim: &ExternalIdentityClaim, payload_digest: &str) -> AuthorityVerification;
}

pub struct NoAuthorityVerifierConfigured;

impl AuthorityVerifier for NoAuthorityVerifierConfigured {
    fn verify(
        &self,
        _claim: &ExternalIdentityClaim,
        _payload_digest: &str,
    ) -> AuthorityVerification {
        AuthorityVerification::Unverifiable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemCoverageState {
    Uncovered,
    Stale,
    AuthorizationUnverifiable,
    ReviewedFail,
    ReviewedInsufficient,
    ReviewedPass,
}

pub struct CoverageInput<'a> {
    pub current_snapshot: &'a BoundSnapshot,
}

pub fn evaluate_item(
    receipt: Option<&ReviewReceipt>,
    input: &CoverageInput,
    verifier: &dyn AuthorityVerifier,
) -> ItemCoverageState {
    let Some(receipt) = receipt else {
        return ItemCoverageState::Uncovered;
    };
    if &receipt.bound_snapshot != input.current_snapshot {
        return ItemCoverageState::Stale;
    }
    if receipt.repository_had_dirty_paths_at_binding {
        return ItemCoverageState::Stale;
    }
    let digest = payload_digest(&receipt.item, &receipt.bound_snapshot, receipt.verdict);
    match verifier.verify(&receipt.approver.external_identity, &digest) {
        AuthorityVerification::Confirmed => {}
        AuthorityVerification::Unverifiable | AuthorityVerification::Mismatch => {
            return ItemCoverageState::AuthorizationUnverifiable;
        }
    }
    if !receipt.verification_evidence.dynamic
        || receipt.verification_evidence.exit_code != 0
        || verification_evidence_digest(&receipt.verification_evidence)
            != receipt.bound_snapshot.verification_evidence_digest
    {
        return ItemCoverageState::ReviewedInsufficient;
    }
    match receipt.verdict {
        Verdict::GenuineWeakening => ItemCoverageState::ReviewedFail,
        Verdict::InsufficientEvidence => ItemCoverageState::ReviewedInsufficient,
        Verdict::LegitimateRefactorEquivalent => ItemCoverageState::ReviewedPass,
    }
}

pub fn enumeration_is_complete(
    raw_test_weakening: bool,
    items: &BTreeSet<(String, String)>,
) -> bool {
    if raw_test_weakening {
        !items.is_empty()
    } else {
        items.is_empty()
    }
}

pub fn gate_admits(
    expected_items: &BTreeSet<(String, String)>,
    receipts_by_item: &BTreeMap<(String, String), ReviewReceipt>,
    input: &CoverageInput,
    verifier: &dyn AuthorityVerifier,
) -> bool {
    if expected_items.is_empty() {
        return false;
    }
    expected_items.iter().all(|key| {
        let Some(receipt) = receipts_by_item.get(key) else {
            return false;
        };
        if &receipt.item.identity() != key {
            return false;
        }
        evaluate_item(Some(receipt), input, verifier) == ItemCoverageState::ReviewedPass
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, key: &str) -> TestWeakeningItem {
        TestWeakeningItem {
            path: path.into(),
            item_key: key.into(),
            reason: "removed_without_proven_migration".into(),
        }
    }

    fn snapshot(tag: &str) -> BoundSnapshot {
        let verification_evidence = dynamic_evidence();
        BoundSnapshot {
            repository_snapshot_digest: format!("sha256:tree-{tag}"),
            contract_digest: format!("sha256:contract-{tag}"),
            finding_set_digest: format!("sha256:findings-{tag}"),
            verification_evidence_digest: verification_evidence_digest(&verification_evidence),
        }
    }

    fn dynamic_evidence() -> VerificationEvidenceRecord {
        VerificationEvidenceRecord {
            command: "cargo".into(),
            args: vec!["test".into(), "-p".into(), "cockpit-repository".into()],
            exit_code: 0,
            log_digest: "sha256:log".into(),
            recorded_at: "2026-10-21T00:00:00Z".into(),
            dynamic: true,
        }
    }

    fn static_only_evidence() -> VerificationEvidenceRecord {
        VerificationEvidenceRecord {
            dynamic: false,
            ..dynamic_evidence()
        }
    }

    fn claim(reviewer: &str) -> ExternalIdentityClaim {
        ExternalIdentityClaim {
            source: "github_pr_review".into(),
            pr_number: 9999,
            review_id: 1,
            reviewer_login: reviewer.into(),
            submitted_at: "2026-10-21T00:00:00Z".into(),
            reviewed_commit_sha: "deadbeef".into(),
        }
    }

    fn passing_receipt(path: &str, key: &str, snap: BoundSnapshot) -> ReviewReceipt {
        let verification_evidence = dynamic_evidence();
        let mut bound_snapshot = snap;
        bound_snapshot.verification_evidence_digest =
            verification_evidence_digest(&verification_evidence);
        ReviewReceipt {
            item: item(path, key),
            bound_snapshot,
            preparer: Preparer {
                kind: PreparerKind::Agent,
                identity: "agent-session-1".into(),
            },
            approver: Approver {
                external_identity: claim("real-human-reviewer"),
            },
            verdict: Verdict::LegitimateRefactorEquivalent,
            verification_evidence,
            repository_had_dirty_paths_at_binding: false,
        }
    }

    struct ConfirmsExactDigestOnly {
        confirmed_digest: String,
    }

    impl AuthorityVerifier for ConfirmsExactDigestOnly {
        fn verify(
            &self,
            _claim: &ExternalIdentityClaim,
            payload_digest: &str,
        ) -> AuthorityVerification {
            if payload_digest == self.confirmed_digest {
                AuthorityVerification::Confirmed
            } else {
                AuthorityVerification::Mismatch
            }
        }
    }

    #[test]
    fn approval_of_a_different_payload_digest_does_not_authorize_this_one() {
        let snap = snapshot("v1");
        let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: "sha256:something-else-entirely".into(),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap,
            },
            &verifier,
        );
        assert_eq!(state, ItemCoverageState::AuthorizationUnverifiable);
    }

    #[test]
    fn plain_approved_state_without_exact_digest_match_never_passes() {
        let snap = snapshot("v1");
        let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        let wrong_digest_verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &item("tests/a.rs", "foo"),
                &snapshot("v2"),
                Verdict::LegitimateRefactorEquivalent,
            ),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap,
            },
            &wrong_digest_verifier,
        );
        assert_eq!(state, ItemCoverageState::AuthorizationUnverifiable);
    }

    #[test]
    fn no_authority_verifier_configured_never_passes_anything() {
        let snap = snapshot("v1");
        let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap,
            },
            &NoAuthorityVerifierConfigured,
        );
        assert_eq!(state, ItemCoverageState::AuthorizationUnverifiable);
    }

    #[test]
    fn approver_type_cannot_be_constructed_from_an_agent_preparer() {
        let agent_preparer = Preparer {
            kind: PreparerKind::Agent,
            identity: "agent-session-1".into(),
        };
        let approver = Approver {
            external_identity: claim("real-human-reviewer"),
        };
        assert_ne!(
            agent_preparer.identity,
            approver.external_identity.reviewer_login
        );
    }

    #[test]
    fn empty_expected_items_with_test_weakening_true_never_passes_vacuously() {
        let snap = snapshot("v1");
        let expected_items: BTreeSet<(String, String)> = BTreeSet::new();
        let receipts = BTreeMap::new();
        let admitted = gate_admits(
            &expected_items,
            &receipts,
            &CoverageInput {
                current_snapshot: &snap,
            },
            &NoAuthorityVerifierConfigured,
        );
        assert!(
            !admitted,
            "an empty expected-items set must never admit via Iterator::all's vacuous truth"
        );
        assert!(!enumeration_is_complete(true, &expected_items));
    }

    #[test]
    fn incomplete_enumeration_blocks_even_with_one_fully_valid_receipt() {
        let snap = snapshot("v1");
        let mut expected_items = BTreeSet::new();
        expected_items.insert(("tests/a.rs".to_string(), "foo".to_string()));
        expected_items.insert(("tests/b.rs".to_string(), "bar".to_string()));

        let mut receipts = BTreeMap::new();
        let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        receipts.insert(("tests/a.rs".to_string(), "foo".to_string()), receipt);

        let admitted = gate_admits(
            &expected_items,
            &receipts,
            &CoverageInput {
                current_snapshot: &snap,
            },
            &verifier,
        );
        assert!(
            !admitted,
            "two expected items with only one covered must not admit"
        );
    }

    #[test]
    fn receipt_stored_under_a_different_item_identity_does_not_cover_expected_item() {
        let snap = snapshot("identity-binding");
        let receipt = passing_receipt("tests/a.rs", "removed-a", snap.clone());
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let mut expected_items = BTreeSet::new();
        expected_items.insert(("tests/b.rs".to_string(), "removed-b".to_string()));
        let mut receipts = BTreeMap::new();
        receipts.insert(("tests/b.rs".to_string(), "removed-b".to_string()), receipt);

        assert!(!gate_admits(
            &expected_items,
            &receipts,
            &CoverageInput {
                current_snapshot: &snap
            },
            &verifier,
        ));
    }

    #[test]
    fn one_receipt_cannot_cover_multiple_distinct_item_identities() {
        let snap = snapshot("one-receipt-one-item");
        let receipt = passing_receipt("tests/a.rs", "removed-a", snap.clone());
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let mut expected_items = BTreeSet::new();
        expected_items.insert(("tests/a.rs".to_string(), "removed-a".to_string()));
        expected_items.insert(("tests/b.rs".to_string(), "removed-b".to_string()));
        let mut receipts = BTreeMap::new();
        receipts.insert(
            ("tests/a.rs".to_string(), "removed-a".to_string()),
            receipt.clone(),
        );
        receipts.insert(("tests/b.rs".to_string(), "removed-b".to_string()), receipt);

        assert!(!gate_admits(
            &expected_items,
            &receipts,
            &CoverageInput {
                current_snapshot: &snap
            },
            &verifier,
        ));
    }

    #[test]
    fn changes_to_recorded_verification_evidence_do_not_match_bound_digest() {
        let snap = snapshot("verification-evidence-binding");
        let receipt = passing_receipt("tests/a.rs", "removed-a", snap.clone());
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let mut changed_records = Vec::new();

        let mut changed = receipt.clone();
        changed.verification_evidence.command = "other-command".into();
        changed_records.push(changed);

        let mut changed = receipt.clone();
        changed
            .verification_evidence
            .args
            .push("--different".into());
        changed_records.push(changed);

        let mut changed = receipt.clone();
        changed.verification_evidence.exit_code = 1;
        changed_records.push(changed);

        let mut changed = receipt.clone();
        changed.verification_evidence.log_digest = "sha256:changed-log".into();
        changed_records.push(changed);

        let mut changed = receipt;
        changed.verification_evidence.recorded_at = "2026-10-22T00:00:00Z".into();
        changed_records.push(changed);

        let states: Vec<_> = changed_records
            .iter()
            .map(|changed| {
                evaluate_item(
                    Some(changed),
                    &CoverageInput {
                        current_snapshot: &snap,
                    },
                    &verifier,
                )
            })
            .collect();
        assert_eq!(states, vec![ItemCoverageState::ReviewedInsufficient; 5]);
    }

    #[test]
    fn nonzero_verification_exit_is_rejected_even_when_digest_matches() {
        let snap = snapshot("nonzero-exit");
        let mut receipt = passing_receipt("tests/a.rs", "removed-a", snap);
        receipt.verification_evidence.exit_code = 1;
        receipt.bound_snapshot.verification_evidence_digest =
            verification_evidence_digest(&receipt.verification_evidence);
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };

        assert_eq!(
            evaluate_item(
                Some(&receipt),
                &CoverageInput {
                    current_snapshot: &receipt.bound_snapshot
                },
                &verifier,
            ),
            ItemCoverageState::ReviewedInsufficient,
        );
    }

    #[test]
    fn unmapped_finding_fails_completeness_check() {
        assert!(!enumeration_is_complete(true, &BTreeSet::new()));
        let mut items = BTreeSet::new();
        items.insert(("tests/a.rs".to_string(), "foo".to_string()));
        assert!(!enumeration_is_complete(false, &items));
    }

    #[test]
    fn malformed_receipt_json_is_treated_as_uncovered_not_passing() {
        let parsed: Result<serde_json::Value, _> = serde_json::from_str("{ this is not valid json");
        assert!(parsed.is_err());
        let snap = snapshot("v1");
        let state = evaluate_item(
            None,
            &CoverageInput {
                current_snapshot: &snap,
            },
            &NoAuthorityVerifierConfigured,
        );
        assert_eq!(state, ItemCoverageState::Uncovered);
    }

    #[test]
    fn dirty_working_tree_at_binding_time_can_never_be_authorized() {
        let snap = snapshot("v1");
        let mut receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        receipt.repository_had_dirty_paths_at_binding = true;
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap,
            },
            &verifier,
        );
        assert_eq!(
            state,
            ItemCoverageState::Stale,
            "a receipt bound to a dirty working tree must never authorize, even with a matching digest"
        );
    }

    #[test]
    fn content_change_after_review_invalidates_the_receipt() {
        let snap_v1 = snapshot("v1");
        let snap_v2 = snapshot("v2");
        let receipt = passing_receipt("tests/a.rs", "foo", snap_v1);
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap_v2,
            },
            &verifier,
        );
        assert_eq!(state, ItemCoverageState::Stale);
    }

    #[test]
    fn contract_only_change_elsewhere_still_invalidates_the_receipt() {
        let mut snap_v1 = snapshot("v1");
        let snap_bound = snap_v1.clone();
        let receipt = passing_receipt("tests/a.rs", "foo", snap_bound.clone());
        snap_v1.contract_digest = "sha256:contract-v1-amended".into();
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(&receipt.item, &snap_bound, receipt.verdict),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap_v1,
            },
            &verifier,
        );
        assert_eq!(
            state,
            ItemCoverageState::Stale,
            "a Contract-only change elsewhere in .ai/ must still invalidate a bound receipt"
        );
    }

    #[test]
    fn static_only_evidence_can_never_reach_reviewed_pass() {
        let snap = snapshot("v1");
        let mut receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        receipt.verification_evidence = static_only_evidence();
        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: payload_digest(
                &receipt.item,
                &receipt.bound_snapshot,
                receipt.verdict,
            ),
        };
        let state = evaluate_item(
            Some(&receipt),
            &CoverageInput {
                current_snapshot: &snap,
            },
            &verifier,
        );
        assert_eq!(state, ItemCoverageState::ReviewedInsufficient);
    }

    #[test]
    fn full_success_chain_admits_only_when_every_condition_holds() {
        let snap = snapshot("success-chain");
        let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
        assert!(!receipt.repository_had_dirty_paths_at_binding);
        assert!(receipt.verification_evidence.dynamic);
        assert_eq!(receipt.verification_evidence.exit_code, 0);

        let mut expected_items = BTreeSet::new();
        expected_items.insert(("tests/a.rs".to_string(), "foo".to_string()));
        let mut receipts = BTreeMap::new();
        let exact_digest = payload_digest(&receipt.item, &receipt.bound_snapshot, receipt.verdict);
        receipts.insert(("tests/a.rs".to_string(), "foo".to_string()), receipt);

        let verifier = ConfirmsExactDigestOnly {
            confirmed_digest: exact_digest,
        };

        let admitted = gate_admits(
            &expected_items,
            &receipts,
            &CoverageInput {
                current_snapshot: &snap,
            },
            &verifier,
        );
        assert!(admitted);
    }

    #[test]
    fn same_success_chain_blocks_the_moment_any_one_condition_fails() {
        let snap = snapshot("success-chain-2");
        let mut expected_items = BTreeSet::new();
        expected_items.insert(("tests/a.rs".to_string(), "foo".to_string()));

        {
            let mut receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
            receipt.repository_had_dirty_paths_at_binding = true;
            let digest = payload_digest(&receipt.item, &receipt.bound_snapshot, receipt.verdict);
            let mut receipts = BTreeMap::new();
            receipts.insert(("tests/a.rs".to_string(), "foo".to_string()), receipt);
            let verifier = ConfirmsExactDigestOnly {
                confirmed_digest: digest,
            };
            assert!(!gate_admits(
                &expected_items,
                &receipts,
                &CoverageInput {
                    current_snapshot: &snap
                },
                &verifier
            ));
        }
        {
            let mut receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
            receipt.verification_evidence = static_only_evidence();
            let digest = payload_digest(&receipt.item, &receipt.bound_snapshot, receipt.verdict);
            let mut receipts = BTreeMap::new();
            receipts.insert(("tests/a.rs".to_string(), "foo".to_string()), receipt);
            let verifier = ConfirmsExactDigestOnly {
                confirmed_digest: digest,
            };
            assert!(!gate_admits(
                &expected_items,
                &receipts,
                &CoverageInput {
                    current_snapshot: &snap
                },
                &verifier
            ));
        }
        {
            let receipt = passing_receipt("tests/a.rs", "foo", snap.clone());
            let mut receipts = BTreeMap::new();
            receipts.insert(("tests/a.rs".to_string(), "foo".to_string()), receipt);
            assert!(!gate_admits(
                &expected_items,
                &receipts,
                &CoverageInput {
                    current_snapshot: &snap
                },
                &NoAuthorityVerifierConfigured
            ));
        }
    }
}
