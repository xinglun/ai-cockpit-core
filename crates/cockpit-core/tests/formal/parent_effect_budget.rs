use vstd::prelude::*;

#[path = "../../src/governance/parent_effect_budget/rule.rs"]
mod rule;
use rule::parent_spend_decision;

verus! {
    enum ParentSlotFact { InstalledHere, ExactExisting, OtherOperation, Unknown }
    enum ParentSpendDecision { InvokeOnce, ObserveOnly, Exhausted, Unavailable, NotEnrolled }

    fn only_admitted_successful_atomic_install_may_invoke(
        enrolled: bool, slot: ParentSlotFact,
    ) -> (next: ParentSpendDecision)
        ensures
            (next == ParentSpendDecision::InvokeOnce) <==> (enrolled && slot == ParentSlotFact::InstalledHere),
            next == ParentSpendDecision::NotEnrolled <==> !enrolled,
            enrolled && slot == ParentSlotFact::ExactExisting ==> next == ParentSpendDecision::ObserveOnly,
            enrolled && slot == ParentSlotFact::OtherOperation ==> next == ParentSpendDecision::Exhausted,
            enrolled && slot == ParentSlotFact::Unknown ==> next == ParentSpendDecision::Unavailable,
    {
        parent_spend_decision!(enrolled, slot)
    }

    proof fn one_atomic_no_replace_install_admits_at_most_one_sibling(
        left: ParentSlotFact, right: ParentSlotFact,
        left_route: ParentSpendDecision, right_route: ParentSpendDecision,
    )
        requires
            !(left == ParentSlotFact::InstalledHere && right == ParentSlotFact::InstalledHere),
            (left_route == ParentSpendDecision::InvokeOnce) <==> (left == ParentSlotFact::InstalledHere),
            (right_route == ParentSpendDecision::InvokeOnce) <==> (right == ParentSlotFact::InstalledHere),
        ensures !(left_route == ParentSpendDecision::InvokeOnce && right_route == ParentSpendDecision::InvokeOnce),
    {}

    #[cfg(cockpit_verus_negative)]
    fn an_unknown_or_retaken_attempt_cannot_reopen_the_parent_debit() {
        let retry = only_admitted_successful_atomic_install_may_invoke(true, ParentSlotFact::ExactExisting);
        let unknown = only_admitted_successful_atomic_install_may_invoke(true, ParentSlotFact::Unknown);
        proof {
            assert(unknown == ParentSpendDecision::Unavailable);
            assert(retry == ParentSpendDecision::InvokeOnce);
        }
    }
}

fn main() {}
