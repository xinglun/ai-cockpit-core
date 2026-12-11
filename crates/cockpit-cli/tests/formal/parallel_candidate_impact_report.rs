use vstd::prelude::*;

#[path = "../../src/local_repository_gates/impact_handoff_rule.rs"]
mod rule;
use rule::{may_accept_prelaunch_refusal, may_report_gate_omission};

verus! {
    fn omission_requires_current_unselected_impact(current: bool, incremental: bool, selected: bool) -> (omitted: bool)
        ensures
            omitted <==> current && incremental && !selected,
            !current || !incremental || selected ==> !omitted,
    {
        may_report_gate_omission!(current, incremental, selected)
    }

    fn recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(exact: bool, no_spawn: bool, no_cleanup: bool) -> (accepted: bool)
        ensures
            accepted <==> exact && no_spawn && no_cleanup,
            !exact || !no_spawn || !no_cleanup ==> !accepted,
    {
        may_accept_prelaunch_refusal!(exact, no_spawn, no_cleanup)
    }

    #[cfg(cockpit_verus_prelaunch_negative)]
    fn missing_native_prelaunch_record_can_prove_no_spawn() {
        let accepted = recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(false, true, true);
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_candidate_can_claim_an_omitted_gate() {
        let omitted = omission_requires_current_unselected_impact(false, true, false);
        proof { assert(omitted); }
    }
}

fn main() {}
