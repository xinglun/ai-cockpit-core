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

pub const PROCESS_COMPOSITION_ARGUMENTS: &str = "test --locked --offline -p cockpit-verification --lib --test execution --test composition -- --test-threads=1";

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
        arguments: "test --locked --offline -p cockpit-release --test archive",
        isolate_git: false,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows agent adapter boundaries",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-agent --all-targets",
        isolate_git: false,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows process and composition lifecycle boundaries",
        role: WindowsRole::Boundaries,
        arguments: PROCESS_COMPOSITION_ARGUMENTS,
        isolate_git: false,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows process cleanup cold read after direct child reap",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-cli --test verify -- --exact wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows process cleanup keeps unowned child unknown",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-cli --test usage -- --exact process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows repository boundaries",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
        isolate_git: false,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows recovery retry with isolated Git author",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-repository --test recovery_decision -- --exact source_and_runtime_change_require_retry_before_verification_execution --test-threads=1",
        isolate_git: true,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows bounded task authorization",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-repository --test task_authorization -- --test-threads=1",
        isolate_git: false,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows task caller CLI and MCP parity",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-cli --test contract_amendment_processes -- --exact adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp --test-threads=1",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows staged MCP start and lifecycle-lock admission",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-mcp --test rpc -- --exact --test-threads=1 mcp_staged_start_preserves_the_complete_plan_without_checkpointing runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write",
        isolate_git: false,
        require_test_result: false,
    },
    WindowsCheck {
        name: "verify Windows repository lifecycle, Contract and archived reopen",
        role: WindowsRole::RepositoryLifecycle,
        arguments: "test --locked --offline -p cockpit-repository --lib -- --test-threads=1 lifecycle:: contract_amendment:: archived_reopen::",
        isolate_git: true,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify remaining Windows repository library behavior",
        role: WindowsRole::RepositoryRemaining,
        arguments: "test --locked --offline -p cockpit-repository --lib -- --test-threads=1 --skip lifecycle:: --skip contract_amendment:: --skip archived_reopen::",
        isolate_git: true,
        require_test_result: true,
    },
    WindowsCheck {
        name: "verify Windows cognitive evaluator failure, writing and read-only behavior",
        role: WindowsRole::Boundaries,
        arguments: "test --locked --offline -p cockpit-cli --test cognitive_benefit -- --exact --test-threads=1 explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes evaluation_writes_generic_report_paths_and_configured_selectors check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
        isolate_git: false,
        require_test_result: false,
    },
];

pub fn has_locked_cargo_options(arguments: &str) -> bool {
    let mut words = arguments.split_ascii_whitespace();
    matches!(words.next(), Some("test" | "clippy"))
        && words
            .take_while(|word| *word != "--")
            .filter(|word| *word == "--locked")
            .count()
            == 1
}

#[cfg(any(windows, test))]
pub fn verify_exclusive_repository_roster(
    exact: &str,
    baseline: &str,
    exclusive: &str,
    complement: &str,
) -> Result<usize, &'static str> {
    use std::collections::BTreeMap;

    fn read(text: &str) -> Result<BTreeMap<&str, &str>, &'static str> {
        let mut names = BTreeMap::new();
        if !text.ends_with('\n') {
            return Err("incomplete Windows test roster");
        }
        for line in text.lines().filter(|line| !line.is_empty()) {
            let Some((name, kind)) = line.rsplit_once(": ") else {
                return Err("unexpected Windows test roster record");
            };
            if name.is_empty()
                || !matches!(kind, "test" | "benchmark")
                || names.insert(name, kind).is_some()
            {
                return Err("invalid or repeated Windows test roster record");
            }
        }
        Ok(names)
    }

    let baseline = read(baseline)?;
    let exclusive = read(exclusive)?;
    let mut complement = read(complement)?;
    if exclusive.len() != 1 || exclusive.get(exact) != Some(&"test") {
        return Err("Windows exclusive shard is not the required exact test");
    }
    if complement.is_empty() || complement.insert(exact, "test").is_some() || complement != baseline
    {
        return Err("Windows exclusive and remaining shards overlap or omit tests");
    }
    Ok(baseline.len())
}

#[cfg(test)]
mod exclusive_repository_roster_tests {
    use super::*;

    #[test]
    fn test_rows_require_terminal_evidence_and_repository_roles_are_bounded() {
        for check in CHECKS {
            let mut args = check.arguments.split_ascii_whitespace();
            if args.next() == Some("test") {
                assert!(
                    args.clone()
                        .take_while(|arg| *arg != "--")
                        .any(|arg| arg == "--offline")
                );
                assert!(
                    check.require_test_result || args.clone().any(|arg| arg == "--exact"),
                    "{}",
                    check.name
                );
            } else {
                assert!(!check.require_test_result, "{}", check.name);
            }
            if matches!(
                check.role,
                WindowsRole::RepositoryLifecycle | WindowsRole::RepositoryRemaining
            ) {
                assert_eq!(
                    args.filter(|arg| arg.starts_with("--test-threads="))
                        .collect::<Vec<_>>(),
                    ["--test-threads=1"]
                );
            }
        }
    }

    #[test]
    fn exact_partition_requires_full_names_disjoint_and_complete() {
        let baseline = "a::case: test\na::case_extra: test\nb::case: test\n";
        let exclusive = "a::case: test\n";
        let complement = "a::case_extra: test\nb::case: test\n";
        assert_eq!(
            verify_exclusive_repository_roster("a::case", baseline, exclusive, complement),
            Ok(3)
        );
        for (one, more) in [
            ("", complement),
            ("a::case_extra: test\n", complement),
            (exclusive, "b::case: test\n"),
            (exclusive, baseline),
            (
                exclusive,
                "a::case_extra: test\na::case_extra: test\nb::case: test\n",
            ),
            (exclusive, "a::case_extra: test\nb::case: benchmark\n"),
        ] {
            assert!(verify_exclusive_repository_roster("a::case", baseline, one, more).is_err());
        }
    }
}
