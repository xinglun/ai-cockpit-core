use vstd::prelude::*;

#[path = "../../../cockpit-protocol/src/verification_timeout_rule.rs"]
mod verification_timeout_rule;
pub use verification_timeout_rule::MAX_VERIFICATION_TIMEOUT_SECONDS;

#[path = "../../src/workspace_package_runner/timeout_policy.rs"]
mod rule;

use rule::checked_workspace_timeout;

verus! {
    fn select_timeout(requested: u64) -> (selected: Option<u64>)
        ensures
            selected.is_some() <==> 1 <= requested <= 900,
            selected.is_some() ==> selected.unwrap() == requested,
    {
        checked_workspace_timeout!(requested)
    }

    #[cfg(cockpit_verus_negative)]
    fn an_over_budget_request_can_start() {
        let selected = select_timeout(901);
        proof {
            assert(selected.is_some());
        }
    }
}

fn main() {}
