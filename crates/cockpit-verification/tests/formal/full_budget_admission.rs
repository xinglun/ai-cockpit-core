use vstd::prelude::*;

#[path = "../../src/execution/full_budget_admission_rule.rs"]
mod rule;

use rule::full_budget_admission;

verus! {
    fn full_budget_admission_stops_scanning_until_active_reservations_drain(
        ordered: bool,
        requested: usize,
        available: usize,
        budget: usize,
    ) -> (decision: (bool, bool))
        requires 0 < requested <= budget, available <= budget
        ensures
            decision.0 <==> requested <= available,
            decision.1 <==> (ordered && requested == budget && available < budget),
            !ordered ==> !decision.1,
            available == budget ==> decision.0 && !decision.1,
    {
        full_budget_admission!(ordered, requested, available, budget)
    }

    #[cfg(cockpit_verus_negative)]
    fn later_shared_admission_cannot_overtake_a_pending_full_budget_reservation() {
        let decision = full_budget_admission_stops_scanning_until_active_reservations_drain(
            true, 3, 1, 3
        );
        proof {
            assert(!decision.1);
        }
    }
}
