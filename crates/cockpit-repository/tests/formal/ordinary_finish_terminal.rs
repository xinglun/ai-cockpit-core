use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/ordinary_finish_rule.rs"]
mod rule;

use rule::{old_finish_write_route, unbound_finish_record_present};

verus! {
    enum OldFinishWrite {
        Hold,
        RetireCommittedIntent,
        ReadCommitted,
        CommitPendingSummary,
    }

    fn select_old_finish_write(
        terminal: bool,
        prefix_complete: bool,
        explicit_native_finish: bool,
        currently_admitted: bool,
    ) -> (route: OldFinishWrite)
        ensures
            terminal ==> route is Hold,
            (route is RetireCommittedIntent) <==>
                !terminal && prefix_complete && !explicit_native_finish,
            (route is ReadCommitted) <==>
                !terminal && prefix_complete && explicit_native_finish,
            (route is CommitPendingSummary) <==>
                !terminal && !prefix_complete && explicit_native_finish && currently_admitted,
            !prefix_complete && !currently_admitted ==> route is Hold,
            !prefix_complete && !explicit_native_finish ==> route is Hold,
    {
        old_finish_write_route!(terminal, prefix_complete, explicit_native_finish, currently_admitted)
    }

    fn unbound_observation_must_hold(
        plan_exists: bool,
        terminal_exists: bool,
    ) -> (unconfirmed: bool)
        ensures
            unconfirmed <==> plan_exists || terminal_exists,
            plan_exists ==> unconfirmed,
            terminal_exists ==> unconfirmed,
    {
        unbound_finish_record_present!(plan_exists, terminal_exists)
    }

    #[cfg(cockpit_verus_negative)]
    fn terminal_finish_can_write_its_old_summary() {
        let route = select_old_finish_write(true, false, true, true);
        proof {
            assert(route is CommitPendingSummary);
        }
    }
}

fn main() {}
