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
    match WINDOWS_REPOSITORY_LIBRARY_SHARDS
        .iter()
        .position(|(_, command)| *command == cargo)
    {
        Some(0) => "repository-library-lifecycle",
        Some(1) => "repository-library-remaining",
        _ => "boundaries",
    }
}

pub(crate) const WINDOWS_WORKFLOW_COMMANDS: [&str; 16] = [
    "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings",
    "cargo test --locked -p cockpit-release --test archive",
    "cargo test --locked -p cockpit-agent --all-targets",
    "cargo test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1",
    "cargo test --locked -p cockpit-cli --test verify -- --exact wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item --test-threads=1",
    "cargo test --locked -p cockpit-cli --test usage -- --exact process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged --test-threads=1",
    "cargo test --locked -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
    "cargo test --locked -p cockpit-repository --test recovery_decision -- --exact source_and_runtime_change_require_retry_before_verification_execution --test-threads=1",
    "cargo test --locked -p cockpit-repository --test task_authorization -- --test-threads=1",
    "cargo test --locked -p cockpit-cli --test contract_amendment_processes -- --exact adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp --test-threads=1",
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact mcp_staged_start_preserves_the_complete_plan_without_checkpointing --test-threads=1",
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[0].1,
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[1].1,
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission",
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write",
    "cargo test --locked -p cockpit-cli --test cognitive_benefit -- --exact --test-threads=1 explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes evaluation_writes_generic_report_paths_and_configured_selectors check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
];
