use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_manifest_review_rule.rs"]
mod rule;

use rule::{exact_batch_manifest_fields, exact_batch_review_fields, batch_manifest_review_route, capacity_roster_subject, exact_capacity_roster_observation, registered_publication_root};

#[path = "../../../cockpit-core/src/governance/parent_effect_budget/rule.rs"]
mod parent_spend;
use parent_spend::parent_spend_decision;

verus! {
    fn classify_batch_manifest_review(
        prior: Option<u64>,
        same_manifest: bool,
        same_review: bool,
        same_version: bool,
        same_runtime: bool,
    ) -> (result: (bool, Option<u64>))
        ensures
            result.0 == prior.is_none(),
            result.1 == (if same_manifest && same_review && same_version && same_runtime {
                prior
            } else {
                None
            }),
    {
        batch_manifest_review_route!(prior, _stored => same_manifest, same_review, same_version, same_runtime)
    }

    fn only_the_exact_stored_review_replays() {
        let first = classify_batch_manifest_review(None, false, false, false, false);
        let replay = classify_batch_manifest_review(Some(13), true, true, true, true);
        let changed_manifest = classify_batch_manifest_review(Some(13), false, true, true, true);
        let changed_review = classify_batch_manifest_review(Some(13), true, false, true, true);
        let changed_version = classify_batch_manifest_review(Some(13), true, true, false, true);
        let changed_runtime = classify_batch_manifest_review(Some(13), true, true, true, false);
        proof {
            assert(first.0 && !replay.0 && replay.1 == Some(13));
            assert(changed_manifest == (false, None) && changed_review == (false, None));
            assert(changed_version == (false, None) && changed_runtime == (false, None));
        }
    }

    fn registered_roots_cannot_fall_back(
        observed: Option<Option<u64>>, primary: u64,
    ) -> (selected: Option<u64>)
        ensures
            observed.is_none() ==> selected == Some(primary),
            observed == Some(None) ==> selected.is_none(),
            forall|root: u64| observed == Some(Some(root)) ==> selected == Some(root),
    {
        registered_publication_root!(observed, primary)
    }

    #[cfg(cockpit_verus_negative_registered_publication)]
    fn missing_registered_member_cannot_use_primary() {
        let selected = registered_roots_cannot_fall_back(Some(None), 7);
        proof { assert(selected == Some(7)); }
    }

    struct CapacityObservation {
        repository: u64, origin: u64, endpoint: u64, reference: u64, initial_tip: u64, rule_bytes: u64,
    }

    fn exact_capacity(observed: &CapacityObservation, original: &CapacityObservation) -> (matched: bool)
        ensures matched <==> observed.repository == original.repository && observed.origin == original.origin
            && observed.endpoint == original.endpoint && observed.reference == original.reference
            && observed.initial_tip == original.initial_tip && observed.rule_bytes == original.rule_bytes,
            observed.repository == original.repository && observed.origin == original.origin
                ==> capacity_roster_subject!(observed.repository, observed.origin)
                    == capacity_roster_subject!(original.repository, original.origin),
            (capacity_roster_subject!(observed.repository, observed.origin)
                == capacity_roster_subject!(original.repository, original.origin))
                <==> (observed.repository == original.repository && observed.origin == original.origin),
    {
        exact_capacity_roster_observation!(observed, original)
    }

    #[cfg(cockpit_verus_negative_capacity_alias)]
    fn changed_target_does_not_reauthorize_existing_origin() {
        let a = CapacityObservation { repository: 1, origin: 2, endpoint: 3, reference: 4, initial_tip: 5, rule_bytes: 6 };
        let b = CapacityObservation { repository: 1, origin: 2, endpoint: 3, reference: 7, initial_tip: 5, rule_bytes: 6 };
        let matched = exact_capacity(&a, &b);
        proof { assert(matched); }
    }

    enum ParentSlotFact { InstalledHere, ExactExisting, OtherOperation, Unknown }
    enum ParentSpendDecision { InvokeOnce, ObserveOnly, Exhausted, Unavailable, NotEnrolled }

    fn claimed_parent_only_invokes_new_exact_debit(enrolled: bool, slot: ParentSlotFact)
        -> (route: ParentSpendDecision)
        ensures (route == ParentSpendDecision::InvokeOnce)
            <==> enrolled && slot == ParentSlotFact::InstalledHere,
        enrolled && slot == ParentSlotFact::OtherOperation
            ==> route == ParentSpendDecision::Exhausted,
        enrolled && slot == ParentSlotFact::ExactExisting
            ==> route == ParentSpendDecision::ObserveOnly,
        (route == ParentSpendDecision::ObserveOnly)
            <==> (enrolled && slot == ParentSlotFact::ExactExisting),
        (route == ParentSpendDecision::Exhausted)
            <==> (enrolled && slot == ParentSlotFact::OtherOperation),
        (route == ParentSpendDecision::Unavailable)
            <==> (enrolled && slot == ParentSlotFact::Unknown),
        (route == ParentSpendDecision::NotEnrolled) <==> !enrolled,
    {
        parent_spend_decision!(enrolled, slot)
    }

    ghost struct ManifestMember {
        work_item_id: Seq<char>,
        contract_digest: Seq<char>,
        snapshot_digest: Seq<char>,
        scope_digest: Seq<char>,
        parent_grant_id: Seq<char>,
        actor: Seq<char>,
        authority_source: Seq<char>,
        expires_at: Seq<char>,
        actions: Seq<Seq<char>>,
        public_target: Option<(Seq<char>, Seq<char>, Seq<char>)>,
        start_quota: u32,
        retry_budget_by_check: Map<Seq<char>, u8>,
    }

    ghost struct TaskAuthorizationBatchManifest {
        schema_version: u32,
        repository_id: Seq<char>,
        members: Seq<ManifestMember>,
        manifest_digest: Seq<char>,
    }

    enum TaskAuthorizationBatchDecision { ConfirmReview, Reject }

    ghost struct TaskAuthorizationBatchReview {
        schema_version: u32,
        repository_id: Seq<char>,
        manifest_digest: Seq<char>,
        decision: TaskAuthorizationBatchDecision,
        reviewer_actor: Seq<char>,
        authority_source: Seq<char>,
        recorded_at: Seq<char>,
        reason: Seq<char>,
    }

    ghost struct StoredReceipt {
        manifest: TaskAuthorizationBatchManifest,
        review: TaskAuthorizationBatchReview,
        runtime_version: Seq<char>,
        runtime_digest: Seq<char>,
        recorded_receipt: Seq<char>,
    }

    spec fn exact_value<T>(left: &T, right: &T) -> bool { *left == *right }

    spec fn manifest_equal(left: &TaskAuthorizationBatchManifest, right: &TaskAuthorizationBatchManifest) -> bool {
        exact_batch_manifest_fields!(left, right, exact_value)
    }

    spec fn review_equal(left: &TaskAuthorizationBatchReview, right: &TaskAuthorizationBatchReview) -> bool {
        exact_batch_review_fields!(left, right, exact_value)
    }

    proof fn actual_manifest_equality_is_complete(
        left: TaskAuthorizationBatchManifest, right: TaskAuthorizationBatchManifest,
    )
        ensures manifest_equal(&left, &right) <==> left == right,
    {
    }

    proof fn actual_review_equality_is_complete(
        left: TaskAuthorizationBatchReview, right: TaskAuthorizationBatchReview,
    )
        ensures review_equal(&left, &right) <==> left == right,
    {
    }

    proof fn stored_typed_review_replays_only_exact_manifest_review_and_runtime(
        prior: Option<StoredReceipt>, candidate: StoredReceipt,
    ) {
        let result = batch_manifest_review_route!(prior => candidate, manifest_equal, review_equal, exact_value);
        match prior {
            None => assert(result == (true, None)),
            Some(stored) => {
                assert(!result.0);
                actual_manifest_equality_is_complete(stored.manifest, candidate.manifest);
                actual_review_equality_is_complete(stored.review, candidate.review);
                assert(result.1.is_some() <==> (
                    stored.manifest == candidate.manifest
                    && stored.review == candidate.review
                    && stored.runtime_version == candidate.runtime_version
                    && stored.runtime_digest == candidate.runtime_digest));
                if result.1.is_some() {
                    assert(result.1.unwrap() == stored);
                }
            },
        }
    }

    #[cfg(cockpit_verus_negative_typed_review_mismatch)]
    proof fn a_typed_review_reason_change_cannot_replay_the_original_receipt() {
        let member = ManifestMember {
            work_item_id: seq!['W','I','-','1'],
            contract_digest: seq!['c'], snapshot_digest: seq!['s'], scope_digest: seq!['p'],
            parent_grant_id: seq!['g'], actor: seq!['a'], authority_source: seq!['h'],
            expires_at: seq!['2','0','9','9'], actions: seq![seq!['s','t','a','r','t']],
            public_target: None, start_quota: 1, retry_budget_by_check: Map::empty(),
        };
        let manifest = TaskAuthorizationBatchManifest {
            schema_version: 1, repository_id: seq!['r'], members: seq![member],
            manifest_digest: seq!['m'],
        };
        let original_review = TaskAuthorizationBatchReview {
            schema_version: 1, repository_id: seq!['r'], manifest_digest: seq!['m'],
            decision: TaskAuthorizationBatchDecision::ConfirmReview,
            reviewer_actor: seq!['h'], authority_source: seq!['s'],
            recorded_at: seq!['t'], reason: seq!['o','l','d'],
        };
        let different_review = TaskAuthorizationBatchReview {
            reason: seq!['n','e','w'], ..original_review
        };
        let stored = StoredReceipt {
            manifest, review: original_review, runtime_version: seq!['2','.','0','.','1'],
            runtime_digest: seq!['r','t'], recorded_receipt: seq!['s','t','o','r','e','d'],
        };
        let candidate = StoredReceipt { review: different_review, ..stored };
        let result = batch_manifest_review_route!(Some(stored) => candidate, manifest_equal, review_equal, exact_value);
        assert(result.1.is_some());
    }

    #[cfg(cockpit_verus_negative)]
    fn a_different_review_cannot_replay() {
        let changed = classify_batch_manifest_review(Some(13), true, false, true, true);
        proof {
            assert(changed.1 == Some(13));
        }
    }
}

fn main() {}
