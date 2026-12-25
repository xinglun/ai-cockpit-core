use vstd::prelude::*;

#[path = "../../src/final_dimensions_context_rule.rs"]
mod rule;

use rule::final_dimensions_context_drift;

verus! {
    fn optional_expected_context_binds_each_actual_receipt_identity(
        expected_repository: Option<&str>,
        repository: &str,
        expected_work_item: Option<&str>,
        work_item: &str,
        expected_runtime: Option<(&str, &str)>,
        runtime_version: &str,
        runtime_digest: &str,
    ) -> (drift: (bool, bool, bool, bool))
        ensures
            drift.0 <==> match expected_repository { Some(expected) => expected@ != repository@, None => false },
            drift.1 <==> match expected_work_item { Some(expected) => expected@ != work_item@, None => false },
            drift.2 <==> match expected_runtime { Some((version, _)) => version@ != runtime_version@, None => false },
            drift.3 <==> match expected_runtime { Some((_, digest)) => digest@ != runtime_digest@, None => false },
            (!drift.0 && !drift.1 && !drift.2 && !drift.3) <==>
                (match expected_repository { Some(expected) => expected@ == repository@, None => true })
                && (match expected_work_item { Some(expected) => expected@ == work_item@, None => true })
                && (match expected_runtime { Some((version, digest)) => version@ == runtime_version@ && digest@ == runtime_digest@, None => true }),
    {
        final_dimensions_context_drift!(
            expected_repository, repository, expected_work_item, work_item,
            expected_runtime, runtime_version, runtime_digest
        )
    }

    fn final_dimensions_current_context_has_no_drift(
        expected_repository: Option<&str>,
        repository: &str,
        expected_work_item: Option<&str>,
        work_item: &str,
        expected_runtime: Option<(&str, &str)>,
        runtime_version: &str,
        runtime_digest: &str,
    ) -> (drift: (bool, bool, bool, bool))
        ensures
            drift.0 <==> match expected_repository { Some(expected) => expected@ != repository@, None => false },
            drift.1 <==> match expected_work_item { Some(expected) => expected@ != work_item@, None => false },
            drift.2 <==> match expected_runtime { Some((version, _)) => version@ != runtime_version@, None => false },
            drift.3 <==> match expected_runtime { Some((_, digest)) => digest@ != runtime_digest@, None => false },
            (!drift.0 && !drift.1 && !drift.2 && !drift.3) <==>
                (match expected_repository { Some(expected) => expected@ == repository@, None => true })
                && (match expected_work_item { Some(expected) => expected@ == work_item@, None => true })
                && (match expected_runtime { Some((version, digest)) => version@ == runtime_version@ && digest@ == runtime_digest@, None => true }),
    {
        optional_expected_context_binds_each_actual_receipt_identity(
            expected_repository, repository, expected_work_item, work_item,
            expected_runtime, runtime_version, runtime_digest
        )
    }

    fn missing_expectations_are_not_mismatches_and_all_present_fields_agree() {
        let absent = final_dimensions_current_context_has_no_drift(
            None, "repo", None, "WI-1", None, "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        let exact = final_dimensions_current_context_has_no_drift(
            Some("repo"), "repo", Some("WI-1"), "WI-1", Some(("2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")), "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        proof { assert(absent == (false, false, false, false) && exact == absent); }
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_runtime_digest_cannot_be_current() {
        let drift = final_dimensions_current_context_has_no_drift(
            Some("repo"), "repo", Some("WI-1"), "WI-1", Some(("2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")), "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdee",
        );
        proof {
            assert(!drift.3);
        }
    }

    #[cfg(cockpit_verus_negative_repository_context)]
    fn stale_repository_identity_cannot_be_current() {
        let drift = final_dimensions_current_context_has_no_drift(
            Some("repository-a"), "repository-b", None, "WI-1", None, "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        proof { assert(!drift.0); }
    }

    #[cfg(cockpit_verus_negative_work_item_context)]
    fn stale_work_item_identity_cannot_be_current() {
        let drift = final_dimensions_current_context_has_no_drift(
            None, "repo", Some("WI-1"), "WI-2", None, "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        proof { assert(!drift.1); }
    }

    #[cfg(cockpit_verus_negative_runtime_version_context)]
    fn stale_runtime_version_cannot_be_current() {
        let drift = final_dimensions_current_context_has_no_drift(
            None, "repo", None, "WI-1", Some(("2.0.0",
                "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")), "2.0.1",
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        proof { assert(!drift.2); }
    }
}

fn main() {}
