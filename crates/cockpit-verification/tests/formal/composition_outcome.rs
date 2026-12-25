use vstd::prelude::*;

#[allow(unused_macros)]

#[path = "../../src/composition_outcome_rule.rs"]
mod rule;

use rule::{in_progress_reason_bytes, verifier_process_state_unknown_reason_bytes, composition_execution_result_unknown_reason_bytes, composition_ascii_prefix, composition_custody_loss_state, composition_execution_outcome, composition_outcome_after_owned_custody_loss, composition_outcome_from_observations, composition_terminal_result_missing, composition_unknown_failure_reason, exact_terminal_composition_node, unresolved_active_composition_node};

verus! {
    enum CompositionExecutionOutcome {
        Unknown,
        Passed,
        Failed,
    }

    fn classify(
        unresolved: bool,
        passed: bool,
        has_failure: bool,
    ) -> (outcome: CompositionExecutionOutcome)
        ensures
            outcome is Passed <==> !unresolved && passed,
            outcome is Failed <==> !unresolved && !passed && has_failure,
            outcome is Unknown <==> unresolved || (!passed && !has_failure),
    {
        composition_execution_outcome!(unresolved, passed, has_failure)
    }

    fn after_owned_custody_loss(
        prior: CompositionExecutionOutcome,
    ) -> (outcome: CompositionExecutionOutcome)
        ensures
            !(outcome is Passed),
            (outcome is Failed) <==> (prior is Failed),
            (outcome is Unknown) <==> !(prior is Failed),
    {
        composition_outcome_after_owned_custody_loss!(prior)
    }

    fn missing_terminal_evidence_cannot_be_classified_as_passed(
        spawned: bool, timed_out: bool, exit_code: Option<i32>, signal: Option<i32>,
        other_unresolved: bool, passed: bool, has_failure: bool,
    ) -> (answer: CompositionExecutionOutcome)
        ensures
            (answer is Passed) <==> !other_unresolved && !(spawned && !timed_out && exit_code.is_none() && signal.is_none()) && passed,
            spawned && !timed_out && exit_code.is_none() && signal.is_none() ==> answer is Unknown,
    {
        let missing = composition_terminal_result_missing!(spawned, timed_out, exit_code, signal);
        composition_execution_outcome!(missing || other_unresolved, passed, has_failure)
    }

    fn custody_loss_preserves_failed_evidence_and_invalidates_unknown_evidence(
        previous: CompositionExecutionOutcome, previous_complete: bool,
    ) -> (answer: (CompositionExecutionOutcome, bool))
        ensures
            !(answer.0 is Passed),
            (answer.0 is Failed) <==> (previous is Failed),
            answer.1 <==> (previous is Failed) && previous_complete,
    {
        composition_custody_loss_state!(previous, previous_complete)
    }

    struct ObservedRow<'a> {
        node_id: &'a str,
        reused: bool,
        spawned: bool,
        timed_out: bool,
        exit_code: Option<i32>,
        signal: Option<i32>,
    }

    spec fn ascii_prefix_spec(value: Seq<u8>, prefix: Seq<u8>) -> bool {
        value.len() >= prefix.len()
            && (forall |i: int| 0 <= i < prefix.len() ==> #[trigger] value[i] == prefix[i])
    }

    spec fn unknown_failure_reason_spec(reason: Option<&[u8]>) -> bool {
        match reason {
            Some(reason) => (reason@.len() == b"in_progress"@.len() && ascii_prefix_spec(reason@, b"in_progress"@))
                    || (ascii_prefix_spec(reason@, b"verifier_process_state_unknown:"@))
                    || (ascii_prefix_spec(reason@, b"composition_execution_result_unknown:"@)),
            None => false,
        }
    }

    spec fn row_missing_terminal(row: &ObservedRow) -> bool {
        row.spawned && !row.timed_out && row.exit_code.is_none() && row.signal.is_none()
    }

    spec fn exact_terminal_matches(active: Option<&str>, row: &ObservedRow) -> bool {
        (match active { Some(active) => active@ == row.node_id@, None => false })
            && !row.reused && !row_missing_terminal(row)
    }

    spec fn unknown_from_raw_observations(
        records: Seq<ObservedRow>, active: Option<&str>, group: Option<u32>, identity: Option<u64>,
        owner_signal: Option<i32>, failure: Option<&[u8]>,
    ) -> bool {
        owner_signal.is_some()
            || ((active.is_some() || group.is_some() || identity.is_some())
                && !(records.len() > 0 && exact_terminal_matches(active, &records.last())))
            || unknown_failure_reason_spec(failure)
            || (exists |i: int| 0 <= i < records.len() && row_missing_terminal(&#[trigger] records[i]))
    }

    fn in_progress_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> reason@.len() == b"in_progress"@.len() && ascii_prefix_spec(reason@, b"in_progress"@),
    {
        in_progress_reason_bytes!(reason)
    }

    fn verifier_process_state_unknown_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> ascii_prefix_spec(reason@, b"verifier_process_state_unknown:"@),
    {
        verifier_process_state_unknown_reason_bytes!(reason)
    }

    fn composition_execution_result_unknown_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> ascii_prefix_spec(reason@, b"composition_execution_result_unknown:"@),
    {
        composition_execution_result_unknown_reason_bytes!(reason)
    }
    fn raw_outcome_failure_reason_whitelist(reason: Option<&[u8]>) -> (unknown: bool)
        ensures unknown <==> unknown_failure_reason_spec(reason),
    {
        composition_unknown_failure_reason!(reason)
    }

    fn raw_execution_outcome_is_exact<'a>(
        records: Vec<ObservedRow<'a>>, active: Option<&str>, group: Option<u32>,
        identity: Option<u64>, owner_signal: Option<i32>, failure: Option<&[u8]>, passed: bool,
    ) -> (answer: (CompositionExecutionOutcome, bool))
        ensures
            (answer.0 is Passed) <==> !unknown_from_raw_observations(records@, active, group, identity, owner_signal, failure) && passed,
            (answer.0 is Failed) <==> !unknown_from_raw_observations(records@, active, group, identity, owner_signal, failure) && !passed && failure.is_some(),
            (answer.0 is Unknown) <==> unknown_from_raw_observations(records@, active, group, identity, owner_signal, failure) || (!passed && failure.is_none()),
            answer.1 <==> !(answer.0 is Unknown),
    {
        let terminal = if records.len() > 0 {
            let row = &records[records.len() - 1];
            exact_terminal_composition_node!(
                active, row.node_id, row.reused, row.spawned, row.timed_out, row.exit_code, row.signal
            )
        } else { false };
        let unresolved = unresolved_active_composition_node!(active, group, identity, terminal);
        let mut index = 0usize;
        let mut missing = false;
        while index < records.len() && !missing
            invariant index <= records.len(),
                missing <==> (exists |i: int| 0 <= i < index && row_missing_terminal(&#[trigger] records@[i])),
            decreases records.len() - index,
        {
            let row = &records[index];
            missing = composition_terminal_result_missing!(
                row.spawned, row.timed_out, row.exit_code, row.signal
            );
            proof {
                if missing {
                    assert(exists |i: int| 0 <= i < index + 1 && row_missing_terminal(&#[trigger] records@[i])) by {
                        assert(row_missing_terminal(&records@[index as int]));
                    }
                } else {
                    assert forall |i: int| 0 <= i < index + 1 implies !row_missing_terminal(&#[trigger] records@[i]) by {
                        if i == index {
                            assert(!row_missing_terminal(&records@[i]));
                        }
                    }
                }
            }
            index += 1;
        }
        composition_outcome_from_observations!(owner_signal, unresolved, failure, missing, passed)
    }

    #[cfg(cockpit_verus_negative_raw_outcome)]
    fn active_node_mismatch_cannot_be_classified_as_passed() {
        let mut records = Vec::new();
        records.push(ObservedRow {
            node_id: "finished", reused: false, spawned: true, timed_out: false,
            exit_code: Some(0), signal: None,
        });
        let answer = raw_execution_outcome_is_exact(
            records, Some("other-active"), Some(7), None, None, None, true,
        );
        proof { assert(answer.0 is Passed); }
    }

    #[cfg(cockpit_verus_negative_custody_loss_evidence)]
    fn custody_loss_cannot_keep_previously_passed_evidence_complete() {
        let answer = custody_loss_preserves_failed_evidence_and_invalidates_unknown_evidence(
            CompositionExecutionOutcome::Passed, true,
        );
        proof { assert(answer.1); }
    }

    #[cfg(cockpit_verus_negative)]
    fn unresolved_attempt_can_become_passed() {
        let outcome = classify(true, true, false);
        proof {
            assert(outcome is Passed);
        }
    }
}

fn main() {}
