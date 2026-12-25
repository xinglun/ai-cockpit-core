use vstd::prelude::*;

#[path = "../../src/resume/receipt_replacement.rs"]
mod rule;

use rule::{ReceiptReplacement, commit_validated_receipt, completed_receipt_replay, history_receipt_step, receipt_replacement, stage_receipt_replacement};

verus! {
    #[verifier::external_type_specification]
    struct ReceiptReplacementSpec(ReceiptReplacement);

    fn select_replacement(completed: bool, recorded_attempt: u32, requested_attempt: u32)
        -> (decision: ReceiptReplacement)
        ensures
            completed ==> decision is Completed,
            !completed && requested_attempt <= recorded_attempt ==> decision is NonMonotonic,
            decision is Replace <==> !completed && requested_attempt > recorded_attempt,
    {
        receipt_replacement!(completed, recorded_attempt, requested_attempt)
    }

    fn commit_only_exact_validated_state<T, E>(
        current: T,
        staged: T,
        validation: Result<(), E>,
    ) -> (answer: (T, Result<(), E>))
        ensures
            answer.1 == validation,
            match validation {
                Ok(()) => answer.0 == staged,
                Err(_) => answer.0 == current,
            },
    {
        let mut published = current;
        let result = commit_validated_receipt!(published, staged, validation);
        (published, result)
    }

    enum PhaseStatus {
        Succeeded,
        Incomplete,
    }

    struct PhaseRecord<T> {
        status: PhaseStatus,
        attempt: u32,
        phase: u8,
        payload: T,
    }

    fn stage_receipt_current_and_history<T>(
        original: Vec<PhaseRecord<T>>,
        original_history: Vec<PhaseRecord<T>>,
        index: Option<usize>,
        replacement: PhaseRecord<T>,
    ) -> (answer: (ReceiptReplacement, Vec<PhaseRecord<T>>, Vec<PhaseRecord<T>>))
        requires
            match index {
                Some(index) => index < original.len() && original@[index as int].phase == replacement.phase,
                None => true,
            },
        ensures
            match index {
                Some(index) => {
                    let previous = original@[index as int];
                    (answer.0 is Completed) <==> (previous.status is Succeeded)
                },
                None => answer.0 is Replace,
            },
            match index {
                Some(index) => {
                    let previous = original@[index as int];
                    (answer.0 is NonMonotonic) <==> (!(previous.status is Succeeded) && replacement.attempt <= previous.attempt)
                },
                None => !(answer.0 is NonMonotonic),
            },
            match index {
                Some(index) => {
                    let previous = original@[index as int];
                    (answer.0 is Replace) ==> !(previous.status is Succeeded) && replacement.attempt > previous.attempt
                        && answer.1@ == original@.remove(index as int).push(replacement)
                        && answer.2@ == original_history@.push(previous)
                },
                None => answer.1@ == original@.push(replacement) && answer.2@ == original_history@,
            },
            !(answer.0 is Replace) ==> answer.1@ == original@ && answer.2@ == original_history@,
    {
        let mut current = original;
        let mut history = original_history;
        let decision = stage_receipt_replacement!(current, history, index, replacement);
        (decision, current, history)
    }

    fn validate_and_advance_history_entry(
        last: [Option<u32>; 6], current: [Option<u32>; 6], phase: usize,
        status: PhaseStatus, attempt: u32,
    ) -> (answer: (bool, [Option<u32>; 6]))
        requires phase < 6,
        ensures
            answer.0 <==> !(status is Succeeded)
                && (match current[phase as int] { Some(now) => attempt < now, None => false })
                && (match last[phase as int] { Some(previous) => previous < attempt, None => true }),
            answer.0 ==> answer.1[phase as int] == Some(attempt),
            !answer.0 ==> answer.1 == last,
            forall |p: int| 0 <= p < 6 && p != phase ==> answer.1[p] == last[p],
    {
        let mut next = last;
        let allowed = history_receipt_step!(next, current, phase, status, attempt);
        (allowed, next)
    }

    spec fn history_row_below_current(
        row: (usize, u32, bool), current: [Option<u32>; 6],
    ) -> bool {
        !row.2 && match current[row.0 as int] {
            Some(now) => row.1 < now,
            None => false,
        }
    }

    spec fn raw_history_prefix_valid(
        entries: Seq<(usize, u32, bool)>, current: [Option<u32>; 6], limit: int,
    ) -> bool {
        forall |j: int| 0 <= j < limit ==> history_row_below_current(#[trigger] entries[j], current)
            && (forall |k: int| 0 <= k < j && #[trigger] entries[k].0 == entries[j].0
                ==> entries[k].1 < entries[j].1)
    }

    spec fn last_phase_attempt_tracks_prefix(
        entries: Seq<(usize, u32, bool)>, last: [Option<u32>; 6], limit: int, phase: int,
    ) -> bool {
        match last[phase] {
            Some(previous) => {
                (exists |j: int| 0 <= j < limit && #[trigger] entries[j].0 == phase && entries[j].1 == previous)
                    && (forall |j: int| 0 <= j < limit && #[trigger] entries[j].0 == phase ==> entries[j].1 <= previous)
            },
            None => forall |j: int| 0 <= j < limit ==> #[trigger] entries[j].0 != phase,
        }
    }

    fn raw_history_requires_strict_same_phase_order_and_later_current(
        entries: Vec<(usize, u32, bool)>, current: [Option<u32>; 6],
    ) -> (valid: bool)
        requires forall |j: int| 0 <= j < entries@.len() ==> #[trigger] entries@[j].0 < 6,
        ensures valid <==> raw_history_prefix_valid(entries@, current, entries@.len() as int),
    {
        let mut last = [None::<u32>; 6];
        let mut index: usize = 0;
        while index < entries.len()
            invariant
                index <= entries.len(),
                forall |j: int| 0 <= j < entries@.len() ==> #[trigger] entries@[j].0 < 6,
                raw_history_prefix_valid(entries@, current, index as int),
                forall |p: int| 0 <= p < 6 ==> #[trigger] last_phase_attempt_tracks_prefix(entries@, last, index as int, p),
            decreases entries.len() - index,
        {
            let row = entries[index];
            let ghost previous = last;
            let status = if row.2 { PhaseStatus::Succeeded } else { PhaseStatus::Incomplete };
            let (allowed, next) = validate_and_advance_history_entry(last, current, row.0, status, row.1);
            if !allowed {
                proof {
                    if raw_history_prefix_valid(entries@, current, entries@.len() as int) {
                        assert(history_row_below_current(row, current));
                        assert(last_phase_attempt_tracks_prefix(entries@, previous, index as int, row.0 as int));
                        match previous[row.0 as int] {
                            Some(prior) => {
                                let j = choose |j: int| 0 <= j < index && entries@[j].0 == row.0 && entries@[j].1 == prior;
                                assert(entries@[j].1 < row.1);
                            },
                            None => {},
                        }
                        assert(false);
                    }
                }
                return false;
            }
            last = next;
            proof {
                assert(raw_history_prefix_valid(entries@, current, index as int + 1)) by {
                    assert forall |j: int| 0 <= j < index + 1 implies history_row_below_current(#[trigger] entries@[j], current)
                        && (forall |k: int| 0 <= k < j && #[trigger] entries@[k].0 == entries@[j].0
                            ==> entries@[k].1 < entries@[j].1) by {
                        if j == index {
                            assert(entries@[j] == row);
                            assert(history_row_below_current(row, current));
                            assert(last_phase_attempt_tracks_prefix(entries@, previous, index as int, row.0 as int));
                            assert forall |k: int| 0 <= k < j && #[trigger] entries@[k].0 == row.0
                                implies entries@[k].1 < row.1 by {
                                match previous[row.0 as int] {
                                    Some(prior) => { assert(entries@[k].1 <= prior); },
                                    None => { assert(false); },
                                }
                            }
                        }
                    }
                }
                assert forall |p: int| 0 <= p < 6 implies
                    #[trigger] last_phase_attempt_tracks_prefix(entries@, last, index as int + 1, p) by {
                    assert(last_phase_attempt_tracks_prefix(entries@, previous, index as int, p));
                    if p == row.0 {
                        assert(last[p] == Some(row.1));
                        assert(exists |j: int| 0 <= j < index + 1 && #[trigger] entries@[j].0 == p && entries@[j].1 == row.1) by {
                            assert(entries@[index as int] == row);
                        }
                        assert forall |j: int| 0 <= j < index + 1 && #[trigger] entries@[j].0 == p
                            implies entries@[j].1 <= row.1 by {
                            if j != index {
                                assert(entries@[j].1 < row.1);
                            }
                        }
                    } else {
                        assert(last[p] == previous[p]);
                        match last[p] {
                            Some(prior) => {
                                assert(exists |j: int| 0 <= j < index + 1 && #[trigger] entries@[j].0 == p && entries@[j].1 == prior);
                                assert forall |j: int| 0 <= j < index + 1 && #[trigger] entries@[j].0 == p
                                    implies entries@[j].1 <= prior by {
                                    assert(j != index);
                                }
                            },
                            None => {
                                assert forall |j: int| 0 <= j < index + 1 implies #[trigger] entries@[j].0 != p by {
                                    if j == index { assert(entries@[j] == row); }
                                }
                            },
                        }
                    }
                }
            }
            index += 1;
        }
        true
    }

    struct ReplayEvidence<'a> {
        id: &'a str,
        digest: &'a str,
    }

    fn completed_idempotent_replay_preserves_full_validation<E>(
        status: PhaseStatus, recorded: Option<ReplayEvidence<'_>>,
        requested: Option<ReplayEvidence<'_>>, identity_matches: bool, validation: Result<(), E>,
    ) -> (answer: Option<Result<(), E>>)
        ensures
            answer == if (status is Succeeded) && identity_matches && match (recorded, requested) {
                (Some(left), Some(right)) => left.id@ == right.id@ && left.digest@ == right.digest@,
                _ => false,
            } { Some(validation) } else { None },
    {
        completed_receipt_replay!(status, recorded, requested, identity_matches, validation)
    }

    fn exact_replay_rejects_same_prefix_id_or_digest() {
        let id = "phase-evidence-a";
        let digest = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let changed = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdee";
        let id_mismatch = completed_idempotent_replay_preserves_full_validation(
            PhaseStatus::Succeeded, Some(ReplayEvidence { id, digest }),
            Some(ReplayEvidence { id: "phase-evidence-b", digest }), true, Ok::<(), u8>(()),
        );
        let digest_mismatch = completed_idempotent_replay_preserves_full_validation(
            PhaseStatus::Succeeded, Some(ReplayEvidence { id, digest }),
            Some(ReplayEvidence { id, digest: changed }), true, Ok::<(), u8>(()),
        );
        proof { assert(id_mismatch.is_none()); assert(digest_mismatch.is_none()); }
    }

    #[cfg(cockpit_verus_negative_replay_validation)]
    fn exact_completed_replay_cannot_ignore_failed_full_validation() {
        let recorded = ReplayEvidence { id: "phase-evidence", digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" };
        let requested = ReplayEvidence { id: "phase-evidence", digest: "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef" };
        let replay = completed_idempotent_replay_preserves_full_validation(
            PhaseStatus::Succeeded, Some(recorded), Some(requested), true, Err(3u8),
        );
        proof { assert(replay == Some(Ok(()))); }
    }

    #[cfg(cockpit_verus_negative_raw_history_order)]
    fn reordered_historical_attempts_cannot_validate() {
        let mut entries = Vec::new();
        entries.push((0usize, 2u32, false));
        entries.push((0usize, 1u32, false));
        let valid = raw_history_requires_strict_same_phase_order_and_later_current(
            entries, [Some(3u32), None, None, None, None, None],
        );
        proof { assert(valid); }
    }

    #[cfg(cockpit_verus_negative_stage_history)]
    fn replacement_cannot_discard_the_exact_prior_attempt() {
        let mut current = Vec::new();
        current.push(PhaseRecord { status: PhaseStatus::Incomplete, attempt: 1, phase: 0, payload: 7u64 });
        let history = Vec::new();
        let replacement = PhaseRecord { status: PhaseStatus::Succeeded, attempt: 2, phase: 0, payload: 8u64 };
        let answer = stage_receipt_current_and_history(current, history, Some(0), replacement);
        proof { assert(answer.2@.len() == 0); }
    }

    #[cfg(cockpit_verus_negative_transaction)]
    fn invalid_newer_receipt_cannot_modify_current_or_history() {
        let current = (1u32, 0u32);
        let staged = (2u32, 1u32);
        let answer = commit_only_exact_validated_state(current, staged, Err(1u8));
        proof {
            assert(answer.0 == staged);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_newer_attempt_can_replace_a_completed_receipt() {
        let decision = select_replacement(true, 1, 2);
        proof {
            assert(decision is Replace);
        }
    }
}

fn main() {}
