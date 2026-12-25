use vstd::prelude::*;

#[path = "../../src/remote_branch_file/rule.rs"]
mod rule;
use rule::remote_rule_tip_is_current;
#[path = "../../src/remote_ref_observation/rule.rs"]
mod observation;
use observation::{exact_branch_reply, unavailable_branch_reply};

verus! {
    spec fn exact_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }
    spec fn empty_bytes(value: Seq<u8>) -> bool { value.len() == 0 }
    spec fn hexadecimal(byte: u8) -> bool {
        (48 <= byte <= 57) || (65 <= byte <= 70) || (97 <= byte <= 102)
    }
    spec fn valid_oid(oid: Seq<u8>) -> bool {
        (oid.len() == 40 || oid.len() == 64)
            && forall|i: int| 0 <= i < oid.len() ==> hexadecimal(oid[i])
    }

    proof fn effective_bytes_require_the_same_live_and_fetched_tip(
        observed: Seq<u8>, fetched: Seq<u8>, latest: Seq<u8>,
    ) -> (is_current: bool)
        ensures is_current <==> observed == fetched && observed == latest,
    {
        remote_rule_tip_is_current!(observed, fetched, latest, exact_bytes)
    }

    proof fn only_an_exact_valid_ref_can_be_present(
        expected: Seq<u8>, observed: Seq<u8>, oid: Seq<u8>,
    ) -> (accepted: bool)
        ensures accepted <==> expected == observed && (oid.len() == 40 || oid.len() == 64)
            && (forall|i: int| 0 <= i < oid.len() ==>
                ((48 <= #[trigger] oid[i] <= 57) || (65 <= oid[i] <= 70) || (97 <= oid[i] <= 102))),
    {
        exact_branch_reply!(expected, observed, oid, exact_bytes, valid_oid)
    }

    proof fn only_silent_exit_two_can_mean_absence(code: Option<i32>, stdout: Seq<u8>, stderr: Seq<u8>)
        -> (absent: bool)
        ensures absent <==> code == Some(2) && stdout.len() == 0 && stderr.len() == 0,
    {
        unavailable_branch_reply!(code, stdout, stderr, empty_bytes)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn changed_ref_or_mismatched_fetched_tip_can_be_effective() {
        let original = Seq::<u8>::new(40, |i: int| 97u8);
        let updated = Seq::<u8>::new(40, |i: int| 98u8);
        let expected = seq![114u8,101u8,102u8,115u8,47u8,104u8,101u8,97u8,100u8,115u8,47u8,97u8];
        let other = seq![114u8,101u8,102u8,115u8,47u8,104u8,101u8,97u8,100u8,115u8,47u8,98u8];
        let changed = effective_bytes_require_the_same_live_and_fetched_tip(original, original, updated);
        let wrong_fetch = effective_bytes_require_the_same_live_and_fetched_tip(original, updated, original);
        let wrong_ref = only_an_exact_valid_ref_can_be_present(expected, other, original);
        let unsupported_git = only_silent_exit_two_can_mean_absence(Some(129), Seq::<u8>::empty(), Seq::<u8>::empty());
        assert(changed || wrong_fetch || wrong_ref || unsupported_git);
    }
}

fn main() {}
