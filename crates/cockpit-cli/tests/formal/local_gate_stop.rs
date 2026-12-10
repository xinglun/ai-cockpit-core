use vstd::prelude::*;

#[path = "../../src/local_repository_gates/gate_stop_rule.rs"]
mod rule;

use rule::gate_stop_unconfirmed;

verus! {
    fn clean_exit_requires_reap_and_bound_clean_record(reaped: bool, bound_clean_record: bool) -> (unknown: bool)
        ensures unknown <==> !(reaped && bound_clean_record),
    {
        gate_stop_unconfirmed!(reaped, bound_clean_record)
    }

    #[cfg(cockpit_verus_negative)]
    fn wrapper_exit_without_a_bound_record_cannot_authorize_replay() {
        let unknown = clean_exit_requires_reap_and_bound_clean_record(true, false);
        proof { assert(!unknown); }
    }
}

fn main() {}
