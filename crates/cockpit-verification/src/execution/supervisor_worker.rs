use super::*;

#[path = "retained_owner_request_rule.rs"]
mod retained_owner_request_rule;

use retained_owner_request_rule::{exact_cleanup_binding, may_publish_retained_cleanup_request};

fn open_cleanup_record(path: &Path, writable: bool) -> Option<std::fs::File> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(writable);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

fn read_cleanup_record(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_reader(open_cleanup_record(path, false)?).ok()
}

fn regular_cleanup_marker(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == 0)
}

pub fn process_cleanup_mailbox_path(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
) -> PathBuf {
    let binding = serde_json::to_vec(&(work_item_id, execution_id, node_id))
        .expect("process cleanup mailbox binding is serializable");
    let digest = Digest::sha256_bytes(&binding).to_string();
    root.join(".ai/locks/process-cleanup")
        .join(digest.trim_start_matches("sha256:"))
}

pub fn request_process_cleanup_from_owner(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
    process_id: u32,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let mailbox = process_cleanup_mailbox_path(root, work_item_id, execution_id, node_id);
    if std::fs::symlink_metadata(&mailbox)
        .ok()
        .is_none_or(|metadata| !metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return None;
    }
    let binding = serde_json::json!({
        "schemaVersion": 1, "workItemId": work_item_id,
        "executionId": execution_id, "nodeId": node_id,
        "processId": process_id,
    });
    let ready_path = mailbox.join("ready.json");
    if !exact_cleanup_binding!(read_cleanup_record(&ready_path).as_ref(), &binding) {
        return None;
    }
    let response_path = mailbox.join("response.json");
    match std::fs::symlink_metadata(&response_path) {
        Ok(metadata) if metadata.is_file() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let request_path = mailbox.join("request.json");
            let request_exact = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&request_path)
            {
                Ok(mut request) => {
                    request
                        .write_all(&serde_json::to_vec(&binding).ok()?)
                        .ok()?;
                    request.sync_all().ok()?;
                    true
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let request = open_cleanup_record(&request_path, true)?;
                    let existing = serde_json::from_reader::<_, serde_json::Value>(&request).ok();
                    exact_cleanup_binding!(existing.as_ref(), &binding)
                        && request.sync_all().is_ok()
                }
                Err(_) => return None,
            };
            let owner_exact =
                exact_cleanup_binding!(read_cleanup_record(&ready_path).as_ref(), &binding);
            if !owner_exact || !request_exact {
                return None;
            }
            let response_absent = match std::fs::symlink_metadata(&response_path) {
                Ok(metadata) if metadata.is_file() => false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                _ => return None,
            };
            if may_publish_retained_cleanup_request!(owner_exact, request_exact, response_absent) {
                let marker = mailbox.join("request.ready");
                if let Err(error) = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&marker)
                    && !(error.kind() == std::io::ErrorKind::AlreadyExists
                        && regular_cleanup_marker(&marker))
                {
                    return None;
                }
            }
        }
        _ => return None,
    }
    let deadline = Instant::now() + timeout.min(Duration::from_secs(4));
    loop {
        if std::fs::symlink_metadata(&response_path)
            .ok()
            .is_some_and(|metadata| metadata.file_type().is_symlink())
        {
            return None;
        }
        if let Some(response) = read_cleanup_record(&response_path) {
            if response["schemaVersion"] == 1
                && response["workItemId"] == work_item_id
                && response["executionId"] == execution_id
                && response["nodeId"] == node_id
                && response["processId"].as_u64() == Some(u64::from(process_id))
                && matches!(
                    response["state"].as_str(),
                    Some("direct_child_reaped" | "unknown")
                )
            {
                return Some(response);
            }
            return None;
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "macos")]
pub(super) fn cleanup_mailbox(context: &SupervisorCleanupContext, node_id: &str) -> PathBuf {
    process_cleanup_mailbox_path(
        &context.repository_root,
        &context.work_item_id,
        &context.execution_id,
        node_id,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn prepare_cleanup_mailbox(
    context: &SupervisorCleanupContext,
    node_id: &str,
    process_id: u32,
) -> std::io::Result<()> {
    let mailbox = cleanup_mailbox(context, node_id);
    let parent = mailbox.parent().expect("mailbox has parent");
    std::fs::create_dir_all(parent)?;
    if std::fs::symlink_metadata(parent)?.file_type().is_symlink() {
        return Err(std::io::Error::other("cleanup mailbox parent is a symlink"));
    }
    std::fs::create_dir(&mailbox)?;
    let ready = serde_json::json!({
        "schemaVersion": 1, "workItemId": context.work_item_id,
        "executionId": context.execution_id, "nodeId": node_id,
        "processId": process_id,
    });
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(mailbox.join("ready.json"))?;
    let bytes = serde_json::to_vec(&ready).map_err(std::io::Error::other)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

#[cfg(target_os = "macos")]
pub(super) fn serve_cleanup_mailbox(
    context: &SupervisorCleanupContext,
    node_id: &str,
    child: &mut Child,
) {
    let mailbox = cleanup_mailbox(context, node_id);
    let deadline = Instant::now() + RETAINED_OWNER_DEADLINE;
    let process_id = child.id();
    let result = loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                break (
                    "direct_child_reaped",
                    "owner observed and reaped direct Child",
                );
            }
            Err(_) => break ("unknown", "owner could not observe direct Child"),
            Ok(None) => {}
        }
        if regular_cleanup_marker(&mailbox.join("request.ready")) {
            let request = read_cleanup_record(&mailbox.join("request.json"));
            let bound = request.as_ref().is_some_and(|request| {
                request["schemaVersion"] == 1
                    && request["workItemId"] == context.work_item_id
                    && request["executionId"] == context.execution_id
                    && request["nodeId"] == node_id
                    && request["processId"].as_u64() == Some(u64::from(process_id))
            });
            if !bound {
                break ("unknown", "cleanup request binding invalid");
            }
            match supervisor_pipe::observe_owned_child_exit(child) {
                Ok(true) => {
                    break match child.wait() {
                        Ok(_) => ("direct_child_reaped", "owner reaped exited direct Child"),
                        Err(_) => ("unknown", "owned direct Child wait failed"),
                    };
                }
                Ok(false) => {}
                Err(_) => break ("unknown", "direct Child ownership could not be confirmed"),
            }
            match (
                mac_expected_child_identity(process_id),
                mac_process_identity(process_id),
            ) {
                (Ok(expected), Ok(current)) if expected == current => {}
                _ => {
                    break (
                        "unknown",
                        "direct Child birth identity could not be confirmed",
                    );
                }
            }
            if child.kill().is_err() {
                break ("unknown", "direct Child termination request failed");
            }
            let reap_deadline = Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < reap_deadline => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    _ => break,
                }
            }
            break match child.try_wait() {
                Ok(Some(_)) => (
                    "direct_child_reaped",
                    "owner reaped direct Child after request",
                ),
                _ => (
                    "unknown",
                    "direct Child reap unconfirmed after bounded request",
                ),
            };
        }
        if Instant::now() >= deadline {
            break ("unknown", "short-lived owner deadline expired");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let response = serde_json::json!({
        "schemaVersion": 1, "workItemId": context.work_item_id,
        "executionId": context.execution_id, "nodeId": node_id,
        "processId": process_id, "state": result.0, "detail": result.1,
        "descendantClosure": "unknown",
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(mailbox.join("response.json"))
        && let Ok(bytes) = serde_json::to_vec(&response)
    {
        let _ = file.write_all(&bytes);
        let _ = file.sync_all();
    }
}

pub(super) fn write_supervisor_start_message(
    process_id: Option<u32>,
    error: Option<&str>,
) -> Result<(), String> {
    #[cfg(all(test, target_os = "linux"))]
    if process_id.is_some()
        && std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_STARTED").is_some()
    {
        if let Some(marker) = std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_MARKER") {
            let marker = PathBuf::from(marker);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !marker.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        return Err("injected verification supervisor Started channel failure".into());
    }
    let message = VerificationSupervisorMessage::Started {
        process_id,
        error: error.map(str::to_owned),
    };
    let mut stderr = std::io::stderr().lock();
    serde_json::to_writer(&mut stderr, &message)
        .map_err(|error| format!("encode verification supervisor start: {error}"))?;
    stderr
        .write_all(b"\n")
        .and_then(|()| stderr.flush())
        .map_err(|error| format!("write verification supervisor start: {error}"))?;
    #[cfg(all(test, target_os = "macos"))]
    if process_id.is_some()
        && std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_EXIT_AFTER_STARTED").is_some()
    {
        std::process::exit(99);
    }
    Ok(())
}

pub(super) fn write_supervisor_outcome_message(
    response: &[u8],
    stderr: &mut impl Write,
) -> Result<(), String> {
    #[cfg(all(test, target_os = "linux"))]
    if std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_OUTCOME").is_some() {
        return Err("injected verification supervisor Outcome channel failure".into());
    }
    stderr
        .write_all(response)
        .and_then(|()| stderr.write_all(b"\n"))
        .and_then(|()| stderr.flush())
        .map_err(|error| format!("write verification supervisor outcome: {error}"))
}

#[cfg(target_os = "linux")]
pub(super) fn reap_verification_supervisor_children() -> Result<(), CleanupUncertainty> {
    let leader = std::process::id();
    let deadline = Instant::now() + SUPERVISOR_CLEANUP_GRACE;
    let mut observed = BTreeMap::<libc::pid_t, VerificationProcessIdentity>::new();
    let mut scan_budget = VerificationProcScanBudget::default();
    let mut scan_failure: Option<VerificationChildScanError> = None;
    let mut fatal_failure: Option<(&'static str, String)> = None;
    loop {
        if Instant::now() >= deadline {
            let (phase, reason) = scan_failure
                .as_ref()
                .map(|error| (error.phase, error.reason.as_str()))
                .unwrap_or((
                    "deadline",
                    "verification supervisor child reap exceeded its cleanup deadline",
                ));
            return Err(cleanup_uncertainty(
                phase,
                reason,
                &observed.keys().copied().collect(),
            ));
        }
        let mut status = 0;
        let waited = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        let no_waitable_children =
            waited < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD);
        if waited > 0 {
            observed.remove(&waited);
            continue;
        }
        if waited < 0 && !no_waitable_children {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            fatal_failure = Some((
                "wait_children",
                format!("wait for owned verification child: {error}"),
            ));
        }

        let children =
            match observe_verification_supervisor_children(leader, deadline, &mut scan_budget) {
                Ok(snapshot) => {
                    scan_failure = None;
                    snapshot.children
                }
                Err(error) if error.retryable => {
                    observed.extend(error.observed_children.clone());
                    scan_failure = Some(error);
                    BTreeMap::new()
                }
                Err(error) => {
                    observed.extend(error.observed_children.clone());
                    fatal_failure = Some((error.phase, error.reason.clone()));
                    scan_failure = Some(error);
                    BTreeMap::new()
                }
            };
        observed.extend(children);

        let mut still_present = BTreeSet::new();
        let mut no_longer_present = Vec::new();
        let mut identity_failure: Option<(libc::pid_t, String)> = None;
        for (pid, identity) in &observed {
            match observe_verification_process(*pid) {
                Ok(Some(current))
                    if current.start_time_ticks == identity.start_time_ticks
                        && current.parent_process_id == leader as libc::pid_t =>
                {
                    still_present.insert(*pid);
                    let killed = unsafe { libc::kill(*pid, libc::SIGKILL) };
                    if killed != 0 {
                        let error = std::io::Error::last_os_error();
                        if error.raw_os_error() != Some(libc::ESRCH)
                            && error.raw_os_error() != Some(libc::EINTR)
                        {
                            fatal_failure = Some((
                                "signal_child",
                                format!("terminate owned verification descendant {pid}: {error}"),
                            ));
                        }
                    }
                }
                Ok(Some(current)) if current.start_time_ticks == identity.start_time_ticks => {
                    identity_failure = Some((
                        *pid,
                        format!(
                            "owned verification child changed parent from {leader} to {}",
                            current.parent_process_id
                        ),
                    ));
                }
                Ok(_) => {
                    no_longer_present.push(*pid);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    no_longer_present.push(*pid);
                }
                Err(error) => {
                    identity_failure = Some((*pid, error.to_string()));
                }
            }
        }
        for pid in no_longer_present {
            observed.remove(&pid);
        }
        if let Some((pid, reason)) = identity_failure {
            fatal_failure = Some((
                "verify_child_identity",
                format!("verify owned verification descendant {pid}: {reason}"),
            ));
            scan_failure = Some(VerificationChildScanError {
                phase: "verify_child_identity",
                reason: format!("verify owned verification descendant {pid}: {reason}"),
                retryable: false,
                observed_children: observed.clone(),
            });
        }

        if let Some((phase, reason)) = fatal_failure {
            return Err(cleanup_uncertainty(
                phase,
                &reason,
                &observed.keys().copied().collect(),
            ));
        }

        let remaining: BTreeSet<_> = observed.keys().copied().collect();
        if no_waitable_children && still_present.is_empty() && remaining.is_empty() {
            if let Some(error) = scan_failure.as_ref() {
                if error.retryable && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                return Err(cleanup_uncertainty(error.phase, &error.reason, &remaining));
            }
            return Ok(());
        }
        if Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VerificationProcessIdentity {
    pub(super) parent_process_id: libc::pid_t,
    pub(super) start_time_ticks: u64,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(super) struct VerificationChildScanError {
    pub(super) phase: &'static str,
    pub(super) reason: String,
    pub(super) retryable: bool,
    pub(super) observed_children: BTreeMap<libc::pid_t, VerificationProcessIdentity>,
}

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_SUPERVISOR_DESCENDANTS: usize = 4096;

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_PROC_ENTRIES: usize = 65_536;

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_PROC_STAT_BYTES: usize = 16 * 1024;

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_PROC_SCAN_BYTES: usize = 16 * 1024 * 1024;

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_PROC_CLEANUP_ENTRIES: usize = 1_048_576;

#[cfg(target_os = "linux")]
pub(super) const MAX_VERIFICATION_PROC_CLEANUP_BYTES: usize = 128 * 1024 * 1024;

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct VerificationProcScanBudget {
    pub(super) entries_scanned: usize,
    pub(super) stat_bytes_read: usize,
}

#[cfg(target_os = "linux")]
pub(super) struct VerificationDirectChildSnapshot {
    pub(super) children: BTreeMap<libc::pid_t, VerificationProcessIdentity>,
}

#[cfg(target_os = "linux")]
pub(super) fn observe_verification_supervisor_children(
    leader: u32,
    deadline: Instant,
    budget: &mut VerificationProcScanBudget,
) -> Result<VerificationDirectChildSnapshot, VerificationChildScanError> {
    let leader = leader as libc::pid_t;
    let mut children = BTreeMap::new();
    let mut process_entries_scanned = 0_usize;
    let mut stat_bytes_read = 0_usize;
    let mut disappearing_process = None;
    let entries = std::fs::read_dir("/proc").map_err(|error| VerificationChildScanError {
        phase: "enumerate_proc",
        reason: format!("enumerate /proc for verification children: {error}"),
        retryable: is_recoverable_cleanup_io(&error),
        observed_children: children.clone(),
    })?;

    for entry in entries {
        if Instant::now() >= deadline {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification /proc scan exceeded cleanup deadline".into(),
                retryable: true,
                observed_children: children,
            });
        }
        process_entries_scanned = process_entries_scanned.saturating_add(1);
        budget.entries_scanned = budget.entries_scanned.saturating_add(1);
        if process_entries_scanned > MAX_VERIFICATION_PROC_ENTRIES {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification /proc entry count exceeds its bound".into(),
                retryable: false,
                observed_children: children,
            });
        }
        if budget.entries_scanned > MAX_VERIFICATION_PROC_CLEANUP_ENTRIES {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification cleanup /proc entry budget exceeded".into(),
                retryable: false,
                observed_children: children,
            });
        }
        let entry = entry.map_err(|error| VerificationChildScanError {
            phase: "read_proc_entry",
            reason: format!("read /proc entry: {error}"),
            retryable: is_recoverable_cleanup_io(&error),
            observed_children: children.clone(),
        })?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<libc::pid_t>() else {
            continue;
        };
        if pid <= 1 || pid == leader {
            continue;
        }
        match read_verification_process_identity(pid, ProcStatObservation::Scan) {
            Ok(Some((identity, bytes_read))) => {
                stat_bytes_read = stat_bytes_read.saturating_add(bytes_read);
                budget.stat_bytes_read = budget.stat_bytes_read.saturating_add(bytes_read);
                if stat_bytes_read > MAX_VERIFICATION_PROC_SCAN_BYTES {
                    return Err(VerificationChildScanError {
                        phase: "scan_proc",
                        reason: "verification /proc stat bytes exceed their bound".into(),
                        retryable: false,
                        observed_children: children,
                    });
                }
                if budget.stat_bytes_read > MAX_VERIFICATION_PROC_CLEANUP_BYTES {
                    return Err(VerificationChildScanError {
                        phase: "scan_proc",
                        reason: "verification cleanup /proc byte budget exceeded".into(),
                        retryable: false,
                        observed_children: children,
                    });
                }
                if identity.parent_process_id == leader {
                    children.insert(pid, identity);
                    if children.len() > MAX_VERIFICATION_SUPERVISOR_DESCENDANTS {
                        return Err(VerificationChildScanError {
                            phase: "scan_proc",
                            reason: "verification direct child count exceeds its bound".into(),
                            retryable: false,
                            observed_children: children,
                        });
                    }
                }
            }
            Ok(None) => {
                disappearing_process.get_or_insert(pid);
            }
            Err(error) if is_recoverable_cleanup_io(&error) => {
                return Err(VerificationChildScanError {
                    phase: "read_proc_stat",
                    reason: format!("read /proc/{pid}/stat: {error}"),
                    retryable: true,
                    observed_children: children,
                });
            }
            Err(error) => {
                return Err(VerificationChildScanError {
                    phase: "read_proc_stat",
                    reason: format!("read /proc/{pid}/stat: {error}"),
                    retryable: false,
                    observed_children: children,
                });
            }
        };
    }
    if let Some(pid) = disappearing_process {
        return Err(VerificationChildScanError {
            phase: "proc_entry_race",
            reason: format!("/proc/{pid}/stat disappeared during bounded scan"),
            retryable: true,
            observed_children: children,
        });
    }
    Ok(VerificationDirectChildSnapshot { children })
}

#[cfg(target_os = "linux")]
pub(super) fn observe_verification_process(
    pid: libc::pid_t,
) -> std::io::Result<Option<VerificationProcessIdentity>> {
    read_verification_process_identity(pid, ProcStatObservation::ConfirmIdentity)
        .map(|identity| identity.map(|(identity, _)| identity))
}

#[cfg(target_os = "linux")]
pub(super) enum ProcStatObservation {
    Scan,
    ConfirmIdentity,
}

#[cfg(target_os = "linux")]
impl ProcStatObservation {
    pub(super) fn read(self, file: impl Read) -> std::io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::with_capacity(512);
        match file
            .take(MAX_VERIFICATION_PROC_STAT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
        {
            Ok(_) => Ok(Some(bytes)),
            Err(error)
                if matches!(self, Self::Scan) && error.raw_os_error() == Some(libc::ESRCH) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn read_verification_process_identity(
    pid: libc::pid_t,
    observation: ProcStatObservation,
) -> std::io::Result<Option<(VerificationProcessIdentity, usize)>> {
    let file = match std::fs::File::open(format!("/proc/{pid}/stat")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(bytes) = observation.read(file)? else {
        return Ok(None);
    };
    if bytes.len() > MAX_VERIFICATION_PROC_STAT_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Linux process stat exceeds {MAX_VERIFICATION_PROC_STAT_BYTES} bytes"),
        ));
    }
    let Some(end_comm) = bytes.iter().rposition(|byte| *byte == b')') else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "malformed Linux process stat record",
        ));
    };
    let stat_pid_end = bytes.iter().position(|byte| *byte == b' ').ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Linux process stat record has no pid delimiter",
        )
    })?;
    let stat_pid = std::str::from_utf8(&bytes[..stat_pid_end])
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat pid is not ASCII",
            )
        })?
        .parse::<libc::pid_t>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat pid is invalid",
            )
        })?;
    if stat_pid != pid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Linux process stat pid does not match requested pid",
        ));
    }
    let fields = std::str::from_utf8(&bytes[end_comm + 1..])
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat fields are not ASCII",
            )
        })?
        .split_whitespace()
        .collect::<Vec<_>>();
    let parent_process_id = fields
        .get(1)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat record is missing parent pid",
            )
        })?
        .parse::<libc::pid_t>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat parent pid is invalid",
            )
        })?;
    let start_time_ticks = fields
        .get(19)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat record is missing start time",
            )
        })?
        .parse::<u64>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat start time is invalid",
            )
        })?;
    Ok(Some((
        VerificationProcessIdentity {
            parent_process_id,
            start_time_ticks,
        },
        bytes.len(),
    )))
}

#[cfg(target_os = "linux")]
pub(super) fn is_recoverable_cleanup_io(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
    )
}

#[cfg(target_os = "linux")]
pub(super) fn cleanup_uncertainty(
    phase: &str,
    reason: &str,
    remaining_pids: &BTreeSet<libc::pid_t>,
) -> CleanupUncertainty {
    let mut pids = Vec::with_capacity(remaining_pids.len().min(MAX_CLEANUP_REMAINING_PIDS));
    let mut truncated = false;
    for pid in remaining_pids {
        if pids.len() == MAX_CLEANUP_REMAINING_PIDS {
            truncated = true;
            break;
        }
        if let Ok(pid) = u32::try_from(*pid) {
            pids.push(pid);
        }
    }
    CleanupUncertainty {
        phase: phase.to_owned(),
        reason: truncate_diagnostic(reason, MAX_CLEANUP_DIAGNOSTIC_BYTES / 2),
        remaining_pids: pids,
        remaining_pids_truncated: truncated,
    }
}

pub(super) fn truncate_diagnostic(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut end = max_bytes;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

pub(super) fn apply_cleanup_uncertainty(
    outcome: &mut ExecutionOutcome,
    uncertainty: CleanupUncertainty,
) {
    outcome.passed = false;
    outcome.cleanup_uncertain = Some(uncertainty.clone());
    let marker = b"\ncleanup_uncertain: ";
    let diagnostic = serde_json::to_vec(&uncertainty)
        .unwrap_or_else(|_| b"{\"phase\":\"serialize\",\"reason\":\"encoding failure\"}".to_vec());
    let diagnostic = &diagnostic[..diagnostic.len().min(MAX_CLEANUP_DIAGNOSTIC_BYTES)];
    let reserved = marker.len().saturating_add(diagnostic.len());
    let keep = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(reserved);
    if outcome.stderr.len() > keep {
        outcome.stderr.truncate(keep);
        outcome.stderr_truncated = true;
    }
    outcome.stderr.extend_from_slice(marker);
    outcome.stderr.extend_from_slice(diagnostic);
    outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    outcome.output_digest = execution_outcome_digest(outcome);
}

pub(super) fn merge_cleanup_uncertainty(
    outcome: &mut ExecutionOutcome,
    additional: CleanupUncertainty,
) {
    let Some(mut combined) = outcome.cleanup_uncertain.take() else {
        apply_cleanup_uncertainty(outcome, additional);
        return;
    };
    let marker = b"\ncleanup_uncertain: ";
    if let Some(position) = outcome
        .stderr
        .windows(marker.len())
        .rposition(|window| window == marker)
    {
        outcome.stderr.truncate(position);
    }
    if combined.phase != additional.phase {
        combined.phase =
            truncate_diagnostic(&format!("{};{}", combined.phase, additional.phase), 256);
    }
    if combined.reason != additional.reason {
        combined.reason = truncate_diagnostic(
            &format!("{};{}", combined.reason, additional.reason),
            MAX_CLEANUP_DIAGNOSTIC_BYTES / 2,
        );
    }
    combined.remaining_pids.extend(additional.remaining_pids);
    combined.remaining_pids.sort_unstable();
    combined.remaining_pids.dedup();
    if combined.remaining_pids.len() > MAX_CLEANUP_REMAINING_PIDS {
        combined.remaining_pids.truncate(MAX_CLEANUP_REMAINING_PIDS);
        combined.remaining_pids_truncated = true;
    }
    combined.remaining_pids_truncated |= additional.remaining_pids_truncated;
    apply_cleanup_uncertainty(outcome, combined);
}

#[cfg(not(target_os = "linux"))]
pub(super) fn execution_outcome_digest(outcome: &ExecutionOutcome) -> Option<String> {
    let identity = OutputIdentity {
        success: outcome.passed,
        exit_code: outcome.exit_code,
        termination_signal: outcome.termination_signal,
        stdout: &outcome.stdout,
        stderr: &outcome.stderr,
        stdout_truncated: outcome.stdout_truncated,
        stderr_truncated: outcome.stderr_truncated,
        timed_out: outcome.timed_out,
        task_output_capture: outcome.task_output_capture.as_ref(),
    };
    serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
}

#[cfg(target_os = "linux")]
pub(super) fn execution_outcome_digest(outcome: &ExecutionOutcome) -> Option<String> {
    let identity = OutputIdentity {
        success: outcome.passed,
        exit_code: outcome.exit_code,
        termination_signal: outcome.termination_signal,
        stdout: &outcome.stdout,
        stderr: &outcome.stderr,
        stdout_truncated: outcome.stdout_truncated,
        stderr_truncated: outcome.stderr_truncated,
        timed_out: outcome.timed_out,
        task_output_capture: outcome.task_output_capture.as_ref(),
    };
    serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
}

#[cfg(test)]
#[path = "retained_owner_publication_tests.rs"]
mod retained_owner_publication_tests;
