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

    #[cfg(cockpit_verus_negative)]
    fn a_changed_process_count_can_publish() {
        let publish = may_publish_exact_native_derivative(true, true, Some(2), 1);
        proof {
            assert(publish);
        }
    }
}

fn main() {}
