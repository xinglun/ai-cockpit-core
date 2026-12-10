use vstd::prelude::*;

#[path = "../../src/collaboration/dependency_cycle_rule.rs"]
mod rule;
use rule::{dependency_component_blocks, dependency_graph_claim};

verus! {
    fn claim(seen: bool) -> (result: (bool, bool))
        ensures
            result.0 == !seen,
            result.1,
    {
        dependency_graph_claim!(seen)
    }

    fn blocks_component(members: usize, self_edge: bool) -> (blocks: bool)
        ensures
            members > 1 ==> blocks,
            members == 1 ==> (blocks == self_edge),
    {
        dependency_component_blocks!(members, self_edge)
    }

    fn revisiting_a_discovered_node_does_not_schedule_more_work() {
        let first = claim(false);
        let retry = claim(first.1);
        let retry_again = claim(retry.1);
        proof {
            assert(first.0 && !retry.0 && !retry_again.0);
        }
    }

    fn a_standalone_node_is_not_a_cycle_without_its_own_edge() {
        let ordinary = blocks_component(1, false);
        let self_cycle = blocks_component(1, true);
        let mutual = blocks_component(2, false);
        proof {
            assert(!ordinary && self_cycle && mutual);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn revisiting_an_already_seen_node_cannot_schedule_it() {
        let first = claim(false);
        let retry = claim(first.1);
        proof { assert(retry.0); }
    }

    #[cfg(cockpit_verus_negative_cycle_scope)]
    fn an_unrelated_singleton_cannot_be_cycle_blocked() {
        let ordinary = blocks_component(1, false);
        proof { assert(ordinary); }
    }
}

fn main() {}
