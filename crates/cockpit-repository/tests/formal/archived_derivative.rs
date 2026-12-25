use vstd::prelude::*;

#[allow(dead_code, unused_imports)]
#[path = "../../src/archived_derivative_rule.rs"]
mod rule;

use rule::exact_archived_derivative;

verus! {
    fn may_publish_exact_native_derivative(
        results_match: bool,
        executions_match: bool,
        reported_processes: Option<usize>,
        native_processes: usize,
    ) -> (publish: bool)
        ensures
            publish <==> results_match && executions_match
                && reported_processes == Some(native_processes),
            !results_match ==> !publish,
            !executions_match ==> !publish,
            reported_processes != Some(native_processes) ==> !publish,
    {
        exact_archived_derivative!(
            results_match,
            executions_match,
            reported_processes,
            native_processes
        )
    }

    spec fn exact_derivative_rows(left: Seq<(u64, u64)>, right: Seq<(u64, u64)>) -> bool {
        left =~= right
    }

    proof fn typed_archive_derivative_requires_exact_ordered_observation_and_count(
        reported_results: Seq<(u64, u64)>, native_results: Seq<(u64, u64)>,
        reported_executions: Seq<(u64, u64)>, native_executions: Seq<(u64, u64)>,
        reported_processes: Option<usize>, native_processes: usize,
    )
        ensures
            exact_archived_derivative!(
                reported_results => native_results,
                reported_executions => native_executions,
                reported_processes => native_processes,
                left, right => exact_derivative_rows(left, right)
            ) <==> (exact_derivative_rows(reported_results, native_results)
                && exact_derivative_rows(reported_executions, native_executions)
                && reported_processes == Some(native_processes)),
            exact_archived_derivative!(
                reported_results => native_results,
                reported_executions => native_executions,
                reported_processes => native_processes,
                left, right => exact_derivative_rows(left, right)
            ) <==> (reported_results.len() == native_results.len()
                && (forall|i: int| 0 <= i < native_results.len()
                    ==> #[trigger] reported_results[i] == native_results[i])
                && reported_executions.len() == native_executions.len()
                && (forall|i: int| 0 <= i < native_executions.len()
                    ==> #[trigger] reported_executions[i] == native_executions[i])
                && reported_processes == Some(native_processes)),
    {
        if reported_results.len() == native_results.len()
            && (forall|i: int| 0 <= i < native_results.len()
                ==> #[trigger] reported_results[i] == native_results[i]) {
            assert(reported_results =~= native_results);
        }
        if reported_executions.len() == native_executions.len()
            && (forall|i: int| 0 <= i < native_executions.len()
                ==> #[trigger] reported_executions[i] == native_executions[i]) {
            assert(reported_executions =~= native_executions);
        }
    }

    spec fn native_rows() -> Seq<(u64, u64)> { seq![(1u64, 1u64), (2u64, 1u64)] }

    proof fn observed_rows_may_publish(
        reported_results: Seq<(u64, u64)>, reported_executions: Seq<(u64, u64)>,
    ) -> (publish: bool)
        ensures publish <==> reported_results == native_rows() && reported_executions == native_rows(),
    {
        typed_archive_derivative_requires_exact_ordered_observation_and_count(
            reported_results, native_rows(), reported_executions, native_rows(), Some(2), 2,
        );
        exact_archived_derivative!(
            reported_results => native_rows(),
            reported_executions => native_rows(),
            Some(2usize) => 2usize,
            left, right => exact_derivative_rows(left, right)
        )
    }

    #[cfg(cockpit_verus_negative_archived_result_field)]
    proof fn a_changed_result_field_can_publish() {
        let exact = observed_rows_may_publish(native_rows(), native_rows());
        assert(exact);
        let changed = seq![(1u64, 1u64), (2u64, 0u64)];
        assert(changed[1] != native_rows()[1]);
        let publish = observed_rows_may_publish(changed, native_rows());
        assert(!publish);
        assert(publish);
    }

    #[cfg(cockpit_verus_negative_archived_execution_order)]
    proof fn reordered_executions_can_publish() {
        let exact = observed_rows_may_publish(native_rows(), native_rows());
        assert(exact);
        let reordered = seq![(2u64, 1u64), (1u64, 1u64)];
        assert(reordered[0] != native_rows()[0]);
        let publish = observed_rows_may_publish(native_rows(), reordered);
        assert(!publish);
        assert(publish);
    }

    #[cfg(cockpit_verus_negative_archived_result_missing)]
    proof fn a_missing_result_row_can_publish() {
        let exact = observed_rows_may_publish(native_rows(), native_rows());
        assert(exact);
        let shortened = seq![(1u64, 1u64)];
        assert(shortened.len() != native_rows().len());
        let publish = observed_rows_may_publish(shortened, native_rows());
        assert(!publish);
        assert(publish);
    }

    #[cfg(cockpit_verus_negative)]
    fn a_changed_process_count_can_publish() {
        let publish = may_publish_exact_native_derivative(true, true, Some(2), 1);
        proof {
            assert(publish);
        }
    }
}

fn main() {}
