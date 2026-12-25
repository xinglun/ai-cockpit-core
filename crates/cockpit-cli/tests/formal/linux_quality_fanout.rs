#[path = "../../src/local_repository_gates/hosted/linux_fanout_rule.rs"]
#[macro_use]
mod linux_fanout_rule;

use vstd::prelude::*;

verus! {
    spec fn exact_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn match_each_lane(
        schemas: (u32, u32),
        observed: ((Seq<u8>, Seq<u8>), (Seq<u8>, Seq<u8>)),
        expected: ((Seq<u8>, Seq<u8>), (Seq<u8>, Seq<u8>)),
    ) -> (matched: bool)
        ensures
            matched <==> schemas.0 == 1 && schemas.1 == 1
                && observed.0.0 == expected.0.0 && observed.1.0 == expected.1.0
                && observed.0.1 == expected.0.1 && observed.1.1 == expected.1.1,
    {
        linux_fanout_lane_matches!(
            schemas.0, observed.0.0, expected.0.0, observed.0.1, expected.0.1, exact_bytes
        ) && linux_fanout_lane_matches!(
            schemas.1, observed.1.0, expected.1.0, observed.1.1, expected.1.1, exact_bytes
        )
    }

    proof fn owned_execution_matches_exact_command_and_terminal<E>(
        node: Seq<u8>, expected_node: Seq<u8>, digest: Seq<u8>, expected_digest: Seq<u8>,
        spawned: bool, passed: bool, timed_out: bool, exit: Option<i32>, signal: Option<i32>,
        uncertainty: Option<E>, capture_complete: bool,
    ) -> (matched: bool)
        ensures matched <==> node == expected_node && digest == expected_digest
            && spawned && passed && !timed_out && exit == Some(0)
            && signal.is_none() && uncertainty.is_none() && capture_complete,
    {
        linux_fanout_execution_matches!(
            node, expected_node, digest, expected_digest, spawned, passed, timed_out, exit,
            signal, uncertainty, capture_complete, exact_bytes
        )
    }

    #[cfg(cockpit_verus_negative)]
    proof fn mismatched_workspace_leaves_quality_unverified() {
        let main = seq![109u8,97u8,105u8,110u8];
        let workspace = seq![119u8,115u8];
        let main_digest = Seq::<u8>::new(64, |i: int| 97u8);
        let expected_digest = Seq::<u8>::new(64, |i: int| 98u8);
        let foreign_digest = Seq::<u8>::new(64, |i: int| 99u8);
        let matched = match_each_lane((1, 1), ((main, main_digest), (workspace, foreign_digest)),
            ((main, main_digest), (workspace, expected_digest)));
        assert(matched);
    }
}

fn main() {}
