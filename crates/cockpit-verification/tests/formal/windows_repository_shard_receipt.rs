use vstd::prelude::*;

#[path = "../../../cockpit-cli/src/windows_suite_receipt_rule.rs"]
mod rule;

use rule::may_record_windows_suite;

verus! {
    fn receipt_requires_current_binding_and_both_repository_shards(
        current_revision_bound: bool,
        repository_suite: bool,
        first_passed: bool,
        second_passed: bool,
    ) -> (admitted: bool)
        ensures
            admitted <==> (current_revision_bound && (!repository_suite || (first_passed && second_passed))),
            admitted && repository_suite ==> first_passed && second_passed,
            !current_revision_bound ==> !admitted,
    {
        may_record_windows_suite!(current_revision_bound, repository_suite, first_passed, second_passed)
    }

    #[cfg(cockpit_verus_negative)]
    fn one_successful_shard_cannot_create_a_repository_receipt() {
        let admitted = receipt_requires_current_binding_and_both_repository_shards(true, true, true, false);
        proof {
            assert(admitted);
        }
    }
}
