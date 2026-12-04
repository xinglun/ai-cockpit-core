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

mod release_handoff;
mod release_preflight;

fn main() {
    let result = (|| -> Result<i32> {
        let root = env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?;
        let mut arguments = env::args_os().skip(1);
        let operation = arguments.next();
        ensure!(
            arguments.next().is_none(),
            "unexpected release helper arguments"
        );
        match operation {
            None => {
                let target = env::var("TARGET").context("release build target missing")?;
                verify(Path::new(&root), &target).map(|()| 0)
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
        .arg(output);
    if env::var("GITHUB_RUN_ATTEMPT")?.parse::<u64>()? > 1 {
        command.arg("--resume");
    }
    Err(command.exec()).context("cannot launch the verified public acceptance helper")
}

fn restore(root: &Path) -> Result<()> {
    const ARTIFACT: &str = "cockpit-release-tool-ubuntu-x86_64";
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
    let receipt = reuse_receipt(&run, &run_id, ARTIFACT)?;
    let artifacts = github_json(
        &root,
        &[
            "api",
            &format!("repos/{repository}/actions/runs/{run_id}/artifacts"),
        ],
    )?;
    ensure!(
        artifacts["artifacts"].as_array().is_some_and(|items| items
            .iter()
            .any(|artifact| artifact["expired"] == false && artifact["name"] == ARTIFACT)),
        "the requested reuse run has no unexpired Ubuntu release helper artifact"
    );

    let workspace = Dir::open_ambient_dir(&root, ambient_authority())?;
    match workspace.create_dir("tools") {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let tools = workspace.open_dir_nofollow("tools")?;
    let status = Command::new("gh")
        .current_dir(&root)
        .args([
            "run",
            "download",
            &run_id,
            "--repo",
            &repository,
            "--name",
            ARTIFACT,
            "--dir",
            "tools",
        ])
        .status()
        .context("download the authorized release helper")?;
    ensure!(status.success(), "release helper download failed: {status}");
    verify(&root, "x86_64-unknown-linux-gnu")?;
    let output = tools.open_with(
        "post-release-helper.json",
        OpenOptions::new().write(true).create_new(true),
    )?;
    serde_json::to_writer_pretty(output, &receipt)?;
    Ok(())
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

fn reuse_receipt(run: &Value, run_id: &str, artifact: &str) -> Result<Value> {
    let head = run["headSha"].as_str().unwrap_or_default();
    let jobs = run["jobs"]
        .as_array()
        .context("missing release-tool job inventory")?;
    let mut successful = jobs.iter().filter_map(|job| {
        let name = job["name"].as_str()?;
        (name.starts_with("release_tools (ubuntu-24.04, ubuntu-x86_64, cockpit-release)")
            && job["conclusion"] == "success")
            .then_some(name)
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
        "schemaVersion": 1, "kind": "post_release_helper_reuse", "state": "reused",
        "runId": run_id, "artifact": artifact, "workflowName": run["workflowName"], "headSha": head,
        "releaseToolJob": job,
    }))
}

fn probe_post_release(root: &Path) -> Result<i32> {
    let root = root.canonicalize()?;
    let workflow_sha = env::var("GITHUB_SHA")?;
    ensure!(
        is_full_commit(&workflow_sha),
        "current workflow SHA is not a full lowercase commit"
    );
    let actual = Command::new("git")
        .current_dir(&root)
        .args(["--no-replace-objects", "rev-parse", "HEAD"])
        .output()?;
    ensure!(
        actual.status.success()
            && actual.stdout.strip_suffix(b"\n") == Some(workflow_sha.as_bytes()),
        "release helper repair source is not the workflow checkout"
    );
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
    let helper = tools.join("cockpit-release");
    let scratch = tempfile::Builder::new()
        .prefix("post-release-helper-compatibility.")
        .tempdir_in(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?)?;
    verify(&root, "x86_64-unknown-linux-gnu")?;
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
    let repair_applied = if let Err((_, diagnostic)) = probe("initial") {
        failure(
            "post-release-helper-compatibility.initial.json",
            "helper_handoff_protocol_incompatible",
            first_lines(&diagnostic, 4),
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
                "repaired_helper_protocol_incompatible",
                first_lines(&diagnostic, 4),
            )?;
            eprintln!("{diagnostic}");
            return Ok(code);
        }
        true
    } else {
        false
    };
    write_json(
        &tools.join("post-release-helper-compatibility.json"),
        &json!({
            "schemaVersion": 1, "kind": "post_release_helper_compatibility", "state": "passed",
            "runId": run_id, "probe": binding, "repairApplied": repair_applied,
        }),
    )?;
    let sidecar = fs::read_to_string(tools.join("cockpit-release.sha256"))?;
    let digest = helper_checksum(&sidecar, "cockpit-release")?;
    write_json(
        &tools.join("post-release-helper-repair.json"),
        &json!({
            "schemaVersion": 1, "kind": "post_release_helper_repair",
            "state": if repair_applied { "built_once" } else { "not_needed" }, "runId": run_id,
            "sourceWorkflowSha": workflow_sha, "package": "cockpit-release",
            "helperDigest": format!("sha256:{digest}"), "buildCount": u32::from(repair_applied),
            "productPackagesRebuilt": false,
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
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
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
}
