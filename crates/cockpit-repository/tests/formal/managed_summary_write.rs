use vstd::prelude::*;

#[path = "../../src/governance_controls/managed_summary_write_rule.rs"]
mod rule;
use rule::managed_summary_write_preserves_prior;

verus! {
    proof fn managed_summary_write_requires_current_custody_and_exact_predecessor(
        admission: bool, predecessor: bool,
    ) ensures
        managed_summary_write_preserves_prior!(admission, predecessor)
            <==> admission && predecessor,
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn denied_or_divergent_summary_can_be_replaced() {
        let unauthorized = managed_summary_write_preserves_prior!(false, true);
        let divergent = managed_summary_write_preserves_prior!(true, false);
        assert(unauthorized || divergent);
    }
}
