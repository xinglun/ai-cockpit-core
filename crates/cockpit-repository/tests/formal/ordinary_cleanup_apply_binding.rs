use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/ordinary_cleanup_binding_rule.rs"]
mod rule;
use rule::{
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches, ordinary_cleanup_effect_admitted,
    ordinary_cleanup_may_record_observed_absence, ordinary_cleanup_may_parallel_observe,
    ordinary_cleanup_decimal_scan, ordinary_cleanup_receipt_is_unpublished_draft,
};
#[path = "../../../cockpit-core/src/lower_hex_rule.rs"]
mod lower_hex_rule;
use lower_hex_rule::{lower_hex_byte, lower_hex_scan, lower_hex_width_scan};

verus! {
    fn cleanup_bindings_are_current(
        contract: u128, expected_contract: u128, manifest: u128, expected_manifest: u128,
        requested_apply: Option<u128>, current_apply: u128,
    ) -> (bound: bool)
        ensures
            bound <==> (
                contract == expected_contract && manifest == expected_manifest
                && requested_apply == Some(current_apply)
            ),
            requested_apply.is_none() ==> !bound,
    {
        ordinary_cleanup_archive_matches!(contract, expected_contract, manifest, expected_manifest)
            && match requested_apply {
                Some(binding) => ordinary_cleanup_apply_binding_matches!(binding, current_apply),
                None => false,
            }
    }

    fn only_unchanged_persisted_custody_allows_cleanup(
        readback: u128, expected_readback: u128,
        capture: Option<u128>, expected_capture: u128,
        revision: u128, expected_revision: u128,
    ) -> (allowed: bool)
        ensures allowed <==> (readback == expected_readback
            && capture == Some(expected_capture) && revision == expected_revision),
    {
        ordinary_cleanup_custody_matches!(readback, expected_readback, capture, expected_capture, revision, expected_revision)
    }

    fn parallel_worktree_reads_require_the_current_shared_deadline(
        read_only: bool, deadline: Option<u64>, now: u64, count: usize,
    ) -> (allowed: bool)
        ensures allowed <==> (read_only && match deadline {
            Some(current) => now < current && count >= 2,
            None => false,
        }),
    {
        ordinary_cleanup_may_parallel_observe!(read_only, deadline, now, count)
    }

    enum CleanupPresence { Present, Removed, Retained, Uncertain }

    fn only_exact_proven_absence_may_produce_the_observation_receipt(
        readiness: Result<(), u8>, authorization: Result<(), u8>, landed: Result<(), u8>,
        branch: CleanupPresence, worktree: CleanupPresence,
        binding_repository: u64, repository: u64, binding_item: u64, item: u64,
    ) -> (allowed: bool)
        ensures allowed <==> (
            matches!(readiness, Ok(())) && matches!(authorization, Ok(())) && matches!(landed, Ok(()))
            && matches!(branch, CleanupPresence::Removed) && matches!(worktree, CleanupPresence::Removed)
            && binding_repository == repository && binding_item == item
        ),
    {
        ordinary_cleanup_may_record_observed_absence!(
            readiness, authorization, landed, branch, worktree,
            binding_repository, repository, binding_item, item
        )
    }

    proof fn actual_cleanup_archive_and_custody_values_require_exact_binding(
        contract: u128, expected_contract: u128, manifest: u128, expected_manifest: u128,
        readback: u128, expected_readback: u128, capture: Option<u128>, expected_capture: u128,
        revision: u128, expected_revision: u128,
    ) {
        assert(ordinary_cleanup_archive_matches!(contract, expected_contract, manifest, expected_manifest)
            <==> (contract == expected_contract && manifest == expected_manifest));
        assert(ordinary_cleanup_custody_matches!(readback, expected_readback, capture, expected_capture, revision, expected_revision)
            <==> (readback == expected_readback && capture == Some(expected_capture) && revision == expected_revision));
    }

    spec fn minimum_draft_sequence_width(part: Seq<u8>) -> bool { part.len() >= 6 }
    spec fn draft_decimal(part: Seq<u8>) -> bool {
        part.len() > 0 && forall|i: int| 0 <= i < part.len() ==> b'0' <= #[trigger] part[i] <= b'9'
    }
    spec fn draft_lower_hex_digest(part: Seq<u8>) -> bool {
        part.len() == 64 && forall|i: int| 0 <= i < part.len() ==> (b'0' <= #[trigger] part[i] <= b'9' || b'a' <= part[i] <= b'f')
    }

    fn minimum_sequence_width(part: &[u8]) -> (valid: bool)
        ensures valid <==> minimum_draft_sequence_width(part@),
    {
        part.len() >= 6
    }

    fn decimal_component(part: &[u8]) -> (valid: bool)
        ensures valid <==> draft_decimal(part@),
    {
        ordinary_cleanup_decimal_scan!(verus_exec_expr, part, index, [
            invariant
                0 <= index <= part.len(),
                forall|i: int| 0 <= i < index ==> b'0' <= #[trigger] part@[i] <= b'9',
            decreases part.len() - index
        ])
    }

    fn ascii_hex(byte: u8) -> (ok: bool)
        ensures ok <==> (b'0' <= byte <= b'9' || b'a' <= byte <= b'f'),
    {
        lower_hex_byte!(byte)
    }

    fn all_lower_hex_from(bytes: &[u8], start: usize) -> (ok: bool)
        requires start <= bytes.len(),
        ensures ok <==> forall|i: int| start <= i < bytes@.len() ==>
            (b'0' <= #[trigger] bytes@[i] <= b'9' || b'a' <= bytes@[i] <= b'f'),
    {
        lower_hex_scan!(verus_exec_expr, bytes, start, index, [
            invariant start <= index <= bytes.len(),
                forall|i: int| start <= i < index ==>
                    (b'0' <= #[trigger] bytes@[i] <= b'9' || b'a' <= bytes@[i] <= b'f')
            decreases bytes.len() - index
        ])
    }

    fn digest_has_width(bytes: &[u8], widths: &[usize]) -> (ok: bool)
        requires widths@ =~= seq![64usize],
        ensures ok <==> draft_lower_hex_digest(bytes@),
    {
        lower_hex_width_scan!(verus_exec_expr, bytes, widths, index, [
            invariant index <= widths.len(), widths@ =~= seq![64usize],
                index > 0 ==> bytes.len() != 64
            decreases widths.len() - index
        ])
    }

    fn lower_hex_digest_component(part: &[u8]) -> (valid: bool)
        ensures valid <==> draft_lower_hex_digest(part@),
    {
        digest_has_width(part, &[64])
    }

    fn only_exact_unpublished_names_can_be_skipped(
        sequence: &[u8], digest: &[u8], pid: &[u8], write_id: &[u8],
    ) -> (ignored: bool)
        ensures ignored <==> (sequence@.len() >= 6 && draft_decimal(sequence@)
            && draft_lower_hex_digest(digest@) && draft_decimal(pid@) && draft_decimal(write_id@)),
    {
        ordinary_cleanup_receipt_is_unpublished_draft!(sequence, digest, pid, write_id,
            minimum_sequence_width, decimal_component, lower_hex_digest_component)
    }

    proof fn unpublished_cleanup_draft_components_follow_exact_decimal_and_hex_grammar(
        sequence: Seq<u8>, digest: Seq<u8>, pid: Seq<u8>, write_id: Seq<u8>,
    ) {
        let ignored = ordinary_cleanup_receipt_is_unpublished_draft!(sequence, digest, pid, write_id,
            minimum_draft_sequence_width, draft_decimal, draft_lower_hex_digest);
        assert(pid.len() == 0 || write_id.len() == 0 ==> !ignored);
        assert(digest.len() != 64 ==> !ignored);
    }

    #[cfg(cockpit_verus_negative_ordinary_draft_digit)]
    fn a_later_nondigit_can_hide_a_receipt() {
        let sequence = [b'0', b'0', b'0', b'0', b'0', b'1'];
        let malformed = [b'0', b'0', b'0', b'0', b'0', b':'];
        let digest = [b'a'; 64];
        let part = [b'1'];
        let exact = only_exact_unpublished_names_can_be_skipped(&sequence, &digest, &part, &part);
        let hidden = only_exact_unpublished_names_can_be_skipped(&malformed, &digest, &part, &part);
        proof {
            assert(exact);
            assert(malformed@[5] == b':');
            assert(!hidden);
            assert(hidden);
        }
    }

    #[cfg(cockpit_verus_negative_ordinary_draft)]
    fn a_malformed_marker_cannot_hide_a_receipt() {
        let sequence = [b'0', b'0', b'0', b'0', b'0', b'1'];
        let digest = [b'a'; 64];
        let malformed_pid: [u8; 0] = [];
        let write_id = [b'1'];
        let hidden = only_exact_unpublished_names_can_be_skipped(&sequence, &digest, &malformed_pid, &write_id);
        proof {
            assert(hidden);
        }
    }

    #[cfg(cockpit_verus_negative_ordinary_absence)]
    fn partial_absence_or_unbound_authority_cannot_be_recorded_as_complete() {
        let partial = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Ok(()), Ok(()), CleanupPresence::Present, CleanupPresence::Removed, 1, 1, 2, 2);
        let unbound = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Err(1), Ok(()), CleanupPresence::Removed, CleanupPresence::Removed, 1, 1, 2, 2);
        let writer_busy = only_exact_proven_absence_may_produce_the_observation_receipt(
            Err(1), Ok(()), Ok(()), CleanupPresence::Removed, CleanupPresence::Removed, 1, 1, 2, 2);
        let wrong_repository = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Ok(()), Ok(()), CleanupPresence::Removed, CleanupPresence::Removed, 1, 3, 2, 2);
        let wrong_item = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Ok(()), Ok(()), CleanupPresence::Removed, CleanupPresence::Removed, 1, 1, 2, 3);
        let not_landed = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Ok(()), Err(1), CleanupPresence::Removed, CleanupPresence::Removed, 1, 1, 2, 2);
        let uncertain = only_exact_proven_absence_may_produce_the_observation_receipt(
            Ok(()), Ok(()), Ok(()), CleanupPresence::Removed, CleanupPresence::Uncertain, 1, 1, 2, 2);
        let unshared = parallel_worktree_reads_require_the_current_shared_deadline(true, None, 1, 2);
        let expired = parallel_worktree_reads_require_the_current_shared_deadline(true, Some(1), 1, 2);
        proof {
            assert(!unshared && !expired);
            assert(!wrong_repository && !wrong_item && !not_landed && !uncertain);
            assert(partial || unbound || writer_busy);
        }
    }

    fn each_destructive_effect_requires_its_own_current_authority(
        first_ready: bool, first_current: Option<Result<(), u8>>,
        second_ready: bool, second_current: Option<Result<(), u8>>,
    ) -> (applies: (bool, bool))
        ensures
            applies.0 <==> (first_ready && matches!(first_current, Some(Ok(())))),
            applies.1 <==> (second_ready && matches!(second_current, Some(Ok(())))),
    {
        (ordinary_cleanup_effect_admitted!(first_ready, first_current),
         ordinary_cleanup_effect_admitted!(second_ready, second_current))
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_approval_does_not_bind_current_cleanup() {
        let bound = cleanup_bindings_are_current(3, 3, 4, 4, Some(1), 2);
        let wrong_contract = cleanup_bindings_are_current(3, 5, 4, 4, Some(2), 2);
        let wrong_manifest = cleanup_bindings_are_current(3, 3, 4, 5, Some(2), 2);
        let missing = only_unchanged_persisted_custody_allows_cleanup(1, 2, Some(3), 3, 4, 4);
        let changed_source = only_unchanged_persisted_custody_allows_cleanup(1, 1, Some(2), 3, 4, 4);
        let changed_revision = only_unchanged_persisted_custody_allows_cleanup(1, 1, Some(3), 3, 4, 5);
        let withdrawn = each_destructive_effect_requires_its_own_current_authority(
            true, Some(Ok(())), true, Some(Err(1)));
        proof {
            assert(!wrong_contract && !wrong_manifest && withdrawn.0);
            assert(bound || missing || changed_source || changed_revision || withdrawn.1);
        }
    }
}
