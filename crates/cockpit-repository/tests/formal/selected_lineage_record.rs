use vstd::prelude::*;

#[path = "../../src/lifecycle/selected_lineage_record_rule.rs"]
mod rule;

use rule::{
    RecordRoute, RecordState, RecordTarget, selected_lineage_record_route,
    selected_lineage_record_state,
};

verus! {
    #[verifier::external_type_specification]
    struct ExRecordState(RecordState);

    #[verifier::external_type_specification]
    struct ExRecordTarget(RecordTarget);

    #[verifier::external_type_specification]
    struct ExRecordRoute(RecordRoute);

    spec fn same_record<T>(existing: T, desired: T) -> bool { existing == desired }

    proof fn record_route<T, E>(
        observed: Result<Option<T>, E>, desired: T, target: RecordTarget,
    ) -> (route: RecordRoute)
        ensures
            matches!(route, RecordRoute::Install) <==> observed == Ok(None),
            matches!(route, RecordRoute::Replay) <==> observed == Ok(Some(desired)),
            matches!(route, RecordRoute::Alternate) <==> (
                matches!(target, RecordTarget::CanonicalChoice)
                    && match observed { Ok(Some(existing)) => existing != desired, _ => false }
            ),
            matches!(route, RecordRoute::Refuse) <==> (
                observed is Err || (matches!(target, RecordTarget::SelectedDestination)
                    && match observed { Ok(Some(existing)) => existing != desired, _ => false })
            ),
    {
        let state = selected_lineage_record_state!(observed, existing => same_record(existing, desired));
        selected_lineage_record_route!(state, target)
    }

    proof fn existing_selected_lineage_is_never_replaced_by_the_record_route() {
        let desired = seq![8u8, 9u8];
        let foreign = seq![8u8, 10u8];
        let first = record_route(Ok::<Option<Seq<u8>>,u8>(None), desired, RecordTarget::CanonicalChoice);
        let exact = record_route(Ok::<Option<Seq<u8>>,u8>(Some(desired)), desired, RecordTarget::CanonicalChoice);
        let different = record_route(Ok::<Option<Seq<u8>>,u8>(Some(foreign)), desired, RecordTarget::CanonicalChoice);
        let unknown = record_route(Err(1u8), desired, RecordTarget::CanonicalChoice);
        let alternative = record_route(Ok::<Option<Seq<u8>>,u8>(None), desired, RecordTarget::SelectedDestination);
        let alternate_exact = record_route(Ok::<Option<Seq<u8>>,u8>(Some(desired)), desired, RecordTarget::SelectedDestination);
        let alternate_foreign = record_route(Ok::<Option<Seq<u8>>,u8>(Some(foreign)), desired, RecordTarget::SelectedDestination);
        let alternate_unknown = record_route(Err(1u8), desired, RecordTarget::SelectedDestination);
        assert(matches!(first, RecordRoute::Install));
        assert(matches!(exact, RecordRoute::Replay));
        assert(matches!(different, RecordRoute::Alternate));
        assert(matches!(unknown, RecordRoute::Refuse));
        assert(matches!(alternative, RecordRoute::Install));
        assert(matches!(alternate_exact, RecordRoute::Replay));
        assert(matches!(alternate_foreign, RecordRoute::Refuse));
        assert(matches!(alternate_unknown, RecordRoute::Refuse));
    }

    proof fn selected_lineage_whole_record_requires_two_exact_destination_observations<T, E>(
        canonical: Result<Option<T>, E>, destination: Result<Option<T>, E>, desired: T,
    ) -> (routes: (RecordRoute, Option<RecordRoute>))
        ensures
            matches!(routes.0, RecordRoute::Install) <==> canonical == Ok(None),
            matches!(routes.0, RecordRoute::Replay) <==> canonical == Ok(Some(desired)),
            matches!(routes.0, RecordRoute::Alternate) <==> (
                match canonical { Ok(Some(existing)) => existing != desired, _ => false }
            ),
            matches!(routes.0, RecordRoute::Refuse) <==> canonical is Err,
            routes.1.is_some() <==> (matches!(routes.0, RecordRoute::Install) || matches!(routes.0, RecordRoute::Alternate)),
            matches!(routes.1, Some(RecordRoute::Install)) <==> (
                (matches!(routes.0, RecordRoute::Install) || matches!(routes.0, RecordRoute::Alternate)) && destination == Ok(None)
            ),
            matches!(routes.1, Some(RecordRoute::Replay)) <==> (
                (matches!(routes.0, RecordRoute::Install) || matches!(routes.0, RecordRoute::Alternate)) && destination == Ok(Some(desired))
            ),
            matches!(routes.1, Some(RecordRoute::Refuse)) <==> (
                (matches!(routes.0, RecordRoute::Install) || matches!(routes.0, RecordRoute::Alternate))
                    && (destination is Err || match destination { Ok(Some(existing)) => existing != desired, _ => false })
            ),
            !matches!(routes.1, Some(RecordRoute::Alternate)),
    {
        let canonical_route = record_route(canonical, desired, RecordTarget::CanonicalChoice);
        let destination_route = match canonical_route {
            RecordRoute::Install | RecordRoute::Alternate =>
                Some(record_route(destination, desired, RecordTarget::SelectedDestination)),
            RecordRoute::Replay | RecordRoute::Refuse => None,
        };
        (canonical_route, destination_route)
    }

    #[cfg(cockpit_verus_negative_selected_foreign_destination)]
    proof fn foreign_or_unusable_selected_destination_cannot_be_replaced() {
        let desired = seq![1u8, 2u8, 3u8];
        let foreign = seq![1u8, 2u8, 9u8];
        let canonical = Ok::<Option<Seq<u8>>,u8>(Some(foreign));
        let foreign_route = selected_lineage_whole_record_requires_two_exact_destination_observations(
            canonical, Ok(Some(foreign)), desired,
        );
        let unusable_route = selected_lineage_whole_record_requires_two_exact_destination_observations(
            canonical, Err(1u8), desired,
        );
        assert(matches!(foreign_route.1, Some(RecordRoute::Install)) || matches!(unusable_route.1, Some(RecordRoute::Install)));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn distinct_selected_lineage_can_target_the_existing_canonical_record() {
        let route = record_route(Ok::<Option<Seq<u8>>,u8>(Some(seq![1u8, 7u8])), seq![1u8, 8u8], RecordTarget::CanonicalChoice);
        let different = (
            matches!(route, RecordRoute::Install),
            matches!(route, RecordRoute::Replay),
        );
        assert(different.0);
    }
}

fn main() {}
