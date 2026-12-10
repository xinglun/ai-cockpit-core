use vstd::prelude::*;

#[path = "../../src/lifecycle/process_cleanup_projection_rule.rs"]
mod rule;

use rule::process_cleanup_projection_allowed;

verus! {
    fn may_update_current_entry(
        bound_reply_reports_reaped: bool,
        execution_matches: bool,
        node_matches: bool,
        process_matches: bool,
    ) -> (write_reaped: bool)
        ensures
            write_reaped <==> (
                bound_reply_reports_reaped && execution_matches && node_matches && process_matches
            ),
            !bound_reply_reports_reaped ==> !write_reaped,
            (!execution_matches || !node_matches || !process_matches) ==> !write_reaped,
    {
        process_cleanup_projection_allowed!(
            bound_reply_reports_reaped,
            execution_matches,
            node_matches,
            process_matches
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn wrong_node_must_not_be_marked_reaped() {
        let allowed = may_update_current_entry(true, true, false, true);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
