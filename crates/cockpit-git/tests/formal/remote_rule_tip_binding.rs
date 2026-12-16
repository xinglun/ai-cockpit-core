use vstd::prelude::*;

#[path = "../../src/remote_branch_file/rule.rs"]
mod rule;
use rule::remote_rule_tip_is_current;
#[path = "../../src/remote_ref_observation/rule.rs"]
mod observation;
use observation::{exact_branch_reply, unavailable_branch_reply};

verus! {
    fn effective_bytes_require_the_same_live_and_fetched_tip(
        observed: u64, fetched: u64, latest: u64,
    ) -> (is_current: bool)
        ensures is_current <==> observed == fetched && observed == latest,
    {
        remote_rule_tip_is_current!(observed, fetched, latest)
    }

    fn only_an_exact_valid_ref_can_be_present(exact: bool, valid: bool) -> (accepted: bool)
        ensures accepted <==> exact && valid,
    {
        exact_branch_reply!(exact, valid)
    }

    fn only_silent_exit_two_can_mean_absence(code: u8, stdout_empty: bool, stderr_empty: bool)
        -> (absent: bool)
        ensures absent <==> code == 2 && stdout_empty && stderr_empty,
    {
        unavailable_branch_reply!(code == 2, stdout_empty, stderr_empty)
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_ref_or_mismatched_fetched_tip_can_be_effective() {
        let changed = effective_bytes_require_the_same_live_and_fetched_tip(1, 1, 2);
        let wrong_fetch = effective_bytes_require_the_same_live_and_fetched_tip(1, 2, 1);
        let wrong_ref = only_an_exact_valid_ref_can_be_present(false, true);
        let unsupported_git = only_silent_exit_two_can_mean_absence(129, true, true);
        proof { assert(changed || wrong_fetch || wrong_ref || unsupported_git); }
    }
}
