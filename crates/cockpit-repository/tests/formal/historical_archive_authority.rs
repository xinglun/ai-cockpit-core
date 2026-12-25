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

    proof fn historical_archive_matches_authority_identity_and_actual_time_bounds(
        expected: (u128, u128, u128), declared: (u128, u128, u128), action: bool,
        owner_at: i64, occurred_at: i64, deadline: Option<i64>, no_termination: bool,
    ) {
        let admitted = historical_archive_authorized!(
            expected, declared, action, owner_at, occurred_at, deadline, no_termination
        );
        let before_cutoff = match deadline {
            Some(cutoff) => occurred_at < cutoff,
            None => true,
        };
        assert(admitted <==> (expected.0 == declared.0 && expected.1 == declared.1
            && expected.2 == declared.2 && action && owner_at <= occurred_at
            && before_cutoff && no_termination));
        assert(deadline == Some(occurred_at) ==> !admitted);
        assert(expected.1 != declared.1 ==> !admitted);
        assert(owner_at > occurred_at ==> !admitted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn exact_token_allows_a_terminated_historical_grant() {
        assert(historical_archive_authorized!(true, true, true, true, false));
    }
}
