use vstd::prelude::*;

#[path = "../../src/execution/retained_owner_request_rule.rs"]
mod rule;

use rule::{exact_cleanup_binding, may_publish_retained_cleanup_request};

verus! {
    fn exact_prepared_request_can_publish_once(
        owner_exact: bool,
        request_exact: bool,
        response_absent: bool,
    ) -> (allowed: bool)
        ensures
            allowed ==> owner_exact && request_exact && response_absent,
            owner_exact && request_exact && response_absent ==> allowed,
    {
        may_publish_retained_cleanup_request!(owner_exact, request_exact, response_absent)
    }

    fn prepared_owner_and_request_binding_must_match_exactly(
        expected: u64, owner: Option<u64>, prepared_request: Option<u64>,
        request_synced: bool, response_absent: bool,
    ) -> (allowed: bool)
        ensures
            allowed <==> owner == Some(expected) && prepared_request == Some(expected)
                && request_synced && response_absent,
    {
        may_publish_retained_cleanup_request!(
            exact_cleanup_binding!(owner, expected),
            exact_cleanup_binding!(prepared_request, expected) && request_synced,
            response_absent
        )
    }

    #[cfg(cockpit_verus_negative_request_binding)]
    fn another_prepared_request_cannot_publish_current_cleanup() {
        let allowed = prepared_owner_and_request_binding_must_match_exactly(
            1, Some(1), Some(2), true, true,
        );
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_or_finished_request_cannot_publish() {
        let allowed = exact_prepared_request_can_publish_once(true, true, false);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
