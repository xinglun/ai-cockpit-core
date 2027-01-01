use vstd::prelude::*;

#[path = "../../src/workflow_structure/deadlines/linux_diagnostic_budget_rule.rs"]
mod rule;
use rule::linux_diagnostic_budget;

verus! {
    fn linux_diagnostic_budget_preserves_step_and_cleanup(
        owner: u16, setup: u16, prep: u16, build: u16, cleanup: u16, floor: u16,
    ) -> (result: (u32, u32))
        ensures
            result.0 == owner as int + cleanup as int,
            result.1 == vstd::math::max(floor as int,
                owner as int + 4 * setup as int + prep as int + build as int + 3 * cleanup as int),
            result.1 >= result.0 as int + 4 * setup as int + prep as int + build as int + 2 * cleanup as int,
    {
        linux_diagnostic_budget!(owner, setup, prep, build, cleanup, floor)
    }

    #[cfg(cockpit_verus_negative)]
    fn linux_diagnostic_budget_cannot_omit_cleanup_margin() {
        let (step, job) = linux_diagnostic_budget!(90u16, 10u16, 10u16, 25u16, 10u16, 135u16);
        assert(job < step + 95);
    }
}
