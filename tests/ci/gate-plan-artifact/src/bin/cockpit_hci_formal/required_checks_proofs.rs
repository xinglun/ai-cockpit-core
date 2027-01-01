use super::*;

pub(super) const LOCAL_GATE_STOP: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/local_gate_stop.rs",
    positive: "local_gate_stop::clean_exit_requires_reap_and_bound_clean_record",
    negative: "local_gate_stop::wrapper_exit_without_a_bound_record_cannot_authorize_replay",
    assertion: "assert(!unknown)",
};

pub(super) const LOCAL_GATE_STOP_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/development_impact.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/gate_stop_rule.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "crates/cockpit-cli/tests/native_local_gate_dispatch.rs",
];

pub(super) const REQUIRED_TEST_INVENTORY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/required_test_inventory.rs",
    positive: "required_test_inventory::passed_exactly_when_bound_complete_single_ok",
    negative: "required_test_inventory::defective_evidence_never_passes",
    assertion: "assert(verdict is Passed)",
};
pub(super) const REQUIRED_TEST_INVENTORY_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/workspace_package_runner/required_tests_rule.rs",
    "crates/cockpit-cli/src/workspace_package_runner/required_tests.rs",
    "crates/cockpit-cli/src/workspace_package_runner.rs",
    "crates/cockpit-cli/tests/workspace_package_runner.rs",
    "tests/ci/workspace_required_tests.json",
];

pub(super) const REQUIRED_TEST_ABSENT_TARGET_NEGATIVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/required_test_inventory.rs",
    positive: "required_test_inventory::passed_exactly_when_bound_complete_single_ok",
    negative: "required_test_inventory::unstarted_is_not_run_but_absent_target_fails",
    assertion: "assert(verdict is NotRun)",
};

pub(super) const REQUIRED_TEST_ROWS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/required_test_rows.rs",
    positive: "required_test_rows::preserved_row_is_kept",
    negative: "required_test_rows::lost_or_narrowed_row_is_violation_unless_corrected",
    assertion: "assert(verdict is Kept)",
};
pub(super) const REQUIRED_TEST_ROWS_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/guardrail/required_test_rows_rule.rs",
    "crates/cockpit-verification/src/guardrail.rs",
    "crates/cockpit-verification/src/guardrail/tests.rs",
    "tests/ci/workspace_required_tests.json",
];

pub(super) const OWED_CHECKS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/owed_checks.rs",
    positive: "owed_checks::covered_exactly_when_all_names_passed",
    negative: "owed_checks::selection_or_partial_result_never_covers",
    assertion: "assert(verdict is Covered)",
};
pub(super) const OWED_CHECKS_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/workspace_package_runner/owed_checks_rule.rs",
    "crates/cockpit-cli/src/workspace_package_runner/required_tests_rule.rs",
    "crates/cockpit-cli/src/workspace_package_runner/required_tests.rs",
    "crates/cockpit-cli/src/workspace_package_runner/hosted_source_impact.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/workspace_package_runner.rs",
    "crates/cockpit-cli/tests/workspace_package_runner.rs",
    "tests/ci/workspace_required_tests.json",
    "crates/cockpit-cli/src/local_repository_gates/admitted_phase_tests.rs",
    "crates/cockpit-cli/tests/prerequisite_observation_exit.rs",
    "crates/cockpit-cli/src/local_repository_gates/owed_workspace.rs",
    "crates/cockpit-cli/tests/native_local_gate_dispatch.rs",
];

pub(super) const OWED_PREREQUISITE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/owed_checks.rs",
    positive: "owed_checks::covered_exactly_when_all_names_passed",
    negative: "owed_checks::unproven_prerequisite_never_covers",
    assertion: "assert(verdict is Covered)",
};

pub(super) const OWED_ABSENT_TARGET_NEGATIVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/owed_checks.rs",
    positive: "owed_checks::covered_exactly_when_all_names_passed",
    negative: "owed_checks::absent_target_is_not_not_run",
    assertion: "assert(verdict is NotRun)",
};
