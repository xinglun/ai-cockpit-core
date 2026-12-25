use vstd::prelude::*;

#[path = "../../src/execution/full_budget_admission_rule.rs"]
mod rule;

use rule::{acquire_resource_holder, full_budget_admission, ready_candidate_admission, release_resource_holder, resource_units_remaining, resource_units_reserved};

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

    fn scheduler_reservation_balance_preserves_budget(
        ordered: bool,
        budget: usize,
        reserved: usize,
        requested: usize,
        released: usize,
    ) -> (answer: (usize, bool, bool, usize, usize))
        requires reserved <= budget, 0 < requested <= budget, released <= reserved,
        ensures
            answer.0 == budget - reserved,
            answer.1 <==> requested <= budget - reserved,
            answer.2 <==> ordered && requested == budget && reserved > 0,
            answer.3 <= budget,
            answer.1 ==> answer.3 == reserved + requested,
            !answer.1 ==> answer.3 == reserved,
            answer.4 == reserved - released,
            ordered && requested == budget && reserved > 0 ==> !answer.1 && answer.2,
    {
        let available = resource_units_remaining!(budget, reserved);
        let (admit, drain) = full_budget_admission!(ordered, requested, available, budget);
        let after_admit = if admit {
            resource_units_reserved!(reserved, requested)
        } else {
            reserved
        };
        let after_complete = resource_units_remaining!(reserved, released);
        (available, admit, drain, after_admit, after_complete)
    }

    struct ResourceHolder<T> {
        resource_weight: usize,
        command_identity: T,
    }

    fn acquire_holder_and_release_same_exact_weight<T>(
        budget: usize, reserved: usize, command: ResourceHolder<T>,
    ) -> (answer: (usize, usize, ResourceHolder<T>))
        requires reserved <= budget, 0 < command.resource_weight <= budget - reserved,
        ensures
            answer.0 == reserved + command.resource_weight,
            answer.0 <= budget,
            answer.1 == reserved,
            answer.2 == command,
    {
        let (acquired, holder) = acquire_resource_holder!(reserved, command);
        let (released, completed) = release_resource_holder!(acquired, holder);
        (acquired, released, completed)
    }

    spec fn total_holder_weight(weights: Seq<usize>) -> nat
        decreases weights.len(),
    {
        if weights.len() == 0 { 0 }
        else { weights.last() as nat + total_holder_weight(weights.drop_last()) }
    }

    proof fn removing_holder_preserves_total(weights: Seq<usize>, index: int)
        requires 0 <= index < weights.len(),
        ensures total_holder_weight(weights.remove(index)) + weights[index] == total_holder_weight(weights),
        decreases weights.len(),
    {
        if index == weights.len() - 1 {
            assert(weights.remove(index) =~= weights.drop_last());
            assert(weights[index] == weights.last());
        } else {
            removing_holder_preserves_total(weights.drop_last(), index);
            assert(weights.remove(index).drop_last() =~= weights.drop_last().remove(index));
            assert(weights.remove(index).last() == weights.last());
            assert(weights.drop_last()[index] == weights[index]);
        }
    }

    fn reserve_preserves_total_of_original_and_new_holders<T>(
        budget: usize, reserved: usize, command: ResourceHolder<T>, Ghost(weights): Ghost<Seq<usize>>,
    ) -> (answer: (usize, ResourceHolder<T>))
        requires
            reserved <= budget,
            reserved == total_holder_weight(weights),
            0 < command.resource_weight <= budget - reserved,
        ensures
            answer.0 == total_holder_weight(weights.push(command.resource_weight)),
            answer.0 <= budget,
            answer.1 == command,
    {
        let answer = acquire_resource_holder!(reserved, command);
        proof {
            assert(weights.push(command.resource_weight).drop_last() =~= weights);
            assert(weights.push(command.resource_weight).last() == command.resource_weight);
        }
        answer
    }

    fn completion_preserves_total_of_every_other_holder<T>(
        reserved: usize, holder: ResourceHolder<T>, Ghost(weights): Ghost<Seq<usize>>, Ghost(index): Ghost<int>,
    ) -> (answer: (usize, ResourceHolder<T>))
        requires
            0 <= index < weights.len(),
            reserved == total_holder_weight(weights),
            holder.resource_weight == weights[index],
        ensures
            answer.0 == total_holder_weight(weights.remove(index)),
            answer.1 == holder,
    {
        proof { removing_holder_preserves_total(weights, index); }
        release_resource_holder!(reserved, holder)
    }

    spec fn ready_can_reserve(weight: Option<usize>, available: usize) -> bool {
        match weight {
            Some(weight) => weight <= available,
            None => false,
        }
    }

    spec fn ready_must_drain(
        ordered: bool, weight: Option<usize>, available: usize, budget: usize,
    ) -> bool {
        match weight {
            Some(weight) => ordered && weight == budget && weight > available,
            None => false,
        }
    }

    fn scan_exact_ready_queue(
        ordered: bool, weights: Vec<Option<usize>>, available: usize, budget: usize,
    ) -> (answer: (Option<usize>, Option<usize>))
        requires available <= budget,
        ensures
            match answer {
                (Some(selected), None) => selected < weights@.len()
                    && ready_can_reserve(weights@[selected as int], available)
                    && (forall |i: int| 0 <= i < selected ==> !ready_can_reserve(#[trigger] weights@[i], available)
                        && !ready_must_drain(ordered, weights@[i], available, budget)),
                (None, Some(blocked)) => blocked < weights@.len()
                    && ready_must_drain(ordered, weights@[blocked as int], available, budget)
                    && (forall |i: int| 0 <= i < blocked ==> !ready_can_reserve(#[trigger] weights@[i], available)
                        && !ready_must_drain(ordered, weights@[i], available, budget)),
                (None, None) => forall |i: int| 0 <= i < weights@.len()
                    ==> !ready_can_reserve(#[trigger] weights@[i], available)
                        && !ready_must_drain(ordered, weights@[i], available, budget),
                (Some(_), Some(_)) => false,
            },
    {
        let mut index = 0usize;
        while index < weights.len()
            invariant
                index <= weights.len(),
                forall |i: int| 0 <= i < index ==> !ready_can_reserve(#[trigger] weights@[i], available)
                    && !ready_must_drain(ordered, weights@[i], available, budget),
            decreases weights.len() - index,
        {
            let weight = weights[index];
            let (reserve, drain) = ready_candidate_admission!(ordered, weight, available, budget);
            if reserve {
                return (Some(index), None);
            }
            if drain {
                return (None, Some(index));
            }
            index += 1;
        }
        (None, None)
    }

    #[cfg(cockpit_verus_negative_ready_scan)]
    fn later_available_shared_weight_cannot_overtake_earlier_exclusive_drain() {
        let mut weights = Vec::new();
        weights.push(None);
        weights.push(Some(3usize));
        weights.push(Some(1usize));
        let answer = scan_exact_ready_queue(true, weights, 1, 3);
        proof { assert(answer.0 == Some(2)); }
    }

    #[cfg(cockpit_verus_negative_other_holder_balance)]
    fn completing_one_holder_cannot_release_the_other_active_holders() {
        let holder = ResourceHolder { resource_weight: 2, command_identity: 7u64 };
        let ghost weights = seq![1usize, 2usize, 1usize];
        let ghost index = 1int;
        proof {
            reveal_with_fuel(total_holder_weight, 4);
            assert(weights.drop_last() =~= seq![1usize, 2usize]);
            assert(weights.drop_last().drop_last() =~= seq![1usize]);
            assert(weights.drop_last().drop_last().drop_last() =~= Seq::<usize>::empty());
            assert(total_holder_weight(weights) == 4);
        }
        let answer = completion_preserves_total_of_every_other_holder(4, holder, Ghost(weights), Ghost(index));
        proof { assert(answer.0 == 0); }
    }

    #[cfg(cockpit_verus_negative_holder_release)]
    fn completed_holder_cannot_release_another_weight() {
        let holder = ResourceHolder { resource_weight: 2, command_identity: 7u64 };
        let answer = acquire_holder_and_release_same_exact_weight(4, 1, holder);
        proof { assert(answer.1 == 0); }
    }

    #[cfg(cockpit_verus_negative_reservation_balance)]
    fn admitted_weight_cannot_exceed_total_resource_budget() {
        let answer = scheduler_reservation_balance_preserves_budget(true, 3, 2, 2, 0);
        proof { assert(answer.1 || answer.3 > 3); }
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
