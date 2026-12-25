use vstd::prelude::*;

#[path = "../../src/coordination_impact_binding_rule.rs"]
mod rule;

use rule::may_record_bound_impact;

verus! {
    spec fn exact_impact_identity<T>(left: &T, right: &T) -> bool {
        *left == *right
    }

    ghost struct ReportedImpactObservation {
        work_item_id: Seq<u8>,
        repository_id: Seq<u8>,
        generation: u64,
        evidence_digests: Map<Seq<u8>, Seq<u8>>,
    }

    ghost struct ImpactRegistrationObservation {
        work_item_id: Seq<u8>,
        repository_id: Seq<u8>,
        generation: u64,
    }

    spec fn exact_impact_digest_map(supplied: Map<Seq<u8>, Seq<u8>>, observed: Map<Seq<u8>, Seq<u8>>) -> bool {
        supplied =~= observed
    }

    proof fn admit_reported_impact(
        event: ReportedImpactObservation, registration: ImpactRegistrationObservation,
        observed: Map<Seq<u8>, Seq<u8>>,
    ) -> (admitted: bool)
        ensures
            admitted <==> (event.work_item_id == registration.work_item_id
                && event.repository_id == registration.repository_id
                && event.generation == registration.generation
                && (event.evidence_digests.dom().is_empty()
                    || exact_impact_digest_map(event.evidence_digests, observed))),
            admitted ==> event.work_item_id == registration.work_item_id
                && event.repository_id == registration.repository_id
                && event.generation == registration.generation,
            admitted && !event.evidence_digests.dom().is_empty()
                ==> exact_impact_digest_map(event.evidence_digests, observed),
    {
        may_record_bound_impact!(
            event, registration => observed, exact_impact_identity,
            source, digests => source.evidence_digests.dom().is_empty(),
            exact_impact_digest_map(source.evidence_digests, digests)
        )
    }

    proof fn typed_impact_requires_exact_provider_subject_and_supplied_digest_map(
        event: ReportedImpactObservation, registration: ImpactRegistrationObservation,
        observed: Map<Seq<u8>, Seq<u8>>,
    ) {
        let admitted = admit_reported_impact(event, registration, observed);
        if admitted && !event.evidence_digests.dom().is_empty() {
            assert(event.evidence_digests.dom() =~= observed.dom());
            assert forall|path: Seq<u8>| event.evidence_digests.dom().contains(path)
                implies #[trigger] event.evidence_digests[path] == observed[path] by {};
        }
    }

    #[cfg(cockpit_verus_negative_impact_work_item)]
    proof fn substituted_provider_cannot_report_impact_for_another_work_item() {
        let event = ReportedImpactObservation {
            work_item_id: seq![1u8], repository_id: seq![7u8], generation: 3,
            evidence_digests: Map::empty(),
        };
        let registration = ImpactRegistrationObservation {
            work_item_id: seq![2u8], repository_id: seq![7u8], generation: 3,
        };
        let admitted = admit_reported_impact(event, registration, Map::empty());
        assert(admitted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn stale_provider_cannot_report_even_with_matching_evidence() {
        let digests = Map::empty().insert(seq![1u8], seq![2u8]);
        let event = ReportedImpactObservation {
            work_item_id: seq![1u8], repository_id: seq![7u8], generation: 2,
            evidence_digests: digests,
        };
        let registration = ImpactRegistrationObservation {
            work_item_id: seq![1u8], repository_id: seq![7u8], generation: 3,
        };
        let admitted = admit_reported_impact(event, registration, digests);
        assert(admitted);
    }

    #[cfg(cockpit_verus_negative_impact_digest_map)]
    proof fn a_supplied_nonempty_different_path_digest_map_must_not_be_admitted(
        event: ReportedImpactObservation, registration: ImpactRegistrationObservation,
        observed: Map<Seq<u8>, Seq<u8>>,
    ) {
        if !event.evidence_digests.dom().is_empty()
            && !exact_impact_digest_map(event.evidence_digests, observed)
        {
            let admitted = admit_reported_impact(event, registration, observed);
            assert(admitted);
        }
    }
}

fn main() {}
