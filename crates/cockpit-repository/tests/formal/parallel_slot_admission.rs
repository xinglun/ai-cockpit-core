use vstd::prelude::*;

#[path = "../../src/repository_facade/parallel_slot_leases/admission_rule.rs"]
mod rule;
use rule::{admit_parallel_with_holder, permit_parallel_scope_change};
#[path = "../../src/parallel_slot_rule.rs"]
mod identity_rule;
use identity_rule::may_release_parallel_slot;

verus! {
    fn holder_admission(known: bool, disjoint: bool, no_declared_conflict: bool)
        -> (result: bool)
        ensures result == (known && disjoint && no_declared_conflict),
    {
        admit_parallel_with_holder!(known, disjoint, no_declared_conflict)
    }

    fn scope_change(inventory_known: bool, exact_held: bool) -> (result: bool)
        ensures result == (inventory_known && !exact_held),
    {
        permit_parallel_scope_change!(inventory_known, exact_held)
    }

    fn other_workers_continue_without_allowing_old_lease_release(
        known: bool, disjoint: bool, no_declared_conflict: bool,
        same_owner: bool, same_lease: bool,
    ) -> (allowed: (bool, bool))
        ensures
            known && disjoint && no_declared_conflict ==> allowed.0,
            !disjoint ==> !allowed.0,
            !same_lease ==> !allowed.1,
            allowed.0 <==> (known && disjoint && no_declared_conflict),
            allowed.1 <==> (same_owner && same_lease),
            !same_owner ==> !allowed.1,
    {
        (
            holder_admission(known, disjoint, no_declared_conflict),
            may_release_parallel_slot!(same_owner, same_lease),
        )
    }

    fn release_requires_the_exact_owner_and_generation(
        owner: u128, requested_owner: u128, lease: u128, requested_lease: u128,
    ) -> (allowed: bool)
        ensures
            allowed <==> (owner == requested_owner && lease == requested_lease),
            owner != requested_owner ==> !allowed,
            lease != requested_lease ==> !allowed,
    {
        may_release_parallel_slot!(owner, requested_owner, lease, requested_lease)
    }

    #[cfg(cockpit_verus_negative_parallel_old_lease)]
    fn a_delayed_release_does_not_authorize_the_replacement_generation() {
        let allowed = other_workers_continue_without_allowing_old_lease_release(
            true, true, true, true, false,
        );
        proof { assert(allowed.1); }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_overlapping_holder_never_authorizes_admission() {
        let accepted = holder_admission(true, false, true);
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative_parallel_scope_held)]
    fn a_known_holder_cannot_change_its_scope_in_place() {
        let accepted = scope_change(true, true);
        proof { assert(accepted); }
    }
}

fn main() {}
