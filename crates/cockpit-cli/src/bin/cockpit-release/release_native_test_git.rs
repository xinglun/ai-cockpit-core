use super::release_native_test_observation::{
    CommittedNativeObservation, LocalLaneContext, observe_committed_native_source,
};
use cockpit_verification::{VerificationCommand, VerificationReusePolicy, execute_bounded};
use std::{env, fs, path::Path, time::Duration};

pub(super) fn read_local_scope(
    trusted_git: &Path,
    request: LocalLaneContext<'_>,
    controller: &Path,
    candidate: &Path,
    source_reference: &str,
) -> Result<CommittedNativeObservation, &'static str> {
    if !trusted_git.is_absolute() {
        return Err("absolute_trusted_git_path_required");
    }
    if !controller.is_absolute() || !candidate.is_absolute() {
        return Err("absolute_checkout_path_required");
    }
    let git = trusted_git
        .canonicalize()
        .map_err(|_| "native_git_unavailable")?;
    let controller = controller
        .canonicalize()
        .map_err(|_| "controller_unavailable")?;
    let candidate = candidate
        .canonicalize()
        .map_err(|_| "candidate_unavailable")?;
    if git.starts_with(&controller)
        || git.starts_with(&candidate)
        || !fs::symlink_metadata(&git).is_ok_and(|metadata| metadata.is_file())
    {
        return Err("native_git_outside_both_checkouts_required");
    }
    let ambient_git = env::var_os("PATH").ok_or("trusted_native_git_path_missing")?;
    let ambient_git = env::split_paths(&ambient_git)
        .map(|directory| directory.join(format!("git{}", env::consts::EXE_SUFFIX)))
        .find(|program| program.is_file())
        .ok_or("trusted_native_git_path_missing")?;
    if !ambient_git.is_absolute()
        || ambient_git.canonicalize().ok().as_ref() != Some(&git)
        || env::vars_os().any(|(key, _)| {
            key.to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
        })
    {
        return Err("native_git_reader_environment_not_owned");
    }
    observe_committed_native_source(
        &|cwd, args| owned_git_read(&git, cwd, args),
        &|repository, oid, bytes| {
            let results = cockpit_git::read_exact_blobs_bounded(
                repository,
                &[(oid, bytes)],
                Duration::from_secs(10),
            )
            .map_err(|_| "committed_native_manifest_capture_failed")?;
            let [manifest]: [Vec<u8>; 1] = results
                .try_into()
                .map_err(|_| "committed_native_manifest_capture_count")?;
            Ok(manifest)
        },
        request,
        &controller,
        &candidate,
        source_reference,
    )
}

fn owned_git_read(git: &Path, work_dir: &Path, args: &[&str]) -> Result<String, &'static str> {
    let state = [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        (
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        ),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_TERMINAL_PROMPT", "0"),
    ];
    let environment = state
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .chain(env::var_os("SystemRoot").map(|value| ("SystemRoot".into(), value)))
        .collect();
    let argv = [
        "--no-optional-locks",
        "--no-replace-objects",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
    ]
    .into_iter()
    .chain(args.iter().copied())
    .map(str::to_owned)
    .collect();
    let id = "release_verification_git_read";
    let command = VerificationCommand::new(
        id,
        git.to_str().ok_or("native_git_path_not_unicode")?,
        argv,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(work_dir)
    .with_cleared_environment()
    .with_environment(environment)
    .with_timeout_seconds(10);
    let digest = command.command_digest();
    let output = execute_bounded(vec![command], 1).map_err(|_| "release_git_observation_failed")?;
    let [record] = output.execution_records.as_slice() else {
        return Err("release_git_observation_not_one_execution");
    };
    if record.node_id != id
        || record.command_digest != digest
        || !record.spawned
        || !record.passed
        || record.exit_code != Some(0)
        || record.termination_signal.is_some()
        || record.timed_out
        || record.stdout_truncated
        || record.stderr_truncated
        || record.cleanup_uncertainty.is_some()
        || !record.stderr_hex.is_empty()
    {
        return Err("release_git_observation_unconfirmed");
    }
    let bytes = hex::decode(&record.stdout_hex).map_err(|_| "invalid_release_git_capture")?;
    String::from_utf8(bytes).map_err(|_| "release_git_output_not_utf8")
}

#[test]
fn refuses_relative_adapter_tool_before_any_git_process() {
    let lane = cockpit_release::release_native_test_lane::NativeReleaseTestLane::registered()
        .find(|lane| lane.matches_current_process())
        .unwrap();
    let request = LocalLaneContext {
        repository: "owner/repository",
        controller_revision: "",
        workflow_reference: "",
        expected_workflow_blob: "",
        owner: "",
        actor: "",
        triggering_actor: "",
        run_id: 0,
        attempt: 0,
        source_revision: "",
        lane,
    };
    let root = env::current_dir().unwrap();
    assert!(matches!(
        read_local_scope(Path::new("git"), request, &root, &root, ""),
        Err("absolute_trusted_git_path_required")
    ));
}
