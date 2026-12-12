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
    "cargo test --locked -p cockpit-cli --test verify -- --exact wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item --test-threads=1",
    "cargo test --locked -p cockpit-cli --test usage -- --exact process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged --test-threads=1",
    "cargo test --locked -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
    "cargo test --locked -p cockpit-repository --test task_authorization -- --test-threads=1",
    "cargo test --locked -p cockpit-cli --test contract_amendment_processes -- --exact adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp --test-threads=1",
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact mcp_staged_start_preserves_the_complete_plan_without_checkpointing --test-threads=1",
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[0].1,
    WINDOWS_REPOSITORY_LIBRARY_SHARDS[1].1,
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission",
    "cargo test --locked -p cockpit-mcp --test rpc -- --exact runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write",
    "cargo test --locked -p cockpit-cli --test cognitive_benefit -- --exact --test-threads=1 explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes evaluation_writes_generic_report_paths_and_configured_selectors check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
];

use anyhow::{Context, Result, bail, ensure};
use std::{fs, path::Path};

pub(super) fn validate_windows_task_parity_registration(root: &Path, workflow: &str) -> Result<()> {
    const ID: &str = "ci_hci_mcp_single_grant_termination";
    let path = root.join("tests/ci/repository_gate_manifest.json");
    let manifest = crate::repository_gate_inventory::parse_manifest(&fs::read(&path)?)?;
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == ID)
        .context("Windows task caller parity gate is not in the repository manifest")?;
    let words = gate
        .command
        .iter()
        .map(String::as_str)
        .filter(|word| *word != "--offline")
        .collect::<Vec<_>>();
    let [
        cargo,
        test,
        locked,
        package_flag,
        package,
        target_flag,
        target,
        delimiter,
        harness @ ..,
    ] = words.as_slice()
    else {
        bail!("Windows task caller parity registration must contain one Cargo test target");
    };
    ensure!(
        [
            *cargo,
            *test,
            *locked,
            *package_flag,
            *package,
            *target_flag,
            *target,
            *delimiter
        ] == [
            "cargo",
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "contract_amendment_processes",
            "--"
        ],
        "Windows task caller parity registration changed its package or target"
    );
    let mut selectors = crate::no_warnings::exact_harness_selectors(
        &harness
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>(),
    )
    .map_err(anyhow::Error::msg)?;
    let mut selectors = selectors
        .take()
        .context("Windows task caller parity must use --exact")?;
    ensure!(
        selectors.len() == 1,
        "Windows task caller parity must register exactly one test"
    );
    let selector = selectors.pop_first().expect("validated sole selector");
    let expected = format!(
        "cargo test --locked -p {package} --test {target} -- --exact {selector} --test-threads=1"
    );
    let suites = super::job_block(workflow, "windows-runtime-suites")?;
    ensure!(
        suites
            .lines()
            .filter_map(|line| line.trim().strip_prefix("run: "))
            .filter_map(windows_workflow_cargo_command)
            .filter(|command| *command == expected)
            .count()
            == 1,
        "Windows task caller parity exact selector must match its registered repository gate"
    );
    Ok(())
}
