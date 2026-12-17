use super::{
    Request,
    source::{OwnerJob, SourceSnapshot},
};
use anyhow::{Context, Result, bail, ensure};
use cockpit_core::Digest;
use cockpit_verification::{
    VerificationCommand, VerificationReusePolicy, execute_bounded,
    github_dispatch_observation::{
        DiagnosticDispatchExpectation, DiagnosticRequestScope, DiagnosticSourceFacts,
        DiagnosticWorkflow, DispatchIdentity, GitHubDispatchObservation, ManagedOwnerContext,
        ObservedRunPhase, compare_test_only_provider_observation,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    num::NonZeroU64,
    path::Path,
    time::{Duration, Instant},
};

const API_MAX: usize = 48 * 1024;
const TRAILER: &[u8] = b"\nproviderHttpStatus=200\n";
const SOURCE_JOB: &str = "Release tests only source component (Linux x64)";
const SOURCE_STEP: &str = "Run owned Release verification source and proof components";
const WORKFLOW_NAME: &str = "Release full tests (diagnostic only)";

fn expected_approval_title(request: &Request) -> Result<String> {
    ensure!(
        request.approval_id.len() >= 16
            && request.approval_id.len() <= 80
            && request
                .approval_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "missing externally approved Release source-verification dispatch id"
    );
    let tuple = json!([
        "cockpit_release_tests_source_dispatch_v1",
        request.approval_id,
        request.approved_repository_id,
        request.approved_origin,
        request.approved_controller,
        request.approved_workflow_blob,
        request.baseline_ref,
        request.base,
        request.candidate_ref,
        request.head,
        request.tree,
        "x86_64-unknown-linux-gnu",
        request.approved_issued_at,
        request.approved_expires_at,
        request.runtime_sha256,
        request.cargo_sha256,
        request.rustc_sha256,
        request.rustup_sha256,
        request.curl_sha256,
        request.formal_sha256,
        request.verus_sha256,
        request.proof_cargo_sha256,
        request.proof_rustc_sha256,
        request.solver_sha256,
    ]);
    Ok(format!(
        "Release tests only authorization {}",
        Digest::sha256_bytes(&serde_json::to_vec(&tuple)?).as_str()
    ))
}

fn public_provider_read(
    request: &Request,
    job: &OwnerJob,
    jobs: bool,
    deadline: Instant,
) -> Result<Vec<u8>> {
    let executable = Path::new("/usr/bin/curl");
    ensure!(
        executable.canonicalize()? == executable
            && fs::symlink_metadata(executable)?.is_file()
            && cockpit_release::manifest::sha256_file(executable)? == request.curl_sha256,
        "provider read requires its reviewed immutable native HTTPS transport"
    );
    let rest_path = format!(
        "https://api.github.com/repos/{}/actions/runs/{}/attempts/{}{}",
        job.repository,
        job.run,
        job.attempt,
        if jobs { "/jobs?per_page=100" } else { "" },
    );
    let max_bytes = API_MAX.to_string();
    let args = [
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--proto",
        "=https",
        "--noproxy",
        "*",
        "--tlsv1.2",
        "--max-redirs",
        "0",
        "--connect-timeout",
        "8",
        "--max-time",
        "20",
        "--max-filesize",
        &max_bytes,
        "--request",
        "GET",
        "--header",
        "Accept: application/vnd.github+json",
        "--user-agent",
        "AI-Cockpit-Release-Verification-Readback",
        "--write-out",
        "\nproviderHttpStatus=%{http_code}\n",
        "--",
        &rest_path,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|budget| !budget.is_zero())
        .context("owner lease expired before provider read")?;
    let id = if jobs {
        "release-test-attempt-jobs"
    } else {
        "release-test-attempt"
    };
    let command = VerificationCommand::new(
        id,
        "/usr/bin/curl",
        args,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(&request.scratch)
    .with_cleared_environment()
    .with_nonreusable_timeout(remaining.min(Duration::from_secs(25)))
    .map_err(anyhow::Error::msg)?;
    let digest = command.command_digest();
    let receipt = execute_bounded(vec![command], 1)?;
    let [record] = receipt.execution_records.as_slice() else {
        bail!("no unique owned HTTPS provider terminal");
    };
    ensure!(
        record.node_id == id
            && record.command_digest == digest
            && record.spawned
            && record.passed
            && record.exit_code == Some(0)
            && record.termination_signal.is_none()
            && !record.timed_out
            && record.cleanup_uncertainty.is_none()
            && !record.unmanaged_descendants_unproved
            && !record.stdout_truncated
            && !record.stderr_truncated
            && record.stderr_hex.is_empty(),
        "provider read had no complete bounded successful transport terminal"
    );
    let bytes = hex::decode(&record.stdout_hex)?;
    let body = bytes
        .strip_suffix(TRAILER)
        .context("expected provider HTTP 200 without redirect")?;
    ensure!(
        !body.is_empty() && body.len() <= API_MAX && Instant::now() < deadline,
        "incomplete provider read or owner lease expired"
    );
    Ok(body.to_vec())
}

pub(super) fn read_approved_in_progress_job(
    request: &Request,
    job: &OwnerJob,
    observed: &SourceSnapshot,
    deadline: Instant,
) -> Result<u64> {
    let title = expected_approval_title(request)?;
    let run_bytes = public_provider_read(request, job, false, deadline)?;
    let run: GitHubDispatchObservation = serde_json::from_slice(&run_bytes)?;
    let dispatch = DiagnosticDispatchExpectation {
        provider_identity: DispatchIdentity {
            repository_id: NonZeroU64::new(request.approved_repository_id)
                .context("missing provider repository id")?,
            run_id: NonZeroU64::new(job.run).context("missing provider run id")?,
            attempt: NonZeroU64::new(job.attempt).context("missing provider attempt")?,
            workflow_path: DiagnosticWorkflow::FullReleaseTests.path(),
            default_branch: "main",
            dispatched_head: &request.approved_controller,
        },
        workflow: DiagnosticWorkflow::FullReleaseTests,
        managed_context: ManagedOwnerContext {
            repository: &job.repository,
            event: &job.event,
            reference: &job.reference,
            workflow_reference: &job.workflow_reference,
            owner: &job.owner,
            actor: &job.actor,
            triggering_actor: &job.triggering_actor,
        },
        source: DiagnosticSourceFacts {
            expected_workflow_sha: &request.approved_controller,
            observed_workflow_sha: &observed.controller,
            expected_workflow_blob: &request.approved_workflow_blob,
            observed_workflow_blob: &observed.workflow_blob,
            candidate_sha: &request.head,
            observed_candidate_sha: &observed.candidate,
            expected_candidate_tree: &request.tree,
            observed_candidate_tree: &observed.tree,
        },
        phase: ObservedRunPhase::InProgress,
        scope: DiagnosticRequestScope::TestsOnly,
    };
    compare_test_only_provider_observation(&run, dispatch).map_err(|error| {
        anyhow::anyhow!("unmatched protected Release workflow attempt: {error:?}")
    })?;
    let run_json: Value = serde_json::from_slice(&run_bytes)?;
    ensure!(
        run_json["display_title"].as_str() == Some(title.as_str())
            && run_json["head_repository"]["id"].as_u64() == Some(request.approved_repository_id),
        "protected workflow has not been dispatched with this exact approved tuple"
    );
    let timestamp = |field: &str| -> Result<u64> {
        let date = run_json[field]
            .as_str()
            .context("provider workflow time missing")?;
        Ok(u64::try_from(
            chrono::DateTime::parse_from_rfc3339(date)?.timestamp(),
        )?)
    };
    let created = timestamp("created_at")?;
    let started = timestamp("run_started_at")?;
    ensure!(
        job.attempt == 1
            && job.run == request.approved_run_id
            && request.approved_issued_at > 0
            && request.approved_issued_at <= created
            && created <= started
            && started < request.approved_expires_at,
        "exact provider attempt did not start under its one-shot approved time window"
    );
    let jobs: Value = serde_json::from_slice(&public_provider_read(request, job, true, deadline)?)?;
    let selected = jobs["jobs"]
        .as_array()
        .context("missing exact attempt job page")?;
    let [selected_job] = selected.as_slice() else {
        bail!("expected exactly one protected source job");
    };
    ensure!(
        jobs["total_count"].as_u64() == Some(1)
            && selected_job["run_id"].as_u64() == Some(job.run)
            && selected_job["head_sha"].as_str() == Some(request.approved_controller.as_str())
            && selected_job["status"] == "in_progress"
            && selected_job.get("conclusion") == Some(&Value::Null)
            && selected_job["name"] == SOURCE_JOB
            && selected_job["workflow_name"] == WORKFLOW_NAME
            && selected_job["labels"] == json!(["ubuntu-24.04"]),
        "provider actual job is not the approved in-progress native source component"
    );
    let steps = selected_job["steps"]
        .as_array()
        .context("no active protected source step observed")?;
    let active = steps
        .iter()
        .filter(|step| step["name"] == SOURCE_STEP)
        .collect::<Vec<_>>();
    let [source_step] = active.as_slice() else {
        bail!("provider did not yield the unique protected source execution step");
    };
    ensure!(
        source_step["status"] == "in_progress"
            && source_step.get("conclusion") == Some(&Value::Null),
        "provider source execution step is not active"
    );
    let source_number = source_step["number"]
        .as_u64()
        .context("provider source step has no positive order")?;
    let mut last = 0;
    for name in [
        "Checkout immutable controller",
        "Checkout exact candidate",
        "Install pinned native Rust",
        "Prepare locked controller dependencies",
        "Require independent one-shot release test approval",
    ] {
        let matches = steps
            .iter()
            .filter(|step| step["name"] == name)
            .collect::<Vec<_>>();
        let [step] = matches.as_slice() else {
            bail!("source job skipped a required preparation step");
        };
        let number = step["number"]
            .as_u64()
            .context("provider preparation step missing order")?;
        ensure!(
            step["status"] == "completed"
                && step["conclusion"] == "success"
                && number > last
                && number < source_number,
            "provider preparation step is not a completed ordered prerequisite"
        );
        last = number;
    }
    selected_job["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .context("provider active source job lacks an immutable id")
}
