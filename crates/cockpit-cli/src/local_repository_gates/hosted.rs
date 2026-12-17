#[cfg(target_os = "linux")]
use super::resolve_target_output;
#[cfg(windows)]
use super::resolve_windows_hosted_output as resolve_target_output;
use super::{Execution, GateExecution, Prepared, execute, resolve_repo_file};
use crate::native_governance_integrity;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use cockpit_verification::gate_plan::{
    GateDefinition, GatePlan, RUNTIME_SHADOW_GATE_ID, full_gate_inventory,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod diagnostic_schedule;
#[cfg(target_os = "linux")]
mod ordinary_main;
#[cfg(target_os = "linux")]
mod ordinary_offline_inputs;
#[cfg(target_os = "linux")]
pub(crate) mod ordinary_owner;
#[cfg(target_os = "linux")]
mod ordinary_parent;
#[cfg(target_os = "linux")]
pub(crate) mod ordinary_step_clock;
#[cfg(target_os = "linux")]
pub(crate) mod release_tests_source;
#[cfg(target_os = "linux")]
mod session;
#[cfg(windows)]
mod windows_session;
#[cfg(windows)]
use windows_session as session;

pub(super) fn interrupted() -> bool {
    #[cfg(target_os = "linux")]
    {
        cockpit_verification::composition::OwnerInterruptionGuard::received_signal().is_some()
    }
    #[cfg(windows)]
    {
        session::interrupted()
    }
}

const VERIFICATION_NODE_TIMEOUT: Duration =
    Duration::from_secs(cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS);

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

#[derive(Parser)]
#[command(name = "ai-cockpit __repository-gate-execute --hosted-session")]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    route_receipt: PathBuf,
    #[arg(long)]
    report: PathBuf,
    #[arg(long)]
    contract_gate_report: Option<PathBuf>,
    #[arg(long)]
    release_plan: Option<PathBuf>,
    #[command(flatten)]
    shadow: ShadowPolicy,
}

#[derive(clap::Args)]
struct ShadowPolicy {
    #[arg(long, requires = "runtime_shadow_policy_sha256")]
    runtime_shadow_policy_bin: Option<PathBuf>,
    #[arg(long, requires = "runtime_shadow_policy_bin")]
    runtime_shadow_policy_sha256: Option<String>,
}

pub(super) struct HostedExecution {
    shadow: ShadowPolicy,
    verification: Option<HostedVerification>,
    contract_report: Option<PathBuf>,
    release_plan: Option<PathBuf>,
}

struct HostedVerification {
    repository: PathBuf,
    orchestration: PathBuf,
}

impl HostedVerification {
    fn configured(repository: &Path, route: &GatePlan) -> Result<Option<Self>> {
        Self::from_environment(repository, route, |name| std::env::var_os(name))
    }

    fn from_environment(
        repository: &Path,
        route: &GatePlan,
        get: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Option<Self>> {
        let nonempty = |name| get(name).filter(|value| !value.is_empty());
        let orchestration = nonempty("AI_COCKPIT_VERIFICATION_ORCHESTRATION");
        let receipt = nonempty("AI_COCKPIT_VERIFICATION_RECEIPT");
        if orchestration.is_none() && receipt.is_none() {
            return Ok(None);
        }
        let execution_repository = nonempty("AI_COCKPIT_VERIFICATION_REPOSITORY")
            .context("hosted route validation requires its verification repository")?;
        let orchestration =
            orchestration.context("hosted route validation requires its orchestration binding")?;
        ensure!(
            receipt.is_some(),
            "hosted route validation requires its receipt binding"
        );
        ensure!(
            matches!(route.stage.as_str(), "pull_request" | "merge")
                && route
                    .contract_path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(".ai/work-items/active/")),
            "same-job verification requires an active hosted Contract route"
        );
        Ok(Some(Self {
            repository: PathBuf::from(execution_repository),
            orchestration: repository.join(orchestration),
        }))
    }
}

pub(crate) fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    #[cfg(target_os = "linux")]
    let arguments = {
        let mut arguments = arguments.into_iter().peekable();
        if arguments.peek().is_none() {
            return ordinary_main::run_stdio();
        }
        arguments
    };
    let arguments = std::iter::once(OsString::from("__repository-gate-execute")).chain(arguments);
    match Options::try_parse_from(arguments)
        .map_err(anyhow::Error::from)
        .and_then(run_route)
    {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn run_route(options: Options) -> Result<i32> {
    let _owner = session::enter()?;
    let repository = options
        .repo
        .canonicalize()
        .context("resolve hosted repository")?;
    ensure!(repository.is_dir(), "hosted repository is not a directory");
    #[cfg(target_os = "linux")]
    let original_ordinary_cutoff =
        if options.contract_gate_report.is_none() && options.release_plan.is_none() {
            ordinary_step_clock::receive(&repository)?
        } else {
            None
        };
    let report = resolve_target_output(&repository, &options.report)?;
    #[cfg(windows)]
    let _output_directories = super::pin_windows_hosted_output(&repository, &report)?;
    let prepared = match prepare(&repository, &report, options) {
        Ok(prepared) => prepared,
        Err(error) => {
            return preflight_failure(
                &report,
                &Value::Null,
                "gate_runner_preflight_failed",
                &error,
            );
        }
    };
    if let Some(code) = check_source_policy(&prepared)? {
        return Ok(code);
    }
    #[cfg(target_os = "linux")]
    let mut prepared = prepared;
    #[cfg(target_os = "linux")]
    if let Err(error) = plan_ordinary_preflight(&mut prepared, original_ordinary_cutoff) {
        return preflight_failure(
            &report,
            &prepared.route_binding,
            "gate_runner_preflight_failed",
            &error,
        );
    }
    #[cfg(target_os = "linux")]
    if let Some(cutoff) = original_ordinary_cutoff
        && let Some(result) = ordinary_parent::stage_and_run_admitted(&prepared, cutoff)?
    {
        return Ok(if result["state"] == "passed" { 0 } else { 1 });
    }
    let (result, interrupted) = execute(&prepared)?;
    Ok(if interrupted {
        130
    } else if result["state"] == "passed" {
        0
    } else {
        1
    })
}

#[cfg(target_os = "linux")]
fn plan_ordinary_preflight(prepared: &mut Prepared, deadline: Option<Instant>) -> Result<()> {
    if !cockpit_verification::incremental_impact::supports_hosted_impact_stage(
        &prepared.route.stage,
    ) || prepared.route.contract_path.is_some()
        || prepared.route.contract_digest.is_some()
    {
        return Ok(());
    }
    let provider_checkout = std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var_os("GITHUB_WORKSPACE").is_some_and(|workspace| {
            super::hosted_optional_impact::workspace_matches(
                &prepared.repository,
                Path::new(&workspace),
            )
        });
    if !super::impact_handoff_rule::requires_bound_hosted_candidate_plan!(
        deadline.is_some(),
        provider_checkout
    ) {
        return Ok(());
    }
    let observed = verified_hosted_impact_until(prepared, deadline);
    let plan = || -> Result<()> {
        if let Ok(impact) = &observed
            && impact["observation"]["state"] == "confirmed"
        {
            let base = impact["observation"]["baseRevision"]
                .as_str()
                .context("confirmed tested-source impact has no exact base")?;
            let tested = impact["testedRevision"]
                .as_str()
                .context("confirmed tested-source impact has no tested revision")?;
            ensure!(
                crate::repository_precheck::hosted_candidate_static_plan(
                    &prepared.repository,
                    base,
                    tested
                )? == 0,
                "ordinary tested-source static plan did not complete"
            );
        } else {
            crate::repository_precheck::validate_static_plan_root(&prepared.repository)?;
            println!(
                "ordinary pre-CI plan (not evidence): {}",
                json!({
                    "selection": "full_fallback",
                    "reason": "tested_impact_unconfirmed",
                    "selectorValidation": "pending_native",
                    "coverageClaimed": false
                })
            );
        }
        Ok(())
    };
    if let Some(deadline) = deadline {
        cockpit_git::with_observation_deadline(deadline, plan)?;
        ensure!(
            Instant::now() < deadline,
            "ordinary static plan exhausted inherited step cutoff"
        );
    } else {
        plan()?;
    }
    prepared.initial_hosted_impact = Some(observed);
    Ok(())
}

fn source_policy_head(repository: &Path, route: &GatePlan) -> Result<String> {
    if route.stage != "pull_request" {
        return Ok(route.head_revision.clone());
    }
    let checkout = super::git_output(repository, &["--no-replace-objects", "rev-parse", "HEAD"])
        .context("resolve hosted checkout for source policy")?;
    if checkout == route.head_revision {
        return Ok(checkout);
    }
    super::source_policy_revision::verify_tested_merge(
        repository,
        &checkout,
        &route.base_revision,
        &route.head_revision,
    )?;
    Ok(checkout)
}

fn source_policy_command(
    runtime: &Path,
    repository: &Path,
    base: &str,
    head: &str,
    require_green_file_sizes: bool,
) -> Command {
    let mut command = Command::new(runtime);
    command
        .arg("__first-party-script-policy")
        .arg("--repo")
        .arg(repository)
        .args(["--base", base, "--head", head])
        .current_dir(repository)
        .stdin(Stdio::null());
    if require_green_file_sizes {
        command.arg("--require-green-file-sizes");
    }
    command
}

fn check_source_policy(prepared: &Prepared) -> Result<Option<i32>> {
    let policy_head = match source_policy_head(&prepared.repository, &prepared.route) {
        Ok(head) => head,
        Err(error) => {
            return preflight_failure(
                &prepared.report_path,
                &prepared.route_binding,
                "rust_only_source_policy_revision_mismatch",
                &error,
            )
            .map(Some);
        }
    };
    let comparison_base = if prepared.route.stage == "release" {
        &prepared.route.head_revision
    } else {
        &prepared.route.base_revision
    };
    let mut command = source_policy_command(
        &prepared.binary,
        &prepared.repository,
        comparison_base,
        &policy_head,
        prepared.route.stage == "release",
    );
    let policy = session::capture(&mut command, Some(VERIFICATION_NODE_TIMEOUT));
    let (code, error) = match policy {
        Ok((output, None)) if output.status.success() => {
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            return Ok(None);
        }
        Ok((output, None))
            if output.status.code()
                == Some(crate::first_party_script_policy::SOURCE_BUDGET_EXIT) =>
        {
            (
                "source_file_budget_exceeded",
                command_error(&output, "Core source file budget exceeded"),
            )
        }
        Ok((output, None)) => (
            "rust_only_source_policy_failed",
            command_error(&output, "Rust-only source policy failed"),
        ),
        Ok((_, Some(_))) => (
            "rust_only_source_policy_unavailable",
            anyhow::anyhow!("Rust-only source policy did not complete"),
        ),
        Err(error) => ("rust_only_source_policy_unavailable", error),
    };
    preflight_failure(&prepared.report_path, &prepared.route_binding, code, &error).map(Some)
}

fn prepare(repository: &Path, report: &Path, options: Options) -> Result<Prepared> {
    prepare_until(repository, report, options, None)
}

fn prepare_until(
    repository: &Path,
    report: &Path,
    options: Options,
    deadline: Option<Instant>,
) -> Result<Prepared> {
    let manifest_path = resolve_repo_file(repository, &options.manifest, "gate manifest")?;
    ensure!(
        manifest_path == repository.join(MANIFEST),
        "hosted routes require the registered repository gate manifest"
    );
    let manifest_bytes = fs::read(&manifest_path).context("read registered gate manifest")?;
    let manifest = crate::repository_gate_inventory::parse_manifest(&manifest_bytes)?;
    crate::first_party_script_policy::reject_retired_gate_entries(&manifest)?;
    #[cfg(windows)]
    crate::repository_gate_inventory::validate_hosted_registration(&manifest)?;
    let (registered_ids, registered_order) = full_gate_inventory(&manifest)?;
    let route_path = resolve_repo_file(repository, &options.route_receipt, "gate route receipt")?;
    let route: GatePlan = super::read_json_regular(&route_path, "gate route receipt")?;
    validate_route_scope(&route, options.contract_gate_report.as_deref())?;
    if route.stage == "release" {
        ensure!(
            route.required_gate_ids == registered_ids && route.execution_order == registered_order,
            "hosted release must execute every registered gate in canonical order"
        );
    }
    ensure!(
        options.release_plan.is_none() || route.stage == "release",
        "selected release plan requires a hosted release route"
    );
    let release_plan = options
        .release_plan
        .as_deref()
        .map(|path| resolve_repo_file(repository, path, "selected release plan"))
        .transpose()?;
    let verification = HostedVerification::configured(repository, &route)?;
    let binary = std::env::current_exe().context("resolve hosted gate Runtime")?;
    let mut route_command = gate_plan_command(
        &binary,
        repository,
        &manifest_path,
        &route_path,
        verification.as_ref(),
    );
    route_command.current_dir(repository).stdin(Stdio::null());
    #[cfg(target_os = "linux")]
    let (output, stop) = session::capture_until(
        &mut route_command,
        Some(VERIFICATION_NODE_TIMEOUT),
        deadline,
    )?;
    #[cfg(windows)]
    let (output, stop) = {
        let _ = deadline;
        session::capture(&mut route_command, Some(VERIFICATION_NODE_TIMEOUT))?
    };
    require_completed_capture(stop, "hosted route validation")?;
    if !output.status.success() {
        return Err(command_error(&output, "hosted route validation failed"));
    }
    let manifest_digest = format!("sha256:{}", hex::encode(Sha256::digest(&manifest_bytes)));
    validate_hosted_route_response(&route, &manifest_digest, &output.stdout)?;
    let selects_workspace_packages = route
        .required_gate_ids
        .iter()
        .any(|id| id == "workspace_package_tests")
        && manifest.gates.iter().any(|gate| {
            gate.id == "workspace_package_tests"
                && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND
        });
    if selects_workspace_packages
        && (verification.is_some() || std::env::var_os("AI_COCKPIT_RUNTIME_BIN").is_some())
    {
        require_hosted_runtime(&binary)?;
    }
    let mut route_binding = super::base_route_binding(&route);
    #[cfg(unix)]
    if let Some(binding) = release_plan
        .as_deref()
        .and_then(|path| release_report_diagnostics::bind(path, &route))
    {
        route_binding["releaseDiagnosticBinding"] = binding;
    }

    if let Some(path) = options.contract_gate_report.as_deref() {
        let (state, digest) = validate_contract_report(&binary, repository, &route_path, path)?;
        ensure!(
            super::read_json_regular::<GatePlan>(&route_path, "gate route receipt")? == route,
            "hosted route changed during Contract gate report validation"
        );
        route_binding["contractGateReportDigest"] = digest;
        route_binding["contractGateState"] = state;
    }
    Ok(Prepared {
        repository: repository.to_path_buf(),
        manifest_path,
        manifest_bytes,
        manifest,
        route_path,
        execution_order: route.execution_order.clone(),
        route,
        development: None,
        route_binding,
        report_path: report.to_path_buf(),
        artifact_root: report
            .parent()
            .context("hosted report has no parent")?
            .to_path_buf(),
        binary,
        #[cfg(target_os = "linux")]
        initial_hosted_impact: None,
        execution: Execution::Hosted(HostedExecution {
            shadow: options.shadow,
            verification,
            contract_report: options.contract_gate_report,
            release_plan,
        }),
    })
}

fn validate_hosted_route_response(
    route: &GatePlan,
    manifest_digest: &str,
    response: &[u8],
) -> Result<()> {
    let validated: GatePlan =
        serde_json::from_slice(response).context("parse validated hosted route")?;
    ensure!(
        validated == *route && route.manifest_digest == manifest_digest,
        "verified hosted route or manifest changed before execution"
    );
    Ok(())
}

fn gate_plan_command(
    binary: &Path,
    repository: &Path,
    manifest: &Path,
    route: &Path,
    verification: Option<&HostedVerification>,
) -> Command {
    let mut command = Command::new(binary);
    command
        .arg("gate-plan")
        .arg("--repo")
        .arg(repository)
        .arg("--manifest")
        .arg(manifest)
        .arg("--receipt")
        .arg(route)
        .arg("--validate-receipt")
        .env_remove("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN");
    if let Some(verification) = verification {
        command
            .arg("--hosted-verification-repository")
            .arg(&verification.repository)
            .arg("--hosted-verification-orchestration")
            .arg(&verification.orchestration);
    }
    command
}

fn validate_route_scope(route: &GatePlan, contract_report: Option<&Path>) -> Result<()> {
    let bound = route.contract_path.is_some();
    #[cfg(windows)]
    ensure!(
        route.stage == "pull_request" && !bound,
        "Windows hosted gates require an ordinary unbound pull request"
    );
    ensure!(
        bound == route.contract_digest.is_some(),
        "hosted route has incomplete Contract identity"
    );
    match route.stage.as_str() {
        "pull_request" | "merge" | "release" => {}
        _ => anyhow::bail!("unsupported hosted repository gate route stage"),
    }
    ensure!(
        bound == contract_report.is_some(),
        "hosted Contract binding requires its matching Contract gate report"
    );
    Ok(())
}

fn validate_contract_report(
    binary: &Path,
    repository: &Path,
    route_path: &Path,
    report: &Path,
) -> Result<(Value, Value)> {
    let report = resolve_repo_file(repository, report, "Contract gate report")?;
    let (output, stop) = session::capture(
        Command::new(binary)
            .arg("gate-report")
            .arg("--repo")
            .arg(repository)
            .arg("--report")
            .arg(report)
            .arg("--route-receipt")
            .arg(route_path)
            .env("AI_COCKPIT_RETURN_CONTRACT_GATE_REPORT_DIGEST", "1")
            .current_dir(repository)
            .stdin(Stdio::null()),
        Some(VERIFICATION_NODE_TIMEOUT),
    )?;
    require_completed_capture(stop, "hosted Contract gate report validation")?;
    if !output.status.success() {
        return Err(command_error(
            &output,
            "hosted Contract gate report validation failed",
        ));
    }
    let envelope: Value = serde_json::from_slice(&output.stdout)
        .context("parse validated Contract gate report binding")?;
    let digest = envelope["reportFileDigest"]
        .as_str()
        .context("validated Contract gate report has no file digest")?;
    let state = envelope["report"]["state"]
        .as_str()
        .context("validated Contract gate report has no state")?;
    ensure!(
        digest
            .strip_prefix("sha256:")
            .is_some_and(|hash| hash.len() == 64
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())),
        "validated Contract gate report file digest is invalid"
    );
    Ok((json!(state), json!(digest)))
}

pub(super) fn execute_gate(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
) -> Result<GateExecution> {
    super::with_hosted_gate_timing(&gate.id, stderr_gate_timing, || {
        execute_registered_gate(prepared, gate, execution, None, None, None)
    })
}

#[cfg(target_os = "linux")]
pub(super) fn execute_admitted_gate(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
    deadline: Instant,
    phase_report: Option<&Path>,
) -> Result<GateExecution> {
    ensure!(
        execution.release_plan.is_none()
            && execution.verification.is_none()
            && execution.contract_report.is_none()
            && prepared.route.contract_path.is_none()
            && cockpit_verification::incremental_impact::supports_hosted_impact_stage(
                &prepared.route.stage
            ),
        "admitted deadline requires ordinary hosted execution"
    );
    ensure!(
        phase_report.is_some()
            == (gate.id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID
                && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND),
        "admitted workspace coverage requires private output custody"
    );
    super::with_hosted_gate_timing(&gate.id, stderr_gate_timing, || {
        execute_registered_gate(
            prepared,
            gate,
            execution,
            None,
            Some(deadline),
            phase_report,
        )
    })
}

fn stderr_gate_timing(line: &str) {
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "{line}").and_then(|()| stderr.flush());
}

fn require_completed_capture(stop: Option<session::Stop>, label: &str) -> Result<()> {
    match stop {
        None => Ok(()),
        Some(session::Stop::Interrupted) => anyhow::bail!("{label} interrupted"),
        Some(session::Stop::TimedOut) => {
            anyhow::bail!(
                "{label} exceeded {} seconds",
                VERIFICATION_NODE_TIMEOUT.as_secs()
            )
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, PartialEq)]
pub(super) struct VerifiedHostedImpact(Value);

#[cfg(target_os = "linux")]
impl std::ops::Deref for VerifiedHostedImpact {
    type Target = Value;

    fn deref(&self) -> &Value {
        &self.0
    }
}

#[cfg(target_os = "linux")]
pub(super) fn verified_hosted_impact(prepared: &Prepared) -> Result<VerifiedHostedImpact> {
    verified_hosted_impact_until(prepared, None)
}

#[cfg(target_os = "linux")]
pub(super) fn verified_hosted_impact_until(
    prepared: &Prepared,
    deadline: Option<Instant>,
) -> Result<VerifiedHostedImpact> {
    use super::hosted_optional_impact::{copy_verified_image, route_matches, workspace_matches};

    if !cockpit_verification::incremental_impact::supports_hosted_impact_stage(
        &prepared.route.stage,
    ) || prepared.route.contract_path.is_some()
    {
        anyhow::bail!("hosted route requires full impact verification");
    }
    ensure!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"),
        "tested impact not attached to hosted quality"
    );
    let workspace =
        PathBuf::from(std::env::var_os("GITHUB_WORKSPACE").context("runner workspace missing")?);
    ensure!(
        workspace_matches(&prepared.repository, &workspace),
        "tested impact does not belong to the executing checkout"
    );
    let runner = PathBuf::from(std::env::var_os("RUNNER_TEMP").context("runner temp missing")?)
        .canonicalize()?;
    let expected = runner.join("ci-quality-tools/debug/cockpit-ci-revision-binding");
    let binary = PathBuf::from(
        std::env::var_os("CI_QUALITY_REVISION_BINDER").context("quality binder missing")?,
    );
    ensure!(
        binary.canonicalize()? == expected
            && fs::symlink_metadata(&expected)?.file_type().is_file(),
        "unexpected quality binder identity"
    );
    use rustix::fs::{
        MemfdFlags, Mode, SealFlags, fchmod, fcntl_add_seals, fcntl_get_seals, memfd_create,
    };
    use std::os::fd::AsRawFd;
    let expected_digest = std::env::var("CI_TESTED_IMPACT_BINDER_SHA256")
        .context("trusted tested-impact binder checksum missing")?;
    let mut image = fs::File::from(memfd_create(
        c"cockpit-ci-tested-impact-verifier",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING | MemfdFlags::EXEC,
    )?);
    ensure!(
        copy_verified_image(&expected, &expected_digest, &mut image)?,
        "trusted tested-impact binder bytes changed"
    );
    fchmod(&image, Mode::RUSR | Mode::XUSR)?;
    let required_seals =
        SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::EXEC | SealFlags::SEAL;
    fcntl_add_seals(&image, required_seals)?;
    ensure!(
        fcntl_get_seals(&image)?.contains(required_seals),
        "trusted tested-impact executable sealing is unavailable"
    );
    let program = PathBuf::from(format!("/proc/self/fd/{}", image.as_raw_fd()));
    let mut command = Command::new(program);
    command
        .current_dir(&prepared.repository)
        .arg("--verify-tested-impact")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_AUDIT")
        .stdin(Stdio::null());
    let captured = session::capture_until(&mut command, Some(VERIFICATION_NODE_TIMEOUT), deadline);
    drop(image);
    let (output, stop) = captured?;
    require_completed_capture(stop, "verify hosted tested-source impact")?;
    ensure!(output.status.success(), "tested-source impact unavailable");
    let receipt: Value = serde_json::from_slice(&output.stdout)?;
    ensure!(
        receipt["testedRevision"].as_str() == std::env::var("GITHUB_SHA").ok().as_deref()
            && receipt["testedRevision"]
                == source_policy_head(&prepared.repository, &prepared.route)?
            && workspace_matches(&prepared.repository, &workspace)
            && route_matches(&prepared.route, &receipt),
        "tested-source impact does not match the executing checkout and route"
    );
    Ok(VerifiedHostedImpact(receipt))
}

#[cfg(target_os = "linux")]
pub(super) fn optional_impact(
    prepared: &Prepared,
    gate: &GateDefinition,
    verified: Option<&Result<VerifiedHostedImpact>>,
    hci: Option<&cockpit_verification::incremental_impact::HostedHciImpact>,
) -> Option<Value> {
    use super::hosted_optional_impact::{confirmed_unaffected_cognitive, optional_cognitive_gate};

    if let Some(witness) = cockpit_verification::incremental_impact::unchanged_hci_witness(
        hci,
        &gate.id,
        cockpit_verification::incremental_impact::supports_hosted_impact_stage(
            &prepared.route.stage,
        ),
    ) {
        return Some(witness.clone());
    }
    if !optional_cognitive_gate(&prepared.manifest, gate) {
        return None;
    }
    match verified? {
        Ok(receipt)
            if confirmed_unaffected_cognitive(
                &prepared.manifest,
                gate,
                &prepared.route,
                receipt,
            ) =>
        {
            Some(
                json!({"state":"confirmed_unaffected","receiptDigest":receipt["receiptDigest"],
                "testedRevision":receipt["testedRevision"],"testedTree":receipt["testedTree"]}),
            )
        }
        Ok(receipt) if receipt["observation"]["state"] == "confirmed" => {
            Some(json!({"state":"confirmed_run", "receiptDigest":receipt["receiptDigest"]}))
        }
        Ok(receipt) => {
            Some(json!({"state":"full_fallback","reason":receipt["observation"]["reason"]}))
        }
        Err(_) => Some(json!({"state":"full_fallback","reason":"tested_impact_unavailable"})),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn execute_workspace_subset(
    prepared: &Prepared,
    gate: &GateDefinition,
    metadata: &[u8],
    selected: &Value,
    all: &Value,
    tested: &Value,
) -> Result<GateExecution> {
    let Execution::Hosted(execution) = &prepared.execution else {
        anyhow::bail!("workspace source impact requires the exact hosted Runtime");
    };
    ensure!(
        gate.id == "workspace_package_tests"
            && gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND
            && execution.verification.is_none()
            && prepared.route.contract_path.is_none()
            && cockpit_verification::incremental_impact::supports_hosted_impact_stage(
                &prepared.route.stage
            ),
        "workspace source impact requires the ordinary non-Release workspace gate"
    );
    let mut inventory = tempfile::NamedTempFile::new()?;
    inventory.write_all(metadata)?;
    let result = super::with_hosted_gate_timing(&gate.id, stderr_gate_timing, || {
        execute_registered_gate(
            prepared,
            gate,
            execution,
            Some(inventory.path()),
            None,
            None,
        )
    })?;
    if result.exit_code == Some(0)
        && !result.timed_out
        && !result.interrupted
        && !result.cleanup_uncertain
    {
        let coverage = resolve_repo_file(
            &prepared.repository,
            Path::new("target/workspace-package-coverage.json"),
            "workspace package coverage",
        )?;
        let mut report =
            super::read_json_regular::<Value>(&coverage, "workspace package coverage")?;
        ensure!(
            report["schemaVersion"] == 1
                && report["state"] == "passed"
                && report["complete"] == false
                && report["coverage"] == "development_partial"
                && &report["planned"] == selected
                && &report["executed"] == selected
                && report["executedByHostedRuntime"] == json!([]),
            "the executed workspace packages do not match the independently verified source scope"
        );
        report["testedImpact"] = tested.clone();
        report["allWorkspacePackages"] = all.clone();
        super::write_json_atomically(&coverage, &report)?;
    }
    Ok(result)
}

fn execute_registered_gate(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
    workspace_metadata: Option<&Path>,
    deadline: Option<Instant>,
    phase_report: Option<&Path>,
) -> Result<GateExecution> {
    use crate::native_gate_execution::mixed_governance_paired_gate as paired;
    if let Some(profile) = paired::selected(&gate.id, &gate.command)? {
        let capture_root = prepared.repository.join("target");
        fs::create_dir_all(&capture_root)?;
        ensure!(
            capture_root.canonicalize()? == capture_root,
            "paired hosted capture must remain source-local"
        );
        let capture = tempfile::Builder::new()
            .prefix(".native-paired-hosted-")
            .tempdir_in(capture_root)?;
        let receipt = match paired::run_until(
            profile,
            &prepared.repository,
            capture.path(),
            VERIFICATION_NODE_TIMEOUT,
            deadline,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                if let Some(stop) = error.downcast_ref::<paired::PhaseStop>() {
                    if stop.cleanup_uncertain {
                        let _retained_capture = capture.keep();
                    }
                    return Ok(GateExecution {
                        exit_code: Some(if stop.interrupted { 130 } else { 124 }),
                        timed_out: stop.timed_out,
                        cleanup_uncertain: stop.cleanup_uncertain,
                        interrupted: stop.interrupted,
                        stdout: String::new(),
                        stderr: format!("{error:#}"),
                    });
                }
                return Err(error);
            }
        };
        let (stdout, stderr) = paired::checked_output(&receipt, capture.path(), profile.id())?;
        return Ok(GateExecution {
            exit_code: Some(0),
            timed_out: false,
            cleanup_uncertain: false,
            interrupted: false,
            stdout,
            stderr,
        });
    }
    let capture_gate = |mut command: Command| {
        configure_registered_test_environment(&mut command, gate)?;
        append_registered_retirement_base(&mut command, gate, &prepared.route.base_revision)?;
        let workspace_gate = crate::workspace_package_runner::scope_hosted_gate_schedule(
            &mut command,
            &gate.id,
            &gate.command,
        );
        if gate.id == cockpit_verification::gate_plan::INTERFACE_REFERENCE_GENERATION_GATE_ID {
            command.env(
                cockpit_cli::INTERFACE_REFERENCE_BINARY_ENV,
                &prepared.binary,
            );
        }
        let timeout = (!workspace_gate).then_some(VERIFICATION_NODE_TIMEOUT);
        let command = command
            .current_dir(&prepared.repository)
            .env("AI_COCKPIT_GATE_ID", &gate.id)
            .env(
                "AI_COCKPIT_GATE_MANIFEST_DIGEST",
                &prepared.route.manifest_digest,
            )
            .env(
                "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
                &prepared.route.receipt_digest,
            )
            .env("AI_COCKPIT_GATE_STAGE", &prepared.route.stage)
            .env("AI_COCKPIT_WARNING_RUNNER_BIN", &prepared.binary);
        capture_registered_child(command, timeout, deadline)
    };
    let github_event = std::env::var("GITHUB_EVENT_NAME");
    let registered_github_route = std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && matches!(
            (prepared.route.stage.as_str(), github_event.as_deref()),
            ("pull_request", Ok("pull_request")) | ("merge", Ok("push")) | ("release", _)
        );
    let governance = native_governance_integrity::is_registered_gate(&gate.id, &gate.command);
    let bound_release = prepared.route.stage == "release" && execution.release_plan.is_some();
    let capture = if governance
        && (bound_release
            || (registered_github_route
                && native_governance_integrity::unattached_scope(&prepared.repository).is_none()))
    {
        let mut native = Command::new(&prepared.binary);
        native
            .args(native_governance_integrity::registered_arguments(
                native_governance_integrity::Scope::HostedOrdinary,
            ))
            .arg("--route-receipt")
            .arg(&prepared.route_path);
        if let Some(plan) = &execution.release_plan {
            native.arg("--release-plan").arg(plan);
        }
        if let Some(report) = execution.contract_report.as_deref() {
            let digest = prepared.route_binding["contractGateReportDigest"]
                .as_str()
                .context("hosted governance requires the validated Contract report digest")?;
            native
                .arg("--contract-gate-report")
                .arg(report)
                .env("AI_COCKPIT_GOVERNANCE_CONTRACT_REPORT_DIGEST", digest);
        }
        capture_gate(native)
    } else {
        let mut command = registered_command(prepared, gate, execution, phase_report)?;
        if let Some(metadata) = workspace_metadata {
            command.arg("--metadata").arg(metadata);
        }
        capture_gate(command)
    };
    observe_registered_child_terminal(&gate.id, capture, deadline)
}

fn append_registered_retirement_base(
    command: &mut Command,
    gate: &GateDefinition,
    base_revision: &str,
) -> Result<()> {
    if gate.id == cockpit_verification::retirement_policy::GATE_ID {
        ensure!(
            gate.command.iter().map(String::as_str).eq(
                cockpit_verification::retirement_policy::GATE_COMMAND
                    .iter()
                    .copied()
            ),
            "retirement gate command differs from its registered authority"
        );
        command.arg("--base").arg(base_revision);
    }
    Ok(())
}

fn configure_registered_test_environment(
    command: &mut Command,
    gate: &GateDefinition,
) -> Result<()> {
    command.envs(
        crate::native_gate_execution::registered_test_environment::for_cargo_tests(&gate.command)?,
    );
    command.envs(
        crate::native_gate_execution::registered_test_environment::rule_publication_capture(
            &gate.id,
            &gate.command,
        ),
    );
    Ok(())
}

fn capture_registered_child(
    command: &mut Command,
    timeout: Option<Duration>,
    deadline: Option<Instant>,
) -> Result<(Output, Option<session::Stop>)> {
    #[cfg(target_os = "linux")]
    return session::capture_until(command, timeout, deadline);
    #[cfg(windows)]
    {
        let _ = deadline;
        session::capture(command, timeout)
    }
}

fn observe_registered_child_terminal(
    gate_id: &str,
    capture: Result<(Output, Option<session::Stop>)>,
    deadline: Option<Instant>,
) -> Result<GateExecution> {
    let interrupted = interrupted();
    let (output, stop) = match capture {
        Ok(captured) => captured,
        Err(error) if interrupted => {
            return Ok(GateExecution {
                exit_code: None,
                timed_out: false,
                cleanup_uncertain: false,
                interrupted: true,
                stdout: String::new(),
                stderr: format!("{error:#}"),
            });
        }
        Err(error) => return Err(error),
    };
    let interrupted = interrupted || matches!(stop, Some(session::Stop::Interrupted));
    let timed_out = matches!(stop, Some(session::Stop::TimedOut));
    let (stdout, stderr) = if interrupted {
        (String::new(), String::new())
    } else if timed_out {
        let headline = if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            format!("hosted gate {gate_id} exceeded the admitted phase deadline")
        } else {
            format!(
                "hosted gate {gate_id} exceeded {} seconds",
                VERIFICATION_NODE_TIMEOUT.as_secs()
            )
        };
        stderr_gate_timing(&headline);
        (
            String::from_utf8_lossy(&output.stdout).into_owned(),
            format!("{headline}\n{}", String::from_utf8_lossy(&output.stderr)),
        )
    } else {
        (
            String::from_utf8(output.stdout).context("hosted gate stdout is not UTF-8")?,
            String::from_utf8(output.stderr).context("hosted gate stderr is not UTF-8")?,
        )
    };
    Ok(GateExecution {
        exit_code: {
            let code = output.status.code();
            #[cfg(unix)]
            let code = code.or_else(|| output.status.signal().map(|signal| 128 + signal));
            code
        },
        timed_out,
        cleanup_uncertain: false,
        interrupted,
        stdout,
        stderr,
    })
}

fn workspace_package_command(runtime: &Path, repository: &Path, report: &Path) -> Command {
    let mut command = Command::new(runtime);
    command
        .arg("__workspace-package-tests")
        .arg("--repo")
        .arg(repository)
        .arg("--report")
        .arg(report);
    command
}

fn registered_command(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
    phase_report: Option<&Path>,
) -> Result<Command> {
    let shadow = &execution.shadow;
    let (program, args) = gate
        .command
        .split_first()
        .context("registered gate command is empty")?;
    if gate.id == RUNTIME_SHADOW_GATE_ID
        && let (Some(policy_bin), Some(policy_digest)) = (
            shadow.runtime_shadow_policy_bin.as_deref(),
            shadow.runtime_shadow_policy_sha256.as_deref(),
        )
    {
        let [binary, repository] = crate::repository_gate_inventory::shadow_command(
            &prepared.repository,
            &gate.command,
            policy_bin,
            policy_digest,
        )?;
        let mut command = Command::new(binary);
        command.arg(repository);
        return Ok(command);
    }
    let mut runtime = Command::new(&prepared.binary);
    if native_governance_integrity::is_registered_gate(&gate.id, &gate.command) {
        let scope = native_governance_integrity::local_scope(&prepared.repository)?;
        runtime.args(native_governance_integrity::registered_arguments(scope));
        return Ok(runtime);
    }
    match gate.id.as_str() {
        "workspace_package_tests"
            if gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND =>
        {
            if let Some(verification) = execution.verification.as_ref() {
                require_hosted_runtime(&prepared.binary)?;
                let mut command = gate_plan_command(
                    &prepared.binary,
                    &prepared.repository,
                    &prepared.manifest_path,
                    &prepared.route_path,
                    Some(verification),
                );
                command.arg("--run-hosted-workspace-packages");
                return Ok(command);
            }
            Ok(workspace_package_command(
                &prepared.binary,
                &prepared.repository,
                phase_report.unwrap_or_else(|| Path::new("target/workspace-package-coverage.json")),
            ))
        }
        "docs_parity_regression"
            if prepared.route.stage != "release"
                && gate.command
                    == [
                        "cargo",
                        "run",
                        "--locked",
                        "--offline",
                        "--quiet",
                        "-p",
                        "cockpit-cli",
                        "--bin",
                        "ai-cockpit",
                        "--",
                        "__parity-status-regression",
                    ] =>
        {
            runtime.arg("__parity-status-regression");
            Ok(runtime)
        }
        _ => {
            let mut command = Command::new(program);
            command.args(args);
            Ok(command)
        }
    }
}

fn require_hosted_runtime(binary: &Path) -> Result<()> {
    let configured = PathBuf::from(
        std::env::var_os("AI_COCKPIT_RUNTIME_BIN")
            .context("workspace package gate requires the configured hosted Runtime")?,
    );
    ensure!(
        fs::symlink_metadata(&configured).is_ok_and(|metadata| metadata.is_file())
            && configured.canonicalize()? == binary.canonicalize()?,
        "workspace package gate requires the same trusted hosted Runtime"
    );
    Ok(())
}

fn command_error(output: &Output, fallback: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "{}",
        command_diagnostic(&output.stderr, &output.stdout, fallback)
    )
}

fn command_diagnostic(stderr: &[u8], stdout: &[u8], fallback: &str) -> String {
    [stderr, stdout]
        .into_iter()
        .map(String::from_utf8_lossy)
        .find(|text| !text.trim().is_empty())
        .map_or_else(|| fallback.to_owned(), |text| text.trim().to_owned())
}

fn preflight_failure(
    report: &Path,
    route: &Value,
    code: &str,
    error: &anyhow::Error,
) -> Result<i32> {
    let interrupted = interrupted();
    let (state, code, remediation) = if interrupted {
        (
            "interrupted",
            "gate_interrupted",
            "rerun the gates after resolving the interruption",
        )
    } else if code == "source_file_budget_exceeded" {
        (
            "failed",
            code,
            "split the listed files by responsibility and recheck until green",
        )
    } else if code == "rust_only_source_policy_failed" {
        (
            "failed",
            code,
            "remove or migrate the new first-party Python or shell source, then regenerate the route",
        )
    } else if code == "rust_only_source_policy_unavailable" {
        (
            "failed",
            code,
            "restore the validated Rust gate-plan Runtime and rerun the route",
        )
    } else {
        (
            "failed",
            code,
            "repair the route, manifest, or bound evidence before rerunning",
        )
    };
    super::write_json_atomically(
        report,
        &json!({
            "failureMessage": format!("{error:#}"),
            "failurePhase": "preflight",
            "failureRoots": [{"code": code, "gateId": "preflight", "remediation": remediation, "stage": "preflight"}],
            "gates": [],
            "launchedGateIds": [],
            "route": route.as_object().cloned().unwrap_or_default(),
            "schemaVersion": 2,
            "state": state
        }),
    )?;
    eprintln!("{error:#}");
    Ok(if interrupted { 130 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use cockpit_verification::gate_plan::{GatePlanInput, plan_gate_route};
    use std::ffi::OsStr;

    fn ordinary_route_fixture() -> GatePlan {
        let manifest_bytes = include_bytes!("../../../../tests/ci/repository_gate_manifest.json");
        let manifest = crate::repository_gate_inventory::parse_manifest(manifest_bytes).unwrap();
        plan_gate_route(
            &manifest,
            &GatePlanInput {
                base_revision: "a".repeat(40),
                head_revision: "b".repeat(40),
                stage: "pull_request".into(),
                risk: "normal".into(),
                requested_profile: None,
                changed_paths: vec!["docs/readme.md".into()],
                manifest_digest: format!("sha256:{}", hex::encode(Sha256::digest(manifest_bytes))),
                contract_path: None,
                contract_digest: None,
                contract_risk: None,
            },
        )
        .unwrap()
    }

    #[test]
    fn hosted_gate_route_source_policy_binds_the_exact_tested_merge() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .current_dir(repo.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{:?}: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-qb", "main"]);
        git(&["commit", "--allow-empty", "-qm", "common"]);
        git(&["branch", "source"]);
        git(&["commit", "--allow-empty", "-qm", "base advanced"]);
        let base = git(&["rev-parse", "HEAD"]);
        git(&["switch", "source"]);
        std::fs::write(repo.path().join("fixture.sh"), "exit 0\n").unwrap();
        git(&["add", "fixture.sh"]);
        git(&["commit", "-qm", "source change"]);
        let source = git(&["rev-parse", "HEAD"]);
        assert!(
            crate::first_party_script_policy::enforce_committed_source_policy(
                repo.path(),
                &base,
                &source
            )
            .unwrap_err()
            .to_string()
            .contains("ancestor")
        );
        git(&["switch", "main"]);
        git(&["merge", "--no-ff", "source", "-m", "tested merge"]);
        let tested = git(&["rev-parse", "HEAD"]);
        let mut route = ordinary_route_fixture();
        route.base_revision = base;
        route.head_revision = source;
        assert_eq!(source_policy_head(repo.path(), &route).unwrap(), tested);
        let rejection = crate::first_party_script_policy::enforce_committed_source_policy(
            repo.path(),
            &route.base_revision,
            &tested,
        )
        .unwrap_err()
        .to_string();
        assert!(rejection.contains("fixture.sh"), "{rejection}");
        std::mem::swap(&mut route.base_revision, &mut route.head_revision);
        assert!(source_policy_head(repo.path(), &route).is_err());
        route.stage = "release".into();
        assert_eq!(
            source_policy_head(repo.path(), &route).unwrap(),
            route.head_revision
        );
    }

    #[test]
    fn hosted_gate_route_validation_keeps_existing_bindings_and_diagnostics() {
        const REPOSITORY: &str = "AI_COCKPIT_VERIFICATION_REPOSITORY";
        const ORCHESTRATION: &str = "AI_COCKPIT_VERIFICATION_ORCHESTRATION";
        const RECEIPT: &str = "AI_COCKPIT_VERIFICATION_RECEIPT";
        let repository = Path::new("repository");
        let mut route = ordinary_route_fixture();
        let ordinary = HostedVerification::from_environment(repository, &route, |key| {
            (key == REPOSITORY).then(|| OsString::from("isolated"))
        })
        .unwrap();
        assert!(ordinary.is_none());
        route.contract_path = Some(".ai/work-items/active/WI-42-docs.contract.json".into());
        let incomplete = HostedVerification::from_environment(repository, &route, |key| {
            (key == RECEIPT).then(|| OsString::from("receipt.json"))
        });
        assert!(incomplete.is_err());
        let verification =
            HostedVerification::from_environment(repository, &route, |key| match key {
                REPOSITORY => Some("isolated".into()),
                ORCHESTRATION => Some("target/orchestration.json".into()),
                RECEIPT => Some("target/receipt.json".into()),
                _ => None,
            })
            .unwrap();
        let command = gate_plan_command(
            Path::new("runtime"),
            repository,
            Path::new("manifest.json"),
            Path::new("route.json"),
            verification.as_ref(),
        );
        let args: Vec<_> = command.get_args().collect();
        let orchestration = repository.join("target/orchestration.json");
        assert!(args.windows(2).any(|pair| pair
            == [
                OsStr::new("--hosted-verification-repository"),
                OsStr::new("isolated")
            ]));
        assert!(args.windows(2).any(|pair| pair
            == [
                OsStr::new("--hosted-verification-orchestration"),
                orchestration.as_os_str()
            ]));

        let route = ordinary_route_fixture();
        let response = serde_json::to_vec(&route).unwrap();
        assert!(validate_hosted_route_response(&route, &route.manifest_digest, &response).is_ok());
        let mut revised = route.clone();
        revised.head_revision = "c".repeat(40);
        let other = serde_json::to_vec(&revised).unwrap();
        assert!(
            validate_hosted_route_response(&revised, &route.manifest_digest, &response).is_err()
        );
        assert!(validate_hosted_route_response(&route, &route.manifest_digest, &other).is_err());
        assert!(validate_hosted_route_response(&route, &route.manifest_digest, b"{}").is_err());

        assert_eq!(
            command_diagnostic(b"  stderr detail\n", b"stdout detail", "validation failed"),
            "stderr detail"
        );
        assert_eq!(
            command_diagnostic(b" ", b"  stdout detail\n", "validation failed"),
            "stdout detail"
        );
        assert_eq!(
            command_diagnostic(b" ", b"", "validation failed"),
            "validation failed"
        );
    }

    #[test]
    fn hosted_release_plan_with_no_contract_parses_but_bound_route_requires_report() {
        assert_hosted_release_plan_with_no_contract();
    }

    fn assert_hosted_release_plan_with_no_contract() {
        let options = Options::try_parse_from([
            "gate",
            "--repo",
            ".",
            "--manifest",
            MANIFEST,
            "--route-receipt",
            "route.json",
            "--report",
            "gates.json",
            "--release-plan",
            "plan.json",
        ])
        .unwrap();
        assert_eq!(
            options.release_plan.as_deref(),
            Some(Path::new("plan.json"))
        );
        assert!(options.contract_gate_report.is_none());

        let mut route = ordinary_route_fixture();
        route.stage = "release".into();
        route.selected_profile = "strict".into();
        #[cfg(not(windows))]
        {
            assert!(validate_route_scope(&route, None).is_ok());
            assert!(validate_route_scope(&route, Some(Path::new("report.json"))).is_err());
            route.contract_path = Some(".ai/work-items/active/WI-42.contract.json".into());
            route.contract_digest = Some("a".repeat(64));
            assert!(validate_route_scope(&route, None).is_err());
            assert!(validate_route_scope(&route, Some(Path::new("report.json"))).is_ok());
        }
        #[cfg(windows)]
        assert!(validate_route_scope(&route, None).is_err());
    }

    #[test]
    fn hosted_gate_arguments_only_expose_registered_dispatch_inputs() {
        let mut arguments: Vec<_> = Options::command()
            .get_arguments()
            .filter_map(|argument| argument.get_long().map(str::to_owned))
            .collect();
        arguments.sort_unstable();
        assert_eq!(
            arguments,
            [
                "contract-gate-report",
                "manifest",
                "release-plan",
                "repo",
                "report",
                "route-receipt",
                "runtime-shadow-policy-bin",
                "runtime-shadow-policy-sha256",
            ],
        );
        assert!(Options::command().get_positionals().next().is_none());
        assert_hosted_release_plan_with_no_contract();
        crate::native_governance_integrity::release_cli_tests::assert_release_plan_with_no_contract(
        );
    }
}

#[cfg(unix)]
mod release_report_diagnostics;
