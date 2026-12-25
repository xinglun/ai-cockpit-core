use serde_json::Value;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "managed_verification_prerequisite_rule.rs"]
mod prerequisite_rule;
use prerequisite_rule::{
    admit_prerequisite_observation, managed_action_from_token, managed_action_matches,
    managed_status_decision, prepared_blocker_from_token, prepared_blocker_is_held,
    prerequisite_deadline_open,
};

const PREREQUISITE_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;

enum PrerequisiteObservation<T, E> {
    Admitted(T),
    NativeFailure(E),
    Expired,
}

#[derive(Clone, Copy)]
enum ManagedAction {
    RunVerification,
    RunPreflight,
    Other,
}

#[derive(Clone, Copy)]
enum PreparedBlocker {
    RetryHeld,
    Other,
}

struct ManagedStatus<'a> {
    work_item: &'a str,
    safe_actions: Vec<ManagedAction>,
    blockers: Vec<PreparedBlocker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ManagedStatusDecision {
    Invalid,
    Held,
    VerificationReady,
    PreflightAllowed,
    NotAdmitted,
}

fn managed_status_projection(value: &Value) -> Option<ManagedStatus<'_>> {
    let work_item = value.get("workItemId")?.as_str()?;
    let safe_actions = value
        .get("safeActions")?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(|token| managed_action_from_token!(token)))
        .collect::<Option<Vec<_>>>()?;
    let blockers = value
        .get("blockers")?
        .as_array()?
        .iter()
        .map(|item| {
            item.as_str().map(|token| {
                prepared_blocker_from_token!(
                    token,
                    cockpit_protocol::PREPARED_START_RETRY_HOLD_BLOCKER
                )
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ManagedStatus {
        work_item,
        safe_actions,
        blockers,
    })
}

fn has_managed_action(actions: &[ManagedAction], expected: ManagedAction) -> bool {
    actions
        .iter()
        .copied()
        .any(|action| managed_action_matches!(action, expected))
}

fn has_prepared_retry_hold(blockers: &[PreparedBlocker]) -> bool {
    blockers
        .iter()
        .copied()
        .any(|blocker| prepared_blocker_is_held!(blocker))
}

pub(crate) fn managed_status_decision_for_value(
    value: &Value,
    requested: &str,
) -> ManagedStatusDecision {
    let observation = managed_status_projection(value);
    managed_status_decision!(
        observation.as_ref(),
        requested,
        has_managed_action,
        has_prepared_retry_hold
    )
}

fn managed_status_decision_for_bytes(bytes: &[u8], requested: &str) -> ManagedStatusDecision {
    if cockpit_protocol::strict_json::reject_duplicate_json_keys(bytes).is_err() {
        return ManagedStatusDecision::Invalid;
    }
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return ManagedStatusDecision::Invalid;
    };
    managed_status_decision_for_value(&value, requested)
}

#[derive(Clone, Copy)]
enum RuntimePhase {
    Validate,
    ReadStatus,
    Preflight,
    ReadStatusAfterPreflight,
    RepositoryPrechecks,
    Verify,
}

impl RuntimePhase {
    fn label(self) -> &'static str {
        match self {
            Self::Validate => "validate",
            Self::ReadStatus => "status before preflight",
            Self::Preflight => "preflight",
            Self::ReadStatusAfterPreflight => "status after preflight",
            Self::RepositoryPrechecks => "repository prechecks",
            Self::Verify => "verify",
        }
    }

    fn captures(self) -> bool {
        matches!(
            self,
            Self::Validate | Self::ReadStatus | Self::ReadStatusAfterPreflight
        )
    }
}

#[derive(Clone, Debug)]
struct Request {
    runtime: PathBuf,
    repository: PathBuf,
    work_item: String,
    task_caller: Option<PathBuf>,
    verify_options: Vec<OsString>,
    prerequisite_budget: Duration,
    plan_only: bool,
    prechecks: Prechecks,
}

#[derive(Clone, Copy, Debug)]
enum Prechecks {
    Native,
    Source,
}

pub(crate) const COMMAND_NAME: &str = "verify-managed";

const USAGE: &str = "ai-cockpit verify-managed --runtime <approved-binary> --repo <source-root> --work-item <id> [--task-caller <path>] [--workers <count>] [--stage <stage>] [--timeout-seconds <seconds>] [--base-revision <revision>] [--plan-only]";

const VALUE_ARGUMENTS: &[(&str, &str, &str, bool)] = &[
    (
        "runtime",
        "approved-binary",
        "Executable Runtime explicitly selected for verification",
        true,
    ),
    ("repo", "source-root", "Root of the source checkout", true),
    ("work-item", "id", "Work Item to verify", true),
    (
        "task-caller",
        "path",
        "Explicit request-scoped caller metadata",
        false,
    ),
    ("workers", "count", "Number of verification workers", false),
    (
        "stage",
        "stage",
        "Verification stage passed to the selected Runtime",
        false,
    ),
    (
        "timeout-seconds",
        "seconds",
        "Verification timeout passed to the selected Runtime",
        false,
    ),
    (
        "base-revision",
        "revision",
        "Base revision passed to the selected Runtime",
        false,
    ),
];
const PLAN_ONLY: &str = "--plan-only";

pub(crate) fn help_command() -> clap::Command {
    let mut command = clap::Command::new(COMMAND_NAME)
        .about("Validate and verify a managed Work Item using an explicitly selected Runtime, or show its execution plan")
        .override_usage(USAGE);
    for &(flag, value, description, required) in VALUE_ARGUMENTS {
        command = command.arg(
            clap::Arg::new(if flag == "task-caller" {
                "task_caller"
            } else {
                flag
            })
            .long(flag)
            .value_name(value)
            .help(description)
            .required(required),
        );
    }
    command.arg(
        clap::Arg::new("plan-only")
            .long(PLAN_ONLY.trim_start_matches("--"))
            .action(clap::ArgAction::SetTrue)
            .help("Show the execution plan without performing verification"),
    )
}

pub(crate) fn print_help() -> i32 {
    match help_command().print_long_help() {
        Ok(()) => {
            println!();
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

#[derive(Debug)]
struct Invocation {
    status: i32,
    stdout: Vec<u8>,
}

type Invoke<'a> = dyn FnMut(&Path, &[OsString], RuntimePhase) -> Result<Invocation, String> + 'a;

pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments: Vec<_> = arguments.collect();
    if matches!(arguments.as_slice(), [arg] if arg == "--help" || arg == "-h") {
        return print_help();
    }
    run_with_prechecks(arguments.into_iter(), Prechecks::Native)
}

pub fn run_with_source_prechecks(arguments: impl Iterator<Item = OsString>) -> i32 {
    let arguments: Vec<_> = arguments.collect();
    if matches!(arguments.as_slice(), [arg] if arg == "--help" || arg == "-h") {
        return print_help();
    }
    run_with_prechecks(arguments.into_iter(), Prechecks::Source)
}

fn run_with_prechecks(arguments: impl Iterator<Item = OsString>, prechecks: Prechecks) -> i32 {
    let request = match parse_request(arguments) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    if !runtime_is_executable(&request.runtime) {
        eprintln!(
            "selected Runtime is not executable: {}",
            request.runtime.display()
        );
        return 2;
    }
    let repository = match request.repository.canonicalize() {
        Ok(path) if path.is_dir() => path,
        _ => {
            eprintln!("repository is not a directory");
            return 2;
        }
    };
    if request.work_item.is_empty()
        || !request
            .work_item
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        eprintln!("unsafe Work Item ID");
        return 2;
    }
    let request = Request {
        repository,
        prechecks,
        ..request
    };
    let Some(deadline) = Instant::now().checked_add(request.prerequisite_budget) else {
        eprintln!("managed verification prerequisite deadline cannot be represented");
        return 2;
    };
    let mut invoke = |runtime: &Path, arguments: &[OsString], phase| {
        if matches!(phase, RuntimePhase::Verify)
            && !request.plan_only
            && !prerequisite_deadline_open!(Instant::now(), deadline)
        {
            return Err("managed verification prerequisite deadline expired before verification; inspect the Work Item before retrying; verification was not started".into());
        }
        invoke_runtime(runtime, arguments, phase, deadline)
    };
    run_request(
        &request,
        &mut invoke,
        &mut io::stderr(),
        report_managed_rule_pre_push_destination,
        crate::repository_precheck::run_managed_source_prechecks,
        run_pre_push_regressions,
    )
}

fn parse_request(arguments: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let mut runtime = None;
    let mut repository = None;
    let mut work_item = None;
    let mut task_caller = None;
    let mut plan_only = false;
    let mut prerequisite_budget =
        Duration::from_secs(cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS);
    let mut verify_options = Vec::new();
    let mut seen = HashSet::new();
    let mut arguments = arguments.peekable();
    while let Some(argument) = arguments.next() {
        let flag = argument
            .to_str()
            .ok_or_else(|| "managed verification arguments must be UTF-8".to_string())?;
        if !seen.insert(flag.to_string()) {
            return Err(format!("duplicate managed verification argument: {flag}"));
        }
        if flag != PLAN_ONLY
            && !flag
                .strip_prefix("--")
                .is_some_and(|name| VALUE_ARGUMENTS.iter().any(|(flag, _, _, _)| *flag == name))
        {
            return Err(format!("unsupported managed verification argument: {flag}"));
        }
        if flag == PLAN_ONLY {
            plan_only = true;
            verify_options.push(argument);
            continue;
        }
        let value = arguments
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))?;
        if value.is_empty() || value.to_string_lossy().starts_with("--") {
            return Err(format!("missing value for {flag}"));
        }
        match flag {
            "--runtime" => runtime = Some(PathBuf::from(value)),
            "--repo" => repository = Some(PathBuf::from(value)),
            "--work-item" => {
                work_item = Some(
                    value
                        .into_string()
                        .map_err(|_| "Work Item ID must be UTF-8".to_string())?,
                )
            }
            "--task-caller" => task_caller = Some(PathBuf::from(value)),
            "--timeout-seconds" => {
                let seconds = value
                    .to_str()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|seconds| {
                        (1..=cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS).contains(seconds)
                    })
                    .ok_or(
                        "managed verification timeout must be an integer from 1 to 900 seconds",
                    )?;
                prerequisite_budget = Duration::from_secs(seconds);
                verify_options.push(argument);
                verify_options.push(value);
            }
            "--workers" | "--stage" | "--base-revision" => {
                verify_options.push(argument);
                verify_options.push(value);
            }
            _ => return Err(format!("unsupported managed verification argument: {flag}")),
        }
    }
    Ok(Request {
        runtime: runtime.ok_or_else(|| format!("usage: {USAGE}"))?,
        repository: repository.ok_or_else(|| format!("usage: {USAGE}"))?,
        work_item: work_item.ok_or_else(|| format!("usage: {USAGE}"))?,
        task_caller,
        verify_options,
        prerequisite_budget,
        plan_only,
        prechecks: Prechecks::Native,
    })
}

fn runtime_is_executable(path: &Path) -> bool {
    cockpit_verification::executable_probe::is_executable_regular_file_following_links(path)
}

fn run_request(
    request: &Request,
    invoke: &mut Invoke<'_>,
    stderr: &mut dyn Write,
    observe_rule_destination: impl FnOnce(&Path, &str, &mut dyn Write) -> i32,
    run_source_prechecks: impl FnOnce(&Path) -> i32,
    run_pre_push: impl FnOnce(&Path, &str) -> i32,
) -> i32 {
    let mut caller_options = Vec::new();
    if let Some(caller) = &request.task_caller {
        caller_options.extend([
            OsString::from("--task-caller"),
            caller.as_os_str().to_owned(),
        ]);
    }
    let mut verification = vec![
        OsString::from("verify"),
        OsString::from("--repo"),
        request.repository.as_os_str().to_owned(),
        OsString::from("--work-item"),
        OsString::from(&request.work_item),
    ];
    verification.extend(caller_options.iter().cloned());
    verification.extend(request.verify_options.iter().cloned());
    if request.plan_only {
        return invoke_code(
            invoke,
            &request.runtime,
            &verification,
            RuntimePhase::Verify,
            stderr,
        );
    }

    let mut validation = vec![
        OsString::from("work-item"),
        OsString::from("validate"),
        OsString::from("--repo"),
        request.repository.as_os_str().to_owned(),
        OsString::from("--id"),
        OsString::from(&request.work_item),
    ];
    validation.extend(caller_options.iter().cloned());
    validation.push(OsString::from("--json"));
    let result = match invoke_capture(
        invoke,
        &request.runtime,
        &validation,
        RuntimePhase::Validate,
        stderr,
    ) {
        Ok(result) => result,
        Err(code) => return code,
    };
    if !valid_validation_report(&result.stdout) {
        let _ = stderr.write_all(&result.stdout);
        if !result.stdout.ends_with(b"\n") {
            let _ = writeln!(stderr);
        }
        let _ = writeln!(
            stderr,
            "canonical planning validation has errors or an invalid report"
        );
        return 1;
    }

    let mut status = match read_status(
        request,
        &caller_options,
        invoke,
        RuntimePhase::ReadStatus,
        stderr,
    ) {
        Ok(status) => status,
        Err(code) => return code,
    };
    let mut decision = managed_status_decision_for_bytes(&status.stdout, &request.work_item);
    if decision == ManagedStatusDecision::PreflightAllowed {
        let contract = request
            .repository
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", request.work_item));
        if !regular_non_symlink(&contract) {
            let _ = writeln!(
                stderr,
                "active Contract is missing or unsafe: {}",
                contract.display()
            );
            return 1;
        }
        let mut preflight = vec![
            OsString::from("preflight"),
            OsString::from("--repo"),
            request.repository.as_os_str().to_owned(),
            OsString::from("--contract"),
            contract.into_os_string(),
        ];
        preflight.extend(caller_options.iter().cloned());
        let code = invoke_code(
            invoke,
            &request.runtime,
            &preflight,
            RuntimePhase::Preflight,
            stderr,
        );
        if code != 0 {
            return code;
        }
        status = match read_status(
            request,
            &caller_options,
            invoke,
            RuntimePhase::ReadStatusAfterPreflight,
            stderr,
        ) {
            Ok(status) => status,
            Err(code) => return code,
        };
        decision = managed_status_decision_for_bytes(&status.stdout, &request.work_item);
    }
    let paused = decision == ManagedStatusDecision::Held;
    if decision != ManagedStatusDecision::VerificationReady {
        let _ = stderr.write_all(&status.stdout);
        if !status.stdout.ends_with(b"\n") {
            let _ = writeln!(stderr);
        }
        if paused {
            let _ = writeln!(
                stderr,
                "Prepared start is paused; resolve the reported blocker before explicitly retrying this Work Item"
            );
        } else if decision == ManagedStatusDecision::Invalid {
            let _ = writeln!(
                stderr,
                "Runtime returned an incomplete or mismatched Work Item status; verification was not started"
            );
        } else {
            let _ = writeln!(stderr, "Runtime does not admit Work Item verification");
        }
        return 1;
    }

    let code = observe_rule_destination(&request.repository, &request.work_item, stderr);
    if code != 0 {
        return code;
    }
    let code = match request.prechecks {
        Prechecks::Native => invoke_code(
            invoke,
            &request.runtime,
            &[
                OsString::from("__repository-prechecks"),
                OsString::from("--repo"),
                request.repository.as_os_str().to_owned(),
            ],
            RuntimePhase::RepositoryPrechecks,
            stderr,
        ),
        Prechecks::Source => run_source_prechecks(&request.repository),
    };
    if code != 0 {
        return code;
    }
    let code = run_pre_push(&request.repository, &request.work_item);
    if code != 0 {
        let _ = writeln!(
            stderr,
            "affected pre-push regression did not pass; fix it and retry verification"
        );
        return code;
    }
    invoke_code(
        invoke,
        &request.runtime,
        &verification,
        RuntimePhase::Verify,
        stderr,
    )
}

fn report_managed_rule_pre_push_destination(
    repository: &Path,
    work_item: &str,
    stderr: &mut dyn Write,
) -> i32 {
    use cockpit_repository::governance::declared_rule_review::observe_managed_rule_pre_push_destination;
    match observe_managed_rule_pre_push_destination(repository, work_item) {
        Ok(Some(_)) => {
            let _ = writeln!(
                stderr,
                "managed_rule_destination_observed: configured branch identified; publication not authorized"
            );
            0
        }
        Ok(None) => 0,
        Err(error) => {
            let _ = writeln!(stderr, "{error}");
            1
        }
    }
}

fn run_pre_push_regressions(repository: &Path, work_item: &str) -> i32 {
    match check_pre_push_regressions(repository, work_item) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("affected pre-push regression: {error:#}");
            1
        }
    }
}

fn check_pre_push_regressions(repository: &Path, work_item: &str) -> anyhow::Result<i32> {
    use anyhow::{Context, ensure};
    use cockpit_repository::pre_push_regression_plan;
    use cockpit_verification::gate_plan::NativeExecutionHost;
    let host = NativeExecutionHost::current();
    let plan = pre_push_regression_plan(repository, work_item)?;
    for check in &plan.checks {
        if !check.can_execute_on(host) {
            let platform = check
                .required_native_label()
                .context("native-scoped regression has no native requirement")?;
            eprintln!(
                "Affected regression {} pending native {platform} execution",
                check.id
            );
            continue;
        }
        eprintln!("Affected regression {}: {}", check.id, check.reason);
        let (code, diagnostic) = crate::repository_gate_inventory::preflight::run_cargo_test_check(
            &check.id,
            repository,
            check.arguments().into_iter().map(OsString::from).collect(),
            900,
        )?;
        if code != 0 {
            eprintln!("Affected regression {} failed: {diagnostic}", check.id);
            return Ok(code);
        }
        eprintln!("Affected regression {} passed", check.id);
    }
    if !plan.checks.is_empty() {
        ensure!(
            pre_push_regression_plan(repository, work_item)? == plan,
            "source changed while running affected checks; refresh the plan and verify again"
        );
    }
    Ok(0)
}

fn read_status(
    request: &Request,
    caller_options: &[OsString],
    invoke: &mut Invoke<'_>,
    phase: RuntimePhase,
    stderr: &mut dyn Write,
) -> Result<Invocation, i32> {
    let mut status = vec![
        OsString::from("work-item"),
        OsString::from("status"),
        OsString::from("--repo"),
        request.repository.as_os_str().to_owned(),
        OsString::from("--id"),
        OsString::from(&request.work_item),
    ];
    status.extend(caller_options.iter().cloned());
    status.push(OsString::from("--json"));
    invoke_capture(invoke, &request.runtime, &status, phase, stderr)
}

fn invoke_capture(
    invoke: &mut Invoke<'_>,
    runtime: &Path,
    arguments: &[OsString],
    phase: RuntimePhase,
    stderr: &mut dyn Write,
) -> Result<Invocation, i32> {
    match invoke(runtime, arguments, phase) {
        Ok(result) => {
            if result.status != 0 {
                return Err(result.status);
            }
            Ok(result)
        }
        Err(error) => {
            let _ = writeln!(stderr, "{error}");
            Err(127)
        }
    }
}

fn invoke_code(
    invoke: &mut Invoke<'_>,
    runtime: &Path,
    arguments: &[OsString],
    phase: RuntimePhase,
    stderr: &mut dyn Write,
) -> i32 {
    match invoke(runtime, arguments, phase) {
        Ok(result) => result.status,
        Err(error) => {
            let _ = writeln!(stderr, "{error}");
            127
        }
    }
}

fn valid_validation_report(bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    value
        .get("findings")
        .and_then(Value::as_array)
        .is_some_and(|findings| {
            findings.iter().all(|finding| {
                finding
                    .get("severity")
                    .and_then(Value::as_str)
                    .is_some_and(|severity| severity != "error")
            })
        })
}

fn regular_non_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
}

fn invoke_runtime(
    runtime: &Path,
    arguments: &[OsString],
    phase: RuntimePhase,
    deadline: Instant,
) -> Result<Invocation, String> {
    let mut command = Command::new(runtime);
    command.args(arguments);
    if matches!(phase, RuntimePhase::Verify) {
        let status = command.status().map_err(|error| error.to_string())?;
        return Ok(Invocation {
            status: status.code().unwrap_or(1),
            stdout: Vec::new(),
        });
    }
    let report = cockpit_agent::run_bounded_probe_until(
        command,
        deadline,
        PREREQUISITE_OUTPUT_LIMIT,
        PREREQUISITE_OUTPUT_LIMIT,
    );
    let output = match admit_prerequisite_observation!(Instant::now(), deadline, report) {
        PrerequisiteObservation::Admitted(output) => output,
        other => {
            let reason = match other {
                PrerequisiteObservation::NativeFailure(error) => error.to_string(),
                PrerequisiteObservation::Expired => {
                    "deadline: completion was observed after the shared prerequisite budget".into()
                }
                PrerequisiteObservation::Admitted(_) => unreachable!(),
            };
            return Err(format!(
                "managed verification prerequisite {} did not finish safely: {reason}; inspect the Work Item before retrying; verification was not started",
                phase.label()
            ));
        }
    };
    let _ = io::stderr().write_all(&output.stderr);
    if !phase.captures() {
        let _ = io::stdout().write_all(&output.stdout);
    }
    Ok(Invocation {
        status: output.status.code().unwrap_or(1),
        stdout: output.stdout,
    })
}

#[cfg(test)]
mod tests {
    fn run_without_regressions(
        request: &Request,
        invoke: &mut Invoke<'_>,
        stderr: &mut dyn Write,
        source: impl FnOnce(&Path) -> i32,
    ) -> i32 {
        run_request(request, invoke, stderr, |_, _, _| 0, source, |_, _| 0)
    }

    use super::{
        Invocation, Invoke, Prechecks, Request, RuntimePhase, Write, parse_request, run_request,
    };
    use std::ffi::OsString;
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    fn fixture() -> (TempDir, Request) {
        let directory = tempfile::tempdir().expect("repository fixture");
        let repository = directory
            .path()
            .canonicalize()
            .expect("canonical repository");
        let contract = repository.join(".ai/work-items/active/WI-PRECHECK.contract.json");
        fs::create_dir_all(contract.parent().expect("contract parent"))
            .expect("contract directory");
        fs::write(&contract, "{}").expect("contract file");
        let request = Request {
            runtime: PathBuf::from("/synthetic/runtime"),
            repository,
            work_item: "WI-PRECHECK".into(),
            task_caller: Some(PathBuf::from("/synthetic/caller.json")),
            verify_options: vec![OsString::from("--workers"), OsString::from("1")],
            prerequisite_budget: std::time::Duration::from_secs(900),
            plan_only: false,
            prechecks: Prechecks::Native,
        };
        (directory, request)
    }

    fn json_output(status: i32, value: &str) -> Invocation {
        Invocation {
            status,
            stdout: value.as_bytes().to_vec(),
        }
    }

    fn status(actions: &[&str]) -> String {
        format!(
            "{{\"workItemId\":\"WI-PRECHECK\",\"safeActions\":[{}],\"blockers\":[]}}",
            actions
                .iter()
                .map(|action| format!("\"{action}\""))
                .collect::<Vec<_>>()
                .join(",")
        )
    }

    fn names(calls: &[Vec<String>]) -> Vec<String> {
        calls.iter().map(|call| call[0].clone()).collect()
    }

    fn operation(arguments: &[String]) -> Option<&str> {
        if arguments.first().map(String::as_str) == Some("work-item") {
            arguments.get(1).map(String::as_str)
        } else {
            arguments.first().map(String::as_str)
        }
    }

    #[test]
    fn ready_verification_runs_validation_status_prechecks_then_verify() {
        let (_directory, request) = fixture();
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], phase: RuntimePhase| {
            let capture = phase.captures();
            let strings = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(strings.clone());
            assert_eq!(capture, calls.len() <= 2);
            Ok(match operation(&strings) {
                Some("validate") => json_output(0, "{\"findings\":[]}"),
                Some("status") => json_output(0, &status(&["run_verification"])),
                Some("verify") => json_output(0, ""),
                Some("__repository-prechecks") => json_output(0, ""),
                other => panic!("unexpected Runtime call: {other:?}"),
            })
        };
        let mut stderr = Vec::new();
        let code = run_without_regressions(&request, &mut invoke, &mut stderr, |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 0);
        assert_eq!(
            names(&calls),
            ["work-item", "work-item", "__repository-prechecks", "verify"]
        );
        assert_eq!(
            calls[0],
            [
                "work-item",
                "validate",
                "--repo",
                request.repository.to_str().unwrap(),
                "--id",
                "WI-PRECHECK",
                "--task-caller",
                "/synthetic/caller.json",
                "--json"
            ]
        );
        assert_eq!(calls[1][1], "status");
        assert_eq!(
            calls[2],
            [
                "__repository-prechecks",
                "--repo",
                request.repository.to_str().unwrap()
            ]
        );
        assert_eq!(
            calls[3],
            [
                "verify",
                "--repo",
                request.repository.to_str().unwrap(),
                "--work-item",
                "WI-PRECHECK",
                "--task-caller",
                "/synthetic/caller.json",
                "--workers",
                "1"
            ]
        );
    }

    #[test]
    fn preflight_is_inserted_only_when_status_admits_it() {
        let (_directory, request) = fixture();
        let mut calls = Vec::new();
        let mut statuses = [status(&["run_preflight"]), status(&["run_verification"])].into_iter();
        let mut invoke = |_: &Path, args: &[OsString], phase: RuntimePhase| {
            let capture = phase.captures();
            let strings = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(strings.clone());
            Ok(match operation(&strings) {
                Some("validate") => json_output(0, "{\"findings\":[]}"),
                Some("status") => json_output(0, &statuses.next().expect("status response")),
                Some("preflight") => {
                    assert!(!capture);
                    json_output(0, "")
                }
                Some("__repository-prechecks") | Some("verify") => json_output(0, ""),
                other => panic!("unexpected Runtime call: {other:?}"),
            })
        };
        let code = run_without_regressions(&request, &mut invoke, &mut io::sink(), |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 0);
        assert_eq!(
            names(&calls),
            [
                "work-item",
                "work-item",
                "preflight",
                "work-item",
                "__repository-prechecks",
                "verify"
            ]
        );
        assert_eq!(
            calls[2][4],
            request
                .repository
                .join(".ai/work-items/active/WI-PRECHECK.contract.json")
                .display()
                .to_string()
        );
    }

    fn invalid_contract_stops_before_preflight_and_verification(
        request: &Request,
    ) -> (i32, Vec<Vec<String>>, Vec<u8>) {
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
            let strings = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(strings.clone());
            Ok(match operation(&strings) {
                Some("validate") => json_output(0, "{\"findings\":[]}"),
                Some("status") => json_output(0, &status(&["run_preflight"])),
                Some("preflight") | Some("__repository-prechecks") | Some("verify") => {
                    json_output(0, "")
                }
                other => panic!("unexpected Runtime call: {other:?}"),
            })
        };
        let mut stderr = Vec::new();
        let code = run_without_regressions(request, &mut invoke, &mut stderr, |_| {
            panic!("unexpected source prechecks")
        });
        (code, calls, stderr)
    }

    #[test]
    fn missing_contract_is_rejected_before_preflight_and_verification() {
        let (_directory, request) = fixture();
        let contract = request
            .repository
            .join(".ai/work-items/active/WI-PRECHECK.contract.json");
        fs::remove_file(contract).expect("remove active Contract");
        let (code, calls, stderr) =
            invalid_contract_stops_before_preflight_and_verification(&request);
        assert_eq!(code, 1);
        assert_eq!(names(&calls), ["work-item", "work-item"]);
        assert!(String::from_utf8_lossy(&stderr).contains("active Contract is missing or unsafe"));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_to_empty_contract_is_rejected_before_preflight_and_verification() {
        let (_directory, request) = fixture();
        let contract = request
            .repository
            .join(".ai/work-items/active/WI-PRECHECK.contract.json");
        fs::remove_file(&contract).expect("remove active Contract");
        let target = request.repository.join("empty-contract-target.json");
        fs::write(&target, b"").expect("write empty Contract target");
        std::os::unix::fs::symlink(&target, &contract).expect("link active Contract path");
        let (code, calls, stderr) =
            invalid_contract_stops_before_preflight_and_verification(&request);
        assert_eq!(code, 1);
        assert_eq!(names(&calls), ["work-item", "work-item"]);
        assert!(String::from_utf8_lossy(&stderr).contains("active Contract is missing or unsafe"));
    }

    #[test]
    fn planning_validation_errors_stop_before_status_or_prechecks() {
        let (_directory, request) = fixture();
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
            calls.push(
                args.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
            );
            Ok(json_output(0, "{\"findings\":[{\"severity\":\"error\"}]}"))
        };
        let mut stderr = Vec::new();
        let code = run_without_regressions(&request, &mut invoke, &mut stderr, |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 1);
        assert_eq!(calls.len(), 1);
        assert!(
            String::from_utf8_lossy(&stderr).contains("canonical planning validation has errors")
        );
    }

    #[test]
    fn incomplete_prepared_status_cannot_launch_preflight_or_verification() {
        for raw in [
            r#"{"workItemId":"WI-PRECHECK","safeActions":["run_preflight"]}"#,
            r#"{"workItemId":"WI-PRECHECK","safeActions":["run_verification"],"blockers":null}"#,
            r#"{"workItemId":"WI-PRECHECK","safeActions":["run_preflight"],"blockers":[7]}"#,
            r#"{"workItemId":"WI-PRECHECK","safeActions":["run_verification",7],"blockers":[]}"#,
            r#"{"workItemId":"WI-PRECHECK","safeActions":["run_preflight"],"blockers":["prepared_start_retry_held"],"blockers":[]}"#,
            r#"{"workItemId":"WI-PRECHECK","workItemId":"WI-FOREIGN","safeActions":["run_verification"],"blockers":[]}"#,
        ] {
            let (_directory, request) = fixture();
            let mut calls = Vec::new();
            let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
                let strings = args
                    .iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                calls.push(strings.clone());
                Ok(match operation(&strings) {
                    Some("validate") => json_output(0, r#"{"findings":[]}"#),
                    Some("status") => json_output(0, raw),
                    _ => json_output(0, ""),
                })
            };
            let code = run_without_regressions(&request, &mut invoke, &mut io::sink(), |_| {
                panic!("unexpected source prechecks")
            });
            assert_ne!(code, 0, "{raw}");
            assert_eq!(names(&calls), ["work-item", "work-item"], "{raw}");
        }
    }

    #[test]
    fn denied_status_stops_before_prechecks_and_verification() {
        let (_directory, request) = fixture();
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
            let strings = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(strings.clone());
            Ok(match operation(&strings) {
                Some("validate") => json_output(0, "{\"findings\":[]}"),
                Some("status") => json_output(0, &status(&[])),
                other => panic!("unexpected Runtime call: {other:?}"),
            })
        };
        let code = run_without_regressions(&request, &mut invoke, &mut io::sink(), |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 1);
        assert_eq!(names(&calls), ["work-item", "work-item"]);
    }

    #[test]
    fn precheck_failure_exit_code_is_preserved_and_verify_does_not_run() {
        let (_directory, request) = fixture();
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
            let strings = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(strings.clone());
            Ok(match strings.first().map(String::as_str) {
                Some("work-item") if operation(&strings) == Some("validate") => {
                    json_output(0, "{\"findings\":[]}")
                }
                Some("work-item") => json_output(0, &status(&["run_verification"])),
                Some("__repository-prechecks") => json_output(23, ""),
                other => panic!("unexpected Runtime call: {other:?}"),
            })
        };
        let code = run_without_regressions(&request, &mut invoke, &mut io::sink(), |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 23);
        assert_eq!(
            names(&calls),
            ["work-item", "work-item", "__repository-prechecks"]
        );
    }

    #[test]
    fn source_precheck_failure_stops_the_public_route_before_verify() {
        let (_directory, mut request) = fixture();
        request.prechecks = Prechecks::Source;
        let mut calls = Vec::new();
        let mut invoke = |program: &Path, args: &[OsString], phase: RuntimePhase| {
            let capture = phase.captures();
            let args = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            calls.push(args.clone());
            assert_eq!(program, request.runtime);
            assert!(capture);
            match operation(&args) {
                Some("validate") => Ok(json_output(0, r#"{"findings":[]}"#)),
                Some("status") => Ok(json_output(0, &status(&["run_verification"]))),
                other => panic!("unexpected Runtime call: {other:?}"),
            }
        };
        let mut invoked_source = false;
        let source = |repository: &Path| {
            assert_eq!(repository, request.repository);
            invoked_source = true;
            23
        };
        assert_eq!(
            run_without_regressions(&request, &mut invoke, &mut io::sink(), source),
            23
        );
        assert!(invoked_source);
        assert_eq!(calls.len(), 2);
        assert_eq!(operation(&calls[0]), Some("validate"));
        assert_eq!(operation(&calls[1]), Some("status"));
    }

    #[test]
    fn failed_affected_regression_stops_after_admission_and_before_managed_verify() {
        let (_directory, request) = fixture();
        let events = std::cell::RefCell::new(Vec::new());
        let mut invoke = |_: &Path, args: &[OsString], _: RuntimePhase| {
            let args = args
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let name = operation(&args).unwrap();
            events.borrow_mut().push(name.to_owned());
            Ok(match name {
                "validate" => json_output(0, r#"{"findings":[]}"#),
                "status" => json_output(0, &status(&["run_verification"])),
                "__repository-prechecks" => json_output(0, ""),
                _ => panic!("project verification should not run"),
            })
        };
        let mut message = Vec::new();
        let code = run_request(
            &request,
            &mut invoke,
            &mut message,
            |_, _, _| 0,
            |_| panic!("unexpected source precheck"),
            |root, id| {
                assert_eq!(root, request.repository);
                assert_eq!(id, request.work_item);
                events.borrow_mut().push("affected".into());
                23
            },
        );
        assert_eq!(code, 23);
        assert_eq!(
            events.into_inner(),
            ["validate", "status", "__repository-prechecks", "affected"]
        );
        assert!(
            String::from_utf8(message)
                .unwrap()
                .contains("fix it and retry verification")
        );
    }

    #[test]
    fn plan_only_calls_only_verify_and_forwards_options() {
        let (_directory, mut request) = fixture();
        request.plan_only = true;
        request.verify_options.push(OsString::from("--plan-only"));
        let mut calls = Vec::new();
        let mut invoke = |_: &Path, args: &[OsString], phase: RuntimePhase| {
            let capture = phase.captures();
            calls.push(
                args.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
            );
            assert!(!capture);
            Ok(json_output(0, "plan"))
        };
        let code = run_without_regressions(&request, &mut invoke, &mut io::sink(), |_| {
            panic!("unexpected source prechecks")
        });
        assert_eq!(code, 0);
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0],
            [
                "verify",
                "--repo",
                request.repository.to_str().unwrap(),
                "--work-item",
                "WI-PRECHECK",
                "--task-caller",
                "/synthetic/caller.json",
                "--workers",
                "1",
                "--plan-only"
            ]
        );
    }

    #[test]
    fn parser_rejects_duplicate_and_unsupported_arguments() {
        let duplicate = parse_request(
            ["--repo", "one", "--repo", "two"]
                .into_iter()
                .map(OsString::from),
        );
        assert_eq!(
            duplicate.unwrap_err(),
            "duplicate managed verification argument: --repo"
        );
        let unsupported = parse_request(["--command", "anything"].into_iter().map(OsString::from));
        assert_eq!(
            unsupported.unwrap_err(),
            "unsupported managed verification argument: --command"
        );
    }
}
