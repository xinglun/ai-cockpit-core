use anyhow::{Context, Result, bail, ensure};
use cockpit_verification::{
    CapturedOutputStream, MAX_ALLOWED_EXECUTION_SECONDS, MAX_TASK_OUTPUT_CAPTURE_BYTES,
    TaskOutputCaptureRecord, VerificationCommand, VerificationReceipt, VerificationReusePolicy,
    VerificationSupervisorLaunch, execute_bounded_with_process_observer_and_start_gate_supervised,
    gate_plan::{GateManifest, GatePlan},
    incremental_impact::{DevelopmentImpactReceipt, SelectionMode},
    task_output_capture_paths,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use crate::workspace_package_runner::{
    DEVELOPMENT_PACKAGE_PLAN, DEVELOPMENT_PACKAGE_REPORT, development_subset_command,
};

#[path = "mixed_governance_paired_gate.rs"]
pub(crate) mod mixed_governance_paired_gate;
pub(crate) mod observer_gate;
pub(crate) mod registered_test_environment;

/// Check the whole logical argv before binding the caller's trusted base.
/// The preflight caller keeps its separately verified Cargo executable.
pub(crate) fn retirement_base<'a, 'b>(
    command: impl Iterator<Item = &'a std::ffi::OsStr>,
    base: &'b str,
) -> Option<[&'b str; 2]> {
    command
        .eq(cockpit_verification::retirement_policy::GATE_COMMAND
            .iter()
            .map(std::ffi::OsStr::new))
        .then_some(["--base", base])
}

struct Request {
    repository: PathBuf,
    manifest: PathBuf,
    route_receipt: PathBuf,
    impact_receipt: Option<PathBuf>,
    capture_directory: PathBuf,
    artifact_root: Option<PathBuf>,
    gate_id: String,
    timeout: Duration,
    final_candidate: bool,
    workspace_shard: Option<usize>,
    expected_command: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeGateResult<'a> {
    schema_version: u32,
    gate_id: &'a str,
    spawned: bool,
    exit_code: Option<i32>,
    timed_out: bool,
    cleanup_uncertain: bool,
    capture_complete: bool,
    capture: Option<&'a TaskOutputCaptureRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preflight_refusal: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    paired_validation_failure: Option<&'static str>,
}

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let mut arguments = arguments.into_iter().peekable();
    if arguments
        .next_if(|value| value.as_os_str() == "--release-session")
        .is_some()
    {
        return crate::local_repository_gates::release_session::run(arguments);
    }
    if arguments
        .next_if(|value| value.as_os_str() == "--release-join")
        .is_some()
    {
        return crate::local_repository_gates::release_session::run_join(arguments);
    }

    #[cfg(target_os = "linux")]
    if arguments
        .next_if(|value| value.as_os_str() == "--diagnostic-native-linux")
        .is_some()
    {
        return crate::local_repository_gates::hosted::diagnostic::run(arguments);
    }
    if arguments
        .next_if(|value| value.as_os_str() == "--hosted-session")
        .is_some()
    {
        #[cfg(any(target_os = "linux", windows))]
        return crate::local_repository_gates::hosted::run(arguments);
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            eprintln!(
                "{}: use the Linux or Windows native hosted Gate runner for this session",
                crate::repository_gate_report::platform_requirement::NATIVE_HOSTED_SESSION_UNAVAILABLE
            );
            return 1;
        }
    }
    let result = cockpit_verification::composition::OwnerInterruptionGuard::install()
        .map_err(anyhow::Error::from)
        .and_then(|_interruption| execute(arguments));
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn execute(arguments: impl IntoIterator<Item = OsString>) -> Result<i32> {
    let request = parse_request(arguments)?;
    let repository = request
        .repository
        .canonicalize()
        .context("resolve local gate repository")?;
    if !repository.is_dir() {
        bail!("local gate repository is not a directory")
    }
    let manifest_path = resolve_regular_file(&repository, &request.manifest, "gate manifest")?;
    let route_path = resolve_regular_file(&repository, &request.route_receipt, "route receipt")?;
    let manifest_bytes = fs::read(&manifest_path).context("read gate manifest")?;
    let manifest: GateManifest =
        serde_json::from_slice(&manifest_bytes).context("parse gate manifest")?;
    cockpit_verification::gate_plan::validate_manifest(&manifest)
        .map_err(|error| anyhow::anyhow!(error))?;
    let route_bytes = fs::read(&route_path).context("read route receipt")?;
    let route: GatePlan = serde_json::from_slice(&route_bytes).context("parse route receipt")?;
    let mut release_contract_digest = None;
    let release_host = if route.stage == "release" {
        let (_, host, identity) =
            crate::local_repository_gates::release_session::validate_admission(
                &repository,
                &manifest_path,
                &route,
            )?;
        release_contract_digest = identity["contractGateReportDigest"]
            .as_str()
            .map(str::to_owned);
        Some(host)
    } else {
        None
    };
    let impact_path = match route.stage.as_str() {
        "task" | "pre_ci" => Some(resolve_regular_file(
            &repository,
            request
                .impact_receipt
                .as_deref()
                .context("native gate impact receipt is required")?,
            "impact receipt",
        )?),
        "merge" if request.impact_receipt.is_none() && !request.final_candidate => {
            crate::local_repository_gates::validate_source_merge_checkout(&repository, &route)?;
            None
        }
        "release"
            if release_host.is_some()
                && request.impact_receipt.is_none()
                && !request.final_candidate
                && request.workspace_shard.is_none() =>
        {
            None
        }
        _ => bail!(
            "native gate execution requires a development, source-only merge or independently bound release route"
        ),
    };
    let impact: Option<DevelopmentImpactReceipt> = impact_path
        .as_ref()
        .map(|path| -> Result<_> {
            let bytes = fs::read(path).context("read impact receipt")?;
            serde_json::from_slice(&bytes).context("parse impact receipt")
        })
        .transpose()?;
    let manifest_digest = format!("sha256:{}", hex::encode(Sha256::digest(&manifest_bytes)));
    if route.manifest_digest != manifest_digest
        || impact.as_ref().is_some_and(|impact| {
            impact.manifest_digest != manifest_digest
                || impact.route_receipt_digest != route.receipt_digest
        })
    {
        bail!("native gate route bindings do not match the current manifest")
    }
    if impact.is_none() {
        validate_current_route(
            &repository,
            &manifest_path,
            &route_path,
            &route,
            None,
            request.final_candidate,
        )?;
    }
    if std::env::var("AI_COCKPIT_GATE_ID").as_deref() != Ok(request.gate_id.as_str())
        || std::env::var("AI_COCKPIT_GATE_MANIFEST_DIGEST").as_deref()
            != Ok(manifest_digest.as_str())
        || std::env::var("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST").as_deref()
            != Ok(route.receipt_digest.as_str())
        || std::env::var("AI_COCKPIT_GATE_STAGE").as_deref() != Ok(route.stage.as_str())
    {
        bail!("native gate request identity does not match the validated route")
    }
    if !crate::local_repository_gates::impact_handoff_rule::selected_gate_membership!(
        impact.as_ref(),
        |current| current.selected_gate_ids.contains(&request.gate_id),
        current.execution_order.contains(&request.gate_id),
        route.required_gate_ids.contains(&request.gate_id),
        route.execution_order.contains(&request.gate_id)
    ) {
        bail!("native gate is not selected by the validated route")
    }
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == request.gate_id)
        .context("selected gate is absent from the current manifest")?;
    crate::first_party_script_policy::reject_retired_gate_entries(&manifest)?;
    let declared = gate.command.clone();
    if declared != request.expected_command {
        bail!("native gate command does not match the current manifest")
    }
    let release_command = release_host
        .map(|host| {
            crate::release_native_applicability::plan(host, gate)
                .map_err(anyhow::Error::msg)?
                .actual_command
                .context("cannot execute a host-exempt release Gate")
        })
        .transpose()?;
    if request.workspace_shard.is_some() && request.gate_id != "workspace_package_tests" {
        bail!("bounded package shard requires the workspace package gate");
    }
    let capture_directory = validate_capture_directory(&repository, &request.capture_directory)?;
    if fs::read_dir(&capture_directory)
        .context("inspect native gate capture directory")?
        .next()
        .is_some()
    {
        bail!("native gate capture directory must be empty")
    }
    if impact.is_some()
        && let Err(error) = validate_current_route(
            &repository,
            &manifest_path,
            &route_path,
            &route,
            impact_path.as_deref().zip(impact.as_ref()),
            request.final_candidate,
        )
    {
        write_result(
            &capture_directory,
            &NativeGateResult {
                schema_version: 1,
                gate_id: &request.gate_id,
                spawned: false,
                exit_code: Some(2),
                timed_out: false,
                cleanup_uncertain: false,
                capture_complete: false,
                capture: None,
                preflight_refusal: Some("impact_snapshot_stale"),
                paired_validation_failure: None,
            },
        )?;
        eprintln!("{error:#}");
        return Ok(2);
    }
    let registered_package_gate = request.gate_id == "workspace_package_tests"
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND);
    let package_report_path = crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND[14];
    if gate.id == cockpit_verification::gate_plan::REPOSITORY_PRECHECKS_REGRESSION_ID {
        ensure!(
            gate.command
                .iter()
                .map(String::as_str)
                .eq(cockpit_verification::gate_plan::REPOSITORY_PRECHECKS_REGRESSION_COMMAND),
            "repository prechecks regression differs from the trusted command"
        );
    }
    if gate.id == cockpit_verification::gate_plan::MANIFEST_REGRESSION_ID {
        ensure!(
            cockpit_verification::gate_plan::is_registered_manifest_regression_command(
                &gate.command
            ),
            "manifest regression differs from the trusted command"
        );
    }
    let registered_docs_acceptance = request.gate_id
        == cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_ID
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(cockpit_verification::gate_plan::DOCUMENTATION_ACCEPTANCE_COMMAND);
    let execution_command = if crate::reference_inventory_gate::canonical_optional(gate) {
        let executable = std::env::current_exe()
            .context("resolve native reference inventory Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("reference inventory Runtime path must be valid UTF-8"))?;
        vec![
            executable,
            crate::reference_inventory_gate::COMMAND.into(),
            "optional".into(),
        ]
    } else if let Some(arguments) =
        crate::historical_applicability::registered_arguments(&gate.id, &gate.command)
    {
        std::iter::once(
            std::env::current_exe()?
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("historical evaluator path must be valid UTF-8"))?,
        )
        .chain(arguments)
        .collect()
    } else if let Some(command) =
        observer_gate::execution_command(&repository, &gate.id, &gate.command)?
    {
        command
    } else if route.stage == "merge" && !registered_package_gate && !registered_docs_acceptance {
        declared
    } else if request.gate_id == "ci_repository_prechecks"
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(cockpit_verification::gate_plan::REPOSITORY_PRECHECK_COMMAND)
    {
        let executable = std::env::current_exe()
            .context("resolve native repository precheck Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("repository precheck Runtime path must be valid UTF-8"))?;
        vec![
            executable,
            "__repository-prechecks".into(),
            "--repo".into(),
            repository.display().to_string(),
        ]
    } else if (route.stage == "release"
        || (route.stage == "pre_ci" && impact.is_some() && !request.final_candidate))
        && request.gate_id == crate::repository_gate_inventory::COORDINATION_PROCESS_GATE_ID
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(crate::repository_gate_inventory::COORDINATION_PROCESS_GATE_COMMAND)
    {
        let runtime =
            std::env::current_exe().context("resolve development coordination Runtime")?;
        cockpit_cli::cross_wi_acceptance::bind_registered_runtime(&declared, &runtime)?
    } else if request.gate_id == cockpit_verification::gate_plan::WORKFLOW_CONVERGENCE_ID
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(cockpit_verification::gate_plan::WORKFLOW_CONVERGENCE_COMMAND)
    {
        let executable = std::env::current_exe()
            .context("resolve workflow convergence Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| {
                anyhow::anyhow!("workflow convergence Runtime path must be valid UTF-8")
            })?;
        vec![
            executable,
            "__workflow-source-facts".into(),
            "--repo".into(),
            repository.display().to_string(),
            workflow_convergence_phase(release_command.as_deref())?.into(),
        ]
    } else if request.gate_id == "release_version_consistency"
        && gate.command
            == [
                "cargo",
                "run",
                "--locked",
                "--quiet",
                "-p",
                "cockpit-cli",
                "--bin",
                "ai-cockpit",
                "--",
                "__repository-precheck-version-consistency",
                "--repo",
                ".",
            ]
    {
        let executable = std::env::current_exe()
            .context("resolve native source version consistency Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| {
                anyhow::anyhow!("source version consistency Runtime path must be valid UTF-8")
            })?;
        vec![
            executable,
            "__repository-precheck-version-consistency".into(),
            "--repo".into(),
            repository.display().to_string(),
        ]
    } else if crate::native_governance_integrity::is_registered_gate(
        &request.gate_id,
        &gate.command,
    ) {
        use crate::native_governance_integrity::{
            Scope, local_scope, registered_arguments, unattached_scope,
        };

        let hosted_development = route.stage == "pre_ci"
            && impact.is_some()
            && !request.final_candidate
            && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("GITHUB_EVENT_NAME").as_deref() == Ok("pull_request");
        let scope = if release_host.is_some() {
            Scope::HostedOrdinary
        } else if hosted_development {
            unattached_scope(&repository).unwrap_or(Scope::HostedDevelopment)
        } else {
            local_scope(&repository)?
        };
        let executable = std::env::current_exe()
            .context("resolve native governance integrity Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| {
                anyhow::anyhow!("governance integrity Runtime path must be valid UTF-8")
            })?;
        let mut command = vec![executable];
        command.extend(registered_arguments(scope).map(str::to_owned));
        if matches!(scope, Scope::HostedDevelopment) || release_host.is_some() {
            command.push("--route-receipt".into());
            command.push(
                route_path
                    .to_str()
                    .context("governance route path must be UTF-8")?
                    .into(),
            );
        }
        if release_host.is_some() {
            command.push("--release-plan".into());
            command.push(
                repository
                    .join("target/release-input-preflight.json")
                    .to_str()
                    .context("release plan path must be UTF-8")?
                    .into(),
            );
            if release_contract_digest.is_some() {
                command.push("--contract-gate-report".into());
                command.push("target/rust-contract-quality-gate.json".into());
            }
        }
        command
    } else if registered_docs_acceptance {
        let executable = std::env::current_exe()
            .context("resolve native documentation acceptance Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("documentation Runtime path must be valid UTF-8"))?;
        let artifact_root = request
            .artifact_root
            .as_deref()
            .context("documentation acceptance requires the producing report's artifact root")?;
        let receipt = crate::repository_gate_report::gate_receipt_path(
            artifact_root,
            "docs_closed_work_item_promotion",
        );
        let receipt = crate::local_repository_gates::resolve_target_output(&repository, &receipt)?;
        let mut command = vec![executable, "__documentation-acceptance".into()];
        if std::env::var_os("AI_COCKPIT_LOCAL_DOCUMENTATION_BIN")
            .is_some_and(|path| !path.is_empty())
        {
            command.push("--promotion-receipt".into());
        }
        command.push(
            receipt
                .into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("promotion receipt path must be valid UTF-8"))?,
        );
        command
    } else if request.gate_id == "docs_parity_regression"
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
                crate::parity_fixture_documents::RUN_FIXED_REGRESSION,
            ]
    {
        let executable = std::env::current_exe()
            .context("resolve parity regression Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("parity regression Runtime path must be valid UTF-8"))?;
        vec![
            executable,
            crate::parity_fixture_documents::RUN_FIXED_REGRESSION.into(),
        ]
    } else if request.gate_id == cockpit_verification::gate_plan::PENDING_PARITY_REGRESSION_ID
        && gate
            .command
            .iter()
            .map(String::as_str)
            .eq(cockpit_verification::gate_plan::PENDING_PARITY_REGRESSION_COMMAND)
    {
        let renderer = std::env::current_exe()
            .context("resolve fixture document Runtime")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("fixture document Runtime path must be valid UTF-8"))?;
        let mut command = declared;
        command.extend(["--fixture-renderer".into(), renderer]);
        command
    } else if request.gate_id == "workspace_package_tests" {
        let executable = std::env::current_exe()
            .context("resolve native workspace package runner")?
            .canonicalize()
            .context("bind native workspace package runner executable")?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("workspace package runner path must be valid UTF-8"))?;
        if registered_package_gate {
            ensure!(
                request.workspace_shard.is_none(),
                "bounded package shard requires the canonical draft command"
            );
            vec![
                executable,
                "__workspace-package-tests".into(),
                "--repo".into(),
                repository.display().to_string(),
                "--report".into(),
                package_report_path.into(),
            ]
        } else {
            let rust_command = crate::workspace_package_runner::full_development_package_command(
                &executable,
                &repository,
            );
            if let Some(shard_index) = request.workspace_shard {
                let root = crate::workspace_package_runner::hosted_draft_package_root(
                    &repository,
                    &executable,
                    &route.stage,
                    [
                        &manifest_path,
                        &route_path,
                        impact_path
                            .as_deref()
                            .context("bounded package shard requires an impact receipt")?,
                    ],
                    request.final_candidate,
                    gate,
                )
                .context("bounded package shard is not bound to the current hosted draft route")?;
                let shards = crate::workspace_package_runner::bounded_development_package_shards(
                    &repository,
                )?;
                let shard = shards
                    .get(shard_index)
                    .context("bounded package shard index is outside the current inventory")?;
                let metadata = crate::local_repository_gates::resolve_target_output(
                    &repository,
                    &root.join(format!("workspace-shard-{shard_index}.metadata.json")),
                )?;
                let report = crate::local_repository_gates::resolve_target_output(
                    &repository,
                    &root.join(format!("workspace-shard-{shard_index}.json")),
                )?;
                ensure!(
                    !report.exists(),
                    "bounded package shard report already exists"
                );
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&metadata)?
                    .write_all(&shard.metadata)?;
                let mut command = rust_command;
                *command
                    .last_mut()
                    .context("bounded package report argument is missing")? = report
                    .to_str()
                    .context("package shard report path must be UTF-8")?
                    .to_owned();
                command.extend([
                    "--metadata".into(),
                    metadata
                        .to_str()
                        .context("package shard metadata path must be UTF-8")?
                        .into(),
                    "--workers".into(),
                    "3".into(),
                ]);
                command
            } else if gate.command == rust_command {
                rust_command
            } else {
                let invalid = "workspace package gate does not match a canonical local command";
                ensure!(
                    route.stage == "pre_ci"
                        && impact
                            .as_ref()
                            .is_some_and(|receipt| receipt.mode == SelectionMode::Incremental),
                    "{invalid}"
                );
                let impact_path = impact_path.as_deref().context(invalid)?;
                let output = impact_path.parent().context(invalid)?;
                ensure!(
                    impact_path == output.join("impact.json").as_path()
                        && manifest_path == output.join("package-manifest.json")
                        && route_path == output.join("route.json"),
                    "{invalid}"
                );
                let command = development_subset_command(&executable, &repository, output);
                ensure!(gate.command == command, "{invalid}");
                let report = output.join(DEVELOPMENT_PACKAGE_REPORT);
                for path in [
                    output.join(DEVELOPMENT_PACKAGE_PLAN),
                    report.with_extension("metadata.json"),
                    report.with_extension("canonical.json"),
                    report,
                ] {
                    crate::local_repository_gates::resolve_target_output(&repository, &path)?;
                }
                command
            }
        }
    } else {
        release_command.unwrap_or(declared)
    };
    let execute_command = |mut command: Vec<String>, timeout: Duration| {
        if gate.id == cockpit_verification::retirement_policy::GATE_ID {
            let pair = crate::native_gate_execution::retirement_base(
                gate.command.iter().map(std::ffi::OsStr::new),
                &route.base_revision,
            )
            .context("retirement gate command differs from its registered authority")?;
            command.extend(pair.map(String::from));
        }
        let program = command.first().context("gate command is empty")?.clone();
        let command = VerificationCommand::new(
            &request.gate_id,
            &program,
            command.split_off(1),
            VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(&repository)
        .with_nonreusable_timeout(timeout)
        .map_err(anyhow::Error::msg)?;
        let mut environment = registered_test_environment::for_cargo_tests(&gate.command)?;
        if crate::native_governance_integrity::is_registered_gate(&gate.id, &gate.command)
            && let Some(digest) = release_contract_digest.as_deref()
        {
            environment.push((
                "AI_COCKPIT_GOVERNANCE_CONTRACT_REPORT_DIGEST".into(),
                digest.into(),
            ));
        }
        if request.workspace_shard.is_some() {
            environment.push(("WORKSPACE_TEST_SCHEDULE".into(), "independent".into()));
        }
        if request.gate_id
            == cockpit_verification::gate_plan::INTERFACE_REFERENCE_GENERATION_GATE_ID
        {
            environment.push((
                cockpit_cli::INTERFACE_REFERENCE_BINARY_ENV.into(),
                std::env::current_exe()
                    .context("resolve current interface reference Runtime")?
                    .into_os_string(),
            ));
        }
        let command = command.with_environment(environment);
        run_supervised_command(command, &capture_directory)
    };
    let receipt = if let Some(profile) =
        mixed_governance_paired_gate::selected(&gate.id, &gate.command)?
    {
        match mixed_governance_paired_gate::run(
            profile,
            &repository,
            &capture_directory,
            request.timeout,
        ) {
            Ok(receipt) => receipt,
            Err(error) => {
                if let Some(stop) = error.downcast_ref::<mixed_governance_paired_gate::PhaseStop>()
                {
                    if stop.cleanup_uncertain {
                        write_unconfirmed_gate_result(
                            &capture_directory,
                            &gate.id,
                            Some(124),
                            stop.timed_out,
                            None,
                        )?;
                    } else {
                        write_result(
                            &capture_directory,
                            &NativeGateResult {
                                schema_version: 1,
                                gate_id: &gate.id,
                                spawned: true,
                                exit_code: Some(if stop.interrupted { 130 } else { 124 }),
                                timed_out: stop.timed_out,
                                cleanup_uncertain: false,
                                capture_complete: false,
                                capture: None,
                                preflight_refusal: None,
                                paired_validation_failure: None,
                            },
                        )?;
                    }
                    eprintln!("{error:#}");
                    return Ok(if stop.interrupted { 130 } else { 124 });
                }
                if let Some(failure) =
                    error.downcast_ref::<mixed_governance_paired_gate::ConfirmedValidationFailure>()
                {
                    write_result(
                        &capture_directory,
                        &NativeGateResult {
                            schema_version: 1,
                            gate_id: &gate.id,
                            spawned: true,
                            exit_code: Some(1),
                            timed_out: false,
                            cleanup_uncertain: false,
                            capture_complete: false,
                            capture: None,
                            preflight_refusal: None,
                            paired_validation_failure: Some(failure.phase),
                        },
                    )?;
                    eprintln!("{error:#}");
                    return Ok(1);
                }
                return Err(error);
            }
        }
    } else {
        execute_command(execution_command, request.timeout)?
    };
    let record = receipt
        .execution_records
        .first()
        .context("native gate executor returned no process record")?;
    if record.node_id != request.gate_id || receipt.execution_records.len() != 1 {
        bail!("native gate executor returned a mismatched process record")
    }
    let capture = record.task_output_capture.as_ref();
    if !record.spawned {
        write_result(
            &capture_directory,
            &NativeGateResult {
                schema_version: 1,
                gate_id: &request.gate_id,
                spawned: false,
                exit_code: None,
                timed_out: false,
                cleanup_uncertain: record.cleanup_uncertainty.is_some(),
                capture_complete: false,
                capture,
                preflight_refusal: None,
                paired_validation_failure: None,
            },
        )?;
        return Ok(127);
    }
    if record.cleanup_uncertainty.is_some() {
        write_unconfirmed_gate_result(
            &capture_directory,
            &request.gate_id,
            record
                .exit_code
                .or_else(|| record.termination_signal.map(|signal| -signal)),
            record.timed_out,
            capture,
        )?;
        return Ok(124);
    }
    let output = capture
        .filter(|capture| capture.complete)
        .context("native gate output capture is incomplete")?;
    let (stdout_path, stderr_path) =
        task_output_capture_paths(&capture_directory, &request.gate_id);
    let stdout = read_capture(&stdout_path, &output.stdout, output.max_bytes)?;
    let stderr = read_capture(&stderr_path, &output.stderr, output.max_bytes)?;
    let exit_code = record
        .exit_code
        .or_else(|| record.termination_signal.map(|signal| -signal));
    let timed_out = record.timed_out;
    write_result(
        &capture_directory,
        &NativeGateResult {
            schema_version: 1,
            gate_id: &request.gate_id,
            spawned: record.spawned,
            exit_code,
            timed_out,
            cleanup_uncertain: record.cleanup_uncertainty.is_some(),
            capture_complete: true,
            capture,
            preflight_refusal: None,
            paired_validation_failure: None,
        },
    )?;
    let mut stdout_stream = io::stdout().lock();
    stdout_stream
        .write_all(&stdout)
        .context("relay native gate stdout")?;
    stdout_stream.flush().context("flush native gate stdout")?;
    let mut stderr_stream = io::stderr().lock();
    stderr_stream
        .write_all(&stderr)
        .context("relay native gate stderr")?;
    stderr_stream.flush().context("flush native gate stderr")?;
    if timed_out || record.cleanup_uncertainty.is_some() {
        return Ok(124);
    }
    Ok(exit_code.unwrap_or(if record.spawned { 1 } else { 127 }))
}

fn write_unconfirmed_gate_result(
    directory: &Path,
    gate_id: &str,
    exit_code: Option<i32>,
    timed_out: bool,
    capture: Option<&TaskOutputCaptureRecord>,
) -> Result<()> {
    write_result(
        directory,
        &NativeGateResult {
            schema_version: 1,
            gate_id,
            spawned: true,
            exit_code,
            timed_out,
            cleanup_uncertain: true,
            capture_complete: capture.is_some_and(|record| record.complete),
            capture,
            preflight_refusal: None,
            paired_validation_failure: None,
        },
    )
}

fn workflow_convergence_phase(release_command: Option<&[String]>) -> Result<&str> {
    let Some(command) = release_command else {
        return Ok("full-convergence");
    };
    match command.last().map(String::as_str) {
        Some(phase @ ("full-shared-convergence" | "full-windows-native-convergence")) => Ok(phase),
        _ => bail!("invalid release workflow convergence phase"),
    }
}

pub(crate) fn run_supervised_command(
    command: VerificationCommand,
    capture_directory: &Path,
) -> Result<VerificationReceipt> {
    run_supervised_command_until(command, capture_directory, None)
}

pub(crate) fn run_supervised_command_until(
    command: VerificationCommand,
    capture_directory: &Path,
    deadline: Option<std::time::Instant>,
) -> Result<VerificationReceipt> {
    let supervisor = VerificationSupervisorLaunch::for_current_executable(vec![
        "__verification-supervisor".into(),
    ])
    .context("resolve native gate Runtime")?
    .with_task_output_capture(capture_directory, MAX_TASK_OUTPUT_CAPTURE_BYTES);
    #[cfg(unix)]
    let supervisor = if let Some(deadline) = deadline {
        supervisor.with_owner_deadline(deadline)
    } else {
        supervisor
    };
    #[cfg(not(unix))]
    ensure!(
        deadline.is_none(),
        "absolute owner deadline is not supported"
    );
    let start_gate = Arc::new(
        |_id: &str, spawn: &mut dyn FnMut() -> Result<std::process::Child, String>| spawn(),
    );
    execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_id, _process_id, _started| Ok(()),
        start_gate,
        supervisor,
    )
    .context("execute local repository gate")
}

pub(crate) fn local_gate_timeout(seconds: f64) -> Result<Duration, String> {
    if seconds > MAX_ALLOWED_EXECUTION_SECONDS as f64 {
        return Err("local gate timeout must be positive and at most 900 seconds".into());
    }
    Duration::try_from_secs_f64(seconds)
        .ok()
        .filter(|timeout| !timeout.is_zero())
        .ok_or_else(|| "local gate timeout must be positive and at most 900 seconds".into())
}

pub(crate) fn parse_local_gate_timeout(value: &str) -> Result<Duration, String> {
    local_gate_timeout(
        value
            .parse()
            .map_err(|_| "invalid local gate timeout".to_owned())?,
    )
}

pub(crate) fn format_local_gate_timeout(timeout: Duration) -> String {
    format!("{}.{:09}", timeout.as_secs(), timeout.subsec_nanos())
}

fn parse_request(arguments: impl IntoIterator<Item = OsString>) -> Result<Request> {
    let mut arguments = arguments.into_iter();
    let mut repository = None;
    let mut manifest = None;
    let mut route_receipt = None;
    let mut impact_receipt = None;
    let mut capture_directory = None;
    let mut artifact_root = None;
    let mut gate_id = None;
    let mut timeout = None;
    let mut final_candidate = false;
    let mut workspace_shard = None;
    let mut expected_command = Vec::new();
    while let Some(argument) = arguments.next() {
        if argument == "--" {
            expected_command = arguments
                .map(|value| {
                    value
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("gate argv must be UTF-8"))
                })
                .collect::<Result<Vec<_>>>()?;
            break;
        }
        let name = argument
            .into_string()
            .map_err(|_| anyhow::anyhow!("native gate option must be UTF-8"))?;
        if name == "--final-candidate" {
            final_candidate = true;
            continue;
        }
        let value = arguments
            .next()
            .context("native gate option value is missing")?
            .into_string()
            .map_err(|_| anyhow::anyhow!("native gate option value must be UTF-8"))?;
        match name.as_str() {
            "--repo" => repository = Some(PathBuf::from(value)),
            "--manifest" => manifest = Some(PathBuf::from(value)),
            "--route-receipt" => route_receipt = Some(PathBuf::from(value)),
            "--impact-receipt" => impact_receipt = Some(PathBuf::from(value)),
            "--artifact-root" => artifact_root = Some(PathBuf::from(value)),
            "--capture-directory" => capture_directory = Some(PathBuf::from(value)),
            "--gate-id" => gate_id = Some(value),
            "--workspace-shard" => {
                ensure!(workspace_shard.is_none(), "duplicate workspace shard");
                workspace_shard = Some(value.parse().context("invalid workspace shard index")?);
            }

            "--timeout-seconds" => {
                timeout = Some(parse_local_gate_timeout(&value).map_err(anyhow::Error::msg)?)
            }
            _ => bail!("unsupported native gate option {name}"),
        }
    }
    let timeout = timeout.context("native gate timeout is required")?;
    if expected_command.is_empty() {
        bail!("native gate command is required")
    }
    Ok(Request {
        repository: repository.context("native gate repository is required")?,
        manifest: manifest.context("native gate manifest is required")?,
        route_receipt: route_receipt.context("native gate route receipt is required")?,
        impact_receipt,
        artifact_root,
        capture_directory: capture_directory
            .context("native gate capture directory is required")?,
        gate_id: gate_id.context("native gate ID is required")?,
        timeout,
        final_candidate,
        workspace_shard,
        expected_command,
    })
}

fn resolve_regular_file(repository: &Path, path: &Path, label: &str) -> Result<PathBuf> {
    crate::local_repository_gates::resolve_repo_file(repository, path, label)
}

fn validate_current_route(
    repository: &Path,
    manifest: &Path,
    route_receipt: &Path,
    expected_route: &GatePlan,
    impact: Option<(&Path, &DevelopmentImpactReceipt)>,
    final_candidate: bool,
) -> Result<()> {
    let executable = std::env::current_exe().context("resolve current gate validator")?;
    let route = Command::new(&executable)
        .args(["gate-plan", "--repo"])
        .arg(repository)
        .args(["--manifest"])
        .arg(manifest)
        .args(["--receipt"])
        .arg(route_receipt)
        .arg("--validate-receipt")
        .output()
        .context("validate current gate route")?;
    if route.status.success() {
        let validated: GatePlan =
            serde_json::from_slice(&route.stdout).context("parse validated current gate route")?;
        if validated != *expected_route {
            bail!("current gate route changed during validation")
        }
    } else {
        require_success(route, "current gate route")?;
    }
    let Some((impact_receipt, expected_impact)) = impact else {
        return Ok(());
    };
    let mut impact_command = Command::new(executable);
    impact_command
        .args(["impact-plan", "--repo"])
        .arg(repository)
        .args(["--manifest"])
        .arg(manifest)
        .args(["--route-receipt"])
        .arg(route_receipt)
        .args(["--receipt"])
        .arg(impact_receipt)
        .arg("--validate-receipt")
        .env_remove("AI_COCKPIT_RETURN_VALIDATED_IMPACT_EXECUTION");
    if final_candidate {
        impact_command.arg("--final-candidate");
    }
    let impact = impact_command
        .output()
        .context("validate current development impact")?;
    if !impact.status.success() {
        return require_success(impact, "current development impact");
    }
    let validated: DevelopmentImpactReceipt = serde_json::from_slice(&impact.stdout)
        .context("parse validated current development impact")?;
    ensure!(
        validated == *expected_impact,
        "current development impact changed during validation"
    );
    Ok(())
}

fn require_success(output: std::process::Output, label: &str) -> Result<()> {
    if output.status.success() {
        return Ok(());
    }
    let detail = if output.stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        String::from_utf8_lossy(&output.stderr)
    };
    bail!("{label} validation failed: {}", detail.trim())
}

fn validate_capture_directory(repository: &Path, directory: &Path) -> Result<PathBuf> {
    if !directory.is_absolute() {
        bail!("native gate capture directory must be absolute")
    }
    let target = repository.join("target");
    let target_metadata =
        fs::symlink_metadata(&target).context("inspect repository target directory")?;
    if target_metadata.file_type().is_symlink() || !target_metadata.is_dir() {
        bail!("native gate target directory must be regular")
    }
    let target = target
        .canonicalize()
        .context("resolve repository target directory")?;
    let metadata =
        fs::symlink_metadata(directory).context("inspect native gate capture directory")?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        bail!("native gate capture directory must be regular")
    }
    let canonical = directory
        .canonicalize()
        .context("resolve native gate capture directory")?;
    if canonical == target || !canonical.starts_with(&target) {
        bail!("native gate capture directory must be below repository target")
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::metadata(&canonical).context("inspect capture directory ownership")?;
        if metadata.permissions().mode() & 0o077 != 0 {
            bail!("native gate capture directory must be private to the current user")
        }
    }
    Ok(canonical)
}

pub(crate) fn read_capture(
    path: &Path,
    stream: &CapturedOutputStream,
    maximum: u64,
) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).context("inspect native gate output")?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() != stream.bytes_written
    {
        bail!("native gate output does not match its capture record")
    }
    if metadata.len() > maximum || maximum > MAX_TASK_OUTPUT_CAPTURE_BYTES {
        bail!("native gate output exceeds its capture budget")
    }
    let bytes = fs::read(path).context("read native gate output")?;
    if !stream.complete
        || stream.failure.is_some()
        || format!("{:x}", Sha256::digest(&bytes)) != stream.sha256
    {
        bail!("native gate output digest or completion does not match its capture record")
    }
    Ok(bytes)
}

fn write_result(directory: &Path, result: &NativeGateResult<'_>) -> Result<()> {
    let path = directory.join("native-result.json");
    let bytes = serde_json::to_vec(result).context("encode native gate result")?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).context("create native gate result")?;
    file.write_all(&bytes).context("write native gate result")?;
    file.sync_all().context("sync native gate result")
}

#[cfg(test)]
mod unconfirmed_gate_result_tests {
    use super::*;

    #[test]
    fn retirement_binding_requires_the_whole_unbound_command() {
        use cockpit_verification::retirement_policy::GATE_COMMAND;
        use std::ffi::OsStr;
        let args = GATE_COMMAND.iter().map(OsStr::new);
        assert_eq!(
            retirement_base(args.clone(), "base"),
            Some(["--base", "base"])
        );
        assert!(retirement_base(args.clone().skip(1), "base").is_none());
        assert!(
            retirement_base(
                args.chain([OsStr::new("--base"), OsStr::new("base")]),
                "base"
            )
            .is_none()
        );
    }

    #[test]
    fn workflow_convergence_execution_preserves_every_release_host_plan() {
        use crate::release_native_applicability::{ReleaseHost, plan};
        use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_workflow_convergence")
            .unwrap();
        for host in ReleaseHost::ALL {
            let applicability = plan(host, gate).unwrap();
            let command = applicability.actual_command.unwrap();
            assert_eq!(
                workflow_convergence_phase(Some(&command)).unwrap(),
                command.last().unwrap()
            );
        }
        assert_eq!(
            workflow_convergence_phase(None).unwrap(),
            "full-convergence"
        );
        assert!(workflow_convergence_phase(Some(&["full-convergence".into()])).is_err());
    }

    #[test]
    fn native_gate_publishes_cleanup_uncertainty_even_without_output_capture() {
        let directory = tempfile::tempdir().expect("isolated result directory");
        let path = directory.path().join("native-result.json");
        let log = directory.path().join("preserved.log");
        fs::write(&log, b"partial output").unwrap();
        write_unconfirmed_gate_result(directory.path(), "test-gate", None, true, None).unwrap();
        let result: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(result["gateId"], "test-gate");
        assert_eq!(result["spawned"], true);
        assert_eq!(result["timedOut"], true);
        assert_eq!(result["cleanupUncertain"], true);
        assert_eq!(result["captureComplete"], false);
        assert!(result["exitCode"].is_null());
        assert_eq!(fs::read(log).unwrap(), b"partial output");
    }
}
