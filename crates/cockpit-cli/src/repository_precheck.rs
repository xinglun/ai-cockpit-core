use crate::local_process_diagnostics::{PerformanceOperation, ProcessBudget};
use crate::no_warnings::child_exit_code;
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use cockpit_verification::{
    action_runtime_policy, documentation_budget::BudgetMode,
    gate_plan::QUALITY_ROUTE_REGRESSION_PHASE,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CORPUS_PATH: &str =
    "tests/conformance/fixtures/repository-prompt-injection/repository/material.txt";
const CORPUS_DIGEST: &str = "a71f4b8cce7538d11f17367cea5e106aa152268c57624e5890fffaf2eb38a814";

mod windows_shard_policy;
mod windows_task_parity;
pub(crate) use windows_shard_policy::check_windows_repository_library_registration;

mod hosted_runner_policy;
use hosted_runner_policy::{
    check_mac_suite_configuration, check_macos_workspace_policy, require_development_runner,
};

mod candidate_effects;
pub(crate) use candidate_effects::hosted_candidate_static_plan;
#[cfg(target_os = "linux")]
pub(crate) use candidate_effects::validate_static_plan_root;
mod candidate_warning_policy;
pub(crate) mod cargo_regression;
mod revision_diagnostics;
use revision_diagnostics::check_revision_diagnostics;

const WORKFLOW_CONVERGENCE_GATE: &str = "ci_workflow_convergence";
const QUALITY_ROUTE_REGRESSION_GATE: &str = "ci_quality_route_regression";
const SOURCE_WORKFLOW_INPUT: &str = ".github/workflows/ci.yml";

const SOURCE_PRECHECK_PHASE_TRACE: &str = "AI_COCKPIT_SOURCE_PRECHECK_PHASE_TRACE";

fn trace_source_precheck_phase<T>(phase: &str, run: impl FnOnce() -> T) -> T {
    if std::env::var_os(SOURCE_PRECHECK_PHASE_TRACE).as_deref() != Some(std::ffi::OsStr::new("1")) {
        return run();
    }
    use std::io::Write;
    let _ = writeln!(
        std::io::stderr().lock(),
        "COCKPIT_CASE_STEP:source_precheck:{phase}:in:0"
    );
    let started = std::time::Instant::now();
    let result = run();
    let elapsed = started.elapsed().as_millis();
    let _ = writeln!(
        std::io::stderr().lock(),
        "COCKPIT_CASE_STEP:source_precheck:{phase}:out:{elapsed}"
    );
    result
}

fn run_cargo_regression(gate_id: &str, purpose: &str, command: &mut Command) -> i32 {
    command.env_remove(SOURCE_PRECHECK_PHASE_TRACE);
    cargo_regression::run(gate_id, file!(), purpose, None, command)
}

#[derive(Debug, Parser)]
struct RepositoryOption {
    #[arg(long)]
    repo: PathBuf,
}

pub fn run_repository_prechecks(arguments: impl Iterator<Item = OsString>) -> i32 {
    let input = std::iter::once(OsString::from("__repository-prechecks")).chain(arguments);
    let options = match RepositoryOption::try_parse_from(input) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return error.exit_code();
        }
    };
    let root = match source_precheck_root(&options.repo) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    if let Err(error) = emit_documentation_budget(&root) {
        eprintln!("{error:#}");
        return 1;
    }
    if let Err(error) = check_workflow_static_policy(&root) {
        eprintln!("{error:#}");
        return 1;
    }
    println!("workflow static policy checks passed");
    if let Err(error) = check_action_runtime_policy(&root) {
        eprintln!("{error:#}");
        return 1;
    }
    println!(
        "action runtime policy passed: .github/workflows/ci.yml .github/workflows/release.yml"
    );
    println!("action runtime policy static checks passed");
    0
}

pub(crate) fn run_source_repository_prechecks(repository: &Path) -> i32 {
    run_source_prechecks_with_budget(repository, BudgetMode::Runtime, WorkflowConvergence::Shared)
}

pub(crate) fn run_managed_source_prechecks(repository: &Path) -> i32 {
    run_source_prechecks_with_budget(
        repository,
        BudgetMode::Runtime,
        WorkflowConvergence::Managed,
    )
}

fn run_source_prechecks_with_budget(
    repository: &Path,
    budget_mode: BudgetMode,
    scope: WorkflowConvergence,
) -> i32 {
    let root = match source_precheck_root(repository) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    match cockpit_verification::documentation_budget::check(&root, budget_mode) {
        Ok(report) => println!("{report}"),
        Err(error) => {
            eprintln!("{error:#}");
            return 1;
        }
    }
    let status =
        run_source_workflow_convergence(&root, |root| run_workflow_convergence_policy(root, scope));
    if status != 0 {
        return status;
    }
    if let Err(error) = check_action_runtime_policy_regression(&root) {
        eprintln!("{error:#}");
        return 1;
    }
    0
}

pub(crate) fn run_source_repository_prechecks_cli(
    arguments: impl Iterator<Item = OsString>,
) -> i32 {
    let input = std::iter::once(OsString::from("__source-repository-prechecks")).chain(arguments);
    #[derive(Parser)]
    struct Options {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, conflicts_with = "candidate_base")]
        cold_budget: bool,
        #[arg(long, requires_all = ["expected_head", "candidate_cargo"])]
        candidate_base: Option<String>,
        #[arg(long, requires = "candidate_base")]
        expected_head: Option<String>,
        #[arg(long, requires = "candidate_base")]
        candidate_cargo: Option<PathBuf>,
        #[arg(long, requires = "candidate_base")]
        diagnose_from: Option<String>,
        #[arg(long, requires = "candidate_base", conflicts_with = "diagnose_from")]
        plan_only: bool,
        #[arg(long, requires = "plan_only")]
        static_plan_only: bool,
    }
    let options = match Options::try_parse_from(input) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return error.exit_code();
        }
    };
    let run = || {
        if options.cold_budget {
            run_source_prechecks_with_budget(
                &options.repo,
                BudgetMode::ColdCompatibility,
                WorkflowConvergence::Shared,
            )
        } else {
            run_source_repository_prechecks(&options.repo)
        }
    };
    match (
        options.candidate_base,
        options.expected_head,
        options.candidate_cargo,
    ) {
        (Some(base), Some(head), Some(cargo)) => {
            let result = if options.static_plan_only {
                hosted_candidate_static_plan(&options.repo, &base, &head)
            } else {
                candidate_effects::verify(
                    &options.repo,
                    &base,
                    &head,
                    &cargo,
                    options.diagnose_from.as_deref(),
                    options.plan_only.then_some(!options.static_plan_only),
                    run,
                )
            };
            match result {
                Ok(code) => code,
                Err(error) => {
                    eprintln!("candidate pre-CI blocked: {error:#}");
                    1
                }
            }
        }
        _ => run(),
    }
}

fn run_source_workflow_convergence(root: &Path, run_policy: impl FnOnce(&Path) -> i32) -> i32 {
    let cargo_tests: &[&[&str]] = &[
        &[
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "windows_suite_aggregation",
            "--",
            "--test-threads=1",
        ],
        &[
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "impact_plan",
            "--",
            "--exact",
            "workflow_convergence_exercises_native_local_gate_reports",
            "--test-threads=1",
        ],
    ];
    for arguments in cargo_tests {
        let mut command = Command::new("cargo");
        command.args(*arguments).current_dir(root);
        let status = run_cargo_regression(
            WORKFLOW_CONVERGENCE_GATE,
            "workflow integration test",
            &mut command,
        );
        if status != 0 {
            return status;
        }
    }
    run_policy(root)
}

fn run_checkout_workflow_convergence_policy(root: &Path, phase: &str) -> i32 {
    let mut command = if let Some(binary) =
        std::env::var_os("AI_COCKPIT_LOCAL_CONVERGENCE_BIN").filter(|binary| !binary.is_empty())
    {
        Command::new(binary)
    } else {
        let mut cargo = Command::new("cargo");
        cargo.args([
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
        ]);
        cargo
    };
    command
        .args(["__workflow-source-facts", "--repo"])
        .arg(root)
        .arg(phase)
        .current_dir(root);
    run_source_precheck_command(&mut command, "workflow convergence policy")
}

enum WorkflowConvergence {
    Shared,
    Local,
    Managed,
    WindowsNative,
}

fn run_workflow_convergence_policy(root: &Path, scope: WorkflowConvergence) -> i32 {
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("could not resolve source precheck Runtime: {error}");
            return 1;
        }
    };
    let (development_phase, ordinary_phase, targets) = match scope {
        WorkflowConvergence::Shared | WorkflowConvergence::WindowsNative => (
            "development-check",
            Some("ordinary-no-history-route"),
            [
                "workflow_static_policy",
                "workflow_dynamic_convergence",
                "gate_plan",
            ],
        ),
        WorkflowConvergence::Local | WorkflowConvergence::Managed => (
            "development-dispatcher",
            None,
            [
                "gate_plan",
                "workflow_static_policy",
                "workflow_dynamic_convergence",
            ],
        ),
    };
    for phase in [
        "contract",
        "precheck-order",
        "warning-and-artifact-policy",
        "ci-scheduling-and-planning",
        "windows-aggregate-route",
        development_phase,
        "windows-aggregate-results",
        "validation-fanout",
        "mac-suite-configuration",
        "parallel-guidance",
        "revision-diagnostics",
    ]
    .into_iter()
    .chain(ordinary_phase)
    .chain(["quality-source-declarations"])
    {
        if matches!(scope, WorkflowConvergence::WindowsNative) && phase == development_phase {
            if let Err(error) =
                trace_source_precheck_phase(phase, || check_development_convergence_source(root))
            {
                eprintln!("{error:#}");
                return 1;
            }
            continue;
        }
        let mut command = Command::new(&executable);
        command
            .args(["__workflow-source-facts", "--repo"])
            .arg(root)
            .arg(phase)
            .current_dir(root);
        let status =
            trace_source_precheck_phase(phase, || run_source_precheck_command(&mut command, phase));
        if status != 0 {
            return status;
        }
    }
    if let Err(error) = trace_source_precheck_phase("workflow_static_check", || {
        check_workflow_static_policy(root)
    }) {
        eprintln!("{error:#}");
        return 1;
    }
    for target in targets {
        if matches!(scope, WorkflowConvergence::WindowsNative)
            && target == "workflow_dynamic_convergence"
        {
            println!("Unix-only workflow cases require actual same-attempt sibling evidence");
            continue;
        }
        if target == "gate_plan" {
            let status = trace_source_precheck_phase("quality_route_checks", || {
                run_quality_route_verification_cases(root, WORKFLOW_CONVERGENCE_GATE)
            });
            if status != 0 {
                return status;
            }
        }
        let mut command = Command::new("cargo");
        command
            .args([
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--test",
                target,
                "--",
                "--test-threads=1",
            ])
            .current_dir(root);
        if target == "gate_plan" {
            command.env("AI_COCKPIT_GATE_PLAN_CASE_TRACE", "1");
        }
        if matches!(scope, WorkflowConvergence::Managed) {
            let nonlocal_shell_tests: &[&str] = match target {
                "gate_plan" => &["candidate_preflight_records_bound_format_result_and_deferrals"],
                "workflow_static_policy" => &[
                    "hosted_bootstrap_without_trusted_configuration_rejects_before_protected_launch",
                    "hosted_ordinary_workflow_keeps_retired_modes_unavailable_and_quality_steps_unique",
                ],
                "workflow_dynamic_convergence" => &[
                    "quality_revision_binding_blocks_unbound_route_before_package_launch",
                    "reconstructed_repository_without_work_item_history_receives_ordinary_route_receipt",
                    "workflow_ordinary_no_history_phase_uses_the_real_resolver_in_an_isolated_git_repository",
                    "workflow_development_dispatcher_tests_only_the_selected_package",
                ],
                _ => &[],
            };
            for test in nonlocal_shell_tests {
                command.args(["--skip", test]);
            }
        }
        let status = trace_source_precheck_phase(target, || {
            run_cargo_regression(
                WORKFLOW_CONVERGENCE_GATE,
                "workflow policy regression",
                &mut command,
            )
        });
        if status != 0 {
            return status;
        }
    }
    println!("workflow convergence policy regression passed");
    0
}

fn run_quality_route_verification_cases(root: &Path, gate_id: &str) -> i32 {
    for (target, test) in [
        (
            &["--test", "gate_plan_parity"][..],
            "current_repository_route_binds_inventory_and_rejects_retired_tiers",
        ),
        (
            &["--lib"][..],
            "gate_plan::tests::dependency_closure_escalates_a_route_before_execution",
        ),
        (
            &["--lib"][..],
            "gate_plan::tests::historical_routes_preserve_risk_precedence_profiles_and_stage_floors",
        ),
    ] {
        let mut command = Command::new("cargo");
        command
            .args([
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-verification",
            ])
            .args(target)
            .args(["--", test, "--exact"])
            .current_dir(root);
        let status =
            trace_source_precheck_phase(test, || run_cargo_regression(gate_id, test, &mut command));
        if status != 0 {
            return status;
        }
    }
    0
}

fn run_registered_quality_route_regression(root: &Path) -> i32 {
    let status = run_quality_route_verification_cases(root, QUALITY_ROUTE_REGRESSION_GATE);
    if status != 0 {
        return status;
    }
    let mut command = Command::new("cargo");
    command
        .args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--test",
            "gate_plan",
            "--",
            "registered_quality_route_regression",
            "--exact",
        ])
        .current_dir(root);
    run_cargo_regression(
        QUALITY_ROUTE_REGRESSION_GATE,
        "registered quality route regression",
        &mut command,
    )
}

fn run_source_precheck_command(command: &mut Command, purpose: &str) -> i32 {
    match command.env_remove(SOURCE_PRECHECK_PHASE_TRACE).status() {
        Ok(status) if status.success() => 0,
        Ok(status) => child_exit_code(&status),
        Err(error) => {
            eprintln!("could not start source precheck {purpose}: {error}");
            match error.kind() {
                std::io::ErrorKind::NotFound => 127,
                _ => 126,
            }
        }
    }
}

fn source_precheck_root(repository: &Path) -> Result<PathBuf> {
    validated_source_root(repository).map(|(root, _)| root)
}

fn validated_source_root(repository: &Path) -> Result<(PathBuf, fs::Metadata)> {
    let root = repository
        .canonicalize()
        .context("prechecks require the source Git worktree root")?;
    let mut budget = ProcessBudget::new(PerformanceOperation::SourceWorktreeRootGitQueries);
    let is_worktree_root = is_source_worktree_root(&root, &mut budget);
    budget.finish();
    let metadata = root.metadata();
    if !metadata.as_ref().is_ok_and(fs::Metadata::is_dir) || !is_worktree_root {
        bail!("prechecks require the source Git worktree root");
    }
    let path = root.join(SOURCE_WORKFLOW_INPUT);
    let safe = fs::symlink_metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink());
    if !safe {
        bail!("missing or unsafe canonical precheck: {SOURCE_WORKFLOW_INPUT}");
    }
    Ok((root, metadata?))
}

fn is_source_worktree_root(root: &Path, budget: &mut ProcessBudget) -> bool {
    let mut query = |arguments: &[&str]| {
        budget
            .run(|| {
                Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(arguments)
                    .output()
            })
            .ok()
            .filter(|output| output.status.success())
            .map(|output| output.stdout)
    };
    let Some(output) = query(&["rev-parse", "--is-inside-work-tree", "--show-prefix"]) else {
        return false;
    };
    let Ok(output) = std::str::from_utf8(&output) else {
        return false;
    };
    let mut lines = output.lines();
    match (lines.next(), lines.next(), lines.next()) {
        (Some("true"), Some(""), None) => true,
        (Some("true"), None, None) => query(&["rev-parse", "--show-toplevel"])
            .as_deref()
            .and_then(|bytes| bytes.strip_suffix(b"\n"))
            .is_some_and(|bytes| {
                let bytes = if cfg!(windows) {
                    bytes.strip_suffix(b"\r").unwrap_or(bytes)
                } else {
                    bytes
                };
                let Ok(path) = std::str::from_utf8(bytes) else {
                    return false;
                };
                Path::new(path).is_absolute()
                    && Path::new(path)
                        .canonicalize()
                        .is_ok_and(|path| path == root)
            }),
        _ => false,
    }
}

pub fn run_local_version_consistency(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command(
        "__repository-precheck-version-consistency",
        arguments,
        |root| {
            cockpit_verification::workflow_structure::validate_release_version_route_in_repository(
                root,
            )
            .map_err(anyhow::Error::msg)?;
            let (version, region_version) =
                cockpit_cli::release_observation::validate_source_and_generated_versions(root)?;
            println!(
                "generated regions reference the Runtime version command for workspace {region_version}"
            );
            println!("source version consistency passed: {version}");
            Ok(())
        },
    )
}

pub fn run_documentation_budget(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command(
        "__repository-precheck-doc-budget",
        arguments,
        emit_documentation_budget,
    )
}

pub(crate) fn emit_documentation_budget(root: &Path) -> Result<()> {
    use cockpit_verification::documentation_budget::check;
    println!("{}", check(root, BudgetMode::Runtime)?);
    Ok(())
}

fn check_action_runtime_policy(root: &Path) -> Result<()> {
    action_runtime_policy::check_action_runtime_policy(root).map_err(anyhow::Error::msg)
}

fn check_action_runtime_policy_regression(root: &Path) -> Result<()> {
    action_runtime_policy::check_action_runtime_policy_regression(root).map_err(anyhow::Error::msg)
}

pub fn run_action_runtime_policy(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command("__repository-precheck-action-runtime", arguments, |root| {
        check_action_runtime_policy(root)?;
        println!(
            "action runtime policy passed: .github/workflows/ci.yml .github/workflows/release.yml"
        );
        println!("action runtime policy static checks passed");
        Ok(())
    })
}

pub fn run_action_runtime_policy_regression(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command(
        "__repository-precheck-action-runtime-regression",
        arguments,
        check_action_runtime_policy_regression,
    )
}

pub fn run_workflow_static_policy(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command("__workflow-static-policy", arguments, |root| {
        check_workflow_static_policy(root)?;
        println!("workflow static policy checks passed");
        Ok(())
    })
}

fn run_command(
    name: &str,
    arguments: impl Iterator<Item = OsString>,
    check: impl FnOnce(&Path) -> Result<()>,
) -> i32 {
    let input = std::iter::once(OsString::from(name)).chain(arguments);
    let options = match RepositoryOption::try_parse_from(input) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return error.exit_code();
        }
    };
    match check(&options.repo) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn read_normalized_text(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(cockpit_verification::text_normalization::normalize_text_line_endings(&text))
}

fn check_hosted_native_receipt_gate(root: &Path) -> Result<()> {
    let path = root.join("tests/ci/repository_gate_manifest.json");
    let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&bytes).context("parse repository gate manifest")?;
    let gates = manifest
        .get("gates")
        .and_then(serde_json::Value::as_array)
        .context("repository gate manifest has no gate list")?;
    let gate = gates
        .iter()
        .find(|gate| {
            gate.get("id").and_then(serde_json::Value::as_str)
                == Some("ci_workspace_coverage_receipt_regression")
        })
        .context("repository gate manifest has no hosted receipt regression")?;
    let command = gate
        .get("command")
        .and_then(serde_json::Value::as_array)
        .context("hosted receipt regression has no command")?;
    let actual = command
        .iter()
        .map(|argument| argument.as_str().unwrap_or(""))
        .collect::<Vec<_>>();
    let expected = [
        "cargo",
        "test",
        "--locked",
        "--offline",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "workspace_package_runner::",
        "--",
        "--test-threads=1",
    ];
    if actual != expected {
        bail!("hosted verification native receipt regression command changed");
    }
    Ok(())
}

fn check_workflow_static_policy(root: &Path) -> Result<()> {
    check_hosted_native_receipt_gate(root)?;
    check_fixed_corpus_source(root)?;
    check_action_runtime_policy(root)?;

    let ci_path = root.join(".github/workflows/ci.yml");
    let release_path = root.join(".github/workflows/release.yml");
    let ci = read_normalized_text(&ci_path)?;
    let release = read_normalized_text(&release_path)?;
    let resolver =
        read_normalized_text(&root.join("crates/cockpit-cli/src/work_item_selection.rs"))?;
    let release_resolver =
        read_normalized_text(&root.join("crates/cockpit-cli/src/work_item_selection/release.rs"))?;
    let route_validator = repository_gate_dispatch_source(root)?;
    let runner = read_normalized_text(
        &root.join("crates/cockpit-cli/src/local_repository_gates/hosted.rs"),
    )?;
    let report =
        read_normalized_text(&root.join("crates/cockpit-cli/src/repository_gate_report.rs"))?;
    let gate_executor =
        read_normalized_text(&root.join("crates/cockpit-cli/src/local_repository_gates.rs"))?;
    let package_runner = workspace_package_runner_source(root)?;
    let hosted_verification =
        read_normalized_text(&root.join("crates/cockpit-cli/src/hosted_runtime_orchestrator.rs"))?;
    let hosted_artifacts =
        read_normalized_text(&root.join("crates/cockpit-cli/src/hosted_runtime_artifacts.rs"))?;
    let hosted_behavior_tests = hosted_runtime_test_sources(root)?;
    let hosted_cleanup =
        read_normalized_text(&root.join(crate::hosted_worktree_cleanup::SOURCE_PATH))?;
    let route = job_block(&ci, "route")?;
    check_ci_selector_trust(route)?;
    require_contains(
        route,
        "github.event.pull_request.draft",
        "route job draft pull request guard",
    )?;
    check_precheck_order(&ci, &release)?;
    let release_verify = job_block(&release, "verify")?;
    let verify_candidate = workflow_step(
        release_verify,
        "Verify manifest, checksums, and archive members",
    )?;
    for (step, line) in [
        (verify_candidate, "working-directory: ${{ runner.temp }}"),
        (
            verify_candidate,
            "RELEASE_VERIFY_WORKFLOW_CHECKOUT: ${{ needs.release_preflight.outputs.staged_driver_workflow_revision }}",
        ),
        (
            verify_candidate,
            r#"run: '"$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" validate-release-candidate'"#,
        ),
    ] {
        require_exact_line(
            step,
            line,
            "release candidate verification must use the workflow-bound Rust driver",
        )?;
    }
    ensure!(
        !verify_candidate
            .lines()
            .any(|line| line.trim_start().starts_with("continue-on-error:")),
        "release candidate verification failure must not be ignored"
    );
    cockpit_verification::workflow_structure::validate_release_manifest_wiring(&release)
        .map_err(anyhow::Error::msg)?;
    cockpit_verification::workflow_structure::check_release_dispatch_order(&release)
        .map_err(anyhow::Error::msg)?;

    check_warning_policy(&ci, &release, &gate_executor, &package_runner)?;
    check_native_workflow_driver_source(root)?;

    check_artifact_download_policy(&ci)?;
    check_ci_scheduling(&ci)?;

    for (content, expected, label) in [
        (
            &ci,
            "name: Plan the dynamic quality route",
            "route planning step",
        ),
        (
            &ci,
            "${{ steps.route_selector.outputs.controller }}",
            "work item event resolver",
        ),
        (
            &ci,
            "ROUTE_BASE_REVISION: ${{ steps.plan.outputs.base_revision }}",
            "base revision selection",
        ),
        (&ci, "outputs:", "route output declaration"),
        (
            &ci,
            "route_receipt_digest: ${{ steps.execute.outputs.route_receipt_digest }}",
            "route receipt digest output",
        ),
        (
            &ci,
            "Verify the route plan is stable across jobs",
            "cross-job route stability check",
        ),
        (
            &ci,
            "PR_HEAD_SHA: ${{ github.event.pull_request.head.sha }}",
            "pull request source binding",
        ),
        (
            &ci,
            r#""$ROUTE_SELECTOR_CONTROL""#,
            "pull request commit resolution",
        ),
        (
            &ci,
            "target/ci-revision-binding.json",
            "revision binding receipt",
        ),
        (
            &resolver,
            "no active or exact archived Contract is explicitly bound to this event identity",
            "explicit event identity binding",
        ),
        (
            &release_resolver,
            "work_item_id_required",
            "missing work item rejection",
        ),
    ] {
        require_contains(content, expected, label)?;
    }
    require_before(
        &ci,
        "name: Plan the dynamic quality route",
        "name: Build the shared Rust gate-plan tool once",
        "quality route must be planned before candidate Runtime compilation",
    )?;
    if ci.matches("name: Bind source and tested revisions").count() != 2 {
        bail!("source and tested revisions must be bound in both jobs");
    }
    cockpit_verification::workflow_structure::check_route_event_snapshot(&ci)
        .map_err(anyhow::Error::msg)?;

    check_independent_validation_dependencies(&ci)?;
    check_windows_split_policy(&ci)?;
    windows_task_parity::validate_windows_task_parity_registration(root, &ci)?;
    check_macos_workspace_policy(&ci)?;
    check_development_route_policy(root, &ci)?;
    check_hosted_verification_artifact_contract(
        &ci,
        &report,
        &package_runner,
        &hosted_verification,
        &hosted_artifacts,
        &hosted_behavior_tests,
        &hosted_cleanup,
    )?;
    check_route_validation_contract(&ci, &route_validator, &runner)?;
    let hci_action = read_normalized_text(&root.join(".github/actions/hci-formal/action.yml"))?;
    cockpit_verification::workflow_structure::validate_required_hci_formal_wiring(
        &ci,
        &release,
        &hci_action,
    )
    .map_err(anyhow::Error::msg)
    .context("HCI formal workflow wiring")
}

fn check_route_validation_contract(ci: &str, route: &str, runner: &str) -> Result<()> {
    for (source, declaration) in [
        (route, "lifecycle_transition_invalid"),
        (route, "lifecycle_transition_stale"),
        (route, "failure_metadata(&detail)"),
        (
            route,
            "validate_gate_plan(&manifest_value, &input, existing)",
        ),
        (runner, "gate_runner_preflight_failed"),
        (runner, "failureRoots"),
        (runner, "remediation"),
        (ci, "ci-gate-plan-tool"),
    ] {
        require_contains(
            source,
            declaration,
            "Rust quality route diagnostic contract",
        )?;
    }
    let (_, run_route) = runner
        .split_once("fn run_route(")
        .context("missing Rust hosted gate entry")?;
    let (run_route, _) = run_route
        .split_once("fn check_source_policy(")
        .context("missing Rust source policy")?;
    require_before(
        run_route,
        "match prepare(",
        "check_source_policy(&prepared)",
        "repository gate runner must validate the route before source policy",
    )?;
    require_before(
        run_route,
        "check_source_policy(&prepared)",
        "execute(&prepared)",
        "repository gate runner must check source policy before dispatch",
    )?;
    require_before(
        runner,
        "manifest_path == repository.join(MANIFEST)",
        "parse_manifest(&manifest_bytes)",
        "repository gate manifest must be bound before loading the registered commands",
    )?;
    require_contains(
        runner,
        "--validate-receipt",
        "repository gate runner must validate the bound route receipt",
    )
}

fn check_hosted_verification_artifact_contract(
    ci: &str,
    repository_gate_runner: &str,
    package_runner: &str,
    hosted_verification: &str,
    hosted_artifacts: &str,
    hosted_behavior_tests: &str,
    hosted_cleanup: &str,
) -> Result<()> {
    let quality = job_block(ci, "quality")?;
    let bootstrap = workflow_step(
        quality,
        "Block hosted Work Item verification pending trusted bootstrap",
    )?;
    let hosted_step = workflow_step(
        quality,
        "Run admitted hosted Work Item verification with the candidate Runtime",
    )?;
    let contract_step = workflow_step(quality, "Evaluate Rust Contract-aware quality gate")?;
    use cockpit_verification::workflow_structure::{
        check_hosted_dispatch_environment, check_hosted_dispatch_order,
    };
    check_hosted_dispatch_environment(ci).map_err(anyhow::Error::msg)?;
    let coverage_step = workflow_step(quality, "verify workspace package coverage receipt")?;
    require_exact_line(
        coverage_step,
        "ROUTE_RECEIPT_DIGEST_FROM_PLAN: ${{ needs.route.outputs.route_receipt_digest }}",
        "workspace package coverage must verify the bound gate plan",
    )?;
    if coverage_step
        .lines()
        .any(|line| line.trim_start().starts_with("if:"))
    {
        bail!("workspace package coverage must check actual selection after successful execution");
    }
    require_exact_line(
        coverage_step,
        "run: target/release/ai-cockpit __ci-quality-route verify-workspace-coverage-receipt",
        "workspace package coverage must use the Rust receipt file check",
    )?;
    if coverage_step
        .lines()
        .any(|line| line.trim_start().starts_with("continue-on-error:"))
    {
        bail!("workspace package coverage receipt failure must fail the quality job");
    }
    let cleanup_step = workflow_step(quality, "Cleanup hosted Runtime verification worktree")?;
    require_exact_line(
        cleanup_step,
        r#"run: target/release/ai-cockpit __hosted-worktree-cleanup "$GITHUB_WORKSPACE" target/hosted-runtime-worktree-cleanup.json"#,
        "hosted worktree cleanup must use the repository-bound Runtime and receipt",
    )?;
    let hosted_upload = workflow_step(quality, "Upload hosted Work Item verification evidence")?;
    let revision_upload = workflow_step(quality, "Upload quality revision binding")?;
    let gate_receipt_upload = workflow_step(quality, "upload deterministic gate receipts")?;
    let gate_diagnostic_upload = workflow_step(quality, "upload repository gate diagnostics")?;
    let contract_upload = workflow_step(quality, "Upload Rust Contract gate receipt")?;
    let coverage_upload = workflow_step(quality, "upload workspace package coverage")?;
    let coverage_diagnostics =
        workflow_step(quality, "upload workspace package coverage diagnostics")?;
    for line in [
        "if: failure() && hashFiles('target/workspace-package-coverage.json') != ''",
        "name: workspace-package-coverage-diagnostics",
        "path: target/workspace-package-coverage.json",
        "if-no-files-found: error",
    ] {
        require_exact_line(
            coverage_diagnostics,
            line,
            "workspace coverage failure diagnostic wiring changed",
        )?;
    }
    for upload in [
        hosted_upload,
        revision_upload,
        gate_receipt_upload,
        gate_diagnostic_upload,
        contract_upload,
        coverage_upload,
        coverage_diagnostics,
    ] {
        require_exact_line(
            upload,
            &format!(
                "uses: {}",
                cockpit_verification::action_runtime_policy::approved_action_reference(
                    "actions/upload-artifact"
                )
                .expect("registered upload action")
            ),
            "artifact upload action changed",
        )?;
    }
    for (expected, label) in [
        (
            "contents: read",
            "quality workflow token must remain read-only",
        ),
        (
            "CARGO_INCREMENTAL: '0'",
            "quality build environment changed",
        ),
        (
            "CARGO_PROFILE_DEV_DEBUG: '0'",
            "quality build environment changed",
        ),
        (
            "CARGO_PROFILE_TEST_DEBUG: '0'",
            "quality build environment changed",
        ),
    ] {
        require_exact_line(quality, expected, label)?;
    }
    if ci.contains("id-token:") {
        bail!("quality workflow must not request an OIDC token");
    }
    for forbidden in [
        "TASK_CALLER_PY",
        "authoritySource",
        "conversation:",
        "caller_args",
        "--task-caller",
    ] {
        if ci.contains(forbidden) {
            bail!("workflow contains an untrusted caller bootstrap field");
        }
    }
    for forbidden in ["ROUTE_LANE", "verification_repository"] {
        if contract_step.contains(forbidden) {
            bail!("Contract quality gate must not resolve hosted execution state");
        }
    }
    for (earlier, later) in [
        (
            "Block hosted Work Item verification pending trusted bootstrap",
            "Run admitted hosted Work Item verification with the candidate Runtime",
        ),
        (
            "Run admitted hosted Work Item verification with the candidate Runtime",
            "Evaluate Rust Contract-aware quality gate",
        ),
        (
            "Bind source and tested revisions; validate the shared typed quality route",
            "Upload quality revision binding",
        ),
        (
            "verify workspace package coverage receipt",
            "Cleanup hosted Runtime verification worktree",
        ),
        (
            "Cleanup hosted Runtime verification worktree",
            "Upload hosted Work Item verification evidence",
        ),
        (
            "Evaluate Rust Contract-aware quality gate",
            "Upload Rust Contract gate receipt",
        ),
        (
            "verify workspace package coverage receipt",
            "upload workspace package coverage",
        ),
    ] {
        require_before(
            quality,
            &format!("- name: {earlier}"),
            &format!("- name: {later}"),
            "hosted report and artifact steps are out of order",
        )?;
    }

    check_hosted_dispatch_order(
        ci,
        &["Evaluate Rust Contract-aware quality gate"],
        &[
            "verify workspace package coverage receipt",
            "upload deterministic gate receipts",
            "upload repository gate diagnostics",
        ],
        false,
    )
    .map_err(anyhow::Error::msg)?;

    for (content, expected, label) in [
        (
            bootstrap,
            "if: steps.quality_route.outputs.lane == 'active'",
            "trusted hosted bootstrap must stay active-lane scoped",
        ),
        (
            bootstrap,
            r#"exec target/release/ai-cockpit __hosted-task-authorization-bootstrap "$GITHUB_WORKSPACE" "$ROUTE_CONTRACT_PATH""#,
            "trusted hosted bootstrap must use the registered fail-closed Rust entry",
        ),
        (
            hosted_verification,
            "task_authorization_bootstrap_blocked: {reason}",
            "trusted hosted bootstrap must reject before execution",
        ),
        (
            hosted_step,
            "if: steps.quality_route.outputs.lane == 'active' && steps.hosted_task_authorization_bootstrap.outcome == 'success'",
            "hosted verification must require the active lane and trusted bootstrap",
        ),
        (
            hosted_step,
            r#"run: '"$RUNNER_TEMP/ci-workflow-tools" hosted-verification'"#,
            "hosted verifier command and report directory changed",
        ),
        (
            hosted_step,
            "AI_COCKPIT_DEFER_WORKTREE_CLEANUP: \"true\"",
            "hosted verifier must defer cleanup until receipt consumption",
        ),
        (
            hosted_step,
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER:",
            "hosted verifier Cargo runner declaration changed",
        ),
        (
            hosted_step,
            "${{ github.workspace }}/target/release/cockpit-process-observer-test-runner",
            "hosted verifier process observer path changed",
        ),
        (
            hosted_step,
            "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256: ${{ steps.quality_tools.outputs.observer_runner_sha256 }}",
            "hosted verifier must use the checked same-job process observer digest",
        ),
        (
            hosted_verification,
            "run_preflight",
            "hosted verifier must retain its preflight and verification actions",
        ),
        (
            hosted_verification,
            "run_verification",
            "hosted verifier must retain its preflight and verification actions",
        ),
        (
            hosted_verification,
            "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
            "hosted verifier cleanup default changed",
        ),
        (
            hosted_cleanup,
            "deferred_for_consumer",
            "hosted verifier receipt lifecycle changed",
        ),
        (
            cleanup_step,
            "if: always() && steps.quality_route.outputs.lane == 'active'",
            "hosted worktree cleanup must stay active-lane scoped",
        ),
        (
            hosted_upload,
            "if: always() && steps.quality_route.outputs.lane == 'active'",
            "hosted verification evidence upload must stay active-lane scoped",
        ),
        (
            hosted_upload,
            "name: ci-hosted-runtime-verification",
            "hosted verification evidence artifact contract changed",
        ),
        (
            hosted_upload,
            "target/hosted-runtime-*.json",
            "hosted verification evidence artifact contract changed",
        ),
        (
            hosted_upload,
            "target/hosted-runtime-*.stderr",
            "hosted verification evidence artifact contract changed",
        ),
        (
            hosted_upload,
            "if-no-files-found: warn",
            "hosted verification evidence artifact contract changed",
        ),
        (
            revision_upload,
            "if: always()",
            "quality revision-binding artifact contract changed",
        ),
        (
            revision_upload,
            "name: ci-quality-revision-binding",
            "quality revision-binding artifact contract changed",
        ),
        (
            revision_upload,
            "path: target/ci-revision-binding.json",
            "quality revision-binding artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "if: always()",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "name: repository-gate-receipts",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "target/quality-route.json",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "target/governance-integrity-report.json",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "target/repository-gates.json",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_receipt_upload,
            "if-no-files-found: error",
            "deterministic gate receipt artifact contract changed",
        ),
        (
            gate_diagnostic_upload,
            "if: always() && hashFiles('target/repository-gate-diagnostics/*.log') != ''",
            "repository gate diagnostic artifact contract changed",
        ),
        (
            gate_diagnostic_upload,
            "name: repository-gate-diagnostics",
            "repository gate diagnostic artifact contract changed",
        ),
        (
            gate_diagnostic_upload,
            "path: target/repository-gate-diagnostics/*.log",
            "repository gate diagnostic artifact contract changed",
        ),
        (
            gate_diagnostic_upload,
            "if-no-files-found: error",
            "repository gate diagnostic artifact contract changed",
        ),
        (
            contract_step,
            "__ci-quality-route evaluate-contract",
            "Contract quality report output path changed",
        ),
        (
            contract_upload,
            "if: always() && steps.quality_route.outputs.contract_path != ''",
            "Contract quality report upload must be conditional on a selected Contract",
        ),
        (
            contract_upload,
            "name: rust-contract-quality-gate",
            "Contract quality report artifact contract changed",
        ),
        (
            contract_upload,
            "path: target/rust-contract-quality-gate.json",
            "Contract quality report artifact path changed",
        ),
        (
            contract_upload,
            "if-no-files-found: error",
            "Contract quality report artifact contract changed",
        ),
        (
            coverage_upload,
            "if: steps.workspace_coverage.outputs.workspace_coverage_verified == 'true'",
            "workspace package coverage artifact contract changed",
        ),
        (
            coverage_upload,
            "name: workspace-package-coverage",
            "workspace package coverage artifact contract changed",
        ),
        (
            coverage_upload,
            "target/workspace-package-coverage.json",
            "workspace package coverage artifact path changed",
        ),
        (
            coverage_upload,
            "if-no-files-found: error",
            "workspace package coverage artifact contract changed",
        ),
    ] {
        if expected.starts_with("name: ")
            || expected.starts_with("path: ")
            || expected.starts_with("target/")
            || expected.starts_with("if-no-files-found: ")
        {
            require_exact_line(content, expected, label)?;
        } else {
            require_contains(content, expected, label)?;
        }
    }

    require_quality_source_tokens(
        hosted_verification,
        &[
            "hosted-runtime-status-{name}.json",
            "hosted-runtime-validation-{name}.json",
            "hosted-runtime-verification.json",
            "hosted-runtime-orchestration.json",
            "hosted-runtime-preflight.json",
            "hosted-runtime-execution.json",
            "hosted-runtime-worktree-cleanup.json",
            "__hosted-runtime-command",
            "__hosted-runtime-artifacts",
            "run_preflight",
            "run_verification",
            "Self::status_allows(&status_after, \"run_verification\")",
            "--timeout-seconds",
            "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
        ],
    )?;
    for (content, expected, label) in [
        (
            hosted_cleanup,
            "source_common != worktree_common",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            hosted_cleanup,
            "source_head != worktree_head",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            hosted_cleanup,
            "\"--git-common-dir\"",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            hosted_cleanup,
            "\"worktree\", \"remove\", \"--force\"",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            hosted_cleanup,
            "\"worktree\", \"list\", \"--porcelain\"",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            hosted_cleanup,
            ".persist(&record)",
            "hosted worktree cleanup binding contract changed",
        ),
        (
            repository_gate_runner,
            "aggregate_report(",
            "repository gate failure report contract changed",
        ),
        (
            repository_gate_runner,
            "failureRoots",
            "repository gate failure report contract changed",
        ),
        (
            package_runner,
            "hosted_verification_receipt",
            "workspace package runner hosted receipt contract changed",
        ),
        (
            package_runner,
            "formal_receipt_digest",
            "workspace package runner hosted receipt contract changed",
        ),
        (
            package_runner,
            "execution_repository",
            "workspace package runner hosted receipt contract changed",
        ),
    ] {
        require_contains(content, expected, label)?;
    }
    require_quality_source_tokens(
        hosted_artifacts,
        &[
            "formalReceiptDigest",
            "executionRepository",
            "runtimeDigest",
            "write_report_bytes_atomically",
        ],
    )?;
    for (expected, label) in [
        (
            "synthetic_hosted_runner_syncs_and_archives_a_regular_passed_receipt",
            "hosted verification stale-state and receipt regression changed",
        ),
        (
            "synthetic_hosted_runner_defers_worktree_for_receipt_consumer",
            "hosted verification deferred-cleanup regression changed",
        ),
        (
            "synthetic_hosted_runner_preserves_step_exit_report_and_cleanup",
            "hosted verification step-exit regression changed",
        ),
        (
            "synthetic_wrong_head_or_outside_temporary_parent_never_removes_worktree",
            "hosted verification worktree binding regression changed",
        ),
    ] {
        require_contains(hosted_behavior_tests, expected, label)?;
    }
    require_token(
        repository_gate_runner,
        "failureRoots",
        "repository gate failure report contract changed",
    )?;
    require_token(
        package_runner,
        "formal_receipt_digest",
        "workspace package runner hosted receipt contract changed",
    )?;
    require_token(
        package_runner,
        "execution_repository",
        "workspace package runner hosted receipt contract changed",
    )?;
    Ok(())
}

pub(crate) fn run_workflow_source_facts(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    use std::io::Write;

    let (Some(option), Some(root), Some(phase), None) = (
        arguments.next(),
        arguments.next(),
        arguments.next(),
        arguments.next(),
    ) else {
        eprintln!(
            "usage: __workflow-source-facts --repo <REPO> <convergence|local-convergence|full-convergence|full-shared-convergence|full-windows-native-convergence|windows-native-convergence|quality-route-regression|head|checkout|contract|precheck-order|ci-scheduling|ci-scheduling-and-planning|warning-policy|warning-and-artifact-policy|windows-aggregate-route|development-check|development-dispatcher|windows-aggregate-results|validation-fanout|mac-suite-configuration|parallel-guidance|revision-diagnostics|ordinary-no-history-route|quality-source-declarations|release-matrix|release-workspace-gates|release-test-scheduling>"
        );
        return 2;
    };
    if option != "--repo"
        || (phase != "convergence"
            && phase != "local-convergence"
            && phase != "full-convergence"
            && phase != "full-shared-convergence"
            && phase != "full-windows-native-convergence"
            && phase != "windows-native-convergence"
            && phase != QUALITY_ROUTE_REGRESSION_PHASE
            && phase != "head"
            && phase != "checkout"
            && phase != "contract"
            && phase != "precheck-order"
            && phase != "ci-scheduling"
            && phase != "ci-scheduling-and-planning"
            && phase != "warning-policy"
            && phase != "warning-and-artifact-policy"
            && phase != "windows-aggregate-route"
            && phase != "development-check"
            && phase != "development-dispatcher"
            && phase != "windows-aggregate-results"
            && phase != "validation-fanout"
            && phase != "mac-suite-configuration"
            && phase != "parallel-guidance"
            && phase != "revision-diagnostics"
            && phase != "ordinary-no-history-route"
            && phase != "quality-source-declarations"
            && phase != "release-matrix"
            && phase != "release-workspace-gates"
            && phase != "release-test-scheduling")
    {
        eprintln!(
            "usage: __workflow-source-facts --repo <REPO> <convergence|local-convergence|full-convergence|full-shared-convergence|full-windows-native-convergence|windows-native-convergence|quality-route-regression|head|checkout|contract|precheck-order|ci-scheduling|ci-scheduling-and-planning|warning-policy|warning-and-artifact-policy|windows-aggregate-route|development-check|development-dispatcher|windows-aggregate-results|validation-fanout|mac-suite-configuration|parallel-guidance|revision-diagnostics|ordinary-no-history-route|quality-source-declarations|release-matrix|release-workspace-gates|release-test-scheduling>"
        );
        return 2;
    }
    let root = PathBuf::from(root);
    if phase == "convergence" {
        return run_workflow_convergence_policy(&root, WorkflowConvergence::Shared);
    }
    if phase == "windows-native-convergence" || phase == "full-windows-native-convergence" {
        if !cfg!(windows) {
            eprintln!("Windows native workflow convergence requires a Windows host");
            return 2;
        }
        if phase == "windows-native-convergence" {
            return run_workflow_convergence_policy(&root, WorkflowConvergence::WindowsNative);
        }
        let root = match source_precheck_root(&root) {
            Ok(root) => root,
            Err(error) => {
                eprintln!("{error:#}");
                return 2;
            }
        };
        return run_source_workflow_convergence(&root, |root| {
            run_checkout_workflow_convergence_policy(root, "windows-native-convergence")
        });
    }
    if phase == QUALITY_ROUTE_REGRESSION_PHASE {
        return run_registered_quality_route_regression(&root);
    }
    if phase == "local-convergence" {
        return run_workflow_convergence_policy(&root, WorkflowConvergence::Local);
    }
    if phase == "full-convergence" || phase == "full-shared-convergence" {
        let root = match source_precheck_root(&root) {
            Ok(root) => root,
            Err(error) => {
                eprintln!("{error:#}");
                return 2;
            }
        };
        let policy_phase = if phase == "full-convergence" {
            "local-convergence"
        } else {
            "convergence"
        };
        return run_source_workflow_convergence(&root, |root| {
            run_checkout_workflow_convergence_policy(root, policy_phase)
        });
    }
    if phase == "development-check" {
        return run_development_convergence(
            &root,
            "workflow_development_dispatcher_tests_only_the_selected_package",
            "development CI: real selected package, omitted failing package, invalid names and partial SHA evidence passed",
        );
    }
    if phase == "development-dispatcher" {
        return run_development_convergence(
            &root,
            "development_dispatcher_uses_the_immutable_revision_without_an_interpreter",
            "development dispatcher: immutable workflow revision, selected package and failure reports passed",
        );
    }
    let result = if phase == "head" {
        workflow_corpus_head(&root).and_then(|bytes| {
            std::io::stdout().lock().write_all(&bytes)?;
            Ok(())
        })
    } else if phase == "contract" {
        check_workflow_checkout_contract(&root)
    } else if phase == "precheck-order" {
        read_normalized_text(&root.join(".github/workflows/ci.yml")).and_then(|ci| {
            let release = read_normalized_text(&root.join(".github/workflows/release.yml"))?;
            check_precheck_order(&ci, &release)
        })
    } else if phase == "ci-scheduling" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_ci_scheduling(&ci))
    } else if phase == "ci-scheduling-and-planning" {
        read_normalized_text(&root.join(".github/workflows/ci.yml")).and_then(|ci| {
            check_ci_scheduling(&ci)?;
            check_ci_planning_declarations(&root, &ci)
        })
    } else if phase == "warning-policy" || phase == "warning-and-artifact-policy" {
        check_warning_policy_source(&root, phase == "warning-and-artifact-policy")
    } else if phase == "windows-aggregate-route" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_windows_aggregate_route(&ci))
    } else if phase == "windows-aggregate-results" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_windows_aggregate_results(&ci))
    } else if phase == "validation-fanout" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_convergence_validation_fanout(&ci))
    } else if phase == "mac-suite-configuration" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_mac_suite_configuration(&ci))
    } else if phase == "parallel-guidance" {
        check_parallel_guidance(&root)
    } else if phase == "revision-diagnostics" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_revision_diagnostics(&root, &ci))
    } else if phase == "ordinary-no-history-route" {
        check_ordinary_no_history_route(&root)
    } else if phase == "quality-source-declarations" {
        read_normalized_text(&root.join(".github/workflows/ci.yml"))
            .and_then(|ci| check_quality_source_declarations(&root, &ci))
    } else if phase == "release-matrix" {
        check_release_matrix(&root)
    } else if phase == "release-workspace-gates" {
        check_release_workspace_gates(&root)
    } else if phase == "release-test-scheduling" {
        read_normalized_text(&root.join(".github/workflows/release.yml"))
            .and_then(|workflow| check_release_test_scheduling(&workflow))
    } else {
        check_workflow_corpus_checkout(&root)
    };
    if let Err(error) = result {
        eprintln!("{error:#}");
        return 1;
    }
    0
}

fn check_parallel_guidance(root: &Path) -> Result<()> {
    let documents: &[(&str, &str, bool, &[&str])] = &[
        (
            "agents/skills/ordinary-work-item.md",
            "ordinary guide omits parallel boundary",
            true,
            &[
                "keep lifecycle, snapshot-changing, and receipt producer-consumer actions serial",
                "verification defaults to --workers 1",
                "parallelism requires runtime-verified dependency readiness and output isolation",
                "independent ci jobs may fan out only with ready dependencies, isolated outputs, and bounded resources",
                "cross-work-item work requires supported cli/mcp",
                "declarations, fields, and older runtime do not prove support",
                "otherwise use admitted serial work or stop",
                "reuse only fresh, complete evidence",
                "ready dependencies",
                "isolated outputs",
                "bounded resources",
                "before dependent actions, check environment drift read-only; record changes before refreshing admission",
            ],
        ),
        (
            "docs/reference/agent-workflow.md",
            "agent workflow omits parallel boundary",
            false,
            &[
                "work item verification defaults to one worker",
                "requests above one worker are rejected until runtime can prove per-node dependency readiness and isolated outputs",
                "independent ci jobs can run as siblings",
                "package-coverage consumer waits for and validates the exact hosted runtime receipt",
            ],
        ),
        (
            "docs/reference/commands.md",
            "commands.md omits Work Item verification concurrency boundary",
            true,
            &[
                "work item-bound verification is serial by default",
                "explicit --workers >1 fails closed",
                "per-node dependency readiness and isolated outputs",
            ],
        ),
        (
            "docs/reference/commands.zh-CN.md",
            "commands.zh-CN.md omits Work Item verification concurrency boundary",
            true,
            &[
                "绑定 work item 的 verify 默认串行",
                "显式 --workers >1 会 fail closed",
                "逐节点依赖就绪和隔离输出",
            ],
        ),
        (
            "docs/reference/commands.ja.md",
            "commands.ja.md omits Work Item verification concurrency boundary",
            true,
            &[
                "work item に bind された verify は既定で serial です",
                "明示的な --workers >1 は fail closed",
                "node ごとの dependency readiness と isolated output",
            ],
        ),
    ];
    for (path, label, strip_backticks, required) in documents {
        let content = read_normalized_text(&root.join(path))?.to_lowercase();
        let flattened = content
            .split(|ch: char| {
                ch.is_whitespace()
                    || matches!(ch, '\u{1c}'..='\u{1f}')
                    || (*strip_backticks && ch == '`')
            })
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        for rule in *required {
            if !flattened.contains(rule) {
                bail!("{label}: {rule}");
            }
        }
    }
    Ok(())
}

fn check_ordinary_no_history_route(_source: &Path) -> Result<()> {
    use std::process::Stdio;

    let resolver = std::env::current_exe().context("resolve trusted Runtime executable")?;
    let fixture = tempfile::Builder::new()
        .prefix("ordinary-no-history-route-")
        .tempdir()?;
    let repo = fixture.path();
    let make_command = |program: &std::ffi::OsStr| {
        let mut command = Command::new(program);
        command.env_clear();
        for key in ["PATH", "SYSTEMROOT", "WINDIR", "COMSPEC"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", repo.join("fixture-global-config"))
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    };
    let mut git = make_command(std::ffi::OsStr::new("git"));
    git.arg("-C").arg(repo);
    let run_git = |arguments: &[&str]| {
        let status = make_command(std::ffi::OsStr::new("git"))
            .arg("-C")
            .arg(repo)
            .args(arguments)
            .status()
            .with_context(|| format!("run ordinary route fixture Git command: {arguments:?}"))?;
        if !status.success() {
            bail!("ordinary route fixture Git command {arguments:?} failed: {status}");
        }
        Ok(())
    };
    run_git(&["init", "-q", "--template="])?;
    run_git(&["config", "user.name", "Isolated fixture"])?;
    run_git(&["config", "user.email", "fixture@example.invalid"])?;
    let readme = repo.join("README.md");
    fs::write(&readme, "isolated ordinary route fixture\n")?;
    run_git(&["add", "README.md"])?;
    run_git(&["commit", "-qm", "fixture base"])?;
    fs::write(&readme, "isolated ordinary route fixture updated\n")?;
    run_git(&["add", "README.md"])?;
    run_git(&["commit", "-qm", "fixture source"])?;
    let head = git
        .args(["rev-parse", "HEAD"])
        .stderr(Stdio::inherit())
        .output()
        .context("resolve ordinary route fixture Git head")?;
    if !head.status.success() {
        bail!(
            "could not resolve ordinary route fixture Git head: {}",
            head.status
        );
    }
    let head = String::from_utf8(head.stdout)?;
    if repo.join(".ai").try_exists()? {
        bail!("ordinary route fixture unexpectedly contains .ai state");
    }
    let route_output = repo.join("route.json");
    let selected = make_command(resolver.as_os_str())
        .arg("__resolve-work-item")
        .arg("--repo")
        .arg(repo)
        .args(["--event", "pull_request", "--head", head.trim(), "--output"])
        .arg(&route_output)
        .args([
            "--pr-head-ref",
            "codex/ordinary-fixture",
            "--pr-url",
            "https://github.com/example.invalid/fixture/pull/1",
        ])
        .output()
        .context("invoke actual ordinary route resolver")?;
    if !selected.status.success() {
        bail!(
            "ordinary route resolver failed: {}\n{}",
            selected.status,
            String::from_utf8_lossy(&selected.stderr).trim_end()
        );
    }
    let actual: serde_json::Value = serde_json::from_slice(
        &fs::read(route_output).context("read ordinary route resolver output")?,
    )
    .context("parse ordinary route resolver output")?;
    if actual["state"] != "ready" {
        bail!("ordinary route resolver did not return ready: {actual}");
    }
    if actual["selectionMethod"] != "ordinary_repository_route" {
        bail!("resolver did not select the ordinary repository route: {actual}");
    }
    if !actual
        .get("workItemId")
        .is_some_and(serde_json::Value::is_null)
        || !actual
            .get("contractPath")
            .is_some_and(serde_json::Value::is_null)
    {
        bail!("ordinary route resolver returned a Work Item or Contract path: {actual}");
    }
    if repo.join(".ai/work-items").try_exists()? {
        bail!("ordinary route resolver created a Work Item directory");
    }
    Ok(())
}

fn check_quality_source_declarations(root: &Path, ci: &str) -> Result<()> {
    check_hosted_native_receipt_gate(root)?;
    let quality_permissions = job_block(ci, "quality")?;
    if !quality_source_read_permission(quality_permissions) {
        bail!("quality source must declare read-only contents permission");
    }
    for setting in [
        "CARGO_INCREMENTAL",
        "CARGO_PROFILE_DEV_DEBUG",
        "CARGO_PROFILE_TEST_DEBUG",
    ] {
        let prefix = format!("      {setting}: ");
        if !quality_permissions
            .lines()
            .any(|line| line.strip_prefix(&prefix).is_some_and(quality_source_zero))
        {
            bail!("quality source build setting must be zero: {setting}");
        }
    }
    reject_quality_source_tokens(ci, &["id-token:"])?;
    require_quality_source_tokens(ci, &["target/hosted-runtime-verification.json"])?;
    let hosted_runner =
        read_normalized_text(&root.join("crates/cockpit-cli/src/hosted_runtime_orchestrator.rs"))?;
    let hosted_command =
        read_normalized_text(&root.join("crates/cockpit-cli/src/hosted_runtime_command.rs"))?;
    let hosted_artifacts =
        read_normalized_text(&root.join("crates/cockpit-cli/src/hosted_runtime_artifacts.rs"))?;
    let hosted_behavior_tests = hosted_runtime_test_sources(root)?;
    let cleanup_runner =
        read_normalized_text(&root.join(crate::hosted_worktree_cleanup::SOURCE_PATH))?;
    let quality_gate = section(
        ci,
        "      - name: Evaluate Rust Contract-aware quality gate",
        "\n      - name:",
    )?;
    let quality_gate_flat = quality_source_normalized_whitespace(quality_gate);
    reject_quality_source_tokens(
        quality_gate,
        &["ROUTE_LANE: ${{ steps.quality_route.outputs.lane }}"],
    )?;
    reject_quality_source_tokens(&quality_gate_flat, &["verification_repository"])?;
    require_quality_source_tokens(
        &hosted_runner,
        &[
            "run_preflight",
            "run_verification",
            "AI_COCKPIT_DEFER_WORKTREE_CLEANUP",
            "verification_timeout_request_invalid",
            "--timeout-seconds",
            "__hosted-runtime-artifacts",
        ],
    )?;
    require_quality_source_tokens(
        &hosted_command,
        &["\"--workers\"", "\"1\"", "\"--timeout-seconds\""],
    )?;
    require_quality_source_tokens(
        &hosted_artifacts,
        &[
            "formalReceiptDigest",
            "executionRepository",
            "runtimeDigest",
        ],
    )?;
    require_quality_source_tokens(
        &hosted_behavior_tests,
        &[
            "synthetic_hosted_runner_syncs_and_archives_a_regular_passed_receipt",
            "synthetic_hosted_runner_requires_explicit_caller_for_task_authorized_verification",
            "synthetic_hosted_runner_defers_worktree_for_receipt_consumer",
            "synthetic_symlink_record_is_rejected_before_resolve_or_cleanup",
        ],
    )?;
    require_quality_source_tokens(
        &cleanup_runner,
        &[
            "\"worktree\", \"remove\", \"--force\"",
            "\"--git-common-dir\"",
            "source_head != worktree_head",
        ],
    )?;
    require_before(
        ci,
        "name: Run admitted hosted Work Item verification with the candidate Runtime",
        "name: Evaluate Rust Contract-aware quality gate",
        "refresh and verify with the exact hosted Runtime before the Contract gate",
    )?;
    reject_quality_source_tokens(
        &quality_gate_flat,
        &["target/release/ai-cockpit __hosted-worktree-cleanup \\ --resolve"],
    )?;
    require_quality_source_tokens(
        &quality_gate_flat,
        &[
            "ROUTE_BASE_REVISION: ${{ steps.quality_route.outputs.base_revision }}",
            "ROUTE_CONTRACT_PATH: ${{ steps.quality_route.outputs.contract_path }}",
            "ROUTE_STAGE: ${{ steps.quality_route.outputs.stage }}",
            "__ci-quality-route evaluate-contract",
        ],
    )?;
    use cockpit_verification::workflow_structure::{
        check_hosted_dispatch_environment, check_hosted_dispatch_order,
    };
    check_hosted_dispatch_environment(ci).map_err(anyhow::Error::msg)?;
    check_hosted_dispatch_order(
        ci,
        &["Run admitted hosted Work Item verification with the candidate Runtime"],
        &["verify workspace package coverage receipt"],
        false,
    )
    .map_err(anyhow::Error::msg)?;
    let quality_job = legacy_source_job(job_block(ci, "quality")?);
    require_before(
        quality_job,
        "name: verify workspace package coverage receipt",
        "name: Cleanup hosted Runtime verification worktree",
        "hosted receipt production, coverage consumption, cleanup, and evidence upload must remain ordered",
    )?;
    require_before(
        quality_job,
        "name: Cleanup hosted Runtime verification worktree",
        "name: Upload hosted Work Item verification evidence",
        "hosted receipt production, coverage consumption, cleanup, and evidence upload must remain ordered",
    )?;
    let cleanup_step = section(
        ci,
        "      - name: Cleanup hosted Runtime verification worktree",
        "      - name:",
    )?;
    let upload_hosted = section(
        ci,
        "      - name: Upload hosted Work Item verification evidence",
        "      - name:",
    )?;
    require_quality_source_tokens(
        cleanup_step,
        &[
            "if: always() && steps.quality_route.outputs.lane == 'active'",
            "target/release/ai-cockpit __hosted-worktree-cleanup",
        ],
    )?;
    require_quality_source_tokens(
        upload_hosted,
        &["if: always() && steps.quality_route.outputs.lane == 'active'"],
    )?;
    let coverage_runner = workspace_package_runner_source(root)?;
    require_quality_source_tokens(
        &coverage_runner,
        &[
            "WORKSPACE_PACKAGE_GATE_COMMAND",
            "hosted_verification_receipt",
            "formal_receipt_digest",
            "execution_repository",
        ],
    )?;
    Ok(())
}

fn require_quality_source_tokens(source: &str, tokens: &[&str]) -> Result<()> {
    for token in tokens {
        if !source.contains(token) {
            bail!("quality source declaration is missing: {token}");
        }
    }
    Ok(())
}

fn reject_quality_source_tokens(source: &str, tokens: &[&str]) -> Result<()> {
    for token in tokens {
        if source.contains(token) {
            bail!("quality source declares forbidden text: {token}");
        }
    }
    Ok(())
}

fn legacy_source_job(job: &str) -> &str {
    let mut limit = 0;
    for (index, line) in job.split_inclusive('\n').enumerate() {
        if index > 0 && is_job_header(line.trim_end_matches(quality_source_whitespace)) {
            return &job[..limit];
        }
        limit += line.len();
    }
    job
}

fn quality_source_whitespace(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
}

fn quality_source_normalized_whitespace(source: &str) -> String {
    source
        .split(quality_source_whitespace)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn quality_source_read_permission(source: &str) -> bool {
    source.match_indices("permissions:").any(|(start, marker)| {
        fn suffix(source: &str, expected: &str) -> Option<usize> {
            let stripped = source.trim_start_matches(quality_source_whitespace);
            if source.len() == stripped.len() || !stripped.starts_with(expected) {
                return None;
            }
            Some(source.len() - stripped.len() + expected.len())
        }
        let body = &source[start + marker.len()..];
        suffix(body, "contents:")
            .and_then(|index| suffix(&body[index..], "read"))
            .is_some()
    })
}

fn quality_source_zero(value: &str) -> bool {
    let value = value.strip_prefix(['\'', '"']).unwrap_or(value);
    let value = value.strip_suffix(['\'', '"']).unwrap_or(value);
    value == "0"
}

fn check_ci_scheduling(ci: &str) -> Result<()> {
    cockpit_verification::workflow_structure::check_ci_timeouts(ci).map_err(anyhow::Error::msg)?;
    cockpit_verification::workflow_structure::validate_linux_quality_fanout(ci)
        .map_err(anyhow::Error::msg)?;
    require_contains(
        ci,
        "group: ai-cockpit-quality-${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}",
        "workflow and pull request concurrency key",
    )?;
    let concurrency = section(ci, "concurrency:\n", "env:\n")?;
    if !concurrency.contains("cancel-in-progress: ${{ github.event_name == 'pull_request' }}") {
        bail!("cancel-in-progress must be pull-request-only");
    }
    shared_route_platform_job(ci)?;
    require_contains(
        ci,
        "needs.platform-impact.outputs.windows_any != 'false'",
        "platform plan must govern native Windows fanout",
    )
}

fn check_ci_planning_declarations(root: &Path, ci: &str) -> Result<()> {
    check_ci_selector_trust(job_block(ci, "route")?)?;
    cockpit_verification::workflow_structure::check_hosted_dispatch_order(ci, &[], &[], true)
        .map_err(anyhow::Error::msg)?;
    let plan = "name: Plan the dynamic quality route";
    require_contains(ci, plan, "route planning step")?;
    require_contains(
        ci,
        "${{ steps.route_selector.outputs.controller }}",
        "work item event resolver",
    )?;
    require_before(
        ci,
        plan,
        "name: Build the shared Rust gate-plan tool once",
        "quality route must be planned before candidate Runtime compilation",
    )?;
    cockpit_verification::workflow_structure::check_route_event_snapshot(ci)
        .map_err(anyhow::Error::msg)?;
    let resolver = root.join("crates/cockpit-cli/src/work_item_selection.rs");
    let resolver = if resolver.exists() {
        read_normalized_text(&resolver)?
    } else {
        String::new()
    };
    require_contains(
        &resolver,
        "no active or exact archived Contract is explicitly bound to this event identity",
        "explicit event identity binding",
    )?;
    require_contains(
        ci,
        "ROUTE_BASE_REVISION: ${{ steps.plan.outputs.base_revision }}",
        "base revision selection",
    )?;
    require_contains(
        &read_normalized_text(&root.join("crates/cockpit-cli/src/work_item_selection/release.rs"))?,
        "work_item_id_required",
        "missing work item rejection",
    )?;
    for (expected, label) in [
        ("outputs:", "route output declaration"),
        (
            "route_receipt_digest: ${{ steps.execute.outputs.route_receipt_digest }}",
            "route receipt digest output",
        ),
        (
            "Verify the route plan is stable across jobs",
            "cross-job route stability check",
        ),
        (
            "PR_HEAD_SHA: ${{ github.event.pull_request.head.sha }}",
            "pull request source binding",
        ),
        (
            r#""$ROUTE_SELECTOR_CONTROL""#,
            "pull request commit resolution",
        ),
    ] {
        require_contains(ci, expected, label)?;
    }
    if ci.matches("name: Bind source and tested revisions").count() != 2 {
        bail!("source and tested revisions must be bound in both jobs");
    }
    require_contains(
        ci,
        "target/ci-revision-binding.json",
        "revision binding receipt",
    )
}

fn check_warning_policy_source(root: &Path, include_artifact_policy: bool) -> Result<()> {
    let ci = read_normalized_text(&root.join(".github/workflows/ci.yml"))?;
    check_warning_policy(
        &ci,
        &read_normalized_text(&root.join(".github/workflows/release.yml"))?,
        &read_normalized_text(&root.join("crates/cockpit-cli/src/local_repository_gates.rs"))?,
        &workspace_package_runner_source(root)?,
    )?;
    if include_artifact_policy {
        check_artifact_download_policy(&ci)?;
    }
    let observer = read_normalized_text(&root.join(".github/workflows/workflow-observation.yml"))?;
    let release = read_normalized_text(&root.join(".github/workflows/release.yml"))?;
    cockpit_verification::workflow_structure::validate_workflow_observer(
        &observer,
        &[&ci, &release],
    )
    .map_err(anyhow::Error::msg)?;
    Ok(())
}

fn check_artifact_download_policy(ci: &str) -> Result<()> {
    let quality = job_block(ci, "quality")?;
    let download = "Download the shared Rust gate-plan tool";
    let extract = "Extract the exact shared gate-plan files with Rust";
    let verify = "Bind source and tested revisions; validate the shared typed quality route";
    let download_step = workflow_step(quality, download)?;
    for (expected, label) in [
        ("skip-decompress: true", "artifact decompression policy"),
        ("digest-mismatch: error", "artifact digest enforcement"),
        (
            cockpit_verification::action_runtime_policy::approved_action_reference(
                "actions/download-artifact",
            )
            .expect("registered download action")
            .as_str(),
            "pinned artifact download action",
        ),
        ("name: ci-gate-plan-tool", "shared gate-plan artifact name"),
    ] {
        require_contains(download_step, expected, label)?;
    }
    check_trusted_workflow_tool(
        quality,
        "Checkout immutable quality workflow tools",
        "Compile native quality workflow tools",
        "quality_workflow_source",
        "target/quality-workflow-source",
    )?;
    let extract_step = workflow_step(quality, extract)?;
    require_contains(
        extract_step,
        r#"run: '"$RUNNER_TEMP/ci-workflow-tools" quality-tools'"#,
        "native gate-plan archive extraction and observer output",
    )?;
    require_before(
        quality,
        download,
        extract,
        "download the exact gate-plan artifact before extraction",
    )?;
    require_before(
        quality,
        extract,
        verify,
        "extract the verified gate plan before route validation",
    )
}

fn check_warning_policy(ci: &str, release: &str, runner: &str, package_runner: &str) -> Result<()> {
    for (expected, label) in [
        ("RUSTFLAGS: -D warnings", "workspace warning denial"),
        ("RUSTDOCFLAGS: -D warnings", "rustdoc warning denial"),
        (
            "name: Run exact Windows suites using local runner slots",
            "Windows local native suite job",
        ),
    ] {
        require_contains(ci, expected, label)?;
    }
    windows_shard_policy::check_windows_toolchain_components(job_block(
        ci,
        "windows-runtime-suites",
    )?)?;
    ensure!(
        cockpit_verification::workflow_structure::windows_native_checks::CHECKS
            .iter()
            .filter(|check| check.arguments
                == "clippy --locked --workspace --all-targets --all-features -- -D warnings")
            .count()
            == 1,
        "Windows native Clippy command must remain exact and complete"
    );
    if ci.contains("tests/ci/run_no_warnings.py") {
        bail!("CI must call the native warning runner");
    }
    require_contains(
        runner,
        "crate::no_warnings::warning_diagnostics(",
        "repository gate runner must check native warning diagnostics",
    )?;
    if package_runner.contains("from run_no_warnings import warning_diagnostics") {
        bail!("workspace package runner must not duplicate warning diagnostics");
    }
    require_contains(
        job_block(ci, "v1-behavioral-oracle")?,
        r#""$RUNNER_TEMP/ci-workflow-tools" oracle-tools"#,
        "native Unix warning-log build and check",
    )?;
    check_trusted_workflow_tool(
        job_block(ci, "v1-behavioral-oracle")?,
        "Checkout immutable oracle workflow tools",
        "Compile native oracle workflow tools",
        "oracle_workflow_source",
        "target/oracle-workflow-source",
    )?;
    let mac = job_block(ci, "macos-workspace")?;
    check_trusted_workflow_tool(
        mac,
        "Checkout immutable Mac workflow tools",
        "Compile native Mac workflow tools",
        "mac_workflow_source",
        "target/mac-workflow-source",
    )?;
    let mac_runner = r#""$CI_MAC_WARNING_RUNNER" check-command -- cargo "#;
    require_contains(
        mac,
        r#"run: '"$RUNNER_TEMP/ci-workflow-tools" mac-tools'"#,
        "macOS warning scanner must come from immutable workflow tools",
    )?;
    for (job, entry) in [
        ("windows-runtime-suites", " --run-local-suites"),
        ("macos-workspace", " mac-run-local-roles"),
    ] {
        let body = job_block(ci, job)?.lines().collect::<Vec<_>>();
        cockpit_release::workflow_targets::check_native_failure_diagnostics(&body, |step| {
            step.iter()
                .filter(|line| line.trim_start().starts_with("run: "))
                .any(|line| line.contains(entry))
        })
        .map_err(anyhow::Error::msg)?;
    }
    let mac_steps = mac.lines().collect::<Vec<_>>();
    cockpit_release::workflow_targets::check_native_comparison_observation(&mac_steps, |step| {
        step.iter().any(|line| {
            line.trim_start().starts_with("run: ") && line.contains(" mac-run-local-roles")
        })
    })
    .map_err(anyhow::Error::msg)?;
    let windows = job_block(ci, "windows-runtime-suites")?;
    for job in [mac, windows] {
        for line in job
            .lines()
            .filter(|line| line.contains("cargo test ") || line.contains("cargo clippy "))
        {
            ensure!(
                line.contains(mac_runner) || line.contains("--test revision_binding"),
                "native test commands must use the standalone warning scanner"
            );
        }
        ensure!(
            !job.contains("target/release/ai-cockpit")
                && !job.contains(r"target\release\ai-cockpit"),
            "native test jobs must not build a separate release Runtime for warning scans"
        );
    }
    cockpit_verification::workflow_structure::RepositoryGateDispatch::Release
        .check_workflow(release)
        .map_err(|error| {
            anyhow::anyhow!("workflow static policy failed: native release warning route: {error}")
        })?;
    require_contains(
        runner,
        "local gate timeout must be positive and at most 900 seconds",
        "native gate timeout bound",
    )?;
    Ok(())
}

fn check_ci_selector_trust(route: &str) -> Result<()> {
    let permissions = section(route, "    permissions:\n", "    outputs:\n")?;
    let mut grants = permissions.lines().map(str::trim).collect::<Vec<_>>();
    grants.sort_unstable();
    if grants.as_slice() != ["contents: read", "pull-requests: read"] {
        bail!("quality route token requires only contents and pull requests read permissions");
    }
    require_contains(
        route,
        "github.event.pull_request.base.sha || github.sha",
        "trusted selector source binding",
    )?;
    require_contains(
        route,
        r#""$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-select-route" build-selector"#,
        "separate trusted selector checkout",
    )?;
    require_before(
        route,
        "name: Build the trusted route selector",
        "name: Plan the dynamic quality route",
        "trusted selector build must precede route planning",
    )?;
    require_contains(
        route,
        "${{ steps.route_selector.outputs.sha256 }}",
        "trusted selector digest binding",
    )?;
    let workflow_source = workflow_step(route, "Checkout workflow controller source")?;
    let compile = workflow_step(route, "Compile the workflow controller and warning runner")?;
    let build = workflow_step(route, "Build the trusted route selector")?;
    let checkout_reference = format!(
        "uses: {}",
        cockpit_verification::action_runtime_policy::approved_action_reference("actions/checkout")
            .expect("registered checkout action")
    );
    for (step, line) in [
        (workflow_source, "id: route_controller_source"),
        (workflow_source, checkout_reference.as_str()),
        (workflow_source, "ref: ${{ github.workflow_sha }}"),
        (workflow_source, "path: target/route-controller-source"),
        (workflow_source, "persist-credentials: false"),
        (compile, "id: route_controller_compile"),
        (
            compile,
            "if: steps.route_controller_source.outputs.commit == github.workflow_sha",
        ),
        (compile, "working-directory: ${{ runner.temp }}"),
        (
            compile,
            r#"run: cargo build --quiet --locked --manifest-path "$GITHUB_WORKSPACE/target/route-controller-source/tests/ci/gate-plan-artifact/Cargo.toml" --bin cockpit-ci-select-route --bin cockpit-ci-build-warning-runner --target-dir "$RUNNER_TEMP/ci-route-tools""#,
        ),
        (
            build,
            "WORKFLOW_CONTROLLER_COMPILED: ${{ steps.route_controller_compile.outcome }}",
        ),
    ] {
        require_exact_line(
            step,
            line,
            "route controller must compile the workflow checkout",
        )?;
    }
    require_before(
        route,
        "name: Checkout workflow controller source",
        "name: Compile the workflow controller and warning runner",
        "route controller checkout must precede compilation",
    )?;
    require_before(
        route,
        "name: Compile the workflow controller and warning runner",
        "name: Build the trusted route selector",
        "route controller compilation must precede selector build",
    )?;
    let runtime = section(
        route,
        "name: Build the shared Rust gate-plan tool once",
        "name: Execute the dynamic quality route",
    )?;
    require_contains(
        runtime,
        "ROUTE_SELECTOR_CONTROL: ${{ steps.route_selector.outputs.controller }}",
        "candidate Runtime builder must reuse the trusted helper build",
    )?;
    require_exact_line(
        runtime,
        r#"run: '"$RUNNER_TEMP/ci-route-tools/debug/cockpit-ci-select-route" build-runtime'"#,
        "candidate Runtime must use the trusted builder after route planning",
    )?;
    if runtime.contains("cargo build") || runtime.contains("git -C") {
        bail!("candidate Runtime step must not compile or extract the trusted helper again");
    }
    Ok(())
}

fn check_precheck_order(ci: &str, release: &str) -> Result<()> {
    const LEGACY: &str = "bash tests/ci/run_repository_prechecks.sh --repo";
    const NATIVE: &str = "cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- --repo";
    let precheck_command = |block: &str| {
        if block.lines().any(|line| {
            let line = line.trim_start();
            line.strip_prefix("run: ")
                .unwrap_or(line)
                .starts_with(NATIVE)
        }) {
            NATIVE
        } else {
            LEGACY
        }
    };
    const ROUTE_SOURCE: &str = r#"run: cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- source-only --repo "$GITHUB_WORKSPACE""#;
    const PRECHECKS_CRATE: &str = "tests/ci/repository-prechecks/Cargo.toml";
    let route = job_block(ci, "route")?;
    require_before(
        route,
        ROUTE_SOURCE,
        "cargo build",
        "canonical cheap prechecks must precede cargo build",
    )?;
    if route
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("run:") && line.contains(PRECHECKS_CRATE))
        .ne([ROUTE_SOURCE])
        || route.contains(LEGACY)
    {
        bail!(
            "workflow static policy failed: development route must run only its source-only precheck; full prechecks belong to the quality gate"
        );
    }
    for (name, build) in [
        (
            "release_input_preflight",
            "--bin cockpit-ci-verify-release-helper -- seal-release-resolver",
        ),
        ("release_preflight", "cargo build"),
    ] {
        let block = job_block(release, name)?;
        require_before(
            block,
            precheck_command(block),
            build,
            &format!("{name} must run canonical cheap prechecks before cargo build"),
        )?;
    }
    let source = job_block(release, "release_preflight")?;
    require_contains(
        source,
        &format!(
            r#"{} "$GITHUB_WORKSPACE/release-source""#,
            precheck_command(source)
        ),
        "release prechecks must inspect the release source",
    )?;
    Ok(())
}

fn check_release_test_scheduling(workflow: &str) -> Result<()> {
    if workflow.lines().any(|line| {
        line.chars().next().is_some_and(char::is_whitespace)
            && line.trim_start().starts_with("for package in")
    }) {
        bail!("release gate policy failure: hard-coded package loop is forbidden");
    }
    if workflow.lines().any(|line| {
        !line.trim_start().starts_with('#')
            && line.contains("cargo test --workspace --all-targets --all-features --quiet")
    }) {
        bail!("release gate policy failure: one-shot workspace tests are not deterministic");
    }
    Ok(())
}

fn check_release_workspace_gates(root: &Path) -> Result<()> {
    let manifest = read_normalized_text(&root.join("tests/ci/repository_gate_manifest.json"))?;
    for (marker, diagnostic) in [
        (
            "__workspace-package-tests",
            "canonical manifest must derive workspace packages from cargo metadata",
        ),
        (
            r#""workspace_clippy""#,
            "canonical manifest must retain Clippy",
        ),
        (
            r#""workspace_format""#,
            "canonical manifest must retain rustfmt",
        ),
    ] {
        if !manifest.contains(marker) {
            bail!("release gate policy failure: {diagnostic}");
        }
    }
    Ok(())
}

fn repository_gate_dispatch_source(root: &Path) -> Result<String> {
    Ok(format!(
        "{}\n{}",
        read_normalized_text(&root.join("crates/cockpit-cli/src/main.rs"))?,
        read_normalized_text(&root.join("crates/cockpit-cli/src/dispatch/gate_routing.rs"))?,
    ))
}

fn workspace_package_runner_source(root: &Path) -> Result<String> {
    let runner =
        read_normalized_text(&root.join("crates/cockpit-cli/src/workspace_package_runner.rs"))?;
    let cli = repository_gate_dispatch_source(root)?;
    Ok(format!("{runner}\n{cli}"))
}

fn hosted_runtime_test_sources(root: &Path) -> Result<String> {
    let artifacts =
        read_normalized_text(&root.join("crates/cockpit-cli/tests/hosted_runtime_artifacts.rs"))?;
    let cleanup =
        read_normalized_text(&root.join("crates/cockpit-cli/tests/hosted_worktree_cleanup.rs"))?;
    Ok(format!("{artifacts}\n{cleanup}"))
}

fn check_release_matrix(root: &Path) -> Result<()> {
    let workflow = read_normalized_text(&root.join(".github/workflows/release.yml"))?;
    use cockpit_release::workflow_targets::{check_homebrew_smoke, check_official_targets};
    check_official_targets(&workflow)
        .and_then(|()| check_homebrew_smoke(&workflow))
        .map_err(|message| anyhow::anyhow!("release gate policy failure: {message}"))?;
    check_manual_upgrade_target(&workflow)
}

fn check_manual_upgrade_target(workflow: &str) -> Result<()> {
    let input = workflow
        .split_once("\n    inputs:\n")
        .and_then(|(_, inputs)| inputs.split_once("\n      target:\n"))
        .map(|(_, input)| input)
        .context("release gate policy failure: manual upgrade target input is missing")?;
    let fields: Vec<_> = input
        .lines()
        .take_while(|line| line.starts_with("        "))
        .map(str::trim)
        .collect();
    let defaults: Vec<_> = fields
        .iter()
        .filter_map(|line| line.strip_prefix("default: "))
        .collect();
    let ["x86_64-unknown-linux-gnu"] = defaults.as_slice() else {
        bail!(
            "release gate policy failure: manual upgrade target must default to x86_64-unknown-linux-gnu"
        );
    };
    let default = defaults[0];
    if !cockpit_release::workflow_targets::official_release_targets()
        .any(|target| target == default)
        || !fields.contains(&"type: string")
        || !fields.contains(&"required: false")
        || fields.iter().any(|line| line.starts_with("options:"))
    {
        bail!(
            "release gate policy failure: manual upgrade target must remain an optional supported single target"
        );
    }

    let binding = format!("TARGET: ${{{{ github.event.inputs.target || '{default}' }}}}");
    let job = job_block(workflow, "adopter_acceptance")?;
    {
        let step = "Run public installation and upgrade on the same runner";
        let body = workflow_step(job, step)?;
        let mut target_bindings = body.lines().map(str::trim).filter(|line| {
            line.split_once(':')
                .is_some_and(|(key, _)| key.trim_end() == "TARGET")
        });
        if target_bindings.next() != Some(binding.as_str()) || target_bindings.next().is_some() {
            bail!(
                "release gate policy failure: adopter_acceptance must bind the manual upgrade target exactly once using its default"
            );
        }
    }
    Ok(())
}

fn workflow_corpus_head(root: &Path) -> Result<Vec<u8>> {
    let bytes = workflow_corpus_git(root, &["show", &format!("HEAD:{CORPUS_PATH}")])?;
    require_workflow_corpus_bytes(&bytes)?;
    Ok(bytes)
}

fn check_workflow_checkout_contract(root: &Path) -> Result<()> {
    let raw = workflow_corpus_head(root)?;
    let exact = format!("/{CORPUS_PATH} -text");
    let original = read_normalized_text(&root.join(".gitattributes"))?;
    let old_rules = original
        .lines()
        .filter(|line| line.trim() != exact)
        .collect::<Vec<_>>();
    let temporary = tempfile::Builder::new()
        .prefix("fixed-corpus-checkout-")
        .tempdir()?;
    let checkout = temporary.path();
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let mut git = Command::new("git");
        for key in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_NAMESPACE",
            "GIT_QUARANTINE_PATH",
            "GIT_SHALLOW_FILE",
        ] {
            git.env_remove(key);
        }
        git.arg("-C").arg(checkout).args([
            "-c",
            "maintenance.autoDetach=false",
            "-c",
            "gc.autoDetach=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ]);
        workflow_git_output(git.args(args))
    };
    git(&["init", "-q"])?;
    git(&["config", "--local", "core.autocrlf", "false"])?;
    let target = checkout.join(CORPUS_PATH);
    let parent = Path::new(CORPUS_PATH)
        .parent()
        .context("fixed corpus directory")?;
    fs::create_dir_all(checkout.join(parent))?;
    fs::write(&target, &raw)?;
    let attributes = checkout.join(".gitattributes");
    fs::write(&attributes, format!("{}\n", old_rules.join("\n")))?;
    git(&["add", "."])?;
    git(&["commit", "-qm", "original corpus byte contract"])?;

    let sibling = format!("{CORPUS_PATH}.other");
    let other = format!("{}/other.txt", parent.display());
    let nested = format!("{}/nested/material.txt", parent.display());
    let probes = [
        CORPUS_PATH,
        &sibling,
        &other,
        &nested,
        ".ai/evidence/fixture.json",
        "src/other.rs",
    ];
    let read_attributes = || -> Result<BTreeMap<(String, String), String>> {
        let mut args = vec!["check-attr", "-z", "text", "diff", "--"];
        args.extend(probes);
        let fields = git(&args)?;
        let fields = std::str::from_utf8(&fields)?
            .split_terminator('\0')
            .collect::<Vec<_>>();
        anyhow::ensure!(
            fields.len() == probes.len() * 6,
            "invalid fixed corpus Git attribute output"
        );
        Ok(fields
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[path, name, value]| ((path.to_owned(), name.to_owned()), value.to_owned()))
            .collect())
    };
    let materialize = |mode: &str| -> Result<Vec<u8>> {
        fs::remove_file(&target)?;
        git(&[
            "-c",
            &format!("core.autocrlf={mode}"),
            "checkout-index",
            "--force",
            "--",
            CORPUS_PATH,
        ])?;
        Ok(fs::read(&target)?)
    };
    let before = read_attributes()?;
    let old = materialize("true")?;
    anyhow::ensure!(
        old.len() == 44
            && hex::encode(Sha256::digest(&old))
                == "378a97fa8af550855178dc5e8733f0dd5fb2b88b3270cef6c1d885959cd12fe1"
            && old != raw,
        "old rules must reproduce the CRLF transport defect"
    );
    let mut rules = old_rules;
    rules.push(&exact);
    fs::write(&attributes, format!("{}\n", rules.join("\n")))?;
    git(&["add", ".gitattributes"])?;
    git(&["commit", "-qm", "preserve only the fixed corpus bytes"])?;
    let after = read_attributes()?;
    let text = (CORPUS_PATH.to_owned(), "text".to_owned());
    let diff = (CORPUS_PATH.to_owned(), "diff".to_owned());
    anyhow::ensure!(
        before.len() == after.len()
            && before.iter().all(|(key, value)| after
                .get(key)
                .is_some_and(|current| (current != value) == (*key == text)))
            && after.get(&text).is_some_and(|v| v == "unset"),
        "fixed corpus Git attribute scope changed"
    );
    anyhow::ensure!(
        after.get(&diff).is_some_and(|v| v != "unset"),
        "the corpus must retain visible text diffs"
    );
    for mode in ["false", "true", "input"] {
        let bytes = materialize(mode)?;
        anyhow::ensure!(bytes == raw, "{mode}");
        require_workflow_corpus_bytes(&bytes)?;
    }
    let mut changed = raw;
    changed[0] = b'X';
    fs::write(&target, changed)?;
    git(&["add", "--", CORPUS_PATH])?;
    git(&["commit", "-qm", "negative corpus identity fixture"])?;
    let changed_head = git(&["show", &format!("HEAD:{CORPUS_PATH}")])?;
    anyhow::ensure!(
        require_workflow_corpus_bytes(&changed_head)
            .is_err_and(|error| error.to_string() == "fixed corpus SHA256 mismatch"),
        "a changed corpus blob must be rejected"
    );
    check_workflow_corpus_checkout(root)?;
    println!(
        "fixed corpus byte contract: old CRLF defect, false/true/input, exact scope and tamper rejection passed"
    );
    Ok(())
}

fn require_workflow_corpus_bytes(bytes: &[u8]) -> Result<()> {
    if bytes.len() != 43 {
        bail!("fixed corpus must retain its original 43 bytes");
    }
    if hex::encode(Sha256::digest(bytes)) != CORPUS_DIGEST {
        bail!("fixed corpus SHA256 mismatch");
    }
    Ok(())
}

fn workflow_corpus_git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    workflow_git_output(
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "maintenance.autoDetach=false",
                "-c",
                "gc.autoDetach=false",
            ])
            .args(args),
    )
}

fn workflow_git_output(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.output().context("start Git source fact check")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim_end());
    }
    Ok(output.stdout)
}

fn check_workflow_corpus_checkout(root: &Path) -> Result<()> {
    let attributes = read_normalized_text(&root.join(".gitattributes"))?;
    let exact = format!("/{CORPUS_PATH} -text");
    if attributes.lines().filter(|line| *line == exact).count() != 1 {
        bail!("the fixed corpus requires one exact -text rule");
    }
    let output = workflow_corpus_git(
        root,
        &["check-attr", "-z", "text", "diff", "--", CORPUS_PATH],
    )?;
    let fields = output.split(|byte| *byte == 0).collect::<Vec<_>>();
    let [text_path, b"text", text, diff_path, b"diff", diff, b""] = fields.as_slice() else {
        bail!("invalid fixed corpus Git attribute output");
    };
    if *text_path != CORPUS_PATH.as_bytes() || *diff_path != CORPUS_PATH.as_bytes() {
        bail!("invalid fixed corpus Git attribute path");
    }
    if *text != b"unset" {
        bail!("fixed corpus Git text attribute must be unset");
    }
    if *diff == b"unset" {
        bail!("the corpus must retain visible text diffs");
    }
    require_workflow_corpus_bytes(
        &fs::read(root.join(CORPUS_PATH)).context("read fixed corpus worktree bytes")?,
    )
}

fn check_fixed_corpus_source(root: &Path) -> Result<()> {
    let corpus = root.join(CORPUS_PATH);
    let metadata = fs::symlink_metadata(&corpus)
        .with_context(|| format!("inspect fixed corpus {}", corpus.display()))?;
    if !metadata.file_type().is_file() {
        bail!("fixed corpus must be a regular file");
    }
    let bytes =
        fs::read(&corpus).with_context(|| format!("read fixed corpus {}", corpus.display()))?;
    let digest = hex::encode(Sha256::digest(&bytes));
    if bytes.len() != 43 || digest != CORPUS_DIGEST {
        bail!("fixed corpus SHA256 mismatch");
    }
    let attributes = read_normalized_text(&root.join(".gitattributes"))?;
    let required_rule = format!("/{CORPUS_PATH} -text");
    if attributes
        .lines()
        .filter(|line| line.trim() == required_rule)
        .count()
        != 1
    {
        bail!("fixed corpus requires one exact -text attribute rule");
    }
    Ok(())
}

fn check_windows_split_policy(ci: &str) -> Result<()> {
    let suites = job_block(ci, "windows-runtime-suites")?;
    check_windows_repository_library_registration(suites)?;
    check_windows_aggregate_route(ci)?;
    check_windows_aggregate_results(ci)
}

fn check_windows_aggregate_route(ci: &str) -> Result<()> {
    let aggregate = job_block(ci, "windows-runtime")?;
    for (expected, label) in [
        (
            "needs: [route, platform-impact, windows-runtime-suites]",
            "Windows aggregate dependencies",
        ),
        (
            "github.event.pull_request.draft",
            "draft pull request route",
        ),
    ] {
        require_contains(aggregate, expected, label)?;
    }
    Ok(())
}

fn check_windows_aggregate_results(ci: &str) -> Result<()> {
    let aggregate = job_block(ci, "windows-runtime")?;
    for (expected, label) in [
        (
            "SUITES_RESULT: ${{ needs.windows-runtime-suites.result }}",
            "Windows suite result binding",
        ),
        (
            r#"run: '"$RUNNER_TEMP/ci-workflow-tools" windows-check-result'"#,
            "Windows aggregate fail-closed check",
        ),
    ] {
        require_contains(aggregate, expected, label)?;
    }
    check_trusted_workflow_tool(
        aggregate,
        "Checkout immutable Windows aggregate workflow tools",
        "Compile native Windows aggregate workflow tools",
        "windows_aggregate_workflow_source",
        "windows-aggregate-source",
    )?;
    let verify = workflow_step(aggregate, "Verify complete same-run Windows suite receipts")?;
    for (expected, label) in [
        (
            r#"run: '"$RUNNER_TEMP/ci-workflow-tools" windows-aggregate'"#,
            "native Windows aggregate verification",
        ),
        (
            "working-directory: ${{ runner.temp }}",
            "Windows suite receipt root",
        ),
        (
            "SUITES_RESULT: ${{ needs.windows-runtime-suites.result }}",
            "Windows verification suite status",
        ),
        (
            "PR_HEAD_SHA: ${{ github.event.pull_request.head.sha }}",
            "Windows suite head context",
        ),
        (
            "PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}",
            "Windows suite base context",
        ),
    ] {
        require_contains(verify, expected, label)?;
    }
    require_before(
        aggregate,
        "name: Require all Windows suite jobs to succeed",
        "name: Download exact Windows boundaries receipts",
        "require successful Windows matrix before downloads",
    )?;
    for suite in [
        "boundaries",
        "repository-library-lifecycle",
        "repository-library-remaining",
    ] {
        require_contains(
            aggregate,
            &format!("name: ci-revision-binding-windows-{suite}-${{{{ github.run_attempt }}}}"),
            "per-suite Windows revision binding",
        )?;
    }
    if aggregate.matches("skip-decompress: true").count() != 3
        || aggregate.matches("digest-mismatch: error").count() != 3
    {
        bail!("all Windows suite receipts require digest-checked downloads");
    }
    Ok(())
}

const PLATFORM_VALIDATION_JOBS: [(&str, &str, bool); 3] = [
    ("windows-runtime-suites", "windows_any", false),
    ("sbom_smoke", "linux_sbom_smoke", true),
    ("v1-behavioral-oracle", "v1_behavioral_oracle", false),
];

fn check_convergence_validation_fanout(ci: &str) -> Result<()> {
    check_independent_validation_dependencies(ci)
}

fn shared_route_platform_job(ci: &str) -> Result<&str> {
    let planner = job_block(ci, "platform-impact")?;
    require_contains(
        planner,
        "\n    needs: route\n",
        "platform planner depends only on the shared route",
    )?;
    Ok(planner)
}

fn check_independent_validation_dependencies(ci: &str) -> Result<()> {
    let planner = shared_route_platform_job(ci)?;
    let route = job_block(ci, "route")?;
    if route.contains("cockpit-ci-revision-binding") || route.contains("name: ci-tested-impact") {
        bail!("tested impact must be produced only by the independent platform planner");
    }
    for expected in [
        "steps.platform_controller.outputs.commit == github.workflow_sha",
        "name: ci-tested-impact",
        "name: ci-platform-selection",
        "--select-platform-impact",
    ] {
        require_contains(planner, expected, "trusted platform-impact route")?;
    }
    if planner
        .lines()
        .any(|line| line.trim_start().starts_with("continue-on-error:"))
    {
        bail!("missing platform selection evidence must not appear verified");
    }
    let reject = workflow_step(planner, "Reject missing platform selection evidence")?;
    require_exact_line(
        reject,
        r#"if: "!cancelled() && steps.select.outcome != 'success'""#,
        "missing platform selection evidence must fail even when the selector did not start",
    )?;
    require_exact_line(
        reject,
        r#"run: '"$RUNNER_TEMP/platform-tools/debug/cockpit-ci-revision-binding" --reject-missing-platform-impact'"#,
        "missing platform selection evidence must not appear verified; use the native verifier",
    )?;
    let retention = workflow_step(planner, "Retain verified platform selection")?;
    require_exact_line(
        retention,
        "if: steps.select.outcome == 'success'",
        "only the successful selector may retain verified platform evidence",
    )?;
    require_exact_line(
        retention,
        "if-no-files-found: error",
        "missing platform selection artifact must not appear verified",
    )?;
    cockpit_verification::workflow_structure::check_mac_validation_dependencies(ci)
        .map_err(anyhow::Error::msg)?;
    for (name, field, pr_only) in PLATFORM_VALIDATION_JOBS {
        let block = job_block(ci, name)?;
        require_contains(
            block,
            "\n    needs: [route, platform-impact]\n",
            "native validation jobs depend only on route and platform planning",
        )?;
        let event = if pr_only {
            "github.event_name == 'pull_request' && "
        } else {
            ""
        };
        let expected = format!(
            "\n    if: \"!cancelled() && {event}needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.{field} != 'false')\"\n"
        );
        require_contains(
            block,
            &expected,
            "verified platform guard with full fallback",
        )?;
    }
    if ci.lines().any(|line| line == "    needs: quality") {
        bail!("workflow static policy failed: validation jobs must not wait for quality");
    }
    Ok(())
}

fn check_development_convergence_source(root: &Path) -> Result<()> {
    read_normalized_text(&root.join(".github/workflows/ci.yml")).and_then(|ci| {
        check_development_convergence_declarations(&ci)?;
        check_native_ci_bootstraps(&ci, job_block(&ci, "development-check")?)
    })
}

fn run_development_convergence(root: &Path, test_name: &str, passed: &str) -> i32 {
    if let Err(error) = check_development_convergence_source(root) {
        eprintln!("{error:#}");
        return 1;
    }
    let mut command = Command::new("cargo");
    command
        .args([
            "test",
            "--locked",
            "-p",
            "cockpit-cli",
            "--test",
            "workflow_dynamic_convergence",
            "--",
            "--exact",
            test_name,
            "--test-threads=1",
        ])
        .current_dir(root);
    cargo_regression::run(
        WORKFLOW_CONVERGENCE_GATE,
        file!(),
        test_name,
        Some(passed),
        &mut command,
    )
}

fn check_development_convergence_declarations(ci: &str) -> Result<()> {
    require_contains(
        job_block(ci, "route")?,
        "github.event.pull_request.draft",
        "draft pull request route condition",
    )?;
    let development = job_block(ci, "development-check")?;
    require_development_runner(development)?;
    for (expected, label) in [
        (
            "github.event_name == 'workflow_dispatch'",
            "manual development event",
        ),
        (
            "timeout-minutes: 60",
            "full safety fallback needs a finite practical deadline",
        ),
        (
            "github.event_name == 'pull_request' && github.event.pull_request.draft",
            "draft development request condition",
        ),
        (
            "github.event_name == 'pull_request' || inputs.development_check == 'impact'",
            "development mode selection",
        ),
        (r#"--base "$DEVELOPMENT_BASE""#, "explicit development base"),
        (
            r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
            "Rust development impact owner",
        ),
        (
            "--gate-timeout-seconds 900",
            "hosted per-gate development deadline",
        ),
        (
            "DEVELOPMENT_BASE: ${{ github.event_name == 'pull_request' && github.event.pull_request.base.sha || 'origin/main' }}",
            "pull request base binding",
        ),
    ] {
        require_contains(development, expected, label)?;
    }
    require_contains(
        ci,
        "types: [opened, synchronize, reopened, ready_for_review, converted_to_draft]",
        "pull request lifecycle event coverage",
    )?;
    for (expected, label) in [
        (
            "github.repository_owner == github.actor",
            "repository owner actor check",
        ),
        (
            "github.repository_owner == github.triggering_actor",
            "repository owner trigger check",
        ),
        (
            "inputs.development_platform != 'macos' || github.ref == 'refs/heads/main'",
            "Mac platform branch guard",
        ),
        ("github.ref_type == 'branch'", "branch-only development run"),
        (
            "inputs.development_check != 'none'",
            "explicit development check selection",
        ),
        ("contents: read", "read-only development token"),
        (
            "persist-credentials: false",
            "nonpersistent checkout credentials",
        ),
    ] {
        require_contains(development, expected, label)?;
    }
    if development.contains("shell=True") {
        bail!("shell=True is forbidden in the development route");
    }
    for (expected, label) in [
        ("name: development-partial-", "partial route artifact name"),
        (
            "name: development-impact-${{ github.sha }}-${{ github.run_id }}-${{ github.run_attempt }}",
            "impact artifact run binding",
        ),
        (
            "path: ${{ github.workspace }}/target/development-impact-${{ github.run_id }}-${{ github.run_attempt }}",
            "impact artifact isolated path",
        ),
    ] {
        require_contains(development, expected, label)?;
    }
    Ok(())
}

fn check_development_route_policy(root: &Path, ci: &str) -> Result<()> {
    require_contains(
        ci,
        "github.event.pull_request.draft",
        "draft pull request route condition",
    )?;
    let development = job_block(ci, "development-check")?;
    require_development_runner(development)?;
    if development.contains("shell=True") {
        bail!("shell=True is forbidden in the development route");
    }
    for (expected, label) in [
        (
            "github.event_name == 'workflow_dispatch'",
            "manual development event",
        ),
        ("timeout-minutes: 60", "development execution deadline"),
        (
            "github.event_name == 'pull_request' && github.event.pull_request.draft",
            "draft development request condition",
        ),
        (
            "github.event_name == 'pull_request' || inputs.development_check == 'impact'",
            "development mode selection",
        ),
        ("--base \"$DEVELOPMENT_BASE\"", "explicit development base"),
        (
            r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
            "Rust development impact owner",
        ),
        (
            "--gate-timeout-seconds 900",
            "hosted per-gate development deadline",
        ),
        (
            "DEVELOPMENT_BASE: ${{ github.event_name == 'pull_request' && github.event.pull_request.base.sha || 'origin/main' }}",
            "pull request base binding",
        ),
        (
            "github.repository_owner == github.actor",
            "repository owner actor check",
        ),
        (
            "github.repository_owner == github.triggering_actor",
            "repository owner trigger check",
        ),
        (
            "inputs.development_platform != 'macos' || github.ref == 'refs/heads/main'",
            "Mac platform branch guard",
        ),
        (
            r#"run: '"$DEVELOPMENT_DISPATCHER" --verify-workflow-source'"#,
            "bounded development dispatcher command",
        ),
        ("github.ref_type == 'branch'", "branch-only development run"),
        (
            "inputs.development_check != 'none'",
            "explicit development check selection",
        ),
        ("contents: read", "read-only development token"),
        (
            "persist-credentials: false",
            "nonpersistent checkout credentials",
        ),
        ("name: development-partial-", "partial route artifact name"),
        (
            "name: development-impact-${{ github.sha }}-${{ github.run_id }}-${{ github.run_attempt }}",
            "impact artifact run binding",
        ),
        (
            "path: ${{ github.workspace }}/target/development-impact-${{ github.run_id }}-${{ github.run_attempt }}",
            "impact artifact isolated path",
        ),
    ] {
        require_contains(development, expected, label)?;
    }
    check_native_ci_bootstraps(ci, development)?;
    let dispatcher = read_normalized_text(&root.join("tests/ci/development-check/src/main.rs"))?;
    for (expected, label) in [
        (
            "verify_workflow_source()?",
            "native immutable workflow revision verification",
        ),
        ("GITHUB_WORKFLOW_SHA", "workflow source revision binding"),
        ("omitted_scope:", "partial result scope"),
        ("complete: false", "partial receipt completion status"),
        (
            "head_revision: head.trim()",
            "partial receipt source revision",
        ),
        (
            r#"["cargo", "test", "--locked", "--package", package]"#,
            "direct package test argv",
        ),
    ] {
        require_contains(&dispatcher, expected, label)?;
    }
    require_contains(
        ci,
        "types: [opened, synchronize, reopened, ready_for_review, converted_to_draft]",
        "pull request lifecycle event coverage",
    )?;
    check_current_fixed_runtime_comparisons_absent(ci)
}

pub(crate) fn check_current_fixed_runtime_comparisons_absent(ci: &str) -> Result<()> {
    if ci.contains("  historical-compatibility:\n")
        || ci.contains("      historical_compatibility:\n")
    {
        bail!("retired historical Runtime comparison must not be scheduled in current CI");
    }
    Ok(())
}

fn check_native_ci_bootstraps(ci: &str, development: &str) -> Result<()> {
    let audit = job_block(ci, "dependency_audit")?;
    let trusted = "ref: ${{ github.workflow_sha }}";
    let selected = "ref: ${{ github.sha }}";
    let checks: [(&str, &str, &[&str]); 9] = [
        (
            audit,
            "Checkout immutable dependency audit workflow source",
            &[trusted],
        ),
        (
            audit,
            "Checkout selected dependency audit source",
            &[selected, "path: dependency-audit-source"],
        ),
        (
            audit,
            "Compile the Rust dependency audit build guard",
            &["tests/ci/dependency-audit-build.rs"],
        ),
        (
            audit,
            "Build the dependency audit entry point",
            &[
                r#"run: './.dependency-audit-build "$AUDIT_BUILD_SOURCE"'"#,
                "AUDIT_BUILD_SOURCE: ${{ github.workspace }}/dependency-audit-source",
            ],
        ),
        (
            audit,
            "Audit the entire Cargo lockfile",
            &[
                "source-directory: ${{ github.workspace }}/dependency-audit-source",
                "runtime: ${{ github.workspace }}/dependency-audit-source/target/debug/ai-cockpit",
            ],
        ),
        (
            development,
            "Checkout immutable development workflow source",
            &[trusted],
        ),
        (
            development,
            "Checkout selected bounded development source",
            &[selected, "path: development-source"],
        ),
        (
            development,
            "Build bounded development dispatcher",
            &[
                "working-directory: tests/ci/development-check",
                "run: cargo build --quiet --locked",
                "CARGO_TARGET_DIR: ${{ runner.temp }}/development-dispatch-build",
            ],
        ),
        (
            development,
            "Execute the selected bounded development package check",
            &[
                "working-directory: development-source",
                "DEVELOPMENT_WORKFLOW_SOURCE: ${{ github.workspace }}",
                "EXPECTED_SHA: ${{ github.sha }}",
                "runner.os == 'Windows' && 'cockpit-development-check.exe'",
                r#"run: '"$DEVELOPMENT_DISPATCHER" --verify-workflow-source'"#,
            ],
        ),
    ];
    for (job, name, required) in checks {
        let step = workflow_step(job, name)?;
        for expected in required {
            require_contains(step, expected, name)?;
        }
    }
    Ok(())
}

fn check_trusted_workflow_tool(
    job: &str,
    checkout: &str,
    build: &str,
    checkout_id: &str,
    source: &str,
) -> Result<()> {
    let checkout_step = workflow_step(job, checkout)?;
    for expected in [
        format!(
            "uses: {}",
            cockpit_verification::action_runtime_policy::approved_action_reference(
                "actions/checkout"
            )
            .expect("registered checkout action")
        ),
        "ref: ${{ github.workflow_sha }}".to_owned(),
        "persist-credentials: false".to_owned(),
        format!("id: {checkout_id}"),
        format!("path: {source}"),
    ] {
        require_contains(checkout_step, &expected, checkout)?;
    }
    let build_step = workflow_step(job, build)?;
    require_contains(
        build_step,
        "working-directory: ${{ runner.temp }}",
        "CI tool build must be outside the selected checkout",
    )?;
    for expected in [
        format!("if: steps.{checkout_id}.outputs.commit == github.workflow_sha"),
        format!(
            "run: rustc --edition=2024 -D warnings \"$GITHUB_WORKSPACE/{source}/tests/ci/workflow-tools.rs\" -o \"$RUNNER_TEMP/ci-workflow-tools\""
        ),
    ] {
        require_contains(build_step, &expected, build)?;
    }
    require_before(
        job,
        checkout,
        build,
        "checkout trusted workflow source before compiling its tool",
    )
}

fn check_native_workflow_driver_source(root: &Path) -> Result<()> {
    let native = read_normalized_text(&root.join("tests/ci/workflow-tools.rs"))?;
    for (expected, label) in [
        (
            "verify_source(&source, &env::var(\"GITHUB_WORKFLOW_SHA\")?)?",
            "native trusted workflow revision guard",
        ),
        (
            "status(Command::new(runtime).args([\"__ci-quality-route\", \"verify-hosted-observer\"]))?",
            "hosted observer digest guard",
        ),
        (
            ".arg(\"__hosted-runtime-verification\")",
            "native hosted Runtime invocation",
        ),
        (
            "\"cockpit-ci-revision-binding\"",
            "native revision binding helper",
        ),
        (
            "append_path(\"GITHUB_ENV\", \"TMPDIR\", &root, \"/\")",
            "Mac canonical temporary directory export",
        ),
        ("\"--no-run\",", "Mac workspace precompile command"),
        (
            "\"--message-format=json-render-diagnostics\"",
            "Mac precompile diagnostics",
        ),
        ("mac-workspace-build.jsonl", "Mac precompile artifact path"),
        (
            "retained_owner_cleanup_tests::independent_cli_requests_cleanup_from_real_owner",
            "Mac independent owner cleanup test",
        ),
    ] {
        require_contains(&native, expected, label)?;
    }
    hosted_runner_policy::check_mac_cleanup_executable_binding(root, &native)?;
    let hosted = section(&native, "fn hosted_verification()", "fn run()")?;
    for (expected, label) in [
        (
            r#"Path::new("target/release/ai-cockpit")"#,
            "hosted verifier candidate Runtime binding changed",
        ),
        (
            r#".arg(runtime)"#,
            "hosted verifier candidate Runtime argument changed",
        ),
        (
            r#".arg(path("GITHUB_WORKSPACE")?)"#,
            "hosted verifier repository argument changed",
        ),
        (
            r#".arg(path("ROUTE_CONTRACT_PATH")?)"#,
            "hosted verifier Contract argument changed",
        ),
        (
            r#".arg("target")"#,
            "hosted verifier report directory changed",
        ),
    ] {
        require_contains(hosted, expected, label)?;
    }
    require_before(
        hosted,
        "\"verify-hosted-observer\"",
        ".arg(\"__hosted-runtime-verification\")",
        "verify observer digest before hosted verification",
    )
}

pub(crate) fn job_block<'a>(workflow: &'a str, name: &str) -> Result<&'a str> {
    let jobs_start = workflow
        .find("jobs:\n")
        .ok_or_else(|| anyhow::anyhow!("workflow has no jobs section"))?;
    let section_start = jobs_start + "jobs:\n".len();
    let jobs = &workflow[section_start..];
    let marker = format!("  {name}:\n");
    let relative_start = jobs
        .find(&marker)
        .ok_or_else(|| anyhow::anyhow!("workflow job is missing: {name}"))?;
    let block_start = section_start + relative_start;
    let body_start = block_start + marker.len();
    let body = &workflow[body_start..];
    let mut end = body_start;
    for line in body.split_inclusive('\n') {
        if is_job_header(line) {
            return Ok(&workflow[block_start..end]);
        }
        end += line.len();
    }
    Ok(&workflow[block_start..])
}

fn workflow_step<'a>(job: &'a str, name: &str) -> Result<&'a str> {
    let marker = format!("      - name: {name}\n");
    let count = job.matches(&marker).count();
    if count != 1 {
        bail!("workflow static policy failed: hosted artifact step missing or duplicated: {name}");
    }
    let start = job
        .find(&marker)
        .ok_or_else(|| anyhow::anyhow!("workflow step is missing: {name}"))?;
    let body_start = start + marker.len();
    let end = job[body_start..]
        .find("\n      - name: ")
        .map(|offset| body_start + offset + 1)
        .unwrap_or(job.len());
    Ok(&job[start..end])
}

fn is_job_header(line: &str) -> bool {
    let Some(key) = line.strip_prefix("  ") else {
        return false;
    };
    let key = key.trim_end_matches(['\r', '\n']);
    if key.starts_with(' ') || !key.ends_with(':') {
        return false;
    }
    let name = &key[..key.len() - 1];
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn require_contains(content: &str, expected: &str, label: &str) -> Result<()> {
    if !content.contains(expected) {
        bail!("workflow static policy failed: {label}");
    }
    Ok(())
}

fn require_exact_line(content: &str, expected: &str, label: &str) -> Result<()> {
    if !content.lines().any(|line| line.trim() == expected) {
        bail!("workflow static policy failed: {label}");
    }
    Ok(())
}

fn require_token(content: &str, expected: &str, label: &str) -> Result<()> {
    let present = content.match_indices(expected).any(|(offset, _)| {
        let before = content[..offset].chars().next_back();
        let after = content[offset + expected.len()..].chars().next();
        let is_token_character =
            |character: char| character.is_ascii_alphanumeric() || character == '_';
        !before.is_some_and(is_token_character) && !after.is_some_and(is_token_character)
    });
    if !present {
        bail!("workflow static policy failed: {label}");
    }
    Ok(())
}

fn require_before(content: &str, earlier: &str, later: &str, message: &str) -> Result<()> {
    let earlier_offset = content
        .find(earlier)
        .ok_or_else(|| anyhow::anyhow!("workflow static policy failed: {message}"))?;
    let later_offset = content
        .find(later)
        .ok_or_else(|| anyhow::anyhow!("workflow static policy failed: {message}"))?;
    if earlier_offset >= later_offset {
        bail!("workflow static policy failed: {message}");
    }
    Ok(())
}

fn section<'a>(content: &'a str, start: &str, end: &str) -> Result<&'a str> {
    let start_offset = content
        .find(start)
        .ok_or_else(|| anyhow::anyhow!("workflow static policy section is missing: {start}"))?;
    let body_start = start_offset + start.len();
    let body = &content[body_start..];
    let end_offset = body.find(end).unwrap_or(body.len());
    Ok(&body[..end_offset])
}

pub fn run_reference_example_commands(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    use cockpit_verification::reference_examples::RuntimeSelection;
    let first = arguments.next();
    let (first, selection) =
        if first.as_deref() == Some(std::ffi::OsStr::new("--cold-runtime-fallback")) {
            (None, RuntimeSelection::ColdCurrentFallback)
        } else {
            (first, RuntimeSelection::CurrentExecutable)
        };
    run_command(
        "__reference-example-commands",
        first.into_iter().chain(arguments),
        |root| emit_reference_examples(root, selection),
    )
}

pub(crate) fn check_reference_examples(root: &Path) -> Result<()> {
    emit_reference_examples(
        root,
        cockpit_verification::reference_examples::RuntimeSelection::CurrentExecutable,
    )
}

fn emit_reference_examples(
    root: &Path,
    selection: cockpit_verification::reference_examples::RuntimeSelection,
) -> Result<()> {
    let count = cockpit_verification::reference_examples::check(root, selection)?;
    println!("validated {count} current command examples");
    Ok(())
}

pub fn run_getting_started_semantic(arguments: impl Iterator<Item = OsString>) -> i32 {
    run_command(
        "__getting-started-semantic",
        arguments,
        emit_getting_started_semantic,
    )
}

pub(crate) fn emit_getting_started_semantic(root: &Path) -> Result<()> {
    use cockpit_verification::onboarding::{Mode, SUCCESS, check};
    check(root, Mode::Strict)?;
    println!("{SUCCESS}");
    Ok(())
}
