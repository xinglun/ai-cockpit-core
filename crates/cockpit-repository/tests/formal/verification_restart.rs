use vstd::prelude::*;

#[allow(dead_code, unused_imports)]
#[path = "../../src/verification_restart_rule.rs"]
mod rule;

use rule::{exact_node_restart_allowed, owned_timeout_wait_is_bound};

verus! {
    fn may_admit_exact_node(
        dispatch_established: bool,
        terminal_bound: bool,
        owned_cleanup_released: bool,
    ) -> (allowed: bool)
        ensures
            allowed <==> !dispatch_established || (terminal_bound && owned_cleanup_released),
            !dispatch_established ==> allowed,
            dispatch_established && !terminal_bound ==> !allowed,
            dispatch_established && !owned_cleanup_released ==> !allowed,
            dispatch_established && terminal_bound && owned_cleanup_released ==> allowed,
    {
        exact_node_restart_allowed!(dispatch_established, terminal_bound, owned_cleanup_released)
    }

    fn may_bind_timeout_wait(
        managed: bool,
        timed_out: bool,
        failed: bool,
        no_exit: bool,
        wait_signal: bool,
        clean: bool,
    ) -> (bound: bool)
        ensures
            bound <==> managed && timed_out && failed && no_exit && wait_signal && clean,
            !wait_signal || !clean || !managed ==> !bound,
    {
        owned_timeout_wait_is_bound!(managed, timed_out, failed, no_exit, wait_signal, clean)
    }

    #[cfg(cockpit_verus_negative_timeout_cleanup)]
    fn timeout_with_unknown_cleanup_can_bind() {
        let bound = may_bind_timeout_wait(true, true, true, true, true, false);
        proof { assert(bound); }
    }

    #[cfg(cockpit_verus_negative_timeout_wait)]
    fn timeout_without_native_wait_can_bind() {
        let bound = may_bind_timeout_wait(true, true, true, true, false, true);
        proof { assert(bound); }
    }

    #[cfg(cockpit_verus_negative)]
    fn previously_dispatched_unknown_can_repeat() {
        let allowed = may_admit_exact_node(true, false, true);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
