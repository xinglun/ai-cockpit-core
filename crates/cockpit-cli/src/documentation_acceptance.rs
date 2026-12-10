use crate::no_warnings::child_exit_code;
use crate::{
    documentation_reader,
    local_process_diagnostics::{PerformanceOperation, ProcessBudget},
    repository_precheck,
};
use anyhow::{Context, Result, anyhow};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

fn child_exit(command: &mut Command) -> Result<i32> {
    let status = command
        .status()
        .with_context(|| format!("start {:?}", command.get_program()))?;
    Ok(child_exit_code(&status))
}

fn reference_regression(selection: &[&str]) -> Result<i32> {
    child_exit(
        Command::new("cargo")
            .env_remove("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY")
            .env_remove("AI_COCKPIT_COLD_ONBOARDING_REPO")
            .args([
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-verification",
                "--test",
                "reference_comparison_docs",
            ])
            .args(selection),
    )
}

fn pull_request_stage() -> bool {
    std::env::var_os("AI_COCKPIT_GATE_STAGE").as_deref() == Some(OsStr::new("pull_request"))
}

fn check_repository_status(root: &Path) -> Result<()> {
    cockpit_repository::check_documentation_status_consistency(root).map_err(anyhow::Error::msg)?;
    println!("work item status consistency passed");
    Ok(())
}

fn check_status(root: &Path, pull_request: bool, unattached: bool) -> Result<()> {
    let explicit_root = std::env::var_os("AI_COCKPIT_STATUS_DOCS_REPO")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    if pull_request {
        println!(
            "terminal documentation status consistency is deferred until merge-stage validation"
        );
    } else if unattached && explicit_root.is_none() {
        println!(
            "terminal documentation status consistency: not applicable (unattached source; no evidence claimed)"
        );
    } else {
        check_repository_status(explicit_root.as_deref().unwrap_or(root))?;
    }
    Ok(())
}

pub(crate) fn run_status(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let usage = || {
        eprintln!("usage: __documentation-status --repo <REPO> [--require-records]");
        2
    };
    let (Some(option), Some(root)) = (arguments.next(), arguments.next()) else {
        return usage();
    };
    if option != "--repo" {
        return usage();
    }
    let root = PathBuf::from(root);
    let result = match (arguments.next(), arguments.next()) {
        (Some(option), None) if option == "--require-records" => check_repository_status(&root),
        (None, None) => {
            let unattached = cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(&root);
            check_status(&root, pull_request_stage(), unattached)
        }
        _ => return usage(),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn accept(receipt: &Path) -> Result<i32> {
    let root = std::env::current_dir().context("resolve documentation repository")?;
    let code = reference_regression(&["historical_parity::"])?;
    if code != 0 {
        return Ok(code);
    }
    let unattached =
        cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(&root);
    let pull_request = pull_request_stage();
    if !pull_request && !unattached {
        let path = root.join(receipt);
        validate_promotion(&path)?;
    }
    repository_precheck::emit_documentation_budget(&root)?;
    documentation_reader::check(&root)?;
    check_status(&root, pull_request, unattached)?;
    let code = reference_regression(&["--", "--skip", "historical_parity::"])?;
    if code != 0 {
        return Ok(code);
    }
    repository_precheck::emit_getting_started_semantic(&root)?;
    repository_precheck::check_reference_examples(&root)?;
    println!("documentation acceptance passed");
    Ok(0)
}

fn cold_reader(root: &Path, options: &[&str]) -> Result<i32> {
    child_exit(
        Command::new("cargo")
            .args([
                "run",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "cockpit-verification",
                "--bin",
                "cockpit-documentation-reader",
                "--",
            ])
            .arg(root)
            .args(options),
    )
}

fn preloaded_binary_is_current(executable: &OsStr) -> bool {
    let Some(current) = std::env::current_exe()
        .ok()
        .and_then(|path| std::fs::canonicalize(path).ok())
    else {
        return false;
    };
    std::fs::canonicalize(Path::new(executable)).is_ok_and(|candidate| candidate == current)
}

pub(crate) fn run_preloaded_runtime(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let usage = || {
        eprintln!("usage: __documentation-acceptance-runtime --repo <REPO>");
        2
    };
    let (Some(option), Some(root)) = (arguments.next(), arguments.next()) else {
        return usage();
    };
    if option != "--repo" || arguments.next().is_some() {
        return usage();
    }
    let root = PathBuf::from(root);
    let pull_request = pull_request_stage();
    let outcome: Result<i32> = (|| {
        repository_precheck::emit_documentation_budget(&root)?;
        documentation_reader::check(&root)?;
        let status_unattached =
            cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(
                &root,
            );
        check_status(&root, pull_request, status_unattached)?;
        let code = child_exit(
            Command::new("cargo")
                .env("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY", "")
                .env("AI_COCKPIT_COLD_ONBOARDING_REPO", &root)
                .args([
                    "test",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-verification",
                    "--test",
                    "reference_comparison_docs",
                    "--",
                    "--skip",
                    "historical_parity::",
                ]),
        )?;
        if code != 0 {
            return Ok(code);
        }
        repository_precheck::emit_getting_started_semantic(&root)?;
        repository_precheck::check_reference_examples(&root)?;
        Ok(0)
    })();
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn shared_accept(arguments: impl Iterator<Item = OsString>) -> Result<i32> {
    let root = std::env::current_dir().context("resolve documentation repository")?;
    let code = reference_regression(&["historical_parity::"])?;
    if code != 0 {
        return Ok(code);
    }
    let preloaded =
        std::env::var_os("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN").filter(|value| !value.is_empty());
    let mut budget = ProcessBudget::new(PerformanceOperation::DocumentationAcceptanceCliCalls);
    let outcome = accept_checks(&root, preloaded.as_deref(), arguments, &mut budget);
    budget.finish();
    outcome
}

fn accept_checks(
    root: &Path,
    preloaded: Option<&OsStr>,
    arguments: impl Iterator<Item = OsString>,
    budget: &mut ProcessBudget,
) -> Result<i32> {
    let mut preloaded_check = |option: &str, flags: &[&str]| {
        budget.run(|| {
            child_exit(
                Command::new(preloaded.expect("preloaded documentation binary"))
                    .args([option, "--repo"])
                    .arg(root)
                    .args(flags),
            )
        })
    };
    let unattached = if preloaded.is_some() {
        match preloaded_check("__documentation-reader", &["--source-only"])
            .context("check whether terminal documentation records are available")?
        {
            0 => true,
            1 => false,
            code => {
                eprintln!(
                    "documentation source check exited with {code}; subsequent checks were not started"
                );
                return Ok(code);
            }
        }
    } else {
        cockpit_verification::documentation_reader::source_only_terminal_records_unavailable(root)
    };
    let mut receipt = None;
    let mut arguments = arguments;
    while let Some(option) = arguments.next() {
        if option != "--promotion-receipt" {
            eprintln!(
                "unknown documentation acceptance option: {}",
                option.to_string_lossy()
            );
            return Ok(2);
        }
        let Some(path) = arguments.next() else {
            eprintln!("--promotion-receipt requires a path");
            return Ok(2);
        };
        receipt = (!path.is_empty()).then(|| root.join(path));
    }
    let pull_request = pull_request_stage();
    if let Some(path) = receipt.filter(|_| !pull_request && !unattached) {
        validate_promotion(&path)?;
    }
    if preloaded.is_some_and(preloaded_binary_is_current) {
        let code = preloaded_check("__documentation-acceptance-runtime", &[])?;
        if code == 0 {
            println!("documentation acceptance passed");
        }
        return Ok(code);
    }
    if preloaded.is_some() {
        for check in [
            "__repository-precheck-doc-budget",
            "__documentation-reader",
            "__documentation-status",
        ] {
            let code = preloaded_check(check, &[])?;
            if code != 0 {
                return Ok(code);
            }
        }
        let code = child_exit(
            Command::new("cargo")
                .env("AI_COCKPIT_COLD_ONBOARDING_DIRECTORY", "")
                .env("AI_COCKPIT_COLD_ONBOARDING_REPO", root)
                .args([
                    "test",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-verification",
                    "--test",
                    "reference_comparison_docs",
                    "--",
                    "--skip",
                    "historical_parity::",
                ]),
        )?;
        if code != 0 {
            return Ok(code);
        }
        for check in ["__getting-started-semantic", "__reference-example-commands"] {
            let code = preloaded_check(check, &[])?;
            if code != 0 {
                return Ok(code);
            }
        }
    } else {
        let code = cold_reader(root, &[])?;
        if code != 0 {
            return Ok(code);
        }
        check_status(root, pull_request, unattached)?;
        let code = cold_reader(root, &["--run-cold-onboarding"])?;
        if code != 0 {
            return Ok(code);
        }
    }
    println!("documentation acceptance passed");
    Ok(0)
}

fn validate_promotion(path: &Path) -> Result<()> {
    let digest = std::env::var_os("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST").unwrap_or_default();
    let expected = digest.to_str().ok_or_else(|| {
        anyhow!(
            "{}: promotion receipt route identity is stale",
            path.display()
        )
    })?;
    cockpit_verification::promotion_receipt::validate(path, expected).map_err(anyhow::Error::msg)
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let args: Vec<_> = arguments.collect();
    let outcome = match args.as_slice() {
        [path] if !path.to_string_lossy().starts_with("--") => accept(Path::new(path)),
        _ => shared_accept(args.into_iter()),
    };
    match outcome {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}
