use vstd::prelude::*;

#[path = "../../../cockpit-cli/src/windows_suite_receipt_rule.rs"]
mod rule;

use rule::{
    may_record_windows_suite, may_record_windows_suite_mask, exact_windows_revision_context,
    exact_windows_tested_base, exact_windows_pr_lineage, exact_windows_receipt_completion,
    exact_windows_previous_binding, exact_windows_receipt_origin, exact_windows_suite_assignment,
};

verus! {
    proof fn receipt_requires_current_binding_and_both_repository_shards(
        schema: Option<u64>, kind: Option<Seq<u8>>, event: Option<Seq<u8>>,
        tested: Option<Seq<u8>>, source: Option<Seq<u8>>, route: Option<Seq<u8>>,
        base: Option<Seq<u8>>, expected_event: Seq<u8>, expected_tested: Seq<u8>,
        expected_source: Seq<u8>, expected_base: Seq<u8>,
        selected: (bool, bool, bool), observed: (bool, bool, bool),
    )
        ensures
            (exact_windows_revision_context!(
                schema => Some(1u64), kind => Some(revision_kind()),
                event => Some(expected_event), tested => Some(expected_tested),
                source => Some(expected_source), route, base => Some(expected_base), exact_value_eq
            ) && may_record_windows_suite_mask!(selected, observed)) <==> (
                schema == Some(1) && kind == Some(revision_kind())
                && event == Some(expected_event) && tested == Some(expected_tested)
                && source == Some(expected_source) && route == Some(expected_source)
                && base == Some(expected_base)
                && selected.1 == selected.2
                && selected.0 == observed.0
                && selected.1 == observed.1
                && selected.2 == observed.2
            ),
    {}

    fn exact_selected_and_observed_suite_identities_are_required(
        selected: (bool, bool, bool), observed: (bool, bool, bool),
    ) -> (admitted: bool)
        ensures
            admitted <==> selected.1 == selected.2
                && selected.0 == observed.0
                && selected.1 == observed.1
                && selected.2 == observed.2,
            admitted && selected.1 ==> observed.1 && observed.2,
    {
        may_record_windows_suite_mask!(selected, observed)
    }

    #[cfg(cockpit_verus_negative_exact_suite_set)]
    fn equal_cardinality_of_different_suite_identities_cannot_admit_receipt() {
        let admitted = exact_selected_and_observed_suite_identities_are_required(
            (true, false, false), (false, true, false),
        );
        proof { assert(admitted); }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn one_successful_shard_cannot_create_a_repository_receipt(
        event: Seq<u8>, tested: Seq<u8>, source: Seq<u8>, base: Seq<u8>,
    ) {
        let admitted = exact_windows_revision_context!(
            Some(1u64) => Some(1u64), Some(revision_kind()) => Some(revision_kind()),
            Some(event) => Some(event), Some(tested) => Some(tested),
            Some(source) => Some(source), Some(source), Some(base) => Some(base), exact_value_eq
        ) && may_record_windows_suite_mask!((false, true, true), (false, true, false));
        assert(admitted);
    }

    spec fn exact_value_eq<T>(left: &T, right: &T) -> bool { *left == *right }

    spec fn revision_kind() -> Seq<u8> { seq![99u8, 105u8, 95u8, 114u8, 101u8, 118u8, 105u8, 115u8, 105u8, 111u8, 110u8, 95u8, 98u8, 105u8, 110u8, 100u8, 105u8, 110u8, 103u8] }
    spec fn passed_state() -> Seq<u8> { seq![112u8, 97u8, 115u8, 115u8, 101u8, 100u8] }
    spec fn pr_event() -> Seq<u8> { seq![112u8, 117u8, 108u8, 108u8, 95u8, 114u8, 101u8, 113u8, 117u8, 101u8, 115u8, 116u8] }
    spec fn boundaries_suite() -> Seq<u8> { seq![98u8, 111u8, 117u8, 110u8, 100u8, 97u8, 114u8, 105u8, 101u8, 115u8] }
    spec fn lifecycle_suite() -> Seq<u8> { seq![114u8, 101u8, 112u8, 111u8, 115u8, 105u8, 116u8, 111u8, 114u8, 121u8, 45u8, 108u8, 105u8, 98u8, 114u8, 97u8, 114u8, 121u8, 45u8, 108u8, 105u8, 102u8, 101u8, 99u8, 121u8, 99u8, 108u8, 101u8] }
    spec fn remaining_suite() -> Seq<u8> { seq![114u8, 101u8, 112u8, 111u8, 115u8, 105u8, 116u8, 111u8, 114u8, 121u8, 45u8, 108u8, 105u8, 98u8, 114u8, 97u8, 114u8, 121u8, 45u8, 114u8, 101u8, 109u8, 97u8, 105u8, 110u8, 105u8, 110u8, 103u8] }
    spec fn success_outcome() -> Seq<u8> { seq![115u8, 117u8, 99u8, 99u8, 101u8, 115u8, 115u8] }
    spec fn skipped_outcome() -> Seq<u8> { seq![115u8, 107u8, 105u8, 112u8, 112u8, 101u8, 100u8] }

    proof fn parsed_revision_requires_exact_schema_event_route_and_source(
        schema: Option<u64>, kind: Option<Seq<u8>>, event: Option<Seq<u8>>,
        tested: Option<Seq<u8>>, source: Option<Seq<u8>>, route: Option<Seq<u8>>,
        base: Option<Seq<u8>>, expected_event: Seq<u8>, expected_tested: Seq<u8>,
        expected_source: Seq<u8>, expected_base: Seq<u8>,
    )
        ensures exact_windows_revision_context!(
            schema => Some(1u64), kind => Some(revision_kind()),
            event => Some(expected_event), tested => Some(expected_tested),
            source => Some(expected_source), route, base => Some(expected_base), exact_value_eq
        ) <==> (schema == Some(1) && kind == Some(revision_kind())
            && event == Some(expected_event) && tested == Some(expected_tested)
            && source == Some(expected_source) && route == Some(expected_source)
            && base == Some(expected_base)),
    {}

    proof fn tested_parent_and_pull_request_lineage_require_original_source(
        tested_base: Option<Seq<u8>>, first_parent_or_empty: Seq<u8>,
        event: Seq<u8>, parent_count: usize, second_parent: Option<Seq<u8>>, source: Seq<u8>,
    )
        ensures
            exact_windows_tested_base!(tested_base => Some(first_parent_or_empty), exact_value_eq)
                <==> tested_base == Some(first_parent_or_empty),
            exact_windows_pr_lineage!(
                event, pr_event(), parent_count, second_parent => Some(source), exact_value_eq
            ) <==> (event != pr_event() || (parent_count == 2 && second_parent == Some(source))),
    {}

    proof fn receipt_must_match_exact_completion_suite_and_whole_revision_binding(
        schema: Option<u64>, state: Option<Seq<u8>>, suite: Option<Seq<u8>>,
        actual_binding: Option<Seq<u8>>, expected_suite: Seq<u8>, expected_binding: Seq<u8>,
        previous: Option<Seq<u8>>,
    )
        ensures
            exact_windows_receipt_completion!(
                schema => Some(1u64), state => Some(passed_state()),
                suite => Some(expected_suite), actual_binding => Some(expected_binding), exact_value_eq
            ) <==> (schema == Some(1) && state == Some(passed_state())
                && suite == Some(expected_suite) && actual_binding == Some(expected_binding)),
            exact_windows_previous_binding!(previous, expected_binding, exact_value_eq)
                <==> (previous.is_none() || previous == Some(expected_binding)),
    {}

    proof fn receipt_origin_requires_exact_repository_run_and_attempt(
        repository: Option<Seq<u8>>, run_id: Option<Seq<u8>>, run_attempt: Option<Seq<u8>>,
        expected_repository: Seq<u8>, expected_run_id: Seq<u8>, expected_run_attempt: Seq<u8>,
    )
        ensures exact_windows_receipt_origin!(
            repository => Some(expected_repository), run_id => Some(expected_run_id),
            run_attempt => Some(expected_run_attempt), exact_value_eq
        ) <==> (repository == Some(expected_repository) && run_id == Some(expected_run_id)
            && run_attempt == Some(expected_run_attempt)),
    {}

    proof fn native_writer_only_accepts_the_actual_assigned_suite_outcomes(
        suite: Seq<u8>, first: Option<Seq<u8>>, second: Option<Seq<u8>>,
    )
        ensures exact_windows_suite_assignment!(
            suite, boundaries_suite(), lifecycle_suite(), remaining_suite(), first, second,
            Some(success_outcome()), Some(skipped_outcome()), exact_value_eq
        ) <==> (
            (suite == boundaries_suite() && first == Some(skipped_outcome()) && second == Some(skipped_outcome()))
            || (suite == lifecycle_suite() && first == Some(success_outcome()) && second == Some(skipped_outcome()))
            || (suite == remaining_suite() && first == Some(skipped_outcome()) && second == Some(success_outcome()))
        ),
    {}

    #[cfg(cockpit_verus_negative_revision_identity)]
    proof fn a_foreign_route_revision_cannot_admit_receipt(
        event: Seq<u8>, tested: Seq<u8>, source: Seq<u8>, route: Seq<u8>, base: Seq<u8>,
    )
    {
        if route != source {
            let admitted = exact_windows_revision_context!(
                Some(1u64) => Some(1u64), Some(revision_kind()) => Some(revision_kind()),
                Some(event) => Some(event), Some(tested) => Some(tested),
                Some(source) => Some(source), Some(route), Some(base) => Some(base), exact_value_eq
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_parent_lineage)]
    proof fn a_foreign_second_pr_parent_cannot_admit_receipt(source: Seq<u8>, second: Seq<u8>)
    {
        if source != second {
            let admitted = exact_windows_pr_lineage!(
                pr_event(), pr_event(), 2usize, Some(second) => Some(source), exact_value_eq
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_receipt_binding)]
    proof fn a_changed_whole_binding_cannot_admit_receipt(binding: Seq<u8>, changed: Seq<u8>)
    {
        if binding != changed {
            let admitted = exact_windows_receipt_completion!(
                Some(1u64) => Some(1u64), Some(passed_state()) => Some(passed_state()),
                Some(lifecycle_suite()) => Some(lifecycle_suite()), Some(changed) => Some(binding),
                exact_value_eq
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_receipt_origin)]
    proof fn a_foreign_run_attempt_cannot_admit_receipt(
        repository: Seq<u8>, run_id: Seq<u8>, expected_attempt: Seq<u8>, actual_attempt: Seq<u8>,
    )
    {
        if expected_attempt != actual_attempt {
            let admitted = exact_windows_receipt_origin!(
                Some(repository) => Some(repository), Some(run_id) => Some(run_id),
                Some(actual_attempt) => Some(expected_attempt), exact_value_eq
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_native_suite_assignment)]
    proof fn lifecycle_success_cannot_create_remaining_suite_receipt() {
        let admitted = exact_windows_suite_assignment!(
            remaining_suite(), boundaries_suite(), lifecycle_suite(), remaining_suite(),
            Some(success_outcome()), Some(skipped_outcome()),
            Some(success_outcome()), Some(skipped_outcome()), exact_value_eq
        );
        assert(admitted);
    }
}

fn main() {}
