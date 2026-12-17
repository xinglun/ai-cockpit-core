#[path = "windows_native_failure.rs"]
pub mod suite_failure;

#[path = "windows_agent_adapter_failure_phase.rs"]
pub mod agent_adapter_phase;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsRole {
    Boundaries,
    RepositoryLifecycle,
    RepositoryRemaining,
}

pub struct WindowsCheck {
    pub name: &'static str,
    pub role: WindowsRole,
    pub arguments: &'static str,
    pub isolate_git: bool,
    pub require_test_result: bool,
}

pub const MAX_WINDOWS_NATIVE_SUITE_MINUTES: u16 = 75;

const AGENT_ADAPTER_BOUNDARIES_NAME: &str = "verify Windows agent adapter boundaries";
use agent_adapter_phase::ARGV as AGENT_ADAPTER_BOUNDARIES_ARGV;

pub const CHECKS: &[WindowsCheck] = &[
    WindowsCheck {
        name: "verify Windows zero-warning workspace Clippy",
        role: WindowsRole::Boundaries,
        arguments: "clippy --locked --workspace --all-targets --all-features -- -D warnings",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows distribution archives",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-release --test archive",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: AGENT_ADAPTER_BOUNDARIES_NAME,
        role: WindowsRole::Boundaries,
        arguments: AGENT_ADAPTER_BOUNDARIES_ARGV,
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows process and composition lifecycle boundaries",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-verification --lib --test execution --test composition -- --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows process cleanup cold read after direct child reap",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-cli --test verify -- --exact wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows process cleanup keeps unowned child unknown",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-cli --test usage -- --exact process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows repository boundaries",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows recovery retry with isolated Git author",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-repository --test recovery_decision -- --exact source_and_runtime_change_require_retry_before_verification_execution --test-threads=1",
        isolate_git: true,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows bounded task authorization",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-repository --test task_authorization -- --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows task caller CLI and MCP parity",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-cli --test contract_amendment_processes -- --exact adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows staged MCP start and lifecycle-lock admission",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-mcp --test rpc -- --exact --test-threads=1 mcp_staged_start_preserves_the_complete_plan_without_checkpointing runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows repository lifecycle, Contract and archived reopen",
        role: WindowsRole::RepositoryLifecycle,
        arguments: "test --locked -p cockpit-repository --lib -- lifecycle:: contract_amendment:: archived_reopen::",
        isolate_git: true,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify remaining Windows repository library behavior",
        role: WindowsRole::RepositoryRemaining,
        arguments: "test --locked -p cockpit-repository --lib -- --skip lifecycle:: --skip contract_amendment:: --skip archived_reopen::",
        isolate_git: true,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows cognitive evaluator failure, writing and read-only behavior",
        role: WindowsRole::Boundaries,
        arguments: "test --locked -p cockpit-cli --test cognitive_benefit -- --exact --test-threads=1 explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes evaluation_writes_generic_report_paths_and_configured_selectors check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
        isolate_git: false,
        require_test_result: false,
    },
];

const WINDOWS_TEST_ONLY_DEADLINE_CHECK: WindowsCheck = WindowsCheck {
    name: "verify Windows tests-only deadline and bounded owned capture",
    role: WindowsRole::Boundaries,
    arguments: "test --locked --offline -p cockpit-verification --test owned_windows_command -- --exact --test-threads=1 one_absolute_cutoff_stops_owned_child_and_prevents_next_launch native_git_probe_style_capture_refuses_a_truncated_stream",
    isolate_git: false,
    require_test_result: true,
};

pub fn selected_local_windows_checks(
    tests_only: bool,
) -> impl Iterator<Item = &'static WindowsCheck> {
    CHECKS
        .iter()
        .chain(tests_only.then_some(&WINDOWS_TEST_ONLY_DEADLINE_CHECK))
}

pub fn has_locked_cargo_options(arguments: &str) -> bool {
    let mut words = arguments.split_ascii_whitespace();
    matches!(words.next(), Some("test" | "clippy"))
        && words
            .take_while(|word| *word != "--")
            .filter(|word| *word == "--locked")
            .count()
            == 1
}
