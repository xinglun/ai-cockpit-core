use vstd::prelude::*;

#[path = "../../src/task_authorization/historical_archive/historical_archive_rule.rs"]
mod historical_archive_rule;
use historical_archive_rule::historical_archive_authorized;

verus! {
    proof fn protected_archive_requires_exact_review_and_active_authority(
        exact: bool, action: bool, reviewed: bool, fresh: bool, no_termination: bool,
    ) {
        let accepted = historical_archive_authorized!(exact, action, reviewed, fresh, no_termination);
        assert(accepted == (exact && action && reviewed && fresh && no_termination));
        assert(!historical_archive_authorized!(exact, action, reviewed, fresh, false));
        assert(!historical_archive_authorized!(exact, action, reviewed, false, no_termination));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn exact_token_allows_a_terminated_historical_grant() {
        assert(historical_archive_authorized!(true, true, true, true, false));
    }
}
