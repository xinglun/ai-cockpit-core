pub(crate) use cockpit_verification::workflow_structure::WINDOWS_REPOSITORY_LIBRARY_SHARDS;

pub(crate) fn windows_workflow_cargo_command(command: &str) -> Option<&str> {
    let arguments = command
        .strip_prefix(r#"'& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe" check-command "#)?
        .strip_suffix('\'')?;
    arguments
        .strip_prefix("-- ")
        .or_else(|| arguments.strip_prefix("--require-test-result -- "))
}

pub(crate) fn windows_workflow_suite(cargo: &str) -> &'static str {
    if WINDOWS_REPOSITORY_LIBRARY_SHARDS
        .iter()
        .any(|(_, command)| *command == cargo)
    {
        "repository-library"
    } else {
        "boundaries"
    }
}

pub(crate) const WINDOWS_WORKFLOW_COMMANDS: [&str; 15] = [
    "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings",
    "cargo test --locked -p cockpit-release --test archive",
    "cargo test --locked -p cockpit-agent --all-targets",
    "cargo test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1",
    "cargo test --locked -p cockpit-cli --test verify wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item -- --exact --test-threads=1",
    "cargo test --locked -p cockpit-cli --test usage process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged -- --exact --test-threads=1",
    "cargo test --locked -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
    "cargo test --locked -p cockpit-repository --test task_authorization -- --test-threads=1",
    "cargo test --locked -p cockpit-cli --test contract_amendment_processes explicit_task_caller_and_resumption_assessment_match_cli_and_mcp -- --exact --test-threads=1",
    "cargo test --locked -p cockpit-mcp --test rpc mcp_staged_start_preserves_the_complete_plan_without_checkpointing -- --exact --test-threads=1",
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[0].1,
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[1].1,
    "cargo test --locked -p cockpit-mcp --test rpc runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission -- --exact",
    "cargo test --locked -p cockpit-mcp --test rpc runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write -- --exact",
    "cargo test --locked -p cockpit-cli --test cognitive_benefit -- --exact --test-threads=1 explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes evaluation_writes_generic_report_paths_and_configured_selectors check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
];
