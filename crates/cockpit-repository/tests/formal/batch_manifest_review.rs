use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_manifest_review_rule.rs"]
mod rule;

use rule::{batch_manifest_review_route, capacity_roster_subject, exact_capacity_roster_observation, registered_publication_root};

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
    {
        parent_spend_decision!(enrolled, slot)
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
