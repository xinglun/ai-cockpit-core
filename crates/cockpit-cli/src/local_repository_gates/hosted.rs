#[cfg(target_os = "linux")]
use super::resolve_target_output;
#[cfg(windows)]
use super::resolve_windows_hosted_output as resolve_target_output;
use super::{Execution, GateExecution, Prepared, execute, resolve_repo_file};
use crate::native_governance_integrity;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use cockpit_verification::gate_plan::{
    GateDefinition, GatePlan, RUNTIME_SHADOW_GATE_ID, list_gate_profile,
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
use std::time::Duration;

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
    #[arg(long, requires = "contract_gate_report")]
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
    let (result, interrupted) = execute(&prepared)?;
    Ok(if interrupted {
        130
    } else if result["state"] == "passed" {
        0
    } else {
        1
    })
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
    let git = cockpit_git::GitRepository::discover(repository)?;
    let actual = git.commit_parent_oids_bounded(&checkout, 64 * 1024)?;
    ensure!(
        actual == [route.base_revision.clone(), route.head_revision.clone()],
        "hosted source policy checkout does not match the pull request route's exact base and head parents"
    );
    Ok(checkout)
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
    let policy = session::capture(
        Command::new(&prepared.binary)
            .arg("__first-party-script-policy")
            .arg("--repo")
            .arg(&prepared.repository)
            .args(["--base", comparison_base, "--head", &policy_head])
            .current_dir(&prepared.repository)
            .stdin(Stdio::null()),
        Some(VERIFICATION_NODE_TIMEOUT),
    );
    let (code, error) = match policy {
        Ok((output, None)) if output.status.success() => return Ok(None),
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
    let manifest_path = resolve_repo_file(repository, &options.manifest, "gate manifest")?;
    ensure!(
        manifest_path == repository.join(MANIFEST),
        "hosted routes require the registered repository gate manifest"
    );
    let manifest_bytes = fs::read(&manifest_path).context("read registered gate manifest")?;
    let manifest = crate::repository_gate_inventory::parse_manifest(&manifest_bytes)?;
    #[cfg(windows)]
    crate::repository_gate_inventory::validate_hosted_registration(&manifest)?;
    let _ = list_gate_profile(&manifest, "strict")?;
    let route_path = resolve_repo_file(repository, &options.route_receipt, "gate route receipt")?;
    let route: GatePlan = super::read_json_regular(&route_path, "gate route receipt")?;
    validate_route_scope(&route, options.contract_gate_report.as_deref())?;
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
    let (output, stop) = session::capture(
        gate_plan_command(
            &binary,
            repository,
            &manifest_path,
            &route_path,
            verification.as_ref(),
        )
        .current_dir(repository)
        .stdin(Stdio::null()),
        Some(VERIFICATION_NODE_TIMEOUT),
    )?;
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
    let mut route_binding = json!({
        "manifestDigest": route.manifest_digest,
        "receiptDigest": route.receipt_digest,
        "requiredGateIds": route.required_gate_ids,
        "executionOrder": route.execution_order,
        "selectedProfile": route.selected_profile
    });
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
        "pull_request" | "merge" => {}
        "release" => {
            ensure!(
                route.selected_profile == "strict",
                "hosted release requires the strict route"
            );
        }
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
        execute_registered_gate(prepared, gate, execution)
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

fn execute_registered_gate(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
) -> Result<GateExecution> {
    let capture_gate = |mut command: Command| {
        let workspace_gate = crate::workspace_package_runner::scope_hosted_gate_schedule(
            &mut command,
            &gate.id,
            &gate.command,
        );
        let timeout = (!workspace_gate).then_some(VERIFICATION_NODE_TIMEOUT);
        session::capture(
            command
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
                .env("AI_COCKPIT_WARNING_RUNNER_BIN", &prepared.binary),
            timeout,
        )
    };
    let github_event = std::env::var("GITHUB_EVENT_NAME");
    let registered_github_route = std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && matches!(
            (prepared.route.stage.as_str(), github_event.as_deref()),
            ("pull_request", Ok("pull_request")) | ("merge", Ok("push")) | ("release", _)
        );
    let governance = native_governance_integrity::is_registered_gate(&gate.id, &gate.command);
    let capture = if governance
        && (registered_github_route
            || (prepared.route.stage == "release" && execution.release_plan.is_some()))
        && native_governance_integrity::unattached_scope(&prepared.repository).is_none()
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
        capture_gate(registered_command(prepared, gate, execution)?)
    };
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
        let headline = format!(
            "hosted gate {} exceeded {} seconds",
            gate.id,
            VERIFICATION_NODE_TIMEOUT.as_secs()
        );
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

fn registered_command(
    prepared: &Prepared,
    gate: &GateDefinition,
    execution: &HostedExecution,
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
            runtime
                .arg("__workspace-package-tests")
                .arg("--repo")
                .arg(&prepared.repository)
                .args(["--report", "target/workspace-package-coverage.json"]);
            Ok(runtime)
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
        _ if program.ends_with(".sh") => {
            let mut command = Command::new("bash");
            command.args(&gate.command);
            Ok(command)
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
            crate::first_party_script_policy::reject_new_scripts(repo.path(), &base, &source)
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
        let rejection = crate::first_party_script_policy::reject_new_scripts(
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
    }
}
