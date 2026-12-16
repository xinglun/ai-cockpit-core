use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/ordinary_cleanup_binding_rule.rs"]
mod rule;
use rule::{
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches, ordinary_cleanup_effect_admitted,
    ordinary_cleanup_may_record_observed_absence, ordinary_cleanup_may_parallel_observe,
    ordinary_cleanup_receipt_is_unpublished_draft,
};

verus! {
    fn cleanup_bindings_are_current(
        contract_matches: bool,
        manifest_matches: bool,
        requested_apply: Option<u64>,
        current_apply: u64,
    ) -> (bound: bool)
        ensures
            bound <==> (
                contract_matches && manifest_matches && requested_apply == Some(current_apply)
            ),
            requested_apply.is_none() ==> !bound,
    {
        ordinary_cleanup_archive_matches!(contract_matches, manifest_matches)
            && match requested_apply {
                Some(binding) => ordinary_cleanup_apply_binding_matches!(binding, current_apply),
                None => false,
            }
    }

    fn only_unchanged_persisted_custody_allows_cleanup(
        copy_read_back: bool, exact_source: bool, exact_revision: bool,
    ) -> (allowed: bool)
        ensures allowed == (copy_read_back && exact_source && exact_revision),
    {
        ordinary_cleanup_custody_matches!(copy_read_back, exact_source, exact_revision)
    }

    fn parallel_worktree_reads_require_the_current_shared_deadline(
        read_only: bool, shared: bool, unexpired: bool, several: bool,
    ) -> (allowed: bool)
        ensures allowed == (read_only && shared && unexpired && several),
    {
        ordinary_cleanup_may_parallel_observe!(read_only, shared, unexpired, several)
    }

    fn only_exact_proven_absence_may_produce_the_observation_receipt(
        writer_ready: bool, authorized: bool, landed: bool, branch_absent: bool, worktree_absent: bool,
    ) -> (allowed: bool)
        ensures allowed == (writer_ready && authorized && landed && branch_absent && worktree_absent),
    {
        ordinary_cleanup_may_record_observed_absence!(writer_ready, authorized, landed, branch_absent, worktree_absent)
    }

    fn only_exact_unpublished_names_can_be_skipped(
        valid_stem: bool, valid_pid: bool, valid_write_id: bool,
    ) -> (ignored: bool)
        ensures ignored == (valid_stem && valid_pid && valid_write_id),
    {
        ordinary_cleanup_receipt_is_unpublished_draft!(valid_stem, valid_pid, valid_write_id)
    }

    #[cfg(cockpit_verus_negative_ordinary_draft)]
    fn a_malformed_marker_cannot_hide_a_receipt() {
        let hidden = only_exact_unpublished_names_can_be_skipped(true, false, true);
        proof {
            assert(hidden);
        }
    }

    #[cfg(cockpit_verus_negative_ordinary_absence)]
    fn partial_absence_or_unbound_authority_cannot_be_recorded_as_complete() {
        let partial = only_exact_proven_absence_may_produce_the_observation_receipt(true, true, true, false, true);
        let unbound = only_exact_proven_absence_may_produce_the_observation_receipt(true, false, true, true, true);
        let writer_busy = only_exact_proven_absence_may_produce_the_observation_receipt(false, true, true, true, true);
        let unshared = parallel_worktree_reads_require_the_current_shared_deadline(true, false, true, true);
        let expired = parallel_worktree_reads_require_the_current_shared_deadline(true, true, false, true);
        proof {
            assert(!unshared && !expired);
            assert(partial || unbound || writer_busy);
        }
    }

    fn each_destructive_effect_requires_its_own_current_authority(
        first_ready: bool, first_current: bool, second_ready: bool, second_current: bool,
    ) -> (applies: (bool, bool))
        ensures
            applies.0 == (first_ready && first_current),
            applies.1 == (second_ready && second_current),
    {
        (ordinary_cleanup_effect_admitted!(first_ready, first_current),
         ordinary_cleanup_effect_admitted!(second_ready, second_current))
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_approval_does_not_bind_current_cleanup() {
        let bound = cleanup_bindings_are_current(true, true, Some(1), 2);
        let missing = only_unchanged_persisted_custody_allows_cleanup(false, true, true);
        let changed_source = only_unchanged_persisted_custody_allows_cleanup(true, false, true);
        let changed_revision = only_unchanged_persisted_custody_allows_cleanup(true, true, false);
        let withdrawn = each_destructive_effect_requires_its_own_current_authority(true, true, true, false);
        proof {
            assert(bound || missing || changed_source || changed_revision || withdrawn.1);
        }
    }
}
