use vstd::prelude::*;

#[path = "../../src/lifecycle/process_cleanup_projection_rule.rs"]
mod rule;

use rule::{process_cleanup_may_contact_owner, process_cleanup_projection_allowed};

verus! {
    fn may_update_current_entry(
        bound_reply_reports_reaped: bool,
        execution: Option<u64>,
        expected_execution: u64,
        node: Option<u64>,
        expected_node: u64,
        process: Option<u64>,
        expected_process: u64,
    ) -> (write_reaped: bool)
        ensures
            write_reaped <==> (
                bound_reply_reports_reaped
                && execution == Some(expected_execution)
                && node == Some(expected_node)
                && process == Some(expected_process)
            ),
            !bound_reply_reports_reaped ==> !write_reaped,
            (execution != Some(expected_execution) || node != Some(expected_node)
                || process != Some(expected_process)) ==> !write_reaped,
    {
        process_cleanup_projection_allowed!(
            bound_reply_reports_reaped,
            execution,
            expected_execution,
            node,
            expected_node,
            process,
            expected_process
        )
    }

    fn may_contact_owner(active: bool, currently_authorized: bool) -> (allowed: bool)
        ensures
            allowed <==> active && currently_authorized,
            !active ==> !allowed,
            !currently_authorized ==> !allowed,
    {
        process_cleanup_may_contact_owner!(active, currently_authorized)
    }

    #[cfg(cockpit_verus_negative_archived_process_owner)]
    fn archived_record_with_current_grant_cannot_contact_owner() {
        let allowed = may_contact_owner(false, true);
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative)]
    fn wrong_node_must_not_be_marked_reaped() {
        let allowed = may_update_current_entry(true, Some(5), 5, Some(8), 9, Some(12), 12);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
