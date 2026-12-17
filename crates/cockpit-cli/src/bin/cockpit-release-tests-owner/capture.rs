use super::Request;
use anyhow::{Context, Result, bail, ensure};
use cockpit_core::Digest;
use cockpit_verification::{
    MAX_TASK_OUTPUT_CAPTURE_BYTES, VerificationCommand, VerificationReusePolicy,
    VerificationSupervisorLaunch, execute_bounded_with_process_observer_and_start_gate_supervised,
    task_output_capture_paths,
};
use std::{ffi::OsString, fs, path::Path, sync::Arc, time::Instant};

const COMPONENT_LIMIT: u64 = 512 * 1024;

pub(super) fn owned_capture(
    request: &Request,
    executable: &Path,
    node: &str,
    argv: Vec<String>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    owned_capture_with_environment(request, executable, node, argv, Vec::new(), deadline)
}

pub(super) fn owned_capture_with_environment(
    request: &Request,
    executable: &Path,
    node: &str,
    argv: Vec<String>,
    extra_env: Vec<(OsString, OsString)>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    let scratch = tempfile::tempdir_in(&request.scratch)?;
    let private_home = scratch.path().join("home");
    let tmp = scratch.path().join("tmp");
    let capture = scratch.path().join("capture");
    for dir in [&private_home, &tmp, &capture] {
        fs::create_dir(dir)?;
    }
    let exe = executable.to_str().context("runtime path must be UTF-8")?;
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|budget| !budget.is_zero())
        .context("approved owner lease expired before spawn")?;
    let mut environment = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), private_home.into_os_string()),
        ("TMPDIR".into(), tmp.into_os_string()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
    ];
    environment.retain(|(initial, _)| {
        !extra_env
            .iter()
            .any(|(override_key, _)| override_key == initial)
    });
    environment.extend(extra_env);
    let child = VerificationCommand::new(node, exe, argv, VerificationReusePolicy::NeverReuse)
        .with_current_dir(&request.source)
        .with_cleared_environment()
        .with_environment(environment)
        .with_nonreusable_timeout(remaining.min(std::time::Duration::from_secs(900)))
        .map_err(anyhow::Error::msg)?;
    let command_digest = child.command_digest();
    let supervisor = VerificationSupervisorLaunch::for_current_executable(vec![
        "__verification-supervisor".into(),
    ])?
    .with_task_output_capture(&capture, COMPONENT_LIMIT);
    #[cfg(unix)]
    let supervisor = supervisor.with_owner_deadline(deadline);
    let start_gate = Arc::new(
        |_id: &str, spawn: &mut dyn FnMut() -> Result<std::process::Child, String>| spawn(),
    );
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![child],
        1,
        |_id, _process_id, _started| Ok(()),
        start_gate,
        supervisor,
    )?;
    let [record] = receipt.execution_records.as_slice() else {
        bail!("source child has no unique owned terminal");
    };
    ensure!(
        record.node_id == node
            && record.command_digest == command_digest
            && record.spawned
            && record.passed
            && record.exit_code == Some(0)
            && !record.timed_out
            && record.termination_signal.is_none()
            && !record.unmanaged_descendants_unproved
            && record.cleanup_uncertainty.is_none(),
        "source child did not reach the required owned success terminal"
    );
    let captured = record
        .task_output_capture
        .as_ref()
        .filter(|output| output.complete)
        .context("source child capture is incomplete")?;
    ensure!(
        captured.max_bytes <= COMPONENT_LIMIT && COMPONENT_LIMIT <= MAX_TASK_OUTPUT_CAPTURE_BYTES,
        "source child capture reused an unreviewed budget"
    );
    let (stdout, stderr) = task_output_capture_paths(&capture, node);
    let read_capture =
        |path: &Path, stream: &cockpit_verification::CapturedOutputStream| -> Result<Vec<u8>> {
            let metadata = fs::symlink_metadata(path)?;
            ensure!(
                metadata.is_file()
                    && metadata.len() == stream.bytes_written
                    && metadata.len() <= COMPONENT_LIMIT
                    && stream.complete
                    && stream.failure.is_none(),
                "source child capture file does not match the owned record"
            );
            let bytes = fs::read(path)?;
            let expected = format!("sha256:{}", stream.sha256);
            ensure!(
                Digest::sha256_bytes(&bytes).as_str() == expected,
                "source child capture digest differs"
            );
            Ok(bytes)
        };
    let output = read_capture(&stdout, &captured.stdout)?;
    read_capture(&stderr, &captured.stderr)?;
    scratch.close()?;
    ensure!(
        Instant::now() < deadline,
        "owned Release tests-only child exceeded approved cutoff"
    );
    Ok(output)
}
