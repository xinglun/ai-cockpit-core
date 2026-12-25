use super::{
    Context, Path, Result, ensure, job_block, read_normalized_text, require_before,
    require_contains, section,
};

pub(super) fn check_revision_diagnostics(root: &Path, ci: &str) -> Result<()> {
    require_contains(
        ci,
        "CI_QUALITY_EVENT_PATH: ${{ github.event_path }}",
        "CI event path declaration",
    )?;
    let verifier =
        read_normalized_text(&root.join("tests/ci/gate-plan-artifact/src/revision_binding.rs"))?;
    for (required, label) in [
        ("eventBaseRevision", "event base revision diagnostic"),
        ("testedBaseRevision", "tested base revision diagnostic"),
        (
            "\"merge-base\", \"--is-ancestor\"",
            "base ancestry assertion",
        ),
        ("exactly two parents", "merge arity assertion"),
        (
            "checked-out commit does not match GITHUB_SHA",
            "checkout revision mismatch diagnostic",
        ),
    ] {
        require_contains(&verifier, required, label)?;
    }

    let (impact, binding) = verifier
        .split_once("    if let Some(action) = impact_action {\n")
        .and_then(|(_, remaining)| remaining.split_once("\n    }\n"))
        .context("workflow static policy failed: separate read-only tested impact from binding")?;
    ensure!(
        !impact.contains("write_binding("),
        "workflow static policy failed: tested impact must not write revision diagnostics"
    );
    let write = "    write_binding(repo, &binding)?;";
    for assertion in ["    check_lineage(", "        validate_quality_route("] {
        require_before(
            binding,
            write,
            assertion,
            "write revision diagnostics before any source/route binding assertion",
        )?;
    }

    let suites = job_block(ci, "windows-runtime-suites")?;
    let binding_name = "      - name: Bind source and tested revisions";
    let checkout = suites
        .split_once(binding_name)
        .map_or(suites, |(checkout, _)| checkout);
    require_contains(
        checkout,
        "fetch-depth: 0",
        "Windows revision diagnostics need complete checkout history",
    )?;
    check_windows_rpc_batch()?;
    {
        use cockpit_verification::workflow_structure::windows_native_checks::{
            CHECKS, PROCESS_COMPOSITION_ARGUMENTS, WindowsRole,
        };
        ensure!(
            CHECKS.iter().any(|check| {
                check.arguments == PROCESS_COMPOSITION_ARGUMENTS
                    && check.role == WindowsRole::Boundaries
                    && check.require_test_result
            }),
            "Windows composition lifecycle command must remain exact"
        );
    }
    let upload = section(
        suites,
        "      - name: upload Windows revision binding",
        "      - name:",
    )?;
    require_contains(
        upload,
        "if: always()",
        "Windows revision diagnostics are uploaded on failure",
    )?;

    let binding = section(
        suites,
        binding_name,
        "      - name: Build Rust warning runner",
    )?;
    require_contains(
        binding,
        "windows-ci-build/debug/cockpit-ci-revision-binding.exe",
        "Windows revision binding must use the native verifier",
    )?;
    require_before(
        suites,
        "--test revision_binding",
        "windows-ci-build/debug/cockpit-ci-revision-binding.exe",
        "run the Rust Windows revision binding regressions before verification",
    )?;

    let quality = section(
        ci,
        "      - name: Bind source and tested revisions; validate the shared typed quality route",
        "      - name: verify immutable Runtime shadow",
    )?;
    require_contains(
        quality,
        "CI_QUALITY_REVISION_BINDER: ${{ steps.quality_tools.outputs.revision_binder }}",
        "quality revision binder must be built from the workflow revision",
    )?;
    require_contains(
        quality,
        r#"exec "$CI_QUALITY_REVISION_BINDER" --quality"#,
        "quality revision binding must use the native verifier",
    )
}

fn check_windows_rpc_batch() -> Result<()> {
    use cockpit_verification::workflow_structure::windows_native_checks::{CHECKS, WindowsRole};

    const RPC_TARGET: &str = "test --locked --offline -p cockpit-mcp --test rpc -- ";
    let candidates = CHECKS
        .iter()
        .filter(|check| check.arguments.starts_with(RPC_TARGET))
        .collect::<Vec<_>>();
    let [check] = candidates.as_slice() else {
        anyhow::bail!(
            "Windows staged-start and lock-admission RPC tests must share one Cargo target"
        );
    };
    let harness = check.arguments[RPC_TARGET.len()..]
        .split_ascii_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    ensure!(
        check.role == WindowsRole::Boundaries
            && !check.isolate_git
            && harness.iter().filter(|word| word.starts_with("--test-threads=")).count() == 1
            && harness.iter().any(|word| word == "--test-threads=1")
            && crate::no_warnings::exact_harness_selectors(&harness).map_err(anyhow::Error::msg)?
                == Some(std::collections::BTreeSet::from([
                    "mcp_staged_start_preserves_the_complete_plan_without_checkpointing".to_owned(),
                    "runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission".to_owned(),
                    "runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write".to_owned(),
                ])),
        "Windows RPC batch must preserve native serial execution and all three exact tests"
    );
    Ok(())
}
