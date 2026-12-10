use vstd::prelude::*;

#[path = "../../../cockpit-mcp/src/detected_verification_policy_rule.rs"]
mod request_rule;

#[path = "../../src/execution/fresh_reuse_receipt_rule.rs"]
mod observation_rule;

use observation_rule::fresh_reuse_receipt_observation_admissible;
use request_rule::detected_requests_profile_reuse;

verus! {
    fn explicit_mcp_request_never_enters_the_profile_reuse_route(explicit: bool) -> (selected: bool)
        ensures selected <==> !explicit,
    {
        detected_requests_profile_reuse!(explicit)
    }

    fn fresh_reuse_receipt_observation_is_conservative(
        reused: bool, reusable: bool, macos: bool, passed_untruncated: bool
    ) -> (admissible: bool)
        ensures admissible <==> (!reused && reusable && !macos && passed_untruncated),
    {
        fresh_reuse_receipt_observation_admissible!(reused, reusable, macos, passed_untruncated)
    }

    #[cfg(cockpit_verus_negative)]
    fn successful_macos_execution_cannot_mint_a_fresh_reuse_receipt() {
        let admissible = fresh_reuse_receipt_observation_is_conservative(false, true, true, true);
        proof {
            assert(admissible);
        }
    }
}

fn main() {}
