use crate::native_gate_host_capability::{
    NATIVE_HOSTED_SESSION_SUPPORTED, requires_native_hosted_session,
};
use crate::repository_gate_report::UNIX_RULE_PUBLICATION_EVIDENCE_PENDING;
use crate::repository_gate_report::diagnostic::{
    DiagnosticMetadata, persist_gate_diagnostic, persist_gate_evidence,
};
use crate::repository_gate_report::platform_requirement::NATIVE_HOSTED_SESSION_UNAVAILABLE;
use anyhow::{Context, Result, bail};
use cockpit_verification::{
    CapturedOutputStream, MAX_TASK_OUTPUT_CAPTURE_BYTES, TaskOutputCaptureRecord,
    documentation_reader::source_only_terminal_records_unavailable,
    gate_plan::{GATE_PLAN_SCHEMA_VERSION, GateDefinition, GateManifest, GatePlan},
    incremental_impact::{DevelopmentImpactReceipt, SelectionMode},
    task_output_capture_paths,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows_output_replace;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static RUN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
mod full_fallback_admission;
pub(crate) mod gate_stop_rule;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod hosted;
mod hosted_optional_impact;
pub(crate) mod impact_handoff_rule;
#[cfg(any(target_os = "linux", test))]
mod ordinary_diagnostics;
#[cfg(any(target_os = "linux", test))]
mod ordinary_progress;
#[cfg(target_os = "linux")]
pub(crate) mod ordinary_workspace_lane;
#[cfg(any(target_os = "linux", test))]
mod workspace_fallback_partition;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
mod workspace_isolated_materialization_core;

#[derive(Debug, thiserror::Error)]
#[error("candidate impact changed before gate launch: {0}")]
struct DevelopmentPrelaunchRefusal(String);

const REPLAN_IMPACT: &str =
    "restore a stable checkout and plan a new impact route before rerunning";
mod path_resolution;
pub(crate) use path_resolution::resolve_repo_file;
mod report_publication;
use gate_stop_rule::{
    gate_reap_poll, gate_reap_wait_budget, native_gate_clean_record_matches,
    native_gate_stop_unconfirmed,
};
use impact_handoff_rule::exact_native_eq;
use report_publication::{PublicationFailure, publish_report};
pub(crate) mod release_session;
pub(crate) mod source_policy_revision;

#[derive(Clone)]
pub struct Options {
    pub repository: PathBuf,
    pub manifest: PathBuf,
    pub base: Option<String>,
    pub stage: String,
    pub risk: String,
    pub contract: Option<PathBuf>,
    pub route_receipt: Option<PathBuf>,
    pub impact_receipt: Option<PathBuf>,
    pub contract_gate_report: Option<PathBuf>,
    pub expected_head: Option<String>,
    pub final_candidate: bool,
    pub report: PathBuf,
    pub result: Option<PathBuf>,
    pub timeout: Duration,
}

struct Prepared {
    repository: PathBuf,
    manifest_path: PathBuf,
    manifest_bytes: Vec<u8>,
    manifest: GateManifest,
    route_path: PathBuf,
    route: GatePlan,
    development: Option<DevelopmentDispatch>,
    route_binding: Value,
    execution_order: Vec<String>,
    report_path: PathBuf,
    artifact_root: PathBuf,
    binary: PathBuf,
    execution: Execution,
    #[cfg(target_os = "linux")]
    initial_hosted_impact: Option<Result<hosted::VerifiedHostedImpact>>,
}

enum Execution {
    Local {
        run_directory: PathBuf,
        timeout: Duration,
    },
    #[cfg(any(target_os = "linux", windows))]
    Hosted(hosted::HostedExecution),
}

impl Prepared {
    fn is_hosted(&self) -> bool {
        match &self.execution {
            Execution::Local { .. } => false,
            #[cfg(any(target_os = "linux", windows))]
            Execution::Hosted(_) => true,
        }
    }

    fn take_interruption(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if self.is_hosted() {
            return hosted::interrupted();
        }
        INTERRUPTED.swap(false, Ordering::SeqCst)
    }
}

struct DevelopmentDispatch {
    path: PathBuf,
    receipt: DevelopmentImpactReceipt,
}

#[derive(Debug)]
struct MissingLocalImpact(GatePlan);

impl std::fmt::Display for MissingLocalImpact {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("read impact receipt")
    }
}

#[derive(Debug)]
struct EmptyLocalImpact(Value);

impl std::fmt::Display for EmptyLocalImpact {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("impact selection is not a valid subset of the full route")
    }
}

impl std::error::Error for EmptyLocalImpact {}

struct GateExecution {
    exit_code: Option<i32>,
    timed_out: bool,
    cleanup_uncertain: bool,
    interrupted: bool,
    stdout: String,
    stderr: String,
}

pub fn run(options: Options) -> Result<i32> {
    install_interrupt_handler()?;
    INTERRUPTED.store(false, Ordering::SeqCst);
    let repository = options
        .repository
        .canonicalize()
        .context("resolve local gate repository")?;
    if !repository.is_dir() {
        bail!("local gate repository is not a directory")
    }
    let report_path = resolve_target_output(&repository, &options.report)?;
    let result_path = options
        .result
        .as_ref()
        .map(|path| resolve_target_output(&repository, path))
        .transpose()?;
    let mut summary = base_summary(&report_path);
    let prepared = match prepare(&repository, &report_path, &options) {
        Ok(prepared) => prepared,
        Err(error) => {
            summary["diagnostic"] = Value::String(format!("{error:#}"));
            if let Some(head) = git_output(&repository, &["rev-parse", "HEAD"]) {
                summary["headRevision"] = Value::String(head);
            }
            if let Err(report_error) =
                write_preflight_report(&repository, &report_path, &error, options.timeout)
            {
                record_report_publication_problem(&mut summary, &report_error)?;
            }
            write_summary(&summary, result_path.as_deref())?;
            return Ok(1);
        }
    };
    summary["baseRevision"] = Value::String(prepared.route.base_revision.clone());
    summary["headRevision"] = Value::String(prepared.route.head_revision.clone());
    summary["routeReceiptDigest"] = Value::String(prepared.route.receipt_digest.clone());
    if let Some(development) = prepared.development.as_ref() {
        summary["impactReceiptDigest"] = json!(development.receipt.receipt_digest);
        summary["impactMode"] = json!(development.receipt.mode);
    }
    summary["selectedGateIds"] = prepared.route_binding["requiredGateIds"].clone();
    summary["gateReport"] = Value::String(prepared.report_path.display().to_string());
    let (report, interrupted) = match execute(&prepared) {
        Ok(result) => result,
        Err(error) => {
            record_report_publication_problem(&mut summary, &error)?;
            write_summary(&summary, result_path.as_deref())?;
            return Ok(1);
        }
    };
    summary["gateReportState"] = report["state"].clone();
    for key in ["launchedGateIds", "failureRoots"] {
        if let Some(value) = report.get(key) {
            summary[key] = value.clone();
        }
    }
    for key in ["omittedGates", "impactSelectionReason"] {
        if let Some(value) = report["impactHandoff"].get(key) {
            summary[key] = value.clone();
        }
    }
    let verified_no_change = report["state"] == "not_applicable"
        && report["notApplicableReason"] == "verified_no_change";
    if verified_no_change {
        summary["noTestsNeeded"] = json!(true);
        summary["coverageClaimed"] = json!(false);
    }
    if let Some(pending) = report.get("nativePlatformPendingGateIds") {
        summary["nativePlatformPendingGateIds"] = pending.clone();
        summary["coverageClaimed"] = json!(false);
    }
    summary["passed"] = Value::Bool(
        report.get("nativePlatformPendingGateIds").is_none()
            && matches!(report["state"].as_str(), Some("partial" | "passed")),
    );
    if interrupted {
        summary["passed"] = Value::Bool(false);
        summary["diagnostic"] = Value::String("local gate execution was interrupted".into());
    } else if report.get("nativePlatformPendingGateIds").is_some() && report["state"] == "partial" {
        summary["diagnostic"] =
            json!("local gate coverage incomplete: run pending native gates on Linux or Windows");
    } else if !verified_no_change && summary["passed"] != Value::Bool(true) {
        summary["diagnostic"] = Value::String("local gate route failed".into());
    }
    write_summary(&summary, result_path.as_deref())?;
    Ok(if interrupted {
        130
    } else if verified_no_change || summary["passed"] == Value::Bool(true) {
        0
    } else {
        1
    })
}

fn prepare(repository: &Path, report_path: &Path, options: &Options) -> Result<Prepared> {
    if options.timeout.is_zero()
        || options.timeout
            > Duration::from_secs(cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS)
    {
        bail!("local gate timeout must be positive and at most 900 seconds")
    }
    let merge = options.stage == "merge";
    if merge {
        if options.route_receipt.is_none()
            || options.impact_receipt.is_some()
            || options.contract.is_some()
            || options.contract_gate_report.is_some()
        {
            bail!(
                "local merge requires an existing full merge route receipt without development impact or Contract bindings"
            )
        }
    } else if !matches!(options.stage.as_str(), "task" | "pre_ci") {
        bail!("local gates support task, pre_ci and source-only merge routes")
    } else if options.route_receipt.is_some() != options.impact_receipt.is_some() {
        bail!("route and impact receipts must be supplied together")
    }
    let manifest_path = resolve_repo_file(repository, &options.manifest, "gate manifest")?;
    let manifest_bytes = fs::read(&manifest_path).context("read gate manifest")?;
    let manifest = cockpit_verification::gate_plan::load_manifest(&manifest_bytes)?;
    let head =
        git_output(repository, &["rev-parse", "HEAD"]).context("cannot resolve current HEAD")?;
    if let Some(expected) = options.expected_head.as_deref()
        && expected != head
    {
        bail!("local gate checkout does not match the requested HEAD")
    }
    let status = run_git(
        repository,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    if !status.stdout.is_empty() {
        bail!(
            "local impact planning requires a clean committed worktree: {}",
            String::from_utf8_lossy(&status.stdout).replace('\0', " ")
        )
    }
    let base = options.base.as_deref().unwrap_or("HEAD");
    run_git(repository, &["merge-base", "--is-ancestor", base, "HEAD"])
        .context("local gate base must be an ancestor of HEAD")?;
    let run_directory = create_run_directory(repository)?;
    let route_path = match options.route_receipt.as_deref() {
        Some(path) => resolve_repo_file(repository, path, "route receipt")?,
        None => run_directory.join("route.json"),
    };
    let binary = std::env::current_exe().context("resolve local Runtime executable")?;
    let route_supplied = options.route_receipt.is_some();
    let route = if route_supplied {
        let route: GatePlan = read_json_regular(&route_path, "route receipt")?;
        let validated = validate_route(&binary, repository, &manifest_path, &route_path, &route)?;
        if read_json_regular::<GatePlan>(&route_path, "route receipt")? != validated {
            bail!("route receipt changed during local route validation")
        }
        validated
    } else {
        let base = options
            .base
            .as_deref()
            .context("local route planning requires --base")?;
        let mut command = vec![
            "gate-plan".to_owned(),
            "--repo".into(),
            repository.display().to_string(),
            "--manifest".into(),
            manifest_path.display().to_string(),
            "--base".into(),
            base.into(),
            "--stage".into(),
            options.stage.clone(),
            "--risk".into(),
            options.risk.clone(),
            "--receipt".into(),
            route_path.display().to_string(),
        ];
        if let Some(contract) = options.contract.as_ref() {
            let contract = resolve_repo_file(repository, contract, "Contract")?;
            command.extend(["--contract".into(), contract.display().to_string()]);
        }
        run_runtime(&binary, repository, &command, "create gate route")?;
        read_json_regular(&route_path, "route receipt")?
    };
    if merge {
        validate_source_merge_checkout(repository, &route)?;
    } else if !matches!(route.stage.as_str(), "task" | "pre_ci") {
        bail!("route receipt is not a local task or pre_ci route")
    }
    if let Some(contract) = options.contract.as_ref() {
        let actual = resolve_repo_file(repository, contract, "Contract")?;
        if route.contract_path.as_deref() != Some(repo_relative(repository, &actual)?.as_str()) {
            bail!("route Contract does not match the requested Contract")
        }
    }
    crate::first_party_script_policy::enforce_committed_source_policy(
        repository,
        &route.base_revision,
        &route.head_revision,
    )?;
    crate::first_party_script_policy::reject_retired_gate_entries(&manifest)?;
    let mut route_binding = base_route_binding(&route);
    let development = if merge {
        None
    } else {
        let impact_path = if let Some(path) = options.impact_receipt.as_deref() {
            match resolve_repo_file(repository, path, "impact receipt") {
                Err(error)
                    if route.contract_path.is_none()
                        && options.contract_gate_report.is_none()
                        && error
                            .downcast_ref::<io::Error>()
                            .is_some_and(|cause| cause.kind() == io::ErrorKind::NotFound) =>
                {
                    let cause = error.downcast::<io::Error>()?;
                    return Err(
                        anyhow::Error::new(cause).context(MissingLocalImpact(route.clone()))
                    );
                }
                resolved => resolved?,
            }
        } else {
            run_directory.join("impact.json")
        };
        if !route_supplied {
            let mut command = vec![
                "impact-plan".to_owned(),
                "--repo".into(),
                repository.display().to_string(),
                "--manifest".into(),
                manifest_path.display().to_string(),
                "--route-receipt".into(),
                route_path.display().to_string(),
                "--receipt".into(),
                impact_path.display().to_string(),
            ];
            if options.final_candidate {
                command.push("--final-candidate".into());
            }
            run_runtime(&binary, repository, &command, "create impact selection")?;
        }
        let impact = validate_development_receipt(
            &binary,
            repository,
            &manifest_path,
            &route_path,
            &impact_path,
            options.final_candidate,
        )?;
        if impact.selected_gate_ids.is_empty() && !impact.is_verified_no_change() {
            return Err(EmptyLocalImpact(route_binding).into());
        }
        let registry = validate_selection(&route, &impact, &manifest)?;
        let dispatch = DevelopmentDispatch {
            path: impact_path,
            receipt: impact,
        };
        let impact = &dispatch.receipt;
        route_binding["requiredGateIds"] = json!(impact.selected_gate_ids);
        route_binding["fullRequiredGateIds"] = json!(registry);
        route_binding["executionOrder"] = json!(impact.execution_order);
        route_binding["impactReceiptDigest"] = json!(impact.receipt_digest);
        route_binding["impactMode"] = json!(impact.mode);
        Some(dispatch)
    };
    if let Some(path) = options.contract_gate_report.as_ref() {
        let contract_report = resolve_repo_file(repository, path, "Contract gate report")?;
        run_runtime(
            &binary,
            repository,
            &[
                "gate-report".into(),
                "--repo".into(),
                repository.display().to_string(),
                "--report".into(),
                contract_report.display().to_string(),
                "--route-receipt".into(),
                route_path.display().to_string(),
            ],
            "validate Contract gate report",
        )?;
        let report: Value = read_json_regular(&contract_report, "Contract gate report")?;
        route_binding["contractGateReportDigest"] = Value::String(file_digest(&contract_report)?);
        route_binding["contractGateState"] = report["state"].clone();
    } else if route.contract_path.is_some() {
        bail!("Contract routes require --contract-gate-report")
    }
    let execution_order = development.as_ref().map_or_else(
        || route.execution_order.clone(),
        |dispatch| dispatch.receipt.execution_order.clone(),
    );
    Ok(Prepared {
        repository: repository.to_path_buf(),
        manifest_path,
        manifest_bytes,
        manifest,
        route_path,
        route,
        development,
        route_binding,
        execution_order,
        report_path: report_path.to_path_buf(),
        artifact_root: report_path
            .parent()
            .context("gate report has no parent")?
            .to_path_buf(),
        binary,
        execution: Execution::Local {
            run_directory,
            timeout: options.timeout,
        },
        #[cfg(target_os = "linux")]
        initial_hosted_impact: None,
    })
}

pub(crate) fn validate_source_merge_checkout(repository: &Path, route: &GatePlan) -> Result<()> {
    if route.stage != "merge" {
        bail!("expected a merge route receipt")
    }
    if route.contract_path.is_some() || route.contract_digest.is_some() {
        bail!("local merge requires a route without a Contract")
    }
    if !source_only_terminal_records_unavailable(repository) {
        bail!("local merge requires an unattached source checkout")
    }
    if [
        "AI_COCKPIT_VERIFICATION_RECEIPT",
        "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
        "AI_COCKPIT_VERIFICATION_REPOSITORY",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    {
        bail!("local merge does not accept hosted verification bindings")
    }
    let head =
        git_output(repository, &["rev-parse", "HEAD"]).context("resolve merge checkout HEAD")?;
    if head != route.head_revision {
        bail!("merge route receipt does not match the current HEAD")
    }
    run_git(
        repository,
        &["merge-base", "--is-ancestor", &route.base_revision, &head],
    )
    .context("merge route base must be an ancestor of HEAD")?;
    if !run_git(
        repository,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?
    .stdout
    .is_empty()
    {
        bail!("local merge requires a clean committed checkout")
    }
    Ok(())
}

fn validate_route(
    binary: &Path,
    repository: &Path,
    manifest: &Path,
    route_path: &Path,
    route: &GatePlan,
) -> Result<GatePlan> {
    let mut arguments = vec![
        "gate-plan".to_owned(),
        "--repo".into(),
        repository.display().to_string(),
        "--manifest".into(),
        manifest.display().to_string(),
        "--base".into(),
        route.base_revision.clone(),
        "--head".into(),
        route.head_revision.clone(),
        "--stage".into(),
        route.stage.clone(),
        "--risk".into(),
        route.requested_risk.clone(),
        "--receipt".into(),
        route_path.display().to_string(),
        "--validate-receipt".into(),
    ];
    if let Some(contract) = route.contract_path.as_deref() {
        arguments.extend([
            "--contract".into(),
            repository.join(contract).display().to_string(),
        ]);
    }
    let stdout = run_runtime(binary, repository, &arguments, "validate gate route")?;
    serde_json::from_slice(&stdout).context("parse validated gate route")
}

fn validate_selection(
    route: &GatePlan,
    impact: &DevelopmentImpactReceipt,
    manifest: &GateManifest,
) -> Result<Vec<String>> {
    if impact.route_receipt_digest != route.receipt_digest
        || impact.manifest_digest != route.manifest_digest
        || impact.base_revision != route.base_revision
        || impact.head_revision != route.head_revision
        || impact.execution_order.len() != impact.selected_gate_ids.len()
    {
        bail!("impact selection binding is invalid")
    }
    let (registry, _) = cockpit_verification::gate_plan::full_gate_inventory(manifest)?;
    let full = registry.iter().collect::<BTreeSet<_>>();
    let selected = impact.selected_gate_ids.iter().collect::<BTreeSet<_>>();
    let ordered = impact.execution_order.iter().collect::<BTreeSet<_>>();
    if selected.len() != impact.selected_gate_ids.len()
        || selected != ordered
        || !selected.is_subset(&full)
        || (impact.mode == SelectionMode::Full && impact.selected_gate_ids != registry)
    {
        bail!("impact selection is not a valid subset of the registered gate inventory")
    }
    let by_id = manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let positions = impact
        .execution_order
        .iter()
        .enumerate()
        .map(|(index, gate)| (gate.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    for id in &impact.execution_order {
        let gate = by_id
            .get(id.as_str())
            .context("selected gate is absent from manifest")?;
        for dependency in &gate.depends_on {
            if positions
                .get(dependency.as_str())
                .is_none_or(|dependency_position| *dependency_position >= positions[id.as_str()])
            {
                bail!("impact execution order violates selected gate dependencies")
            }
        }
    }
    Ok(registry)
}

fn impact_handoff(
    prepared: &Prepared,
    current: std::result::Result<&(), &anyhow::Error>,
) -> Option<Value> {
    use cockpit_verification::incremental_impact::SelectionMode;

    let impact = &prepared.development.as_ref()?.receipt;
    if current.is_err() {
        return None;
    }
    let omitted = prepared
        .manifest
        .gates
        .iter()
        .map(|gate| &gate.id)
        .filter(|id| {
            impact_handoff_rule::may_report_gate_omission!(
                exact_native_eq, current,
                impact.mode => SelectionMode::Incremental,
                &impact.selected_gate_ids, *id,
                |selected: &[String], gate: &String| selected.contains(gate)
            )
        })
        .map(|id| {
            json!({
                "gateId": id,
                "reason": if impact.is_verified_no_change() {
                    "verified_no_change"
                } else {
                    "outside_confirmed_candidate_impact"
                }
            })
        })
        .collect::<Vec<_>>();
    Some(json!({"impactSelectionReason": impact.reason, "omittedGates": omitted}))
}

struct AdmittedPhaseEvaluation<'a> {
    exact_route_digest: &'a str,
    exact_manifest_digest: &'a str,
    tested_revision: &'a str,
    order: &'a [String],
    prefix_terminals: &'a BTreeMap<String, Value>,
    remaining_deadline: Instant,
}

fn execute(prepared: &Prepared) -> Result<(Value, bool)> {
    execute_admitted(prepared, None, execute_gate)
}

#[cfg(any(test, target_os = "linux"))]
fn admitted_partition_matches(
    prepared: &Prepared,
    tested_revision: &str,
    order: &[String],
    prefix: &BTreeMap<String, Value>,
) -> bool {
    workspace_fallback_partition::plan(
        &prepared.route,
        &prepared.manifest.gates,
        tested_revision,
        true,
    )
    .is_some_and(|plan| plan.admits_order_and_prefix(order, prefix))
}

#[cfg(not(any(test, target_os = "linux")))]
fn admitted_partition_matches(
    _prepared: &Prepared,
    _tested_revision: &str,
    _order: &[String],
    _prefix: &BTreeMap<String, Value>,
) -> bool {
    false
}

fn execute_admitted(
    prepared: &Prepared,
    phase: Option<AdmittedPhaseEvaluation<'_>>,
    launch_gate: impl Fn(
        &Prepared,
        &GateDefinition,
        Option<Instant>,
        Option<&Path>,
    ) -> Result<GateExecution>,
) -> Result<(Value, bool)> {
    execute_admitted_with_coverage(prepared, phase, launch_gate, &mut None)
}

fn execute_admitted_with_coverage(
    prepared: &Prepared,
    phase: Option<AdmittedPhaseEvaluation<'_>>,
    launch_gate: impl Fn(
        &Prepared,
        &GateDefinition,
        Option<Instant>,
        Option<&Path>,
    ) -> Result<GateExecution>,
    workspace_output: &mut Option<crate::workspace_package_runner::CapturedWorkspaceCoverage>,
) -> Result<(Value, bool)> {
    *workspace_output = None;
    let mut workspace_coverage = None;
    if let Some(phase) = &phase {
        anyhow::ensure!(
            admitted_partition_matches(
                prepared,
                phase.tested_revision,
                phase.order,
                phase.prefix_terminals
            ),
            "ordinary phase order or successful prefix is not an exact registered partition"
        );
        anyhow::ensure!(
            phase.exact_route_digest == prepared.route.receipt_digest
                && phase.exact_manifest_digest == prepared.route.manifest_digest
                && phase.exact_manifest_digest
                    == format!("sha256:{:x}", Sha256::digest(&prepared.manifest_bytes))
                && cockpit_verification::incremental_impact::supports_hosted_impact_stage(
                    &prepared.route.stage
                )
                && prepared.route.contract_path.is_none()
                && prepared.route.contract_digest.is_none()
                && prepared.development.is_none(),
            "ordinary phase does not belong to the admitted plan"
        );
    }
    let execution_order = phase
        .as_ref()
        .map_or(prepared.execution_order.as_slice(), |phase| phase.order);
    if prepared
        .development
        .as_ref()
        .is_some_and(|dispatch| dispatch.receipt.is_verified_no_change())
    {
        let current = revalidate_dispatch(prepared);
        if let Err(error) = &current {
            let report = json!({
                "schemaVersion": 2,
                "state": "failed",
                "failurePhase": "execution",
                "failureRoots": [{
                    "code": "impact_snapshot_stale",
                    "gateId": "execution",
                    "remediation": REPLAN_IMPACT,
                    "detail": format!("{error:#}")
                }],
                "route": prepared.route_binding,
                "coverageClaimed": false,
                "gates": [],
                "launchedGateIds": [],
                "reusedGateIds": []
            });
            write_json_atomically(&prepared.report_path, &report)?;
            return Ok((report, false));
        }
        let mut report = json!({
            "schemaVersion": 2,
            "state": "not_applicable",
            "notApplicableReason": "verified_no_change",
            "coverageClaimed": false,
            "route": prepared.route_binding,
            "gates": [],
            "launchedGateIds": [],
            "reusedGateIds": []
        });
        if let Some(handoff) = impact_handoff(prepared, current.as_ref()) {
            report["impactHandoff"] = handoff;
        }
        write_json_atomically(&prepared.report_path, &report)?;
        return Ok((report, false));
    }
    let gates_by_id = prepared
        .manifest
        .gates
        .iter()
        .map(|gate| (gate.id.as_str(), gate))
        .collect::<BTreeMap<_, _>>();
    let mut results = Vec::<Value>::new();
    let mut results_by_id = phase
        .as_ref()
        .map_or_else(BTreeMap::<String, Value>::new, |phase| {
            phase.prefix_terminals.clone()
        });
    let mut launched = Vec::<String>::new();
    let mut failures = Vec::<Value>::new();
    let mut interrupted = false;
    let mut timing = if prepared.route.stage == "pre_ci" && prepared.development.is_some() {
        let path = resolve_target_output(
            &prepared.repository,
            &prepared.artifact_root.join("gate-timings.jsonl"),
        )?;
        fs::create_dir_all(&prepared.artifact_root)
            .context("create development timing directory")?;
        Some(
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(path)?,
        )
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    let fresh_hosted_impact = ((phase.is_some() || prepared.initial_hosted_impact.is_none())
        && prepared.is_hosted()
        && cockpit_verification::incremental_impact::supports_hosted_impact_stage(
            &prepared.route.stage,
        )
        && prepared.route.contract_path.is_none())
    .then(|| {
        hosted::verified_hosted_impact_until(
            prepared,
            phase.as_ref().map(|phase| phase.remaining_deadline),
        )
    });
    #[cfg(target_os = "linux")]
    let hosted_impact = if phase.is_none() {
        prepared
            .initial_hosted_impact
            .as_ref()
            .or(fresh_hosted_impact.as_ref())
    } else {
        fresh_hosted_impact.as_ref()
    };
    #[cfg(target_os = "linux")]
    let hosted_hci = (|| {
        let verified = hosted_impact?.as_ref().ok()?;
        cockpit_verification::incremental_impact::hosted_hci_impact(
            &serde_json::to_value(&prepared.manifest).ok()?,
            &serde_json::to_value(&prepared.route).ok()?,
            verified,
        )
    })();
    let mut cleanup_stopped = false;
    let mut candidate_invalidated = false;
    for gate_id in execution_order {
        let step_started = Instant::now();
        if phase
            .as_ref()
            .is_some_and(|phase| Instant::now() >= phase.remaining_deadline)
        {
            failures.push(json!({"code":"phase_deadline_expired","gateId":gate_id}));
            break;
        }
        if prepared.take_interruption() {
            failures.push(json!({
                "code": "gate_interrupted",
                "gateId": "execution",
                "remediation": "resume from the partial report after repairing the interruption"
            }));
            interrupted = true;
            if phase.is_none() {
                report_checkpoint(
                    prepared,
                    &results,
                    &launched,
                    &failures,
                    "interrupted",
                    None,
                    Some(step_started),
                )?;
            }
            break;
        }
        let gate = gates_by_id
            .get(gate_id.as_str())
            .context("selected gate is absent from the current manifest")?;
        let mut result = gate_result(gate);
        let mut dependencies = dependencies_not_passed(gate, &results_by_id);
        if phase.is_some() {
            dependencies.extend(
                gate.depends_on
                    .iter()
                    .filter(|id| !results_by_id.contains_key(*id))
                    .cloned(),
            );
        }
        let post_merge_gate = is_post_merge_documentation_gate(&gate.id);
        let hosted = prepared.is_hosted();
        #[cfg(target_os = "linux")]
        let tested_impact = hosted
            .then(|| hosted::optional_impact(prepared, gate, hosted_impact, hosted_hci.as_ref()))
            .flatten()
            .filter(|witness| {
                dependencies.is_empty()
                    || hosted_optional_impact::can_record_unchanged(
                        &dependencies,
                        &results_by_id,
                        witness,
                    )
            });
        #[cfg(not(target_os = "linux"))]
        let tested_impact: Option<Value> = None;
        #[cfg(target_os = "linux")]
        let (tested_impact, workspace_subset) = if hosted
            && phase.is_none()
            && (dependencies.is_empty() || tested_impact.is_some())
            && gate.id == "workspace_package_tests"
            && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND
        {
            let (impact, subset, admission) =
                prepare_hosted_workspace_impact(prepared, hosted_impact, hosted_hci.as_ref())?;
            if cockpit_verification::incremental_impact::supports_hosted_impact_stage(
                &prepared.route.stage,
            ) {
                let reason = impact
                    .as_ref()
                    .and_then(|value| value["reason"].as_str())
                    .filter(|value| value.len() <= 128);
                let fallback_partition = admission.as_ref().map(|admission| &admission.partition);
                let diagnostic = json!({
                    "schemaVersion": 1,
                    "kind": "workspace_package_selection_diagnostic",
                    "complete": false,
                    "routeReceiptDigest": prepared.route.receipt_digest,
                    "selection": if subset.is_some() { "verified_subset" } else {
                        if impact.as_ref().is_some_and(|value| value["state"] == "confirmed_unaffected") {
                            "unaffected"
                        } else {
                            "full_or_existing_route"
                        }
                    },
                    "reason": reason,
                    "serialOnlyPartitionPreview": fallback_partition,
                    "workspaceLaneBindingPreviewDigest": admission.as_ref()
                        .map(|admission| admission.workspace_binding.binding_digest()),
                    "fullFallbackAdmissionPreview": admission,
                });
                if resolve_target_output(
                    &prepared.repository,
                    Path::new("target/repository-gate-diagnostics/workspace-package-selection.log"),
                )
                .and_then(|path| write_json_atomically(&path, &diagnostic))
                .is_err()
                {
                    eprintln!("Workspace package selection diagnostic is unavailable");
                }
            }
            (impact, subset)
        } else {
            (tested_impact, None)
        };
        hosted_optional_impact::dispatch(tested_impact, &mut result, |result| {
            if phase.is_some() && !dependencies.is_empty() {
                result["blockedBy"] = json!(dependencies);
                result["failureCode"] = json!("prerequisite_failed_or_unobserved");
                result["state"] = json!("blocked");
            } else if hosted && prepared.route.stage == "pull_request" && post_merge_gate {
                result["state"] = json!("not_applicable");
                result["notApplicableReason"] = json!("deferred_until_synchronized_main");
            } else if post_merge_gate
                && (hosted || prepared.route.stage == "merge" || dependencies.is_empty())
                && source_only_terminal_records_unavailable(&prepared.repository)
            {
                result["state"] = json!("not_applicable");
                result["notApplicableReason"] = json!("unattached_source_no_terminal_records");
            } else if !dependencies.is_empty() {
                result["blockedBy"] = json!(dependencies);
                result["failureCode"] = json!("prerequisite_failed");
                result["remediation"] =
                    json!("repair the prerequisite gate(s), then rerun this route once");
                result["state"] = json!("blocked");
            } else if !cfg!(unix)
                && crate::cargo_test_evidence::rule_publication_requires_unix_evidence(
                    &gate.id,
                    &gate.command,
                )
            {
                result["coverageClaimed"] = json!(false);
                let remediation = "Run this rule publication source gate on its Unix host; no signed restart or revocation fixture was executed here.";
                result["remediation"] = json!(remediation);
                if allows_local_platform_pending(prepared, hosted) {
                    result["state"] = json!("not_applicable");
                    result["notApplicableReason"] = json!(UNIX_RULE_PUBLICATION_EVIDENCE_PENDING);
                } else {
                    result["state"] = json!("failed");
                    result["failureCode"] = json!(UNIX_RULE_PUBLICATION_EVIDENCE_PENDING);
                    persist_diagnostic(prepared, gate, result, remediation)?;
                }
            } else if allows_local_platform_pending(prepared, hosted)
                && !NATIVE_HOSTED_SESSION_SUPPORTED
                && requires_native_hosted_session(&gate.command)
            {
                result["state"] = json!("not_applicable");
                result["notApplicableReason"] = json!(NATIVE_HOSTED_SESSION_UNAVAILABLE);
                result["coverageClaimed"] = json!(false);
                result["remediation"] = json!(
                    "Run the registered command on Linux or Windows to cover this gate; no fixture was started on this host."
                );
            } else {
                launched.push(gate.id.clone());
                let started = Instant::now();
                let phase_capture = if phase.is_some()
                    && hosted
                    && gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
                    && gate.command
                        == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND
                {
                    let parent = resolve_target_output(
                        &prepared.repository,
                        Path::new("target/repository-gate-captures"),
                    )?;
                    create_private_directory(&parent)?;
                    Some(
                        tempfile::Builder::new()
                            .prefix("phase-coverage-")
                            .tempdir_in(parent)?,
                    )
                } else {
                    None
                };
                let phase_report = phase_capture
                    .as_ref()
                    .map(|capture| capture.path().join("coverage.json"));
                let launch = || -> Result<GateExecution> {
                    #[cfg(target_os = "linux")]
                    if let Some((metadata, selected, all, tested)) = workspace_subset.as_ref() {
                        return hosted::execute_workspace_subset(
                            prepared, gate, metadata, selected, all, tested,
                        );
                    }
                    let deadline = phase.as_ref().map(|phase| phase.remaining_deadline);
                    let mut execution =
                        launch_gate(prepared, gate, deadline, phase_report.as_deref())?;
                    if deadline.is_some_and(|deadline| Instant::now() >= deadline)
                        && !execution.cleanup_uncertain
                        && !execution.interrupted
                    {
                        execution.timed_out = true;
                        execution.exit_code = Some(124);
                        execution
                            .stderr
                            .push_str("\nadmitted phase deadline exceeded\n");
                    }
                    Ok(execution)
                };
                match launch() {
                    Ok(execution) if execution.cleanup_uncertain => {
                        cleanup_stopped = true;
                        interrupted = execution.interrupted;
                        result["state"] = json!(if interrupted { "interrupted" } else { "failed" });
                        result["exitCode"] = json!(execution.exit_code);
                        result["timedOut"] = json!(execution.timed_out);
                        result["cleanupUncertain"] = json!(true);
                        result["failureCode"] = json!("gate_cleanup_unconfirmed");
                        result["remediation"] = json!(OBSERVE_GATE_STOP);
                        persist_diagnostic(prepared, gate, result, &execution.stderr)?;
                        failures.push(json!({
                            "code": "gate_cleanup_unconfirmed",
                            "gateId": gate.id,
                            "remediation": OBSERVE_GATE_STOP
                        }));
                    }
                    Ok(execution) if execution.interrupted => {
                        result["state"] = json!("interrupted");
                        result["exitCode"] = json!(130);
                        result["failureCode"] = json!("gate_interrupted");
                        result["remediation"] = json!(
                            "resume from the partial report after repairing the interruption"
                        );
                        if prepared.is_hosted() || execution.cleanup_uncertain {
                            persist_diagnostic(prepared, gate, result, &execution.stderr)?;
                        }
                        interrupted = true;
                        failures.push(json!({
                        "code": "gate_interrupted",
                        "gateId": gate.id,
                        "remediation": "resume from the partial report after repairing the interruption"
                    }));
                    }
                    Ok(execution) => apply_execution_result(
                        prepared,
                        gate,
                        result,
                        execution,
                        phase_report.as_deref(),
                        &mut workspace_coverage,
                    )?,
                    Err(error) if error.is::<DevelopmentPrelaunchRefusal>() => {
                        launched.pop();
                        candidate_invalidated = true;
                        let remediation = REPLAN_IMPACT;
                        result["state"] = json!("blocked");
                        result["failureCode"] = json!("impact_snapshot_stale");
                        result["remediation"] = json!(remediation);
                        persist_diagnostic(prepared, gate, result, &format!("{error:#}"))?;
                        failures.push(json!({
                            "code": "impact_snapshot_stale",
                            "gateId": gate.id,
                            "remediation": remediation
                        }));
                    }
                    Err(error) => {
                        let detail = format!("{error:#}");
                        result["launchError"] = if prepared.is_hosted()
                            && matches!(
                                gate.id.as_str(),
                                "workspace_package_tests"
                                    | cockpit_verification::gate_plan::RUNTIME_SHADOW_GATE_ID
                            ) {
                            json!(&detail)
                        } else {
                            json!("gate command could not be started")
                        };
                        result["state"] = json!("failed");
                        result["failureCode"] = json!(failure_code(&gate.id, true, &detail));
                        result["remediation"] = json!(failure_remediation(
                            result["failureCode"].as_str().unwrap_or_default(),
                            &gate.id
                        ));
                    }
                }
                if let Some(timing) = timing.as_mut() {
                    serde_json::to_writer(
                        &mut *timing,
                        &json!({
                            "gateId": gate.id,
                            "state": result["state"],
                            "elapsedMs": started.elapsed().as_millis(),
                            "routeReceiptDigest": prepared.route.receipt_digest,
                            "headRevision": prepared.route.head_revision,
                        }),
                    )?;
                    timing.write_all(b"\n")?;
                    timing.flush()?;
                }
            }
            Ok(())
        })?;
        let failed = matches!(result["state"].as_str(), Some("failed" | "blocked"));
        let prior_failed = results
            .iter()
            .any(|prior| matches!(prior["state"].as_str(), Some("failed" | "blocked")));
        let report_state = if interrupted {
            "interrupted"
        } else if prior_failed || failed {
            "failed"
        } else {
            "running"
        };
        if gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID {
            let bound = if phase.is_some() {
                Err("phase_run")
            } else if prepared.development.is_none() {
                Err("route_without_closure_check")
            } else if !launched.contains(&gate.id) {
                Err("runner_not_dispatched")
            } else if !result["launchError"].is_null() {
                Err("runner_launch_error")
            } else {
                Ok(())
            };
            result["prerequisiteObservations"] =
                observe_prerequisites(&gates_by_id, &results_by_id, bound);
        }
        results.push(result.clone());
        results_by_id.insert(gate.id.clone(), result.clone());
        if phase.is_none() {
            report_checkpoint(
                prepared,
                &results,
                &launched,
                &failures,
                report_state,
                Some((gate, &result)),
                Some(step_started),
            )?;
        }
        if interrupted || cleanup_stopped || candidate_invalidated {
            break;
        }
    }
    if !interrupted && prepared.is_hosted() && prepared.take_interruption() {
        failures.push(json!({
            "code": "gate_interrupted",
            "gateId": "execution",
            "remediation": "resume from the partial report after repairing the interruption"
        }));
        if phase.is_none() {
            report_checkpoint(
                prepared,
                &results,
                &launched,
                &failures,
                "interrupted",
                None,
                None,
            )?;
        }
        interrupted = true;
    }
    if let Some(phase) = phase {
        let complete = !interrupted
            && !cleanup_stopped
            && !candidate_invalidated
            && Instant::now() < phase.remaining_deadline
            && results.len() == execution_order.len()
            && results
                .iter()
                .all(|gate| matches!(gate["state"].as_str(), Some("passed" | "not_applicable")))
            && failures.is_empty();
        #[cfg(any(target_os = "linux", test))]
        if complete {
            *workspace_output = workspace_coverage.take().filter(|capture| {
                results.iter().any(|gate| {
                    gate["id"] == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
                        && gate["workspaceCoverageDigest"]
                            .as_str()
                            .is_some_and(|digest| capture.matches_digest(digest))
                })
            });
        }
        let complete = complete && Instant::now() < phase.remaining_deadline;
        if !complete {
            *workspace_output = None;
        }
        return Ok((
            json!({
                "kind": "ordinary_gate_phase_observation",
                "complete": complete,
                "routeReceiptDigest": prepared.route.receipt_digest,
                "executionOrder": execution_order,
                "gates": results,
                "launchedGateIds": launched,
                "reusedGateIds": [],
                "failureRoots": failures,
            }),
            interrupted,
        ));
    }
    if interrupted {
        let report: Value = read_json_regular(&prepared.report_path, "interrupted gate report")?;
        return Ok((report, true));
    }
    let current = if !prepared.is_hosted() && !cleanup_stopped && !candidate_invalidated {
        revalidate_dispatch(prepared)
    } else {
        Err(anyhow::anyhow!("batch impact was not revalidated"))
    };
    if !prepared.is_hosted()
        && !cleanup_stopped
        && !candidate_invalidated
        && let Err(error) = &current
    {
        let (code, remediation) = if prepared.development.is_some() {
            ("impact_snapshot_stale", REPLAN_IMPACT)
        } else {
            (
                "merge_snapshot_stale",
                "restore a stable checkout and plan a new merge route before rerunning",
            )
        };
        failures.push(json!({
            "code": code,
            "gateId": "execution",
            "remediation": remediation,
            "detail": format!("{error:#}")
        }));
    }
    let request = json!({
        "operation": "final",
        "reportPath": prepared.report_path,
        "route": prepared.route_binding,
        "impactHandoff": impact_handoff(prepared, current.as_ref()),
        "executionOrder": prepared.execution_order,
        "gates": results,
        "launchedGateIds": launched,
        "reusedGateIds": [],
        "impactMode": prepared.development.as_ref().map(|dispatch| dispatch.receipt.mode),
        "supplementalFailureRoots": failures
    });
    run_report_writer(prepared, &request, None)?;
    let report: Value = read_json_regular(&prepared.report_path, "final gate report")?;
    Ok((report, interrupted))
}

fn revalidate_dispatch(prepared: &Prepared) -> Result<()> {
    let Some(development) = prepared.development.as_ref() else {
        validate_source_merge_checkout(&prepared.repository, &prepared.route)?;
        let validated = validate_route(
            &prepared.binary,
            &prepared.repository,
            &prepared.manifest_path,
            &prepared.route_path,
            &prepared.route,
        )?;
        if validated != prepared.route {
            bail!("merge route receipt changed during gate execution")
        }
        return Ok(());
    };
    let validated = validate_development_receipt(
        &prepared.binary,
        &prepared.repository,
        &prepared.manifest_path,
        &prepared.route_path,
        &development.path,
        development.receipt.final_candidate,
    )?;
    anyhow::ensure!(
        impact_handoff_rule::same_candidate_impact!(
            compare: exact_native_eq,
            base: validated.base_revision => prepared.route.base_revision,
            head: validated.head_revision => prepared.route.head_revision,
            route: validated.route_receipt_digest => prepared.route.receipt_digest,
            receipt: validated => development.receipt,
        ),
        "validated development impact does not match the original batch receipt or base"
    );
    Ok(())
}

fn validate_development_receipt(
    binary: &Path,
    repository: &Path,
    manifest: &Path,
    route_path: &Path,
    impact_path: &Path,
    final_candidate: bool,
) -> Result<DevelopmentImpactReceipt> {
    let mut validation = vec![
        "impact-plan".into(),
        "--repo".into(),
        repository.display().to_string(),
        "--manifest".into(),
        manifest.display().to_string(),
        "--route-receipt".into(),
        route_path.display().to_string(),
        "--receipt".into(),
        impact_path.display().to_string(),
        "--validate-receipt".into(),
    ];
    if final_candidate {
        validation.push("--final-candidate".into());
    }
    let stdout = run_runtime(
        binary,
        repository,
        &validation,
        "validate development impact",
    )?;
    serde_json::from_slice(&stdout).context("parse validated development impact receipt")
}

#[cfg(any(target_os = "linux", windows, test))]
fn with_hosted_gate_timing<T>(
    id: &str,
    mut record: impl FnMut(&str),
    run: impl FnOnce() -> T,
) -> T {
    let start = std::time::Instant::now();
    record(&format!("repository-gate {id:?} start"));
    let result = run();
    let elapsed = start.elapsed().as_millis();
    record(&format!("repository-gate {id:?} end elapsed_ms={elapsed}"));
    result
}

#[cfg(target_os = "linux")]
type HostedWorkspaceSubset = (Vec<u8>, Value, Value, Value);

#[cfg(target_os = "linux")]
fn prepare_hosted_workspace_impact<'a>(
    prepared: &'a Prepared,
    verified: Option<&'a Result<hosted::VerifiedHostedImpact>>,
    impact: Option<&cockpit_verification::incremental_impact::HostedHciImpact>,
) -> Result<(
    Option<Value>,
    Option<HostedWorkspaceSubset>,
    Option<full_fallback_admission::FullFallbackAdmission<'a>>,
)> {
    use crate::workspace_package_runner::hosted_source_impact::{Selection, plan};

    let Some(verified) = verified else {
        return Ok((None, None, None));
    };
    let (Ok(verified), Some(impact)) = (verified, impact) else {
        return Ok((
            Some(json!({"state":"full_fallback","reason":"trusted_workspace_impact_unavailable"})),
            None,
            None,
        ));
    };
    if !cockpit_verification::incremental_impact::admits_observed_hosted_workspace_subset(
        &prepared.route.stage,
        prepared.route.contract_path.as_deref(),
        prepared.route.contract_digest.as_deref(),
        hosted::verified_hosted_impact(prepared),
        verified,
    ) {
        return Ok((
            Some(
                json!({"state":"full_fallback","reason":"tested_checkout_changed_before_workspace_gate"}),
            ),
            None,
            None,
        ));
    }
    let changes: Vec<cockpit_verification::incremental_impact::ChangedPath> =
        serde_json::from_value(verified["observation"]["changes"].clone())
            .context("verified workspace change facts are invalid")?;
    let digest = verified["receiptDigest"]
        .as_str()
        .context("verified workspace impact has no digest")?;
    let mut tested = impact.witness.clone();
    let selection = if impact
        .unchanged_gate_ids
        .contains(crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID)
    {
        Selection::NoChange
    } else {
        plan(&prepared.repository, &changes, digest)
    };
    match selection {
        Selection::NoChange => {
            let path = resolve_target_output(
                &prepared.repository,
                Path::new("target/workspace-package-coverage.json"),
            )?;
            write_json_atomically(
                &path,
                &json!({
                    "schemaVersion":1, "state":"not_applicable", "complete":false,
                    "coverage":"development_partial", "planned":[], "executed":[],
                    "processesSpawned":0, "testedImpact":tested
                }),
            )?;
            Ok((Some(tested), None, None))
        }
        Selection::Partial {
            metadata,
            selected,
            all,
        } => {
            tested["state"] = json!("confirmed_subset");
            tested["selectedPackages"] = selected.clone();
            Ok((
                Some(tested.clone()),
                Some((metadata, selected, all, tested)),
                None,
            ))
        }
        Selection::Full(reason) => {
            let admission = full_fallback_admission::from_verified(
                prepared,
                verified,
                &reason,
                Instant::now() + Duration::from_secs(2),
            );
            Ok((
                Some(json!({
                    "state":"full_fallback", "reason":reason.diagnostic(), "receiptDigest":digest
                })),
                None,
                admission,
            ))
        }
    }
}

fn allows_local_platform_pending(prepared: &Prepared, hosted: bool) -> bool {
    !hosted
        && matches!(prepared.route.stage.as_str(), "task" | "pre_ci")
        && prepared.route.contract_path.is_none()
        && prepared
            .development
            .as_ref()
            .is_none_or(|dispatch| !dispatch.receipt.final_candidate)
}

fn execute_gate(
    prepared: &Prepared,
    gate: &GateDefinition,
    deadline: Option<Instant>,
    phase_report: Option<&Path>,
) -> Result<GateExecution> {
    if let Some(deadline) = deadline {
        #[cfg(target_os = "linux")]
        if let Execution::Hosted(execution) = &prepared.execution {
            return hosted::execute_admitted_gate(
                prepared,
                gate,
                execution,
                deadline,
                phase_report,
            );
        }
        let _ = deadline;
        anyhow::bail!("admitted phase requires the native Linux hosted supervisor");
    }
    let _ = phase_report;
    if let (Execution::Local { .. }, Some(development)) =
        (&prepared.execution, &prepared.development)
        && let Some(root) = crate::workspace_package_runner::hosted_draft_package_root(
            &prepared.repository,
            prepared
                .binary
                .to_str()
                .context("Runtime path must be UTF-8")?,
            &prepared.route.stage,
            [
                &prepared.manifest_path,
                &prepared.route_path,
                &development.path,
            ],
            development.receipt.final_candidate,
            gate,
        )
    {
        return execute_bounded_draft_workspace(prepared, gate, &root);
    }
    execute_gate_node(prepared, gate, None)
}

fn execute_bounded_draft_workspace(
    prepared: &Prepared,
    gate: &GateDefinition,
    root: &Path,
) -> Result<GateExecution> {
    let shards =
        crate::workspace_package_runner::bounded_development_package_shards(&prepared.repository)?;
    anyhow::ensure!(
        !shards.is_empty(),
        "bounded workspace coverage has no planned shards"
    );
    let mut receipts = Vec::with_capacity(shards.len());
    for (index, shard) in shards.into_iter().enumerate() {
        let mut execution = execute_gate_node(prepared, gate, Some(index))?;
        if execution.exit_code != Some(0)
            || execution.timed_out
            || execution.cleanup_uncertain
            || execution.interrupted
        {
            execution.stderr = format!(
                "workspace package shard {index} did not complete\n{}",
                execution.stderr
            );
            return Ok(execution);
        }
        let path = resolve_target_output(
            &prepared.repository,
            &root.join(format!("workspace-shard-{index}.json")),
        )?;
        let report: Value = read_json_regular(&path, "bounded workspace shard coverage report")?;
        let expected_digest = format!("sha256:{}", hex::encode(Sha256::digest(&shard.metadata)));
        let groups = report["groups"]
            .as_array()
            .context("bounded workspace shard has no group results")?;
        let group_ids = groups
            .iter()
            .map(|group| group["id"].as_str())
            .collect::<Option<Vec<_>>>()
            .context("bounded workspace group lacks an identity")?;
        anyhow::ensure!(
            report["schemaVersion"] == 1
                && report["state"] == "passed"
                && report["metadataDigest"] == expected_digest
                && report["planned"] == json!(shard.packages)
                && report["executed"] == json!(shard.packages)
                && report["processesSpawned"] == json!(shard.group_ids.len())
                && group_ids == shard.group_ids
                && groups
                    .iter()
                    .all(|r| r["state"] == "passed" && r["timedOut"] == false),
            "bounded workspace shard {index} coverage is incomplete or mismatched"
        );
        receipts.push(json!({
            "shard": index,
            "packages": shard.packages,
            "groupIds": shard.group_ids,
            "reportDigest": format!("sha256:{}", hex::encode(Sha256::digest(fs::read(&path)?))),
            "timing": report["timing"],
        }));
    }
    let summary = json!({
        "schemaVersion": 1,
        "state": "passed",
        "complete": false,
        "coverage": "development_partial",
        "baseRevision": prepared.route.base_revision,
        "headRevision": prepared.route.head_revision,
        "routeReceiptDigest": prepared.route.receipt_digest,
        "impactReceiptDigest": prepared.development.as_ref()
            .context("bounded workspace coverage lacks the impact receipt")?.receipt.receipt_digest,
        "shards": receipts,
    });
    let output = resolve_target_output(&prepared.repository, &root.join("workspace-shards.json"))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?
        .write_all(&serde_json::to_vec_pretty(&summary)?)?;
    Ok(GateExecution {
        exit_code: Some(0),
        timed_out: false,
        cleanup_uncertain: false,
        interrupted: false,
        stdout: serde_json::to_string(&summary)?,
        stderr: String::new(),
    })
}

fn execute_gate_node(
    prepared: &Prepared,
    gate: &GateDefinition,
    workspace_shard: Option<usize>,
) -> Result<GateExecution> {
    let (run_directory, timeout) = match &prepared.execution {
        Execution::Local {
            run_directory,
            timeout,
        } => (run_directory, *timeout),
        #[cfg(any(target_os = "linux", windows))]
        Execution::Hosted(execution) => return hosted::execute_gate(prepared, gate, execution),
    };
    let capture_parent = prepared.repository.join("target/repository-gate-captures");
    create_private_directory(&capture_parent)?;
    let capture_directory = create_unique_directory(&capture_parent, &gate.id)?;
    let log_directory = run_directory.join("executor-logs");
    create_private_directory(&log_directory)?;
    let log_path = log_directory.join(format!("{}.stderr", gate.id));
    let log = private_file(&log_path)?;
    let command = gate.command.clone();
    let manifest_digest = format!(
        "sha256:{}",
        hex::encode(Sha256::digest(&prepared.manifest_bytes))
    );
    let mut process = Command::new(&prepared.binary);
    process
        .arg("__repository-gate-execute")
        .args(["--repo", &prepared.repository.display().to_string()])
        .args(["--manifest", &prepared.manifest_path.display().to_string()])
        .args([
            "--route-receipt",
            &prepared.route_path.display().to_string(),
        ])
        .args([
            "--capture-directory",
            &capture_directory.display().to_string(),
        ])
        .args(["--gate-id", &gate.id])
        .args([
            "--timeout-seconds",
            &crate::native_gate_execution::format_local_gate_timeout(timeout),
        ]);
    if gate.id == "docs_acceptance" {
        process.arg("--artifact-root").arg(&prepared.artifact_root);
    }
    if let Some(development) = prepared.development.as_ref() {
        process.arg("--impact-receipt").arg(&development.path);
        if development.receipt.final_candidate {
            process.arg("--final-candidate");
        }
    }
    if let Some(shard) = workspace_shard {
        process.arg("--workspace-shard").arg(shard.to_string());
    }
    process.arg("--").args(&command);
    crate::workspace_package_runner::scope_hosted_gate_schedule(
        &mut process,
        &gate.id,
        &gate.command,
    );
    if crate::cargo_test_evidence::required_rule_publication_cases(&gate.id).is_some() {
        process.env_remove("RUST_TEST_NOCAPTURE");
    }
    process
        .current_dir(&prepared.repository)
        .env("AI_COCKPIT_GATE_ID", &gate.id)
        .env("AI_COCKPIT_GATE_MANIFEST_DIGEST", &manifest_digest)
        .env(
            "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
            &prepared.route.receipt_digest,
        )
        .env("AI_COCKPIT_GATE_STAGE", &prepared.route.stage)
        .env("AI_COCKPIT_WARNING_RUNNER_BIN", &prepared.binary)
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));
    if prepared.route.stage == "release" {
        process.env("AI_COCKPIT_ISOLATION_BIN", &prepared.binary);
    }
    #[cfg(unix)]
    process.process_group(0);
    #[cfg(not(windows))]
    let mut child = process
        .spawn()
        .context("spawn native repository gate executor")?;
    #[cfg(windows)]
    let (mut child, job) = cockpit_verification::spawn_owned_windows_command(&mut process)
        .context("spawn owned native repository gate executor")?;
    #[cfg(windows)]
    let mut job = Some(job);
    let started = Instant::now();
    let outer_limit = timeout + Duration::from_secs(15);
    let (status, stop) = loop {
        let interrupted = INTERRUPTED.load(Ordering::SeqCst);
        if interrupted || started.elapsed() >= outer_limit {
            #[cfg(unix)]
            let graceful = if interrupted {
                wait_for_gate_cancellation(&mut child)
            } else {
                None
            };
            #[cfg(not(unix))]
            let graceful = None;
            let status = graceful.or_else(|| {
                #[cfg(windows)]
                drop(job.take());
                terminate_process_group(&mut child);
                poll_gate_reap(Duration::from_secs(2), || child.try_wait())
                    .ok()
                    .flatten()
            });
            break (status, Some(interrupted));
        }
        match child.try_wait() {
            Ok(Some(status)) => break (Some(status), None),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break (None, Some(false)),
        }
    };
    if let Some(interrupted) = stop {
        let native = status.and_then(|_| {
            read_json_regular::<Value>(
                &capture_directory.join("native-result.json"),
                "native gate result",
            )
            .ok()
        });
        let record = native.as_ref().map(NativeStopRecord::from_json);
        let cleanup_uncertain =
            native_gate_stop_unconfirmed!(exact_native_eq, status, record, gate.id.as_str());
        let stderr = if cleanup_uncertain {
            retained_gate_stop_diagnostic(&capture_directory, &log_path)
        } else {
            let diagnostic = read_utf8(&log_path).unwrap_or_default();
            remove_capture_directory(&capture_directory);
            let _ = fs::remove_file(&log_path);
            diagnostic
        };
        return Ok(GateExecution {
            exit_code: Some(if interrupted { 130 } else { 124 }),
            timed_out: !interrupted && started.elapsed() >= outer_limit,
            cleanup_uncertain,
            interrupted,
            stdout: String::new(),
            stderr,
        });
    }
    let status = status.context("native gate executor exit was not observed")?;
    let wrapper_stderr = read_utf8(&log_path).unwrap_or_default();
    let result_path = capture_directory.join("native-result.json");
    let native = read_json_regular::<Value>(&result_path, "native gate result");
    let Ok(native) = native else {
        return Ok(GateExecution {
            exit_code: Some(status.code().filter(|code| *code != 0).unwrap_or(1)),
            timed_out: false,
            cleanup_uncertain: true,
            interrupted: false,
            stdout: String::new(),
            stderr: retained_gate_stop_diagnostic(&capture_directory, &log_path),
        });
    };
    if native["schemaVersion"] != 1 || native["gateId"] != gate.id {
        return Ok(GateExecution {
            exit_code: Some(1),
            timed_out: false,
            cleanup_uncertain: true,
            interrupted: false,
            stdout: String::new(),
            stderr: retained_gate_stop_diagnostic(&capture_directory, &log_path),
        });
    }
    if native["cleanupUncertain"] == true {
        return Ok(GateExecution {
            exit_code: Some(1),
            timed_out: native["timedOut"] == true,
            cleanup_uncertain: true,
            interrupted: false,
            stdout: String::new(),
            stderr: retained_gate_stop_diagnostic(&capture_directory, &log_path),
        });
    }
    if prepared.development.is_some() && native.get("preflightRefusal").is_some() {
        if impact_handoff_rule::may_accept_prelaunch_refusal!(
            compare: exact_native_eq,
            schema: native["schemaVersion"].as_u64(),
            gate: native["gateId"].as_str() => gate.id.as_str(),
            direct_status: status.code(),
            refusal: native["preflightRefusal"].as_str() => "impact_snapshot_stale",
            native_exit: native["exitCode"].as_i64(),
            capture_complete: native["captureComplete"].as_bool(),
            capture_null: native.get("capture").is_some_and(Value::is_null),
            timed_out: native["timedOut"].as_bool(),
            spawned: native["spawned"].as_bool(),
            cleanup_uncertain: native["cleanupUncertain"].as_bool(),
        ) {
            remove_capture_directory(&capture_directory);
            let _ = fs::remove_file(&log_path);
            return Err(DevelopmentPrelaunchRefusal(wrapper_stderr).into());
        }
        return Ok(GateExecution {
            exit_code: Some(1),
            timed_out: false,
            cleanup_uncertain: true,
            interrupted: false,
            stdout: String::new(),
            stderr: retained_gate_stop_diagnostic(&capture_directory, &log_path),
        });
    }
    if native["spawned"] != true {
        remove_capture_directory(&capture_directory);
        let _ = fs::remove_file(&log_path);
        return Err(anyhow::anyhow!(
            "native gate command could not be started: {wrapper_stderr}"
        ));
    }
    if native.get("pairedValidationFailure").is_some() {
        let confirmed = crate::native_gate_execution::mixed_governance_paired_gate::selected(
            &gate.id,
            &gate.command,
        )?
        .is_some()
            && confirmed_paired_validation_failure(&native, status.code());
        if confirmed {
            remove_capture_directory(&capture_directory);
            let _ = fs::remove_file(&log_path);
        }
        return Ok(GateExecution {
            exit_code: Some(1),
            timed_out: false,
            cleanup_uncertain: !confirmed,
            interrupted: false,
            stdout: String::new(),
            stderr: if confirmed {
                wrapper_stderr
            } else {
                retained_gate_stop_diagnostic(&capture_directory, &log_path)
            },
        });
    }
    if native["captureComplete"] != true
        && crate::native_gate_execution::mixed_governance_paired_gate::selected(
            &gate.id,
            &gate.command,
        )?
        .is_some()
        && (native["timedOut"] == true || native["exitCode"] == 130)
    {
        let timed_out = native["timedOut"] == true;
        remove_capture_directory(&capture_directory);
        let _ = fs::remove_file(&log_path);
        return Ok(GateExecution {
            exit_code: Some(if timed_out { 124 } else { 130 }),
            timed_out,
            cleanup_uncertain: false,
            interrupted: !timed_out,
            stdout: String::new(),
            stderr: wrapper_stderr,
        });
    }
    if native["captureComplete"] != true {
        remove_capture_directory(&capture_directory);
        let _ = fs::remove_file(&log_path);
        bail!("native gate output capture is incomplete")
    }
    let capture: TaskOutputCaptureRecord = serde_json::from_value(native["capture"].clone())
        .context("parse native gate capture record")?;
    let (stdout_path, stderr_path) = task_output_capture_paths(&capture_directory, &gate.id);
    let stdout = String::from_utf8(read_capture(
        &stdout_path,
        &capture.stdout,
        capture.max_bytes,
    )?)
    .context("native gate stdout is not UTF-8")?;
    let stderr = String::from_utf8(read_capture(
        &stderr_path,
        &capture.stderr,
        capture.max_bytes,
    )?)
    .context("native gate stderr is not UTF-8")?;
    let timed_out = native["timedOut"] == true;
    let exit_code = native["exitCode"].as_i64().map(|value| value as i32);
    remove_capture_directory(&capture_directory);
    let _ = fs::remove_file(&log_path);
    Ok(GateExecution {
        exit_code: Some(if timed_out {
            124
        } else {
            exit_code.unwrap_or(1)
        }),
        timed_out,
        cleanup_uncertain: false,
        interrupted: false,
        stdout,
        stderr,
    })
}

fn apply_execution_result(
    prepared: &Prepared,
    gate: &GateDefinition,
    result: &mut Value,
    execution: GateExecution,
    phase_report: Option<&Path>,
    workspace_coverage: &mut Option<crate::workspace_package_runner::CapturedWorkspaceCoverage>,
) -> Result<()> {
    #[cfg(not(target_os = "linux"))]
    let _ = (phase_report, workspace_coverage);
    if execution.timed_out {
        result["timedOut"] = json!(true);
        result["state"] = json!("failed");
        result["failureCode"] = json!("gate_timeout");
        result["remediation"] = json!(format!(
            "repair or split gate {}, then rerun this route",
            gate.id
        ));
        let diagnostic = [&execution.stderr, &execution.stdout]
            .into_iter()
            .filter(|part| !part.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        persist_diagnostic(prepared, gate, result, &diagnostic)?;
        return Ok(());
    }
    let stdout = execution.stdout;
    let mut stderr = execution.stderr;
    let mut exit_code = execution.exit_code.unwrap_or(1);
    if exit_code == 0 {
        print!("{stdout}");
        io::stdout().flush().context("flush local gate stdout")?;
        eprint!("{stderr}");
        io::stderr().flush().context("flush local gate stderr")?;
        if let Err(reason) = if prepared.route.stage == "release" && cfg!(windows) {
            crate::cargo_test_evidence::require_release_host_execution(
                &gate.id,
                &gate.command,
                &stdout,
                false,
            )
        } else {
            crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, &stdout)
        } {
            result["processExitCode"] = json!(exit_code);
            result["diagnostic"] = serde_json::to_value(&reason)?;
            result["remediation"] = json!(reason.next_action);
            eprintln!("{}: {}", gate.id, reason.blocking_fact);
            exit_code = 1;
            stderr.push_str(&format!("\ngate_test_execution_unconfirmed: {reason}\n"));
        }
        let warnings = crate::no_warnings::warning_diagnostics(&format!("{stdout}\n{stderr}"));
        if !warnings.is_empty() || execution.cleanup_uncertain {
            exit_code = 1;
            stderr.push_str("\nquality gate rejected warning diagnostics or incomplete capture\n");
        }
    }
    result["exitCode"] = json!(exit_code);
    result["state"] = json!(if exit_code == 0 { "passed" } else { "failed" });
    if exit_code == 0
        && !(prepared.route.stage == "release" && cfg!(windows))
        && let Some(cases) = crate::cargo_test_evidence::required_rule_publication_cases(&gate.id)
    {
        result[crate::repository_gate_report::rule_publication_receipt::RULE_PUBLICATION_RECEIPT_FIELD] = json!(cases);
    }
    if let Some(unavailable) =
        verify_historical_unavailable(&prepared.repository, gate, exit_code, &stdout, &stderr)
    {
        if let Some(object) = result.as_object_mut() {
            object.extend(unavailable.as_object().cloned().unwrap_or_default());
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if exit_code == 0
        && prepared.is_hosted()
        && gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
        && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND
    {
        let coverage = if let Some(report) = phase_report {
            crate::workspace_package_runner::read_workspace_coverage_at(
                &prepared.repository,
                report,
                true,
            )
            .map(|capture| {
                let digest = capture.digest.clone();
                *workspace_coverage = Some(capture);
                digest
            })
        } else {
            crate::workspace_package_runner::passed_workspace_coverage_digest(&prepared.repository)
        };
        match coverage {
            Ok(digest) => result["workspaceCoverageDigest"] = json!(digest),
            Err(error) => {
                result["state"] = json!("failed");
                result["exitCode"] = json!(1);
                result["processExitCode"] = json!(exit_code);
                result["failureCode"] = json!("workspace_coverage_evidence_invalid");
                result["remediation"] =
                    json!("repair the workspace runner receipt and rerun this gate");
                persist_diagnostic(prepared, gate, result, &format!("{error:#}"))?;
            }
        }
    }
    if exit_code == 0 && gate.id == cockpit_cli::cross_wi_acceptance::GATE_ID {
        let failure = match persist_acceptance_evidence(prepared, gate, result, &stdout)? {
            None => Some(("acceptance_evidence_missing", None)),
            Some(true) => Some(("acceptance_evidence_truncated", None)),
            Some(false) => cockpit_cli::cross_wi_acceptance::parse_evidence(&stdout)
                .err()
                .map(|error| ("acceptance_evidence_invalid", Some(format!("{error:#}")))),
        };
        if let Some((code, detail)) = failure {
            result["state"] = json!("failed");
            result["failureCode"] = json!(code);
            result["processExitCode"] = json!(exit_code);
            result["exitCode"] = json!(1);
            result["remediation"] = json!(
                "rerun the cross-WI behavior gate with the candidate Runtime and restore complete, valid acceptance JSON; do not waive missing scenarios"
            );
            if let Some(detail) = detail {
                result["acceptanceEvidenceIssue"] =
                    json!(detail.chars().take(512).collect::<String>());
            }
        }
    }
    if exit_code != 0 {
        let detail = format!("{stderr}\n{stdout}").trim().to_owned();
        let code = failure_code(&gate.id, false, &detail);
        result["failureCode"] = json!(code);
        if result.get("remediation").and_then(Value::as_str).is_none() {
            result["remediation"] = json!(failure_remediation(
                result["failureCode"].as_str().unwrap_or_default(),
                &gate.id
            ));
        }
        attach_workspace_package_failure(prepared, &gate.id, result);
        persist_diagnostic(prepared, gate, result, &detail)?;
        if result.get("diagnostic").is_none()
            && let Some(diagnostic) = parse_gate_diagnostic(&detail)
        {
            result["diagnostic"] = diagnostic;
        }
    }
    Ok(())
}

fn persist_acceptance_evidence(
    prepared: &Prepared,
    gate: &GateDefinition,
    result: &mut Value,
    output: &str,
) -> Result<Option<bool>> {
    if output.trim().is_empty() {
        return Ok(None);
    }
    let DiagnosticMetadata {
        path,
        digest,
        truncated,
    } = persist_gate_evidence(
        &prepared.repository,
        &prepared.artifact_root,
        &gate.id,
        output,
    )?;
    result["acceptanceEvidencePath"] = json!(path);
    result["acceptanceEvidenceDigest"] = json!(digest);
    result["acceptanceEvidenceTruncated"] = json!(truncated);
    Ok(Some(truncated))
}

fn gate_result(gate: &GateDefinition) -> Value {
    let mut result = json!({"category": gate.category, "command": gate.command, "id": gate.id});
    if let Some(covers) = gate.covers.as_ref() {
        result["covers"] = json!(covers);
    }
    if !gate.depends_on.is_empty() {
        result["dependsOn"] = json!(gate.depends_on);
    }
    result
}

fn observe_prerequisites(
    gates: &BTreeMap<&str, &GateDefinition>,
    previous: &BTreeMap<String, Value>,
    bound: std::result::Result<(), &str>,
) -> Value {
    json!(
        [
            "ci_hci_human_takeover_outcome",
            "ci_hci_published_predecessor_exit",
            "ci_hci_work_item_retry_summary",
            "ci_hci_workspace_timeout_cli",
            "ci_retired_feature_policy_regression",
            "release_adopter_receipt_schema",
        ]
        .map(|case| {
            let prerequisite = gates.get(case).and_then(|gate| gate.depends_on.first());
            let state = bound.and_then(|()| {
                prerequisite
                    .and_then(|id| previous.get(id))
                    .map(|result| result["state"].clone())
                    .ok_or("prerequisite_result_absent")
            });
            json!({
                "gateId": case,
                "prerequisite": prerequisite,
                "observation": if state.is_ok() { "observed" } else { "not_run" },
                "reason": state.as_ref().err(),
                "prerequisiteState": state.unwrap_or_else(|_| json!("unknown")),
            })
        })
    )
}

fn dependencies_not_passed(
    gate: &GateDefinition,
    previous: &BTreeMap<String, Value>,
) -> Vec<String> {
    gate.depends_on
        .iter()
        .filter(|dependency| {
            let Some(result) = previous.get(*dependency) else {
                return false;
            };
            if result["state"] == "passed" {
                return false;
            }
            gate.id != "docs_acceptance"
                || dependency.as_str() != "docs_closed_work_item_promotion"
                || result["state"] != "not_applicable"
                || !matches!(
                    result["notApplicableReason"].as_str(),
                    Some(
                        "unattached_source_no_terminal_records"
                            | "deferred_until_synchronized_main"
                    )
                )
        })
        .cloned()
        .collect()
}

fn is_post_merge_documentation_gate(gate_id: &str) -> bool {
    matches!(
        gate_id,
        "docs_closed_work_item_promotion" | "docs_work_item_status_consistency"
    )
}

fn report_checkpoint(
    prepared: &Prepared,
    results: &[Value],
    launched: &[String],
    supplemental: &[Value],
    state: &str,
    receipt: Option<(&GateDefinition, &Value)>,
    step_started: Option<Instant>,
) -> Result<()> {
    let mut request = json!({
        "operation": "checkpoint",
        "reportPath": prepared.report_path,
        "artifactRoot": prepared.artifact_root,
        "route": prepared.route_binding,
        "executionOrder": prepared.execution_order,
        "gates": results,
        "launchedGateIds": launched,
        "reusedGateIds": [],
        "checkpointState": state,
        "failurePhase": "execution",
        "supplementalFailureRoots": supplemental
    });
    if let Some((gate, result)) = receipt {
        request["gateReceipt"] = json!({"gateId": gate.id, "result": result});
    }
    run_report_writer(prepared, &request, step_started)
}

fn run_report_writer(
    prepared: &Prepared,
    request: &Value,
    step_started: Option<Instant>,
) -> Result<()> {
    let timeout = match &prepared.execution {
        Execution::Local { timeout, .. } => *timeout,
        #[cfg(any(target_os = "linux", windows))]
        Execution::Hosted(_) => {
            return crate::repository_gate_report::write_route_report(request.clone());
        }
    };
    let remaining = match step_started {
        Some(started) => (timeout + Duration::from_secs(15)).saturating_sub(started.elapsed()),
        None => timeout,
    };
    let mut command = Command::new(&prepared.binary);
    command
        .arg("__repository-gate-report")
        .current_dir(&prepared.repository);
    let output = publish_report(command, request, remaining)?;
    io::stdout()
        .write_all(&output.stdout)
        .context("relay gate report stdout")?;
    io::stderr()
        .write_all(&output.stderr)
        .context("relay gate report stderr")?;
    Ok(())
}

fn record_report_publication_problem(summary: &mut Value, error: &anyhow::Error) -> Result<()> {
    let Some(failure) = error.downcast_ref::<PublicationFailure>() else {
        return Err(anyhow::anyhow!("{error:#}"));
    };
    summary["gateReportState"] = json!(failure.state());
    summary["reportPublication"] = json!({
        "state": failure.state(),
        "diagnostic": failure.to_string(),
        "nextAction": "inspect_gate_report",
        "reissue": false
    });
    Ok(())
}

pub(crate) fn project_legacy_quality_tier(report: &mut Value, route: &GatePlan) {
    if route.schema_version == GATE_PLAN_SCHEMA_VERSION {
        report["selectedProfile"] = Value::String(route.selected_profile.clone());
    }
}

fn base_route_binding(route: &GatePlan) -> Value {
    let mut binding = json!({
        "manifestDigest": route.manifest_digest,
        "receiptDigest": route.receipt_digest,
        "requiredGateIds": route.required_gate_ids,
        "executionOrder": route.execution_order,
    });
    project_legacy_quality_tier(&mut binding, route);
    binding
}

fn write_preflight_report(
    repository: &Path,
    report_path: &Path,
    error: &anyhow::Error,
    timeout: Duration,
) -> Result<()> {
    let detail = format!("{error:#}");
    let remediation = "repair the route, manifest, Contract, or bound evidence before rerunning";
    let bound_route = if let Some(MissingLocalImpact(route)) = error.downcast_ref() {
        Some(base_route_binding(route))
    } else {
        error
            .downcast_ref::<EmptyLocalImpact>()
            .map(|error| error.0.clone())
    };
    if let Some(route) = bound_route {
        let report = json!({
            "schemaVersion": 2,
            "state": "failed",
            "failurePhase": "preflight",
            "failureMessage": detail,
            "failureRoots": [{
                "code": "gate_runner_preflight_failed",
                "gateId": "preflight",
                "remediation": remediation,
                "stage": "preflight"
            }],
            "route": route,
            "gates": [],
            "launchedGateIds": []
        });
        write_json_atomically(report_path, &report)?;
        eprintln!(
            "{}",
            json!({"state":"failed", "failureCode":"gate_runner_preflight_failed", "remediation":remediation})
        );
        return Ok(());
    }
    let binary = std::env::current_exe().context("resolve local Runtime executable")?;
    let request = json!({
        "operation": "checkpoint",
        "reportPath": report_path,
        "artifactRoot": report_path.parent().context("report path has no parent")?,
        "route": {},
        "executionOrder": [],
        "gates": [],
        "launchedGateIds": [],
        "reusedGateIds": [],
        "checkpointState": "failed",
        "failurePhase": "preflight",
        "supplementalFailureRoots": [{
            "code": "gate_runner_preflight_failed",
            "gateId": "preflight",
            "remediation": remediation,
            "detail": detail
        }]
    });
    let mut command = Command::new(binary);
    command
        .arg("__repository-gate-report")
        .current_dir(repository);
    let output = publish_report(command, &request, timeout)?;
    io::stdout()
        .write_all(&output.stdout)
        .context("relay preflight report stdout")?;
    io::stderr()
        .write_all(&output.stderr)
        .context("relay preflight report stderr")?;
    Ok(())
}

fn write_summary(summary: &Value, result_path: Option<&Path>) -> Result<()> {
    if let Some(path) = result_path {
        write_json_atomically(path, summary)?;
    }
    println!(
        "{}",
        serde_json::to_string(summary).context("encode local gate summary")?
    );
    Ok(())
}

fn base_summary(report_path: &Path) -> Value {
    json!({
        "schemaVersion": 1,
        "coverage": "development_partial",
        "complete": false,
        "headRevision": null,
        "passed": false,
        "gateReport": report_path.display().to_string(),
        "omittedScope": ["other platforms", "final pull request and main CI", "release validation"]
    })
}

fn run_runtime(
    binary: &Path,
    repository: &Path,
    arguments: &[String],
    operation: &str,
) -> Result<Vec<u8>> {
    if INTERRUPTED.load(Ordering::SeqCst) {
        bail!("local gate planning was interrupted")
    }
    let output = Command::new(binary)
        .env_remove("AI_COCKPIT_RETURN_VALIDATED_IMPACT_EXECUTION")
        .args(arguments)
        .current_dir(repository)
        .output()
        .with_context(|| format!("start Rust Runtime to {operation}"))?;
    if INTERRUPTED.load(Ordering::SeqCst) {
        bail!("local gate planning was interrupted")
    }
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if detail.trim().is_empty() {
            stdout.trim()
        } else {
            detail.trim()
        };
        bail!("{operation} failed: {detail}")
    }
    Ok(output.stdout)
}

fn run_git(repository: &Path, arguments: &[&str]) -> Result<Output> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .output()
        .context("start Git for local gate planning")?;
    if !output.status.success() {
        bail!(
            "Git {:?} failed: {}",
            arguments,
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    Ok(output)
}

fn git_output(repository: &Path, arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(windows)]
fn resolve_windows_target_output(repository: &Path, path: &Path) -> Result<PathBuf> {
    use std::path::Prefix;

    let mut parts = path.components();
    if path.is_absolute() {
        let mut base = repository.components();
        let (Some(Component::Prefix(input)), Some(Component::Prefix(root))) =
            (parts.next(), base.next())
        else {
            bail!("local gate report has an invalid absolute path")
        };
        let same_volume = match (input.kind(), root.kind()) {
            (
                Prefix::Disk(a) | Prefix::VerbatimDisk(a),
                Prefix::Disk(b) | Prefix::VerbatimDisk(b),
            ) => a.eq_ignore_ascii_case(&b),
            (
                Prefix::UNC(a, b) | Prefix::VerbatimUNC(a, b),
                Prefix::UNC(c, d) | Prefix::VerbatimUNC(c, d),
            ) => a == c && b == d,
            _ => false,
        };
        if !same_volume {
            bail!("local gate report must remain inside the repository")
        }
        let mut input_root = PathBuf::from(input.as_os_str());
        for expected in base {
            match (expected, parts.next()) {
                (Component::RootDir, Some(Component::RootDir)) => {
                    input_root.push(Component::RootDir.as_os_str());
                }
                (Component::Normal(_), Some(Component::Normal(name)))
                    if !name.to_string_lossy().contains([':', '/', '\\']) =>
                {
                    input_root.push(name);
                    check_windows_output_component(&input_root)?;
                }
                _ => bail!("local gate report must remain inside the repository"),
            }
        }
        if input_root
            .canonicalize()
            .context("resolve Windows report repository identity")?
            != repository
        {
            bail!("local gate report must remain inside the repository")
        }
    }
    let target = repository.join("target");
    if parts.next() != Some(Component::Normal(std::ffi::OsStr::new("target"))) {
        bail!("local gate reports must remain under the repository target directory")
    }
    check_windows_output_component(&target)?;
    let mut current = target.clone();
    for component in parts {
        let Component::Normal(name) = component else {
            bail!("local gate output path is invalid")
        };
        if name.to_string_lossy().contains([':', '/', '\\']) {
            bail!("invalid Windows output path component")
        }
        current.push(name);
        check_windows_output_component(&current)?;
    }
    if current == target {
        bail!("local gate report must name an output under target")
    }
    Ok(current)
}

#[cfg(windows)]
fn resolve_windows_hosted_output(repository: &Path, path: &Path) -> Result<PathBuf> {
    let repository = repository
        .canonicalize()
        .context("resolve hosted output repository root")?;
    let output = resolve_windows_target_output(&repository, path)?;
    let parent = output.parent().context("local gate output has no parent")?;
    for directory in ["repository-gate-receipts", "repository-gate-diagnostics"] {
        check_windows_output_component(&parent.join(directory))?;
    }
    Ok(output)
}

#[cfg(windows)]
fn pin_windows_hosted_output(repository: &Path, report: &Path) -> Result<Vec<fs::File>> {
    let parent = report.parent().context("hosted report has no parent")?;
    let mut path = PathBuf::new();
    let mut directories = Vec::new();
    for component in parent.components() {
        path.push(component.as_os_str());
        if matches!(component, Component::Normal(_)) {
            directories.push(pin_windows_report_directory(
                &path,
                path.starts_with(repository) && path != repository,
            )?);
        }
    }
    for name in ["repository-gate-receipts", "repository-gate-diagnostics"] {
        directories.push(pin_windows_report_directory(&parent.join(name), true)?);
    }
    Ok(directories)
}

#[cfg(windows)]
fn pin_windows_report_directory(path: &Path, create: bool) -> Result<fs::File> {
    let open = || cockpit_repository::open_windows_output_directory(path);
    let opened = match open() {
        Err(error) if create && error.kind() == io::ErrorKind::NotFound => {
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error).context("create hosted report directory"),
            }
            open()
        }
        result => result,
    };
    opened.with_context(|| format!("protect hosted report directory {}", path.display()))
}

#[cfg(windows)]
fn check_windows_output_component(path: &Path) -> Result<()> {
    use std::os::windows::fs::MetadataExt;

    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_attributes() & 0x400 != 0 => {
            bail!("local gate output cannot traverse a Windows reparse point")
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("inspect local gate output path"),
    }
}

#[cfg(windows)]
pub(crate) fn resolve_target_output(repository: &Path, path: &Path) -> Result<PathBuf> {
    let repository = repository
        .canonicalize()
        .context("resolve output repository root")?;
    let output = resolve_windows_target_output(&repository, path)?;
    let target = repository.join("target");
    fs::create_dir_all(&target).context("create local gate target directory")?;
    check_windows_output_component(&target)?;
    if target
        .canonicalize()
        .context("resolve local gate target directory")?
        != target
    {
        bail!("local gate output target identity changed")
    }
    Ok(output)
}

#[cfg(not(windows))]
pub(crate) fn resolve_target_output(repository: &Path, path: &Path) -> Result<PathBuf> {
    let target_path = repository.join("target");
    if let Ok(metadata) = fs::symlink_metadata(&target_path)
        && metadata.file_type().is_symlink()
    {
        bail!("local gate output target cannot be a symlink")
    }
    fs::create_dir_all(&target_path).context("create local gate target directory")?;
    let target = target_path
        .canonicalize()
        .context("resolve local gate target directory")?;
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        repository.join(path)
    };
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        bail!("local gate reports must remain under the repository target directory")
    }
    #[cfg(target_os = "macos")]
    let path = if path.starts_with(&target) {
        path
    } else {
        normalize_macos_report_alias(&path).unwrap_or(path)
    };
    let relative = path.strip_prefix(&target).map_err(|_| {
        anyhow::anyhow!("local gate reports must remain under the repository target directory")
    })?;
    if cfg!(target_os = "macos") && relative.as_os_str().is_empty() {
        bail!("local gate report must name an output under target")
    }
    let mut current = target.clone();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            bail!("local gate output path is invalid")
        };
        current.push(name);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                bail!("local gate output paths cannot traverse symlinks")
            }
            Ok(metadata)
                if cfg!(target_os = "macos")
                    && components.peek().is_some()
                    && !metadata.is_dir() =>
            {
                bail!("local gate output parent must be a directory")
            }
            Err(error) if cfg!(target_os = "macos") && error.kind() != io::ErrorKind::NotFound => {
                return Err(error).context("inspect local gate output path");
            }
            _ => {}
        }
    }
    Ok(current)
}

#[cfg(target_os = "macos")]
fn normalize_macos_report_alias(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;

    let alias = Path::new("/var");
    let physical = Path::new("/private/var");
    let suffix = path.strip_prefix(alias).ok()?;
    let metadata = fs::symlink_metadata(alias).ok()?;
    let link = fs::read_link(alias).ok()?;
    if !metadata.is_symlink()
        || metadata.uid() != 0
        || (link != Path::new("private/var") && link != physical)
        || alias.canonicalize().ok()? != physical
    {
        return None;
    }
    Some(physical.join(suffix))
}

fn create_run_directory(repository: &Path) -> Result<PathBuf> {
    let parent = repository.join("target/local-gates/runs");
    create_private_directory(&parent)?;
    create_unique_directory(&parent, "run")
}

fn create_private_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)
        .with_context(|| format!("create local task directory {}", path.display()))?;
    let metadata = fs::symlink_metadata(path).context("inspect local task directory")?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        bail!("local task directory must be a non-symlink directory")
    }
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .context("protect local task directory")?;
    Ok(())
}

fn create_unique_directory(parent: &Path, prefix: &str) -> Result<PathBuf> {
    for _ in 0..32 {
        let sequence = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{prefix}-{}-{sequence}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => {
                #[cfg(unix)]
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).context("create local task directory"),
        }
    }
    bail!("could not allocate a unique local task directory")
}

fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    options
        .open(path)
        .with_context(|| format!("create local executor log {}", path.display()))
}

pub(crate) fn read_json_regular<T: serde::de::DeserializeOwned>(
    path: &Path,
    label: &str,
) -> Result<T> {
    let metadata = fs::symlink_metadata(path).with_context(|| format!("read {label}"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        bail!("{label} must be a regular non-symlink file")
    }
    serde_json::from_slice(&fs::read(path).with_context(|| format!("read {label} bytes"))?)
        .with_context(|| format!("parse {label}"))
}

fn read_capture(path: &Path, record: &CapturedOutputStream, maximum: u64) -> Result<Vec<u8>> {
    if !record.complete
        || record.failure.is_some()
        || record.bytes_written > maximum
        || maximum > MAX_TASK_OUTPUT_CAPTURE_BYTES
    {
        bail!("native gate output capture record is incomplete or invalid")
    }
    let metadata = fs::symlink_metadata(path).context("inspect native gate output capture")?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() != record.bytes_written
    {
        bail!("native gate output capture file does not match its receipt")
    }
    let bytes = fs::read(path).context("read native gate output capture")?;
    let digest = hex::encode(Sha256::digest(&bytes));
    if digest != record.sha256 {
        bail!("native gate output capture digest does not match its receipt")
    }
    Ok(bytes)
}

fn remove_capture_directory(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

const OBSERVE_GATE_STOP: &str = "inspect the retained gate evidence and confirm the previous execution stopped before rerunning; do not replay while cleanup is unconfirmed";

fn retained_gate_stop_diagnostic(capture: &Path, log: &Path) -> String {
    format!(
        "{OBSERVE_GATE_STOP}
Retained capture: {}
Retained executor log: {}",
        capture.display(),
        log.display(),
    )
}

struct NativeStopRecord<'a> {
    schema: Option<u64>,
    gate: Option<&'a str>,
    spawned: Option<bool>,
    capture_complete: Option<bool>,
    cleanup_uncertain: Option<bool>,
}

impl<'a> NativeStopRecord<'a> {
    fn from_json(native: &'a Value) -> Self {
        Self {
            schema: native["schemaVersion"].as_u64(),
            gate: native["gateId"].as_str(),
            spawned: native["spawned"].as_bool(),
            capture_complete: native["captureComplete"].as_bool(),
            cleanup_uncertain: native["cleanupUncertain"].as_bool(),
        }
    }
}

enum GateReapPoll {
    Reaped(std::process::ExitStatus),
    Pending,
    Failed(io::Error),
}

fn poll_gate_reap(
    grace: Duration,
    mut poll: impl FnMut() -> io::Result<Option<std::process::ExitStatus>>,
) -> io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + grace;
    loop {
        match gate_reap_poll!(poll(), |error: &io::Error| error.kind()
            == io::ErrorKind::Interrupted)
        {
            GateReapPoll::Reaped(status) => return Ok(Some(status)),
            GateReapPoll::Pending => {}
            GateReapPoll::Failed(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        match gate_reap_wait_budget!(remaining, Duration::ZERO, Duration::from_millis(20)) {
            Some(delay) => std::thread::sleep(delay),
            None => return Ok(None),
        }
    }
}

#[cfg(unix)]
fn wait_for_gate_cancellation(child: &mut std::process::Child) -> Option<std::process::ExitStatus> {
    use rustix::process::{Pid, Signal, kill_process};

    let pid = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    let grace = if pid.is_some_and(|pid| kill_process(pid, Signal::TERM).is_ok()) {
        Duration::from_secs(13)
    } else {
        Duration::ZERO
    };
    poll_gate_reap(grace, || child.try_wait()).ok().flatten()
}

fn terminate_process_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    let _ = child.kill();
}

fn persist_diagnostic(
    prepared: &Prepared,
    gate: &GateDefinition,
    result: &mut Value,
    output: &str,
) -> Result<()> {
    if output.trim().is_empty() {
        return Ok(());
    }
    let DiagnosticMetadata {
        path,
        digest,
        truncated,
    } = persist_gate_diagnostic(
        &prepared.repository,
        &prepared.artifact_root,
        &gate.id,
        output,
    )?;
    result["diagnosticPath"] = json!(path);
    result["diagnosticDigest"] = json!(digest);
    result["diagnosticTruncated"] = json!(truncated);
    Ok(())
}

fn attach_workspace_package_failure(prepared: &Prepared, gate_id: &str, result: &mut Value) {
    if gate_id != "workspace_package_tests" {
        return;
    }
    let path = prepared
        .repository
        .join("target/workspace-package-coverage.json");
    let Ok(report) = read_json_regular::<Value>(&path, "workspace package coverage") else {
        return;
    };
    for key in ["failedPackage", "failedExitCode", "failureDiagnosticTail"] {
        if let Some(value) = report.get(key) {
            result[key] = value.clone();
        }
    }
}

fn parse_gate_diagnostic(output: &str) -> Option<Value> {
    output.lines().find_map(|line| {
        let value: Value = serde_json::from_str(line).ok()?;
        value
            .get("diagnostic")
            .filter(|diagnostic| diagnostic.is_object())
            .cloned()
    })
}

fn failure_code(gate_id: &str, launch_error: bool, detail: &str) -> String {
    let normalized = detail.to_ascii_lowercase();
    if normalized.contains("gate_test_execution_unconfirmed") {
        "gate_test_execution_unconfirmed".into()
    } else if normalized.contains("invalid_premerge_finalize") {
        "invalid_premerge_finalize".into()
    } else if normalized.contains("required_evidence_missing") {
        "required_evidence_missing".into()
    } else if gate_id == "conformance_reference_file_inventory"
        && normalized.contains("reference")
        && normalized.contains("inventory")
    {
        "reference_inventory_mismatch".into()
    } else if normalized.contains("lifecycle_transition_stale") {
        "lifecycle_transition_stale".into()
    } else if normalized.contains("lifecycle_transition_invalid") {
        "lifecycle_transition_invalid".into()
    } else if launch_error {
        format!("gate_launch_failed:{gate_id}")
    } else {
        format!("quality_gate_failed:{gate_id}")
    }
}

fn failure_remediation(code: &str, gate_id: &str) -> String {
    match code {
        "gate_test_execution_unconfirmed" => format!(
            "inspect the registered Cargo target and selectors for {gate_id}, repair missing or platform-excluded tests, and rerun the gate with real execution evidence"
        ),
        "invalid_premerge_finalize" => {
            "repair the finalization binding and rerun the current Work Item checks".into()
        }
        "required_evidence_missing" => {
            "collect the Contract-required evidence and rerun the declared verification".into()
        }
        "reference_inventory_mismatch" => {
            "refresh the pinned reference inventory and rerun the conformance check".into()
        }
        "lifecycle_transition_stale" => {
            "use the Runtime recovery path, refresh evidence, and push only the repaired state"
                .into()
        }
        "lifecycle_transition_invalid" => {
            "restore the declared lifecycle order and checkpoint/preflight bindings before pushing"
                .into()
        }
        _ if code.starts_with("gate_launch_failed:") => {
            format!("restore the executable command for gate {gate_id} and rerun this route")
        }
        _ => format!("run gate {gate_id} locally and repair its declared failing check"),
    }
}

pub(crate) fn verify_historical_unavailable(
    repository: &Path,
    gate: &GateDefinition,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> Option<Value> {
    crate::reference_inventory_gate::accept_unavailable(repository, gate, exit_code, stdout, stderr)
        .or_else(|| accept_historical_unavailable(repository, gate, exit_code, stdout, stderr))
}

fn accept_historical_unavailable(
    repository: &Path,
    gate: &GateDefinition,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> Option<Value> {
    let (evaluation, inputs): (&str, &[&str]) = match gate.id.as_str() {
        "evaluation_cognitive_benefit" => ("cognitive-benefit", &[]),
        "conformance_historical_coordination_compatibility" => (
            "coordination-compatibility",
            &["target/legacy-runtime/release/ai-cockpit"],
        ),
        "conformance_evidence_stage_runtime_compatibility" => (
            "evidence-stage-compatibility",
            &[
                "target/evidence-stage-predecessor/ai-cockpit",
                "target/evidence-stage-predecessor/provenance.json",
            ],
        ),
        _ => return None,
    };
    let expected_command = [
        "python3",
        "tests/ci/historical_evaluation.py",
        "--evaluation",
        evaluation,
        "--mode",
        "optional",
    ];
    let native = crate::historical_applicability::registered_arguments(&gate.id, &gate.command)
        .is_some()
        || crate::historical_applicability::matches_frozen_optional_command(
            evaluation,
            &gate.command,
        );
    if exit_code != 3
        || !stderr.trim().is_empty()
        || (!native && gate.command.iter().map(String::as_str).ne(expected_command))
    {
        return None;
    }
    let configured_inputs;
    let missing_candidates = if gate.id == "evaluation_cognitive_benefit" {
        let config = crate::cognitive_benefit::CASE_CONFIGURATION;
        if historical_input_absent(repository, config) {
            vec![config]
        } else {
            configured_inputs =
                crate::cognitive_benefit::applicability_archive_inputs(repository).ok()?;
            configured_inputs.iter().map(String::as_str).collect()
        }
    } else {
        inputs.to_vec()
    };
    if !missing_candidates
        .iter()
        .all(|input| historical_input_absent(repository, input))
    {
        return None;
    }
    let expected = json!({
        "schemaVersion": 1,
        "evaluation": evaluation,
        "mode": "optional",
        "coverageClaimed": false,
        "state": "unavailable",
        "reason": "optional_historical_corpus_not_configured",
        "missingInputs": missing_candidates
    });
    let actual: Value = crate::historical_gate_receipt::parse(stdout.trim()).ok()?;
    (actual == expected).then(|| {
        json!({
            "state": "not_applicable",
            "notApplicableReason": "optional_historical_corpus_not_configured",
            "coverageClaimed": false,
            "historicalEvaluation": expected
        })
    })
}

#[cfg(test)]
#[path = "local_repository_gates/impact_registry_tests.rs"]
mod impact_registry_tests;

#[cfg(test)]
mod ordinary_pr_tests {
    use super::*;

    #[test]
    fn document_acceptance_runs_after_deferred_promotion_but_not_failed_prerequisites() {
        let gate: GateDefinition = serde_json::from_value(json!({
            "id": "docs_acceptance",
            "category": "docs",
            "minimumProfile": "light",
            "command": ["cargo", "run"],
            "dependsOn": ["docs_closed_work_item_promotion", "ci_repository_prechecks"]
        }))
        .expect("ordinary documentation gate");
        let mut results = BTreeMap::from([
            (
                "docs_closed_work_item_promotion".into(),
                json!({
                    "state": "not_applicable",
                    "notApplicableReason": "deferred_until_synchronized_main"
                }),
            ),
            ("ci_repository_prechecks".into(), json!({"state": "failed"})),
        ]);
        assert_eq!(
            dependencies_not_passed(&gate, &results),
            ["ci_repository_prechecks"],
            "only the explicit post-merge promotion is deferred"
        );
        results.insert("ci_repository_prechecks".into(), json!({"state": "passed"}));
        assert!(
            dependencies_not_passed(&gate, &results).is_empty(),
            "ordinary document acceptance still runs after prechecks pass"
        );
    }
}

#[cfg(test)]
mod historical_applicability_tests {
    use super::*;

    #[test]
    fn hosted_gate_timing_keeps_the_original_failure_and_omits_output() {
        let mut lines = Vec::new();
        let result = with_hosted_gate_timing(
            "fixture\n::error::",
            |line| lines.push(line.to_owned()),
            || Err::<(), _>("captured gate output"),
        );
        assert_eq!(result, Err("captured gate output"));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], r#"repository-gate "fixture\n::error::" start"#);
        assert!(
            lines[1]
                .strip_prefix(r#"repository-gate "fixture\n::error::" end elapsed_ms="#)
                .is_some_and(|elapsed| elapsed.parse::<u128>().is_ok())
        );
    }

    #[test]
    fn historical_gate_applicability_never_accepts_corrupt_selectors_as_absence() {
        let root = tempfile::tempdir().expect("isolated test directory");
        let config = crate::cognitive_benefit::CASE_CONFIGURATION;
        let gate = serde_json::from_value(json!({
            "id": "evaluation_cognitive_benefit",
            "category": "evaluation",
            "minimumProfile": "light",
            "command": ["python3", "tests/ci/historical_evaluation.py",
                "--evaluation", "cognitive-benefit", "--mode", "optional"]
        }))
        .expect("historical evaluation gate");
        let receipt = json!({
            "schemaVersion": 1,
            "evaluation": "cognitive-benefit",
            "mode": "optional",
            "coverageClaimed": false,
            "state": "unavailable",
            "reason": "optional_historical_corpus_not_configured",
            "missingInputs": [config],
        })
        .to_string();
        let result = accept_historical_unavailable(root.path(), &gate, 3, &receipt, "")
            .expect("independently verified absence");
        assert_eq!(result["state"], "not_applicable");
        assert_eq!(result["coverageClaimed"], false);

        let path = root.path().join(config);
        fs::create_dir_all(path.parent().expect("configuration parent")).unwrap();
        for malformed in ["not-json", r#"{"schemaVersion":true,"cases":[]}"#] {
            fs::write(&path, malformed).unwrap();
            assert!(accept_historical_unavailable(root.path(), &gate, 3, &receipt, "").is_none());
        }
    }
}

fn historical_input_absent(repository: &Path, relative: &str) -> bool {
    let mut path = repository.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => return error.kind() == io::ErrorKind::NotFound,
        };
        if parts.peek().is_none() || !metadata.is_dir() {
            return false;
        }
    }
    false
}

fn repo_relative(repository: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(repository)
        .context("path is outside repository")?
        .to_string_lossy()
        .replace('\\', "/"))
}

fn file_digest(path: &Path) -> Result<String> {
    Ok(format!(
        "sha256:{}",
        hex::encode(Sha256::digest(fs::read(path)?))
    ))
}

fn read_utf8(path: &Path) -> Result<String> {
    String::from_utf8(fs::read(path).context("read local executor output")?)
        .context("local executor output is not UTF-8")
}

pub(crate) fn write_json_atomically(path: &Path, value: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write_output_atomically(path, &bytes)
}

fn write_output_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("output file has no parent")?;
    fs::create_dir_all(parent).context("create local output parent")?;
    let sequence = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(
        ".local-output-{}-{sequence}.tmp",
        std::process::id()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    windows_output_replace::prepare_options(&mut options);
    let mut file = options
        .open(&temporary)
        .context("create local atomic output")?;
    let result = (|| -> Result<()> {
        file.write_all(bytes).context("write local output")?;
        file.flush().context("flush local output")?;
        file.sync_all().context("sync local output")?;
        #[cfg(windows)]
        {
            windows_output_replace::replace(&file, &temporary, path)?;
            drop(file);
        }
        #[cfg(not(windows))]
        {
            drop(file);
            fs::rename(&temporary, path).context("replace local output after closing writer")?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn confirmed_paired_validation_failure(native: &Value, status: Option<i32>) -> bool {
    status == Some(1)
        && matches!(
            native["pairedValidationFailure"].as_str(),
            Some("artifact_binding" | "test_count")
        )
        && native["exitCode"] == 1
        && native["spawned"] == true
        && native["cleanupUncertain"] == false
        && native["timedOut"] == false
        && native["captureComplete"] == false
        && native.get("capture").is_some_and(Value::is_null)
        && native.get("preflightRefusal").is_none()
}

#[cfg(unix)]
extern "C" fn record_interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
pub(crate) fn interruption_requested() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

pub(crate) fn install_interrupt_handler() -> Result<()> {
    #[cfg(unix)]
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM] {
            if libc::signal(signal, record_interrupt as *const () as libc::sighandler_t)
                == libc::SIG_ERR
            {
                return Err(io::Error::last_os_error())
                    .context("install gate cancellation handler");
            }
        }
    }
    #[cfg(windows)]
    ctrlc::try_set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst))
        .context("install Windows gate cancellation handler")?;
    Ok(())
}

#[cfg(all(test, windows))]
#[path = "local_repository_gates/windows_target_output_tests.rs"]
mod windows_target_output_tests;

#[cfg(all(test, target_os = "macos"))]
mod macos_target_output_tests {
    use super::{fs, resolve_target_output};
    use std::{os::unix::fs::symlink, path::Path};

    #[test]
    fn report_destination_proves_only_the_system_checkout_alias() {
        let fixture = tempfile::tempdir_in("/var/tmp").unwrap();
        let checkout = fixture.path().join("repo");
        let suffix = "target/new/nested/report.json";
        fs::create_dir_all(checkout.join("target")).unwrap();
        let canonical = checkout.canonicalize().unwrap();
        assert_ne!(checkout, canonical);
        assert_eq!(
            resolve_target_output(&canonical, &checkout.join(suffix)).unwrap(),
            canonical.join(suffix)
        );
        assert_eq!(
            resolve_target_output(&canonical, &canonical.join(suffix)).unwrap(),
            canonical.join(suffix)
        );
        assert_eq!(
            resolve_target_output(&canonical, Path::new(suffix)).unwrap(),
            canonical.join(suffix)
        );
        assert!(!canonical.join("target/new").exists());

        let distinct = fixture.path().join("other/repo/target");
        fs::create_dir_all(&distinct).unwrap();
        symlink(checkout.join("target"), checkout.join("inside-link")).unwrap();
        symlink(
            checkout.join("target"),
            checkout.join("target/internal-link"),
        )
        .unwrap();
        symlink(
            distinct.join("absent"),
            checkout.join("target/leaf-link.json"),
        )
        .unwrap();
        fs::write(checkout.join("target/file"), b"ordinary file").unwrap();

        for rejected in [
            distinct.join("report.json"),
            checkout.join("target2/report.json"),
            checkout.join("target/../target/report.json"),
            checkout.join("inside-link/report.json"),
            checkout.join("target/internal-link/report.json"),
            checkout.join("target/leaf-link.json"),
            checkout.join("target/file/report.json"),
            checkout.join("target"),
        ] {
            assert!(
                resolve_target_output(&canonical, &rejected).is_err(),
                "{}",
                rejected.display()
            );
        }
        assert!(!distinct.join("report.json").exists());
        assert!(!distinct.join("absent").exists());
        let linked_target = fixture.path().join("linked-target");
        fs::create_dir(&linked_target).unwrap();
        symlink(&distinct, linked_target.join("target")).unwrap();
        assert!(
            resolve_target_output(
                &linked_target.canonicalize().unwrap(),
                &linked_target.join("target/report.json")
            )
            .is_err()
        );
        assert!(!distinct.join("report.json").exists());

        let ambient = tempfile::tempdir().unwrap();
        let ambient_canonical = ambient.path().canonicalize().unwrap();
        assert_eq!(
            resolve_target_output(&ambient_canonical, &ambient.path().join(suffix)).unwrap(),
            ambient_canonical.join(suffix)
        );
    }
}

#[cfg(test)]
mod bounded_gate_stop_regression {
    use super::*;

    #[test]
    fn local_output_replaces_after_writer_close_and_retains_existing_on_sharing_failure() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.json");
        write_output_atomically(&path, b"original").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let held = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap();
            assert!(write_output_atomically(&path, b"unaccepted").is_err());
            drop(held);
            assert_eq!(fs::read(&path).unwrap(), b"original");
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        }
        write_output_atomically(&path, b"replacement").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn confirmed_paired_validation_failure_retains_failed_not_unconfirmed_state() {
        let native = serde_json::json!({"pairedValidationFailure":"artifact_binding", "exitCode":1,
            "spawned":true, "cleanupUncertain":false, "timedOut":false, "captureComplete":false, "capture":null});
        assert!(confirmed_paired_validation_failure(&native, Some(1)));
        assert!(!confirmed_paired_validation_failure(&native, Some(0)));
        assert!(!confirmed_paired_validation_failure(&native, None));
        for (key, bad) in [
            ("pairedValidationFailure", serde_json::json!("unknown")),
            ("cleanupUncertain", serde_json::json!(true)),
            ("timedOut", serde_json::json!(true)),
            ("spawned", serde_json::json!(false)),
            ("captureComplete", serde_json::json!(true)),
            ("capture", serde_json::json!({})),
            ("exitCode", serde_json::json!(0)),
            (
                "preflightRefusal",
                serde_json::json!("impact_snapshot_stale"),
            ),
        ] {
            let mut changed = native.clone();
            changed[key] = bad;
            assert!(
                !confirmed_paired_validation_failure(&changed, Some(1)),
                "{key}"
            );
        }
    }

    #[test]
    fn unavailable_final_reap_is_bounded_and_retains_no_replay_evidence() {
        let start = Instant::now();
        let mut polls = 0;
        let status = poll_gate_reap(Duration::from_millis(25), || {
            polls += 1;
            if polls == 1 {
                Err(io::Error::from(io::ErrorKind::Interrupted))
            } else {
                Ok(None)
            }
        })
        .expect("synthetic observation");
        assert!(status.is_none());
        assert!(polls >= 2);
        assert!(start.elapsed() < Duration::from_secs(1));
        let record_json = serde_json::json!({"schemaVersion":1,"gateId":"gate","spawned":true,"captureComplete":true,"cleanupUncertain":false});
        let record = || NativeStopRecord::from_json(&record_json);
        assert!(native_gate_stop_unconfirmed!(
            exact_native_eq,
            status,
            Some(record()),
            "gate"
        ));
        assert!(native_gate_stop_unconfirmed!(
            exact_native_eq,
            Some(()),
            None::<NativeStopRecord<'_>>,
            "gate"
        ));
        assert!(!native_gate_stop_unconfirmed!(
            exact_native_eq,
            Some(()),
            Some(record()),
            "gate"
        ));
        assert!(native_gate_stop_unconfirmed!(
            exact_native_eq,
            Some(()),
            Some(record()),
            "different-gate"
        ));
        assert_eq!(
            gate_reap_wait_budget!(Duration::ZERO, Duration::ZERO, Duration::from_millis(20)),
            None
        );
        assert_eq!(
            gate_reap_wait_budget!(
                Duration::from_millis(1),
                Duration::ZERO,
                Duration::from_millis(20)
            ),
            Some(Duration::from_millis(1))
        );
        assert_eq!(
            gate_reap_wait_budget!(
                Duration::from_secs(1),
                Duration::ZERO,
                Duration::from_millis(20)
            ),
            Some(Duration::from_millis(20))
        );

        gate_stop_rule::assert_bound_cleanup_record_cases();

        let fixture = tempfile::tempdir().expect("private evidence fixture");
        let capture = fixture.path().join("capture");
        fs::create_dir(&capture).unwrap();
        let result = capture.join("native-result.json");
        let log = fixture.path().join("executor.stderr");
        fs::write(&result, b"partial result").unwrap();
        fs::write(&log, b"previous stop unknown").unwrap();
        let diagnostic = retained_gate_stop_diagnostic(&capture, &log);
        assert!(diagnostic.contains("do not replay"));
        assert!(diagnostic.contains(&*capture.to_string_lossy()));
        assert!(diagnostic.contains(&*log.to_string_lossy()));
        assert_eq!(fs::read(result).unwrap(), b"partial result");
        assert_eq!(fs::read(log).unwrap(), b"previous stop unknown");
    }

    #[test]
    fn local_gate_wrapper_never_uses_blocking_final_wait() {
        let source = include_str!("local_repository_gates.rs");
        let node = source
            .split_once("fn execute_gate_node(")
            .unwrap()
            .1
            .split_once("fn apply_execution_result(")
            .unwrap()
            .0;
        assert!(!node.contains(&["child", ".wait()"].concat()));
    }

    #[test]
    fn prerequisite_observation_evidence() {
        let manifest: GateManifest = serde_json::from_str(include_str!(
            "../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let gates = manifest.gates.iter().map(|g| (g.id.as_str(), g)).collect();
        let done = [("ci_repository_prechecks".into(), json!({"state":"failed"}))].into();
        let seen = observe_prerequisites(&gates, &done, Ok(()));
        assert_eq!(seen[0]["prerequisiteState"], "failed");
        assert_eq!(seen[5]["reason"], "prerequisite_result_absent");
        let unbound = observe_prerequisites(&gates, &done, Err("phase_run"));
        assert_eq!(unbound[0]["prerequisiteState"], "unknown");
    }
}

#[cfg(test)]
#[test]
fn local_report_paths_do_not_use_unbounded_child_input_or_wait() {
    let source = include_str!("local_repository_gates.rs");
    let report_paths = source
        .split_once("fn run_report_writer(")
        .unwrap()
        .1
        .split_once("fn write_summary(")
        .unwrap()
        .0;
    assert!(!report_paths.contains(&[".wait", "_with_output()"].concat()));
    assert!(!report_paths.contains(&[".stdin(", "Stdio::piped())"].concat()));
}

#[cfg(test)]
mod admitted_phase_tests;
