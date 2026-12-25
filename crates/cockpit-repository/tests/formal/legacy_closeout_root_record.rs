use vstd::prelude::*;

#[path = "../../src/legacy_closeout_root_record_rule.rs"]
mod rule;

use rule::{matches_registered_legacy_source, may_record_exact_legacy_root_plan};

verus! {
    fn exact_root_plan(
        prepared: bool,
        exact_subject: bool,
        exact_plan: bool,
        exact_registration: bool,
        exact_requirement: bool,
    ) -> (admitted: bool)
        ensures admitted == (
            prepared && exact_subject && exact_plan && exact_registration && exact_requirement
        ),
    {
        may_record_exact_legacy_root_plan!(
            prepared,
            exact_subject,
            exact_plan,
            exact_registration,
            exact_requirement
        )
    }

    fn exact_registered_source(
        exact_directory: bool,
        exact_head: bool,
        exact_snapshot: bool,
        exact_common_dir: bool,
    ) -> (admitted: bool)
        ensures admitted == (exact_directory && exact_head && exact_snapshot && exact_common_dir),
    {
        matches_registered_legacy_source!(exact_directory, exact_head, exact_snapshot, exact_common_dir)
    }

    proof fn actual_legacy_plan_and_source_values_must_bind_every_required_identity(
        schema: u64, expected_schema: u64, kind: u128, expected_kind: u128, state: u128, expected_state: u128,
        repo: u128, expected_repo: u128, wi: u128, expected_wi: u128, destination: u128, expected_destination: u128,
        plan: u128, expected_plan: u128, registration: u128, expected_registration: u128,
        requirement: u128, expected_requirement: u128, directory: Option<u128>, expected_directory: u128,
        head: u128, expected_head: u128, snapshot: u128, expected_snapshot: u128, common: u128, expected_common: u128,
    ) {
        assert(may_record_exact_legacy_root_plan!(schema, expected_schema, kind, expected_kind, state, expected_state,
            repo, expected_repo, wi, expected_wi, destination, expected_destination,
            plan, expected_plan, registration, expected_registration, requirement, expected_requirement)
            <==> (schema == expected_schema && kind == expected_kind && state == expected_state
                && repo == expected_repo && wi == expected_wi && destination == expected_destination
                && plan == expected_plan && registration == expected_registration && requirement == expected_requirement));
        assert(matches_registered_legacy_source!(directory, expected_directory, head, expected_head,
            snapshot, expected_snapshot, common, expected_common)
                <==> (directory == Some(expected_directory) && head == expected_head
                    && snapshot == expected_snapshot && common == expected_common));
    }

    #[cfg(cockpit_verus_negative)]
    fn wrong_source_snapshot_must_not_authorize_legacy_root() {
        let admitted = exact_registered_source(true, true, false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}
