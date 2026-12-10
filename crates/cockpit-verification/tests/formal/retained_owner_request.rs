use vstd::prelude::*;

#[path = "../../src/execution/retained_owner_request_rule.rs"]
mod rule;

use rule::may_publish_retained_cleanup_request;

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

    #[cfg(cockpit_verus_negative)]
    fn unknown_or_finished_request_cannot_publish() {
        let allowed = exact_prepared_request_can_publish_once(true, true, false);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
