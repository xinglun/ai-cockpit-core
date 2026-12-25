use vstd::prelude::*;

#[path = "../../src/lifecycle/cross_checkout_source_binding_rule.rs"]
mod rule;
use rule::{current_closeout_source_binding, historical_diagnostic_is_compared};

verus! {
    fn closeout_source_binding_at_publication(
        work_item_matches: bool,
        source_repository_matches: bool,
        destination_repository_matches: bool,
        source_snapshot_matches: bool,
        contract_matches: bool,
        file_bytes_match: bool,
        provider_facts_match: bool,
    ) -> (current: bool)
        ensures
            current <==> (
                work_item_matches && source_repository_matches &&
                destination_repository_matches && source_snapshot_matches &&
                contract_matches && file_bytes_match && provider_facts_match
            ),
            !file_bytes_match || !provider_facts_match ==> !current,
    {
        current_closeout_source_binding!(
            work_item_matches,
            source_repository_matches,
            destination_repository_matches,
            source_snapshot_matches,
            contract_matches,
            file_bytes_match,
            provider_facts_match
        )
    }

    fn historical_diagnostic_comparison_keeps_every_nonlocal_diagnostic(
        exact_local_archive_observation: bool,
    ) -> (compared: bool)
        ensures
            exact_local_archive_observation ==> !compared,
            !exact_local_archive_observation ==> compared,
    {
        historical_diagnostic_is_compared!(exact_local_archive_observation)
    }


    ghost struct CloseoutBindingObservation {
        work_item_id: u64,
        source_repository_id: u64,
        destination_repository_id: u64,
        source_snapshot_digest: u64,
        contract_digest: u64,
        files: Seq<(u64, Seq<u8>)>,
        provider_facts: u64,
    }

    spec fn exact_closeout_files(left: Seq<(u64, Seq<u8>)>, right: Seq<(u64, Seq<u8>)>) -> bool {
        left =~= right
    }

    proof fn typed_closeout_source_binding_requires_exact_observed_file_sequence(
        original: CloseoutBindingObservation, refreshed: CloseoutBindingObservation,
    )
        ensures
            current_closeout_source_binding!(
                original => refreshed, left, right => exact_closeout_files(left.files, right.files)
            ) == (original.work_item_id == refreshed.work_item_id
                && original.source_repository_id == refreshed.source_repository_id
                && original.destination_repository_id == refreshed.destination_repository_id
                && original.source_snapshot_digest == refreshed.source_snapshot_digest
                && original.contract_digest == refreshed.contract_digest
                && exact_closeout_files(original.files, refreshed.files)
                && original.provider_facts == refreshed.provider_facts),
    {}

    #[cfg(cockpit_closeout_projection_negative)]
    fn nonlocal_diagnostic_cannot_be_discarded() {
        let compared = historical_diagnostic_comparison_keeps_every_nonlocal_diagnostic(false);
        proof {
            assert(!compared);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_provider_cannot_publish_recovered_close() {
        let current = closeout_source_binding_at_publication(
            true, true, true, true, true, true, false
        );
        proof {
            assert(current);
        }
    }
}
