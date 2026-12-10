use vstd::prelude::*;

#[path = "../../src/file_size_exit_rule.rs"]
mod rule;

use rule::{file_size_exit, retains_core_size_policy};

verus! {
    enum FileSizeExit {
        Continue,
        RetryObservation,
        RepairAndRetry,
    }

    fn select_file_size_exit(hard: bool, observed: bool, oversized: bool) -> (exit: FileSizeExit)
        ensures
            (exit is RetryObservation) <==> hard && !observed,
            (exit is RepairAndRetry) <==> hard && observed && oversized,
            (exit is Continue) <==> !hard || (observed && !oversized),
    {
        file_size_exit!(hard, observed, oversized)
    }

    fn either_committed_identity_retains_the_fixed_core_budget(
        baseline_is_core: bool,
        candidate_is_core: bool,
    ) -> (required: bool)
        ensures
            baseline_is_core ==> required,
            candidate_is_core ==> required,
            required ==> baseline_is_core || candidate_is_core,
    {
        retains_core_size_policy!(baseline_is_core, candidate_is_core)
    }

    fn a_repaired_file_can_continue_in_the_same_flow() {
        let initial = select_file_size_exit(true, true, true);
        let repaired = select_file_size_exit(true, true, false);
        let recovered = select_file_size_exit(true, true, false);
        proof {
            assert(initial is RepairAndRetry);
            assert(repaired is Continue);
            assert(recovered is Continue);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_unobserved_hard_gate_can_continue() {
        let exit = select_file_size_exit(true, false, false);
        proof {
            assert(exit is Continue);
        }
    }
}

fn main() {}
