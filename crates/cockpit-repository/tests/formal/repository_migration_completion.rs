use vstd::prelude::*;

#[path = "../../src/repository_facade/migration_completion_rule.rs"]
mod rule;
use rule::{is_recorded_migration_member, may_finish_migration, may_resume_migration, migration_prefix_step};

verus! {
    spec fn exact_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn only_exact_intent_and_receipt_may_clear_pending(
        recorded_pending: Option<Seq<u8>>, expected_pending: Seq<u8>,
        recorded_receipt: Option<Seq<u8>>, expected_receipt: Seq<u8>,
    ) -> (allowed: bool)
        ensures allowed <==> recorded_pending == Some(expected_pending) && recorded_receipt == Some(expected_receipt),
    {
        may_finish_migration!(recorded_pending, expected_pending, recorded_receipt, expected_receipt, exact_bytes)
    }

    proof fn accepts_only_exact_before_or_the_next_exact_after(
        current: Seq<u8>, beginning: Seq<u8>, next: bool, target: Seq<u8>,
    ) -> (allowed: bool)
        ensures allowed <==> (current == beginning || (next && current == target)),
    {
        is_recorded_migration_member!(current, beginning, next, target, exact_bytes)
    }

    proof fn needs_independent_original_approval_and_matching_pending_pointer(
        original: Option<Seq<u8>>, pointer: Option<Seq<u8>>, expected: Seq<u8>,
    ) -> (allowed: bool)
        ensures allowed <==> original == Some(expected) && pointer == Some(expected),
    {
        may_resume_migration!(original, pointer, expected, exact_bytes)
    }

    proof fn exact_observed_member_prefix_step(
        next: usize, index: usize, current: Seq<u8>, beginning: Seq<u8>, target: Seq<u8>,
    ) -> (result: Option<usize>)
        requires next <= index, index < usize::MAX,
        ensures result == if current == target && index == next { Some((next + 1) as usize) }
            else if current == beginning { Some(next) } else { None },
    {
        migration_prefix_step!(next, index, current, beginning, target, exact_bytes)
    }

    proof fn same_prefix_different_bytes_cannot_complete_or_resume_migration() {
        let expected = seq![0u8, 255u8, 1u8];
        let changed = seq![0u8, 255u8, 2u8];
        assert(expected[2] == 1u8 && changed[2] == 2u8);
        assert(expected != changed);
        let finish = only_exact_intent_and_receipt_may_clear_pending(Some(expected), expected, Some(changed), expected);
        let resume = needs_independent_original_approval_and_matching_pending_pointer(Some(changed), Some(expected), expected);
        let step = exact_observed_member_prefix_step(0, 1, expected, changed, expected);
        assert(!finish && !resume && step.is_none());
    }

    fn exact_migration_prefix_step(next: usize, index: usize, before: bool, after: bool)
        -> (result: Option<usize>)
        requires next <= index, index < usize::MAX,
        ensures
            result == if after && index == next { Some((next + 1) as usize) }
                else if before { Some(next) } else { None },
            result is Some ==> result->Some_0 <= index + 1,
    {
        migration_prefix_step!(next, index, before, after)
    }

    fn classifies_full_three_member_prefix(
        before0: bool, after0: bool, before1: bool, after1: bool,
        before2: bool, after2: bool,
    ) -> (result: Option<usize>)
        ensures
            (result == Some(0)) <==> (!after0 && before0 && before1 && before2),
            (result == Some(1)) <==> (after0 && !after1 && before1 && before2),
            (result == Some(2)) <==> (after0 && after1 && !after2 && before2),
            (result == Some(3)) <==> (after0 && after1 && after2),
            (result == None) <==> !(
                (!after0 && before0 && before1 && before2)
                || (after0 && !after1 && before1 && before2)
                || (after0 && after1 && !after2 && before2)
                || (after0 && after1 && after2)
            ),
    {
        match exact_migration_prefix_step(0, 0, before0, after0) {
            Some(next) => match exact_migration_prefix_step(next, 1, before1, after1) {
                Some(next) => exact_migration_prefix_step(next, 2, before2, after2),
                None => None,
            },
            None => None,
        }
    }

    proof fn exact_three_observed_migration_members_classify_prefix(
        current: Seq<Seq<u8>>, beginning: Seq<Seq<u8>>, target: Seq<Seq<u8>>,
    ) -> (result: Option<usize>)
        requires current.len() == 3, beginning.len() == 3, target.len() == 3,
        ensures
            (result == Some(0)) <==> (current[0] != target[0] && current[0] == beginning[0] && current[1] == beginning[1] && current[2] == beginning[2]),
            (result == Some(1)) <==> (current[0] == target[0] && current[1] != target[1] && current[1] == beginning[1] && current[2] == beginning[2]),
            (result == Some(2)) <==> (current[0] == target[0] && current[1] == target[1] && current[2] != target[2] && current[2] == beginning[2]),
            (result == Some(3)) <==> (current[0] == target[0] && current[1] == target[1] && current[2] == target[2]),
    {
        match exact_observed_member_prefix_step(0, 0, current[0], beginning[0], target[0]) {
            Some(next) => match exact_observed_member_prefix_step(next, 1, current[1], beginning[1], target[1]) {
                Some(next) => exact_observed_member_prefix_step(next, 2, current[2], beginning[2], target[2]),
                None => None,
            },
            None => None,
        }
    }

    #[cfg(cockpit_verus_negative_migration_approval)]
    proof fn pending_pointer_cannot_issue_original_authority() {
        assert(may_resume_migration!(false, true));
    }

    #[cfg(cockpit_verus_negative_migration_prefix)]
    proof fn future_member_cannot_authenticate_an_out_of_order_snapshot() {
        assert(is_recorded_migration_member!(false, false, true));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn metadata_without_a_receipt_cannot_clear_pending() {
        assert(may_finish_migration!(true, false));
    }
}

fn main() {}
