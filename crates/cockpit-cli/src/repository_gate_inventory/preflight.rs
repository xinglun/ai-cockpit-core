use super::candidate::{CandidatePlan, MANIFEST, ShadowPolicy};
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use cockpit_cli::candidate_version::validate_candidate_snapshot;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    DevelopmentBaseSelection, ResourceFinalizationContext, superseded_review::HostedReview,
};
use cockpit_verification::{
    VerificationCommand, VerificationReusePolicy, task_output_capture_paths,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

mod captured_result;
mod registered_runner;
pub(crate) use captured_result::run_shared_cargo_test_check_with_executable;

#[derive(Parser)]
#[command(name = "ai-cockpit __candidate-preflight")]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    candidate: String,
    #[arg(long)]
    work_item: String,
    #[arg(long)]
    to_tag: String,
    #[arg(long)]
    base: Option<String>,
    #[arg(long, required_unless_present = "gate_plan_bin")]
    route_receipt: Option<PathBuf>,
    #[arg(long)]
    gate_plan_bin: Option<PathBuf>,
    #[arg(long)]
    pr_base: Option<String>,
    #[arg(long)]
    gate_bin: Option<PathBuf>,
    #[arg(long)]
    archive: Option<String>,
    #[arg(long, default_value = "600", value_parser = crate::native_gate_execution::parse_local_gate_timeout, help = "Per-check timeout in seconds, with fractional values for local batches only")]
    gate_timeout_seconds: Duration,
    #[arg(
        long,
        requires = "runtime_shadow_policy_sha256",
        help = "Absolute path to the trusted, prebuilt cockpit-runtime-shadow-policy"
    )]
    runtime_shadow_policy_bin: Option<PathBuf>,
    #[arg(
        long,
        requires = "runtime_shadow_policy_bin",
        help = "Expected SHA-256 supplied by the trusted build"
    )]
    runtime_shadow_policy_sha256: Option<String>,
    #[arg(long)]
    report: Option<PathBuf>,
    #[arg(long)]
    keep_worktree: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    state: Option<String>,
    base_revision: Option<String>,
    resource_context: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractGateReport {
    state: Option<String>,
    #[serde(default)]
    blockers: Vec<String>,
    #[serde(default)]
    unknowns: Vec<Value>,
    #[serde(default)]
    changed_paths: Vec<String>,
}

pub(crate) fn run_archive_transition(arguments: impl Iterator<Item = OsString>) -> i32 {
    #[derive(Parser)]
    struct Transition {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        source: String,
        #[arg(long)]
        archive: String,
        #[arg(long)]
        work_item: String,
    }

    let request = Transition::parse_from(
        std::iter::once(OsString::from("__candidate-archive-transition")).chain(arguments),
    );
    match cockpit_repository::validate_local_archive_transition(
        &request.repo,
        &request.work_item,
        &request.source,
        &request.archive,
    ) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("archive transition rejected: {error}");
            1
        }
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = Options::parse_from(
        std::iter::once(OsString::from("ai-cockpit __candidate-preflight")).chain(arguments),
    );
    match preflight(options) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(crate::run_git_bytes(
        repo,
        &args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(),
    )?)?)
}

fn tag_status(repo: &Path, tag: &str, candidate: &str) -> Result<Value> {
    let reference = format!("refs/tags/{tag}");
    let peeled = format!("{reference}^{{}}");
    let rows = git(repo, &["ls-remote", "origin", &reference, &peeled])
        .context("cannot read remote tags")?;
    let find = |name: &str| {
        rows.lines().find_map(|line| {
            let (commit, reference) = line.split_once('\t')?;
            (reference == name).then_some(commit)
        })
    };
    Ok(match (find(&reference), find(&peeled)) {
        (None, _) => json!({"state":"absent","peeledCommit":null}),
        (Some(_), Some(commit)) if commit == candidate => {
            json!({"state":"bound","peeledCommit":commit})
        }
        (Some(direct), peeled) => {
            json!({"state":"reserved","peeledCommit":peeled.unwrap_or(direct)})
        }
    })
}

fn temporary_checkout(
    repo: &Path,
    candidate: &str,
    keep: bool,
    check: impl FnOnce(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let directory = tempfile::Builder::new()
        .prefix("candidate-preflight.")
        .tempdir()?;
    let checkout = directory.path().join("candidate");
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["worktree", "add", "--detach"])
        .arg(&checkout)
        .arg(candidate)
        .output()?;
    ensure!(
        output.status.success(),
        "git worktree add failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let outcome = check(&checkout, directory.path());
    if keep {
        let _ = directory.keep();
        return outcome;
    }
    let cleanup = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["worktree", "remove", "--force"])
        .arg(&checkout)
        .output();
    match cleanup {
        Ok(output) if output.status.success() => outcome,
        cleanup => {
            let _ = directory.keep();
            let detail = match cleanup {
                Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                Err(error) => error.to_string(),
            };
            let error = format!("remove candidate checkout {}: {detail}", checkout.display());
            match outcome {
                Ok(()) => bail!("{error}"),
                Err(original) => Err(original.context(error)),
            }
        }
    }
}

pub(crate) fn run_check(
    id: &str,
    repo: &Path,
    executable: &OsStr,
    args: Vec<OsString>,
    timeout: u64,
) -> Result<(i32, String)> {
    run_check_with_evidence(id, repo, executable, args, timeout, false, false)
}

pub(crate) fn run_cargo_test_check(
    id: &str,
    repo: &Path,
    args: Vec<OsString>,
    timeout: u64,
) -> Result<(i32, String)> {
    run_cargo_test_check_with_executable(id, repo, OsStr::new("cargo"), args, timeout)
}

pub(crate) fn run_cargo_test_check_with_executable(
    id: &str,
    repo: &Path,
    executable: &OsStr,
    args: Vec<OsString>,
    timeout: u64,
) -> Result<(i32, String)> {
    run_check_with_evidence(id, repo, executable, args, timeout, true, false)
}

pub(crate) fn is_cargo_format_check(id: &str, args: &[String]) -> bool {
    use cockpit_verification::gate_plan::{
        WORKSPACE_FORMAT_COMMAND, WORKSPACE_FORMAT_ID, is_registered_workspace_format_command,
    };

    args == &WORKSPACE_FORMAT_COMMAND[1..]
        || (id == WORKSPACE_FORMAT_ID
            && is_registered_workspace_format_command(
                &std::iter::once("cargo".into())
                    .chain(args.iter().cloned())
                    .collect::<Vec<_>>(),
            ))
}

fn run_check_with_evidence(
    id: &str,
    repo: &Path,
    executable: &OsStr,
    args: Vec<OsString>,
    timeout: u64,
    require_tests: bool,
    shared_warning_policy: bool,
) -> Result<(i32, String)> {
    let capture = tempfile::tempdir()?;
    let executable = executable
        .to_str()
        .context("candidate executable path is not UTF-8")?;
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| anyhow::anyhow!("candidate check argument is not UTF-8"))
        })
        .collect::<Result<_>>()?;
    if require_tests
        && registered_runner::run_specialized(id, repo, executable, &args, timeout)?.is_some()
    {
        return Ok((0, String::new()));
    }
    let contract = if require_tests {
        ensure!(
            args.first().map(String::as_str) == Some("test"),
            "candidate regression {id} is not a Cargo test invocation"
        );
        for path in args
            .windows(2)
            .filter_map(|pair| (pair[0] == "--manifest-path").then_some(pair[1].as_str()))
            .chain(
                args.iter()
                    .filter_map(|argument| argument.strip_prefix("--manifest-path=")),
            )
        {
            let checkout = repo.canonicalize()?;
            let requested = checkout.join(path);
            ensure!(
                std::fs::symlink_metadata(&requested)?.is_file()
                    && requested.canonicalize()?.starts_with(&checkout),
                "candidate regression {id} manifest must be a regular file inside the checkout"
            );
        }
        Some(
            std::iter::once("cargo".to_owned())
                .chain(args.iter().cloned())
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    let args = if let Some(registered) = &contract
        && let Some(command) =
            crate::native_gate_execution::observer_gate::execution_command(repo, id, registered)?
    {
        command.into_iter().skip(1).collect()
    } else {
        args
    };
    let environment = contract.as_ref().map_or_else(
        || {
            if is_cargo_format_check(id, &args) {
                crate::native_gate_execution::registered_test_environment::for_pinned_cargo_format(
                    Path::new(executable),
                )
            } else {
                Ok(Vec::new())
            }
        },
        |argv| {
            crate::native_gate_execution::registered_test_environment::for_cargo_tests_with_executable(
                argv,
                Path::new(executable),
            )
        },
    )?;
    let (executable, args) = registered_runner::warning_wrapped(id, executable, args)?;
    let command =
        VerificationCommand::new(id, &executable, args, VerificationReusePolicy::NeverReuse)
            .with_current_dir(repo)
            .with_timeout_seconds(timeout)
            .with_environment(environment);
    let result = crate::native_gate_execution::run_supervised_command(command, capture.path())?;
    let [record] = result.execution_records.as_slice() else {
        bail!("candidate check {id} did not return one execution record");
    };
    ensure!(
        record.node_id == id,
        "candidate check record does not match {id}"
    );
    ensure!(
        !record.timed_out,
        "candidate check {id} timed out after {timeout}s"
    );
    ensure!(
        record.cleanup_uncertainty.is_none(),
        "candidate check {id} process cleanup is uncertain"
    );
    ensure!(record.spawned, "could not start candidate check {id}");
    captured_result::finish(
        id,
        capture.path(),
        record.task_output_capture.as_ref(),
        record.exit_code.unwrap_or(1),
        contract,
        shared_warning_policy,
    )
}

fn failed_libtest_names(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... FAILED"))
        .filter(|name| {
            !name.is_empty()
                && name.len() <= 256
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_:.-".contains(&byte))
        })
        .take(8)
        .collect()
}

fn failure_summary(stderr: &[u8], tests: &[&str]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    if tests.is_empty() {
        stderr.trim().to_owned()
    } else {
        format!(
            "failed Cargo tests: {}\n{}",
            tests.join(", "),
            stderr.trim()
        )
    }
}

fn require_captured_cargo_tests(id: &str, command: &[String], stdout: &[u8]) -> Result<()> {
    let content =
        std::str::from_utf8(stdout).context("candidate Cargo test stdout is not UTF-8")?;
    crate::cargo_test_evidence::require_execution(id, command, content)
        .map_err(|reason| anyhow::anyhow!("{reason}"))
}

fn plan_path(
    options: &Options,
    checkout: &Path,
    scratch: &Path,
    candidate: &str,
    base: Option<&str>,
    contract_path: Option<&str>,
) -> Result<PathBuf> {
    if let Some(path) = &options.route_receipt {
        return Ok(path.clone());
    }
    let runtime = options
        .gate_plan_bin
        .as_deref()
        .context("a gate-plan Runtime is required")?;
    let base = base.context("candidate gate plan requires a base revision")?;
    let receipt = scratch.join("route.json");
    let mut args = vec![
        "gate-plan".into(),
        "--repo".into(),
        checkout.into(),
        "--manifest".into(),
        checkout.join(MANIFEST).into(),
        "--base".into(),
        base.into(),
        "--head".into(),
        candidate.into(),
        "--stage".into(),
        "release".into(),
        "--risk".into(),
        "high".into(),
        "--receipt".into(),
        receipt.clone().into(),
    ];
    if let Some(contract_path) = contract_path {
        args.extend([
            OsString::from("--contract"),
            checkout.join(contract_path).into(),
        ]);
    }
    let (code, stderr) = run_check(
        "candidate_gate_plan",
        checkout,
        runtime.as_os_str(),
        args,
        options.gate_timeout_seconds.as_secs(),
    )?;
    ensure!(code == 0, "typed release route failed: {stderr}");
    Ok(receipt)
}

#[path = "candidate_pr_base_rule.rs"]
mod candidate_pr_base_rule;
use crate::{candidate_bound_merge_base, candidate_preflight_stages, resolve_candidate_pr_base};

fn observed_bound_pr_base(repo: &Path, candidate: &str, context: Option<&Value>) -> Result<String> {
    let context: ResourceFinalizationContext = serde_json::from_value(
        context
            .context("candidate Contract has no bound resourceContext")?
            .clone(),
    )
    .context("candidate Contract has an incomplete resourceContext")?;
    cockpit_protocol::validate_resource_finalization_context(&context)?;
    ensure!(
        !context.is_provisional(),
        "candidate Contract resourceContext is provisional"
    );
    let review = HostedReview::parse(&context.provider, &context.pull_request)
        .context("candidate Contract has no exact hosted review")?;
    let git = GitRepository::discover(repo)?;
    let selection = DevelopmentBaseSelection {
        remote: context.base_remote,
        branch: context.base_branch,
    };
    let remote = git
        .unique_fetch_remote_url(&selection.remote)
        .context("candidate PR base requires one configured fetch remote")?;
    ensure!(
        review.matches_configured_fetch_url(&remote),
        "candidate PR remote does not match the bound review"
    );
    ensure!(
        cockpit_repository::development_base_choices(repo)?.contains(&selection),
        "candidate PR base requires an exact configured remote-tracking branch"
    );
    let reference = format!("refs/remotes/{}/{}", selection.remote, selection.branch);
    cockpit_git::with_read_only_observation(|| {
        let tip = git.exact_commit_ref_bounded(&reference, CANDIDATE_PR_GIT_OUTPUT_BUDGET)?;
        candidate_bound_merge_base!(&tip, candidate, |observed_tip, observed_candidate| {
            git.unique_merge_base_bounded(
                observed_tip,
                observed_candidate,
                CANDIDATE_PR_GIT_OUTPUT_BUDGET,
            )?
            .context("candidate PR branch has no unique exact merge base")
        })
    })
}

const CANDIDATE_PR_GIT_OUTPUT_BUDGET: usize = 16 * 1024;

fn candidate_pr_base(
    repo: &Path,
    candidate: &str,
    explicit: Option<&str>,
    resource_context: Option<&Value>,
) -> Result<String> {
    resolve_candidate_pr_base!(
        explicit,
        |explicit| {
            cockpit_git::with_read_only_observation(|| {
                GitRepository::discover(repo)?
                    .resolve_commit_bounded(explicit, CANDIDATE_PR_GIT_OUTPUT_BUDGET)
                    .context("--pr-base must resolve to an exact local commit")
            })
        },
        observed_bound_pr_base(repo, candidate, resource_context)
            .context("provide an exact local --pr-base or restore the bound PR tracking branch")
    )
}

fn contract_gates(
    options: &Options,
    repo: &Path,
    checkout: &Path,
    scratch: &Path,
    candidate: &str,
    contract: (&str, &str, Option<&Value>),
    problems: &mut Vec<String>,
) -> Result<Value> {
    let (path, release_base, resource_context) = contract;
    let runtime = options
        .gate_bin
        .as_deref()
        .or(options.gate_plan_bin.as_deref())
        .context("candidate Contract gate requires a Runtime")?;
    let mut summaries = serde_json::Map::new();
    let pr_stage = match candidate_pr_base(
        repo,
        candidate,
        options.pr_base.as_deref(),
        resource_context,
    ) {
        Ok(base) => Some(("pr", base)),
        Err(error) => {
            let reason = format!("{error:#}");
            problems.push(format!("Contract-aware gate (pr stage) not run: {reason}"));
            summaries.insert(
                "pr".into(),
                json!({"state":"not_run","base":null,"reason":reason}),
            );
            None
        }
    };
    for (stage, base) in candidate_preflight_stages!(pr_stage, ("release", release_base.to_owned()))
        .into_iter()
        .flatten()
    {
        let destination = scratch.join(format!("contract-gate-{stage}.json"));
        let args = vec![
            "gate".into(),
            "--repo".into(),
            checkout.into(),
            "--contract".into(),
            checkout.join(path).into(),
            "--stage".into(),
            stage.into(),
            "--runner".into(),
            "hosted".into(),
            "--base-revision".into(),
            base.as_str().into(),
            "--report".into(),
            destination.clone().into(),
        ];
        let (code, stderr) = run_check(
            "candidate_contract_gate",
            checkout,
            runtime.as_os_str(),
            args,
            options.gate_timeout_seconds.as_secs(),
        )?;
        let mut summary = json!({"base":base,"exitCode":code});
        let mut detail = stderr;
        if destination.exists() {
            let report: ContractGateReport = serde_json::from_slice(&std::fs::read(&destination)?)
                .with_context(|| format!("read {stage}-stage Contract gate report"))?;
            let visible_paths = |mut paths: Vec<String>| {
                paths.retain(|path| !path.starts_with(".ai/"));
                paths.sort();
                paths
            };
            let seen = visible_paths(report.changed_paths);
            let base_commit = crate::resolve_git_revision(repo, &base)?;
            let expected = git(
                repo,
                &["diff", "--name-only", "-z", &base_commit, candidate, "--"],
            )?;
            let expected =
                visible_paths(expected.split_terminator('\0').map(str::to_owned).collect());
            if seen != expected {
                problems.push(format!("{stage}-stage gate saw different changed paths than git diff {base}..{candidate}"));
            }
            detail = if report.blockers.is_empty() {
                report.state.clone().unwrap_or(detail)
            } else {
                report.blockers.join(", ")
            };
            summary["state"] = json!(report.state);
            summary["blockers"] = json!(report.blockers);
            summary["unknowns"] = json!(report.unknowns);
            summary["changedPaths"] = json!(seen.len());
        }
        if code != 0 {
            problems.push(format!(
                "Contract-aware gate ({stage} stage) is blocked: {detail}"
            ));
        }
        summaries.insert(stage.into(), summary);
    }
    Ok(Value::Object(summaries))
}

fn preflight(mut options: Options) -> Result<i32> {
    if options.gate_timeout_seconds.subsec_nanos() != 0 {
        ensure!(
            options.gate_plan_bin.is_none()
                && options.gate_bin.is_none()
                && options.archive.is_none()
                && options.runtime_shadow_policy_bin.is_none(),
            "--gate-timeout-seconds requires a whole number of seconds with --gate-plan-bin, --gate-bin, --archive, or --runtime-shadow-policy-bin"
        );
    }
    let repo = options
        .repo
        .canonicalize()
        .context("resolve source repository")?;
    for path in [
        &mut options.route_receipt,
        &mut options.gate_plan_bin,
        &mut options.gate_bin,
        &mut options.report,
    ]
    .into_iter()
    .flatten()
    {
        *path = std::path::absolute(&*path)?;
    }
    ensure!(
        !options.work_item.is_empty()
            && options
                .work_item
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
        "invalid work-item identifier"
    );
    let candidate = crate::resolve_git_revision(&repo, &options.candidate)?;
    let parents = git(&repo, &["rev-list", "--parents", "-n", "1", &candidate])?;
    ensure!(
        options.to_tag.strip_prefix('v').is_some_and(|version| {
            version.split('.').count() == 3
                && version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        }),
        "to-tag must be a canonical semantic tag"
    );
    let version = match validate_candidate_snapshot(&repo, &candidate, &options.to_tag) {
        Ok(report) => serde_json::to_value(report)?,
        Err(error) => {
            json!({"version":null,"problems":[format!("candidate workspace version check failed: {error}")]})
        }
    };
    let mut problems = Vec::new();
    if parents.split_whitespace().count() != 2 {
        problems.push("candidate must be a single-parent finish commit".into());
    }
    let contract_path = format!(".ai/work-items/active/{}.contract.json", options.work_item);
    let contract = match git(&repo, &["show", &format!("{candidate}:{contract_path}")]) {
        Ok(blob) => {
            Some(serde_json::from_str::<Contract>(&blob).context("read candidate Contract")?)
        }
        Err(_) => {
            problems
                .push("candidate does not carry the active Contract (not a finish commit)".into());
            None
        }
    };
    if let Some(contract) = &contract {
        if contract.state.as_deref() != Some("implementation_active") {
            problems.push("candidate Contract is not implementation_active".into());
        }
        let keys = [
            "baseBranch",
            "baseRemote",
            "branch",
            "pullRequest",
            "provider",
            "worktree",
        ];
        if !contract.resource_context.as_ref().is_some_and(|context| {
            keys.iter().all(|key| {
                context[*key]
                    .as_str()
                    .is_some_and(|value| !value.is_empty() && !value.starts_with("pending"))
            })
        }) {
            problems
                .push("candidate Contract has no bound, non-provisional resourceContext".into());
        }
    }
    problems.extend(serde_json::from_value::<Vec<String>>(
        version["problems"].clone(),
    )?);
    let tag = tag_status(&repo, &options.to_tag, &candidate)?;
    if tag["state"] == "reserved" {
        problems.push(format!("tag {} is already reserved at {}; a tag is never moved or deleted (advance to the next patch version)",
            options.to_tag, tag["peeledCommit"].as_str().unwrap_or_default()));
    }
    let mut report = json!({"candidate":candidate,"toTag":options.to_tag,
        "softwareVersion":version["version"],"tag":tag});
    let base = options
        .base
        .as_deref()
        .or_else(|| contract.as_ref()?.base_revision.as_deref());
    temporary_checkout(
        &repo,
        &candidate,
        options.keep_worktree,
        |checkout, scratch| {
            let path = contract.as_ref().map(|_| contract_path.as_str());
            let receipt = plan_path(&options, checkout, scratch, &candidate, base, path)?;
            let mut plan = CandidatePlan::validate(checkout, &receipt, &candidate, None)
                .context("candidate gate inventory failed")?;
            let route = plan.route();
            report["route"] = json!({
                "receiptDigest":route.receipt_digest,
                "requiredGates":route.required_gate_ids.len(),
            });
            crate::local_repository_gates::project_legacy_quality_tier(&mut report["route"], route);
            let mut not_run = Vec::new();
            if let Some(path) = path
                && (options.gate_bin.is_some() || options.gate_plan_bin.is_some())
            {
                let base = base.context("candidate Contract gate requires a base revision")?;
                report["contractGates"] = contract_gates(
                    &options,
                    &repo,
                    checkout,
                    scratch,
                    &candidate,
                    (
                        path,
                        base,
                        contract
                            .as_ref()
                            .and_then(|contract| contract.resource_context.as_ref()),
                    ),
                    &mut problems,
                )?;
                plan = CandidatePlan::validate(
                    checkout,
                    &receipt,
                    &candidate,
                    Some(&route.receipt_digest),
                )
                .context("candidate execution binding changed after Contract checks")?;
            } else {
                not_run.push(json!({"id":"contract_aware_gate","reason":"no Runtime supplied (--gate-bin or --gate-plan-bin)"}));
            }
            let shadow = options
                .runtime_shadow_policy_bin
                .as_deref()
                .zip(options.runtime_shadow_policy_sha256.as_deref())
                .map(|(binary, digest)| ShadowPolicy { binary, digest });
            let batch = plan.execute(options.gate_timeout_seconds, shadow.as_ref())?;
            not_run.extend(batch.not_run);
            report["gates"] = json!(batch.gates);
            report["notRun"] = json!(not_run);
            report["launchedGateIds"] = json!(batch.launched);
            report["environment"] = json!({"bash":"not_applicable"});
            if let Some(archive) = &options.archive {
                let archive = crate::resolve_git_revision(&repo, archive)?;
                let args = vec![
                    "__candidate-archive-transition".into(),
                    "--repo".into(),
                    repo.clone().into(),
                    "--source".into(),
                    candidate.clone().into(),
                    "--archive".into(),
                    archive.into(),
                    "--work-item".into(),
                    options.work_item.clone().into(),
                ];
                let (code, stderr) = run_check(
                    "candidate_archive_transition",
                    &repo,
                    std::env::current_exe()?.as_os_str(),
                    args,
                    options.gate_timeout_seconds.as_secs(),
                )?;
                report["transition"] = json!(if code == 0 { "passed" } else { "failed" });
                if code != 0 {
                    problems.push(format!("finish-to-archive transition is invalid: {stderr}"));
                }
            }
            Ok(())
        },
    )?;
    report["problems"] = json!(problems);
    let request =
        json!({"operation":"candidate-final","report":report,"reportPath":options.report});
    crate::repository_gate_report::finish_candidate(
        &serde_json::to_vec(&request)?,
        &mut std::io::stdout().lock(),
    )
}

#[cfg(test)]
mod candidate_pr_base_tests {
    #[test]
    fn candidate_failure_identifies_failed_cases_without_echoing_stdout_payload() {
        let stdout = "running 2 tests\n\ntest scope::passed ... ok\ntest scope::denied ... FAILED\npanic payload not for diagnostics\ntest disguised secret payload ... FAILED\n";
        let colored = stdout.replace("FAILED", "\u{1b}[31mFAILED\u{1b}[0m");
        assert_eq!(
            failed_libtest_names(&crate::no_warnings::strip_ansi_csi(&colored)),
            ["scope::denied"]
        );
        assert_eq!(failed_libtest_names(stdout), ["scope::denied"]);
        let summary = failure_summary(b"cargo exit 101", &failed_libtest_names(stdout));
        assert_eq!(summary, "failed Cargo tests: scope::denied\ncargo exit 101");
    }

    use super::*;
    use std::fs;

    fn fixture_git(repo: &Path, args: &[&str]) -> String {
        git(repo, args).unwrap().trim().to_owned()
    }

    #[test]
    fn managed_prepush_rejects_success_with_zero_exact_tests() {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path().canonicalize().unwrap();
        fs::create_dir(repo.join("src")).unwrap();
        fs::write(repo.join("Cargo.toml"), "[package]\nname = \"prepush-receipt-fixture\"\nversion = \"0.0.0\"\nedition = \"2024\"\n").unwrap();
        fs::write(
            repo.join("Cargo.lock"),
            "version = 4\n[[package]]\nname = \"prepush-receipt-fixture\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        fs::write(repo.join("src/lib.rs"), "#[test]\nfn a_real_test() {}\n").unwrap();
        let invocation = |name| {
            let mut args = [
                OsString::from("test"),
                OsString::from("--target-dir"),
                repo.join("cargo-target").into_os_string(),
                OsString::from("--config"),
                OsString::from(format!(
                    "build.build-dir={:?}",
                    repo.join("cargo-build").display().to_string()
                )),
            ]
            .to_vec();
            args.extend(
                ["--offline", "--locked", "--lib", "--", "--exact", name].map(OsString::from),
            );
            args
        };
        let check = |name| {
            let args = invocation(name);
            let output = std::process::Command::new("cargo")
                .current_dir(&repo)
                .args(&args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let contract = std::iter::once("cargo".to_string())
                .chain(args.into_iter().map(|arg| arg.into_string().unwrap()))
                .collect::<Vec<_>>();
            require_captured_cargo_tests("exact-regression", &contract, &output.stdout)
        };
        let missed = check("not_its_name").unwrap_err();
        assert!(
            missed
                .to_string()
                .contains("gate_test_execution_unconfirmed"),
            "{missed:?}"
        );
        check("a_real_test").unwrap();
    }

    #[test]
    fn candidate_pr_base_is_explicit_or_exact_local_bound_tracking_not_release_base() {
        let repository = tempfile::tempdir().unwrap();
        let repo = repository.path();
        fixture_git(repo, &["init", "--quiet"]);
        fixture_git(repo, &["config", "user.name", "Candidate fixture"]);
        fixture_git(repo, &["config", "user.email", "candidate@example.invalid"]);
        fixture_git(
            repo,
            &["commit", "--quiet", "--allow-empty", "-m", "release base"],
        );
        let release_base = fixture_git(repo, &["rev-parse", "HEAD"]);
        fixture_git(
            repo,
            &[
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "bound development base",
            ],
        );
        let development_base = fixture_git(repo, &["rev-parse", "HEAD"]);
        fixture_git(
            repo,
            &["commit", "--quiet", "--allow-empty", "-m", "candidate"],
        );
        let candidate = fixture_git(repo, &["rev-parse", "HEAD"]);
        fixture_git(
            repo,
            &["checkout", "--quiet", "--detach", &development_base],
        );
        fixture_git(
            repo,
            &[
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "divergent observed tracking tip",
            ],
        );
        let tracking_tip = fixture_git(repo, &["rev-parse", "HEAD"]);
        fixture_git(repo, &["checkout", "--quiet", "--detach", &candidate]);
        assert_ne!(tracking_tip, development_base);
        fixture_git(
            repo,
            &[
                "remote",
                "add",
                "upstream",
                "https://gitlab.example.invalid/team/core.git",
            ],
        );
        fixture_git(
            repo,
            &["update-ref", "refs/remotes/upstream/develop", &tracking_tip],
        );
        fixture_git(
            repo,
            &["update-ref", "refs/remotes/origin/main", &release_base],
        );
        let context = json!({"baseRemote":"upstream","baseBranch":"develop", "branch":"topic",
            "worktree":repo,"provider":"gitlab","pullRequest":"https://gitlab.example.invalid/team/core/-/merge_requests/5"});
        assert_eq!(
            candidate_pr_base(repo, &candidate, None, Some(&context)).unwrap(),
            development_base
        );
        assert_eq!(
            candidate_pr_base(repo, &candidate, Some(&release_base), None).unwrap(),
            release_base
        );
        assert_eq!(
            candidate_pr_base(
                repo,
                &candidate,
                Some("refs/remotes/origin/main"),
                Some(&context)
            )
            .unwrap(),
            release_base
        );
        assert!(
            candidate_pr_base(repo, &candidate, Some("refs/heads/missing"), Some(&context))
                .is_err()
        );
        fixture_git(repo, &["update-ref", "-d", "refs/remotes/upstream/develop"]);
        assert!(candidate_pr_base(repo, &candidate, None, Some(&context)).is_err());
        assert!(candidate_pr_base(repo, &candidate, None, None).is_err());
    }
}

#[cfg(test)]
mod observer_preflight_parity_tests {
    use super::*;

    #[test]
    fn candidate_observer_requires_its_registered_command_before_launch() {
        let root = tempfile::tempdir().unwrap();
        let manifest = cockpit_verification::gate_plan::load_manifest(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        )
        .unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_process_observer_test_runner")
            .unwrap();
        let mut changed: Vec<_> = gate.command.iter().skip(1).map(OsString::from).collect();
        assert_eq!(changed.pop().unwrap(), "--test-threads=1");
        let error = run_cargo_test_check_with_executable(
            &gate.id,
            root.path(),
            OsStr::new("unregistered-cargo-must-not-launch"),
            changed,
            1,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("process observer gate requires its exact registered Cargo command"),
            "{error:#}"
        );
    }
}

#[cfg(test)]
mod warning_parity_tests;
