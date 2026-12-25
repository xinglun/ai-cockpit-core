use vstd::prelude::*;

#[path = "../../src/repository_facade/scope_compatibility/observation_rule.rs"]
mod rule;
use rule::{parallel_compatibility_proven, parallel_dependency_completed, parallel_boundary_reasons_proven};

verus! {
    fn projected_compatibility(declared: bool, complete: bool, deps: bool, no_conflict: bool, paths: bool)
        -> (result: bool)
        ensures result == (declared && complete && deps && no_conflict && paths),
    {
        parallel_compatibility_proven!(declared, complete, deps, no_conflict, paths)
    }

    fn actual_inventory_compatibility_requires_no_observed_unknowns_or_conflicts(
        declared: bool, unknown_count: usize, dependencies: bool, conflict_count: usize, paths: bool,
    ) -> (compatible: bool)
        ensures compatible <==> (declared && unknown_count == 0 && dependencies && conflict_count == 0 && paths),
    {
        parallel_compatibility_proven!(declared, unknown_count, dependencies, conflict_count, paths, counts)
    }

    enum ParallelDependencyState { Active, Completed, Unconfirmed }

    fn only_actual_completed_dependency_state_can_satisfy_parallel_admission(
        state: ParallelDependencyState,
    ) -> (satisfied: bool)
        ensures satisfied <==> (state is Completed),
    {
        parallel_dependency_completed!(state)
    }

    spec fn reason_has_prefix(reason: Seq<u8>, prefix: Seq<u8>) -> bool {
        reason.len() >= prefix.len() && forall|i: int| 0 <= i < prefix.len() ==> #[trigger] reason[i] == prefix[i]
    }

    spec fn all_boundary_reasons_clear(reasons: Seq<Seq<u8>>, scope: Seq<u8>, boundary: Seq<u8>, declaration: Seq<u8>) -> bool {
        forall|i: int| 0 <= i < reasons.len() ==> (!reason_has_prefix(#[trigger] reasons[i], scope)
            && !reason_has_prefix(reasons[i], boundary) && !reason_has_prefix(reasons[i], declaration))
    }

    proof fn any_observed_unproved_boundary_reason_blocks_parallel_admission(
        reasons: Seq<Seq<u8>>, scope: Seq<u8>, boundary: Seq<u8>, declaration: Seq<u8>, index: int,
    ) {
        let clear = parallel_boundary_reasons_proven!(reasons, scope, boundary, declaration, all_boundary_reasons_clear);
        assert(clear <==> forall|i: int| 0 <= i < reasons.len() ==> (!reason_has_prefix(#[trigger] reasons[i], scope)
            && !reason_has_prefix(reasons[i], boundary) && !reason_has_prefix(reasons[i], declaration)));
        if 0 <= index < reasons.len() && (reason_has_prefix(reasons[index], scope)
            || reason_has_prefix(reasons[index], boundary) || reason_has_prefix(reasons[index], declaration)) {
            assert(!clear);
        }
    }

    spec fn reason_has_text_prefix(reason: Seq<char>, prefix: Seq<char>) -> bool {
        reason.len() >= prefix.len() && forall|i: int| 0 <= i < prefix.len() ==> #[trigger] reason[i] == prefix[i]
    }

    spec fn reason_has_literal_prefix(reason: Seq<char>, prefix: &str) -> bool {
        reason_has_text_prefix(reason, prefix@)
    }

    proof fn actual_boundary_reason_is_clear(reason: Seq<char>) -> (clear: bool)
        ensures clear <==> !reason_has_text_prefix(reason, "scope_overlap_unknown"@)
            && !reason_has_text_prefix(reason, "concurrency_boundary_unknown"@)
            && !reason_has_text_prefix(reason, "parallel_compatibility_not_declared"@),
    {
        parallel_boundary_reasons_proven!(reason, reason_has_literal_prefix, one)
    }

    spec fn reason_admitted(reason: Seq<char>) -> bool {
        parallel_boundary_reasons_proven!(reason, reason_has_literal_prefix, one)
    }

    spec fn every_reason_admitted(reasons: Seq<Seq<char>>) -> bool {
        forall|i: int| 0 <= i < reasons.len() ==>
            reason_admitted(#[trigger] reasons[i])
    }

    proof fn every_observed_reason_is_checked_against_the_native_vocabulary(
        reasons: Seq<Seq<char>>, next: Seq<char>,
    )
        ensures
            every_reason_admitted(Seq::empty()),
            every_reason_admitted(reasons.push(next)) <==> every_reason_admitted(reasons)
                && reason_admitted(next),
            every_reason_admitted(reasons) <==> forall|i: int| 0 <= i < reasons.len() ==>
                !reason_has_text_prefix(#[trigger] reasons[i], "scope_overlap_unknown"@)
                && !reason_has_text_prefix(reasons[i], "concurrency_boundary_unknown"@)
                && !reason_has_text_prefix(reasons[i], "parallel_compatibility_not_declared"@),
    {
        let extended = reasons.push(next);
        if every_reason_admitted(extended) {
            assert(extended[reasons.len() as int] == next);
            assert forall|i: int| 0 <= i < reasons.len() implies
                reason_admitted(#[trigger] reasons[i]) by {
                assert(extended[i] == reasons[i]);
            }
        }
    }

    #[cfg(cockpit_verus_negative_parallel_later_reason)]
    proof fn a_later_unproved_reason_can_be_ignored() {
        reveal_strlit("scope_overlap_unknown");
        reveal_strlit("concurrency_boundary_unknown");
        reveal_strlit("parallel_compatibility_not_declared");
        let unrelated = seq!['x'];
        let blocked = "scope_overlap_unknown"@;
        let reasons = seq![unrelated, blocked];
        assert(reasons[1] == blocked);
        assert(reason_has_text_prefix(blocked, "scope_overlap_unknown"@));
        every_observed_reason_is_checked_against_the_native_vocabulary(reasons, unrelated);
        assert(!every_reason_admitted(reasons));
        assert(every_reason_admitted(reasons));
    }

    proof fn observed_reason_vocabulary_is_exact() {
        reveal_strlit("scope_overlap_unknown");
        reveal_strlit("concurrency_boundary_unknown");
        reveal_strlit("parallel_compatibility_not_declared");
        reveal_strlit("scope_overlap_unknown:WI-A");
        reveal_strlit("scope_overlap_unknowm:WI-A");
        let blocked = "scope_overlap_unknown:WI-A"@;
        let allowed = "scope_overlap_unknowm:WI-A"@;
        let denied = actual_boundary_reason_is_clear(blocked);
        let clear = actual_boundary_reason_is_clear(allowed);
        assert forall|i: int| 0 <= i < "scope_overlap_unknown"@.len() implies
            #[trigger] blocked[i] == "scope_overlap_unknown"@[i] by {};
        assert(reason_has_text_prefix(blocked, "scope_overlap_unknown"@));
        assert(allowed[20] != "scope_overlap_unknown"@[20]);
        assert(!reason_has_text_prefix(allowed, "scope_overlap_unknown"@));
        assert(allowed[0] != "concurrency_boundary_unknown"@[0]);
        assert(allowed[0] != "parallel_compatibility_not_declared"@[0]);
        assert(!denied && clear);
    }

    #[cfg(cockpit_verus_negative)]
    fn a_missing_sibling_cannot_be_assumed_compatible() {
        let result = projected_compatibility(true, false, true, true, true);
        proof { assert(result); }
    }
}

fn main() {}
