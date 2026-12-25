use vstd::prelude::*;

#[path = "../../src/archived_reopen/artifact_handoff_rule.rs"]
mod artifact_handoff_rule;
use artifact_handoff_rule::{historical_artifact_reusable, historical_artifact_subject_matches, historical_artifact_operation_matches, historical_artifact_custody_digests_match, historical_artifact_restored_content_matches, historical_artifact_unique_match, historical_artifact_slot_matches, historical_artifact_unique_predecessor_count, historical_finish_projection_matches, historical_reopen_operation_matches, historical_finish_snapshot_slots};

verus! {
    proof fn exact_historical_custody_requires_all_independent_bindings(
        same_work_item: bool,
        same_operation: bool,
        same_content: bool,
    ) {
        let historical = historical_artifact_reusable!(same_work_item, same_operation, same_content);
        if historical {
            assert(same_work_item && same_operation && same_content);
        }
        if same_work_item && same_operation && same_content {
            assert(historical);
        }
    }

    proof fn historical_artifact_binds_actual_subject_operation_and_custody_content(
        wi: u128, expected_wi: u128, repo: u128, expected_repo: u128,
        operation: u128, expected_operation: u128, content: u128, expected_content: u128,
        receipt: u128, expected_receipt: u128, manifest: u128, expected_manifest: u128,
        manifest_digest: u128, archive_digest: u128, original: u128,
        restored: u128, expected_restored: u128, transformed: u128, expected: u128,
    ) {
        let subject = historical_artifact_subject_matches!(wi, expected_wi, repo, expected_repo);
        let op = historical_artifact_operation_matches!(operation, expected_operation);
        assert(historical_artifact_reusable!(subject, op, content, expected_content)
            <==> (wi == expected_wi && repo == expected_repo && operation == expected_operation && content == expected_content));
        assert(historical_artifact_custody_digests_match!(receipt, expected_receipt, manifest, expected_manifest)
            <==> (receipt == expected_receipt && manifest == expected_manifest));
        assert(historical_artifact_restored_content_matches!(manifest_digest, archive_digest, original, restored, expected_restored, transformed, expected)
            <==> (manifest_digest == original && archive_digest == original && restored == expected_restored && transformed == expected));
    }

    proof fn historical_reopen_operation_requires_every_exact_actor_time_and_retry_reason_value(
        decision: u128, expected_decision: u128, history: u128, expected_history: u128,
        runtime_digest: u128, expected_runtime_digest: u128, runtime_version: u128, expected_runtime_version: u128,
        actor: u128, expected_actor: u128, authority: u128, expected_authority: u128,
        decided_at: u128, expected_decided_at: u128, reason: u128, expected_reason: u128, state: u128, expected_state: u128,
    ) {
        assert(historical_reopen_operation_matches!(decision, expected_decision, history, expected_history,
            runtime_digest, expected_runtime_digest, runtime_version, expected_runtime_version,
            actor, expected_actor, authority, expected_authority, decided_at, expected_decided_at,
            reason, expected_reason, state, expected_state)
                <==> (decision == expected_decision && history == expected_history && runtime_digest == expected_runtime_digest
                    && runtime_version == expected_runtime_version && actor == expected_actor && authority == expected_authority
                    && decided_at == expected_decided_at && reason == expected_reason && state == expected_state));
    }

    fn historical_receipt_link_returns_only_the_unique_canonical_match<T>(
        first: Option<T>, second: Option<T>,
    ) -> (unique: Option<T>)
        ensures
            unique.is_some() <==> first.is_some() && second.is_none(),
            unique.is_some() ==> unique == first,
    {
        historical_artifact_unique_match!(first, second)
    }

    proof fn historical_artifact_slot_and_finish_predecessor_must_be_exact_and_unique(
        duplicate: Option<u128>, path: u128, expected_path: u128,
        binding: u128, expected_binding: u128, json: Option<u128>, expected_json: u128,
        markdown: Option<u128>, expected_markdown: u128, outcome: Option<u128>, expected_outcome: u128,
        exact_predecessor_count: usize,
    ) {
        assert(historical_artifact_slot_matches!(duplicate, path, expected_path) <==> (duplicate.is_none() && path == expected_path));
        assert(historical_finish_projection_matches!(binding, expected_binding, json, expected_json, markdown, expected_markdown, outcome, expected_outcome)
            <==> (binding == expected_binding && json == Some(expected_json) && markdown == Some(expected_markdown) && outcome == Some(expected_outcome)));
        assert(historical_artifact_unique_predecessor_count!(exact_predecessor_count) <==> (exact_predecessor_count == 1));
    }

    type HistoricalPath = Seq<u8>;
    type HistoricalBytes = Seq<u8>;
    type SnapshotSlot = Option<(HistoricalPath, Option<HistoricalBytes>)>;
    type ExpectedPaths = (HistoricalPath, HistoricalPath, HistoricalPath, HistoricalPath);
    type HistoricalPayloads = (HistoricalBytes, HistoricalBytes, HistoricalBytes, HistoricalBytes);

    spec fn same_path(left: HistoricalPath, right: HistoricalPath) -> bool { left == right }

    spec fn four_distinct_paths(paths: ExpectedPaths) -> bool {
        paths.0 != paths.1 && paths.0 != paths.2 && paths.0 != paths.3
            && paths.1 != paths.2 && paths.1 != paths.3 && paths.2 != paths.3
    }

    proof fn historical_finish_snapshot_requires_exactly_four_distinct_named_payloads(
        count: usize, first: SnapshotSlot, second: SnapshotSlot, third: SnapshotSlot,
        fourth: SnapshotSlot, expected: ExpectedPaths,
    ) -> (payloads: Option<HistoricalPayloads>)
        ensures payloads == if count == 4 && four_distinct_paths(expected) {
            match (first, second, third, fourth) {
                (Some((report, Some(a))), Some((markdown, Some(b))), Some((outcome, Some(c))), Some((events, Some(d)))) =>
                    if report == expected.0 && markdown == expected.1 && outcome == expected.2 && events == expected.3 {
                        Some((a,b,c,d))
                    } else { None },
                _ => None,
            }
        } else { None },
    {
        historical_finish_snapshot_slots!(count, first, second, third, fourth, expected, same_path)
    }

    #[cfg(cockpit_verus_negative_handoff_snapshot_roster)]
    proof fn duplicate_or_extra_snapshot_slot_cannot_bind_historical_finish() {
        let report = seq![b'r'];
        let markdown = seq![b'm'];
        let outcome = seq![b'o'];
        let events = seq![b'e'];
        let payload = Some(seq![1u8]);
        let expected = (report, markdown, outcome, events);
        let duplicate = historical_finish_snapshot_requires_exactly_four_distinct_named_payloads(
            4, Some((report,payload)), Some((report,payload)), Some((outcome,payload)), Some((events,payload)), expected,
        );
        let extra = historical_finish_snapshot_requires_exactly_four_distinct_named_payloads(
            5, Some((report,payload)), Some((markdown,payload)), Some((outcome,payload)), Some((events,payload)), expected,
        );
        let missing = historical_finish_snapshot_requires_exactly_four_distinct_named_payloads(
            4, Some((report,payload)), Some((markdown,payload)), Some((outcome,None)), Some((events,payload)), expected,
        );
        assert(duplicate.is_some() || extra.is_some() || missing.is_some());
    }

    #[cfg(cockpit_verus_negative)]
    proof fn historical_packet_with_wrong_operation_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(true, false, true);
        assert(allowed);
    }

    #[cfg(cockpit_verus_negative_handoff_content)]
    proof fn changed_historical_packet_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(true, true, false);
        assert(allowed);
    }

    #[cfg(cockpit_verus_negative_handoff_subject)]
    proof fn different_work_item_packet_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(false, true, true);
        assert(allowed);
    }
}
