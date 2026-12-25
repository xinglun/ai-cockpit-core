#[path = "../../../../crates/cockpit-release/src/lower_hex.rs"]
mod lower_hex;

use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::DirExt;
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use cockpit_release_platform_verifier::{helper_checksum, regular, verify};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    io::Write,
    path::Path,
    process::{Command, ExitStatus, Stdio},
};

mod late_release_tag;
#[cfg(unix)]
mod public_rerun_rule;
mod release_handoff;
mod release_preflight;
mod staged_driver_identity;

fn main() {
    let result = (|| -> Result<i32> {
        let root = env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?;
        let mut arguments = env::args_os().skip(1);
        let operation = arguments.next();
        #[cfg(unix)]
        if operation.as_deref() == Some(std::ffi::OsStr::new("dispatch-staged")) {
            let values = arguments.collect::<Vec<_>>();
            let [stage, action] = values.as_slice() else {
                bail!("staged release acceptance requires one stage and action");
            };
            return dispatch_staged(Path::new(&root), stage, action);
        }
        ensure!(
            arguments.next().is_none(),
            "unexpected release helper arguments"
        );
        match operation {
            None => {
                let target = env::var("TARGET").context("release build target missing")?;
                verify(Path::new(&root), &target).map(|()| 0)
            }
            #[cfg(unix)]
            Some(operation) if operation == "run-staged-pair" => run_staged_pair(Path::new(&root)),
            #[cfg(unix)]
            Some(operation) if operation == "validate-release-candidate" => {
                dispatch_release_candidate(Path::new(&root), ReleaseCandidateAction::Validate)
            }
            #[cfg(unix)]
            Some(operation) if operation == "aggregate-release-candidate" => {
                dispatch_release_candidate(Path::new(&root), ReleaseCandidateAction::Aggregate)
            }
            Some(operation) if operation == "restore-post-release" => {
                restore(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "probe-post-release" => {
                probe_post_release(Path::new(&root))
            }
            Some(operation) if operation == "record-public-no-predecessor" => {
                let runner_temp = env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?;
                let directory = Path::new(&runner_temp).join("release-adopter-upgrade");
                record_public_no_predecessor(&directory, &env::var("TO_TAG")?, &env::var("TARGET")?)
                    .map(|()| 0)
            }
            #[cfg(unix)]
            Some(operation) if operation == "run-public-pair" => {
                public_acceptance_pair::launch(Path::new(&root))
            }
            #[cfg(unix)]
            Some(operation) if operation == "public-install" => {
                dispatch_public(Path::new(&root), PublicAcceptance::Install)
            }
            #[cfg(unix)]
            Some(operation) if operation == "public-upgrade" => {
                dispatch_public(Path::new(&root), PublicAcceptance::Upgrade)
            }
            Some(operation) if operation == "recover-public-handoff" => {
                release_handoff::recover(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "write-public-handoff" => {
                release_handoff::write(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "provider-identity-policy" => {
                release_handoff::identity_policy(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "recheck-provider-identity" => {
                release_handoff::recheck_identity(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "prepare-independent-tag" => {
                late_release_tag::prepare(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "create-independent-tag" => {
                late_release_tag::create(Path::new(&root)).map(|()| 0)
            }
            Some(operation) if operation == "seal-release-resolver" => {
                release_preflight::build_and_seal(Path::new(&root))
            }
            Some(operation) if operation == "resolve-release-work-item" => {
                release_preflight::select_work_item(Path::new(&root))
            }
            Some(operation) if operation == "verify-release-provider" => {
                release_preflight::verify_provider(Path::new(&root))
            }
            Some(operation) if operation == "resolve-release-plan" => {
                release_preflight::resolve_plan(Path::new(&root))
            }
            Some(operation) if operation == "seal-staged-driver" => {
                staged_driver_identity::seal(false).map(|()| 0)
            }
            Some(operation) if operation == "seal-public-driver" => {
                staged_driver_identity::seal(true).map(|()| 0)
            }
            Some(operation) if operation == "bind-release-source" => {
                release_preflight::bind_source(Path::new(&root))
            }
            Some(operation) => bail!("unknown release helper operation {operation:?}"),
        }
    })();
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("verify release helper: {error:#}");
            std::process::exit(1);
        }
    }
}

#[cfg(unix)]
enum ReleaseCandidateAction {
    Validate,
    Aggregate,
}

#[cfg(unix)]
fn verified_workflow_release_helper(root: &Path) -> Result<std::path::PathBuf> {
    let workflow = env::var("GITHUB_WORKFLOW_SHA")?;
    ensure!(
        matches!(workflow.len(), 40 | 64)
            && workflow.bytes().all(|byte| byte.is_ascii_hexdigit())
            && env::var("RELEASE_VERIFY_WORKFLOW_CHECKOUT")? == workflow,
        "release verification driver checkout does not match the workflow source"
    );
    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    Ok(root)
}

#[cfg(unix)]
fn dispatch_release_candidate(root: &Path, action: ReleaseCandidateAction) -> Result<i32> {
    use std::os::unix::process::CommandExt;
    let root = verified_workflow_release_helper(root)?;
    let args: &[&str] = match action {
        ReleaseCandidateAction::Validate => &[
            "validate",
            "--manifest",
            "dist/release-manifest.json",
            "--dist",
            "dist",
            "--inspect-archives",
        ],
        ReleaseCandidateAction::Aggregate => &["ci-aggregate", "--dist", "dist"],
    };
    Err(Command::new(root.join("tools/cockpit-release"))
        .current_dir(&root)
        .args(args)
        .exec())
    .context("cannot launch the verified release candidate helper")
}

#[cfg(unix)]
fn dispatch_staged(root: &Path, stage: &std::ffi::OsStr, action: &std::ffi::OsStr) -> Result<i32> {
    use std::os::unix::process::CommandExt;

    let root = verified_workflow_release_helper(root)?;
    let mut command = staged_command(&root, stage, action)?;
    Err(command.exec()).context("cannot launch the verified staged acceptance helper")
}

#[cfg(unix)]
fn staged_command(
    root: &Path,
    stage: &std::ffi::OsStr,
    action: &std::ffi::OsStr,
) -> Result<Command> {
    let (contract, output, upgrade) = match stage.to_str() {
        Some("install") => (
            "staged_adopter_acceptance",
            "staged-adopter-acceptance",
            false,
        ),
        Some("upgrade") => (
            "staged_adopter_upgrade_acceptance",
            "staged-adopter-upgrade",
            true,
        ),
        _ => bail!("unregistered staged acceptance lane"),
    };
    let action = match action.to_str() {
        Some(action @ ("restore" | "run" | "seal")) => action,
        Some(action @ ("resolve-pair" | "record-not-applicable")) if upgrade => action,
        _ => bail!("unregistered action for the staged acceptance lane"),
    };
    let runner = env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?;
    let mut command = Command::new(root.join("tools/cockpit-release"));
    command.current_dir(root);
    if action == "run" {
        command
            .args(["run-staged-acceptance", "--stage", contract])
            .arg("--source-repo")
            .arg(root.join("release-source"));
    } else {
        command.args(["staged-attempt-artifact", action, "--stage", contract]);
    }
    command.arg("--output").arg(Path::new(&runner).join(output));
    Ok(command)
}

#[cfg(unix)]
fn run_staged_pair(root: &Path) -> Result<i32> {
    use std::{ffi::OsStr, thread, time::Instant};

    let root = verified_workflow_release_helper(root)?;
    let upgrade = if env::var("FROM_TAG")?.is_empty() {
        "record-not-applicable"
    } else {
        "run"
    };
    let cpus = thread::available_parallelism()?.get();
    let shards = cpus.min(2);
    let workers_per_shard = (cpus / shards).to_string();
    let runner =
        std::path::PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let command = |lane: &str, action: &str, resume: &str| -> Result<Command> {
        let work = runner.join(format!("staged-pair-{lane}"));
        fs::create_dir(&work)?;
        let output = work.join("github-output");
        fs::File::create_new(&output)?;
        let mut child = staged_command(&root, OsStr::new(lane), OsStr::new(action))?;
        child
            .env("GITHUB_OUTPUT", output)
            .env("TMPDIR", &work)
            .env("CARGO_BUILD_JOBS", &workers_per_shard)
            .env("RUST_TEST_THREADS", &workers_per_shard)
            .env("RESUME_ACCEPTANCE", env::var_os(resume).unwrap_or_default())
            .env(
                "CI_FAILURE_DIAGNOSTIC_SCOPE",
                format!("release-staged-{lane}"),
            );
        if lane == "install" {
            child.env_remove("FROM_TAG").env_remove("TO_TAG");
        }
        Ok(child)
    };
    let install = command("install", "run", "INSTALL_RESUME_ACCEPTANCE")?;
    let upgrade = command("upgrade", upgrade, "UPGRADE_RESUME_ACCEPTANCE")?;
    let run = |lane: &str, mut command: Command| {
        let started = Instant::now();
        let result = command.status();
        eprintln!(
            "release stage={lane} elapsed_ms={} result={result:?}",
            started.elapsed().as_millis()
        );
        result
    };
    let successful = |status: io::Result<ExitStatus>| status.is_ok_and(|status| status.success());
    let (install, upgrade) = if shards == 1 {
        (run("install", install), run("upgrade", upgrade))
    } else {
        let (install, upgrade) = thread::scope(|scope| {
            let install = scope.spawn(|| run("install", install));
            let upgrade = scope.spawn(|| run("upgrade", upgrade));
            (install.join(), upgrade.join())
        });
        (
            install
                .map_err(|_| io::Error::other("install shard panicked"))
                .and_then(|result| result),
            upgrade
                .map_err(|_| io::Error::other("upgrade shard panicked"))
                .and_then(|result| result),
        )
    };
    Ok(i32::from(!successful(install) || !successful(upgrade)))
}

#[cfg(unix)]
enum PublicAcceptance {
    Install,
    Upgrade,
}

#[cfg(unix)]
fn dispatch_public(root: &Path, operation: PublicAcceptance) -> Result<i32> {
    use std::os::unix::process::CommandExt;

    let root = root.canonicalize()?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    let mut command = Command::new(root.join("tools/cockpit-release"));
    command.current_dir(&root);
    let handoff = root.join("handoff/homebrew-handoff.json");
    let output = match operation {
        PublicAcceptance::Install => {
            command
                .args([
                    "adopter-acceptance",
                    "--tag",
                    &env::var("RELEASE_TAG")?,
                    "--target",
                    "x86_64-unknown-linux-gnu",
                ])
                .arg("--publish-handoff")
                .arg(&handoff);
            "release-adopter-acceptance"
        }
        PublicAcceptance::Upgrade => {
            command.args([
                "adopter-upgrade-acceptance",
                "--from-tag",
                &env::var("FROM_TAG")?,
                "--to-tag",
                &env::var("TO_TAG")?,
                "--target",
                &env::var("TARGET")?,
            ]);
            if matches!(
                env::var("EVENT_NAME")?.as_str(),
                "push" | "workflow_dispatch"
            ) {
                command.arg("--publish-handoff").arg(&handoff);
            }
            "release-adopter-upgrade"
        }
    };
    let scratch =
        std::path::PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let output = scratch.join(output);
    fs::create_dir_all(&output)?;
    command
        .args(["--repository", &env::var("GITHUB_REPOSITORY")?])
        .arg("--source-repo")
        .arg(root.join("release-source"))
        .arg("--output")
        .arg(&output);
    if env::var("GITHUB_RUN_ATTEMPT")?.parse::<u64>()? > 1 {
        use public_rerun_rule::{
            FileObservation, FreshInstallRoute, first_source_release_eligible, fresh_install_route,
        };
        let mode = env::var("RELEASE_PLAN_MODE");
        let from_tag = env::var("INPUT_FROM_TAG");
        if matches!(operation, PublicAcceptance::Install)
            && first_source_release_eligible!(mode.as_deref().ok(), from_tag.as_deref().ok())
        {
            let regular = |name| -> Result<FileObservation> {
                match fs::symlink_metadata(output.as_path().join(name)) {
                    Ok(metadata) if metadata.is_file() => Ok(FileObservation::Regular),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        Ok(FileObservation::Absent)
                    }
                    Ok(_) => bail!("public phase evidence must be a regular file: {name}"),
                    Err(error) => Err(error.into()),
                }
            };
            let identity = regular("phase-identity.json")?;
            let receipts = regular("phase-receipts.json")?;
            match fresh_install_route!(
                mode.as_deref().ok(),
                from_tag.as_deref().ok(),
                identity,
                receipts
            ) {
                FreshInstallRoute::Fresh => {}
                FreshInstallRoute::Resume => {
                    command.arg("--resume");
                }
                FreshInstallRoute::Blocked => {
                    bail!("public install recovery contains incomplete phase identity");
                }
            }
        } else {
            command.arg("--resume");
        }
    }
    Err(command.exec()).context("cannot launch the verified public acceptance helper")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HelperArtifactAvailability {
    Available,
    Absent,
    Expired,
}

const POST_RELEASE_ARTIFACT: &str = "cockpit-release-tool-ubuntu-x86_64";

fn helper_artifact_availability(
    artifacts: &Value,
    expected_name: &str,
) -> Result<HelperArtifactAvailability> {
    let items = artifacts["artifacts"]
        .as_array()
        .context("missing release-helper artifact inventory")?;
    ensure!(
        artifacts["total_count"].as_u64() == Some(items.len() as u64),
        "release-helper artifact inventory is incomplete"
    );
    let mut availability = None;
    for artifact in items {
        let name = artifact["name"]
            .as_str()
            .context("release-helper artifact name is unknown")?;
        ensure!(
            name == expected_name,
            "release-helper artifact name disagrees with the selected run's filtered inventory"
        );
        let expired = artifact["expired"]
            .as_bool()
            .context("release-helper artifact expiry is unknown")?;
        let current = if expired {
            HelperArtifactAvailability::Expired
        } else {
            HelperArtifactAvailability::Available
        };
        ensure!(
            availability.replace(current).is_none(),
            "the requested release-helper artifact is ambiguous"
        );
    }
    Ok(availability.unwrap_or(HelperArtifactAvailability::Absent))
}

fn restore(root: &Path) -> Result<()> {
    ensure!(
        env::var("EXPECTED_MODE").as_deref() == Ok("post_release_acceptance"),
        "post-release helper requested outside post-release-only mode"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let run_id = env::var("REUSE_RUN_ID")?;
    ensure!(
        run_id
            .parse::<u64>()
            .is_ok_and(|number| number > 0 && number.to_string() == run_id),
        "post-release-only recovery requires a numeric reuse_run_id"
    );
    ensure!(
        run_id != env::var("GITHUB_RUN_ID")?,
        "reuse_run_id must identify a prior workflow run, not the current run"
    );
    let root = root.canonicalize()?;
    let run = github_json(
        &root,
        &[
            "run",
            "view",
            &run_id,
            "--repo",
            &repository,
            "--json",
            "conclusion,event,workflowName,headSha,jobs",
        ],
    )?;
    let mut receipt = reuse_receipt(&run, &run_id, POST_RELEASE_ARTIFACT)?;
    receipt["issuerWorkflowSha"] = env::var("GITHUB_WORKFLOW_SHA")?.into();
    receipt["issuerRunId"] = env::var("GITHUB_RUN_ID")?.into();
    let artifacts = github_json(
        &root,
        &[
            "api",
            &format!(
                "repos/{repository}/actions/runs/{run_id}/artifacts?per_page=100&name={POST_RELEASE_ARTIFACT}"
            ),
        ],
    )?;
    let availability = helper_artifact_availability(&artifacts, POST_RELEASE_ARTIFACT)?;
    record_helper_availability(&mut receipt, availability);

    let workspace = Dir::open_ambient_dir(&root, ambient_authority())?;
    match workspace.create_dir("tools") {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let tools = workspace.open_dir_nofollow("tools")?;
    let output = tools.open_with(
        "post-release-helper.json",
        OpenOptions::new().write(true).create_new(true),
    )?;
    serde_json::to_writer_pretty(output, &receipt)?;
    Ok(())
}

fn record_helper_availability(receipt: &mut Value, availability: HelperArtifactAvailability) {
    let (state, availability) = match availability {
        HelperArtifactAvailability::Available => ("producer_identity_unavailable", "available"),
        HelperArtifactAvailability::Absent => ("artifact_unavailable", "absent"),
        HelperArtifactAvailability::Expired => ("artifact_unavailable", "expired"),
    };
    receipt["state"] = state.into();
    receipt["artifactAvailability"] = availability.into();
}

fn github_json(root: &Path, arguments: &[&str]) -> Result<Value> {
    let output = Command::new("gh")
        .current_dir(root)
        .args(arguments)
        .output()?;
    ensure!(
        output.status.success(),
        "GitHub release-helper query failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

enum ReleaseHelperJob {
    Dedicated,
    BuildMatrix,
}

impl ReleaseHelperJob {
    fn parse(name: &str) -> Option<Self> {
        let profile: Value = serde_json::from_str(include_str!(
            "../../../../tests/ci/release-platform-profile.json"
        ))
        .ok()?;
        for key in ["historicalRunnerImages", "current"] {
            let linux = profile[key]
                .as_array()?
                .iter()
                .find(|entry| entry["target"] == "x86_64-unknown-linux-gnu")?;
            let runner = linux["runnerImage"].as_str()?;
            let artifact = linux["helperArtifact"].as_str()?;
            let binary = linux["helperBinary"].as_str()?;
            let archive = linux["extension"].as_str()?;
            if key == "historicalRunnerImages"
                && name == format!("release_tools ({runner}, {artifact}, {binary})")
            {
                return Some(Self::Dedicated);
            }
            if name
                == format!(
                    "build ({runner}, x86_64-unknown-linux-gnu, {archive}, {artifact}, {binary})"
                )
            {
                return Some(Self::BuildMatrix);
            }
        }
        None
    }
}

fn reuse_receipt(run: &Value, run_id: &str, artifact: &str) -> Result<Value> {
    let head = run["headSha"].as_str().unwrap_or_default();
    let jobs = run["jobs"]
        .as_array()
        .context("missing release-tool job inventory")?;
    let mut successful = jobs.iter().filter_map(|job| {
        let name = job["name"].as_str()?;
        (ReleaseHelperJob::parse(name).is_some() && job["conclusion"] == "success").then_some(name)
    });
    let job = successful.next();
    ensure!(
        run["workflowName"] == "ai-cockpit release evidence"
            && matches!(run["event"].as_str(), Some("push" | "workflow_dispatch"))
            && is_full_commit(head)
            && job.is_some()
            && successful.next().is_none(),
        "reuse_run_id must identify a release workflow run with a successful Ubuntu release-tool job and valid execution identity"
    );
    Ok(json!({
        "schemaVersion": 2, "kind": "post_release_helper_restore",
        "runId": run_id, "artifact": artifact, "workflowName": run["workflowName"], "headSha": head,
        "releaseToolJob": job,
    }))
}

fn unavailable_rebuild_reason<'a>(
    receipt: &'a Value,
    selected_run: &str,
    issuer_run: &str,
    workflow_sha: &str,
) -> Result<(&'a str, &'static str)> {
    ensure!(
        receipt["schemaVersion"] == 2
            && receipt["kind"] == "post_release_helper_restore"
            && receipt["runId"].as_str() == Some(selected_run)
            && receipt["issuerRunId"].as_str() == Some(issuer_run)
            && receipt["issuerWorkflowSha"].as_str() == Some(workflow_sha)
            && receipt["artifact"] == POST_RELEASE_ARTIFACT
            && receipt["workflowName"] == "ai-cockpit release evidence"
            && receipt["headSha"].as_str().is_some_and(is_full_commit)
            && receipt["releaseToolJob"]
                .as_str()
                .and_then(ReleaseHelperJob::parse)
                .is_some(),
        "release-helper restore receipt is not bound to this workflow and prior run"
    );
    match (
        receipt["state"].as_str(),
        receipt["artifactAvailability"].as_str(),
    ) {
        (Some("producer_identity_unavailable"), Some("available")) => Ok((
            "producer_identity_unavailable",
            "helper_producer_identity_unavailable",
        )),
        (Some("artifact_unavailable"), Some(reason @ ("absent" | "expired"))) => {
            Ok((reason, "helper_artifact_unavailable"))
        }
        _ => bail!("release-helper restore receipt has no authorized rebuild decision"),
    }
}

fn require_workflow_checkout(root: &Path, workflow_sha: &str) -> Result<()> {
    ensure!(
        is_full_commit(workflow_sha),
        "current workflow SHA is not a full lowercase commit"
    );
    let actual = Command::new("git")
        .current_dir(root)
        .args(["--no-replace-objects", "rev-parse", "HEAD"])
        .output()?;
    ensure!(
        actual.status.success()
            && actual.stdout.strip_suffix(b"\n") == Some(workflow_sha.as_bytes()),
        "release helper repair source is not the workflow checkout"
    );
    let tracked = Command::new("git")
        .current_dir(root)
        .args(["--no-replace-objects", "diff", "--quiet", "HEAD", "--"])
        .status()?;
    ensure!(
        tracked.success(),
        "release helper repair source has changed"
    );
    Ok(())
}

fn require_empty_rebuild_destination(tools_directory: &Dir) -> Result<()> {
    for name in ["cockpit-release", "cockpit-release.sha256"] {
        ensure!(
            tools_directory
                .symlink_metadata(name)
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
            "refusing to replace an unexpected release-helper artifact"
        );
    }
    Ok(())
}

fn probe_post_release(root: &Path) -> Result<i32> {
    let root = root.canonicalize()?;
    let workflow_sha = env::var("GITHUB_WORKFLOW_SHA")?;
    require_workflow_checkout(&root, &workflow_sha)?;
    let release_commit = if workflow_sha == format!("{:040}", 1) {
        format!("{:040}", 2)
    } else {
        format!("{:040}", 1)
    };
    let workflow_ref = format!(
        "{}/.github/workflows/release.yml@{workflow_sha}",
        env::var("GITHUB_REPOSITORY")?
    );
    let run_id = env::var("REUSE_RUN_ID")?;
    let issuer_run = env::var("GITHUB_RUN_ID")?;
    let tools = root.join("tools");
    let workspace = Dir::open_ambient_dir(&root, ambient_authority())?;
    let tools_directory = workspace.open_dir_nofollow("tools")?;
    let restore_receipt: Value =
        serde_json::from_reader(regular(&tools_directory, "post-release-helper.json")?)?;
    let (reason, failure_code) =
        unavailable_rebuild_reason(&restore_receipt, &run_id, &issuer_run, &workflow_sha)?;
    require_empty_rebuild_destination(&tools_directory)?;
    let helper = tools.join("cockpit-release");
    let scratch = tempfile::Builder::new()
        .prefix("post-release-helper-compatibility.")
        .tempdir_in(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?)?;
    let issued = utc_timestamp(None)?;
    let expires = utc_timestamp(Some("+1 hour"))?;
    let probe = |phase: &str| {
        probe_handoff(
            &helper,
            &scratch.path().join(format!("{phase}-handoff.json")),
            &workflow_ref,
            &issuer_run,
            &release_commit,
            &issued,
            &expires,
        )
    };
    let binding = json!({
        "workflowSha": workflow_sha, "releaseCommit": release_commit,
        "distinctCommits": true, "remoteWrites": false,
    });
    let failure = |name: &str, code: &str, diagnostic: String| {
        write_json(
            &tools.join(name),
            &json!({
                "schemaVersion": 1, "kind": "post_release_helper_compatibility", "state": "failed",
                "runId": run_id, "probe": binding, "failureCode": code, "diagnostic": diagnostic,
            }),
        )
    };
    failure(
        "post-release-helper-compatibility.initial.json",
        failure_code,
        reason.to_owned(),
    )?;
    let log_path = scratch.path().join("helper-rebuild.log");
    let log = fs::File::create_new(&log_path)?;
    let rebuilt = Command::new("cargo")
        .current_dir(&root)
        .args(["build", "--locked", "--release"])
        .args(["--package", "cockpit-cli", "--bin", "cockpit-release"])
        .stdout(log.try_clone()?)
        .stderr(log)
        .status()?;
    if !rebuilt.success() {
        let log = fs::read(&log_path)?;
        failure(
            "post-release-helper-compatibility.json",
            "helper_repair_build_failed",
            first_lines(&String::from_utf8_lossy(&log), 8),
        )?;
        io::stderr().write_all(&log)?;
        return Ok(exit_value(rebuilt));
    }
    fs::copy(root.join("target/release/cockpit-release"), &helper)?;
    let mut file = fs::File::open(&helper)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    fs::write(
        tools.join("cockpit-release.sha256"),
        format!("{}  cockpit-release\n", hex::encode(digest.finalize())),
    )?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
    if let Err((code, diagnostic)) = probe("repaired") {
        failure(
            "post-release-helper-compatibility.json",
            "repaired_helper_handoff_protocol_incompatible",
            first_lines(&diagnostic, 4),
        )?;
        eprintln!("{diagnostic}");
        return Ok(code);
    }
    write_json(
        &tools.join("post-release-helper-compatibility.json"),
        &json!({
            "schemaVersion": 1, "kind": "post_release_helper_compatibility", "state": "passed",
            "runId": run_id, "probe": binding, "repairApplied": true,
        }),
    )?;
    let sidecar = fs::read_to_string(tools.join("cockpit-release.sha256"))?;
    let digest = helper_checksum(&sidecar, "cockpit-release")?;
    write_json(
        &tools.join("post-release-helper-repair.json"),
        &json!({
            "schemaVersion": 1, "kind": "post_release_helper_repair",
            "state": "built_once", "runId": run_id,
            "sourceWorkflowSha": workflow_sha, "package": "cockpit-release",
            "helperDigest": format!("sha256:{digest}"), "buildCount": 1,
            "productPackagesRebuilt": false, "repairReason": reason,
        }),
    )?;
    Ok(0)
}

fn probe_handoff(
    helper: &Path,
    output: &Path,
    workflow_ref: &str,
    run_id: &str,
    release_commit: &str,
    issued: &str,
    expires: &str,
) -> std::result::Result<(), (i32, String)> {
    let check = |command: &mut Command| {
        let result = command
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .output()
            .map_err(|error| (1, error.to_string()))?;
        if result.status.success() {
            Ok(())
        } else {
            Err((
                exit_value(result.status),
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ))
        }
    };
    for arguments in [
        &["adopter-acceptance", "--help"][..],
        &[
            "adopter-phase-progress",
            "upgrade-publish-handoff",
            "--help",
        ],
        &["run-n-minus-one-predecessor", "--help"],
        &["run-n-minus-one-upgrade", "--help"],
        &["adopter-upgrade-acceptance", "--help"],
    ] {
        check(Command::new(helper).args(arguments))?;
    }
    check(
        Command::new(helper)
            .args(["handoff", "--output"])
            .arg(output)
            .args([
                "--workflow-ref",
                workflow_ref,
                "--run-id",
                run_id,
                "--tag",
                "v0.0.0",
                "--commit",
                release_commit,
                "--provider-release-id",
                "1",
                "--manifest-sha256",
                &"1".repeat(64),
                "--formula-sha256",
                &"2".repeat(64),
                "--issued-at",
                issued,
                "--expires-at",
                expires,
            ]),
    )?;
    let bytes = fs::read(output).map_err(|error| (1, error.to_string()))?;
    let receipt: Value = serde_json::from_slice(&bytes).map_err(|error| (1, error.to_string()))?;
    if probe_matches(&receipt, workflow_ref, release_commit) {
        Ok(())
    } else {
        Err((
            1,
            "helper handoff did not retain distinct workflow and release revisions".into(),
        ))
    }
}

fn probe_matches(receipt: &Value, workflow_ref: &str, release_commit: &str) -> bool {
    receipt["issuer"]["workflowRef"].as_str() == Some(workflow_ref)
        && receipt["release"]["commit"].as_str() == Some(release_commit)
        && workflow_ref
            .split_once('@')
            .is_some_and(|(_, revision)| revision != release_commit)
}

fn record_public_no_predecessor(output: &Path, tag: &str, target: &str) -> Result<()> {
    ensure!(
        !tag.is_empty() && !target.is_empty(),
        "published N-1 receipt requires a tag and target"
    );
    fs::create_dir_all(output)?;
    let parent = output.canonicalize()?;
    ensure!(
        parent == output,
        "N-1 receipt output is not the designated runner directory"
    );
    let mut bytes = serde_json::to_vec_pretty(&json!({
        "schemaVersion": 1, "releasePublished": true, "adopterAcceptance": "not_applicable",
        "fromTag": Value::Null, "toTag": tag, "target": target, "reason": "no previous published Release",
    }))?;
    bytes.push(b'\n');
    let digest = hex::encode(Sha256::digest(&bytes));
    for (name, bytes) in [
        ("acceptance.json", bytes),
        (
            "SHA256SUMS",
            format!("{digest}  acceptance.json\n").into_bytes(),
        ),
    ] {
        let mut file = tempfile::NamedTempFile::new_in(&parent)?;
        file.write_all(&bytes)?;
        file.persist(parent.join(name))?;
    }
    Ok(())
}

fn write_json(path: &Path, record: &Value) -> Result<()> {
    let mut output = fs::File::create_new(path)?;
    serde_json::to_writer_pretty(&mut output, record)?;
    writeln!(output)?;
    Ok(())
}

fn first_lines(value: &str, count: usize) -> String {
    value.lines().take(count).collect::<Vec<_>>().join("\n")
}

fn exit_value(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(1)
    }
    #[cfg(not(unix))]
    status.code().unwrap_or(1)
}

fn utc_timestamp(offset: Option<&str>) -> Result<String> {
    let mut date = Command::new("date");
    date.arg("-u");
    if let Some(offset) = offset {
        date.args(["-d", offset]);
    }
    let output = date.arg("+%Y-%m-%dT%H:%M:%SZ").output()?;
    ensure!(output.status.success(), "cannot read the runner clock");
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn is_full_commit(value: &str) -> bool {
    crate::lower_hex::has_width(value, &[40])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn public_no_predecessor_receipt_has_the_exact_published_tag_and_checksum() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        record_public_no_predecessor(&root, "v1.2.3", "x86_64-unknown-linux-gnu").unwrap();
        let bytes = fs::read(root.join("acceptance.json")).unwrap();
        let record: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(record["adopterAcceptance"], "not_applicable");
        assert_eq!(record["releasePublished"], true);
        assert_eq!(record["toTag"], "v1.2.3");
        assert!(record["fromTag"].is_null());
        assert_eq!(
            fs::read_to_string(root.join("SHA256SUMS")).unwrap(),
            format!("{}  acceptance.json\n", hex::encode(Sha256::digest(bytes))),
        );
    }

    #[test]
    fn compatibility_probe_requires_distinct_bound_revisions() {
        let workflow_ref = "fixture/repo/.github/workflows/release.yml@first";
        let mut receipt =
            json!({"issuer": {"workflowRef": workflow_ref}, "release": {"commit": "second"}});
        assert!(probe_matches(&receipt, workflow_ref, "second"));
        assert!(!probe_matches(&receipt, workflow_ref, "third"));
        receipt["release"]["commit"] = "first".into();
        assert!(!probe_matches(&receipt, workflow_ref, "first"));
    }

    #[test]
    fn reuse_receipt_requires_exactly_one_matching_successful_tool_job() {
        let name = "release_tools (ubuntu-24.04, ubuntu-x86_64, cockpit-release)";
        let mut run = json!({
            "workflowName": "ai-cockpit release evidence", "event": "workflow_dispatch",
            "headSha": "a".repeat(40),
            "jobs": [{"name": name, "conclusion": "success"}],
        });
        let receipt = reuse_receipt(&run, "10", "artifact").unwrap();
        assert_eq!(receipt["releaseToolJob"], name);
        run["jobs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": name, "conclusion": "success"}));
        assert!(reuse_receipt(&run, "10", "artifact").is_err());
        run["jobs"] = json!([{"name": name, "conclusion": "failure"}]);
        assert!(reuse_receipt(&run, "10", "artifact").is_err());
    }

    #[test]
    fn verify_reads_the_registered_helper_and_checks_its_checksum() {
        let fixture = tempfile::tempdir().unwrap();
        let tools = fixture.path().join("tools");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("cockpit-release"), b"ordinary binary fixture").unwrap();
        let digest = hex::encode(Sha256::digest(b"ordinary binary fixture"));
        let receipt = tools.join("cockpit-release.sha256");
        fs::write(&receipt, format!("{digest}  cockpit-release\n")).unwrap();
        assert!(verify(fixture.path(), "x86_64-unknown-linux-gnu").is_ok());
        fs::write(&receipt, format!("{digest}  another-file\n")).unwrap();
        assert!(
            verify(fixture.path(), "x86_64-unknown-linux-gnu")
                .unwrap_err()
                .to_string()
                .contains("different artifact")
        );
        fs::write(&receipt, format!("{}  cockpit-release\n", "0".repeat(64))).unwrap();
        assert!(
            verify(fixture.path(), "x86_64-unknown-linux-gnu")
                .unwrap_err()
                .to_string()
                .contains("digest does not match")
        );
    }
    #[test]
    fn only_a_complete_inventory_can_confirm_missing_or_expired_release_helper() {
        let name = "cockpit-release-tool-ubuntu-x86_64";
        let empty = json!({"total_count":0, "artifacts":[]});
        let expired = json!({"total_count":1, "artifacts":[{"name":name, "expired":true}]});
        let available = json!({"total_count":1, "artifacts":[{"name":name, "expired":false}]});
        assert_eq!(
            helper_artifact_availability(&empty, name).unwrap(),
            HelperArtifactAvailability::Absent
        );
        assert_eq!(
            helper_artifact_availability(&expired, name).unwrap(),
            HelperArtifactAvailability::Expired
        );
        assert_eq!(
            helper_artifact_availability(&available, name).unwrap(),
            HelperArtifactAvailability::Available
        );
        for unproved in [
            json!({"message":"forbidden"}),
            json!({"total_count":2,"artifacts":[{"name":"other","expired":false}]}),
            json!({"total_count":1,"artifacts":[{"name":"other","expired":false}]}),
            json!({"total_count":1,"artifacts":[{"expired":false}]}),
            json!({"total_count":1,"artifacts":[{"name":name}]}),
            json!({"total_count":2,"artifacts":[
                {"name":name,"expired":true},{"name":name,"expired":false}
            ]}),
        ] {
            assert!(
                helper_artifact_availability(&unproved, name).is_err(),
                "{unproved}"
            );
        }
    }
    #[test]
    fn unavailable_helper_receipt_cannot_select_another_run_or_workflow() {
        let sha = "b".repeat(40);
        let mut receipt = reuse_receipt(
            &json!({
                "workflowName":"ai-cockpit release evidence",
                "event":"workflow_dispatch",
                "headSha":"a".repeat(40),
                "jobs":[{"name":"release_tools (ubuntu-24.04, ubuntu-x86_64, cockpit-release)",
                         "conclusion":"success"}],
            }),
            "10",
            POST_RELEASE_ARTIFACT,
        )
        .unwrap();
        receipt["issuerRunId"] = "11".into();
        receipt["issuerWorkflowSha"] = sha.clone().into();
        assert!(unavailable_rebuild_reason(&receipt, "10", "11", &sha).is_err());
        record_helper_availability(&mut receipt, HelperArtifactAvailability::Expired);
        assert_eq!(
            unavailable_rebuild_reason(&receipt, "10", "11", &sha).unwrap(),
            ("expired", "helper_artifact_unavailable")
        );
        assert!(unavailable_rebuild_reason(&receipt, "12", "11", &sha).is_err());
        assert!(unavailable_rebuild_reason(&receipt, "10", "12", &sha).is_err());
        assert!(unavailable_rebuild_reason(&receipt, "10", "11", &"c".repeat(40)).is_err());
        receipt["artifactAvailability"] = "download_failed".into();
        assert!(unavailable_rebuild_reason(&receipt, "10", "11", &sha).is_err());
    }

    #[test]
    fn authorized_legacy_helper_job_remains_bound_at_restore_and_probe() {
        let job = "build (ubuntu-24.04, x86_64-unknown-linux-gnu, tar.gz, ubuntu-x86_64, cockpit-release)";
        let workflow = "b".repeat(40);
        let run = json!({
            "workflowName": "ai-cockpit release evidence",
            "event": "workflow_dispatch",
            "headSha": "a".repeat(40),
            "jobs": [{"name": job, "conclusion": "success"}],
        });
        let mut receipt = reuse_receipt(&run, "10", POST_RELEASE_ARTIFACT).unwrap();
        receipt["issuerRunId"] = "11".into();
        receipt["issuerWorkflowSha"] = workflow.clone().into();
        assert_eq!(receipt["releaseToolJob"], job);
        record_helper_availability(&mut receipt, HelperArtifactAvailability::Available);
        assert_eq!(
            unavailable_rebuild_reason(&receipt, "10", "11", &workflow).unwrap(),
            (
                "producer_identity_unavailable",
                "helper_producer_identity_unavailable"
            )
        );
        record_helper_availability(&mut receipt, HelperArtifactAvailability::Absent);
        assert_eq!(
            unavailable_rebuild_reason(&receipt, "10", "11", &workflow).unwrap(),
            ("absent", "helper_artifact_unavailable")
        );
        for wrong in [
            format!("{job} (unrelated)"),
            "release_tools (ubuntu-24.04, ubuntu-x86_64, cockpit-release) (unrelated)".to_owned(),
        ] {
            let mut wrong_run = run.clone();
            wrong_run["jobs"][0]["name"] = wrong.clone().into();
            assert!(reuse_receipt(&wrong_run, "10", POST_RELEASE_ARTIFACT).is_err());
            let mut wrong_receipt = receipt.clone();
            wrong_receipt["releaseToolJob"] = wrong.into();
            assert!(unavailable_rebuild_reason(&wrong_receipt, "10", "11", &workflow).is_err());
        }
        assert!(unavailable_rebuild_reason(&receipt, "12", "11", &workflow).is_err());
        assert!(unavailable_rebuild_reason(&receipt, "10", "12", &workflow).is_err());
        assert!(unavailable_rebuild_reason(&receipt, "10", "11", &"c".repeat(40)).is_err());
        receipt["artifact"] = "different-artifact".into();
        assert!(unavailable_rebuild_reason(&receipt, "10", "11", &workflow).is_err());
    }

    #[test]
    fn historical_helper_receipt_cannot_treat_current_issuer_as_producer() {
        let workflow = "b".repeat(40);
        for job in [
            "release_tools (ubuntu-24.04, ubuntu-x86_64, cockpit-release)",
            "build (ubuntu-24.04, x86_64-unknown-linux-gnu, tar.gz, ubuntu-x86_64, cockpit-release)",
        ] {
            let run = json!({
                "workflowName": "ai-cockpit release evidence",
                "event": "workflow_dispatch",
                "headSha": "a".repeat(40),
                "jobs": [{"name": job, "conclusion": "success"}],
            });
            let mut receipt = reuse_receipt(&run, "10", POST_RELEASE_ARTIFACT).unwrap();
            receipt["schemaVersion"] = 1.into();
            receipt["kind"] = "post_release_helper_reuse".into();
            receipt["state"] = "reused".into();
            receipt["issuerRunId"] = "11".into();
            receipt["sourceWorkflowSha"] = workflow.clone().into();
            assert!(
                unavailable_rebuild_reason(&receipt, "10", "11", &workflow).is_err(),
                "current issuer-only evidence selected an old executable: {job}"
            );
        }
    }

    #[test]
    fn unproved_helper_bytes_cannot_enter_the_current_issuer_build_slot() {
        let fixture = tempfile::tempdir().unwrap();
        let directory = Dir::open_ambient_dir(fixture.path(), ambient_authority()).unwrap();
        assert!(require_empty_rebuild_destination(&directory).is_ok());
        for name in ["cockpit-release", "cockpit-release.sha256"] {
            let path = fixture.path().join(name);
            fs::write(&path, b"not independently attributed").unwrap();
            assert!(require_empty_rebuild_destination(&directory).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"not independently attributed");
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn helper_rebuild_rejects_wrong_commit_and_modified_tracked_checkout() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let git = |arguments: &[&str]| {
            let output = Command::new("git")
                .current_dir(root)
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        fs::write(root.join("fixture.rs"), "fn main() {}\n").unwrap();
        git(&["add", "fixture.rs"]);
        git(&[
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "user.name=Fixture",
            "commit",
            "-qm",
            "fixture",
        ]);
        let revision = git(&["rev-parse", "HEAD"]);
        assert!(require_workflow_checkout(root, &revision).is_ok());
        assert!(require_workflow_checkout(root, &"0".repeat(40)).is_err());
        fs::write(root.join("fixture.rs"), "fn main() { panic!(); }\n").unwrap();
        assert!(require_workflow_checkout(root, &revision).is_err());
    }
}

#[cfg(unix)]
mod public_acceptance_pair;
