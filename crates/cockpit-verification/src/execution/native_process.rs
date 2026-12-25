use super::*;

#[cfg(any(test, not(target_os = "macos")))]
#[path = "fallback_cleanup_rule.rs"]
mod fallback_cleanup_rule;
#[cfg(any(test, not(target_os = "macos")))]
use fallback_cleanup_rule::fallback_cleanup_unconfirmed;

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MacOwnedChildIdentity {
    pub(super) pid: u32,
    pub(super) started_seconds: u64,
    pub(super) started_microseconds: u64,
}

#[cfg(target_os = "macos")]
pub(super) fn mac_process_identity(pid: u32) -> std::io::Result<MacOwnedChildIdentity> {
    if !(2..=i32::MAX as u32).contains(&pid) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid child PID",
        ));
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if read != size || info.pbi_pid != pid || info.pbi_start_tvsec == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "owned child birth identity is unavailable",
        ));
    }
    Ok(MacOwnedChildIdentity {
        pid,
        started_seconds: info.pbi_start_tvsec,
        started_microseconds: info.pbi_start_tvusec,
    })
}

#[cfg(target_os = "macos")]
pub(super) fn mac_register_spawned_child(child: &Child) {
    let pid = child.id();
    let identity = mac_process_identity(pid).ok();
    MAC_SPAWN_IDENTITIES.with(|recorded| {
        let mut recorded = recorded.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(entry) = recorded.entry(pid) {
            entry.insert(identity);
        } else {
            recorded.insert(pid, None);
        }
    });
}

#[cfg(target_os = "macos")]
pub(super) fn mac_expected_child_identity(pid: u32) -> std::io::Result<MacOwnedChildIdentity> {
    MAC_SPAWN_IDENTITIES
        .with(|recorded| recorded.borrow().get(&pid).copied().flatten())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "child identity is not uniquely registered",
            )
        })
}

#[cfg(target_os = "macos")]
pub(super) fn mac_observe_owned_child_identity(
    child: &Child,
) -> std::io::Result<MacOwnedChildIdentity> {
    supervisor_pipe::observe_owned_child_exit(child)?;
    mac_process_identity(child.id())
}

#[cfg(target_os = "macos")]
pub(super) fn mac_reject_known_identity_change(child: &Child) -> std::io::Result<()> {
    let expected = mac_expected_child_identity(child.id());
    let observed = mac_process_identity(child.id());
    match (expected, observed) {
        (Ok(expected), Ok(observed)) if expected != observed => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "owned child identity changed",
        )),
        (Err(_), Ok(_)) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "spawned child identity was not recorded",
        )),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MacGroupSignalResult {
    IdentityUnconfirmed,
    Attempted { returned: i32, errno: Option<i32> },
}

#[cfg(target_os = "macos")]
impl MacGroupSignalResult {
    pub(super) fn attempted(self) -> bool {
        matches!(self, Self::Attempted { .. })
    }

    pub(super) fn diagnostic(self) -> String {
        match self {
            Self::IdentityUnconfirmed => "not_attempted_identity_unconfirmed".into(),
            Self::Attempted { returned, errno } => {
                format!("attempted=true return={returned} errno={errno:?}")
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_signal_if_same_identity(
    expected: MacOwnedChildIdentity,
    mut observe: impl FnMut() -> std::io::Result<MacOwnedChildIdentity>,
    mut signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    if observe().ok() != Some(expected) || observe().ok() != Some(expected) {
        return MacGroupSignalResult::IdentityUnconfirmed;
    }
    let (returned, errno) = signal(expected.pid);
    MacGroupSignalResult::Attempted { returned, errno }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_signal_registered_group_with(
    child_id: u32,
    observe: impl FnMut() -> std::io::Result<MacOwnedChildIdentity>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    let Ok(expected) = mac_expected_child_identity(child_id) else {
        return MacGroupSignalResult::IdentityUnconfirmed;
    };
    mac_signal_if_same_identity(expected, observe, signal)
}

#[cfg(target_os = "macos")]
pub(super) fn mac_signal_owned_group(child: &Child, child_id: u32) -> MacGroupSignalResult {
    mac_signal_owned_group_with(child, child_id, |pid| {
        let returned = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        let errno = (returned == -1)
            .then(|| std::io::Error::last_os_error().raw_os_error())
            .flatten();
        (returned, errno)
    })
}

#[cfg(target_os = "macos")]
pub(super) fn mac_signal_owned_group_with(
    child: &Child,
    child_id: u32,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    if child.id() != child_id {
        return MacGroupSignalResult::IdentityUnconfirmed;
    }
    mac_signal_registered_group_with(child_id, || mac_observe_owned_child_identity(child), signal)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OutputIdentity<'a> {
    pub(super) success: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) termination_signal: Option<i32>,
    pub(super) stdout: &'a [u8],
    pub(super) stderr: &'a [u8],
    pub(super) stdout_truncated: bool,
    pub(super) stderr_truncated: bool,
    pub(super) timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) task_output_capture: Option<&'a TaskOutputCaptureRecord>,
}

pub(super) struct StreamCapture {
    pub(super) bytes: Vec<u8>,
    pub(super) truncated: bool,
    pub(super) failed: bool,
    pub(super) timed_out: bool,
    pub(super) task_sink: Option<TaskOutputSink>,
    pub(super) task_output: Option<CapturedOutputStream>,
}

pub(super) struct PreparedTaskOutputCapture {
    pub(super) max_bytes: u64,
    pub(super) stdout: File,
    pub(super) stderr: File,
    pub(super) reserved_bytes: Arc<AtomicU64>,
}

pub(super) struct TaskOutputSink {
    pub(super) file: Option<File>,
    pub(super) max_bytes: u64,
    pub(super) reserved_bytes: Arc<AtomicU64>,
    pub(super) bytes_written: u64,
    pub(super) hasher: Sha256,
    pub(super) failure: Option<String>,
}

impl PreparedTaskOutputCapture {
    pub(super) fn into_sinks(self) -> (TaskOutputSink, TaskOutputSink) {
        let make_sink = |file| TaskOutputSink {
            file: Some(file),
            max_bytes: self.max_bytes,
            reserved_bytes: Arc::clone(&self.reserved_bytes),
            bytes_written: 0,
            hasher: Sha256::new(),
            failure: None,
        };
        (make_sink(self.stdout), make_sink(self.stderr))
    }

    pub(super) fn finish_without_spawn(self, reason: &str) -> TaskOutputCaptureRecord {
        let max_bytes = self.max_bytes;
        let (mut stdout, mut stderr) = self.into_sinks();
        stdout.failure = Some(reason.to_owned());
        stderr.failure = Some(reason.to_owned());
        let stdout = stdout.finish(false);
        let stderr = stderr.finish(false);
        TaskOutputCaptureRecord {
            max_bytes,
            complete: false,
            stdout,
            stderr,
        }
    }
}

impl TaskOutputSink {
    pub(super) fn capture(&mut self, bytes: &[u8]) {
        if self.failure.is_some() || bytes.is_empty() {
            return;
        }
        let accepted = reserve_task_output_bytes(&self.reserved_bytes, self.max_bytes, bytes.len());
        if accepted < bytes.len() {
            self.failure = Some("task output capture exceeded its byte budget".into());
        }
        if accepted == 0 {
            return;
        }
        let Some(file) = self.file.as_mut() else {
            self.failure = Some("task output capture file is unavailable".into());
            return;
        };
        if let Err(error) = file.write_all(&bytes[..accepted]) {
            self.failure = Some(format!("write task output capture: {error}"));
            return;
        }
        self.hasher.update(&bytes[..accepted]);
        self.bytes_written = self.bytes_written.saturating_add(accepted as u64);
    }

    pub(super) fn finish(mut self, stream_complete: bool) -> CapturedOutputStream {
        if !stream_complete {
            self.failure
                .get_or_insert_with(|| "task output stream did not close cleanly".into());
        }
        if let Some(file) = self.file.as_mut() {
            if let Err(error) = file.flush() {
                self.failure
                    .get_or_insert_with(|| format!("flush task output capture: {error}"));
            }
            if let Err(error) = file.sync_all() {
                self.failure
                    .get_or_insert_with(|| format!("sync task output capture: {error}"));
            }
        }
        if let Some(file) = self.file.take()
            && let Err(error) = close_task_output_file(file)
        {
            self.failure
                .get_or_insert_with(|| format!("close task output capture: {error}"));
        }
        let complete = stream_complete && self.failure.is_none();
        CapturedOutputStream {
            bytes_written: self.bytes_written,
            sha256: format!("{:x}", self.hasher.finalize()),
            complete,
            failure: self.failure,
        }
    }
}

pub(super) fn reserve_task_output_bytes(
    reserved: &AtomicU64,
    maximum: u64,
    requested: usize,
) -> usize {
    let requested = u64::try_from(requested).unwrap_or(u64::MAX);
    loop {
        let current = reserved.load(Ordering::Acquire);
        let accepted = requested.min(maximum.saturating_sub(current));
        if accepted == 0 {
            return 0;
        }
        if reserved
            .compare_exchange_weak(
                current,
                current.saturating_add(accepted),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            return usize::try_from(accepted).unwrap_or(usize::MAX);
        }
    }
}

pub(super) fn prepare_task_output_capture(
    config: &SupervisorTaskOutputCapture,
    node_id: &str,
) -> Result<PreparedTaskOutputCapture, String> {
    if config.max_bytes == 0 || config.max_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
        return Err("task output capture byte budget is outside the supported range".into());
    }
    if !config.directory.is_absolute() {
        return Err("task output capture directory must be absolute".into());
    }
    let metadata = std::fs::symlink_metadata(&config.directory)
        .map_err(|error| format!("inspect task output capture directory: {error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("task output capture directory is not a regular directory".into());
    }
    let directory = config
        .directory
        .canonicalize()
        .map_err(|error| format!("resolve task output capture directory: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(&directory)
            .map_err(|error| format!("inspect resolved task output directory: {error}"))?;
        if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
            return Err("task output capture directory is not privately owned".into());
        }
    }
    let (stdout_path, stderr_path) = task_output_capture_paths(&directory, node_id);
    let stdout = create_task_output_file(&stdout_path)
        .map_err(|error| format!("create task stdout capture: {error}"))?;
    let stderr = match create_task_output_file(&stderr_path) {
        Ok(file) => file,
        Err(error) => {
            let close_result = close_task_output_file(stdout);
            let remove_result = std::fs::remove_file(&stdout_path);
            let cleanup = match (close_result, remove_result) {
                (Ok(()), Ok(())) => String::new(),
                (Err(close_error), Ok(())) => format!("; stdout close failed: {close_error}"),
                (Ok(()), Err(remove_error)) => format!("; stdout cleanup failed: {remove_error}"),
                (Err(close_error), Err(remove_error)) => {
                    format!(
                        "; stdout close failed: {close_error}; stdout cleanup failed: {remove_error}"
                    )
                }
            };
            return Err(format!("create task stderr capture: {error}{cleanup}"));
        }
    };
    Ok(PreparedTaskOutputCapture {
        max_bytes: config.max_bytes,
        stdout,
        stderr,
        reserved_bytes: Arc::new(AtomicU64::new(0)),
    })
}

pub(super) fn create_task_output_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub(super) fn close_task_output_file(file: File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::IntoRawFd;
        let descriptor = file.into_raw_fd();
        if unsafe { libc::close(descriptor) } == -1 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        let handle = file.into_raw_handle();
        if unsafe { windows_sys::Win32::Foundation::CloseHandle(handle.cast()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        drop(file);
        Ok(())
    }
}

pub(super) fn task_capture_setup_failed_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    max_bytes: u64,
    error: String,
) -> ExecutionOutcome {
    let empty_hash = format!("{:x}", Sha256::new().finalize());
    let failed_stream = || CapturedOutputStream {
        bytes_written: 0,
        sha256: empty_hash.clone(),
        complete: false,
        failure: Some(error.clone()),
    };
    ExecutionOutcome {
        spawned: false,
        passed: false,
        exit_code: None,
        termination_signal: None,
        stdout: Vec::new(),
        stderr: error.clone().into_bytes(),
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture: Some(TaskOutputCaptureRecord {
            max_bytes,
            stdout: failed_stream(),
            stderr: failed_stream(),
            complete: false,
        }),
    }
}

pub(super) fn combine_task_output_capture(
    max_bytes: u64,
    stdout: &StreamCapture,
    stderr: &StreamCapture,
) -> TaskOutputCaptureRecord {
    let incomplete_stream = || CapturedOutputStream {
        bytes_written: 0,
        sha256: format!("{:x}", Sha256::new().finalize()),
        complete: false,
        failure: Some("task output stream capture did not finish".into()),
    };
    let stdout = stdout.task_output.clone().unwrap_or_else(incomplete_stream);
    let stderr = stderr.task_output.clone().unwrap_or_else(incomplete_stream);
    let complete = stdout.complete && stderr.complete;
    TaskOutputCaptureRecord {
        max_bytes,
        stdout,
        stderr,
        complete,
    }
}

pub(super) fn validate_task_output_capture_record(
    record: &TaskOutputCaptureRecord,
) -> Result<(), String> {
    if record.max_bytes == 0 || record.max_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
        return Err("verification supervisor task output budget is invalid".into());
    }
    let total_bytes = record
        .stdout
        .bytes_written
        .checked_add(record.stderr.bytes_written)
        .ok_or_else(|| "verification supervisor task output byte count overflowed".to_owned())?;
    if total_bytes > record.max_bytes {
        return Err("verification supervisor task output exceeded its byte budget".into());
    }
    for stream in [&record.stdout, &record.stderr] {
        if stream.sha256.len() != 64
            || !stream
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("verification supervisor task output digest is invalid".into());
        }
        if stream.complete == stream.failure.is_some() {
            return Err("verification supervisor task output completion is inconsistent".into());
        }
    }
    if record.complete != (record.stdout.complete && record.stderr.complete) {
        return Err(
            "verification supervisor task output completion does not match its streams".into(),
        );
    }
    Ok(())
}

pub(super) fn finish_stream_capture(mut capture: StreamCapture) -> StreamCapture {
    if let Some(sink) = capture.task_sink.take() {
        capture.task_output = Some(sink.finish(!capture.failed));
    }
    capture
}

pub(super) struct CaptureWorker {
    pub(super) receiver: mpsc::Receiver<StreamCapture>,
    pub(super) cancel: mpsc::Sender<()>,
}

pub(super) struct ExecutionCleanupScope<'a> {
    pub(super) retained_child: Option<&'a mut Option<Child>>,
    pub(super) managed_linux_cleanup: bool,
}

pub(super) fn execute_captured(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
) -> ExecutionOutcome {
    execute_captured_inner(
        command,
        observer,
        process_start_gate,
        None,
        None,
        None,
        ExecutionCleanupScope {
            retained_child: None,
            managed_linux_cleanup: false,
        },
    )
}

pub(super) fn execute_captured_inner(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    cancellation: Option<&AtomicBool>,
    mut on_started: Option<&mut dyn FnMut(u32) -> Result<(), String>>,
    task_output_capture: Option<&SupervisorTaskOutputCapture>,
    cleanup_scope: ExecutionCleanupScope<'_>,
) -> ExecutionOutcome {
    let ExecutionCleanupScope {
        retained_child,
        managed_linux_cleanup,
    } = cleanup_scope;
    #[cfg(not(target_os = "macos"))]
    let _ = retained_child;
    #[cfg(target_os = "macos")]
    let _ = managed_linux_cleanup;
    let started = Instant::now();
    let timeout_seconds = command.timeout_seconds;
    let timeout = command.timeout();
    let deadline_ms = unix_epoch_millis().saturating_add(timeout.as_nanos().div_ceil(1_000_000));
    let mut prepared_task_capture = match task_output_capture {
        Some(config) => match prepare_task_output_capture(config, &command.id) {
            Ok(prepared) => Some(prepared),
            Err(error) => {
                return task_capture_setup_failed_outcome(
                    started,
                    timeout_seconds,
                    deadline_ms,
                    config.max_bytes,
                    error,
                );
            }
        },
        None => None,
    };
    #[cfg(target_os = "linux")]
    let private_stdin = if let Some(input) = &command.private_input {
        if cancellation.is_none() || !managed_linux_cleanup {
            let mut outcome = observer_failed_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "private input requires the owning native supervisor".into(),
            );
            outcome.spawned = false;
            outcome.output_digest = execution_outcome_digest(&outcome);
            return outcome;
        }
        match sealed_private_stdin(input.as_bytes()) {
            Ok(input) => Some(input),
            Err(error) => {
                let mut outcome = observer_failed_outcome(
                    started,
                    timeout_seconds,
                    deadline_ms,
                    format!("create private sealed execution stdin: {error}"),
                );
                outcome.spawned = false;
                outcome.output_digest = execution_outcome_digest(&outcome);
                return outcome;
            }
        }
    } else {
        None
    };
    let mut process = Command::new(&command.program);
    if command.clear_environment {
        process.env_clear();
    }
    process
        .args(&command.args)
        .envs(command.environment.iter().cloned())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    if let Some(input) = private_stdin {
        process.stdin(input);
    }
    #[cfg(windows)]
    if cancellation.is_some() {
        process.stdin(Stdio::null());
    }
    if let Some(current_dir) = &command.current_dir {
        process.current_dir(current_dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
        process.creation_flags(CREATE_SUSPENDED);
    }
    let mut spawn = || process.spawn().map_err(|error| error.to_string());
    let child = match process_start_gate {
        Some(gate) => gate(&command.id, &mut spawn),
        None => spawn(),
    };
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            if std::env::var_os("AI_COCKPIT_DEBUG_SPAWN").is_some() {
                eprintln!(
                    "ai-cockpit process start rejected for {:?}: {error}",
                    command.program
                );
            }
            return ExecutionOutcome {
                spawned: false,
                passed: false,
                exit_code: None,
                termination_signal: None,
                stdout: Vec::new(),
                stderr: error.into_bytes(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: started.elapsed().as_millis(),
                timeout_seconds,
                deadline_ms,
                cleanup_uncertain: None,
                task_output_capture: prepared_task_capture.take().map(|capture| {
                    capture.finish_without_spawn("verification command did not start")
                }),
            };
        }
    };
    let child_id = child.id();
    let mut group_signal_diagnostic = None;
    #[cfg(target_os = "macos")]
    mac_register_spawned_child(&child);
    #[cfg(windows)]
    let process_tree = match WindowsProcessTree::attach(&child) {
        Some(tree) => tree,
        None => {
            let _ = child.kill();
            let reaped = reap_fallback_child(&mut child).is_some();
            return ExecutionOutcome {
                spawned: true,
                passed: false,
                exit_code: None,
                termination_signal: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: started.elapsed().as_millis(),
                timeout_seconds,
                deadline_ms,
                cleanup_uncertain: (!reaped).then(|| CleanupUncertainty {
                    phase: "fallback_direct_child_reap_unconfirmed".into(),
                    reason: "verification process-tree supervision failed; direct child stop was not observed".into(),
                    remaining_pids: Vec::new(),
                    remaining_pids_truncated: false,
                }),
                task_output_capture: prepared_task_capture.take().map(|capture| {
                    capture.finish_without_spawn("verification process-tree supervision failed")
                }),
            };
        }
    };
    #[cfg(windows)]
    if !resume_suspended_process(&child) {
        drop(process_tree);
        let _ = child.kill();
        let reaped = reap_fallback_child(&mut child).is_some();
        return ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: (!reaped).then(|| CleanupUncertainty {
                phase: "fallback_direct_child_reap_unconfirmed".into(),
                reason:
                    "verification process could not be resumed; direct child stop was not observed"
                        .into(),
                remaining_pids: Vec::new(),
                remaining_pids_truncated: false,
            }),
            task_output_capture: prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification process could not be resumed")
            }),
        };
    }
    if let Some(on_started) = on_started.as_mut()
        && let Err(error) = on_started(child_id)
    {
        let identity_confirmed =
            terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(target_os = "macos")]
        let direct_reaped =
            mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic).is_some();
        #[cfg(not(target_os = "macos"))]
        let direct_reaped = reap_fallback_child(&mut child).is_some();
        #[cfg(windows)]
        drop(process_tree);
        #[cfg(target_os = "macos")]
        let cleanup_uncertain = !identity_confirmed || !direct_reaped;
        #[cfg(not(target_os = "macos"))]
        let cleanup_uncertain =
            fallback_cleanup_unconfirmed!(direct_reaped, false, true, managed_linux_cleanup);
        if cleanup_uncertain {
            let mut outcome = failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                if !identity_confirmed {
                    "child_identity_unconfirmed"
                } else if !direct_reaped {
                    "direct_child_reap_unconfirmed"
                } else {
                    FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED
                },
                &error,
                &[child_id],
            );
            outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification command failed during startup")
            });
            return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
        }
        let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, error);
        outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
            capture.finish_without_spawn("verification command failed during startup")
        });
        return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
    }
    if let Some(observer) = observer
        && let Err(error) = observer(&command.id, child_id, true)
    {
        let identity_confirmed =
            terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(target_os = "macos")]
        let direct_reaped =
            mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic).is_some();
        #[cfg(not(target_os = "macos"))]
        let direct_reaped = reap_fallback_child(&mut child).is_some();
        if direct_reaped {
            let _ = observer(&command.id, child_id, false);
        }
        #[cfg(windows)]
        drop(process_tree);
        #[cfg(target_os = "macos")]
        let cleanup_uncertain = !identity_confirmed || !direct_reaped;
        #[cfg(not(target_os = "macos"))]
        let cleanup_uncertain =
            fallback_cleanup_unconfirmed!(direct_reaped, false, true, managed_linux_cleanup);
        if cleanup_uncertain {
            let mut outcome = failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                if !identity_confirmed {
                    "child_identity_unconfirmed"
                } else if !direct_reaped {
                    "direct_child_reap_unconfirmed"
                } else {
                    FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED
                },
                &error,
                &[child_id],
            );
            outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification command failed during observation")
            });
            return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
        }
        let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, error);
        outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
            capture.finish_without_spawn("verification command failed during observation")
        });
        return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (stdout_sink, stderr_sink) = prepared_task_capture
        .take()
        .map(PreparedTaskOutputCapture::into_sinks)
        .map_or((None, None), |(stdout, stderr)| {
            (Some(stdout), Some(stderr))
        });
    let stdout_worker = stdout.map(|stream| capture_stream_async(stream, stdout_sink));
    let stderr_worker = stderr.map(|stream| capture_stream_async(stream, stderr_sink));
    let deadline = Instant::now() + timeout;
    let (status, mut timed_out, stopped) = loop {
        #[cfg(target_os = "macos")]
        let observed = mac_owned_child_poll(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(not(target_os = "macos"))]
        let observed = child.try_wait();
        match observed {
            Ok(Some(status)) => break (Some(status), false, false),
            Ok(None) if cancellation.is_some_and(|flag| flag.load(Ordering::Acquire)) => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = reap_fallback_child(&mut child);
                let _ = identity_confirmed;
                break (status, false, true);
            }
            Ok(None) if composition::owner_interruption_signal().is_some() => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = reap_fallback_child(&mut child);
                let _ = identity_confirmed;
                break (status, false, true);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = reap_fallback_child(&mut child);
                let _ = identity_confirmed;
                break (status, true, true);
            }
            Err(_) => {
                terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = None;
                break (status, false, true);
            }
        }
    };
    #[cfg(windows)]
    drop(process_tree);
    #[cfg(all(unix, not(target_os = "macos")))]
    if !stopped {
        terminate_descendants(child_id);
    }
    #[cfg(target_os = "macos")]
    let _ = stopped;
    let stdout = receive_capture(stdout_worker);
    let stderr = receive_capture(stderr_worker);
    let task_output_capture = task_output_capture
        .map(|capture| combine_task_output_capture(capture.max_bytes, &stdout, &stderr));
    #[cfg(target_os = "macos")]
    let observer_error = observer.and_then(|observer| observer(&command.id, child_id, false).err());
    #[cfg(not(target_os = "macos"))]
    let observer_error = observer
        .filter(|_| status.is_some())
        .and_then(|observer| observer(&command.id, child_id, false).err());
    let mut stderr_bytes = stderr.bytes;
    append_observer_error(&mut stderr_bytes, observer_error.as_deref());
    let group_signal_truncated =
        append_mac_group_signal_diagnostic(&mut stderr_bytes, group_signal_diagnostic.as_deref());
    let capture_timed_out = stdout.timed_out || stderr.timed_out;
    if capture_timed_out {
        timed_out = true;
    }
    let Some(status) = status else {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: None,
            stdout: stdout.bytes,
            stderr: stderr_bytes,
            stdout_truncated: stdout.truncated,
            stderr_truncated: stderr.truncated || group_signal_truncated,
            output_digest: None,
            output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
            timed_out,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: None,
            task_output_capture,
        };
        let mut outcome = outcome;
        #[cfg(not(target_os = "macos"))]
        apply_cleanup_uncertainty(&mut outcome, fallback_uncertainty(false, capture_timed_out));
        #[cfg(target_os = "macos")]
        apply_cleanup_uncertainty(
            &mut outcome,
            CleanupUncertainty {
                phase: "mac_direct_child_reap_unconfirmed".into(),
                reason: "The directly owned child was not confirmed reaped within bounded grace; it may still be running, and a terminated supervisor does not transfer its Child handle".into(),
                remaining_pids: Vec::new(),
                remaining_pids_truncated: false,
            },
        );
        #[cfg(target_os = "macos")]
        if let Some(slot) = retained_child {
            *slot = Some(child);
        }
        return outcome;
    };
    let termination_signal = status_termination_signal(&status);
    #[cfg(not(target_os = "macos"))]
    let fallback_uncertain =
        fallback_cleanup_unconfirmed!(true, capture_timed_out, stopped, managed_linux_cleanup);
    #[cfg(target_os = "macos")]
    let fallback_uncertain = false;
    if stdout.failed || stderr.failed || fallback_uncertain {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: (!timed_out).then(|| status.code()).flatten(),
            termination_signal,
            stdout: stdout.bytes,
            stderr: stderr_bytes,
            stdout_truncated: stdout.truncated,
            stderr_truncated: stderr.truncated || group_signal_truncated,
            output_digest: None,
            output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
            timed_out,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: None,
            task_output_capture,
        };
        let mut outcome = outcome;
        #[cfg(not(target_os = "macos"))]
        if fallback_uncertain {
            apply_cleanup_uncertainty(&mut outcome, fallback_uncertainty(true, capture_timed_out));
            if stdout.failed || stderr.failed || observer_error.is_some() {
                merge_cleanup_uncertainty(
                    &mut outcome,
                    CleanupUncertainty {
                        phase: "fallback_executor_observation_unconfirmed".into(),
                        reason: "Output capture or terminal observation did not complete".into(),
                        remaining_pids: Vec::new(),
                        remaining_pids_truncated: false,
                    },
                );
            }
        }
        #[cfg(target_os = "macos")]
        if capture_timed_out {
            apply_cleanup_uncertainty(
                &mut outcome,
                CleanupUncertainty {
                    phase: "mac_capture_pipe_owner_unknown".into(),
                    reason: "A descendant may still hold a capture pipe after the directly owned child was reaped; descendant closure cannot be proved".into(),
                    remaining_pids: Vec::new(),
                    remaining_pids_truncated: false,
                },
            );
        }
        return outcome;
    }
    let capture_complete = task_output_capture
        .as_ref()
        .is_none_or(|capture| capture.complete);
    let identity = OutputIdentity {
        success: status.success()
            && !timed_out
            && observer_error.is_none()
            && capture_complete
            && (!cfg!(target_os = "macos")
                || task_output_capture.is_some()
                || (!stdout.truncated && !stderr.truncated)),
        exit_code: status.code(),
        termination_signal,
        stdout: &stdout.bytes,
        stderr: &stderr_bytes,
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated || group_signal_truncated,
        timed_out,
        task_output_capture: task_output_capture.as_ref(),
    };
    let output_digest = serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string());
    ExecutionOutcome {
        spawned: true,
        passed: status.success()
            && !timed_out
            && observer_error.is_none()
            && capture_complete
            && (!cfg!(target_os = "macos")
                || task_output_capture.is_some()
                || (!stdout.truncated && !stderr.truncated)),
        exit_code: (!timed_out).then(|| status.code()).flatten(),
        termination_signal,
        stdout: stdout.bytes,
        stderr: stderr_bytes,
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated || group_signal_truncated,
        output_digest,
        output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
        timed_out,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture,
    }
}

#[cfg(target_os = "linux")]
fn sealed_private_stdin(bytes: &[u8]) -> std::io::Result<Stdio> {
    use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, memfd_create};
    use std::io::{Seek, SeekFrom, Write};

    let mut file = std::fs::File::from(memfd_create(
        c"cockpit-owned-worker-request",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?);
    file.write_all(bytes)?;
    file.seek(SeekFrom::Start(0))?;
    let seals = SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL;
    fcntl_add_seals(&file, seals)?;
    if !fcntl_get_seals(&file)?.contains(seals) {
        return Err(std::io::Error::other(
            "worker input descriptor is not sealed",
        ));
    }
    Ok(Stdio::from(file))
}

pub(super) fn observer_failed_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    error: String,
) -> ExecutionOutcome {
    let mut stderr = Vec::new();
    append_observer_error(&mut stderr, Some(&error));
    ExecutionOutcome {
        spawned: true,
        passed: false,
        exit_code: None,
        termination_signal: None,
        stdout: Vec::new(),
        stderr,
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture: None,
    }
}

#[cfg(unix)]
pub(super) fn status_termination_signal(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;

    status.signal()
}

#[cfg(not(unix))]
pub(super) fn status_termination_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

pub(super) fn append_observer_error(stderr: &mut Vec<u8>, error: Option<&str>) {
    let Some(error) = error else {
        return;
    };
    let prefix = b"\nprocess_observer_failed: ";
    let remaining = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(stderr.len());
    stderr.extend_from_slice(&prefix[..prefix.len().min(remaining)]);
    let remaining = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(stderr.len());
    stderr.extend_from_slice(&error.as_bytes()[..error.len().min(remaining)]);
}

pub(super) fn append_mac_group_signal_diagnostic(
    stderr: &mut Vec<u8>,
    diagnostic: Option<&str>,
) -> bool {
    let Some(diagnostic) = diagnostic else {
        return false;
    };
    let marker = b"\nmac_original_group_signal: ";
    let reserve = marker.len().saturating_add(diagnostic.len());
    let keep = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(reserve);
    let truncated = stderr.len() > keep;
    stderr.truncate(keep);
    stderr.extend_from_slice(marker);
    stderr.extend_from_slice(diagnostic.as_bytes());
    truncated
}

pub(super) fn with_mac_group_signal_diagnostic(
    mut outcome: ExecutionOutcome,
    diagnostic: Option<&str>,
) -> ExecutionOutcome {
    if diagnostic.is_none() {
        return outcome;
    }
    outcome.stderr_truncated |= append_mac_group_signal_diagnostic(&mut outcome.stderr, diagnostic);
    outcome.output_truncated |= outcome.stderr_truncated;
    if outcome.output_digest.is_some() {
        outcome.output_digest = execution_outcome_digest(&outcome);
    }
    outcome
}

pub(super) fn terminate_process_tree(
    child: &mut std::process::Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        mac_terminate_owned_tree_with(child, child_id, group_signal_diagnostic, |pid| {
            let returned = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
            let errno = (returned == -1)
                .then(|| std::io::Error::last_os_error().raw_os_error())
                .flatten();
            (returned, errno)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = group_signal_diagnostic;
        terminate_descendants(child_id);
        let _ = child.kill();
        true
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_terminate_owned_tree_with(
    child: &mut Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> bool {
    mac_terminate_owned_tree_with_operations(
        child,
        child_id,
        group_signal_diagnostic,
        signal,
        Child::kill,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn mac_terminate_owned_tree_with_operations(
    child: &mut Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
    mut direct_kill: impl FnMut(&mut Child) -> std::io::Result<()>,
) -> bool {
    let result = mac_signal_owned_group_with(child, child_id, signal);
    *group_signal_diagnostic = Some(result.diagnostic());
    if !result.attempted() {
        return false;
    }
    let detail = match direct_kill(child) {
        Ok(()) => "attempted=true result=ok".into(),
        Err(error) => format!(
            "attempted=true result=error errno={:?} kind={:?}",
            error.raw_os_error(),
            error.kind()
        ),
    };
    *group_signal_diagnostic = Some(format!(
        "{}; direct_child_kill: {detail}",
        result.diagnostic()
    ));
    true
}

#[cfg(any(test, not(target_os = "macos")))]
fn poll_fallback_reap<T>(
    grace: Duration,
    mut observe: impl FnMut() -> std::io::Result<Option<T>>,
) -> std::io::Result<Option<T>> {
    let deadline = Instant::now() + grace;
    loop {
        match observe() {
            terminal @ Ok(Some(_)) => return terminal,
            Ok(None) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(not(target_os = "macos"))]
fn reap_fallback_child(child: &mut Child) -> Option<std::process::ExitStatus> {
    poll_fallback_reap(Duration::from_secs(2), || child.try_wait())
        .ok()
        .flatten()
}

#[cfg(not(target_os = "macos"))]
fn fallback_uncertainty(direct_reaped: bool, pipe_unconfirmed: bool) -> CleanupUncertainty {
    let (phase, reason) = if !direct_reaped {
        (
            "fallback_direct_child_reap_unconfirmed",
            "The owned direct child was not confirmed reaped within grace",
        )
    } else if pipe_unconfirmed {
        (
            "fallback_capture_pipe_owner_unknown",
            "Capture did not reach EOF within grace; the direct child result does not establish descendant cleanup",
        )
    } else {
        (
            FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED,
            "The direct child was reaped but there is no independent managed descendant cleanup observation",
        )
    };
    CleanupUncertainty {
        phase: phase.into(),
        reason: reason.into(),
        remaining_pids: Vec::new(),
        remaining_pids_truncated: false,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_reap_owned_child_bounded_with(
    child: &mut Child,
    grace: Duration,
    mut reap: impl FnMut(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + grace;
    loop {
        match reap(child) {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(target_os = "macos")]
pub(super) fn mac_reap_owned_child_bounded(
    child: &mut Child,
    diagnostic: &mut Option<String>,
) -> Option<std::process::ExitStatus> {
    let observed =
        mac_reap_owned_child_bounded_with(child, SUPERVISOR_PROTOCOL_CLOSE_GRACE, Child::try_wait);
    let (status, detail) = match observed {
        Ok(Some(status)) => (Some(status), "confirmed_reaped".into()),
        Ok(None) => (None, "unconfirmed_deadline".into()),
        Err(error) => (
            None,
            format!(
                "observation_error errno={:?} kind={:?}",
                error.raw_os_error(),
                error.kind()
            ),
        ),
    };
    let prior = diagnostic.take().unwrap_or_else(|| "not_attempted".into());
    *diagnostic = Some(format!("{prior}; direct_child_reap: {detail}"));
    status
}

#[cfg(target_os = "macos")]
pub(super) fn mac_owned_child_poll(
    child: &mut std::process::Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let exited = supervisor_pipe::observe_owned_child_exit(child)?;
    mac_reject_known_identity_change(child)?;
    if exited {
        *group_signal_diagnostic = Some(mac_signal_owned_group(child, child_id).diagnostic());
        Ok(mac_reap_owned_child_bounded(child, group_signal_diagnostic))
    } else {
        Ok(None)
    }
}

pub(super) fn unix_epoch_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

pub fn validate_timeout_seconds(timeout_seconds: u64, command: &str) -> Result<(), ExecutionError> {
    if (1..=MAX_ALLOWED_EXECUTION_SECONDS).contains(&timeout_seconds) {
        return Ok(());
    }
    Err(ExecutionError::InvalidTimeout {
        command: command.into(),
        timeout_seconds,
        max_seconds: MAX_ALLOWED_EXECUTION_SECONDS,
    })
}

pub(super) fn common_timeout_seconds(commands: &[PlannedVerificationCommand]) -> Option<u64> {
    let first = commands.first()?.command.timeout_seconds;
    commands
        .iter()
        .all(|entry| entry.command.timeout_seconds == first)
        .then_some(first)
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn terminate_descendants(child_id: u32) {
    unsafe {
        libc::kill(-(child_id as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
pub(super) fn terminate_descendants(_child_id: u32) {}

#[cfg(windows)]
pub struct WindowsProcessTree(pub(super) windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl WindowsProcessTree {
    pub(super) fn attach(child: &std::process::Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        let assigned = configured != 0
            && unsafe { AssignProcessToJobObject(job, child.as_raw_handle().cast()) } != 0;
        if assigned {
            Some(Self(job))
        } else {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job);
            }
            None
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsProcessTree {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
pub fn spawn_owned_windows_command(
    command: &mut std::process::Command,
) -> std::io::Result<(std::process::Child, WindowsProcessTree)> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
    let mut child = command.creation_flags(CREATE_SUSPENDED).spawn()?;
    if let Some(tree) = WindowsProcessTree::attach(&child) {
        if resume_suspended_process(&child) {
            return Ok((child, tree));
        }
        drop(tree);
    }
    let _ = child.kill();
    Err(owned_windows_cleanup_error(
        &mut child,
        std::io::Error::other("could not start an owned Windows command"),
    ))
}

#[cfg(windows)]
pub fn wait_owned_windows_command(
    command: &mut std::process::Command,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::ExitStatus> {
    check_windows_command_interrupted(&interrupted)?;
    let (child, job) = spawn_owned_windows_command(command)?;
    wait_owned_windows_child(child, job, interrupted)
}

#[cfg(windows)]
pub(super) fn check_windows_command_interrupted(
    interrupted: impl Fn() -> bool,
) -> std::io::Result<()> {
    if interrupted() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "owned Windows command interrupted",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn owned_windows_cleanup_error(child: &mut Child, original: std::io::Error) -> std::io::Error {
    if reap_fallback_child(child).is_some() {
        original
    } else {
        std::io::Error::other(format!(
            "{original}; owned Windows direct child reap unconfirmed; descendant cleanup could not be confirmed"
        ))
    }
}

#[cfg(windows)]
pub fn wait_owned_windows_child(
    mut child: std::process::Child,
    job: WindowsProcessTree,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::ExitStatus> {
    loop {
        if let Err(error) = check_windows_command_interrupted(&interrupted) {
            drop(job);
            return Err(owned_windows_cleanup_error(&mut child, error));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                drop(job);
                check_windows_command_interrupted(interrupted)?;
                return Ok(status);
            }
            Ok(None) => {}
            Err(error) => {
                drop(job);
                return Err(owned_windows_cleanup_error(&mut child, error));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(windows)]
pub fn output_owned_windows_command(
    command: &mut std::process::Command,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::Output> {
    use std::{
        io,
        process::{Output, Stdio},
    };
    check_windows_command_interrupted(&interrupted)?;
    let (mut child, job) = spawn_owned_windows_command(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        drop(job);
        return Err(owned_windows_cleanup_error(
            &mut child,
            io::Error::other("missing owned process output pipe"),
        ));
    };
    let out = capture_windows_stream_with_limit(stdout, None, usize::MAX);
    let err = capture_windows_stream_with_limit(stderr, None, usize::MAX);
    let status = wait_owned_windows_child(child, job, interrupted);
    let stdout = receive_capture(Some(out));
    let stderr = receive_capture(Some(err));
    if stdout.timed_out || stderr.timed_out {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "owned Windows capture pipe closure unconfirmed; descendant cleanup could not be confirmed",
        ));
    }
    if stdout.failed || stderr.failed || stdout.truncated || stderr.truncated {
        return Err(io::Error::other(
            "owned Windows output capture incomplete; descendant cleanup could not be confirmed",
        ));
    }
    Ok(Output {
        status: status?,
        stdout: stdout.bytes,
        stderr: stderr.bytes,
    })
}

#[cfg(windows)]
pub(super) fn resume_suspended_process(child: &std::process::Child) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut found = false;
    let mut next = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
    while next {
        if entry.th32OwnerProcessID == child.id() {
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                let previous_suspend_count = unsafe { ResumeThread(thread) };
                unsafe { CloseHandle(thread) };
                if previous_suspend_count == 1 {
                    found = true;
                    break;
                }
                if previous_suspend_count != 0 && previous_suspend_count != u32::MAX {
                    break;
                }
            }
        }
        next = unsafe { Thread32Next(snapshot, &raw mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    found
}

#[cfg(unix)]
pub(super) fn capture_stream_async(
    mut stream: impl Read + std::os::fd::AsRawFd + Send + 'static,
    task_sink: Option<TaskOutputSink>,
) -> CaptureWorker {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (cancel, cancelled) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = StreamCapture {
            bytes: Vec::with_capacity(MAX_CAPTURE_BYTES_PER_STREAM),
            truncated: false,
            failed: false,
            timed_out: false,
            task_sink,
            task_output: None,
        };
        let mut buffer = [0_u8; 8192];
        loop {
            if cancelled.try_recv().is_ok() {
                capture.failed = true;
                capture.truncated = true;
                capture.timed_out = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            let mut descriptor = libc::pollfd {
                fd: stream.as_raw_fd(),
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&raw mut descriptor, 1, 10) };
            if ready == 0 {
                continue;
            }
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                capture.failed = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            if descriptor.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                capture.failed = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            match stream.read(&mut buffer) {
                Ok(0) => {
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
                Ok(count) => {
                    if let Some(sink) = capture.task_sink.as_mut() {
                        sink.capture(&buffer[..count]);
                        if sink.failure.is_some() {
                            capture.failed = true;
                        }
                    }
                    let remaining =
                        MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(capture.bytes.len());
                    let retained = remaining.min(count);
                    capture.bytes.extend_from_slice(&buffer[..retained]);
                    if retained < count {
                        capture.truncated = true;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
            }
        }
    });
    CaptureWorker { receiver, cancel }
}

#[cfg(windows)]
pub(super) fn capture_stream_async(
    stream: impl Read + std::os::windows::io::AsRawHandle + Send + 'static,
    task_sink: Option<TaskOutputSink>,
) -> CaptureWorker {
    capture_windows_stream_with_limit(stream, task_sink, MAX_CAPTURE_BYTES_PER_STREAM)
}

#[cfg(windows)]
fn capture_windows_stream_with_limit(
    mut stream: impl Read + std::os::windows::io::AsRawHandle + Send + 'static,
    task_sink: Option<TaskOutputSink>,
    max_bytes: usize,
) -> CaptureWorker {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let (sender, receiver) = mpsc::sync_channel(1);
    let (cancel, cancelled) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = StreamCapture {
            bytes: Vec::with_capacity(max_bytes.min(MAX_CAPTURE_BYTES_PER_STREAM)),
            truncated: false,
            failed: false,
            timed_out: false,
            task_sink,
            task_output: None,
        };
        let mut buffer = [0_u8; 8192];
        loop {
            if cancelled.try_recv().is_ok() {
                capture.failed = true;
                capture.truncated = true;
                capture.timed_out = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            let mut available = 0_u32;
            let peeked = unsafe {
                PeekNamedPipe(
                    stream.as_raw_handle().cast(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &raw mut available,
                    std::ptr::null_mut(),
                )
            };
            if peeked == 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(109 | 232)) {
                    let _ = sender.send(finish_stream_capture(capture));
                } else {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                }
                return;
            }
            if available == 0 {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let read_len = buffer.len().min(available as usize);
            let count = match stream.read(&mut buffer[..read_len]) {
                Ok(0) => {
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
                Ok(count) => count,
                Err(_) => {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
            };
            if let Some(sink) = capture.task_sink.as_mut() {
                sink.capture(&buffer[..count]);
                if sink.failure.is_some() {
                    capture.failed = true;
                }
            }
            let remaining = max_bytes.saturating_sub(capture.bytes.len());
            let retained = remaining.min(count);
            capture.bytes.extend_from_slice(&buffer[..retained]);
            if retained < count {
                capture.truncated = true;
            }
        }
    });
    CaptureWorker { receiver, cancel }
}

pub(super) fn receive_capture(worker: Option<CaptureWorker>) -> StreamCapture {
    let Some(worker) = worker else {
        return timed_out_capture();
    };
    match worker.receiver.recv_timeout(Duration::from_secs(2)) {
        Ok(capture) => capture,
        Err(_) => {
            let _ = worker.cancel.send(());
            worker
                .receiver
                .recv_timeout(Duration::from_millis(250))
                .unwrap_or_else(|_| timed_out_capture())
        }
    }
}

pub(super) fn timed_out_capture() -> StreamCapture {
    StreamCapture {
        bytes: Vec::new(),
        truncated: true,
        failed: true,
        timed_out: true,
        task_sink: None,
        task_output: None,
    }
}

#[cfg(test)]
mod fallback_reap_tests {
    use super::*;

    #[test]
    fn fallback_never_blocks_waiting_after_stop() {
        let source = include_str!("native_process.rs");
        let execution = source
            .split_once("fn execute_captured_inner(")
            .unwrap()
            .1
            .split_once("fn status_termination_signal(")
            .unwrap()
            .0;
        assert!(!execution.contains(&["child", ".wait()"].concat()));
    }

    #[test]
    fn owned_windows_terminal_cleanup_has_no_blocking_wait_or_pipe_join() {
        let source = include_str!("native_process.rs");
        let owned = source
            .split_once("pub fn spawn_owned_windows_command(")
            .unwrap()
            .1
            .split_once("pub(super) fn resume_suspended_process(")
            .unwrap()
            .0;
        assert!(
            !owned.contains(".wait()"),
            "owned Windows cleanup may block waiting for an unobserved exit"
        );
        assert!(
            !owned.contains("read_to_end("),
            "owned Windows capture may block on a descendant-owned pipe"
        );
        assert!(
            !owned.contains(".join()"),
            "owned Windows capture may block joining an unconfirmed reader"
        );
    }

    #[test]
    fn bounded_fallback_poll_retains_only_observed_custody_facts() {
        use std::io::{Error, ErrorKind};

        let start = Instant::now();
        assert_eq!(
            poll_fallback_reap(Duration::from_millis(22), || Ok::<Option<u8>, _>(None)).unwrap(),
            None
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        let mut observations = [Err(Error::from(ErrorKind::Interrupted)), Ok(Some(7))].into_iter();
        assert_eq!(
            poll_fallback_reap(Duration::from_millis(50), || observations.next().unwrap()).unwrap(),
            Some(7)
        );
        assert_eq!(
            poll_fallback_reap::<()>(Duration::ZERO, || Err(Error::from(ErrorKind::Other)))
                .unwrap_err()
                .kind(),
            ErrorKind::Other
        );
        for (direct_reaped, pipe_unconfirmed, stopped, managed_recheck, expected) in [
            (false, false, false, true, true),
            (true, true, false, true, true),
            (true, false, true, false, true),
            (true, false, true, true, false),
            (true, false, false, false, false),
        ] {
            assert_eq!(
                fallback_cleanup_unconfirmed!(
                    direct_reaped,
                    pipe_unconfirmed,
                    stopped,
                    managed_recheck
                ),
                expected,
                "direct_reaped={direct_reaped}, pipe_unconfirmed={pipe_unconfirmed}, stopped={stopped}, managed_recheck={managed_recheck}"
            );
        }
    }
}
