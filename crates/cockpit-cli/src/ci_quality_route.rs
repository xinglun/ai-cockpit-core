#[cfg(target_os = "linux")]
mod dispatch;
#[cfg(target_os = "linux")]
use dispatch::{contract_gate_command, hosted_gate_command, hosted_verification_repository};

use anyhow::{Context, Result, anyhow, ensure};
use cockpit_verification::gate_plan::GatePlan;

use crate::workspace_package_runner::{
    WORKSPACE_PACKAGE_GATE_ID, passed_workspace_coverage_digest,
};
use serde::Deserialize;
use std::{
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use crate::{
    GatePlanCliFailure, GatePlanOptions, resolve_git_revision, resolve_repo_path, run_gate_plan,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    contract_path: Option<PathBuf>,
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    match run_from_environment(arguments) {
        Ok(()) => 0,
        Err(error) => crate::print_cli_error(&error),
    }
}

fn run_from_environment(arguments: impl Iterator<Item = OsString>) -> Result<()> {
    let repo = PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?)
        .canonicalize()?;
    match arguments.collect::<Vec<_>>().as_slice() {
        [] => plan_from_environment(&repo),
        [argument] if argument == "record-build-digests" => record_build_digests(&repo),
        [argument] if argument == "verify-shared-route" => verify_shared_route(&repo),
        [argument] if argument == "verify-workspace-coverage-receipt" => {
            verify_workspace_coverage(&repo)
        }
        [argument] if argument == "verify-work-item-counterparts" => {
            verify_work_item_counterparts(&repo)
        }
        #[cfg(target_os = "linux")]
        [argument] if argument == "evaluate-contract" => evaluate_contract(&repo),
        #[cfg(target_os = "linux")]
        [argument] if argument == "verify-hosted-observer" => verify_hosted_observer(&repo),
        #[cfg(target_os = "linux")]
        [argument]
            if argument
                == cockpit_verification::workflow_structure::RepositoryGateDispatch::Ci
                    .operation() =>
        {
            run_hosted_gates(&repo)
        }
        _ => anyhow::bail!("unknown CI quality route operation"),
    }
}

fn plan_from_environment(repo: &Path) -> Result<()> {
    let event = env::var("GITHUB_EVENT_NAME")?;
    let stage = match event.as_str() {
        "pull_request" => "pull_request",
        "push" => "merge",
        _ => return Err(anyhow!("unsupported shared CI quality route event")),
    };
    let head = env::var("ROUTE_HEAD_REVISION")?;
    ensure!(
        matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "CI route requires a full head commit ID"
    );
    let base = match env::var("ROUTE_BASE_REVISION")?.as_str() {
        "" => resolve_git_revision(repo, &format!("{head}^"))?,
        base => base.to_owned(),
    };
    let selection = resolve_repo_path(repo, Path::new("target/quality-selection.json"))?;
    let selection_report: serde_json::Value = serde_json::from_slice(&fs::read(selection)?)
        .context("read shared CI work-item selection")?;
    if selection_report["state"] == "failed" {
        if crate::work_item_selection::conflict_handoff::matches(&selection_report, &event, &head) {
            eprintln!(
                "work_item_selection_handoff: {}",
                serde_json::to_string(&selection_report)?
            );
            anyhow::bail!(
                "{} {}: {}",
                selection_report["failureCode"],
                selection_report["conflictingWorkItemIds"],
                crate::work_item_selection::conflict_handoff::REMEDIATION
            );
        }
        anyhow::bail!("failed Work Item selection cannot plan an ordinary CI route");
    }
    let selection: Selection =
        serde_json::from_value(selection_report).context("parse current CI work-item selection")?;
    check_committed_route_source(repo, &event, &base, &head)?;
    let receipt = Path::new("target/quality-route.json");
    run_gate_plan(GatePlanOptions {
        repo,
        manifest: Path::new("tests/ci/repository_gate_manifest.json"),
        base: &Some(base),
        head: &Some(head),
        stage: &Some(stage.to_owned()),
        risk: &Some("normal".to_owned()),
        contract: selection.contract_path.as_ref(),
        receipt,
        validate_receipt: false,
        hosted_verification_repository: None,
        hosted_verification_orchestration: None,
        run_hosted_workspace_packages: false,
    })
    .map_err(|error| anyhow::Error::new(GatePlanCliFailure::from_error(error)))?;
    let route: GatePlan = serde_json::from_slice(&fs::read(resolve_repo_path(repo, receipt)?)?)?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        OpenOptions::new().append(true).open(output)?,
        "route_receipt_digest={}",
        route.receipt_digest
    )?;
    Ok(())
}

fn check_committed_route_source(repo: &Path, event: &str, base: &str, head: &str) -> Result<()> {
    let tested = env::var("GITHUB_SHA").context("committed source policy requires GITHUB_SHA")?;
    let checkout = String::from_utf8(crate::run_git_bytes(
        repo,
        &[
            "--no-replace-objects".into(),
            "rev-parse".into(),
            "HEAD".into(),
        ],
    )?)?;
    ensure!(
        checkout.trim() == tested,
        "committed source policy checkout does not match GITHUB_SHA"
    );
    crate::local_repository_gates::source_policy_revision::check_exact_ci_source(
        repo, event, &tested, base, head,
    )?;
    crate::first_party_script_policy::enforce_committed_source_policy(repo, base, &tested)
        .context("CI shared committed source policy rejected or unavailable")?;
    println!("CI shared committed source policy passed: {base}..{tested}");
    Ok(())
}

fn record_build_digests(repo: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io;
    let target = repo.join("target");
    let release = target.join("release");
    for directory in [&target, &release] {
        ensure!(
            fs::symlink_metadata(directory)?.is_dir(),
            "CI build destination must be a regular directory"
        );
    }
    for name in [
        "ai-cockpit",
        "cockpit-runtime-shadow-policy",
        "cockpit-process-observer-test-runner",
    ] {
        let path = release.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file(),
            "CI build artifact {name} must be a regular file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "CI build artifact {name} is not executable"
            );
        }
        let mut digest = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut digest)?;
        let mut output = fs::File::create_new(release.join(format!("{name}.sha256")))?;
        writeln!(output, "{}", hex::encode(digest.finalize()))?;
    }
    Ok(())
}

fn verify_shared_route(repo: &Path) -> Result<()> {
    read_verified_shared_route(repo).map(|_| ())
}

fn read_verified_shared_route(repo: &Path) -> Result<GatePlan> {
    let expected = env::var("ROUTE_RECEIPT_DIGEST_FROM_PLAN")?;
    let route_path = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/quality-route.json"),
        "shared quality route",
    )?;
    let route: GatePlan =
        crate::local_repository_gates::read_json_regular(&route_path, "shared quality route")?;
    route
        .validate_receipt_digest()
        .map_err(|error| anyhow!("{error:?}"))?;
    ensure!(
        route.receipt_digest == expected,
        "quality route receipt changed between planning and execution"
    );
    Ok(route)
}

fn verify_workspace_coverage(repo: &Path) -> Result<()> {
    let route = read_verified_shared_route(repo)?;
    let report_path = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/repository-gates.json"),
        "repository gate report",
    )?;
    let report: serde_json::Value =
        crate::local_repository_gates::read_json_regular(&report_path, "repository gate report")?;
    ensure!(
        report["schemaVersion"] == 2
            && report["state"] == "passed"
            && report["route"]["receiptDigest"] == route.receipt_digest
            && report["executionOrder"] == serde_json::json!(route.execution_order),
        "workspace package coverage requires the successful report for the verified repository gate plan"
    );
    let selected = route
        .execution_order
        .iter()
        .any(|id| id == WORKSPACE_PACKAGE_GATE_ID);
    let results = report["gates"]
        .as_array()
        .context("repository gate results missing")?;
    let mut results = results
        .iter()
        .filter(|gate| gate["id"] == WORKSPACE_PACKAGE_GATE_ID);
    let workspace = results.next();
    ensure!(
        results.next().is_none() && workspace.is_some() == selected,
        "workspace package coverage result does not match gate selection"
    );
    let ids = |field: &str| -> Result<usize> {
        Ok(report[field]
            .as_array()
            .with_context(|| format!("repository gate report is missing {field}"))?
            .iter()
            .filter(|id| *id == WORKSPACE_PACKAGE_GATE_ID)
            .count())
    };
    ensure!(
        ids("reusedGateIds")? == 0,
        "workspace package coverage must come from this run"
    );
    let launched = ids("launchedGateIds")?;
    let verified = match workspace {
        None if launched == 0 => false,
        Some(gate)
            if gate["state"] == "not_applicable"
                && gate["notApplicableReason"] == "confirmed_unaffected_by_tested_source"
                && gate["coverageClaimed"] == false
                && launched == 0 =>
        {
            false
        }
        Some(gate) if gate["state"] == "passed" && launched == 1 => {
            ensure!(
                gate["workspaceCoverageDigest"] == passed_workspace_coverage_digest(repo)?,
                "workspace package coverage receipt changed after the gate ran"
            );
            true
        }
        _ => anyhow::bail!("workspace package coverage execution does not match the Gate outcome"),
    };
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        OpenOptions::new().append(true).open(output)?,
        "workspace_coverage_verified={verified}"
    )?;
    Ok(())
}

fn verify_work_item_counterparts(repo: &Path) -> Result<()> {
    let directory = repo.join("docs/work-items");
    let mut english = Vec::new();
    let entries = fs::read_dir(&directory)
        .context("read Work Item documentation directory docs/work-items")?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let path = Path::new(&name);
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b"WI-")
            && bytes.ends_with(b".md")
            && !bytes.ends_with(b".zh-CN.md")
            && !bytes.ends_with(b".ja.md")
        {
            english.push(
                path.file_stem()
                    .context("Work Item document has no stem")?
                    .to_owned(),
            );
        }
    }
    english.sort_unstable();
    for stem in english {
        for suffix in [".zh-CN.md", ".ja.md"] {
            let mut name = stem.clone();
            name.push(suffix);
            ensure!(
                directory.join(&name).is_file(),
                "missing Work Item counterpart docs/work-items/{}",
                name.to_string_lossy()
            );
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn verify_hosted_observer(repo: &Path) -> Result<()> {
    let observer = repo.join("target/release/cockpit-process-observer-test-runner");
    ensure!(
        env::var_os("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER").as_deref()
            == Some(observer.as_os_str()),
        "hosted quality gate has a different process observer"
    );
    let observer_digest = env::var("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256")?;
    crate::workspace_package_runner::verify_native_observer(&observer, &observer_digest)
}

#[cfg(target_os = "linux")]
fn evaluate_contract(repo: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;

    let contract = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new(&env::var("ROUTE_CONTRACT_PATH")?),
        "CI route Contract",
    )?;
    let runtime = env::current_exe()?;
    Err(contract_gate_command(
        &runtime,
        repo,
        &contract,
        &env::var("ROUTE_STAGE")?,
        &env::var("ROUTE_BASE_REVISION")?,
    )
    .exec())
    .context("start the registered hosted Contract quality gate")
}

#[cfg(target_os = "linux")]
fn run_hosted_gates(repo: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;

    use crate::local_repository_gates::hosted::ordinary_step_clock::OriginalStepStart;
    let started = OriginalStepStart::observe()?;
    verify_hosted_observer(repo)?;
    let contract = env::var("ROUTE_CONTRACT_PATH")?;
    let has_contract = !contract.is_empty();
    let verification_repository = hosted_verification_repository(
        repo,
        &env::var("ROUTE_LANE")?,
        has_contract,
        |source, receipt| {
            crate::hosted_worktree_cleanup::resolve_consumer_repository(source, receipt)
                .map_err(Into::into)
        },
    )?;
    let runtime = repo.join("target/release/ai-cockpit");
    ensure!(
        env::current_exe()?.canonicalize()? == runtime,
        "hosted gate is not using the verified Runtime"
    );
    let checker = repo.join("target/release/cockpit-runtime-shadow-policy");
    let checksum = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/release/cockpit-runtime-shadow-policy.sha256"),
        "shadow checker checksum",
    )?;
    let digest = fs::read_to_string(checksum)?;
    let mut command = hosted_gate_command(
        repo,
        &runtime,
        &verification_repository,
        &checker,
        digest.trim_end_matches('\n'),
        has_contract,
    );
    if !has_contract && env::var("EVENT_NAME").as_deref() == Ok("pull_request") {
        command.stdin(std::process::Stdio::from(started.seal(repo, &runtime)?));
    }
    Err(command.exec()).context("start registered hosted repository gate")
}
