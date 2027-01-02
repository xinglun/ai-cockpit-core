mod amendment_partition;
#[cfg(target_os = "linux")]
pub(crate) use amendment_partition::diagnostic_partitions;
pub(crate) mod development_json;
mod hosted_cargo_context;
#[cfg(any(target_os = "linux", test))]
pub(crate) mod hosted_source_impact;
mod hosted_target_mapping;
mod package_selection;
#[cfg(test)]
mod probe_tests;
pub(crate) mod progress;
#[cfg(target_os = "linux")]
pub(crate) use progress::publish_owned_snapshot;
#[cfg(target_os = "linux")]
pub(crate) use progress::{DIAGNOSTIC_PROGRESS, DIAGNOSTIC_REVISION, diagnostic_snapshot};
mod owed_checks_rule;
pub(crate) mod required_tests;
mod required_tests_rule;
mod target_plan;
mod timeout_policy;

use package_selection::{
    development_package_choice, select_affected_members, strict_subset_members,
    workspace_impact_plan_from_metadata,
};
use target_plan::{TargetPlan, TestGroup, valid_package_name, valid_target_name};
use timeout_policy::checked_workspace_timeout;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cockpit_protocol::{MAX_VERIFICATION_TIMEOUT_SECONDS, checked_verification_timeout};
use cockpit_verification::{
    MAX_TASK_OUTPUT_CAPTURE_BYTES, OwnerInterruptionGuard, PlannedAction, PlannedSatisfaction,
    VerificationCommand, VerificationCoverageManifest, VerificationExecutionRecord,
    VerificationReusePolicy, VerificationSupervisorLaunch,
    execute_bounded_with_process_observer_and_start_gate_supervised, task_output_capture_paths,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) const WORKSPACE_PACKAGE_GATE_COMMAND: [&str; 15] = [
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
    "__workspace-package-tests",
    "--repo",
    ".",
    "--report",
    "target/workspace-package-coverage.json",
];

pub(crate) const WORKSPACE_PACKAGE_GATE_ID: &str = "workspace_package_tests";
const COVERAGE_PATH: &str = "target/workspace-package-coverage.json";

pub(crate) fn passed_workspace_coverage_digest(repo: &Path) -> anyhow::Result<String> {
    passed_workspace_coverage_digest_at(repo, Path::new(COVERAGE_PATH), false)
}

pub(crate) struct CapturedWorkspaceCoverage {
    pub(crate) digest: String,
    #[cfg(any(target_os = "linux", test))]
    pub(crate) bytes: Vec<u8>,
}

#[cfg(any(target_os = "linux", test))]
impl CapturedWorkspaceCoverage {
    pub(crate) fn matches_digest(&self, digest: &str) -> bool {
        self.digest == digest
            && cockpit_core::Digest::sha256_bytes(&self.bytes).to_string() == digest
    }
}

pub(crate) fn passed_workspace_coverage_digest_at(
    repo: &Path,
    path: &Path,
    require_complete: bool,
) -> anyhow::Result<String> {
    Ok(read_workspace_coverage_at(repo, path, require_complete)?.digest)
}

pub(crate) fn read_workspace_coverage_at(
    repo: &Path,
    path: &Path,
    require_complete: bool,
) -> anyhow::Result<CapturedWorkspaceCoverage> {
    let path = crate::local_repository_gates::resolve_repo_file(
        repo,
        path,
        "workspace package coverage receipt",
    )?;
    let bytes = crate::read_bounded_regular(repo, &path)?;
    let report: serde_json::Value =
        serde_json::from_slice(&bytes).context("read workspace package coverage receipt")?;
    anyhow::ensure!(
        report["schemaVersion"] == 1
            && report["state"] == "passed"
            && report["complete"].as_bool().is_some_and(|complete| {
                (!require_complete || complete)
                    && report["coverage"]
                        == if complete {
                            "workspace_complete"
                        } else {
                            "development_partial"
                        }
            })
            && report["planned"].as_array().is_some_and(|planned| {
                !planned.is_empty()
                    && planned
                        .iter()
                        .all(|package| package.as_str().is_some_and(|value| !value.is_empty()))
            })
            && report["executed"] == report["planned"]
            && report["omitted"].as_array().is_some_and(Vec::is_empty),
        "workspace package coverage receipt does not establish successful execution"
    );
    Ok(CapturedWorkspaceCoverage {
        digest: cockpit_core::Digest::sha256_bytes(&bytes).to_string(),
        #[cfg(any(target_os = "linux", test))]
        bytes,
    })
}

pub(crate) fn validate_release_amendment_partitions(groups: &[Value]) -> Result<()> {
    amendment_partition::validate_reports(groups)
}

fn plan_targets(
    repository: &Path,
    metadata: &Value,
    current: &Value,
    metadata_bytes: &[u8],
) -> Result<TargetPlan> {
    let mut plan = target_plan::plan_targets(repository, metadata, current, metadata_bytes)?;
    plan.groups = plan
        .groups
        .into_iter()
        .flat_map(amendment_partition::groups)
        .collect();
    Ok(plan)
}

pub(crate) fn release_expected_inventory(repo: &Path) -> Result<Value> {
    let (metadata, bytes) = current_workspace_metadata(&PathBuf::from("cargo"), repo)?;
    let expected = plan_targets(repo, &metadata, &metadata, &bytes)?;
    anyhow::ensure!(
        expected.complete,
        "release workspace inventory is not complete"
    );
    Ok(json!({
        "packages": expected.packages,
        "inventory": expected.inventory,
        "groups": expected.groups.iter().map(|group| json!({
            "id": group.id,"package": group.package,"kind": group.kind,
            "name": group.name,"args": group.args
        })).collect::<Vec<_>>()
    }))
}

pub(crate) fn verify_release_complete_workspace(repo: &Path, path: &Path) -> Result<String> {
    let digest = passed_workspace_coverage_digest_at(repo, path, true)?;
    let path =
        crate::local_repository_gates::resolve_repo_file(repo, path, "release workspace coverage")?;
    let bytes = crate::read_bounded_regular(repo, &path)?;
    let report: Value = serde_json::from_slice(&bytes)?;
    let (metadata, metadata_bytes) = current_workspace_metadata(&PathBuf::from("cargo"), repo)?;
    let expected = plan_targets(repo, &metadata, &metadata, &metadata_bytes)?;
    let groups = report["groups"]
        .as_array()
        .context("missing release workspace groups")?;
    let packages = json!(expected.packages);
    anyhow::ensure!(
        expected.complete
            && report["planned"] == packages
            && report["executedByCoverageRunner"] == packages
            && report["executedByHostedRuntime"] == json!([])
            && report["verificationReceiptState"] == "not_provided"
            && report["metadataDigest"] == expected.metadata_digest
            && report["groupMetadataDigest"] == expected.metadata_digest
            && report["targetInventory"] == json!(expected.inventory)
            && report["processesSpawned"].as_u64() == Some(expected.groups.len() as u64)
            && groups.len() == expected.groups.len()
            && groups.iter().zip(&expected.groups).all(|(result, group)| {
                result["id"] == group.id
                    && result["package"] == group.package
                    && result["kind"] == group.kind
                    && result["name"] == group.name
                    && result["args"] == json!(group.args)
                    && result["state"] == "passed"
                    && result["exitCode"] == 0
                    && result["timedOut"] == false
            })
            && cockpit_core::Digest::sha256_bytes(&bytes).to_string() == digest,
        "release workspace evidence differs from the complete current native inventory"
    );
    validate_release_amendment_partitions(groups)?;
    Ok(digest)
}

pub(crate) const DEVELOPMENT_PACKAGE_PLAN: &str = "package-plan.json";
pub(crate) const DEVELOPMENT_PACKAGE_REPORT: &str = "package-report.json";

pub(crate) fn full_development_package_command(executable: &str, repository: &Path) -> Vec<String> {
    vec![
        executable.into(),
        "__workspace-package-tests".into(),
        "--repo".into(),
        repository.display().to_string(),
        "--report".into(),
        repository
            .join("target/workspace-package-coverage.json")
            .display()
            .to_string(),
    ]
}

pub(crate) fn hosted_draft_package_root(
    repository: &Path,
    executable: &str,
    stage: &str,
    paths: [&Path; 3],
    final_candidate: bool,
    gate: &cockpit_verification::gate_plan::GateDefinition,
) -> Option<PathBuf> {
    let [manifest, route, impact] = paths;
    let parent = impact.parent()?;
    (std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("GITHUB_EVENT_NAME").as_deref() == Ok("pull_request")
        && stage == "pre_ci"
        && !final_candidate
        && gate.id == "workspace_package_tests"
        && gate.command == full_development_package_command(executable, repository)
        && impact == parent.join("impact.json")
        && manifest == parent.join("package-manifest.json")
        && route == parent.join("route.json"))
    .then(|| parent.to_path_buf())
}

pub(crate) struct DevelopmentPackageShard {
    pub(crate) metadata: Vec<u8>,
    pub(crate) packages: Vec<String>,
    pub(crate) group_ids: Vec<String>,
}

pub(crate) fn bounded_development_package_shards(
    repository: &Path,
) -> Result<Vec<DevelopmentPackageShard>> {
    let (metadata, bytes) = current_workspace_metadata(Path::new("cargo"), repository)?;
    let plan = plan_targets(repository, &metadata, &metadata, &bytes)?;
    if !plan.complete {
        bail!("bounded development coverage requires a complete workspace inventory");
    }
    let mut counts = plan
        .packages
        .iter()
        .map(|package| (package.clone(), 0))
        .collect::<BTreeMap<_, _>>();
    for group in &plan.groups {
        *counts
            .get_mut(&group.package)
            .context("planned group has no workspace package")? += 1;
    }
    package_selection::bounded_development_package_shards(counts)
        .into_iter()
        .map(|packages| {
            let selected = packages
                .iter()
                .cloned()
                .map(Value::String)
                .collect::<Vec<_>>();
            let metadata = development_json::selected_metadata(&bytes, &selected)?;
            let group_ids = plan
                .groups
                .iter()
                .filter(|group| packages.binary_search(&group.package).is_ok())
                .map(|group| group.id.clone())
                .collect();
            Ok(DevelopmentPackageShard {
                metadata,
                packages,
                group_ids,
            })
        })
        .collect()
}

pub(crate) fn development_subset_command(
    executable: &str,
    repository: &Path,
    output: &Path,
) -> Vec<String> {
    vec![
        executable.into(),
        "__workspace-package-tests".into(),
        "--repo".into(),
        repository.display().to_string(),
        "--plan".into(),
        output.join(DEVELOPMENT_PACKAGE_PLAN).display().to_string(),
        "--impact".into(),
        output.join("impact.json").display().to_string(),
        "--report".into(),
        output
            .join(DEVELOPMENT_PACKAGE_REPORT)
            .display()
            .to_string(),
    ]
}

#[derive(Debug, Parser)]
struct Arguments {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    metadata: Option<PathBuf>,
    #[arg(long, conflicts_with = "metadata")]
    impact: Option<PathBuf>,
    #[arg(long, requires = "impact")]
    plan: Option<PathBuf>,
    #[arg(long)]
    report: PathBuf,
    #[arg(long, default_value = "cargo")]
    cargo: PathBuf,
    #[arg(long)]
    workers: Option<usize>,
    #[arg(long)]
    test_threads: Option<usize>,
    #[arg(long)]
    timeout_seconds: Option<u64>,
}

#[derive(Clone, Copy)]
enum TestGroupSchedule {
    FixedBatches,
    Independent,
}

impl TestGroupSchedule {
    const ENVIRONMENT_KEY: &str = "WORKSPACE_TEST_SCHEDULE";

    fn configured() -> Result<Self> {
        match std::env::var(Self::ENVIRONMENT_KEY) {
            Err(std::env::VarError::NotPresent) => Ok(Self::FixedBatches),
            Ok(value) if value == "fixed_batches" => Ok(Self::FixedBatches),
            Ok(value) if value == "independent" => Ok(Self::Independent),
            _ => bail!(
                "{} must be fixed_batches or independent",
                Self::ENVIRONMENT_KEY
            ),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::FixedBatches => "fixed_batches",
            Self::Independent => "independent",
        }
    }
}

pub(crate) fn scope_hosted_gate_schedule(
    command: &mut Command,
    gate_id: &str,
    gate_command: &[String],
) -> bool {
    let workspace_gate =
        gate_id == "workspace_package_tests" && gate_command == WORKSPACE_PACKAGE_GATE_COMMAND;
    if !workspace_gate {
        command.env_remove(TestGroupSchedule::ENVIRONMENT_KEY);
    }
    workspace_gate
}

#[cfg(test)]
#[test]
fn hosted_schedule_is_visible_only_to_the_exact_workspace_gate() {
    let canonical = WORKSPACE_PACKAGE_GATE_COMMAND.map(str::to_owned);
    let other = ["cargo".into(), "test".into()];
    for (gate, args, expected) in [
        ("workspace_package_tests", canonical.as_slice(), true),
        ("ci_workspace_coverage_ordinary", other.as_slice(), false),
        ("workspace_package_tests", other.as_slice(), false),
        ("other", canonical.as_slice(), false),
    ] {
        let key = TestGroupSchedule::ENVIRONMENT_KEY;
        let mut child = Command::new("unused");
        child.env(key, "independent");
        assert_eq!(scope_hosted_gate_schedule(&mut child, gate, args), expected);
        let scoped = child.get_envs().find(|(name, _)| *name == key).unwrap().1;
        assert_eq!(
            scoped,
            expected.then(|| std::ffi::OsStr::new("independent"))
        );
    }
}

struct ExecutionContext<'a> {
    cargo: &'a Path,
    repository: &'a Path,
    host: &'a str,
    cargo_runner_config: &'a str,
    groups: &'a [TestGroup],
    workers: usize,
    test_threads: usize,
    timeout_seconds: u64,
}

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    let arguments = arguments.into_iter();
    #[cfg(target_os = "linux")]
    let mut arguments = arguments.peekable();
    #[cfg(target_os = "linux")]
    if arguments.peek().is_none() {
        return crate::local_repository_gates::ordinary_workspace_lane::run_stdio();
    }
    let input = std::iter::once(OsString::from("__workspace-package-tests")).chain(arguments);
    let parsed = match Arguments::try_parse_from(input) {
        Ok(arguments) => arguments,
        Err(error) => {
            let code = if error.use_stderr() { 2 } else { 0 };
            let _ = error.print();
            return code;
        }
    };
    if parsed.impact.is_some() {
        return run_development(parsed);
    }
    let interruption_guard = match OwnerInterruptionGuard::install() {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("install workspace package interruption handler: {error}");
            return 1;
        }
    };
    let result = execute(parsed);
    let interruption_signal = interruption_guard.signal();
    match result {
        Ok(mut report) => {
            let exit_code = apply_owner_interruption(&mut report, interruption_signal);
            if exit_code != 0
                && let Some(diagnostic) = report["failureDiagnosticTail"].as_str()
            {
                eprintln!("{diagnostic}");
            }
            write_report(&report_path_from(&report), &report, exit_code)
        }
        Err((report_path, error, mut report)) => {
            eprintln!("{error:#}");
            let exit_code = apply_owner_interruption(&mut report, interruption_signal);
            write_report(&report_path, &report, exit_code)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum GroupFailureReason {
    Launch,
    CleanupUnconfirmed,
    Timeout,
    WarningDetected,
    CaptureUnavailable,
    CommandFailed,
    CommandSignaled,
    EvidenceUnconfirmed,
}

#[cfg(any(target_os = "linux", test))]
pub(crate) mod owned_failure;

#[cfg(target_os = "linux")]
pub(crate) fn run_owned_complete_workspace(
    repository: &Path,
    report_path: &Path,
    tested_revision: &str,
    deadline: std::time::Instant,
) -> Result<Vec<u8>> {
    use owned_failure::OwnedWorkspaceFailure as Failure;
    let failure = |otherwise| {
        if Instant::now() < deadline {
            otherwise
        } else {
            Failure::Deadline
        }
    };
    let guard = OwnerInterruptionGuard::install().context(Failure::Runner)?;
    anyhow::ensure!(std::time::Instant::now() < deadline, Failure::Deadline);
    let cargo = PathBuf::from("cargo");
    let (metadata, bytes) = current_workspace_metadata_until(&cargo, repository, Some(deadline))
        .with_context(|| failure(Failure::Metadata))?;
    let expected = plan_targets(repository, &metadata, &metadata, &bytes)
        .with_context(|| failure(Failure::Inventory))?;
    anyhow::ensure!(std::time::Instant::now() < deadline, Failure::Deadline);
    anyhow::ensure!(expected.complete, Failure::Inventory);
    let report = execute_inner_until(
        Arguments {
            repo: repository.to_path_buf(),
            metadata: None,
            impact: None,
            plan: None,
            report: report_path.to_path_buf(),
            cargo,
            workers: None,
            test_threads: None,
            timeout_seconds: None,
        },
        None,
        Some((deadline, tested_revision)),
    )
    .with_context(|| failure(Failure::Runner))?;
    anyhow::ensure!(std::time::Instant::now() < deadline, Failure::Deadline);
    if let Some(failures) = owned_failure::failed_groups(&report, &expected.groups) {
        for group in &failures.groups {
            eprintln!(
                "Linux workspace red group: {}",
                serde_json::to_string(group)?
            );
        }
        if failures.truncated {
            eprintln!("Linux workspace red group list truncated");
        }
        let first = failures.groups[0].clone();
        return Err(anyhow::Error::new(first).context(failures));
    }
    let groups = report["groups"]
        .as_array()
        .context(Failure::EvidenceUnavailable)?;
    let packages = json!(expected.packages);
    anyhow::ensure!(
        report["schemaVersion"] == 1
            && report["state"] == "passed"
            && report["complete"] == true
            && report["coverage"] == "workspace_complete"
            && report["planned"] == packages
            && report["executed"] == packages
            && report["executedByCoverageRunner"] == packages
            && report["executedByHostedRuntime"] == json!([])
            && report["omitted"] == json!([])
            && report["verificationReceiptState"] == "not_provided"
            && report["metadataDigest"] == expected.metadata_digest
            && report["groupMetadataDigest"] == expected.metadata_digest
            && report["targetInventory"] == json!(expected.inventory)
            && report["processesSpawned"].as_u64() == Some(expected.groups.len() as u64)
            && groups.len() == expected.groups.len()
            && groups.iter().zip(&expected.groups).all(|(result, group)| {
                result["id"] == group.id
                    && result["package"] == group.package
                    && result["kind"] == group.kind
                    && result["name"] == group.name
                    && result["args"] == json!(group.args)
                    && result["state"] == "passed"
                    && result["exitCode"] == 0
                    && result["timedOut"] == false
            })
            && guard.signal().is_none(),
        Failure::EvidenceUnavailable
    );
    validate_release_amendment_partitions(groups).context(Failure::EvidenceUnavailable)?;
    let bytes = serde_json::to_vec(&report)?;
    anyhow::ensure!(bytes.len() <= 2 * 1024 * 1024, Failure::EvidenceUnavailable);
    anyhow::ensure!(Instant::now() < deadline, Failure::Deadline);
    Ok(bytes)
}

fn apply_owner_interruption(report: &mut Value, signal: Option<i32>) -> i32 {
    let ordinary_exit_code = if report["state"] == "passed" { 0 } else { 1 };
    let Some(signal) = signal else {
        return ordinary_exit_code;
    };
    let exit_code = 128 + signal;
    report["state"] = json!("failed");
    if let Some(judgement) = report.get_mut("requiredTests") {
        required_tests::withdraw_passed(judgement, "run was interrupted");
    }
    report["failedExitCode"] = json!(exit_code);
    if report["failurePhase"].as_str().is_none() {
        report["failurePhase"] = json!("package_test");
    }
    let cancellation = format!("workspace package execution interrupted by signal {signal}");
    report["failureDiagnosticTail"] = match report["failureDiagnosticTail"].as_str() {
        Some(diagnostic) if !diagnostic.is_empty() => {
            json!(format!("{diagnostic}\n{cancellation}"))
        }
        _ => json!(cancellation),
    };
    exit_code
}

fn report_path_from(report: &Value) -> PathBuf {
    PathBuf::from(
        report["reportPath"]
            .as_str()
            .expect("report construction binds its output path"),
    )
}

fn write_report(path: &Path, report: &Value, exit_code: i32) -> i32 {
    let bytes = serde_json::to_vec_pretty(report)
        .map(|mut bytes| {
            bytes.push(b'\n');
            bytes
        })
        .context("encode package report");
    write_report_bytes(path, bytes, exit_code)
}

fn write_report_bytes(path: &Path, bytes: Result<Vec<u8>>, exit_code: i32) -> i32 {
    let result = (|| -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("create package report directory")?;
        }
        fs::write(path, bytes?).context("write package report")
    })();
    if let Err(error) = result {
        eprintln!("{error:#}");
        return 1;
    }
    exit_code
}

fn execute(arguments: Arguments) -> std::result::Result<Value, (PathBuf, anyhow::Error, Value)> {
    let report_path = arguments.report.clone();
    match execute_inner(arguments, None) {
        Ok(report) => Ok(report),
        Err(error) => {
            let message = format!("{error:#}");
            let failure_phase = if message.starts_with("hosted verification receipt context") {
                "hosted_verification_receipt"
            } else {
                "runner_setup"
            };
            let report = json!({
                "schemaVersion": 1,
                "state": "failed",
                "planned": [],
                "executed": [],
                "omitted": [],
                "groups": [],
                "targetInventory": [],
                "failedExitCode": 1,
                "failurePhase": failure_phase,
                "failureDiagnosticTail": message,
                "verificationReceiptState": "not_provided",
                "reportPath": report_path.display().to_string(),
            });
            Err((report_path, error, report))
        }
    }
}

pub(crate) struct AuthenticatedCoverage {
    pub(crate) hosted_packages: Vec<String>,
    pub(crate) required_packages: Vec<String>,
    pub(crate) verification_state: String,
    pub(crate) execution_repository: PathBuf,
    pub(crate) cargo_seal: Value,
    pub(crate) target_evidence: Option<AuthenticatedTargetEvidence>,
}

pub(crate) struct AuthenticatedTargetEvidence {
    pub(crate) formal: Value,
    pub(crate) stdout: Value,
    pub(crate) declarations: Vec<cockpit_repository::ResolvedDeclaredVerificationCommand>,
}

pub(crate) fn capture_hosted_cargo_context(
    execution_repository: &Path,
    coverage_repository: &Path,
) -> Value {
    hosted_cargo_context::capture(execution_repository, coverage_repository).unwrap_or(Value::Null)
}

pub(crate) fn run_authenticated(repository: &Path, coverage: AuthenticatedCoverage) -> Result<()> {
    let report_path = repository.join("target/workspace-package-coverage.json");
    let report = execute_inner(
        Arguments {
            repo: repository.to_path_buf(),
            metadata: None,
            impact: None,
            plan: None,
            report: report_path.clone(),
            cargo: PathBuf::from("cargo"),
            workers: None,
            test_threads: None,
            timeout_seconds: None,
        },
        Some(coverage),
    )?;
    let exit_code = if report["state"] == "passed" { 0 } else { 1 };
    if write_report(&report_path, &report, exit_code) != 0 {
        bail!("authenticated workspace package coverage failed");
    }
    Ok(())
}

fn execute_inner(arguments: Arguments, coverage: Option<AuthenticatedCoverage>) -> Result<Value> {
    execute_inner_until(arguments, coverage, None)
}

fn execute_inner_until(
    arguments: Arguments,
    coverage: Option<AuthenticatedCoverage>,
    ownership: Option<(Instant, &str)>,
) -> Result<Value> {
    let owner_deadline = ownership.map(|(deadline, _)| deadline);
    let planning_started = Instant::now();
    if coverage.is_none() {
        require_local_package_context()?;
    }
    let repository = arguments
        .repo
        .canonicalize()
        .context("resolve package test repository")?;
    if !repository.is_dir() {
        bail!("package test repository is not a directory")
    }
    let workers = configured_positive(
        arguments.workers,
        "WORKSPACE_TEST_WORKERS",
        cockpit_verification::workflow_structure::workflow_profile::PROFILE
            .budgets
            .ordinary_default_workers,
    )?;
    let test_threads = configured_positive(arguments.test_threads, "WORKSPACE_TEST_THREADS", 1)?;
    let timeout_seconds = configured_timeout(arguments.timeout_seconds)?;
    let schedule = TestGroupSchedule::configured()?;
    let required_tests = required_tests::load(&repository)?;
    let (current_metadata, current_metadata_bytes) =
        current_workspace_metadata_until(&arguments.cargo, &repository, owner_deadline)?;
    let judged_plan = required_tests
        .is_some()
        .then(|| {
            plan_targets(
                &repository,
                &current_metadata,
                &current_metadata,
                &current_metadata_bytes,
            )
        })
        .transpose()?;
    let (metadata, metadata_bytes) = match &arguments.metadata {
        Some(path) => {
            let bytes = read_regular_file(path, "package metadata")?;
            let metadata: Value =
                serde_json::from_slice(&bytes).context("decode package metadata")?;
            (metadata, bytes)
        }
        None => (current_metadata.clone(), current_metadata_bytes),
    };
    let target_plan = plan_targets(&repository, &metadata, &current_metadata, &metadata_bytes)?;
    let (host, cargo_runner_config) = native_observer_cargo_config(&repository)?;
    let mut coverage = coverage;
    let mut hosted_targets = None;
    if let Some(coverage) = coverage.as_mut() {
        let bound = hosted_cargo_context::matches(
            &coverage.cargo_seal,
            &coverage.execution_repository,
            &repository,
            &host,
        );
        if let Some(evidence) = &coverage.target_evidence {
            let mapping = hosted_target_mapping::map(
                &evidence.formal,
                &evidence.stdout,
                &evidence.declarations,
                &target_plan,
            )?;
            coverage.required_packages = target_plan.packages.clone();
            if bound
                && coverage.verification_state == "passed"
                && hosted_cargo_context::environment_matches(&coverage.cargo_seal)
            {
                coverage.hosted_packages = mapping.hosted_runtime_executed;
                coverage.required_packages = mapping.coverage_required;
                hosted_targets = Some((
                    mapping.hosted_target_groups,
                    mapping.hosted_target_inventory,
                    mapping.metadata_digest,
                ));
            }
        } else if !bound {
            coverage.hosted_packages.clear();
            coverage.required_packages = target_plan.packages.clone();
        }
    }
    let execution_context = ExecutionContext {
        cargo: &arguments.cargo,
        repository: &repository,
        host: &host,
        cargo_runner_config: &cargo_runner_config,
        groups: &target_plan.groups,
        workers,
        test_threads,
        timeout_seconds,
    };
    let hosted_packages = coverage
        .as_ref()
        .map_or(&[][..], |value| value.hosted_packages.as_slice());
    let required_packages = coverage
        .as_ref()
        .map_or(target_plan.packages.as_slice(), |value| {
            value.required_packages.as_slice()
        });
    let planned_packages = target_plan
        .packages
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if coverage.is_some()
        && hosted_packages
            .iter()
            .chain(required_packages)
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            != planned_packages
    {
        bail!("authenticated workspace coverage does not match the current inventory");
    }
    let covered_groups = target_plan
        .groups
        .iter()
        .filter(|group| {
            hosted_packages.contains(&group.package) && !required_packages.contains(&group.package)
        })
        .map(|group| group.id.as_str())
        .collect::<BTreeSet<_>>();
    let commands = execution_commands(&execution_context, &covered_groups, schedule)?;
    let ids = commands.iter().map(|command| command.id.clone());
    let invocations = required_tests::invocations(&commands, required_tests.is_some());
    let starts = Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    let (progress, observe_cases) = if let Some((_, tested_revision)) = ownership {
        (
            progress::Progress::for_owned(&repository, tested_revision, ids),
            false,
        )
    } else {
        #[cfg(target_os = "linux")]
        let observed =
            progress::Progress::for_diagnostic(&repository, &arguments.report, ids.clone());
        #[cfg(not(target_os = "linux"))]
        let observed = None;
        let diagnostic = observed.is_some();
        (
            observed
                .or_else(|| progress::Progress::for_hosted(&repository, &arguments.report, ids)),
            diagnostic,
        )
    };
    let start_gate = required_tests::start_gate(&starts);
    let task_output_directory = TaskOutputDirectory::create()?;
    let diagnostic_capture = task_output_directory.path.clone();
    let supervisor = VerificationSupervisorLaunch::new(
        std::env::current_exe().context("resolve package runner executable")?,
        vec!["__verification-supervisor".into()],
    )
    .with_task_output_capture(
        task_output_directory.path.clone(),
        MAX_TASK_OUTPUT_CAPTURE_BYTES,
    );
    #[cfg(target_os = "linux")]
    let supervisor = supervisor.with_ordered_full_budget_reservations();
    #[cfg(unix)]
    let supervisor = if let Some(deadline) = owner_deadline {
        anyhow::ensure!(
            Instant::now() < deadline,
            "owned workspace deadline expired before groups start"
        );
        supervisor.with_owner_deadline(deadline)
    } else {
        supervisor
    };
    #[cfg(not(unix))]
    anyhow::ensure!(
        owner_deadline.is_none(),
        "owned workspace deadlines require Unix supervision"
    );
    let planning_elapsed_ms = planning_started.elapsed().as_millis();
    let execution_started = Instant::now();
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        commands,
        workers,
        move |id, _process_id, started| {
            if let Some(progress) = &progress {
                progress.observe(id, started, &diagnostic_capture);
            }
            Ok(())
        },
        start_gate,
        supervisor,
    )
    .context("execute bounded workspace test groups")?;
    let execution_elapsed_ms = execution_started.elapsed().as_millis();
    let records = receipt
        .execution_records
        .iter()
        .map(|record| (record.node_id.as_str(), record))
        .collect::<BTreeMap<_, _>>();
    let results = receipt
        .results
        .iter()
        .map(|result| (result.node_id.as_str(), result))
        .collect::<BTreeMap<_, _>>();
    let mut failed = None;
    let mut executed_groups = BTreeSet::new();
    let mut group_reports = Vec::with_capacity(target_plan.groups.len());
    #[cfg(target_os = "linux")]
    let mut passed_case_budget = 64 * 1024;
    let mut test_group_timings = Vec::with_capacity(records.len());
    let mut executions = BTreeMap::new();
    for group in &target_plan.groups {
        if covered_groups.contains(group.id.as_str()) {
            continue;
        }
        let result = results.get(group.id.as_str());
        let record = records.get(group.id.as_str()).copied();
        let mut state = "not_run";
        let mut exit_code = None;
        let mut timed_out = false;
        let mut diagnostic = None;
        let mut failure_reason = None;
        let mut partition_evidence = None;
        use GroupFailureReason as Reason;
        if let Some(record) = record {
            executed_groups.insert(group.id.clone());
            if record.spawned {
                let (group_threads, slots) = workspace_group_admission(&execution_context, group);
                let mut timing = json!({
                    "id": group.id,
                    "elapsedMs": record.elapsed_ms,
                });
                if group_threads != test_threads || slots != 1 {
                    timing["testThreads"] = json!(group_threads);
                    timing["reservedWorkerSlots"] = json!(slots);
                }
                test_group_timings.push(timing);
            }
            exit_code = record.exit_code;
            timed_out = record.timed_out;
            let warning_result = warning_diagnostics(
                group,
                record,
                &task_output_directory.path,
                observe_cases.then_some(&mut diagnostic),
            );
            if !record.spawned {
                failure_reason = Some(Reason::Launch);
                state = "failed";
                diagnostic = Some(if record.cleanup_uncertainty.is_some() {
                    workspace_cleanup_diagnostic(record)
                } else {
                    "Cargo test process did not start".to_string()
                });
            } else if record.cleanup_uncertainty.is_some() {
                failure_reason = Some(Reason::CleanupUnconfirmed);
                state = "failed";
                diagnostic = Some(workspace_cleanup_diagnostic(record));
            } else if record.timed_out {
                failure_reason = Some(Reason::Timeout);
                state = "failed";
                diagnostic = Some(format!(
                    "Cargo test group exceeded its timeout: {}",
                    command_output_tail(record, &task_output_directory.path)
                ));
            } else if let Err((kind, reason)) = &warning_result {
                failure_reason = Some(*kind);
                state = "failed";
                exit_code = Some(1);
                diagnostic = Some(format!("{reason:#}"));
            } else if record.passed && result.is_some_and(|result| result.passed) {
                partition_evidence = warning_result.ok().flatten();
                state = "passed";
            } else {
                failure_reason = Some(if record.termination_signal.is_some() {
                    Reason::CommandSignaled
                } else if record.exit_code.is_some_and(|code| code != 0) {
                    Reason::CommandFailed
                } else {
                    Reason::EvidenceUnconfirmed
                });
                state = "failed";
                diagnostic = Some(format!(
                    "Cargo test group failed: {}",
                    command_output_tail(record, &task_output_directory.path)
                ));
            }
            if state == "failed" && failed.is_none() {
                failed = Some((
                    group.package.clone(),
                    group_failure_exit(record, exit_code),
                    diagnostic.clone().unwrap_or_default(),
                ));
            }
        } else if result.is_some_and(|result| !result.passed) {
            state = "blocked";
        }
        let invocation = invocations.get(&group.id);
        let blocked = record.is_none()
            && invocation.is_some_and(|run| {
                run.dependencies
                    .iter()
                    .any(|id| !results.get(id.as_str()).is_some_and(|result| result.passed))
            });
        if required_tests.is_some() && !blocked {
            let mut execution = required_tests::Execution::attempted(
                invocation,
                record,
                starts
                    .lock()
                    .ok()
                    .and_then(|starts| starts.get(&group.id).copied()),
                json!(failure_reason),
            );
            if let Some(record) = record.filter(|record| record.spawned) {
                execution.capture(
                    group_output(record, &task_output_directory.path)
                        .ok()
                        .map(|(stdout, _)| stdout),
                );
            }
            executions.insert(group.id.clone(), execution);
        }
        let failed_observation = workspace_failure_observation(
            record,
            observe_cases || ownership.is_some() || linux_exclusive_workspace_group(group),
            state == "failed",
            &task_output_directory.path,
        );
        #[cfg(target_os = "linux")]
        if state == "passed"
            && matches!(group.kind.as_str(), "test" | "bin")
            && let Some(names) = diagnostic.as_deref()
        {
            if let Some(remaining) = admit_passed_target(&group.id, names, passed_case_budget) {
                passed_case_budget = remaining;
            } else {
                diagnostic = None;
            }
        }
        let mut group_report = json!({
            "id": group.id,
            "package": group.package,
            "kind": group.kind,
            "name": group.name,
            "args": group.args,
            "state": state,
            "exitCode": exit_code,
            "timedOut": timed_out,
            "failureReason": failure_reason,
            "failedObservation": failed_observation,
            "processExitCode": record.and_then(|record| record.exit_code),
            "terminationSignal": record.and_then(|record| record.termination_signal),
            "diagnostic": diagnostic,
        });
        if let Some(evidence) = partition_evidence {
            group_report["partitionTestEvidence"] = json!(evidence);
        }
        group_reports.push(group_report);
    }
    if failed.is_none()
        && let Err(error) = amendment_partition::validate_reports(&group_reports)
    {
        let diagnostic = format!("{error:#}");
        if let Some(report) = group_reports.iter_mut().find(|report| {
            report["id"]
                .as_str()
                .is_some_and(amendment_partition::is_partition)
        }) {
            report["state"] = json!("failed");
            report["exitCode"] = json!(1);
            report["failureReason"] = json!(GroupFailureReason::EvidenceUnconfirmed);
            report["diagnostic"] = json!(diagnostic);
        }
        failed = Some(("cockpit-cli".into(), 1, diagnostic));
    }
    let judgement = required_tests
        .as_ref()
        .zip(judged_plan.as_ref())
        .map(|(required, plan)| required.judge(&repository, &host, &plan.groups, &executions))
        .transpose()?;
    if failed.is_none()
        && let Some((package, diagnostic)) = judgement
            .as_ref()
            .and_then(|judgement| judgement.failed.clone())
    {
        failed = Some((package, 1, diagnostic));
    }
    let executed_packages = target_plan
        .packages
        .iter()
        .filter(|package| {
            let package_groups = target_plan
                .groups
                .iter()
                .filter(|group| &group.package == *package)
                .collect::<Vec<_>>();
            !package_groups.is_empty()
                && package_groups.iter().all(|group| {
                    executed_groups.contains(&group.id)
                        && results
                            .get(group.id.as_str())
                            .is_some_and(|result| result.passed)
                        && group_reports
                            .iter()
                            .any(|report| report["id"] == group.id && report["state"] == "passed")
                })
        })
        .cloned()
        .collect::<Vec<_>>();
    let completed_packages = target_plan
        .packages
        .iter()
        .filter(|package| {
            executed_packages.contains(package)
                || (hosted_packages.contains(package) && !required_packages.contains(package))
        })
        .cloned()
        .collect::<Vec<_>>();
    let passed = failed.is_none() && completed_packages == target_plan.packages;
    let complete = passed && target_plan.complete;
    let omitted = target_plan
        .packages
        .iter()
        .filter(|package| !completed_packages.contains(package))
        .cloned()
        .collect::<Vec<_>>();
    let mut report = json!({
        "schemaVersion": 1,
        "state": if passed { "passed" } else { "failed" },
        "planned": target_plan.packages,
        "executedByCoverageRunner": executed_packages,
        "executedByHostedRuntime": hosted_packages,
        "executed": completed_packages,
        "omitted": omitted,
        "groups": group_reports,
        "targetInventory": target_plan.inventory,
        "metadataDigest": target_plan.metadata_digest,
        "groupMetadataDigest": target_plan.metadata_digest,
        "groupTimeoutSeconds": timeout_seconds,
        "testThreads": test_threads,
        "workers": workers,
        "verificationReceiptState": coverage.as_ref().map_or("not_provided", |value| value.verification_state.as_str()),
        "processesSpawned": receipt.processes_spawned,
        "maxConcurrentProcesses": receipt.max_concurrent_processes,
        "timing": {
            "schedule": schedule.name(),
            "planningElapsedMs": planning_elapsed_ms,
            "executionElapsedMs": execution_elapsed_ms,
            "groups": test_group_timings,
        },
        "complete": complete,
        "coverage": if complete { "workspace_complete" } else { "development_partial" },
        "reportPath": arguments.report.display().to_string(),
    });
    if let Some(judgement) = judgement {
        report["requiredTests"] = judgement.report;
    }
    if let Some((groups, inventory, digest)) = hosted_targets {
        report["hostedTargetGroups"] = json!(groups);
        report["hostedTargetInventory"] = json!(inventory);
        report["hostedMetadataDigest"] = json!(digest);
    }
    if let Some((package, code, detail)) = failed {
        report["failedPackage"] = json!(package);
        report["failedExitCode"] = json!(code);
        report["failurePhase"] = json!("package_test");
        report["failureDiagnosticTail"] = json!(detail);
    } else if !passed {
        report["failurePhase"] = json!("package_test");
        report["failureDiagnosticTail"] =
            json!("one or more planned test groups were not executed");
    }
    Ok(report)
}

fn is_canonical_positive_decimal(value: &str) -> bool {
    value.as_bytes().split_first().is_some_and(|(first, rest)| {
        matches!(*first, b'1'..=b'9') && rest.iter().all(u8::is_ascii_digit)
    })
}

fn configured_positive(value: Option<usize>, variable: &str, default: usize) -> Result<usize> {
    let parsed = match value {
        Some(value) => value,
        None => match std::env::var(variable) {
            Ok(raw) if raw.is_empty() => default,
            Ok(raw) if is_canonical_positive_decimal(&raw) => raw
                .parse::<usize>()
                .with_context(|| format!("{variable} must be a positive integer"))?,
            Ok(_) => bail!("{variable} must be a positive integer"),
            Err(std::env::VarError::NotPresent) => default,
            Err(error) => bail!("{variable} is not valid Unicode: {error}"),
        },
    };
    if parsed == 0 {
        bail!("{variable} must be a positive integer")
    }
    Ok(parsed)
}

fn configured_timeout(value: Option<u64>) -> Result<u64> {
    const DEFAULT_SECONDS: u64 = checked_workspace_timeout!();
    let invalid =
        || format!("WORKSPACE_TEST_TIMEOUT_SECONDS must be an integer from 1 to {DEFAULT_SECONDS}");
    let parsed = match value {
        Some(value) => value,
        None => match std::env::var("WORKSPACE_TEST_TIMEOUT_SECONDS") {
            Ok(raw) if raw.is_empty() => DEFAULT_SECONDS,
            Ok(raw) if raw.len() <= 3 && is_canonical_positive_decimal(&raw) => {
                raw.parse::<u64>().with_context(invalid)?
            }
            Ok(_) => bail!("{}", invalid()),
            Err(std::env::VarError::NotPresent) => DEFAULT_SECONDS,
            Err(error) => bail!("WORKSPACE_TEST_TIMEOUT_SECONDS is not valid Unicode: {error}"),
        },
    };
    checked_workspace_timeout!(parsed).with_context(invalid)
}

fn read_regular_file(path: &Path, label: &str) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).with_context(|| format!("inspect {label}"))?;
    if !metadata.file_type().is_file() {
        bail!("{label} must be a regular non-symlink file")
    }
    fs::read(path).with_context(|| format!("read {label}"))
}

fn current_workspace_metadata(cargo: &Path, repository: &Path) -> Result<(Value, Vec<u8>)> {
    current_workspace_metadata_until(cargo, repository, None)
}

fn current_workspace_metadata_until(
    cargo: &Path,
    repository: &Path,
    owner_deadline: Option<Instant>,
) -> Result<(Value, Vec<u8>)> {
    const METADATA_LIMIT: usize = 8 * 1024 * 1024;
    const DIAGNOSTIC_LIMIT: usize = 64 * 1024;
    const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
    let mut command = Command::new(cargo);
    command
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .current_dir(repository);
    let timeout = owner_deadline.map_or(PROBE_TIMEOUT, |deadline| {
        PROBE_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()))
    });
    anyhow::ensure!(
        !timeout.is_zero(),
        "owned workspace metadata deadline expired"
    );
    let output =
        cockpit_agent::run_bounded_probe(command, timeout, METADATA_LIMIT, DIAGNOSTIC_LIMIT)
            .map_err(|error| anyhow::anyhow!("workspace_metadata: {error}"))?;
    if !output.status.success() {
        bail!(
            "current package inventory is unavailable: {}",
            tail(&String::from_utf8_lossy(&output.stderr), 12000)
        )
    }
    let metadata =
        serde_json::from_slice(&output.stdout).context("decode current Cargo metadata")?;
    Ok((metadata, output.stdout))
}

pub(crate) fn native_observer_cargo_config(repository: &Path) -> Result<(String, String)> {
    let host = rustc_host_target()?;
    let runner_variable = format!(
        "CARGO_TARGET_{}_RUNNER",
        host.replace('-', "_").to_ascii_uppercase()
    );
    let observer_name = if cfg!(windows) {
        "cockpit-process-observer-test-runner.exe"
    } else {
        "cockpit-process-observer-test-runner"
    };
    let fixed_observer = repository.join("target/release").join(observer_name);
    let exact_runner_is_string =
        validate_cargo_runner_configuration(repository, &host, &fixed_observer)?;
    const DIGEST_VARIABLE: &str = "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256";
    let configured = std::env::var_os(&runner_variable);
    let (process_observer, subcommand) = match std::env::var_os(DIGEST_VARIABLE) {
        Some(expected) => {
            if configured.as_deref() != Some(fixed_observer.as_os_str()) {
                bail!(
                    "{runner_variable} must use {} for safe process-observer isolation",
                    fixed_observer.display()
                );
            }
            let expected = expected
                .to_str()
                .context("process observer digest must be valid UTF-8")?;
            verify_native_observer(&fixed_observer, expected)?;
            (fixed_observer, None)
        }
        None if configured.is_none() => (
            std::env::current_exe().context("resolve process observer CLI")?,
            Some("__process-observer-test-runner"),
        ),
        None => bail!(
            "{runner_variable} requires a trusted {DIGEST_VARIABLE} for safe process-observer isolation"
        ),
    };
    let executable = process_observer
        .to_str()
        .context("Cargo process observer CLI path must be valid UTF-8")?;
    let arguments = std::iter::once(executable)
        .chain(subcommand)
        .collect::<Vec<_>>();
    let runner_value = if exact_runner_is_string {
        if executable.chars().any(char::is_whitespace) {
            bail!("Cargo process observer CLI path cannot contain whitespace with a string host runner configuration")
        }
        serde_json::to_string(&arguments.join(" "))
    } else {
        serde_json::to_string(&arguments)
    }
    .context("encode process observer Cargo runner")?;
    let cargo_runner_config = format!("target.{host}.runner={runner_value}");
    Ok((host, cargo_runner_config))
}

pub(crate) fn verify_native_observer(path: &Path, expected: &str) -> Result<()> {
    use std::io::Read;

    const NATIVE_OBSERVER_LIMIT: u64 = 64 * 1024 * 1024;
    if expected.len() != 64
        || !expected
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("process observer digest must be lowercase SHA-256")
    }
    if !path.is_absolute()
        || path
            .canonicalize()
            .context("resolve pinned process observer")?
            != path
    {
        bail!("pinned process observer path is not canonical")
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let file = options.open(path).context("open pinned process observer")?;
    let metadata = file
        .metadata()
        .context("read pinned process observer metadata")?;
    if !metadata.is_file() || !(1..=NATIVE_OBSERVER_LIMIT).contains(&metadata.len()) {
        bail!("pinned process observer is not a bounded regular executable")
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            bail!("pinned process observer is not executable")
        }
    }
    let mut remaining = file.take(NATIVE_OBSERVER_LIMIT + 1);
    let mut digest = Sha256::new();
    let mut block = [0_u8; 64 * 1024];
    let mut total = 0;
    loop {
        let count = remaining
            .read(&mut block)
            .context("read pinned process observer")?;
        if count == 0 {
            break;
        }
        total += count as u64;
        digest.update(&block[..count]);
    }
    if total != metadata.len() || hex::encode(digest.finalize()) != expected {
        bail!("pinned process observer digest or size does not match the trusted runner")
    }
    Ok(())
}

fn rustc_host_target() -> Result<String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let mut command = Command::new(rustc);
    command.arg("-vV");
    let output =
        cockpit_agent::run_bounded_probe(command, Duration::from_secs(15), 64 * 1024, 64 * 1024)
            .map_err(|error| anyhow::anyhow!("rustc_host_target: {error}"))?;
    if !output.status.success() {
        bail!(
            "rustc host query failed: {}",
            tail(&String::from_utf8_lossy(&output.stderr), 12000)
        )
    }
    String::from_utf8(output.stdout)
        .context("decode rustc host query")?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))
        .context("rustc -vV did not report a host target")
}

struct CfgFacts {
    flags: BTreeSet<String>,
    pairs: BTreeSet<(String, String)>,
}

enum CfgToken {
    Identifier(String),
    String(String),
    Equals,
    Open,
    Close,
    Comma,
}

enum CfgExpression {
    All(Vec<CfgExpression>),
    Any(Vec<CfgExpression>),
    Not(Box<CfgExpression>),
    Pair(String, String),
    Flag(String),
}

fn validate_cargo_runner_configuration(
    repository: &Path,
    host: &str,
    expected_runner: &Path,
) -> Result<bool> {
    let runner = expected_runner
        .to_str()
        .context("process observer runner path must be valid UTF-8")?;
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let output = Command::new(rustc)
        .args(["--print", "cfg", "--target", host])
        .output()
        .context("start rustc target configuration query")?;
    if !output.status.success() {
        bail!(
            "rustc target configuration query failed: {}",
            tail(&String::from_utf8_lossy(&output.stderr), 12000)
        )
    }
    let facts = parse_cfg_facts(&output.stdout)?;
    let mut config_directories = Vec::new();
    let mut directory = Some(repository);
    while let Some(path) = directory {
        config_directories.push(path.join(".cargo"));
        directory = path.parent();
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|path| !path.is_empty())
                .map(|home| PathBuf::from(home).join(".cargo"))
        })
        .context("resolve Cargo home for runner configuration")?;
    config_directories.push(cargo_home);
    let mut state = CargoRunnerConfigurationState::default();
    for directory in config_directories {
        let old_config = directory.join("config");
        inspect_cargo_runner_config(
            &directory.join("config.toml"),
            false,
            !old_config.is_file(),
            host,
            runner,
            &facts,
            &mut state,
        )?;
        inspect_cargo_runner_config(&old_config, false, true, host, runner, &facts, &mut state)?;
    }
    Ok(state.exact_runner_is_string)
}

fn parse_cfg_facts(bytes: &[u8]) -> Result<CfgFacts> {
    let output = std::str::from_utf8(bytes).context("decode rustc target configuration")?;
    let mut flags = BTreeSet::new();
    let mut pairs = BTreeSet::new();
    for line in output.lines() {
        if let Some((key, encoded_value)) = line.split_once('=') {
            let value: String = serde_json::from_str(encoded_value)
                .with_context(|| format!("rustc reported an invalid cfg value: {line}"))?;
            pairs.insert((key.to_string(), value));
        } else if !line.is_empty() {
            flags.insert(line.to_string());
        }
    }
    Ok(CfgFacts { flags, pairs })
}

#[derive(Default)]
struct CargoRunnerConfigurationState {
    visited: BTreeSet<(PathBuf, bool)>,
    exact_runner_is_string: bool,
}

fn inspect_cargo_runner_config(
    config_path: &Path,
    required: bool,
    effective: bool,
    host: &str,
    expected_runner: &str,
    facts: &CfgFacts,
    state: &mut CargoRunnerConfigurationState,
) -> Result<()> {
    if !config_path.is_file() {
        if required {
            bail!(
                "included Cargo configuration is missing or not a regular file: {}",
                config_path.display()
            )
        }
        return Ok(());
    }
    let canonical = config_path
        .canonicalize()
        .with_context(|| format!("resolve Cargo configuration {}", config_path.display()))?;
    if !state.visited.insert((canonical, effective)) {
        return Ok(());
    }
    let source = fs::read_to_string(config_path).with_context(|| {
        format!(
            "cannot inspect Cargo configuration {}",
            config_path.display()
        )
    })?;
    let configuration: toml::Value = toml::from_str(&source).with_context(|| {
        format!(
            "cannot inspect Cargo configuration {}",
            config_path.display()
        )
    })?;
    if let Some(includes) = configuration.get("include") {
        let includes = includes
            .as_array()
            .context("Cargo include configuration is not an array")?;
        for entry in includes {
            let (include_path, optional) = match entry {
                toml::Value::String(path) => (path.as_str(), false),
                toml::Value::Table(fields) => {
                    if fields.keys().any(|key| key != "path" && key != "optional") {
                        bail!(
                            "Cargo include entry has unsupported fields in {}",
                            config_path.display()
                        )
                    }
                    let path = fields
                        .get("path")
                        .and_then(toml::Value::as_str)
                        .context("Cargo include path is invalid")?;
                    let optional = fields
                        .get("optional")
                        .map(|value| {
                            value
                                .as_bool()
                                .context("Cargo include optional flag is not a boolean")
                        })
                        .transpose()?
                        .unwrap_or(false);
                    (path, optional)
                }
                _ => bail!(
                    "Cargo include entry is not a path or table in {}",
                    config_path.display()
                ),
            };
            if !include_path.ends_with(".toml") {
                bail!("Cargo include path is invalid in {}", config_path.display())
            }
            let included_path = PathBuf::from(include_path);
            let included_path = if included_path.is_absolute() {
                included_path
            } else {
                config_path
                    .parent()
                    .context("Cargo configuration has no parent directory")?
                    .join(included_path)
            };
            if optional {
                match fs::metadata(&included_path) {
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => bail!(
                        "cannot inspect optional Cargo configuration {}: {error}",
                        included_path.display()
                    ),
                }
            }
            inspect_cargo_runner_config(
                &included_path,
                true,
                effective,
                host,
                expected_runner,
                facts,
                state,
            )?;
        }
    }
    if let Some(targets) = configuration.get("target") {
        let targets = targets
            .as_table()
            .context("Cargo target configuration is not a table")?;
        for (selector, settings) in targets {
            let Some(settings) = settings.as_table() else {
                continue;
            };
            let Some(configured_runner) = settings.get("runner") else {
                continue;
            };
            let applies = if selector == host {
                true
            } else if selector.starts_with("cfg(") && selector.ends_with(')') {
                let expression = parse_cfg_expression(&selector[4..selector.len() - 1])
                    .with_context(|| {
                        format!("cannot resolve Cargo runner selector {selector:?}")
                    })?;
                matches_cfg_expression(&expression, facts)
            } else {
                false
            };
            if !applies {
                continue;
            }
            let matches_runner = configured_runner.as_str() == Some(expected_runner)
                || configured_runner.as_array().is_some_and(|values| {
                    values.len() == 1 && values[0].as_str() == Some(expected_runner)
                });
            if effective && selector == host && configured_runner.is_str() {
                state.exact_runner_is_string = true;
            }
            if !matches_runner {
                bail!(
                    "configured Cargo target runner in {} for {selector:?} conflicts with the required process observer runner",
                    config_path.display()
                )
            }
        }
    }
    Ok(())
}

fn parse_cfg_expression(expression: &str) -> Result<CfgExpression> {
    let tokens = tokenize_cfg_expression(expression)?;
    let mut position = 0;
    let parsed = parse_cfg_node(&tokens, &mut position)?;
    if position != tokens.len() {
        bail!("trailing cfg selector input: {expression}")
    }
    Ok(parsed)
}

fn tokenize_cfg_expression(expression: &str) -> Result<Vec<CfgToken>> {
    let bytes = expression.as_bytes();
    let mut position = 0;
    let mut tokens = Vec::new();
    while position < bytes.len() {
        let byte = bytes[position];
        if byte.is_ascii_whitespace() {
            position += 1;
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = position;
            position += 1;
            while position < bytes.len()
                && (bytes[position].is_ascii_alphanumeric() || bytes[position] == b'_')
            {
                position += 1;
            }
            tokens.push(CfgToken::Identifier(
                expression[start..position].to_string(),
            ));
        } else if byte == b'"' {
            let start = position;
            position += 1;
            while position < bytes.len() {
                if bytes[position] == b'\\' {
                    position = (position + 2).min(bytes.len());
                } else if bytes[position] == b'"' {
                    position += 1;
                    break;
                } else {
                    position += 1;
                }
            }
            if bytes.get(position.wrapping_sub(1)) != Some(&b'"') {
                bail!("unterminated cfg string: {expression}")
            }
            let value: String = serde_json::from_str(&expression[start..position])
                .with_context(|| format!("invalid cfg string: {expression}"))?;
            tokens.push(CfgToken::String(value));
        } else {
            let token = match byte {
                b'=' => CfgToken::Equals,
                b'(' => CfgToken::Open,
                b')' => CfgToken::Close,
                b',' => CfgToken::Comma,
                _ => bail!("unsupported cfg selector syntax: {expression}"),
            };
            tokens.push(token);
            position += 1;
        }
    }
    Ok(tokens)
}

fn parse_cfg_node(tokens: &[CfgToken], position: &mut usize) -> Result<CfgExpression> {
    let Some(CfgToken::Identifier(name)) = tokens.get(*position) else {
        bail!("incomplete cfg selector")
    };
    let name = name.clone();
    *position += 1;
    if matches!(tokens.get(*position), Some(CfgToken::Open))
        && matches!(name.as_str(), "all" | "any" | "not")
    {
        *position += 1;
        let mut children = Vec::new();
        while !matches!(tokens.get(*position), Some(CfgToken::Close)) {
            if *position >= tokens.len() {
                bail!("unterminated cfg selector")
            }
            children.push(parse_cfg_node(tokens, position)?);
            match tokens.get(*position) {
                Some(CfgToken::Comma) => *position += 1,
                Some(CfgToken::Close) => {}
                _ => bail!("invalid cfg selector"),
            }
            if matches!(tokens.get(*position), Some(CfgToken::Close)) {
                break;
            }
        }
        *position += 1;
        return match name.as_str() {
            "all" => Ok(CfgExpression::All(children)),
            "any" => Ok(CfgExpression::Any(children)),
            "not" if children.len() == 1 => Ok(CfgExpression::Not(Box::new(children.remove(0)))),
            "not" => bail!("cfg not() must have one expression"),
            _ => unreachable!(),
        };
    }
    if matches!(tokens.get(*position), Some(CfgToken::Equals)) {
        *position += 1;
        let Some(CfgToken::String(value)) = tokens.get(*position) else {
            bail!("invalid cfg key/value selector")
        };
        *position += 1;
        return Ok(CfgExpression::Pair(name, value.clone()));
    }
    Ok(CfgExpression::Flag(name))
}

fn matches_cfg_expression(expression: &CfgExpression, facts: &CfgFacts) -> bool {
    match expression {
        CfgExpression::All(children) => children
            .iter()
            .all(|child| matches_cfg_expression(child, facts)),
        CfgExpression::Any(children) => children
            .iter()
            .any(|child| matches_cfg_expression(child, facts)),
        CfgExpression::Not(child) => !matches_cfg_expression(child, facts),
        CfgExpression::Pair(key, value) => facts.pairs.contains(&(key.clone(), value.clone())),
        CfgExpression::Flag(flag) => facts.flags.contains(flag),
    }
}

fn linux_exclusive_workspace_group(group: &TestGroup) -> bool {
    group.package == "cockpit-cli"
        && group.kind == "test"
        && matches!(
            group.name.as_str(),
            "committed_scope_admission"
                | "cross_wi_candidate_preflight"
                | "contract_amendment_processes"
        )
}

fn workspace_group_admission(context: &ExecutionContext<'_>, group: &TestGroup) -> (usize, usize) {
    let gnu_linux = matches!(
        context.host,
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu"
    );
    let native_amendment = matches!(
        context.host,
        "x86_64-apple-darwin" | "aarch64-apple-darwin" | "x86_64-pc-windows-msvc"
    ) && group.package == "cockpit-cli"
        && group.kind == "test"
        && group.name == "contract_amendment_processes";
    if crate::process_observer_test_runner::requires_exclusive_process_observer(&group.name)
        || (gnu_linux && linux_exclusive_workspace_group(group))
        || native_amendment
    {
        return (1, context.workers);
    }
    (context.test_threads, 1)
}

fn execution_commands(
    context: &ExecutionContext<'_>,
    covered_group_ids: &BTreeSet<&str>,
    schedule: TestGroupSchedule,
) -> Result<Vec<VerificationCommand>> {
    let base_environment =
        crate::native_gate_execution::registered_test_environment::cargo_test_environment()?;
    let pending = context
        .groups
        .iter()
        .filter(|group| !covered_group_ids.contains(group.id.as_str()))
        .collect::<Vec<_>>();
    let mut commands = Vec::with_capacity(pending.len());
    let mut previous_batch = Vec::new();
    let cargo_program = context.cargo.to_string_lossy().into_owned();
    for (batch_index, batch) in pending.chunks(context.workers).enumerate() {
        let batch_ids = batch
            .iter()
            .map(|group| group.id.clone())
            .collect::<Vec<_>>();
        for group in batch {
            let (test_threads, slots) = workspace_group_admission(context, group);
            let mut command_args = vec![
                "--config".to_string(),
                context.cargo_runner_config.to_string(),
                "test".to_string(),
                "--locked".to_string(),
                "--offline".to_string(),
                "-p".to_string(),
                group.package.clone(),
                "--target".to_string(),
                context.host.to_string(),
            ];
            command_args.extend(group.args.iter().cloned());
            if !group.args.iter().any(|arg| arg == "--") {
                command_args.push("--".into());
            }
            command_args.push(format!("--test-threads={test_threads}"));
            let mut command = VerificationCommand::new(
                &group.id,
                &cargo_program,
                command_args,
                VerificationReusePolicy::NeverReuse,
            )
            .with_current_dir(context.repository)
            .with_timeout_seconds(context.timeout_seconds)
            .with_resource_weight(slots);
            if batch_index > 0 && matches!(schedule, TestGroupSchedule::FixedBatches) {
                command = command.with_dependencies(previous_batch.clone());
            }
            let mut environment = base_environment.clone();
            if matches!(schedule, TestGroupSchedule::Independent) {
                environment.push((
                    TestGroupSchedule::ENVIRONMENT_KEY.into(),
                    TestGroupSchedule::FixedBatches.name().into(),
                ));
            }
            commands.push(command.with_environment(environment));
        }
        previous_batch = batch_ids;
    }
    Ok(commands)
}

struct TaskOutputDirectory {
    path: PathBuf,
}

impl TaskOutputDirectory {
    fn create() -> Result<Self> {
        let temporary_root = std::env::temp_dir()
            .canonicalize()
            .context("resolve task output temporary root")?;
        if !temporary_root.is_dir() {
            bail!("task output temporary root is not a directory")
        }
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for attempt in 0..32_u32 {
            let path = temporary_root.join(format!(
                "ai-cockpit-task-output-{}-{timestamp}-{attempt}",
                std::process::id()
            ));
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = builder;
                builder.mode(0o700);
                builder
            };
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).context("create task output directory"),
            }
        }
        bail!("could not allocate a unique task output directory")
    }
}

impl Drop for TaskOutputDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn workspace_failure_observation(
    record: Option<&VerificationExecutionRecord>,
    selected: bool,
    failed: bool,
    capture_directory: &Path,
) -> Option<progress::FailedTestObservation> {
    let record = record?;
    if !failed || (!selected && record.cleanup_uncertainty.is_none()) {
        return None;
    }
    let from_capture = || {
        let (stdout, stderr) = read_task_output_capture(record, capture_directory).ok()?;
        let stdout = std::str::from_utf8(&stdout).ok()?;
        let stderr = std::str::from_utf8(&stderr).ok()?;
        Some(progress::failure_observation(stdout, stderr))
    };
    let observation = from_capture();
    if let Some(uncertainty) = &record.cleanup_uncertainty {
        let mut observation = observation.unwrap_or_default();
        observation.cleanup_phase = Some(progress::ReportedCleanupPhase::from_recorded_phase(
            uncertainty.phase.split(';').next().unwrap_or_default(),
        ));
        Some(observation)
    } else {
        observation
    }
}

fn workspace_cleanup_diagnostic(record: &VerificationExecutionRecord) -> String {
    let Some(uncertainty) = &record.cleanup_uncertainty else {
        return "Cargo test process cleanup evidence unavailable".to_owned();
    };
    format!(
        "Cargo test process cleanup is uncertain: {}",
        progress::cleanup_diagnostic(uncertainty, record)
    )
}

#[cfg(any(target_os = "linux", test))]
fn libtest_passes(stdout: &str) -> Option<String> {
    let mut lines = stdout.lines().filter(|l| !l.is_empty());
    let count = lines
        .next()?
        .strip_prefix("running ")?
        .strip_suffix(" tests")?
        .parse::<usize>()
        .ok()?;
    if !(1..=2048).contains(&count) {
        return None;
    }
    let mut names = BTreeSet::new();
    let mut passed = Vec::new();
    for _ in 0..count {
        let (name, status) = lines.next()?.strip_prefix("test ")?.split_once(" ... ")?;
        if !progress::valid_failed_case(name) || !names.insert(name) {
            return None;
        }
        match status {
            "ok" => passed.push(name),
            x if x == "ignored" || x.starts_with("ignored, ") => (),
            _ => return None,
        }
    }
    let summary = format!(
        "test result: ok. {} passed; 0 failed; {} ignored; 0 measured; 0 filtered out; finished in ",
        passed.len(),
        count - passed.len()
    );
    let duration = lines.next()?.strip_prefix(&summary)?.strip_suffix('s')?;
    let valid_duration = duration.split_once('.').is_some_and(|(seconds, fraction)| {
        !seconds.is_empty()
            && seconds.bytes().all(|byte| byte.is_ascii_digit())
            && fraction.len() == 2
            && fraction.bytes().all(|byte| byte.is_ascii_digit())
    });
    if passed.is_empty() || !valid_duration || lines.next().is_some() {
        return None;
    }
    let names = passed.join("\n");
    (names.len() <= 131072).then_some(names)
}

#[cfg(target_os = "linux")]
pub(crate) fn observed_repository_passes(report: &Value) -> Option<Vec<&str>> {
    let group = report["groups"]
        .as_array()?
        .iter()
        .find(|row| row["package"] == "cockpit-repository" && row["kind"] == "lib")?;
    if group["state"] != "passed"
        || group["args"] != json!(["--lib"])
        || group["processExitCode"] != 0
        || group["timedOut"] != false
        || !group["terminationSignal"].is_null()
    {
        return None;
    }
    let text = group["diagnostic"].as_str()?;
    if text.is_empty() || text.len() > 131072 {
        return None;
    }
    let mut names = BTreeSet::new();
    for name in text.split('\n') {
        if !progress::valid_failed_case(name) || !names.insert(name) || names.len() > 2048 {
            return None;
        }
    }
    Some(names.into_iter().collect())
}

#[cfg(target_os = "linux")]
fn admit_passed_target(id: &str, names: &str, remaining: usize) -> Option<usize> {
    if !owned_failure::valid_id(id) || names.is_empty() || names.len() > 8192 {
        return None;
    }
    // Account for both the name payload and the per-name and per-group JSON framing.
    remaining.checked_sub(4 * names.len() + id.len() + 192)
}

#[cfg(target_os = "linux")]
pub(crate) fn observed_test_target_passes(report: &Value) -> Vec<Value> {
    let Some(groups) = report["groups"].as_array() else {
        return Vec::new();
    };
    let mut remaining = 64 * 1024;
    let mut output = Vec::new();
    for group in groups {
        let Some((id, package, kind, target)) = (|| {
            Some((
                group["id"].as_str()?,
                group["package"].as_str()?,
                group["kind"].as_str()?,
                group["name"].as_str()?,
            ))
        })() else {
            continue;
        };
        if !matches!(kind, "test" | "bin")
            || id != format!("{package}/{kind}/{target}")
            || group["args"] != json!([format!("--{kind}"), target])
            || group["state"] != "passed"
            || group["exitCode"] != 0
            || group["processExitCode"] != 0
            || !group["failureReason"].is_null()
            || group["timedOut"] != false
            || !group["terminationSignal"].is_null()
        {
            continue;
        }
        let Some(names) = group["diagnostic"].as_str() else {
            continue;
        };
        let Some(next) = admit_passed_target(id, names, remaining) else {
            continue;
        };
        let mut unique = BTreeSet::new();
        if !names
            .split('\n')
            .all(|name| progress::valid_failed_case(name) && unique.insert(name))
        {
            continue;
        }
        remaining = next;
        output.push(json!({"id":id, "state":"passed", "exitCode":0, "names":unique}));
    }
    output
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn observed_test_targets_require_complete_passes_and_respect_the_budget() {
    let group = json!({
        "id":"example/test/normal", "package":"example", "kind":"test", "name":"normal",
        "args":["--test", "normal"], "state":"passed", "exitCode":0, "processExitCode":0,
        "timedOut":false, "terminationSignal":null, "diagnostic":"ordinary::ok"
    });
    let mut bin = group.clone();
    bin["kind"] = json!("bin");
    bin["id"] = json!("example/bin/normal");
    bin["args"] = json!(["--bin", "normal"]);
    let observed = observed_test_target_passes(&json!({"groups":[group.clone(),bin]}));
    assert_eq!(observed.len(), 2);
    assert_eq!(observed[0]["names"], json!(["ordinary::ok"]));
    assert_eq!(observed[1]["id"], "example/bin/normal");
    for (key, value) in [
        ("diagnostic", Value::Null),
        ("diagnostic", json!("ordinary::ok\nordinary::ok")),
        ("diagnostic", json!("a".repeat(8193))),
        ("timedOut", json!(true)),
        ("processExitCode", json!(1)),
    ] {
        let mut incomplete = group.clone();
        incomplete[key] = value;
        assert!(observed_test_target_passes(&json!({"groups":[incomplete]})).is_empty());
    }
    assert!(admit_passed_target("example/test/normal", "ordinary::ok", 1).is_none());
}

#[test]
fn repository_passes_require_complete_unique_library_output() {
    let output = "running 2 tests\ntest a::first ... ok\ntest a::second ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    assert_eq!(libtest_passes(output).as_deref(), Some("a::first"));
    for invalid in [
        output.replace("second", "first"),
        output.replace(" ... ok", " ... FAILED"),
        output.replace("0 filtered", "1 filtered"),
        output.replace("1 ignored", "0 ignored"),
        output.replace("a::first", "a first"),
        format!("{output}{output}"),
        output.replace("0.01s", ""),
        output.replace("0.01s", "value1s"),
    ] {
        assert!(libtest_passes(&invalid).is_none());
    }
}

fn warning_diagnostics(
    group: &TestGroup,
    record: &VerificationExecutionRecord,
    capture_directory: &Path,
    _observation: Option<&mut Option<String>>,
) -> std::result::Result<
    Option<amendment_partition::PartitionEvidence>,
    (GroupFailureReason, anyhow::Error),
> {
    let (stdout, stderr) = group_output(record, capture_directory)
        .map_err(|error| (GroupFailureReason::CaptureUnavailable, error))?;
    let partition_evidence = if record.passed {
        amendment_partition::validate_stdout(&group.id, &stdout)
            .map_err(|error| (GroupFailureReason::EvidenceUnconfirmed, error))?
    } else {
        None
    };
    let diagnostics = crate::no_warnings::warning_diagnostics(&format!("{stdout}\n{stderr}"));
    if diagnostics.is_empty() {
        #[cfg(target_os = "linux")]
        if record.passed
            && let Some(observation) = _observation
        {
            let kind = group.kind.as_str();
            let repository_library =
                group.package == "cockpit-repository" && kind == "lib" && group.args == ["--lib"];
            if repository_library || matches!(kind, "test" | "bin") {
                *observation = libtest_passes(&stdout);
            }
        }
        return Ok(partition_evidence);
    }
    let kind = if diagnostics
        .iter()
        .any(|line| crate::no_warnings::is_incomplete(line))
    {
        GroupFailureReason::CaptureUnavailable
    } else {
        GroupFailureReason::WarningDetected
    };
    Err((
        kind,
        anyhow::anyhow!(
            "Cargo test emitted a warning or incomplete diagnostic capture: {}",
            diagnostics.join("\n")
        ),
    ))
}

fn group_output(
    record: &VerificationExecutionRecord,
    capture_directory: &Path,
) -> Result<(String, String)> {
    let (stdout, stderr) = if record.task_output_capture.is_some() {
        read_task_output_capture(record, capture_directory)?
    } else {
        if record.stdout_truncated || record.stderr_truncated {
            bail!("complete Cargo test log is required; captured output was truncated")
        }
        (
            decode_hex(&record.stdout_hex).context("decode Cargo stdout")?,
            decode_hex(&record.stderr_hex).context("decode Cargo stderr")?,
        )
    };
    Ok((
        String::from_utf8(stdout).context("Cargo stdout is not UTF-8")?,
        String::from_utf8(stderr).context("Cargo stderr is not UTF-8")?,
    ))
}

fn read_task_output_capture(
    record: &VerificationExecutionRecord,
    directory: &Path,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let capture = record
        .task_output_capture
        .as_ref()
        .context("task output capture record is missing")?;
    if capture.max_bytes == 0
        || capture.max_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES
        || !capture.complete
        || !capture.stdout.complete
        || !capture.stderr.complete
        || capture.stdout.failure.is_some()
        || capture.stderr.failure.is_some()
    {
        bail!("complete task output capture is required")
    }
    let total_bytes = capture
        .stdout
        .bytes_written
        .checked_add(capture.stderr.bytes_written)
        .context("task output capture byte count overflowed")?;
    if total_bytes > capture.max_bytes {
        bail!("task output capture exceeded its byte budget")
    }
    let (stdout_path, stderr_path) = task_output_capture_paths(directory, &record.node_id);
    let stdout = read_captured_task_stream(&stdout_path, &capture.stdout, capture.max_bytes)?;
    let stderr = read_captured_task_stream(&stderr_path, &capture.stderr, capture.max_bytes)?;
    Ok((stdout, stderr))
}

fn read_captured_task_stream(
    path: &Path,
    stream: &cockpit_verification::CapturedOutputStream,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).context("inspect task output capture file")?;
    if !metadata.file_type().is_file() || metadata.len() != stream.bytes_written {
        bail!("task output capture file does not match its typed record")
    }
    if metadata.len() > max_bytes {
        bail!("task output capture file exceeds its byte budget")
    }
    let bytes = fs::read(path).context("read task output capture file")?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    if digest != stream.sha256 {
        bail!("task output capture file digest does not match its typed record")
    }
    Ok(bytes)
}

fn decode_hex(value: &str) -> Result<Vec<u8>> {
    if !value.len().is_multiple_of(2) {
        bail!("hex byte sequence has an incomplete pair")
    }
    value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let text = std::str::from_utf8(pair).context("hex byte pair is not ASCII")?;
            u8::from_str_radix(text, 16).context("hex byte pair is invalid")
        })
        .collect()
}

fn group_failure_exit(record: &VerificationExecutionRecord, exit_code: Option<i32>) -> i32 {
    if record.timed_out {
        return 124;
    }
    if !record.spawned {
        return 127;
    }
    exit_code.unwrap_or_else(|| record.termination_signal.map_or(1, |signal| 128 + signal))
}

fn command_output_tail(record: &VerificationExecutionRecord, capture_directory: &Path) -> String {
    let (stdout, stderr) = record
        .task_output_capture
        .as_ref()
        .and_then(|_| read_task_output_capture(record, capture_directory).ok())
        .unwrap_or_else(|| {
            (
                decode_hex(&record.stdout_hex).unwrap_or_default(),
                decode_hex(&record.stderr_hex).unwrap_or_default(),
            )
        });
    let mut combined = String::from_utf8_lossy(&stdout).into_owned();
    if !combined.is_empty() && !stderr.is_empty() {
        combined.push('\n');
    }
    combined.push_str(&String::from_utf8_lossy(&stderr));
    if let Some(uncertainty) = &record.cleanup_uncertainty {
        combined.push_str("\ncleanup uncertainty: ");
        combined.push_str(&serde_json::to_string(uncertainty).unwrap_or_default());
    }
    tail(&combined, 12000)
}

fn tail(value: &str, maximum_bytes: usize) -> String {
    let start = value
        .char_indices()
        .rev()
        .find_map(|(index, _)| {
            (value.len().saturating_sub(index) >= maximum_bytes).then_some(index)
        })
        .unwrap_or(0);
    value[start..].to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostedPackageCoverageDecision {
    pub workspace_members: Vec<String>,
    pub target_inventory: Vec<HostedPackageTarget>,
    pub hosted_runtime_executed: Vec<String>,
    pub coverage_required: Vec<String>,
    pub metadata_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostedPackageTarget {
    pub package: String,
    pub name: String,
    pub kinds: Vec<String>,
    pub test: bool,
}

pub(crate) struct HostedPackageCoverageContext<'a> {
    pub metadata_bytes: &'a [u8],
    pub declarations: &'a [cockpit_repository::ResolvedDeclaredVerificationCommand],
    pub work_item_id: &'a str,
    pub runtime_digest: &'a str,
    pub repository_id: &'a str,
    pub snapshot_digest: &'a str,
    pub contract_digest: &'a str,
    pub cargo_lock_present: bool,
    pub verification_state: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedFormalEvidence {
    work_item_id: String,
    passed: bool,
    runtime_digest: String,
    runtime_version: String,
    repository_id: String,
    repository_snapshot_digest: String,
    contract_digest: String,
    receipt: HostedFormalReceipt,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedFormalReceipt {
    work_item_id: String,
    passed: bool,
    runtime_digest: String,
    runtime_version: String,
    repository_id: String,
    nodes_planned: usize,
    nodes_executed: usize,
    nodes_reused: usize,
    results: Vec<HostedResult>,
    execution_records: Vec<HostedExecution>,
    plan_receipt: HostedPlanReceipt,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedResult {
    node_id: String,
    passed: bool,
    reused: bool,
    action: PlannedAction,
    satisfied_by: PlannedSatisfaction,
    #[serde(default)]
    timed_out: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedExecution {
    node_id: String,
    command_digest: String,
    spawned: bool,
    passed: bool,
    exit_code: Option<i32>,
    #[serde(default)]
    timed_out: bool,
    termination_signal: Option<i32>,
    cleanup_uncertainty: Option<Value>,
    stdout: Option<String>,
    stderr: Option<String>,
    stdout_truncated: Option<bool>,
    stderr_truncated: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostedPlanReceipt {
    work_item_id: String,
    repository_id: String,
    repository_snapshot_digest: String,
    executed_nodes: Vec<String>,
    reused_nodes: Vec<String>,
    coverage_manifest: Option<VerificationCoverageManifest>,
}

pub(crate) fn validate_hosted_package_coverage(
    formal: &Value,
    context: HostedPackageCoverageContext<'_>,
) -> Result<HostedPackageCoverageDecision> {
    let evidence: HostedFormalEvidence =
        serde_json::from_value(formal.clone()).context("decode hosted package evidence")?;
    let node_total = evidence
        .receipt
        .nodes_executed
        .checked_add(evidence.receipt.nodes_reused);
    if !evidence.passed
        || evidence.work_item_id != context.work_item_id
        || evidence.runtime_digest != context.runtime_digest
        || evidence.repository_id != context.repository_id
        || evidence.repository_snapshot_digest != context.snapshot_digest
        || evidence.contract_digest != context.contract_digest
        || !is_sha256(&evidence.contract_digest)
        || evidence.runtime_version.trim().is_empty()
        || evidence.receipt.work_item_id != evidence.work_item_id
        || !evidence.receipt.passed
        || evidence.receipt.runtime_digest != evidence.runtime_digest
        || evidence.receipt.runtime_version != evidence.runtime_version
        || evidence.receipt.repository_id != evidence.repository_id
        || evidence.receipt.nodes_planned != evidence.receipt.results.len()
        || node_total != Some(evidence.receipt.nodes_planned)
    {
        bail!("hosted package evidence identity or node accounting is inconsistent")
    }
    let plan = &evidence.receipt.plan_receipt;
    if plan.work_item_id != evidence.work_item_id
        || plan.repository_id != evidence.repository_id
        || plan.repository_snapshot_digest != evidence.repository_snapshot_digest
    {
        bail!("hosted package plan identity does not match the formal evidence")
    }
    let manifest = plan
        .coverage_manifest
        .as_ref()
        .context("hosted receipt does not contain a complete workspace coverage manifest")?;
    manifest.validate().map_err(anyhow::Error::msg)?;

    let metadata: Value =
        serde_json::from_slice(context.metadata_bytes).context("decode current Cargo metadata")?;
    let packages = metadata["packages"]
        .as_array()
        .context("current Cargo metadata has no package inventory")?;
    let workspace_ids = metadata["workspace_members"]
        .as_array()
        .context("current Cargo metadata has no workspace member inventory")?
        .iter()
        .map(|member| {
            member
                .as_str()
                .map(str::to_owned)
                .context("current Cargo workspace member identity is invalid")
        })
        .collect::<Result<BTreeSet<_>>>()?;
    if workspace_ids.is_empty() {
        bail!("current Cargo workspace member inventory is empty")
    }
    let mut package_ids = BTreeSet::new();
    let mut workspace_members = Vec::new();
    let mut target_inventory = Vec::new();
    for package in packages {
        if !package.get("source").is_none_or(Value::is_null) {
            continue;
        }
        let id = package["id"]
            .as_str()
            .context("current Cargo package identity is missing")?;
        let name = package["name"]
            .as_str()
            .filter(|name| valid_package_name(name))
            .context("current Cargo package name is invalid")?;
        if !workspace_ids.contains(id) || !package_ids.insert(id.to_owned()) {
            bail!("current Cargo package inventory is stale or duplicated")
        }
        workspace_members.push(name.to_owned());
        let targets = package["targets"]
            .as_array()
            .filter(|targets| !targets.is_empty())
            .context("current Cargo package has no target inventory")?;
        let mut package_targets = BTreeSet::new();
        for target in targets {
            let target_name = target["name"]
                .as_str()
                .filter(|name| valid_target_name(name))
                .context("current Cargo target name is invalid")?;
            let kinds = target["kind"]
                .as_array()
                .filter(|kinds| !kinds.is_empty())
                .context("current Cargo target kind inventory is invalid")?
                .iter()
                .map(|kind| {
                    kind.as_str()
                        .filter(|kind| !kind.trim().is_empty())
                        .map(str::to_owned)
                        .context("current Cargo target kind is invalid")
                })
                .collect::<Result<Vec<_>>>()?;
            if !package_targets.insert((target_name.to_owned(), kinds.clone())) {
                bail!("current Cargo target inventory is duplicated")
            }
            let test = target["test"]
                .as_bool()
                .context("current Cargo target test flag is invalid")?;
            target_inventory.push(HostedPackageTarget {
                package: name.to_owned(),
                name: target_name.to_owned(),
                kinds,
                test,
            });
        }
    }
    if package_ids != workspace_ids {
        bail!("current Cargo package inventory does not exactly match workspace members")
    }
    workspace_members.sort();
    if workspace_members.windows(2).any(|pair| pair[0] == pair[1]) {
        bail!("current Cargo workspace contains duplicate package names")
    }
    target_inventory.sort_by(|left, right| {
        (&left.package, &left.name, &left.kinds).cmp(&(&right.package, &right.name, &right.kinds))
    });

    let metadata_digest = format!("sha256:{:x}", Sha256::digest(context.metadata_bytes));
    let mut planning_args = vec![
        "metadata".to_owned(),
        "--no-deps".to_owned(),
        "--format-version".to_owned(),
        "1".to_owned(),
    ];
    if context.cargo_lock_present {
        planning_args.push("--locked".to_owned());
    }
    if manifest.planning_program != "cargo"
        || manifest.planning_args != planning_args
        || manifest.planning_processes_spawned != 1
        || manifest.metadata_digest != metadata_digest
        || manifest.workspace_members != workspace_members
    {
        bail!("hosted coverage manifest is stale or differs from current Cargo inventory")
    }

    let command_indices = context
        .declarations
        .iter()
        .enumerate()
        .filter(|(_, command)| {
            command.program == "cargo"
                && command
                    .args
                    .first()
                    .is_some_and(|argument| argument == "test")
        })
        .collect::<Vec<_>>();
    let [(command_index, declaration)] = command_indices.as_slice() else {
        bail!("hosted workspace coverage requires one unambiguous Cargo test declaration")
    };
    if declaration.node_id.is_some()
        || !complete_workspace_test_args(&declaration.args)
        || declaration.args != manifest.source_args
        || manifest.source_program != declaration.program
    {
        bail!("hosted workspace coverage does not match the current Contract command")
    }
    let expected_nodes = workspace_members
        .iter()
        .map(|member| format!("project-command-{command_index}-package-{member}"))
        .collect::<Vec<_>>();
    if manifest.node_ids != expected_nodes {
        bail!("hosted workspace package node inventory is incomplete or mismatched")
    }

    let mut results = BTreeMap::new();
    for result in &evidence.receipt.results {
        if !result.passed
            || result.timed_out
            || results.insert(result.node_id.as_str(), result).is_some()
        {
            bail!("hosted package verification results are failed or duplicated")
        }
    }
    let executed = plan
        .executed_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let reused = plan
        .reused_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if executed.len() != plan.executed_nodes.len()
        || reused.len() != plan.reused_nodes.len()
        || !executed.is_disjoint(&reused)
        || executed.union(&reused).copied().collect::<BTreeSet<_>>()
            != results.keys().copied().collect::<BTreeSet<_>>()
        || executed.len() != evidence.receipt.nodes_executed
        || reused.len() != evidence.receipt.nodes_reused
    {
        bail!("hosted package execution plan does not match its results")
    }
    let mut records = BTreeMap::new();
    for record in &evidence.receipt.execution_records {
        if records.insert(record.node_id.as_str(), record).is_some() {
            bail!("hosted package execution records contain duplicate nodes")
        }
    }
    if records.keys().copied().collect::<BTreeSet<_>>() != executed {
        bail!("hosted package execution records do not match executed nodes")
    }

    let command_digests = workspace_members
        .iter()
        .zip(&manifest.node_ids)
        .zip(&manifest.command_digests)
        .map(|((member, node), command_digest)| (node.as_str(), (member.as_str(), command_digest)))
        .collect::<BTreeMap<_, _>>();
    let expected_nodes = expected_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut hosted_runtime_executed = Vec::new();
    let mut coverage_required = Vec::new();
    for node in &expected_nodes {
        let result = results
            .get(node)
            .with_context(|| format!("hosted package result is missing: {node}"))?;
        let (package, command_digest) = command_digests
            .get(node)
            .copied()
            .context("hosted package manifest mapping is incomplete")?;
        if result.reused {
            if result.action != PlannedAction::Reuse
                || result.satisfied_by != PlannedSatisfaction::ReusedReceipt
                || records.contains_key(node)
            {
                bail!("hosted reused package evidence is inconsistent: {node}")
            }
            coverage_required.push(package.to_owned());
            continue;
        }
        let record = records
            .get(node)
            .with_context(|| format!("hosted executed package record is missing: {node}"))?;
        if result.action != PlannedAction::Execute
            || result.satisfied_by != PlannedSatisfaction::Execution
            || record.command_digest != *command_digest
            || !is_sha256(&record.command_digest)
            || !record.spawned
            || !record.passed
            || record.exit_code != Some(0)
            || record.timed_out
            || record.termination_signal.is_some()
            || record.cleanup_uncertainty.is_some()
        {
            bail!("hosted executed package evidence is inconsistent: {node}")
        }
        let stdout_complete =
            check_hosted_diagnostic(record.stdout.as_deref(), record.stdout_truncated)
                .with_context(|| format!("hosted package stdout rejected: {node}"))?;
        let stderr_complete =
            check_hosted_diagnostic(record.stderr.as_deref(), record.stderr_truncated)
                .with_context(|| format!("hosted package stderr rejected: {node}"))?;
        hosted_runtime_executed.push(package.to_owned());
        if !stdout_complete || !stderr_complete {
            coverage_required.push(package.to_owned());
        }
    }
    if context.verification_state == "reused" {
        hosted_runtime_executed.clear();
        coverage_required = workspace_members.clone();
    } else if context.verification_state != "passed" {
        bail!("hosted Runtime verification state is not passing")
    }
    hosted_runtime_executed.sort();
    hosted_runtime_executed.dedup();
    coverage_required.sort();
    coverage_required.dedup();
    Ok(HostedPackageCoverageDecision {
        workspace_members,
        target_inventory,
        hosted_runtime_executed,
        coverage_required,
        metadata_digest,
    })
}

fn check_hosted_diagnostic(encoded: Option<&str>, truncated: Option<bool>) -> Result<bool> {
    let Some(encoded) = encoded else {
        return Ok(false);
    };
    if !encoded
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        bail!("hosted package diagnostic hex is invalid");
    }
    let bytes = decode_hex(encoded).context("hosted package diagnostic hex is invalid")?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(error) if truncated == Some(true) && error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()])?
        }
        Err(error) => return Err(error).context("hosted package diagnostic is not UTF-8"),
    };
    if !crate::no_warnings::warning_diagnostics(text).is_empty() {
        bail!("hosted package output contains a warning");
    }
    Ok(truncated == Some(false))
}

fn complete_workspace_test_args(arguments: &[String]) -> bool {
    let base = if let Some(separator) = arguments.iter().position(|argument| argument == "--") {
        if !matches!(
            &arguments[separator + 1..],
            [serial] if serial == "--test-threads=1"
        ) && !matches!(
            &arguments[separator + 1..],
            [threads, count] if threads == "--test-threads" && count == "1"
        ) {
            return false;
        }
        &arguments[..separator]
    } else {
        arguments
    };
    if base.first().is_none_or(|program| program != "test") {
        return false;
    }
    let mut flags = BTreeSet::new();
    for argument in &base[1..] {
        if !matches!(
            argument.as_str(),
            "--workspace" | "--locked" | "--all-features" | "--all-targets" | "--quiet"
        ) || !flags.insert(argument.clone())
        {
            return false;
        }
    }
    flags.contains("--workspace")
}

fn is_sha256(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| cockpit_core::lower_hex::has_width(hex, &[64]))
}

pub(crate) fn run_package_selection(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let development = match (arguments.next(), arguments.next()) {
        (None, None) => false,
        (Some(flag), None) if flag == "--development-plan" => true,
        _ => {
            eprintln!("usage: __workspace-package-selection [--development-plan] < input.json");
            return 2;
        }
    };
    let result = (|| -> Result<()> {
        let input = std::io::stdin().lock();
        if development {
            let impact = serde_json::from_reader(input).context("invalid package impact input")?;
            let repository = std::env::current_dir()?.canonicalize()?;
            let plan = workspace_impact_plan(Path::new("cargo"), &repository, &impact);
            println!(
                "{}",
                serde_json::to_string(&development_package_choice(plan)?)?
            );
        } else {
            let selection = serde_json::from_reader(input)
                .context("invalid workspace package selection input")?;
            println!(
                "{}",
                serde_json::to_string(&select_affected_members(selection)?)?
            );
        }
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("{error:#}");
        return 1;
    }
    0
}

fn require_local_package_context() -> Result<()> {
    if [
        "AI_COCKPIT_VERIFICATION_RECEIPT",
        "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
    ]
    .into_iter()
    .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    {
        bail!(
            "hosted verification receipt context requires the receipt-aware package coverage gate"
        )
    }
    Ok(())
}

fn workspace_impact_plan(cargo: &Path, repo: &Path, impact: &Value) -> Result<Value> {
    let output = Command::new(cargo)
        .args([
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--all-features",
        ])
        .current_dir(repo)
        .output()
        .context("Cargo metadata resolution failed")?;
    if !output.status.success() {
        bail!("Cargo metadata resolution failed");
    }
    let bytes = cockpit_verification::text_normalization::normalize_text_line_endings(
        std::str::from_utf8(&output.stdout).context("Cargo metadata is not JSON")?,
    );
    workspace_impact_plan_from_metadata(repo, impact, &bytes)
}

fn run_development(mut arguments: Arguments) -> i32 {
    let report_path = arguments.report.clone();
    let mut report = ::serde_json::json!({"schemaVersion":1,"coverage":"development_partial","complete":false,"state":"failed","planned":[],"executed":[]});
    let consuming = arguments.plan.is_some();
    let result = (|| -> Result<()> {
        require_local_package_context()?;
        let root = arguments
            .repo
            .canonicalize()
            .context("resolve package test repository")?;
        let impact: Value = serde_json::from_slice(&read_regular_file(
            arguments.impact.as_ref().context("missing impact")?,
            "package impact",
        )?)?;
        let expected = workspace_impact_plan(&arguments.cargo, &root, &impact)?;
        let Some(plan) = arguments.plan.as_ref() else {
            report = expected;
            return Ok(());
        };
        let saved: Value = serde_json::from_slice(&read_regular_file(plan, "package plan")?)?;
        let stale = "package selection is stale, incomplete, or not a strict subset";
        if saved != expected {
            bail!("{stale}");
        }
        let (selected, all) = strict_subset_members(&expected)?.context(stale)?;
        report["planned"] = expected["selectedPackages"].clone();
        report["omitted"] = json!(
            all.iter()
                .filter(|name| !selected.contains(name))
                .collect::<Vec<_>>()
        );
        report["metadataDigest"] = expected["metadataDigest"].clone();
        report["impactReceiptDigest"] = expected["impactReceiptDigest"].clone();
        let (_, bytes) = current_workspace_metadata(&arguments.cargo, &root)
            .map_err(|_| anyhow::anyhow!("current package inventory is unavailable"))?;
        let metadata_bytes = development_json::selected_metadata(&bytes, selected)?;
        let absolute_report = std::path::absolute(&report_path)?;
        if let Some(parent) = absolute_report.parent() {
            fs::create_dir_all(parent)?;
        }
        let metadata_path = absolute_report.with_extension("metadata.json");
        let canonical_path = absolute_report.with_extension("canonical.json");
        fs::write(&metadata_path, metadata_bytes)?;
        arguments.metadata = Some(metadata_path);
        arguments.report = canonical_path.clone();
        arguments.impact = None;
        arguments.plan = None;
        let canonical = match execute(arguments) {
            Ok(value) => value,
            Err((_, _, value)) => value,
        };
        let mut encoded = serde_json::to_vec_pretty(&canonical)?;
        encoded.push(b'\n');
        let binding =
            required_tests::writer_binding(&root, &report_path, &impact, &saved, &encoded);
        if write_report_bytes(&canonical_path, Ok(encoded), 0) != 0 {
            bail!("write canonical package coverage report");
        }
        if let Some(binding) = binding {
            print!("{binding}");
        }
        if canonical["state"] != "passed" {
            let diagnostic = canonical["failureDiagnosticTail"]
                .as_str()
                .unwrap_or_default();
            let diagnostic = cockpit_verification::text_normalization::normalize_text_line_endings(
                &format!("{diagnostic}\n"),
            );
            let tail = diagnostic
                .char_indices()
                .rev()
                .nth(1999)
                .map_or(diagnostic.as_str(), |(start, _)| &diagnostic[start..]);
            bail!("canonical selected package coverage failed: {tail}");
        }
        if canonical["planned"] != expected["selectedPackages"]
            || canonical["executed"] != expected["selectedPackages"]
        {
            bail!("canonical package coverage is incomplete or mismatched");
        }
        report["executed"] = canonical["executed"].clone();
        report["canonicalReport"] = json!(
            canonical_path
                .canonicalize()
                .context("resolve written canonical package coverage report")?
        );
        report["state"] = json!("partial");
        Ok(())
    })();
    let code = if let Err(error) = result {
        report["diagnostic"] = json!(error.to_string());
        1
    } else {
        0
    };
    if consuming {
        write_report_bytes(&report_path, development_json::report_bytes(&report), code)
    } else {
        write_report(&report_path, &report, code)
    }
}

#[cfg(test)]
#[path = "workspace_package_runner/observer_admission_tests.rs"]
mod observer_admission_tests;

#[cfg(test)]
mod hosted_package_coverage_tests {
    use super::*;

    #[test]
    fn workspace_amendment_harness_reserves_exact_supported_group() {
        let selected = TestGroup {
            id: "cockpit-cli/test/contract_amendment_processes".into(),
            package: "cockpit-cli".into(),
            kind: "test".into(),
            name: "contract_amendment_processes".into(),
            args: vec!["--test".into(), "contract_amendment_processes".into()],
        };
        let groups = [
            selected.clone(),
            TestGroup {
                id: "other/test/contract_amendment_processes".into(),
                package: "other".into(),
                ..selected.clone()
            },
            TestGroup {
                id: "cockpit-cli/test/other".into(),
                name: "other".into(),
                args: vec!["--test".into(), "other".into()],
                ..selected.clone()
            },
            TestGroup {
                id: "cockpit-cli/bin/contract_amendment_processes".into(),
                kind: "bin".into(),
                args: vec!["--bin".into(), "contract_amendment_processes".into()],
                ..selected
            },
        ];
        for (host, workers, threads, expected) in [
            ("aarch64-unknown-linux-gnu", 2, 1, (1, 2)),
            ("x86_64-unknown-linux-gnu", 3, 1, (1, 3)),
            ("aarch64-unknown-linux-gnu", 1, 1, (1, 1)),
            ("aarch64-unknown-linux-gnu", 2, 4, (1, 2)),
            ("x86_64-unknown-linux-gnu", 3, 4, (1, 3)),
            ("x86_64-unknown-linux-musl", 2, 1, (1, 1)),
            ("aarch64-apple-darwin", 2, 1, (1, 2)),
            ("x86_64-apple-darwin", 2, 4, (1, 2)),
            ("x86_64-pc-windows-msvc", 2, 1, (1, 2)),
        ] {
            let context = ExecutionContext {
                cargo: Path::new("cargo"),
                repository: Path::new("."),
                host,
                cargo_runner_config: "fixture",
                groups: &groups,
                workers,
                test_threads: threads,
                timeout_seconds: 900,
            };
            for schedule in [
                TestGroupSchedule::FixedBatches,
                TestGroupSchedule::Independent,
            ] {
                let commands = execution_commands(&context, &BTreeSet::new(), schedule).unwrap();
                assert_eq!(commands.len(), groups.len());
                for (index, (command, group)) in commands.iter().zip(&groups).enumerate() {
                    let (effective_threads, slots) =
                        if index == 0 { expected } else { (threads, 1) };
                    assert_eq!(command.id, group.id);
                    assert!(command.args.ends_with(&[
                        group.args[0].clone(),
                        group.args[1].clone(),
                        "--".into(),
                        format!("--test-threads={effective_threads}"),
                    ]));
                    assert_eq!(command.timeout_seconds(), 900);
                    assert_eq!(command.resource_weight(), slots);
                }
            }
        }
    }

    #[test]
    fn linux_committed_scope_reserves_its_workspace_without_rescheduling_other_groups() {
        let exact = TestGroup {
            id: "cockpit-cli/test/committed_scope_admission".into(),
            package: "cockpit-cli".into(),
            kind: "test".into(),
            name: "committed_scope_admission".into(),
            args: vec!["--test".into(), "committed_scope_admission".into()],
        };
        let cross_wi = TestGroup {
            id: "cockpit-cli/test/cross_wi_candidate_preflight".into(),
            name: "cross_wi_candidate_preflight".into(),
            args: vec!["--test".into(), "cross_wi_candidate_preflight".into()],
            ..exact.clone()
        };
        let unrelated = TestGroup {
            package: "other".into(),
            id: "other/test/committed_scope_admission".into(),
            ..exact.clone()
        };
        let groups = [exact, cross_wi, unrelated];
        for (host, slots) in [
            ("x86_64-unknown-linux-gnu", 3),
            ("aarch64-unknown-linux-gnu", 3),
            ("aarch64-apple-darwin", 1),
            ("x86_64-pc-windows-msvc", 1),
        ] {
            let context = ExecutionContext {
                cargo: Path::new("cargo"),
                repository: Path::new("."),
                host,
                cargo_runner_config: "fixture",
                groups: &groups,
                workers: 3,
                test_threads: 2,
                timeout_seconds: 900,
            };
            for schedule in [
                TestGroupSchedule::Independent,
                TestGroupSchedule::FixedBatches,
            ] {
                let commands = execution_commands(&context, &BTreeSet::new(), schedule).unwrap();
                assert_eq!(commands.len(), 3);
                let threads = if slots == 3 { 1 } else { 2 };
                for command in &commands[..2] {
                    assert_eq!(command.resource_weight(), slots, "{}", command.id);
                    assert_eq!(
                        command.args.last().unwrap(),
                        &format!("--test-threads={threads}")
                    );
                    assert_eq!(command.timeout_seconds(), 900);
                }
                assert_eq!(commands[2].resource_weight(), 1);
                assert_eq!(commands[2].timeout_seconds(), 900);
            }
        }
    }

    #[test]
    fn workspace_workers_bind_test_launch_policy_in_both_schedules() {
        let groups = [TestGroup {
            id: "fixture".to_owned(),
            package: "fixture".to_owned(),
            kind: "lib".into(),
            name: "fixture".to_owned(),
            args: vec!["--lib".into()],
        }];
        let context = ExecutionContext {
            cargo: Path::new("cargo"),
            repository: Path::new("."),
            host: "x86_64-unknown-linux-gnu",
            cargo_runner_config: "target.x86_64-unknown-linux-gnu.runner=[]",
            groups: &groups,
            workers: 1,
            test_threads: 1,
            timeout_seconds: 15,
        };
        let mut expected = vec![
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            (
                "GIT_CONFIG_GLOBAL".into(),
                if cfg!(windows) { "NUL" } else { "/dev/null" }.into(),
            ),
        ];
        if cfg!(target_os = "macos") {
            let temp = if std::env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true") {
                std::path::PathBuf::from(
                    std::env::var_os("RUNNER_TEMP")
                        .filter(|value| !value.is_empty())
                        .expect("hosted runner temporary directory"),
                )
            } else {
                std::env::temp_dir()
            };
            expected.push((
                "TMPDIR".into(),
                temp.canonicalize().unwrap().into_os_string(),
            ));
        }
        for schedule in [
            TestGroupSchedule::FixedBatches,
            TestGroupSchedule::Independent,
        ] {
            let actual = execution_commands(&context, &BTreeSet::new(), schedule).unwrap();
            assert_eq!(actual.len(), 1);
            let cargo_options = actual[0].args.split(|arg| arg == "--").next().unwrap();
            for policy in ["--locked", "--offline"] {
                assert_eq!(
                    cargo_options
                        .iter()
                        .filter(|arg| arg.as_str() == policy)
                        .count(),
                    1,
                    "Workspace Cargo worker must bind {policy} before any harness argument"
                );
            }
            assert!(
                actual[0]
                    .args
                    .ends_with(&["--".into(), "--test-threads=1".into()])
            );
            let mut environment = expected.clone();
            if matches!(schedule, TestGroupSchedule::Independent) {
                environment.push(("WORKSPACE_TEST_SCHEDULE".into(), "fixed_batches".into()));
            }
            assert_eq!(actual[0], actual[0].clone().with_environment(environment));
            assert!(!actual[0].input_identity().clear_environment);
        }
    }

    #[cfg(unix)]
    #[test]
    fn scheduler_executes_only_uncovered_groups_with_the_expected_batch_order() {
        let groups = ["a", "b", "c", "d", "e"].map(|id| TestGroup {
            id: id.to_owned(),
            package: format!("package-{id}"),
            kind: "lib".into(),
            name: id.to_owned(),
            args: vec!["--lib".into()],
        });
        let context = ExecutionContext {
            cargo: Path::new("/bin/echo"),
            repository: Path::new("."),
            host: "x86_64-unknown-linux-gnu",
            cargo_runner_config: "target.x86_64-unknown-linux-gnu.runner=[]",
            groups: &groups,
            workers: 2,
            test_threads: 1,
            timeout_seconds: 15,
        };
        let covered = BTreeSet::from(["a", "d"]);
        let commands =
            execution_commands(&context, &covered, TestGroupSchedule::FixedBatches).unwrap();
        let independent =
            execution_commands(&context, &covered, TestGroupSchedule::Independent).unwrap();
        assert_eq!(independent.len(), commands.len());
        for (independent, fixed) in independent.iter().zip(&commands) {
            assert_eq!(independent.id, fixed.id);
            assert_eq!(independent.args, fixed.args);
            assert_eq!(independent.timeout_seconds(), fixed.timeout_seconds());
            assert!(independent.dependencies.is_empty());
        }
        assert_eq!(commands.len(), 3);
        for (command, expected) in commands.iter().zip(["b", "c", "e"]) {
            assert_eq!(command.id, expected);
            assert!(command.args.contains(&format!("package-{expected}")));
        }
        assert!(commands[0].dependencies.is_empty());
        assert!(commands[1].dependencies.is_empty());
        assert_eq!(commands[2].dependencies, ["b", "c"]);
        let receipt = cockpit_verification::execute_bounded(commands, 2)
            .expect("execute benign target probes");
        assert!(receipt.passed);
        assert_eq!(receipt.processes_spawned, 3);
        assert_eq!(receipt.nodes_reused, 0);
        assert_eq!(
            receipt
                .execution_records
                .iter()
                .map(|record| record.node_id.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["b", "c", "e"]),
        );
    }

    #[test]
    fn workspace_coverage_requires_complete_unfiltered_serial_test_arguments() {
        let accepted: &[&[&str]] = &[
            &["test", "--locked", "--workspace"],
            &[
                "test",
                "--workspace",
                "--quiet",
                "--all-targets",
                "--all-features",
                "--locked",
            ],
            &["test", "--workspace", "--", "--test-threads=1"],
            &["test", "--workspace", "--", "--test-threads", "1"],
        ];
        for arguments in accepted {
            let owned = arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect::<Vec<_>>();
            assert!(
                complete_workspace_test_args(&owned),
                "accepted arguments were rejected: {arguments:?}"
            );
        }

        let rejected: &[&[&str]] = &[
            &["test", "--locked"],
            &["test", "--workspace", "one_test"],
            &["test", "--workspace", "--", "one_test"],
            &["test", "--workspace", "--", "--test-threads=1", "--ignored"],
            &["test", "--workspace", "--", "--test-threads=2"],
            &["test", "--workspace", "--", "--test-threads=0"],
            &[
                "test",
                "--workspace",
                "--",
                "--test-threads=1",
                "--test-threads=1",
            ],
            &["test", "--workspace", "--workspace"],
            &["test", "--workspace", "--", "--test-threads=1", "--"],
            &["test", "--workspace", "--unknown-cargo-option"],
            &["test", "--workspace", "--", "--unknown-test-option"],
            &["test", "--workspace", "--package", "package-a"],
        ];
        for arguments in rejected {
            let owned = arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect::<Vec<_>>();
            assert!(
                !complete_workspace_test_args(&owned),
                "filtered arguments were accepted: {arguments:?}"
            );
        }
    }

    fn metadata() -> Vec<u8> {
        br#"{"packages":[{"id":"path+file:///fixture/alpha#alpha@0.1.0","name":"alpha","source":null,"targets":[{"kind":["lib"],"name":"alpha","test":true}]},{"id":"path+file:///fixture/beta#beta@0.1.0","name":"beta","source":null,"targets":[{"kind":["lib"],"name":"beta","test":true}]}],"workspace_members":["path+file:///fixture/alpha#alpha@0.1.0","path+file:///fixture/beta#beta@0.1.0"]}"#.to_vec()
    }

    fn digest(bytes: &[u8]) -> String {
        format!("sha256:{:x}", Sha256::digest(bytes))
    }

    fn receipt() -> Value {
        let metadata = metadata();
        let alpha = "project-command-2-package-alpha";
        let beta = "project-command-2-package-beta";
        let alpha_digest = digest(b"alpha command");
        let beta_digest = digest(b"beta command");
        json!({
            "workItemId":"WI-SYNTHETIC-COVERAGE",
            "passed":true,
            "runtimeDigest":digest(b"synthetic runtime"),
            "runtimeVersion":"0.0.0-synthetic",
            "repositoryId":digest(b"synthetic repository"),
            "repositorySnapshotDigest":digest(b"synthetic snapshot"),
            "contractDigest":digest(b"synthetic contract"),
            "receipt":{
                "workItemId":"WI-SYNTHETIC-COVERAGE",
                "passed":true,
                "runtimeDigest":digest(b"synthetic runtime"),
                "runtimeVersion":"0.0.0-synthetic",
                "repositoryId":digest(b"synthetic repository"),
                "nodesPlanned":2,
                "nodesExecuted":1,
                "nodesReused":1,
                "results":[
                    {"nodeId":alpha,"passed":true,"reused":false,"action":"execute","satisfiedBy":"execution"},
                    {"nodeId":beta,"passed":true,"reused":true,"action":"reuse","satisfiedBy":"reused_receipt"}
                ],
                "executionRecords":[
                    {"nodeId":alpha,"commandDigest":alpha_digest,"timeoutSeconds":600,"spawned":true,"passed":true,"exitCode":0,"stdout":"","stderr":"","stdoutTruncated":false,"stderrTruncated":false,"timedOut":false,"terminationSignal":null}
                ],
                "planReceipt":{
                    "workItemId":"WI-SYNTHETIC-COVERAGE",
                    "repositoryId":digest(b"synthetic repository"),
                    "repositorySnapshotDigest":digest(b"synthetic snapshot"),
                    "executedNodes":[alpha],
                    "reusedNodes":[beta],
                    "coverageManifest":{
                        "schemaVersion":1,
                        "sourceProgram":"cargo",
                        "sourceArgs":["test","--locked","--workspace"],
                        "planningProgram":"cargo",
                        "planningArgs":["metadata","--no-deps","--format-version","1","--locked"],
                        "planningProcessesSpawned":1,
                        "metadataDigest":digest(&metadata),
                        "workspaceMembers":["alpha","beta"],
                        "nodeIds":[alpha,beta],
                        "commandDigests":[alpha_digest,beta_digest]
                    }
                }
            }
        })
    }

    fn declarations() -> Vec<cockpit_repository::ResolvedDeclaredVerificationCommand> {
        vec![
            cockpit_repository::ResolvedDeclaredVerificationCommand {
                node_id: Some("project-command-0".into()),
                program: "cargo".into(),
                args: vec!["fmt".into(), "--all".into(), "--".into(), "--check".into()],
            },
            cockpit_repository::ResolvedDeclaredVerificationCommand {
                node_id: Some("project-command-1".into()),
                program: "cargo".into(),
                args: vec![
                    "clippy".into(),
                    "--locked".into(),
                    "--workspace".into(),
                    "--all-targets".into(),
                    "--all-features".into(),
                    "--".into(),
                    "-D".into(),
                    "warnings".into(),
                ],
            },
            cockpit_repository::ResolvedDeclaredVerificationCommand {
                node_id: None,
                program: "cargo".into(),
                args: vec!["test".into(), "--locked".into(), "--workspace".into()],
            },
        ]
    }

    #[test]
    fn accepts_complete_bound_synthetic_coverage_like_legacy_verifier() {
        let evidence = receipt();
        let metadata = metadata();
        let coverage = validate_hosted_package_coverage(
            &evidence,
            HostedPackageCoverageContext {
                metadata_bytes: &metadata,
                declarations: &declarations(),
                work_item_id: "WI-SYNTHETIC-COVERAGE",
                runtime_digest: &digest(b"synthetic runtime"),
                repository_id: &digest(b"synthetic repository"),
                snapshot_digest: &digest(b"synthetic snapshot"),
                contract_digest: &digest(b"synthetic contract"),
                cargo_lock_present: true,
                verification_state: "passed",
            },
        )
        .expect("complete synthetic package coverage");
        assert_eq!(coverage.workspace_members, vec!["alpha", "beta"]);
        assert_eq!(
            coverage.target_inventory,
            vec![
                HostedPackageTarget {
                    package: "alpha".into(),
                    name: "alpha".into(),
                    kinds: vec!["lib".into()],
                    test: true,
                },
                HostedPackageTarget {
                    package: "beta".into(),
                    name: "beta".into(),
                    kinds: vec!["lib".into()],
                    test: true,
                },
            ]
        );
        assert_eq!(coverage.hosted_runtime_executed, vec!["alpha"]);
        assert_eq!(coverage.coverage_required, vec!["beta"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn actual_local_receipt_records_round_trip_through_hosted_coverage_validation() {
        let mut envelope = receipt();
        let nodes = [
            "project-command-2-package-alpha",
            "project-command-2-package-beta",
        ];
        let commands = nodes
            .into_iter()
            .map(|node| {
                VerificationCommand::new(
                    node,
                    "/bin/true",
                    vec![],
                    VerificationReusePolicy::NeverReuse,
                )
                .with_timeout_seconds(5)
            })
            .collect();
        let mut produced = cockpit_verification::execute_bounded(commands, 1).unwrap();
        assert_eq!(produced.processes_spawned, 2);
        let mut plan = envelope["receipt"]["planReceipt"].clone();
        let mut manifest: VerificationCoverageManifest =
            serde_json::from_value(plan["coverageManifest"].clone()).unwrap();
        manifest.command_digests = produced
            .execution_records
            .iter()
            .map(|record| record.command_digest.clone())
            .collect();
        plan["coverageManifest"] = json!(manifest);
        plan["executedNodes"] = json!(nodes);
        plan["reusedNodes"] = json!([]);
        produced.work_item_id = Some("WI-SYNTHETIC-COVERAGE".into());
        produced.runtime_digest = Some(digest(b"synthetic runtime"));
        produced.runtime_version = Some("0.0.0-synthetic".into());
        produced.repository_id = Some(digest(b"synthetic repository"));
        envelope["receipt"] = json!(produced);
        envelope["receipt"]["planReceipt"] = plan;
        let decision = validate_hosted_package_coverage(
            &envelope,
            HostedPackageCoverageContext {
                metadata_bytes: &metadata(),
                declarations: &declarations(),
                work_item_id: "WI-SYNTHETIC-COVERAGE",
                runtime_digest: &digest(b"synthetic runtime"),
                repository_id: &digest(b"synthetic repository"),
                snapshot_digest: &digest(b"synthetic snapshot"),
                contract_digest: &digest(b"synthetic contract"),
                cargo_lock_present: true,
                verification_state: "passed",
            },
        )
        .unwrap();
        assert_eq!(decision.hosted_runtime_executed, ["alpha", "beta"]);
        assert!(decision.coverage_required.is_empty());
    }

    #[test]
    fn rejects_partial_stale_or_mismatched_coverage_before_reuse() {
        let metadata = metadata();
        let declarations = declarations();
        let validate_with_state = |evidence: &Value, verification_state: &str| {
            validate_hosted_package_coverage(
                evidence,
                HostedPackageCoverageContext {
                    metadata_bytes: &metadata,
                    declarations: &declarations,
                    work_item_id: "WI-SYNTHETIC-COVERAGE",
                    runtime_digest: &digest(b"synthetic runtime"),
                    repository_id: &digest(b"synthetic repository"),
                    snapshot_digest: &digest(b"synthetic snapshot"),
                    contract_digest: &digest(b"synthetic contract"),
                    cargo_lock_present: true,
                    verification_state,
                },
            )
        };
        let validate = |evidence: &Value| validate_with_state(evidence, "passed");
        let mut missing_member = receipt();
        missing_member["receipt"]["planReceipt"]["coverageManifest"]["workspaceMembers"] =
            json!(["alpha"]);
        assert!(validate(&missing_member).is_err());
        let mut stale_metadata = receipt();
        stale_metadata["receipt"]["planReceipt"]["coverageManifest"]["metadataDigest"] =
            json!(digest(b"stale metadata"));
        assert!(validate(&stale_metadata).is_err());
        let mut wrong_target = receipt();
        wrong_target["receipt"]["planReceipt"]["coverageManifest"]["nodeIds"][1] =
            json!("project-command-0-package-other");
        assert!(validate(&wrong_target).is_err());
        let mut wrong_command = receipt();
        wrong_command["receipt"]["executionRecords"][0]["commandDigest"] =
            json!(digest(b"different command"));
        assert!(validate(&wrong_command).is_err());
        let mut wrong_snapshot = receipt();
        wrong_snapshot["repositorySnapshotDigest"] = json!(digest(b"new snapshot"));
        assert!(validate(&wrong_snapshot).is_err());
        let mut wrong_work_item = receipt();
        wrong_work_item["workItemId"] = json!("WI-OTHER-SYNTHETIC");
        assert!(validate(&wrong_work_item).is_err());
        let mut wrong_runtime = receipt();
        wrong_runtime["runtimeDigest"] = json!(digest(b"other runtime"));
        assert!(validate(&wrong_runtime).is_err());
        let mut wrong_repository = receipt();
        wrong_repository["repositoryId"] = json!(digest(b"other repository"));
        assert!(validate(&wrong_repository).is_err());
        let mut wrong_contract = receipt();
        wrong_contract["contractDigest"] = json!(digest(b"other contract"));
        assert!(validate(&wrong_contract).is_err());
        let mut partial_nodes = receipt();
        partial_nodes["receipt"]["nodesPlanned"] = json!(1);
        assert!(validate(&partial_nodes).is_err());
        let mut overflowing_nodes = receipt();
        overflowing_nodes["receipt"]["nodesExecuted"] = json!(usize::MAX);
        assert!(validate(&overflowing_nodes).is_err());
        assert!(validate_with_state(&receipt(), "pending").is_err());
        let mut incomplete = receipt();
        let record = incomplete["receipt"]["executionRecords"][0]
            .as_object_mut()
            .unwrap();
        record.remove("stdout");
        record.insert("stderr".into(), json!("e282"));
        record.insert("stderrTruncated".into(), json!(true));
        let partial = validate(&incomplete).expect("incomplete capture schedules fresh coverage");
        assert_eq!(partial.hosted_runtime_executed, vec!["alpha"]);
        assert_eq!(partial.coverage_required, vec!["alpha", "beta"]);

        for (stderr, truncated) in [
            ("e282", false),
            ("efaaFF", true),
            ("ff", true),
            ("7761726e696e673a20646961676e6f737469630ae282", true),
        ] {
            incomplete["receipt"]["executionRecords"][0]["stderr"] = json!(stderr);
            incomplete["receipt"]["executionRecords"][0]["stderrTruncated"] = json!(truncated);
            assert!(validate(&incomplete).is_err(), "{stderr}");
        }
        let reused = validate_with_state(&receipt(), "reused").expect("reused Runtime state");
        assert!(reused.hosted_runtime_executed.is_empty());
        assert_eq!(reused.coverage_required, vec!["alpha", "beta"]);
    }
}
